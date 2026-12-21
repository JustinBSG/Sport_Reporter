import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  renderCs2MapDataChartPng,
  renderCs2SeriesMvpCardPng,
} from '../src/core/cs2Charts.js';
import { formatCs2SeriesStatsEmbed } from '../src/core/cs2SeriesFormatter.js';
import { parseDust2MatchHtml } from '../src/providers/cs2/cs2SeriesSummary.js';

const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');
const PNG_MAGIC = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

describe('CS2 match summary parser, embed formatter, and broadcast PNG charts', () => {
  it('parses PGL Major Singapore 2026 Grand Final (NAVI vs FURIA) from Dust2.us fixture', () => {
    const html = fs.readFileSync(
      path.join(FIXTURES_DIR, 'cs2-dust2-navi-furia-2026.html'),
      'utf8'
    );
    const series = parseDust2MatchHtml(html, 'dust2:2400796');

    expect(series.source).toBe('dust2');
    expect(series.dust2MatchId).toBe('2400796');
    expect(series.tournamentName).toBe('PGL Major Singapore 2026');
    expect(series.teamA.name).toBe('Natus Vincere');
    expect(series.teamB.name).toBe('FURIA');
    expect(series.teamA.code).toBe('NAVI');
    expect(series.teamB.code).toBe('FUR');
    expect(series.teamA.mapWins).toBe(1);
    expect(series.teamB.mapWins).toBe(3);
    expect(series.teamB.winner).toBe(true);
    expect(series.teamA.winner).toBe(false);
    expect(series.bestOf).toBe(5);
    expect(series.completed).toBe(true);
    expect(series.veto).toBeTruthy();
    expect(series.veto).toContain('Anubis');
    expect(series.veto).toContain('Dust2');

    expect(series.maps).toHaveLength(4);
    expect(series.maps.map((m) => [m.mapName, m.teamAScore, m.teamBScore])).toEqual([
      ['Dust2', 5, 13],
      ['Ancient', 7, 13],
      ['Inferno', 13, 8],
      ['Cache', 4, 13],
    ]);

    for (const map of series.maps) {
      expect(map.teamAPlayers).toHaveLength(5);
      expect(map.teamBPlayers).toHaveLength(5);
      expect(map.rounds.length).toBe(map.teamAScore + map.teamBScore);
      expect((map.teamACt ?? 0) + (map.teamAT ?? 0)).toBe(map.teamAScore);
      expect((map.teamBCt ?? 0) + (map.teamBT ?? 0)).toBe(map.teamBScore);
      for (const p of [...map.teamAPlayers, ...map.teamBPlayers]) {
        expect(p.rating).not.toBeNull();
        expect(p.kastPct).not.toBeNull();
        expect(p.adr).toBeGreaterThan(0);
      }
    }

    expect(series.mvp).not.toBeNull();
    expect(series.mvp?.teamCode).toBe('FUR');
    expect(series.mvp?.mapsPlayed).toBe(4);
  });

  it('renders broadcast-style per-map PNGs and post-series-only MVP card PNG', () => {
    const html = fs.readFileSync(
      path.join(FIXTURES_DIR, 'cs2-dust2-navi-furia-2026.html'),
      'utf8'
    );
    const series = parseDust2MatchHtml(html, 'dust2:2400796');

    const map1Png = renderCs2MapDataChartPng(series, 1);
    expect(map1Png.subarray(0, 8).equals(PNG_MAGIC)).toBe(true);
    expect(map1Png.length).toBeGreaterThan(10_000);

    const map3Png = renderCs2MapDataChartPng(series, 3);
    expect(map3Png.subarray(0, 8).equals(PNG_MAGIC)).toBe(true);
    expect(map3Png.length).toBeGreaterThan(10_000);

    const mvpPng = renderCs2SeriesMvpCardPng(series);
    expect(mvpPng).not.toBeNull();
    expect(mvpPng!.subarray(0, 8).equals(PNG_MAGIC)).toBe(true);
    expect(mvpPng!.length).toBeGreaterThan(10_000);

    // Strict invariant: mid-series MVP card must return null
    const liveSeries = { ...series, completed: false, mvp: null };
    expect(renderCs2SeriesMvpCardPng(liveSeries)).toBeNull();
  });

  it('formats CS2 series breakdown embed with distinct branding and conditional MVP field', () => {
    const html = fs.readFileSync(
      path.join(FIXTURES_DIR, 'cs2-dust2-navi-furia-2026.html'),
      'utf8'
    );
    const series = parseDust2MatchHtml(html, 'dust2:2400796');

    const fullJson = formatCs2SeriesStatsEmbed(series).toJSON();
    expect(fullJson.author?.name).toBe('💥 CS2 Esports • Esports');
    expect(fullJson.color).toBe(0xde9b35);
    expect(fullJson.fields?.map((f) => f.name)).toContain('Maps');
    expect(fullJson.fields?.map((f) => f.name)).toContain('Player of the Match (Series MVP)');

    const mapOnlyJson = formatCs2SeriesStatsEmbed(series, 3).toJSON();
    expect(mapOnlyJson.fields?.map((f) => f.name)).toContain('Map 3 Summary');
    expect(mapOnlyJson.fields?.map((f) => f.name)).not.toContain('Player of the Match (Series MVP)');

    const liveJson = formatCs2SeriesStatsEmbed({ ...series, completed: false, mvp: null }).toJSON();
    expect(liveJson.fields?.map((f) => f.name)).not.toContain('Player of the Match (Series MVP)');
  });
});
