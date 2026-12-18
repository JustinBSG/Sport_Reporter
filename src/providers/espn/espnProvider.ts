import { DEFAULT_TEAM_CATALOG } from '../../data/seedCatalog.js';
import type {
  CanonicalMatch,
  CanonicalResult,
  CanonicalRoster,
  LeagueCode,
  LeagueProvider,
  MatchStatus,
  TeamLineup,
  TrackedMatchRecord,
} from '../../domain/types.js';
import { fetchJson, limitConcurrency, type JsonFetcher } from '../http.js';
import {
  espnScoreboardSchema,
  espnSummarySchema,
  type EspnEvent,
  type EspnSummary,
} from './schemas.js';

interface EspnLeagueConfig {
  readonly name: string;
  readonly leagueCode: LeagueCode;
  readonly sportPath: string;
  readonly defaultTournamentName: string;
  readonly rosterMode: 'nba' | 'epl';
}

const fetchSlot = limitConcurrency(8);
const ESPN_BASE_URL = 'https://site.api.espn.com/apis/site/v2/sports';

export const EPL_CUP_COMPETITIONS: ReadonlyArray<{ slug: string; name: string }> = [
  { slug: 'uefa.champions', name: 'UEFA Champions League' },
  { slug: 'eng.fa', name: 'FA Cup' },
  { slug: 'eng.league_cup', name: 'Carabao Cup' },
];

export const EPL_CLUB_TEAM_IDS: ReadonlySet<string> = new Set(
  DEFAULT_TEAM_CATALOG.filter((team) => team.leagueCode === 'epl').map((team) => team.externalTeamId)
);

export function inferEplCompetitionSlug(
  tournamentName: string,
  explicitSlug?: string
): string {
  const cleanExplicit = explicitSlug?.trim();
  if (cleanExplicit) {
    return cleanExplicit;
  }
  const lower = tournamentName.toLowerCase();
  if (lower.includes('champions league')) return 'uefa.champions';
  if (lower.includes('fa cup')) return 'eng.fa';
  if (lower.includes('carabao cup') || lower.includes('efl cup') || lower.includes('league cup')) {
    return 'eng.league_cup';
  }
  return 'eng.1';
}

const ESPN_LEAGUE_CONFIGS: Record<'nba' | 'epl', EspnLeagueConfig> = {
  nba: {
    name: 'espn-nba',
    leagueCode: 'nba',
    sportPath: 'basketball/nba',
    defaultTournamentName: 'NBA',
    rosterMode: 'nba',
  },
  epl: {
    name: 'espn-epl',
    leagueCode: 'epl',
    sportPath: 'soccer/eng.1',
    defaultTournamentName: 'English Premier League',
    rosterMode: 'epl',
  },
};

export function formatEspnDate(date: Date): string {
  const year = date.getUTCFullYear();
  const month = String(date.getUTCMonth() + 1).padStart(2, '0');
  const day = String(date.getUTCDate()).padStart(2, '0');
  return `${year}${month}${day}`;
}

export function addUtcDays(base: Date, days: number): Date {
  return new Date(base.getTime() + days * 24 * 60 * 60 * 1000);
}

function mapStatus(event: EspnEvent): MatchStatus {
  const statusType = event.competitions[0]?.status?.type ?? event.status.type;
  const nameUpper = statusType.name.toUpperCase();

  if (nameUpper.includes('POSTPONED')) {
    return 'POSTPONED';
  }
  if (nameUpper.includes('CANCELED') || nameUpper.includes('CANCELLED')) {
    return 'CANCELLED';
  }
  if (
    statusType.state === 'post' ||
    statusType.completed === true ||
    nameUpper === 'STATUS_FINAL' ||
    nameUpper === 'STATUS_FULL_TIME'
  ) {
    return 'FINAL';
  }
  if (statusType.state === 'in') {
    return 'IN_PROGRESS';
  }
  return 'SCHEDULED';
}

function parseScore(raw: string | number | undefined): number {
  if (typeof raw === 'number') {
    return Number.isFinite(raw) ? raw : 0;
  }
  if (typeof raw === 'string') {
    const parsed = Number.parseInt(raw, 10);
    return Number.isFinite(parsed) ? parsed : 0;
  }
  return 0;
}

function mapResult(event: EspnEvent, status: MatchStatus): CanonicalResult | undefined {
  if (status !== 'FINAL') {
    return undefined;
  }

  const competitors = event.competitions[0]?.competitors ?? [];
  const home = competitors.find((c) => c.homeAway === 'home');
  const away = competitors.find((c) => c.homeAway === 'away');
  if (!home || !away) {
    return undefined;
  }

  const homeScore = parseScore(home.score);
  const awayScore = parseScore(away.score);

  if (homeScore === awayScore && !home.winner && !away.winner) {
    return {
      homeScore,
      awayScore,
      winnerTeamId: null,
      winnerName: null,
      isDraw: true,
    };
  }

  const winner =
    home.winner === true
      ? home
      : away.winner === true
        ? away
        : homeScore > awayScore
          ? home
          : away;

  return {
    homeScore,
    awayScore,
    winnerTeamId: winner.team.id,
    winnerName: winner.team.displayName,
    isDraw: false,
  };
}

