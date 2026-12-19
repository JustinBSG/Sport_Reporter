import type Database from 'better-sqlite3';
import type {
  CanonicalMatch,
  LeagueCode,
  TrackedMatchRecord,
  TrackedMatchState,
} from '../domain/types.js';

const MATCH_COLUMNS = `id, league_code AS leagueCode, source, external_match_id AS externalMatchId,
  dedup_key AS dedupKey, tournament_name AS tournamentName, home_team_id AS homeTeamId,
  away_team_id AS awayTeamId, home_name AS homeName, away_name AS awayName,
  scheduled_start_utc AS scheduledStartUtc, status, final_confirm_count AS finalConfirmCount,
  last_payload_json AS lastPayloadJson, updated_at AS updatedAt`;

const NON_TERMINAL = "status NOT IN ('FINAL_SENT', 'FINAL_SKIPPED', 'CANCELLED', 'TIMED_OUT')";
const SUBSCRIBED = `EXISTS (
  SELECT 1 FROM subscriptions s
  WHERE s.guild_id = @guildId AND s.league_code = tm.league_code
    AND s.external_team_id IN (tm.home_team_id, tm.away_team_id)
)`;

type LiveMatch = Pick<TrackedMatchRecord, 'leagueCode' | 'status' | 'lastPayloadJson'>;

export class MatchRepository {
  private readonly countStmt: Database.Statement;
  private readonly getByDedupStmt: Database.Statement;
  private readonly getByExternalStmt: Database.Statement;
  private readonly upsertScheduledStmt: Database.Statement;
  private readonly liveMatchesStmt: Database.Statement;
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
      `SELECT ${MATCH_COLUMNS} FROM tracked_matches WHERE dedup_key = ?`
    );
    this.getByExternalStmt = this.db.prepare(
      `SELECT ${MATCH_COLUMNS} FROM tracked_matches
       WHERE league_code = ? AND external_match_id = ? LIMIT 1`
    );
    this.upsertScheduledStmt = this.db.prepare(
      `INSERT INTO tracked_matches (
         league_code, source, external_match_id, dedup_key, tournament_name,
         home_team_id, away_team_id, home_name, away_name, scheduled_start_utc,
         status, final_confirm_count, last_payload_json, updated_at
       )
       VALUES (@leagueCode, @source, @externalMatchId, @dedupKey, @tournamentName,
               @homeTeamId, @awayTeamId, @homeName, @awayName, @scheduledStartUtc, ?, 0, '{}', ?)
       ON CONFLICT(dedup_key) DO UPDATE SET
         source = excluded.source,
         external_match_id = excluded.external_match_id,
         tournament_name = excluded.tournament_name,
         home_name = excluded.home_name,
         away_name = excluded.away_name,
         scheduled_start_utc = excluded.scheduled_start_utc,
         updated_at = excluded.updated_at
       WHERE ${NON_TERMINAL}`
    );
    this.updateStateStmt = this.db.prepare(
      `UPDATE tracked_matches
       SET status = ?,
           final_confirm_count = ?,
           last_payload_json = ?,
           updated_at = ?
       WHERE dedup_key = ?`
    );
    // Match the partial indexes in 003_poll_indexes. Old unsubscribed fixtures can
    // stay SCHEDULED forever, so seek by window end instead of scanning their history.
    this.listActiveWindowStmt = this.db.prepare(
      `SELECT ${MATCH_COLUMNS} FROM tracked_matches tm
       WHERE league_code = @leagueCode AND status IN ('IN_PROGRESS', 'FINAL_PENDING')
         AND ${SUBSCRIBED}
       UNION ALL
       SELECT ${MATCH_COLUMNS} FROM tracked_matches tm
       WHERE league_code = @leagueCode AND status IN ('SCHEDULED', 'POSTPONED')
         AND max(unixepoch(scheduled_start_utc, 'subsec') + 21600,
                 coalesce(unixepoch(updated_at, 'subsec'), 0) + 7200) >= @now
         AND unixepoch(scheduled_start_utc, 'subsec') <= @latestStart
         AND ${SUBSCRIBED}
       ORDER BY scheduledStartUtc`
    );
    this.liveMatchesStmt = this.db.prepare(
      `SELECT league_code AS leagueCode, status, last_payload_json AS lastPayloadJson
       FROM tracked_matches tm
       WHERE status IN ('IN_PROGRESS', 'FINAL_PENDING') AND ${SUBSCRIBED}`
    );
    this.listUpcomingStmt = this.db.prepare(
      `SELECT ${MATCH_COLUMNS} FROM tracked_matches tm
       WHERE ${NON_TERMINAL}
         AND (status IN ('IN_PROGRESS', 'FINAL_PENDING') OR scheduled_start_utc >= @since)
         AND ${SUBSCRIBED}
       ORDER BY scheduled_start_utc LIMIT @limit`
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
    return (this.getByDedupStmt.get(dedupKey) as TrackedMatchRecord | undefined) ?? null;
  }

  getByExternalMatchId(
    leagueCode: LeagueCode,
    externalMatchId: string
  ): TrackedMatchRecord | null {
    return (this.getByExternalStmt.get(leagueCode, externalMatchId) as TrackedMatchRecord | undefined) ?? null;
  }

  syncSchedule(
    matches: readonly CanonicalMatch[],
    initialState: (match: CanonicalMatch) => TrackedMatchState
  ): void {
    const now = new Date().toISOString();
    this.db.transaction(() => {
      for (const match of matches) {
        this.upsertScheduledStmt.run(match, initialState(match), now);
      }
    })();
  }

  upsertScheduledMatch(
    match: CanonicalMatch,
    initialState: TrackedMatchState = 'SCHEDULED'
  ): TrackedMatchRecord {
    const now = new Date().toISOString();
    this.upsertScheduledStmt.run(match, initialState, now);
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
    const seconds = now.getTime() / 1000;
    return this.listActiveWindowStmt.all({
      guildId,
      leagueCode,
      latestStart: seconds + 75 * 60,
      now: seconds,
    }) as TrackedMatchRecord[];
  }

  listLiveMatches(guildId: string): LiveMatch[] {
    return this.liveMatchesStmt.all({ guildId }) as LiveMatch[];
  }

  listUpcomingTrackedMatchesForGuild(
    guildId: string,
    limit: number = 5,
    now: Date = new Date()
  ): TrackedMatchRecord[] {
    const lookbackIso = new Date(now.getTime() - 6 * 60 * 60 * 1000).toISOString();
    return this.listUpcomingStmt.all({ guildId, since: lookbackIso, limit }) as TrackedMatchRecord[];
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
