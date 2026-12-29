use std::fs;
use std::path::Path;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use serde_json::json;
use sr_cs2::{
    build_cs2_map_data_chart_svg, build_cs2_series_mvp_card_svg, create_empty_cs2_chart_assets,
    format_cs2_series_stats_embed, normalize_cs2_map_key, parse_dust2_match_html,
    parse_liquipedia_infobox_image, parse_liquipedia_team_logo, render_cs2_map_data_chart_png,
    render_cs2_series_mvp_card_png, Cs2MatchOverrides, Cs2RoundMethod, Cs2RoundOutcome,
    Cs2SeriesMapSlot, Cs2SeriesSource, Cs2Side, TeamSide, CS2_CHART_HEIGHT, CS2_CHART_WIDTH,
};

const PNG_MAGIC: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
    assert!(bytes.len() >= 24, "PNG too short");
    assert_eq!(&bytes[..8], &PNG_MAGIC, "invalid PNG signature");
    assert_eq!(&bytes[12..16], b"IHDR", "missing IHDR chunk");
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (width, height)
}

fn load_fixture_html() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/cs2-dust2-navi-furia-2026.html");
    fs::read_to_string(&path).expect("read cs2 dust2 HTML fixture")
}

fn mock_svg_data_uri() -> String {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><circle cx="16" cy="16" r="14" fill="#ffffff"/></svg>"##;
    format!(
        "data:image/svg+xml;base64,{}",
        BASE64_STANDARD.encode(svg.as_bytes())
    )
}

#[test]
fn parses_pgl_major_singapore_2026_grand_final_fixture() {
    let html = load_fixture_html();
    let series = parse_dust2_match_html(&html, "dust2:2400796", &Cs2MatchOverrides::default());

    assert_eq!(series.source, Cs2SeriesSource::Dust2);
    assert_eq!(series.dust2_match_id.as_deref(), Some("2400796"));
    assert_eq!(series.tournament_name, "PGL Major Singapore 2026");
    assert_eq!(series.team_a.name, "Natus Vincere");
    assert_eq!(series.team_b.name, "FURIA");
    assert_eq!(series.team_a.code, "NAVI");
    assert_eq!(series.team_b.code, "FUR");
    assert_eq!(series.team_a.map_wins, 1);
    assert_eq!(series.team_b.map_wins, 3);
    assert!(series.team_b.winner);
    assert!(!series.team_a.winner);
    assert_eq!(series.best_of, 5);
    assert!(series.completed);
    let veto = series.veto.as_deref().expect("veto");
    assert!(veto.contains("Anubis"));
    assert!(veto.contains("Dust2"));

    let map_scores: Vec<_> = series
        .maps
        .iter()
        .map(|m| (m.map_name.as_str(), m.team_a_score, m.team_b_score))
        .collect();
    assert_eq!(
        map_scores,
        vec![
            ("Dust2", 5, 13),
            ("Ancient", 7, 13),
            ("Inferno", 13, 8),
            ("Cache", 4, 13),
        ]
    );

    let series_maps = series.series_maps.as_ref().expect("series_maps");
    let slots: Vec<_> = series_maps
        .iter()
        .map(|s| {
            (
                s.map_number,
                s.map_name.as_str(),
                s.picked_by_side,
                s.played,
            )
        })
        .collect();
    assert_eq!(
        slots,
        vec![
            (1, "Dust2", Some(TeamSide::B), true),
            (2, "Ancient", Some(TeamSide::A), true),
            (3, "Inferno", Some(TeamSide::B), true),
            (4, "Cache", Some(TeamSide::A), true),
            (5, "Mirage", None, false),
        ]
    );

    for map in &series.maps {
        assert_eq!(map.team_a_players.len(), 5);
        assert_eq!(map.team_b_players.len(), 5);
        assert_eq!(
            map.rounds.len(),
            (map.team_a_score + map.team_b_score) as usize
        );
        assert_eq!(
            map.team_a_ct.unwrap_or(0) + map.team_a_t.unwrap_or(0),
            map.team_a_score
        );
        assert_eq!(
            map.team_b_ct.unwrap_or(0) + map.team_b_t.unwrap_or(0),
            map.team_b_score
        );
        assert!(map.first_half_team_a_side.is_some());
        for p in map.team_a_players.iter().chain(&map.team_b_players) {
            assert!(p.rating.is_some());
            assert!(p.kast_pct.is_some());
            assert!(p.adr > 0.0);
        }
    }

    let mvp = series.mvp.as_ref().expect("mvp");
    assert_eq!(mvp.ign, "molodoy");
    assert_eq!(mvp.team_code, "FUR");
    assert_eq!(mvp.team_side, Some(TeamSide::B));
    assert_eq!(mvp.maps_played, 4);
    assert!(mvp
        .maps
        .iter()
        .all(|m| m.adr.unwrap_or(0.0) > 0.0 && m.kast_pct.is_some()));
}

