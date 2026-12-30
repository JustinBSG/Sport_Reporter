use std::fs;
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::Value;
use sr_core::domain::{
    CanonicalResult, CanonicalRoster, LeagueCode, LineupPlayer, RosterQuality, TeamLineup,
};
use sr_core::embed::{ButtonStyle, Embed, EmbedBuilder};
use sr_cs2::series_summary::{parse_dust2_match_html, Cs2MatchOverrides};
use sr_engine::{
    assert_no_spoiler_leak, build_cs2_reveal_action_row, build_epl_reveal_action_row,
    build_lol_reveal_action_row, build_nba_reveal_action_row, build_valorant_reveal_action_row,
    format_cs2_living_card_embed, format_epl_living_card_embed, format_final_result_embed,
    format_lol_living_card_embed, format_nba_living_card_embed, format_pre_game_embed,
    format_valorant_living_card_embed, MatchMeta,
};
use sr_epl::summary::parse_epl_match_summary;
use sr_lol::lol_series_summary::{parse_lol_series_from_sources, LolSeriesFixtureInput};
use sr_nba::summary::parse_nba_game_summary;
use sr_valorant::series_summary::{parse_vlr_match_html, ParseVlrMatchOptions};

fn engine_fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn repo_fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join(name)
}

#[derive(Deserialize)]
struct SpoilerCheckCase {
    name: String,
    pass: bool,
    error: Option<String>,
    embed: Embed,
}

#[test]
fn golden_parity_spoiler_checks() {
    let raw = fs::read_to_string(engine_fixture_path("spoiler_checks.json"))
        .expect("read spoiler_checks.json");
    let cases: Vec<SpoilerCheckCase> =
        serde_json::from_str(&raw).expect("parse spoiler_checks.json");
    assert_eq!(cases.len(), 13);

    for case in cases {
        let res = assert_no_spoiler_leak(&case.embed);
        assert_eq!(
            res.is_ok(),
            case.pass,
            "spoiler check pass mismatch for case {}",
            case.name
        );
        let actual_error = res.err().map(|e| e.to_string());
        assert_eq!(
            actual_error, case.error,
            "spoiler check error mismatch for case {}",
            case.name
        );
    }
}

