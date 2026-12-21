import { describe, expect, it } from 'vitest';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import {
  buildCs2DedupKey,
  canonicalizeCs2TeamId,
  classifyCs2Circuit,
  CS2_MAJOR_CIRCUITS,
  KNOWN_CS2_TEAMS,
} from '../src/providers/cs2/teamMapper.js';

describe('Multi-circuit CS2 expansion (Europe, Americas, Asia/Oceania)', () => {
  it('seeds all 40 global CS2 teams (24 EU, 10 AM, 6 AS/OC) and 176 catalog entries total', () => {
    expect(DEFAULT_TEAM_CATALOG).toHaveLength(176);
    const cs2Catalog = DEFAULT_TEAM_CATALOG.filter((t) => t.leagueCode === 'cs2');
    expect(cs2Catalog).toHaveLength(40);

    const byRegion = {
      europe: KNOWN_CS2_TEAMS.filter((t) => t.region === 'europe'),
      americas: KNOWN_CS2_TEAMS.filter((t) => t.region === 'americas'),
      asia: KNOWN_CS2_TEAMS.filter((t) => t.region === 'asia'),
    };
    expect(byRegion.europe).toHaveLength(24);
    expect(byRegion.americas).toHaveLength(10);
    expect(byRegion.asia).toHaveLength(6);

    const uniqueIds = new Set(cs2Catalog.map((t) => t.externalTeamId));
    expect(uniqueIds.size).toBe(40);
  });

  it('resolves cross-region aliases and builds symmetric dedup keys across feeds', () => {
    expect(canonicalizeCs2TeamId('NAVI')).toBe('navi');
    expect(canonicalizeCs2TeamId('Natus Vincere')).toBe('navi');
    expect(canonicalizeCs2TeamId('VP')).toBe('vp');
    expect(canonicalizeCs2TeamId('Virtus.pro')).toBe('vp');
    expect(canonicalizeCs2TeamId('NiP')).toBe('nip');
    expect(canonicalizeCs2TeamId('BC.Game')).toBe('bcgame');
    expect(canonicalizeCs2TeamId('LVG')).toBe('lynnvision');
    expect(canonicalizeCs2TeamId('100T')).toBe('100t');
    expect(canonicalizeCs2TeamId('MongolZ')).toBe('mongolz');
    expect(canonicalizeCs2TeamId('FQ')).toBe('flyquest');
    expect(canonicalizeCs2TeamId('COL')).toBe('complexity');
    expect(canonicalizeCs2TeamId('BB')).toBe('betboom');

    const k1 = buildCs2DedupKey('NAVI', 'FURIA Esports', '2026-12-13T10:45:00Z');
    const k2 = buildCs2DedupKey('FUR', 'Natus Vincere', '2026-12-13T11:30:00Z');
    expect(k1).toBe(k2);
  });

  it('classifies all 8 major CS2 tournament circuits', () => {
    expect(CS2_MAJOR_CIRCUITS).toEqual([
      'major',
      'iem',
      'esl_pro_league',
      'blast',
      'pgl',
      'ewc',
      'starladder',
      'fissure',
    ]);
    expect(classifyCs2Circuit('PGL Major Singapore 2026')).toBe('major');
    expect(classifyCs2Circuit('IEM Cologne 2026')).toBe('iem');
    expect(classifyCs2Circuit('ESL Pro League Season 24')).toBe('esl_pro_league');
    expect(classifyCs2Circuit('BLAST Rivals 2026 Season 2')).toBe('blast');
    expect(classifyCs2Circuit('PGL Astana 2026')).toBe('pgl');
    expect(classifyCs2Circuit('Esports World Cup 2026')).toBe('ewc');
    expect(classifyCs2Circuit('StarLadder StarSeries Fall 2026')).toBe('starladder');
    expect(classifyCs2Circuit('FISSURE Playground 5')).toBe('fissure');
    expect(classifyCs2Circuit('Regional Open Cup')).toBe('other');
  });
});
