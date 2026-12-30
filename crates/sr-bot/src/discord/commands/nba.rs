//! `/nba` slash command handler matching `src/discord/commands/nba.ts`.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use sr_core::domain::{BoxError, BoxFuture, CanonicalMatch, LeagueProvider};
use sr_core::embed::{EmbedBuilder, EmbedField};
use sr_core::http::default_http_client;
use sr_core::league_branding::NBA_BRANDING;
use sr_db::SubscriptionRepository;
use sr_nba::{
    fetch_espn_nba_scoreboard_by_date, fetch_nba_game_summary, fetch_nba_standings,
    EspnNbaProvider, NbaGameSummary, NbaStandingRow, NbaStandingsResult,
};
use sr_render::SvgRenderer;
use twilight_model::application::command::Command;

use crate::discord::commands::sport::{
    find_latest_completed_match, show_schedule, truncate_code_block,
};
use crate::discord::commands::{CommandReply, SlashInteraction};
use crate::discord::convert::{slash_command, string_choice, string_opt, subcommand_opt};
use crate::discord::interactions::nba_reveal::build_nba_reveal_payload;

const MAX_FIELD_LEN: usize = 1024;
const LAST_GAME_LOOKBACK_DAYS: i64 = 10;

pub type NbaStandingsFetcher =
    Arc<dyn Fn() -> BoxFuture<'static, Result<NbaStandingsResult, BoxError>> + Send + Sync>;
pub type NbaScheduleFetcher =
    Arc<dyn Fn(u32) -> BoxFuture<'static, Result<Vec<CanonicalMatch>, BoxError>> + Send + Sync>;
pub type NbaScoreboardDateFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<Vec<CanonicalMatch>, BoxError>> + Send + Sync>;
pub type NbaSummaryFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<NbaGameSummary, BoxError>> + Send + Sync>;

pub fn nba_command_data() -> Command {
    slash_command(
        "nba",
        "On-demand NBA standings, upcoming schedule, and box score / graph breakdowns",
        vec![
            subcommand_opt(
                "standings",
                "View current NBA conference standings",
                vec![string_opt(
                    "conference",
                    "Conference filter (default: both conferences)",
                    false,
                    false,
                    Some(vec![
                        string_choice("Both Conferences", "all"),
                        string_choice("Eastern Conference", "east"),
                        string_choice("Western Conference", "west"),
                    ]),
                )],
            ),
            subcommand_opt(
                "schedule",
                "View upcoming NBA games (spoiler-free)",
                vec![string_opt(
                    "team",
                    "Optional NBA team filter",
                    false,
                    true,
                    None,
                )],
            ),
            subcommand_opt(
                "last",
                "View ephemeral Box Score & 3 PNG graphs for a team’s latest final game",
                vec![
                    string_opt("team", "NBA team name or abbreviation", true, true, None),
                    string_opt(
                        "player",
                        "Optional player name filter for shot chart & highlight row",
                        false,
                        false,
                        None,
                    ),
                ],
            ),
        ],
    )
}

pub struct NbaCommandDeps<'a> {
    pub sub_repo: &'a SubscriptionRepository,
    pub renderer: &'a dyn SvgRenderer,
    pub now: Option<DateTime<Utc>>,
    pub standings_fetcher: Option<NbaStandingsFetcher>,
    pub schedule_fetcher: Option<NbaScheduleFetcher>,
    pub scoreboard_date_fetcher: Option<NbaScoreboardDateFetcher>,
    pub summary_fetcher: Option<NbaSummaryFetcher>,
}

fn format_conference_table(rows: &[NbaStandingRow]) -> String {
    let header = "#   Team W-L    WIN%    GB  STK  L10";
    let body: Vec<String> = rows
        .iter()
        .take(15)
        .map(|r| {
            let wl = format!("{}-{}", r.wins, r.losses);
            format!(
                "{:>2}. {:<4} {:<6} {:<5} {:>4}  {:<3}  {}",
                r.seed, r.abbreviation, wl, r.win_pct, r.games_behind, r.streak, r.last_ten
            )
        })
        .collect();
    let block = format!("```\n{header}\n{}\n```", body.join("\n"));
    truncate_code_block(block, MAX_FIELD_LEN)
}

