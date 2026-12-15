CREATE TABLE IF NOT EXISTS schema_migrations (
  version TEXT PRIMARY KEY,
  applied_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS server_settings (
  guild_id TEXT PRIMARY KEY,
  default_channel_id TEXT,
  health_channel_id TEXT,
  updated_by TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS league_channel_routes (
  guild_id TEXT NOT NULL,
  league_code TEXT NOT NULL,
  channel_id TEXT NOT NULL,
  updated_by TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  PRIMARY KEY (guild_id, league_code)
);

CREATE TABLE IF NOT EXISTS subscriptions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  guild_id TEXT NOT NULL,
  league_code TEXT NOT NULL,
  external_team_id TEXT NOT NULL,
  canonical_name TEXT NOT NULL,
  added_by_id TEXT NOT NULL,
  added_by_name TEXT NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE (guild_id, league_code, external_team_id)
);

CREATE TABLE IF NOT EXISTS team_catalog (
  league_code TEXT NOT NULL,
  external_team_id TEXT NOT NULL,
  display_name TEXT NOT NULL,
  aliases_json TEXT NOT NULL DEFAULT '[]',
  updated_at TEXT NOT NULL,
  PRIMARY KEY (league_code, external_team_id)
);

CREATE TABLE IF NOT EXISTS tracked_matches (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  league_code TEXT NOT NULL,
  source TEXT NOT NULL,
  external_match_id TEXT NOT NULL,
  dedup_key TEXT NOT NULL UNIQUE,
  tournament_name TEXT NOT NULL,
  home_team_id TEXT NOT NULL,
  away_team_id TEXT NOT NULL,
  home_name TEXT NOT NULL,
  away_name TEXT NOT NULL,
  scheduled_start_utc TEXT NOT NULL,
  status TEXT NOT NULL,
  final_confirm_count INTEGER NOT NULL DEFAULT 0,
  last_payload_json TEXT NOT NULL DEFAULT '{}',
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS dispatched_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  guild_id TEXT NOT NULL,
  channel_id TEXT NOT NULL,
  match_dedup_key TEXT NOT NULL,
  event_type TEXT NOT NULL,
  discord_message_id TEXT,
  sent_at TEXT NOT NULL,
  UNIQUE (guild_id, channel_id, match_dedup_key, event_type)
);

CREATE TABLE IF NOT EXISTS provider_health (
  provider_name TEXT PRIMARY KEY,
  last_success_at TEXT,
  last_error_at TEXT,
  consecutive_failures INTEGER NOT NULL DEFAULT 0,
  last_http_status INTEGER,
  last_error_snippet TEXT,
  last_alert_sent_at TEXT
);

CREATE TABLE IF NOT EXISTS config_audit_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  guild_id TEXT NOT NULL,
  actor_id TEXT NOT NULL,
  actor_name TEXT NOT NULL,
  action TEXT NOT NULL,
  details TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_subscriptions_guild_league
  ON subscriptions (guild_id, league_code);

CREATE INDEX IF NOT EXISTS idx_tracked_matches_league_start
  ON tracked_matches (league_code, scheduled_start_utc);

CREATE INDEX IF NOT EXISTS idx_config_audit_guild_created
  ON config_audit_log (guild_id, created_at);
