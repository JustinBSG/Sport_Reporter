use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sr_core::domain::{
    LeagueCode, LeagueProvider, MatchStatus, RosterQuality, TrackedMatchRecord, TrackedMatchState,
};
use sr_core::league_branding::get_league_branding;
use sr_epl::provider::{infer_epl_competition_slug, EspnEplProvider, JsonFetcher};
use sr_epl::standings::parse_epl_standings;

fn fixture_json(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed reading {}: {e}", path.display()));
    serde_json::from_str(&raw).expect("valid JSON fixture")
}

fn fixed_now(iso: &str) -> sr_epl::provider::NowProvider {
    let dt: DateTime<Utc> = iso.parse().expect("valid ISO timestamp");
    Arc::new(move || dt)
}

fn make_scoreboard_event(
    id: &str,
    home_id: &str,
    home_name: &str,
    away_id: &str,
    away_name: &str,
) -> Value {
    json!({
        "id": id,
        "date": "2026-12-16T20:00Z",
        "status": {
            "period": 0,
            "displayClock": "0'",
            "type": { "name": "STATUS_SCHEDULED", "state": "pre", "completed": false }
        },
        "competitions": [{
            "competitors": [
                {
                    "homeAway": "home",
                    "team": { "id": home_id, "displayName": home_name }
                },
                {
                    "homeAway": "away",
                    "team": { "id": away_id, "displayName": away_name }
                }
            ]
        }]
    })
}

#[tokio::test]
async fn parses_scheduled_in_progress_postponed_and_draw_matches() {
    let scoreboard = fixture_json("espn-epl-scoreboard.json");
    let fetcher: JsonFetcher = Arc::new(move |_| {
        let data = scoreboard.clone();
        Box::pin(async move { Ok(data) })
    });
    let provider = EspnEplProvider::new(fetcher, fixed_now("2026-12-15T00:00:00Z"));
    let matches = provider.fetch_schedule(1).await.expect("schedule succeeds");

    // Primary eng.1 plus cup endpoints all return the same 4 fixture events, deduped by key.
    assert_eq!(matches.len(), 4);
    assert_eq!(
        matches
            .iter()
            .find(|m| m.external_match_id == "401879205")
            .unwrap()
            .status,
        MatchStatus::Scheduled
    );
    assert_eq!(
        matches
            .iter()
            .find(|m| m.external_match_id == "401879207")
            .unwrap()
            .status,
        MatchStatus::InProgress
    );
    assert_eq!(
        matches
            .iter()
            .find(|m| m.external_match_id == "401879208")
            .unwrap()
            .status,
        MatchStatus::Postponed
    );

    let draw = matches
        .iter()
        .find(|m| m.external_match_id == "401879206")
        .unwrap();
    assert_eq!(draw.status, MatchStatus::Final);
    let result = draw.result.as_ref().expect("final result present");
    assert_eq!(result.home_score, 2);
    assert_eq!(result.away_score, 2);
    assert!(result.winner_team_id.is_none());
    assert!(result.winner_name.is_none());
    assert!(result.is_draw);
}

#[tokio::test]
async fn extracts_confirmed_starting_xi_and_handles_unavailable_rosters() {
    let summary = fixture_json("espn-epl-summary.json");
    let tracked = TrackedMatchRecord {
        id: 1,
        league_code: LeagueCode::Epl,
        source: "espn-epl".to_owned(),
        external_match_id: "401879205".to_owned(),
        dedup_key: "epl:401879205".to_owned(),
        tournament_name: "English Premier League".to_owned(),
        home_team_id: "359".to_owned(),
        away_team_id: "364".to_owned(),
        home_name: "Arsenal".to_owned(),
        away_name: "Liverpool".to_owned(),
        scheduled_start_utc: "2026-12-15T19:30:00Z".to_owned(),
        status: TrackedMatchState::Scheduled,
        final_confirm_count: 0,
        last_payload_json: "{}".to_owned(),
        updated_at: "2026-12-15T00:00:00Z".to_owned(),
    };

    let confirmed_fetcher: JsonFetcher = Arc::new(move |_| {
        let data = summary.clone();
        Box::pin(async move { Ok(data) })
    });
    let confirmed_provider =
        EspnEplProvider::new(confirmed_fetcher, fixed_now("2026-12-15T00:00:00Z"));
    let confirmed = confirmed_provider
        .fetch_pre_game_roster(&tracked)
        .await
        .expect("roster succeeds");
    assert_eq!(confirmed.quality, RosterQuality::Confirmed);
    assert_eq!(confirmed.home.formation.as_deref(), Some("4-3-3"));
    assert_eq!(confirmed.home.players.len(), 11);
    assert_eq!(confirmed.away.formation.as_deref(), Some("4-2-3-1"));
    assert_eq!(confirmed.away.players.len(), 11);

    let unreleased_fetcher: JsonFetcher = Arc::new(|_| {
        Box::pin(async {
            Ok(json!({
                "rosters": [
                    { "homeAway": "home", "team": { "id": "359", "displayName": "Arsenal" } },
                    { "homeAway": "away", "team": { "id": "364", "displayName": "Liverpool" } }
                ]
            }))
        })
    });
    let unreleased_provider =
        EspnEplProvider::new(unreleased_fetcher, fixed_now("2026-12-15T00:00:00Z"));
    let unavailable = unreleased_provider
        .fetch_pre_game_roster(&tracked)
        .await
        .expect("unreleased roster succeeds");
    assert_eq!(unavailable.quality, RosterQuality::Unavailable);
    assert_eq!(
        unavailable.note.as_deref(),
        Some("Starting XI not published on ESPN yet.")
    );
}

