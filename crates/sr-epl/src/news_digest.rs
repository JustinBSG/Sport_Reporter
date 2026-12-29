//! EPL scheduled news digest and hourly confirmed transfer watch matching
//! `src/core/eplNewsDigest.ts`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use chrono::{DateTime, Datelike, Duration, Timelike, Utc};
use regex::Regex;
use sr_core::domain::{BoxError, BoxFuture, LeagueCode, NewsCategory, NewsStreamKey};
use sr_core::embed::{Embed, EmbedBuilder, EmbedField};
use sr_core::embed_chunker::{chunk_field_lines, paginate_embed_fields, DISCORD_FIELD_VALUE_MAX};
use sr_core::league_branding::EPL_BRANDING;
use sr_core::news_batch::{
    fetch_team_batch, get_stream_report_window, sort_by_published_at_desc, NewsFilter,
    NewsReportMode, NewsStore, NewsStreamLogger, SkipReason,
};
use sr_core::news_dedup::{is_within_report_window, SEEN_NEWS_RETENTION_DAYS};
use sr_db::{
    MatchRepository, NewsRepository, SeenNewsEntry, SettingsRepository, SubscriptionRepository,
};

use crate::news_provider::{
    fetch_epl_confirmed_transfers, fetch_epl_google_news_rss, fetch_epl_league_transfer_news_rss,
    fetch_epl_team_news, is_confirmed_epl_transfer_headline, EplNewsItem, EplNewsSource,
};

const MAX_ITEMS_PER_TEAM: usize = 5;

static SCORE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b\d+\s*[-–:]\s*\d+\b").expect("valid regex"));
static MATCH_RESULT_VERB_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(beats?|defeats?|thrashes?|edges?|draws?\s+with|holds?\s+off|wins?\s+over)\b",
    )
    .expect("valid regex")
});

/// Minimal embed delivery hook implemented by `sr-engine` / `sr-bot`.
pub trait EmbedSender: Send + Sync {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<String, BoxError>>;
}

/// Minimal health-watchdog hook implemented by `sr-engine` / `sr-bot`.
pub trait HealthRecorder: Send + Sync {
    fn record_success(&self, provider_name: &str);
    fn record_failure<'a>(
        &'a self,
        provider_name: &'a str,
        err: &'a (dyn std::error::Error + Send + Sync + 'static),
    ) -> BoxFuture<'a, ()>;
}

pub type TeamNewsFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<Vec<EplNewsItem>, BoxError>> + Send + Sync>;
pub type TransfersFetcher =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<EplNewsItem>, BoxError>> + Send + Sync>;
pub type GoogleNewsFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<Vec<EplNewsItem>, BoxError>> + Send + Sync>;
pub type LeagueTransfersFetcher =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<EplNewsItem>, BoxError>> + Send + Sync>;
pub type DigestNowProvider = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

struct NewsRepoStore<'a>(&'a NewsRepository);

