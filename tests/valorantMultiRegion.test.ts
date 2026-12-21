import { describe, expect, it } from 'vitest';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { OFFICIAL_VALORANT_LEAGUE_SLUGS } from '../src/providers/valorant/riotProvider.js';
import {
  buildValorantDedupKey,
  canonicalizeValorantTeamId,
  KNOWN_VALORANT_TEAMS,
  resolveValorantTeam,
} from '../src/providers/valorant/teamMapper.js';

describe('Multi-region VCT Valorant expansion (Americas, EMEA, Pacific, CN)', () => {
  it('seeds all 48 partnered VCT teams (12 per region) and at least 136 catalog entries total', () => {
    expect(DEFAULT_TEAM_CATALOG.length).toBeGreaterThanOrEqual(136);
    const valCatalog = DEFAULT_TEAM_CATALOG.filter((t) => t.leagueCode === 'valorant');
    expect(valCatalog).toHaveLength(48);

    const byRegion = {
      americas: KNOWN_VALORANT_TEAMS.filter((t) => t.region === 'americas'),
      emea: KNOWN_VALORANT_TEAMS.filter((t) => t.region === 'emea'),
      pacific: KNOWN_VALORANT_TEAMS.filter((t) => t.region === 'pacific'),
      cn: KNOWN_VALORANT_TEAMS.filter((t) => t.region === 'cn'),
    };
    expect(byRegion.americas).toHaveLength(12);
    expect(byRegion.emea).toHaveLength(12);
    expect(byRegion.pacific).toHaveLength(12);
    expect(byRegion.cn).toHaveLength(12);

    const uniqueIds = new Set(valCatalog.map((t) => t.externalTeamId));
    expect(uniqueIds.size).toBe(48);
  });

  it('resolves cross-region aliases, Riot team IDs, rebrands, and builds symmetric dedup keys', () => {
    expect(canonicalizeValorantTeamId('100T')).toBe('100t');
    expect(canonicalizeValorantTeamId('KRX')).toBe('drx');
    expect(canonicalizeValorantTeamId('KIWOOM DRX')).toBe('drx');
    expect(canonicalizeValorantTeamId('KRÜ Visa')).toBe('kru');
    expect(canonicalizeValorantTeamId('FNC')).toBe('fnc');
    expect(canonicalizeValorantTeamId('EDG')).toBe('edg');
    expect(canonicalizeValorantTeamId('PRX')).toBe('prx');
    expect(canonicalizeValorantTeamId('2G')).toBe('2g');
    expect(canonicalizeValorantTeamId('XLG')).toBe('xlg');
    expect(resolveValorantTeam('105795137629057449')?.canonicalId).toBe('prx');

    const k1 = buildValorantDedupKey('PRX', 'Leviatán Esports', '2026-06-20T13:00:00Z');
    const k2 = buildValorantDedupKey('105788004225594471', 'Paper Rex', '2026-06-20T14:30:00Z');
    expect(k1).toBe(k2);
  });

  it('discovers all 6 official VCT regional and international Riot league slugs', () => {
    expect(OFFICIAL_VALORANT_LEAGUE_SLUGS).toEqual([
      'vct_americas',
      'vct_emea',
      'vct_pacific',
      'vct_china',
      'vct_masters',
      'champions',
    ]);
  });
});
