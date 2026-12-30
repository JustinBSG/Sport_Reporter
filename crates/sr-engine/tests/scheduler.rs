use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::Value;
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalRoster, LeagueCode, LeagueProvider, MatchStatus,
    RosterQuality, TeamLineup, TrackedMatchRecord, TrackedMatchState,
};
use sr_core::embed::Embed;
use sr_core::logger::JsonEventFormatter;
use sr_db::{
    init_database, AddSubscriptionInput, MatchRepository, SettingsRepository,
    SubscriptionRepository,
};
use sr_engine::{
    get_hkt_digest_slot_key, parse_epl_match_minute, AdaptiveScheduler, EmbedSender,
    EvaluateResult, MatchEvaluator, MatchEvaluatorOps, MatchEvaluatorOptions, PollingMode,
    SchedulerOptions,
};
use tracing::Level;
use tracing_subscriber::fmt::MakeWriter;

fn dt(s: &str) -> DateTime<Utc> {
    s.parse().expect("valid timestamp")
}

struct StubProvider {
    name: &'static str,
    league: LeagueCode,
}

impl LeagueProvider for StubProvider {
    fn name(&self) -> &str {
        self.name
    }

    fn league_code(&self) -> LeagueCode {
        self.league
    }

    fn fetch_schedule(
        &self,
        _days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async { Ok(vec![]) })
    }

    fn fetch_active_matches<'a>(
        &'a self,
        _matches: &'a [TrackedMatchRecord],
    ) -> BoxFuture<'a, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async { Ok(vec![]) })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        _match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        Box::pin(async {
            Ok(CanonicalRoster {
                quality: RosterQuality::Unavailable,
                home: TeamLineup {
                    team_id: "h".to_owned(),
                    team_name: "Home".to_owned(),
                    formation: None,
                    players: vec![],
                },
                away: TeamLineup {
                    team_id: "a".to_owned(),
                    team_name: "Away".to_owned(),
                    formation: None,
                    players: vec![],
                },
                note: None,
            })
        })
    }
}

struct NoopSender;

impl EmbedSender for NoopSender {
    fn send_embed<'a>(
        &'a self,
        _channel_id: &'a str,
        _embed: &'a Embed,
        _silent: bool,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        Box::pin(async { Ok(None) })
    }
}

#[derive(Clone, Default)]
struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl LogBuffer {
    fn entries(&self) -> Vec<Value> {
        let raw = String::from_utf8(self.0.lock().unwrap().clone()).expect("utf8 logs");
        raw.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str::<Value>(l).expect("json log line"))
            .collect()
    }

    fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
}

struct SharedWriter(Arc<Mutex<Vec<u8>>>);

impl io::Write for SharedWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for LogBuffer {
    type Writer = SharedWriter;

    fn make_writer(&'a self) -> Self::Writer {
        SharedWriter(Arc::clone(&self.0))
    }
}

fn with_captured_logs<F, Fut>(max_level: Level, f: F)
where
    F: FnOnce(LogBuffer) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let buf = LogBuffer::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(max_level)
        .event_format(JsonEventFormatter)
        .with_writer(buf.clone())
        .finish();
    let dispatch = tracing::Dispatch::new(subscriber);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build rt");
    tracing::dispatcher::with_default(&dispatch, || {
        rt.block_on(f(buf));
    });
}

#[derive(Default)]
struct StubEvaluator {
    fast_mode: AtomicBool,
    sync_fail_epl: AtomicBool,
    poll_fail_mode: Mutex<&'static str>,
    pre_game_sent: AtomicUsize,
    final_sent: AtomicUsize,
    poll_calls: AtomicUsize,
}

impl MatchEvaluatorOps for StubEvaluator {
    fn has_fast_poll_match(&self, _guild_id: &str, _now: Option<DateTime<Utc>>) -> bool {
        self.fast_mode.load(Ordering::SeqCst)
    }

    fn sync_schedule<'a>(
        &'a self,
        provider: &'a dyn LeagueProvider,
        _days_ahead: u32,
        _now: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<usize, BoxError>> {
        let name = provider.name().to_owned();
        let fail_epl = self.sync_fail_epl.load(Ordering::SeqCst);
        Box::pin(async move {
            if fail_epl && name == "espn-epl" {
                return Err(Box::new(io::Error::other("sync boom")) as BoxError);
            }
            Ok(if name == "espn-nba" { 5 } else { 3 })
        })
    }

