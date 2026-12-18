import type { AppLogger } from '../../core/logger.js';
import type {
  CanonicalMatch,
  CanonicalResult,
  CanonicalRoster,
  LeagueProvider,
  MatchStatus,
  TeamLineup,
  TrackedMatchRecord,
} from '../../domain/types.js';
import { fetchJson, type JsonFetcher } from '../http.js';
import {
  leaguepediaMatchCargoResponseSchema,
  leaguepediaRosterCargoResponseSchema,
  mediaWikiLoginResultResponseSchema,
  mediaWikiLoginTokenResponseSchema,
  type LeaguepediaMatchRow,
  type LeaguepediaRosterRow,
} from './leaguepediaSchemas.js';
import {
  ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES,
  buildLolDedupKey,
  getLeaguepediaTeamNames,
  resolveLolTeamId,
} from './teamMapper.js';

const LEAGUEPEDIA_API_URL = 'https://lol.fandom.com/api.php';
const DEFAULT_MIN_INTERVAL_MS = 1500;
const USER_AGENT = 'SportReporterBot/0.1 (+https://github.com/JustinBSG/Sport_Reporter)';

const PRIMARY_ROLES = ['TOP', 'JUNGLE', 'MID', 'BOTTOM', 'SUPPORT'] as const;
const EXCLUDED_ROLE_KEYWORDS = ['coach', 'analyst', 'manager', 'director', 'staff'];

export interface LolLeaguepediaProviderOptions {
  botUser?: string;
  botPass?: string;
  minIntervalMs?: number;
  teamNames?: readonly string[];
  fetcher?: JsonFetcher;
  fetchImpl?: typeof fetch;
  nowProvider?: () => Date;
  logger?: AppLogger;
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function escapeSqlLiteral(value: string): string {
  return value.replace(/\\/g, '\\\\').replace(/'/g, "\\'");
}

function formatSqlInList(values: readonly string[]): string {
  const unique = Array.from(new Set(values.map((v) => v.trim()).filter((v) => v.length > 0)));
  return unique.map((v) => `'${escapeSqlLiteral(v)}'`).join(',');
}

function formatUtcForCargo(date: Date): string {
  return date.toISOString().slice(0, 19).replace('T', ' ');
}

function parseLeaguepediaUtc(raw: string | null | undefined): string | null {
  const trimmed = raw?.trim();
  if (!trimmed) {
    return null;
  }

  const normalized = /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/.test(trimmed)
    ? `${trimmed.replace(' ', 'T')}Z`
    : trimmed;

  const ms = Date.parse(normalized);
  if (Number.isNaN(ms)) {
    return null;
  }
  return new Date(ms).toISOString();
}

function parseOptionalInt(value: string | number | null | undefined): number | null {
  if (value === null || value === undefined) {
    return null;
  }
  if (typeof value === 'number') {
    return Number.isFinite(value) ? Math.trunc(value) : null;
  }
  const trimmed = value.trim();
  if (!trimmed) {
    return null;
  }
  const parsed = Number.parseInt(trimmed, 10);
  return Number.isFinite(parsed) ? parsed : null;
}

function isTbdTeam(name: string | null | undefined): boolean {
  const upper = name?.trim().toUpperCase() ?? '';
  return !upper || upper === 'TBD' || upper === 'TBA';
}

function slugifyIdPart(value: string): string {
  return (
    value
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-|-$/g, '') || 'tournament'
  );
}

function formatTournamentName(
  shownName: string | null | undefined,
  overviewPage: string | null | undefined,
  tab: string | null | undefined,
  bestOf: number | null
): string {
  const fallbackOverview = overviewPage?.replace(/_/g, ' ').trim();
  const base = shownName?.trim() || fallbackOverview || 'LoL Tournament';
  const stage = tab?.trim();
  const withStage =
    stage && stage.length > 0 && stage.toLowerCase() !== base.toLowerCase()
      ? `${base} — ${stage}`
      : base;

  if (bestOf !== null && bestOf > 1) {
    return `${withStage} (BO${bestOf})`;
  }
  return withStage;
}

function resolveMatchStatusAndResult(
  homeTeamId: string,
  awayTeamId: string,
  homeName: string,
  awayName: string,
  row: LeaguepediaMatchRow,
  startIso: string,
  nowMs: number
): { status: MatchStatus; result?: CanonicalResult } {
  const homeScoreRaw = parseOptionalInt(row.Team1Score);
  const awayScoreRaw = parseOptionalInt(row.Team2Score);
  const winnerRaw = row.Winner !== null && row.Winner !== undefined ? String(row.Winner).trim() : '';

  if (winnerRaw === '1' || winnerRaw === '2' || winnerRaw === '0') {
    const homeScore = homeScoreRaw ?? (winnerRaw === '1' ? 1 : 0);
    const awayScore = awayScoreRaw ?? (winnerRaw === '2' ? 1 : 0);

    if (winnerRaw === '0') {
      return {
        status: 'FINAL',
        result: {
          homeScore,
          awayScore,
          winnerTeamId: null,
          winnerName: null,
          isDraw: true,
        },
      };
    }

    const homeWon = winnerRaw === '1';
    return {
      status: 'FINAL',
      result: {
        homeScore,
        awayScore,
        winnerTeamId: homeWon ? homeTeamId : awayTeamId,
        winnerName: homeWon ? homeName : awayName,
        isDraw: false,
      },
    };
  }

  if ((homeScoreRaw ?? 0) > 0 || (awayScoreRaw ?? 0) > 0) {
    return { status: 'IN_PROGRESS' };
  }

  const startMs = Date.parse(startIso);
  if (!Number.isNaN(startMs) && nowMs >= startMs && nowMs <= startMs + 6 * 60 * 60 * 1000) {
    return { status: 'IN_PROGRESS' };
  }

  return { status: 'SCHEDULED' };
}

function cleanWikiPlayerName(raw: string): string {
  return raw
    .replace(/^\[\[|\]\]$/g, '')
    .split('|')[0]!
    .replace(/\s*\([^)]*\)\s*$/g, '')
    .trim();
}

