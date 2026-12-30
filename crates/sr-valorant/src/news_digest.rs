//! Valorant scheduled news digest and hourly confirmed roster watch matching
//! `src/core/valorantNewsDigest.ts`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use chrono::{DateTime, Duration, Utc};
use regex::Regex;
use sr_core::domain::{
    BoxError, BoxFuture, LeagueCode, NewsCategory, NewsStreamKey, TeamSubscription,
};
use sr_core::embed::{Embed, EmbedBuilder, EmbedField};
use sr_core::embed_chunker::{chunk_field_lines, paginate_embed_fields, DISCORD_FIELD_VALUE_MAX};
use sr_core::http::HttpFetchError;
use sr_core::league_branding::VALORANT_BRANDING;
use sr_core::news_batch::{
    fetch_team_batch, get_stream_report_window, sort_by_published_at_desc, NewsFilter,
    NewsReportMode, NewsStore, NewsStreamLogger, SkipReason,
};
use sr_core::news_dedup::{NewsReportWindow, SEEN_NEWS_RETENTION_DAYS};
use sr_db::{
    MatchRepository, NewsRepository, SeenNewsEntry, SettingsRepository, SubscriptionRepository,
};

use crate::news_provider::{
    fetch_valorant_google_news_rss, fetch_valorant_league_roster_news_rss,
    is_confirmed_valorant_roster_move, ValorantNewsItem,
};

const MAX_ITEMS_PER_TEAM: usize = 5;
const VALORANT_NEWS_PROVIDER: &str = "valorant-google-news-rss";

static SERIES_SCORE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b\d+\s*[-–:]\s*\d+\b").expect("valid regex"));
static MATCH_RESULT_VERB_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(beats?|defeats?|sweeps?|wins?\s+over|eliminates?|advances?\s+past)\b")
        .expect("valid regex")
});

/// Embed dispatch interface implemented by `sr-bot` / `sr-engine` and test fakes.
pub trait NewsEmbedDispatcher: Send + Sync {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>>;
}

/// Optional health watchdog hook decoupled from `sr-engine`.
pub trait HealthReporter: Send + Sync {
    fn record_success(&self, provider_name: &str);
    fn record_failure<'a>(
        &'a self,
        provider_name: &'a str,
        error_message: &'a str,
        http_status: Option<u16>,
    ) -> BoxFuture<'a, ()>;
}

pub type TeamNewsFetcherFn = Arc<
    dyn Fn(String) -> BoxFuture<'static, Result<Vec<ValorantNewsItem>, BoxError>> + Send + Sync,
>;
pub type LeagueRosterNewsFetcherFn =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<ValorantNewsItem>, BoxError>> + Send + Sync>;
pub type NowUtcFn = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValorantNewsDigestTeamSection {
    pub team_id: String,
    pub team_name: String,
    pub spoiler_shield_active: bool,
    pub items: Vec<ValorantNewsItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValorantNewsDigestPayload {
    pub generated_at: DateTime<Utc>,
    pub window_start: Option<DateTime<Utc>>,
    pub sections: Vec<ValorantNewsDigestTeamSection>,
    pub league_items: Vec<ValorantNewsItem>,
}

pub struct ValorantNewsDigestDeps<'a> {
    pub guild_id: &'a str,
    pub sub_repo: &'a SubscriptionRepository,
    pub match_repo: &'a MatchRepository,
    pub settings_repo: &'a SettingsRepository,
    pub news_repo: &'a NewsRepository,
    pub dispatcher: &'a dyn NewsEmbedDispatcher,
    pub watchdog: Option<&'a dyn HealthReporter>,
    pub fetch_google_news: Option<TeamNewsFetcherFn>,
    pub fetch_league_roster_news: Option<LeagueRosterNewsFetcherFn>,
    pub now_provider: Option<NowUtcFn>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValorantNewsDigestRunResult {
    pub sent: bool,
    pub channel_id: Option<String>,
    pub item_count: usize,
}

struct NewsRepoStoreAdapter<'a>(&'a NewsRepository);

