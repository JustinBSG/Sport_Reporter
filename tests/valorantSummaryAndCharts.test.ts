import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  renderValorantMapDataChartPng,
  renderValorantMapMvpCardPng,
  renderValorantMapStatsChartPng,
  renderValorantSeriesMvpCardPng,
} from '../src/core/valorantCharts.js';
import { formatValorantSeriesStatsEmbed } from '../src/core/valorantSeriesFormatter.js';
import {
  applyVlrAdvancedStats,
  fetchValorantSeriesSummary,
  parseVlrEconomyHtml,
  parseVlrMatchHtml,
  parseVlrPerformanceHtml,
  parseVlrPlayerPortraitUrl,
} from '../src/providers/valorant/valorantSeriesSummary.js';

const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');
const PNG_MAGIC = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

describe('Valorant VLR/Riot series summary, PNG charts, and embed formatter', () => {
  it('parses VLR match HTML maps, half splits, round timeline, player ACS/ADR/KDA/Agents, and renders VCT broadcast PNGs', () => {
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
    expect(map1.teamStats.teamAFirstKills).toBe(11);
    expect(map1.teamStats.teamBFirstKills).toBe(7);

    // Post-series MVP populated for winning team with extended fields
    expect(series.mvp).not.toBeNull();
    expect(series.mvp?.teamId).toBe(series.teamA.id);
    expect(series.mvp?.maps.length).toBe(series.maps.length);
    expect(series.mvp?.avgHsPct).not.toBeNull();
    expect(series.mvp?.avgKastPct).not.toBeNull();
    expect(series.mvp?.primaryAgent.length).toBeGreaterThan(0);
    expect(series.mvp?.vlrProfilePath).toMatch(/^\/player\/\d+\//);

    const map1StatsPng = renderValorantMapStatsChartPng(series, 1);
    expect(map1StatsPng.subarray(0, 8)).toEqual(PNG_MAGIC);
    expect(map1StatsPng.length).toBeGreaterThan(10_000);

    const map1PlayersPng = renderValorantMapDataChartPng(series, 1);
    expect(map1PlayersPng.subarray(0, 8)).toEqual(PNG_MAGIC);
    expect(map1PlayersPng.length).toBeGreaterThan(10_000);

    const map1MvpPng = renderValorantMapMvpCardPng(series, 1);
    expect(map1MvpPng).not.toBeNull();
    expect(map1MvpPng!.subarray(0, 8)).toEqual(PNG_MAGIC);
    expect(map1MvpPng!.length).toBeGreaterThan(10_000);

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

  it('parses VLR economy thrifties, performance clutches/plants/defuses, and player portraits offline', () => {
    const html = fs.readFileSync(
      path.join(FIXTURES_DIR, 'valorant-vlr-100t-fnc-2026.html'),
      'utf8'
    );
    const series = parseVlrMatchHtml(html, { matchId: 'vlr:803557' });
    const map1 = series.maps[0]!;

    const econHtml = `
      <div class="vm-stats-game" data-game-id="${map1.gameId}">
        <div class="vlr-rounds-row-col">
          <div class="ecc-c mod-t1" title="4.0k"><div class="ecc-sq mod-bp mod-win mod-t"></div></div>
          <div class="ecc-c mod-t2" title="20.0k"><div class="ecc-sq mod-bp"></div></div>
        </div>
        <div class="vlr-rounds-row-col">
          <div class="ecc-c mod-t1" title="7.5k"><div class="ecc-sq mod-b1 mod-win mod-t"></div></div>
          <div class="ecc-c mod-t2" title="23.0k"><div class="ecc-sq mod-b3"></div></div>
        </div>
        <div class="vlr-rounds-row-col">
          <div class="ecc-c mod-t1" title="18.0k"><div class="ecc-sq mod-b3"></div></div>
          <div class="ecc-c mod-t2" title="5.0k"><div class="ecc-sq mod-b1 mod-win mod-ct"></div></div>
        </div>
      </div>
    `;
    const econMap = parseVlrEconomyHtml(econHtml);
    expect(econMap.get(map1.gameId)).toEqual({ teamAThrifties: 1, teamBThrifties: 1 });

    // Non-economy overview HTML yields empty map
    expect(parseVlrEconomyHtml(html).size).toBe(0);

    const perfHtml = `
      <div class="vm-stats-game" data-game-id="${map1.gameId}">
        <table class="wf-table-inset mod-adv-stats">
          <tr><th></th><th></th><th>2K</th><th>1v1</th><th>1v2</th><th>PL</th><th>DE</th></tr>
          <tr>
            <td><div class="team"><div>Asuna <div class="team-tag ge-text-faded">100T</div></div></div></td>
            <td></td><td><div class="stats-sq">2</div></td>
            <td><div class="stats-sq">1</div></td>
            <td><div class="stats-sq"></div></td>
            <td><div class="stats-sq">6</div></td>
            <td><div class="stats-sq">1</div></td>
          </tr>
          <tr>
            <td><div class="team"><div>marteen <div class="team-tag ge-text-faded">FNC</div></div></div></td>
            <td></td><td></td>
            <td><div class="stats-sq">1</div></td>
            <td><div class="stats-sq">2</div></td>
            <td><div class="stats-sq">4</div></td>
            <td><div class="stats-sq">2</div></td>
          </tr>
        </table>
      </div>
    `;
    const perfMap = parseVlrPerformanceHtml(perfHtml);
    expect(perfMap.get(map1.gameId)?.get('asuna')).toEqual({ clutches: 1, plants: 6, defuses: 1 });
    expect(perfMap.get(map1.gameId)?.get('marteen')).toEqual({ clutches: 3, plants: 4, defuses: 2 });

    applyVlrAdvancedStats(series, perfMap, econMap);
    expect(map1.teamStats.teamAThrifties).toBe(1);
    expect(map1.teamStats.teamBThrifties).toBe(1);
    expect(map1.teamStats.teamAClutches).toBe(1);
    expect(map1.teamStats.teamBClutches).toBe(3);
    expect(map1.teamStats.teamAPlants).toBe(6);
    expect(map1.teamStats.teamBPlants).toBe(4);
    // Map 1 has 3 defuses by B and 3 defuses by A in round timeline
    expect(map1.teamStats.teamAPostPlantWins).toBe(3);
    expect(map1.teamStats.teamBPostPlantWins).toBe(1);

    expect(
      parseVlrPlayerPortraitUrl('<div class="wf-avatar mod-player"><img src="//owcdn.net/img/69704e38872a4.png"></div>')
    ).toBe('https://owcdn.net/img/69704e38872a4.png');
    expect(
      parseVlrPlayerPortraitUrl('<div class="wf-avatar mod-player"><img src="/img/base/ph/sil.png"></div>')
    ).toBeNull();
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
});
