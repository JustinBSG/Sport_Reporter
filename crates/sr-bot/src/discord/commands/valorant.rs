//! `/valorant` slash command handler matching `src/discord/commands/valorant.ts`.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use sr_core::config::DEFAULT_LOL_ESPORTS_API_KEY;
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, LeagueCode, LeagueProvider, MatchStatus,
};
use sr_core::embed::EmbedBuilder;
use sr_core::http::{fetch_text, FetchOptions};
use sr_core::league_branding::VALORANT_BRANDING;
use sr_core::xml::parse_date_ms;
use sr_db::SubscriptionRepository;
use sr_render::SvgRenderer;
use sr_valorant::{
    create_empty_valorant_chart_assets, fetch_valorant_series_summary, fetch_valorant_standings,
    get_vlr_team_id, load_valorant_chart_assets, FetchValorantSeriesOptions,
    FetchValorantStandingsOptions, LoadValorantChartAssetsOptions, ValorantChartAssetBundle,
    ValorantRiotProvider, ValorantRiotProviderOptions, ValorantSeriesSummary, ValorantStandingRow,
    ValorantStandingsLeagueSlug, ValorantStandingsResult, VLR_USER_AGENT,
};
use tracing::error;
use twilight_model::application::command::Command;

use crate::discord::commands::sport::{show_schedule, truncate_chars, truncate_code_block};
use crate::discord::commands::{CommandReply, SlashInteraction};
use crate::discord::convert::{
    integer_opt, slash_command, string_choice, string_opt, subcommand_opt,
};
use crate::discord::interactions::valorant_reveal::build_valorant_reveal_payload;

const MAX_FIELD_LEN: usize = 1024;

pub type ValorantStandingsFetcher = Arc<
    dyn Fn(
            ValorantStandingsLeagueSlug,
        ) -> BoxFuture<'static, Result<ValorantStandingsResult, BoxError>>
        + Send
        + Sync,
>;
pub type ValorantScheduleFetcher =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<CanonicalMatch>, BoxError>> + Send + Sync>;
pub type ValorantSeriesSummaryFetcher = Arc<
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

fn extract_first_vlr_match_id(html: &str) -> Option<String> {
    let bytes = html.as_bytes();
    let needle = b"href=\"/";
    let mut pos = 0;
    while let Some(rel) = html[pos..].find("href=\"/") {
        let start = pos + rel + needle.len();
        let mut end = start;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end > start && end < bytes.len() && bytes[end] == b'/' {
            return Some(html[start..end].to_owned());
        }
        pos = start;
    }
    None
}

fn parse_valorant_region(raw: &str) -> ValorantStandingsLeagueSlug {
    match raw {
        "vct_americas" => ValorantStandingsLeagueSlug::VctAmericas,
        "vct_emea" => ValorantStandingsLeagueSlug::VctEmea,
        "vct_china" => ValorantStandingsLeagueSlug::VctChina,
        "vct_masters" => ValorantStandingsLeagueSlug::VctMasters,
        "champions" => ValorantStandingsLeagueSlug::Champions,
        _ => ValorantStandingsLeagueSlug::VctPacific,
    }
}

fn valorant_region_label(slug: ValorantStandingsLeagueSlug) -> &'static str {
    match slug {
        ValorantStandingsLeagueSlug::VctPacific => "VCT Pacific",
        ValorantStandingsLeagueSlug::VctAmericas => "VCT Americas",
        ValorantStandingsLeagueSlug::VctEmea => "VCT EMEA",
        ValorantStandingsLeagueSlug::VctChina => "VCT CN (China)",
        ValorantStandingsLeagueSlug::VctMasters => "Masters",
        ValorantStandingsLeagueSlug::Champions => "Champions",
    }
}