impl NewsStore for NewsRepoStoreAdapter<'_> {
    fn get_last_reported_at(&self, guild_id: &str, stream_key: NewsStreamKey) -> Option<String> {
        self.0
            .get_report_state(guild_id, stream_key)
            .ok()
            .flatten()
            .and_then(|state| state.last_reported_at)
    }

    fn has_seen(&self, item_key: &str) -> bool {
        self.0.has_seen(item_key).unwrap_or(false)
    }

    fn has_seen_any(&self, item_keys: &[String], start: usize) -> bool {
        self.0.has_seen_any(item_keys, start).unwrap_or(false)
    }
}

pub fn format_hkt_timestamp_label(now: DateTime<Utc>) -> String {
    let hkt = now + Duration::hours(8);
    hkt.format("%Y-%m-%d %H:%M HKT").to_string()
}

pub fn apply_valorant_news_spoiler_shield(headline: &str, has_recent_match: bool) -> String {
    let clean = headline.replace("||", "");
    let clean = clean.trim();
    if clean.is_empty() {
        return String::new();
    }
    let has_explicit_result =
        SERIES_SCORE_RE.is_match(clean) || MATCH_RESULT_VERB_RE.is_match(clean);
    if has_recent_match || has_explicit_result {
        format!("||{clean}||")
    } else {
        clean.to_owned()
    }
}

fn build_section_fields(sections: &[ValorantNewsDigestTeamSection]) -> Vec<EmbedField> {
    let mut fields = Vec::new();
    for section in sections {
        let lines: Vec<String> = section
            .items
            .iter()
            .map(|item| {
                let safe_headline = apply_valorant_news_spoiler_shield(
                    &item.headline,
                    section.spoiler_shield_active,
                );
                match item.url.as_deref() {
                    Some(url) if !url.is_empty() => {
                        format!("• **[News]** {safe_headline} ([link]({url}))")
                    }
                    _ => format!("• **[News]** {safe_headline}"),
                }
            })
            .collect();
        if lines.is_empty() {
            continue;
        }
        let base_name = if section.spoiler_shield_active {
            format!("{} (24h Spoiler Shield)", section.team_name)
        } else {
            section.team_name.clone()
        };
        for (idx, value) in chunk_field_lines(&lines, DISCORD_FIELD_VALUE_MAX)
            .into_iter()
            .enumerate()
        {
            let name = if idx == 0 {
                base_name.clone()
            } else {
                format!("{} (cont.)", section.team_name)
            };
            fields.push(EmbedField::new(name, value));
        }
    }
    fields
}

fn format_window_label(payload: &ValorantNewsDigestPayload) -> String {
    let ts_label = format_hkt_timestamp_label(payload.generated_at);
    match payload.window_start {
        Some(start) => format!("{} → {ts_label}", format_hkt_timestamp_label(start)),
        None => ts_label,
    }
}

pub fn build_valorant_news_digest_embeds(payload: &ValorantNewsDigestPayload) -> Vec<Embed> {
    let branding = &VALORANT_BRANDING;
    let fields = build_section_fields(&payload.sections);
    let window_label = format_window_label(payload);
    let ts = payload
        .generated_at
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    paginate_embed_fields(
        |page_index| {
            let page_suffix = if page_index > 0 {
                format!(" (Page {})", page_index + 1)
            } else {
                String::new()
            };
            EmbedBuilder::new()
                .color(branding.color)
                .author(branding.news_author_text)
                .title(format!(
                    "{} [Valorant] Scheduled Digest — Team News & RSS{page_suffix}",
                    branding.emoji
                ))
                .description(format!(
                    "Scheduled update ({window_label}). Headlines within 24h of a match are spoiler-shielded."
                ))
                .footer("Valorant Esports • Digest • 09:00 & 21:00 HKT")
                .timestamp(ts.clone())
        },
        &fields,
    )
    .into_iter()
    .map(EmbedBuilder::build)
    .collect()
}

