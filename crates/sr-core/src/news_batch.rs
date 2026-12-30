//! Shared news batching, window resolution, logging, and dedup filtering helpers
//! matching `src/core/newsBatch.ts`.

use std::collections::HashSet;
use std::future::Future;
use std::sync::LazyLock;

use tokio::task::JoinSet;

use crate::domain::{LeagueCode, NewsStreamKey, TeamSubscription};
use crate::http::{limit_concurrency, ConcurrencyLimiter};
use crate::news_dedup::{
    build_news_fingerprint_keys, is_within_report_window, resolve_news_report_window,
    NewsReportWindow, DIGEST_JITTER_TOLERANCE_MINUTES, DIGEST_WINDOW_HOURS,
    HOURLY_WATCH_JITTER_TOLERANCE_MINUTES, HOURLY_WATCH_WINDOW_HOURS,
};
use crate::xml::{format_iso_ms, parse_date_ms};

const MS_PER_MINUTE: i64 = 60 * 1000;
const MS_PER_HOUR: i64 = 60 * MS_PER_MINUTE;

const DIGEST_DEFAULT_WINDOW_MS: i64 = DIGEST_WINDOW_HOURS * MS_PER_HOUR;
const DIGEST_MAX_LOOKBACK_MS: i64 =
    DIGEST_WINDOW_HOURS * MS_PER_HOUR + DIGEST_JITTER_TOLERANCE_MINUTES * MS_PER_MINUTE;

const HOURLY_WATCH_DEFAULT_WINDOW_MS: i64 = HOURLY_WATCH_WINDOW_HOURS * MS_PER_HOUR;
const HOURLY_WATCH_MAX_LOOKBACK_MS: i64 =
    HOURLY_WATCH_WINDOW_HOURS * MS_PER_HOUR + HOURLY_WATCH_JITTER_TOLERANCE_MINUTES * MS_PER_MINUTE;

static NEWS_SLOT: LazyLock<ConcurrencyLimiter> = LazyLock::new(|| limit_concurrency(8));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewsReportMode {
    Digest,
    HourlyWatch,
}

pub fn get_news_report_window(
    mode: NewsReportMode,
    now_ms: i64,
    last_reported_at: Option<&str>,
) -> NewsReportWindow {
    match mode {
        NewsReportMode::Digest => resolve_news_report_window(
            now_ms,
            last_reported_at,
            DIGEST_DEFAULT_WINDOW_MS,
            Some(DIGEST_MAX_LOOKBACK_MS),
        ),
        NewsReportMode::HourlyWatch => resolve_news_report_window(
            now_ms,
            last_reported_at,
            HOURLY_WATCH_DEFAULT_WINDOW_MS,
            Some(HOURLY_WATCH_MAX_LOOKBACK_MS),
        ),
    }
}

/// Minimal persistence trait implemented by `sr-db::NewsRepository`.
pub trait NewsStore: Sync {
    fn get_last_reported_at(&self, guild_id: &str, stream_key: NewsStreamKey) -> Option<String>;
    fn has_seen(&self, item_key: &str) -> bool;

    fn has_seen_any(&self, item_keys: &[String], start: usize) -> bool {
        item_keys.iter().skip(start).any(|k| self.has_seen(k))
    }
}

pub fn get_stream_report_window(
    store: &dyn NewsStore,
    guild_id: &str,
    stream_key: NewsStreamKey,
    mode: NewsReportMode,
    now_ms: i64,
) -> NewsReportWindow {
    let last_reported_at = store.get_last_reported_at(guild_id, stream_key);
    get_news_report_window(mode, now_ms, last_reported_at.as_deref())
}

/// Runs `load` across `subs` with shared concurrency cap of 8 while preserving subscription order.
pub async fn fetch_team_batch<T, F, Fut>(subs: &[TeamSubscription], load: F) -> Vec<T>
where
    T: Send + 'static,
    F: Fn(TeamSubscription, usize) -> Fut,
    Fut: Future<Output = T> + Send + 'static,
{
    if subs.is_empty() {
        return Vec::new();
    }

    let mut set = JoinSet::new();
    for (index, sub) in subs.iter().cloned().enumerate() {
        let fut = load(sub, index);
        let slot = NEWS_SLOT.clone();
        set.spawn(async move {
            let value = slot.run(|| fut).await;
            (index, value)
        });
    }

    let mut indexed = Vec::with_capacity(subs.len());
    while let Some(res) = set.join_next().await {
        if let Ok(pair) = res {
            indexed.push(pair);
        }
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    indexed.into_iter().map(|(_, value)| value).collect()
}

pub trait HasPublishedAt {
    fn published_at(&self) -> &str;
}

pub fn sort_by_published_at_desc<T>(items: &[T]) -> Vec<T>
where
    T: HasPublishedAt + Clone,
{
    if items.is_empty() {
        return Vec::new();
    }
    if items.len() == 1 {
        return vec![items[0].clone()];
    }

    let mut indexed: Vec<(usize, i64)> = items
        .iter()
        .enumerate()
        .map(|(i, item)| (i, parse_date_ms(item.published_at()).unwrap_or(0)))
        .collect();
    indexed.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    indexed.into_iter().map(|(i, _)| items[i].clone()).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    NoTrackedTeams,
    NoTargetChannel,
}

impl SkipReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoTrackedTeams => "no_tracked_teams",
            Self::NoTargetChannel => "no_target_channel",
        }
    }
}

#[derive(Debug, Clone)]
pub enum NewsRunOutcome {
    Skipped {
        reason: SkipReason,
        tracked_teams: usize,
    },
    Completed {
        tracked_teams: usize,
        channel_id: String,
        window: NewsReportWindow,
        sent: bool,
        item_count: usize,
        embeds: usize,
        fetch_succeeded: bool,
    },
}

