//! CLI preview tool (`--preview <target> [id] [--dry-run]`) matching `src/scripts/previewAlerts.ts`.
//!
//! Renders all charts exclusively via `sr_render::RenderWorkerPool` (`--render-worker` subprocess).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde_json::json;
use sr_core::config::load_env_from_process;
use sr_core::domain::{
    BoxError, CanonicalMatch, CanonicalResult, CanonicalRoster, LeagueCode, LeagueProvider,
    LineupPlayer, MatchStatus, RosterQuality, TeamLineup, TrackedMatchRecord, TrackedMatchState,
};
use sr_core::embed::{ActionRow, Attachment, Embed};
use sr_core::http::default_http_client;
use sr_core::news_batch::{get_news_report_window, NewsReportMode};
use sr_core::news_dedup::{
    build_news_fingerprint_keys, is_within_report_window, NewsReportWindow,
    NBA_TRANSACTION_WINDOW_HOURS,
};
use sr_core::xml::parse_date_ms;
use sr_cs2::{
    build_cs2_map_data_chart_svg, build_cs2_news_digest_embeds, build_cs2_roster_watch_embeds,
    build_cs2_series_mvp_card_svg, fetch_cs2_google_news_rss, fetch_cs2_hltv_rss,
    fetch_cs2_series_summary, filter_cs2_news_for_team, format_cs2_series_stats_embed,
    is_confirmed_cs2_roster_move, load_cs2_chart_assets, Cs2MatchOverrides, Cs2NewsDigestPayload,
    Cs2NewsDigestTeamSection, FetchCs2SeriesOptions,
};
use sr_db::{init_database, SettingsRepository};
use sr_engine::{
    assert_no_spoiler_leak, build_cs2_reveal_action_row, build_epl_reveal_action_row,
    build_lol_reveal_action_row, build_nba_reveal_action_row, build_valorant_reveal_action_row,
    format_cs2_living_card_embed, format_epl_living_card_embed, format_final_result_embed,
    format_lol_living_card_embed, format_nba_living_card_embed, format_pre_game_embed,
    format_valorant_living_card_embed, MatchMeta,
};
use sr_epl::{
    build_epl_match_overview_svg, build_epl_match_stats_svg, build_epl_news_digest_embeds,
    build_epl_transfer_watch_embeds, default_json_fetcher, fetch_epl_confirmed_transfers,
    fetch_epl_google_news_rss, fetch_epl_match_summary, fetch_epl_team_news,
    fetch_espn_epl_scoreboard_by_date, format_epl_match_stats_embed, EplNewsDigestPayload,
    EplNewsDigestTeamSection, EplTransferWatchPayload, EspnEplProvider,
};
use sr_lol::{
    build_lol_game_data_chart_svg, build_lol_news_digest_embed, build_lol_series_mvp_card_svg,
    fetch_leaguepedia_tournament_matches, fetch_lol_google_news_rss, fetch_lol_series_summary,
    fetch_riot_league_matches, format_lol_series_stats_embed, load_lol_chart_assets,
    FetchLolSeriesOptions, LoadLolChartAssetsOptions, LolLeaguepediaProvider,
    LolLeaguepediaProviderOptions, LolNewsDigestPayload, LolNewsDigestTeamSection, LolRiotProvider,
    LolRiotProviderOptions,
};
use sr_nba::{
    add_utc_days, build_nba_comparison_chart_svg, build_nba_lead_chart_svg,
    build_nba_news_digest_embed, build_nba_shot_chart_svg, build_nba_trade_watch_embeds,
    fetch_espn_nba_scoreboard_by_date, fetch_nba_game_summary, fetch_nba_referee_rss,
    fetch_nba_shams_breaking_news, fetch_nba_team_news, fetch_nba_transactions, format_espn_date,
    format_nba_box_score_embed, EspnNbaProvider, NbaNewsDigestPayload, NbaNewsDigestTeamSection,
    NbaRefereeReportEntry, NbaTradeWatchPayload, NbaTradeWatchTeamGroup,
};
use sr_render::{RenderWorkerPool, SvgRenderer};
use sr_valorant::{
    build_valorant_map_data_chart_svg, build_valorant_map_stats_chart_svg,
    build_valorant_news_digest_embeds, build_valorant_roster_watch_embeds,
    build_valorant_series_mvp_card_svg, fetch_valorant_google_news_rss,
    fetch_valorant_series_summary, format_valorant_series_stats_embed,
    is_confirmed_valorant_roster_move, load_valorant_chart_assets, FetchValorantSeriesOptions,
    LoadValorantChartAssetsOptions, ValorantNewsDigestPayload, ValorantNewsDigestTeamSection,
};
use twilight_http::Client as HttpClient;
use twilight_model::id::marker::ChannelMarker;
use twilight_model::id::Id;

use crate::discord::convert::{
    to_twilight_attachments, to_twilight_components, to_twilight_embeds,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewArgs {
    pub target: &'static str,
    pub league: LeagueCode,
    pub dry_run: bool,
    pub event_id_index: Option<usize>,
}

const PREVIEW_TARGETS: [&str; 26] = [
    "nba",
    "nba-graphs",
    "nba-living",
    "nba-news",
    "nba-trades",
    "epl",
    "epl-graphs",
    "epl-living",
    "epl-news",
    "epl-transfers",
    "lol",
    "lol-graphs",
    "lol-living",
    "lol-news",
    "worlds",
    "ewc",
    "valorant",
    "valorant-graphs",
    "valorant-living",
    "valorant-news",
    "valorant-roster",
    "cs2",
    "cs2-graphs",
    "cs2-living",
    "cs2-news",
    "cs2-roster",
];

fn parse_preview_target(raw: &str) -> Option<&'static str> {
    PREVIEW_TARGETS.iter().copied().find(|t| *t == raw)
}

pub fn league_for_target(target: &str) -> LeagueCode {
    if target.starts_with("cs2") {
        LeagueCode::Cs2
    } else if target.starts_with("valorant") {
        LeagueCode::Valorant
    } else if target == "worlds" || target == "ewc" || target.starts_with("lol") {
        LeagueCode::Lol
    } else if target.starts_with("epl") {
        LeagueCode::Epl
    } else {
        LeagueCode::Nba
    }
}

