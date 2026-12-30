use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalRoster, LeagueCode, LeagueProvider, MatchStatus,
    RosterQuality, TeamLineup, TrackedMatchRecord, TrackedMatchState,
};
use sr_core::http::{FetchOptions, HttpClient, HttpFetchError};
use sr_db::DEFAULT_TEAM_CATALOG;
use sr_valorant::{
    build_valorant_dedup_key, canonicalize_valorant_team_id, fetch_valorant_standings,
    map_valorant_riot_event_to_match, parse_vlr_match_list_html, parse_vlr_team_roster_html,
    resolve_valorant_team, FetchValorantStandingsOptions, ValorantHybridProvider,
    ValorantHybridProviderOptions, ValorantRegion, ValorantRiotProvider,
    ValorantRiotProviderOptions, ValorantRiotScheduleEvent, ValorantStandingsLeagueSlug,
    KNOWN_VALORANT_TEAMS, OFFICIAL_VALORANT_LEAGUE_SLUGS,
};

struct MockJsonClient {
    responses: HashMap<String, Value>,
}

impl HttpClient for MockJsonClient {
    fn fetch_json<'a>(
        &'a self,
        url: &'a str,
        _options: FetchOptions,
    ) -> BoxFuture<'a, Result<Value, HttpFetchError>> {
        let res =
            self.responses.get(url).cloned().ok_or_else(|| {
                HttpFetchError::new(format!("HTTP 404 for {url}"), 404, url, "missing")
            });
        Box::pin(async move { res })
    }

    fn fetch_text<'a>(
        &'a self,
        url: &'a str,
        _options: FetchOptions,
    ) -> BoxFuture<'a, Result<String, HttpFetchError>> {
        let url = url.to_owned();
        Box::pin(async move { Err(HttpFetchError::new("unexpected text fetch", 500, url, "")) })
    }
}

fn make_match(
    source: &str,
    external_match_id: &str,
    dedup_key: &str,
    home_team_id: &str,
    away_team_id: &str,
    home_name: &str,
    away_name: &str,
) -> CanonicalMatch {
    CanonicalMatch {
        league_code: LeagueCode::Valorant,
        source: source.to_owned(),
        competition_slug: None,
        external_match_id: external_match_id.to_owned(),
        dedup_key: dedup_key.to_owned(),
        tournament_name: "Masters London — Playoffs (BO5)".to_owned(),
        home_team_id: home_team_id.to_owned(),
        away_team_id: away_team_id.to_owned(),
        home_name: home_name.to_owned(),
        away_name: away_name.to_owned(),
        scheduled_start_utc: "2026-06-20T13:00:00Z".to_owned(),
        status: MatchStatus::Scheduled,
        period: None,
        display_clock: None,
        status_detail_name: None,
        result: None,
    }
}

fn tracked_from_match(m: &CanonicalMatch, status: TrackedMatchState) -> TrackedMatchRecord {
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
        status,
        final_confirm_count: 0,
        last_payload_json: "{}".to_owned(),
        updated_at: "2026-06-20T13:00:00Z".to_owned(),
    }
}

struct StubProvider {
    name: &'static str,
    schedule_matches: Vec<CanonicalMatch>,
    active_matches: Vec<CanonicalMatch>,
    fail_flag: Arc<AtomicBool>,
    schedule_calls: Arc<AtomicUsize>,
    active_calls: Arc<AtomicUsize>,
    roster_home_player: Option<&'static str>,
    roster_away_player: Option<&'static str>,
}

impl LeagueProvider for StubProvider {
    fn name(&self) -> &str {
        self.name
    }

    fn league_code(&self) -> LeagueCode {
        LeagueCode::Valorant
    }

    fn expected_rosters_only(&self) -> bool {
        true
    }

    fn fetch_schedule(
        &self,
        _days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        self.schedule_calls.fetch_add(1, Ordering::SeqCst);
        let should_fail = self.fail_flag.load(Ordering::SeqCst);
        let out = self.schedule_matches.clone();
        Box::pin(async move {
            if should_fail {
                Err("Riot 503".into())
            } else {
                Ok(out)
            }
        })
    }

