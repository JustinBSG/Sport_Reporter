export const LEAGUE_CODES = ['nba', 'epl', 'lol', 'valorant', 'cs2'] as const;

export type LeagueCode = (typeof LEAGUE_CODES)[number];

export const LEAGUE_LABELS: Record<LeagueCode, string> = {
  nba: 'NBA',
  epl: 'English Premier League',
  lol: 'LoL Esports',
  valorant: 'Valorant Esports',
  cs2: 'CS2 Esports',
};

export interface ServerSettings {
  guildId: string;
  defaultChannelId: string | null;
  healthChannelId: string | null;
  newsChannelId: string | null;
  updatedBy: string;
  updatedAt: string;
}

export interface LeagueChannelRoute {
  guildId: string;
  leagueCode: LeagueCode;
  channelId: string;
  updatedBy: string;
  updatedAt: string;
}

export interface ConfigAuditEntry {
  id: number;
  guildId: string;
  actorId: string;
  actorName: string;
  action: string;
  details: string;
  createdAt: string;
}

export interface TeamCatalogEntry {
  leagueCode: LeagueCode;
  externalTeamId: string;
  displayName: string;
  aliases: string[];
  updatedAt?: string;
}

export interface TeamSubscription {
  id: number;
  guildId: string;
  leagueCode: LeagueCode;
  externalTeamId: string;
  canonicalName: string;
  addedById: string;
  addedByName: string;
  createdAt: string;
}

export type MatchStatus = 'SCHEDULED' | 'IN_PROGRESS' | 'FINAL' | 'POSTPONED' | 'CANCELLED';

export type TrackedMatchState =
  | 'SCHEDULED'
  | 'IN_PROGRESS'
  | 'FINAL_PENDING'
  | 'FINAL_SENT'
  | 'FINAL_SKIPPED'
  | 'POSTPONED'
  | 'CANCELLED'
  | 'TIMED_OUT';

export type RosterQuality = 'confirmed' | 'expected' | 'unavailable';

export interface TeamLineup {
  teamId: string;
  teamName: string;
  formation?: string;
  players: Array<{
    name: string;
    position?: string;
  }>;
}

export interface CanonicalRoster {
  quality: RosterQuality;
  home: TeamLineup;
  away: TeamLineup;
  note?: string;
}

export interface CanonicalResult {
  homeScore: number;
  awayScore: number;
  winnerTeamId: string | null;
  winnerName: string | null;
  isDraw: boolean;
}

export interface CanonicalMatch {
  leagueCode: LeagueCode;
  source: string;
  competitionSlug?: string;
  externalMatchId: string;
  dedupKey: string;
  tournamentName: string;
  homeTeamId: string;
  awayTeamId: string;
  homeName: string;
  awayName: string;
  scheduledStartUtc: string;
  status: MatchStatus;
  period?: number;
  displayClock?: string;
  statusDetailName?: string;
  result?: CanonicalResult;
}

export interface TrackedMatchRecord {
  id: number;
  leagueCode: LeagueCode;
  source: string;
  externalMatchId: string;
  dedupKey: string;
  tournamentName: string;
  homeTeamId: string;
  awayTeamId: string;
  homeName: string;
  awayName: string;
  scheduledStartUtc: string;
  status: TrackedMatchState;
  finalConfirmCount: number;
  lastPayloadJson: string;
  updatedAt: string;
}

export interface LeagueProvider {
  readonly name: string;
  readonly leagueCode: LeagueCode;
  readonly expectedRostersOnly?: boolean;
  fetchSchedule(daysAhead: number): Promise<CanonicalMatch[]>;
  fetchActiveMatches(matches: TrackedMatchRecord[]): Promise<CanonicalMatch[]>;
  fetchPreGameRoster(match: TrackedMatchRecord): Promise<CanonicalRoster>;
}

export interface ProviderHealthRecord {
  providerName: string;
  lastSuccessAt: string | null;
  lastErrorAt: string | null;
  consecutiveFailures: number;
  lastHttpStatus: number | null;
  lastErrorSnippet: string | null;
  lastAlertSentAt: string | null;
}
