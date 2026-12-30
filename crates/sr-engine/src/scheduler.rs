//! Adaptive polling scheduler matching `src/core/scheduler.ts`, including Tier 1 quiet idle
//! logging at `debug` level and serialized news digest / trade watch execution.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sr_core::domain::{BoxError, BoxFuture, LeagueProvider};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::health_watchdog::{HealthWatchdog, NowProvider};
use crate::match_evaluator::MatchEvaluatorOps;

pub const DEFAULT_SCHEDULE_SYNC_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
pub const DEFAULT_ACTIVE_POLL_INTERVAL: Duration = Duration::from_secs(150);
pub const DEFAULT_FAST_POLL_INTERVAL: Duration = Duration::from_secs(25);
pub const DEFAULT_NEWS_DIGEST_CHECK_INTERVAL: Duration = Duration::from_secs(60);
pub const DEFAULT_DAILY_BACKUP_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
pub const DEFAULT_HOURLY_TRADE_CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
pub const DEFAULT_SYNC_DAYS_AHEAD: u32 = 7;

const SIXTY_SECONDS_MS: i64 = 60 * 1000;
const HKT_OFFSET_MS: i64 = 8 * 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PollingMode {
    #[serde(rename = "normal")]
    Normal,
    #[serde(rename = "fast-closing")]
    FastClosing,
}

impl PollingMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::FastClosing => "fast-closing",
        }
    }
}

pub type DailyBackupHook = Arc<dyn Fn() -> BoxFuture<'static, Result<(), BoxError>> + Send + Sync>;
pub type NewsDigestHook =
    Arc<dyn Fn(DateTime<Utc>) -> BoxFuture<'static, Result<(), BoxError>> + Send + Sync>;
pub type HourlyTradeWatchHook =
    Arc<dyn Fn(DateTime<Utc>) -> BoxFuture<'static, Result<(), BoxError>> + Send + Sync>;

pub struct SchedulerOptions {
    pub guild_id: String,
    pub providers: Vec<Arc<dyn LeagueProvider>>,
    pub evaluator: Arc<dyn MatchEvaluatorOps>,
    pub watchdog: Option<Arc<HealthWatchdog>>,
    pub on_daily_backup: Option<DailyBackupHook>,
    pub on_news_digest: Option<NewsDigestHook>,
    pub on_hourly_trade_watch: Option<HourlyTradeWatchHook>,
    pub schedule_sync_interval: Option<Duration>,
    pub active_poll_interval: Option<Duration>,
    pub fast_poll_interval: Option<Duration>,
    pub daily_backup_interval: Option<Duration>,
    pub news_digest_check_interval: Option<Duration>,
    pub hourly_trade_check_interval: Option<Duration>,
    pub now_provider: Option<NowProvider>,
}

/// Returns the HKT digest slot key during `09:00..09:14` or `21:00..21:14` HKT, else `None`.
pub fn get_hkt_digest_slot_key(now: DateTime<Utc>) -> Option<String> {
    let hkt_ms = now.timestamp_millis() + HKT_OFFSET_MS;
    let total_minutes = hkt_ms.div_euclid(SIXTY_SECONDS_MS);
    let minute_of_day = total_minutes.rem_euclid(1440);
    let hour = minute_of_day / 60;
    let minute = minute_of_day % 60;
    if (hour != 9 && hour != 21) || minute >= 15 {
        return None;
    }
    let ymd = Utc
        .timestamp_millis_opt(hkt_ms)
        .single()?
        .format("%Y-%m-%d");
    Some(format!("{ymd}@{hour:02}:00-HKT"))
}

fn summarize_batch_status(succeeded: usize, failed: usize) -> &'static str {
    if failed == 0 {
        "ok"
    } else if succeeded == 0 {
        "failed"
    } else {
        "partial_failure"
    }
}

struct ResetFlag<'a>(&'a AtomicBool);

impl Drop for ResetFlag<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