#[test]
fn parses_liquipedia_infobox_images_and_normalizes_map_keys() {
    assert_eq!(
        parse_liquipedia_infobox_image(
            "|name=Danil\n|image=Molodoy at IEM Kraków 2026.jpg\n|team=FURIA"
        )
        .as_deref(),
        Some("Molodoy at IEM Kraków 2026.jpg")
    );
    assert_eq!(
        parse_liquipedia_infobox_image(
            "|image=File:ZywOo_2026.png <!-- current -->\n|team=Vitality"
        )
        .as_deref(),
        Some("ZywOo_2026.png")
    );
    assert_eq!(
        parse_liquipedia_infobox_image("|image=\n|caption=No photo"),
        None
    );
    assert_eq!(
        parse_liquipedia_infobox_image("|image=Placeholder_player.jpg"),
        None
    );
    assert_eq!(parse_liquipedia_infobox_image("|image=noimage.png"), None);
    assert_eq!(parse_liquipedia_infobox_image("|image=Logo.svg"), None);
    assert_eq!(parse_liquipedia_infobox_image("|image=Map.webp"), None);
    assert_eq!(normalize_cs2_map_key("Dust II"), "dust2");
    assert_eq!(normalize_cs2_map_key("de_mirage"), "mirage");
    assert_eq!(
        parse_liquipedia_team_logo(
            "|name=FURIA\n|image=FURIA lightmode.png\n|imagedark=FURIA darkmode.png"
        )
        .as_deref(),
        Some("FURIA darkmode.png")
    );
    assert_eq!(
        parse_liquipedia_team_logo("|name=MOUZ\n|image=MOUZ full allmode.png").as_deref(),
        Some("MOUZ full allmode.png")
    );
    assert_eq!(
        parse_liquipedia_team_logo("|name=Test\n|imagedark=Logo.svg\n|image=Test.png").as_deref(),
        Some("Test.png")
    );
}