function normalizePlayerRole(rawRole: string | undefined): {
  primary?: (typeof PRIMARY_ROLES)[number];
  excluded: boolean;
} {
  const lower = (rawRole ?? '').trim().toLowerCase();
  if (!lower) {
    return { excluded: false };
  }
  if (EXCLUDED_ROLE_KEYWORDS.some((kw) => lower.includes(kw))) {
    return { excluded: true };
  }
  if (lower === 'top') {
    return { primary: 'TOP', excluded: false };
  }
  if (lower === 'jungle' || lower === 'jng') {
    return { primary: 'JUNGLE', excluded: false };
  }
  if (lower === 'mid' || lower === 'middle') {
    return { primary: 'MID', excluded: false };
  }
  if (lower === 'bot' || lower === 'bottom' || lower === 'adc' || lower === 'ad carry') {
    return { primary: 'BOTTOM', excluded: false };
  }
  if (lower === 'support' || lower === 'sup') {
    return { primary: 'SUPPORT', excluded: false };
  }
  return { excluded: false };
}

export function parseLeaguepediaRosterRow(
  row: LeaguepediaRosterRow,
  canonicalTeamId: string,
  fallbackTeamName: string
): TeamLineup {
  const rawNames = (row.RosterLinks ?? '')
    .split(';;')
    .map((entry) => cleanWikiPlayerName(entry));
  const rawRoles = (row.Roles ?? '').split(';;').map((entry) => entry.trim());

  const byPrimary = new Map<string, { name: string; position?: string }>();
  const extraPlayers: Array<{ name: string; position?: string }> = [];

  for (let i = 0; i < rawNames.length; i += 1) {
    const name = rawNames[i];
    if (!name) {
      continue;
    }

    const roleInfo = normalizePlayerRole(rawRoles[i]);
    if (roleInfo.excluded) {
      continue;
    }

    if (roleInfo.primary) {
      if (!byPrimary.has(roleInfo.primary)) {
        byPrimary.set(roleInfo.primary, { name, position: roleInfo.primary });
      }
    } else {
      const pos = rawRoles[i] ? rawRoles[i]!.toUpperCase() : undefined;
      extraPlayers.push({ name, position: pos });
    }
  }

  const ordered = PRIMARY_ROLES.map((role) => byPrimary.get(role)).filter(
    (entry): entry is { name: string; position?: string } => entry !== undefined
  );

  for (const extra of extraPlayers) {
    if (ordered.length >= 5) {
      break;
    }
    ordered.push(extra);
  }

  return {
    teamId: canonicalTeamId,
    teamName: row.Team?.trim() || fallbackTeamName,
    players: ordered,
  };
}

