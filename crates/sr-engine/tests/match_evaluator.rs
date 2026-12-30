use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalResult, CanonicalRoster, LeagueCode,
    LeagueProvider, LineupPlayer, MatchStatus, RosterQuality, TeamLineup, TrackedMatchRecord,
    TrackedMatchState,
};
use sr_core::embed::{ActionRow, Embed};
use sr_cs2::series_summary::{parse_dust2_match_html, Cs2MatchOverrides};
use sr_db::{
    default_team_catalog, init_database, AddSubscriptionInput, MatchRepository, SettingsRepository,
    SubscriptionRepository,
};
use sr_engine::{
    assert_no_spoiler_leak, EmbedSender, EvaluateResult, MatchEvaluator, MatchEvaluatorOptions,
};
use sr_epl::summary::parse_epl_match_summary;
use sr_lol::lol_series_summary::{parse_lol_series_from_sources, LolSeriesFixtureInput};
use sr_nba::summary::parse_nba_game_summary;
use sr_valorant::series_summary::{parse_vlr_match_html, ParseVlrMatchOptions};

fn repo_fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn dt(s: &str) -> DateTime<Utc> {
    s.parse().expect("valid timestamp")
}

struct SentEmbed {
    channel_id: String,
    embed: Embed,
    components: Vec<ActionRow>,
}

struct EditedEmbed {
    message_id: String,
    embed: Embed,
}

struct RecordingSender {
    sent: Mutex<Vec<SentEmbed>>,
    edited: Mutex<Vec<EditedEmbed>>,
    supports_edit: bool,
    return_none_on_edit: bool,
}

impl RecordingSender {
    fn new() -> Self {
        Self {
            sent: Mutex::new(Vec::new()),
            edited: Mutex::new(Vec::new()),
            supports_edit: true,
            return_none_on_edit: false,
        }
    }

    fn without_edit() -> Self {
        Self {
            sent: Mutex::new(Vec::new()),
            edited: Mutex::new(Vec::new()),
            supports_edit: false,
            return_none_on_edit: false,
        }
    }
}

impl EmbedSender for RecordingSender {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: &'a Embed,
        _silent: bool,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        let ch = channel_id.to_owned();
        let e = embed.clone();
        Box::pin(async move {
            let mut sent = self.sent.lock().unwrap();
            let id = format!("msg-{}", sent.len() + 1);
            sent.push(SentEmbed {
                channel_id: ch,
                embed: e,
                components: Vec::new(),
            });
            Ok(Some(id))
        })
    }

    fn send_embed_with_components<'a>(
        &'a self,
        channel_id: &'a str,
        embed: &'a Embed,
        components: &'a [ActionRow],
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        let ch = channel_id.to_owned();
        let e = embed.clone();
        let c = components.to_vec();
        Box::pin(async move {
            let mut sent = self.sent.lock().unwrap();
            let id = format!("card-{}", sent.len() + 1);
            sent.push(SentEmbed {
                channel_id: ch,
                embed: e,
                components: c,
            });
            Ok(Some(id))
        })
    }

    fn edit_embed<'a>(
        &'a self,
        channel_id: &'a str,
        message_id: &'a str,
        embed: &'a Embed,
        components: Option<&'a [ActionRow]>,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        if !self.supports_edit {
            return match components {
                Some(rows) => self.send_embed_with_components(channel_id, embed, rows),
                None => self.send_embed(channel_id, embed, false),
            };
        }
        let msg_id = message_id.to_owned();
        let e = embed.clone();
        let ret_none = self.return_none_on_edit;
        Box::pin(async move {
            self.edited.lock().unwrap().push(EditedEmbed {
                message_id: msg_id.clone(),
                embed: e,
            });
            Ok(if ret_none { None } else { Some(msg_id) })
        })
    }
}

struct MockProvider {
    name: &'static str,
    league: LeagueCode,
    expected_only: bool,
    schedule: Mutex<Vec<CanonicalMatch>>,
    active: Mutex<Vec<CanonicalMatch>>,
    roster: Mutex<CanonicalRoster>,
    active_calls: AtomicUsize,
    roster_calls: AtomicUsize,
}

impl MockProvider {
    fn new(
        name: &'static str,
        league: LeagueCode,
        expected_only: bool,
        schedule: Vec<CanonicalMatch>,
        active: Vec<CanonicalMatch>,
        roster: CanonicalRoster,
    ) -> Self {
        Self {
            name,
            league,
            expected_only,
            schedule: Mutex::new(schedule),
            active: Mutex::new(active),
            roster: Mutex::new(roster),
            active_calls: AtomicUsize::new(0),
            roster_calls: AtomicUsize::new(0),
        }
    }
}

impl LeagueProvider for MockProvider {
    fn name(&self) -> &str {
        self.name
    }

    fn league_code(&self) -> LeagueCode {
        self.league
    }

    fn expected_rosters_only(&self) -> bool {
        self.expected_only
    }

    fn fetch_schedule(
        &self,
        _days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        let out = self.schedule.lock().unwrap().clone();
        Box::pin(async move { Ok(out) })
    }

    fn fetch_active_matches<'a>(
        &'a self,
        _matches: &'a [TrackedMatchRecord],
    ) -> BoxFuture<'a, Result<Vec<CanonicalMatch>, BoxError>> {
        self.active_calls.fetch_add(1, Ordering::SeqCst);
        let out = self.active.lock().unwrap().clone();
        Box::pin(async move { Ok(out) })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        _match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        self.roster_calls.fetch_add(1, Ordering::SeqCst);
        let out = self.roster.lock().unwrap().clone();
        Box::pin(async move { Ok(out) })
    }
}

