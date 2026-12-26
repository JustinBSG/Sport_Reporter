import path from 'node:path';
import { ChannelType, MessageFlags, PermissionFlagsBits } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { initDatabase } from '../src/db/database.js';
import { SettingsRepository } from '../src/db/repositories.js';
import {
  DEFAULT_CATEGORY_NAME,
  DEFAULT_CHANNEL_NAME,
  DEFAULT_HEALTH_CHANNEL_NAME,
  DEFAULT_NEWS_CHANNEL_NAME,
  ensureAllOnboardingChannels,
  ensureHealthChannel,
  ensureNewsChannel,
  ensureOnboardingChannel,
  type OnboardingGuild,
  type OnboardingTextChannel,
} from '../src/discord/onboarding.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

function makeGuildMock(options: {
  channels?: OnboardingTextChannel[];
  hasManageChannels?: boolean;
}) {
  const channels = [...(options.channels ?? [])];
  const sentMessages: unknown[] = [];
  let createdSeq = 0;

  const guild: OnboardingGuild = {
    id: 'guild-1',
    name: 'Test Friends Server',
    members: {
      me: {
        permissions: {
          has: (perm: bigint) =>
            perm === PermissionFlagsBits.ManageChannels
              ? (options.hasManageChannels ?? true)
              : false,
        },
      },
    },
    channels: {
      cache: {
        find: (predicate) => channels.find(predicate),
      },
      create: vi.fn(async (createOpts) => {
        createdSeq += 1;
        const created: OnboardingTextChannel = {
          id: `chan-created-${createdSeq}`,
          name: createOpts.name,
          type: createOpts.type,
          parentId: createOpts.parent ?? null,
          send: vi.fn(async (msg) => {
            sentMessages.push(msg);
          }),
        };
        channels.push(created);
        return created;
      }),
    },
  };

  return { guild, sentMessages, channels };
}

describe('ensureOnboardingChannel', () => {
  it('returns already_configured when default channel is already saved', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    repo.setDefaultChannel('guild-1', 'chan-existing', 'Justin');

    const liveExisting: OnboardingTextChannel = {
      id: 'chan-existing',
      name: DEFAULT_CHANNEL_NAME,
      type: ChannelType.GuildText,
      send: vi.fn(async () => undefined),
    };
    const { guild } = makeGuildMock({ channels: [liveExisting], hasManageChannels: true });
    const result = await ensureOnboardingChannel(guild, repo, createLogger('silent'));

    expect(result).toEqual({ status: 'already_configured', channelId: 'chan-existing' });
    expect(guild.channels.create).not.toHaveBeenCalled();
    db.close();
  });

  it('links existing #sport-reporter channel without creating a duplicate', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);

    const existing: OnboardingTextChannel = {
      id: 'chan-sport-1',
      name: DEFAULT_CHANNEL_NAME,
      type: ChannelType.GuildText,
      send: vi.fn(async () => undefined),
    };
    const { guild } = makeGuildMock({ channels: [existing], hasManageChannels: true });

    const result = await ensureOnboardingChannel(guild, repo, createLogger('silent'));
    expect(result).toEqual({ status: 'linked_existing', channelId: 'chan-sport-1' });
    expect(guild.channels.create).not.toHaveBeenCalled();
    expect(repo.getServerSettings('guild-1')?.defaultChannelId).toBe('chan-sport-1');
    db.close();
  });

  it('creates #sport-reporter, sends welcome embed, and records audit when Manage Channels is granted', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    const { guild, sentMessages } = makeGuildMock({ hasManageChannels: true });

    const result = await ensureOnboardingChannel(guild, repo, createLogger('silent'));
    expect(result).toEqual({ status: 'created', channelId: 'chan-created-1' });
    expect(guild.channels.create).toHaveBeenCalledTimes(1);
    expect(sentMessages).toHaveLength(1);
    expect(repo.getServerSettings('guild-1')?.defaultChannelId).toBe('chan-created-1');
    expect(repo.listRecentAudit('guild-1')[0]?.action).toBe('channel_created');
    db.close();
  });

  it('skips creation cleanly without crashing when Manage Channels permission is missing', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    const { guild } = makeGuildMock({ hasManageChannels: false });

    const result = await ensureOnboardingChannel(guild, repo, createLogger('silent'));
    expect(result).toEqual({ status: 'missing_permission' });
    expect(guild.channels.create).not.toHaveBeenCalled();
    expect(repo.getServerSettings('guild-1')).toBeNull();
    db.close();
  });
});

