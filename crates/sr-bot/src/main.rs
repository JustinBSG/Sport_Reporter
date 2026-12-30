//! Sport Reporter binary entry point matching `src/index.ts`.
//!
//! CRITICAL MEMORY ISOLATION:
//! - `--render-worker` is inspected **before** initializing Tokio, SQLite, Discord, or logging,
//!   and immediately runs `sr_render::run_render_worker(...)` in a bare single-threaded process.
//! - Normal bot startup builds an explicit 2-thread Tokio runtime and renders all charts solely
//!   through `sr_render::RenderWorkerPool` so `resvg`/`fontdb` RSS never enters the main process.

#[cfg(target_os = "linux")]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

#[cfg(target_os = "windows")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use chrono::{DateTime, Utc};
use sr_bot::bench::run_bench_cli;
use sr_bot::discord::client::{DiscordBot, DiscordBotOptions};
use sr_bot::discord::commands::news::{NewsCheckExecutor, NewsCheckKind, NewsCheckLeagueOutcome};
use sr_bot::preview::run_preview_cli;
use sr_core::config::load_env_from_process;
use sr_core::domain::{BoxError, BoxFuture, LeagueCode, LeagueProvider, LEAGUE_CODES};
use sr_core::http::default_http_client;
use sr_core::logger::init_logger;
use sr_cs2::{
    fetch_cs2_series_summary, fetch_valve_vrs_roster_for_team, run_cs2_news_digest,
    run_cs2_roster_watch, Cs2HealthWatchdog, Cs2HybridProvider, Cs2HybridProviderOptions,
    Cs2MatchOverrides, Cs2NewsDigestDeps, Dust2Provider, Dust2ProviderOptions,
    FetchCs2SeriesOptions, FetchCs2StandingsOptions, LiquipediaCs2Provider,
    LiquipediaCs2ProviderOptions,
};
use sr_db::{
    default_team_catalog, init_database, run_daily_backup, DailyBackupOptions, HealthRepository,
    MatchRepository, NewsRepository, SettingsRepository, SubscriptionRepository,
};
use sr_engine::{
    AdaptiveScheduler, Cs2SeriesSummaryFetcher, EplSummaryFetcher, HealthWatchdog,
    HealthWatchdogOptions, LolSeriesSummaryFetcher, MatchEvaluator, MatchEvaluatorOptions,
    NbaSummaryFetcher, SchedulerOptions, ValorantSeriesSummaryFetcher,
};
use sr_epl::{
    default_json_fetcher, fetch_epl_match_summary, run_epl_news_digest, run_epl_transfer_watch,
    EplNewsDigestDeps, EplTransferWatchDeps, EspnEplProvider, HealthRecorder as EplHealthRecorder,
};
use sr_lol::{
    fetch_lol_series_summary_if_new, run_lol_news_digest, run_lol_trade_watch,
    FetchLolSeriesOptions, HealthRecorder as LolHealthRecorder, LolHybridProvider,
    LolHybridProviderOptions, LolLeaguepediaProvider, LolLeaguepediaProviderOptions,
    LolNewsDigestDeps, LolRiotProvider, LolRiotProviderOptions,
};
use sr_nba::{
    fetch_nba_game_summary, run_nba_news_digest, run_nba_trade_watch, EspnNbaProvider,
    NbaNewsDigestDeps, NbaTradeWatchDeps,
};
use sr_render::{resolve_worker_idle_timeout, run_render_worker, RenderWorkerPool};
use sr_valorant::{
    fetch_valorant_series_summary, run_valorant_news_digest, run_valorant_roster_watch,
    FetchValorantSeriesOptions, HealthReporter as ValorantHealthReporter, ValorantHybridProvider,
    ValorantHybridProviderOptions, ValorantNewsDigestDeps, ValorantRiotProvider,
    ValorantRiotProviderOptions, VlrProvider, VlrProviderOptions,
};
use tracing::{error, info, warn};