fn empty_roster(
    quality: RosterQuality,
    home_id: &str,
    home: &str,
    away_id: &str,
    away: &str,
) -> CanonicalRoster {
    CanonicalRoster {
        quality,
        home: TeamLineup {
            team_id: home_id.to_owned(),
            team_name: home.to_owned(),
            formation: None,
            players: vec![],
        },
        away: TeamLineup {
            team_id: away_id.to_owned(),
            team_name: away.to_owned(),
            formation: None,
            players: vec![],
        },
        note: None,
    }
}

fn make_nba_match() -> CanonicalMatch {
    CanonicalMatch {
        league_code: LeagueCode::Nba,
        source: "espn-nba".to_owned(),
        competition_slug: None,
        external_match_id: "401910104".to_owned(),
        dedup_key: "nba:401910104".to_owned(),
        tournament_name: "NBA".to_owned(),
        home_team_id: "13".to_owned(),
        away_team_id: "2".to_owned(),
        home_name: "Los Angeles Lakers".to_owned(),
        away_name: "Boston Celtics".to_owned(),
        scheduled_start_utc: "2026-12-15T03:00:00Z".to_owned(),
        status: MatchStatus::Scheduled,
        period: None,
        display_clock: None,
        status_detail_name: None,
        result: None,
    }
}

fn harness() -> (
    SettingsRepository,
    SubscriptionRepository,
    MatchRepository,
    Arc<RecordingSender>,
    MatchEvaluator,
) {
    let migrations_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("migrations");
    let db = init_database(":memory:", migrations_dir, None).expect("init db");
    let settings_repo = SettingsRepository::new(db.clone());
    let sub_repo = SubscriptionRepository::new(db.clone());
    let match_repo = MatchRepository::new(db);
    sub_repo
        .seed_team_catalog(&default_team_catalog())
        .expect("seed catalog");
    settings_repo
        .set_default_channel("guild-1", "chan-sports", "Justin")
        .expect("set default channel");
    let sender = Arc::new(RecordingSender::new());
    let evaluator = MatchEvaluator::new(
        match_repo.clone(),
        settings_repo.clone(),
        sender.clone(),
        MatchEvaluatorOptions::default(),
    );
    (settings_repo, sub_repo, match_repo, sender, evaluator)
}

fn add_sub(
    sub_repo: &SubscriptionRepository,
    guild: &str,
    league: LeagueCode,
    id: &str,
    name: &str,
) {
    sub_repo
        .add_subscription(&AddSubscriptionInput {
            guild_id: guild.to_owned(),
            league_code: league,
            external_team_id: id.to_owned(),
            canonical_name: name.to_owned(),
            added_by_id: "u1".to_owned(),
            added_by_name: "Justin".to_owned(),
        })
        .expect("add sub");
}

