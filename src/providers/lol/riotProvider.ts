import { DEFAULT_LOL_ESPORTS_API_KEY } from '../../config/env.js';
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
  riotLeaguesResponseSchema,
  riotScheduleResponseSchema,
  riotTeamsResponseSchema,
  type RiotLeague,
  type RiotScheduleEvent,
} from './riotSchemas.js';
import { buildLolDedupKey, getRiotTeamSlug, resolveLolTeamId } from './teamMapper.js';

const RIOT_ESPORTS_BASE_URL = 'https://esports-api.lolesports.com/persisted/gw';
const RIOT_LEAGUES_TTL_MS = 6 * 60 * 60 * 1000;

let cachedAllRiotLeagues: { expiresAt: number; leagues: RiotLeague[] } | null = null;
let inFlightRiotLeagues: Promise<RiotLeague[]> | null = null;

export async function getRiotLeagues(
  options: { apiKey?: string; fetcher?: JsonFetcher; nowProvider?: () => Date } = {}
): Promise<RiotLeague[]> {
  const apiKey = options.apiKey ?? DEFAULT_LOL_ESPORTS_API_KEY;
  const headers = { 'x-api-key': apiKey };
  const url = `${RIOT_ESPORTS_BASE_URL}/getLeagues?hl=en-US`;

  // Bypass module cache when an injected test/preview fetcher is supplied
  if (options.fetcher) {
    const raw = await options.fetcher(url, { headers });
    return riotLeaguesResponseSchema.parse(raw).data.leagues;
  }

  const nowMs = (options.nowProvider ?? (() => new Date()))().getTime();
  if (cachedAllRiotLeagues && cachedAllRiotLeagues.expiresAt > nowMs) {
    return cachedAllRiotLeagues.leagues;
  }
  if (inFlightRiotLeagues) {
    return inFlightRiotLeagues;
  }

  inFlightRiotLeagues = (async () => {
    const raw = await fetchJson(url, { headers });
    const leagues = riotLeaguesResponseSchema.parse(raw).data.leagues;
    cachedAllRiotLeagues = {
      expiresAt: (options.nowProvider ?? (() => new Date()))().getTime() + RIOT_LEAGUES_TTL_MS,
      leagues,
    };
    return leagues;
  })().finally(() => {
    inFlightRiotLeagues = null;
  });

  return inFlightRiotLeagues;
}

export const OFFICIAL_RIOT_LEAGUE_SLUGS = [
  'lck',
  'lpl',
  'lec',
  'lcs',
  'lta_n',
  'first_stand',
  'msi',
  'worlds',
] as const;

const ROLE_ORDER = ['top', 'jungle', 'mid', 'bottom', 'support'] as const;

export interface LolRiotProviderOptions {
  apiKey?: string;
  fetcher?: JsonFetcher;
  nowProvider?: () => Date;
}

function mapRiotState(state: 'unstarted' | 'inProgress' | 'completed'): MatchStatus {
  if (state === 'inProgress') {
    return 'IN_PROGRESS';
  }
  if (state === 'completed') {
    return 'FINAL';
  }
  return 'SCHEDULED';
}

function isTbdTeam(code: string, name: string): boolean {
  return code.trim().toUpperCase() === 'TBD' || name.trim().toUpperCase() === 'TBD';
}

function formatTournamentLabel(
  leagueName: string,
  blockName?: string | null,
  bestOfCount?: number
): string {
  const stage = blockName?.trim();
  const base =
    stage && stage.length > 0 && stage.toLowerCase() !== leagueName.trim().toLowerCase()
      ? `${leagueName} — ${stage}`
      : leagueName;

  if (bestOfCount && bestOfCount > 1) {
    return `${base} (BO${bestOfCount})`;
  }
  return base;
}

function mapRiotResult(
  homeTeamId: string,
  awayTeamId: string,
  homeName: string,
  awayName: string,
  homeWins: number,
  awayWins: number,
  homeOutcome: string | null | undefined,
  awayOutcome: string | null | undefined
): CanonicalResult {
  const homeWon =
    homeOutcome === 'win' || (awayOutcome !== 'win' && homeWins > awayWins);
  const awayWon =
    awayOutcome === 'win' || (homeOutcome !== 'win' && awayWins > homeWins);

  if (!homeWon && !awayWon) {
    return {
      homeScore: homeWins,
      awayScore: awayWins,
      winnerTeamId: null,
      winnerName: null,
      isDraw: true,
    };
  }

  return {
    homeScore: homeWins,
    awayScore: awayWins,
    winnerTeamId: homeWon ? homeTeamId : awayTeamId,
    winnerName: homeWon ? homeName : awayName,
    isDraw: false,
  };
}

