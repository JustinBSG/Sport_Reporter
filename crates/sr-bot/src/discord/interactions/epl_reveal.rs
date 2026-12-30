//! EPL reveal interaction handler matching `src/discord/interactions/eplReveal.ts`.

use std::sync::Arc;

use sr_core::domain::{BoxError, BoxFuture};
use sr_core::embed::{ActionRow, Attachment};
use sr_epl::{
    build_epl_match_overview_svg, build_epl_match_stats_svg, fetch_epl_match_summary,
    format_epl_match_stats_embed, EplMatchSummary,
};
use sr_render::SvgRenderer;
use tracing::error;

use crate::discord::interactions::reveal::{
    default_reveal_button, RevealCache, RevealInteraction, RevealPayload,
};

pub const EPL_REVEAL_BUTTON_PREFIX: &str = "epl_reveal:";

pub type EplSummaryFetcher = Arc<
    dyn Fn(String, String) -> BoxFuture<'static, Result<EplMatchSummary, BoxError>> + Send + Sync,
>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EplRevealTarget {
    pub competition_slug: String,
    pub event_id: String,
}

pub fn parse_epl_reveal_target(custom_id: &str) -> Option<EplRevealTarget> {
    let rest = custom_id.strip_prefix(EPL_REVEAL_BUTTON_PREFIX)?.trim();
    if rest.is_empty() {
        return None;
    }
    let parts: Vec<&str> = rest
        .split(':')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }
    if parts.len() >= 2 {
        Some(EplRevealTarget {
            competition_slug: parts[0].to_owned(),
            event_id: parts[1].to_owned(),
        })
    } else {
        Some(EplRevealTarget {
            competition_slug: "eng.1".to_owned(),
            event_id: parts[0].to_owned(),
        })
    }
}

pub fn build_epl_reveal_action_row(event_id: &str, competition_slug: Option<&str>) -> ActionRow {
    let slug = competition_slug.map(str::trim).unwrap_or("");
    let suffix = if !slug.is_empty() && slug != "eng.1" {
        format!("{slug}:{event_id}")
    } else {
        event_id.to_owned()
    };
    default_reveal_button(&format!("{EPL_REVEAL_BUTTON_PREFIX}{suffix}"))
}

pub struct EplRevealDeps<'a> {
    pub renderer: &'a dyn SvgRenderer,
    pub cache: &'a RevealCache,
    pub summary_fetcher: Option<EplSummaryFetcher>,
}

/// Builds the ephemeral EPL stats embed and renders 2 PNG graphics via `renderer`.
pub async fn build_epl_reveal_payload(
    summary: &EplMatchSummary,
    renderer: &dyn SvgRenderer,
) -> Result<RevealPayload, BoxError> {
    let embed = format_epl_match_stats_embed(summary);
    let overview_svg = build_epl_match_overview_svg(summary);
    let stats_svg = build_epl_match_stats_svg(summary);

    let overview_png = renderer.render_svg(&overview_svg).await?;
    let stats_png = renderer.render_svg(&stats_svg).await?;

    Ok(RevealPayload {
        content: None,
        embeds: vec![embed],
        files: vec![
            Attachment::new("epl-match-overview.png", overview_png).with_content_type("image/png"),
            Attachment::new("epl-match-stats.png", stats_png).with_content_type("image/png"),
        ],
    })
}

pub async fn handle_epl_reveal_button(
    interaction: &dyn RevealInteraction,
    deps: &EplRevealDeps<'_>,
) {
    let Some(target) = parse_epl_reveal_target(interaction.custom_id()) else {
        return;
    };

    let _ = interaction.defer_ephemeral().await;

    let cache_key = if deps.summary_fetcher.is_some() {
        None
    } else {
        Some(format!(
            "epl:{}:{}",
            target.competition_slug, target.event_id
        ))
    };

    let result = deps
        .cache
        .load_reveal(cache_key.as_deref(), || async {
            let summary = match &deps.summary_fetcher {
                Some(fetcher) => {
                    fetcher(target.event_id.clone(), target.competition_slug.clone()).await?
                }
                None => {
                    fetch_epl_match_summary(
                        &target.event_id,
                        Some(&target.competition_slug),
                        None,
                        false,
                    )
                    .await?
                }
            };
            let payload = build_epl_reveal_payload(&summary, deps.renderer).await?;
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
                event_id = %target.event_id,
                competition_slug = %target.competition_slug,
                user_id = interaction.user_id(),
                "Failed building EPL reveal view"
            );
            let _ = interaction
                .edit_reply(RevealPayload {
                    content: Some(
                        "Could not load match stats and graphs right now. Please try again in a moment."
                            .to_owned(),
                    ),
                    ..RevealPayload::default()
                })
                .await;
        }
    }
}
