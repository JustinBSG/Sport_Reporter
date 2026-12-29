use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use sr_lol::{
    build_lol_game_data_chart_svg, build_lol_series_mvp_card_svg, clean_leaguepedia_player_name,
    create_empty_lol_chart_assets, fetch_lol_series_summary, fetch_lol_series_summary_if_new,
    format_lol_champion_with_zh_tw, format_lol_series_stats_embed, parse_lol_series_from_sources,
    render_lol_game_data_chart_png, render_lol_series_mvp_card_png, FetchLolSeriesOptions,
    JsonFetcherFn, LolSeriesFixtureInput, LolSeriesSummary,
};

const PNG_MAGIC: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const GOLDEN_DIR: &str = r"C:\Users\Justi\AppData\Roaming\orca\agy-sessions\6d122765f1a383218c422b96d3c15f90\brain\2f2e3446-51c0-4240-a78f-7e2bcc9dab16\scratch\golden_parity";

fn load_blg_vs_t1_fixture() -> LolSeriesFixtureInput {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("lol-worlds-2026-blg-t1.json");
    let raw = fs::read_to_string(&path).expect("read fixture");
    serde_json::from_str(&raw).expect("parse fixture")
}

fn png_dimensions(png: &[u8]) -> (u32, u32) {
    assert!(png.len() >= 24, "PNG too short");
    assert_eq!(&png[..8], &PNG_MAGIC, "invalid PNG magic");
    assert_eq!(&png[12..16], b"IHDR", "missing IHDR chunk");
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    (w, h)
}

#[test]
fn parses_2026_worlds_fixture_and_gates_mid_series_mvp() {
    let fixture = load_blg_vs_t1_fixture();
    let series = parse_lol_series_from_sources(&fixture);

    assert!(series.completed);
    assert_eq!(series.best_of, 5);
    assert_eq!(series.team_a.code, "BLG");
    assert_eq!(series.team_a.score, 3);
    assert_eq!(series.team_b.code, "T1");
    assert_eq!(series.team_b.score, 1);
    assert_eq!(series.winner_team_id.as_deref(), Some("blg"));
    assert_eq!(series.games.len(), 4);

    let g1 = &series.games[0];
    assert_eq!(g1.duration_text, "30:25");
    assert_eq!(g1.blue_team.code, "BLG");
    assert!(g1.blue_team.won);
    assert_eq!(g1.blue_team.kills, 18);
    assert_eq!(g1.blue_team.gold, 61987);
    assert_eq!(g1.blue_team.void_grubs, 3);
    assert_eq!(g1.blue_team.bans.len(), 5);
    assert_eq!(g1.blue_team.players.len(), 5);
    assert_eq!(g1.red_team.players.len(), 5);
    assert!(g1.gold_timeline.len() > 5);

    let mvp = series.mvp.as_ref().expect("official mvp");
    assert_eq!(mvp.source, "official");
    assert_eq!(mvp.player_name, "Bin");
    assert_eq!(mvp.team_code, "BLG");
    assert_eq!(mvp.games.len(), 4);
    assert_eq!(
        clean_leaguepedia_player_name(Some("Bin (Chen Ze-Bin)")),
        "Bin"
    );

    // Mid-series after Game 2 (1-1 tie, no winner yet)
    let mut mid_lp = fixture.leaguepedia.clone().unwrap();
    let mut mid_match = mid_lp.match_row.clone().unwrap();
    mid_match.team1_score = Some(sr_lol::StringOrNumber::String("1".to_owned()));
    mid_match.team2_score = Some(sr_lol::StringOrNumber::String("1".to_owned()));
    mid_match.winner = None;
    mid_match.mvp = None;
    mid_lp.match_row = Some(mid_match);
    mid_lp.games = mid_lp.games.map(|g| g.into_iter().take(2).collect());

    let mid_series = parse_lol_series_from_sources(&LolSeriesFixtureInput {
        match_id: fixture.match_id.clone(),
        event_details: None,
        teams: fixture.teams.clone(),
        leaguepedia: Some(mid_lp),
        riot_timelines: fixture.riot_timelines.clone(),
    });

    let empty_assets = create_empty_lol_chart_assets();
    assert!(!mid_series.completed);
    assert!(mid_series.winner_team_id.is_none());
    assert!(mid_series.mvp.is_none());
    assert!(build_lol_series_mvp_card_svg(&mid_series, &empty_assets).is_none());
    assert!(render_lol_series_mvp_card_png(&mid_series, &empty_assets)
        .unwrap()
        .is_none());

    // Even if someone forces mvp=Some on an incomplete series, SVG/PNG MUST return None
    let mut forced_incomplete = series.clone();
    forced_incomplete.completed = false;
    assert!(build_lol_series_mvp_card_svg(&forced_incomplete, &empty_assets).is_none());
    assert!(
        render_lol_series_mvp_card_png(&forced_incomplete, &empty_assets)
            .unwrap()
            .is_none()
    );

    // Stats fallback when completed without official MVP string
    let mut fallback_fixture = fixture;
    if let Some(ref mut lp) = fallback_fixture.leaguepedia {
        if let Some(ref mut m) = lp.match_row {
            m.mvp = None;
        }
    }
    let completed_stats_fallback = parse_lol_series_from_sources(&fallback_fixture);
    assert!(completed_stats_fallback.completed);
    assert_eq!(
        completed_stats_fallback.mvp.as_ref().unwrap().source,
        "stats"
    );
    assert_eq!(
        completed_stats_fallback.mvp.as_ref().unwrap().team_id,
        "blg"
    );

    // Champion zh-TW formatting
    assert_eq!(
        format_lol_champion_with_zh_tw("K'Sante"),
        "K'Sante (卡桑帝)"
    );
    assert_eq!(
        format_lol_champion_with_zh_tw("UnknownChamp"),
        "UnknownChamp"
    );
}

