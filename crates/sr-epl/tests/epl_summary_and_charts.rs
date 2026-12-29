use std::path::PathBuf;

use serde_json::Value;
use sr_epl::charts::{
    build_epl_match_overview_svg, build_epl_match_stats_svg, render_epl_match_overview_png,
    render_epl_match_overview_png_async, render_epl_match_stats_png,
    render_epl_match_stats_png_async,
};
use sr_epl::formatter::format_epl_match_stats_embed;
use sr_epl::summary::{parse_epl_match_summary, EplEventKind};

const PNG_MAGIC: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

fn load_repo_fixture_json(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed reading {}: {e}", path.display()));
    serde_json::from_str(&raw).expect("valid JSON fixture")
}

fn load_golden_json(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed reading {}: {e}", path.display()));
    serde_json::from_str(&raw).expect("valid golden JSON")
}

fn read_png_dimensions(bytes: &[u8]) -> (u32, u32) {
    assert!(bytes.len() >= 24, "PNG buffer too short");
    assert_eq!(&bytes[..8], &PNG_MAGIC, "invalid PNG magic header");
    assert_eq!(&bytes[12..16], b"IHDR", "missing PNG IHDR chunk");
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    (width, height)
}

#[test]
fn parses_arsenal_bournemouth_summary_with_exact_golden_parity() {
    let raw = load_repo_fixture_json("espn-epl-arsenal-bournemouth-20261213.json");
    let expected = load_golden_json("input_epl_summary.json");

    let summary = parse_epl_match_summary(raw.clone(), "401878746", "eng.1", false)
        .expect("parse full EPL summary");
    let actual = serde_json::to_value(&summary).expect("serialize EPL summary");
    assert_eq!(
        actual, expected,
        "EplMatchSummary diverged from TS golden JSON"
    );

    let card = parse_epl_match_summary(raw, "401878746", "eng.1", true)
        .expect("parse living-card EPL summary");
    assert_eq!(card.home.team_name, "Arsenal");
    assert_eq!(card.away.team_name, "AFC Bournemouth");
    assert_eq!(card.home.score, 4);
    assert_eq!(card.away.score, 1);
    assert!(card.home.starters.is_empty());
    assert!(card.momentum.is_empty());

    assert_eq!(summary.home.formation.as_deref(), Some("4-2-3-1"));
    assert_eq!(summary.away.formation.as_deref(), Some("4-2-3-1"));
    assert_eq!(summary.home.starters.len(), 11);
    assert_eq!(summary.away.starters.len(), 11);
    assert!((summary.home.stats.possession_pct - 53.9).abs() < 0.05);
    assert!((summary.away.stats.possession_pct - 46.1).abs() < 0.05);
    assert_eq!(summary.home.stats.total_shots, 13);
    assert_eq!(summary.home.stats.shots_on_target, 8);
    assert_eq!(summary.away.stats.total_shots, 18);
    assert_eq!(summary.home.stats.pass_pct, 85);
    assert_eq!(summary.away.stats.clearances, 37);

    let goals: Vec<_> = summary
        .key_events
        .iter()
        .filter(|e| e.kind == EplEventKind::Goal)
        .collect();
    assert!(goals.len() >= 5);
    assert_eq!(goals[0].player_name.as_deref(), Some("Kai Havertz"));
    assert!(goals[0].is_penalty);
    assert_eq!(summary.momentum.len(), 46);
    assert!(summary.momentum.iter().any(|p| p.value > 0));
    assert!(summary.momentum.iter().any(|p| p.value < 0));
}

#[test]
fn formats_match_stats_embed_and_renders_golden_chart_dimensions() {
    let raw = load_repo_fixture_json("espn-epl-arsenal-bournemouth-20261213.json");
    let summary =
        parse_epl_match_summary(raw, "401878746", "eng.1", false).expect("parse EPL summary");

    let embeds_golden = load_golden_json("summary_embeds.json");
    let expected_embed = &embeds_golden["epl_match_stats"];
    let mut actual_embed =
        serde_json::to_value(format_epl_match_stats_embed(&summary)).expect("serialize embed");
    // discord.js serializes `inline: false` explicitly; the Rust model omits it.
    if let Some(fields) = actual_embed["fields"].as_array_mut() {
        for f in fields {
            if f.get("inline").is_none() {
                f["inline"] = Value::Bool(false);
            }
        }
    }
    assert_eq!(
        actual_embed, *expected_embed,
        "format_epl_match_stats_embed diverged from TS golden embed"
    );

    let manifest = load_golden_json("charts_manifest.json");
    let overview_entry = manifest
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "epl_match_overview")
        .expect("epl_match_overview in manifest");
    let stats_entry = manifest
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "epl_match_stats")
        .expect("epl_match_stats in manifest");

    let overview_svg = build_epl_match_overview_svg(&summary);
    let stats_svg = build_epl_match_stats_svg(&summary);
    assert!(overview_svg.contains(r##"width="1000" height="720""##));
    assert!(stats_svg.contains(r##"width="1000" height="640""##));
    assert!(overview_svg.contains("#ef1c2e")); // contrast fallback for red vs red
    assert!(overview_svg.contains("#9f1239"));

    let overview_png =
        render_epl_match_overview_png(&summary).expect("render overview PNG via resvg");
    let stats_png = render_epl_match_stats_png(&summary).expect("render stats PNG via resvg");

    let (ow, oh) = read_png_dimensions(&overview_png);
    let (sw, sh) = read_png_dimensions(&stats_png);
    assert_eq!(ow, overview_entry["pngWidth"].as_u64().unwrap() as u32);
    assert_eq!(oh, overview_entry["pngHeight"].as_u64().unwrap() as u32);
    assert_eq!(sw, stats_entry["pngWidth"].as_u64().unwrap() as u32);
    assert_eq!(sh, stats_entry["pngHeight"].as_u64().unwrap() as u32);
    assert!(overview_png.len() > 20_000);
    assert!(stats_png.len() > 15_000);
}

#[tokio::test]
async fn renders_overview_and_stats_pngs_async_with_xg_row() {
    let raw = load_repo_fixture_json("espn-epl-arsenal-bournemouth-20261213.json");
    let mut summary =
        parse_epl_match_summary(raw, "401878746", "eng.1", false).expect("parse EPL summary");
    summary.home.stats.xg = Some(2.41);
    summary.away.stats.xg = Some(1.12);
    summary.away.color = "#0055aa".to_owned();

    let svg = build_epl_match_overview_svg(&summary);
    assert!(svg.contains(">xG<"));
    assert!(svg.contains(">2.41<"));
    assert!(svg.contains("#0055aa"));

    let overview = render_epl_match_overview_png_async(&summary)
        .await
        .expect("async overview render");
    let stats = render_epl_match_stats_png_async(&summary)
        .await
        .expect("async stats render");
    assert_eq!(read_png_dimensions(&overview), (1000, 720));
    assert_eq!(read_png_dimensions(&stats), (1000, 640));
}
