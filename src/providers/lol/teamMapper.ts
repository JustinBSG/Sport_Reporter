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
};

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