pub async fn handle_nba_command(
    interaction: &dyn SlashInteraction,
    deps: &NbaCommandDeps<'_>,
) -> Result<(), BoxError> {
    let subcommand = interaction.subcommand().unwrap_or("");
    let now = deps.now.unwrap_or_else(Utc::now);

    match subcommand {
        "standings" => {
            let conference = interaction
                .get_string("conference")
                .unwrap_or("all")
                .to_owned();
            interaction.defer_ephemeral().await?;

            let standings = match &deps.standings_fetcher {
                Some(f) => f().await?,
                None => fetch_nba_standings(default_http_client()).await?,
            };

            let mut fields = Vec::new();
            if conference == "east" || conference == "all" {
                fields.push(EmbedField::new(
                    "Eastern Conference",
                    if standings.east.is_empty() {
                        "No standings data available.".to_owned()
                    } else {
                        format_conference_table(&standings.east)
                    },
                ));
            }
            if conference == "west" || conference == "all" {
                fields.push(EmbedField::new(
                    "Western Conference",
                    if standings.west.is_empty() {
                        "No standings data available.".to_owned()
                    } else {
                        format_conference_table(&standings.west)
                    },
                ));
            }

            let embed = EmbedBuilder::new()
                .color(NBA_BRANDING.color)
                .author(NBA_BRANDING.author_text)
                .title(format!("{} NBA Conference Standings", NBA_BRANDING.emoji))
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
                sr_core::domain::LeagueCode::Nba,
                interaction,
                deps.sub_repo,
                now,
                || async move {
                    match schedule_fetcher {
                        Some(f) => f(7).await,
                        None => {
                            let provider = EspnNbaProvider::default();
                            provider.fetch_schedule(7).await
                        }
                    }
                },
            )
            .await
        }
        "last" => {
            let raw_team = interaction.get_string("team").unwrap_or("").to_owned();
            let player_filter = interaction
                .get_string("player")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            interaction.defer_ephemeral().await?;

            let Some(resolved) = deps
                .sub_repo
                .search_catalog(sr_core::domain::LeagueCode::Nba, &raw_team, 1)
                .ok()
                .and_then(|mut v| v.pop())
            else {
                return interaction
                    .edit_reply(CommandReply::content(format!(
                        "Could not match NBA team \"{raw_team}\". Pick a team from the NBA autocomplete list."
                    )))
                    .await;
            };

            let date_fetcher = deps.scoreboard_date_fetcher.clone();
            let last_match = find_latest_completed_match(
                LAST_GAME_LOOKBACK_DAYS,
                &resolved.external_team_id,
                now,
                move |date_key| match &date_fetcher {
                    Some(f) => f(date_key),
                    None => Box::pin(async move {
                        fetch_espn_nba_scoreboard_by_date(&date_key, default_http_client()).await
                    }),
                },
            )
            .await?;

            let Some(last) = last_match else {
                return interaction
                    .edit_reply(CommandReply::content(format!(
                        "No completed NBA game found for **{}** in the last {LAST_GAME_LOOKBACK_DAYS} days.",
                        resolved.display_name
                    )))
                    .await;
            };

            let summary = match &deps.summary_fetcher {
                Some(f) => f(last.external_match_id).await?,
                None => {
                    fetch_nba_game_summary(&last.external_match_id, default_http_client(), false)
                        .await?
                }
            };
            let payload =
                build_nba_reveal_payload(&summary, player_filter.as_deref(), deps.renderer).await?;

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
                    "Unknown /nba subcommand: {other}"
                )))
                .await
        }
    }
}
