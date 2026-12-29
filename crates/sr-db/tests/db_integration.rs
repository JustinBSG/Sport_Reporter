use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Duration, Utc};
use rusqlite::Connection;
use sr_core::domain::{CanonicalMatch, LeagueCode, MatchStatus, TrackedMatchState};
use sr_db::{
    default_team_catalog, export_config_json, import_config_json, init_database, run_daily_backup,
    AddSubscriptionInput, ConfigImportActor, DailyBackupOptions, HealthRepository, MatchRepository,
    NewsCategory, NewsRepository, NewsStreamKey, SeenNewsEntry, SettingsRepository,
    SubscriptionRepository, DEFAULT_TEAM_CATALOG, SEEN_NEWS_RETENTION_DAYS,
};

static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "sport-reporter-{prefix}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn migrations_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations")
}

fn seed_catalog_ts_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/data/seedCatalog.ts")
}

fn parse_ts_time(iso: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(iso)
        .expect("valid rfc3339")
        .with_timezone(&Utc)
}

fn make_match(
    league: LeagueCode,
    ext_id: &str,
    dedup_key: &str,
    home_id: &str,
    away_id: &str,
    scheduled_start_utc: &str,
) -> CanonicalMatch {
    CanonicalMatch {
        league_code: league,
        source: "test".to_owned(),
        competition_slug: None,
        external_match_id: ext_id.to_owned(),
        dedup_key: dedup_key.to_owned(),
        tournament_name: "Test League".to_owned(),
        home_team_id: home_id.to_owned(),
        away_team_id: away_id.to_owned(),
        home_name: format!("Home {home_id}"),
        away_name: format!("Away {away_id}"),
        scheduled_start_utc: scheduled_start_utc.to_owned(),
        status: MatchStatus::Scheduled,
        period: None,
        display_clock: None,
        status_detail_name: None,
        result: None,
    }
}

fn table_columns(conn: &Connection, table: &str) -> BTreeSet<String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .expect("table_info");
    stmt.query_map([], |row| row.get::<_, String>(1))
        .expect("query cols")
        .map(|r| r.expect("col name"))
        .collect()
}

#[test]
fn migrations_pragmas_and_schema_match_sql_files() {
    let tmp = TempDir::new("schema");
    let db_path = tmp.path().join("nested/sport_reporter.db");
    let backups_dir = tmp.path().join("backups");

    let db = init_database(&db_path, migrations_dir(), Some(&backups_dir)).expect("init db");
    {
        let conn = db.lock().expect("lock");
        let journal_mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .expect("journal_mode");
        let synchronous: i64 = conn
            .query_row("PRAGMA synchronous;", [], |r| r.get(0))
            .expect("synchronous");
        let foreign_keys: i64 = conn
            .query_row("PRAGMA foreign_keys;", [], |r| r.get(0))
            .expect("foreign_keys");
        let busy_timeout: i64 = conn
            .query_row("PRAGMA busy_timeout;", [], |r| r.get(0))
            .expect("busy_timeout");
        let cache_size: i64 = conn
            .query_row("PRAGMA cache_size;", [], |r| r.get(0))
            .expect("cache_size");

        assert_eq!(journal_mode.to_lowercase(), "wal");
        assert_eq!(synchronous, 1); // NORMAL
        assert_eq!(foreign_keys, 1);
        assert_eq!(busy_timeout, 5000);
        assert_eq!(cache_size, -2000);

        let applied: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT version FROM schema_migrations ORDER BY version ASC")
                .expect("migrations stmt");
            stmt.query_map([], |r| r.get(0))
                .expect("migrations rows")
                .map(|r| r.expect("migration version"))
                .collect()
        };
        assert_eq!(
            applied,
            vec![
                "001_init.sql",
                "002_release2_nba.sql",
                "003_poll_indexes.sql",
                "004_news_report_state.sql",
            ]
        );

        let tables: BTreeSet<String> = {
            let mut stmt = conn
                .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
                .expect("tables stmt");
            stmt.query_map([], |r| r.get(0))
                .expect("tables rows")
                .map(|r| r.expect("table name"))
                .collect()
        };
        let expected_tables: BTreeSet<String> = [
            "schema_migrations",
            "server_settings",
            "league_channel_routes",
            "subscriptions",
            "team_catalog",
            "tracked_matches",
            "dispatched_events",
            "provider_health",
            "config_audit_log",
            "seen_news_items",
            "news_report_state",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(tables, expected_tables);

        assert_eq!(
            table_columns(&conn, "server_settings"),
            [
                "guild_id",
                "default_channel_id",
                "health_channel_id",
                "news_channel_id",
                "updated_by",
                "updated_at"
            ]
            .into_iter()
            .map(str::to_owned)
            .collect()
        );
        assert_eq!(
            table_columns(&conn, "news_report_state"),
            [
                "guild_id",
                "stream_key",
                "last_checked_at",
                "last_reported_at"
            ]
            .into_iter()
            .map(str::to_owned)
            .collect()
        );

        let indexes: BTreeSet<String> = {
            let mut stmt = conn
                .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND name NOT LIKE 'sqlite_%'")
                .expect("indexes stmt");
            stmt.query_map([], |r| r.get(0))
                .expect("indexes rows")
                .map(|r| r.expect("index name"))
                .collect()
        };
        let expected_indexes: BTreeSet<String> = [
            "idx_subscriptions_guild_league",
            "idx_tracked_matches_league_start",
            "idx_config_audit_guild_created",
            "idx_seen_news_seen_at",
            "idx_tracked_window_end",
            "idx_tracked_live",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(indexes, expected_indexes);
    }

    // Re-open existing DB and confirm migration idempotency without creating spurious pre-migration backups
    drop(db);
    let reopened = init_database(&db_path, migrations_dir(), Some(&backups_dir)).expect("reopen");
    let backup_entries: Vec<_> = fs::read_dir(&backups_dir)
        .expect("read backups dir")
        .collect();
    assert!(backup_entries.is_empty());
    drop(reopened);
}

#[test]
fn pre_migration_backup_created_when_new_migration_pending() {
    let tmp = TempDir::new("premig");
    let db_path = tmp.path().join("sport_reporter.db");
    let backups_dir = tmp.path().join("backups");
    let custom_migrations = tmp.path().join("migrations");
    fs::create_dir_all(&custom_migrations).expect("mkdir migrations");
    fs::copy(
        migrations_dir().join("001_init.sql"),
        custom_migrations.join("001_init.sql"),
    )
    .expect("copy 001");

    let db1 = init_database(&db_path, &custom_migrations, Some(&backups_dir)).expect("init 1");
    db1.checkpoint_wal_truncate().expect("checkpoint");
    drop(db1);

    fs::write(
        custom_migrations.join("002_noop.sql"),
        "CREATE TABLE IF NOT EXISTS _test_noop (id INTEGER PRIMARY KEY);",
    )
    .expect("write 002");

    let db2 = init_database(&db_path, &custom_migrations, Some(&backups_dir)).expect("init 2");
    drop(db2);

    let names: Vec<String> = fs::read_dir(&backups_dir)
        .expect("read backups")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names
        .iter()
        .any(|n| n.starts_with("pre_migration_002_noop_")));
}