impl NewsStore for NewsRepoStore<'_> {
    fn get_last_reported_at(&self, guild_id: &str, stream_key: NewsStreamKey) -> Option<String> {
        self.0
            .get_report_state(guild_id, stream_key)
            .ok()
            .flatten()
            .and_then(|s| s.last_reported_at)
    }

    fn has_seen(&self, item_key: &str) -> bool {
        self.0.has_seen(item_key).unwrap_or(false)
    }

    fn has_seen_any(&self, item_keys: &[String], start: usize) -> bool {
        self.0.has_seen_any(item_keys, start).unwrap_or(false)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EplNewsDigestTeamSection {
    pub team_id: String,
    pub team_name: String,
    pub spoiler_shield_active: bool,
    pub items: Vec<EplNewsItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EplNewsDigestPayload {
    pub generated_at: DateTime<Utc>,
    pub window_start: Option<DateTime<Utc>>,
    pub sections: Vec<EplNewsDigestTeamSection>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EplTransferWatchPayload {
    pub generated_at: DateTime<Utc>,
    pub window_start: Option<DateTime<Utc>>,
    pub league_transfers: Vec<EplNewsItem>,
    pub team_sections: Vec<EplNewsDigestTeamSection>,
}

pub struct EplNewsDigestDeps {
    pub guild_id: String,
    pub sub_repo: SubscriptionRepository,
    pub match_repo: MatchRepository,
    pub settings_repo: SettingsRepository,
    pub news_repo: NewsRepository,
    pub dispatcher: Arc<dyn EmbedSender>,
    pub watchdog: Option<Arc<dyn HealthRecorder>>,
    pub fetch_team_news: Option<TeamNewsFetcher>,
    pub fetch_confirmed_transfers: Option<TransfersFetcher>,
    pub fetch_google_news: Option<GoogleNewsFetcher>,
    pub fetch_league_transfer_news: Option<LeagueTransfersFetcher>,
    pub now_provider: Option<DigestNowProvider>,
}

pub struct EplTransferWatchDeps {
    pub guild_id: String,
    pub sub_repo: SubscriptionRepository,
    pub match_repo: Option<MatchRepository>,
    pub settings_repo: SettingsRepository,
    pub news_repo: NewsRepository,
    pub dispatcher: Arc<dyn EmbedSender>,
    pub watchdog: Option<Arc<dyn HealthRecorder>>,
    pub fetch_confirmed_transfers: Option<TransfersFetcher>,
    pub fetch_google_news: Option<GoogleNewsFetcher>,
    pub fetch_league_transfer_news: Option<LeagueTransfersFetcher>,
    pub now_provider: Option<DigestNowProvider>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EplNewsDigestRunResult {
    pub sent: bool,
    pub channel_id: Option<String>,
    pub item_count: usize,
}

pub fn format_hkt_timestamp_label(now: DateTime<Utc>) -> String {
    let hkt = now + Duration::hours(8);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02} HKT",
        hkt.year(),
        hkt.month(),
        hkt.day(),
        hkt.hour(),
        hkt.minute()
    )
}

pub fn apply_epl_news_spoiler_shield(headline: &str, has_recent_match: bool) -> String {
    let clean = headline.replace("||", "");
    let clean = clean.trim();
    if clean.is_empty() {
        return String::new();
    }
    let has_explicit_result = SCORE_RE.is_match(clean) || MATCH_RESULT_VERB_RE.is_match(clean);
    if has_recent_match || has_explicit_result {
        format!("||{clean}||")
    } else {
        clean.to_owned()
    }
}

fn format_news_line(item: &EplNewsItem, spoiler_shield: bool) -> String {
    let safe_headline = apply_epl_news_spoiler_shield(&item.headline, spoiler_shield);
    let tag = if item.source == EplNewsSource::GoogleNews {
        "**[News]** "
    } else {
        ""
    };
    match item.url.as_deref() {
        Some(url) => format!("• {tag}{safe_headline} ([link]({url}))"),
        None => format!("• {tag}{safe_headline}"),
    }
}

pub fn build_epl_news_digest_embeds(payload: &EplNewsDigestPayload) -> Vec<Embed> {
    let branding = EPL_BRANDING;
    let mut fields = Vec::new();

    for section in &payload.sections {
        let lines: Vec<String> = section
            .items
            .iter()
            .map(|item| format_news_line(item, section.spoiler_shield_active))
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
            fields.push(EmbedField::new(
                if idx == 0 {
                    base_name.clone()
                } else {
                    format!("{} (cont.)", section.team_name)
                },
                value,
            ));
        }
    }

    let ts_label = format_hkt_timestamp_label(payload.generated_at);
    let window_label = match payload.window_start {
        Some(start) => format!("{} → {ts_label}", format_hkt_timestamp_label(start)),
        None => ts_label,
    };
    let timestamp = payload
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
                    "{} [EPL] Scheduled Digest — Team News & RSS{page_suffix}",
                    branding.emoji
                ))
                .description(format!(
                    "Scheduled update ({window_label}). Articles within 24h of kickoff are spoiler-shielded."
                ))
                .footer("English Premier League • Digest • 09:00 & 21:00 HKT")
                .timestamp(timestamp.clone())
        },
        &fields,
    )
    .into_iter()
    .map(EmbedBuilder::build)
    .collect()
}