#[tokio::test]
async fn skips_old_finished_matches_on_seed_and_avoids_calls_outside_window() {
    let (_settings, sub_repo, match_repo, _sender, evaluator) = harness();
    add_sub(
        &sub_repo,
        "guild-1",
        LeagueCode::Nba,
        "13",
        "Los Angeles Lakers",
    );

    let mut old = make_nba_match();
    old.external_match_id = "old-1".to_owned();
    old.dedup_key = "nba:old-1".to_owned();
    old.scheduled_start_utc = "2026-12-13T03:00:00Z".to_owned();
    old.status = MatchStatus::Final;
    old.result = Some(CanonicalResult {
        home_score: 110,
        away_score: 100,
        winner_team_id: Some("13".to_owned()),
        winner_name: Some("Los Angeles Lakers".to_owned()),
        is_draw: false,
    });

    let mut future = make_nba_match();
    future.scheduled_start_utc = "2026-12-15T20:00:00Z".to_owned();

    let provider = MockProvider::new(
        "espn-nba",
        LeagueCode::Nba,
        false,
        vec![old, future],
        vec![],
        empty_roster(RosterQuality::Unavailable, "13", "Lakers", "2", "Celtics"),
    );

    evaluator
        .sync_schedule(&provider, 7, dt("2026-12-15T01:00:00Z"))
        .await
        .expect("sync");
    assert_eq!(
        match_repo
            .get_by_dedup_key("nba:old-1")
            .unwrap()
            .unwrap()
            .status,
        TrackedMatchState::FinalSkipped
    );

    let res = evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T01:00:00Z"))
        .await
        .expect("eval");
    assert_eq!(res, EvaluateResult::default());
    assert_eq!(provider.active_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn deduplicates_teams_handles_t15m_fallback_and_two_poll_final_confirmation() {
    let (_settings, sub_repo, match_repo, sender, evaluator) = harness();
    add_sub(
        &sub_repo,
        "guild-1",
        LeagueCode::Nba,
        "13",
        "Los Angeles Lakers",
    );
    add_sub(&sub_repo, "guild-1", LeagueCode::Nba, "2", "Boston Celtics");

    let roster = CanonicalRoster {
        quality: RosterQuality::Expected,
        home: TeamLineup {
            team_id: "13".to_owned(),
            team_name: "Los Angeles Lakers".to_owned(),
            formation: None,
            players: vec![LineupPlayer {
                name: "LeBron James".to_owned(),
                position: None,
            }],
        },
        away: TeamLineup {
            team_id: "2".to_owned(),
            team_name: "Boston Celtics".to_owned(),
            formation: None,
            players: vec![LineupPlayer {
                name: "Jayson Tatum".to_owned(),
                position: None,
            }],
        },
        note: None,
    };

    let base = make_nba_match();
    let provider = MockProvider::new(
        "espn-nba",
        LeagueCode::Nba,
        false,
        vec![base.clone()],
        vec![base.clone()],
        roster,
    );

    evaluator
        .sync_schedule(&provider, 7, dt("2026-12-15T01:00:00Z"))
        .await
        .expect("sync");

    // T-40m: expected roster waits for confirmed lineup.
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T02:20:00Z"))
        .await
        .expect("eval T-40m");
    assert!(sender.sent.lock().unwrap().is_empty());

    // T-10m: fallback sends pre-game alert ONCE despite dual subscriptions.
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T02:50:00Z"))
        .await
        .expect("eval T-10m");
    assert_eq!(sender.sent.lock().unwrap().len(), 1);
    assert!(sender.sent.lock().unwrap()[0]
        .embed
        .title
        .as_deref()
        .unwrap()
        .contains("Pre-Game"));
    assert_eq!(sender.sent.lock().unwrap()[0].channel_id, "chan-sports");

    // Poll 1 of FINAL -> FINAL_PENDING.
    let mut final1 = base.clone();
    final1.status = MatchStatus::Final;
    final1.result = Some(CanonicalResult {
        home_score: 112,
        away_score: 108,
        winner_team_id: Some("13".to_owned()),
        winner_name: Some("Los Angeles Lakers".to_owned()),
        is_draw: false,
    });
    *provider.active.lock().unwrap() = vec![final1];
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T05:30:00Z"))
        .await
        .expect("final poll 1");
    assert_eq!(
        match_repo
            .get_by_dedup_key("nba:401910104")
            .unwrap()
            .unwrap()
            .status,
        TrackedMatchState::FinalPending
    );
    assert_eq!(sender.sent.lock().unwrap().len(), 1);

    // Score correction resets confirmation count to 1.
    let mut final2 = base;
    final2.status = MatchStatus::Final;
    final2.result = Some(CanonicalResult {
        home_score: 114,
        away_score: 108,
        winner_team_id: Some("13".to_owned()),
        winner_name: Some("Los Angeles Lakers".to_owned()),
        is_draw: false,
    });
    *provider.active.lock().unwrap() = vec![final2];
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T05:33:00Z"))
        .await
        .expect("score correction");
    assert_eq!(
        match_repo
            .get_by_dedup_key("nba:401910104")
            .unwrap()
            .unwrap()
            .status,
        TrackedMatchState::FinalPending
    );
    assert_eq!(sender.sent.lock().unwrap().len(), 1);

    // Second consecutive poll with identical score sends final result ONCE.
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T05:36:00Z"))
        .await
        .expect("final poll 2");
    assert_eq!(
        match_repo
            .get_by_dedup_key("nba:401910104")
            .unwrap()
            .unwrap()
            .status,
        TrackedMatchState::FinalSent
    );
    assert_eq!(sender.sent.lock().unwrap().len(), 2);
    assert!(sender.sent.lock().unwrap()[1]
        .embed
        .description
        .as_deref()
        .unwrap()
        .contains("||Winner: Los Angeles Lakers — Los Angeles Lakers 114 - 108 Boston Celtics||"));

    // Subsequent poll never duplicates.
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T05:40:00Z"))
        .await
        .expect("final repeat");
    assert_eq!(sender.sent.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn dispatches_lol_expected_roster_at_t30m_and_handles_overrun_timeout() {
    let (_settings, sub_repo, match_repo, sender, evaluator) = harness();
    add_sub(&sub_repo, "guild-1", LeagueCode::Lol, "t1", "T1");

    let base = CanonicalMatch {
        league_code: LeagueCode::Lol,
        source: "lol-riot".to_owned(),
        competition_slug: None,
        external_match_id: "115548128962971999".to_owned(),
        dedup_key: "lol:geng_vs_t1:83236".to_owned(),
        tournament_name: "LCK (BO3)".to_owned(),
        home_team_id: "t1".to_owned(),
        away_team_id: "geng".to_owned(),
        home_name: "T1".to_owned(),
        away_name: "Gen.G Esports".to_owned(),
        scheduled_start_utc: "2026-12-15T08:00:00Z".to_owned(),
        status: MatchStatus::Scheduled,
        period: None,
        display_clock: None,
        status_detail_name: None,
        result: None,
    };

    let roster = CanonicalRoster {
        quality: RosterQuality::Expected,
        home: TeamLineup {
            team_id: "t1".to_owned(),
            team_name: "T1".to_owned(),
            formation: None,
            players: vec![LineupPlayer {
                name: "Faker".to_owned(),
                position: Some("MID".to_owned()),
            }],
        },
        away: TeamLineup {
            team_id: "geng".to_owned(),
            team_name: "Gen.G Esports".to_owned(),
            formation: None,
            players: vec![LineupPlayer {
                name: "Chovy".to_owned(),
                position: Some("MID".to_owned()),
            }],
        },
        note: Some("Expected active squad".to_owned()),
    };

    let provider = MockProvider::new(
        "lol-riot",
        LeagueCode::Lol,
        true,
        vec![base.clone()],
        vec![base.clone()],
        roster,
    );

    evaluator
        .sync_schedule(&provider, 7, dt("2026-12-15T00:00:00Z"))
        .await
        .expect("sync");

    // T-45m waits without fetching roster.
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T07:15:00Z"))
        .await
        .expect("T-45m");
    assert_eq!(provider.roster_calls.load(Ordering::SeqCst), 0);
    assert!(sender.sent.lock().unwrap().is_empty());

    // T-25m sends expected roster.
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T07:35:00Z"))
        .await
        .expect("T-25m");
    assert_eq!(sender.sent.lock().unwrap().len(), 1);
    assert!(sender.sent.lock().unwrap()[0]
        .embed
        .description
        .as_deref()
        .unwrap()
        .contains("Expected / Active Roster"));

    // Verify missing snapshot past 6h overrun transitions SCHEDULED -> TIMED_OUT.
    let mut stale = base.clone();
    stale.dedup_key = "lol:stale:1".to_owned();
    stale.scheduled_start_utc = "2026-12-15T01:00:00Z".to_owned();
    match_repo
        .upsert_scheduled_match(&stale, TrackedMatchState::Scheduled)
        .expect("insert stale");
    *provider.active.lock().unwrap() = vec![];
    match_repo
        .update_match_state(
            "lol:stale:1",
            TrackedMatchState::Scheduled,
            0,
            "{}",
            Some("2026-12-15T06:30:00Z"),
        )
        .expect("touch updated_at");
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T07:05:00Z"))
        .await
        .expect("overrun eval");
    assert_eq!(
        match_repo
            .get_by_dedup_key("lol:stale:1")
            .unwrap()
            .unwrap()
            .status,
        TrackedMatchState::TimedOut
    );
}

#[tokio::test]
async fn keeps_inclusive_active_windows_and_live_overrides_across_syncs() {
    let (_settings, sub_repo, match_repo, _sender, evaluator) = harness();
    let now = dt("2026-12-15T12:00:00.123Z");
    let ago = |ms: i64| (now - Duration::milliseconds(ms)).to_rfc3339();
    let hour = 3_600_000i64;

    add_sub(&sub_repo, "g", LeagueCode::Nba, "13", "13");
    add_sub(&sub_repo, "g", LeagueCode::Nba, "2", "2");

    let ages = [
        6 * hour,
        6 * hour + 1,
        8 * hour,
        9 * hour,
        -75 * 60_000,
        -75 * 60_000 - 1,
    ];
    let matches: Vec<CanonicalMatch> = ages
        .iter()
        .enumerate()
        .map(|(i, age)| {
            let mut m = make_nba_match();
            m.dedup_key = i.to_string();
            m.scheduled_start_utc = ago(*age);
            m
        })
        .collect();

    match_repo
        .sync_schedule(&matches, |_| TrackedMatchState::Scheduled)
        .expect("sync");
    for m in &matches {
        match_repo
            .update_match_state(
                &m.dedup_key,
                TrackedMatchState::Scheduled,
                0,
                "{}",
                Some(&ago(2 * hour + 1)),
            )
            .expect("update");
    }
    match_repo
        .update_match_state(
            "2",
            TrackedMatchState::Postponed,
            0,
            "{}",
            Some(&ago(2 * hour)),
        )
        .expect("postponed");
    match_repo
        .update_match_state(
            "3",
            TrackedMatchState::FinalPending,
            1,
            r#"{"period":4}"#,
            Some(&ago(7 * hour)),
        )
        .expect("pending");

    let active_keys: Vec<String> = match_repo
        .list_active_window_matches("g", LeagueCode::Nba, now)
        .expect("list active")
        .into_iter()
        .map(|m| m.dedup_key)
        .collect();
    assert_eq!(active_keys, vec!["3", "2", "0", "4"]);
    assert!(!evaluator.has_fast_poll_match("other", Some(now)));
    assert!(evaluator.has_fast_poll_match("g", Some(now)));

    match_repo
        .update_match_state("0", TrackedMatchState::FinalSent, 2, "{}", Some(&ago(0)))
        .expect("final sent");
    let finished = match_repo.get_by_dedup_key("0").unwrap().unwrap();
    let updated: Vec<CanonicalMatch> = matches
        .into_iter()
        .map(|mut m| {
            m.home_name = "Updated".to_owned();
            m
        })
        .collect();
    match_repo
        .sync_schedule(&updated, |_| TrackedMatchState::Scheduled)
        .expect("resync");
    assert_eq!(match_repo.get_by_dedup_key("0").unwrap().unwrap(), finished);
    let rec3 = match_repo.get_by_dedup_key("3").unwrap().unwrap();
    assert_eq!(rec3.home_name, "Updated");
    assert_eq!(rec3.status, TrackedMatchState::FinalPending);
    assert_eq!(rec3.final_confirm_count, 1);
    assert_eq!(rec3.last_payload_json, r#"{"period":4}"#);
}

#[tokio::test]
async fn nba_living_card_posts_once_edits_in_place_and_handles_no_edit_fallback() {
    let raw: Value = serde_json::from_str(
        &fs::read_to_string(repo_fixture_path("espn-nba-lakers-pelicans-20261215.json"))
            .expect("read nba fixture"),
    )
    .expect("parse nba fixture");
    let full = parse_nba_game_summary(&raw, "401910114", false).expect("parse nba");
    let mut q1 = full.clone();
    q1.completed = false;
    q1.period = 1;
    q1.home.score = 28;
    q1.home.linescores = vec![28];
    q1.away.score = 30;
    q1.away.linescores = vec![30];
    let mut half = q1.clone();
    half.period = 2;
    half.home.score = 57;
    half.home.linescores = vec![28, 29];
    half.away.score = 55;
    half.away.linescores = vec![30, 25];

    let stage = Arc::new(Mutex::new(q1));
    let stage_ref = Arc::clone(&stage);
    let (settings, sub_repo, match_repo, _, _) = harness();
    add_sub(
        &sub_repo,
        "guild-1",
        LeagueCode::Nba,
        "13",
        "Los Angeles Lakers",
    );
    let sender = Arc::new(RecordingSender::new());
    let evaluator = MatchEvaluator::new(
        match_repo.clone(),
        settings.clone(),
        sender.clone(),
        MatchEvaluatorOptions {
            nba_summary_fetcher: Some(Arc::new(move |_| {
                let s = stage_ref.lock().unwrap().clone();
                Box::pin(async move { Ok(s) })
            })),
            ..Default::default()
        },
    );

    let mut base = make_nba_match();
    base.external_match_id = "401910114".to_owned();
    base.dedup_key = "nba:401910114".to_owned();
    base.away_team_id = "3".to_owned();
    base.away_name = "New Orleans Pelicans".to_owned();

    let mut snap = base.clone();
    snap.status = MatchStatus::InProgress;
    snap.period = Some(1);
    snap.display_clock = Some("0:00".to_owned());
    snap.status_detail_name = Some("STATUS_END_PERIOD".to_owned());

    let provider = MockProvider::new(
        "espn-nba",
        LeagueCode::Nba,
        false,
        vec![base.clone()],
        vec![snap.clone()],
        empty_roster(RosterQuality::Confirmed, "13", "Lakers", "3", "Pelicans"),
    );

    evaluator
        .sync_schedule(&provider, 7, dt("2026-12-15T01:00:00Z"))
        .await
        .expect("sync");

    // End of Q1 posts initial card.
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T03:35:00Z"))
        .await
        .expect("q1");
    assert_eq!(sender.sent.lock().unwrap().len(), 1);
    assert!(sender.edited.lock().unwrap().is_empty());
    assert_no_spoiler_leak(&sender.sent.lock().unwrap()[0].embed).unwrap();
    assert_eq!(
        sender.sent.lock().unwrap()[0].components[0].components[0]
            .custom_id
            .as_deref(),
        Some("nba_reveal:401910114")
    );

    // Duplicate Q1 poll does not edit.
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T03:37:00Z"))
        .await
        .expect("q1 dup");
    assert!(sender.edited.lock().unwrap().is_empty());

    // Halftime edits card-1 in place.
    *stage.lock().unwrap() = half;
    snap.period = Some(2);
    snap.status_detail_name = Some("STATUS_HALFTIME".to_owned());
    *provider.active.lock().unwrap() = vec![snap.clone()];
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T04:05:00Z"))
        .await
        .expect("half");
    assert_eq!(sender.edited.lock().unwrap().len(), 1);
    assert_eq!(sender.edited.lock().unwrap()[0].message_id, "card-1");

    // Final takes 2 polls, then edits card-1 to Final Result.
    *stage.lock().unwrap() = full;
    snap.status = MatchStatus::Final;
    snap.period = Some(4);
    snap.status_detail_name = Some("STATUS_FINAL".to_owned());
    snap.result = Some(CanonicalResult {
        home_score: 111,
        away_score: 103,
        winner_team_id: Some("13".to_owned()),
        winner_name: Some("Los Angeles Lakers".to_owned()),
        is_draw: false,
    });
    *provider.active.lock().unwrap() = vec![snap];
    evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T05:15:00Z"))
        .await
        .expect("final 1");
    assert_eq!(sender.edited.lock().unwrap().len(), 1);
    let r2 = evaluator
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T05:16:00Z"))
        .await
        .expect("final 2");
    assert_eq!(r2.final_sent, 1);
    assert_eq!(sender.edited.lock().unwrap().len(), 2);
    assert_no_spoiler_leak(&sender.edited.lock().unwrap()[1].embed).unwrap();

    // Verify fallback replacement path when sender has no edit override.
    let fallback_sender = Arc::new(RecordingSender::without_edit());
    let stage2 = Arc::new(Mutex::new(stage.lock().unwrap().clone()));
    let fallback_eval = MatchEvaluator::new(
        match_repo.clone(),
        settings,
        fallback_sender.clone(),
        MatchEvaluatorOptions {
            nba_summary_fetcher: Some(Arc::new(move |_| {
                let s = stage2.lock().unwrap().clone();
                Box::pin(async move { Ok(s) })
            })),
            ..Default::default()
        },
    );
    match_repo
        .update_match_state(
            "nba:401910114",
            TrackedMatchState::InProgress,
            0,
            r#"{"period":2}"#,
            Some("2026-12-15T04:10:00Z"),
        )
        .unwrap();
    match_repo
        .upsert_dispatched_event(
            "guild-1",
            "chan-sports",
            "nba:401910114",
            "living_card",
            Some("old-id"),
        )
        .unwrap();
    let mut q3_snap = base;
    q3_snap.status = MatchStatus::InProgress;
    q3_snap.period = Some(3);
    q3_snap.status_detail_name = Some("STATUS_END_PERIOD".to_owned());
    *provider.active.lock().unwrap() = vec![q3_snap];
    fallback_eval
        .evaluate_active_matches("guild-1", &provider, dt("2026-12-15T04:40:00Z"))
        .await
        .expect("fallback replace");
    assert_eq!(fallback_sender.sent.lock().unwrap().len(), 1);
    assert_eq!(
        match_repo
            .get_dispatched_message_id("guild-1", "chan-sports", "nba:401910114", "living_card")
            .unwrap()
            .as_deref(),
        Some("card-1")
    );
}

#[tokio::test]
async fn epl_lol_valorant_cs2_living_cards_edit_in_place_without_leaks() {
    // EPL Halftime -> Final
    {
        let raw: Value = serde_json::from_str(
            &fs::read_to_string(repo_fixture_path(
                "espn-epl-arsenal-bournemouth-20261213.json",
            ))
            .unwrap(),
        )
        .unwrap();
        let full = parse_epl_match_summary(raw, "401878746", "eng.1", false).unwrap();
        let mut ht = full.clone();
        ht.completed = false;
        ht.home.score = 1;
        ht.home.winner = false;
        ht.away.score = 1;
        ht.away.winner = false;
        ht.key_events.retain(|e| e.minute <= 45);
        let phase = Arc::new(Mutex::new(ht));
        let phase_ref = Arc::clone(&phase);

        let (settings, sub_repo, match_repo, _, _) = harness();
        add_sub(&sub_repo, "guild-1", LeagueCode::Epl, "359", "Arsenal");
        let sender = Arc::new(RecordingSender::new());
        let evaluator = MatchEvaluator::new(
            match_repo,
            settings,
            sender.clone(),
            MatchEvaluatorOptions {
                epl_summary_fetcher: Some(Arc::new(move |_, _| {
                    let s = phase_ref.lock().unwrap().clone();
                    Box::pin(async move { Ok(s) })
                })),
                ..Default::default()
            },
        );
        let base = CanonicalMatch {
            league_code: LeagueCode::Epl,
            source: "espn-epl".to_owned(),
            competition_slug: None,
            external_match_id: "401878746".to_owned(),
            dedup_key: "epl:401878746".to_owned(),
            tournament_name: "English Premier League".to_owned(),
            home_team_id: "359".to_owned(),
            away_team_id: "349".to_owned(),
            home_name: "Arsenal".to_owned(),
            away_name: "AFC Bournemouth".to_owned(),
            scheduled_start_utc: "2026-12-13T14:00:00Z".to_owned(),
            status: MatchStatus::Scheduled,
            period: None,
            display_clock: None,
            status_detail_name: None,
            result: None,
        };
        let mut ht_snap = base.clone();
        ht_snap.status = MatchStatus::InProgress;
        ht_snap.period = Some(1);
        ht_snap.status_detail_name = Some("STATUS_HALFTIME".to_owned());
        let provider = MockProvider::new(
            "espn-epl",
            LeagueCode::Epl,
            false,
            vec![base.clone()],
            vec![ht_snap],
            empty_roster(RosterQuality::Unavailable, "359", "Arsenal", "349", "BOU"),
        );
        evaluator
            .sync_schedule(&provider, 7, dt("2026-12-13T13:00:00Z"))
            .await
            .unwrap();
        evaluator
            .evaluate_active_matches("guild-1", &provider, dt("2026-12-13T14:50:00Z"))
            .await
            .unwrap();
        assert_eq!(sender.sent.lock().unwrap().len(), 1);
        assert_no_spoiler_leak(&sender.sent.lock().unwrap()[0].embed).unwrap();

        *phase.lock().unwrap() = full;
        let mut fin = base;
        fin.status = MatchStatus::Final;
        fin.period = Some(2);
        fin.result = Some(CanonicalResult {
            home_score: 4,
            away_score: 1,
            winner_team_id: Some("359".to_owned()),
            winner_name: Some("Arsenal".to_owned()),
            is_draw: false,
        });
        *provider.active.lock().unwrap() = vec![fin];
        evaluator
            .evaluate_active_matches("guild-1", &provider, dt("2026-12-13T15:52:00Z"))
            .await
            .unwrap();
        evaluator
            .evaluate_active_matches("guild-1", &provider, dt("2026-12-13T15:54:00Z"))
            .await
            .unwrap();
        assert_eq!(sender.edited.lock().unwrap().len(), 1);
        assert_no_spoiler_leak(&sender.edited.lock().unwrap()[0].embed).unwrap();
    }

    // LoL Game 1 -> Game 2 -> Final (verifies is_new_game predicate and uniform 5-slot BO5)
    {
        let input: LolSeriesFixtureInput = serde_json::from_str(
            &fs::read_to_string(repo_fixture_path("lol-worlds-2026-blg-t1.json")).unwrap(),
        )
        .unwrap();
        let full = parse_lol_series_from_sources(&input);
        let mut g1 = full.clone();
        g1.completed = false;
        g1.winner_team_id = None;
        g1.mvp = None;
        g1.games = full.games[..1].to_vec();
        let mut g2 = g1.clone();
        g2.games = full.games[..2].to_vec();
        let cur = Arc::new(Mutex::new(g1));
        let cur_ref = Arc::clone(&cur);
        let saw_predicate = Arc::new(Mutex::new(Vec::<bool>::new()));
        let saw_ref = Arc::clone(&saw_predicate);

        let (settings, sub_repo, match_repo, _, _) = harness();
        add_sub(&sub_repo, "guild-1", LeagueCode::Lol, "t1", "T1");
        let sender = Arc::new(RecordingSender::new());
        let evaluator = MatchEvaluator::new(
            match_repo.clone(),
            settings,
            sender.clone(),
            MatchEvaluatorOptions {
                lol_series_summary_fetcher: Some(Arc::new(move |_, pred| {
                    let s = cur_ref.lock().unwrap().clone();
                    if let Some(is_new) = pred {
                        saw_ref.lock().unwrap().push(is_new(1));
                    } else {
                        saw_ref.lock().unwrap().push(false);
                    }
                    Box::pin(async move { Ok(Some(s)) })
                })),
                ..Default::default()
            },
        );
        let base = CanonicalMatch {
            league_code: LeagueCode::Lol,
            source: "lol-riot".to_owned(),
            competition_slug: None,
            external_match_id: "115660540726095121".to_owned(),
            dedup_key: "lol:blg_vs_t1:83000".to_owned(),
            tournament_name: "Worlds — Semifinals (BO5)".to_owned(),
            home_team_id: "blg".to_owned(),
            away_team_id: "t1".to_owned(),
            home_name: "Bilibili Gaming".to_owned(),
            away_name: "T1".to_owned(),
            scheduled_start_utc: "2026-11-08T22:00:00Z".to_owned(),
            status: MatchStatus::Scheduled,
            period: None,
            display_clock: None,
            status_detail_name: None,
            result: None,
        };
        match_repo
            .upsert_scheduled_match(&base, TrackedMatchState::Scheduled)
            .unwrap();
        let mut live = base.clone();
        live.status = MatchStatus::InProgress;
        let provider = MockProvider::new(
            "lol-mock",
            LeagueCode::Lol,
            true,
            vec![live.clone()],
            vec![live],
            empty_roster(RosterQuality::Unavailable, "blg", "BLG", "t1", "T1"),
        );
        evaluator
            .evaluate_active_matches("guild-1", &provider, dt("2026-11-08T22:50:00Z"))
            .await
            .unwrap();
        assert_eq!(sender.sent.lock().unwrap().len(), 1);
        assert_eq!(
            sender.sent.lock().unwrap()[0].embed.fields[0]
                .value
                .lines()
                .count(),
            5
        );
        assert!(!sender.sent.lock().unwrap()[0]
            .embed
            .description
            .as_deref()
            .unwrap()
            .contains("**MVP:**"));

        *cur.lock().unwrap() = g2;
        evaluator
            .evaluate_active_matches("guild-1", &provider, dt("2026-11-08T23:40:00Z"))
            .await
            .unwrap();
        assert_eq!(sender.edited.lock().unwrap().len(), 1);
        assert_eq!(*saw_predicate.lock().unwrap(), vec![true, false]);

        *cur.lock().unwrap() = full;
        let mut fin = base;
        fin.status = MatchStatus::Final;
        fin.result = Some(CanonicalResult {
            home_score: 3,
            away_score: 1,
            winner_team_id: Some("blg".to_owned()),
            winner_name: Some("Bilibili Gaming".to_owned()),
            is_draw: false,
        });
        *provider.active.lock().unwrap() = vec![fin];
        evaluator
            .evaluate_active_matches("guild-1", &provider, dt("2026-11-09T01:36:00Z"))
            .await
            .unwrap();
        evaluator
            .evaluate_active_matches("guild-1", &provider, dt("2026-11-09T01:38:30Z"))
            .await
            .unwrap();
        assert_eq!(sender.edited.lock().unwrap().len(), 2);
        assert_no_spoiler_leak(&sender.edited.lock().unwrap()[1].embed).unwrap();
    }

    // Valorant Map 1 -> Final
    {
        let html =
            fs::read_to_string(repo_fixture_path("valorant-vlr-100t-fnc-2026.html")).unwrap();
        let full = parse_vlr_match_html(
            &html,
            &ParseVlrMatchOptions {
                match_id: "vlr:803557".to_owned(),
                ..Default::default()
            },
        );
        let mut live_series = full.clone();
        live_series.completed = false;
        live_series.mvp = None;
        live_series.maps = full.maps[..1].to_vec();
        live_series.team_a.map_wins = 1;
        live_series.team_a.winner = false;
        live_series.team_b.map_wins = 0;
        live_series.team_b.winner = false;
        let cur = Arc::new(Mutex::new(live_series));
        let cur_ref = Arc::clone(&cur);

        let (settings, sub_repo, match_repo, _, _) = harness();
        add_sub(
            &sub_repo,
            "guild-1",
            LeagueCode::Valorant,
            "100t",
            "100 Thieves",
        );
        let sender = Arc::new(RecordingSender::new());
        let evaluator = MatchEvaluator::new(
            match_repo,
            settings,
            sender.clone(),
            MatchEvaluatorOptions {
                valorant_series_summary_fetcher: Some(Arc::new(move |_| {
                    let s = cur_ref.lock().unwrap().clone();
                    Box::pin(async move { Ok(Some(s)) })
                })),
                ..Default::default()
            },
        );
        let base = CanonicalMatch {
            league_code: LeagueCode::Valorant,
            source: "valorant-vlr".to_owned(),
            competition_slug: None,
            external_match_id: "vlr:803557".to_owned(),
            dedup_key: "valorant:100t_vs_fnc:83001".to_owned(),
            tournament_name: full.tournament_name.clone(),
            home_team_id: "100t".to_owned(),
            away_team_id: "fnc".to_owned(),
            home_name: "100 Thieves".to_owned(),
            away_name: "FNATIC".to_owned(),
            scheduled_start_utc: "2026-12-20T18:30:00Z".to_owned(),
            status: MatchStatus::InProgress,
            period: None,
            display_clock: None,
            status_detail_name: None,
            result: None,
        };
        let provider = MockProvider::new(
            "valorant-hybrid",
            LeagueCode::Valorant,
            true,
            vec![base.clone()],
            vec![base.clone()],
            empty_roster(RosterQuality::Expected, "100t", "100T", "fnc", "FNC"),
        );
        evaluator
            .sync_schedule(&provider, 7, dt("2026-12-20T18:00:00Z"))
            .await
            .unwrap();
        evaluator
            .evaluate_active_matches("guild-1", &provider, dt("2026-12-20T19:15:00Z"))
            .await
            .unwrap();
        assert_eq!(sender.sent.lock().unwrap().len(), 1);
        assert_eq!(
            sender.sent.lock().unwrap()[0].embed.fields[0]
                .value
                .lines()
                .count(),
            3
        );
        assert!(!sender.sent.lock().unwrap()[0]
            .embed
            .description
            .as_deref()
            .unwrap()
            .contains("**MVP:**"));

        *cur.lock().unwrap() = full;
        let mut fin = base;
        fin.status = MatchStatus::Final;
        fin.result = Some(CanonicalResult {
            home_score: 2,
            away_score: 0,
            winner_team_id: Some("100t".to_owned()),
            winner_name: Some("100 Thieves".to_owned()),
            is_draw: false,
        });
        *provider.active.lock().unwrap() = vec![fin];
        evaluator
            .evaluate_active_matches("guild-1", &provider, dt("2026-12-20T20:00:00Z"))
            .await
            .unwrap();
        assert!(sender.edited.lock().unwrap().is_empty());
        evaluator
            .evaluate_active_matches("guild-1", &provider, dt("2026-12-20T20:01:00Z"))
            .await
            .unwrap();
        assert_eq!(sender.edited.lock().unwrap().len(), 1);
        assert!(sender.edited.lock().unwrap()[0]
            .embed
            .description
            .as_deref()
            .unwrap()
            .contains("**MVP:**"));
    }

    // CS2 Map 1 -> Map 2 -> Final
    {
        let html = fs::read_to_string(repo_fixture_path("cs2-dust2-navi-furia-2026.html")).unwrap();
        let full = parse_dust2_match_html(&html, "dust2:2400796", &Cs2MatchOverrides::default());
        let mut m1 = full.clone();
        m1.completed = false;
        m1.mvp = None;
        m1.team_a.map_wins = 0;
        m1.team_a.winner = false;
        m1.team_b.map_wins = 1;
        m1.team_b.winner = false;
        m1.maps = full.maps[..1].to_vec();
        let mut m2 = m1.clone();
        m2.team_b.map_wins = 2;
        m2.maps = full.maps[..2].to_vec();
        let cur = Arc::new(Mutex::new(m1));
        let cur_ref = Arc::clone(&cur);

        let (settings, sub_repo, match_repo, _, _) = harness();
        add_sub(
            &sub_repo,
            "guild-1",
            LeagueCode::Cs2,
            "navi",
            "Natus Vincere",
        );
        let sender = Arc::new(RecordingSender::new());
        let evaluator = MatchEvaluator::new(
            match_repo,
            settings,
            sender.clone(),
            MatchEvaluatorOptions {
                cs2_series_summary_fetcher: Some(Arc::new(move |_| {
                    let s = cur_ref.lock().unwrap().clone();
                    Box::pin(async move { Ok(Some(s)) })
                })),
                ..Default::default()
            },
        );
        let base = CanonicalMatch {
            league_code: LeagueCode::Cs2,
            source: "cs2-dust2".to_owned(),
            competition_slug: None,
            external_match_id: "dust2:2400796".to_owned(),
            dedup_key: "cs2:furia_vs_navi:83200".to_owned(),
            tournament_name: full.tournament_name.clone(),
            home_team_id: "navi".to_owned(),
            away_team_id: "furia".to_owned(),
            home_name: "Natus Vincere".to_owned(),
            away_name: "FURIA".to_owned(),
            scheduled_start_utc: full.scheduled_start_utc.clone(),
            status: MatchStatus::InProgress,
            period: None,
            display_clock: None,
            status_detail_name: None,
            result: None,
        };
        let now = dt("2026-12-13T11:30:00Z");
        let provider = MockProvider::new(
            "cs2-hybrid",
            LeagueCode::Cs2,
            false,
            vec![base.clone()],
            vec![base.clone()],
            empty_roster(RosterQuality::Unavailable, "navi", "NAVI", "furia", "FURIA"),
        );
        evaluator.sync_schedule(&provider, 7, now).await.unwrap();
        evaluator
            .evaluate_active_matches("guild-1", &provider, now)
            .await
            .unwrap();
        assert_eq!(sender.sent.lock().unwrap().len(), 1);
        assert_eq!(
            sender.sent.lock().unwrap()[0].embed.fields[0]
                .value
                .lines()
                .count(),
            5
        );

        *cur.lock().unwrap() = m2;
        evaluator
            .evaluate_active_matches("guild-1", &provider, now + Duration::minutes(1))
            .await
            .unwrap();
        assert_eq!(sender.edited.lock().unwrap().len(), 1);

        *cur.lock().unwrap() = full;
        let mut fin = base;
        fin.status = MatchStatus::Final;
        fin.result = Some(CanonicalResult {
            home_score: 1,
            away_score: 3,
            winner_team_id: Some("furia".to_owned()),
            winner_name: Some("FURIA".to_owned()),
            is_draw: false,
        });
        *provider.active.lock().unwrap() = vec![fin];
        evaluator
            .evaluate_active_matches("guild-1", &provider, now + Duration::minutes(2))
            .await
            .unwrap();
        let res = evaluator
            .evaluate_active_matches("guild-1", &provider, now + Duration::minutes(3))
            .await
            .unwrap();
        assert_eq!(res.final_sent, 1);
        assert_eq!(sender.edited.lock().unwrap().len(), 2);
        assert_no_spoiler_leak(&sender.edited.lock().unwrap()[1].embed).unwrap();
    }
}