#[test]
fn golden_parity_embeds_and_chart_dimensions() {
    let golden_dir = PathBuf::from(GOLDEN_DIR);
    let input_raw =
        fs::read_to_string(golden_dir.join("input_lol_series.json")).expect("read input series");
    let series: LolSeriesSummary =
        serde_json::from_str(&input_raw).expect("deserialize input_lol_series.json");

    let embeds_raw =
        fs::read_to_string(golden_dir.join("summary_embeds.json")).expect("read summary embeds");
    let embeds_json: Value = serde_json::from_str(&embeds_raw).expect("parse summary embeds");

    let full_embed = format_lol_series_stats_embed(&series, None);
    let full_actual = serde_json::to_value(&full_embed).expect("serialize full embed");
    assert_eq!(full_actual, embeds_json["lol_series_stats_full"]);

    let game1_embed = format_lol_series_stats_embed(&series, Some(1));
    let game1_actual = serde_json::to_value(&game1_embed).expect("serialize game1 embed");
    assert_eq!(game1_actual, embeds_json["lol_series_stats_game1"]);

    // Verify all 4 games + MVP PNG render with exact dimensions from charts_manifest.json
    let manifest_raw =
        fs::read_to_string(golden_dir.join("charts_manifest.json")).expect("read charts manifest");
    let manifest: Vec<Value> = serde_json::from_str(&manifest_raw).expect("parse charts manifest");
    let game1_manifest = manifest
        .iter()
        .find(|e| e["name"] == "lol_game1_data")
        .expect("lol_game1_data manifest entry");
    let mvp_manifest = manifest
        .iter()
        .find(|e| e["name"] == "lol_series_mvp")
        .expect("lol_series_mvp manifest entry");

    let assets = create_empty_lol_chart_assets();
    for game in &series.games {
        let svg = build_lol_game_data_chart_svg(&series, game.game_number, &assets)
            .expect("build game svg");
        assert!(svg.contains(&format!("width=\"{}\"", game1_manifest["svgWidth"])));
        assert!(svg.contains(&format!("height=\"{}\"", game1_manifest["svgHeight"])));

        let png = render_lol_game_data_chart_png(&series, game.game_number, &assets)
            .expect("render game png");
        let (w, h) = png_dimensions(&png);
        assert_eq!(w, game1_manifest["pngWidth"].as_u64().unwrap() as u32);
        assert_eq!(h, game1_manifest["pngHeight"].as_u64().unwrap() as u32);
        assert!(
            png.len() > 20_000,
            "game PNG unexpectedly small: {}",
            png.len()
        );
    }

    let mvp_svg = build_lol_series_mvp_card_svg(&series, &assets).expect("mvp svg");
    assert!(mvp_svg.contains(&format!("width=\"{}\"", mvp_manifest["svgWidth"])));
    assert!(mvp_svg.contains(&format!("height=\"{}\"", mvp_manifest["svgHeight"])));

    let mvp_png = render_lol_series_mvp_card_png(&series, &assets)
        .expect("render mvp png")
        .expect("completed mvp png");
    let (mw, mh) = png_dimensions(&mvp_png);
    assert_eq!(mw, mvp_manifest["pngWidth"].as_u64().unwrap() as u32);
    assert_eq!(mh, mvp_manifest["pngHeight"].as_u64().unwrap() as u32);
    assert!(
        mvp_png.len() > 20_000,
        "MVP PNG unexpectedly small: {}",
        mvp_png.len()
    );
}

