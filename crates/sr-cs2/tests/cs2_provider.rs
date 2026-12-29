use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalRoster, LeagueCode, LeagueProvider, MatchStatus,
    RosterQuality, TeamLineup, TrackedMatchRecord,
};
use sr_core::http::{FetchOptions, HttpClient, HttpFetchError};
use sr_cs2::{
    build_cs2_dedup_key, canonicalize_cs2_team_id, classify_cs2_circuit,
    fetch_valve_vrs_roster_for_team, parse_dust2_lineup_html, parse_dust2_match_list_html,
    parse_liquipedia_matches_html, parse_valve_vrs_markdown, Cs2Circuit, Cs2HybridProvider,
    Cs2HybridProviderOptions, Cs2Region, Dust2ListMode, Dust2Provider, Dust2ProviderOptions,
    FetchCs2StandingsOptions, CS2_MAJOR_CIRCUITS, KNOWN_CS2_TEAMS,
};
use sr_db::DEFAULT_TEAM_CATALOG;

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
        league_code: LeagueCode::Cs2,
        source: source.to_owned(),
        competition_slug: None,
        external_match_id: external_match_id.to_owned(),
        dedup_key: dedup_key.to_owned(),
        tournament_name: "PGL Major Singapore 2026".to_owned(),
        home_team_id: home_team_id.to_owned(),
        away_team_id: away_team_id.to_owned(),
        home_name: home_name.to_owned(),
        away_name: away_name.to_owned(),
        scheduled_start_utc: "2026-12-13T10:45:00.000Z".to_owned(),
        status: MatchStatus::Scheduled,
        period: None,
        display_clock: None,
        status_detail_name: None,
        result: None,
    }
}

struct MockProvider {
    name: &'static str,
    fail: Arc<Mutex<bool>>,
    matches: Vec<CanonicalMatch>,
    roster_quality: RosterQuality,
    roster_home_player: Option<&'static str>,
}

impl LeagueProvider for MockProvider {
    fn name(&self) -> &str {
        self.name
    }

    fn league_code(&self) -> LeagueCode {
        LeagueCode::Cs2
    }

    fn fetch_schedule(
        &self,
        _days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        let should_fail = *self.fail.lock().expect("lock");
        let matches = self.matches.clone();
        Box::pin(async move {
            if should_fail {
                return Err("Dust2 503".into());
            }
            Ok(matches)
        })
    }

    fn fetch_active_matches<'a>(
        &'a self,
        _matches: &'a [TrackedMatchRecord],
    ) -> BoxFuture<'a, Result<Vec<CanonicalMatch>, BoxError>> {
        let should_fail = *self.fail.lock().expect("lock");
        let matches = self.matches.clone();
        Box::pin(async move {
            if should_fail {
                return Err("Dust2 503".into());
            }
            Ok(matches)
        })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        let quality = self.roster_quality;
        let home_players = self
            .roster_home_player
            .map(|n| {
                vec![sr_core::domain::LineupPlayer {
                    name: n.to_owned(),
                    position: None,
                }]
            })
            .unwrap_or_default();
        let away_players = if quality == RosterQuality::Unavailable {
            Vec::new()
        } else {
            vec![sr_core::domain::LineupPlayer {
                name: "FalleN".to_owned(),
                position: None,
            }]
        };
        Box::pin(async move {
            Ok(CanonicalRoster {
                quality,
                home: TeamLineup {
                    team_id: match_record.home_team_id.clone(),
                    team_name: match_record.home_name.clone(),
                    formation: None,
                    players: home_players,
                },
                away: TeamLineup {
                    team_id: match_record.away_team_id.clone(),
                    team_name: match_record.away_name.clone(),
                    formation: None,
                    players: away_players,
                },
                note: None,
            })
        })
    }
}

struct MockVrsHttpClient {
    dir_json: serde_json::Value,
    markdown: String,
}

impl HttpClient for MockVrsHttpClient {
    fn fetch_json<'a>(
        &'a self,
        _url: &'a str,
        _options: FetchOptions,
    ) -> BoxFuture<'a, Result<serde_json::Value, HttpFetchError>> {
        let val = self.dir_json.clone();
        Box::pin(async move { Ok(val) })
    }

    fn fetch_text<'a>(
        &'a self,
        _url: &'a str,
        _options: FetchOptions,
    ) -> BoxFuture<'a, Result<String, HttpFetchError>> {
        let md = self.markdown.clone();
        Box::pin(async move { Ok(md) })
    }
}