pub fn build_epl_transfer_watch_embeds(payload: &EplTransferWatchPayload) -> Vec<Embed> {
    let branding = EPL_BRANDING;
    let mut fields = Vec::new();

    if !payload.league_transfers.is_empty() {
        let only_espn = payload
            .league_transfers
            .iter()
            .all(|item| item.source == EplNewsSource::EspnTransfer);
        let base_name = if only_espn {
            "Premier League — Confirmed Moves (ESPN)"
        } else {
            "Premier League — Confirmed Moves"
        };
        let lines: Vec<String> = payload
            .league_transfers
            .iter()
            .map(|item| format_news_line(item, false))
            .collect();
        for (idx, value) in chunk_field_lines(&lines, DISCORD_FIELD_VALUE_MAX)
            .into_iter()
            .enumerate()
        {
            fields.push(EmbedField::new(
                if idx == 0 {
                    base_name.to_owned()
                } else {
                    format!("{base_name} (cont.)")
                },
                value,
            ));
        }
    }

    for section in &payload.team_sections {
        let lines: Vec<String> = section
            .items
            .iter()
            .map(|item| format_news_line(item, false))
            .collect();
        if lines.is_empty() {
            continue;
        }
        for (idx, value) in chunk_field_lines(&lines, DISCORD_FIELD_VALUE_MAX)
            .into_iter()
            .enumerate()
        {
            fields.push(EmbedField::new(
                if idx == 0 {
                    format!("{} — Transfers & Signings", section.team_name)
                } else {
                    format!("{} (cont.)", section.team_name)
                },
                value,
            ));
        }
    }

    let ts_label = format_hkt_timestamp_label(payload.generated_at);
    let window_label = match payload.window_start {
        Some(start) => format!("{} → {ts_label}", format_hkt_timestamp_label(start)),
        None => ts_label,
    };
    let timestamp = payload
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
                    "{} [EPL] Confirmed Transfers & Signings{page_suffix}",
                    branding.emoji
                ))
                .description(format!("Hourly confirmed-facts update ({window_label})."))
                .footer("English Premier League • Hourly Transfer Watch")
                .timestamp(timestamp.clone())
        },
        &fields,
    )
    .into_iter()
    .map(EmbedBuilder::build)
    .collect()
}

