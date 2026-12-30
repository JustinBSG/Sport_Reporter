use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use sr_core::domain::BoxFuture;
use sr_core::http::{FetchOptions, HttpClient, HttpFetchError};
use sr_valorant::{
    apply_vlr_advanced_stats, build_valorant_series_mvp_card_svg,
    create_empty_valorant_chart_assets, fetch_valorant_series_summary,
    format_valorant_series_stats_embed, parse_vlr_economy_html, parse_vlr_match_html,
    parse_vlr_performance_html, parse_vlr_player_portrait_url, render_valorant_map_data_chart_png,
    render_valorant_map_mvp_card_png, render_valorant_map_stats_chart_png,
    render_valorant_series_mvp_card_png, FetchValorantSeriesOptions, ParseVlrMatchOptions,
    ValorantSeriesSource, ValorantSeriesSummary,
};

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

fn repo_fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
    assert!(bytes.len() >= 24, "PNG too short");
    assert_eq!(&bytes[..8], PNG_MAGIC, "invalid PNG magic");
    let width = u32::from_be_bytes(bytes[16..20].try_into().expect("width bytes"));
    let height = u32::from_be_bytes(bytes[20..24].try_into().expect("height bytes"));
    (width, height)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChartManifestEntry {
    name: String,
    png_width: u32,
    png_height: u32,
}

struct RiotOnlyMockClient {
    riot_fixture: Value,
}

impl HttpClient for RiotOnlyMockClient {
    fn fetch_json<'a>(
        &'a self,
        _url: &'a str,
        _options: FetchOptions,
    ) -> BoxFuture<'a, Result<Value, HttpFetchError>> {
        let val = self.riot_fixture.clone();
        Box::pin(async move { Ok(val) })
    }

    fn fetch_text<'a>(
        &'a self,
        url: &'a str,
        _options: FetchOptions,
    ) -> BoxFuture<'a, Result<String, HttpFetchError>> {
        let url = url.to_owned();
        Box::pin(async move { Err(HttpFetchError::new("VLR unavailable", 503, url, "")) })
    }
}

#[test]
fn parses_vlr_match_html_and_renders_all_four_vct_charts() {
    let html = fs::read_to_string(repo_fixtures_dir().join("valorant-vlr-100t-fnc-2026.html"))
        .expect("read html fixture");
    let series = parse_vlr_match_html(
        &html,
        &ParseVlrMatchOptions {
            match_id: "vlr:803557".to_owned(),
            ..Default::default()
        },
    );

    assert!(series.completed);
    assert_eq!(series.best_of, 3);
    assert_eq!(series.team_a.name, "100 Thieves");
    assert_eq!(series.team_b.name, "FNATIC");
    assert_eq!(series.team_a.map_wins, 2);
    assert_eq!(series.team_b.map_wins, 0);
    assert!(series.team_a.winner);
    assert!(series
        .veto
        .as_deref()
        .is_some_and(|v| v.contains("ban Haven")));

    assert!(series.maps.len() >= 2);
    let map1 = &series.maps[0];
    assert_eq!(map1.map_name, "Lotus");
    assert_eq!(map1.team_a_score, 13);
    assert_eq!(map1.team_b_score, 5);
    assert_eq!(map1.team_a_attack, Some(8));
    assert_eq!(map1.team_a_defense, Some(5));
    assert_eq!(map1.rounds.len(), 18);
    assert_eq!(map1.team_a_players.len(), 5);
    assert_eq!(map1.team_b_players.len(), 5);
    assert!(map1
        .team_a_players
        .iter()
        .all(|p| p.acs > 0 && p.adr > 0 && !p.agent.is_empty()));
    assert_eq!(map1.team_stats.team_a_first_kills, 11);
    assert_eq!(map1.team_stats.team_b_first_kills, 7);

    let mvp = series.mvp.as_ref().expect("mvp populated");
    assert_eq!(mvp.team_id, series.team_a.id);
    assert_eq!(mvp.maps.len(), series.maps.len());
    assert!(mvp.avg_hs_pct.is_some());
    assert!(mvp.avg_kast_pct.is_some());
    assert!(!mvp.primary_agent.is_empty());
    assert!(mvp
        .vlr_profile_path
        .as_deref()
        .is_some_and(|p| p.starts_with("/player/")));

    let assets = create_empty_valorant_chart_assets();
    let map1_stats_png =
        render_valorant_map_stats_chart_png(&series, 1, &assets).expect("map1 stats png");
    assert_eq!(&map1_stats_png[..8], PNG_MAGIC);
    assert!(map1_stats_png.len() > 10_000);

    let map1_players_png =
        render_valorant_map_data_chart_png(&series, 1, &assets).expect("map1 players png");
    assert_eq!(&map1_players_png[..8], PNG_MAGIC);
    assert!(map1_players_png.len() > 10_000);

    let map1_mvp_png = render_valorant_map_mvp_card_png(&series, 1, &assets)
        .expect("render ok")
        .expect("map1 mvp png");
    assert_eq!(&map1_mvp_png[..8], PNG_MAGIC);
    assert!(map1_mvp_png.len() > 10_000);

    let series_mvp_png = render_valorant_series_mvp_card_png(&series, &assets)
        .expect("render ok")
        .expect("series mvp png");
    assert_eq!(&series_mvp_png[..8], PNG_MAGIC);
    assert!(series_mvp_png.len() > 10_000);

    let embed = format_valorant_series_stats_embed(&series, None);
    assert_eq!(
        embed.author.as_ref().map(|a| a.name.as_str()),
        Some("🎯 Valorant Esports • Esports")
    );
    assert!(embed
        .title
        .as_deref()
        .is_some_and(|t| t.contains("100 Thieves vs FNATIC")));
    assert!(embed
        .fields
        .iter()
        .any(|f| f.name.contains("Player of the Match")));
}