    fn fetch_active_matches<'a>(
        &'a self,
        _matches: &'a [TrackedMatchRecord],
    ) -> BoxFuture<'a, Result<Vec<CanonicalMatch>, BoxError>> {
        self.active_calls.fetch_add(1, Ordering::SeqCst);
        let should_fail = self.fail_flag.load(Ordering::SeqCst);
        let out = self.active_matches.clone();
        Box::pin(async move {
            if should_fail {
                Err("Riot 503".into())
            } else {
                Ok(out)
            }
        })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        let home_players = self
            .roster_home_player
            .map(|n| {
                vec![sr_core::domain::LineupPlayer {
                    name: n.to_owned(),
                    position: None,
                }]
            })
            .unwrap_or_default();
        let away_players = self
            .roster_away_player
            .map(|n| {
                vec![sr_core::domain::LineupPlayer {
                    name: n.to_owned(),
                    position: None,
                }]
            })
            .unwrap_or_default();
        let quality = if !home_players.is_empty() || !away_players.is_empty() {
            RosterQuality::Expected
        } else {
            RosterQuality::Unavailable
        };
        let home = TeamLineup {
            team_id: match_record.home_team_id.clone(),
            team_name: match_record.home_name.clone(),
            formation: None,
            players: home_players,
        };
        let away = TeamLineup {
            team_id: match_record.away_team_id.clone(),
            team_name: match_record.away_name.clone(),
            formation: None,
            players: away_players,
        };
        Box::pin(async move {
            Ok(CanonicalRoster {
                quality,
                home,
                away,
                note: None,
            })
        })
    }
}

#[test]
fn maps_riot_schedule_events_and_filters_tbd() {
    let tbd: ValorantRiotScheduleEvent = serde_json::from_value(json!({
        "startTime": "2027-01-15T10:00:00Z",
        "state": "unstarted",
        "type": "match",
        "match": {
            "id": "tbd-1",
            "teams": [
                { "name": "TBD", "code": "TBD" },
                { "name": "Paper Rex", "code": "PRX" }
            ]
        }
    }))
    .expect("valid event json");
    assert!(map_valorant_riot_event_to_match(&tbd).is_none());

    let completed: ValorantRiotScheduleEvent = serde_json::from_value(json!({
        "startTime": "2026-06-20T13:00:00Z",
        "state": "completed",
        "type": "match",
        "blockName": "Playoffs",
        "league": { "name": "Masters", "slug": "vct_masters" },
        "tournament": { "split": { "name": "Masters London" } },
        "match": {
            "id": "115576357311356593",
            "strategy": { "count": 5 },
            "teams": [
                { "name": "Paper Rex", "code": "PRX", "result": { "outcome": "loss", "gameWins": 2 } },
                { "name": "Leviatán Esports", "code": "LEV", "result": { "outcome": "win", "gameWins": 3 } }
            ]
        }
    }))
    .expect("valid event json");

    let mapped = map_valorant_riot_event_to_match(&completed).expect("should map");
    assert_eq!(mapped.status, MatchStatus::Final);
    assert_eq!(mapped.tournament_name, "Masters London — Playoffs (BO5)");
    let result = mapped.result.expect("final result");
    assert_eq!(result.winner_team_id.as_deref(), Some("lev"));
    assert_eq!(result.home_score, 2);
    assert_eq!(result.away_score, 3);
}

#[test]
fn parses_vlr_match_list_and_roster_html() {
    let list_html = r#"
      <a href="/803557/100-thieves-vs-fnatic-sen-city-classic-2026-gf" class="wf-module-item match-item mod-color">
        <div class="match-item-vs">
          <div class="match-item-vs-team-name">100 Thieves</div>
          <div class="match-item-vs-team-score">2</div>
          <div class="match-item-vs-team-name">FNATIC</div>
          <div class="match-item-vs-team-score">0</div>
        </div>
        <div class="ml-status">Completed</div>
        <div class="ml-eta"></div>
        <div class="match-item-event-series">SEN City Classic 2026</div>
      </a>
    "#;
    let now_ms = sr_core::xml::parse_date_ms("2026-12-21T00:00:00Z").expect("valid date");
    let list = parse_vlr_match_list_html(list_html, true, now_ms);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].external_match_id, "vlr:803557");
    assert_eq!(list[0].status, MatchStatus::Final);
    assert_eq!(
        list[0]
            .result
            .as_ref()
            .and_then(|r| r.winner_team_id.as_deref()),
        Some("100t")
    );

    let roster_html = r#"
      <div class="team-roster-item"><div class="team-roster-item-name-alias">vora</div></div>
      <div class="team-roster-item"><div class="team-roster-item-name-alias">Cryocells</div></div>
      <div class="team-roster-item"><div class="team-roster-item-name-alias">Asuna</div></div>
      <div class="team-roster-item"><div class="team-roster-item-name-alias">bang</div></div>
      <div class="team-roster-item"><div class="team-roster-item-name-alias">Timotino</div></div>
      <div class="team-roster-item mod-coach"><div class="team-roster-item-name-alias">Zikz</div></div>
    "#;
    let players = parse_vlr_team_roster_html(roster_html);
    let names: Vec<&str> = players.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["vora", "Cryocells", "Asuna", "bang", "Timotino"]
    );
}