struct SchedulerInner {
    guild_id: String,
    providers: Vec<Arc<dyn LeagueProvider>>,
    evaluator: Arc<dyn MatchEvaluatorOps>,
    watchdog: Option<Arc<HealthWatchdog>>,
    on_daily_backup: Option<DailyBackupHook>,
    on_news_digest: Option<NewsDigestHook>,
    on_hourly_trade_watch: Option<HourlyTradeWatchHook>,
    schedule_sync_interval: Duration,
    active_poll_interval: Duration,
    fast_poll_interval: Duration,
    daily_backup_interval: Duration,
    news_digest_check_interval: Duration,
    hourly_trade_check_interval: Duration,
    now_provider: NowProvider,
    syncing: AtomicBool,
    polling: AtomicBool,
    backing_up: AtomicBool,
    digesting: AtomicBool,
    trade_watching: AtomicBool,
    stopped: AtomicBool,
    stop_notify: Notify,
    news_mutex: tokio::sync::Mutex<()>,
    last_digest_slot_key: Mutex<Option<String>>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

#[derive(Clone)]
pub struct AdaptiveScheduler {
    inner: Arc<SchedulerInner>,
}

impl AdaptiveScheduler {
    pub fn new(options: SchedulerOptions) -> Self {
        Self {
            inner: Arc::new(SchedulerInner {
                guild_id: options.guild_id,
                providers: options.providers,
                evaluator: options.evaluator,
                watchdog: options.watchdog,
                on_daily_backup: options.on_daily_backup,
                on_news_digest: options.on_news_digest,
                on_hourly_trade_watch: options.on_hourly_trade_watch,
                schedule_sync_interval: options
                    .schedule_sync_interval
                    .unwrap_or(DEFAULT_SCHEDULE_SYNC_INTERVAL),
                active_poll_interval: options
                    .active_poll_interval
                    .unwrap_or(DEFAULT_ACTIVE_POLL_INTERVAL),
                fast_poll_interval: options
                    .fast_poll_interval
                    .unwrap_or(DEFAULT_FAST_POLL_INTERVAL),
                daily_backup_interval: options
                    .daily_backup_interval
                    .unwrap_or(DEFAULT_DAILY_BACKUP_INTERVAL),
                news_digest_check_interval: options
                    .news_digest_check_interval
                    .unwrap_or(DEFAULT_NEWS_DIGEST_CHECK_INTERVAL),
                hourly_trade_check_interval: options
                    .hourly_trade_check_interval
                    .unwrap_or(DEFAULT_HOURLY_TRADE_CHECK_INTERVAL),
                now_provider: options.now_provider.unwrap_or_else(|| Arc::new(Utc::now)),
                syncing: AtomicBool::new(false),
                polling: AtomicBool::new(false),
                backing_up: AtomicBool::new(false),
                digesting: AtomicBool::new(false),
                trade_watching: AtomicBool::new(false),
                stopped: AtomicBool::new(false),
                stop_notify: Notify::new(),
                news_mutex: tokio::sync::Mutex::new(()),
                last_digest_slot_key: Mutex::new(None),
                tasks: Mutex::new(Vec::new()),
            }),
        }
    }

    pub async fn run_exclusive_news_task<T, F, Fut>(&self, task: F) -> T
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = T>,
    {
        let _guard = self.inner.news_mutex.lock().await;
        task().await
    }

    pub fn get_polling_mode(&self) -> PollingMode {
        if self
            .inner
            .evaluator
            .has_fast_poll_match(&self.inner.guild_id, None)
        {
            PollingMode::FastClosing
        } else {
            PollingMode::Normal
        }
    }

    fn get_next_poll_interval(&self) -> Duration {
        match self.get_polling_mode() {
            PollingMode::FastClosing => self.inner.fast_poll_interval,
            PollingMode::Normal => self.inner.active_poll_interval,
        }
    }

    pub fn start(&self) {
        self.stop();
        self.inner.stopped.store(false, Ordering::SeqCst);

        let mut handles = Vec::new();

        // Initial schedule sync + adaptive active-poll loop.
        let poll_sched = self.clone();
        handles.push(tokio::spawn(async move {
            poll_sched.run_schedule_sync().await;
            if poll_sched.inner.stopped.load(Ordering::SeqCst) {
                return;
            }
            poll_sched.run_active_poll().await;

            while !poll_sched.inner.stopped.load(Ordering::SeqCst) {
                let delay = poll_sched.get_next_poll_interval();
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {
                        if !poll_sched.inner.stopped.load(Ordering::SeqCst) {
                            poll_sched.run_active_poll().await;
                        }
                    }
                    _ = poll_sched.inner.stop_notify.notified() => break,
                }
            }
        }));

        // Periodic schedule sync loop.
        let sync_sched = self.clone();
        let sync_interval = self.inner.schedule_sync_interval;
        handles.push(tokio::spawn(async move {
            while !sync_sched.inner.stopped.load(Ordering::SeqCst) {
                tokio::select! {
                    _ = tokio::time::sleep(sync_interval) => {
                        if !sync_sched.inner.stopped.load(Ordering::SeqCst) {
                            sync_sched.run_schedule_sync().await;
                        }
                    }
                    _ = sync_sched.inner.stop_notify.notified() => break,
                }
            }
        }));

        if self.inner.on_daily_backup.is_some() {
            let sched = self.clone();
            let interval = self.inner.daily_backup_interval;
            handles.push(tokio::spawn(async move {
                sched.run_daily_backup_task().await;
                while !sched.inner.stopped.load(Ordering::SeqCst) {
                    tokio::select! {
                        _ = tokio::time::sleep(interval) => {
                            if !sched.inner.stopped.load(Ordering::SeqCst) {
                                sched.run_daily_backup_task().await;
                            }
                        }
                        _ = sched.inner.stop_notify.notified() => break,
                    }
                }
            }));
        }

