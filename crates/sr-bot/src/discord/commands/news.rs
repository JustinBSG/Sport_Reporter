//! `/news` slash command handler matching `src/discord/commands/news.ts`.

use std::sync::Arc;
use std::time::Instant;

use sr_core::domain::{BoxError, BoxFuture, LeagueCode, LEAGUE_CODES};
use sr_core::embed::{Embed, EmbedBuilder, EmbedField, NEUTRAL_EMBED_COLOR};
use sr_core::league_branding::league_branding;
use tracing::info;
use twilight_model::application::command::Command;

use crate::discord::commands::{league_choices, parse_league_code, CommandReply, SlashInteraction};
use crate::discord::convert::{slash_command, string_opt, subcommand_opt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewsCheckKind {
    Trades,
    Digest,
}

impl NewsCheckKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trades => "trades",
            Self::Digest => "digest",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewsCheckLeagueOutcome {
    pub league: LeagueCode,
    pub tracked_teams: usize,
    pub sent: bool,
    pub channel_id: Option<String>,
    pub item_count: usize,
    pub error: Option<String>,
}

pub type NewsCheckExecutor = Arc<
    dyn Fn(
            String,
            NewsCheckKind,
            Vec<LeagueCode>,
        ) -> BoxFuture<'static, Vec<NewsCheckLeagueOutcome>>
        + Send
        + Sync,
>;

pub struct NewsCommandDeps {
    pub execute_news_check: Option<NewsCheckExecutor>,
}

pub fn news_command_data() -> Command {
    let choices = league_choices();
    slash_command(
        "news",
        "Manually trigger confirmed trade/signing watches or team news digests",
        vec![
            subcommand_opt(
                "trades",
                "Trigger confirmed trading, signing, transfer, and roster watch",
                vec![string_opt(
                    "league",
                    "Optional league filter (defaults to all leagues)",
                    false,
                    false,
                    Some(choices.clone()),
                )],
            ),
            subcommand_opt(
                "digest",
                "Trigger team news digest check",
                vec![string_opt(
                    "league",
                    "Optional league filter (defaults to all leagues)",
                    false,
                    false,
                    Some(choices),
                )],
            ),
        ],
    )
}

pub fn build_news_check_summary_embed(
    kind: NewsCheckKind,
    requested_league: Option<LeagueCode>,
    actor_name: &str,
    outcomes: &[NewsCheckLeagueOutcome],
    duration_ms: u128,
) -> Embed {
    let kind_title = match kind {
        NewsCheckKind::Trades => {
            if requested_league.is_some() {
                "Confirmed Trades & Signings"
            } else {
                "Confirmed Trades, Transfers & Roster Moves"
            }
        }
        NewsCheckKind::Digest => "Team News Digest",
    };
    let title = match requested_league {
        Some(code) => format!("[{}] Manual Check — {kind_title}", code.label()),
        None => format!("Manual Check — {kind_title}"),
    };
    let color = match requested_league {
        Some(code) => league_branding(code).color,
        None => NEUTRAL_EMBED_COLOR,
    };

    let mut lines = Vec::with_capacity(outcomes.len());
    let mut sent_leagues = 0usize;
    let mut total_items = 0usize;
    let mut failed_leagues = 0usize;

    for outcome in outcomes {
        let label = outcome.league.label();
        if let Some(err) = &outcome.error {
            failed_leagues += 1;
            let trunc: String = err.chars().take(160).collect();
            lines.push(format!("❌ **{label}** — Failed: {trunc}"));
        } else if outcome.sent {
            sent_leagues += 1;
            total_items += outcome.item_count;
            let ch = outcome.channel_id.as_deref().unwrap_or("");
            lines.push(format!(
                "✅ **{label}** — Sent **{}** new item(s) to <#{ch}>",
                outcome.item_count
            ));
        } else if outcome.tracked_teams == 0 {
            lines.push(format!(
                "⏭️ **{label}** — Skipped (no tracked teams in this league)"
            ));
        } else if outcome.channel_id.is_none() {
            lines.push(format!(
                "⚠️ **{label}** — Skipped (no target news channel configured; run `/channel news`)"
            ));
        } else {
            lines.push(format!(
                "ℹ️ **{label}** — Checked ({} tracked team(s)); no new items in report window",
                outcome.tracked_teams
            ));
        }
    }

    let mut parts = vec![
        format!("Triggered by **{actor_name}**"),
        format!("Sent **{total_items}** item(s) across **{sent_leagues}** league(s)"),
    ];
    if failed_leagues > 0 {
        parts.push(format!("**{failed_leagues}** failed"));
    }
    parts.push(format!("{duration_ms} ms"));

    let value_raw = if lines.is_empty() {
        "No leagues checked.".to_owned()
    } else {
        lines.join("\n")
    };
    let value: String = value_raw.chars().take(1024).collect();

    EmbedBuilder::new()
        .color(color)
        .title(title)
        .description(parts.join(" • "))
        .fields([EmbedField::new("Results", value)])
        .build()
}

pub async fn handle_news_command(
    interaction: &dyn SlashInteraction,
    deps: &NewsCommandDeps,
) -> Result<(), BoxError> {
    let Some(guild_id) = interaction.guild_id() else {
        return interaction
            .reply(CommandReply::ephemeral_content(
                "This command can only be used inside a Discord server.",
            ))
            .await;
    };
    let Some(executor) = &deps.execute_news_check else {
        return interaction
            .reply(CommandReply::ephemeral_content(
                "News check trigger is not available right now.",
            ))
            .await;
    };

    let kind = match interaction.subcommand().unwrap_or("") {
        "trades" => NewsCheckKind::Trades,
        "digest" => NewsCheckKind::Digest,
        other => {
            return interaction
                .reply(CommandReply::ephemeral_content(format!(
                    "Unsupported /news subcommand: {other}"
                )))
                .await;
        }
    };

    let requested_league = match interaction.get_string("league") {
        Some(raw) => match parse_league_code(raw) {
            Some(code) => Some(code),
            None => {
                let valid = LEAGUE_CODES.map(|c| c.as_str()).join(", ");
                return interaction
                    .reply(CommandReply::ephemeral_content(format!(
                        "Invalid league `{raw}`. Choose one of: {valid}."
                    )))
                    .await;
            }
        },
        None => None,
    };

    interaction.defer_ephemeral().await?;

    let target_leagues = match requested_league {
        Some(code) => vec![code],
        None => LEAGUE_CODES.to_vec(),
    };
    let started = Instant::now();
    let outcomes = executor(guild_id.to_owned(), kind, target_leagues).await;
    let duration_ms = started.elapsed().as_millis();

    let mut sent_leagues = 0usize;
    let mut total_items = 0usize;
    let mut failed_count = 0usize;
    for outcome in &outcomes {
        if outcome.error.is_some() {
            failed_count += 1;
        } else if outcome.sent {
            sent_leagues += 1;
            total_items += outcome.item_count;
        }
    }
    let status = if failed_count == 0 {
        "ok"
    } else if failed_count == outcomes.len() {
        "failed"
    } else {
        "partial_failure"
    };

    info!(
        operation = "manual_news_check",
        kind = kind.as_str(),
        league = requested_league.map(|c| c.as_str()).unwrap_or("all"),
        guild_id,
        user_id = interaction.user_id(),
        actor = interaction.username(),
        status,
        sent_leagues,
        total_items,
        failed_leagues = failed_count,
        duration_ms = duration_ms as u64,
        "Completed manual news check"
    );

    let embed = build_news_check_summary_embed(
        kind,
        requested_league,
        interaction.username(),
        &outcomes,
        duration_ms,
    );
    interaction
        .edit_reply(CommandReply::embeds(vec![embed]))
        .await
}