#[test]
fn golden_parity_living_cards() {
    let golden_raw =
        fs::read_to_string(engine_fixture_path("living_cards.json")).expect("read living_cards");
    let golden: Value = serde_json::from_str(&golden_raw).expect("parse living_cards");

    let nba_meta = MatchMeta::new(
        "NBA",
        "Los Angeles Lakers",
        "New Orleans Pelicans",
        "2026-12-15T03:00:00Z",
        Some(LeagueCode::Nba),
    );
    let pre_game_nba = format_pre_game_embed(
        &nba_meta,
        &CanonicalRoster {
            quality: RosterQuality::Confirmed,
            home: TeamLineup {
                team_id: "13".to_owned(),
                team_name: "Los Angeles Lakers".to_owned(),
                formation: None,
                players: vec![
                    LineupPlayer {
                        name: "LeBron James".to_owned(),
                        position: Some("F".to_owned()),
                    },
                    LineupPlayer {
                        name: "Austin Reaves".to_owned(),
                        position: Some("G".to_owned()),
                    },
                ],
            },
            away: TeamLineup {
                team_id: "3".to_owned(),
                team_name: "New Orleans Pelicans".to_owned(),
                formation: None,
                players: vec![
                    LineupPlayer {
                        name: "Zion Williamson".to_owned(),
                        position: Some("F".to_owned()),
                    },
                    LineupPlayer {
                        name: "Brandon Ingram".to_owned(),
                        position: Some("F".to_owned()),
                    },
                ],
            },
            note: Some("Official starting five".to_owned()),
        },
    );
    assert_eq!(
        serde_json::to_value(&pre_game_nba).expect("serialize pre_game_nba"),
        golden["pre_game_nba"]
    );

    let final_result_nba = format_final_result_embed(
        &nba_meta,
        &CanonicalResult {
            home_score: 111,
            away_score: 103,
            winner_team_id: Some("13".to_owned()),
            winner_name: Some("Los Angeles Lakers".to_owned()),
            is_draw: false,
        },
    );
    assert_no_spoiler_leak(&final_result_nba).expect("nba final result safe");
    assert_eq!(
        serde_json::to_value(&final_result_nba).expect("serialize final_result_nba"),
        golden["final_result_nba"]
    );

    // 1. NBA living card (real fixture)
    let nba_raw: Value = serde_json::from_str(
        &fs::read_to_string(repo_fixture_path("espn-nba-lakers-pelicans-20261215.json"))
            .expect("read nba fixture"),
    )
    .expect("parse nba fixture");
    let nba_summary =
        parse_nba_game_summary(&nba_raw, "401910114", false).expect("parse nba summary");
    let nba_living = format_nba_living_card_embed(&nba_meta, &nba_summary, "Final");
    assert_no_spoiler_leak(&nba_living).expect("nba living safe");
    assert_eq!(
        serde_json::to_value(&nba_living).expect("serialize nba_living"),
        golden["nba_living_final"]
    );

    // 2. EPL living card (real fixture)
    let epl_raw: Value = serde_json::from_str(
        &fs::read_to_string(repo_fixture_path(
            "espn-epl-arsenal-bournemouth-20261213.json",
        ))
        .expect("read epl fixture"),
    )
    .expect("parse epl fixture");
    let epl_summary =
        parse_epl_match_summary(epl_raw, "401878746", "eng.1", false).expect("parse epl summary");
    let epl_meta = MatchMeta::new(
        "Premier League",
        "Arsenal",
        "AFC Bournemouth",
        "2026-12-13T14:00:00Z",
        Some(LeagueCode::Epl),
    );
    let epl_living = format_epl_living_card_embed(&epl_meta, &epl_summary, "Final");
    assert_no_spoiler_leak(&epl_living).expect("epl living safe");
    assert_eq!(
        serde_json::to_value(&epl_living).expect("serialize epl_living"),
        golden["epl_living_final"]
    );

    // 3. LoL living card (real fixture)
    let lol_input: LolSeriesFixtureInput = serde_json::from_str(
        &fs::read_to_string(repo_fixture_path("lol-worlds-2026-blg-t1.json"))
            .expect("read lol fixture"),
    )
    .expect("parse lol fixture");
    let lol_series = parse_lol_series_from_sources(&lol_input);
    let lol_meta = MatchMeta::new(
        "Worlds 2026",
        "Bilibili Gaming",
        "T1",
        "2026-10-31T08:00:00Z",
        Some(LeagueCode::Lol),
    );
    let lol_living = format_lol_living_card_embed(&lol_meta, &lol_series, "Final");
    assert_no_spoiler_leak(&lol_living).expect("lol living safe");
    assert_eq!(
        serde_json::to_value(&lol_living).expect("serialize lol_living"),
        golden["lol_living_final"]
    );

    // 4. Valorant living card (real fixture)
    let val_html = fs::read_to_string(repo_fixture_path("valorant-vlr-100t-fnc-2026.html"))
        .expect("read valorant fixture");
    let val_series = parse_vlr_match_html(
        &val_html,
        &ParseVlrMatchOptions {
            match_id: "vlr:803557".to_owned(),
            ..Default::default()
        },
    );
    let val_meta = MatchMeta::new(
        "VCT Masters",
        "100 Thieves",
        "FNATIC",
        "2026-06-15T18:00:00Z",
        Some(LeagueCode::Valorant),
    );
    let val_living = format_valorant_living_card_embed(&val_meta, &val_series, "Final");
    assert_no_spoiler_leak(&val_living).expect("valorant living safe");
    assert_eq!(
        serde_json::to_value(&val_living).expect("serialize val_living"),
        golden["valorant_living_final"]
    );

    // 5. CS2 living card (real fixture)
    let cs2_html = fs::read_to_string(repo_fixture_path("cs2-dust2-navi-furia-2026.html"))
        .expect("read cs2 fixture");
    let cs2_series =
        parse_dust2_match_html(&cs2_html, "dust2:2400796", &Cs2MatchOverrides::default());
    let cs2_meta = MatchMeta::new(
        "PGL Major Singapore 2026",
        "Natus Vincere",
        "FURIA",
        "2026-11-22T12:00:00Z",
        Some(LeagueCode::Cs2),
    );
    let cs2_living = format_cs2_living_card_embed(&cs2_meta, &cs2_series, "Final");
    assert_no_spoiler_leak(&cs2_living).expect("cs2 living safe");
    assert_eq!(
        serde_json::to_value(&cs2_living).expect("serialize cs2_living"),
        golden["cs2_living_final"]
    );
}

