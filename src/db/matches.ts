import type Database from 'better-sqlite3';
import type {
  CanonicalMatch,
  LeagueCode,
  TrackedMatchRecord,
  TrackedMatchState,
} from '../domain/types.js';

interface TrackedMatchRow {
  id: number;
  league_code: LeagueCode;
  source: string;
  external_match_id: string;
  dedup_key: string;
  tournament_name: string;
  home_team_id: string;
  away_team_id: string;
  home_name: string;
  away_name: string;
  scheduled_start_utc: string;
  status: TrackedMatchState;
  final_confirm_count: number;
  last_payload_json: string;
  updated_at: string;
}

function mapTrackedMatchRow(row: TrackedMatchRow): TrackedMatchRecord {
  return {
    id: row.id,
    leagueCode: row.league_code,
    source: row.source,
    externalMatchId: row.external_match_id,
    dedupKey: row.dedup_key,
    tournamentName: row.tournament_name,
    homeTeamId: row.home_team_id,
    awayTeamId: row.away_team_id,
    homeName: row.home_name,
    awayName: row.away_name,
    scheduledStartUtc: row.scheduled_start_utc,
    status: row.status,
    finalConfirmCount: row.final_confirm_count,
    lastPayloadJson: row.last_payload_json,
    updatedAt: row.updated_at,
  };
}

const TERMINAL_STATES = new Set<TrackedMatchState>([
  'FINAL_SENT',
  'FINAL_SKIPPED',
  'CANCELLED',
  'TIMED_OUT',
]);

export class MatchRepository {
  private readonly countStmt: Database.Statement;
  private readonly getByDedupStmt: Database.Statement;
  private readonly getByExternalStmt: Database.Statement;
  private readonly insertScheduledStmt: Database.Statement;
  private readonly updateScheduledStmt: Database.Statement;
  private readonly updateStateStmt: Database.Statement;
  private readonly listActiveWindowStmt: Database.Statement;
  private readonly listUpcomingStmt: Database.Statement;
  private readonly hasDispatchedStmt: Database.Statement;
  private readonly getDispatchedMsgStmt: Database.Statement;
  private readonly insertDispatchedStmt: Database.Statement;
  private readonly upsertDispatchedStmt: Database.Statement;
  private readonly hasRecentMatchStmt: Database.Statement;