fn is_news_preview_target(target: &str) -> bool {
    matches!(
        target,
        "nba-news"
            | "nba-trades"
            | "lol-news"
            | "epl-news"
            | "epl-transfers"
            | "valorant-news"
            | "valorant-roster"
            | "cs2-news"
            | "cs2-roster"
    )
}

pub fn parse_preview_args(args: &[String]) -> (&'static str, LeagueCode, bool, Option<String>) {
    let mut target: Option<&'static str> = None;
    let mut event_id: Option<String> = None;
    let dry_run = args.iter().any(|a| a == "--dry-run" || a == "dry-run");

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--preview" || arg == "--league" {
            if let Some(next) = args.get(i + 1) {
                if let Some(t) = parse_preview_target(next) {
                    target = Some(t);
                    i += 2;
                    continue;
                }
            }
        }
        if target.is_none() {
            if let Some(t) = parse_preview_target(arg) {
                target = Some(t);
            }
        }
        if event_id.is_none() && arg.len() >= 6 && arg.bytes().all(|b| b.is_ascii_digit()) {
            event_id = Some(arg.clone());
        }
        i += 1;
    }

    let resolved_target = target.unwrap_or("nba");
    let league = league_for_target(resolved_target);
    (resolved_target, league, dry_run, event_id)
}

fn to_tracked_match(m: &CanonicalMatch) -> TrackedMatchRecord {
    TrackedMatchRecord {
        id: 1,
        league_code: m.league_code,
        source: m.source.clone(),
        external_match_id: m.external_match_id.clone(),
        dedup_key: m.dedup_key.clone(),
        tournament_name: m.tournament_name.clone(),
        home_team_id: m.home_team_id.clone(),
        away_team_id: m.away_team_id.clone(),
        home_name: m.home_name.clone(),
        away_name: m.away_name.clone(),
        scheduled_start_utc: m.scheduled_start_utc.clone(),
        status: TrackedMatchState::Scheduled,
        final_confirm_count: 0,
        last_payload_json: "{}".to_owned(),
        updated_at: Utc::now().to_rfc3339(),
    }
}

fn skipped_news_json(
    target: &str,
    league: LeagueCode,
    start_ms: i64,
    end: DateTime<Utc>,
) -> String {
    let start_iso = DateTime::from_timestamp_millis(start_ms)
        .unwrap_or(end)
        .to_rfc3339();
    serde_json::to_string_pretty(&json!({
        "target": target,
        "league": league.as_str(),
        "skipped": true,
        "reason": "No news published within the report window.",
        "window": {
            "start": start_iso,
            "end": end.to_rfc3339(),
        }
    }))
    .unwrap_or_default()
}

fn record_seen_keys(
    seen: &mut HashSet<String>,
    league: LeagueCode,
    item_key: &str,
    url: Option<&str>,
    headline: &str,
) -> bool {
    let keys = build_news_fingerprint_keys(league, item_key, url, headline);
    if keys.iter().any(|k| seen.contains(k)) {
        return false;
    }
    for k in keys {
        seen.insert(k);
    }
    true
}

async fn fetch_best_lol_roster(
    m: &CanonicalMatch,
    lp: &LolLeaguepediaProvider,
    riot: &LolRiotProvider,
) -> Result<CanonicalRoster, BoxError> {
    let tracked = to_tracked_match(m);
    if let Ok(roster) = lp.fetch_pre_game_roster(&tracked).await {
        if roster.quality != RosterQuality::Unavailable {
            return Ok(roster);
        }
    }
    riot.fetch_pre_game_roster(&tracked).await
}

fn match_meta(m: &CanonicalMatch) -> MatchMeta {
    MatchMeta {
        league_code: Some(m.league_code),
        tournament_name: m.tournament_name.clone(),
        home_name: m.home_name.clone(),
        away_name: m.away_name.clone(),
        scheduled_start_utc: m.scheduled_start_utc.clone(),
    }
}

enum PreviewOutput {
    Pair {
        pre_game: Box<Embed>,
        final_result: Box<Embed>,
    },
    Living {
        embed: Embed,
        action_row: ActionRow,
    },
    Graphs {
        embed: Embed,
        files: Vec<Attachment>,
    },
    News {
        embed: Option<Embed>,
    },
}

