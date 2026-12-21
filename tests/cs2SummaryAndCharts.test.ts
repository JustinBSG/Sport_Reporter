import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  renderCs2MapDataChartPng,
  renderCs2SeriesMvpCardPng,
} from '../src/core/cs2Charts.js';
import { formatCs2SeriesStatsEmbed } from '../src/core/cs2SeriesFormatter.js';
import {
  createEmptyCs2ChartAssets,
  normalizeCs2MapKey,
  parseLiquipediaInfoboxImage,
  parseLiquipediaTeamLogo,
} from '../src/providers/cs2/cs2Assets.js';
import {
  parseDust2MatchHtml,
  type Cs2RoundOutcome,
  type Cs2SeriesSummary,
} from '../src/providers/cs2/cs2SeriesSummary.js';

const MOCK_SVG_DATA_URI =
  'data:image/svg+xml;base64,' +
  Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><circle cx="16" cy="16" r="14" fill="#ffffff"/></svg>').toString('base64');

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

    expect(series.seriesMaps).toHaveLength(5);
    expect(series.seriesMaps?.map((s) => [s.mapNumber, s.mapName, s.pickedBySide, s.played])).toEqual([
      [1, 'Dust2', 'b', true],
      [2, 'Ancient', 'a', true],
      [3, 'Inferno', 'b', true],
      [4, 'Cache', 'a', true],
      [5, 'Mirage', null, false],
    ]);

    for (const map of series.maps) {
      expect(map.teamAPlayers).toHaveLength(5);
      expect(map.teamBPlayers).toHaveLength(5);
      expect(map.rounds.length).toBe(map.teamAScore + map.teamBScore);
      expect((map.teamACt ?? 0) + (map.teamAT ?? 0)).toBe(map.teamAScore);
      expect((map.teamBCt ?? 0) + (map.teamBT ?? 0)).toBe(map.teamBScore);
      expect(map.firstHalfTeamASide === 'ct' || map.firstHalfTeamASide === 't').toBe(true);
      for (const p of [...map.teamAPlayers, ...map.teamBPlayers]) {
        expect(p.rating).not.toBeNull();
        expect(p.kastPct).not.toBeNull();
        expect(p.adr).toBeGreaterThan(0);
      }
    }

    expect(series.mvp).not.toBeNull();
    expect(series.mvp?.teamCode).toBe('FUR');
    expect(series.mvp?.teamSide).toBe('b');
    expect(series.mvp?.mapsPlayed).toBe(4);
    expect(series.mvp?.maps.every((m) => (m.adr ?? 0) > 0 && m.kastPct !== null)).toBe(true);
  });

  it('extracts valid Liquipedia infobox image filenames and rejects placeholders or unsupported formats', () => {
    expect(
      parseLiquipediaInfoboxImage('|name=Danil\n|image=Molodoy at IEM Kraków 2026.jpg\n|team=FURIA')
    ).toBe('Molodoy at IEM Kraków 2026.jpg');
    expect(
      parseLiquipediaInfoboxImage('|image=File:ZywOo_2026.png <!-- current -->\n|team=Vitality')
    ).toBe('ZywOo_2026.png');
    expect(parseLiquipediaInfoboxImage('|image=\n|caption=No photo')).toBeNull();
    expect(parseLiquipediaInfoboxImage('|image=Placeholder_player.jpg')).toBeNull();
    expect(parseLiquipediaInfoboxImage('|image=noimage.png')).toBeNull();
    expect(parseLiquipediaInfoboxImage('|image=Logo.svg')).toBeNull();
    expect(parseLiquipediaInfoboxImage('|image=Map.webp')).toBeNull();
    expect(normalizeCs2MapKey('Dust II')).toBe('dust2');
    expect(normalizeCs2MapKey('de_mirage')).toBe('mirage');
    expect(
      parseLiquipediaTeamLogo('|name=FURIA\n|image=FURIA lightmode.png\n|imagedark=FURIA darkmode.png')
    ).toBe('FURIA darkmode.png');
    expect(parseLiquipediaTeamLogo('|name=MOUZ\n|image=MOUZ full allmode.png')).toBe(
      'MOUZ full allmode.png'
    );
    expect(parseLiquipediaTeamLogo('|name=Test\n|imagedark=Logo.svg\n|image=Test.png')).toBe(
      'Test.png'
    );
  });

  it('renders PGL broadcast per-map PNGs and post-series MVP cards across BO5, BO1, overtime, and fallback states', () => {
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

    const mockAssets = {
      ...createEmptyCs2ChartAssets(),
      teamLogos: {
        [series.teamA.id]: MOCK_SVG_DATA_URI,
        [series.teamB.id]: MOCK_SVG_DATA_URI,
      },
      mapImages: {
        dust2: `data:image/png;base64,${map1Png.toString('base64')}`,
      },
      mvpPortrait: `data:image/png;base64,${map1Png.toString('base64')}`,
    };

    const mvpPng = renderCs2SeriesMvpCardPng(series, mockAssets);
    expect(mvpPng).not.toBeNull();
    expect(mvpPng!.subarray(0, 8).equals(PNG_MAGIC)).toBe(true);
    expect(mvpPng!.length).toBeGreaterThan(10_000);

    // BO1 series and overtime (>24 rounds) map rendering
    const otRounds: Cs2RoundOutcome[] = Array.from({ length: 28 }, (_, i) => ({
      roundNumber: i + 1,
      winnerSide: i < 12 ? (i % 2 === 0 ? 'a' : 'b') : i < 24 ? (i % 2 === 0 ? 'b' : 'a') : i < 26 ? 'a' : 'b',
      teamSide: i < 12 ? 'ct' : i < 24 ? 't' : 'ct',
      method: i % 4 === 0 ? 'elim' : i % 4 === 1 ? 'defuse' : i % 4 === 2 ? 'bomb' : 'time',
    }));
    const bo1OtSeries: Cs2SeriesSummary = {
      ...series,
      bestOf: 1,
      teamA: { ...series.teamA, mapWins: 1, winner: true },
      teamB: { ...series.teamB, mapWins: 0, winner: false },
      maps: [{ ...series.maps[0]!, teamAScore: 15, teamBScore: 13, winnerSide: 'a', rounds: otRounds }],
      seriesMaps: [
        {
          mapNumber: 1,
          mapName: series.maps[0]!.mapName,
          pickedBySide: null,
          pickedByName: null,
          teamAScore: 15,
          teamBScore: 13,
          winnerSide: 'a',
          played: true,
        },
      ],
      mvp: series.mvp
        ? {
            ...series.mvp,
            teamId: series.teamA.id,
            teamCode: series.teamA.code,
            teamName: series.teamA.name,
            teamSide: 'a',
            avgKastPct: null,
            maps: [series.mvp.maps[0]!],
          }
        : null,
    };

    const bo1MapPng = renderCs2MapDataChartPng(bo1OtSeries, 1, mockAssets);
    expect(bo1MapPng.subarray(0, 8).equals(PNG_MAGIC)).toBe(true);
    expect(bo1MapPng.length).toBeGreaterThan(10_000);

    const bo1MvpPng = renderCs2SeriesMvpCardPng(bo1OtSeries);
    expect(bo1MvpPng).not.toBeNull();
    expect(bo1MvpPng!.subarray(0, 8).equals(PNG_MAGIC)).toBe(true);
    expect(bo1MvpPng!.length).toBeGreaterThan(10_000);

    // Empty players / rounds graceful fallback
    const sparseSeries: Cs2SeriesSummary = {
      ...series,
      maps: [{ ...series.maps[0]!, teamAPlayers: [], teamBPlayers: [], rounds: [] }],
      mvp: series.mvp ? { ...series.mvp, maps: [] } : null,
    };
    const sparseMapPng = renderCs2MapDataChartPng(sparseSeries, 1);
    expect(sparseMapPng.subarray(0, 8).equals(PNG_MAGIC)).toBe(true);
    const sparseMvpPng = renderCs2SeriesMvpCardPng(sparseSeries);
    expect(sparseMvpPng).not.toBeNull();
    expect(sparseMvpPng!.subarray(0, 8).equals(PNG_MAGIC)).toBe(true);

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