    fn evaluate_active_matches<'a>(
        &'a self,
        _guild_id: &'a str,
        provider: &'a dyn LeagueProvider,
        _now: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<EvaluateResult, BoxError>> {
        self.poll_calls.fetch_add(1, Ordering::SeqCst);
        let name = provider.name().to_owned();
        let mode = *self.poll_fail_mode.lock().unwrap();
        let pre = self.pre_game_sent.load(Ordering::SeqCst);
        let fin = self.final_sent.load(Ordering::SeqCst);
        Box::pin(async move {
            if mode == "all" || (mode == "partial" && name == "espn-epl") {
                return Err(Box::new(io::Error::other("poll boom")) as BoxError);
            }
            Ok(EvaluateResult {
                pre_game_sent: pre,
                final_sent: fin,
            })
        })
    }
}

#[test]
fn hkt_digest_slot_key_matches_0900_and_2100_hkt_windows() {
    // 09:00 HKT = 01:00 UTC, window is 09:00..09:14 HKT
    assert_eq!(
        get_hkt_digest_slot_key(dt("2026-12-30T01:00:00Z")).as_deref(),
        Some("2026-12-30@09:00-HKT")
    );
    assert_eq!(
        get_hkt_digest_slot_key(dt("2026-12-30T01:14:59Z")).as_deref(),
        Some("2026-12-30@09:00-HKT")
    );
    assert_eq!(get_hkt_digest_slot_key(dt("2026-12-30T01:15:00Z")), None);
    // 21:00 HKT = 13:00 UTC
    assert_eq!(
        get_hkt_digest_slot_key(dt("2026-12-30T13:05:00Z")).as_deref(),
        Some("2026-12-30@21:00-HKT")
    );
    assert_eq!(get_hkt_digest_slot_key(dt("2026-12-30T13:15:00Z")), None);
    assert_eq!(get_hkt_digest_slot_key(dt("2026-12-30T05:00:00Z")), None);
}