/// Lightweight `.env` loader matching `dotenv/config` (never overrides already-set env vars).
fn load_dotenv_if_present(path: &Path) {
    let Ok(contents) = fs::read_to_string(path) else {
        return;
    };
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key_raw, val_raw)) = line.split_once('=') else {
            continue;
        };
        let key = key_raw.trim();
        if key.is_empty() || std::env::var_os(key).is_some() {
            continue;
        }
        let val_trimmed = val_raw.trim();
        let val = if (val_trimmed.starts_with('"')
            && val_trimmed.ends_with('"')
            && val_trimmed.len() >= 2)
            || (val_trimmed.starts_with('\'')
                && val_trimmed.ends_with('\'')
                && val_trimmed.len() >= 2)
        {
            &val_trimmed[1..val_trimmed.len() - 1]
        } else {
            val_trimmed
        };
        std::env::set_var(key, val);
    }
}

struct WatchdogAdapter(Arc<HealthWatchdog>);

impl EplHealthRecorder for WatchdogAdapter {
    fn record_success(&self, provider_name: &str) {
        self.0.record_success(provider_name);
    }

    fn record_failure<'a>(
        &'a self,
        provider_name: &'a str,
        err: &'a (dyn std::error::Error + Send + Sync + 'static),
    ) -> BoxFuture<'a, ()> {
        let msg = err.to_string();
        Box::pin(async move {
            let boxed: BoxError = msg.into();
            let _ = self.0.record_failure(provider_name, &boxed, false).await;
        })
    }
}

impl LolHealthRecorder for WatchdogAdapter {
    fn record_success(&self, provider_name: &str) {
        self.0.record_success(provider_name);
    }

    fn record_failure<'a>(&'a self, provider_name: &'a str, error: &'a str) -> BoxFuture<'a, ()> {
        let msg = error.to_owned();
        Box::pin(async move {
            let boxed: BoxError = msg.into();
            let _ = self.0.record_failure(provider_name, &boxed, false).await;
        })
    }
}

impl ValorantHealthReporter for WatchdogAdapter {
    fn record_success(&self, provider_name: &str) {
        self.0.record_success(provider_name);
    }

    fn record_failure<'a>(
        &'a self,
        provider_name: &'a str,
        error_message: &'a str,
        http_status: Option<u16>,
    ) -> BoxFuture<'a, ()> {
        let msg = error_message.to_owned();
        Box::pin(async move {
            let boxed: BoxError = match http_status {
                Some(code) => Box::new(sr_core::http::HttpFetchError::new(
                    msg,
                    code,
                    "",
                    String::new(),
                )),
                None => msg.into(),
            };
            let _ = self.0.record_failure(provider_name, &boxed, false).await;
        })
    }
}

impl Cs2HealthWatchdog for WatchdogAdapter {
    fn record_success(&self, provider_name: &str) {
        self.0.record_success(provider_name);
    }

    fn record_failure<'a>(
        &'a self,
        provider_name: &'a str,
        err: &'a sr_core::http::HttpFetchError,
    ) -> BoxFuture<'a, ()> {
        let cloned = err.clone();
        Box::pin(async move {
            let boxed: BoxError = Box::new(cloned);
            let _ = self.0.record_failure(provider_name, &boxed, false).await;
        })
    }
}

#[derive(Clone)]
struct NewsRunnerDeps {
    sub_repo: SubscriptionRepository,
    match_repo: MatchRepository,
    settings_repo: SettingsRepository,
    news_repo: NewsRepository,
    bot: DiscordBot,
    watchdog: Arc<WatchdogAdapter>,
}