function extractCookiePairs(headers: Headers): string[] {
  const getSetCookie = (headers as unknown as { getSetCookie?: () => string[] }).getSetCookie;
  const rawSetCookies =
    typeof getSetCookie === 'function'
      ? getSetCookie.call(headers)
      : (() => {
          const single = headers.get('set-cookie');
          return single ? [single] : [];
        })();

  return rawSetCookies
    .map((line) => line.split(';')[0]?.trim() ?? '')
    .filter((pair) => pair.includes('='));
}

function mergeCookies(existing: Map<string, string>, pairs: string[]): string | undefined {
  for (const pair of pairs) {
    const eqIndex = pair.indexOf('=');
    if (eqIndex > 0) {
      const name = pair.slice(0, eqIndex).trim();
      const value = pair.slice(eqIndex + 1).trim();
      existing.set(name, value);
    }
  }
  if (existing.size === 0) {
    return undefined;
  }
  return Array.from(existing.entries())
    .map(([name, value]) => `${name}=${value}`)
    .join('; ');
}

function expandTournamentKeywords(tournamentName: string): string[] {
  const base = tournamentName
    .split('—')[0]
    ?.replace(/\(BO\d+\)/gi, '')
    .trim()
    .toLowerCase();

  const keywords = new Set<string>();
  if (base) {
    keywords.add(base);
  }

  if (base?.includes('worlds') || base?.includes('world championship')) {
    keywords.add('world championship');
    keywords.add('worlds');
  }
  if (base?.includes('msi') || base?.includes('mid-season invitational')) {
    keywords.add('mid-season invitational');
    keywords.add('msi');
  }
  if (base?.includes('first stand')) {
    keywords.add('first stand');
  }
  if (base?.includes('ewc') || base?.includes('esports world cup')) {
    keywords.add('esports world cup');
  }
  if (base?.includes('lck')) {
    keywords.add('lck');
  }

  return Array.from(keywords);
}

function selectBestRosterRow(
  rows: LeaguepediaRosterRow[],
  canonicalTeamId: string,
  preferredOverviewPage: string | undefined,
  tournamentName: string,
  matchYear?: string
): LeaguepediaRosterRow | undefined {
  const matchingTeamRows = rows.filter((row) => {
    const team = row.Team?.trim();
    if (!team) {
      return false;
    }
    return resolveLolTeamId('', team) === canonicalTeamId;
  });

  if (matchingTeamRows.length === 0) {
    return undefined;
  }

  if (preferredOverviewPage) {
    const normalizedPreferred = preferredOverviewPage.replace(/_/g, ' ').trim().toLowerCase();
    const exactPage = matchingTeamRows.find((row) => {
      const page = row.OverviewPage?.trim() ?? '';
      return (
        page === preferredOverviewPage ||
        page.replace(/_/g, ' ').trim().toLowerCase() === normalizedPreferred
      );
    });
    if (exactPage) {
      return exactPage;
    }
  }

  const keywords = expandTournamentKeywords(tournamentName);
  let bestRow = matchingTeamRows[0];
  let bestScore = Number.NEGATIVE_INFINITY;

  for (const row of matchingTeamRows) {
    const page = (row.OverviewPage ?? '').replace(/_/g, ' ').trim().toLowerCase();
    let score = 0;

    let matchedKeyword = false;
    for (const kw of keywords) {
      if (page.includes(kw)) {
        matchedKeyword = true;
        score += 100 + kw.length;
      }
    }

    if (matchYear && page.includes(matchYear)) {
      score += 50;
    } else if (matchYear && /\b20\d{2}\b/.test(page)) {
      score -= 60;
    }

    if (matchedKeyword) {
      if (page.includes('main event') || !page.includes('/')) {
        score += 20;
      }
      if (
        page.includes('qualifier') ||
        page.includes('play-in') ||
        page.includes('regional finals')
      ) {
        score -= 40;
      }
    }

    if (score > bestScore) {
      bestScore = score;
      bestRow = row;
    }
  }

  return bestRow;
}