  constructor(private readonly db: Database.Database) {
    this.countStmt = this.db.prepare('SELECT COUNT(*) AS count FROM tracked_matches');
    this.getByDedupStmt = this.db.prepare(
      `SELECT id, league_code, source, external_match_id, dedup_key, tournament_name,
              home_team_id, away_team_id, home_name, away_name, scheduled_start_utc,
              status, final_confirm_count, last_payload_json, updated_at
       FROM tracked_matches
       WHERE dedup_key = ?`
    );
    this.getByExternalStmt = this.db.prepare(
      `SELECT id, league_code, source, external_match_id, dedup_key, tournament_name,
              home_team_id, away_team_id, home_name, away_name, scheduled_start_utc,
              status, final_confirm_count, last_payload_json, updated_at
       FROM tracked_matches
       WHERE league_code = ? AND external_match_id = ?
       LIMIT 1`
    );
    this.insertScheduledStmt = this.db.prepare(
      `INSERT INTO tracked_matches (
         league_code, source, external_match_id, dedup_key, tournament_name,
         home_team_id, away_team_id, home_name, away_name, scheduled_start_utc,
         status, final_confirm_count, last_payload_json, updated_at
       )
       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, '{}', ?)`
    );
    this.updateScheduledStmt = this.db.prepare(
      `UPDATE tracked_matches
       SET source = ?,
           external_match_id = ?,
           tournament_name = ?,
           home_name = ?,
           away_name = ?,
           scheduled_start_utc = ?,
           updated_at = ?
       WHERE dedup_key = ?`
    );
    this.updateStateStmt = this.db.prepare(
      `UPDATE tracked_matches
       SET status = ?,
           final_confirm_count = ?,
           last_payload_json = ?,
           updated_at = ?
       WHERE dedup_key = ?`
    );
    this.listActiveWindowStmt = this.db.prepare(
      `SELECT DISTINCT tm.id, tm.league_code, tm.source, tm.external_match_id, tm.dedup_key,
              tm.tournament_name, tm.home_team_id, tm.away_team_id, tm.home_name, tm.away_name,
              tm.scheduled_start_utc, tm.status, tm.final_confirm_count, tm.last_payload_json, tm.updated_at
       FROM tracked_matches tm
       INNER JOIN subscriptions s
         ON s.guild_id = ?
        AND s.league_code = tm.league_code
        AND (s.external_team_id = tm.home_team_id OR s.external_team_id = tm.away_team_id)
       WHERE tm.league_code = ?
         AND tm.status NOT IN ('FINAL_SENT', 'FINAL_SKIPPED', 'CANCELLED', 'TIMED_OUT')
       ORDER BY tm.scheduled_start_utc ASC`
    );
    this.listUpcomingStmt = this.db.prepare(
      `SELECT DISTINCT tm.id, tm.league_code, tm.source, tm.external_match_id, tm.dedup_key, tm.tournament_name,
              tm.home_team_id, tm.away_team_id, tm.home_name, tm.away_name, tm.scheduled_start_utc,
              tm.status, tm.final_confirm_count, tm.last_payload_json, tm.updated_at
       FROM tracked_matches tm
       INNER JOIN subscriptions s
         ON s.guild_id = ?
         AND s.league_code = tm.league_code
         AND (s.external_team_id = tm.home_team_id OR s.external_team_id = tm.away_team_id)
       WHERE tm.status NOT IN ('FINAL_SENT', 'FINAL_SKIPPED', 'CANCELLED', 'TIMED_OUT')
         AND (tm.status IN ('IN_PROGRESS', 'FINAL_PENDING') OR tm.scheduled_start_utc >= ?)
       ORDER BY tm.scheduled_start_utc ASC
       LIMIT ?`
    );
    this.hasDispatchedStmt = this.db.prepare(
      `SELECT 1 FROM dispatched_events
       WHERE guild_id = ? AND channel_id = ? AND match_dedup_key = ? AND event_type = ?`
    );
    this.getDispatchedMsgStmt = this.db.prepare(
      `SELECT discord_message_id FROM dispatched_events
       WHERE guild_id = ? AND channel_id = ? AND match_dedup_key = ? AND event_type = ?`
    );
    this.insertDispatchedStmt = this.db.prepare(
      `INSERT OR IGNORE INTO dispatched_events (
         guild_id, channel_id, match_dedup_key, event_type, discord_message_id, sent_at
       )
       VALUES (?, ?, ?, ?, ?, ?)`
    );
    this.upsertDispatchedStmt = this.db.prepare(
      `INSERT INTO dispatched_events (
         guild_id, channel_id, match_dedup_key, event_type, discord_message_id, sent_at
       )
       VALUES (?, ?, ?, ?, ?, ?)
       ON CONFLICT(guild_id, channel_id, match_dedup_key, event_type) DO UPDATE SET
         discord_message_id = excluded.discord_message_id,
         sent_at = excluded.sent_at`
    );
    this.hasRecentMatchStmt = this.db.prepare(
      `SELECT 1 FROM tracked_matches
       WHERE league_code = ?
         AND (home_team_id = ? OR away_team_id = ?)
         AND status IN ('IN_PROGRESS', 'FINAL_PENDING', 'FINAL_SENT', 'FINAL_SKIPPED')
         AND scheduled_start_utc >= ?
         AND scheduled_start_utc <= ?
       LIMIT 1`
    );
  }

  countTrackedMatches(): number {
    const row = this.countStmt.get() as { count: number };
    return row.count;
  }

  getByDedupKey(dedupKey: string): TrackedMatchRecord | null {
    const row = this.getByDedupStmt.get(dedupKey) as TrackedMatchRow | undefined;
    return row ? mapTrackedMatchRow(row) : null;
  }

  getByExternalMatchId(
    leagueCode: LeagueCode,
    externalMatchId: string
  ): TrackedMatchRecord | null {
    const row = this.getByExternalStmt.get(leagueCode, externalMatchId) as
      | TrackedMatchRow
      | undefined;
    return row ? mapTrackedMatchRow(row) : null;
  }