#[test]
fn formats_wins_draws_lol_pregame_and_rejects_leaks() {
    let nba_meta = MatchMeta::new(
        "NBA",
        "Los Angeles Lakers",
        "Boston Celtics",
        "2026-12-15T03:00:00Z",
        None,
    );
    let win_embed = format_final_result_embed(
        &nba_meta,
        &CanonicalResult {
            home_score: 114,
            away_score: 108,
            winner_team_id: Some("13".to_owned()),
            winner_name: Some("Los Angeles Lakers".to_owned()),
            is_draw: false,
        },
    );
    assert_no_spoiler_leak(&win_embed).expect("win embed safe");
    assert_eq!(win_embed.color, Some(0xe85d04));
    assert_eq!(
        win_embed.author.as_ref().map(|a| a.name.as_str()),
        Some("🏀 NBA • Basketball")
    );
    assert_eq!(
        win_embed.title.as_deref(),
        Some("🏀 [NBA] Los Angeles Lakers vs Boston Celtics — Final Result")
    );
    assert!(win_embed
        .description
        .as_deref()
        .unwrap_or("")
        .contains("||Winner: Los Angeles Lakers — Los Angeles Lakers 114 - 108 Boston Celtics||"));

    let draw_embed = format_final_result_embed(
        &MatchMeta::new(
            "English Premier League",
            "Arsenal",
            "Liverpool",
            "2026-12-15T19:30:00Z",
            None,
        ),
        &CanonicalResult {
            home_score: 2,
            away_score: 2,
            winner_team_id: None,
            winner_name: None,
            is_draw: true,
        },
    );
    assert_no_spoiler_leak(&draw_embed).expect("draw embed safe");
    assert_eq!(draw_embed.color, Some(0x7c3aed));
    assert_eq!(
        draw_embed.author.as_ref().map(|a| a.name.as_str()),
        Some("⚽ English Premier League • Football")
    );
    assert!(draw_embed
        .description
        .as_deref()
        .unwrap_or("")
        .contains("||Draw — Arsenal 2 - 2 Liverpool||"));

    let lol_embed = format_pre_game_embed(
        &MatchMeta::new(
            "LCK Cup",
            "T1",
            "Gen.G",
            "2026-12-15T10:00:00Z",
            Some(LeagueCode::Lol),
        ),
        &CanonicalRoster {
            quality: RosterQuality::Expected,
            home: TeamLineup {
                team_id: "t1".to_owned(),
                team_name: "T1".to_owned(),
                formation: None,
                players: vec![],
            },
            away: TeamLineup {
                team_id: "geng".to_owned(),
                team_name: "Gen.G".to_owned(),
                formation: None,
                players: vec![],
            },
            note: None,
        },
    );
    assert_eq!(lol_embed.color, Some(0x0ea5e9));
    assert_eq!(
        lol_embed.author.as_ref().map(|a| a.name.as_str()),
        Some("🎮 LoL Esports • Esports")
    );
    assert_eq!(
        lol_embed.title.as_deref(),
        Some("🎮 [LCK Cup] T1 vs Gen.G — Pre-Game")
    );

    let leaked_title = EmbedBuilder::new()
        .title("[NBA] Lakers beat Celtics 114-108")
        .description("Result: ||Lakers won||")
        .build();
    assert!(assert_no_spoiler_leak(&leaked_title)
        .expect_err("should reject title leak")
        .as_str()
        .contains("Spoiler leak"));

    let spoiler_in_title = EmbedBuilder::new()
        .title("[NBA] ||114-108||")
        .description("Result: ||Lakers 114 - 108 Celtics||")
        .build();
    assert!(assert_no_spoiler_leak(&spoiler_in_title)
        .expect_err("should reject spoiler in title")
        .as_str()
        .contains("not supported in Embed titles"));

    let leaked_desc = EmbedBuilder::new()
        .title("[NBA] Lakers vs Celtics — Final Result")
        .description("Overtime thriller! Result: ||Lakers 114 - 108 Celtics||")
        .build();
    assert!(assert_no_spoiler_leak(&leaked_desc)
        .expect_err("should reject overtime keyword")
        .as_str()
        .contains("outcome keyword"));

    let missing_spoiler = EmbedBuilder::new()
        .title("[NBA] Lakers vs Celtics — Final Result")
        .description("Match finished.")
        .build();
    assert!(assert_no_spoiler_leak(&missing_spoiler)
        .expect_err("should reject missing spoiler")
        .as_str()
        .contains("non-empty"));
}

