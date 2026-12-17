const CODE_TO_CANONICAL_ID: Record<string, string> = {
  // LCK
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
  // LPL
  BLG: 'blg',
  TES: 'tes',
  JDG: 'jdg',
  WBG: 'wbg',
  LNG: 'lng',
  AL: 'al',
  IG: 'ig',
  EDG: 'edg',
  NIP: 'nip',
  FPX: 'fpx',
  // LEC
  G2: 'g2',
  FNC: 'fnc',
  MKOI: 'mkoi',
  MAD: 'mkoi',
  MDK: 'mkoi',
  KOI: 'mkoi',
  KC: 'kc',
  BDS: 'bds',
  GX: 'gx',
  VIT: 'vit',
  SK: 'sk',
  RGE: 'rge',
  TH: 'th',
  // LCS / LTA
  TL: 'tl',
  C9: 'c9',
  FLY: 'fly',
  '100': '100t',
  '100T': '100t',
  SR: 'sr',
  DIG: 'dig',
  LYON: 'lyon',
  DSG: 'dsg',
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
  'top esports': 'tes',
  'jd gaming': 'jdg',
  'weibo gaming': 'wbg',
  'lng esports': 'lng',
  "anyone's legend": 'al',
  'anyones legend': 'al',
  'invictus gaming': 'ig',
  'edward gaming': 'edg',
  'ninjas in pyjamas': 'nip',
  'funplus phoenix': 'fpx',
  'g2 esports': 'g2',
  g2: 'g2',
  fnatic: 'fnc',
  'movistar koi': 'mkoi',
  'mad lions koi': 'mkoi',
  'karmine corp': 'kc',
  'team bds': 'bds',
  giantx: 'gx',
  'team vitality': 'vit',
  'sk gaming': 'sk',
  rogue: 'rge',
  'team heretics': 'th',
  'team liquid': 'tl',
  'team liquid honda': 'tl',
  cloud9: 'c9',
  flyquest: 'fly',
  '100 thieves': '100t',
  'shopify rebellion': 'sr',
  dignitas: 'dig',
  lyon: 'lyon',
  disguised: 'dsg',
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
  tes: 'top-esports',
  jdg: 'jd-gaming',
  wbg: 'weibo-gaming',
  lng: 'lng-esports',
  al: 'anyones-legend',
  ig: 'invictus-gaming',
  edg: 'edward-gaming',
  nip: 'ninjas-in-pyjamas',
  fpx: 'funplus-phoenix',
  g2: 'g2-esports',
  fnc: 'fnatic',
  mkoi: 'mad-lions-koi',
  kc: 'karmine-corp',
  bds: 'team-bds',
  gx: 'giantx',
  vit: 'team-vitality',
  sk: 'sk-gaming',
  rge: 'rogue',
  th: 'team-heretics',
  tl: 'team-liquid',
  c9: 'cloud9',
  fly: 'flyquest',
  '100t': '100-thieves',
  sr: 'shopify-rebellion',
  dig: 'dignitas',
  lyon: 'lyon',
  dsg: 'disguised',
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
  tes: ['Top Esports'],
  jdg: ['JD Gaming'],
  wbg: ['Weibo Gaming'],
  lng: ['LNG Esports'],
  al: ["Anyone's Legend"],
  ig: ['Invictus Gaming'],
  edg: ['EDward Gaming'],
  nip: ['Ninjas in Pyjamas'],
  fpx: ['FunPlus Phoenix'],
  g2: ['G2 Esports'],
  fnc: ['Fnatic'],
  mkoi: ['Movistar KOI', 'MAD Lions KOI'],
  kc: ['Karmine Corp'],
  bds: ['Team BDS'],
  gx: ['GIANTX'],
  vit: ['Team Vitality'],
  sk: ['SK Gaming'],
  rge: ['Rogue (European Team)', 'Rogue'],
  th: ['Team Heretics'],
  tl: ['Team Liquid'],
  c9: ['Cloud9'],
  fly: ['FlyQuest'],
  '100t': ['100 Thieves'],
  sr: ['Shopify Rebellion'],
  dig: ['Dignitas'],
  lyon: ['LYON'],
  dsg: ['Disguised'],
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

export const ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES: readonly string[] = Object.values(
  CANONICAL_TO_LEAGUEPEDIA_NAMES
).flat();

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
