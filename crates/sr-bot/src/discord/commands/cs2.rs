//! `/cs2` slash command handler matching `src/discord/commands/cs2.ts`.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, LeagueCode, LeagueProvider, MatchStatus,
};
use sr_core::embed::EmbedBuilder;
use sr_core::http::{fetch_text, FetchOptions};
use sr_core::league_branding::CS2_BRANDING;
use sr_core::xml::parse_date_ms;
use sr_cs2::{
    create_empty_cs2_chart_assets, fetch_cs2_series_summary, fetch_cs2_standings,
    load_cs2_chart_assets, parse_dust2_match_list_html, Cs2ChartAssetBundle, Cs2HybridProvider,
    Cs2HybridProviderOptions, Cs2MatchOverrides, Cs2SeriesSummary, Cs2StandingsRegion,
    Cs2StandingsResult, Cs2StandingsRow, Dust2ListMode, Dust2Provider, Dust2ProviderOptions,
    FetchCs2SeriesOptions, FetchCs2StandingsOptions, LiquipediaCs2Provider,
    LiquipediaCs2ProviderOptions,
};
use sr_db::SubscriptionRepository;
use sr_render::SvgRenderer;
use tracing::error;
use twilight_model::application::command::Command;

use crate::discord::commands::sport::{show_schedule, truncate_chars, truncate_code_block};
use crate::discord::commands::{CommandReply, SlashInteraction};
use crate::discord::convert::{
    integer_opt, slash_command, string_choice, string_opt, subcommand_opt,
};
use crate::discord::interactions::cs2_reveal::build_cs2_reveal_payload;

const MAX_FIELD_LEN: usize = 1024;
const DUST2_USER_AGENT: &str =
    "SportReporterBot/2.4 (+https://github.com/JustinBSG/Sport_Reporter)";

pub type Cs2StandingsFetcher = Arc<
    dyn Fn(Cs2StandingsRegion) -> BoxFuture<'static, Result<Cs2StandingsResult, BoxError>>
        + Send
        + Sync,
>;
pub type Cs2ScheduleFetcher =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<CanonicalMatch>, BoxError>> + Send + Sync>;
pub type Cs2SeriesSummaryFetcher = Arc<
    dyn Fn(String, Cs2MatchOverrides) -> BoxFuture<'static, Result<Cs2SeriesSummary, BoxError>>
        + Send
        + Sync,
>;
pub type Cs2AssetsLoader =
    Arc<dyn Fn(Cs2SeriesSummary, bool) -> BoxFuture<'static, Cs2ChartAssetBundle> + Send + Sync>;

fn parse_cs2_region(raw: &str) -> Cs2StandingsRegion {
    match raw {
        "europe" => Cs2StandingsRegion::Europe,
        "americas" => Cs2StandingsRegion::Americas,
        "asia" => Cs2StandingsRegion::Asia,
        _ => Cs2StandingsRegion::Global,
    }
}

pub fn cs2_command_data() -> Command {
    slash_command(
        "cs2",
        "On-demand CS2 Esports Valve VRS standings, upcoming schedule, and per-map/MVP graphs",
        vec![
            subcommand_opt(
                "standings",
                "View official Valve Regional Standings (VRS)",
                vec![string_opt(
                    "region",
                    "VRS region (default: Global)",
                    false,
                    false,
                    Some(vec![
                        string_choice("Global (VRS)", "global"),
                        string_choice("Europe (VRS)", "europe"),
                        string_choice("Americas (VRS)", "americas"),
                        string_choice("Asia (VRS)", "asia"),
                    ]),
                )],
            ),
            subcommand_opt(
                "schedule",
                "View upcoming CS2 Esports matches (spoiler-free)",
                vec![string_opt(
                    "team",
                    "Optional CS2 team filter",
                    false,
                    true,
                    None,
                )],
            ),
            subcommand_opt(
                "last",
                "View ephemeral per-map graphics & Series MVP for a team’s latest final series",
                vec![
                    string_opt("team", "CS2 team name or abbreviation", true, true, None),
                    integer_opt(
                        "map",
                        "Optional map number (1-5) to view only that map graphic",
                        false,
                        1,
                        5,
                    ),
                ],
            ),
        ],
    )
}

