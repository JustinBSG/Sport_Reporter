import { EmbedBuilder } from 'discord.js';
import { describe, expect, it } from 'vitest';
import {
  assertNoSpoilerLeak,
  formatFinalResultEmbed,
  formatPreGameEmbed,
} from '../src/core/spoilerFormatter.js';

const sampleMatch = {
  tournamentName: 'NBA',
  homeName: 'Los Angeles Lakers',
  awayName: 'Boston Celtics',
  scheduledStartUtc: '2026-12-15T03:00:00Z',
};

describe('SpoilerSafeFormatter and assertNoSpoilerLeak', () => {
  it('formats spoiler-safe final result embeds for wins and draws', () => {
    const winEmbed = formatFinalResultEmbed(sampleMatch, {
      homeScore: 114,
      awayScore: 108,
      winnerTeamId: '13',
      winnerName: 'Los Angeles Lakers',
      isDraw: false,
    });

    expect(() => assertNoSpoilerLeak(winEmbed)).not.toThrow();
    const winJson = winEmbed.toJSON();
    expect(winJson.color).toBe(0xe85d04);
    expect(winJson.author?.name).toBe('🏀 NBA • Basketball');
    expect(winJson.title).toBe('🏀 [NBA] Los Angeles Lakers vs Boston Celtics — Final Result');
    expect(winJson.description).toContain('||Winner: Los Angeles Lakers — Los Angeles Lakers 114 - 108 Boston Celtics||');

    const drawEmbed = formatFinalResultEmbed(
      {
        tournamentName: 'English Premier League',
        homeName: 'Arsenal',
        awayName: 'Liverpool',
        scheduledStartUtc: '2026-12-15T19:30:00Z',
      },
      {
        homeScore: 2,
        awayScore: 2,
        winnerTeamId: null,
        winnerName: null,
        isDraw: true,
      }
    );

    expect(() => assertNoSpoilerLeak(drawEmbed)).not.toThrow();
    const drawJson = drawEmbed.toJSON();
    expect(drawJson.color).toBe(0x7c3aed);
    expect(drawJson.author?.name).toBe('⚽ English Premier League • Football');
    expect(drawJson.title).toBe('⚽ [English Premier League] Arsenal vs Liverpool — Final Result');
    expect(drawJson.description).toContain('||Draw — Arsenal 2 - 2 Liverpool||');

    const lolEmbed = formatPreGameEmbed(
      {
        leagueCode: 'lol',
        tournamentName: 'LCK Cup',
        homeName: 'T1',
        awayName: 'Gen.G',
        scheduledStartUtc: '2026-12-15T10:00:00Z',
      },
      {
        quality: 'expected',
        home: { teamId: 't1', teamName: 'T1', players: [] },
        away: { teamId: 'geng', teamName: 'Gen.G', players: [] },
      }
    );
    const lolJson = lolEmbed.toJSON();
    expect(lolJson.color).toBe(0x0ea5e9);
    expect(lolJson.author?.name).toBe('🎮 LoL Esports • Esports');
    expect(lolJson.title).toBe('🎮 [LCK Cup] T1 vs Gen.G — Pre-Game');
  });

  it('rejects score or outcome leaks in titles, footers, field names, or unspoilered text', () => {
    const leakedTitle = new EmbedBuilder()
      .setTitle('[NBA] Lakers beat Celtics 114-108')
      .setDescription('Result: ||Lakers won||');
    expect(() => assertNoSpoilerLeak(leakedTitle)).toThrow(/Spoiler leak/);

    const spoilerInTitle = new EmbedBuilder()
      .setTitle('[NBA] ||114-108||')
      .setDescription('Result: ||Lakers 114 - 108 Celtics||');
    expect(() => assertNoSpoilerLeak(spoilerInTitle)).toThrow(/not supported in Embed titles/);

    const leakedDescription = new EmbedBuilder()
      .setTitle('[NBA] Lakers vs Celtics — Final Result')
      .setDescription('Overtime thriller! Result: ||Lakers 114 - 108 Celtics||');
    expect(() => assertNoSpoilerLeak(leakedDescription)).toThrow(/outcome keyword/);

    const missingSpoiler = new EmbedBuilder()
      .setTitle('[NBA] Lakers vs Celtics — Final Result')
      .setDescription('Match finished.');
    expect(() => assertNoSpoilerLeak(missingSpoiler)).toThrow(/non-empty/);
  });

  it('formats pre-game roster embeds with explicit quality labels and formations', () => {
    const embed = formatPreGameEmbed(
      {
        tournamentName: 'English Premier League',
        homeName: 'Arsenal',
        awayName: 'Chelsea',
        scheduledStartUtc: '2026-12-15T19:30:00Z',
      },
      {
        quality: 'confirmed',
        home: {
          teamId: '359',
          teamName: 'Arsenal',
          formation: '4-3-3',
          players: [{ name: 'Bukayo Saka', position: 'RW' }],
        },
        away: {
          teamId: '363',
          teamName: 'Chelsea',
          formation: '4-2-3-1',
          players: [{ name: 'Cole Palmer', position: 'AM' }],
        },
      }
    );

    const json = embed.toJSON();
    expect(json.description).toContain('Confirmed Starting Lineup');
    expect(json.fields?.[0]?.name).toBe('Arsenal (4-3-3)');
    expect(json.fields?.[0]?.value).toContain('Bukayo Saka (RW)');
  });
});
