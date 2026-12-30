//! `/epl` slash command handler matching `src/discord/commands/epl.ts`.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use sr_core::domain::{BoxError, BoxFuture, CanonicalMatch, LeagueCode, LeagueProvider};
use sr_core::embed::{EmbedBuilder, EmbedField};
use sr_core::league_branding::EPL_BRANDING;
use sr_db::SubscriptionRepository;
use sr_epl::{
    default_json_fetcher, fetch_epl_match_summary, fetch_epl_standings,
    fetch_espn_epl_scoreboard_by_date, EplMatchSummary, EplStandingRow, EplStandingsResult,
    EspnEplProvider,
};
use sr_render::SvgRenderer;
use twilight_model::application::command::Command;

use crate::discord::commands::sport::{
    find_latest_completed_match, show_schedule, truncate_code_block,
};
use crate::discord::commands::{CommandReply, SlashInteraction};
use crate::discord::convert::{slash_command, string_opt, subcommand_opt};
use crate::discord::interactions::epl_reveal::build_epl_reveal_payload;

const MAX_FIELD_LEN: usize = 1024;
const LAST_GAME_LOOKBACK_DAYS: i64 = 14;

pub type EplStandingsFetcher =
    Arc<dyn Fn() -> BoxFuture<'static, Result<EplStandingsResult, BoxError>> + Send + Sync>;
pub type EplScheduleFetcher =
    Arc<dyn Fn(u32) -> BoxFuture<'static, Result<Vec<CanonicalMatch>, BoxError>> + Send + Sync>;
pub type EplScoreboardDateFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<Vec<CanonicalMatch>, BoxError>> + Send + Sync>;
pub type EplSummaryFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<EplMatchSummary, BoxError>> + Send + Sync>;

pub fn epl_command_data() -> Command {
    slash_command(
        "epl",
        "On-demand English Premier League table, upcoming schedule, and match stats/graphs",
        vec![
            subcommand_opt(
                "standings",
                "View the current 20-team English Premier League table",
                vec![],
            ),
            subcommand_opt(
                "schedule",
                "View upcoming EPL matches (spoiler-free)",
                vec![string_opt(
                    "team",
                    "Optional EPL club filter",
                    false,
                    true,
                    None,
                )],
            ),
            subcommand_opt(
                "last",
                "View ephemeral match breakdown & 2 Premier League PNG graphics for a club’s latest match",
                vec![string_opt(
                    "team",
                    "EPL club name or abbreviation",
                    true,
                    true,
                    None,
                )],
            ),
        ],
    )
}

pub struct EplCommandDeps<'a> {
    pub sub_repo: &'a SubscriptionRepository,
    pub renderer: &'a dyn SvgRenderer,
    pub now: Option<DateTime<Utc>>,
    pub standings_fetcher: Option<EplStandingsFetcher>,
    pub schedule_fetcher: Option<EplScheduleFetcher>,
    pub scoreboard_date_fetcher: Option<EplScoreboardDateFetcher>,
    pub summary_fetcher: Option<EplSummaryFetcher>,
}

fn pad_right(text: &str, width: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() >= width {
        chars.into_iter().take(width).collect()
    } else {
        format!("{text}{}", " ".repeat(width - chars.len()))
    }
}

fn pad_left(text: &str, width: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() >= width {
        chars.into_iter().take(width).collect()
    } else {
        format!("{}{text}", " ".repeat(width - chars.len()))
    }
}

fn format_table_slice(rows: &[EplStandingRow]) -> String {
    let header = "#   Club           P  W-D-L     GD  PTS";
    let body: Vec<String> = rows
        .iter()
        .map(|r| {
            let rank = pad_left(&r.rank.to_string(), 2);
            let club = pad_right(&r.team_name, 14);
            let played = pad_left(&r.played.to_string(), 2);
            let wdl = pad_right(&format!("{}-{}-{}", r.wins, r.draws, r.losses), 8);
            let gd = pad_left(&r.goal_diff, 4);
            let pts = pad_left(&r.points.to_string(), 3);
            format!("{rank}. {club} {played}  {wdl} {gd}  {pts}")
        })
        .collect();
    let block = format!("```\n{header}\n{}\n```", body.join("\n"));
    truncate_code_block(block, MAX_FIELD_LEN)
}

