import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  computeValorantAcsBarWidth,
  renderValorantMapDataChartPng,
  renderValorantSeriesMvpCardPng,
  VALORANT_ACS_SCALE_MAX,
} from '../src/core/valorantCharts.js';
import { formatValorantSeriesStatsEmbed } from '../src/core/valorantSeriesFormatter.js';
import {
  fetchValorantSeriesSummary,
  parseVlrMatchHtml,
} from '../src/providers/valorant/valorantSeriesSummary.js';

const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');
const PNG_MAGIC = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

describe('Valorant VLR/Riot series summary, PNG charts, and embed formatter', () => {
  it('parses VLR match HTML maps, half splits, round timeline, player ACS/ADR/KDA/Agents, and renders PNGs', () => {
    const html = fs.readFileSync(
      path.join(FIXTURES_DIR, 'valorant-vlr-100t-fnc-2026.html'),
      'utf8'
    );
    const series = parseVlrMatchHtml(html, { matchId: 'vlr:803557' });

    expect(series.completed).toBe(true);
    expect(series.bestOf).toBe(3);
    expect(series.teamA.name).toBe('100 Thieves');
    expect(series.teamB.name).toBe('FNATIC');
    expect(series.teamA.mapWins).toBe(2);
    expect(series.teamB.mapWins).toBe(0);
    expect(series.teamA.winner).toBe(true);
    expect(series.veto).toContain('ban Haven');

    expect(series.maps.length).toBeGreaterThanOrEqual(2);
    const map1 = series.maps[0]!;
    expect(map1.mapName).toBe('Lotus');
    expect(map1.teamAScore).toBe(13);
    expect(map1.teamBScore).toBe(5);
    expect(map1.teamAAttack).toBe(8);
    expect(map1.teamADefense).toBe(5);
    expect(map1.rounds.length).toBe(18);
    expect(map1.teamAPlayers).toHaveLength(5);
    expect(map1.teamBPlayers).toHaveLength(5);
    expect(map1.teamAPlayers.every((p) => p.acs > 0 && p.adr > 0 && p.agent.length > 0)).toBe(true);

    // Post-series MVP populated for winning team
    expect(series.mvp).not.toBeNull();
    expect(series.mvp?.teamId).toBe(series.teamA.id);
    expect(series.mvp?.maps.length).toBe(series.maps.length);

    const map1Png = renderValorantMapDataChartPng(series, 1);
    expect(map1Png.subarray(0, 8)).toEqual(PNG_MAGIC);
    expect(map1Png.length).toBeGreaterThan(10_000);

    const mvpPng = renderValorantSeriesMvpCardPng(series);
    expect(mvpPng).not.toBeNull();
    expect(mvpPng!.subarray(0, 8)).toEqual(PNG_MAGIC);
    expect(mvpPng!.length).toBeGreaterThan(10_000);

    const embed = formatValorantSeriesStatsEmbed(series).toJSON();
    expect(embed.author?.name).toBe('🎯 Valorant Esports • Esports');
    expect(embed.title).toContain('100 Thieves vs FNATIC');
    expect(embed.fields?.some((f) => f.name.includes('Player of the Match'))).toBe(true);
  });

  it('never generates a Series MVP card or field mid-series (completed === false)', () => {
    const html = fs.readFileSync(
      path.join(FIXTURES_DIR, 'valorant-vlr-100t-fnc-2026.html'),
      'utf8'
    );
    const parsed = parseVlrMatchHtml(html, { matchId: 'vlr:803557' });
    const liveSeries = { ...parsed, completed: false, mvp: null };

    expect(renderValorantSeriesMvpCardPng(liveSeries)).toBeNull();
    const embed = formatValorantSeriesStatsEmbed(liveSeries).toJSON();
    expect(embed.fields?.some((f) => f.name.includes('Player of the Match'))).toBe(false);
  });

  it('degrades gracefully to Riot-only summary when VLR has no match page', async () => {
    const riotFixture = JSON.parse(
      fs.readFileSync(path.join(FIXTURES_DIR, 'valorant-riot-masters-prx-lev-2026.json'), 'utf8')
    ) as unknown;

    const series = await fetchValorantSeriesSummary({
      matchId: '115576357311356593',
      riotFetcher: async () => riotFixture,
      vlrFetcher: async () => {
        throw new Error('VLR unavailable');
      },
    });

    expect(series.source).toBe('riot');
    expect(series.completed).toBe(true);
    expect(series.bestOf).toBe(5);
    expect(series.teamA.code).toBe('PRX');
    expect(series.teamB.code).toBe('LEV');
    expect(series.teamA.mapWins).toBe(2);
    expect(series.teamB.mapWins).toBe(3);
    expect(series.maps).toHaveLength(0);
    expect(series.mvp).toBeNull();
  });

  it('scales ACS bar width proportionally on a fixed 0-500 scale', () => {
    expect(VALORANT_ACS_SCALE_MAX).toBe(500);
    expect(computeValorantAcsBarWidth(0, 54)).toBe(0);
    expect(computeValorantAcsBarWidth(-20, 54)).toBe(0);
    expect(computeValorantAcsBarWidth(100, 54)).toBe(11);
    expect(computeValorantAcsBarWidth(250, 54)).toBe(27);
    expect(computeValorantAcsBarWidth(500, 54)).toBe(54);
    expect(computeValorantAcsBarWidth(650, 54)).toBe(54);
  });
});