function createLeaguepediaClient(options: LolLeaguepediaProviderOptions = {}) {
  const fetcher = options.fetcher ?? fetchJson;
  const fetchImpl = options.fetchImpl ?? fetch;
  const minIntervalMs = options.minIntervalMs ?? DEFAULT_MIN_INTERVAL_MS;
  const nowProvider = options.nowProvider ?? (() => new Date());
  const trackedTeamNames = options.teamNames ?? ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES;
  const logger = options.logger;

  const MAX_OVERVIEW_CACHE_ENTRIES = 500;
  const dedupKeyToOverviewPage = new Map<string, string>();
  let serialTail: Promise<void> = Promise.resolve();
  let lastRequestAt = 0;
  let authInitialized = false;
  let authPromise: Promise<string | undefined> | null = null;
  let cookieHeader: string | undefined;

  function rememberOverviewPage(dedupKey: string, overviewPage: string): void {
    if (dedupKeyToOverviewPage.has(dedupKey)) {
      dedupKeyToOverviewPage.delete(dedupKey);
    } else if (dedupKeyToOverviewPage.size >= MAX_OVERVIEW_CACHE_ENTRIES) {
      const oldestKey = dedupKeyToOverviewPage.keys().next().value;
      if (oldestKey !== undefined) {
        dedupKeyToOverviewPage.delete(oldestKey);
      }
    }
    dedupKeyToOverviewPage.set(dedupKey, overviewPage);
  }

  function scheduleSerial<T>(task: () => Promise<T>): Promise<T> {
    const run = serialTail.then(async () => {
      if (minIntervalMs > 0 && lastRequestAt > 0) {
        const elapsed = nowProvider().getTime() - lastRequestAt;
        if (elapsed < minIntervalMs) {
          await sleep(minIntervalMs - elapsed);
        }
      }
      try {
        return await task();
      } finally {
        lastRequestAt = nowProvider().getTime();
      }
    });

    serialTail = run.then(
      () => undefined,
      () => undefined
    );
    return run;
  }

  async function ensureBotSession(): Promise<string | undefined> {
    const botUser = options.botUser?.trim();
    const botPass = options.botPass?.trim();
    if (!botUser || !botPass) {
      return undefined;
    }
    if (authInitialized) {
      return cookieHeader;
    }
    if (authPromise) {
      return authPromise;
    }

    authPromise = (async () => {
      try {
        const jar = new Map<string, string>();

        const tokenUrl = new URL(LEAGUEPEDIA_API_URL);
        tokenUrl.searchParams.set('action', 'query');
        tokenUrl.searchParams.set('meta', 'tokens');
        tokenUrl.searchParams.set('type', 'login');
        tokenUrl.searchParams.set('format', 'json');

        const tokenRes = await scheduleSerial(() =>
          fetchImpl(tokenUrl.toString(), {
            headers: {
              'User-Agent': USER_AGENT,
              Accept: 'application/json',
            },
            signal: AbortSignal.timeout(10_000),
          })
        );

        if (!tokenRes.ok) {
          throw new Error(`HTTP ${tokenRes.status} requesting MediaWiki login token`);
        }

        const step1Cookie = mergeCookies(jar, extractCookiePairs(tokenRes.headers));
        const tokenPayload = mediaWikiLoginTokenResponseSchema.parse(await tokenRes.json());
        const loginToken = tokenPayload.query?.tokens?.logintoken;
        if (!loginToken) {
          throw new Error('Missing MediaWiki logintoken in response');
        }

        const formBody = new URLSearchParams({
          action: 'login',
          format: 'json',
          lgname: botUser,
          lgpassword: botPass,
          lgtoken: loginToken,
        });

        const loginHeaders: Record<string, string> = {
          'User-Agent': USER_AGENT,
          Accept: 'application/json',
          'Content-Type': 'application/x-www-form-urlencoded',
        };
        if (step1Cookie) {
          loginHeaders.Cookie = step1Cookie;
        }

        const loginRes = await scheduleSerial(() =>
          fetchImpl(LEAGUEPEDIA_API_URL, {
            method: 'POST',
            headers: loginHeaders,
            body: formBody.toString(),
            signal: AbortSignal.timeout(10_000),
          })
        );

        if (!loginRes.ok) {
          throw new Error(`HTTP ${loginRes.status} posting MediaWiki bot login`);
        }

        const finalCookie = mergeCookies(jar, extractCookiePairs(loginRes.headers));
        const loginPayload = mediaWikiLoginResultResponseSchema.parse(await loginRes.json());
        if (loginPayload.login?.result !== 'Success') {
          const reason = loginPayload.login?.reason ?? loginPayload.login?.result ?? 'unknown';
          throw new Error(`MediaWiki login rejected: ${reason}`);
        }

        cookieHeader = finalCookie;
        logger?.info({ botUser }, 'Authenticated Leaguepedia MediaWiki bot session');
        return cookieHeader;
      } catch (err) {
        logger?.warn(
          { err: err instanceof Error ? err.message : String(err) },
          'Leaguepedia bot login failed; continuing unauthenticated'
        );
        cookieHeader = undefined;
        return undefined;
      } finally {
        authInitialized = true;
      }
    })();

    return authPromise;
  }

  async function cargoQuery(params: Record<string, string>): Promise<unknown> {
    const activeCookie = await ensureBotSession();
    const url = new URL(LEAGUEPEDIA_API_URL);
    url.searchParams.set('action', 'cargoquery');
    url.searchParams.set('format', 'json');
    url.searchParams.set('limit', '500');
    for (const [key, value] of Object.entries(params)) {
      url.searchParams.set(key, value);
    }

    const headers: Record<string, string> = {
      'User-Agent': USER_AGENT,
    };
    if (activeCookie) {
      headers.Cookie = activeCookie;
    }

    return scheduleSerial(() => fetcher(url.toString(), { headers }));
  }

  function mapMatchRow(row: LeaguepediaMatchRow, nowMs: number): CanonicalMatch | null {
    const team1 = row.Team1?.trim();
    const team2 = row.Team2?.trim();
    if (isTbdTeam(team1) || isTbdTeam(team2) || !team1 || !team2) {
      return null;
    }

    const startIso = parseLeaguepediaUtc(row['DateTime UTC']);
    if (!startIso) {
      return null;
    }

    const homeTeamId = resolveLolTeamId('', team1);
    const awayTeamId = resolveLolTeamId('', team2);
    const dedupKey = buildLolDedupKey(homeTeamId, awayTeamId, startIso);
    const overviewPage = row.OverviewPage?.trim();
    if (overviewPage) {
      rememberOverviewPage(dedupKey, overviewPage);
    }

    const bestOf = parseOptionalInt(row.BestOf);
    const { status, result } = resolveMatchStatusAndResult(
      homeTeamId,
      awayTeamId,
      team1,
      team2,
      row,
      startIso,
      nowMs
    );

    const externalMatchId = `lp:${slugifyIdPart(overviewPage ?? row.ShownName ?? 'lol')}:${homeTeamId}_vs_${awayTeamId}:${startIso.slice(0, 13)}`;

    return {
      leagueCode: 'lol',
      source: 'lol-leaguepedia',
      externalMatchId,
      dedupKey,
      tournamentName: formatTournamentName(row.ShownName, overviewPage, row.Tab, bestOf),
      homeTeamId,
      awayTeamId,
      homeName: team1,
      awayName: team2,
      scheduledStartUtc: startIso,
      status,
      result,
    };
  }

  async function queryMatchesByWhere(
    where: string,
    rowFilter?: (row: LeaguepediaMatchRow) => boolean
  ): Promise<CanonicalMatch[]> {
    const raw = await cargoQuery({
      tables: 'MatchSchedule=MS',
      fields:
        'MS.Team1,MS.Team2,MS.DateTime_UTC,MS.Team1Score,MS.Team2Score,MS.Winner,MS.BestOf,MS.ShownName,MS.Tab,MS.OverviewPage',
      where,
      order_by: 'MS.DateTime_UTC ASC',
    });

    const parsed = leaguepediaMatchCargoResponseSchema.parse(raw);
    if (parsed.error) {
      throw new Error(
        `Leaguepedia Cargo error (${parsed.error.code}): ${parsed.error.info}`
      );
    }

    const nowMs = nowProvider().getTime();
    return parsed.cargoquery
      .map((entry) => entry.title)
      .filter((row) => (rowFilter ? rowFilter(row) : true))
      .map((row) => mapMatchRow(row, nowMs))
      .filter((match): match is CanonicalMatch => match !== null);
  }

  async function queryMatchesWindow(
    startDate: Date,
    endDate: Date,
    teamNames: readonly string[]
  ): Promise<CanonicalMatch[]> {
    const teamSqlList = formatSqlInList(teamNames);
    if (!teamSqlList) {
      return [];
    }

    const where = `(MS.Team1 IN (${teamSqlList}) OR MS.Team2 IN (${teamSqlList})) AND MS.DateTime_UTC >= '${formatUtcForCargo(startDate)}' AND MS.DateTime_UTC <= '${formatUtcForCargo(endDate)}'`;
    return queryMatchesByWhere(where);
  }

  async function queryTournamentMatches(overviewKeyword: string): Promise<CanonicalMatch[]> {
    const teamSqlList = formatSqlInList(trackedTeamNames);
    if (!teamSqlList) {
      return [];
    }

    const cleanKeyword = overviewKeyword.replace(/_/g, ' ').trim();
    const normalizedLower = cleanKeyword.toLowerCase();
    const where = `MS.OverviewPage LIKE '%${escapeSqlLiteral(cleanKeyword)}%' AND (MS.Team1 IN (${teamSqlList}) OR MS.Team2 IN (${teamSqlList}))`;
    return queryMatchesByWhere(where, (row) => {
      const overview = (row.OverviewPage ?? '').replace(/_/g, ' ').toLowerCase();
      const shown = (row.ShownName ?? '').replace(/_/g, ' ').toLowerCase();
      return overview.includes(normalizedLower) || shown.includes(normalizedLower);
    });
  }

  async function queryRosterRows(where: string): Promise<LeaguepediaRosterRow[]> {
    const raw = await cargoQuery({
      tables: 'TournamentRosters=TR',
      fields: 'TR.Team,TR.OverviewPage,TR.RosterLinks,TR.Roles',
      where,
      order_by: 'TR.OverviewPage DESC',
    });

    const parsed = leaguepediaRosterCargoResponseSchema.parse(raw);
    if (parsed.error) {
      throw new Error(
        `Leaguepedia Cargo error (${parsed.error.code}): ${parsed.error.info}`
      );
    }

    return parsed.cargoquery.map((entry) => entry.title);
  }

  return {
    nowProvider,
    trackedTeamNames,
    dedupKeyToOverviewPage,
    queryMatchesWindow,
    queryTournamentMatches,
    queryRosterRows,
  };
}

