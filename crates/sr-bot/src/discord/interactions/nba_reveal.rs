//! NBA reveal interaction handler matching `src/discord/interactions/nbaReveal.ts`.

use std::sync::Arc;

use sr_core::domain::{BoxError, BoxFuture};
use sr_core::embed::{ActionRow, Attachment};
use sr_core::http::default_http_client;
use sr_nba::{
    build_nba_comparison_chart_svg, build_nba_lead_chart_svg, build_nba_shot_chart_svg,
    fetch_nba_game_summary, format_nba_box_score_embed, NbaGameSummary,
};
use sr_render::SvgRenderer;
use tracing::error;

use crate::discord::interactions::reveal::{
    reveal_button, RevealCache, RevealInteraction, RevealPayload,
};

pub const NBA_REVEAL_BUTTON_PREFIX: &str = "nba_reveal:";

pub type NbaSummaryFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<NbaGameSummary, BoxError>> + Send + Sync>;

pub fn build_nba_reveal_action_row(event_id: &str) -> ActionRow {
    reveal_button(
        &format!("{NBA_REVEAL_BUTTON_PREFIX}{event_id}"),
        "Reveal Box Score & Graphs",
    )
}

pub struct NbaRevealDeps<'a> {
    pub renderer: &'a dyn SvgRenderer,
    pub cache: &'a RevealCache,
    pub summary_fetcher: Option<NbaSummaryFetcher>,
}

/// Builds the ephemeral NBA Box Score embed and renders 3 PNG charts via `renderer`.
pub async fn build_nba_reveal_payload(
    summary: &NbaGameSummary,
    player_filter: Option<&str>,
    renderer: &dyn SvgRenderer,
) -> Result<RevealPayload, BoxError> {
    let embed = format_nba_box_score_embed(summary, player_filter).build();
    let shot_svg = build_nba_shot_chart_svg(summary, player_filter);
    let lead_svg = build_nba_lead_chart_svg(summary);
    let cmp_svg = build_nba_comparison_chart_svg(summary);

    let shot_png = renderer.render_svg(&shot_svg).await?;
    let lead_png = renderer.render_svg(&lead_svg).await?;
    let cmp_png = renderer.render_svg(&cmp_svg).await?;

    Ok(RevealPayload {
        content: None,
        embeds: vec![embed],
        files: vec![
            Attachment::new("nba-shot-chart.png", shot_png).with_content_type("image/png"),
            Attachment::new("nba-lead-chart.png", lead_png).with_content_type("image/png"),
            Attachment::new("nba-comparison-chart.png", cmp_png).with_content_type("image/png"),
        ],
    })
}

pub async fn handle_nba_reveal_button(
    interaction: &dyn RevealInteraction,
    deps: &NbaRevealDeps<'_>,
) {
    let Some(raw_event_id) = interaction
        .custom_id()
        .strip_prefix(NBA_REVEAL_BUTTON_PREFIX)
    else {
        return;
    };
    let event_id = raw_event_id.trim();

    let _ = interaction.defer_ephemeral().await;

    if event_id.is_empty() {
        let _ = interaction
            .edit_reply(RevealPayload {
                content: Some("Missing game identifier for this Reveal button.".to_owned()),
                ..RevealPayload::default()
            })
            .await;
        return;
    }

    let cache_key = if deps.summary_fetcher.is_some() {
        None
    } else {
        Some(format!("nba:{event_id}"))
    };

    let result = deps
        .cache
        .load_reveal(cache_key.as_deref(), || async {
            let summary = match &deps.summary_fetcher {
                Some(fetcher) => fetcher(event_id.to_owned()).await?,
                None => fetch_nba_game_summary(event_id, default_http_client(), false).await?,
            };
            let payload = build_nba_reveal_payload(&summary, None, deps.renderer).await?;
            Ok((payload, summary.completed))
        })
        .await;

    match result {
        Ok(payload) => {
            let _ = interaction.edit_reply(payload).await;
        }
        Err(err) => {
            error!(
                err = %err,
                event_id,
                user_id = interaction.user_id(),
                "Failed building NBA reveal view"
            );
            let _ = interaction
                .edit_reply(RevealPayload {
                    content: Some(
                        "Could not load box score and graphs right now. Please try again in a moment."
                            .to_owned(),
                    ),
                    ..RevealPayload::default()
                })
                .await;
        }
    }
}
