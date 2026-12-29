import Database from 'better-sqlite3';
import { version as discordJsVersion } from 'discord.js';
import { describe, expect, it } from 'vitest';
import { channelCommandData } from '../src/discord/commands/channel.js';
import { configCommandData } from '../src/discord/commands/config.js';
import { helpCommandData } from '../src/discord/commands/help.js';
import { lolCommandData } from '../src/discord/commands/lol.js';
import { nbaCommandData } from '../src/discord/commands/nba.js';
import { newsCommandData } from '../src/discord/commands/news.js';
import { statusCommandData } from '../src/discord/commands/status.js';
import { teamCommandData } from '../src/discord/commands/team.js';
import { valorantCommandData } from '../src/discord/commands/valorant.js';

describe('Sport Reporter framework and slash command smoke check', () => {
  it('loads Discord.js, SQLite, and builds /channel, /team, /bot-status, /config, and /help slash command metadata', () => {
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
    expect((channelJson.options ?? []).map((opt) => opt.name)).toEqual([
      'set',
      'reset',
      'show',
      'health',
      'news',
    ]);

    const teamJson = teamCommandData.toJSON();
    expect(teamJson.name).toBe('team');
    expect((teamJson.options ?? []).map((opt) => opt.name)).toEqual(['add', 'remove', 'list']);

    const statusJson = statusCommandData.toJSON();
    expect(statusJson.name).toBe('bot-status');

    const configJson = configCommandData.toJSON();
    expect(configJson.name).toBe('config');
    expect((configJson.options ?? []).map((opt) => opt.name)).toEqual(['export', 'import']);

    const nbaJson = nbaCommandData.toJSON();
    expect(nbaJson.name).toBe('nba');
    expect((nbaJson.options ?? []).map((opt) => opt.name)).toEqual([
      'standings',
      'schedule',
      'last',
    ]);

    const lolJson = lolCommandData.toJSON();
    expect(lolJson.name).toBe('lol');
    expect((lolJson.options ?? []).map((opt) => opt.name)).toEqual([
      'standings',
      'schedule',
      'last',
    ]);

    const valorantJson = valorantCommandData.toJSON();
    expect(valorantJson.name).toBe('valorant');
    expect((valorantJson.options ?? []).map((opt) => opt.name)).toEqual([
      'standings',
      'schedule',
      'last',
    ]);

    const newsJson = newsCommandData.toJSON();
    expect(newsJson.name).toBe('news');
    expect((newsJson.options ?? []).map((opt) => opt.name)).toEqual(['trades', 'digest']);

    const helpJson = helpCommandData.toJSON();
    expect(helpJson.name).toBe('help');
  });
});