        if self.inner.on_news_digest.is_some() {
            let sched = self.clone();
            let interval = self.inner.news_digest_check_interval;
            handles.push(tokio::spawn(async move {
                sched.run_news_digest_if_due(None).await;
                while !sched.inner.stopped.load(Ordering::SeqCst) {
                    tokio::select! {
                        _ = tokio::time::sleep(interval) => {
                            if !sched.inner.stopped.load(Ordering::SeqCst) {
                                sched.run_news_digest_if_due(None).await;
                            }
                        }
                        _ = sched.inner.stop_notify.notified() => break,
                    }
                }
            }));
        }

        if self.inner.on_hourly_trade_watch.is_some() {
            let sched = self.clone();
            let interval = self.inner.hourly_trade_check_interval;
            handles.push(tokio::spawn(async move {
                sched.run_hourly_trade_watch(None).await;
                while !sched.inner.stopped.load(Ordering::SeqCst) {
                    tokio::select! {
                        _ = tokio::time::sleep(interval) => {
                            if !sched.inner.stopped.load(Ordering::SeqCst) {
                                sched.run_hourly_trade_watch(None).await;
                            }
                        }
                        _ = sched.inner.stop_notify.notified() => break,
                    }
                }
            }));
        }

        let mut tasks = self.inner.tasks.lock().unwrap_or_else(|p| p.into_inner());
        *tasks = handles;
    }

    pub fn stop(&self) {
        self.inner.stopped.store(true, Ordering::SeqCst);
        self.inner.stop_notify.notify_waiters();
        let mut tasks = self.inner.tasks.lock().unwrap_or_else(|p| p.into_inner());
        for handle in tasks.drain(..) {
            handle.abort();
        }
    }

    pub async fn run_hourly_trade_watch(&self, now_input: Option<DateTime<Utc>>) -> bool {
        let Some(on_hourly_trade_watch) = self.inner.on_hourly_trade_watch.as_ref() else {
            return false;
        };
        if self.inner.stopped.load(Ordering::SeqCst) {
            return false;
        }
        if self
            .inner
            .trade_watching
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return false;
        }
        let _flag = ResetFlag(&self.inner.trade_watching);
        let now = now_input.unwrap_or_else(|| (self.inner.now_provider)());
        let started_at = Instant::now();