pub fn build_valorant_roster_watch_embeds(payload: &ValorantNewsDigestPayload) -> Vec<Embed> {
    let branding = &VALORANT_BRANDING;
    let mut fields = build_section_fields(&payload.sections);
    if !payload.league_items.is_empty() {
        let lines: Vec<String> = payload
            .league_items
            .iter()
            .map(|item| {
                let safe_headline = apply_valorant_news_spoiler_shield(&item.headline, false);
                match item.url.as_deref() {
                    Some(url) if !url.is_empty() => {
                        format!("• **[News]** {safe_headline} ([link]({url}))")
                    }
                    _ => format!("• **[News]** {safe_headline}"),
                }
            })
            .collect();
        for (idx, value) in chunk_field_lines(&lines, DISCORD_FIELD_VALUE_MAX)
            .into_iter()
            .enumerate()
        {
            let name = if idx == 0 {
                "Valorant Esports — Confirmed Moves".to_owned()
            } else {
                "Valorant Esports — Confirmed Moves (cont.)".to_owned()
            };
            fields.push(EmbedField::new(name, value));
        }
    }

    let window_label = format_window_label(payload);
    let ts = payload
        .generated_at
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    paginate_embed_fields(
        |page_index| {
            let page_suffix = if page_index > 0 {
                format!(" (Page {})", page_index + 1)
            } else {
                String::new()
            };
            EmbedBuilder::new()
                .color(branding.color)
                .author(branding.news_author_text)
                .title(format!(
                    "{} [Valorant] Confirmed Roster Moves & Signings{page_suffix}",
                    branding.emoji
                ))
                .description(format!("Hourly confirmed-facts update ({window_label})."))
                .footer("Valorant Esports • Hourly Roster Watch")
                .timestamp(ts.clone())
        },
        &fields,
    )
    .into_iter()
    .map(EmbedBuilder::build)
    .collect()
}

struct CollectedSections {
    sections: Vec<ValorantNewsDigestTeamSection>,
    league_items: Vec<ValorantNewsItem>,
    items_to_mark: Vec<SeenNewsEntry>,
    fetch_succeeded: bool,
}

fn extract_http_status(err: &BoxError) -> Option<u16> {
    err.downcast_ref::<HttpFetchError>().map(|e| e.status)
}

struct FetchErrorInfo {
    message: String,
    status: Option<u16>,
}

impl Clone for FetchErrorInfo {
    fn clone(&self) -> Self {
        Self {
            message: self.message.clone(),
            status: self.status,
        }
    }
}

