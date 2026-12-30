//! Valorant Esports reveal interaction handler matching `src/discord/interactions/valorantReveal.ts`.

use std::sync::Arc;

use sr_core::domain::{BoxError, BoxFuture, LeagueCode};
use sr_core::embed::{ActionRow, Attachment};
use sr_db::MatchRepository;
use sr_render::SvgRenderer;
use sr_valorant::{
    build_valorant_map_data_chart_svg, build_valorant_map_mvp_card_svg,
    build_valorant_map_stats_chart_svg, build_valorant_series_mvp_card_svg,
    create_empty_valorant_chart_assets, fetch_valorant_series_summary,
    format_valorant_series_stats_embed, load_valorant_chart_assets, FetchValorantSeriesOptions,
    LoadValorantChartAssetsOptions, ValorantChartAssetBundle, ValorantSeriesSummary,
};
use tracing::error;

use crate::discord::interactions::reveal::{
    default_reveal_button, RevealCache, RevealInteraction, RevealPayload,
};

pub const VALORANT_REVEAL_BUTTON_PREFIX: &str = "valorant_reveal:";

pub type ValorantSummaryFetcher = Arc<
    dyn Fn(
            FetchValorantSeriesOptions,
        ) -> BoxFuture<'static, Result<ValorantSeriesSummary, BoxError>>
        + Send
        + Sync,
>;

pub type ValorantAssetsLoader = Arc<
    dyn Fn(
            ValorantSeriesSummary,
            LoadValorantChartAssetsOptions,
        ) -> BoxFuture<'static, ValorantChartAssetBundle>
        + Send
        + Sync,
>;

pub fn build_valorant_reveal_action_row(match_id: &str) -> ActionRow {
    default_reveal_button(&format!("{VALORANT_REVEAL_BUTTON_PREFIX}{match_id}"))
}

pub struct ValorantRevealDeps<'a> {
    pub renderer: &'a dyn SvgRenderer,
    pub cache: &'a RevealCache,
    pub riot_api_key: Option<&'a str>,
    pub match_repo: Option<&'a MatchRepository>,
    pub summary_fetcher: Option<ValorantSummaryFetcher>,
    pub assets_loader: Option<ValorantAssetsLoader>,
}

/// Builds the ephemeral Valorant stats embed and renders per-map PNGs (+ MVP card with strict gating).
pub async fn build_valorant_reveal_payload(
    series: &ValorantSeriesSummary,
    map_number: Option<u32>,
    assets: Option<&ValorantChartAssetBundle>,
    renderer: &dyn SvgRenderer,
) -> Result<RevealPayload, BoxError> {
    let empty;
    let bundle = match assets {
        Some(a) => a,
        None => {
            empty = create_empty_valorant_chart_assets();
            &empty
        }
    };
    let embed = format_valorant_series_stats_embed(series, map_number);

    let target_maps: Vec<u32> = match map_number {
        Some(num) => series
            .maps
            .iter()
            .filter(|m| m.map_number == num)
            .map(|m| m.map_number)
            .collect(),
        None => series.maps.iter().take(5).map(|m| m.map_number).collect(),
    };

    let mut map_files = Vec::new();
    for num in target_maps {
        let stats_svg = build_valorant_map_stats_chart_svg(series, num, bundle)?;
        let players_svg = build_valorant_map_data_chart_svg(series, num, bundle)?;
        let stats_png = renderer.render_svg(&stats_svg).await?;
        let players_png = renderer.render_svg(&players_svg).await?;
        map_files.push(
            Attachment::new(format!("valorant-map-{num}-stats.png"), stats_png)
                .with_content_type("image/png"),
        );
        map_files.push(
            Attachment::new(format!("valorant-map-{num}-players.png"), players_png)
                .with_content_type("image/png"),
        );
    }

    if let Some(num) = map_number {
        if let Some(mvp_svg) = build_valorant_map_mvp_card_svg(series, num, bundle) {
            let mvp_png = renderer.render_svg(&mvp_svg).await?;
            map_files.push(
                Attachment::new(format!("valorant-map-{num}-mvp.png"), mvp_png)
                    .with_content_type("image/png"),
            );
        }
        map_files.truncate(10);
        return Ok(RevealPayload {
            content: None,
            embeds: vec![embed],
            files: map_files,
        });
    }

    // Strict rule: Series MVP card is ONLY generated after the whole BO3/BO5 series ends.
    if series.completed {
        if let Some(mvp_svg) = build_valorant_series_mvp_card_svg(series, bundle) {
            let mvp_png = renderer.render_svg(&mvp_svg).await?;
            map_files.truncate(9);
            map_files.push(
                Attachment::new("valorant-series-mvp.png", mvp_png).with_content_type("image/png"),
            );
            return Ok(RevealPayload {
                content: None,
                embeds: vec![embed],
                files: map_files,
            });
        }
    }

    map_files.truncate(10);
    Ok(RevealPayload {
        content: None,
        embeds: vec![embed],
        files: map_files,
    })
}

