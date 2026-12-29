use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use sr_core::config::{load_env, DEFAULT_LOL_ESPORTS_API_KEY};
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalRoster, LeagueCode, LeagueProvider, LineupPlayer,
    MatchStatus, RosterQuality, TeamLineup, TrackedMatchRecord, TrackedMatchState,
};
use sr_core::xml::parse_date_ms;
use sr_lol::{
    build_lol_dedup_key, fetch_lol_standings, format_win_pct, get_leaguepedia_team_names,
    get_riot_team_slug, parse_lol_standings, resolve_lol_team_id, FetchLolStandingsOptions,
    JsonFetcherFn, LolHybridProvider, LolHybridProviderOptions, LolLeaguepediaProvider,
    LolLeaguepediaProviderOptions, LolRiotProvider, LolRiotProviderOptions, MediaWikiHttpResponse,
    MediaWikiTransport, ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES, LCK_LEAGUEPEDIA_TEAM_NAMES,
    OFFICIAL_RIOT_LEAGUE_SLUGS,
};

fn read_json_fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join(name);
    let raw = fs::read_to_string(&path).unwrap_or_else(|e| panic!("failed reading {path:?}: {e}"));
    serde_json::from_str(&raw).expect("valid fixture json")
}

#[allow(clippy::too_many_arguments)]
fn make_match(
    source: &str,
    external_id: &str,
    home_id: &str,
    away_id: &str,
    home_name: &str,
    away_name: &str,
    start_utc: &str,
    tournament: &str,
) -> CanonicalMatch {
    CanonicalMatch {
        league_code: LeagueCode::Lol,
        source: source.to_owned(),
        competition_slug: None,
        external_match_id: external_id.to_owned(),
        dedup_key: build_lol_dedup_key(home_id, away_id, start_utc),
        tournament_name: tournament.to_owned(),
        home_team_id: home_id.to_owned(),
        away_team_id: away_id.to_owned(),
        home_name: home_name.to_owned(),
        away_name: away_name.to_owned(),
        scheduled_start_utc: start_utc.to_owned(),
        status: MatchStatus::Scheduled,
        period: None,
        display_clock: None,
        status_detail_name: None,
        result: None,
    }
}

fn make_tracked(m: &CanonicalMatch) -> TrackedMatchRecord {
    TrackedMatchRecord {
        id: 1,
        league_code: m.league_code,
        source: m.source.clone(),
        external_match_id: m.external_match_id.clone(),
        dedup_key: m.dedup_key.clone(),
        tournament_name: m.tournament_name.clone(),
        home_team_id: m.home_team_id.clone(),
        away_team_id: m.away_team_id.clone(),
        home_name: m.home_name.clone(),
        away_name: m.away_name.clone(),
        scheduled_start_utc: m.scheduled_start_utc.clone(),
        status: TrackedMatchState::Scheduled,
        final_confirm_count: 0,
        last_payload_json: "{}".to_owned(),
        updated_at: m.scheduled_start_utc.clone(),
    }
}

#[test]
fn team_mapper_and_default_env_key() {
    assert_eq!(resolve_lol_team_id("T1", "T1"), "t1");
    assert_eq!(resolve_lol_team_id("GEN", "Gen.G Esports"), "geng");
    assert_eq!(resolve_lol_team_id("KRX", "KIWOOM DRX"), "drx");
    assert_eq!(resolve_lol_team_id("DNS", "DN SOOPers"), "dnf");
    assert_eq!(resolve_lol_team_id("BRO", "HANJIN BRION"), "bro");
    assert_eq!(resolve_lol_team_id("G2", "G2 Esports"), "g2");

    assert_eq!(get_riot_team_slug("geng"), "gen-g");
    assert_eq!(get_riot_team_slug("dnf"), "dn-soopers");

    assert_eq!(
        build_lol_dedup_key("t1", "geng", "2026-12-15T08:00:00Z"),
        build_lol_dedup_key("geng", "t1", "2026-12-15T08:00:00Z"),
    );

    assert!(LCK_LEAGUEPEDIA_TEAM_NAMES.contains(&"T1"));
    assert!(LCK_LEAGUEPEDIA_TEAM_NAMES.contains(&"Gen.G"));
    assert!(LCK_LEAGUEPEDIA_TEAM_NAMES.contains(&"DN SOOPers"));
    assert_eq!(get_leaguepedia_team_names("g2"), vec!["G2 Esports"]);
    assert_eq!(get_leaguepedia_team_names("blg"), vec!["Bilibili Gaming"]);
    assert_eq!(resolve_lol_team_id("", "G2 Esports"), "g2");
    assert_eq!(resolve_lol_team_id("", "Bilibili Gaming"), "blg");

    assert_eq!(resolve_lol_team_id("BLG", "Bilibili Gaming"), "blg");
    assert_eq!(resolve_lol_team_id("TES", "Top Esports"), "tes");
    assert_eq!(resolve_lol_team_id("MKOI", "Movistar KOI"), "mkoi");
    assert_eq!(resolve_lol_team_id("TL", "Team Liquid"), "tl");
    assert_eq!(resolve_lol_team_id("C9", "Cloud9"), "c9");
    assert_eq!(get_riot_team_slug("blg"), "bilibili-gaming");
    assert_eq!(get_riot_team_slug("mkoi"), "mad-lions-koi");
    assert_eq!(get_riot_team_slug("tl"), "team-liquid");
    assert!(ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES.contains(&"Bilibili Gaming"));
    assert!(ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES.contains(&"T1"));
    assert!(ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES.contains(&"G2 Esports"));
    assert!(ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES.contains(&"Cloud9"));

    let default_cfg = load_env([
        ("DISCORD_BOT_TOKEN", "t"),
        ("DISCORD_CLIENT_ID", "c"),
        ("DISCORD_GUILD_ID", "g"),
    ])
    .expect("default env config");
    assert_eq!(default_cfg.lol_esports_api_key, DEFAULT_LOL_ESPORTS_API_KEY);

    let custom_cfg = load_env([
        ("DISCORD_BOT_TOKEN", "t"),
        ("DISCORD_CLIENT_ID", "c"),
        ("DISCORD_GUILD_ID", "g"),
        ("LOL_ESPORTS_API_KEY", "custom-key"),
    ])
    .expect("custom env config");
    assert_eq!(custom_cfg.lol_esports_api_key, "custom-key");
}