#[test]
fn settings_repository_crud_routing_and_audit() {
    let tmp = TempDir::new("settings");
    let db_path = tmp.path().join("sport_reporter.db");
    let backups_dir = tmp.path().join("backups");

    let db = init_database(&db_path, migrations_dir(), Some(&backups_dir)).expect("init");
    let repo = SettingsRepository::new(db.clone());

    assert_eq!(repo.get_server_settings("guild-1").expect("get"), None);
    assert_eq!(
        repo.resolve_channel_for_league("guild-1", LeagueCode::Nba)
            .expect("resolve"),
        None
    );
    assert_eq!(
        repo.resolve_news_channel("guild-1", Some(LeagueCode::Nba))
            .expect("resolve news"),
        None
    );

    let s1 = repo
        .set_default_channel("guild-1", "chan-default", "Justin")
        .expect("set default");
    assert_eq!(s1.default_channel_id.as_deref(), Some("chan-default"));
    assert_eq!(s1.health_channel_id, None);
    assert_eq!(s1.news_channel_id, None);

    let s2 = repo
        .set_health_channel("guild-1", Some("chan-health"), "Justin")
        .expect("set health");
    assert_eq!(s2.default_channel_id.as_deref(), Some("chan-default"));
    assert_eq!(s2.health_channel_id.as_deref(), Some("chan-health"));

    let s3 = repo
        .set_news_channel("guild-1", Some("chan-news"), "Justin")
        .expect("set news");
    assert_eq!(s3.news_channel_id.as_deref(), Some("chan-news"));

    repo.set_league_channel_route("guild-1", LeagueCode::Nba, "chan-nba", "Justin")
        .expect("route nba");
    repo.set_league_channel_route("guild-1", LeagueCode::Cs2, "chan-cs2", "Justin")
        .expect("route cs2");
    assert_eq!(
        repo.resolve_channel_for_league("guild-1", LeagueCode::Nba)
            .expect("resolve nba"),
        Some("chan-nba".to_owned())
    );
    assert_eq!(
        repo.resolve_channel_for_league("guild-1", LeagueCode::Epl)
            .expect("resolve epl"),
        Some("chan-default".to_owned())
    );

    let routes = repo.get_league_channel_routes("guild-1").expect("routes");
    assert_eq!(
        routes.iter().map(|r| r.league_code).collect::<Vec<_>>(),
        vec![LeagueCode::Cs2, LeagueCode::Nba]
    );

    // News channel priority: news_channel > league_override > default_channel
    assert_eq!(
        repo.resolve_news_channel("guild-1", Some(LeagueCode::Nba))
            .expect("news explicit"),
        Some("chan-news".to_owned())
    );
    repo.set_news_channel("guild-1", None, "Justin")
        .expect("clear news");
    assert_eq!(
        repo.resolve_news_channel("guild-1", Some(LeagueCode::Nba))
            .expect("news league fallback"),
        Some("chan-nba".to_owned())
    );
    assert_eq!(
        repo.resolve_news_channel("guild-1", Some(LeagueCode::Epl))
            .expect("news default fallback"),
        Some("chan-default".to_owned())
    );

    assert!(repo
        .delete_league_channel_route("guild-1", LeagueCode::Nba)
        .expect("del 1"));
    assert!(!repo
        .delete_league_channel_route("guild-1", LeagueCode::Nba)
        .expect("del 2"));
    assert_eq!(
        repo.resolve_channel_for_league("guild-1", LeagueCode::Nba)
            .expect("resolve after del"),
        Some("chan-default".to_owned())
    );

    repo.record_audit("guild-1", "u1", "Justin", "first", "details 1")
        .expect("audit 1");
    repo.record_audit("guild-1", "u2", "Alex", "second", "details 2")
        .expect("audit 2");
    let recent = repo.list_recent_audit("guild-1", 1).expect("list audit");
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].action, "second");

    // Checkpoint and reopen
    db.checkpoint_wal_truncate().expect("checkpoint");
    drop(db);
    let reopened = init_database(&db_path, migrations_dir(), Some(&backups_dir)).expect("reopen");
    let reopened_repo = SettingsRepository::new(reopened);
    assert_eq!(
        reopened_repo
            .get_server_settings("guild-1")
            .expect("get reopened")
            .and_then(|s| s.default_channel_id),
        Some("chan-default".to_owned())
    );
}

