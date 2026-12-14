const CODE_TO_CANONICAL_ID: Record<string, string> = {
  T1: 't1',
  GEN: 'geng',
  HLE: 'hle',
  DK: 'dk',
  KT: 'kt',
  BFX: 'bfx',
  FOX: 'bfx',
  NS: 'ns',
  KRX: 'drx',
  DRX: 'drx',
  DNS: 'dnf',
  DNF: 'dnf',
  KDF: 'dnf',
  BRO: 'bro',
  BLG: 'blg',
  G2: 'g2',
};

const NAME_TO_CANONICAL_ID: Record<string, string> = {
  t1: 't1',
  'sk telecom t1': 't1',
  'gen.g': 'geng',
  'gen.g esports': 'geng',
  geng: 'geng',
  'hanwha life esports': 'hle',
  'dplus kia': 'dk',
  'dwg kia': 'dk',
  'kt rolster': 'kt',
  'bnk fearx': 'bfx',
  fearx: 'bfx',
  'nongshim redforce': 'ns',
  drx: 'drx',
  'kiwoom drx': 'drx',
  'dn soopers': 'dnf',
  'dn freecs': 'dnf',
  'kwangdong freecs': 'dnf',
  'hanjin brion': 'bro',
  'oksavingsbank brion': 'bro',
  brion: 'bro',
  'bilibili gaming': 'blg',
  blg: 'blg',
  'g2 esports': 'g2',
  g2: 'g2',
};

const CANONICAL_TO_RIOT_SLUG: Record<string, string> = {
  t1: 't1',
  geng: 'gen-g',
  hle: 'hanwha-life-esports',
  dk: 'dplus-kia',
  kt: 'kt-rolster',
  bfx: 'bnk-fearx',
  ns: 'nongshim-redforce',
  drx: 'drx',
  dnf: 'dn-soopers',
  bro: 'brion',
  blg: 'bilibili-gaming',
  g2: 'g2-esports',
};

const CANONICAL_TO_LEAGUEPEDIA_NAMES: Record<string, readonly string[]> = {
  t1: ['T1'],
  geng: ['Gen.G', 'Gen.G Esports'],
  hle: ['Hanwha Life Esports'],
  dk: ['Dplus KIA'],
  kt: ['KT Rolster'],
  bfx: ['BNK FEARX', 'FEARX'],
  ns: ['Nongshim RedForce'],
  drx: ['DRX'],
  dnf: ['DN SOOPers', 'DN Freecs', 'Kwangdong Freecs'],
  bro: ['BRION', 'OKSavingsBank BRION', 'Hanjin BRION'],
  blg: ['Bilibili Gaming'],
  g2: ['G2 Esports'],
};

const LCK_CANONICAL_IDS = [
  't1',
  'geng',
  'hle',
  'dk',
  'kt',
  'bfx',
  'ns',
  'drx',
  'dnf',
  'bro',
] as const;

export const LCK_LEAGUEPEDIA_TEAM_NAMES: readonly string[] = LCK_CANONICAL_IDS.flatMap(
  (id) => CANONICAL_TO_LEAGUEPEDIA_NAMES[id] ?? []
);

export function resolveLolTeamId(code: string, name: string): string {
  const codeKey = code.trim().toUpperCase();
  if (codeKey && CODE_TO_CANONICAL_ID[codeKey]) {
    return CODE_TO_CANONICAL_ID[codeKey]!;
  }

  const nameKey = name.trim().toLowerCase();
  if (nameKey && NAME_TO_CANONICAL_ID[nameKey]) {
    return NAME_TO_CANONICAL_ID[nameKey]!;
  }

  if (codeKey) {
    return codeKey.toLowerCase();
  }

  return nameKey.replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'unknown';
}

export function getRiotTeamSlug(canonicalTeamId: string): string {
  const key = canonicalTeamId.trim().toLowerCase();
  return CANONICAL_TO_RIOT_SLUG[key] ?? key;
}

export function getLeaguepediaTeamNames(canonicalTeamId: string): string[] {
  const key = canonicalTeamId.trim().toLowerCase();
  const mapped = CANONICAL_TO_LEAGUEPEDIA_NAMES[key];
  return mapped ? [...mapped] : [canonicalTeamId];
}

export function buildLolDedupKey(
  homeTeamId: string,
  awayTeamId: string,
  scheduledStartUtc: string
): string {
  const [first, second] = [homeTeamId, awayTeamId].sort((a, b) => a.localeCompare(b));
  const ms = Date.parse(scheduledStartUtc);
  const bucket = Number.isNaN(ms) ? '0' : String(Math.floor(ms / (6 * 60 * 60 * 1000)));
  return `lol:${first}_vs_${second}:${bucket}`;
}