describe('ensureNewsChannel', () => {
  it('links existing #news without overwriting default channel and creates #news when missing', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    repo.setDefaultChannel('guild-1', 'chan-default', 'Justin');

    expect(DEFAULT_NEWS_CHANNEL_NAME).toBe('sp-news');
    const existingNews: OnboardingTextChannel = {
      id: 'chan-news-1',
      name: DEFAULT_NEWS_CHANNEL_NAME,
      type: ChannelType.GuildText,
      send: vi.fn(async () => undefined),
    };
    const { guild: linkedGuild } = makeGuildMock({ channels: [existingNews], hasManageChannels: true });
    const linkedResult = await ensureNewsChannel(linkedGuild, repo, createLogger('silent'));
    expect(linkedResult).toEqual({ status: 'linked_existing', channelId: 'chan-news-1' });
    expect(repo.getServerSettings('guild-1')?.defaultChannelId).toBe('chan-default');
    expect(repo.getServerSettings('guild-1')?.newsChannelId).toBe('chan-news-1');

    // Separate guild without #news creates it automatically when Manage Channels is granted
    const { guild: freshGuild, sentMessages } = makeGuildMock({ hasManageChannels: true });
    freshGuild.id = 'guild-2';
    const createdResult = await ensureNewsChannel(freshGuild, repo, createLogger('silent'));
    expect(createdResult).toEqual({ status: 'created', channelId: 'chan-created-1' });
    expect(freshGuild.channels.create).toHaveBeenCalledWith(
      expect.objectContaining({ name: DEFAULT_NEWS_CHANNEL_NAME })
    );
    expect(sentMessages).toHaveLength(1);
    expect(repo.getServerSettings('guild-2')?.newsChannelId).toBe('chan-created-1');
    expect(repo.listRecentAudit('guild-2')[0]?.action).toBe('news_channel_created');
    db.close();
  });
});

describe('ensureHealthChannel', () => {
  it('links existing #health and creates #health with silent welcome flags', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    repo.setDefaultChannel('guild-1', 'chan-default', 'Justin');

    expect(DEFAULT_HEALTH_CHANNEL_NAME).toBe('sp-health');
    const existingHealth: OnboardingTextChannel = {
      id: 'chan-health-1',
      name: DEFAULT_HEALTH_CHANNEL_NAME,
      type: ChannelType.GuildText,
      send: vi.fn(async () => undefined),
    };
    const { guild: linkedGuild } = makeGuildMock({
      channels: [existingHealth],
      hasManageChannels: true,
    });
    const linkedResult = await ensureHealthChannel(linkedGuild, repo, createLogger('silent'));
    expect(linkedResult).toEqual({ status: 'linked_existing', channelId: 'chan-health-1' });
    expect(repo.getServerSettings('guild-1')?.healthChannelId).toBe('chan-health-1');

    const { guild: freshGuild, sentMessages } = makeGuildMock({ hasManageChannels: true });
    freshGuild.id = 'guild-2';
    const createdResult = await ensureHealthChannel(freshGuild, repo, createLogger('silent'));
    expect(createdResult).toEqual({ status: 'created', channelId: 'chan-created-1' });
    expect(freshGuild.channels.create).toHaveBeenCalledWith(
      expect.objectContaining({ name: DEFAULT_HEALTH_CHANNEL_NAME })
    );
    expect(sentMessages).toHaveLength(1);
    expect(sentMessages[0]).toMatchObject({
      flags: [MessageFlags.SuppressNotifications],
    });
    expect(repo.getServerSettings('guild-2')?.healthChannelId).toBe('chan-created-1');
    expect(repo.listRecentAudit('guild-2')[0]?.action).toBe('health_channel_created');
    db.close();
  });
});