#[test]
fn formats_pre_game_roster_with_quality_labels_and_formations() {
    let embed = format_pre_game_embed(
        &MatchMeta::new(
            "English Premier League",
            "Arsenal",
            "Chelsea",
            "2026-12-15T19:30:00Z",
            None,
        ),
        &CanonicalRoster {
            quality: RosterQuality::Confirmed,
            home: TeamLineup {
                team_id: "359".to_owned(),
                team_name: "Arsenal".to_owned(),
                formation: Some("4-3-3".to_owned()),
                players: vec![LineupPlayer {
                    name: "Bukayo Saka".to_owned(),
                    position: Some("RW".to_owned()),
                }],
            },
            away: TeamLineup {
                team_id: "363".to_owned(),
                team_name: "Chelsea".to_owned(),
                formation: Some("4-2-3-1".to_owned()),
                players: vec![LineupPlayer {
                    name: "Cole Palmer".to_owned(),
                    position: Some("AM".to_owned()),
                }],
            },
            note: None,
        },
    );

    assert!(embed
        .description
        .as_deref()
        .unwrap_or("")
        .contains("Confirmed Starting Lineup"));
    assert_eq!(embed.fields[0].name, "Arsenal (4-3-3)");
    assert!(embed.fields[0].value.contains("Bukayo Saka (RW)"));
}

#[test]
fn builds_reveal_action_rows_with_exact_prefixes_and_labels() {
    let nba = build_nba_reveal_action_row("401910114");
    assert_eq!(nba.components[0].style, ButtonStyle::Secondary);
    assert_eq!(
        nba.components[0].custom_id.as_deref(),
        Some("nba_reveal:401910114")
    );
    assert_eq!(
        nba.components[0].label.as_deref(),
        Some("Reveal Box Score & Graphs")
    );

    let epl_default = build_epl_reveal_action_row("401878746", Some("eng.1"));
    assert_eq!(
        epl_default.components[0].custom_id.as_deref(),
        Some("epl_reveal:401878746")
    );
    let epl_ucl = build_epl_reveal_action_row("401878746", Some("uefa.champions"));
    assert_eq!(
        epl_ucl.components[0].custom_id.as_deref(),
        Some("epl_reveal:uefa.champions:401878746")
    );

    assert_eq!(
        build_lol_reveal_action_row("115660540726095121").components[0]
            .custom_id
            .as_deref(),
        Some("lol_reveal:115660540726095121")
    );
    assert_eq!(
        build_valorant_reveal_action_row("vlr:803557").components[0]
            .custom_id
            .as_deref(),
        Some("valorant_reveal:vlr:803557")
    );
    assert_eq!(
        build_cs2_reveal_action_row("dust2:2400796").components[0]
            .custom_id
            .as_deref(),
        Some("cs2_reveal:dust2:2400796")
    );
}
