import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { formatNbaLivingCardEmbed } from '../src/core/spoilerFormatter.js';
import { formatNbaBoxScoreEmbed } from '../src/core/nbaBoxScoreFormatter.js';
import {
  renderNbaComparisonChartPng,
  renderNbaLeadChartPng,
  renderNbaShotChartPng,
} from '../src/core/nbaCharts.js';
import {
  parseNbaGameSummary,
  summarizeShotZones,
} from '../src/providers/espn/nbaSummary.js';

const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');

function readFixture(name: string): unknown {
  return JSON.parse(fs.readFileSync(path.join(FIXTURES_DIR, name), 'utf8')) as unknown;
}

const PNG_MAGIC = Buffer.from([0x89, 0x50, 0x4e, 0x47]);

describe('NBA rich summary parser, box score formatter, and SVG-to-PNG charts (Dec 15, 2026 LAL vs NOP)', () => {
  it('parses linescores, team splits, player stats, officials, shots without free throws, and lead timeline', () => {
    const raw = readFixture('espn-nba-lakers-pelicans-20261215.json');
    const summary = parseNbaGameSummary(raw, '401910114');
    const card = parseNbaGameSummary(raw, '401910114', true);
    const match = {
      tournamentName: 'NBA', homeName: summary.home.teamName, awayName: summary.away.teamName,
      scheduledStartUtc: summary.scheduledStartUtc,
    };
    expect(formatNbaLivingCardEmbed(match, card, 'Final').toJSON())
      .toEqual(formatNbaLivingCardEmbed(match, summary, 'Final').toJSON());

    expect(summary.eventId).toBe('401910114');
    expect(summary.completed).toBe(true);
    expect(summary.home.teamName).toBe('Los Angeles Lakers');
    expect(summary.home.score).toBe(111);
    expect(summary.home.linescores).toEqual([28, 29, 22, 32]);
    expect(summary.away.teamName).toBe('New Orleans Pelicans');
    expect(summary.away.score).toBe(103);
    expect(summary.away.linescores).toEqual([30, 25, 26, 22]);
    expect(summary.officials).toEqual(['Brett Nansel', 'Ray Acosta', 'John Butler']);

    // Shots exclude free throws & beyond-half-court heaves and include negative-y baseline corner 3s
    const lalShots = summary.shots.filter((s) => s.teamId === summary.home.teamId);
    const nopShots = summary.shots.filter((s) => s.teamId === summary.away.teamId);
    expect(lalShots).toHaveLength(84);
    expect(lalShots.filter((s) => s.made)).toHaveLength(43);
    expect(lalShots.filter((s) => s.pointsAttempted === 3)).toHaveLength(38);
    expect(lalShots.filter((s) => s.pointsAttempted === 3 && s.made)).toHaveLength(12);
    expect(nopShots).toHaveLength(87);
    expect(nopShots.filter((s) => s.made)).toHaveLength(39);
    expect(nopShots.filter((s) => s.pointsAttempted === 3)).toHaveLength(27);
    expect(nopShots.filter((s) => s.pointsAttempted === 3 && s.made)).toHaveLength(8);
    expect(summary.shots.every((s) => s.pointsAttempted === 2 || s.pointsAttempted === 3)).toBe(true);
    expect(summary.shots.some((s) => /free throw/i.test(s.description))).toBe(false);

    const zones = summarizeShotZones(summary.shots);
    expect(zones.paint.attempts).toBeGreaterThan(0);
    expect(zones.above_break_3.attempts).toBeGreaterThan(0);

    // Lead timeline starts 0 and finishes +8 (111 - 103)
    expect(summary.leadTimeline[0]?.diff).toBe(0);
    expect(summary.leadTimeline[summary.leadTimeline.length - 1]?.diff).toBe(8);
  });

  it('renders valid PNG buffers for team shot chart, player-filtered shot chart, lead chart, and comparison chart', () => {
    const raw = readFixture('espn-nba-lakers-pelicans-20261215.json');
    const summary = parseNbaGameSummary(raw, '401910114');

    const teamShotPng = renderNbaShotChartPng(summary);
    const reavesShotPng = renderNbaShotChartPng(summary, { playerName: 'Austin Reaves' });
    const leadPng = renderNbaLeadChartPng(summary);
    const compPng = renderNbaComparisonChartPng(summary);

    for (const buf of [teamShotPng, reavesShotPng, leadPng, compPng]) {
      expect(buf.subarray(0, 4).equals(PNG_MAGIC)).toBe(true);
      expect(buf.length).toBeGreaterThan(15_000);
    }

    const embed = formatNbaBoxScoreEmbed(summary).toJSON();
    expect(embed.title).toContain('New Orleans Pelicans 103 - 111 Los Angeles Lakers');
    expect(embed.description).toContain('LAL');
    expect(embed.description).toContain('NO');
    const fields = embed.fields ?? [];
    for (const f of fields) {
      expect(f.value.length).toBeLessThanOrEqual(1024);
    }
    const fieldMap = new Map(fields.map((f) => [f.name, f.value]));
    expect(fieldMap.get('Game Officials')).toBe('Brett Nansel, Ray Acosta, John Butler');

    expect(summary.home.players).toHaveLength(14);
    expect(summary.away.players).toHaveLength(12);
    const lalBox = fieldMap.get('Los Angeles Lakers Box Score') ?? '';
    const nopBox = fieldMap.get('New Orleans Pelicans Box Score') ?? '';
    for (const p of summary.home.players) {
      expect(lalBox).toContain(p.shortName.slice(0, 15));
    }
    for (const p of summary.away.players) {
      expect(nopBox).toContain(p.shortName.slice(0, 15));
    }
    expect(lalBox).toContain('K. Looney');
    expect(lalBox).toContain('DNP');
    expect(nopBox).toContain('D. Jordan');
    expect(nopBox).toContain('T. Mann');
    expect(nopBox).toContain('DNP');
  });
});