#[tokio::test]
async fn fetch_lol_series_summary_skips_unchanged_maps_and_scopes_timelines() {
    let fixture = load_blg_vs_t1_fixture();
    let fixture_val: Value = {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests")
            .join("fixtures")
            .join("lol-worlds-2026-blg-t1.json");
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    };

    let call_count = Arc::new(AtomicUsize::new(0));
    let count_ref = Arc::clone(&call_count);
    let fv = fixture_val.clone();
    let fetcher: JsonFetcherFn = Arc::new(move |url: String, _headers: Vec<(String, String)>| {
        count_ref.fetch_add(1, Ordering::SeqCst);
        let fv = fv.clone();
        Box::pin(async move {
            if url.contains("getEventDetails") {
                return Ok(fv["eventDetails"].clone());
            }
            if url.contains("getTeams") {
                return Ok(json!({ "data": { "teams": [] } }));
            }
            if url.contains("/window/") {
                return Ok(json!({
                    "frames": [{
                        "rfc460Timestamp": "2026-11-08T22:00:00Z",
                        "blueTeam": {},
                        "redTeam": {}
                    }]
                }));
            }
            let rows = if url.contains("ScoreboardGames") {
                fv["leaguepedia"]["games"].as_array().cloned().unwrap()
            } else if url.contains("ScoreboardPlayers") {
                fv["leaguepedia"]["players"].as_array().cloned().unwrap()
            } else {
                vec![fv["leaguepedia"]["match"].clone()]
            };
            Ok(json!({
                "cargoquery": rows.into_iter().map(|title| json!({ "title": title })).collect::<Vec<_>>()
            }))
        })
    });

    let mut base_opts = FetchLolSeriesOptions::new(fixture.match_id.clone());
    base_opts.team_a_id = Some("blg".to_owned());
    base_opts.team_b_id = Some("t1".to_owned());
    base_opts.leaguepedia_pacing_ms = 0;
    base_opts.fetcher = Some(fetcher);

    let mut card_opts = base_opts.clone();
    card_opts.for_living_card = true;

    assert!(fetch_lol_series_summary_if_new(&card_opts, |_| false)
        .await
        .is_none());
    assert_eq!(call_count.load(Ordering::SeqCst), 2);

    call_count.store(0, Ordering::SeqCst);
    let card = fetch_lol_series_summary_if_new(&card_opts, |num| num == 4)
        .await
        .expect("card summary");
    assert_eq!(call_count.load(Ordering::SeqCst), 6);
    assert_eq!(card.games.len(), 4);

    let full = fetch_lol_series_summary(&base_opts).await;
    assert!(full.games.iter().all(|g| !g.gold_timeline.is_empty()));

    let mut single_opts = base_opts;
    single_opts.game_number = Some(2);
    let single = fetch_lol_series_summary(&single_opts).await;
    let games_with_tl: Vec<i64> = single
        .games
        .iter()
        .filter(|g| !g.gold_timeline.is_empty())
        .map(|g| g.game_number)
        .collect();
    assert_eq!(games_with_tl, vec![2]);
}
