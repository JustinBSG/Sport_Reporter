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
  // VCT Americas (12)
  { canonicalId: '100t', displayName: '100 Thieves', code: '100T', region: 'americas', riotTeamId: '105748037960121143', vlrTeamId: 120, aliases: ['100t', '100', '100 thieves', 'thieves'] },
  { canonicalId: 'sen', displayName: 'Sentinels', code: 'SEN', region: 'americas', riotTeamId: '105665869861005803', vlrTeamId: 2, aliases: ['sen', 'sentinels'] },
  { canonicalId: 'nrg', displayName: 'NRG', code: 'NRG', region: 'americas', riotTeamId: '105665339248060878', vlrTeamId: 1034, aliases: ['nrg', 'nrg esports'] },
  { canonicalId: 'g2', displayName: 'G2 Esports', code: 'G2', region: 'americas', riotTeamId: '105680891295502820', vlrTeamId: 11058, aliases: ['g2', 'g2 esports', 'samurai'] },
  { canonicalId: 'c9', displayName: 'Cloud9', code: 'C9', region: 'americas', riotTeamId: '106013968992887532', vlrTeamId: 188, aliases: ['c9', 'cloud9', 'cloud 9'] },
  { canonicalId: 'eg', displayName: 'Evil Geniuses', code: 'EG', region: 'americas', riotTeamId: '107772960652844036', vlrTeamId: 5248, aliases: ['eg', 'evil geniuses'] },
  { canonicalId: 'loud', displayName: 'LOUD', code: 'LOUD', region: 'americas', riotTeamId: '107745125595754895', vlrTeamId: 6961, aliases: ['loud'] },
  { canonicalId: 'lev', displayName: 'Leviatán Esports', code: 'LEV', region: 'americas', riotTeamId: '105788004225594471', vlrTeamId: 2359, aliases: ['lev', 'leviatan', 'leviatán', 'leviatan esports', 'leviatán esports'] },
  { canonicalId: 'mibr', displayName: 'MIBR', code: 'MIBR', region: 'americas', riotTeamId: '108058641500699213', vlrTeamId: 7386, aliases: ['mibr'] },
  { canonicalId: 'kru', displayName: 'KRÜ Visa', code: 'KRU', region: 'americas', riotTeamId: '105623681847525855', vlrTeamId: 2355, aliases: ['kru', 'krü', 'kru esports', 'krü visa'] },
  { canonicalId: 'fur', displayName: 'FURIA', code: 'FUR', region: 'americas', riotTeamId: '105630080842965451', vlrTeamId: 2406, aliases: ['fur', 'furia'] },
  { canonicalId: '2g', displayName: '2GAME Esports', code: '2G', region: 'americas', riotTeamId: '113906317657184742', aliases: ['2g', '2game', '2game esports'] },

  // VCT EMEA (12)
  { canonicalId: 'fnc', displayName: 'FNATIC', code: 'FNC', region: 'emea', riotTeamId: '105680972836508184', vlrTeamId: 2593, aliases: ['fnc', 'fnatic'] },
  { canonicalId: 'th', displayName: 'Team Heretics', code: 'TH', region: 'emea', riotTeamId: '105751765959424656', vlrTeamId: 1001, aliases: ['th', 'heretics', 'team heretics'] },
  { canonicalId: 'tl', displayName: 'Team Liquid', code: 'TL', region: 'emea', riotTeamId: '105680883461219195', vlrTeamId: 474, aliases: ['tl', 'liquid', 'team liquid'] },
  { canonicalId: 'kc', displayName: 'Karmine Corp', code: 'KC', region: 'emea', riotTeamId: '108241004210065453', vlrTeamId: 8877, aliases: ['kc', 'karmine', 'karmine corp'] },
  { canonicalId: 'vit', displayName: 'Team Vitality', code: 'VIT', region: 'emea', riotTeamId: '106013381894847385', vlrTeamId: 2059, aliases: ['vit', 'vitality', 'team vitality'] },
  { canonicalId: 'navi', displayName: 'NAVI', code: 'NAVI', region: 'emea', riotTeamId: '106652371451437497', vlrTeamId: 4915, aliases: ['navi', 'natus vincere'] },
  { canonicalId: 'fut', displayName: 'FUT Esports', code: 'FUT', region: 'emea', riotTeamId: '105720659034682989', vlrTeamId: 1184, aliases: ['fut', 'fut esports'] },
  { canonicalId: 'bbl', displayName: 'BBL Esports', code: 'BBL', region: 'emea', riotTeamId: '107735185441106189', vlrTeamId: 397, aliases: ['bbl', 'bbl esports'] },
  { canonicalId: 'gx', displayName: 'GIANTX', code: 'GX', region: 'emea', riotTeamId: '105830904252954968', vlrTeamId: 14419, aliases: ['gx', 'giantx'] },
  { canonicalId: 'm8', displayName: 'Gentle Mates', code: 'M8', region: 'emea', riotTeamId: '109636584963315880', vlrTeamId: 12694, aliases: ['m8', 'gm8', 'gentle mates'] },
  { canonicalId: 'ff', displayName: 'Fire Flux Esports', code: 'FF', region: 'emea', riotTeamId: '107763696840206065', aliases: ['ff', 'fire flux', 'fire flux esports'] },
  { canonicalId: 'ef', displayName: 'Eternal Fire', code: 'EF', region: 'emea', riotTeamId: '116283701037494813', aliases: ['ef', 'eternal fire'] },

  // VCT Pacific (12)
  { canonicalId: 'prx', displayName: 'Paper Rex', code: 'PRX', region: 'pacific', riotTeamId: '105795137629057449', vlrTeamId: 624, aliases: ['prx', 'paper rex'] },
  { canonicalId: 't1', displayName: 'T1', code: 'T1', region: 'pacific', riotTeamId: '105827039633208481', vlrTeamId: 14, aliases: ['t1'] },
  { canonicalId: 'geng', displayName: 'Gen.G', code: 'GEN', region: 'pacific', riotTeamId: '105665378258561492', vlrTeamId: 17, aliases: ['gen', 'geng', 'gen.g', 'gen.g esports'] },
  { canonicalId: 'drx', displayName: 'KIWOOM DRX', code: 'KRX', region: 'pacific', riotTeamId: '107795656627193642', vlrTeamId: 8185, aliases: ['drx', 'krx', 'kiwoom drx'] },
  { canonicalId: 'zeta', displayName: 'ZETA DIVISION', code: 'ZETA', region: 'pacific', riotTeamId: '105787560411852534', vlrTeamId: 5448, aliases: ['zeta', 'zeta division'] },
  { canonicalId: 'dfm', displayName: 'DetonatioN FocusMe', code: 'DFM', region: 'pacific', riotTeamId: '105787569021644540', vlrTeamId: 278, aliases: ['dfm', 'detonation focusme'] },
  { canonicalId: 'rrq', displayName: 'Rex Regum Qeon', code: 'RRQ', region: 'pacific', riotTeamId: '108276637165440022', vlrTeamId: 878, aliases: ['rrq', 'rex regum qeon'] },
  { canonicalId: 'ts', displayName: 'Team Secret', code: 'TS', region: 'pacific', riotTeamId: '107254601668550883', vlrTeamId: 6199, aliases: ['ts', 'secret', 'team secret'] },
  { canonicalId: 'ge', displayName: 'GLOBAL ESPORTS', code: 'GE', region: 'pacific', riotTeamId: '107019798230895224', vlrTeamId: 918, aliases: ['ge', 'global esports'] },
  { canonicalId: 'ns', displayName: 'Nongshim RedForce', code: 'NS', region: 'pacific', riotTeamId: '109716323902499442', vlrTeamId: 11060, aliases: ['ns', 'nongshim', 'nongshim redforce'] },
  { canonicalId: 'vl', displayName: 'VARREL', code: 'VL', region: 'pacific', riotTeamId: '111815591163369786', aliases: ['vl', 'varrel'] },
  { canonicalId: 'fs', displayName: 'FULL SENSE', code: 'FS', region: 'pacific', riotTeamId: '105795264032421636', aliases: ['fs', 'full sense'] },

  // VCT CN (12)
  { canonicalId: 'edg', displayName: 'EDWARD Gaming', code: 'EDG', region: 'cn', riotTeamId: '108696151689107350', vlrTeamId: 1120, aliases: ['edg', 'edward gaming', 'edward'] },
  { canonicalId: 'blg', displayName: 'Bilibili Gaming', code: 'BLG', region: 'cn', riotTeamId: '110773882819766782', vlrTeamId: 12010, aliases: ['blg', 'bilibili', 'bilibili gaming'] },
  { canonicalId: 'fpx', displayName: 'FunPlus Phoenix', code: 'FPX', region: 'cn', riotTeamId: '105680908693496715', vlrTeamId: 11328, aliases: ['fpx', 'funplus', 'funplus phoenix'] },
  { canonicalId: 'te', displayName: 'Trace Esports', code: 'TE', region: 'cn', riotTeamId: '111878280387028472', vlrTeamId: 12685, aliases: ['te', 'trace', 'trace esports'] },
  { canonicalId: 'jdg', displayName: 'JD GAMING', code: 'JDG', region: 'cn', riotTeamId: '111878266367184534', aliases: ['jdg', 'jd gaming'] },
  { canonicalId: 'nova', displayName: 'NOVA ESPORTS', code: 'NOVA', region: 'cn', riotTeamId: '111878224318084053', aliases: ['nova', 'nova esports'] },
  { canonicalId: 'drg', displayName: 'DRAGON RANGER GAMING', code: 'DRG', region: 'cn', riotTeamId: '111878219240115813', aliases: ['drg', 'dragon ranger', 'dragon ranger gaming'] },
  { canonicalId: 'ag', displayName: 'ALL GAMERS', code: 'AG', region: 'cn', riotTeamId: '111878262664138383', aliases: ['ag', 'all gamers'] },
  { canonicalId: 'tec', displayName: 'TITAN ESPORTS CLUB', code: 'TEC', region: 'cn', riotTeamId: '111878284177290231', aliases: ['tec', 'titan esports', 'titan esports club'] },
  { canonicalId: 'wol', displayName: 'WOLVES ESPORTS', code: 'WOL', region: 'cn', riotTeamId: '111878273684158442', aliases: ['wol', 'wolves', 'wolves esports'] },
  { canonicalId: 'tyl', displayName: 'TYLOO GAMING', code: 'TYL', region: 'cn', riotTeamId: '111878200333186955', aliases: ['tyl', 'tyloo', 'tyloo gaming'] },
  { canonicalId: 'xlg', displayName: 'Xi Lai Gaming', code: 'XLG', region: 'cn', riotTeamId: '113765304407017666', aliases: ['xlg', 'xi lai', 'xi lai gaming'] },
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