async fn collect_valorant_team_sections(
    deps: &ValorantNewsDigestDeps<'_>,
    subs: &[TeamSubscription],
    facts_only: bool,
    window: NewsReportWindow,
) -> CollectedSections {
    let fetch_google: TeamNewsFetcherFn = deps.fetch_google_news.clone().unwrap_or_else(|| {
        Arc::new(|team_name: String| {
            Box::pin(async move { fetch_valorant_google_news_rss(&team_name, 20, None).await })
        })
    });
    let should_fetch_league =
        facts_only && (deps.fetch_league_roster_news.is_some() || deps.fetch_google_news.is_none());
    let fetch_league: LeagueRosterNewsFetcherFn =
        deps.fetch_league_roster_news.clone().unwrap_or_else(|| {
            Arc::new(|| {
                Box::pin(async move { fetch_valorant_league_roster_news_rss(30, None).await })
            })
        });

    let success_count = Arc::new(AtomicUsize::new(0));
    let last_err: Arc<Mutex<Option<FetchErrorInfo>>> = Arc::new(Mutex::new(None));

    let team_fut = {
        let success_count = Arc::clone(&success_count);
        let last_err = Arc::clone(&last_err);
        fetch_team_batch(subs, move |sub, _idx| {
            let fetch_google = Arc::clone(&fetch_google);
            let success_count = Arc::clone(&success_count);
            let last_err = Arc::clone(&last_err);
            async move {
                match fetch_google(sub.canonical_name).await {
                    Ok(raw) => {
                        success_count.fetch_add(1, Ordering::Relaxed);
                        if facts_only {
                            raw.into_iter()
                                .filter(|item| is_confirmed_valorant_roster_move(&item.headline))
                                .collect()
                        } else {
                            raw
                        }
                    }
                    Err(err) => {
                        let status = extract_http_status(&err);
                        let msg = err.to_string();
                        tracing::warn!(
                            teamId = %sub.external_team_id,
                            err = %msg,
                            "Failed fetching Valorant Google News RSS"
                        );
                        *last_err.lock().unwrap_or_else(|p| p.into_inner()) =
                            Some(FetchErrorInfo {
                                message: msg,
                                status,
                            });
                        Vec::new()
                    }
                }
            }
        })
    };

    let league_fut = async {
        if !should_fetch_league {
            return Vec::new();
        }
        match fetch_league().await {
            Ok(items) => {
                success_count.fetch_add(1, Ordering::Relaxed);
                items
                    .into_iter()
                    .filter(|item| is_confirmed_valorant_roster_move(&item.headline))
                    .collect()
            }
            Err(err) => {
                let status = extract_http_status(&err);
                let msg = err.to_string();
                tracing::warn!(
                    err = %msg,
                    "Failed fetching league-wide Valorant roster Google News RSS"
                );
                *last_err.lock().unwrap_or_else(|p| p.into_inner()) = Some(FetchErrorInfo {
                    message: msg,
                    status,
                });
                Vec::new()
            }
        }
    };

    let (per_sub_candidates, league_raw) = tokio::join!(team_fut, league_fut);
    let succeeded = success_count.load(Ordering::Relaxed) > 0;
    let last_err_snapshot = last_err.lock().unwrap_or_else(|p| p.into_inner()).clone();
    if succeeded {
        if let Some(watchdog) = deps.watchdog {
            watchdog.record_success(VALORANT_NEWS_PROVIDER);
        }
    } else if let Some(info) = last_err_snapshot {
        if let Some(watchdog) = deps.watchdog {
            watchdog
                .record_failure(VALORANT_NEWS_PROVIDER, &info.message, info.status)
                .await;
        }
    }

    let store = NewsRepoStoreAdapter(deps.news_repo);
    let mut filter = NewsFilter::new(LeagueCode::Valorant, &store, window);
    let now = DateTime::from_timestamp_millis(window.end_ms).unwrap_or_else(Utc::now);
    let category = if facts_only {
        NewsCategory::ValorantRoster
    } else {
        NewsCategory::ValorantNews
    };

    let mut sections = Vec::new();
    let mut items_to_mark = Vec::new();

    for (sub, candidates) in subs.iter().zip(per_sub_candidates) {
        let spoiler_shield_active = if facts_only {
            false
        } else {
            deps.match_repo
                .has_recent_match_within_hours(
                    LeagueCode::Valorant,
                    &sub.external_team_id,
                    24.0,
                    now,
                )
                .unwrap_or(false)
        };
        let combined = sort_by_published_at_desc(&candidates);
        let mut unseen = Vec::new();
        for item in combined {
            if unseen.len() >= MAX_ITEMS_PER_TEAM {
                break;
            }
            let Some(keys) = filter.filter_item(
                &item.item_key,
                item.url.as_deref(),
                &item.published_at,
                &item.headline,
            ) else {
                continue;
            };
            items_to_mark.push(SeenNewsEntry {
                item_keys: keys,
                category,
                published_at: item.published_at.clone(),
            });
            unseen.push(item);
        }
        if !unseen.is_empty() {
            sections.push(ValorantNewsDigestTeamSection {
                team_id: sub.external_team_id.clone(),
                team_name: sub.canonical_name.clone(),
                spoiler_shield_active,
                items: unseen,
            });
        }
    }

    let mut league_items = Vec::new();
    if facts_only {
        for item in sort_by_published_at_desc(&league_raw) {
            let Some(keys) = filter.filter_item(
                &item.item_key,
                item.url.as_deref(),
                &item.published_at,
                &item.headline,
            ) else {
                continue;
            };
            items_to_mark.push(SeenNewsEntry {
                item_keys: keys,
                category,
                published_at: item.published_at.clone(),
            });
            league_items.push(item);
        }
    }

    CollectedSections {
        sections,
        league_items,
        items_to_mark,
        fetch_succeeded: succeeded,
    }
}