#[test]
fn adaptive_fast_poll_mode_covers_all_five_leagues() {
    let migrations_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("migrations");
    let db = init_database(":memory:", migrations_dir, None).expect("init db");
    let settings = SettingsRepository::new(db.clone());
    let subs = SubscriptionRepository::new(db.clone());
    let matches = MatchRepository::new(db);
    let evaluator = Arc::new(MatchEvaluator::new(
        matches.clone(),
        settings,
        Arc::new(NoopSender),
        MatchEvaluatorOptions::default(),
    ));
    let scheduler = AdaptiveScheduler::new(SchedulerOptions {
        guild_id: "guild-1".to_owned(),
        providers: vec![],
        evaluator: evaluator.clone(),
        watchdog: None,
        on_daily_backup: None,
        on_news_digest: None,
        on_hourly_trade_watch: None,
        schedule_sync_interval: None,
        active_poll_interval: None,
        fast_poll_interval: None,
        daily_backup_interval: None,
        news_digest_check_interval: None,
        hourly_trade_check_interval: None,
        now_provider: None,
    });

    assert_eq!(parse_epl_match_minute(Some("78'")), Some(78));
    assert_eq!(parse_epl_match_minute(Some("90'+3'")), Some(90));
    assert_eq!(parse_epl_match_minute(Some("45'+2'")), Some(45));
    assert_eq!(parse_epl_match_minute(Some("")), None);

    for (league, id, name) in [
        (LeagueCode::Nba, "13", "Los Angeles Lakers"),
        (LeagueCode::Epl, "359", "Arsenal"),
        (LeagueCode::Lol, "t1", "T1"),
        (LeagueCode::Valorant, "prx", "Paper Rex"),
        (LeagueCode::Cs2, "navi", "Natus Vincere"),
    ] {
        subs.add_subscription(&AddSubscriptionInput {
            guild_id: "guild-1".to_owned(),
            league_code: league,
            external_team_id: id.to_owned(),
            canonical_name: name.to_owned(),
            added_by_id: "u1".to_owned(),
            added_by_name: "Justin".to_owned(),
        })
        .unwrap();
    }

    let make = |league: LeagueCode, key: &str, home_id: &str| CanonicalMatch {
        league_code: league,
        source: "mock".to_owned(),
        competition_slug: None,
        external_match_id: key.to_owned(),
        dedup_key: key.to_owned(),
        tournament_name: "T".to_owned(),
        home_team_id: home_id.to_owned(),
        away_team_id: "opp".to_owned(),
        home_name: "H".to_owned(),
        away_name: "A".to_owned(),
        scheduled_start_utc: "2026-12-15T03:00:00Z".to_owned(),
        status: MatchStatus::InProgress,
        period: None,
        display_clock: None,
        status_detail_name: None,
        result: None,
    };

    // NBA Q3 normal -> Q4 fast -> FINAL_SENT normal.
    matches
        .upsert_scheduled_match(
            &make(LeagueCode::Nba, "nba:1", "13"),
            TrackedMatchState::InProgress,
        )
        .unwrap();
    matches
        .update_match_state(
            "nba:1",
            TrackedMatchState::InProgress,
            0,
            r#"{"period":3}"#,
            None,
        )
        .unwrap();
    assert_eq!(scheduler.get_polling_mode(), PollingMode::Normal);
    matches
        .update_match_state(
            "nba:1",
            TrackedMatchState::InProgress,
            0,
            r#"{"period":4}"#,
            None,
        )
        .unwrap();
    assert!(evaluator.has_closing_nba_match("guild-1", None));
    assert_eq!(scheduler.get_polling_mode(), PollingMode::FastClosing);
    matches
        .update_match_state("nba:1", TrackedMatchState::FinalSent, 2, "{}", None)
        .unwrap();
    assert_eq!(scheduler.get_polling_mode(), PollingMode::Normal);

    // EPL 60' normal -> 75' / 90'+3' / FINAL_PENDING fast -> FINAL_SENT normal.
    matches
        .upsert_scheduled_match(
            &make(LeagueCode::Epl, "epl:1", "359"),
            TrackedMatchState::InProgress,
        )
        .unwrap();
    matches
        .update_match_state(
            "epl:1",
            TrackedMatchState::InProgress,
            0,
            r#"{"period":1,"displayClock":"45'+4'"}"#,
            None,
        )
        .unwrap();
    assert_eq!(scheduler.get_polling_mode(), PollingMode::Normal);
    matches
        .update_match_state(
            "epl:1",
            TrackedMatchState::InProgress,
            0,
            r#"{"period":2,"displayClock":"60'"}"#,
            None,
        )
        .unwrap();
    assert_eq!(scheduler.get_polling_mode(), PollingMode::Normal);
    matches
        .update_match_state(
            "epl:1",
            TrackedMatchState::InProgress,
            0,
            r#"{"period":2,"displayClock":"75'"}"#,
            None,
        )
        .unwrap();
    assert!(evaluator.has_closing_epl_match("guild-1", None));
    assert_eq!(scheduler.get_polling_mode(), PollingMode::FastClosing);
    matches
        .update_match_state(
            "epl:1",
            TrackedMatchState::FinalPending,
            1,
            r#"{"period":2,"displayClock":"FT"}"#,
            None,
        )
        .unwrap();
    assert_eq!(scheduler.get_polling_mode(), PollingMode::FastClosing);
    matches
        .update_match_state("epl:1", TrackedMatchState::FinalSent, 2, "{}", None)
        .unwrap();
    assert_eq!(scheduler.get_polling_mode(), PollingMode::Normal);

    // LoL, Valorant, CS2 stay fast throughout IN_PROGRESS and FINAL_PENDING.
    for (league, key, team_id) in [
        (LeagueCode::Lol, "lol:1", "t1"),
        (LeagueCode::Valorant, "val:1", "prx"),
        (LeagueCode::Cs2, "cs2:1", "navi"),
    ] {
        matches
            .upsert_scheduled_match(&make(league, key, team_id), TrackedMatchState::InProgress)
            .unwrap();
        assert_eq!(scheduler.get_polling_mode(), PollingMode::FastClosing);
        matches
            .update_match_state(key, TrackedMatchState::FinalPending, 1, "{}", None)
            .unwrap();
        assert_eq!(scheduler.get_polling_mode(), PollingMode::FastClosing);
        matches
            .update_match_state(key, TrackedMatchState::FinalSent, 2, "{}", None)
            .unwrap();
        assert_eq!(scheduler.get_polling_mode(), PollingMode::Normal);
    }
}