describe('ensureAllOnboardingChannels (category + #general, #news, #health)', () => {
  it('creates Sport Reporter category and #general, #news, #health inside it without hijacking server top-level #general', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    expect(DEFAULT_CHANNEL_NAME).toBe('sp-general');

    const setParentTopGeneral = vi.fn(async () => undefined);
    const serverTopGeneral: OnboardingTextChannel = {
      id: 'chan-server-general',
      name: 'general',
      type: ChannelType.GuildText,
      parentId: null,
      setParent: setParentTopGeneral,
      send: vi.fn(async () => undefined),
    };
    const { guild, channels } = makeGuildMock({
      channels: [serverTopGeneral],
      hasManageChannels: true,
    });

    const res = await ensureAllOnboardingChannels(guild, repo, createLogger('silent'));
    expect(res.categoryId).toBe('chan-created-1');
    expect(res.updates).toEqual({ status: 'created', channelId: 'chan-created-2' });
    expect(res.news).toEqual({ status: 'created', channelId: 'chan-created-3' });
    expect(res.health).toEqual({ status: 'created', channelId: 'chan-created-4' });

    expect(setParentTopGeneral).not.toHaveBeenCalled();
    const cat = channels.find((c) => c.id === res.categoryId);
    expect(cat?.name).toBe(DEFAULT_CATEGORY_NAME);
    expect(cat?.type).toBe(ChannelType.GuildCategory);
    for (const [id, name] of [
      ['chan-created-2', DEFAULT_CHANNEL_NAME],
      ['chan-created-3', DEFAULT_NEWS_CHANNEL_NAME],
      ['chan-created-4', DEFAULT_HEALTH_CHANNEL_NAME],
    ] as const) {
      const ch = channels.find((c) => c.id === id);
      expect(ch?.name).toBe(name);
      expect(ch?.parentId).toBe(res.categoryId);
    }

    expect(repo.getServerSettings('guild-1')?.defaultChannelId).toBe('chan-created-2');
    expect(repo.resolveNewsChannel('guild-1')).toBe('chan-created-3');
    expect(repo.getServerSettings('guild-1')?.healthChannelId).toBe('chan-created-4');
    db.close();
  });

  it('reuses existing #general, #news, and #health already inside the Sport Report category', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);

    const existingCat: OnboardingTextChannel = {
      id: 'cat-existing',
      name: 'Sport Report',
      type: ChannelType.GuildCategory,
      send: vi.fn(async () => undefined),
    };
    const existingGeneral: OnboardingTextChannel = {
      id: 'chan-gen-in-cat',
      name: DEFAULT_CHANNEL_NAME,
      type: ChannelType.GuildText,
      parentId: 'cat-existing',
      send: vi.fn(async () => undefined),
    };
    const existingNews: OnboardingTextChannel = {
      id: 'chan-news-in-cat',
      name: DEFAULT_NEWS_CHANNEL_NAME,
      type: ChannelType.GuildText,
      parentId: 'cat-existing',
      send: vi.fn(async () => undefined),
    };

    const { guild } = makeGuildMock({
      channels: [existingCat, existingGeneral, existingNews],
      hasManageChannels: true,
    });

    const res = await ensureAllOnboardingChannels(guild, repo, createLogger('silent'));
    expect(res.categoryId).toBe('cat-existing');
    expect(res.updates).toEqual({ status: 'linked_existing', channelId: 'chan-gen-in-cat' });
    expect(res.news).toEqual({ status: 'linked_existing', channelId: 'chan-news-in-cat' });
    expect(res.health).toEqual({ status: 'created', channelId: 'chan-created-1' });
    expect(guild.channels.create).toHaveBeenCalledTimes(1);
    db.close();
  });

  it('recreates missing category, channels, and prunes deleted custom league overrides on redeploy', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    repo.setDefaultChannel('guild-1', 'deleted-general', 'system:onboarding');
    repo.setNewsChannel('guild-1', 'deleted-news', 'system:onboarding');
    repo.setHealthChannel('guild-1', 'deleted-health', 'system:onboarding');
    repo.setLeagueChannelRoute('guild-1', 'epl', 'deleted-epl', 'Justin');

    // Empty guild simulates channels + category manually deleted before redeploy
    const { guild, channels } = makeGuildMock({ channels: [], hasManageChannels: true });

    const res = await ensureAllOnboardingChannels(guild, repo, createLogger('silent'));
    expect(res.categoryId).toBe('chan-created-1');
    expect(res.updates).toEqual({ status: 'created', channelId: 'chan-created-2' });
    expect(res.news).toEqual({ status: 'created', channelId: 'chan-created-3' });
    expect(res.health).toEqual({ status: 'created', channelId: 'chan-created-4' });

    for (const id of ['chan-created-2', 'chan-created-3', 'chan-created-4']) {
      expect(channels.find((c) => c.id === id)?.parentId).toBe(res.categoryId);
    }
    expect(repo.getServerSettings('guild-1')?.defaultChannelId).toBe('chan-created-2');
    expect(repo.getServerSettings('guild-1')?.newsChannelId).toBe('chan-created-3');
    expect(repo.getServerSettings('guild-1')?.healthChannelId).toBe('chan-created-4');
    // Deleted custom EPL route was pruned so it falls back to recreated #general
    expect(repo.resolveChannelForLeague('guild-1', 'epl')).toBe('chan-created-2');
    expect(repo.listRecentAudit('guild-1').some((a) => a.action === 'league_route_pruned')).toBe(
      true
    );
    db.close();
  });

  it('recreates missing category and moves existing orphaned saved channels back inside on redeploy', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    repo.setDefaultChannel('guild-1', 'live-gen', 'system:onboarding');
    repo.setNewsChannel('guild-1', 'live-news', 'system:onboarding');
    repo.setHealthChannel('guild-1', 'live-health', 'system:onboarding');

    const setParentGen = vi.fn(async () => undefined);
    const setParentNews = vi.fn(async () => undefined);
    const setParentHealth = vi.fn(async () => undefined);
    const orphanedChannels: OnboardingTextChannel[] = [
      {
        id: 'live-gen',
        name: DEFAULT_CHANNEL_NAME,
        type: ChannelType.GuildText,
        parentId: null,
        setParent: setParentGen,
        send: vi.fn(async () => undefined),
      },
      {
        id: 'live-news',
        name: DEFAULT_NEWS_CHANNEL_NAME,
        type: ChannelType.GuildText,
        parentId: null,
        setParent: setParentNews,
        send: vi.fn(async () => undefined),
      },
      {
        id: 'live-health',
        name: DEFAULT_HEALTH_CHANNEL_NAME,
        type: ChannelType.GuildText,
        parentId: null,
        setParent: setParentHealth,
        send: vi.fn(async () => undefined),
      },
    ];
    const { guild } = makeGuildMock({ channels: orphanedChannels, hasManageChannels: true });

    const res = await ensureAllOnboardingChannels(guild, repo, createLogger('silent'));
    expect(res.categoryId).toBe('chan-created-1');
    expect(res.updates).toEqual({ status: 'already_configured', channelId: 'live-gen' });
    expect(res.news).toEqual({ status: 'already_configured', channelId: 'live-news' });
    expect(res.health).toEqual({ status: 'already_configured', channelId: 'live-health' });
    // Only the category was recreated; existing text channels were moved back under it
    expect(guild.channels.create).toHaveBeenCalledTimes(1);
    for (const spy of [setParentGen, setParentNews, setParentHealth]) {
      expect(spy).toHaveBeenCalledWith('chan-created-1', {
        lockPermissions: false,
        reason: 'Organize Sport Reporter channels under category',
      });
    }
    db.close();
  });
});
