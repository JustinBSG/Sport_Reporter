import path from 'node:path';
import { ChannelType, MessageFlags, PermissionFlagsBits } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { initDatabase } from '../src/db/database.js';
import { SettingsRepository } from '../src/db/repositories.js';
import {
  DEFAULT_CHANNEL_NAME,
  DEFAULT_HEALTH_CHANNEL_NAME,
  DEFAULT_NEWS_CHANNEL_NAME,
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
        const created: OnboardingTextChannel = {
          id: 'chan-created-1',
          name: createOpts.name,
          type: createOpts.type,
          send: vi.fn(async (msg) => {
            sentMessages.push(msg);
          }),
        };
        channels.push(created);
        return created;
      }),
    },
  };

  return { guild, sentMessages };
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
  it('links existing #sport-reporter-news without overwriting default channel and creates #sport-reporter-news when missing', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    repo.setDefaultChannel('guild-1', 'chan-default', 'Justin');

    expect(DEFAULT_NEWS_CHANNEL_NAME).toBe('sport-reporter-news');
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

    // Separate guild without #sport-reporter-news creates it automatically when Manage Channels is granted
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
  it('links existing #sport-reporter-health and creates #sport-reporter-health with silent welcome flags', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    repo.setDefaultChannel('guild-1', 'chan-default', 'Justin');

    expect(DEFAULT_HEALTH_CHANNEL_NAME).toBe('sport-reporter-health');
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