#[test]
fn parses_dust2_upcoming_and_results_lists_and_filters_tbd() {
    let upcoming_html = r#"
      <div class="match text-ellipsis " data-item-entry-time="1797843600000">
        <a href="/matches/2401111/navi-vs-furia" class="match-time-info"></a>
        <div class="match-team-name text-ellipsis">Natus Vincere</div>
        <div class="match-team-name text-ellipsis">FURIA</div>
        <a href="/matches/2401111/navi-vs-furia" class="match-event"><img alt="IEM Cologne 2026"></a>
      </div>
      <div class="match text-ellipsis " data-item-entry-time="1797847200000">
        <a href="/matches/2401112/tbd-vs-furia" class="match-time-info"></a>
        <div class="match-team-name text-ellipsis">TBD</div>
        <div class="match-team-name text-ellipsis">FURIA</div>
        <a href="/matches/2401112/tbd-vs-furia" class="match-event"><img alt="IEM Cologne 2026"></a>
      </div>"#;
    let upcoming = parse_dust2_match_list_html(upcoming_html, Dust2ListMode::Upcoming);
    assert_eq!(upcoming.len(), 1);
    assert_eq!(upcoming[0].external_match_id, "dust2:2401111");
    assert_eq!(upcoming[0].home_team_id, "navi");
    assert_eq!(upcoming[0].away_team_id, "furia");
    assert_eq!(upcoming[0].status, MatchStatus::Scheduled);

    let results_html = r#"
      <div class="match text-ellipsis team-2-won" data-item-entry-time="1797158700000">
        <a href="/matches/2400796/natus-vincere-vs-furia" class="match-time-info"></a>
        <div class="match-team-name text-ellipsis">Natus Vincere</div>
        <div class="match-team-name text-ellipsis">FURIA</div>
        <div class="match-results">
          <a class="match-team match-result team-1">1</a>
          <a class="match-team match-result team-2">3</a>
        </div>
        <a href="/matches/2400796/natus-vincere-vs-furia" class="match-event"><img alt="PGL Major Singapore 2026"></a>
      </div>"#;
    let results = parse_dust2_match_list_html(results_html, Dust2ListMode::Results);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status, MatchStatus::Final);
    let res = results[0].result.as_ref().expect("result");
    assert_eq!(res.home_score, 1);
    assert_eq!(res.away_score, 3);
    assert_eq!(res.winner_team_id.as_deref(), Some("furia"));
    assert_eq!(res.winner_name.as_deref(), Some("FURIA"));
    assert!(!res.is_draw);
}

#[test]
fn parses_liquipedia_matches_html_with_escaped_underscores() {
    let lp_html = r#"
      <div data-match-ticker-type="upcoming">
        <div class="match-ticker-card" data-match-timestamp="1797852600">
          <div class="match-ticker-card&#95;&#95;header-info">Playoffs - Bo3</div>
          <div class="match-ticker-card&#95;&#95;opponent"><div class="team-name">MOUZ</div><div class="match-ticker-card&#95;&#95;opponent-score"></div></div>
          <div class="match-ticker-card&#95;&#95;opponent"><div class="team-name">Vitality</div><div class="match-ticker-card&#95;&#95;opponent-score"></div></div>
          <div class="match-ticker-card-tournament-name">BLAST Rivals</div>
        </div>
      </div>
      <div data-match-ticker-type="recent">
        <div class="match-ticker-card" data-match-timestamp="1797806400">
          <div class="match-ticker-card&#95;&#95;header-info">Bo3</div>
          <div class="match-ticker-card&#95;&#95;opponent winner"><div class="team-name">Natus Vincere</div><div class="match-ticker-card&#95;&#95;opponent-score">2</div></div>
          <div class="match-ticker-card&#95;&#95;opponent"><div class="team-name">G2</div><div class="match-ticker-card&#95;&#95;opponent-score">0</div></div>
          <div class="match-ticker-card-tournament-name">IEM Beijing</div>
        </div>
      </div>"#;
    let matches = parse_liquipedia_matches_html(lp_html);
    assert_eq!(matches.len(), 2);
    let finished = matches
        .iter()
        .find(|m| m.status == MatchStatus::Final)
        .expect("finished");
    assert_eq!(finished.home_team_id, "navi");
    assert_eq!(finished.away_team_id, "g2");
    assert_eq!(
        finished
            .result
            .as_ref()
            .and_then(|r| r.winner_team_id.as_deref()),
        Some("navi")
    );
    assert_eq!(finished.result.as_ref().map(|r| r.home_score), Some(2));

    let upcoming = matches
        .iter()
        .find(|m| m.status == MatchStatus::Scheduled)
        .expect("upcoming");
    assert_eq!(upcoming.home_team_id, "mouz");
    assert_eq!(upcoming.away_team_id, "vitality");
}

