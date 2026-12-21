export type Cs2Region = 'europe' | 'americas' | 'asia';

export const CS2_MAJOR_CIRCUITS = [
  'major',
  'iem',
  'esl_pro_league',
  'blast',
  'pgl',
  'ewc',
  'starladder',
  'fissure',
] as const;

export type Cs2Circuit = (typeof CS2_MAJOR_CIRCUITS)[number];

export interface KnownCs2Team {
  canonicalId: string;
  code: string;
  displayName: string;
  region: Cs2Region;
  aliases: string[];
}

export const KNOWN_CS2_TEAMS: KnownCs2Team[] = [
  // Europe (24 teams)
  { canonicalId: 'mouz', code: 'MOUZ', displayName: 'MOUZ', region: 'europe', aliases: ['mouz', 'mousesports'] },
  { canonicalId: 'vitality', code: 'VIT', displayName: 'Vitality', region: 'europe', aliases: ['vit', 'vitality', 'team vitality'] },
  { canonicalId: 'spirit', code: 'TS', displayName: 'Spirit', region: 'europe', aliases: ['ts', 'spirit', 'team spirit'] },
  { canonicalId: 'navi', code: 'NAVI', displayName: 'Natus Vincere', region: 'europe', aliases: ['navi', "na'vi", 'natus vincere'] },
  { canonicalId: 'falcons', code: 'FLC', displayName: 'Falcons', region: 'europe', aliases: ['flc', 'falcons', 'team falcons'] },
  { canonicalId: 'aurora', code: 'AUR', displayName: 'Aurora', region: 'europe', aliases: ['aur', 'aurora', 'aurora gaming'] },
  { canonicalId: 'betboom', code: 'BB', displayName: 'BETBOOM', region: 'europe', aliases: ['bb', 'betboom', 'betboom team'] },
  { canonicalId: 'fut', code: 'FUT', displayName: 'FUT', region: 'europe', aliases: ['fut', 'fut esports'] },
  { canonicalId: 'g2', code: 'G2', displayName: 'G2', region: 'europe', aliases: ['g2', 'g2 esports', 'samurai'] },
  { canonicalId: 'nemiga', code: 'NEM', displayName: 'Nemiga', region: 'europe', aliases: ['nem', 'nemiga', 'nemiga gaming'] },
  { canonicalId: '1win', code: '1WIN', displayName: '1win', region: 'europe', aliases: ['1win', '1w'] },
  { canonicalId: 'nip', code: 'NIP', displayName: 'Ninjas in Pyjamas', region: 'europe', aliases: ['nip', 'ninjas in pyjamas'] },
  { canonicalId: 'parivision', code: 'PV', displayName: 'PARIVISION', region: 'europe', aliases: ['pv', 'parivision'] },
  { canonicalId: 'astralis', code: 'AST', displayName: 'Astralis', region: 'europe', aliases: ['ast', 'astralis'] },
  { canonicalId: '100t', code: '100T', displayName: '100 Thieves', region: 'europe', aliases: ['100t', '100 thieves', 'thieves'] },
  { canonicalId: 'big', code: 'BIG', displayName: 'BIG', region: 'europe', aliases: ['big', 'big clan'] },
  { canonicalId: 'fnatic', code: 'FNC', displayName: 'fnatic', region: 'europe', aliases: ['fnc', 'fnatic'] },
  { canonicalId: 'b8', code: 'B8', displayName: 'B8', region: 'europe', aliases: ['b8', 'b8 esports'] },
  { canonicalId: 'heroic', code: 'HERO', displayName: 'HEROIC', region: 'europe', aliases: ['hero', 'heroic'] },
  { canonicalId: 'ef', code: 'EF', displayName: 'Eternal Fire', region: 'europe', aliases: ['ef', 'eternal fire'] },
  { canonicalId: 'faze', code: 'FAZE', displayName: 'FaZe', region: 'europe', aliases: ['faze', 'faze clan'] },
  { canonicalId: 'vp', code: 'VP', displayName: 'Virtus.pro', region: 'europe', aliases: ['vp', 'virtus.pro', 'virtus pro'] },
  { canonicalId: 'gamerlegion', code: 'GL', displayName: 'GamerLegion', region: 'europe', aliases: ['gl', 'gamerlegion', 'gamer legion'] },
  { canonicalId: 'saw', code: 'SAW', displayName: 'SAW', region: 'europe', aliases: ['saw'] },

  // Americas (10 teams)
  { canonicalId: 'furia', code: 'FUR', displayName: 'FURIA', region: 'americas', aliases: ['fur', 'furia', 'furia esports'] },
  { canonicalId: 'legacy', code: 'LGC', displayName: 'Legacy', region: 'americas', aliases: ['lgc', 'legacy'] },
  { canonicalId: 'liquid', code: 'TL', displayName: 'Liquid', region: 'americas', aliases: ['tl', 'liquid', 'team liquid'] },
  { canonicalId: 'mibr', code: 'MIBR', displayName: 'MIBR', region: 'americas', aliases: ['mibr'] },
  { canonicalId: 'm80', code: 'M80', displayName: 'M80', region: 'americas', aliases: ['m80'] },
  { canonicalId: 'imperial', code: 'IMP', displayName: 'Imperial', region: 'americas', aliases: ['imp', 'imperial', 'imperial esports'] },
  { canonicalId: 'wildcard', code: 'WC', displayName: 'Wildcard', region: 'americas', aliases: ['wc', 'wildcard', 'wildcard gaming'] },
  { canonicalId: '9z', code: '9Z', displayName: '9z', region: 'americas', aliases: ['9z', '9z team'] },
  { canonicalId: 'complexity', code: 'COL', displayName: 'Complexity', region: 'americas', aliases: ['col', 'complexity', 'complexity gaming'] },
  { canonicalId: 'pain', code: 'PAIN', displayName: 'paiN', region: 'americas', aliases: ['pain', 'pain gaming'] },

  // Asia / Oceania (6 teams)
  { canonicalId: 'mongolz', code: 'MGLZ', displayName: 'The MongolZ', region: 'asia', aliases: ['mglz', 'the mongolz', 'mongolz'] },
  { canonicalId: 'flyquest', code: 'FQ', displayName: 'FlyQuest', region: 'asia', aliases: ['fq', 'flyquest', 'fly quest'] },
  { canonicalId: 'lynnvision', code: 'LVG', displayName: 'Lynn Vision', region: 'asia', aliases: ['lvg', 'lynn vision', 'lynn vision gaming'] },
  { canonicalId: 'bcgame', code: 'BCG', displayName: 'BC.Game', region: 'asia', aliases: ['bcg', 'bc.game', 'bc game', 'bc.game esports'] },
  { canonicalId: 'tyloo', code: 'TYL', displayName: 'TYLOO', region: 'asia', aliases: ['tyl', 'tyloo', 'tyloo gaming'] },
  { canonicalId: 'chinggis', code: 'CW', displayName: 'Chinggis Warriors', region: 'asia', aliases: ['cw', 'chinggis', 'chinggis warriors'] },
];

export function classifyCs2Circuit(tournamentName: string): Cs2Circuit | 'other' {
  const lower = tournamentName.toLowerCase();
  if (/\bmajor\b/.test(lower)) return 'major';
  if (/\b(iem|intel extreme masters)\b/.test(lower)) return 'iem';
  if (/\b(esl pro league|\bepl\b)\b/.test(lower)) return 'esl_pro_league';
  if (/\bblast\b/.test(lower)) return 'blast';
  if (/\bpgl\b/.test(lower)) return 'pgl';
  if (/\b(ewc|esports world cup)\b/.test(lower)) return 'ewc';
  if (/\b(starladder|starseries)\b/.test(lower)) return 'starladder';
  if (/\bfissure\b/.test(lower)) return 'fissure';
  return 'other';
}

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