#[tokio::test]
async fn riot_provider_discovers_leagues_routes_active_and_parses_rosters() {
    let leagues = read_json_fixture("lol-riot-leagues.json");
    let schedule = read_json_fixture("lol-riot-schedule.json");
    type CallLog = Arc<Mutex<Vec<(String, Vec<(String, String)>)>>>;
    let calls: CallLog = Arc::new(Mutex::new(Vec::new()));
    let return_empty_once = Arc::new(AtomicUsize::new(0));

    let calls_ref = Arc::clone(&calls);
    let empty_ref = Arc::clone(&return_empty_once);
    let fetcher: JsonFetcherFn = Arc::new(move |url, headers| {
        let leagues = leagues.clone();
        let schedule = schedule.clone();
        let calls_ref = Arc::clone(&calls_ref);
        let empty_ref = Arc::clone(&empty_ref);
        Box::pin(async move {
            calls_ref.lock().unwrap().push((url.clone(), headers));
            if url.contains("getLeagues") {
                return Ok(leagues);
            }
            if url.contains("leagueId=98767991310872058") {
                if empty_ref.load(Ordering::SeqCst) > 0 {
                    empty_ref.store(0, Ordering::SeqCst);
                    return Ok(json!({ "data": { "schedule": { "events": [] } } }));
                }
                return Ok(schedule);
            }
            Ok(json!({ "data": { "schedule": { "events": [] } } }))
        })
    });

    let provider = LolRiotProvider::new(LolRiotProviderOptions {
        api_key: Some("test-key".to_owned()),
        fetcher: Some(fetcher),
        now_provider: Some(Arc::new(|| parse_date_ms("2026-12-15T00:00:00Z").unwrap())),
    });

    let matches = provider.fetch_schedule(7).await.expect("schedule");
    assert_eq!(calls.lock().unwrap().len(), 5);
    assert!(calls.lock().unwrap()[0].0.contains("getLeagues"));
    assert!(calls.lock().unwrap()[0]
        .1
        .contains(&("x-api-key".to_owned(), "test-key".to_owned())));
    assert_eq!(matches.len(), 3);

    let upcoming = matches
        .iter()
        .find(|m| m.external_match_id == "115548128962971999")
        .unwrap();
    assert_eq!(upcoming.tournament_name, "LCK — Week 1 (BO3)");
    assert_eq!(upcoming.home_team_id, "t1");
    assert_eq!(upcoming.away_team_id, "geng");
    assert_eq!(upcoming.status, MatchStatus::Scheduled);

    let tracked = make_tracked(upcoming);
    calls.lock().unwrap().clear();
    let active = provider
        .fetch_active_matches(std::slice::from_ref(&tracked))
        .await
        .expect("active");
    assert_eq!(active, vec![upcoming.clone()]);
    assert_eq!(calls.lock().unwrap().len(), 1);

    calls.lock().unwrap().clear();
    return_empty_once.store(1, Ordering::SeqCst);
    let missed = provider
        .fetch_active_matches(&[tracked])
        .await
        .expect("fallback active");
    assert!(missed.is_empty());
    assert_eq!(calls.lock().unwrap().len(), 4);

    let rebranded = matches
        .iter()
        .find(|m| m.external_match_id == "115548128963037519")
        .unwrap();
    assert_eq!(rebranded.home_team_id, "bro");
    assert_eq!(rebranded.away_team_id, "drx");
    let res = rebranded.result.as_ref().unwrap();
    assert_eq!(res.home_score, 1);
    assert_eq!(res.away_score, 2);
    assert_eq!(res.winner_team_id.as_deref(), Some("drx"));
    assert_eq!(res.winner_name.as_deref(), Some("KIWOOM DRX"));
    assert!(!res.is_draw);

    // Rosters
    let teams_map = read_json_fixture("lol-riot-teams.json");
    let roster_provider = LolRiotProvider::new(LolRiotProviderOptions {
        api_key: None,
        fetcher: Some(Arc::new(move |url, _| {
            let teams_map = teams_map.clone();
            Box::pin(async move {
                if url.contains("id=t1") {
                    return Ok(teams_map["t1"].clone());
                }
                if url.contains("id=gen-g") {
                    return Ok(teams_map["gen-g"].clone());
                }
                Err("404 Not Found".into())
            })
        })),
        now_provider: None,
    });

    let roster_match = TrackedMatchRecord {
        id: 1,
        league_code: LeagueCode::Lol,
        source: "lol-riot".to_owned(),
        external_match_id: "115548128962971999".to_owned(),
        dedup_key: "lol:geng_vs_t1:83236".to_owned(),
        tournament_name: "LCK (BO3)".to_owned(),
        home_team_id: "t1".to_owned(),
        away_team_id: "geng".to_owned(),
        home_name: "T1".to_owned(),
        away_name: "Gen.G Esports".to_owned(),
        scheduled_start_utc: "2026-12-15T08:00:00Z".to_owned(),
        status: TrackedMatchState::Scheduled,
        final_confirm_count: 0,
        last_payload_json: "{}".to_owned(),
        updated_at: "2026-12-15T00:00:00Z".to_owned(),
    };
    let roster = roster_provider
        .fetch_pre_game_roster(&roster_match)
        .await
        .expect("roster");
    assert_eq!(roster.quality, RosterQuality::Expected);
    assert_eq!(
        roster
            .home
            .players
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Doran", "Oner", "Faker", "Gumayusi", "Keria"]
    );
    assert_eq!(roster.away.players.len(), 5);

    let mut partial_match = roster_match;
    partial_match.away_team_id = "g2".to_owned();
    partial_match.away_name = "G2 Esports".to_owned();
    let partial = roster_provider
        .fetch_pre_game_roster(&partial_match)
        .await
        .expect("partial roster");
    assert_eq!(partial.quality, RosterQuality::Expected);
    assert_eq!(partial.home.players.len(), 5);
    assert!(partial.away.players.is_empty());

    // Malformed payload rejected
    let bad_provider = LolRiotProvider::new(LolRiotProviderOptions {
        api_key: None,
        fetcher: Some(Arc::new(|_, _| {
            Box::pin(async { Ok(json!({ "bad": true })) })
        })),
        now_provider: None,
    });
    assert!(bad_provider.fetch_schedule(7).await.is_err());
}

