//! `/lol` slash command handler matching `src/discord/commands/lol.ts`.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, LeagueCode, LeagueProvider, MatchStatus,
};
use sr_core::embed::{EmbedBuilder, EmbedField};
use sr_core::league_branding::LOL_BRANDING;
use sr_core::xml::parse_date_ms;
use sr_db::SubscriptionRepository;
use sr_lol::{
    fetch_lol_series_summary, fetch_lol_standings, load_lol_chart_assets, FetchLolSeriesOptions,
    FetchLolStandingsOptions, LoadLolChartAssetsOptions, LolChartAssetBundle, LolRiotProvider,
    LolRiotProviderOptions, LolSeriesSummary, LolStandingRow, LolStandingsResult,
};
use sr_render::SvgRenderer;
use twilight_model::application::command::Command;

use crate::discord::commands::sport::{show_schedule, truncate_chars, truncate_code_block};
use crate::discord::commands::{CommandReply, SlashInteraction};
use crate::discord::convert::{
    integer_opt, slash_command, string_choice, string_opt, subcommand_opt,
};
use crate::discord::interactions::lol_reveal::build_lol_reveal_payload;

const MAX_FIELD_LEN: usize = 1024;

pub type LolStandingsFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<LolStandingsResult, BoxError>> + Send + Sync>;
pub type LolScheduleFetcher =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<CanonicalMatch>, BoxError>> + Send + Sync>;
pub type LolSeriesSummaryFetcher = Arc<
    dyn Fn(FetchLolSeriesOptions) -> BoxFuture<'static, Result<LolSeriesSummary, BoxError>>
        + Send
        + Sync,
>;
pub type LolAssetsLoader = Arc<
    dyn Fn(LolSeriesSummary, LoadLolChartAssetsOptions) -> BoxFuture<'static, LolChartAssetBundle>
        + Send
        + Sync,
>;

pub fn lol_command_data() -> Command {
    slash_command(
        "lol",
        "On-demand LoL Esports standings, upcoming schedule, and per-game/MVP graphs",
        vec![
            subcommand_opt(
                "standings",
                "View current LoL regional split standings",
                vec![string_opt(
                    "league",
                    "LoL league region (default: LCK)",
                    false,
                    false,
                    Some(vec![
                        string_choice("LCK (Korea)", "lck"),
                        string_choice("LPL (China)", "lpl"),
                        string_choice("LEC (EMEA)", "lec"),
                        string_choice("LCS (North America)", "lcs"),
                    ]),
                )],
            ),
            subcommand_opt(
                "schedule",
                "View upcoming LoL Esports matches (spoiler-free)",
                vec![string_opt(
                    "team",
                    "Optional LoL team filter",
                    false,
                    true,
                    None,
                )],
            ),
            subcommand_opt(
                "last",
                "View ephemeral per-game data graphics & Series MVP for a team’s latest final series",
                vec![
                    string_opt("team", "LoL team name or abbreviation", true, true, None),
                    integer_opt(
                        "game",
                        "Optional map number (1-5) to view only that game graphic",
                        false,
                        1,
                        5,
                    ),
                ],
            ),
        ],
    )
}

pub struct LolCommandDeps<'a> {
    pub sub_repo: &'a SubscriptionRepository,
    pub renderer: &'a dyn SvgRenderer,
    pub riot_api_key: Option<&'a str>,
    pub now: Option<DateTime<Utc>>,
    pub standings_fetcher: Option<LolStandingsFetcher>,
    pub schedule_fetcher: Option<LolScheduleFetcher>,
    pub series_summary_fetcher: Option<LolSeriesSummaryFetcher>,
    pub assets_loader: Option<LolAssetsLoader>,
}

fn format_standings_table(rows: &[LolStandingRow]) -> String {
    let header = "#   Team  Name                  W-L    WIN%";
    let body: Vec<String> = rows
        .iter()
        .take(16)
        .map(|r| {
            let name = truncate_chars(&r.team_name, 20);
            let wl = format!("{}-{}", r.wins, r.losses);
            format!(
                "{:>2}. {:<5} {:<20}  {:<6} {}",
                r.rank, r.team_code, name, wl, r.win_pct
            )
        })
        .collect();
    let block = format!("```\n{header}\n{}\n```", body.join("\n"));
    truncate_code_block(block, MAX_FIELD_LEN)
}