#[derive(Debug, Clone)]
pub struct NewsStreamLogger {
    guild_id: String,
    league: LeagueCode,
    stream_key: NewsStreamKey,
    label: String,
}

impl NewsStreamLogger {
    pub fn new(
        guild_id: impl Into<String>,
        league: LeagueCode,
        stream_key: NewsStreamKey,
        label: impl Into<String>,
    ) -> Self {
        Self {
            guild_id: guild_id.into(),
            league,
            stream_key,
            label: label.into(),
        }
    }

    pub fn skipped(&self, reason: SkipReason, tracked_teams: usize) {
        log_news_run_result(
            &self.guild_id,
            self.league,
            self.stream_key,
            &self.label,
            NewsRunOutcome::Skipped {
                reason,
                tracked_teams,
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn completed(
        &self,
        tracked_teams: usize,
        channel_id: impl Into<String>,
        window: NewsReportWindow,
        sent: bool,
        item_count: usize,
        embeds: usize,
        fetch_succeeded: bool,
    ) {
        log_news_run_result(
            &self.guild_id,
            self.league,
            self.stream_key,
            &self.label,
            NewsRunOutcome::Completed {
                tracked_teams,
                channel_id: channel_id.into(),
                window,
                sent,
                item_count,
                embeds,
                fetch_succeeded,
            },
        );
    }
}

pub fn log_news_run_result(
    guild_id: &str,
    league: LeagueCode,
    stream_key: NewsStreamKey,
    label: &str,
    outcome: NewsRunOutcome,
) {
    match outcome {
        NewsRunOutcome::Skipped {
            reason,
            tracked_teams,
        } => match reason {
            SkipReason::NoTargetChannel => {
                tracing::warn!(
                    guildId = guild_id,
                    league = league.as_str(),
                    streamKey = stream_key.as_str(),
                    status = "skipped",
                    reason = reason.as_str(),
                    trackedTeams = tracked_teams,
                    sent = false,
                    itemCount = 0usize,
                    "Skipped {label}: no target channel configured"
                );
            }
            SkipReason::NoTrackedTeams => {
                tracing::info!(
                    guildId = guild_id,
                    league = league.as_str(),
                    streamKey = stream_key.as_str(),
                    status = "skipped",
                    reason = reason.as_str(),
                    trackedTeams = tracked_teams,
                    sent = false,
                    itemCount = 0usize,
                    "Skipped {label}: no tracked teams"
                );
            }
        },
        NewsRunOutcome::Completed {
            tracked_teams,
            channel_id,
            window,
            sent,
            item_count,
            embeds,
            fetch_succeeded,
        } => {
            let window_start = format_iso_ms(window.start_ms);
            let window_end = format_iso_ms(window.end_ms);
            let status = if sent || fetch_succeeded {
                "ok"
            } else {
                "failed"
            };
            let reported_items = if sent { item_count } else { 0 };

            if sent {
                tracing::info!(
                    guildId = guild_id,
                    league = league.as_str(),
                    streamKey = stream_key.as_str(),
                    channelId = %channel_id,
                    status,
                    sent,
                    itemCount = reported_items,
                    embeds,
                    trackedTeams = tracked_teams,
                    windowStart = %window_start,
                    windowEnd = %window_end,
                    "Dispatched {label}"
                );
            } else if !fetch_succeeded {
                tracing::warn!(
                    guildId = guild_id,
                    league = league.as_str(),
                    streamKey = stream_key.as_str(),
                    channelId = %channel_id,
                    status,
                    sent,
                    itemCount = reported_items,
                    trackedTeams = tracked_teams,
                    windowStart = %window_start,
                    windowEnd = %window_end,
                    "Completed {label}: all upstream fetches failed"
                );
            } else {
                tracing::info!(
                    guildId = guild_id,
                    league = league.as_str(),
                    streamKey = stream_key.as_str(),
                    channelId = %channel_id,
                    status,
                    sent,
                    itemCount = reported_items,
                    trackedTeams = tracked_teams,
                    windowStart = %window_start,
                    windowEnd = %window_end,
                    "Completed {label}: no new items in report window"
                );
            }
        }
    }
}

/// Filters candidate news articles against the report window, persistent `NewsStore`, and an
/// in-memory cross-item `seen` set using the exact fast-path from `newsBatch.ts`.
pub struct NewsFilter<'a> {
    league: LeagueCode,
    store: &'a dyn NewsStore,
    window: NewsReportWindow,
    seen: HashSet<String>,
}

impl<'a> NewsFilter<'a> {
    pub fn new(league: LeagueCode, store: &'a dyn NewsStore, window: NewsReportWindow) -> Self {
        Self {
            league,
            store,
            window,
            seen: HashSet::new(),
        }
    }

    pub fn with_seen(
        league: LeagueCode,
        store: &'a dyn NewsStore,
        window: NewsReportWindow,
        seen: HashSet<String>,
    ) -> Self {
        Self {
            league,
            store,
            window,
            seen,
        }
    }

    pub fn filter_item(
        &mut self,
        item_key: &str,
        url: Option<&str>,
        published_at: &str,
        headline: &str,
    ) -> Option<Vec<String>> {
        if self.seen.contains(item_key)
            || !is_within_report_window(published_at, &self.window)
            || self.store.has_seen(item_key)
        {
            return None;
        }
        let keys = build_news_fingerprint_keys(self.league, item_key, url, headline);
        if keys.iter().skip(1).any(|k| self.seen.contains(k)) {
            return None;
        }
        if self.store.has_seen_any(&keys, 1) {
            return None;
        }
        for key in &keys {
            self.seen.insert(key.clone());
        }
        Some(keys)
    }

    pub fn into_seen(self) -> HashSet<String> {
        self.seen
    }
}