#[tokio::test]
async fn hybrid_merges_with_dust2_priority_fails_over_after_three_errors_and_recovers() {
    let dust2_match = make_match(
        "cs2-dust2",
        "dust2:100",
        "cs2:furia_vs_navi:83200",
        "navi",
        "furia",
        "Natus Vincere",
        "FURIA",
    );
    let lp_overlap = make_match(
        "cs2-liquipedia",
        "lp:overlap",
        "cs2:furia_vs_navi:83200",
        "navi",
        "furia",
        "Natus Vincere",
        "FURIA",
    );
    let lp_only = make_match(
        "cs2-liquipedia",
        "lp:only",
        "cs2:mouz_vs_vitality:83201",
        "mouz",
        "vitality",
        "MOUZ",
        "Vitality",
    );

    let fail_dust2 = Arc::new(Mutex::new(false));
    let dust2_provider = Arc::new(MockProvider {
        name: "cs2-dust2",
        fail: Arc::clone(&fail_dust2),
        matches: vec![dust2_match.clone()],
        roster_quality: RosterQuality::Unavailable,
        roster_home_player: None,
    });
    let lp_provider = Arc::new(MockProvider {
        name: "cs2-liquipedia",
        fail: Arc::new(Mutex::new(false)),
        matches: vec![lp_overlap, lp_only.clone()],
        roster_quality: RosterQuality::Expected,
        roster_home_player: Some("b1t"),
    });

    let hybrid = Cs2HybridProvider::new(Cs2HybridProviderOptions {
        dust2_provider,
        liquipedia_provider: lp_provider,
        failover_threshold: 3,
        liquipedia_active_poll_cooldown_ms: 0,
        now_provider: None,
    });

    let merged = hybrid.fetch_schedule(7).await.expect("merge");
    assert_eq!(merged.len(), 2);
    assert_eq!(
        merged
            .iter()
            .find(|m| m.dedup_key == dust2_match.dedup_key)
            .map(|m| m.source.as_str()),
        Some("cs2-dust2")
    );
    assert_eq!(
        merged
            .iter()
            .find(|m| m.dedup_key == lp_only.dedup_key)
            .map(|m| m.source.as_str()),
        Some("cs2-liquipedia")
    );

    *fail_dust2.lock().expect("lock") = true;
    hybrid.fetch_schedule(7).await.expect("fallback 1");
    hybrid.fetch_schedule(7).await.expect("fallback 2");
    assert!(!hybrid.is_dust2_degraded());
    hybrid.fetch_schedule(7).await.expect("fallback 3");
    assert!(hybrid.is_dust2_degraded());
    assert_eq!(hybrid.get_consecutive_dust2_failures(), 3);

    *fail_dust2.lock().expect("lock") = false;
    hybrid.fetch_schedule(7).await.expect("recovery");
    assert!(!hybrid.is_dust2_degraded());

    let tracked = TrackedMatchRecord {
        id: 1,
        league_code: LeagueCode::Cs2,
        source: dust2_match.source,
        external_match_id: dust2_match.external_match_id,
        dedup_key: dust2_match.dedup_key,
        tournament_name: dust2_match.tournament_name,
        home_team_id: dust2_match.home_team_id,
        away_team_id: dust2_match.away_team_id,
        home_name: dust2_match.home_name,
        away_name: dust2_match.away_name,
        scheduled_start_utc: dust2_match.scheduled_start_utc,
        status: sr_core::domain::TrackedMatchState::Scheduled,
        final_confirm_count: 0,
        last_payload_json: "{}".to_owned(),
        updated_at: "2026-12-13T10:00:00.000Z".to_owned(),
    };
    let roster = hybrid
        .fetch_pre_game_roster(&tracked)
        .await
        .expect("roster");
    assert_eq!(roster.quality, RosterQuality::Expected);
    assert_eq!(roster.home.players[0].name, "b1t");
}