async fn build_preview_output(
    target: &str,
    event_id: Option<&str>,
    renderer: &dyn SvgRenderer,
) -> Result<PreviewOutput, BoxError> {
    let now = Utc::now();
    let lol_api_key = std::env::var("LOL_ESPORTS_API_KEY")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let val_api_key = std::env::var("VALORANT_ESPORTS_API_KEY")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| lol_api_key.clone());
    let bot_user = std::env::var("LEAGUEPEDIA_BOT_USER")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let bot_pass = std::env::var("LEAGUEPEDIA_BOT_PASS")
        .ok()
        .filter(|s| !s.trim().is_empty());

    match target {
        "nba" | "epl" => {
            let is_nba = target == "nba";
            let mut finished: Option<CanonicalMatch> = None;
            let mut scheduled: Option<CanonicalMatch> = None;

            for offset in (-7..=0).rev() {
                let date_key = format_espn_date(add_utc_days(now, offset));
                let day = if is_nba {
                    fetch_espn_nba_scoreboard_by_date(&date_key, default_http_client()).await?
                } else {
                    fetch_espn_epl_scoreboard_by_date(&date_key, None).await?
                };
                if let Some(f) = day
                    .into_iter()
                    .find(|m| m.status == MatchStatus::Final && m.result.is_some())
                {
                    finished = Some(f);
                    break;
                }
            }
            let finished = finished.ok_or_else(|| {
                format!(
                    "No recent completed {} match found from live ESPN API.",
                    target.to_uppercase()
                )
            })?;
            for offset in 0..=3 {
                let date_key = format_espn_date(add_utc_days(now, offset));
                let day = if is_nba {
                    fetch_espn_nba_scoreboard_by_date(&date_key, default_http_client()).await?
                } else {
                    fetch_espn_epl_scoreboard_by_date(&date_key, None).await?
                };
                if let Some(u) = day.into_iter().find(|m| m.status == MatchStatus::Scheduled) {
                    scheduled = Some(u);
                    break;
                }
            }

            let mut pre_match = scheduled.clone().unwrap_or_else(|| finished.clone());
            let mut roster = if is_nba {
                EspnNbaProvider::default()
                    .fetch_pre_game_roster(&to_tracked_match(&pre_match))
                    .await?
            } else {
                EspnEplProvider::new(default_json_fetcher(), Arc::new(move || now))
                    .fetch_pre_game_roster(&to_tracked_match(&pre_match))
                    .await?
            };
            if roster.quality == RosterQuality::Unavailable && scheduled.is_some() {
                pre_match = finished.clone();
                roster = if is_nba {
                    EspnNbaProvider::default()
                        .fetch_pre_game_roster(&to_tracked_match(&finished))
                        .await?
                } else {
                    EspnEplProvider::new(default_json_fetcher(), Arc::new(move || now))
                        .fetch_pre_game_roster(&to_tracked_match(&finished))
                        .await?
                };
            }
            let pre_game = format_pre_game_embed(&match_meta(&pre_match), &roster);
            let final_result = format_final_result_embed(
                &match_meta(&finished),
                finished.result.as_ref().unwrap(),
            );
            assert_no_spoiler_leak(&final_result)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": target,
                    "preGamePreview": pre_game,
                    "finalResultPreview": final_result,
                }))?
            );
            Ok(PreviewOutput::Pair {
                pre_game: Box::new(pre_game),
                final_result: Box::new(final_result),
            })
        }
        "nba-graphs" => {
            let id = event_id.unwrap_or("401910114");
            let summary = fetch_nba_game_summary(id, default_http_client(), false).await?;
            let embed = format_nba_box_score_embed(&summary, None).build();
            let files = vec![
                Attachment::new(
                    "nba-shot-chart.png",
                    renderer
                        .render_svg(&build_nba_shot_chart_svg(&summary, None))
                        .await?,
                )
                .with_content_type("image/png"),
                Attachment::new(
                    "nba-lead-chart.png",
                    renderer
                        .render_svg(&build_nba_lead_chart_svg(&summary))
                        .await?,
                )
                .with_content_type("image/png"),
                Attachment::new(
                    "nba-comparison-chart.png",
                    renderer
                        .render_svg(&build_nba_comparison_chart_svg(&summary))
                        .await?,
                )
                .with_content_type("image/png"),
            ];
            let charts: Vec<_> = files
                .iter()
                .map(|f| json!({ "name": f.filename, "bytes": f.data.len() }))
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "nba",
                    "eventId": id,
                    "boxScoreEmbed": embed,
                    "charts": charts,
                }))?
            );
            Ok(PreviewOutput::Graphs { embed, files })
        }
        "nba-living" => {
            let id = event_id.unwrap_or("401910114");
            let summary = fetch_nba_game_summary(id, default_http_client(), false).await?;
            let stage = if summary.completed {
                "Final".to_owned()
            } else {
                format!("End of Q{}", summary.period.max(1))
            };
            let embed = format_nba_living_card_embed(
                &MatchMeta {
                    league_code: Some(LeagueCode::Nba),
                    tournament_name: "NBA".to_owned(),
                    home_name: summary.home.team_name.clone(),
                    away_name: summary.away.team_name.clone(),
                    scheduled_start_utc: summary.scheduled_start_utc.clone(),
                },
                &summary,
                &stage,
            );
            assert_no_spoiler_leak(&embed)?;
            let action_row = build_nba_reveal_action_row(id);
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "nba",
                    "eventId": id,
                    "livingCardEmbed": embed,
                    "components": [action_row],
                }))?
            );
            Ok(PreviewOutput::Living { embed, action_row })
        }
        "nba-news" => {
            let window =
                get_news_report_window(NewsReportMode::Digest, now.timestamp_millis(), None);
            let start = DateTime::from_timestamp_millis(window.start_ms).unwrap_or(now);
            let lakers = fetch_nba_team_news("13", 10, default_http_client())
                .await
                .unwrap_or_default();
            let pelicans = fetch_nba_team_news("3", 10, default_http_client())
                .await
                .unwrap_or_default();
            let l2m = fetch_nba_referee_rss(default_http_client())
                .await
                .unwrap_or_default();
            let mut seen = HashSet::new();
            let take = |mut items: Vec<sr_nba::NbaTeamNewsItem>,
                        limit: usize,
                        seen: &mut HashSet<String>| {
                items.retain(|i| is_within_report_window(&i.published_at, &window));
                items.sort_by_key(|i| {
                    std::cmp::Reverse(parse_date_ms(&i.published_at).unwrap_or(0))
                });
                items
                    .into_iter()
                    .filter(|i| {
                        record_seen_keys(
                            seen,
                            LeagueCode::Nba,
                            &i.item_key,
                            i.url.as_deref(),
                            &i.headline,
                        )
                    })
                    .take(limit)
                    .collect::<Vec<_>>()
            };
            let lakers_items = take(lakers, 3, &mut seen);
            let pelicans_items = take(pelicans, 3, &mut seen);
            let mut sections = Vec::new();
            if !lakers_items.is_empty() {
                sections.push(NbaNewsDigestTeamSection {
                    team_id: "13".to_owned(),
                    team_name: "Los Angeles Lakers".to_owned(),
                    spoiler_shield_active: true,
                    transactions: Vec::new(),
                    news: lakers_items,
                });
            }
            if !pelicans_items.is_empty() {
                sections.push(NbaNewsDigestTeamSection {
                    team_id: "3".to_owned(),
                    team_name: "New Orleans Pelicans".to_owned(),
                    spoiler_shield_active: true,
                    transactions: Vec::new(),
                    news: pelicans_items,
                });
            }
            let mut ref_items = l2m;
            ref_items.retain(|i| is_within_report_window(&i.published_at, &window));
            ref_items
                .sort_by_key(|i| std::cmp::Reverse(parse_date_ms(&i.published_at).unwrap_or(0)));
            let ref_entries: Vec<_> = ref_items
                .into_iter()
                .filter(|i| {
                    record_seen_keys(
                        &mut seen,
                        LeagueCode::Nba,
                        &i.item_key,
                        i.url.as_deref(),
                        &i.title,
                    )
                })
                .take(3)
                .map(|item| NbaRefereeReportEntry {
                    item,
                    spoiler_shield_active: false,
                })
                .collect();
            if sections.is_empty() && ref_entries.is_empty() {
                println!(
                    "{}",
                    skipped_news_json(target, LeagueCode::Nba, window.start_ms, now)
                );
                return Ok(PreviewOutput::News { embed: None });
            }
            let embed = build_nba_news_digest_embed(&NbaNewsDigestPayload {
                generated_at: now,
                window_start: Some(start),
                sections,
                referee_reports: ref_entries,
            })
            .build();
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "nba",
                    "newsDigestEmbed": embed,
                }))?
            );
            Ok(PreviewOutput::News { embed: Some(embed) })
        }
        "nba-trades" => {
            let window =
                get_news_report_window(NewsReportMode::HourlyWatch, now.timestamp_millis(), None);
            let start = DateTime::from_timestamp_millis(window.start_ms).unwrap_or(now);
            let tx_window = NewsReportWindow {
                start_ms: now.timestamp_millis() - NBA_TRANSACTION_WINDOW_HOURS * 3_600_000,
                end_ms: now.timestamp_millis(),
                used_last_report: false,
            };
            let mut shams = fetch_nba_shams_breaking_news(50, default_http_client())
                .await
                .unwrap_or_default();
            let txs = fetch_nba_transactions(30, default_http_client())
                .await
                .unwrap_or_default();
            let mut seen = HashSet::new();
            shams.retain(|d| is_within_report_window(&d.published_at, &window));
            shams.sort_by_key(|d| std::cmp::Reverse(parse_date_ms(&d.published_at).unwrap_or(0)));
            let unique_shams: Vec<_> = shams
                .into_iter()
                .filter(|d| {
                    record_seen_keys(
                        &mut seen,
                        LeagueCode::Nba,
                        &d.item_key,
                        d.url.as_deref(),
                        &d.headline,
                    )
                })
                .take(5)
                .collect();
            let lakers_tx: Vec<_> = txs
                .into_iter()
                .filter(|t| {
                    t.team_id.as_deref() == Some("13")
                        && is_within_report_window(&t.published_at, &tx_window)
                })
                .take(3)
                .collect();
            if unique_shams.is_empty() && lakers_tx.is_empty() {
                println!(
                    "{}",
                    skipped_news_json(target, LeagueCode::Nba, window.start_ms, now)
                );
                return Ok(PreviewOutput::News { embed: None });
            }
            let team_transactions = if lakers_tx.is_empty() {
                Vec::new()
            } else {
                vec![NbaTradeWatchTeamGroup {
                    team_name: "Los Angeles Lakers".to_owned(),
                    transactions: lakers_tx,
                }]
            };
            let embed = build_nba_trade_watch_embeds(&NbaTradeWatchPayload {
                generated_at: now,
                window_start: Some(start),
                shams_deals: unique_shams,
                team_transactions,
                league_transactions: Vec::new(),
            })
            .into_iter()
            .next()
            .expect("at least one trade watch embed")
            .build();
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "nba",
                    "tradeWatchEmbed": embed,
                }))?
            );
            Ok(PreviewOutput::News { embed: Some(embed) })
        }
        "epl-graphs" => {
            let id = event_id.unwrap_or("401878746");
            let summary = fetch_epl_match_summary(id, None, None, false).await?;
            let embed = format_epl_match_stats_embed(&summary);
            let files = vec![
                Attachment::new(
                    "epl-match-overview.png",
                    renderer
                        .render_svg(&build_epl_match_overview_svg(&summary))
                        .await?,
                )
                .with_content_type("image/png"),
                Attachment::new(
                    "epl-match-stats.png",
                    renderer
                        .render_svg(&build_epl_match_stats_svg(&summary))
                        .await?,
                )
                .with_content_type("image/png"),
            ];
            let charts: Vec<_> = files
                .iter()
                .map(|f| json!({ "name": f.filename, "bytes": f.data.len() }))
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "epl",
                    "eventId": id,
                    "statsEmbed": embed,
                    "charts": charts,
                }))?
            );
            Ok(PreviewOutput::Graphs { embed, files })
        }
        "epl-living" => {
            let id = event_id.unwrap_or("401878746");
            let summary = fetch_epl_match_summary(id, None, None, false).await?;
            let stage = if summary.completed {
                "Final"
            } else if !summary.status_detail.is_empty() {
                &summary.status_detail
            } else {
                "Live"
            };
            let embed = format_epl_living_card_embed(
                &MatchMeta {
                    league_code: Some(LeagueCode::Epl),
                    tournament_name: summary.competition_name.clone(),
                    home_name: summary.home.team_name.clone(),
                    away_name: summary.away.team_name.clone(),
                    scheduled_start_utc: summary.scheduled_start_utc.clone(),
                },
                &summary,
                stage,
            );
            assert_no_spoiler_leak(&embed)?;
            let action_row = build_epl_reveal_action_row(id, Some(&summary.competition_slug));
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "epl",
                    "eventId": id,
                    "livingCardEmbed": embed,
                    "components": [action_row],
                }))?
            );
            Ok(PreviewOutput::Living { embed, action_row })
        }
        "epl-news" => {
            let window =
                get_news_report_window(NewsReportMode::Digest, now.timestamp_millis(), None);
            let start = DateTime::from_timestamp_millis(window.start_ms).unwrap_or(now);
            let mut espn = fetch_epl_team_news("359", 8, None)
                .await
                .unwrap_or_default();
            let mut gnews = fetch_epl_google_news_rss("Arsenal", 20, None)
                .await
                .unwrap_or_default();
            espn.retain(|i| is_within_report_window(&i.published_at, &window));
            espn.sort_by_key(|i| std::cmp::Reverse(parse_date_ms(&i.published_at).unwrap_or(0)));
            espn.truncate(3);
            let g_limit = (5usize.saturating_sub(espn.len())).max(2);
            gnews.retain(|i| is_within_report_window(&i.published_at, &window));
            gnews.sort_by_key(|i| std::cmp::Reverse(parse_date_ms(&i.published_at).unwrap_or(0)));
            gnews.truncate(g_limit);
            let mut combined = espn;
            combined.extend(gnews);
            if combined.is_empty() {
                println!(
                    "{}",
                    skipped_news_json(target, LeagueCode::Epl, window.start_ms, now)
                );
                return Ok(PreviewOutput::News { embed: None });
            }
            let embed = build_epl_news_digest_embeds(&EplNewsDigestPayload {
                generated_at: now,
                window_start: Some(start),
                sections: vec![EplNewsDigestTeamSection {
                    team_id: "359".to_owned(),
                    team_name: "Arsenal".to_owned(),
                    spoiler_shield_active: true,
                    items: combined,
                }],
            })
            .into_iter()
            .next()
            .expect("at least one EPL news embed");
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "epl",
                    "newsDigestEmbed": embed,
                }))?
            );
            Ok(PreviewOutput::News { embed: Some(embed) })
        }
        "epl-transfers" => {
            let window =
                get_news_report_window(NewsReportMode::HourlyWatch, now.timestamp_millis(), None);
            let start = DateTime::from_timestamp_millis(window.start_ms).unwrap_or(now);
            let mut transfers = fetch_epl_confirmed_transfers(50, None)
                .await
                .unwrap_or_default();
            transfers.retain(|i| is_within_report_window(&i.published_at, &window));
            transfers
                .sort_by_key(|i| std::cmp::Reverse(parse_date_ms(&i.published_at).unwrap_or(0)));
            transfers.truncate(5);
            if transfers.is_empty() {
                println!(
                    "{}",
                    skipped_news_json(target, LeagueCode::Epl, window.start_ms, now)
                );
                return Ok(PreviewOutput::News { embed: None });
            }
            let embed = build_epl_transfer_watch_embeds(&EplTransferWatchPayload {
                generated_at: now,
                window_start: Some(start),
                league_transfers: transfers,
                team_sections: Vec::new(),
            })
            .into_iter()
            .next()
            .expect("at least one EPL transfer embed");
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "epl",
                    "transferWatchEmbed": embed,
                }))?
            );
            Ok(PreviewOutput::News { embed: Some(embed) })
        }
        "worlds" | "lol" | "ewc" => {
            let lp = LolLeaguepediaProvider::new(LolLeaguepediaProviderOptions {
                bot_user,
                bot_pass,
                min_interval_ms: 1500,
                team_names: None,
                fetcher: None,
                login_transport: None,
                now_provider: None,
            });
            let riot = LolRiotProvider::new(LolRiotProviderOptions {
                api_key: lol_api_key.clone(),
                ..LolRiotProviderOptions::default()
            });
            let all = match target {
                "worlds" => {
                    fetch_riot_league_matches(
                        "worlds",
                        &LolRiotProviderOptions {
                            api_key: lol_api_key.clone(),
                            fetcher: None,
                            now_provider: None,
                        },
                    )
                    .await?
                }
                "lol" => {
                    fetch_riot_league_matches(
                        "lck",
                        &LolRiotProviderOptions {
                            api_key: lol_api_key.clone(),
                            fetcher: None,
                            now_provider: None,
                        },
                    )
                    .await?
                }
                _ => {
                    fetch_leaguepedia_tournament_matches(
                        "Esports World Cup",
                        LolLeaguepediaProviderOptions {
                            bot_user: None,
                            bot_pass: None,
                            min_interval_ms: 1500,
                            team_names: None,
                            fetcher: None,
                            login_transport: None,
                            now_provider: None,
                        },
                    )
                    .await?
                }
            };
            let finished = all
                .iter()
                .rfind(|m| m.status == MatchStatus::Final && m.result.is_some())
                .cloned()
                .ok_or_else(|| format!("No completed {target} match found."))?;
            let scheduled = if target == "worlds" {
                finished.clone()
            } else {
                all.iter()
                    .find(|m| m.status == MatchStatus::Scheduled)
                    .cloned()
                    .unwrap_or_else(|| finished.clone())
            };
            let roster = fetch_best_lol_roster(&scheduled, &lp, &riot).await?;
            let pre_game = format_pre_game_embed(&match_meta(&scheduled), &roster);
            let final_result = format_final_result_embed(
                &match_meta(&finished),
                finished.result.as_ref().unwrap(),
            );
            assert_no_spoiler_leak(&final_result)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "lol",
                    "preGamePreview": pre_game,
                    "finalResultPreview": final_result,
                }))?
            );
            Ok(PreviewOutput::Pair {
                pre_game: Box::new(pre_game),
                final_result: Box::new(final_result),
            })
        }
        "lol-living" => {
            let id = event_id.unwrap_or("115660540726095121");
            let series = fetch_lol_series_summary(&FetchLolSeriesOptions {
                match_id: id.to_owned(),
                team_a_id: Some("blg".to_owned()),
                team_b_id: Some("t1".to_owned()),
                scheduled_start_utc: None,
                riot_api_key: lol_api_key,
                fetcher: None,
                leaguepedia_pacing_ms: 1550,
                for_living_card: false,
                game_number: None,
            })
            .await;
            let stage = if series.completed {
                "Final".to_owned()
            } else {
                format!("Game {} Complete", series.games.len().max(1))
            };
            let embed = format_lol_living_card_embed(
                &MatchMeta {
                    league_code: Some(LeagueCode::Lol),
                    tournament_name: series.tournament_name.clone(),
                    home_name: series.team_a.name.clone(),
                    away_name: series.team_b.name.clone(),
                    scheduled_start_utc: series.date_utc.clone(),
                },
                &series,
                &stage,
            );
            assert_no_spoiler_leak(&embed)?;
            let action_row = build_lol_reveal_action_row(id);
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "lol",
                    "eventId": id,
                    "livingCardEmbed": embed,
                    "components": [action_row],
                }))?
            );
            Ok(PreviewOutput::Living { embed, action_row })
        }
        "lol-graphs" => {
            let id = event_id.unwrap_or("115660540726095121");
            let series = fetch_lol_series_summary(&FetchLolSeriesOptions {
                match_id: id.to_owned(),
                team_a_id: Some("blg".to_owned()),
                team_b_id: Some("t1".to_owned()),
                scheduled_start_utc: None,
                riot_api_key: lol_api_key,
                fetcher: None,
                leaguepedia_pacing_ms: 1550,
                for_living_card: false,
                game_number: None,
            })
            .await;
            let assets = load_lol_chart_assets(
                &series,
                &LoadLolChartAssetsOptions {
                    game_number: None,
                    include_mvp: series.completed,
                    offline: false,
                },
            )
            .await;
            let mut files = Vec::new();
            for g in &series.games {
                let svg = build_lol_game_data_chart_svg(&series, g.game_number, &assets)
                    .map_err(|e| -> BoxError { e.into() })?;
                files.push(
                    Attachment::new(
                        format!("lol-game-{}.png", g.game_number),
                        renderer.render_svg(&svg).await?,
                    )
                    .with_content_type("image/png"),
                );
            }
            if series.completed {
                if let Some(mvp_svg) = build_lol_series_mvp_card_svg(&series, &assets) {
                    files.push(
                        Attachment::new("lol-series-mvp.png", renderer.render_svg(&mvp_svg).await?)
                            .with_content_type("image/png"),
                    );
                }
            }
            let embed = format_lol_series_stats_embed(&series, None);
            let charts: Vec<_> = files
                .iter()
                .map(|f| json!({ "name": f.filename, "bytes": f.data.len() }))
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "lol",
                    "eventId": id,
                    "statsEmbed": embed,
                    "charts": charts,
                }))?
            );
            Ok(PreviewOutput::Graphs { embed, files })
        }
        "lol-news" => {
            let window =
                get_news_report_window(NewsReportMode::Digest, now.timestamp_millis(), None);
            let start = DateTime::from_timestamp_millis(window.start_ms).unwrap_or(now);
            let mut items = fetch_lol_google_news_rss("T1", 20)
                .await
                .unwrap_or_default();
            items.retain(|i| is_within_report_window(&i.published_at, &window));
            items.sort_by_key(|i| std::cmp::Reverse(parse_date_ms(&i.published_at).unwrap_or(0)));
            items.truncate(3);
            if items.is_empty() {
                println!(
                    "{}",
                    skipped_news_json(target, LeagueCode::Lol, window.start_ms, now)
                );
                return Ok(PreviewOutput::News { embed: None });
            }
            let embed = build_lol_news_digest_embed(&LolNewsDigestPayload {
                generated_at: now,
                window_start: Some(start),
                sections: vec![LolNewsDigestTeamSection {
                    team_id: "t1".to_owned(),
                    team_name: "T1".to_owned(),
                    spoiler_shield_active: true,
                    items,
                }],
                league_items: Vec::new(),
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "lol",
                    "newsDigestEmbed": embed,
                }))?
            );
            Ok(PreviewOutput::News { embed: Some(embed) })
        }
        "valorant" | "valorant-living" | "valorant-graphs" => {
            let id = event_id.unwrap_or("803557");
            let series = fetch_valorant_series_summary(&FetchValorantSeriesOptions {
                match_id: format!("vlr:{id}"),
                vlr_match_id: Some(id.to_owned()),
                riot_api_key: val_api_key,
                ..FetchValorantSeriesOptions::default()
            })
            .await?;
            if target == "valorant-living" {
                let stage = if series.completed {
                    "Final"
                } else {
                    "Map 1 Complete"
                };
                let embed = format_valorant_living_card_embed(
                    &MatchMeta {
                        league_code: Some(LeagueCode::Valorant),
                        tournament_name: series.tournament_name.clone(),
                        home_name: series.team_a.name.clone(),
                        away_name: series.team_b.name.clone(),
                        scheduled_start_utc: series.scheduled_start_utc.clone(),
                    },
                    &series,
                    stage,
                );
                assert_no_spoiler_leak(&embed)?;
                let action_row = build_valorant_reveal_action_row(&format!("vlr:{id}"));
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "target": target,
                        "league": "valorant",
                        "eventId": id,
                        "livingCardEmbed": embed,
                        "components": [action_row],
                    }))?
                );
                Ok(PreviewOutput::Living { embed, action_row })
            } else if target == "valorant-graphs" {
                let assets = load_valorant_chart_assets(
                    &series,
                    &LoadValorantChartAssetsOptions {
                        map_number: None,
                        include_mvp: series.completed,
                        include_map_mvp: false,
                        vlr_client: None,
                    },
                )
                .await;
                let mut files = Vec::new();
                for m in series.maps.iter().take(5) {
                    let s_svg = build_valorant_map_stats_chart_svg(&series, m.map_number, &assets)?;
                    let p_svg = build_valorant_map_data_chart_svg(&series, m.map_number, &assets)?;
                    files.push(
                        Attachment::new(
                            format!("valorant-map-{}-stats.png", m.map_number),
                            renderer.render_svg(&s_svg).await?,
                        )
                        .with_content_type("image/png"),
                    );
                    files.push(
                        Attachment::new(
                            format!("valorant-map-{}-players.png", m.map_number),
                            renderer.render_svg(&p_svg).await?,
                        )
                        .with_content_type("image/png"),
                    );
                }
                if series.completed {
                    if let Some(mvp_svg) = build_valorant_series_mvp_card_svg(&series, &assets) {
                        files.truncate(9);
                        files.push(
                            Attachment::new(
                                "valorant-series-mvp.png",
                                renderer.render_svg(&mvp_svg).await?,
                            )
                            .with_content_type("image/png"),
                        );
                    }
                }
                files.truncate(10);
                let embed = format_valorant_series_stats_embed(&series, None);
                let charts: Vec<_> = files
                    .iter()
                    .map(|f| json!({ "name": f.filename, "bytes": f.data.len() }))
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "target": target,
                        "league": "valorant",
                        "eventId": id,
                        "statsEmbed": embed,
                        "charts": charts,
                    }))?
                );
                Ok(PreviewOutput::Graphs { embed, files })
            } else {
                let first_map = series.maps.first();
                let roster = CanonicalRoster {
                    quality: RosterQuality::Expected,
                    home: TeamLineup {
                        team_id: series.team_a.id.clone(),
                        team_name: series.team_a.name.clone(),
                        formation: None,
                        players: first_map
                            .map(|m| {
                                m.team_a_players
                                    .iter()
                                    .map(|p| LineupPlayer {
                                        name: p.ign.clone(),
                                        position: None,
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                    },
                    away: TeamLineup {
                        team_id: series.team_b.id.clone(),
                        team_name: series.team_b.name.clone(),
                        formation: None,
                        players: first_map
                            .map(|m| {
                                m.team_b_players
                                    .iter()
                                    .map(|p| LineupPlayer {
                                        name: p.ign.clone(),
                                        position: None,
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                    },
                    note: None,
                };
                let meta = MatchMeta {
                    league_code: Some(LeagueCode::Valorant),
                    tournament_name: series.tournament_name.clone(),
                    home_name: series.team_a.name.clone(),
                    away_name: series.team_b.name.clone(),
                    scheduled_start_utc: series.scheduled_start_utc.clone(),
                };
                let pre_game = format_pre_game_embed(&meta, &roster);
                let final_result = format_final_result_embed(
                    &meta,
                    &CanonicalResult {
                        home_score: series.team_a.map_wins as i64,
                        away_score: series.team_b.map_wins as i64,
                        winner_team_id: if series.team_a.winner {
                            Some(series.team_a.id.clone())
                        } else if series.team_b.winner {
                            Some(series.team_b.id.clone())
                        } else {
                            None
                        },
                        winner_name: if series.team_a.winner {
                            Some(series.team_a.name.clone())
                        } else if series.team_b.winner {
                            Some(series.team_b.name.clone())
                        } else {
                            None
                        },
                        is_draw: !series.team_a.winner && !series.team_b.winner,
                    },
                );
                assert_no_spoiler_leak(&pre_game)?;
                assert_no_spoiler_leak(&final_result)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "target": target,
                        "league": "valorant",
                        "preGamePreview": pre_game,
                        "finalResultPreview": final_result,
                    }))?
                );
                Ok(PreviewOutput::Pair {
                    pre_game: Box::new(pre_game),
                    final_result: Box::new(final_result),
                })
            }
        }
        "valorant-news" | "valorant-roster" => {
            let is_roster = target == "valorant-roster";
            let kind = if is_roster {
                NewsReportMode::HourlyWatch
            } else {
                NewsReportMode::Digest
            };
            let window = get_news_report_window(kind, now.timestamp_millis(), None);
            let start = DateTime::from_timestamp_millis(window.start_ms).unwrap_or(now);
            let team_query = if is_roster { "Sentinels" } else { "Paper Rex" };
            let mut items = fetch_valorant_google_news_rss(team_query, 20, None)
                .await
                .unwrap_or_default();
            items.retain(|i| {
                is_within_report_window(&i.published_at, &window)
                    && (!is_roster || is_confirmed_valorant_roster_move(&i.headline))
            });
            items.sort_by_key(|i| std::cmp::Reverse(parse_date_ms(&i.published_at).unwrap_or(0)));
            items.truncate(if is_roster { 5 } else { 3 });
            if items.is_empty() {
                println!(
                    "{}",
                    skipped_news_json(target, LeagueCode::Valorant, window.start_ms, now)
                );
                return Ok(PreviewOutput::News { embed: None });
            }
            let payload = ValorantNewsDigestPayload {
                generated_at: now,
                window_start: Some(start),
                sections: vec![ValorantNewsDigestTeamSection {
                    team_id: if is_roster { "sen" } else { "prx" }.to_owned(),
                    team_name: team_query.to_owned(),
                    spoiler_shield_active: !is_roster,
                    items,
                }],
                league_items: Vec::new(),
            };
            let embed = if is_roster {
                build_valorant_roster_watch_embeds(&payload)
            } else {
                build_valorant_news_digest_embeds(&payload)
            }
            .into_iter()
            .next()
            .expect("at least one Valorant news embed");
            let key = if is_roster {
                "rosterWatchEmbed"
            } else {
                "newsDigestEmbed"
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "valorant",
                    key: embed,
                }))?
            );
            Ok(PreviewOutput::News { embed: Some(embed) })
        }
        "cs2" | "cs2-living" | "cs2-graphs" => {
            let id = event_id.unwrap_or("2400796");
            let series = fetch_cs2_series_summary(FetchCs2SeriesOptions {
                match_id: format!("dust2:{id}"),
                dust2_match_id: Some(id.to_owned()),
                overrides: Cs2MatchOverrides::default(),
                client: None,
            })
            .await?;
            if target == "cs2-living" {
                let stage = if series.completed {
                    "Final"
                } else {
                    "Map 1 Complete"
                };
                let embed = format_cs2_living_card_embed(
                    &MatchMeta {
                        league_code: Some(LeagueCode::Cs2),
                        tournament_name: series.tournament_name.clone(),
                        home_name: series.team_a.name.clone(),
                        away_name: series.team_b.name.clone(),
                        scheduled_start_utc: series.scheduled_start_utc.clone(),
                    },
                    &series,
                    stage,
                );
                assert_no_spoiler_leak(&embed)?;
                let action_row = build_cs2_reveal_action_row(&format!("dust2:{id}"));
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "target": target,
                        "league": "cs2",
                        "eventId": id,
                        "livingCardEmbed": embed,
                        "components": [action_row],
                    }))?
                );
                Ok(PreviewOutput::Living { embed, action_row })
            } else if target == "cs2-graphs" {
                let assets = load_cs2_chart_assets(&series, series.completed).await;
                let mut files = Vec::new();
                for m in series.maps.iter().take(5) {
                    let svg = build_cs2_map_data_chart_svg(&series, m.map_number, &assets)
                        .map_err(|e| -> BoxError { e.into() })?;
                    files.push(
                        Attachment::new(
                            format!("cs2-map-{}.png", m.map_number),
                            renderer.render_svg(&svg).await?,
                        )
                        .with_content_type("image/png"),
                    );
                }
                if series.completed {
                    if let Some(mvp_svg) = build_cs2_series_mvp_card_svg(&series, &assets) {
                        files.push(
                            Attachment::new(
                                "cs2-series-mvp.png",
                                renderer.render_svg(&mvp_svg).await?,
                            )
                            .with_content_type("image/png"),
                        );
                    }
                }
                let embed = format_cs2_series_stats_embed(&series, None);
                let charts: Vec<_> = files
                    .iter()
                    .map(|f| json!({ "name": f.filename, "bytes": f.data.len() }))
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "target": target,
                        "league": "cs2",
                        "eventId": id,
                        "statsEmbed": embed,
                        "charts": charts,
                    }))?
                );
                Ok(PreviewOutput::Graphs { embed, files })
            } else {
                let first_map = series.maps.first();
                let roster = CanonicalRoster {
                    quality: RosterQuality::Expected,
                    home: TeamLineup {
                        team_id: series.team_a.id.clone(),
                        team_name: series.team_a.name.clone(),
                        formation: None,
                        players: first_map
                            .map(|m| {
                                m.team_a_players
                                    .iter()
                                    .map(|p| LineupPlayer {
                                        name: p.ign.clone(),
                                        position: None,
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                    },
                    away: TeamLineup {
                        team_id: series.team_b.id.clone(),
                        team_name: series.team_b.name.clone(),
                        formation: None,
                        players: first_map
                            .map(|m| {
                                m.team_b_players
                                    .iter()
                                    .map(|p| LineupPlayer {
                                        name: p.ign.clone(),
                                        position: None,
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                    },
                    note: None,
                };
                let meta = MatchMeta {
                    league_code: Some(LeagueCode::Cs2),
                    tournament_name: series.tournament_name.clone(),
                    home_name: series.team_a.name.clone(),
                    away_name: series.team_b.name.clone(),
                    scheduled_start_utc: series.scheduled_start_utc.clone(),
                };
                let pre_game = format_pre_game_embed(&meta, &roster);
                let final_result = format_final_result_embed(
                    &meta,
                    &CanonicalResult {
                        home_score: series.team_a.map_wins as i64,
                        away_score: series.team_b.map_wins as i64,
                        winner_team_id: if series.team_a.winner {
                            Some(series.team_a.id.clone())
                        } else if series.team_b.winner {
                            Some(series.team_b.id.clone())
                        } else {
                            None
                        },
                        winner_name: if series.team_a.winner {
                            Some(series.team_a.name.clone())
                        } else if series.team_b.winner {
                            Some(series.team_b.name.clone())
                        } else {
                            None
                        },
                        is_draw: !series.team_a.winner && !series.team_b.winner,
                    },
                );
                assert_no_spoiler_leak(&final_result)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "target": target,
                        "league": "cs2",
                        "preGamePreview": pre_game,
                        "finalResultPreview": final_result,
                    }))?
                );
                Ok(PreviewOutput::Pair {
                    pre_game: Box::new(pre_game),
                    final_result: Box::new(final_result),
                })
            }
        }
        "cs2-news" | "cs2-roster" => {
            let is_roster = target == "cs2-roster";
            let kind = if is_roster {
                NewsReportMode::HourlyWatch
            } else {
                NewsReportMode::Digest
            };
            let window = get_news_report_window(kind, now.timestamp_millis(), None);
            let start = DateTime::from_timestamp_millis(window.start_ms).unwrap_or(now);
            let team_name = if is_roster { "FaZe" } else { "Natus Vincere" };
            let hltv = fetch_cs2_hltv_rss(30).await.unwrap_or_default();
            let mut items = filter_cs2_news_for_team(&hltv, team_name, &[]);
            items.extend(
                fetch_cs2_google_news_rss(team_name, 20)
                    .await
                    .unwrap_or_default(),
            );
            items.retain(|i| {
                is_within_report_window(&i.published_at, &window)
                    && (!is_roster || is_confirmed_cs2_roster_move(&i.headline))
            });
            items.sort_by_key(|i| std::cmp::Reverse(parse_date_ms(&i.published_at).unwrap_or(0)));
            items.truncate(if is_roster { 5 } else { 4 });
            if items.is_empty() {
                println!(
                    "{}",
                    skipped_news_json(target, LeagueCode::Cs2, window.start_ms, now)
                );
                return Ok(PreviewOutput::News { embed: None });
            }
            let payload = Cs2NewsDigestPayload {
                generated_at: now,
                window_start: Some(start),
                sections: vec![Cs2NewsDigestTeamSection {
                    team_id: if is_roster { "faze" } else { "navi" }.to_owned(),
                    team_name: team_name.to_owned(),
                    spoiler_shield_active: !is_roster,
                    items,
                }],
                league_items: Vec::new(),
            };
            let embed = if is_roster {
                build_cs2_roster_watch_embeds(&payload)
            } else {
                build_cs2_news_digest_embeds(&payload)
            }
            .into_iter()
            .next()
            .expect("at least one CS2 news embed");
            let key = if is_roster {
                "rosterWatchEmbed"
            } else {
                "newsDigestEmbed"
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "target": target,
                    "league": "cs2",
                    key: embed,
                }))?
            );
            Ok(PreviewOutput::News { embed: Some(embed) })
        }
        other => Err(format!("Unsupported preview target: {other}").into()),
    }
}