pub async fn handle_lol_command(
    interaction: &dyn SlashInteraction,
    deps: &LolCommandDeps<'_>,
) -> Result<(), BoxError> {
    let subcommand = interaction.subcommand().unwrap_or("");
    let now = deps.now.unwrap_or_else(Utc::now);
    let api_key = deps.riot_api_key.map(ToOwned::to_owned);

    match subcommand {
        "standings" => {
            let league_slug = interaction.get_string("league").unwrap_or("lck").to_owned();
            interaction.defer_ephemeral().await?;

            let standings = match &deps.standings_fetcher {
                Some(f) => f(league_slug).await?,
                None => {
                    fetch_lol_standings(
                        &league_slug,
                        &FetchLolStandingsOptions {
                            api_key,
                            fetcher: None,
                        },
                    )
                    .await?
                }
            };

            let embed = EmbedBuilder::new()
                .color(LOL_BRANDING.color)
                .author(LOL_BRANDING.author_text)
                .title(format!(
                    "{} {} Standings",
                    LOL_BRANDING.emoji, standings.league_name
                ))
                .description(format!("Split: `{}`", standings.tournament_slug))
                .fields([EmbedField::new(
                    "Rankings",
                    if standings.rows.is_empty() {
                        "No standings data currently available for this split.".to_owned()
                    } else {
                        format_standings_table(&standings.rows)
                    },
                )])
                .timestamp(now.to_rfc3339())
                .build();

            interaction
                .edit_reply(CommandReply::embeds(vec![embed]))
                .await
        }
        "schedule" => {
            let schedule_fetcher = deps.schedule_fetcher.clone();
            show_schedule(
                LeagueCode::Lol,
                interaction,
                deps.sub_repo,
                now,
                || async move {
                    match schedule_fetcher {
                        Some(f) => f().await,
                        None => {
                            let provider = LolRiotProvider::new(LolRiotProviderOptions {
                                api_key,
                                ..LolRiotProviderOptions::default()
                            });
                            provider.fetch_schedule(14).await
                        }
                    }
                },
            )
            .await
        }
        "last" => {
            let raw_team = interaction.get_string("team").unwrap_or("").to_owned();
            let game_number = interaction.get_integer("game");
            interaction.defer_ephemeral().await?;

            let Some(resolved) = deps
                .sub_repo
                .search_catalog(LeagueCode::Lol, &raw_team, 1)
                .ok()
                .and_then(|mut v| v.pop())
            else {
                return interaction
                    .edit_reply(CommandReply::content(format!(
                        "Could not match LoL team \"{raw_team}\". Pick a team from the LoL autocomplete list."
                    )))
                    .await;
            };

            let all_matches = match &deps.schedule_fetcher {
                Some(f) => f().await?,
                None => {
                    let provider = LolRiotProvider::new(LolRiotProviderOptions {
                        api_key: api_key.clone(),
                        ..LolRiotProviderOptions::default()
                    });
                    provider.fetch_schedule(30).await?
                }
            };

            let latest_final = all_matches
                .into_iter()
                .filter(|m| {
                    m.status == MatchStatus::Final
                        && (m.home_team_id == resolved.external_team_id
                            || m.away_team_id == resolved.external_team_id)
                })
                .max_by_key(|m| parse_date_ms(&m.scheduled_start_utc).unwrap_or(i64::MIN));

            let Some(latest) = latest_final else {
                return interaction
                    .edit_reply(CommandReply::content(format!(
                        "No completed LoL Esports series found for **{}** in current feeds.",
                        resolved.display_name
                    )))
                    .await;
            };

            let opts = FetchLolSeriesOptions {
                match_id: latest.external_match_id,
                team_a_id: Some(latest.home_team_id),
                team_b_id: Some(latest.away_team_id),
                scheduled_start_utc: Some(latest.scheduled_start_utc),
                riot_api_key: api_key,
                fetcher: None,
                leaguepedia_pacing_ms: 1550,
                for_living_card: false,
                game_number,
            };
            let series = match &deps.series_summary_fetcher {
                Some(f) => f(opts).await?,
                None => fetch_lol_series_summary(&opts).await,
            };

            if series.games.is_empty() {
                return interaction
                    .edit_reply(CommandReply::content(format!(
                        "Found **{} vs {}**, but detailed per-game stats have not been published yet.",
                        latest.home_name, latest.away_name
                    )))
                    .await;
            }

            let asset_opts = LoadLolChartAssetsOptions {
                game_number,
                include_mvp: series.completed && game_number.is_none(),
                offline: false,
            };
            let assets = match &deps.assets_loader {
                Some(loader) => loader(series.clone(), asset_opts).await,
                None => load_lol_chart_assets(&series, &asset_opts).await,
            };
            let payload =
                build_lol_reveal_payload(&series, game_number, Some(&assets), deps.renderer)
                    .await?;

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
                    "Unknown /lol subcommand: {other}"
                )))
                .await
        }
    }
}