#[test]
fn golden_parity_embeds_and_chart_png_dimensions() {
    let html = load_fixture_html();
    let series = parse_dust2_match_html(&html, "dust2:2400796", &Cs2MatchOverrides::default());

    let expected_full = json!({
        "color": 14588725,
        "author": { "name": "💥 CS2 Esports • Esports" },
        "title": "💥 [PGL Major Singapore 2026] Natus Vincere vs FURIA — Series Breakdown",
        "description": "**Status:** Final (BO5)\n**Series Score:** Natus Vincere **1 – 3** FURIA\n**Veto:** Anubis (Ban FUR) · Nuke (Ban NAVI) · Dust2 (Pick FUR) · Ancient (Pick NAVI) · Inferno (Pick FUR) · Cache (Pick NAVI) · Mirage (Decider)",
        "footer": { "text": "CS2 Esports • Source: DUST2" },
        "fields": [
            {
                "name": "Maps",
                "value": "**Map 1 (Dust2):** NAVI **5–13** FUR (CT 2/T 3 • CT 3/T 10)\n**Map 2 (Ancient):** NAVI **7–13** FUR (CT 4/T 3 • CT 9/T 4)\n**Map 3 (Inferno):** NAVI **13–8** FUR (CT 8/T 5 • CT 4/T 4)\n**Map 4 (Cache):** NAVI **4–13** FUR (CT 1/T 3 • CT 9/T 4)"
            },
            {
                "name": "Top Performers — Map 4 (Cache)",
                "value": "• **KSCERATO** (FUR) — 1.97 R3.0 | 103.8 ADR | 15-8 | 88.2% KAST\n• **FalleN** (FUR) — 1.59 R3.0 | 94.2 ADR | 18-8 | 88.2% KAST\n• **yuurih** (FUR) — 1.29 R3.0 | 83.9 ADR | 13-7 | 82.4% KAST"
            },
            {
                "name": "Player of the Match (Series MVP)",
                "value": "**molodoy** (FUR) — 77-40 (+37) • 97.9 ADR • 76.8% KAST • Rating 1.55"
            }
        ],
        "timestamp": "2026-12-13T10:45:00.000Z"
    });
    let actual_full = serde_json::to_value(format_cs2_series_stats_embed(&series, None))
        .expect("serialize full embed");
    assert_eq!(actual_full, expected_full);

    let expected_map3 = json!({
        "color": 14588725,
        "author": { "name": "💥 CS2 Esports • Esports" },
        "title": "💥 [PGL Major Singapore 2026] Natus Vincere vs FURIA — Series Breakdown",
        "description": "**Status:** Final (BO5)\n**Series Score:** Natus Vincere **1 – 3** FURIA\n**Veto:** Anubis (Ban FUR) · Nuke (Ban NAVI) · Dust2 (Pick FUR) · Ancient (Pick NAVI) · Inferno (Pick FUR) · Cache (Pick NAVI) · Mirage (Decider)",
        "footer": { "text": "CS2 Esports • Source: DUST2" },
        "fields": [
            {
                "name": "Map 3 Summary",
                "value": "**Map 3 (Inferno):** NAVI **13–8** FUR (CT 8/T 5 • CT 4/T 4)"
            },
            {
                "name": "Top Performers — Map 3 (Inferno)",
                "value": "• **makazze** (NAVI) — 2.23 R3.0 | 135.8 ADR | 23-13 | 90.5% KAST\n• **molodoy** (FUR) — 1.18 R3.0 | 79.5 ADR | 19-15 | 61.9% KAST\n• **iM** (NAVI) — 1.12 R3.0 | 58.1 ADR | 13-12 | 71.4% KAST"
            }
        ],
        "timestamp": "2026-12-13T10:45:00.000Z"
    });
    let actual_map3 = serde_json::to_value(format_cs2_series_stats_embed(&series, Some(3)))
        .expect("serialize map3 embed");
    assert_eq!(actual_map3, expected_map3);

    // Mid-series invariant: no MVP field in embed, no SVG/PNG for Series MVP card.
    let mut live_series = series.clone();
    live_series.completed = false;
    live_series.mvp = None;
    let live_embed = format_cs2_series_stats_embed(&live_series, None);
    assert!(!live_embed
        .fields
        .iter()
        .any(|f| f.name == "Player of the Match (Series MVP)"));
    let empty_assets = create_empty_cs2_chart_assets();
    assert!(build_cs2_series_mvp_card_svg(&live_series, &empty_assets).is_none());
    assert!(render_cs2_series_mvp_card_png(&live_series, &empty_assets).is_none());

    // Even if a caller leaves mvp populated while completed=false, MVP card must still return None.
    let mut live_with_mvp = series.clone();
    live_with_mvp.completed = false;
    assert!(build_cs2_series_mvp_card_svg(&live_with_mvp, &empty_assets).is_none());
    assert!(render_cs2_series_mvp_card_png(&live_with_mvp, &empty_assets).is_none());

    // Golden chart dimensions (1200x675) matching charts_manifest.json.
    let map1_svg = build_cs2_map_data_chart_svg(&series, 1, &empty_assets).expect("map1 svg");
    assert!(map1_svg.contains(&format!(
        r#"width="{CS2_CHART_WIDTH}" height="{CS2_CHART_HEIGHT}""#
    )));
    let map1_png = render_cs2_map_data_chart_png(&series, 1, &empty_assets).expect("map1 png");
    assert_eq!(png_dimensions(&map1_png), (1200, 675));
    assert!(map1_png.len() > 10_000);

    let mvp_svg = build_cs2_series_mvp_card_svg(&series, &empty_assets).expect("mvp svg");
    assert!(mvp_svg.contains(&format!(
        r#"width="{CS2_CHART_WIDTH}" height="{CS2_CHART_HEIGHT}""#
    )));
    let mvp_png = render_cs2_series_mvp_card_png(&series, &empty_assets)
        .expect("mvp some")
        .expect("mvp png");
    assert_eq!(png_dimensions(&mvp_png), (1200, 675));
    assert!(mvp_png.len() > 10_000);
}