pub async fn run_preview_cli(args: &[String]) -> Result<(), BoxError> {
    let (target, league, dry_run, event_id) = parse_preview_args(args);
    let pool = RenderWorkerPool::new()?;
    let output = build_preview_output(target, event_id.as_deref(), &pool).await;
    pool.shutdown().await;
    let output = output?;

    if is_news_preview_target(target) {
        if let PreviewOutput::News { embed: None } = output {
            println!("No news published within the report window — skipped posting to Discord.");
            return Ok(());
        }
    }

    if dry_run {
        println!("Dry run only — skipped posting to Discord.");
        return Ok(());
    }

    let config = load_env_from_process()?;
    let migrations_dir = PathBuf::from("migrations");
    let db = init_database(&config.db_path, &migrations_dir, Some(&config.backups_dir))?;
    let repo = SettingsRepository::new(db.clone());
    let channel_id_str = if is_news_preview_target(target) {
        repo.resolve_news_channel(&config.discord_guild_id, Some(league))?
    } else {
        repo.resolve_channel_for_league(&config.discord_guild_id, league)?
    }
    .ok_or_else(|| {
        format!("No target Discord channel configured for {league}. Start the bot or run /channel set first.")
    })?;

    let channel_id: Id<ChannelMarker> = Id::new(
        channel_id_str
            .parse::<u64>()
            .map_err(|_| format!("Invalid Discord channel ID: {channel_id_str}"))?,
    );
    let http = HttpClient::new(config.discord_bot_token);

    match output {
        PreviewOutput::Graphs { embed, files } => {
            let tw_embeds = to_twilight_embeds(&[embed]);
            let tw_attachments = to_twilight_attachments(&files);
            http.create_message(channel_id)
                .embeds(&tw_embeds)
                .attachments(&tw_attachments)
                .await?;
        }
        PreviewOutput::Living { embed, action_row } => {
            let tw_embeds = to_twilight_embeds(&[embed]);
            let tw_components = to_twilight_components(&[action_row]);
            http.create_message(channel_id)
                .embeds(&tw_embeds)
                .components(&tw_components)
                .await?;
        }
        PreviewOutput::News { embed: Some(embed) } => {
            let tw_embeds = to_twilight_embeds(&[embed]);
            http.create_message(channel_id).embeds(&tw_embeds).await?;
        }
        PreviewOutput::News { embed: None } => {}
        PreviewOutput::Pair {
            pre_game,
            final_result,
        } => {
            http.create_message(channel_id)
                .embeds(&to_twilight_embeds(&[*pre_game]))
                .await?;
            http.create_message(channel_id)
                .embeds(&to_twilight_embeds(&[*final_result]))
                .await?;
        }
    }

    let _ = db.checkpoint_wal_truncate();
    println!(
        "Sent {} preview cards to Discord channel {channel_id_str}.",
        target.to_uppercase()
    );
    Ok(())
}
