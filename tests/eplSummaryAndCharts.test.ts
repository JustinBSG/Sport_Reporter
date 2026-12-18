import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { formatEplLivingCardEmbed } from '../src/core/spoilerFormatter.js';
import { renderEplMatchOverviewPng, renderEplMatchStatsPng } from '../src/core/eplCharts.js';
import { formatEplMatchStatsEmbed } from '../src/core/eplMatchFormatter.js';
import { parseEplMatchSummary } from '../src/providers/espn/eplSummary.js';

const FIXTURE_PATH = path.resolve(
  process.cwd(),
  'tests/fixtures/espn-epl-arsenal-bournemouth-20261213.json'
);

const PNG_MAGIC = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

describe('EPL Rich Summary Parser, Formatter & Premier League PNG Graphics (Arsenal vs Bournemouth)', () => {
  it('parses ESPN summary teams, 28 stats, formations, goals, and 0-90 momentum curve', () => {
    const raw = JSON.parse(fs.readFileSync(FIXTURE_PATH, 'utf8')) as unknown;
    const summary = parseEplMatchSummary(raw, '401878746');
    const card = parseEplMatchSummary(raw, '401878746', 'eng.1', true);
    const match = {
      tournamentName: 'EPL', homeName: summary.home.teamName, awayName: summary.away.teamName,
      scheduledStartUtc: summary.scheduledStartUtc,
    };
    expect(formatEplLivingCardEmbed(match, card, 'Final').toJSON())
      .toEqual(formatEplLivingCardEmbed(match, summary, 'Final').toJSON());

    expect(summary.home.teamName).toBe('Arsenal');
    expect(summary.away.teamName).toBe('AFC Bournemouth');
    expect(summary.home.score).toBe(4);
    expect(summary.away.score).toBe(1);
    expect(summary.home.halfTimeScore).toBe(1);
    expect(summary.away.halfTimeScore).toBe(1);
    expect(summary.completed).toBe(true);
    expect(summary.venue).toBe('Emirates Stadium');
    expect(summary.home.formation).toBe('4-2-3-1');
    expect(summary.away.formation).toBe('4-2-3-1');
    expect(summary.home.starters).toHaveLength(11);
    expect(summary.away.starters).toHaveLength(11);

    expect(summary.home.stats.possessionPct).toBeCloseTo(53.9, 1);
    expect(summary.away.stats.possessionPct).toBeCloseTo(46.1, 1);
    expect(summary.home.stats.totalShots).toBe(13);
    expect(summary.home.stats.shotsOnTarget).toBe(8);
    expect(summary.away.stats.totalShots).toBe(18);
    expect(summary.home.stats.passPct).toBe(85);
    expect(summary.away.stats.clearances).toBe(37);

    const goals = summary.keyEvents.filter((e) => e.kind === 'goal');
    expect(goals.length).toBeGreaterThanOrEqual(5);
    expect(goals[0]?.playerName).toBe('Kai Havertz');
    expect(goals[0]?.isPenalty).toBe(true);

    expect(summary.momentum.length).toBe(46);
    expect(summary.momentum.some((p) => p.value > 0)).toBe(true);
    expect(summary.momentum.some((p) => p.value < 0)).toBe(true);
  });

  it('formats match stats embed and renders valid dark-plum Overview & Stats PNG buffers', () => {
    const raw = JSON.parse(fs.readFileSync(FIXTURE_PATH, 'utf8')) as unknown;
    const summary = parseEplMatchSummary(raw, '401878746');

    const embed = formatEplMatchStatsEmbed(summary);
    const json = embed.toJSON();
    expect(json.title).toContain('Arsenal 4 - 1 AFC Bournemouth');
    expect(json.description).toContain('HT 1 - 1');
    expect(json.fields?.some((f) => f.name.includes('Arsenal Goals') && f.value.includes('Kai Havertz'))).toBe(true);

    const overviewPng = renderEplMatchOverviewPng(summary);
    const statsPng = renderEplMatchStatsPng(summary);

    expect(overviewPng.subarray(0, 8).equals(PNG_MAGIC)).toBe(true);
    expect(statsPng.subarray(0, 8).equals(PNG_MAGIC)).toBe(true);
    expect(overviewPng.length).toBeGreaterThan(20_000);
    expect(statsPng.length).toBeGreaterThan(15_000);
  });
});