#[tokio::test]
async fn hybrid_merges_with_riot_priority_fails_over_and_pulls_vlr_rosters() {
    let riot_match = make_match(
        "valorant-riot",
        "riot-1",
        "valorant:lev_vs_prx:83000",
        "prx",
        "lev",
        "Paper Rex",
        "Leviatán Esports",
    );
    let vlr_overlap = make_match(
        "valorant-vlr",
        "vlr:999",
        "valorant:lev_vs_prx:83000",
        "prx",
        "lev",
        "Paper Rex",
        "Leviatán Esports",
    );
    let vlr_only = make_match(
        "valorant-vlr",
        "vlr:803557",
        "valorant:100t_vs_fnc:83001",
        "100t",
        "fnc",
        "100 Thieves",
        "FNATIC",
    );

    let fail_riot = Arc::new(AtomicBool::new(false));
    let riot_provider = Arc::new(StubProvider {
        name: "valorant-riot",
        schedule_matches: vec![riot_match.clone()],
        active_matches: vec![riot_match.clone()],
        fail_flag: Arc::clone(&fail_riot),
        schedule_calls: Arc::new(AtomicUsize::new(0)),
        active_calls: Arc::new(AtomicUsize::new(0)),
        roster_home_player: None,
        roster_away_player: None,
    });
    let vlr_provider = Arc::new(StubProvider {
        name: "valorant-vlr",
        schedule_matches: vec![vlr_overlap.clone(), vlr_only.clone()],
        active_matches: vec![vlr_overlap],
        fail_flag: Arc::new(AtomicBool::new(false)),
        schedule_calls: Arc::new(AtomicUsize::new(0)),
        active_calls: Arc::new(AtomicUsize::new(0)),
        roster_home_player: Some("vora"),
        roster_away_player: Some("kaajak"),
    });

    let mut opts = ValorantHybridProviderOptions::new(riot_provider, vlr_provider);
    opts.failover_threshold = 3;
    opts.vlr_active_poll_cooldown_ms = 0;
    let hybrid = ValorantHybridProvider::new(opts);

    let merged = hybrid.fetch_schedule(7).await.expect("merged schedule");
    assert_eq!(merged.len(), 2);
    assert_eq!(
        merged
            .iter()
            .find(|m| m.dedup_key == riot_match.dedup_key)
            .map(|m| m.source.as_str()),
        Some("valorant-riot")
    );
    assert_eq!(
        merged
            .iter()
            .find(|m| m.dedup_key == vlr_only.dedup_key)
            .map(|m| m.source.as_str()),
        Some("valorant-vlr")
    );

    let tracked = tracked_from_match(&vlr_only, TrackedMatchState::Scheduled);
    let roster = hybrid
        .fetch_pre_game_roster(&tracked)
        .await
        .expect("roster");
    assert_eq!(roster.quality, RosterQuality::Expected);
    assert_eq!(roster.home.players[0].name, "vora");

    fail_riot.store(true, Ordering::SeqCst);
    hybrid.fetch_schedule(7).await.expect("fallback 1");
    hybrid.fetch_schedule(7).await.expect("fallback 2");
    assert!(!hybrid.is_riot_degraded());
    hybrid.fetch_schedule(7).await.expect("fallback 3");
    assert!(hybrid.is_riot_degraded());
    assert_eq!(hybrid.get_consecutive_riot_failures(), 3);

    // Riot provider smoke check with empty leagues
    let mut responses = HashMap::new();
    responses.insert(
        "https://esports-api.service.valorantesports.com/persisted/val/getLeagues?hl=en-US&sport=val"
            .to_owned(),
        json!({ "data": { "leagues": [] } }),
    );
    let mut riot_opts = ValorantRiotProviderOptions::new("test");
    riot_opts.client = Some(Arc::new(MockJsonClient { responses }));
    let empty_riot = ValorantRiotProvider::new(riot_opts);
    assert!(empty_riot
        .fetch_schedule(7)
        .await
        .expect("empty riot")
        .is_empty());
}

