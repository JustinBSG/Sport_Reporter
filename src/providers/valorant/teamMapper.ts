export interface ValorantTeamAlias {
  canonicalId: string;
  displayName: string;
  code: string;
  region: 'americas' | 'emea' | 'pacific' | 'cn';
  riotTeamId: string;
  vlrTeamId?: number;
  aliases: string[];
}

export const KNOWN_VALORANT_TEAMS: ValorantTeamAlias[] = [
  // VCT Americas (Flagship 3)
  {
    canonicalId: '100t',
    displayName: '100 Thieves',
    code: '100T',
    region: 'americas',
    riotTeamId: '105748037960121143',
    vlrTeamId: 120,
    aliases: ['100t', '100', '100 thieves', 'thieves'],
  },
  {
    canonicalId: 'sen',
    displayName: 'Sentinels',
    code: 'SEN',
    region: 'americas',
    riotTeamId: '105665869861005803',
    vlrTeamId: 2,
    aliases: ['sen', 'sentinels'],
  },
  {
    canonicalId: 'lev',
    displayName: 'Leviatán Esports',
    code: 'LEV',
    region: 'americas',
    riotTeamId: '105788004225594471',
    vlrTeamId: 2359,
    aliases: ['lev', 'leviatan', 'leviatán', 'leviatan esports', 'leviatán esports'],
  },

  // VCT EMEA (Flagship 3)
  {
    canonicalId: 'fnc',
    displayName: 'FNATIC',
    code: 'FNC',
    region: 'emea',
    riotTeamId: '105680972836508184',
    vlrTeamId: 2593,
    aliases: ['fnc', 'fnatic'],
  },
  {
    canonicalId: 'th',
    displayName: 'Team Heretics',
    code: 'TH',
    region: 'emea',
    riotTeamId: '105751765959424656',
    vlrTeamId: 1001,
    aliases: ['th', 'heretics', 'team heretics'],
  },
  {
    canonicalId: 'vit',
    displayName: 'Team Vitality',
    code: 'VIT',
    region: 'emea',
    riotTeamId: '106013381894847385',
    vlrTeamId: 2059,
    aliases: ['vit', 'vitality', 'team vitality'],
  },

  // VCT Pacific (Flagship 3)
  {
    canonicalId: 'prx',
    displayName: 'Paper Rex',
    code: 'PRX',
    region: 'pacific',
    riotTeamId: '105795137629057449',
    vlrTeamId: 624,
    aliases: ['prx', 'paper rex'],
  },
  {
    canonicalId: 't1',
    displayName: 'T1',
    code: 'T1',
    region: 'pacific',
    riotTeamId: '105827039633208481',
    vlrTeamId: 14,
    aliases: ['t1'],
  },
  {
    canonicalId: 'geng',
    displayName: 'Gen.G',
    code: 'GEN',
    region: 'pacific',
    riotTeamId: '105665378258561492',
    vlrTeamId: 17,
    aliases: ['gen', 'geng', 'gen.g', 'gen.g esports'],
  },

  // VCT CN (Flagship 3)
  {
    canonicalId: 'edg',
    displayName: 'EDWARD Gaming',
    code: 'EDG',
    region: 'cn',
    riotTeamId: '108696151689107350',
    vlrTeamId: 1120,
    aliases: ['edg', 'edward gaming', 'edward'],
  },
  {
    canonicalId: 'blg',
    displayName: 'Bilibili Gaming',
    code: 'BLG',
    region: 'cn',
    riotTeamId: '110773882819766782',
    vlrTeamId: 12010,
    aliases: ['blg', 'bilibili', 'bilibili gaming'],
  },
  {
    canonicalId: 'fpx',
    displayName: 'FunPlus Phoenix',
    code: 'FPX',
    region: 'cn',
    riotTeamId: '105680908693496715',
    vlrTeamId: 11328,
    aliases: ['fpx', 'funplus', 'funplus phoenix'],
  },
];

function normalizeKey(value: string): string {
  return value
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]/g, '');
}

const byCanonicalId = new Map<string, ValorantTeamAlias>();
const byRiotId = new Map<string, ValorantTeamAlias>();
const byNormalizedAlias = new Map<string, ValorantTeamAlias>();

for (const team of KNOWN_VALORANT_TEAMS) {
  byCanonicalId.set(team.canonicalId, team);
  byRiotId.set(team.riotTeamId, team);
  for (const key of [team.canonicalId, team.code, team.displayName, ...team.aliases]) {
    const norm = normalizeKey(key);
    if (norm && !byNormalizedAlias.has(norm)) {
      byNormalizedAlias.set(norm, team);
    }
  }
}

export function resolveValorantTeam(input: string): ValorantTeamAlias | undefined {
  const trimmed = input.trim();
  if (!trimmed) {
    return undefined;
  }
  return (
    byRiotId.get(trimmed) ??
    byCanonicalId.get(trimmed.toLowerCase()) ??
    byNormalizedAlias.get(normalizeKey(trimmed))
  );
}

export function canonicalizeValorantTeamId(input: string): string {
  const known = resolveValorantTeam(input);
  if (known) {
    return known.canonicalId;
  }
  return normalizeKey(input) || input.toLowerCase().trim();
}

export function getVlrTeamId(input: string): number | undefined {
  return resolveValorantTeam(input)?.vlrTeamId;
}

export function isKnownValorantTeam(input: string): boolean {
  return resolveValorantTeam(input) !== undefined;
}

const SIX_HOURS_MS = 6 * 60 * 60 * 1000;

export function buildValorantDedupKey(
  teamAId: string,
  teamBId: string,
  scheduledStartUtc: string
): string {
  const a = canonicalizeValorantTeamId(teamAId);
  const b = canonicalizeValorantTeamId(teamBId);
  const sorted = [a, b].sort();
  const ms = Date.parse(scheduledStartUtc);
  const bucket = Number.isNaN(ms) ? 'unknown' : String(Math.floor(ms / SIX_HOURS_MS));
  return `valorant:${sorted[0]}_vs_${sorted[1]}:${bucket}`;
}