#[tokio::test]
async fn tracks_cup_competitions_filters_nonepl_and_isolates_cup_errors() {
    let requested_urls: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let urls_clone = Arc::clone(&requested_urls);
    let fetcher: JsonFetcher = Arc::new(move |url: String| {
        urls_clone.lock().unwrap().push(url.clone());
        Box::pin(async move {
            if url.contains("/soccer/uefa.champions/scoreboard") {
                Ok(json!({
                    "events": [
                        make_scoreboard_event("ucl-ars", "359", "Arsenal", "86", "Real Madrid"),
                        make_scoreboard_event("ucl-nonepl", "83", "Barcelona", "132", "Bayern Munich")
                    ]
                }))
            } else if url.contains("/soccer/eng.fa/scoreboard") {
                Ok(json!({
                    "events": [
                        make_scoreboard_event("fa-liv", "364", "Liverpool", "9999", "Plymouth Argyle")
                    ]
                }))
            } else if url.contains("/soccer/eng.league_cup/scoreboard") {
                Err("Temporary 503 on Carabao Cup endpoint".to_owned().into())
            } else {
                Ok(json!({
                    "events": [
                        make_scoreboard_event("epl-1", "359", "Arsenal", "349", "AFC Bournemouth")
                    ]
                }))
            }
        })
    });

    let provider = EspnEplProvider::new(fetcher, fixed_now("2026-12-16T12:00:00Z"));
    let matches = provider.fetch_schedule(1).await.expect("schedule succeeds");
    let ids: Vec<&str> = matches
        .iter()
        .map(|m| m.external_match_id.as_str())
        .collect();
    assert_eq!(ids, vec!["epl-1", "ucl-ars", "fa-liv"]);

    let ucl = matches
        .iter()
        .find(|m| m.external_match_id == "ucl-ars")
        .unwrap();
    let fa = matches
        .iter()
        .find(|m| m.external_match_id == "fa-liv")
        .unwrap();
    assert_eq!(ucl.tournament_name, "UEFA Champions League");
    assert_eq!(ucl.competition_slug.as_deref(), Some("uefa.champions"));
    assert_eq!(fa.tournament_name, "FA Cup");
    assert_eq!(fa.competition_slug.as_deref(), Some("eng.fa"));
    assert_eq!(
        get_league_branding(None, "UEFA Champions League").league_code,
        Some(LeagueCode::Epl)
    );
    assert_eq!(
        get_league_branding(None, "Carabao Cup").league_code,
        Some(LeagueCode::Epl)
    );
    assert_eq!(
        infer_epl_competition_slug("Carabao Cup", None),
        "eng.league_cup"
    );

    let tracked_cup = TrackedMatchRecord {
        id: 10,
        league_code: LeagueCode::Epl,
        source: "espn-epl".to_owned(),
        external_match_id: "ucl-ars".to_owned(),
        dedup_key: "epl:ucl-ars".to_owned(),
        tournament_name: "UEFA Champions League".to_owned(),
        home_team_id: "359".to_owned(),
        away_team_id: "86".to_owned(),
        home_name: "Arsenal".to_owned(),
        away_name: "Real Madrid".to_owned(),
        scheduled_start_utc: "2026-12-16T20:00:00Z".to_owned(),
        status: TrackedMatchState::Scheduled,
        final_confirm_count: 0,
        last_payload_json: "{}".to_owned(),
        updated_at: "2026-12-16T12:00:00Z".to_owned(),
    };

    requested_urls.lock().unwrap().clear();
    let active = provider
        .fetch_active_matches(std::slice::from_ref(&tracked_cup))
        .await
        .expect("active succeeds");
    assert_eq!(
        active
            .iter()
            .map(|m| m.external_match_id.as_str())
            .collect::<Vec<_>>(),
        vec!["ucl-ars"]
    );
    {
        let urls = requested_urls.lock().unwrap();
        assert_eq!(urls.len(), 2);
        assert!(urls
            .iter()
            .all(|u| u.contains("/uefa.champions/scoreboard")));
    }

    requested_urls.lock().unwrap().clear();
    let mut epl_tracked = tracked_cup.clone();
    epl_tracked.tournament_name = "English Premier League".to_owned();
    let _ = provider
        .fetch_active_matches(&[epl_tracked])
        .await
        .expect("epl active succeeds");
    {
        let urls = requested_urls.lock().unwrap();
        assert_eq!(urls.len(), 2);
        assert!(urls.iter().all(|u| u.contains("/eng.1/scoreboard")));
    }

    let roster_url = Arc::new(Mutex::new(String::new()));
    let roster_url_clone = Arc::clone(&roster_url);
    let roster_fetcher: JsonFetcher = Arc::new(move |url: String| {
        *roster_url_clone.lock().unwrap() = url;
        Box::pin(async { Ok(json!({ "rosters": [] })) })
    });
    let roster_provider = EspnEplProvider::new(roster_fetcher, fixed_now("2026-12-16T12:00:00Z"));
    let _ = roster_provider.fetch_pre_game_roster(&tracked_cup).await;
    assert!(roster_url
        .lock()
        .unwrap()
        .contains("/soccer/uefa.champions/summary?event=ucl-ars"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bounds_parallel_requests_to_eight_across_fourteen_days() {
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let calls = Arc::new(AtomicUsize::new(0));

    let active_c = Arc::clone(&active);
    let peak_c = Arc::clone(&peak);
    let calls_c = Arc::clone(&calls);

    let fetcher: JsonFetcher = Arc::new(move |_| {
        let active = Arc::clone(&active_c);
        let peak = Arc::clone(&peak_c);
        let calls = Arc::clone(&calls_c);
        Box::pin(async move {
            calls.fetch_add(1, Ordering::Relaxed);
            let now_active = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now_active, Ordering::SeqCst);
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            active.fetch_sub(1, Ordering::SeqCst);
            Ok(json!({ "events": [] }))
        })
    });

    let provider = EspnEplProvider::new(fetcher, fixed_now("2026-12-16T12:00:00Z"));
    let res = provider
        .fetch_schedule(14)
        .await
        .expect("schedule succeeds");
    assert!(res.is_empty());
    assert_eq!(calls.load(Ordering::Relaxed), 56);
    assert_eq!(peak.load(Ordering::SeqCst), 8);
}

#[test]
fn parses_and_sorts_epl_standings() {
    let raw = json!({
        "name": "English Premier League",
        "children": [{
            "name": "Premier League",
            "standings": {
                "seasonDisplayName": "2026-27",
                "entries": [
                    {
                        "team": { "id": "364", "displayName": "Liverpool", "abbreviation": "LIV" },
                        "stats": [
                            { "name": "rank", "value": 2 },
                            { "name": "gamesPlayed", "value": 16 },
                            { "name": "wins", "value": 11 },
                            { "name": "ties", "value": 3 },
                            { "name": "losses", "value": 2 },
                            { "name": "pointDifferential", "value": 18 },
                            { "name": "points", "value": 36 }
                        ]
                    },
                    {
                        "team": { "id": "359", "displayName": "Arsenal", "abbreviation": "ARS" },
                        "stats": [
                            { "name": "rank", "value": 1 },
                            { "name": "gamesPlayed", "value": 16 },
                            { "name": "wins", "value": 12 },
                            { "name": "ties", "value": 2 },
                            { "name": "losses", "value": 2 },
                            { "name": "pointDifferential", "displayValue": "+24" },
                            { "name": "points", "value": 38 }
                        ]
                    }
                ]
            }
        }]
    });

    let result = parse_epl_standings(raw).expect("standings parse");
    assert_eq!(result.league_name, "Premier League");
    assert_eq!(result.season_label, "2026-27");
    assert_eq!(result.rows.len(), 2);
    assert_eq!(result.rows[0].team_abbrev, "ARS");
    assert_eq!(result.rows[0].goal_diff, "+24");
    assert_eq!(result.rows[1].team_abbrev, "LIV");
    assert_eq!(result.rows[1].goal_diff, "+18");
}
