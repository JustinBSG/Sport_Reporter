import type Database from 'better-sqlite3';
import type { LeagueCode, TeamCatalogEntry, TeamSubscription } from '../domain/types.js';

interface CatalogRow {
  league_code: LeagueCode;
  external_team_id: string;
  display_name: string;
  aliases_json: string;
  updated_at: string;
}

interface SubscriptionRow {
  id: number;
  guild_id: string;
  league_code: LeagueCode;
  external_team_id: string;
  canonical_name: string;
  added_by_id: string;
  added_by_name: string;
  created_at: string;
}

export interface AddSubscriptionInput {
  guildId: string;
  leagueCode: LeagueCode;
  externalTeamId: string;
  canonicalName: string;
  addedById: string;
  addedByName: string;
}

export interface AddSubscriptionResult {
  created: boolean;
  subscription: TeamSubscription;
}

function parseAliases(raw: string): string[] {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (Array.isArray(parsed)) {
      return parsed.filter((item): item is string => typeof item === 'string');
    }
    return [];
  } catch {
    return [];
  }
}

function mapCatalogRow(row: CatalogRow): TeamCatalogEntry {
  return {
    leagueCode: row.league_code,
    externalTeamId: row.external_team_id,
    displayName: row.display_name,
    aliases: parseAliases(row.aliases_json),
    updatedAt: row.updated_at,
  };
}

function mapSubscriptionRow(row: SubscriptionRow): TeamSubscription {
  return {
    id: row.id,
    guildId: row.guild_id,
    leagueCode: row.league_code,
    externalTeamId: row.external_team_id,
    canonicalName: row.canonical_name,
    addedById: row.added_by_id,
    addedByName: row.added_by_name,
    createdAt: row.created_at,
  };
}

interface SearchEntry {
  team: TeamCatalogEntry;
  id: string;
  names: string[];
}

function scoreMatch({ id, names }: SearchEntry, query: string): number {
  if (!query || id === query || names.includes(query)) return 0;
  if (names.some((name) => name.startsWith(query))) return 1;
  return id.includes(query) || names.some((name) => name.includes(query)) ? 2 : -1;
}

export class SubscriptionRepository {
  private readonly searchIndex = new Map<LeagueCode, SearchEntry[]>();
  private readonly catalogAliasesByLeague = new Map<LeagueCode, Map<string, readonly string[]>>();
  private readonly upsertCatalogStmt: Database.Statement;
  private readonly getCatalogTeamStmt: Database.Statement;
  private readonly listCatalogByLeagueStmt: Database.Statement;
  private readonly insertSubscriptionStmt: Database.Statement;
  private readonly getSubscriptionStmt: Database.Statement;
  private readonly deleteSubscriptionStmt: Database.Statement;
  private readonly listSubscriptionsByLeagueStmt: Database.Statement;
  private readonly listAllSubscriptionsStmt: Database.Statement;

  constructor(private readonly db: Database.Database) {
    this.upsertCatalogStmt = this.db.prepare(
      `INSERT INTO team_catalog (league_code, external_team_id, display_name, aliases_json, updated_at)
       VALUES (?, ?, ?, ?, ?)
       ON CONFLICT(league_code, external_team_id) DO UPDATE SET
         display_name = excluded.display_name,
         aliases_json = excluded.aliases_json,
         updated_at = excluded.updated_at`
    );
    this.getCatalogTeamStmt = this.db.prepare(
      `SELECT league_code, external_team_id, display_name, aliases_json, updated_at
       FROM team_catalog
       WHERE league_code = ? AND external_team_id = ?`
    );
    this.listCatalogByLeagueStmt = this.db.prepare(
      `SELECT league_code, external_team_id, display_name, aliases_json, updated_at
       FROM team_catalog
       WHERE league_code = ?
       ORDER BY display_name ASC`
    );
    this.insertSubscriptionStmt = this.db.prepare(
      `INSERT OR IGNORE INTO subscriptions (
         guild_id, league_code, external_team_id, canonical_name, added_by_id, added_by_name, created_at
       )
       VALUES (?, ?, ?, ?, ?, ?, ?)`
    );
    this.getSubscriptionStmt = this.db.prepare(
      `SELECT id, guild_id, league_code, external_team_id, canonical_name, added_by_id, added_by_name, created_at
       FROM subscriptions
       WHERE guild_id = ? AND league_code = ? AND external_team_id = ?`
    );
    this.deleteSubscriptionStmt = this.db.prepare(
      `DELETE FROM subscriptions
       WHERE guild_id = ? AND league_code = ? AND external_team_id = ?
       RETURNING id, guild_id, league_code, external_team_id, canonical_name, added_by_id, added_by_name, created_at`
    );
    this.listSubscriptionsByLeagueStmt = this.db.prepare(
      `SELECT id, guild_id, league_code, external_team_id, canonical_name, added_by_id, added_by_name, created_at
       FROM subscriptions
       WHERE guild_id = ? AND league_code = ?
       ORDER BY league_code ASC, canonical_name ASC`
    );
    this.listAllSubscriptionsStmt = this.db.prepare(
      `SELECT id, guild_id, league_code, external_team_id, canonical_name, added_by_id, added_by_name, created_at
       FROM subscriptions
       WHERE guild_id = ?
       ORDER BY league_code ASC, canonical_name ASC`
    );
  }