pub struct Cs2CommandDeps<'a> {
    pub sub_repo: &'a SubscriptionRepository,
    pub renderer: &'a dyn SvgRenderer,
    pub now: Option<DateTime<Utc>>,
    pub standings_fetcher: Option<Cs2StandingsFetcher>,
    pub schedule_fetcher: Option<Cs2ScheduleFetcher>,
    pub results_fetcher: Option<Cs2ScheduleFetcher>,
    pub series_summary_fetcher: Option<Cs2SeriesSummaryFetcher>,
    pub assets_loader: Option<Cs2AssetsLoader>,
}

fn format_standings_table(rows: &[Cs2StandingsRow]) -> String {
    let header = "#   Code  Team                  PTS";
    let body: Vec<String> = rows
        .iter()
        .take(20)
        .map(|r| {
            let name = truncate_chars(&r.team_name, 20);
            format!(
                "{:>2}. {:<5} {:<20} {:>4}",
                r.rank, r.team_code, name, r.points
            )
        })
        .collect();
    let block = format!("```\n{header}\n{}\n```", body.join("\n"));
    truncate_code_block(block, MAX_FIELD_LEN)
}

pub async fn handle_cs2_command(
    interaction: &dyn SlashInteraction,
    deps: &Cs2CommandDeps<'_>,
) -> Result<(), BoxError> {
    let sub = interaction.subcommand().unwrap_or("");
    let now = deps.now.unwrap_or_else(Utc::now);

    match sub {
        "standings" => {
            let region = parse_cs2_region(interaction.get_string("region").unwrap_or("global"));
            interaction.defer_ephemeral().await?;

            let res = match &deps.standings_fetcher {
                Some(f) => f(region).await,
                None => {
                    fetch_cs2_standings(
                        region,
                        FetchCs2StandingsOptions {
                            client: None,
                            now: Some(now),
                        },
                    )
                    .await
                }
            };
            match res {
                Ok(result) => {
                    let desc = if result.rows.is_empty() {
                        "No VRS standings rows are available right now.".to_owned()
                    } else {
                        format_standings_table(&result.rows)
                    };
                    let embed = EmbedBuilder::new()
                        .color(CS2_BRANDING.color)
                        .author(CS2_BRANDING.author_text)
                        .title(format!(
                            "{} CS2 Valve Regional Standings — {}",
                            CS2_BRANDING.emoji,
                            region.label()
                        ))
                        .description(desc)
                        .footer(format!("Valve VRS • As of {}", result.as_of_date))
                        .timestamp(now.to_rfc3339())
                        .build();
                    interaction
                        .edit_reply(CommandReply::embeds(vec![embed]))
                        .await
                }
                Err(err) => {
                    error!(err = %err, region = region.as_str(), "Failed fetching CS2 Valve VRS standings");
                    interaction
                        .edit_reply(CommandReply::content(
                            "Could not load CS2 standings right now. Please try again shortly.",
                        ))
                        .await
                }
            }
        }
        "schedule" => {
            let schedule_fetcher = deps.schedule_fetcher.clone();
            show_schedule(
                LeagueCode::Cs2,
                interaction,
                deps.sub_repo,
                now,
                || async move {
                    match schedule_fetcher {
                        Some(f) => f().await,
                        None => {
                            let provider = Cs2HybridProvider::new(Cs2HybridProviderOptions::new(
                                Arc::new(Dust2Provider::new(Dust2ProviderOptions::default())),
                                Arc::new(LiquipediaCs2Provider::new(
                                    LiquipediaCs2ProviderOptions::default(),
                                )),
                            ));
                            provider.fetch_schedule(14).await
                        }
                    }
                },
            )
            .await
        }
        "last" => {
            let raw_team = interaction.get_string("team").unwrap_or("").to_owned();
            let map_number = interaction.get_integer("map").map(|v| v as u32);
            interaction.defer_ephemeral().await?;

            let Some(team) = deps
                .sub_repo
                .search_catalog(LeagueCode::Cs2, &raw_team, 1)
                .ok()
                .and_then(|mut v| v.pop())
            else {
                return interaction
                    .edit_reply(CommandReply::content(format!(
                        "Could not match CS2 team \"{raw_team}\". Use autocomplete or check team spelling."
                    )))
                    .await;
            };

            let candidates = if let Some(f) = &deps.results_fetcher {
                f().await?
            } else if let Some(f) = &deps.schedule_fetcher {
                f().await?
            } else {
                let mut opts = FetchOptions::default();
                opts.headers
                    .push(("User-Agent".to_owned(), DUST2_USER_AGENT.to_owned()));
                let html = fetch_text("https://www.dust2.us/results?filter=all", opts)
                    .await
                    .map_err(|e| -> BoxError { Box::new(e) })?;
                parse_dust2_match_list_html(&html, Dust2ListMode::Results)
            };

            let latest = candidates
                .into_iter()
                .filter(|m| {
                    m.status == MatchStatus::Final
                        && (m.home_team_id == team.external_team_id
                            || m.away_team_id == team.external_team_id)
                })
                .max_by_key(|m| parse_date_ms(&m.scheduled_start_utc).unwrap_or(i64::MIN));

            let Some(candidate) = latest else {
                return interaction
                    .edit_reply(CommandReply::content(format!(
                        "No recent completed CS2 series found for **{}**.",
                        team.display_name
                    )))
                    .await;
            };

            let overrides = Cs2MatchOverrides {
                team_a_id: Some(candidate.home_team_id),
                team_b_id: Some(candidate.away_team_id),
                team_a_name: Some(candidate.home_name),
                team_b_name: Some(candidate.away_name),
                tournament_name: Some(candidate.tournament_name),
                scheduled_start_utc: Some(candidate.scheduled_start_utc),
            };

            let series_res = match &deps.series_summary_fetcher {
                Some(f) => f(candidate.external_match_id, overrides).await,
                None => {
                    fetch_cs2_series_summary(FetchCs2SeriesOptions {
                        match_id: candidate.external_match_id,
                        dust2_match_id: None,
                        overrides,
                        client: None,
                    })
                    .await
                }
            };
            let series = match series_res {
                Ok(s) => s,
                Err(err) => {
                    error!(err = %err, team = %team.display_name, "Failed building /cs2 last response");
                    return interaction
                        .edit_reply(CommandReply::content(
                            "Could not load CS2 series stats and graphs right now. Please try again shortly.",
                        ))
                        .await;
                }
            };

            if let Some(num) = map_number {
                if !series.maps.iter().any(|m| m.map_number == num) {
                    return interaction
                        .edit_reply(CommandReply::content(format!(
                            "Map {num} was not played (or has no detailed stats) in **{} vs {}**.",
                            series.team_a.name, series.team_b.name
                        )))
                        .await;
                }
            }

            let include_mvp = series.completed && map_number.is_none();
            let assets = if let Some(loader) = &deps.assets_loader {
                loader(series.clone(), include_mvp).await
            } else if deps.series_summary_fetcher.is_some() {
                create_empty_cs2_chart_assets()
            } else {
                load_cs2_chart_assets(&series, include_mvp).await
            };

            match build_cs2_reveal_payload(&series, map_number, Some(&assets), deps.renderer).await
            {
                Ok(payload) => {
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
                Err(err) => {
                    error!(err = %err, team = %team.display_name, "Failed rendering /cs2 last payload");
                    interaction
                        .edit_reply(CommandReply::content(
                            "Could not load CS2 series stats and graphs right now. Please try again shortly.",
                        ))
                        .await
                }
            }
        }
        other => {
            interaction.defer_ephemeral().await?;
            interaction
                .edit_reply(CommandReply::content(format!(
                    "Unknown /cs2 subcommand: {other}"
                )))
                .await
        }
    }
}