#[test]
fn golden_parity_embeds_charts_and_mid_series_mvp_guard() {
    let input_raw =
        fs::read_to_string(golden_dir().join("input_valorant_series.json")).expect("read input");
    let series: ValorantSeriesSummary = serde_json::from_str(&input_raw).expect("parse input");

    // Verify parsed HTML matches golden input_valorant_series.json exactly.
    let html = fs::read_to_string(repo_fixtures_dir().join("valorant-vlr-100t-fnc-2026.html"))
        .expect("read html fixture");
    let parsed = parse_vlr_match_html(
        &html,
        &ParseVlrMatchOptions {
            match_id: "vlr:803557".to_owned(),
            ..Default::default()
        },
    );
    assert_eq!(parsed, series);

    // Mid-series guard: Series MVP SVG/PNG and embed field MUST be omitted when !completed
    let mut live_series = series.clone();
    live_series.completed = false;
    live_series.mvp = None;
    let assets = create_empty_valorant_chart_assets();
    assert!(build_valorant_series_mvp_card_svg(&live_series, &assets).is_none());
    assert!(render_valorant_series_mvp_card_png(&live_series, &assets)
        .expect("ok")
        .is_none());
    let live_embed = format_valorant_series_stats_embed(&live_series, None);
    assert!(!live_embed
        .fields
        .iter()
        .any(|f| f.name.contains("Player of the Match")));

    // Completed series embed parity (full + map 1)
    let embeds_raw =
        fs::read_to_string(golden_dir().join("summary_embeds.json")).expect("read summary_embeds");
    let embeds_json: Value = serde_json::from_str(&embeds_raw).expect("parse summary_embeds");

    let actual_full =
        serde_json::to_value(format_valorant_series_stats_embed(&series, None)).expect("serialize");
    assert_eq!(actual_full, embeds_json["valorant_series_stats_full"]);

    let actual_map1 = serde_json::to_value(format_valorant_series_stats_embed(&series, Some(1)))
        .expect("serialize");
    assert_eq!(actual_map1, embeds_json["valorant_series_stats_map1"]);

    // PNG dimensions parity for all 4 Valorant chart types
    let manifest_raw =
        fs::read_to_string(golden_dir().join("charts_manifest.json")).expect("read manifest");
    let manifest: Vec<ChartManifestEntry> =
        serde_json::from_str(&manifest_raw).expect("parse manifest");
    let expected: HashMap<String, (u32, u32)> = manifest
        .into_iter()
        .map(|entry| (entry.name, (entry.png_width, entry.png_height)))
        .collect();

    let rendered = [
        (
            "valorant_map1_stats",
            render_valorant_map_stats_chart_png(&series, 1, &assets).expect("map1 stats"),
        ),
        (
            "valorant_map1_players",
            render_valorant_map_data_chart_png(&series, 1, &assets).expect("map1 players"),
        ),
        (
            "valorant_map1_mvp",
            render_valorant_map_mvp_card_png(&series, 1, &assets)
                .expect("ok")
                .expect("map1 mvp"),
        ),
        (
            "valorant_series_mvp",
            render_valorant_series_mvp_card_png(&series, &assets)
                .expect("ok")
                .expect("series mvp"),
        ),
    ];

    for (name, bytes) in rendered {
        let dims = png_dimensions(&bytes);
        assert_eq!(
            Some(&dims),
            expected.get(name),
            "PNG dimensions mismatch for {name}"
        );
    }
}

