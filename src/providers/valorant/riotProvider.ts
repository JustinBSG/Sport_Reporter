import { fetchJson, type JsonFetcher } from '../http.js';
import type {
  CanonicalMatch,
  CanonicalRoster,
  LeagueProvider,
  MatchStatus,
  TrackedMatchRecord,
} from '../../domain/types.js';
import {
  valorantRiotLeaguesResponseSchema,
  valorantRiotScheduleResponseSchema,
  type ValorantRiotLeague,
  type ValorantRiotScheduleEvent,
} from './riotSchemas.js';
import { buildValorantDedupKey, canonicalizeValorantTeamId } from './teamMapper.js';

const RIOT_VAL_API_BASE = 'https://esports-api.service.valorantesports.com/persisted/val';
const LEAGUES_CACHE_TTL_MS = 6 * 60 * 60 * 1000;

export const OFFICIAL_VALORANT_LEAGUE_SLUGS = [
  'vct_americas',
  'vct_emea',
  'vct_pacific',
  'vct_china',
  'vct_masters',
  'champions',
] as const;

let cachedLeagues: { items: ValorantRiotLeague[]; fetchedAtMs: number } | null = null;
let inFlightLeagues: Promise<ValorantRiotLeague[]> | null = null;

export interface ValorantRiotProviderOptions {
  apiKey: string;
  fetcher?: JsonFetcher;
  leagueSlugs?: readonly string[];
  nowProvider?: () => Date;
}

export async function getValorantRiotLeagues(
  apiKey: string,
  fetcher: JsonFetcher = fetchJson
): Promise<ValorantRiotLeague[]> {
  const isDefaultFetcher = fetcher === fetchJson;
  const nowMs = Date.now();
  if (isDefaultFetcher && cachedLeagues && nowMs - cachedLeagues.fetchedAtMs < LEAGUES_CACHE_TTL_MS) {
    return cachedLeagues.items;
  }
  if (isDefaultFetcher && inFlightLeagues) {
    return inFlightLeagues;
  }

  const task = (async (): Promise<ValorantRiotLeague[]> => {
    const raw = await fetcher(`${RIOT_VAL_API_BASE}/getLeagues?hl=en-US&sport=val`, {
      headers: { 'x-api-key': apiKey },
    });
    const parsed = valorantRiotLeaguesResponseSchema.parse(raw);
    if (isDefaultFetcher) {
      cachedLeagues = { items: parsed.data.leagues, fetchedAtMs: Date.now() };
    }
    return parsed.data.leagues;
  })().finally(() => {
    if (isDefaultFetcher) inFlightLeagues = null;
  });

  if (isDefaultFetcher) inFlightLeagues = task;
  return task;
}

function isTbdTeam(name: string, code: string | undefined): boolean {
  const cleanName = name.trim().toUpperCase();
  const cleanCode = (code ?? '').trim().toUpperCase();
  return cleanName === 'TBD' || cleanCode === 'TBD' || cleanName === 'TO BE DETERMINED';
}

function mapRiotState(state: string): MatchStatus {
  const lower = state.toLowerCase();
  if (lower === 'completed' || lower === 'post') return 'FINAL';
  if (lower === 'inprogress' || lower === 'in_progress' || lower === 'live') return 'IN_PROGRESS';
  if (lower === 'cancelled' || lower === 'canceled') return 'CANCELLED';
  return 'SCHEDULED';
}

function buildTournamentName(ev: ValorantRiotScheduleEvent): string {
  const base = ev.tournament?.split?.name?.trim() || ev.league?.name?.trim() || 'VCT';
  const block = ev.blockName?.trim();
  const count = ev.match?.strategy?.count;
  const boLabel = count && count > 1 ? ` (BO${count})` : '';
  return block && !base.toLowerCase().includes(block.toLowerCase())
    ? `${base} — ${block}${boLabel}`
    : `${base}${boLabel}`;
}