#[tokio::test]
async fn riot_multi_region_schedule_discovery() {
    assert_eq!(
        OFFICIAL_RIOT_LEAGUE_SLUGS,
        [
            "lck",
            "lpl",
            "lec",
            "lcs",
            "lta_n",
            "first_stand",
            "msi",
            "worlds"
        ]
    );
    let provider = LolRiotProvider::new(LolRiotProviderOptions {
        api_key: Some("test-key".to_owned()),
        fetcher: Some(Arc::new(|url, _| {
            Box::pin(async move {
                if url.contains("getLeagues") {
                    return Ok(json!({
                        "data": {
                            "leagues": [
                                { "id": "1", "slug": "lck", "name": "LCK" },
                                { "id": "2", "slug": "lpl", "name": "LPL" },
                                { "id": "3", "slug": "lec", "name": "LEC" },
                                { "id": "4", "slug": "lcs", "name": "LCS" },
                                { "id": "5", "slug": "worlds", "name": "Worlds" }
                            ]
                        }
                    }));
                }
                if url.contains("leagueId=2") {
                    return Ok(json!({
                        "data": { "schedule": { "events": [{
                            "startTime": "2026-11-08T12:00:00Z",
                            "state": "unstarted",
                            "type": "match",
                            "blockName": "Playoffs",
                            "match": {
                                "id": "lpl-1",
                                "strategy": { "count": 5 },
                                "teams": [
                                    { "name": "Bilibili Gaming", "code": "BLG" },
                                    { "name": "Top Esports", "code": "TES" }
                                ]
                            }
                        }]}}
                    }));
                }
                if url.contains("leagueId=3") {
                    return Ok(json!({
                        "data": { "schedule": { "events": [{
                            "startTime": "2026-11-08T18:00:00Z",
                            "state": "unstarted",
                            "type": "match",
                            "blockName": "Finals",
                            "match": {
                                "id": "lec-1",
                                "strategy": { "count": 5 },
                                "teams": [
                                    { "name": "G2 Esports", "code": "G2" },
                                    { "name": "Fnatic", "code": "FNC" }
                                ]
                            }
                        }]}}
                    }));
                }
                Ok(json!({ "data": { "schedule": { "events": [] } } }))
            })
        })),
        now_provider: Some(Arc::new(|| parse_date_ms("2026-11-07T00:00:00Z").unwrap())),
    });

    let matches = provider.fetch_schedule(7).await.expect("multi-region");
    assert_eq!(matches.len(), 2);
    assert_eq!(matches[0].home_team_id, "blg");
    assert_eq!(matches[0].away_team_id, "tes");
    assert_eq!(matches[1].home_team_id, "g2");
    assert_eq!(matches[1].away_team_id, "fnc");
}