#[test]
fn seed_catalog_matches_ts_verbatim_and_subscription_repo_search_and_crud() {
    let ts_source = fs::read_to_string(seed_catalog_ts_path()).expect("read seedCatalog.ts");
    let mut ts_entries = Vec::new();
    for line in ts_source.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("{ leagueCode:") {
            continue;
        }
        let league_start = trimmed.find("leagueCode: '").expect("leagueCode") + 13;
        let league_end = league_start + trimmed[league_start..].find('\'').expect("end league");
        let league: LeagueCode = trimmed[league_start..league_end]
            .parse()
            .expect("parse league");

        let id_start = trimmed.find("externalTeamId: '").expect("ext id") + 17;
        let id_end = id_start + trimmed[id_start..].find('\'').expect("end id");
        let ext_id = trimmed[id_start..id_end].to_owned();

        let name_key = "displayName: ";
        let name_pos = trimmed.find(name_key).expect("displayName") + name_key.len();
        let quote = trimmed.as_bytes()[name_pos] as char;
        let name_end = name_pos + 1 + trimmed[name_pos + 1..].find(quote).expect("end name");
        let display_name = trimmed[name_pos + 1..name_end].to_owned();

        let aliases_start = trimmed.find("aliases: [").expect("aliases") + 10;
        let aliases_end = aliases_start + trimmed[aliases_start..].find(']').expect("end aliases");
        let aliases_inner = &trimmed[aliases_start..aliases_end];
        let aliases: Vec<String> = aliases_inner
            .split(',')
            .map(|part| part.trim().trim_matches('\''))
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect();

        ts_entries.push((league, ext_id, display_name, aliases));
    }

    assert_eq!(ts_entries.len(), 176);
    assert_eq!(DEFAULT_TEAM_CATALOG.len(), ts_entries.len());
    for (idx, (rs, ts)) in DEFAULT_TEAM_CATALOG
        .iter()
        .zip(ts_entries.iter())
        .enumerate()
    {
        let rs_aliases: Vec<String> = rs.aliases.iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(
            (
                rs.league_code,
                rs.external_team_id.to_owned(),
                rs.display_name.to_owned(),
                rs_aliases
            ),
            ts.clone(),
            "catalog mismatch at index {idx}"
        );
    }

    let db = init_database(":memory:", migrations_dir(), None).expect("init mem");
    let repo = SubscriptionRepository::new(db);
    let catalog = default_team_catalog();
    assert_eq!(repo.seed_team_catalog(&catalog).expect("seed 1"), 176);
    assert_eq!(repo.seed_team_catalog(&catalog).expect("seed 2"), 176);

    assert_eq!(
        repo.list_catalog_by_league(LeagueCode::Nba)
            .expect("nba")
            .len(),
        30
    );
    assert_eq!(
        repo.list_catalog_by_league(LeagueCode::Epl)
            .expect("epl")
            .len(),
        20
    );
    assert_eq!(
        repo.list_catalog_by_league(LeagueCode::Lol)
            .expect("lol")
            .len(),
        38
    );
    assert_eq!(
        repo.list_catalog_by_league(LeagueCode::Valorant)
            .expect("val")
            .len(),
        48
    );
    assert_eq!(
        repo.list_catalog_by_league(LeagueCode::Cs2)
            .expect("cs2")
            .len(),
        40
    );

    // Search capped at 25 and mutating returned aliases does not mutate cache
    assert_eq!(
        repo.search_catalog(LeagueCode::Nba, "", 100)
            .expect("cap")
            .len(),
        25
    );
    let mut team = repo
        .search_catalog(LeagueCode::Nba, "LAL", 5)
        .expect("lal")
        .remove(0);
    team.aliases.clear();
    assert!(!repo
        .search_catalog(LeagueCode::Nba, "LAL", 5)
        .expect("lal 2")[0]
        .aliases
        .is_empty());

    // Re-seeding invalidates search cache
    team.aliases = vec!["LAL".to_owned(), "New alias".to_owned()];
    repo.seed_team_catalog(&[team]).expect("reseed");
    assert_eq!(
        repo.search_catalog(LeagueCode::Nba, "new alias", 5)
            .expect("new alias")[0]
            .display_name,
        "Los Angeles Lakers"
    );

    // Ambiguous prefix returns None, exact aliases resolve across all 5 leagues
    assert_eq!(
        repo.find_catalog_team_by_query(LeagueCode::Epl, "Manchester")
            .expect("ambiguous"),
        None
    );
    let checks = [
        (LeagueCode::Nba, "LAL", "Los Angeles Lakers"),
        (LeagueCode::Nba, "GSW", "Golden State Warriors"),
        (LeagueCode::Epl, "Man Utd", "Manchester United"),
        (LeagueCode::Epl, "Spurs", "Tottenham Hotspur"),
        (LeagueCode::Lol, "HLE", "Hanwha Life Esports"),
        (LeagueCode::Lol, "GEN", "Gen.G"),
        (LeagueCode::Valorant, "KRU", "KRÜ Visa"),
        (LeagueCode::Valorant, "LEV", "Leviatán Esports"),
        (LeagueCode::Cs2, "NAVI", "Natus Vincere"),
        (LeagueCode::Cs2, "MongolZ", "The MongolZ"),
    ];
    for (league, query, expected) in checks {
        assert_eq!(
            repo.find_catalog_team_by_query(league, query)
                .expect("find")
                .map(|t| t.display_name),
            Some(expected.to_owned()),
            "lookup failed for {league:?} {query}"
        );
    }

    // Subscription CRUD + duplicate prevention + alias search + find_subscription_by_query
    let first = repo
        .add_subscription(&AddSubscriptionInput {
            guild_id: "guild-1".to_owned(),
            league_code: LeagueCode::Lol,
            external_team_id: "t1".to_owned(),
            canonical_name: "T1".to_owned(),
            added_by_id: "u1".to_owned(),
            added_by_name: "Justin".to_owned(),
        })
        .expect("add 1");
    assert!(first.created);
    let dup = repo
        .add_subscription(&AddSubscriptionInput {
            guild_id: "guild-1".to_owned(),
            league_code: LeagueCode::Lol,
            external_team_id: "t1".to_owned(),
            canonical_name: "T1".to_owned(),
            added_by_id: "u2".to_owned(),
            added_by_name: "Alex".to_owned(),
        })
        .expect("add dup");
    assert!(!dup.created);
    assert_eq!(dup.subscription.added_by_name, "Justin");

    repo.add_subscription(&AddSubscriptionInput {
        guild_id: "guild-1".to_owned(),
        league_code: LeagueCode::Nba,
        external_team_id: "13".to_owned(),
        canonical_name: "Los Angeles Lakers".to_owned(),
        added_by_id: "u2".to_owned(),
        added_by_name: "Alex".to_owned(),
    })
    .expect("add lakers");

    assert_eq!(
        repo.list_subscriptions("guild-1", None)
            .expect("list all")
            .len(),
        2
    );
    assert_eq!(
        repo.list_subscriptions("guild-1", Some(LeagueCode::Lol))
            .expect("list lol")
            .len(),
        1
    );
    assert_eq!(
        repo.search_subscriptions("guild-1", LeagueCode::Nba, "new alias", 10)
            .expect("search sub alias")
            .len(),
        1
    );
    assert_eq!(
        repo.find_subscription_by_query("guild-1", LeagueCode::Nba, "lakers")
            .expect("find sub")
            .map(|s| s.external_team_id),
        Some("13".to_owned())
    );
    assert_eq!(
        repo.remove_subscription("guild-1", LeagueCode::Nba, "13")
            .expect("remove")
            .map(|s| s.canonical_name),
        Some("Los Angeles Lakers".to_owned())
    );
    assert_eq!(
        repo.remove_subscription("guild-1", LeagueCode::Nba, "13")
            .expect("remove missing"),
        None
    );
}