pub async fn run_epl_news_digest(
    deps: EplNewsDigestDeps,
) -> Result<EplNewsDigestRunResult, BoxError> {
    let now = deps.now_provider.as_ref().map_or_else(Utc::now, |f| f());
    let log_result = NewsStreamLogger::new(
        &deps.guild_id,
        LeagueCode::Epl,
        NewsStreamKey::EplDigest,
        "scheduled EPL news digest",
    );

    let subs = deps
        .sub_repo
        .list_subscriptions(&deps.guild_id, Some(LeagueCode::Epl))?;
    if subs.is_empty() {
        log_result.skipped(SkipReason::NoTrackedTeams, 0);
        return Ok(EplNewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    }

    let Some(channel_id) = deps
        .settings_repo
        .resolve_news_channel(&deps.guild_id, Some(LeagueCode::Epl))?
    else {
        log_result.skipped(SkipReason::NoTargetChannel, subs.len());
        return Ok(EplNewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    };

    let store = NewsRepoStore(&deps.news_repo);
    let window = get_stream_report_window(
        &store,
        &deps.guild_id,
        NewsStreamKey::EplDigest,
        NewsReportMode::Digest,
        now.timestamp_millis(),
    );

    let fetch_espn: TeamNewsFetcher = deps.fetch_team_news.clone().unwrap_or_else(|| {
        Arc::new(|team_id| Box::pin(async move { fetch_epl_team_news(&team_id, 8, None).await }))
    });
    let has_custom_google = deps.fetch_google_news.is_some();
    let fetch_google: GoogleNewsFetcher = deps.fetch_google_news.clone().unwrap_or_else(|| {
        Arc::new(|team_name| {
            Box::pin(async move { fetch_epl_google_news_rss(&team_name, 20, None).await })
        })
    });

    let espn_success = Arc::new(AtomicUsize::new(0));
    let espn_err: Arc<Mutex<Option<BoxError>>> = Arc::new(Mutex::new(None));

    let espn_per_sub = {
        let espn_success = Arc::clone(&espn_success);
        let espn_err = Arc::clone(&espn_err);
        fetch_team_batch(&subs, move |sub, _| {
            let fetch_espn = Arc::clone(&fetch_espn);
            let espn_success = Arc::clone(&espn_success);
            let espn_err = Arc::clone(&espn_err);
            async move {
                match fetch_espn(sub.external_team_id.clone()).await {
                    Ok(items) => {
                        espn_success.fetch_add(1, Ordering::Relaxed);
                        items
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, team_id = %sub.external_team_id, "Failed fetching EPL team news");
                        *espn_err.lock().unwrap_or_else(|p| p.into_inner()) = Some(err);
                        Vec::new()
                    }
                }
            }
        })
        .await
    };

    let espn_ok_count = espn_success.load(Ordering::Relaxed);
    let last_espn_err = espn_err.lock().unwrap_or_else(|p| p.into_inner()).take();
    if espn_ok_count > 0 {
        if let Some(ref w) = deps.watchdog {
            w.record_success("espn-epl-news");
        }
    } else if let Some(err) = last_espn_err {
        if let Some(ref w) = deps.watchdog {
            w.record_failure("espn-epl-news", err.as_ref()).await;
        }
    }

    let google_attempted = Arc::new(AtomicBool::new(false));
    let google_success = Arc::new(AtomicUsize::new(0));
    let google_err: Arc<Mutex<Option<BoxError>>> = Arc::new(Mutex::new(None));
    let espn_per_sub = Arc::new(espn_per_sub);

    let articles = {
        let google_attempted = Arc::clone(&google_attempted);
        let google_success = Arc::clone(&google_success);
        let google_err = Arc::clone(&google_err);
        let espn_per_sub = Arc::clone(&espn_per_sub);
        fetch_team_batch(&subs, move |sub, i| {
            let fetch_google = Arc::clone(&fetch_google);
            let google_attempted = Arc::clone(&google_attempted);
            let google_success = Arc::clone(&google_success);
            let google_err = Arc::clone(&google_err);
            let espn_items = espn_per_sub[i].clone();
            async move {
                let fresh_espn_count = espn_items
                    .iter()
                    .filter(|item| is_within_report_window(&item.published_at, &window))
                    .count();
                if fresh_espn_count < MAX_ITEMS_PER_TEAM || has_custom_google {
                    google_attempted.store(true, Ordering::Relaxed);
                    match fetch_google(sub.canonical_name.clone()).await {
                        Ok(google_items) => {
                            google_success.fetch_add(1, Ordering::Relaxed);
                            let mut combined = espn_items;
                            combined.extend(google_items);
                            combined
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, team_id = %sub.external_team_id, "Failed fetching EPL Google News RSS");
                            *google_err.lock().unwrap_or_else(|p| p.into_inner()) = Some(err);
                            espn_items
                        }
                    }
                } else {
                    espn_items
                }
            }
        })
        .await
    };

    let google_ok_count = google_success.load(Ordering::Relaxed);
    let last_google_err = google_err.lock().unwrap_or_else(|p| p.into_inner()).take();
    if google_attempted.load(Ordering::Relaxed) {
        if google_ok_count > 0 {
            if let Some(ref w) = deps.watchdog {
                w.record_success("epl-google-news-rss");
            }
        } else if let Some(err) = last_google_err {
            if let Some(ref w) = deps.watchdog {
                w.record_failure("epl-google-news-rss", err.as_ref()).await;
            }
        }
    }

    let mut sections = Vec::new();
    let mut items_to_mark: Vec<SeenNewsEntry> = Vec::new();
    let mut filter = NewsFilter::new(LeagueCode::Epl, &store, window);

    for (i, sub) in subs.iter().enumerate() {
        let spoiler_shield_active = deps.match_repo.has_recent_match_within_hours(
            LeagueCode::Epl,
            &sub.external_team_id,
            24.0,
            now,
        )?;
        let sorted_articles = sort_by_published_at_desc(&articles[i]);
        let mut unseen = Vec::new();
        for item in sorted_articles {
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
                category: NewsCategory::EplNews,
                published_at: item.published_at.clone(),
            });
            unseen.push(item);
        }
        if !unseen.is_empty() {
            sections.push(EplNewsDigestTeamSection {
                team_id: sub.external_team_id.clone(),
                team_name: sub.canonical_name.clone(),
                spoiler_shield_active,
                items: unseen,
            });
        }
    }

    if items_to_mark.is_empty() {
        let fetch_succeeded = espn_ok_count > 0 || google_ok_count > 0;
        if fetch_succeeded {
            deps.news_repo.record_report_run(
                &deps.guild_id,
                NewsStreamKey::EplDigest,
                now,
                false,
            )?;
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
            fetch_succeeded,
        );
        return Ok(EplNewsDigestRunResult {
            sent: false,
            channel_id: Some(channel_id),
            item_count: 0,
        });
    }

    let embeds = build_epl_news_digest_embeds(&EplNewsDigestPayload {
        generated_at: now,
        window_start: DateTime::<Utc>::from_timestamp_millis(window.start_ms),
        sections,
    });
    let embed_count = embeds.len();
    for embed in embeds {
        deps.dispatcher.send_embed(&channel_id, embed).await?;
    }

    let item_count = items_to_mark.len();
    deps.news_repo.mark_seen_many(&items_to_mark, now)?;
    deps.news_repo
        .record_report_run(&deps.guild_id, NewsStreamKey::EplDigest, now, true)?;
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

    Ok(EplNewsDigestRunResult {
        sent: true,
        channel_id: Some(channel_id),
        item_count,
    })
}