#[test]
fn multi_circuit_catalog_aliases_dedup_and_classification() {
    assert_eq!(DEFAULT_TEAM_CATALOG.len(), 176);
    let cs2_catalog: Vec<_> = DEFAULT_TEAM_CATALOG
        .iter()
        .filter(|t| t.league_code == LeagueCode::Cs2)
        .collect();
    assert_eq!(cs2_catalog.len(), 40);

    let eu = KNOWN_CS2_TEAMS
        .iter()
        .filter(|t| t.region == Cs2Region::Europe)
        .count();
    let am = KNOWN_CS2_TEAMS
        .iter()
        .filter(|t| t.region == Cs2Region::Americas)
        .count();
    let asia = KNOWN_CS2_TEAMS
        .iter()
        .filter(|t| t.region == Cs2Region::Asia)
        .count();
    assert_eq!(eu, 24);
    assert_eq!(am, 10);
    assert_eq!(asia, 6);

    let unique_ids: HashSet<_> = cs2_catalog.iter().map(|t| t.external_team_id).collect();
    assert_eq!(unique_ids.len(), 40);

    assert_eq!(canonicalize_cs2_team_id("NAVI"), "navi");
    assert_eq!(canonicalize_cs2_team_id("Natus Vincere"), "navi");
    assert_eq!(canonicalize_cs2_team_id("VP"), "vp");
    assert_eq!(canonicalize_cs2_team_id("Virtus.pro"), "vp");
    assert_eq!(canonicalize_cs2_team_id("NiP"), "nip");
    assert_eq!(canonicalize_cs2_team_id("BC.Game"), "bcgame");
    assert_eq!(canonicalize_cs2_team_id("LVG"), "lynnvision");
    assert_eq!(canonicalize_cs2_team_id("100T"), "100t");
    assert_eq!(canonicalize_cs2_team_id("MongolZ"), "mongolz");
    assert_eq!(canonicalize_cs2_team_id("FQ"), "flyquest");
    assert_eq!(canonicalize_cs2_team_id("COL"), "complexity");
    assert_eq!(canonicalize_cs2_team_id("BB"), "betboom");

    let k1 = build_cs2_dedup_key("NAVI", "FURIA Esports", "2026-12-13T10:45:00Z");
    let k2 = build_cs2_dedup_key("FUR", "Natus Vincere", "2026-12-13T11:30:00Z");
    assert_eq!(k1, k2);

    assert_eq!(
        CS2_MAJOR_CIRCUITS,
        [
            "major",
            "iem",
            "esl_pro_league",
            "blast",
            "pgl",
            "ewc",
            "starladder",
            "fissure",
        ]
    );
    assert_eq!(
        classify_cs2_circuit("PGL Major Singapore 2026"),
        Cs2Circuit::Major
    );
    assert_eq!(classify_cs2_circuit("IEM Cologne 2026"), Cs2Circuit::Iem);
    assert_eq!(
        classify_cs2_circuit("ESL Pro League Season 24"),
        Cs2Circuit::EslProLeague
    );
    assert_eq!(
        classify_cs2_circuit("BLAST Rivals 2026 Season 2"),
        Cs2Circuit::Blast
    );
    assert_eq!(classify_cs2_circuit("PGL Astana 2026"), Cs2Circuit::Pgl);
    assert_eq!(
        classify_cs2_circuit("Esports World Cup 2026"),
        Cs2Circuit::Ewc
    );
    assert_eq!(
        classify_cs2_circuit("StarLadder StarSeries Fall 2026"),
        Cs2Circuit::Starladder
    );
    assert_eq!(
        classify_cs2_circuit("FISSURE Playground 5"),
        Cs2Circuit::Fissure
    );
    assert_eq!(classify_cs2_circuit("Regional Open Cup"), Cs2Circuit::Other);
}