function extractTournamentName(event: EspnEvent, fallback: string): string {
  const headline = event.competitions[0]?.notes?.[0]?.headline?.trim();
  if (headline && headline.length > 0 && headline.length <= 60) {
    return headline;
  }
  return fallback;
}

function normalizeEvent(
  event: EspnEvent,
  config: EspnLeagueConfig,
  competitionOverride?: { slug: string; name: string }
): CanonicalMatch | null {
  const competitors = event.competitions[0]?.competitors ?? [];
  const home = competitors.find((c) => c.homeAway === 'home');
  const away = competitors.find((c) => c.homeAway === 'away');
  if (!home || !away) {
    return null;
  }

  const status = mapStatus(event);
  const statusObj = event.competitions[0]?.status ?? event.status;
  return {
    leagueCode: config.leagueCode,
    source: config.name,
    competitionSlug: competitionOverride?.slug,
    externalMatchId: event.id,
    dedupKey: `${config.leagueCode}:${event.id}`,
    tournamentName: competitionOverride
      ? competitionOverride.name
      : extractTournamentName(event, config.defaultTournamentName),
    homeTeamId: home.team.id,
    awayTeamId: away.team.id,
    homeName: home.team.displayName,
    awayName: away.team.displayName,
    scheduledStartUtc: new Date(event.date).toISOString(),
    status,
    period: statusObj.period,
    displayClock: statusObj.displayClock,
    statusDetailName: statusObj.type.name,
    result: mapResult(event, status),
  };
}

function extractNbaRoster(match: TrackedMatchRecord, summary: EspnSummary): CanonicalRoster {
  const teamBlocks = summary.boxscore?.players ?? [];
  const buildTeamLineup = (
    teamId: string,
    teamName: string
  ): { lineup: TeamLineup; hasConfirmedStarters: boolean } => {
    const block = teamBlocks.find((entry) => entry.team.id === teamId);
    const athletes = block?.statistics.flatMap((stat) => stat.athletes) ?? [];
    const starters = athletes.filter((a) => a.starter === true);

    if (starters.length > 0) {
      return {
        hasConfirmedStarters: true,
        lineup: {
          teamId,
          teamName,
          players: starters.map((a) => ({
            name: a.athlete.displayName,
            position: a.athlete.position?.abbreviation,
          })),
        },
      };
    }

    const active = athletes.slice(0, 8);
    return {
      hasConfirmedStarters: false,
      lineup: {
        teamId,
        teamName,
        players: active.map((a) => ({
          name: a.athlete.displayName,
          position: a.athlete.position?.abbreviation,
        })),
      },
    };
  };

  const home = buildTeamLineup(match.homeTeamId, match.homeName);
  const away = buildTeamLineup(match.awayTeamId, match.awayName);

  if (home.hasConfirmedStarters && away.hasConfirmedStarters) {
    return {
      quality: 'confirmed',
      home: home.lineup,
      away: away.lineup,
    };
  }

  if (home.lineup.players.length > 0 || away.lineup.players.length > 0) {
    return {
      quality: 'expected',
      home: home.lineup,
      away: away.lineup,
      note: 'Confirmed starters were not finalized on ESPN yet.',
    };
  }

  return {
    quality: 'unavailable',
    home: home.lineup,
    away: away.lineup,
    note: 'Starting 5 not published on ESPN yet.',
  };
}

function extractEplRoster(match: TrackedMatchRecord, summary: EspnSummary): CanonicalRoster {
  const rosters = summary.rosters ?? [];
  const buildTeamLineup = (
    teamId: string,
    teamName: string
  ): { lineup: TeamLineup; hasConfirmedStarters: boolean } => {
    const entry = rosters.find((r) => r.team.id === teamId);
    const players = entry?.roster ?? [];
    const starters = players.filter((p) => p.starter === true);

    return {
      hasConfirmedStarters: starters.length > 0,
      lineup: {
        teamId,
        teamName,
        formation: entry?.formation,
        players: starters.map((p) => ({
          name: p.athlete.displayName,
          position: p.position?.abbreviation,
        })),
      },
    };
  };

  const home = buildTeamLineup(match.homeTeamId, match.homeName);
  const away = buildTeamLineup(match.awayTeamId, match.awayName);

  if (home.hasConfirmedStarters && away.hasConfirmedStarters) {
    return {
      quality: 'confirmed',
      home: home.lineup,
      away: away.lineup,
    };
  }

  return {
    quality: 'unavailable',
    home: home.lineup,
    away: away.lineup,
    note: 'Starting XI not published on ESPN yet.',
  };
}

function trackedCompetition(match: TrackedMatchRecord): string {
  try {
    const { competitionSlug } = JSON.parse(match.lastPayloadJson);
    if (typeof competitionSlug === 'string') {
      return inferEplCompetitionSlug(match.tournamentName, competitionSlug);
    }
  } catch {
    // Older records may only have a tournament name.
  }
  return inferEplCompetitionSlug(match.tournamentName);
}

