import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { renderLolGameDataChartPng, renderLolSeriesMvpCardPng } from '../src/core/lolCharts.js';
import { formatLolSeriesStatsEmbed } from '../src/core/lolSeriesFormatter.js';
import { formatLolChampionWithZhTw } from '../src/providers/lol/championNamesZhTw.js';
import {
  cleanLeaguepediaPlayerName,
  parseLolSeriesFromSources,
  type LolSeriesFixtureInput,
} from '../src/providers/lol/lolSeriesSummary.js';

const FIXTURE_PATH = path.resolve(process.cwd(), 'tests/fixtures/lol-worlds-2026-blg-t1.json');
const PNG_MAGIC = '89504e470d0a1a0a';

function loadBlgVsT1Fixture(): LolSeriesFixtureInput {
  return JSON.parse(fs.readFileSync(FIXTURE_PATH, 'utf8')) as LolSeriesFixtureInput;
}

describe('LoL Worlds 2026 Semifinal (BLG vs T1) parser & LCK-style charts', () => {
  it('parses all 4 games, bans, objectives, timelines, and official MVP Bin from the 2026 Worlds fixture', () => {
    const fixture = loadBlgVsT1Fixture();
    const series = parseLolSeriesFromSources(fixture);

    expect(series.completed).toBe(true);
    expect(series.bestOf).toBe(5);
    expect(series.teamA.code).toBe('BLG');
    expect(series.teamA.score).toBe(3);
    expect(series.teamB.code).toBe('T1');
    expect(series.teamB.score).toBe(1);
    expect(series.winnerTeamId).toBe('blg');
    expect(series.games).toHaveLength(4);

    const g1 = series.games[0]!;
    expect(g1.durationText).toBe('30:25');
    expect(g1.blueTeam.code).toBe('BLG');
    expect(g1.blueTeam.won).toBe(true);
    expect(g1.blueTeam.kills).toBe(18);
    expect(g1.blueTeam.gold).toBe(61987);
    expect(g1.blueTeam.voidGrubs).toBe(3);
    expect(g1.blueTeam.bans).toHaveLength(5);
    expect(g1.blueTeam.players).toHaveLength(5);
    expect(g1.redTeam.players).toHaveLength(5);
    expect(g1.goldTimeline.length).toBeGreaterThan(5);

    expect(series.mvp).not.toBeNull();
    expect(series.mvp?.source).toBe('official');
    expect(series.mvp?.playerName).toBe('Bin');
    expect(series.mvp?.teamCode).toBe('BLG');
    expect(series.mvp?.games).toHaveLength(4);
    expect(cleanLeaguepediaPlayerName('Bin (Chen Ze-Bin)')).toBe('Bin');
  });

  it('never generates MVP while a BO5 series is incomplete, and renders per-game & post-series PNGs', () => {
    const fixture = loadBlgVsT1Fixture();

    // Simulate mid-series after Game 2 (1-1 tie, no winner yet)
    const midSeries = parseLolSeriesFromSources({
      matchId: fixture.matchId,
      teams: fixture.teams,
      riotTimelines: fixture.riotTimelines,
      leaguepedia: {
        match: {
          ...fixture.leaguepedia?.match,
          Team1Score: '1',
          Team2Score: '1',
          Winner: null,
          MVP: null,
        },
        games: fixture.leaguepedia?.games?.slice(0, 2),
        players: fixture.leaguepedia?.players,
      },
    });

    expect(midSeries.completed).toBe(false);
    expect(midSeries.winnerTeamId).toBeNull();
    expect(midSeries.mvp).toBeNull();
    expect(renderLolSeriesMvpCardPng(midSeries)).toBeNull();

    const g1MidPng = renderLolGameDataChartPng(midSeries, 1);
    expect(g1MidPng.subarray(0, 8).toString('hex')).toBe(PNG_MAGIC);

    // Completed series without official MVP string falls back to stats MVP
    const completedStatsFallback = parseLolSeriesFromSources({
      ...fixture,
      leaguepedia: {
        ...fixture.leaguepedia,
        match: {
          ...fixture.leaguepedia?.match,
          MVP: null,
        },
      },
    });
    expect(completedStatsFallback.completed).toBe(true);
    expect(completedStatsFallback.mvp?.source).toBe('stats');
    expect(completedStatsFallback.mvp?.teamId).toBe('blg');

    // Completed full series renders all 4 per-game PNGs + 1 MVP PNG
    const fullSeries = parseLolSeriesFromSources(fixture);
    for (const game of fullSeries.games) {
      const buf = renderLolGameDataChartPng(fullSeries, game.gameNumber);
      expect(buf.subarray(0, 8).toString('hex')).toBe(PNG_MAGIC);
      expect(buf.length).toBeGreaterThan(20_000);
    }
    const mvpPng = renderLolSeriesMvpCardPng(fullSeries);
    expect(mvpPng).not.toBeNull();
    expect(mvpPng!.subarray(0, 8).toString('hex')).toBe(PNG_MAGIC);
    expect(mvpPng!.length).toBeGreaterThan(20_000);

    const embedJson = formatLolSeriesStatsEmbed(fullSeries).toJSON();
    expect(embedJson.title).toContain('BLG 3 - 1 T1');
    expect(embedJson.description).toContain('Bin');
    const g1FieldValue = embedJson.fields?.[0]?.value ?? '';
    expect(g1FieldValue).toContain('Lulu (露璐)');
    expect(g1FieldValue).toContain('Cassiopeia (卡莎碧雅)');
    expect(g1FieldValue).toContain('Renata Glasc (睿娜妲．格萊斯克)');
    expect(g1FieldValue).toContain('Lee Sin (李星)');
    expect(g1FieldValue).toContain('Jarvan IV (嘉文四世)');
    const g4FieldValue = embedJson.fields?.[3]?.value ?? '';
    expect(g4FieldValue).toContain('Xin Zhao (趙信)');
    expect(formatLolChampionWithZhTw("K'Sante")).toBe("K'Sante (卡桑帝)");
    expect(formatLolChampionWithZhTw('UnknownChamp')).toBe('UnknownChamp');
  });
});