#[tokio::test]
async fn valve_vrs_standings_and_dust2_roster_fallback() {
    let md = r#"
Standings as of 2026_12_15
| Standing | Points | Team Name | Roster |
| --- | --- | --- | --- |
| 1 | 1950 | FURIA | FalleN, KSCERATO, yuurih, YEKINDAR, molodoy, extra | [details] |
| 2 | 1890 | Natus Vincere | Aleksib, b1t, iM, w0nderful, makazze | [details] |
"#;
    let parsed = parse_valve_vrs_markdown(md, sr_cs2::Cs2StandingsRegion::Global);
    assert_eq!(parsed.as_of_date, "2026-12-15");
    assert_eq!(parsed.rows.len(), 2);
    assert_eq!(parsed.rows[0].canonical_id, "furia");
    assert_eq!(parsed.rows[0].team_code, "FUR");

    let client = MockVrsHttpClient {
        dir_json: serde_json::json!([
            {
                "name": "standings_global_2026_12_01.md",
                "download_url": "https://example.invalid/old.md"
            },
            {
                "name": "standings_global_2026_12_15.md",
                "download_url": "https://example.invalid/new.md"
            }
        ]),
        markdown: md.to_owned(),
    };
    let roster = fetch_valve_vrs_roster_for_team(
        "FURIA Esports",
        FetchCs2StandingsOptions {
            client: Some(&client),
            now: None,
        },
    )
    .await
    .expect("vrs roster");
    assert_eq!(
        roster,
        vec!["FalleN", "KSCERATO", "yuurih", "YEKINDAR", "molodoy"]
    );

    let empty_roster =
        parse_dust2_lineup_html("<html></html>", "navi", "Natus Vincere", "furia", "FURIA");
    assert_eq!(empty_roster.quality, RosterQuality::Unavailable);

    struct EmptyHtmlClient;
    impl HttpClient for EmptyHtmlClient {
        fn fetch_json<'a>(
            &'a self,
            _url: &'a str,
            _options: FetchOptions,
        ) -> BoxFuture<'a, Result<serde_json::Value, HttpFetchError>> {
            Box::pin(async { Ok(serde_json::json!({})) })
        }

        fn fetch_text<'a>(
            &'a self,
            _url: &'a str,
            _options: FetchOptions,
        ) -> BoxFuture<'a, Result<String, HttpFetchError>> {
            Box::pin(async { Ok("<html></html>".to_owned()) })
        }
    }

    let dust2 = Dust2Provider::new(Dust2ProviderOptions {
        client: Some(Arc::new(EmptyHtmlClient)),
        now_provider: None,
        min_interval_ms: 0,
        roster_fallback: Some(Arc::new(|team| {
            Box::pin(async move {
                if team == "Natus Vincere" {
                    Ok(vec![
                        "Aleksib".into(),
                        "b1t".into(),
                        "iM".into(),
                        "w0nderful".into(),
                        "makazze".into(),
                    ])
                } else {
                    Ok(vec!["FalleN".into()])
                }
            })
        })),
    });
    let tracked = TrackedMatchRecord {
        id: 2,
        league_code: LeagueCode::Cs2,
        source: "cs2-dust2".to_owned(),
        external_match_id: "dust2:2400796".to_owned(),
        dedup_key: "cs2:furia_vs_navi:83200".to_owned(),
        tournament_name: "PGL Major Singapore 2026".to_owned(),
        home_team_id: "navi".to_owned(),
        away_team_id: "furia".to_owned(),
        home_name: "Natus Vincere".to_owned(),
        away_name: "FURIA".to_owned(),
        scheduled_start_utc: "2026-12-13T10:45:00.000Z".to_owned(),
        status: sr_core::domain::TrackedMatchState::Scheduled,
        final_confirm_count: 0,
        last_payload_json: "{}".to_owned(),
        updated_at: "2026-12-13T10:00:00.000Z".to_owned(),
    };
    let fallback_roster = dust2
        .fetch_pre_game_roster(&tracked)
        .await
        .expect("fallback");
    assert_eq!(fallback_roster.quality, RosterQuality::Expected);
    assert_eq!(fallback_roster.home.players.len(), 5);
    assert_eq!(fallback_roster.away.players[0].name, "FalleN");
}