        match self
            .run_exclusive_news_task(|| on_hourly_trade_watch(now))
            .await
        {
            Ok(()) => {
                tracing::info!(
                    guildId = %self.inner.guild_id,
                    operation = "hourly_trade_watch",
                    status = "ok",
                    durationMs = started_at.elapsed().as_millis() as u64,
                    "Completed hourly confirmed trade & signing watch"
                );
                true
            }
            Err(err) => {
                tracing::error!(
                    error = %err,
                    guildId = %self.inner.guild_id,
                    operation = "hourly_trade_watch",
                    status = "failed",
                    durationMs = started_at.elapsed().as_millis() as u64,
                    "Failed hourly confirmed trade & signing watch task"
                );
                false
            }
        }
    }

    pub async fn run_news_digest_if_due(&self, now_input: Option<DateTime<Utc>>) -> bool {
        let Some(on_news_digest) = self.inner.on_news_digest.as_ref() else {
            return false;
        };
        if self.inner.stopped.load(Ordering::SeqCst) {
            return false;
        }
        if self
            .inner
            .digesting
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return false;
        }
        let _flag = ResetFlag(&self.inner.digesting);
        let now = now_input.unwrap_or_else(|| (self.inner.now_provider)());
        let Some(slot_key) = get_hkt_digest_slot_key(now) else {
            return false;
        };
        {
            let mut last = self
                .inner
                .last_digest_slot_key
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            if last.as_deref() == Some(slot_key.as_str()) {
                return false;
            }
            *last = Some(slot_key.clone());
        }

        let started_at = Instant::now();
        match self.run_exclusive_news_task(|| on_news_digest(now)).await {
            Ok(()) => {
                tracing::info!(
                    guildId = %self.inner.guild_id,
                    operation = "news_digest",
                    slotKey = %slot_key,
                    status = "ok",
                    durationMs = started_at.elapsed().as_millis() as u64,
                    "Completed scheduled news digest"
                );
                true
            }
            Err(err) => {
                tracing::error!(
                    error = %err,
                    guildId = %self.inner.guild_id,
                    operation = "news_digest",
                    slotKey = %slot_key,
                    status = "failed",
                    durationMs = started_at.elapsed().as_millis() as u64,
                    "Failed scheduled news digest task"
                );
                false
            }
        }
    }

    pub async fn run_daily_backup_task(&self) {
        let Some(on_daily_backup) = self.inner.on_daily_backup.as_ref() else {
            return;
        };
        if self.inner.stopped.load(Ordering::SeqCst) {
            return;
        }
        if self
            .inner
            .backing_up
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let _flag = ResetFlag(&self.inner.backing_up);
        if let Err(err) = on_daily_backup().await {
            tracing::error!(
                error = %err,
                guildId = %self.inner.guild_id,
                operation = "daily_backup",
                status = "failed",
                "Failed daily SQLite backup task"
            );
        }
    }

    pub async fn run_schedule_sync(&self) {
        if self.inner.stopped.load(Ordering::SeqCst) {
            return;
        }
        if self
            .inner
            .syncing
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let _flag = ResetFlag(&self.inner.syncing);
        let started_at = Instant::now();
        let mut succeeded_count = 0usize;
        let mut failed_count = 0usize;
        let mut total_synced = 0usize;
        let now = (self.inner.now_provider)();

        for provider in &self.inner.providers {
            match self
                .inner
                .evaluator
                .sync_schedule(provider.as_ref(), DEFAULT_SYNC_DAYS_AHEAD, now)
                .await
            {
                Ok(synced_count) => {
                    succeeded_count += 1;
                    total_synced += synced_count;
                    if let Some(watchdog) = self.inner.watchdog.as_ref() {
                        watchdog.record_success(provider.name());
                    }
                    tracing::info!(
                        provider = provider.name(),
                        league = provider.league_code().as_str(),
                        syncedCount = synced_count,
                        status = "ok",
                        "Synced upcoming league schedule"
                    );
                }
                Err(err) => {
                    failed_count += 1;
                    tracing::error!(
                        error = %err,
                        provider = provider.name(),
                        league = provider.league_code().as_str(),
                        status = "failed",
                        "Failed to sync league schedule"
                    );
                    if let Some(watchdog) = self.inner.watchdog.as_ref() {
                        watchdog.record_failure(provider.name(), &err, false).await;
                    }
                }
            }
        }

        tracing::info!(
            guildId = %self.inner.guild_id,
            operation = "schedule_sync",
            status = summarize_batch_status(succeeded_count, failed_count),
            providersSucceeded = succeeded_count,
            providersFailed = failed_count,
            totalSynced = total_synced,
            durationMs = started_at.elapsed().as_millis() as u64,
            "Completed league schedule sync"
        );
    }

    pub async fn run_active_poll(&self) {
        if self.inner.stopped.load(Ordering::SeqCst) {
            return;
        }
        if self
            .inner
            .polling
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let _flag = ResetFlag(&self.inner.polling);
        let started_at = Instant::now();
        let mut succeeded_count = 0usize;
        let mut failed_count = 0usize;
        let mut pre_game_sent = 0usize;
        let mut final_sent = 0usize;
        let now = (self.inner.now_provider)();

        for provider in &self.inner.providers {
            match self
                .inner
                .evaluator
                .evaluate_active_matches(&self.inner.guild_id, provider.as_ref(), now)
                .await
            {
                Ok(res) => {
                    succeeded_count += 1;
                    pre_game_sent += res.pre_game_sent;
                    final_sent += res.final_sent;
                    if let Some(watchdog) = self.inner.watchdog.as_ref() {
                        watchdog.record_success(provider.name());
                    }
                }
                Err(err) => {
                    failed_count += 1;
                    tracing::error!(
                        error = %err,
                        provider = provider.name(),
                        league = provider.league_code().as_str(),
                        status = "failed",
                        "Failed active match poll"
                    );
                    if let Some(watchdog) = self.inner.watchdog.as_ref() {
                        watchdog.record_failure(provider.name(), &err, false).await;
                    }
                }
            }
        }

        let polling_mode = self.get_polling_mode();
        let is_idle = failed_count == 0
            && pre_game_sent == 0
            && final_sent == 0
            && polling_mode == PollingMode::Normal;
        let status = summarize_batch_status(succeeded_count, failed_count);
        let duration_ms = started_at.elapsed().as_millis() as u64;

        if is_idle {
            tracing::debug!(
                guildId = %self.inner.guild_id,
                operation = "active_poll",
                status = status,
                pollingMode = polling_mode.as_str(),
                providersSucceeded = succeeded_count,
                providersFailed = failed_count,
                preGameSent = pre_game_sent,
                finalSent = final_sent,
                durationMs = duration_ms,
                "Completed active match poll"
            );
        } else {
            tracing::info!(
                guildId = %self.inner.guild_id,
                operation = "active_poll",
                status = status,
                pollingMode = polling_mode.as_str(),
                providersSucceeded = succeeded_count,
                providersFailed = failed_count,
                preGameSent = pre_game_sent,
                finalSent = final_sent,
                durationMs = duration_ms,
                "Completed active match poll"
            );
        }
    }
}
