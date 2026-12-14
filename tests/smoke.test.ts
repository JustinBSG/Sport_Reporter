import Database from 'better-sqlite3';
import { version as discordJsVersion } from 'discord.js';
import { describe, expect, it } from 'vitest';
import { channelCommandData } from '../src/discord/commands/channel.js';
import { teamCommandData } from '../src/discord/commands/team.js';

describe('Sport Reporter framework and slash command smoke check', () => {
  it('loads Discord.js, SQLite, and builds /channel and /team slash command metadata', () => {
    const db = new Database(':memory:');
    try {
      const row = db.prepare('SELECT sqlite_version() AS version').get() as { version: string };
      expect(discordJsVersion).toMatch(/^\d+\.\d+\.\d+/);
      expect(row.version).toMatch(/^\d+\.\d+\.\d+/);
    } finally {
      db.close();
    }

    const channelJson = channelCommandData.toJSON();
    expect(channelJson.name).toBe('channel');
    expect((channelJson.options ?? []).map((opt) => opt.name)).toEqual(['set', 'reset', 'show']);

    const teamJson = teamCommandData.toJSON();
    expect(teamJson.name).toBe('team');
    expect((teamJson.options ?? []).map((opt) => opt.name)).toEqual(['add', 'remove', 'list']);
  });
});