  seedTeamCatalog(entries: readonly TeamCatalogEntry[]): number {
    const now = new Date().toISOString();
    const runSeed = this.db.transaction((items: readonly TeamCatalogEntry[]) => {
      for (const item of items) {
        this.upsertCatalogStmt.run(
          item.leagueCode,
          item.externalTeamId,
          item.displayName,
          JSON.stringify(item.aliases),
          now
        );
      }
      return items.length;
    });

    const count = runSeed(entries);
    this.searchIndex.clear();
    this.catalogAliasesByLeague.clear();
    return count;
  }

  private getCatalogAliasesByLeague(leagueCode: LeagueCode): Map<string, readonly string[]> {
    let cached = this.catalogAliasesByLeague.get(leagueCode);
    if (!cached) {
      cached = new Map();
      for (const entry of this.listCatalogByLeague(leagueCode)) {
        cached.set(
          entry.externalTeamId,
          entry.aliases.map((alias) => alias.toLowerCase())
        );
      }
      this.catalogAliasesByLeague.set(leagueCode, cached);
    }
    return cached;
  }

  getCatalogTeam(leagueCode: LeagueCode, externalTeamId: string): TeamCatalogEntry | null {
    const row = this.getCatalogTeamStmt.get(leagueCode, externalTeamId) as CatalogRow | undefined;

    return row ? mapCatalogRow(row) : null;
  }

  listCatalogByLeague(leagueCode: LeagueCode): TeamCatalogEntry[] {
    const rows = this.listCatalogByLeagueStmt.all(leagueCode) as CatalogRow[];

    return rows.map(mapCatalogRow);
  }

  searchCatalog(leagueCode: LeagueCode, query: string, limit: number = 25): TeamCatalogEntry[] {
    const cappedLimit = Math.max(1, Math.min(limit, 25));
    const normalized = query.trim().toLowerCase();
    let entries = this.searchIndex.get(leagueCode);
    if (!entries) {
      entries = this.listCatalogByLeague(leagueCode)
        .sort((a, b) => a.displayName.localeCompare(b.displayName))
        .map((team) => ({
          team,
          id: team.externalTeamId.toLowerCase(),
          names: [team.displayName, ...team.aliases].map((name) => name.toLowerCase()),
        }));
      this.searchIndex.set(leagueCode, entries);
    }

    const ranks: TeamCatalogEntry[][] = [[], [], []];
    for (const entry of entries) {
      const rank = scoreMatch(entry, normalized);
      if (rank >= 0 && ranks[rank]!.length < cappedLimit) ranks[rank]!.push(entry.team);
      if (ranks[0]!.length === cappedLimit) break;
    }
    return ranks.flat().slice(0, cappedLimit).map((team) => ({ ...team, aliases: [...team.aliases] }));
  }