#[tokio::test]
async fn throttles_vlr_active_poll_to_120s_cooldown_and_bypasses_on_riot_failure() {
    let now_ms = Arc::new(AtomicI64::new(
        sr_core::xml::parse_date_ms("2026-06-20T13:00:00Z").expect("valid date"),
    ));
    let fail_riot = Arc::new(AtomicBool::new(false));
    let riot_calls = Arc::new(AtomicUsize::new(0));
    let vlr_calls = Arc::new(AtomicUsize::new(0));

    let sample = make_match(
        "valorant-riot",
        "val-1",
        "valorant:lev_vs_prx:83000",
        "prx",
        "lev",
        "Paper Rex",
        "Leviatán Esports",
    );
    let tracked = tracked_from_match(&sample, TrackedMatchState::InProgress);

    let riot_provider = Arc::new(StubProvider {
        name: "valorant-riot",
        schedule_matches: vec![],
        active_matches: vec![sample.clone()],
        fail_flag: Arc::clone(&fail_riot),
        schedule_calls: Arc::new(AtomicUsize::new(0)),
        active_calls: Arc::clone(&riot_calls),
        roster_home_player: None,
        roster_away_player: None,
    });
    let vlr_provider = Arc::new(StubProvider {
        name: "valorant-vlr",
        schedule_matches: vec![],
        active_matches: vec![{
            let mut m = sample;
            m.source = "valorant-vlr".to_owned();
            m
        }],
        fail_flag: Arc::new(AtomicBool::new(false)),
        schedule_calls: Arc::new(AtomicUsize::new(0)),
        active_calls: Arc::clone(&vlr_calls),
        roster_home_player: None,
        roster_away_player: None,
    });

    let now_cb = Arc::clone(&now_ms);
    let mut opts = ValorantHybridProviderOptions::new(riot_provider, vlr_provider);
    opts.failover_threshold = 3;
    opts.vlr_active_poll_cooldown_ms = 120_000;
    opts.now_ms = Arc::new(move || now_cb.load(Ordering::SeqCst));
    let hybrid = ValorantHybridProvider::new(opts);

    // t=0s: both Riot and VLR called
    hybrid
        .fetch_active_matches(std::slice::from_ref(&tracked))
        .await
        .expect("t=0");
    assert_eq!(riot_calls.load(Ordering::SeqCst), 1);
    assert_eq!(vlr_calls.load(Ordering::SeqCst), 1);

    // t=25s: Riot called, VLR skipped
    now_ms.fetch_add(25_000, Ordering::SeqCst);
    hybrid
        .fetch_active_matches(std::slice::from_ref(&tracked))
        .await
        .expect("t=25");
    assert_eq!(riot_calls.load(Ordering::SeqCst), 2);
    assert_eq!(vlr_calls.load(Ordering::SeqCst), 1);

    // t=125s: cooldown expired -> VLR called
    now_ms.fetch_add(100_000, Ordering::SeqCst);
    hybrid
        .fetch_active_matches(std::slice::from_ref(&tracked))
        .await
        .expect("t=125");
    assert_eq!(riot_calls.load(Ordering::SeqCst), 3);
    assert_eq!(vlr_calls.load(Ordering::SeqCst), 2);

    // t=135s: Riot fails inside cooldown -> VLR bypassed immediately and counted once
    now_ms.fetch_add(10_000, Ordering::SeqCst);
    fail_riot.store(true, Ordering::SeqCst);
    hybrid
        .fetch_active_matches(&[tracked])
        .await
        .expect("t=135");
    assert_eq!(vlr_calls.load(Ordering::SeqCst), 3);
    assert_eq!(hybrid.get_consecutive_riot_failures(), 1);
}

