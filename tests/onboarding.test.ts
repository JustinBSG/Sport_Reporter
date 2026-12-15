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
  DEFAULT_LEAGUE_CHANNEL_NAMES,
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

    const { guild } = makeGuildMock({ hasManageChannels: true });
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
  it('links existing #nba-news without overwriting default channel and creates #nba-news when missing', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    repo.setDefaultChannel('guild-1', 'chan-default', 'Justin');

    expect(DEFAULT_NEWS_CHANNEL_NAME).toBe('nba-news');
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

    // Separate guild without #nba-news creates it automatically when Manage Channels is granted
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

    expect(DEFAULT_HEALTH_CHANNEL_NAME).toBe('health');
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

describe('ensureAllOnboardingChannels (category + per-league layout)', () => {
  it('creates Sport Reporter category and places #nba-general, #epl-general, #lol-general, #nba-news, and #health inside it', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    const { guild, channels } = makeGuildMock({ hasManageChannels: true });

    expect(DEFAULT_LEAGUE_CHANNEL_NAMES).toEqual({
      nba: 'nba-general',
      epl: 'epl-general',
      lol: 'lol-general',
    });

    const res = await ensureAllOnboardingChannels(guild, repo, createLogger('silent'));
    expect(res.categoryId).toBe('chan-created-1');
    expect(res.leagues.nba).toEqual({ status: 'created', channelId: 'chan-created-2' });
    expect(res.leagues.epl).toEqual({ status: 'created', channelId: 'chan-created-3' });
    expect(res.leagues.lol).toEqual({ status: 'created', channelId: 'chan-created-4' });
    expect(res.news).toEqual({ status: 'created', channelId: 'chan-created-5' });
    expect(res.health).toEqual({ status: 'created', channelId: 'chan-created-6' });

    const cat = channels.find((c) => c.id === res.categoryId);
    expect(cat?.name).toBe(DEFAULT_CATEGORY_NAME);
    expect(cat?.type).toBe(ChannelType.GuildCategory);
    for (const id of [
      'chan-created-2',
      'chan-created-3',
      'chan-created-4',
      'chan-created-5',
      'chan-created-6',
    ]) {
      expect(channels.find((c) => c.id === id)?.parentId).toBe(res.categoryId);
    }

    expect(repo.resolveChannelForLeague('guild-1', 'nba')).toBe('chan-created-2');
    expect(repo.resolveChannelForLeague('guild-1', 'epl')).toBe('chan-created-3');
    expect(repo.resolveChannelForLeague('guild-1', 'lol')).toBe('chan-created-4');
    expect(repo.getServerSettings('guild-1')?.defaultChannelId).toBe('chan-created-2');
    expect(repo.resolveNewsChannel('guild-1')).toBe('chan-created-5');
    expect(repo.getServerSettings('guild-1')?.healthChannelId).toBe('chan-created-6');
    db.close();
  });

  it('reuses existing Sport Report category, moves existing top-level channels into it, and creates only missing channels', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    repo.setDefaultChannel('guild-1', 'chan-nba-old', 'Justin');
    repo.setLeagueChannelRoute('guild-1', 'nba', 'chan-nba-old', 'Justin');

    const setParentNba = vi.fn(async () => undefined);
    const setParentNews = vi.fn(async () => undefined);
    const existingCat: OnboardingTextChannel = {
      id: 'cat-existing',
      name: 'Sport Report',
      type: ChannelType.GuildCategory,
      send: vi.fn(async () => undefined),
    };
    const existingNba: OnboardingTextChannel = {
      id: 'chan-nba-old',
      name: DEFAULT_CHANNEL_NAME,
      type: ChannelType.GuildText,
      parentId: null,
      setParent: setParentNba,
      send: vi.fn(async () => undefined),
    };
    const existingNews: OnboardingTextChannel = {
      id: 'chan-news-old',
      name: DEFAULT_NEWS_CHANNEL_NAME,
      type: ChannelType.GuildText,
      parentId: 'other-cat',
      setParent: setParentNews,
      send: vi.fn(async () => undefined),
    };

    const { guild } = makeGuildMock({
      channels: [existingCat, existingNba, existingNews],
      hasManageChannels: true,
    });

    const res = await ensureAllOnboardingChannels(guild, repo, createLogger('silent'));
    expect(res.categoryId).toBe('cat-existing');
    expect(res.leagues.nba).toEqual({ status: 'already_configured', channelId: 'chan-nba-old' });
    expect(res.leagues.epl).toEqual({ status: 'created', channelId: 'chan-created-1' });
    expect(res.leagues.lol).toEqual({ status: 'created', channelId: 'chan-created-2' });
    expect(res.news).toEqual({ status: 'linked_existing', channelId: 'chan-news-old' });
    expect(res.health).toEqual({ status: 'created', channelId: 'chan-created-3' });
    expect(setParentNba).toHaveBeenCalledWith('cat-existing', {
      lockPermissions: false,
      reason: 'Organize Sport Reporter channels under category',
    });
    expect(setParentNews).toHaveBeenCalledWith('cat-existing', {
      lockPermissions: false,
      reason: 'Organize Sport Reporter channels under category',
    });
    expect(guild.channels.create).toHaveBeenCalledTimes(3);
    db.close();
  });
});