async fn run_league_news_task(
    deps: NewsRunnerDeps,
    guild_id: String,
    league: LeagueCode,
    kind: NewsCheckKind,
    now: DateTime<Utc>,
) -> Result<(bool, Option<String>, usize), BoxError> {
    let now_provider = Arc::new(move || now);
    match (league, kind) {
        (LeagueCode::Nba, NewsCheckKind::Digest) => {
            let res = run_nba_news_digest(NbaNewsDigestDeps {
                guild_id: &guild_id,
                sub_repo: &deps.sub_repo,
                match_repo: &deps.match_repo,
                settings_repo: &deps.settings_repo,
                news_repo: &deps.news_repo,
                dispatcher: &deps.bot,
                fetch_transactions: None,
                fetch_team_news: None,
                fetch_referee_rss: None,
                now_provider: Some(now_provider),
            })
            .await?;
            Ok((res.sent, res.channel_id, res.item_count))
        }
        (LeagueCode::Nba, NewsCheckKind::Trades) => {
            let res = run_nba_trade_watch(NbaTradeWatchDeps {
                guild_id: &guild_id,
                sub_repo: &deps.sub_repo,
                settings_repo: &deps.settings_repo,
                news_repo: &deps.news_repo,
                dispatcher: &deps.bot,
                fetch_shams_breaking: None,
                fetch_transactions: None,
                now_provider: Some(now_provider),
            })
            .await?;
            Ok((res.sent, res.channel_id, res.item_count))
        }
        (LeagueCode::Epl, NewsCheckKind::Digest) => {
            let res = run_epl_news_digest(EplNewsDigestDeps {
                guild_id,
                sub_repo: deps.sub_repo,
                match_repo: deps.match_repo,
                settings_repo: deps.settings_repo,
                news_repo: deps.news_repo,
                dispatcher: Arc::new(deps.bot),
                watchdog: Some(deps.watchdog),
                fetch_team_news: None,
                fetch_confirmed_transfers: None,
                fetch_google_news: None,
                fetch_league_transfer_news: None,
                now_provider: Some(now_provider),
            })
            .await?;
            Ok((res.sent, res.channel_id, res.item_count))
        }
        (LeagueCode::Epl, NewsCheckKind::Trades) => {
            let res = run_epl_transfer_watch(EplTransferWatchDeps {
                guild_id,
                sub_repo: deps.sub_repo,
                match_repo: Some(deps.match_repo),
                settings_repo: deps.settings_repo,
                news_repo: deps.news_repo,
                dispatcher: Arc::new(deps.bot),
                watchdog: Some(deps.watchdog),
                fetch_confirmed_transfers: None,
                fetch_google_news: None,
                fetch_league_transfer_news: None,
                now_provider: Some(now_provider),
            })
            .await?;
            Ok((res.sent, res.channel_id, res.item_count))
        }
        (LeagueCode::Lol, NewsCheckKind::Digest) => {
            let res = run_lol_news_digest(&LolNewsDigestDeps {
                guild_id,
                sub_repo: &deps.sub_repo,
                match_repo: &deps.match_repo,
                settings_repo: &deps.settings_repo,
                news_repo: &deps.news_repo,
                dispatcher: &deps.bot,
                watchdog: Some(deps.watchdog.as_ref()),
                fetch_google_news: None,
                fetch_league_roster_news: None,
                now_provider: Some(now_provider),
            })
            .await?;
            Ok((res.sent, res.channel_id, res.item_count))
        }
        (LeagueCode::Lol, NewsCheckKind::Trades) => {
            let res = run_lol_trade_watch(&LolNewsDigestDeps {
                guild_id,
                sub_repo: &deps.sub_repo,
                match_repo: &deps.match_repo,
                settings_repo: &deps.settings_repo,
                news_repo: &deps.news_repo,
                dispatcher: &deps.bot,
                watchdog: Some(deps.watchdog.as_ref()),
                fetch_google_news: None,
                fetch_league_roster_news: None,
                now_provider: Some(now_provider),
            })
            .await?;
            Ok((res.sent, res.channel_id, res.item_count))
        }
        (LeagueCode::Valorant, NewsCheckKind::Digest) => {
            let res = run_valorant_news_digest(&ValorantNewsDigestDeps {
                guild_id: &guild_id,
                sub_repo: &deps.sub_repo,
                match_repo: &deps.match_repo,
                settings_repo: &deps.settings_repo,
                news_repo: &deps.news_repo,
                dispatcher: &deps.bot,
                watchdog: Some(deps.watchdog.as_ref()),
                fetch_google_news: None,
                fetch_league_roster_news: None,
                now_provider: Some(now_provider),
            })
            .await?;
            Ok((res.sent, res.channel_id, res.item_count))
        }
        (LeagueCode::Valorant, NewsCheckKind::Trades) => {
            let res = run_valorant_roster_watch(&ValorantNewsDigestDeps {
                guild_id: &guild_id,
                sub_repo: &deps.sub_repo,
                match_repo: &deps.match_repo,
                settings_repo: &deps.settings_repo,
                news_repo: &deps.news_repo,
                dispatcher: &deps.bot,
                watchdog: Some(deps.watchdog.as_ref()),
                fetch_google_news: None,
                fetch_league_roster_news: None,
                now_provider: Some(now_provider),
            })
            .await?;
            Ok((res.sent, res.channel_id, res.item_count))
        }
        (LeagueCode::Cs2, NewsCheckKind::Digest) => {
            let res = run_cs2_news_digest(&Cs2NewsDigestDeps {
                guild_id,
                sub_repo: deps.sub_repo,
                match_repo: deps.match_repo,
                settings_repo: deps.settings_repo,
                news_repo: deps.news_repo,
                dispatcher: Arc::new(deps.bot),
                watchdog: Some(deps.watchdog),
                fetch_hltv_rss: None,
                fetch_google_news: None,
                fetch_league_roster_news: None,
                now_provider: Some(now_provider),
            })
            .await?;
            Ok((res.sent, res.channel_id, res.item_count))
        }
        (LeagueCode::Cs2, NewsCheckKind::Trades) => {
            let res = run_cs2_roster_watch(&Cs2NewsDigestDeps {
                guild_id,
                sub_repo: deps.sub_repo,
                match_repo: deps.match_repo,
                settings_repo: deps.settings_repo,
                news_repo: deps.news_repo,
                dispatcher: Arc::new(deps.bot),
                watchdog: Some(deps.watchdog),
                fetch_hltv_rss: None,
                fetch_google_news: None,
                fetch_league_roster_news: None,
                now_provider: Some(now_provider),
            })
            .await?;
            Ok((res.sent, res.channel_id, res.item_count))
        }
    }
}