function normalizeRiotEvent(
  event: RiotScheduleEvent,
  league: RiotLeague
): CanonicalMatch | null {
  if (event.type !== 'match' || !event.match || event.match.teams.length < 2) {
    return null;
  }

  const teamA = event.match.teams[0];
  const teamB = event.match.teams[1];
  if (!teamA || !teamB) {
    return null;
  }

  if (isTbdTeam(teamA.code, teamA.name) || isTbdTeam(teamB.code, teamB.name)) {
    return null;
  }

  const homeTeamId = resolveLolTeamId(teamA.code, teamA.name);
  const awayTeamId = resolveLolTeamId(teamB.code, teamB.name);
  const startIso = new Date(event.startTime).toISOString();
  const status = mapRiotState(event.state);
  const leagueName = event.league?.name ?? league.name;

  const result =
    status === 'FINAL'
      ? mapRiotResult(
          homeTeamId,
          awayTeamId,
          teamA.name,
          teamB.name,
          teamA.result?.gameWins ?? 0,
          teamB.result?.gameWins ?? 0,
          teamA.result?.outcome,
          teamB.result?.outcome
        )
      : undefined;

  return {
    leagueCode: 'lol',
    source: 'lol-riot',
    externalMatchId: event.match.id,
    dedupKey: buildLolDedupKey(homeTeamId, awayTeamId, startIso),
    tournamentName: formatTournamentLabel(
      leagueName,
      event.blockName,
      event.match.strategy?.count
    ),
    homeTeamId,
    awayTeamId,
    homeName: teamA.name,
    awayName: teamB.name,
    scheduledStartUtc: startIso,
    status,
    result,
  };
}

function selectPrimaryFivePlayers(
  rawPlayers: Array<{ summonerName: string; role?: string | null }>
): Array<{ name: string; position?: string }> {
  const byRole = new Map<string, { name: string; position?: string }>();
  for (const player of rawPlayers) {
    const roleKey = player.role?.trim().toLowerCase();
    if (roleKey && (ROLE_ORDER as readonly string[]).includes(roleKey) && !byRole.has(roleKey)) {
      byRole.set(roleKey, {
        name: player.summonerName,
        position: roleKey.toUpperCase(),
      });
    }
  }

  const ordered = ROLE_ORDER.map((role) => byRole.get(role)).filter(
    (item): item is { name: string; position?: string } => item !== undefined
  );

  if (ordered.length > 0) {
    return ordered;
  }

  return rawPlayers.slice(0, 5).map((player) => ({
    name: player.summonerName,
    position: player.role ? player.role.toUpperCase() : undefined,
  }));
}

async function fetchLeagueSchedule(league: RiotLeague, fetcher: JsonFetcher, apiKey: string) {
  const url = `${RIOT_ESPORTS_BASE_URL}/getSchedule?hl=en-US&leagueId=${encodeURIComponent(league.id)}`;
  const raw = await fetcher(url, { headers: { 'x-api-key': apiKey } });
  const parsed = riotScheduleResponseSchema.parse(raw);
  const matches: CanonicalMatch[] = [];
  for (const event of parsed.data.schedule.events) {
    const match = normalizeRiotEvent(event, league);
    if (match) matches.push(match);
  }
  return matches;
}

function sortedMatches(matches: Map<string, CanonicalMatch>) {
  return Array.from(matches.values()).sort((a, b) =>
    a.scheduledStartUtc.localeCompare(b.scheduledStartUtc)
  );
}