pub async fn run_valorant_news_digest(
    deps: &ValorantNewsDigestDeps<'_>,
) -> Result<ValorantNewsDigestRunResult, BoxError> {
    run_valorant_batch(deps, false).await
}

pub async fn run_valorant_roster_watch(
    deps: &ValorantNewsDigestDeps<'_>,
) -> Result<ValorantNewsDigestRunResult, BoxError> {
    run_valorant_batch(deps, true).await
}

async fn run_valorant_batch(
    deps: &ValorantNewsDigestDeps<'_>,
    facts_only: bool,
) -> Result<ValorantNewsDigestRunResult, BoxError> {
    let now = deps
        .now_provider
        .as_ref()
        .map_or_else(Utc::now, |provider| provider());
    let stream_key = if facts_only {
        NewsStreamKey::ValorantRosterWatch
    } else {
        NewsStreamKey::ValorantDigest
    };
    let label = if facts_only {
        "hourly Valorant confirmed roster watch"
    } else {
        "scheduled Valorant news digest"
    };
    let log_result = NewsStreamLogger::new(deps.guild_id, LeagueCode::Valorant, stream_key, label);

    let subs = deps
        .sub_repo
        .list_subscriptions(deps.guild_id, Some(LeagueCode::Valorant))?;
    if subs.is_empty() {
        log_result.skipped(SkipReason::NoTrackedTeams, 0);
        return Ok(ValorantNewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    }

    let Some(channel_id) = deps
        .settings_repo
        .resolve_news_channel(deps.guild_id, Some(LeagueCode::Valorant))?
    else {
        log_result.skipped(SkipReason::NoTargetChannel, subs.len());
        return Ok(ValorantNewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    };

    let mode = if facts_only {
        NewsReportMode::HourlyWatch
    } else {
        NewsReportMode::Digest
    };
    let store = NewsRepoStoreAdapter(deps.news_repo);
    let window = get_stream_report_window(
        &store,
        deps.guild_id,
        stream_key,
        mode,
        now.timestamp_millis(),
    );
    let collected = collect_valorant_team_sections(deps, &subs, facts_only, window).await;

    if collected.items_to_mark.is_empty() {
        if collected.fetch_succeeded {
            deps.news_repo
                .record_report_run(deps.guild_id, stream_key, now, false)?;
        }
        deps.news_repo
            .prune_older_than_days(SEEN_NEWS_RETENTION_DAYS, now)?;
        log_result.completed(
            subs.len(),
            &channel_id,
            window,
            false,
            0,
            0,
            collected.fetch_succeeded,
        );
        return Ok(ValorantNewsDigestRunResult {
            sent: false,
            channel_id: Some(channel_id),
            item_count: 0,
        });
    }

    let payload = ValorantNewsDigestPayload {
        generated_at: now,
        window_start: DateTime::from_timestamp_millis(window.start_ms),
        sections: collected.sections,
        league_items: if facts_only {
            collected.league_items
        } else {
            Vec::new()
        },
    };
    let embeds = if facts_only {
        build_valorant_roster_watch_embeds(&payload)
    } else {
        build_valorant_news_digest_embeds(&payload)
    };
    let embed_count = embeds.len();
    for embed in embeds {
        deps.dispatcher.send_embed(&channel_id, embed).await?;
    }

    let item_count = collected.items_to_mark.len();
    deps.news_repo
        .mark_seen_many(&collected.items_to_mark, now)?;
    deps.news_repo
        .record_report_run(deps.guild_id, stream_key, now, true)?;
    deps.news_repo
        .prune_older_than_days(SEEN_NEWS_RETENTION_DAYS, now)?;

    log_result.completed(
        subs.len(),
        &channel_id,
        window,
        true,
        item_count,
        embed_count,
        true,
    );

    Ok(ValorantNewsDigestRunResult {
        sent: true,
        channel_id: Some(channel_id),
        item_count,
    })
}
