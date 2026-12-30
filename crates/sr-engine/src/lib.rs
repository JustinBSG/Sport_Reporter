//! Scheduler, match evaluator, spoiler-safe embed formatters, and health watchdog.

pub mod health_watchdog;
pub mod match_evaluator;
pub mod scheduler;
pub mod spoiler_formatter;

pub use health_watchdog::{
    AlertDispatcher, HealthWatchdog, HealthWatchdogOptions, NowProvider, DEFAULT_ALERT_COOLDOWN_MS,
    DEFAULT_FAILURE_THRESHOLD, HEALTH_ALERT_COLOR,
};
pub use match_evaluator::{
    expected_duration_ms, parse_epl_match_minute, Cs2SeriesSummaryFetcher, EmbedSender,
    EplSummaryFetcher, EvaluateResult, LolNewGamePredicate, LolSeriesSummaryFetcher,
    MatchEvaluator, MatchEvaluatorOps, MatchEvaluatorOptions, NbaSummaryFetcher,
    ValorantSeriesSummaryFetcher, FALLBACK_ROSTER_WINDOW_MS, LOL_EXPECTED_ROSTER_WINDOW_MS,
    OVERRUN_TIMEOUT_MS, PRE_GAME_WINDOW_MS, STARTUP_SKIP_CUTOFF_MS,
};
pub use scheduler::{
    get_hkt_digest_slot_key, AdaptiveScheduler, DailyBackupHook, HourlyTradeWatchHook,
    NewsDigestHook, PollingMode, SchedulerOptions, DEFAULT_ACTIVE_POLL_INTERVAL,
    DEFAULT_DAILY_BACKUP_INTERVAL, DEFAULT_FAST_POLL_INTERVAL, DEFAULT_HOURLY_TRADE_CHECK_INTERVAL,
    DEFAULT_NEWS_DIGEST_CHECK_INTERVAL, DEFAULT_SCHEDULE_SYNC_INTERVAL, DEFAULT_SYNC_DAYS_AHEAD,
};
pub use spoiler_formatter::{
    assert_no_spoiler_leak, build_cs2_reveal_action_row, build_epl_reveal_action_row,
    build_lol_reveal_action_row, build_nba_reveal_action_row, build_valorant_reveal_action_row,
    format_cs2_living_card_embed, format_discord_timestamp, format_epl_living_card_embed,
    format_final_result_embed, format_lol_living_card_embed, format_nba_living_card_embed,
    format_pre_game_embed, format_valorant_living_card_embed, reveal_button, MatchMeta,
    SpoilerLeakError, CS2_REVEAL_BUTTON_PREFIX, EPL_REVEAL_BUTTON_PREFIX, LOL_REVEAL_BUTTON_PREFIX,
    NBA_REVEAL_BUTTON_PREFIX, VALORANT_REVEAL_BUTTON_PREFIX,
};