export function createLolRiotProvider(options: LolRiotProviderOptions = {}): LeagueProvider {
  const apiKey = options.apiKey ?? DEFAULT_LOL_ESPORTS_API_KEY;
  const fetcher = options.fetcher ?? fetchJson;
  const nowProvider = options.nowProvider ?? (() => new Date());
  const headers = { 'x-api-key': apiKey };

  let cachedLeagues: RiotLeague[] | null = null;

  async function getTrackedLeagues(): Promise<RiotLeague[]> {
    if (cachedLeagues) {
      return cachedLeagues;
    }

    const allLeagues = await getRiotLeagues({
      apiKey,
      fetcher: options.fetcher,
      nowProvider,
    });

    const slugSet = new Set<string>(OFFICIAL_RIOT_LEAGUE_SLUGS);
    cachedLeagues = allLeagues.filter((league) => slugSet.has(league.slug));
    return cachedLeagues;
  }

  // Rebuild the routing table on every full sync. Cold starts and unmatched
  // third-party fixtures still search all official leagues.
  const leagueByMatch = new Map<string, RiotLeague>();

  async function readLeagues(leagues: RiotLeague[], wanted?: Set<string>) {
    const batches = await Promise.all(leagues.map((l) => fetchLeagueSchedule(l, fetcher, apiKey)));
    if (!wanted) leagueByMatch.clear();
    const found = new Map<string, CanonicalMatch>();
    for (const [i, batch] of batches.entries()) {
      for (const match of batch) {
        if (wanted && !wanted.has(match.dedupKey)) continue;
        leagueByMatch.set(match.dedupKey, leagues[i]!);
        found.set(match.dedupKey, match);
      }
    }
    return found;
  }

  async function fetchTeamRoster(canonicalTeamId: string, teamName: string): Promise<TeamLineup> {
    const slug = getRiotTeamSlug(canonicalTeamId);
    const url = `${RIOT_ESPORTS_BASE_URL}/getTeams?hl=en-US&id=${encodeURIComponent(slug)}`;

    try {
      const raw = await fetcher(url, { headers });
      const parsed = riotTeamsResponseSchema.parse(raw);
      const team = parsed.data.teams[0];
      if (!team) {
        return { teamId: canonicalTeamId, teamName, players: [] };
      }

      return {
        teamId: canonicalTeamId,
        teamName,
        players: selectPrimaryFivePlayers(team.players),
      };
    } catch {
      return { teamId: canonicalTeamId, teamName, players: [] };
    }
  }

  return {
    name: 'lol-riot',
    leagueCode: 'lol',
    expectedRostersOnly: true,

    async fetchSchedule(daysAhead: number): Promise<CanonicalMatch[]> {
      const allMatches = sortedMatches(await readLeagues(await getTrackedLeagues()));
      const nowMs = nowProvider().getTime();
      const lookbackMs = 24 * 60 * 60 * 1000;
      const horizonMs = Math.max(1, daysAhead) * 24 * 60 * 60 * 1000;

      return allMatches.filter((match) => {
        const startMs = Date.parse(match.scheduledStartUtc);
        return !Number.isNaN(startMs) && startMs >= nowMs - lookbackMs && startMs <= nowMs + horizonMs;
      });
    },

    async fetchActiveMatches(matches: TrackedMatchRecord[]): Promise<CanonicalMatch[]> {
      if (matches.length === 0) {
        return [];
      }

      const wanted = new Set(matches.map((m) => m.dedupKey));
      const leagues = await getTrackedLeagues();
      const targets = new Set(matches.map((m) => leagueByMatch.get(m.dedupKey)));
      const selected = targets.has(undefined) ? leagues : leagues.filter((l) => targets.has(l));
      const found = await readLeagues(selected, wanted);
      if (found.size < wanted.size && selected.length < leagues.length) {
        const others = leagues.filter((l) => !targets.has(l));
        const fallback = await readLeagues(others, wanted);
        for (const [key, match] of fallback) found.set(key, match);
      }
      return sortedMatches(found);
    },

    async fetchPreGameRoster(match: TrackedMatchRecord): Promise<CanonicalRoster> {
      const [home, away] = await Promise.all([
        fetchTeamRoster(match.homeTeamId, match.homeName),
        fetchTeamRoster(match.awayTeamId, match.awayName),
      ]);

      const hasAnyPlayers = home.players.length > 0 || away.players.length > 0;
      return {
        quality: hasAnyPlayers ? 'expected' : 'unavailable',
        home,
        away,
        note: hasAnyPlayers
          ? 'Expected active squad (match-day draft and subs lock at game start).'
          : 'Registered squad unavailable from Riot API.',
      };
    },
  };
}

export async function fetchRiotLeagueMatches(
  leagueSlug: string,
  options: LolRiotProviderOptions = {}
): Promise<CanonicalMatch[]> {
  const apiKey = options.apiKey ?? DEFAULT_LOL_ESPORTS_API_KEY;
  const fetcher = options.fetcher ?? fetchJson;
  const leagues = await getRiotLeagues({
    apiKey,
    fetcher: options.fetcher,
    nowProvider: options.nowProvider,
  });
  const targetSlug = leagueSlug.trim().toLowerCase();
  const league = leagues.find((entry) => entry.slug.toLowerCase() === targetSlug);
  if (!league) {
    return [];
  }

  const matches = await fetchLeagueSchedule(league, fetcher, apiKey);
  return sortedMatches(new Map(matches.map((match) => [match.dedupKey, match])));
}