#[test]
fn tier1_quiet_idle_logs_at_debug_and_non_idle_polls_log_at_info() {
    with_captured_logs(Level::DEBUG, |buf| async move {
        let eval = Arc::new(StubEvaluator::default());
        let scheduler = AdaptiveScheduler::new(SchedulerOptions {
            guild_id: "guild-1".to_owned(),
            providers: vec![Arc::new(StubProvider {
                name: "espn-nba",
                league: LeagueCode::Nba,
            })],
            evaluator: eval.clone(),
            watchdog: None,
            on_daily_backup: None,
            on_news_digest: None,
            on_hourly_trade_watch: None,
            schedule_sync_interval: None,
            active_poll_interval: None,
            fast_poll_interval: None,
            daily_backup_interval: None,
            news_digest_check_interval: None,
            hourly_trade_check_interval: None,
            now_provider: None,
        });

        // Idle normal poll -> debug only.
        scheduler.run_active_poll().await;
        let entries = buf.entries();
        assert!(entries.iter().any(|e| {
            e["level"] == "debug"
                && e["operation"] == "active_poll"
                && e["pollingMode"] == "normal"
                && e["status"] == "ok"
                && e["providersFailed"] == 0
                && e["preGameSent"] == 0
                && e["finalSent"] == 0
        }));
        assert!(!entries
            .iter()
            .any(|e| e["level"] == "info" && e["operation"] == "active_poll"));

        // Fast-closing poll with zero alerts -> info.
        buf.clear();
        eval.fast_mode.store(true, Ordering::SeqCst);
        scheduler.run_active_poll().await;
        assert!(buf.entries().iter().any(|e| {
            e["level"] == "info"
                && e["operation"] == "active_poll"
                && e["pollingMode"] == "fast-closing"
                && e["preGameSent"] == 0
                && e["finalSent"] == 0
                && e["providersFailed"] == 0
        }));

        // Normal poll with preGameSent > 0 -> info.
        buf.clear();
        eval.fast_mode.store(false, Ordering::SeqCst);
        eval.pre_game_sent.store(1, Ordering::SeqCst);
        scheduler.run_active_poll().await;
        assert!(buf.entries().iter().any(|e| {
            e["level"] == "info"
                && e["operation"] == "active_poll"
                && e["pollingMode"] == "normal"
                && e["preGameSent"] == 1
        }));

        // Normal poll with finalSent > 0 -> info.
        buf.clear();
        eval.pre_game_sent.store(0, Ordering::SeqCst);
        eval.final_sent.store(1, Ordering::SeqCst);
        scheduler.run_active_poll().await;
        assert!(buf.entries().iter().any(|e| {
            e["level"] == "info"
                && e["operation"] == "active_poll"
                && e["pollingMode"] == "normal"
                && e["finalSent"] == 1
        }));

        // Normal poll with failure -> info.
        buf.clear();
        eval.final_sent.store(0, Ordering::SeqCst);
        *eval.poll_fail_mode.lock().unwrap() = "all";
        scheduler.run_active_poll().await;
        assert!(buf.entries().iter().any(|e| {
            e["level"] == "info"
                && e["operation"] == "active_poll"
                && e["pollingMode"] == "normal"
                && e["status"] == "failed"
                && e["providersFailed"] == 1
        }));
    });
}