pub async fn handle_epl_command(
    interaction: &dyn SlashInteraction,
    deps: &EplCommandDeps<'_>,
) -> Result<(), BoxError> {
    let subcommand = interaction.subcommand().unwrap_or("");
    let now = deps.now.unwrap_or_else(Utc::now);

    match subcommand {
        "standings" => {
            interaction.defer_ephemeral().await?;
            let standings = match &deps.standings_fetcher {
                Some(f) => f().await?,
                None => fetch_epl_standings(None).await?,
            };

            let mut fields = Vec::new();
            if standings.rows.is_empty() {
                fields.push(EmbedField::new(
                    "Table",
                    "No standings data currently available.",
                ));
            } else {
                let top_half = &standings.rows[..standings.rows.len().min(10)];
                fields.push(EmbedField::new(
                    "Positions 1–10",
                    format_table_slice(top_half),
                ));
                if standings.rows.len() > 10 {
                    let end = standings.rows.len().min(20);
                    fields.push(EmbedField::new(
                        "Positions 11–20",
                        format_table_slice(&standings.rows[10..end]),
                    ));
                }
            }

            let embed = EmbedBuilder::new()
                .color(EPL_BRANDING.color)
                .author(EPL_BRANDING.author_text)
                .title(format!(
                    "{} {} Standings",
                    EPL_BRANDING.emoji, standings.league_name
                ))
                .description(standings.season_label)
                .fields(fields)
                .timestamp(now.to_rfc3339())
                .build();

            interaction
                .edit_reply(CommandReply::embeds(vec![embed]))
                .await
        }
        "schedule" => {
            let schedule_fetcher = deps.schedule_fetcher.clone();
            show_schedule(
                LeagueCode::Epl,
                interaction,
                deps.sub_repo,
                now,
                || async move {
                    match schedule_fetcher {
                        Some(f) => f(14).await,
                        None => {
                            let provider =
                                EspnEplProvider::new(default_json_fetcher(), Arc::new(move || now));
                            provider.fetch_schedule(14).await
                        }
                    }
                },
            )
            .await
        }
        "last" => {
            let raw_team = interaction.get_string("team").unwrap_or("").to_owned();
            interaction.defer_ephemeral().await?;

            let Some(resolved) = deps
                .sub_repo
                .search_catalog(LeagueCode::Epl, &raw_team, 1)
                .ok()
                .and_then(|mut v| v.pop())
            else {
                return interaction
                    .edit_reply(CommandReply::content(format!(
                        "Could not match EPL club \"{raw_team}\". Pick a club from the EPL autocomplete list."
                    )))
                    .await;
            };

            let date_fetcher = deps.scoreboard_date_fetcher.clone();
            let last_match =
                find_latest_completed_match(
                    LAST_GAME_LOOKBACK_DAYS,
                    &resolved.external_team_id,
                    now,
                    move |date_key| match &date_fetcher {
                        Some(f) => f(date_key),
                        None => Box::pin(async move {
                            fetch_espn_epl_scoreboard_by_date(&date_key, None).await
                        }),
                    },
                )
                .await?;

            let Some(last) = last_match else {
                return interaction
                    .edit_reply(CommandReply::content(format!(
                        "No completed EPL match found for **{}** in the last {LAST_GAME_LOOKBACK_DAYS} days.",
                        resolved.display_name
                    )))
                    .await;
            };

            let summary = match &deps.summary_fetcher {
                Some(f) => f(last.external_match_id).await?,
                None => fetch_epl_match_summary(&last.external_match_id, None, None, false).await?,
            };
            let payload = build_epl_reveal_payload(&summary, deps.renderer).await?;

            interaction
                .edit_reply(CommandReply {
                    content: payload.content,
                    embeds: payload.embeds,
                    components: Vec::new(),
                    files: payload.files,
                    ephemeral: true,
                })
                .await
        }
        other => {
            interaction.defer_ephemeral().await?;
            interaction
                .edit_reply(CommandReply::content(format!(
                    "Unknown /epl subcommand: {other}"
                )))
                .await
        }
    }
}