pub async fn run_epl_transfer_watch(
    deps: EplTransferWatchDeps,
) -> Result<EplNewsDigestRunResult, BoxError> {
    let now = deps.now_provider.as_ref().map_or_else(Utc::now, |f| f());
    let log_result = NewsStreamLogger::new(
        &deps.guild_id,
        LeagueCode::Epl,
        NewsStreamKey::EplTransferWatch,
        "hourly EPL confirmed transfer & signing watch",
    );

    let subs = deps
        .sub_repo
        .list_subscriptions(&deps.guild_id, Some(LeagueCode::Epl))?;
    if subs.is_empty() {
        log_result.skipped(SkipReason::NoTrackedTeams, 0);
        return Ok(EplNewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    }

    let Some(channel_id) = deps
        .settings_repo
        .resolve_news_channel(&deps.guild_id, Some(LeagueCode::Epl))?
    else {
        log_result.skipped(SkipReason::NoTargetChannel, subs.len());
        return Ok(EplNewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    };

    let store = NewsRepoStore(&deps.news_repo);
    let window = get_stream_report_window(
        &store,
        &deps.guild_id,
        NewsStreamKey::EplTransferWatch,
        NewsReportMode::HourlyWatch,
        now.timestamp_millis(),
    );

    let fetch_transfers: TransfersFetcher =
        deps.fetch_confirmed_transfers.clone().unwrap_or_else(|| {
            Arc::new(|| Box::pin(async { fetch_epl_confirmed_transfers(50, None).await }))
        });
    let has_custom_google = deps.fetch_google_news.is_some();
    let has_custom_league_transfers = deps.fetch_league_transfer_news.is_some();
    let fetch_google: GoogleNewsFetcher = deps.fetch_google_news.clone().unwrap_or_else(|| {
        Arc::new(|team_name| {
            Box::pin(async move { fetch_epl_google_news_rss(&team_name, 20, None).await })
        })
    });
    let fetch_league_transfers: LeagueTransfersFetcher =
        deps.fetch_league_transfer_news.clone().unwrap_or_else(|| {
            if has_custom_google {
                Arc::new(|| Box::pin(async { Ok(Vec::new()) }))
            } else {
                Arc::new(|| Box::pin(async { fetch_epl_league_transfer_news_rss(30, None).await }))
            }
        });

    let espn_success = Arc::new(AtomicUsize::new(0));
    let google_success = Arc::new(AtomicUsize::new(0));
    let google_err: Arc<Mutex<Option<BoxError>>> = Arc::new(Mutex::new(None));

    let watchdog = deps.watchdog.clone();
    let espn_fut = {
        let espn_success = Arc::clone(&espn_success);
        async move {
            match fetch_transfers().await {
                Ok(items) => {
                    espn_success.fetch_add(1, Ordering::Relaxed);
                    if let Some(ref w) = watchdog {
                        w.record_success("espn-epl-news");
                    }
                    items
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Failed fetching ESPN EPL confirmed transfers");
                    if let Some(ref w) = watchdog {
                        w.record_failure("espn-epl-news", err.as_ref()).await;
                    }
                    Vec::new()
                }
            }
        }
    };

    let league_google_fut = {
        let google_success = Arc::clone(&google_success);
        let google_err = Arc::clone(&google_err);
        async move {
            match fetch_league_transfers().await {
                Ok(items) => {
                    if !has_custom_google || has_custom_league_transfers {
                        google_success.fetch_add(1, Ordering::Relaxed);
                    }
                    items
                        .into_iter()
                        .filter(|item| is_confirmed_epl_transfer_headline(&item.headline))
                        .collect::<Vec<_>>()
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Failed fetching league-wide EPL transfer Google News RSS");
                    *google_err.lock().unwrap_or_else(|p| p.into_inner()) = Some(err);
                    Vec::new()
                }
            }
        }
    };

    let team_moves_fut = {
        let google_success = Arc::clone(&google_success);
        let google_err = Arc::clone(&google_err);
        let subs_ref = &subs;
        async move {
            fetch_team_batch(subs_ref, move |sub, _| {
                let fetch_google = Arc::clone(&fetch_google);
                let google_success = Arc::clone(&google_success);
                let google_err = Arc::clone(&google_err);
                async move {
                    match fetch_google(sub.canonical_name.clone()).await {
                        Ok(google_items) => {
                            google_success.fetch_add(1, Ordering::Relaxed);
                            google_items
                                .into_iter()
                                .filter(|item| is_confirmed_epl_transfer_headline(&item.headline))
                                .collect::<Vec<_>>()
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, team_id = %sub.external_team_id, "Failed fetching EPL Google News RSS");
                            *google_err.lock().unwrap_or_else(|p| p.into_inner()) = Some(err);
                            Vec::new()
                        }
                    }
                }
            })
            .await
        }
    };

    let (espn_transfers, league_google_raw, team_moves) =
        tokio::join!(espn_fut, league_google_fut, team_moves_fut);

    let espn_ok_count = espn_success.load(Ordering::Relaxed);
    let google_ok_count = google_success.load(Ordering::Relaxed);
    let last_google_err = google_err.lock().unwrap_or_else(|p| p.into_inner()).take();
    if google_ok_count > 0 {
        if let Some(ref w) = deps.watchdog {
            w.record_success("epl-google-news-rss");
        }
    } else if let Some(err) = last_google_err {
        if let Some(ref w) = deps.watchdog {
            w.record_failure("epl-google-news-rss", err.as_ref()).await;
        }
    }

    let mut filter = NewsFilter::new(LeagueCode::Epl, &store, window);
    let mut items_to_mark: Vec<SeenNewsEntry> = Vec::new();

    let mut league_transfers = Vec::new();
    for item in sort_by_published_at_desc(&espn_transfers) {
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
            category: NewsCategory::EplTransfer,
            published_at: item.published_at.clone(),
        });
        league_transfers.push(item);
    }

    let mut team_sections = Vec::new();
    for (i, sub) in subs.iter().enumerate() {
        let mut unseen = Vec::new();
        for item in sort_by_published_at_desc(&team_moves[i]) {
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
                category: NewsCategory::EplTransfer,
                published_at: item.published_at.clone(),
            });
            unseen.push(item);
        }
        if !unseen.is_empty() {
            team_sections.push(EplNewsDigestTeamSection {
                team_id: sub.external_team_id.clone(),
                team_name: sub.canonical_name.clone(),
                spoiler_shield_active: false,
                items: unseen,
            });
        }
    }

    for item in sort_by_published_at_desc(&league_google_raw) {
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
            category: NewsCategory::EplTransfer,
            published_at: item.published_at.clone(),
        });
        league_transfers.push(item);
    }

    if items_to_mark.is_empty() {
        let fetch_succeeded = espn_ok_count > 0 || google_ok_count > 0;
        if fetch_succeeded {
            deps.news_repo.record_report_run(
                &deps.guild_id,
                NewsStreamKey::EplTransferWatch,
                now,
                false,
            )?;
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
            fetch_succeeded,
        );
        return Ok(EplNewsDigestRunResult {
            sent: false,
            channel_id: Some(channel_id),
            item_count: 0,
        });
    }

    let embeds = build_epl_transfer_watch_embeds(&EplTransferWatchPayload {
        generated_at: now,
        window_start: DateTime::<Utc>::from_timestamp_millis(window.start_ms),
        league_transfers,
        team_sections,
    });
    let embed_count = embeds.len();
    for embed in embeds {
        deps.dispatcher.send_embed(&channel_id, embed).await?;
    }

    let item_count = items_to_mark.len();
    deps.news_repo.mark_seen_many(&items_to_mark, now)?;
    deps.news_repo
        .record_report_run(&deps.guild_id, NewsStreamKey::EplTransferWatch, now, true)?;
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

    Ok(EplNewsDigestRunResult {
        sent: true,
        channel_id: Some(channel_id),
        item_count,
    })
}