#[test]
fn logs_scheduler_operation_results_for_trade_digest_sync_and_poll() {
    with_captured_logs(Level::INFO, |buf| async move {
        let eval = Arc::new(StubEvaluator::default());
        eval.pre_game_sent.store(1, Ordering::SeqCst);
        let fail_trade = Arc::new(AtomicBool::new(false));
        let fail_trade_ref = Arc::clone(&fail_trade);
        let fail_digest = Arc::new(AtomicBool::new(false));
        let fail_digest_ref = Arc::clone(&fail_digest);

        let scheduler = AdaptiveScheduler::new(SchedulerOptions {
            guild_id: "guild-1".to_owned(),
            providers: vec![
                Arc::new(StubProvider {
                    name: "espn-nba",
                    league: LeagueCode::Nba,
                }),
                Arc::new(StubProvider {
                    name: "espn-epl",
                    league: LeagueCode::Epl,
                }),
            ],
            evaluator: eval.clone(),
            watchdog: None,
            on_daily_backup: None,
            on_news_digest: Some(Arc::new(move |_| {
                let fail = fail_digest_ref.load(Ordering::SeqCst);
                Box::pin(async move {
                    if fail {
                        return Err(Box::new(io::Error::other("digest boom")) as BoxError);
                    }
                    Ok(())
                })
            })),
            on_hourly_trade_watch: Some(Arc::new(move |_| {
                let fail = fail_trade_ref.load(Ordering::SeqCst);
                Box::pin(async move {
                    if fail {
                        return Err(Box::new(io::Error::other("trade boom")) as BoxError);
                    }
                    Ok(())
                })
            })),
            schedule_sync_interval: None,
            active_poll_interval: None,
            fast_poll_interval: None,
            daily_backup_interval: None,
            news_digest_check_interval: None,
            hourly_trade_check_interval: None,
            now_provider: None,
        });

        assert!(
            scheduler
                .run_hourly_trade_watch(Some(dt("2026-12-30T01:00:00Z")))
                .await
        );
        fail_trade.store(true, Ordering::SeqCst);
        assert!(
            !scheduler
                .run_hourly_trade_watch(Some(dt("2026-12-30T02:00:00Z")))
                .await
        );

        assert!(
            scheduler
                .run_news_digest_if_due(Some(dt("2026-12-30T01:00:00Z")))
                .await
        );
        // Same slot key is deduplicated.
        assert!(
            !scheduler
                .run_news_digest_if_due(Some(dt("2026-12-30T01:05:00Z")))
                .await
        );
        fail_digest.store(true, Ordering::SeqCst);
        assert!(
            !scheduler
                .run_news_digest_if_due(Some(dt("2026-12-30T13:00:00Z")))
                .await
        );

        scheduler.run_schedule_sync().await;
        eval.sync_fail_epl.store(true, Ordering::SeqCst);
        scheduler.run_schedule_sync().await;

        scheduler.run_active_poll().await;
        *eval.poll_fail_mode.lock().unwrap() = "partial";
        scheduler.run_active_poll().await;
        *eval.poll_fail_mode.lock().unwrap() = "all";
        scheduler.run_active_poll().await;

        let entries = buf.entries();
        assert!(entries.iter().any(|e| {
            e["level"] == "info" && e["operation"] == "hourly_trade_watch" && e["status"] == "ok"
        }));
        assert!(entries.iter().any(|e| {
            e["level"] == "error"
                && e["operation"] == "hourly_trade_watch"
                && e["status"] == "failed"
        }));
        assert!(entries.iter().any(|e| {
            e["level"] == "info" && e["operation"] == "news_digest" && e["status"] == "ok"
        }));
        assert!(entries.iter().any(|e| {
            e["level"] == "error" && e["operation"] == "news_digest" && e["status"] == "failed"
        }));
        assert!(entries.iter().any(|e| {
            e["level"] == "info"
                && e["operation"] == "schedule_sync"
                && e["status"] == "ok"
                && e["totalSynced"] == 8
        }));
        assert!(entries.iter().any(|e| {
            e["level"] == "info"
                && e["operation"] == "schedule_sync"
                && e["status"] == "partial_failure"
                && e["providersFailed"] == 1
        }));
        assert!(entries.iter().any(|e| {
            e["level"] == "info"
                && e["operation"] == "active_poll"
                && e["status"] == "ok"
                && e["preGameSent"] == 2
        }));
        assert!(entries.iter().any(|e| {
            e["level"] == "info"
                && e["operation"] == "active_poll"
                && e["status"] == "partial_failure"
                && e["providersFailed"] == 1
        }));
        assert!(entries.iter().any(|e| {
            e["level"] == "info"
                && e["operation"] == "active_poll"
                && e["status"] == "failed"
                && e["providersSucceeded"] == 0
                && e["providersFailed"] == 2
        }));
    });
}

