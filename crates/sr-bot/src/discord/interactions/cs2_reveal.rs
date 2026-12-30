//! CS2 Esports reveal interaction handler matching `src/discord/interactions/cs2Reveal.ts`.

use std::sync::Arc;

use sr_core::domain::{BoxError, BoxFuture, LeagueCode};
use sr_core::embed::{ActionRow, Attachment};
use sr_cs2::{
    build_cs2_map_data_chart_svg, build_cs2_series_mvp_card_svg, create_empty_cs2_chart_assets,
    fetch_cs2_series_summary, format_cs2_series_stats_embed, load_cs2_chart_assets,
    Cs2ChartAssetBundle, Cs2MatchOverrides, Cs2SeriesSummary, FetchCs2SeriesOptions,
};
use sr_db::MatchRepository;
use sr_render::SvgRenderer;
use tracing::error;

use crate::discord::interactions::reveal::{
    default_reveal_button, RevealCache, RevealInteraction, RevealPayload,
};

pub const CS2_REVEAL_BUTTON_PREFIX: &str = "cs2_reveal:";

pub type Cs2SummaryFetcher = Arc<
    dyn Fn(String, Cs2MatchOverrides) -> BoxFuture<'static, Result<Cs2SeriesSummary, BoxError>>
        + Send
        + Sync,
>;

pub type Cs2AssetsLoader =
    Arc<dyn Fn(Cs2SeriesSummary, bool) -> BoxFuture<'static, Cs2ChartAssetBundle> + Send + Sync>;

pub fn build_cs2_reveal_action_row(match_id: &str) -> ActionRow {
    default_reveal_button(&format!("{CS2_REVEAL_BUTTON_PREFIX}{match_id}"))
}

pub struct Cs2RevealDeps<'a> {
    pub renderer: &'a dyn SvgRenderer,
    pub cache: &'a RevealCache,
    pub match_repo: Option<&'a MatchRepository>,
    pub summary_fetcher: Option<Cs2SummaryFetcher>,
    pub assets_loader: Option<Cs2AssetsLoader>,
}

/// Builds the ephemeral CS2 stats embed and renders per-map PNGs (+ Series MVP iff completed).
pub async fn build_cs2_reveal_payload(
    series: &Cs2SeriesSummary,
    map_number: Option<u32>,
    assets: Option<&Cs2ChartAssetBundle>,
    renderer: &dyn SvgRenderer,
) -> Result<RevealPayload, BoxError> {
    let empty;
    let bundle = match assets {
        Some(a) => a,
        None => {
            empty = create_empty_cs2_chart_assets();
            &empty
        }
    };
    let embed = format_cs2_series_stats_embed(series, map_number);

    let target_maps: Vec<u32> = match map_number {
        Some(num) => series
            .maps
            .iter()
            .filter(|m| m.map_number == num)
            .map(|m| m.map_number)
            .collect(),
        None => series.maps.iter().take(5).map(|m| m.map_number).collect(),
    };

    let mut files = Vec::new();
    for num in target_maps {
        let svg = build_cs2_map_data_chart_svg(series, num, bundle)
            .map_err(|msg| -> BoxError { msg.into() })?;
        let png = renderer.render_svg(&svg).await?;
        files.push(
            Attachment::new(format!("cs2-map-{num}.png"), png).with_content_type("image/png"),
        );
    }

    // Strict rule: Series MVP card is ONLY generated after the whole BO1/BO3/BO5 series ends.
    if series.completed && map_number.is_none() {
        if let Some(mvp_svg) = build_cs2_series_mvp_card_svg(series, bundle) {
            let mvp_png = renderer.render_svg(&mvp_svg).await?;
            files.push(
                Attachment::new("cs2-series-mvp.png", mvp_png).with_content_type("image/png"),
            );
        }
    }

    Ok(RevealPayload {
        content: None,
        embeds: vec![embed],
        files,
    })
}

pub async fn handle_cs2_reveal_button(
    interaction: &dyn RevealInteraction,
    deps: &Cs2RevealDeps<'_>,
) {
    let Some(raw_match_id) = interaction
        .custom_id()
        .strip_prefix(CS2_REVEAL_BUTTON_PREFIX)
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
        Some(format!("cs2:{match_id}"))
    };

    let result = deps
        .cache
        .load_reveal(cache_key.as_deref(), || async {
            let tracked = deps
                .match_repo
                .and_then(|repo| repo.get_by_external_match_id(LeagueCode::Cs2, match_id).ok())
                .flatten();
            let overrides = Cs2MatchOverrides {
                team_a_id: tracked.as_ref().map(|m| m.home_team_id.clone()),
                team_b_id: tracked.as_ref().map(|m| m.away_team_id.clone()),
                team_a_name: tracked.as_ref().map(|m| m.home_name.clone()),
                team_b_name: tracked.as_ref().map(|m| m.away_name.clone()),
                tournament_name: tracked.as_ref().map(|m| m.tournament_name.clone()),
                scheduled_start_utc: tracked.as_ref().map(|m| m.scheduled_start_utc.clone()),
            };
            let series = match &deps.summary_fetcher {
                Some(fetcher) => fetcher(match_id.to_owned(), overrides).await?,
                None => {
                    fetch_cs2_series_summary(FetchCs2SeriesOptions {
                        match_id: match_id.to_owned(),
                        dust2_match_id: None,
                        overrides,
                        client: None,
                    })
                    .await?
                }
            };
            if series.maps.is_empty() {
                return Ok((
                    RevealPayload {
                        content: Some(
                            "Detailed per-map stats have not been published yet for this series. Try again after Map 1 finishes."
                                .to_owned(),
                        ),
                        embeds: vec![format_cs2_series_stats_embed(&series, None)],
                        files: Vec::new(),
                    },
                    false,
                ));
            }
            let assets = match &deps.assets_loader {
                Some(loader) => loader(series.clone(), series.completed).await,
                None => load_cs2_chart_assets(&series, series.completed).await,
            };
            let payload =
                build_cs2_reveal_payload(&series, None, Some(&assets), deps.renderer).await?;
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
                "Failed building CS2 reveal view"
            );
            let _ = interaction
                .edit_reply(RevealPayload {
                    content: Some(
                        "Could not load CS2 match stats and graphs right now. Please try again in a moment."
                            .to_owned(),
                    ),
                    ..RevealPayload::default()
                })
                .await;
        }
    }
}