async fn run_all_news_tasks(
    deps: NewsRunnerDeps,
    guild_id: String,
    kind: NewsCheckKind,
    now: DateTime<Utc>,
    message: &'static str,
) -> Result<(), BoxError> {
    let mut handles = Vec::with_capacity(LEAGUE_CODES.len());
    for league in LEAGUE_CODES {
        let d = deps.clone();
        let g = guild_id.clone();
        handles.push(tokio::spawn(async move {
            (league, run_league_news_task(d, g, league, kind, now).await)
        }));
    }
    for handle in handles {
        match handle.await {
            Ok((_league, Ok(_))) => {}
            Ok((league, Err(err))) => {
                error!(err = %err, league = %league, "{message}");
            }
            Err(join_err) => {
                error!(err = %join_err, "{message}");
            }
        }
    }
    Ok(())
}

async fn wait_for_shutdown_signal() -> &'static str {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = signal(SignalKind::terminate()).expect("register SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => "SIGINT",
            _ = sigterm.recv() => "SIGTERM",
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
        "SIGINT"
    }
}

fn resolve_migrations_dir() -> PathBuf {
    let cwd_migrations = PathBuf::from("migrations");
    if cwd_migrations.is_dir() {
        return cwd_migrations;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let beside = parent.join("migrations");
            if beside.is_dir() {
                return beside;
            }
        }
    }
    cwd_migrations
}