export async function fetchLeaguepediaTournamentMatches(
  overviewKeyword: string,
  options: LolLeaguepediaProviderOptions = {}
): Promise<CanonicalMatch[]> {
  const client = createLeaguepediaClient(options);
  return client.queryTournamentMatches(overviewKeyword);
}

export function createLolLeaguepediaProvider(
  options: LolLeaguepediaProviderOptions = {}
): LeagueProvider {
  const client = createLeaguepediaClient(options);

  return {
    name: 'lol-leaguepedia',
    leagueCode: 'lol',
    expectedRostersOnly: true,

    async fetchSchedule(daysAhead: number): Promise<CanonicalMatch[]> {
      const nowMs = client.nowProvider().getTime();
      const lookbackMs = 24 * 60 * 60 * 1000;
      const horizonMs = Math.max(1, daysAhead) * 24 * 60 * 60 * 1000;
      const windowStart = new Date(nowMs - lookbackMs);
      const windowEnd = new Date(nowMs + horizonMs);

      const matches = await client.queryMatchesWindow(
        windowStart,
        windowEnd,
        client.trackedTeamNames
      );
      return matches.filter((match) => {
        const startMs = Date.parse(match.scheduledStartUtc);
        return (
          !Number.isNaN(startMs) &&
          startMs >= nowMs - lookbackMs &&
          startMs <= nowMs + horizonMs
        );
      });
    },

    async fetchActiveMatches(matches: TrackedMatchRecord[]): Promise<CanonicalMatch[]> {
      if (matches.length === 0) {
        return [];
      }

      const timestamps = matches
        .map((m) => Date.parse(m.scheduledStartUtc))
        .filter((ms) => !Number.isNaN(ms));

      const nowMs = client.nowProvider().getTime();
      const minStart = timestamps.length > 0 ? Math.min(...timestamps) : nowMs;
      const maxStart = timestamps.length > 0 ? Math.max(...timestamps) : nowMs;
      const windowStart = new Date(minStart - 6 * 60 * 60 * 1000);
      const windowEnd = new Date(maxStart + 24 * 60 * 60 * 1000);

      const dynamicTeams = new Set<string>();
      for (const match of matches) {
        for (const name of getLeaguepediaTeamNames(match.homeTeamId)) {
          dynamicTeams.add(name);
        }
        for (const name of getLeaguepediaTeamNames(match.awayTeamId)) {
          dynamicTeams.add(name);
        }
        dynamicTeams.add(match.homeName);
        dynamicTeams.add(match.awayName);
      }

      const wantedKeys = new Set(matches.map((m) => m.dedupKey));
      const fetched = await client.queryMatchesWindow(
        windowStart,
        windowEnd,
        Array.from(dynamicTeams)
      );
      return fetched.filter((match) => wantedKeys.has(match.dedupKey));
    },

    async fetchPreGameRoster(match: TrackedMatchRecord): Promise<CanonicalRoster> {
      const teamQueryNames = [
        ...getLeaguepediaTeamNames(match.homeTeamId),
        ...getLeaguepediaTeamNames(match.awayTeamId),
        match.homeName,
        match.awayName,
      ];
      const teamSqlList = formatSqlInList(teamQueryNames);
      const preferredOverviewPage = client.dedupKeyToOverviewPage.get(match.dedupKey);
      const yearMatch = /\b(20\d{2})\b/.exec(match.scheduledStartUtc);
      const matchYear = yearMatch?.[1];

      try {
        let rows: LeaguepediaRosterRow[];
        if (preferredOverviewPage) {
          rows = await client.queryRosterRows(
            `TR.OverviewPage = '${escapeSqlLiteral(preferredOverviewPage)}' AND TR.Team IN (${teamSqlList})`
          );
        } else if (matchYear) {
          rows = await client.queryRosterRows(
            `TR.Team IN (${teamSqlList}) AND TR.OverviewPage LIKE '%${escapeSqlLiteral(matchYear)}%'`
          );
          if (rows.length === 0) {
            rows = await client.queryRosterRows(`TR.Team IN (${teamSqlList})`);
          }
        } else {
          rows = await client.queryRosterRows(`TR.Team IN (${teamSqlList})`);
        }

        const homeRow = selectBestRosterRow(
          rows,
          match.homeTeamId,
          preferredOverviewPage,
          match.tournamentName,
          matchYear
        );
        const awayRow = selectBestRosterRow(
          rows,
          match.awayTeamId,
          preferredOverviewPage,
          match.tournamentName,
          matchYear
        );

        const home: TeamLineup = homeRow
          ? parseLeaguepediaRosterRow(homeRow, match.homeTeamId, match.homeName)
          : { teamId: match.homeTeamId, teamName: match.homeName, players: [] };
        const away: TeamLineup = awayRow
          ? parseLeaguepediaRosterRow(awayRow, match.awayTeamId, match.awayName)
          : { teamId: match.awayTeamId, teamName: match.awayName, players: [] };

        const hasAnyPlayers = home.players.length > 0 || away.players.length > 0;
        return {
          quality: hasAnyPlayers ? 'expected' : 'unavailable',
          home,
          away,
          note: hasAnyPlayers
            ? 'Registered tournament roster via Leaguepedia (match-day draft locks at game start).'
            : 'Registered tournament roster unavailable on Leaguepedia.',
        };
      } catch {
        return {
          quality: 'unavailable',
          home: { teamId: match.homeTeamId, teamName: match.homeName, players: [] },
          away: { teamId: match.awayTeamId, teamName: match.awayName, players: [] },
          note: 'Registered tournament roster unavailable on Leaguepedia.',
        };
      }
    },
  };
}