#[test]
fn parses_vlr_economy_performance_and_portrait_urls_offline() {
    let html = fs::read_to_string(repo_fixtures_dir().join("valorant-vlr-100t-fnc-2026.html"))
        .expect("read html fixture");
    let mut series = parse_vlr_match_html(
        &html,
        &ParseVlrMatchOptions {
            match_id: "vlr:803557".to_owned(),
            ..Default::default()
        },
    );
    let game_id = series.maps[0].game_id.clone();

    let econ_html = format!(
        r#"
      <div class="vm-stats-game" data-game-id="{game_id}">
        <div class="vlr-rounds-row-col">
          <div class="ecc-c mod-t1" title="4.0k"><div class="ecc-sq mod-bp mod-win mod-t"></div></div>
          <div class="ecc-c mod-t2" title="20.0k"><div class="ecc-sq mod-bp"></div></div>
        </div>
        <div class="vlr-rounds-row-col">
          <div class="ecc-c mod-t1" title="7.5k"><div class="ecc-sq mod-b1 mod-win mod-t"></div></div>
          <div class="ecc-c mod-t2" title="23.0k"><div class="ecc-sq mod-b3"></div></div>
        </div>
        <div class="vlr-rounds-row-col">
          <div class="ecc-c mod-t1" title="18.0k"><div class="ecc-sq mod-b3"></div></div>
          <div class="ecc-c mod-t2" title="5.0k"><div class="ecc-sq mod-b1 mod-win mod-ct"></div></div>
        </div>
      </div>
    "#
    );
    let econ_map = parse_vlr_economy_html(&econ_html);
    let econ = econ_map.get(&game_id).expect("econ entry");
    assert_eq!(econ.team_a_thrifties, 1);
    assert_eq!(econ.team_b_thrifties, 1);
    assert!(parse_vlr_economy_html(&html).is_empty());

    let perf_html = format!(
        r#"
      <div class="vm-stats-game" data-game-id="{game_id}">
        <table class="wf-table-inset mod-adv-stats">
          <tr><th></th><th></th><th>2K</th><th>1v1</th><th>1v2</th><th>PL</th><th>DE</th></tr>
          <tr>
            <td><div class="team"><div>Asuna <div class="team-tag ge-text-faded">100T</div></div></div></td>
            <td></td><td><div class="stats-sq">2</div></td>
            <td><div class="stats-sq">1</div></td>
            <td><div class="stats-sq"></div></td>
            <td><div class="stats-sq">6</div></td>
            <td><div class="stats-sq">1</div></td>
          </tr>
          <tr>
            <td><div class="team"><div>marteen <div class="team-tag ge-text-faded">FNC</div></div></div></td>
            <td></td><td></td>
            <td><div class="stats-sq">1</div></td>
            <td><div class="stats-sq">2</div></td>
            <td><div class="stats-sq">4</div></td>
            <td><div class="stats-sq">2</div></td>
          </tr>
        </table>
      </div>
    "#
    );
    let perf_map = parse_vlr_performance_html(&perf_html);
    let asuna = &perf_map[&game_id]["asuna"];
    assert_eq!((asuna.clutches, asuna.plants, asuna.defuses), (1, 6, 1));
    let marteen = &perf_map[&game_id]["marteen"];
    assert_eq!(
        (marteen.clutches, marteen.plants, marteen.defuses),
        (3, 4, 2)
    );

    apply_vlr_advanced_stats(&mut series, &perf_map, &econ_map);
    let ts = &series.maps[0].team_stats;
    assert_eq!(ts.team_a_thrifties, Some(1));
    assert_eq!(ts.team_b_thrifties, Some(1));
    assert_eq!(ts.team_a_clutches, Some(1));
    assert_eq!(ts.team_b_clutches, Some(3));
    assert_eq!(ts.team_a_plants, Some(6));
    assert_eq!(ts.team_b_plants, Some(4));
    assert_eq!(ts.team_a_post_plant_wins, Some(3));
    assert_eq!(ts.team_b_post_plant_wins, Some(1));

    assert_eq!(
        parse_vlr_player_portrait_url(
            r#"<div class="wf-avatar mod-player"><img src="//owcdn.net/img/69704e38872a4.png"></div>"#
        )
        .as_deref(),
        Some("https://owcdn.net/img/69704e38872a4.png")
    );
    assert!(parse_vlr_player_portrait_url(
        r#"<div class="wf-avatar mod-player"><img src="/img/base/ph/sil.png"></div>"#
    )
    .is_none());
}

#[tokio::test]
async fn degrades_gracefully_to_riot_only_summary_when_vlr_unavailable() {
    let raw =
        fs::read_to_string(repo_fixtures_dir().join("valorant-riot-masters-prx-lev-2026.json"))
            .expect("read riot fixture");
    let riot_fixture: Value = serde_json::from_str(&raw).expect("parse riot fixture");
    let mock = Arc::new(RiotOnlyMockClient { riot_fixture });

    let series = fetch_valorant_series_summary(&FetchValorantSeriesOptions {
        match_id: "115576357311356593".to_owned(),
        riot_client: Some(mock.clone()),
        vlr_client: Some(mock),
        ..Default::default()
    })
    .await
    .expect("riot summary");

    assert_eq!(series.source, ValorantSeriesSource::Riot);
    assert!(series.completed);
    assert_eq!(series.best_of, 5);
    assert_eq!(series.team_a.code, "PRX");
    assert_eq!(series.team_b.code, "LEV");
    assert_eq!(series.team_a.map_wins, 2);
    assert_eq!(series.team_b.map_wins, 3);
    assert!(series.maps.is_empty());
    assert!(series.mvp.is_none());
}
