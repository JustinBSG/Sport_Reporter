export type Cs2Region = 'europe' | 'americas' | 'asia';

export interface KnownCs2Team {
  canonicalId: string;
  code: string;
  displayName: string;
  region: Cs2Region;
  aliases: string[];
}

export const KNOWN_CS2_TEAMS: KnownCs2Team[] = [
  // Flagship Tier-1 CS2 teams (12) — expanded to 40 in multi-circuit feature
  { canonicalId: 'mouz', code: 'MOUZ', displayName: 'MOUZ', region: 'europe', aliases: ['mouz', 'mousesports'] },
  { canonicalId: 'furia', code: 'FUR', displayName: 'FURIA', region: 'americas', aliases: ['furia', 'fur', 'furia esports'] },
  { canonicalId: 'vitality', code: 'VIT', displayName: 'Vitality', region: 'europe', aliases: ['vit', 'vitality', 'team vitality'] },
  { canonicalId: 'spirit', code: 'TS', displayName: 'Spirit', region: 'europe', aliases: ['spirit', 'team spirit'] },
  { canonicalId: 'navi', code: 'NAVI', displayName: 'Natus Vincere', region: 'europe', aliases: ['navi', 'na\'vi', 'natus vincere'] },
  { canonicalId: 'falcons', code: 'FLC', displayName: 'Falcons', region: 'europe', aliases: ['falcons', 'team falcons', 'flc'] },
  { canonicalId: 'mongolz', code: 'MGLZ', displayName: 'The MongolZ', region: 'asia', aliases: ['the mongolz', 'mongolz', 'mglz'] },
  { canonicalId: 'g2', code: 'G2', displayName: 'G2', region: 'europe', aliases: ['g2', 'g2 esports', 'samurai'] },
  { canonicalId: 'faze', code: 'FAZE', displayName: 'FaZe', region: 'europe', aliases: ['faze', 'faze clan'] },
  { canonicalId: 'liquid', code: 'TL', displayName: 'Liquid', region: 'americas', aliases: ['tl', 'liquid', 'team liquid'] },
  { canonicalId: 'astralis', code: 'AST', displayName: 'Astralis', region: 'europe', aliases: ['ast', 'astralis'] },
  { canonicalId: 'heroic', code: 'HERO', displayName: 'HEROIC', region: 'europe', aliases: ['heroic', 'hero'] },
];

function normalizeKey(value: string): string {
  return value
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]/g, '');
}

const byCanonicalId = new Map<string, KnownCs2Team>();
const byNormalizedAlias = new Map<string, KnownCs2Team>();

for (const team of KNOWN_CS2_TEAMS) {
  byCanonicalId.set(team.canonicalId, team);
  for (const key of [team.canonicalId, team.code, team.displayName, ...team.aliases]) {
    const norm = normalizeKey(key);
    if (norm && !byNormalizedAlias.has(norm)) {
      byNormalizedAlias.set(norm, team);
    }
  }
}

export function resolveCs2Team(input: string): KnownCs2Team | undefined {
  const trimmed = input.trim();
  if (!trimmed) {
    return undefined;
  }
  return byCanonicalId.get(trimmed.toLowerCase()) ?? byNormalizedAlias.get(normalizeKey(trimmed));
}

export function canonicalizeCs2TeamId(input: string): string {
  const known = resolveCs2Team(input);
  if (known) {
    return known.canonicalId;
  }
  return normalizeKey(input) || input.toLowerCase().trim();
}

export function getCs2TeamCode(input: string): string {
  const known = resolveCs2Team(input);
  if (known) {
    return known.code;
  }
  const cleaned = input.replace(/[^A-Za-z0-9]/g, '').toUpperCase();
  return cleaned.slice(0, 4) || 'TBD';
}

const SIX_HOURS_MS = 6 * 60 * 60 * 1000;

export function buildCs2DedupKey(
  teamA: string,
  teamB: string,
  scheduledStartUtc: string
): string {
  const a = canonicalizeCs2TeamId(teamA);
  const b = canonicalizeCs2TeamId(teamB);
  const sorted = [a, b].sort();
  const ms = Date.parse(scheduledStartUtc);
  const bucket = Number.isNaN(ms) ? 'unknown' : String(Math.floor(ms / SIX_HOURS_MS));
  return `cs2:${sorted[0]}_vs_${sorted[1]}:${bucket}`;
}
