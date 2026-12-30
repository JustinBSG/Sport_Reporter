use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use sr_core::domain::{BoxError, BoxFuture};
use sr_core::embed::Embed;
use sr_core::http::HttpFetchError;
use sr_db::{init_database, Database, HealthRepository, SettingsRepository};
use sr_engine::{AlertDispatcher, HealthWatchdog, HealthWatchdogOptions};

fn open_memory_db() -> Database {
    let migrations_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("migrations");
    init_database(":memory:", migrations_dir, None).expect("init db")
}

#[derive(Default)]
struct RecordingDispatcher {
    channel_calls: Mutex<Vec<(String, Embed, bool)>>,
    dm_calls: Mutex<Vec<(String, Embed)>>,
    fail_channel: bool,
}

impl AlertDispatcher for RecordingDispatcher {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: &'a Embed,
        silent: bool,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        let ch = channel_id.to_owned();
        let e = embed.clone();
        let fail = self.fail_channel;
        Box::pin(async move {
            self.channel_calls.lock().unwrap().push((ch, e, silent));
            if fail {
                return Err(
                    Box::new(std::io::Error::other("Missing channel permissions")) as BoxError,
                );
            }
            Ok(Some("alert-1".to_owned()))
        })
    }

    fn send_owner_dm<'a>(
        &'a self,
        user_id: &'a str,
        embed: &'a Embed,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        let uid = user_id.to_owned();
        let e = embed.clone();
        Box::pin(async move {
            self.dm_calls.lock().unwrap().push((uid, e));
            Ok(Some("dm-1".to_owned()))
        })
    }
}

fn box_io(msg: &str) -> BoxError {
    Box::new(std::io::Error::other(msg.to_owned()))
}

#[tokio::test]
async fn alerts_health_channel_after_three_failures_enforces_cooldown_and_recovers() {
    let db = open_memory_db();
    let health_repo = HealthRepository::new(db.clone());
    let settings_repo = SettingsRepository::new(db);
    settings_repo
        .set_health_channel("guild-1", Some("chan-health"), "Justin")
        .expect("set health channel");

    let dispatcher = Arc::new(RecordingDispatcher::default());
    let start: DateTime<Utc> = "2026-12-15T00:00:00Z".parse().unwrap();
    let clock = Arc::new(Mutex::new(start));
    let clock_clone = Arc::clone(&clock);

    let watchdog = HealthWatchdog::new(HealthWatchdogOptions {
        guild_id: "guild-1".to_owned(),
        owner_discord_id: Some("owner-1".to_owned()),
        health_repo: health_repo.clone(),
        settings_repo,
        dispatcher: dispatcher.clone(),
        failure_threshold: None,
        alert_cooldown_ms: None,
        now_provider: Some(Arc::new(move || *clock_clone.lock().unwrap())),
    });

    let generic_err = box_io("Timeout parsing ESPN payload");

    assert!(
        !watchdog
            .record_failure("espn-nba", &generic_err, false)
            .await
    );
    assert!(
        !watchdog
            .record_failure("espn-nba", &generic_err, false)
            .await
    );
    assert!(dispatcher.channel_calls.lock().unwrap().is_empty());

    assert!(
        watchdog
            .record_failure("espn-nba", &generic_err, false)
            .await
    );
    {
        let calls = dispatcher.channel_calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "chan-health");
        assert!(calls[0].2, "alert must be silent");
    }
    assert!(dispatcher.dm_calls.lock().unwrap().is_empty());

    // Failure 4 within 12h cooldown is suppressed.
    *clock.lock().unwrap() += Duration::hours(2);
    assert!(
        !watchdog
            .record_failure("espn-nba", &generic_err, false)
            .await
    );
    assert_eq!(dispatcher.channel_calls.lock().unwrap().len(), 1);

    // Failure after 12h cooldown alerts again.
    *clock.lock().unwrap() += Duration::hours(11);
    assert!(
        watchdog
            .record_failure("espn-nba", &generic_err, false)
            .await
    );
    assert_eq!(dispatcher.channel_calls.lock().unwrap().len(), 2);

    // Recovery resets consecutive_failures and clears error state.
    watchdog.record_success("espn-nba");
    let record = health_repo
        .get_provider_health("espn-nba")
        .expect("query health")
        .expect("record present");
    assert_eq!(record.consecutive_failures, 0);
    assert_eq!(record.last_http_status, None);
    assert_eq!(record.last_error_snippet, None);
}

