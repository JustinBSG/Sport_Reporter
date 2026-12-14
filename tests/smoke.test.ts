import Database from 'better-sqlite3';
import { version as discordJsVersion } from 'discord.js';
import { describe, expect, it } from 'vitest';
import { channelCommandData } from '../src/discord/commands/channel.js';

describe('Sport Reporter framework and slash command smoke check', () => {
  it('loads Discord.js, SQLite, and builds /channel slash command metadata', () => {
    const db = new Database(':memory:');
    try {
      const row = db.prepare('SELECT sqlite_version() AS version').get() as { version: string };
      expect(discordJsVersion).toMatch(/^\d+\.\d+\.\d+/);
      expect(row.version).toMatch(/^\d+\.\d+\.\d+/);
    } finally {
      db.close();
    }

    const json = channelCommandData.toJSON();
    expect(json.name).toBe('channel');
    const subcommandNames = (json.options ?? []).map((opt) => opt.name);
    expect(subcommandNames).toEqual(['set', 'reset', 'show']);
  });
});