#[test]
fn multi_region_vct_team_mapper_and_catalog_parity() {
    assert!(DEFAULT_TEAM_CATALOG.len() >= 136);
    let val_catalog: Vec<_> = DEFAULT_TEAM_CATALOG
        .iter()
        .filter(|t| t.league_code == LeagueCode::Valorant)
        .collect();
    assert_eq!(val_catalog.len(), 48);

    assert_eq!(
        KNOWN_VALORANT_TEAMS
            .iter()
            .filter(|t| t.region == ValorantRegion::Americas)
            .count(),
        12
    );
    assert_eq!(
        KNOWN_VALORANT_TEAMS
            .iter()
            .filter(|t| t.region == ValorantRegion::Emea)
            .count(),
        12
    );
    assert_eq!(
        KNOWN_VALORANT_TEAMS
            .iter()
            .filter(|t| t.region == ValorantRegion::Pacific)
            .count(),
        12
    );
    assert_eq!(
        KNOWN_VALORANT_TEAMS
            .iter()
            .filter(|t| t.region == ValorantRegion::Cn)
            .count(),
        12
    );

    let unique_ids: HashSet<&str> = val_catalog.iter().map(|t| t.external_team_id).collect();
    assert_eq!(unique_ids.len(), 48);

    assert_eq!(canonicalize_valorant_team_id("100T"), "100t");
    assert_eq!(canonicalize_valorant_team_id("KRX"), "drx");
    assert_eq!(canonicalize_valorant_team_id("KIWOOM DRX"), "drx");
    assert_eq!(canonicalize_valorant_team_id("KRÜ Visa"), "kru");
    assert_eq!(canonicalize_valorant_team_id("FNC"), "fnc");
    assert_eq!(canonicalize_valorant_team_id("EDG"), "edg");
    assert_eq!(canonicalize_valorant_team_id("PRX"), "prx");
    assert_eq!(canonicalize_valorant_team_id("2G"), "2g");
    assert_eq!(canonicalize_valorant_team_id("XLG"), "xlg");
    assert_eq!(
        resolve_valorant_team("105795137629057449").map(|t| t.canonical_id),
        Some("prx")
    );

    let k1 = build_valorant_dedup_key("PRX", "Leviatán Esports", "2026-06-20T13:00:00Z");
    let k2 = build_valorant_dedup_key("105788004225594471", "Paper Rex", "2026-06-20T14:30:00Z");
    assert_eq!(k1, k2);

    assert_eq!(
        OFFICIAL_VALORANT_LEAGUE_SLUGS,
        &[
            "vct_americas",
            "vct_emea",
            "vct_pacific",
            "vct_china",
            "vct_masters",
            "champions",
        ]
    );
}

#[tokio::test]
async fn standings_skips_tbd_tournaments_and_sorts_rows() {
    let mut responses = HashMap::new();
    responses.insert(
        "https://esports-api.service.valorantesports.com/persisted/val/getLeaguesForStandings?hl=en-US&sport=val".to_owned(),
        json!({
            "data": {
                "leagues": [{
                    "id": "l-pac",
                    "slug": "vct_pacific",
                    "name": "VCT Pacific",
                    "tournaments": [{ "id": "t-upcoming" }, { "id": "t-real" }]
                }]
            }
        }),
    );
    responses.insert(
        "https://esports-api.service.valorantesports.com/persisted/val/getStandings?hl=en-US&sport=val&tournamentId=t%2Dupcoming".to_owned(),
        json!({
            "data": {
                "standings": [{
                    "name": "2027 Kickoff",
                    "scores": [
                        { "position": 1, "team": { "id": "0", "code": "TBD", "name": "TBD" } }
                    ]
                }]
            }
        }),
    );
    responses.insert(
        "https://esports-api.service.valorantesports.com/persisted/val/getStandings?hl=en-US&sport=val&tournamentId=t%2Dreal".to_owned(),
        json!({
            "data": {
                "standings": [{
                    "name": "Stage 2 2026",
                    "scores": [
                        { "position": 2, "points": 8, "team": { "id": "t2", "code": "gen", "name": "Gen.G" } },
                        { "position": 1, "points": 12, "team": { "id": "t1", "code": "prx", "name": "Paper Rex" } },
                        { "position": 3, "points": 6, "team": { "id": "t3", "code": "drx", "name": "DRX" } },
                        { "position": 4, "points": 5, "team": { "id": "t4", "name": "T1 Esports" } }
                    ]
                }]
            }
        }),
    );

    let opts = FetchValorantStandingsOptions {
        api_key: Some("test-key".to_owned()),
        client: Some(Arc::new(MockJsonClient { responses })),
    };
    let result = fetch_valorant_standings(ValorantStandingsLeagueSlug::VctPacific, &opts)
        .await
        .expect("standings");
    assert_eq!(result.tournament_name, "Stage 2 2026");
    assert_eq!(result.rows.len(), 4);
    assert_eq!(result.rows[0].team_code, "PRX");
    assert_eq!(result.rows[1].team_code, "GEN");
    assert_eq!(result.rows[3].team_code, "T1 E");
}
