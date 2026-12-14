export const LEAGUE_CODES = ['nba', 'epl', 'lol'] as const;

export type LeagueCode = (typeof LEAGUE_CODES)[number];

export const LEAGUE_LABELS: Record<LeagueCode, string> = {
  nba: 'NBA',
  epl: 'English Premier League',
  lol: 'LoL Esports',
};

export interface ServerSettings {
  guildId: string;
  defaultChannelId: string | null;
  healthChannelId: string | null;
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