#[tokio::test]
async fn serializes_exclusive_news_tasks_via_mutex() {
    let eval = Arc::new(StubEvaluator::default());
    let scheduler = AdaptiveScheduler::new(SchedulerOptions {
        guild_id: "guild-1".to_owned(),
        providers: vec![],
        evaluator: eval,
        watchdog: None,
        on_daily_backup: None,
        on_news_digest: None,
        on_hourly_trade_watch: None,
        schedule_sync_interval: None,
        active_poll_interval: None,
        fast_poll_interval: None,
        daily_backup_interval: None,
        news_digest_check_interval: None,
        hourly_trade_check_interval: None,
        now_provider: None,
    });

    let order = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let s1 = scheduler.clone();
    let o1 = Arc::clone(&order);
    let t1 = tokio::spawn(async move {
        s1.run_exclusive_news_task(|| async {
            o1.lock().unwrap().push("start-1");
            tokio::time::sleep(Duration::from_millis(30)).await;
            o1.lock().unwrap().push("end-1");
        })
        .await;
    });
    tokio::time::sleep(Duration::from_millis(5)).await;
    let s2 = scheduler.clone();
    let o2 = Arc::clone(&order);
    let t2 = tokio::spawn(async move {
        s2.run_exclusive_news_task(|| async {
            o2.lock().unwrap().push("start-2");
            o2.lock().unwrap().push("end-2");
        })
        .await;
    });
    t1.await.unwrap();
    t2.await.unwrap();
    assert_eq!(
        *order.lock().unwrap(),
        vec!["start-1", "end-1", "start-2", "end-2"]
    );
}

#[tokio::test]
async fn scheduler_uses_fast_poll_interval_hourly_trade_interval_and_stops_cleanly() {
    let eval = Arc::new(StubEvaluator::default());
    eval.fast_mode.store(true, Ordering::SeqCst);
    let trade_calls = Arc::new(AtomicUsize::new(0));
    let trade_ref = Arc::clone(&trade_calls);
    let backup_calls = Arc::new(AtomicUsize::new(0));
    let backup_ref = Arc::clone(&backup_calls);

    let scheduler = AdaptiveScheduler::new(SchedulerOptions {
        guild_id: "guild-1".to_owned(),
        providers: vec![Arc::new(StubProvider {
            name: "espn-nba",
            league: LeagueCode::Nba,
        })],
        evaluator: eval.clone(),
        watchdog: None,
        on_daily_backup: Some(Arc::new(move || {
            backup_ref.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        })),
        on_news_digest: None,
        on_hourly_trade_watch: Some(Arc::new(move |_| {
            trade_ref.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        })),
        schedule_sync_interval: Some(Duration::from_secs(60)),
        active_poll_interval: Some(Duration::from_secs(60)),
        fast_poll_interval: Some(Duration::from_millis(40)),
        daily_backup_interval: Some(Duration::from_secs(60)),
        news_digest_check_interval: None,
        hourly_trade_check_interval: Some(Duration::from_millis(75)),
        now_provider: None,
    });

    scheduler.start();
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(eval.poll_calls.load(Ordering::SeqCst), 1);
    assert_eq!(trade_calls.load(Ordering::SeqCst), 1);
    assert_eq!(backup_calls.load(Ordering::SeqCst), 1);

    // Fast-closing interval triggers subsequent polls without waiting for the normal interval.
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(
        eval.poll_calls.load(Ordering::SeqCst) >= 2,
        "expected fast poll to fire again"
    );

    // Trade watch interval triggers run #2.
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(
        trade_calls.load(Ordering::SeqCst) >= 2,
        "expected periodic trade watch to fire again"
    );

    // Stopping cancels further ticks.
    scheduler.stop();
    let polls_after_stop = eval.poll_calls.load(Ordering::SeqCst);
    let trades_after_stop = trade_calls.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(eval.poll_calls.load(Ordering::SeqCst), polls_after_stop);
    assert_eq!(trade_calls.load(Ordering::SeqCst), trades_after_stop);
}
