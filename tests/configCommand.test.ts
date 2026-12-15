import path from 'node:path';
import type { AttachmentBuilder } from 'discord.js';
import { MessageFlags } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { initDatabase } from '../src/db/database.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  handleConfigCommand,
  type ConfigAttachment,
  type ConfigCommandInteraction,
} from '../src/discord/commands/config.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('/config export and /config import slash commands', () => {
  it('exports ephemeral JSON attachment and imports it back into a fresh server database', async () => {
    const db1 = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const db2 = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });

    try {
      const settings1 = new SettingsRepository(db1);
      const subs1 = new SubscriptionRepository(db1);
      settings1.setDefaultChannel('guild-1', 'chan-main', 'Justin');
      settings1.setLeagueChannelRoute('guild-1', 'lol', 'chan-lol', 'Justin');
      subs1.addSubscription({
        guildId: 'guild-1',
        leagueCode: 'lol',
        externalTeamId: 't1',
        canonicalName: 'T1',
        addedById: 'u1',
        addedByName: 'Justin',
      });

      const exportReplies: Array<{
        content?: string;
        files?: AttachmentBuilder[];
        flags?: number;
      }> = [];
      const exportInteraction: ConfigCommandInteraction = {
        guildId: 'guild-1',
        user: { id: 'u1', username: 'Justin' },
        member: { displayName: 'Justin' },
        options: {
          getSubcommand: () => 'export',
          getAttachment: () => null,
        },
        reply: vi.fn(async (payload) => {
          exportReplies.push(payload);
        }),
      };

      await handleConfigCommand(exportInteraction, {
        db: db1,
        settingsRepo: settings1,
        subRepo: subs1,
        logger: createLogger('silent'),
        nowProvider: () => new Date('2026-12-15T04:00:00Z'),
      });

      expect(exportReplies).toHaveLength(1);
      expect(exportReplies[0]?.flags).toBe(MessageFlags.Ephemeral);
      expect(exportReplies[0]?.files).toHaveLength(1);
      const file = exportReplies[0]?.files?.[0];
      expect(file?.name).toBe('sport_reporter_config_2026-12-15.json');
      const rawSnapshot = (file?.attachment as Buffer).toString('utf8');

      // Import into db2
      const settings2 = new SettingsRepository(db2);
      const subs2 = new SubscriptionRepository(db2);
      const importReplies: Array<{ content?: string; flags?: number }> = [];
      const attachment: ConfigAttachment = {
        name: 'sport_reporter_config_2026-12-15.json',
        url: 'https://cdn.discordapp.com/attachments/1/2/config.json',
        size: rawSnapshot.length,
      };
      const importInteraction: ConfigCommandInteraction = {
        guildId: 'guild-1',
        user: { id: 'u2', username: 'Alex' },
        member: { displayName: 'Alex' },
        options: {
          getSubcommand: () => 'import',
          getAttachment: () => attachment,
        },
        reply: vi.fn(async (payload) => {
          importReplies.push(payload);
        }),
      };

      await handleConfigCommand(importInteraction, {
        db: db2,
        settingsRepo: settings2,
        subRepo: subs2,
        logger: createLogger('silent'),
        fetchText: async () => rawSnapshot,
      });

      expect(importReplies[0]?.flags).toBeUndefined();
      expect(importReplies[0]?.content).toContain('**Alex** restored');
      expect(settings2.resolveChannelForLeague('guild-1', 'lol')).toBe('chan-lol');
      expect(subs2.listSubscriptions('guild-1')).toHaveLength(1);
    } finally {
      db1.close();
      db2.close();
    }
  });

  it('rejects oversized or malformed /config import files without mutating settings', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    try {
      const settingsRepo = new SettingsRepository(db);
      const subRepo = new SubscriptionRepository(db);
      settingsRepo.setDefaultChannel('guild-1', 'chan-keep', 'Justin');

      const replies: Array<{ content?: string; flags?: number }> = [];
      const tooBig: ConfigCommandInteraction = {
        guildId: 'guild-1',
        user: { id: 'u1', username: 'Justin' },
        options: {
          getSubcommand: () => 'import',
          getAttachment: () => ({ name: 'big.json', url: 'https://x/big.json', size: 2_000_000 }),
        },
        reply: vi.fn(async (payload) => {
          replies.push(payload);
        }),
      };

      await handleConfigCommand(tooBig, {
        db,
        settingsRepo,
        subRepo,
        logger: createLogger('silent'),
      });
      expect(replies[0]?.flags).toBe(MessageFlags.Ephemeral);
      expect(replies[0]?.content).toContain('too large');

      const malformed: ConfigCommandInteraction = {
        guildId: 'guild-1',
        user: { id: 'u1', username: 'Justin' },
        options: {
          getSubcommand: () => 'import',
          getAttachment: () => ({ name: 'bad.json', url: 'https://x/bad.json', size: 32 }),
        },
        reply: vi.fn(async (payload) => {
          replies.push(payload);
        }),
      };

      await handleConfigCommand(malformed, {
        db,
        settingsRepo,
        subRepo,
        logger: createLogger('silent'),
        fetchText: async () => '{not valid json',
      });
      expect(replies[1]?.flags).toBe(MessageFlags.Ephemeral);
      expect(replies[1]?.content).toContain('existing settings were not changed');
      expect(settingsRepo.getServerSettings('guild-1')?.defaultChannelId).toBe('chan-keep');
    } finally {
      db.close();
    }
  });
});