async function fetchScoreboard(
  config: EspnLeagueConfig,
  dateKey: string,
  fetcher: JsonFetcher,
  cup?: { slug: string; name: string },
  wanted?: ReadonlySet<string>
): Promise<CanonicalMatch[]> {
  const path = cup ? `soccer/${cup.slug}` : config.sportPath;
  const raw = await fetcher(`${ESPN_BASE_URL}/${path}/scoreboard?dates=${dateKey}`);
  const results: CanonicalMatch[] = [];
  for (const event of espnScoreboardSchema.parse(raw).events) {
    if (wanted && !wanted.has(event.id)) continue;
    const match = normalizeEvent(event, config, cup);
    if (!match) continue;
    if (cup && !EPL_CLUB_TEAM_IDS.has(match.homeTeamId) && !EPL_CLUB_TEAM_IDS.has(match.awayTeamId)) {
      continue;
    }
    results.push(match);
  }
  return results;
}

export function createEspnProvider(
  config: EspnLeagueConfig,
  fetcher: JsonFetcher = fetchJson,
  nowProvider: () => Date = () => new Date()
): LeagueProvider {
  async function fetchScoreboards(
    dates: readonly string[],
    active?: readonly TrackedMatchRecord[]
  ): Promise<CanonicalMatch[]> {
    const wanted = active && new Set(active.map((m) => m.externalMatchId));
    const slugs = active && config.leagueCode === 'epl'
      ? new Set(active.map(trackedCompetition))
      : undefined;
    const requests: Promise<CanonicalMatch[]>[] = [];
    if (!slugs || slugs.has('eng.1')) {
      for (const date of dates) {
        requests.push(fetchSlot(() => fetchScoreboard(config, date, fetcher, undefined, wanted)));
      }
    }
    const primaryCount = requests.length;
    if (config.leagueCode === 'epl') {
      for (const cup of EPL_CUP_COMPETITIONS) {
        if (slugs && !slugs.has(cup.slug)) continue;
        for (const date of dates) {
          requests.push(fetchSlot(() => fetchScoreboard(config, date, fetcher, cup, wanted)).catch(() => []));
        }
      }
    }

    const deduped = new Map<string, CanonicalMatch>();
    const batches = await Promise.all(requests);
    for (const [i, batch] of batches.entries()) {
      for (const match of batch) {
        if (i < primaryCount || !deduped.has(match.dedupKey)) deduped.set(match.dedupKey, match);
      }
    }
    return Array.from(deduped.values());
  }

  return {
    name: config.name,
    leagueCode: config.leagueCode,

    async fetchSchedule(daysAhead: number): Promise<CanonicalMatch[]> {
      const days = Math.max(1, daysAhead);
      const base = nowProvider();
      const dateKeys: string[] = [];

      for (let offset = 0; offset < days; offset += 1) {
        dateKeys.push(formatEspnDate(addUtcDays(base, offset)));
      }

      return fetchScoreboards(dateKeys);
    },

    async fetchActiveMatches(matches: TrackedMatchRecord[]): Promise<CanonicalMatch[]> {
      if (matches.length === 0) {
        return [];
      }

      const base = nowProvider();
      const dateKeys = new Set<string>([
        formatEspnDate(addUtcDays(base, -1)),
        formatEspnDate(base),
      ]);
      for (const m of matches) {
        const parsedDate = new Date(m.scheduledStartUtc);
        if (!Number.isNaN(parsedDate.getTime())) {
          dateKeys.add(formatEspnDate(parsedDate));
        }
      }

      return fetchScoreboards([...dateKeys], matches);
    },

    async fetchPreGameRoster(match: TrackedMatchRecord): Promise<CanonicalRoster> {
      const sportPath =
        config.leagueCode === 'epl'
          ? `soccer/${trackedCompetition(match)}`
          : config.sportPath;
      const url = `${ESPN_BASE_URL}/${sportPath}/summary?event=${encodeURIComponent(match.externalMatchId)}`;
      const raw = await fetcher(url);
      const parsed = espnSummarySchema.parse(raw);

      return config.rosterMode === 'nba'
        ? extractNbaRoster(match, parsed)
        : extractEplRoster(match, parsed);
    },
  };
}

export async function fetchEspnScoreboardByDate(
  leagueCode: 'nba' | 'epl',
  dateKey: string,
  fetcher: JsonFetcher = fetchJson
): Promise<CanonicalMatch[]> {
  return fetchScoreboard(ESPN_LEAGUE_CONFIGS[leagueCode], dateKey, fetcher);
}

export function createEspnNbaProvider(
  fetcher: JsonFetcher = fetchJson,
  nowProvider: () => Date = () => new Date()
): LeagueProvider {
  return createEspnProvider(ESPN_LEAGUE_CONFIGS.nba, fetcher, nowProvider);
}

export function createEspnEplProvider(
  fetcher: JsonFetcher = fetchJson,
  nowProvider: () => Date = () => new Date()
): LeagueProvider {
  return createEspnProvider(ESPN_LEAGUE_CONFIGS.epl, fetcher, nowProvider);
}
