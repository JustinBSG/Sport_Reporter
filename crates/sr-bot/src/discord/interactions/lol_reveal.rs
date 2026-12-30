//! LoL Esports reveal interaction handler matching `src/discord/interactions/lolReveal.ts`.

use std::sync::Arc;

use sr_core::domain::{BoxError, BoxFuture, LeagueCode};
use sr_core::embed::{ActionRow, Attachment};
use sr_db::MatchRepository;
use sr_lol::{
    build_lol_game_data_chart_svg, build_lol_series_mvp_card_svg, create_empty_lol_chart_assets,
    fetch_lol_series_summary, format_lol_series_stats_embed, load_lol_chart_assets,
    FetchLolSeriesOptions, LoadLolChartAssetsOptions, LolChartAssetBundle, LolSeriesSummary,
};
use sr_render::SvgRenderer;
use tracing::error;

use crate::discord::interactions::reveal::{
    default_reveal_button, RevealCache, RevealInteraction, RevealPayload,
};

pub const LOL_REVEAL_BUTTON_PREFIX: &str = "lol_reveal:";

pub type LolSummaryFetcher = Arc<
    dyn Fn(FetchLolSeriesOptions) -> BoxFuture<'static, Result<LolSeriesSummary, BoxError>>
        + Send
        + Sync,
>;

pub type LolAssetsLoader = Arc<
    dyn Fn(LolSeriesSummary, LoadLolChartAssetsOptions) -> BoxFuture<'static, LolChartAssetBundle>
        + Send
        + Sync,
>;

pub fn build_lol_reveal_action_row(match_id: &str) -> ActionRow {
    default_reveal_button(&format!("{LOL_REVEAL_BUTTON_PREFIX}{match_id}"))
}

pub struct LolRevealDeps<'a> {
    pub renderer: &'a dyn SvgRenderer,
    pub cache: &'a RevealCache,
    pub riot_api_key: Option<&'a str>,
    pub match_repo: Option<&'a MatchRepository>,
    pub summary_fetcher: Option<LolSummaryFetcher>,
    pub assets_loader: Option<LolAssetsLoader>,
}

/// Builds the ephemeral LoL stats embed and renders per-game graphics (+ Series MVP iff completed).
pub async fn build_lol_reveal_payload(
    series: &LolSeriesSummary,
    game_number: Option<i64>,
    assets: Option<&LolChartAssetBundle>,
    renderer: &dyn SvgRenderer,
) -> Result<RevealPayload, BoxError> {
    let empty;
    let bundle = match assets {
        Some(a) => a,
        None => {
            empty = create_empty_lol_chart_assets();
            &empty
        }
    };
    let embed = format_lol_series_stats_embed(series, game_number);

    let target_games: Vec<i64> = match game_number {
        Some(num) => series
            .games
            .iter()
            .filter(|g| g.game_number == num)
            .map(|g| g.game_number)
            .collect(),
        None => series.games.iter().take(5).map(|g| g.game_number).collect(),
    };

    let mut files = Vec::new();
    for num in target_games {
        let svg = build_lol_game_data_chart_svg(series, num, bundle)
            .map_err(|msg| -> BoxError { msg.into() })?;
        let png = renderer.render_svg(&svg).await?;
        files.push(
            Attachment::new(format!("lol-game-{num}.png"), png).with_content_type("image/png"),
        );
    }

    // Strict rule: Series MVP card is ONLY generated after the whole BO3/BO5 series ends.
    if series.completed && game_number.is_none() {
        if let Some(mvp_svg) = build_lol_series_mvp_card_svg(series, bundle) {
            let mvp_png = renderer.render_svg(&mvp_svg).await?;
            files.push(
                Attachment::new("lol-series-mvp.png", mvp_png).with_content_type("image/png"),
            );
        }
    }

    Ok(RevealPayload {
        content: None,
        embeds: vec![embed],
        files,
    })
}

pub async fn handle_lol_reveal_button(
    interaction: &dyn RevealInteraction,
    deps: &LolRevealDeps<'_>,
) {
    let Some(raw_match_id) = interaction
        .custom_id()
        .strip_prefix(LOL_REVEAL_BUTTON_PREFIX)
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
        Some(format!("lol:{match_id}"))
    };

    let result = deps
        .cache
        .load_reveal(cache_key.as_deref(), || async {
            let tracked = deps
                .match_repo
                .and_then(|repo| repo.get_by_external_match_id(LeagueCode::Lol, match_id).ok())
                .flatten();
            let opts = FetchLolSeriesOptions {
                match_id: match_id.to_owned(),
                team_a_id: tracked.as_ref().map(|m| m.home_team_id.clone()),
                team_b_id: tracked.as_ref().map(|m| m.away_team_id.clone()),
                scheduled_start_utc: tracked.as_ref().map(|m| m.scheduled_start_utc.clone()),
                riot_api_key: deps.riot_api_key.map(ToOwned::to_owned),
                fetcher: None,
                leaguepedia_pacing_ms: 1550,
                for_living_card: false,
                game_number: None,
            };
            let series = match &deps.summary_fetcher {
                Some(fetcher) => fetcher(opts).await?,
                None => fetch_lol_series_summary(&opts).await,
            };
            if series.games.is_empty() {
                return Ok((
                    RevealPayload {
                        content: Some(
                            "Detailed per-game stats have not been published yet for this series. Try again after Game 1 finishes."
                                .to_owned(),
                        ),
                        embeds: vec![format_lol_series_stats_embed(&series, None)],
                        files: Vec::new(),
                    },
                    false,
                ));
            }
            let asset_opts = LoadLolChartAssetsOptions {
                game_number: None,
                include_mvp: series.completed,
                offline: false,
            };
            let assets = match &deps.assets_loader {
                Some(loader) => loader(series.clone(), asset_opts).await,
                None => load_lol_chart_assets(&series, &asset_opts).await,
            };
            let payload =
                build_lol_reveal_payload(&series, None, Some(&assets), deps.renderer).await?;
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
                "Failed building LoL reveal view"
            );
            let _ = interaction
                .edit_reply(RevealPayload {
                    content: Some(
                        "Could not load LoL match stats and graphs right now. Please try again in a moment."
                            .to_owned(),
                    ),
                    ..RevealPayload::default()
                })
                .await;
        }
    }
}