#[tokio::test]
async fn leaguepedia_provider_matches_rosters_pacing_and_login() {
    let match_fixture = read_json_fixture("lol-leaguepedia-matches.json");
    let roster_fixture = read_json_fixture("lol-leaguepedia-rosters.json");
    let urls: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    let urls_ref = Arc::clone(&urls);
    let mf = match_fixture.clone();
    let rf = roster_fixture.clone();
    let provider = LolLeaguepediaProvider::new(LolLeaguepediaProviderOptions {
        min_interval_ms: 0,
        fetcher: Some(Arc::new(move |url, _| {
            urls_ref.lock().unwrap().push(url.clone());
            let mf = mf.clone();
            let rf = rf.clone();
            Box::pin(async move {
                if url.contains("TournamentRosters") {
                    Ok(rf)
                } else {
                    Ok(mf)
                }
            })
        })),
        now_provider: Some(Arc::new(|| parse_date_ms("2026-12-15T00:00:00Z").unwrap())),
        ..Default::default()
    });

    let matches = provider.fetch_schedule(7).await.expect("lp schedule");
    assert_eq!(urls.lock().unwrap().len(), 1);
    assert!(urls.lock().unwrap()[0].contains("tables=MatchSchedule%3DMS"));
    assert_eq!(matches.len(), 5);

    let ewc_completed = matches
        .iter()
        .find(|m| {
            m.tournament_name == "Esports World Cup 2026 — Semifinals (BO3)"
                && m.status == MatchStatus::Final
        })
        .unwrap();
    assert_eq!(ewc_completed.source, "lol-leaguepedia");
    assert_eq!(ewc_completed.home_team_id, "t1");
    assert_eq!(ewc_completed.away_team_id, "g2");
    assert_eq!(ewc_completed.result.as_ref().unwrap().home_score, 2);
    assert_eq!(ewc_completed.result.as_ref().unwrap().away_score, 1);
    assert_eq!(
        ewc_completed
            .result
            .as_ref()
            .unwrap()
            .winner_team_id
            .as_deref(),
        Some("t1")
    );

    let kespa = matches
        .iter()
        .find(|m| m.tournament_name.contains("KeSPA Cup 2026"))
        .unwrap();
    assert_eq!(kespa.status, MatchStatus::Final);
    assert_eq!(
        kespa.result.as_ref().unwrap().winner_team_id.as_deref(),
        Some("hle")
    );
    assert_eq!(kespa.result.as_ref().unwrap().home_score, 0);
    assert_eq!(kespa.result.as_ref().unwrap().away_score, 2);

    let red_bull = matches
        .iter()
        .find(|m| m.tournament_name.contains("Red Bull"))
        .unwrap();
    assert_eq!(
        red_bull.tournament_name,
        "Red Bull League of Its Own 2026 — Showmatch"
    );

    let lck_overlap = matches
        .iter()
        .find(|m| m.tournament_name.starts_with("LCK 2026"))
        .unwrap();
    assert_eq!(
        lck_overlap.dedup_key,
        build_lol_dedup_key("t1", "geng", "2026-12-15T08:00:00Z")
    );

    let ewc_scheduled = matches
        .iter()
        .find(|m| {
            m.tournament_name == "Esports World Cup 2026 — Semifinals (BO3)"
                && m.status == MatchStatus::Scheduled
        })
        .unwrap();
    let roster = provider
        .fetch_pre_game_roster(&make_tracked(ewc_scheduled))
        .await
        .expect("lp roster");
    assert_eq!(roster.quality, RosterQuality::Expected);
    assert_eq!(
        roster.home.players,
        vec![
            LineupPlayer {
                name: "Doran".to_owned(),
                position: Some("TOP".to_owned())
            },
            LineupPlayer {
                name: "Oner".to_owned(),
                position: Some("JUNGLE".to_owned())
            },
            LineupPlayer {
                name: "Faker".to_owned(),
                position: Some("MID".to_owned())
            },
            LineupPlayer {
                name: "Peyz".to_owned(),
                position: Some("BOTTOM".to_owned())
            },
            LineupPlayer {
                name: "Keria".to_owned(),
                position: Some("SUPPORT".to_owned())
            },
        ]
    );
    assert_eq!(
        roster
            .away
            .players
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        vec!["BrokenBlade", "SkewMond", "Caps", "Hans Sama", "Labrov"]
    );

    // Serial pacing check
    let timestamps: Arc<Mutex<Vec<i64>>> = Arc::new(Mutex::new(Vec::new()));
    let ts_ref = Arc::clone(&timestamps);
    let paced_provider = LolLeaguepediaProvider::new(LolLeaguepediaProviderOptions {
        min_interval_ms: 40,
        fetcher: Some(Arc::new(move |_, _| {
            let ts_ref = Arc::clone(&ts_ref);
            Box::pin(async move {
                ts_ref
                    .lock()
                    .unwrap()
                    .push(chrono::Utc::now().timestamp_millis());
                Ok(json!({ "cargoquery": [] }))
            })
        })),
        ..Default::default()
    });
    let _ = tokio::join!(
        paced_provider.fetch_schedule(3),
        paced_provider.fetch_schedule(3)
    );
    let recorded = timestamps.lock().unwrap().clone();
    assert_eq!(recorded.len(), 2);
    assert!(recorded[1] - recorded[0] >= 30);

    // MediaWiki bot cookie handshake + fallback on login failure
    struct MockMwTransport {
        fail: bool,
        calls: AtomicUsize,
    }
    impl MediaWikiTransport for MockMwTransport {
        fn get<'a>(
            &'a self,
            url: &'a str,
            _headers: &'a [(String, String)],
            _timeout: Duration,
        ) -> BoxFuture<'a, Result<MediaWikiHttpResponse, BoxError>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                if self.fail {
                    return Ok(MediaWikiHttpResponse {
                        status: 403,
                        headers: vec![],
                        body: "Forbidden".to_owned(),
                    });
                }
                assert!(url.contains("meta=tokens"));
                Ok(MediaWikiHttpResponse {
                    status: 200,
                    headers: vec![(
                        "set-cookie".to_owned(),
                        "fandom_session=abc123; Path=/; HttpOnly".to_owned(),
                    )],
                    body: r#"{"query":{"tokens":{"logintoken":"tok+123\\"}}}"#.to_owned(),
                })
            })
        }
        fn post_form<'a>(
            &'a self,
            _url: &'a str,
            headers: &'a [(String, String)],
            _body: &'a str,
            _timeout: Duration,
        ) -> BoxFuture<'a, Result<MediaWikiHttpResponse, BoxError>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                let cookie = headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                    .map(|(_, v)| v.as_str())
                    .unwrap_or("");
                assert!(cookie.contains("fandom_session=abc123"));
                Ok(MediaWikiHttpResponse {
                    status: 200,
                    headers: vec![(
                        "set-cookie".to_owned(),
                        "fandom_auth=logged_in_cookie; Path=/; HttpOnly".to_owned(),
                    )],
                    body: r#"{"login":{"result":"Success"}}"#.to_owned(),
                })
            })
        }
    }

    let ok_transport = Arc::new(MockMwTransport {
        fail: false,
        calls: AtomicUsize::new(0),
    });
    let seen_cookie = Arc::new(Mutex::new(None::<String>));
    let seen_ref = Arc::clone(&seen_cookie);
    let auth_provider = LolLeaguepediaProvider::new(LolLeaguepediaProviderOptions {
        bot_user: Some("TestBot@Worker".to_owned()),
        bot_pass: Some("secret-pass".to_owned()),
        min_interval_ms: 0,
        login_transport: Some(ok_transport.clone()),
        fetcher: Some(Arc::new(move |_, headers| {
            let cookie = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| v.clone());
            *seen_ref.lock().unwrap() = cookie;
            Box::pin(async { Ok(json!({ "cargoquery": [] })) })
        })),
        ..Default::default()
    });
    auth_provider.fetch_schedule(3).await.expect("auth sched");
    assert_eq!(ok_transport.calls.load(Ordering::SeqCst), 2);
    assert!(seen_cookie
        .lock()
        .unwrap()
        .as_deref()
        .unwrap_or("")
        .contains("fandom_auth=logged_in_cookie"));

    let fail_transport = Arc::new(MockMwTransport {
        fail: true,
        calls: AtomicUsize::new(0),
    });
    let fallback_cookie = Arc::new(Mutex::new(None::<String>));
    let fb_ref = Arc::clone(&fallback_cookie);
    let fallback_provider = LolLeaguepediaProvider::new(LolLeaguepediaProviderOptions {
        bot_user: Some("BrokenBot@Worker".to_owned()),
        bot_pass: Some("wrong".to_owned()),
        min_interval_ms: 0,
        login_transport: Some(fail_transport),
        fetcher: Some(Arc::new(move |_, headers| {
            let cookie = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| v.clone());
            *fb_ref.lock().unwrap() = cookie;
            Box::pin(async { Ok(json!({ "cargoquery": [] })) })
        })),
        ..Default::default()
    });
    assert!(fallback_provider
        .fetch_schedule(3)
        .await
        .unwrap()
        .is_empty());
    assert!(fallback_cookie.lock().unwrap().is_none());

    // Multi-event roster scoring prefers main event over qualifier & matching year
    let multi_rosters = json!({
        "cargoquery": [
            { "title": { "Team": "T1", "OverviewPage": "Esports World Cup 2026/Online Qualifiers/Korea", "RosterLinks": "WrongQualPlayer;;Oner;;Faker;;Peyz;;Keria", "Roles": "Top;;Jungle;;Mid;;Bot;;Support" } },
            { "title": { "Team": "T1", "OverviewPage": "Esports World Cup 2026", "RosterLinks": "Doran (Choi Hyeon-jun);;Oner;;Faker;;Peyz;;Keria", "Roles": "Top;;Jungle;;Mid;;Bot;;Support" } },
            { "title": { "Team": "T1", "OverviewPage": "2025 Season World Championship/Main Event", "RosterLinks": "Zeus;;Oner;;Faker;;Gumayusi;;Keria", "Roles": "Top;;Jungle;;Mid;;Bot;;Support" } },
            { "title": { "Team": "T1", "OverviewPage": "2026 Season World Championship/Main Event", "RosterLinks": "Doran (Choi Hyeon-jun);;Oner;;Faker;;Peyz;;Keria", "Roles": "Top;;Jungle;;Mid;;Bot;;Support" } },
            { "title": { "Team": "Bilibili Gaming", "OverviewPage": "2026 Season World Championship/Main Event", "RosterLinks": "Bin (Chen Ze-Bin);;Xun;;Knight (Zhuo Ding);;Viper (Park Do-hyeon);;ON", "Roles": "Top;;Jungle;;Mid;;Bot;;Support" } }
        ]
    });
    let scorer = LolLeaguepediaProvider::new(LolLeaguepediaProviderOptions {
        min_interval_ms: 0,
        fetcher: Some(Arc::new(move |url, _| {
            assert!(url.contains("2026"));
            let data = multi_rosters.clone();
            Box::pin(async move { Ok(data) })
        })),
        ..Default::default()
    });
    let worlds_tracked = TrackedMatchRecord {
        id: 1,
        league_code: LeagueCode::Lol,
        source: "lol-riot".to_owned(),
        external_match_id: "115660540726095121".to_owned(),
        dedup_key: "lol:blg_vs_t1:83000".to_owned(),
        tournament_name: "Worlds — Semifinals (BO5)".to_owned(),
        home_team_id: "blg".to_owned(),
        away_team_id: "t1".to_owned(),
        home_name: "BILIBILI GAMING".to_owned(),
        away_name: "T1".to_owned(),
        scheduled_start_utc: "2026-11-08T22:00:00Z".to_owned(),
        status: TrackedMatchState::FinalSent,
        final_confirm_count: 2,
        last_payload_json: "{}".to_owned(),
        updated_at: "2026-11-08T22:00:00Z".to_owned(),
    };
    let worlds_roster = scorer.fetch_pre_game_roster(&worlds_tracked).await.unwrap();
    assert_eq!(
        worlds_roster
            .home
            .players
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Bin", "Xun", "Knight", "Viper", "ON"]
    );
    assert_eq!(
        worlds_roster
            .away
            .players
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Doran", "Oner", "Faker", "Peyz", "Keria"]
    );
}