#[test]
fn renders_bo5_bo1_overtime_and_sparse_fallback_pngs() {
    let html = load_fixture_html();
    let series = parse_dust2_match_html(&html, "dust2:2400796", &Cs2MatchOverrides::default());
    let empty_assets = create_empty_cs2_chart_assets();

    let map1_png = render_cs2_map_data_chart_png(&series, 1, &empty_assets).expect("map1");
    let map3_png = render_cs2_map_data_chart_png(&series, 3, &empty_assets).expect("map3");
    assert_eq!(png_dimensions(&map1_png), (1200, 675));
    assert_eq!(png_dimensions(&map3_png), (1200, 675));

    let mut mock_assets = create_empty_cs2_chart_assets();
    mock_assets
        .team_logos
        .insert(series.team_a.id.clone(), mock_svg_data_uri());
    mock_assets
        .team_logos
        .insert(series.team_b.id.clone(), mock_svg_data_uri());
    let map1_b64 = format!(
        "data:image/png;base64,{}",
        BASE64_STANDARD.encode(&map1_png)
    );
    mock_assets
        .map_images
        .insert("dust2".to_owned(), map1_b64.clone());
    mock_assets.mvp_portrait = Some(map1_b64);

    let mvp_png = render_cs2_series_mvp_card_png(&series, &mock_assets)
        .expect("mvp some")
        .expect("mvp png");
    assert_eq!(png_dimensions(&mvp_png), (1200, 675));
    assert!(mvp_png.len() > 10_000);

    let ot_rounds: Vec<Cs2RoundOutcome> = (0..28)
        .map(|i| Cs2RoundOutcome {
            round_number: i + 1,
            winner_side: if i < 12 {
                if i % 2 == 0 {
                    TeamSide::A
                } else {
                    TeamSide::B
                }
            } else if i < 24 {
                if i % 2 == 0 {
                    TeamSide::B
                } else {
                    TeamSide::A
                }
            } else if i < 26 {
                TeamSide::A
            } else {
                TeamSide::B
            },
            team_side: if i < 12 {
                Cs2Side::Ct
            } else if i < 24 {
                Cs2Side::T
            } else {
                Cs2Side::Ct
            },
            method: match i % 4 {
                0 => Cs2RoundMethod::Elim,
                1 => Cs2RoundMethod::Defuse,
                2 => Cs2RoundMethod::Bomb,
                _ => Cs2RoundMethod::Time,
            },
        })
        .collect();

    let mut bo1_ot = series.clone();
    bo1_ot.best_of = 1;
    bo1_ot.team_a.map_wins = 1;
    bo1_ot.team_a.winner = true;
    bo1_ot.team_b.map_wins = 0;
    bo1_ot.team_b.winner = false;
    let mut map0 = series.maps[0].clone();
    map0.team_a_score = 15;
    map0.team_b_score = 13;
    map0.winner_side = Some(TeamSide::A);
    map0.rounds = ot_rounds;
    bo1_ot.series_maps = Some(vec![Cs2SeriesMapSlot {
        map_number: 1,
        map_name: map0.map_name.clone(),
        picked_by_side: None,
        picked_by_name: None,
        team_a_score: Some(15),
        team_b_score: Some(13),
        winner_side: Some(TeamSide::A),
        played: true,
    }]);
    bo1_ot.maps = vec![map0];
    if let Some(ref mut mvp) = bo1_ot.mvp {
        mvp.team_id = bo1_ot.team_a.id.clone();
        mvp.team_code = bo1_ot.team_a.code.clone();
        mvp.team_name = bo1_ot.team_a.name.clone();
        mvp.team_side = Some(TeamSide::A);
        mvp.avg_kast_pct = None;
        mvp.maps.truncate(1);
    }

    let bo1_map_png = render_cs2_map_data_chart_png(&bo1_ot, 1, &mock_assets).expect("bo1 map");
    assert_eq!(png_dimensions(&bo1_map_png), (1200, 675));
    let bo1_mvp_png = render_cs2_series_mvp_card_png(&bo1_ot, &empty_assets)
        .expect("bo1 mvp some")
        .expect("bo1 mvp");
    assert_eq!(png_dimensions(&bo1_mvp_png), (1200, 675));

    let mut sparse = series.clone();
    sparse.maps[0].team_a_players.clear();
    sparse.maps[0].team_b_players.clear();
    sparse.maps[0].rounds.clear();
    if let Some(ref mut mvp) = sparse.mvp {
        mvp.maps.clear();
    }
    let sparse_map_png =
        render_cs2_map_data_chart_png(&sparse, 1, &empty_assets).expect("sparse map");
    assert_eq!(png_dimensions(&sparse_map_png), (1200, 675));
    let sparse_mvp_png = render_cs2_series_mvp_card_png(&sparse, &empty_assets)
        .expect("sparse mvp some")
        .expect("sparse mvp");
    assert_eq!(png_dimensions(&sparse_mvp_png), (1200, 675));
}