async fn run_bot() -> Result<(), BoxError> {
    let config = load_env_from_process()?;
    init_logger(config.log_level);

    if let Some(warning) = &config.data_dir_warning {
        warn!(
            data_dir = %config.data_dir.display(),
            db_path = %config.db_path.display(),
            railway_volume_mount_path = config.railway_volume_mount_path.as_deref().unwrap_or(""),
            "{warning}"
        );
    }

    let migrations_dir = resolve_migrations_dir();
    let db = init_database(&config.db_path, &migrations_dir, Some(&config.backups_dir))?;
    let settings_repo = SettingsRepository::new(db.clone());
    let sub_repo = SubscriptionRepository::new(db.clone());
    let match_repo = MatchRepository::new(db.clone());
    let health_repo = HealthRepository::new(db.clone());
    let news_repo = NewsRepository::new(db.clone());
    let started_at_ms = Utc::now().timestamp_millis();

    let persisted_subscriptions = sub_repo
        .list_subscriptions(&config.discord_guild_id, None)?
        .len();
    info!(
        data_dir = %config.data_dir.display(),
        db_path = %config.db_path.display(),
        railway_volume_mount_path = config.railway_volume_mount_path.as_deref().unwrap_or(""),
        persisted_subscriptions,
        "Initialized SQLite storage"
    );

    let catalog = default_team_catalog();
    let seeded_count = sub_repo.seed_team_catalog(&catalog)?;
    info!(seeded_count, "Synced default team catalog");

    // All chart rendering runs inside the isolated `--render-worker` subprocess.
    let render_pool = Arc::new(RenderWorkerPool::new()?);

    let scheduler_cell: Arc<OnceLock<AdaptiveScheduler>> = Arc::new(OnceLock::new());
    let news_deps_cell: Arc<OnceLock<NewsRunnerDeps>> = Arc::new(OnceLock::new());

    let news_check_executor: NewsCheckExecutor = {
        let sched_cell = scheduler_cell.clone();
        let deps_cell = news_deps_cell.clone();
        Arc::new(move |guild_id, kind, leagues| {
            let sched_cell = sched_cell.clone();
            let deps_cell = deps_cell.clone();
            Box::pin(async move {
                let Some(deps) = deps_cell.get().cloned() else {
                    return leagues
                        .into_iter()
                        .map(|league| NewsCheckLeagueOutcome {
                            league,
                            tracked_teams: 0,
                            sent: false,
                            channel_id: None,
                            item_count: 0,
                            error: Some("News check runner is not initialized".to_owned()),
                        })
                        .collect();
                };

                let run = async move {
                    let now = Utc::now();
                    let mut handles = Vec::with_capacity(leagues.len());
                    for league in leagues {
                        let tracked_teams = deps
                            .sub_repo
                            .list_subscriptions(&guild_id, Some(league))
                            .map(|v| v.len())
                            .unwrap_or(0);
                        let d = deps.clone();
                        let g = guild_id.clone();
                        handles.push(tokio::spawn(async move {
                            let res = run_league_news_task(d, g.clone(), league, kind, now).await;
                            (league, tracked_teams, g, res)
                        }));
                    }
                    let mut outcomes = Vec::with_capacity(handles.len());
                    for handle in handles {
                        if let Ok((league, tracked_teams, g, res)) = handle.await {
                            match res {
                                Ok((sent, channel_id, item_count)) => {
                                    outcomes.push(NewsCheckLeagueOutcome {
                                        league,
                                        tracked_teams,
                                        sent,
                                        channel_id,
                                        item_count,
                                        error: None,
                                    });
                                }
                                Err(err) => {
                                    let message = err.to_string();
                                    error!(
                                        err = %message,
                                        guild_id = %g,
                                        league = %league,
                                        kind = kind.as_str(),
                                        operation = "manual_news_check",
                                        status = "failed",
                                        "Manual news check failed for league"
                                    );
                                    outcomes.push(NewsCheckLeagueOutcome {
                                        league,
                                        tracked_teams,
                                        sent: false,
                                        channel_id: None,
                                        item_count: 0,
                                        error: Some(message),
                                    });
                                }
                            }
                        }
                    }
                    outcomes
                };

                if let Some(scheduler) = sched_cell.get() {
                    scheduler.run_exclusive_news_task(|| run).await
                } else {
                    run.await
                }
            })
        })
    };

    let bot = DiscordBot::new(DiscordBotOptions {
        token: config.discord_bot_token.clone(),
        client_id: config.discord_client_id.clone(),
        guild_id: config.discord_guild_id.clone(),
        db: db.clone(),
        settings_repo: settings_repo.clone(),
        sub_repo: sub_repo.clone(),
        health_repo: health_repo.clone(),
        match_repo: match_repo.clone(),
        renderer: render_pool.clone(),
        lol_riot_api_key: Some(config.lol_esports_api_key.clone()),
        valorant_riot_api_key: Some(config.valorant_esports_api_key.clone()),
        started_at_ms,
        provider_names: vec![
            "espn-nba",
            "espn-epl",
            "lol-hybrid",
            "valorant-hybrid",
            "cs2-hybrid",
        ],
        get_polling_mode: Some({
            let sched_cell = scheduler_cell.clone();
            Arc::new(move || {
                sched_cell
                    .get()
                    .map(AdaptiveScheduler::get_polling_mode)
                    .unwrap_or(sr_engine::PollingMode::Normal)
            })
        }),
        execute_news_check: Some(news_check_executor),
        on_ready: Some({
            let sched_cell = scheduler_cell.clone();
            Arc::new(move || {
                if let Some(scheduler) = sched_cell.get() {
                    scheduler.start();
                }
            })
        }),
    })?;

    let nba_provider: Arc<dyn LeagueProvider> = Arc::new(EspnNbaProvider::default());
    let epl_provider: Arc<dyn LeagueProvider> = Arc::new(EspnEplProvider::new(
        default_json_fetcher(),
        Arc::new(Utc::now),
    ));
    let lol_provider: Arc<dyn LeagueProvider> =
        Arc::new(LolHybridProvider::new(LolHybridProviderOptions::new(
            Arc::new(LolRiotProvider::new(LolRiotProviderOptions {
                api_key: Some(config.lol_esports_api_key.clone()),
                fetcher: None,
                now_provider: None,
            })),
            Arc::new(LolLeaguepediaProvider::new(LolLeaguepediaProviderOptions {
                bot_user: config.leaguepedia_bot_user.clone(),
                bot_pass: config.leaguepedia_bot_pass.clone(),
                min_interval_ms: 1500,
                team_names: None,
                fetcher: None,
                login_transport: None,
                now_provider: None,
            })),
        )));
    let valorant_provider: Arc<dyn LeagueProvider> = Arc::new(ValorantHybridProvider::new(
        ValorantHybridProviderOptions::new(
            Arc::new(ValorantRiotProvider::new(ValorantRiotProviderOptions::new(
                config.valorant_esports_api_key.clone(),
            ))),
            Arc::new(VlrProvider::new(VlrProviderOptions::default())),
        ),
    ));
    let cs2_provider: Arc<dyn LeagueProvider> =
        Arc::new(Cs2HybridProvider::new(Cs2HybridProviderOptions::new(
            Arc::new(Dust2Provider::new(Dust2ProviderOptions {
                roster_fallback: Some(Arc::new(|team_name_or_id| {
                    Box::pin(async move {
                        fetch_valve_vrs_roster_for_team(
                            &team_name_or_id,
                            FetchCs2StandingsOptions {
                                client: None,
                                now: None,
                            },
                        )
                        .await
                    })
                })),
                ..Dust2ProviderOptions::default()
            })),
            Arc::new(LiquipediaCs2Provider::new(
                LiquipediaCs2ProviderOptions::default(),
            )),
        )));

    let watchdog = Arc::new(HealthWatchdog::new(HealthWatchdogOptions {
        guild_id: config.discord_guild_id.clone(),
        owner_discord_id: config.owner_discord_id.clone(),
        health_repo: health_repo.clone(),
        settings_repo: settings_repo.clone(),
        dispatcher: Arc::new(bot.clone()),
        failure_threshold: None,
        alert_cooldown_ms: None,
        now_provider: None,
    }));
    let watchdog_adapter = Arc::new(WatchdogAdapter(watchdog.clone()));

    let news_deps = NewsRunnerDeps {
        sub_repo: sub_repo.clone(),
        match_repo: match_repo.clone(),
        settings_repo: settings_repo.clone(),
        news_repo: news_repo.clone(),
        bot: bot.clone(),
        watchdog: watchdog_adapter,
    };
    let _ = news_deps_cell.set(news_deps.clone());

    let nba_summary_fetcher: NbaSummaryFetcher = Arc::new(|event_id| {
        Box::pin(
            async move { fetch_nba_game_summary(&event_id, default_http_client(), true).await },
        )
    });
    let epl_summary_fetcher: EplSummaryFetcher = Arc::new(|event_id, competition_slug| {
        Box::pin(async move {
            fetch_epl_match_summary(&event_id, competition_slug.as_deref(), None, true).await
        })
    });
    let lol_api_key = config.lol_esports_api_key.clone();
    let lol_summary_fetcher: LolSeriesSummaryFetcher = Arc::new(move |m, is_new_game| {
        let key = lol_api_key.clone();
        Box::pin(async move {
            let opts = FetchLolSeriesOptions {
                match_id: m.external_match_id,
                team_a_id: Some(m.home_team_id),
                team_b_id: Some(m.away_team_id),
                scheduled_start_utc: Some(m.scheduled_start_utc),
                riot_api_key: Some(key),
                fetcher: None,
                leaguepedia_pacing_ms: 1550,
                for_living_card: true,
                game_number: None,
            };
            let predicate = move |count: i64| match &is_new_game {
                Some(f) => f(count),
                None => true,
            };
            Ok(fetch_lol_series_summary_if_new(&opts, predicate).await)
        })
    });
    let val_api_key = config.valorant_esports_api_key.clone();
    let valorant_summary_fetcher: ValorantSeriesSummaryFetcher = Arc::new(move |m| {
        let key = val_api_key.clone();
        Box::pin(async move {
            fetch_valorant_series_summary(&FetchValorantSeriesOptions {
                match_id: m.external_match_id,
                team_a_id: Some(m.home_team_id),
                team_b_id: Some(m.away_team_id),
                team_a_name: Some(m.home_name),
                team_b_name: Some(m.away_name),
                tournament_name: Some(m.tournament_name),
                scheduled_start_utc: Some(m.scheduled_start_utc),
                for_living_card: true,
                riot_api_key: Some(key),
                ..FetchValorantSeriesOptions::default()
            })
            .await
            .map(Some)
        })
    });
    let cs2_summary_fetcher: Cs2SeriesSummaryFetcher = Arc::new(|m| {
        Box::pin(async move {
            Ok(fetch_cs2_series_summary(FetchCs2SeriesOptions {
                match_id: m.external_match_id,
                dust2_match_id: None,
                overrides: Cs2MatchOverrides {
                    team_a_id: Some(m.home_team_id),
                    team_b_id: Some(m.away_team_id),
                    team_a_name: Some(m.home_name),
                    team_b_name: Some(m.away_name),
                    tournament_name: Some(m.tournament_name),
                    scheduled_start_utc: Some(m.scheduled_start_utc),
                },
                client: None,
            })
            .await
            .ok())
        })
    });

    let evaluator = Arc::new(MatchEvaluator::new(
        match_repo,
        settings_repo,
        Arc::new(bot.clone()),
        MatchEvaluatorOptions {
            nba_summary_fetcher: Some(nba_summary_fetcher),
            epl_summary_fetcher: Some(epl_summary_fetcher),
            lol_series_summary_fetcher: Some(lol_summary_fetcher),
            valorant_series_summary_fetcher: Some(valorant_summary_fetcher),
            cs2_series_summary_fetcher: Some(cs2_summary_fetcher),
        },
    ));

    let scheduler = AdaptiveScheduler::new(SchedulerOptions {
        guild_id: config.discord_guild_id.clone(),
        providers: vec![
            nba_provider,
            epl_provider,
            lol_provider,
            valorant_provider,
            cs2_provider,
        ],
        evaluator,
        watchdog: Some(watchdog),
        on_daily_backup: Some({
            let backup_db = db.clone();
            let backups_dir = config.backups_dir.clone();
            Arc::new(move || {
                let b_db = backup_db.clone();
                let b_dir = backups_dir.clone();
                Box::pin(async move {
                    let _ = run_daily_backup(
                        &b_db,
                        &b_dir,
                        DailyBackupOptions {
                            retention_days: None,
                            now: None,
                        },
                    )?;
                    Ok(())
                })
            })
        }),
        on_news_digest: Some({
            let d = news_deps.clone();
            let g = config.discord_guild_id.clone();
            Arc::new(move |now| {
                let d = d.clone();
                let g = g.clone();
                Box::pin(async move {
                    run_all_news_tasks(d, g, NewsCheckKind::Digest, now, "News digest task failed")
                        .await
                })
            })
        }),
        on_hourly_trade_watch: Some({
            let d = news_deps;
            let g = config.discord_guild_id.clone();
            Arc::new(move |now| {
                let d = d.clone();
                let g = g.clone();
                Box::pin(async move {
                    run_all_news_tasks(
                        d,
                        g,
                        NewsCheckKind::Trades,
                        now,
                        "Hourly confirmed trade watch task failed",
                    )
                    .await
                })
            })
        }),
        schedule_sync_interval: None,
        active_poll_interval: None,
        fast_poll_interval: None,
        daily_backup_interval: None,
        news_digest_check_interval: None,
        hourly_trade_check_interval: None,
        now_provider: None,
    });
    let _ = scheduler_cell.set(scheduler.clone());

    let bot_task = {
        let bot_handle = bot.clone();
        tokio::spawn(async move {
            if let Err(err) = bot_handle.run().await {
                error!(err = %err, "Discord gateway loop exited with error");
            }
        })
    };

    let signal = wait_for_shutdown_signal().await;
    info!(signal, "Shutting down Sport Reporter");
    scheduler.stop();
    bot.stop();
    let _ = bot_task.await;
    render_pool.shutdown().await;
    if let Err(err) = db.checkpoint_wal_truncate() {
        warn!(err = %err, "Failed SQLite WAL checkpoint during shutdown");
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // Ephemeral isolated render worker: ZERO Tokio threads, ZERO SQLite, ZERO Discord allocations.
    if args.iter().any(|arg| arg == "--render-worker") {
        let idle_timeout = resolve_worker_idle_timeout();
        if let Err(err) = run_render_worker(idle_timeout) {
            eprintln!("Render worker error: {err}");
            std::process::exit(1);
        }
        return;
    }

    load_dotenv_if_present(Path::new(".env"));

    // Explicit lean multi-thread Tokio runtime (2 worker threads).
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("failed to build lean Tokio runtime");

    let result: Result<(), BoxError> = if args.iter().any(|arg| arg == "--preview") {
        runtime.block_on(run_preview_cli(&args))
    } else if args.iter().any(|arg| arg == "--bench") {
        runtime.block_on(run_bench_cli(&args))
    } else {
        runtime.block_on(run_bot())
    };

    if let Err(err) = result {
        eprintln!("Fatal error during Sport Reporter execution: {err}");
        std::process::exit(1);
    }
}