#[test]
fn match_repository_active_window_indexes_and_dispatched_events() {
    let db = init_database(":memory:", migrations_dir(), None).expect("init mem");
    let sub_repo = SubscriptionRepository::new(db.clone());
    let match_repo = MatchRepository::new(db.clone());

    sub_repo
        .add_subscription(&AddSubscriptionInput {
            guild_id: "guild-1".to_owned(),
            league_code: LeagueCode::Nba,
            external_team_id: "13".to_owned(),
            canonical_name: "Los Angeles Lakers".to_owned(),
            added_by_id: "u1".to_owned(),
            added_by_name: "Justin".to_owned(),
        })
        .expect("sub");

    let now = parse_ts_time("2026-12-15T20:00:00.000Z");
    let fixtures = vec![
        make_match(
            LeagueCode::Nba,
            "m-live",
            "nba:live",
            "13",
            "2",
            "2026-12-15T19:00:00.000Z",
        ),
        make_match(
            LeagueCode::Nba,
            "m-soon",
            "nba:soon",
            "13",
            "4",
            "2026-12-15T21:00:00.000Z",
        ),
        make_match(
            LeagueCode::Nba,
            "m-far",
            "nba:far",
            "13",
            "5",
            "2026-12-15T22:00:00.000Z",
        ),
        make_match(
            LeagueCode::Nba,
            "m-old",
            "nba:old",
            "13",
            "6",
            "2026-12-15T12:00:00.000Z",
        ),
        make_match(
            LeagueCode::Nba,
            "m-post",
            "nba:post",
            "7",
            "13",
            "2026-12-15T10:00:00.000Z",
        ),
        make_match(
            LeagueCode::Nba,
            "m-unsub",
            "nba:unsub",
            "1",
            "2",
            "2026-12-15T20:30:00.000Z",
        ),
        make_match(
            LeagueCode::Nba,
            "m-term",
            "nba:term",
            "13",
            "8",
            "2026-12-15T18:00:00.000Z",
        ),
    ];
    match_repo
        .sync_schedule(&fixtures, |m| {
            if m.dedup_key == "nba:live" {
                TrackedMatchState::InProgress
            } else if m.dedup_key == "nba:post" {
                TrackedMatchState::Postponed
            } else if m.dedup_key == "nba:term" {
                TrackedMatchState::FinalSent
            } else {
                TrackedMatchState::Scheduled
            }
        })
        .expect("sync");
    assert_eq!(match_repo.count_tracked_matches().expect("count"), 7);

    // Pin updated_at values to test both window-end branches cleanly
    match_repo
        .update_match_state(
            "nba:old",
            TrackedMatchState::Scheduled,
            0,
            "{}",
            Some("2026-12-15T12:00:00.000Z"),
        )
        .expect("pin old");
    match_repo
        .update_match_state(
            "nba:post",
            TrackedMatchState::Postponed,
            0,
            "{}",
            Some("2026-12-15T19:00:00.000Z"),
        )
        .expect("pin post");
    match_repo
        .update_match_state(
            "nba:live",
            TrackedMatchState::InProgress,
            1,
            "{\"score\":\"90-88\"}",
            Some("2026-12-15T19:55:00.000Z"),
        )
        .expect("pin live");

    // Upserting a terminal match must not overwrite it
    let mut updated_term = make_match(
        LeagueCode::Nba,
        "m-term",
        "nba:term",
        "13",
        "8",
        "2026-12-15T23:59:00.000Z",
    );
    updated_term.tournament_name = "Changed".to_owned();
    let kept = match_repo
        .upsert_scheduled_match(&updated_term, TrackedMatchState::Scheduled)
        .expect("upsert terminal");
    assert_eq!(kept.status, TrackedMatchState::FinalSent);
    assert_eq!(kept.tournament_name, "Test League");

    assert_eq!(
        match_repo
            .get_by_external_match_id(LeagueCode::Nba, "m-live")
            .expect("by ext")
            .map(|m| m.dedup_key),
        Some("nba:live".to_owned())
    );

    let active = match_repo
        .list_active_window_matches("guild-1", LeagueCode::Nba, now)
        .expect("active window");
    let active_keys: Vec<_> = active.iter().map(|m| m.dedup_key.as_str()).collect();
    assert_eq!(active_keys, vec!["nba:post", "nba:live", "nba:soon"]);

    let live = match_repo.list_live_matches("guild-1").expect("live");
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].league_code, LeagueCode::Nba);
    assert_eq!(live[0].last_payload_json, "{\"score\":\"90-88\"}");

    let upcoming = match_repo
        .list_upcoming_tracked_matches_for_guild("guild-1", 10, now)
        .expect("upcoming");
    let upcoming_keys: Vec<_> = upcoming.iter().map(|m| m.dedup_key.as_str()).collect();
    assert_eq!(upcoming_keys, vec!["nba:live", "nba:soon", "nba:far"]);

    assert!(match_repo
        .has_recent_match_within_hours(LeagueCode::Nba, "13", 24.0, now)
        .expect("recent yes"));
    assert!(!match_repo
        .has_recent_match_within_hours(LeagueCode::Nba, "99", 24.0, now)
        .expect("recent no"));

    // Verify SQLite uses the partial indexes from 003_poll_indexes.sql
    {
        let conn = db.lock().expect("lock");
        let seconds = (now.timestamp_millis() as f64) / 1000.0;
        let plan_sql = "EXPLAIN QUERY PLAN
            SELECT id FROM tracked_matches tm
            WHERE league_code = ?1 AND status IN ('IN_PROGRESS', 'FINAL_PENDING')
              AND EXISTS (SELECT 1 FROM subscriptions s WHERE s.guild_id = ?2 AND s.league_code = tm.league_code AND s.external_team_id IN (tm.home_team_id, tm.away_team_id))
            UNION ALL
            SELECT id FROM tracked_matches tm
            WHERE league_code = ?1 AND status IN ('SCHEDULED', 'POSTPONED')
              AND max(unixepoch(scheduled_start_utc, 'subsec') + 21600,
                      coalesce(unixepoch(updated_at, 'subsec'), 0) + 7200) >= ?3
              AND unixepoch(scheduled_start_utc, 'subsec') <= ?4
              AND EXISTS (SELECT 1 FROM subscriptions s WHERE s.guild_id = ?2 AND s.league_code = tm.league_code AND s.external_team_id IN (tm.home_team_id, tm.away_team_id))";
        let mut stmt = conn.prepare(plan_sql).expect("explain");
        let plans: Vec<String> = stmt
            .query_map(
                rusqlite::params!["nba", "guild-1", seconds, seconds + 4500.0],
                |r| r.get::<_, String>(3),
            )
            .expect("explain rows")
            .map(|r| r.expect("detail"))
            .collect();
        let combined = plans.join(" | ");
        assert!(
            combined.contains("idx_tracked_live"),
            "missing idx_tracked_live in plan: {combined}"
        );
        assert!(
            combined.contains("idx_tracked_window_end"),
            "missing idx_tracked_window_end in plan: {combined}"
        );
    }

    // Dispatched events idempotency & upsert
    assert!(!match_repo
        .has_dispatched_event("guild-1", "chan-1", "nba:live", "live_card")
        .expect("has 0"));
    assert!(match_repo
        .record_dispatched_event("guild-1", "chan-1", "nba:live", "live_card", Some("msg-1"))
        .expect("rec 1"));
    assert!(!match_repo
        .record_dispatched_event("guild-1", "chan-1", "nba:live", "live_card", Some("msg-2"))
        .expect("rec dup"));
    assert!(match_repo
        .has_dispatched_event("guild-1", "chan-1", "nba:live", "live_card")
        .expect("has 1"));
    assert_eq!(
        match_repo
            .get_dispatched_message_id("guild-1", "chan-1", "nba:live", "live_card")
            .expect("get msg"),
        Some("msg-1".to_owned())
    );
    match_repo
        .upsert_dispatched_event("guild-1", "chan-1", "nba:live", "live_card", Some("msg-3"))
        .expect("upsert");
    assert_eq!(
        match_repo
            .get_dispatched_message_id("guild-1", "chan-1", "nba:live", "live_card")
            .expect("get msg 3"),
        Some("msg-3".to_owned())
    );
}