  upsertScheduledMatch(
    match: CanonicalMatch,
    initialState: TrackedMatchState = 'SCHEDULED'
  ): TrackedMatchRecord {
    const now = new Date().toISOString();
    const existing = this.getByDedupKey(match.dedupKey);

    if (!existing) {
      this.insertScheduledStmt.run(
        match.leagueCode,
        match.source,
        match.externalMatchId,
        match.dedupKey,
        match.tournamentName,
        match.homeTeamId,
        match.awayTeamId,
        match.homeName,
        match.awayName,
        match.scheduledStartUtc,
        initialState,
        now
      );

      return this.getByDedupKey(match.dedupKey)!;
    }

    if (TERMINAL_STATES.has(existing.status)) {
      return existing;
    }

    this.updateScheduledStmt.run(
      match.source,
      match.externalMatchId,
      match.tournamentName,
      match.homeName,
      match.awayName,
      match.scheduledStartUtc,
      now,
      match.dedupKey
    );

    return this.getByDedupKey(match.dedupKey)!;
  }

  updateMatchState(
    dedupKey: string,
    state: TrackedMatchState,
    finalConfirmCount: number,
    lastPayloadJson: string,
    updatedAt: string = new Date().toISOString()
  ): void {
    this.updateStateStmt.run(state, finalConfirmCount, lastPayloadJson, updatedAt, dedupKey);
  }

  listActiveWindowMatches(
    guildId: string,
    leagueCode: LeagueCode,
    now: Date = new Date()
  ): TrackedMatchRecord[] {
    const rows = this.listActiveWindowStmt.all(guildId, leagueCode) as TrackedMatchRow[];

    const nowMs = now.getTime();
    const preWindowMs = 75 * 60 * 1000;
    const baseOverrunMs = 6 * 60 * 60 * 1000;
    const liveExtendMs = 2 * 60 * 60 * 1000;

    return rows.map(mapTrackedMatchRow).filter((match) => {
      if (match.status === 'IN_PROGRESS' || match.status === 'FINAL_PENDING') {
        return true;
      }

      const startMs = Date.parse(match.scheduledStartUtc);
      const updatedMs = Date.parse(match.updatedAt);
      if (Number.isNaN(startMs)) {
        return false;
      }

      const windowStart = startMs - preWindowMs;
      const windowEnd = Math.max(
        startMs + baseOverrunMs,
        Number.isNaN(updatedMs) ? 0 : updatedMs + liveExtendMs
      );
      return nowMs >= windowStart && nowMs <= windowEnd;
    });
  }

  listUpcomingTrackedMatchesForGuild(
    guildId: string,
    limit: number = 5,
    now: Date = new Date()
  ): TrackedMatchRecord[] {
    const lookbackIso = new Date(now.getTime() - 6 * 60 * 60 * 1000).toISOString();
    const rows = this.listUpcomingStmt.all(guildId, lookbackIso, limit) as TrackedMatchRow[];
    return rows.map(mapTrackedMatchRow);
  }

  hasDispatchedEvent(
    guildId: string,
    channelId: string,
    matchDedupKey: string,
    eventType: string
  ): boolean {
    const row = this.hasDispatchedStmt.get(guildId, channelId, matchDedupKey, eventType);
    return row !== undefined;
  }

  getDispatchedMessageId(
    guildId: string,
    channelId: string,
    matchDedupKey: string,
    eventType: string
  ): string | null {
    const row = this.getDispatchedMsgStmt.get(
      guildId,
      channelId,
      matchDedupKey,
      eventType
    ) as { discord_message_id: string | null } | undefined;
    return row?.discord_message_id ?? null;
  }

  recordDispatchedEvent(
    guildId: string,
    channelId: string,
    matchDedupKey: string,
    eventType: string,
    discordMessageId: string | null
  ): boolean {
    const result = this.insertDispatchedStmt.run(
      guildId,
      channelId,
      matchDedupKey,
      eventType,
      discordMessageId,
      new Date().toISOString()
    );

    return result.changes > 0;
  }

  upsertDispatchedEvent(
    guildId: string,
    channelId: string,
    matchDedupKey: string,
    eventType: string,
    discordMessageId: string | null
  ): void {
    this.upsertDispatchedStmt.run(
      guildId,
      channelId,
      matchDedupKey,
      eventType,
      discordMessageId,
      new Date().toISOString()
    );
  }

  hasRecentMatchWithinHours(
    leagueCode: LeagueCode,
    externalTeamId: string,
    hours: number = 24,
    now: Date = new Date()
  ): boolean {
    const windowStartIso = new Date(now.getTime() - hours * 60 * 60 * 1000).toISOString();
    const row = this.hasRecentMatchStmt.get(
      leagueCode,
      externalTeamId,
      externalTeamId,
      windowStartIso,
      now.toISOString()
    );
    return row !== undefined;
  }
}