export function mapValorantRiotEventToMatch(ev: ValorantRiotScheduleEvent): CanonicalMatch | null {
  if ((ev.type && ev.type !== 'match') || !ev.match?.id) {
    return null;
  }
  const teamA = ev.match.teams[0];
  const teamB = ev.match.teams[1];
  if (!teamA || !teamB) {
    return null;
  }
  if (isTbdTeam(teamA.name, teamA.code) || isTbdTeam(teamB.name, teamB.code)) {
    return null;
  }

  const homeTeamId = canonicalizeValorantTeamId(teamA.code ?? teamA.name);
  const awayTeamId = canonicalizeValorantTeamId(teamB.code ?? teamB.name);
  const status = mapRiotState(ev.state);
  const homeScore = teamA.result?.gameWins ?? 0;
  const awayScore = teamB.result?.gameWins ?? 0;
  const winnerTeamId =
    status === 'FINAL'
      ? teamA.result?.outcome === 'win' || homeScore > awayScore
        ? homeTeamId
        : teamB.result?.outcome === 'win' || awayScore > homeScore
          ? awayTeamId
          : null
      : null;

  return {
    leagueCode: 'valorant',
    source: 'valorant-riot',
    competitionSlug: ev.league?.slug,
    externalMatchId: ev.match.id,
    dedupKey: buildValorantDedupKey(homeTeamId, awayTeamId, ev.startTime),
    tournamentName: buildTournamentName(ev),
    homeTeamId,
    awayTeamId,
    homeName: teamA.name,
    awayName: teamB.name,
    scheduledStartUtc: ev.startTime,
    status,
    result:
      status === 'FINAL'
        ? {
            homeScore,
            awayScore,
            winnerTeamId,
            winnerName:
              winnerTeamId === homeTeamId
                ? teamA.name
                : winnerTeamId === awayTeamId
                  ? teamB.name
                  : null,
            isDraw: winnerTeamId === null,
          }
        : undefined,
  };
}

export async function fetchValorantRiotLeagueMatches(
  apiKey: string,
  leagueSlug: string,
  fetcher: JsonFetcher = fetchJson
): Promise<CanonicalMatch[]> {
  const leagues = await getValorantRiotLeagues(apiKey, fetcher);
  const league = leagues.find((l) => l.slug === leagueSlug);
  if (!league) {
    return [];
  }
  const raw = await fetcher(
    `${RIOT_VAL_API_BASE}/getSchedule?hl=en-US&sport=val&leagueId=${encodeURIComponent(league.id)}`,
    { headers: { 'x-api-key': apiKey } }
  );
  const parsed = valorantRiotScheduleResponseSchema.parse(raw);
  const matches: CanonicalMatch[] = [];
  for (const ev of parsed.data.schedule.events) {
    const mapped = mapValorantRiotEventToMatch(ev);
    if (mapped) matches.push(mapped);
  }
  return matches;
}

export function createValorantRiotProvider(
  options: ValorantRiotProviderOptions
): LeagueProvider {
  const fetcher = options.fetcher ?? fetchJson;
  const leagueSlugs = options.leagueSlugs ?? OFFICIAL_VALORANT_LEAGUE_SLUGS;
  const nowProvider = options.nowProvider ?? (() => new Date());

  async function fetchAll(daysAhead?: number): Promise<CanonicalMatch[]> {
    const perLeague = await Promise.all(
      leagueSlugs.map((slug) => fetchValorantRiotLeagueMatches(options.apiKey, slug, fetcher))
    );
    const all = perLeague.flat();
    if (daysAhead === undefined) {
      return all;
    }
    const nowMs = nowProvider().getTime();
    const minMs = nowMs - 24 * 60 * 60 * 1000;
    const maxMs = nowMs + daysAhead * 24 * 60 * 60 * 1000;
    return all
      .filter((m) => {
        const ms = Date.parse(m.scheduledStartUtc);
        return !Number.isNaN(ms) && ms >= minMs && ms <= maxMs;
      })
      .sort((a, b) => Date.parse(a.scheduledStartUtc) - Date.parse(b.scheduledStartUtc));
  }

  return {
    name: 'valorant-riot',
    leagueCode: 'valorant',
    expectedRostersOnly: true,

    async fetchSchedule(daysAhead: number): Promise<CanonicalMatch[]> {
      return fetchAll(daysAhead);
    },

    async fetchActiveMatches(matches: TrackedMatchRecord[]): Promise<CanonicalMatch[]> {
      if (matches.length === 0) return [];
      const wanted = new Set(matches.map((m) => m.dedupKey));
      const all = await fetchAll();
      return all.filter((m) => wanted.has(m.dedupKey));
    },

    async fetchPreGameRoster(match: TrackedMatchRecord): Promise<CanonicalRoster> {
      return {
        quality: 'unavailable',
        home: { teamId: match.homeTeamId, teamName: match.homeName, players: [] },
        away: { teamId: match.awayTeamId, teamName: match.awayName, players: [] },
        note: 'Riot Valorant API does not expose pre-game player lineups; deferring to VLR.',
      };
    },
  };
}