pub fn valorant_command_data() -> Command {
    slash_command(
        "valorant",
        "On-demand Valorant Esports (VCT) standings, upcoming schedule, and per-map/MVP graphs",
        vec![
            subcommand_opt(
                "standings",
                "View current VCT regional or international standings",
                vec![string_opt(
                    "region",
                    "VCT region or tournament (default: VCT Pacific)",
                    false,
                    false,
                    Some(vec![
                        string_choice("VCT Pacific", "vct_pacific"),
                        string_choice("VCT Americas", "vct_americas"),
                        string_choice("VCT EMEA", "vct_emea"),
                        string_choice("VCT CN (China)", "vct_china"),
                        string_choice("Masters", "vct_masters"),
                        string_choice("Champions", "champions"),
                    ]),
                )],
            ),
            subcommand_opt(
                "schedule",
                "View upcoming Valorant Esports matches (spoiler-free)",
                vec![string_opt(
                    "team",
                    "Optional Valorant team filter",
                    false,
                    true,
                    None,
                )],
            ),
            subcommand_opt(
                "last",
                "View ephemeral per-map graphics & Series MVP for a team’s latest final series",
                vec![
                    string_opt(
                        "team",
                        "Valorant team name or abbreviation",
                        true,
                        true,
                        None,
                    ),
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

pub struct ValorantCommandDeps<'a> {
    pub sub_repo: &'a SubscriptionRepository,
    pub renderer: &'a dyn SvgRenderer,
    pub riot_api_key: Option<&'a str>,
    pub now: Option<DateTime<Utc>>,
    pub standings_fetcher: Option<ValorantStandingsFetcher>,
    pub schedule_fetcher: Option<ValorantScheduleFetcher>,
    pub series_summary_fetcher: Option<ValorantSeriesSummaryFetcher>,
    pub assets_loader: Option<ValorantAssetsLoader>,
}

fn format_standings_table(rows: &[ValorantStandingRow]) -> String {
    let header = "#   Code  Team                  PTS";
    let body: Vec<String> = rows
        .iter()
        .take(16)
        .map(|r| {
            let name = truncate_chars(&r.team_name, 20);
            format!(
                "{:>2}. {:<5} {:<20}  {:>3}",
                r.rank, r.team_code, name, r.points
            )
        })
        .collect();
    let block = format!("```\n{header}\n{}\n```", body.join("\n"));
    truncate_code_block(block, MAX_FIELD_LEN)
}

pub async fn handle_valorant_command(
    interaction: &dyn SlashInteraction,
    deps: &ValorantCommandDeps<'_>,
) -> Result<(), BoxError> {
    let sub = interaction.subcommand().unwrap_or("");
    let now = deps.now.unwrap_or_else(Utc::now);
    let riot_api_key = deps
        .riot_api_key
        .unwrap_or(DEFAULT_LOL_ESPORTS_API_KEY)
        .to_owned();

    match sub {
        "standings" => {
            let region =
                parse_valorant_region(interaction.get_string("region").unwrap_or("vct_pacific"));
            interaction.defer_ephemeral().await?;

            let res = match &deps.standings_fetcher {
                Some(f) => f(region).await,
                None => {
                    fetch_valorant_standings(
                        region,
                        &FetchValorantStandingsOptions {
                            api_key: Some(riot_api_key),
                            client: None,
                        },
                    )
                    .await
                }
            };
            match res {
                Ok(result) => {
                    let desc = if result.rows.is_empty() {
                        "No completed or active standings rows are available yet for this circuit."
                            .to_owned()
                    } else {
                        format_standings_table(&result.rows)
                    };
                    let embed = EmbedBuilder::new()
                        .color(VALORANT_BRANDING.color)
                        .author(VALORANT_BRANDING.author_text)
                        .title(format!(
                            "{} {} Standings — {}",
                            VALORANT_BRANDING.emoji,
                            valorant_region_label(region),
                            result.tournament_name
                        ))
                        .description(desc)
                        .timestamp(now.to_rfc3339())
                        .build();
                    interaction
                        .edit_reply(CommandReply::embeds(vec![embed]))
                        .await
                }
                Err(err) => {
                    error!(err = %err, region = region.as_str(), "Failed fetching Valorant standings");
                    interaction
                        .edit_reply(CommandReply::content(
                            "Could not load Valorant standings right now. Please try again shortly.",
                        ))
                        .await
                }
            }
        }
        "schedule" => {
            let schedule_fetcher = deps.schedule_fetcher.clone();
            show_schedule(
                LeagueCode::Valorant,
                interaction,
                deps.sub_repo,
                now,
                || async move {
                    match schedule_fetcher {
                        Some(f) => f().await,
                        None => {
                            let provider = ValorantRiotProvider::new(
                                ValorantRiotProviderOptions::new(riot_api_key),
                            );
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
                .search_catalog(LeagueCode::Valorant, &raw_team, 1)
                .ok()
                .and_then(|mut v| v.pop())
            else {
                return interaction
                    .edit_reply(CommandReply::content(format!(
                        "Could not match Valorant team \"{raw_team}\". Use autocomplete or check team spelling."
                    )))
                    .await;
            };

            let mut target_match_id: Option<String> = None;
            let mut target_vlr_id: Option<String> = None;
            let mut meta = FetchValorantSeriesOptions {
                team_a_id: Some(team.external_team_id.clone()),
                team_a_name: Some(team.display_name.clone()),
                riot_api_key: Some(riot_api_key.clone()),
                ..FetchValorantSeriesOptions::default()
            };

            if let Some(schedule_fetcher) = &deps.schedule_fetcher {
                if let Ok(matches) = schedule_fetcher().await {
                    if let Some(recent) = matches
                        .into_iter()
                        .filter(|m| {
                            m.status == MatchStatus::Final
                                && (m.home_team_id == team.external_team_id
                                    || m.away_team_id == team.external_team_id)
                        })
                        .max_by_key(|m| parse_date_ms(&m.scheduled_start_utc).unwrap_or(i64::MIN))
                    {
                        target_vlr_id = recent
                            .external_match_id
                            .strip_prefix("vlr:")
                            .map(ToOwned::to_owned);
                        target_match_id = Some(recent.external_match_id);
                        meta.team_a_id = Some(recent.home_team_id);
                        meta.team_b_id = Some(recent.away_team_id);
                        meta.team_a_name = Some(recent.home_name);
                        meta.team_b_name = Some(recent.away_name);
                        meta.tournament_name = Some(recent.tournament_name);
                        meta.scheduled_start_utc = Some(recent.scheduled_start_utc);
                    }
                }
            } else {
                if let Some(vlr_team_id) = get_vlr_team_id(&team.external_team_id)
                    .or_else(|| get_vlr_team_id(&team.display_name))
                {
                    let url =
                        format!("https://www.vlr.gg/team/matches/{vlr_team_id}/?group=completed");
                    let mut opts = FetchOptions::default();
                    opts.headers
                        .push(("User-Agent".to_owned(), VLR_USER_AGENT.to_owned()));
                    if let Ok(html) = fetch_text(&url, opts).await {
                        if let Some(id) = extract_first_vlr_match_id(&html) {
                            target_vlr_id = Some(id.clone());
                            target_match_id = Some(format!("vlr:{id}"));
                        }
                    }
                }
                if target_match_id.is_none() {
                    let provider = ValorantRiotProvider::new(ValorantRiotProviderOptions::new(
                        riot_api_key.clone(),
                    ));
                    if let Ok(matches) = provider.fetch_schedule(30).await {
                        if let Some(recent) = matches
                            .into_iter()
                            .filter(|m| {
                                m.status == MatchStatus::Final
                                    && (m.home_team_id == team.external_team_id
                                        || m.away_team_id == team.external_team_id)
                            })
                            .max_by_key(|m| {
                                parse_date_ms(&m.scheduled_start_utc).unwrap_or(i64::MIN)
                            })
                        {
                            target_match_id = Some(recent.external_match_id);
                            meta.team_a_id = Some(recent.home_team_id);
                            meta.team_b_id = Some(recent.away_team_id);
                            meta.team_a_name = Some(recent.home_name);
                            meta.team_b_name = Some(recent.away_name);
                            meta.tournament_name = Some(recent.tournament_name);
                            meta.scheduled_start_utc = Some(recent.scheduled_start_utc);
                        }
                    }
                }
            }

            let Some(match_id) = target_match_id else {
                return interaction
                    .edit_reply(CommandReply::content(format!(
                        "No recent completed Valorant series found for **{}**.",
                        team.display_name
                    )))
                    .await;
            };

            meta.match_id = match_id;
            meta.vlr_match_id = target_vlr_id;

            let series_res = match &deps.series_summary_fetcher {
                Some(f) => f(meta).await,
                None => fetch_valorant_series_summary(&meta).await,
            };
            let series = match series_res {
                Ok(s) => s,
                Err(err) => {
                    error!(err = %err, team = %team.display_name, "Failed building /valorant last response");
                    return interaction
                        .edit_reply(CommandReply::content(
                            "Could not load Valorant series stats and graphs right now. Please try again shortly.",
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

            let asset_opts = LoadValorantChartAssetsOptions {
                map_number,
                include_mvp: series.completed && map_number.is_none(),
                include_map_mvp: map_number.is_some(),
                vlr_client: None,
            };
            let assets = if let Some(loader) = &deps.assets_loader {
                loader(series.clone(), asset_opts).await
            } else if deps.series_summary_fetcher.is_some() {
                create_empty_valorant_chart_assets()
            } else {
                load_valorant_chart_assets(&series, &asset_opts).await
            };

            match build_valorant_reveal_payload(&series, map_number, Some(&assets), deps.renderer)
                .await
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
                    error!(err = %err, team = %team.display_name, "Failed rendering /valorant last payload");
                    interaction
                        .edit_reply(CommandReply::content(
                            "Could not load Valorant series stats and graphs right now. Please try again shortly.",
                        ))
                        .await
                }
            }
        }
        other => {
            interaction.defer_ephemeral().await?;
            interaction
                .edit_reply(CommandReply::content(format!(
                    "Unknown /valorant subcommand: {other}"
                )))
                .await
        }
    }
}