struct StubProvider {
    name: &'static str,
    schedule_fn: Arc<dyn Fn() -> Result<Vec<CanonicalMatch>, BoxError> + Send + Sync>,
    active_fn: Arc<dyn Fn() -> Result<Vec<CanonicalMatch>, BoxError> + Send + Sync>,
    roster_fn: Arc<dyn Fn() -> Result<CanonicalRoster, BoxError> + Send + Sync>,
    schedule_calls: AtomicUsize,
    active_calls: AtomicUsize,
    roster_calls: AtomicUsize,
}

impl LeagueProvider for StubProvider {
    fn name(&self) -> &str {
        self.name
    }
    fn league_code(&self) -> LeagueCode {
        LeagueCode::Lol
    }
    fn expected_rosters_only(&self) -> bool {
        true
    }
    fn fetch_schedule(
        &self,
        _days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        self.schedule_calls.fetch_add(1, Ordering::SeqCst);
        let res = (self.schedule_fn)();
        Box::pin(async move { res })
    }
    fn fetch_active_matches<'a>(
        &'a self,
        _matches: &'a [TrackedMatchRecord],
    ) -> BoxFuture<'a, Result<Vec<CanonicalMatch>, BoxError>> {
        self.active_calls.fetch_add(1, Ordering::SeqCst);
        let res = (self.active_fn)();
        Box::pin(async move { res })
    }
    fn fetch_pre_game_roster<'a>(
        &'a self,
        _match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        self.roster_calls.fetch_add(1, Ordering::SeqCst);
        let res = (self.roster_fn)();
        Box::pin(async move { res })
    }
}