#[test]
fn health_and_news_repositories() {
    let db = init_database(":memory:", migrations_dir(), None).expect("init mem");
    let health = HealthRepository::new(db.clone());
    let news = NewsRepository::new(db);

    let t0 = parse_ts_time("2026-12-15T10:00:00.000Z");
    let t1 = t0 + Duration::minutes(5);
    let t2 = t0 + Duration::minutes(10);

    assert_eq!(health.get_provider_health("espn").expect("none"), None);
    let long_err = format!("  line1\n\t{}  ", "x".repeat(350));
    let f1 = health
        .record_failure("espn", Some(503), &long_err, t0)
        .expect("fail 1");
    assert_eq!(f1.consecutive_failures, 1);
    assert_eq!(f1.last_http_status, Some(503));
    assert_eq!(f1.last_error_snippet.as_deref().map(str::len), Some(300));
    assert!(f1
        .last_error_snippet
        .as_deref()
        .unwrap()
        .starts_with("line1 "));

    let f2 = health
        .record_failure("espn", None, "   ", t1)
        .expect("fail 2");
    assert_eq!(f2.consecutive_failures, 2);
    assert_eq!(
        f2.last_error_snippet.as_deref(),
        Some("Unknown upstream error")
    );

    health.mark_alert_sent("espn", t1).expect("mark alert");
    let ok = health.record_success("espn", t2).expect("ok");
    assert_eq!(ok.consecutive_failures, 0);
    assert_eq!(ok.last_http_status, None);
    assert_eq!(ok.last_error_snippet, None);
    assert!(ok.last_error_at.is_some());
    assert!(ok.last_alert_sent_at.is_some());

    health.record_success("alpha", t2).expect("alpha");
    assert_eq!(
        health
            .list_provider_health()
            .expect("list")
            .iter()
            .map(|r| r.provider_name.as_str())
            .collect::<Vec<_>>(),
        vec!["alpha", "espn"]
    );

    // News seen dedup + 30-day pruning + report state
    assert!(!news.has_seen("k1").expect("has_seen"));
    assert!(news
        .mark_seen(
            "k1",
            NewsCategory::Transaction,
            "2026-12-15T09:00:00.000Z",
            t0
        )
        .expect("mark 1"));
    assert!(!news
        .mark_seen(
            "k1",
            NewsCategory::Transaction,
            "2026-12-15T09:00:00.000Z",
            t0
        )
        .expect("mark dup"));
    assert!(news
        .has_seen_any(&["k0", "k1"], 1)
        .expect("has_seen_any true"));
    assert!(!news
        .has_seen_any(&["k1", "k2"], 1)
        .expect("has_seen_any false"));

    assert_eq!(news.mark_seen_many(&[], t0).expect("empty batch"), 0);
    let inserted = news
        .mark_seen_many(
            &[SeenNewsEntry {
                item_keys: vec!["k1".to_owned(), "k2".to_owned(), "k3".to_owned()],
                category: NewsCategory::LolNews,
                published_at: "2026-12-15T09:00:00.000Z".to_owned(),
            }],
            t0 - Duration::days(31),
        )
        .expect("batch");
    assert_eq!(inserted, 2); // k1 already exists
    assert!(news
        .mark_seen(
            "k_boundary",
            NewsCategory::EplNews,
            "2026-11-15T10:00:00.000Z",
            t0 - Duration::days(SEEN_NEWS_RETENTION_DAYS)
        )
        .expect("boundary"));
    assert_eq!(news.prune_expired(t0).expect("prune"), 2); // k2, k3 (31 days old)
    assert!(news.has_seen("k1").expect("k1 kept"));
    assert!(news.has_seen("k_boundary").expect("boundary kept"));
    assert!(!news.has_seen("k2").expect("k2 pruned"));

    assert_eq!(
        news.get_report_state("guild-1", NewsStreamKey::NbaDigest)
            .expect("state none"),
        None
    );
    news.record_report_run("guild-1", NewsStreamKey::NbaDigest, t0, true)
        .expect("run sent");
    let st1 = news
        .get_report_state("guild-1", NewsStreamKey::NbaDigest)
        .expect("state 1")
        .expect("some");
    assert_eq!(st1.last_checked_at, "2026-12-15T10:00:00.000Z");
    assert_eq!(
        st1.last_reported_at.as_deref(),
        Some("2026-12-15T10:00:00.000Z")
    );
    news.record_report_run("guild-1", NewsStreamKey::NbaDigest, t1, false)
        .expect("run not sent");
    let st2 = news
        .get_report_state("guild-1", NewsStreamKey::NbaDigest)
        .expect("state 2")
        .expect("some");
    assert_eq!(st2.last_checked_at, "2026-12-15T10:05:00.000Z");
    assert_eq!(
        st2.last_reported_at.as_deref(),
        Some("2026-12-15T10:00:00.000Z")
    );
}