pub async fn handle_valorant_reveal_button(
    interaction: &dyn RevealInteraction,
    deps: &ValorantRevealDeps<'_>,
) {
    let Some(raw_match_id) = interaction
        .custom_id()
        .strip_prefix(VALORANT_REVEAL_BUTTON_PREFIX)
    else {
        return;
    };
    let match_id = raw_match_id.trim();

    let _ = interaction.defer_ephemeral().await;

    if match_id.is_empty() {
        let _ = interaction
            .edit_reply(RevealPayload {
                content: Some("Missing match identifier for this Reveal button.".to_owned()),
                ..RevealPayload::default()
            })
            .await;
        return;
    }

    let cache_key = if deps.summary_fetcher.is_some() || deps.assets_loader.is_some() {
        None
    } else {
        Some(format!("valorant:{match_id}"))
    };

    let result = deps
        .cache
        .load_reveal(cache_key.as_deref(), || async {
            let tracked = deps
                .match_repo
                .and_then(|repo| {
                    repo.get_by_external_match_id(LeagueCode::Valorant, match_id)
                        .ok()
                })
                .flatten();
            let opts = FetchValorantSeriesOptions {
                match_id: match_id.to_owned(),
                team_a_id: tracked.as_ref().map(|m| m.home_team_id.clone()),
                team_b_id: tracked.as_ref().map(|m| m.away_team_id.clone()),
                team_a_name: tracked.as_ref().map(|m| m.home_name.clone()),
                team_b_name: tracked.as_ref().map(|m| m.away_name.clone()),
                tournament_name: tracked.as_ref().map(|m| m.tournament_name.clone()),
                scheduled_start_utc: tracked.as_ref().map(|m| m.scheduled_start_utc.clone()),
                riot_api_key: deps.riot_api_key.map(ToOwned::to_owned),
                ..FetchValorantSeriesOptions::default()
            };
            let series = match &deps.summary_fetcher {
                Some(fetcher) => fetcher(opts).await?,
                None => fetch_valorant_series_summary(&opts).await?,
            };
            if series.maps.is_empty() {
                return Ok((
                    RevealPayload {
                        content: Some(
                            "Detailed per-map stats have not been published yet for this series. Try again after Map 1 finishes."
                                .to_owned(),
                        ),
                        embeds: vec![format_valorant_series_stats_embed(&series, None)],
                        files: Vec::new(),
                    },
                    false,
                ));
            }
            let asset_opts = LoadValorantChartAssetsOptions {
                map_number: None,
                include_mvp: series.completed,
                include_map_mvp: false,
                vlr_client: None,
            };
            let assets = match &deps.assets_loader {
                Some(loader) => loader(series.clone(), asset_opts).await,
                None => load_valorant_chart_assets(&series, &asset_opts).await,
            };
            let payload =
                build_valorant_reveal_payload(&series, None, Some(&assets), deps.renderer).await?;
            Ok((payload, series.completed))
        })
        .await;

    match result {
        Ok(payload) => {
            let _ = interaction.edit_reply(payload).await;
        }
        Err(err) => {
            error!(
                err = %err,
                match_id,
                user_id = interaction.user_id(),
                "Failed building Valorant reveal view"
            );
            let _ = interaction
                .edit_reply(RevealPayload {
                    content: Some(
                        "Could not load Valorant match stats and graphs right now. Please try again in a moment."
                            .to_owned(),
                    ),
                    ..RevealPayload::default()
                })
                .await;
        }
    }
}