#[tokio::test]
async fn hybrid_provider_failover_cooldown_and_bidirectional_roster() {
    let riot_lck = make_match(
        "lol-riot",
        "riot-123",
        "t1",
        "geng",
        "T1",
        "Gen.G Esports",
        "2026-12-15T08:00:00.000Z",
        "LCK — Week 1 (BO3)",
    );
    let lp_dup = make_match(
        "lol-leaguepedia",
        "lp-lck-123",
        "t1",
        "geng",
        "T1",
        "Gen.G Esports",
        "2026-12-15T08:00:00.000Z",
        "LCK 2026 — Week 1 (BO3)",
    );
    let lp_ewc = make_match(
        "lol-leaguepedia",
        "lp-ewc-1",
        "t1",
        "g2",
        "T1",
        "G2 Esports",
        "2026-12-16T14:00:00.000Z",
        "Esports World Cup 2026 — Semifinals (BO3)",
    );

    let riot_fail = Arc::new(AtomicUsize::new(0));
    let lp_fail = Arc::new(AtomicUsize::new(0));
    let riot_fail_s = Arc::clone(&riot_fail);
    let riot_fail_a = Arc::clone(&riot_fail);
    let lp_fail_s = Arc::clone(&lp_fail);

    let sample_roster = |note: &str| CanonicalRoster {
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
            team_id: "g2".to_owned(),
            team_name: "G2 Esports".to_owned(),
            formation: None,
            players: vec![LineupPlayer {
                name: "Caps".to_owned(),
                position: Some("MID".to_owned()),
            }],
        },
        note: Some(note.to_owned()),
    };

    let riot_stub = Arc::new(StubProvider {
        name: "lol-riot",
        schedule_fn: {
            let m = riot_lck.clone();
            Arc::new(move || {
                if riot_fail_s.load(Ordering::SeqCst) > 0 {
                    Err("Riot 503".into())
                } else {
                    Ok(vec![m.clone()])
                }
            })
        },
        active_fn: {
            let m = riot_lck.clone();
            Arc::new(move || {
                if riot_fail_a.load(Ordering::SeqCst) > 0 {
                    Err("offline".into())
                } else {
                    Ok(vec![m.clone()])
                }
            })
        },
        roster_fn: Arc::new(|| {
            Ok(CanonicalRoster {
                quality: RosterQuality::Unavailable,
                home: TeamLineup {
                    team_id: "t1".to_owned(),
                    team_name: "T1".to_owned(),
                    formation: None,
                    players: vec![],
                },
                away: TeamLineup {
                    team_id: "g2".to_owned(),
                    team_name: "G2 Esports".to_owned(),
                    formation: None,
                    players: vec![],
                },
                note: None,
            })
        }),
        schedule_calls: AtomicUsize::new(0),
        active_calls: AtomicUsize::new(0),
        roster_calls: AtomicUsize::new(0),
    });

    let lp_stub = Arc::new(StubProvider {
        name: "lol-leaguepedia",
        schedule_fn: {
            let m1 = lp_dup.clone();
            let m2 = lp_ewc.clone();
            Arc::new(move || {
                if lp_fail_s.load(Ordering::SeqCst) > 0 {
                    Err("Leaguepedia 429".into())
                } else {
                    Ok(vec![m1.clone(), m2.clone()])
                }
            })
        },
        active_fn: Arc::new(|| Ok(vec![])),
        roster_fn: Arc::new(move || Ok(sample_roster("from-leaguepedia"))),
        schedule_calls: AtomicUsize::new(0),
        active_calls: AtomicUsize::new(0),
        roster_calls: AtomicUsize::new(0),
    });

    let clock = Arc::new(AtomicI64::new(
        parse_date_ms("2026-11-08T22:30:00Z").unwrap(),
    ));
    let clock_ref = Arc::clone(&clock);
    let hybrid = LolHybridProvider::new(LolHybridProviderOptions {
        riot_provider: riot_stub.clone(),
        leaguepedia_provider: lp_stub.clone(),
        failover_threshold: 3,
        leaguepedia_active_poll_cooldown_ms: 120_000,
        now_provider: Some(Arc::new(move || clock_ref.load(Ordering::SeqCst))),
    });

    // Riot priority on dedupKey overlap
    let merged = hybrid.fetch_schedule(7).await.expect("merged");
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0].source, "lol-riot");
    assert_eq!(merged[1].source, "lol-leaguepedia");

    // 3 consecutive Riot failures trigger degraded mode
    riot_fail.store(1, Ordering::SeqCst);
    assert_eq!(hybrid.fetch_schedule(3).await.unwrap().len(), 2);
    assert_eq!(hybrid.get_consecutive_riot_failures(), 1);
    assert!(!hybrid.is_riot_degraded());
    hybrid.fetch_schedule(3).await.unwrap();
    assert_eq!(hybrid.get_consecutive_riot_failures(), 2);
    assert!(!hybrid.is_riot_degraded());
    hybrid.fetch_schedule(3).await.unwrap();
    assert_eq!(hybrid.get_consecutive_riot_failures(), 3);
    assert!(hybrid.is_riot_degraded());

    // Recovery resets counter
    riot_fail.store(0, Ordering::SeqCst);
    let recovered = hybrid.fetch_schedule(3).await.unwrap();
    assert_eq!(recovered[0].source, "lol-riot");
    assert_eq!(hybrid.get_consecutive_riot_failures(), 0);
    assert!(!hybrid.is_riot_degraded());

    // Both failing throws aggregated error
    riot_fail.store(1, Ordering::SeqCst);
    lp_fail.store(1, Ordering::SeqCst);
    let err = hybrid.fetch_schedule(3).await.unwrap_err();
    assert!(err.to_string().contains("Both LoL sources failed"));

    // Cooldown test for fetch_active_matches
    riot_fail.store(0, Ordering::SeqCst);
    lp_fail.store(0, Ordering::SeqCst);
    let tracked = make_tracked(&riot_lck);
    hybrid
        .fetch_active_matches(std::slice::from_ref(&tracked))
        .await
        .unwrap();
    assert_eq!(riot_stub.active_calls.load(Ordering::SeqCst), 1);
    assert_eq!(lp_stub.active_calls.load(Ordering::SeqCst), 1);

    clock.fetch_add(25_000, Ordering::SeqCst);
    hybrid
        .fetch_active_matches(std::slice::from_ref(&tracked))
        .await
        .unwrap();
    clock.fetch_add(25_000, Ordering::SeqCst);
    hybrid
        .fetch_active_matches(std::slice::from_ref(&tracked))
        .await
        .unwrap();
    assert_eq!(riot_stub.active_calls.load(Ordering::SeqCst), 3);
    assert_eq!(lp_stub.active_calls.load(Ordering::SeqCst), 1);

    clock.fetch_add(75_000, Ordering::SeqCst);
    hybrid
        .fetch_active_matches(std::slice::from_ref(&tracked))
        .await
        .unwrap();
    assert_eq!(riot_stub.active_calls.load(Ordering::SeqCst), 4);
    assert_eq!(lp_stub.active_calls.load(Ordering::SeqCst), 2);

    // Riot failure inside cooldown counts only once toward failover & calls LP
    clock.fetch_add(25_000, Ordering::SeqCst);
    riot_fail.store(1, Ordering::SeqCst);
    hybrid
        .fetch_active_matches(std::slice::from_ref(&tracked))
        .await
        .unwrap();
    assert_eq!(riot_stub.active_calls.load(Ordering::SeqCst), 5);
    assert_eq!(lp_stub.active_calls.load(Ordering::SeqCst), 3);
    assert_eq!(hybrid.get_consecutive_riot_failures(), 1);

    // Bidirectional roster failover
    let lck_roster = hybrid.fetch_pre_game_roster(&tracked).await.unwrap();
    assert_eq!(riot_stub.roster_calls.load(Ordering::SeqCst), 1);
    assert_eq!(lp_stub.roster_calls.load(Ordering::SeqCst), 1);
    assert_eq!(lck_roster.note.as_deref(), Some("from-leaguepedia"));

    riot_stub.roster_calls.store(0, Ordering::SeqCst);
    lp_stub.roster_calls.store(0, Ordering::SeqCst);
    let ewc_roster = hybrid
        .fetch_pre_game_roster(&make_tracked(&lp_ewc))
        .await
        .unwrap();
    assert_eq!(lp_stub.roster_calls.load(Ordering::SeqCst), 1);
    assert_eq!(riot_stub.roster_calls.load(Ordering::SeqCst), 0);
    assert_eq!(ewc_roster.note.as_deref(), Some("from-leaguepedia"));
}