#[test]
fn daily_backup_pruning_and_config_export_import_round_trip() {
    let tmp = TempDir::new("backup");
    let db_path = tmp.path().join("sport_reporter.db");
    let backups_dir = tmp.path().join("backups");

    let db = init_database(&db_path, migrations_dir(), Some(&backups_dir)).expect("init");
    let settings = SettingsRepository::new(db.clone());
    settings
        .set_default_channel("guild-1", "chan-main", "Justin")
        .expect("default");

    fs::create_dir_all(&backups_dir).expect("mkdir");
    fs::write(
        backups_dir.join("sport_reporter_2026-12-01.db"),
        "old-backup",
    )
    .expect("old");
    fs::write(backups_dir.join("sport_reporter_2026-12-08.db"), "boundary").expect("boundary");
    fs::write(backups_dir.join("sport_reporter_2026-12-10.db"), "recent").expect("recent");
    fs::write(backups_dir.join("sport_reporter_2026-99-99.db"), "bad-date").expect("bad-date");
    fs::write(backups_dir.join("notes.txt"), "keep-me").expect("notes");

    let result = run_daily_backup(
        &db,
        &backups_dir,
        DailyBackupOptions {
            retention_days: Some(7),
            now: Some(parse_ts_time("2026-12-15T04:00:00.000Z")),
        },
    )
    .expect("daily backup");

    assert_eq!(
        result.backup_path.file_name().and_then(|s| s.to_str()),
        Some("sport_reporter_2026-12-15.db")
    );
    assert!(result.backup_path.exists());
    assert_eq!(result.pruned_files, vec!["sport_reporter_2026-12-01.db"]);
    assert!(!backups_dir.join("sport_reporter_2026-12-01.db").exists());
    assert!(backups_dir.join("sport_reporter_2026-12-08.db").exists());
    assert!(backups_dir.join("sport_reporter_2026-12-10.db").exists());
    assert!(backups_dir.join("sport_reporter_2026-99-99.db").exists());
    assert!(backups_dir.join("notes.txt").exists());

    let snapshot_conn = Connection::open(&result.backup_path).expect("open snapshot");
    let snap_default: String = snapshot_conn
        .query_row(
            "SELECT default_channel_id FROM server_settings WHERE guild_id = 'guild-1'",
            [],
            |r| r.get(0),
        )
        .expect("query snapshot");
    assert_eq!(snap_default, "chan-main");

    // Portable JSON config export/import round-trip
    let db1 = init_database(":memory:", migrations_dir(), None).expect("db1");
    let db2 = init_database(":memory:", migrations_dir(), None).expect("db2");
    let s1 = SettingsRepository::new(db1.clone());
    let sub1 = SubscriptionRepository::new(db1);
    s1.set_default_channel("guild-1", "chan-default", "Justin")
        .expect("def");
    s1.set_health_channel("guild-1", Some("chan-health"), "Justin")
        .expect("health");
    s1.set_news_channel("guild-1", Some("chan-news"), "Justin")
        .expect("news");
    s1.set_league_channel_route("guild-1", LeagueCode::Nba, "chan-nba", "Justin")
        .expect("route");
    sub1.add_subscription(&AddSubscriptionInput {
        guild_id: "guild-1".to_owned(),
        league_code: LeagueCode::Lol,
        external_team_id: "t1".to_owned(),
        canonical_name: "T1".to_owned(),
        added_by_id: "u1".to_owned(),
        added_by_name: "Justin".to_owned(),
    })
    .expect("sub t1");
    sub1.add_subscription(&AddSubscriptionInput {
        guild_id: "guild-1".to_owned(),
        league_code: LeagueCode::Nba,
        external_team_id: "13".to_owned(),
        canonical_name: "Los Angeles Lakers".to_owned(),
        added_by_id: "u2".to_owned(),
        added_by_name: "Alex".to_owned(),
    })
    .expect("sub lal");

    let exported = export_config_json(
        &s1,
        &sub1,
        "guild-1",
        parse_ts_time("2026-12-15T04:00:00.000Z"),
    )
    .expect("export");

    let s2 = SettingsRepository::new(db2.clone());
    let sub2 = SubscriptionRepository::new(db2.clone());
    s2.set_default_channel("guild-1", "old-chan", "OldUser")
        .expect("old def");
    sub2.add_subscription(&AddSubscriptionInput {
        guild_id: "guild-1".to_owned(),
        league_code: LeagueCode::Epl,
        external_team_id: "359".to_owned(),
        canonical_name: "Arsenal".to_owned(),
        added_by_id: "u9".to_owned(),
        added_by_name: "OldUser".to_owned(),
    })
    .expect("old sub");

    let actor = ConfigImportActor {
        id: "u1".to_owned(),
        name: "Justin".to_owned(),
    };
    let summary = import_config_json(&db2, "guild-1", &exported, &actor).expect("import");
    assert_eq!(summary.restored_routes, 1);
    assert_eq!(summary.restored_subscriptions, 2);
    assert_eq!(summary.default_channel_id.as_deref(), Some("chan-default"));
    assert_eq!(summary.health_channel_id.as_deref(), Some("chan-health"));
    assert_eq!(
        s2.get_server_settings("guild-1")
            .expect("s2")
            .and_then(|s| s.news_channel_id),
        Some("chan-news".to_owned())
    );
    assert_eq!(
        s2.resolve_channel_for_league("guild-1", LeagueCode::Nba)
            .expect("nba"),
        Some("chan-nba".to_owned())
    );
    assert_eq!(
        sub2.list_subscriptions("guild-1", None)
            .expect("subs")
            .into_iter()
            .map(|s| s.canonical_name)
            .collect::<Vec<_>>(),
        vec!["T1", "Los Angeles Lakers"]
    );

    // Invalid payloads reject cleanly without mutating existing state
    assert!(import_config_json(&db2, "guild-1", "{bad json", &actor).is_err());
    assert!(import_config_json(&db2, "guild-1", r#"{"version":99,"exportedAt":"x","guildId":"g","settings":{"defaultChannelId":null,"healthChannelId":null},"leagueRoutes":[],"subscriptions":[]}"#, &actor).is_err());
    assert_eq!(
        sub2.list_subscriptions("guild-1", None)
            .expect("subs unchanged")
            .len(),
        2
    );
    assert_eq!(
        s2.get_server_settings("guild-1")
            .expect("s2 unchanged")
            .and_then(|s| s.default_channel_id),
        Some("chan-default".to_owned())
    );
}