  findCatalogTeamByQuery(leagueCode: LeagueCode, rawInput: string): TeamCatalogEntry | null {
    const trimmed = rawInput.trim();
    if (!trimmed) {
      return null;
    }

    const byId = this.getCatalogTeam(leagueCode, trimmed);
    if (byId) {
      return byId;
    }

    const matches = this.searchCatalog(leagueCode, trimmed, 2);
    const first = matches[0];
    if (!first || matches.length === 1) return first ?? null;
    // Exact matches precede ambiguous prefixes and substrings.
    const normalized = trimmed.toLowerCase();
    return [first.externalTeamId, first.displayName, ...first.aliases]
      .some((name) => name.toLowerCase() === normalized) ? first : null;
  }

  addSubscription(input: AddSubscriptionInput): AddSubscriptionResult {
    const now = new Date().toISOString();
    const insertResult = this.insertSubscriptionStmt.run(
      input.guildId,
      input.leagueCode,
      input.externalTeamId,
      input.canonicalName,
      input.addedById,
      input.addedByName,
      now
    );

    const subscription = this.getSubscription(
      input.guildId,
      input.leagueCode,
      input.externalTeamId
    );
    if (!subscription) {
      throw new Error('Failed to read subscription immediately after insert');
    }

    return {
      created: insertResult.changes > 0,
      subscription,
    };
  }

  getSubscription(
    guildId: string,
    leagueCode: LeagueCode,
    externalTeamId: string
  ): TeamSubscription | null {
    const row = this.getSubscriptionStmt.get(guildId, leagueCode, externalTeamId) as
      | SubscriptionRow
      | undefined;

    return row ? mapSubscriptionRow(row) : null;
  }

  findSubscriptionByQuery(
    guildId: string,
    leagueCode: LeagueCode,
    rawInput: string
  ): TeamSubscription | null {
    const trimmed = rawInput.trim();
    if (!trimmed) {
      return null;
    }

    const byId = this.getSubscription(guildId, leagueCode, trimmed);
    if (byId) {
      return byId;
    }

    const normalized = trimmed.toLowerCase();
    const subs = this.listSubscriptions(guildId, leagueCode);
    const exact = subs.find(
      (sub) =>
        sub.externalTeamId.toLowerCase() === normalized ||
        sub.canonicalName.toLowerCase() === normalized
    );
    if (exact) {
      return exact;
    }

    const matches = this.searchSubscriptions(guildId, leagueCode, trimmed, 2);
    return matches.length === 1 ? (matches[0] ?? null) : null;
  }

  removeSubscription(
    guildId: string,
    leagueCode: LeagueCode,
    externalTeamId: string
  ): TeamSubscription | null {
    const row = this.deleteSubscriptionStmt.get(guildId, leagueCode, externalTeamId) as
      | SubscriptionRow
      | undefined;

    return row ? mapSubscriptionRow(row) : null;
  }

  listSubscriptions(guildId: string, leagueCode?: LeagueCode): TeamSubscription[] {
    const rows = leagueCode
      ? (this.listSubscriptionsByLeagueStmt.all(guildId, leagueCode) as SubscriptionRow[])
      : (this.listAllSubscriptionsStmt.all(guildId) as SubscriptionRow[]);

    return rows.map(mapSubscriptionRow);
  }

  searchSubscriptions(
    guildId: string,
    leagueCode: LeagueCode,
    query: string,
    limit: number = 25
  ): TeamSubscription[] {
    const cappedLimit = Math.max(1, Math.min(limit, 25));
    const normalized = query.trim().toLowerCase();
    const subs = this.listSubscriptions(guildId, leagueCode);

    if (!normalized) {
      return subs.slice(0, cappedLimit);
    }

    const aliasesByTeamId = this.getCatalogAliasesByLeague(leagueCode);

    const filtered = subs.filter((sub) => {
      if (
        sub.canonicalName.toLowerCase().includes(normalized) ||
        sub.externalTeamId.toLowerCase().includes(normalized)
      ) {
        return true;
      }
      const aliases = aliasesByTeamId.get(sub.externalTeamId);
      return aliases ? aliases.some((alias) => alias.includes(normalized)) : false;
    });

    return filtered.slice(0, cappedLimit);
  }
}