#[tokio::test]
async fn standings_parser_and_fetcher() {
    assert_eq!(format_win_pct(8, 0), "1.000");
    assert_eq!(format_win_pct(6, 2), ".750");
    assert_eq!(format_win_pct(0, 0), ".000");

    let raw = json!({
        "data": {
            "standings": [{
                "stages": [{
                    "sections": [{
                        "rankings": [
                            { "ordinal": 2, "teams": [{ "code": "T1", "name": "T1", "record": { "wins": 6, "losses": 2 } }] },
                            { "ordinal": 1, "teams": [{ "code": "GEN", "name": "Gen.G Esports", "record": { "wins": 8, "losses": 0 } }] }
                        ]
                    }]
                }]
            }]
        }
    });

    let parsed = parse_lol_standings("lck", "LCK", "lck_split_3_2026", &raw).expect("standings");
    assert_eq!(parsed.rows[0].team_code, "GEN");
    assert_eq!(parsed.rows[0].win_pct, "1.000");
    assert_eq!(parsed.rows[1].team_code, "T1");
    assert_eq!(parsed.rows[1].win_pct, ".750");

    let fetched = fetch_lol_standings(
        "lck",
        &FetchLolStandingsOptions {
            api_key: Some("k".to_owned()),
            fetcher: Some(Arc::new(move |url, _| {
                let raw = raw.clone();
                Box::pin(async move {
                    if url.contains("getLeagues") {
                        Ok(json!({ "data": { "leagues": [{ "id": "lck-1", "slug": "lck", "name": "LCK" }] } }))
                    } else if url.contains("getTournamentsForLeague") {
                        Ok(json!({ "data": { "leagues": [{ "tournaments": [{ "id": "t-1", "slug": "lck_split_3_2026" }] }] } }))
                    } else {
                        Ok(raw)
                    }
                })
            })),
        },
    )
    .await
    .expect("fetched standings");
    assert_eq!(fetched.rows.len(), 2);
}