#[tokio::test]
async fn alerts_urgent_http_burst_at_two_failures_and_falls_back_to_owner_dm() {
    let db = open_memory_db();
    let health_repo = HealthRepository::new(db.clone());
    let settings_repo = SettingsRepository::new(db);

    let dispatcher = Arc::new(RecordingDispatcher {
        fail_channel: true,
        ..Default::default()
    });
    let now: DateTime<Utc> = "2026-12-15T01:00:00Z".parse().unwrap();

    let watchdog = HealthWatchdog::new(HealthWatchdogOptions {
        guild_id: "guild-1".to_owned(),
        owner_discord_id: Some("owner-1".to_owned()),
        health_repo: health_repo.clone(),
        settings_repo: settings_repo.clone(),
        dispatcher: dispatcher.clone(),
        failure_threshold: None,
        alert_cooldown_ms: None,
        now_provider: Some(Arc::new(move || now)),
    });

    let auth_err: BoxError = Box::new(HttpFetchError::new(
        "HTTP 403 fetching Riot schedule",
        403,
        "https://esports-api.lolesports.com/persisted/gw/getLeagues",
        "Forbidden: invalid x-api-key",
    ));

    assert!(
        !watchdog
            .record_failure("lol-hybrid", &auth_err, false)
            .await
    );
    assert!(
        watchdog
            .record_failure("lol-hybrid", &auth_err, false)
            .await
    );
    assert_eq!(dispatcher.dm_calls.lock().unwrap().len(), 1);
    assert_eq!(dispatcher.dm_calls.lock().unwrap()[0].0, "owner-1");

    // Channel set later still falls back to DM if channel send fails.
    settings_repo
        .set_health_channel("guild-1", Some("broken-chan"), "Justin")
        .expect("set channel");
    let watchdog2 = HealthWatchdog::new(HealthWatchdogOptions {
        guild_id: "guild-1".to_owned(),
        owner_discord_id: Some("owner-1".to_owned()),
        health_repo: health_repo.clone(),
        settings_repo: settings_repo.clone(),
        dispatcher: dispatcher.clone(),
        failure_threshold: None,
        alert_cooldown_ms: Some(0),
        now_provider: Some(Arc::new(move || now + Duration::minutes(5))),
    });
    assert!(
        watchdog2
            .record_failure("lol-hybrid", &auth_err, false)
            .await
    );
    assert_eq!(dispatcher.channel_calls.lock().unwrap().len(), 1);
    assert_eq!(dispatcher.channel_calls.lock().unwrap()[0].0, "broken-chan");
    assert_eq!(dispatcher.dm_calls.lock().unwrap().len(), 2);

    // Immediate 429 flag triggers alert on first 429 failure.
    let rate_err: BoxError = Box::new(HttpFetchError::new(
        "HTTP 429 rate limited",
        429,
        "https://example.com/api",
        "Too Many Requests",
    ));
    assert!(
        watchdog2
            .record_failure("rate-limited-feed", &rate_err, true)
            .await
    );
    assert_eq!(dispatcher.dm_calls.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn includes_not_found_gone_hint_after_three_http_404_failures() {
    let db = open_memory_db();
    let health_repo = HealthRepository::new(db);
    let settings_repo = SettingsRepository::new(open_memory_db());
    settings_repo
        .set_health_channel("guild-1", Some("chan-health"), "Justin")
        .expect("set channel");

    let dispatcher = Arc::new(RecordingDispatcher::default());
    let now: DateTime<Utc> = "2026-12-21T00:00:00Z".parse().unwrap();

    let watchdog = HealthWatchdog::new(HealthWatchdogOptions {
        guild_id: "guild-1".to_owned(),
        owner_discord_id: None,
        health_repo,
        settings_repo,
        dispatcher: dispatcher.clone(),
        failure_threshold: None,
        alert_cooldown_ms: None,
        now_provider: Some(Arc::new(move || now)),
    });

    let not_found_err: BoxError = Box::new(HttpFetchError::new(
        "HTTP 404 fetching https://example.com/feed.rss",
        404,
        "https://example.com/feed.rss",
        "Not Found",
    ));

    assert!(
        !watchdog
            .record_failure("lol-google-news-rss", &not_found_err, false)
            .await
    );
    assert!(
        !watchdog
            .record_failure("lol-google-news-rss", &not_found_err, false)
            .await
    );
    assert!(
        watchdog
            .record_failure("lol-google-news-rss", &not_found_err, false)
            .await
    );

    let calls = dispatcher.channel_calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert!(calls[0]
        .1
        .fields
        .iter()
        .any(|f| f.value.contains("Not Found / Gone")));
}
