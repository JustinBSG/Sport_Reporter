//! Provider health watchdog matching `src/core/healthWatchdog.ts`.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use sr_core::domain::{BoxError, BoxFuture};
use sr_core::embed::{Embed, EmbedBuilder, EmbedField};
use sr_core::http::HttpFetchError;
use sr_core::xml::parse_date_ms;
use sr_db::{HealthRepository, SettingsRepository};

pub const DEFAULT_FAILURE_THRESHOLD: i64 = 3;
pub const DEFAULT_ALERT_COOLDOWN_MS: i64 = 12 * 60 * 60 * 1000;
pub const HEALTH_ALERT_COLOR: u32 = 0xd97706;

pub trait AlertDispatcher: Send + Sync {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: &'a Embed,
        silent: bool,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>>;

    fn send_owner_dm<'a>(
        &'a self,
        user_id: &'a str,
        embed: &'a Embed,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>>;
}

pub type NowProvider = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

pub struct HealthWatchdogOptions {
    pub guild_id: String,
    pub owner_discord_id: Option<String>,
    pub health_repo: HealthRepository,
    pub settings_repo: SettingsRepository,
    pub dispatcher: Arc<dyn AlertDispatcher>,
    pub failure_threshold: Option<i64>,
    pub alert_cooldown_ms: Option<i64>,
    pub now_provider: Option<NowProvider>,
}

fn is_urgent_http_status(status: i64) -> bool {
    matches!(status, 401 | 403 | 429)
}

fn extract_error_details(err: &BoxError) -> (Option<i64>, String) {
    if let Some(http_err) = err.downcast_ref::<HttpFetchError>() {
        let combined = if http_err.snippet.is_empty() {
            http_err.message.clone()
        } else {
            format!("{} — {}", http_err.message, http_err.snippet)
        };
        let status = if http_err.status > 0 {
            Some(i64::from(http_err.status))
        } else {
            None
        };
        return (status, combined);
    }
    (None, err.to_string())
}

fn build_health_alert_embed(
    provider_name: &str,
    consecutive_failures: i64,
    http_status: Option<i64>,
    snippet: &str,
) -> Embed {
    let status_label = match http_status {
        Some(status) => format!("HTTP {status}"),
        None => "Network / Parse Error".to_owned(),
    };
    let hint = match http_status {
        Some(401 | 403) => {
            "Upstream API key or access header may have rotated. Check `.env` / Railway Variables or recent parser logs."
        }
        Some(404 | 410) => {
            "Upstream endpoint returned Not Found / Gone — the feed URL may have moved or been discontinued. Check `/bot-status` and logs."
        }
        Some(429) => {
            "Upstream rate limit hit. Check polling pace or optional Leaguepedia bot credentials."
        }
        _ => "Upstream website format or connectivity may have changed. Check `/bot-status` and logs.",
    };
    let truncated_snippet: String = snippet.chars().take(300).collect();

    EmbedBuilder::new()
        .color(HEALTH_ALERT_COLOR)
        .title(format!("Feed Health Warning — {provider_name}"))
        .description(format!(
            "Upstream sports feed **{provider_name}** has failed **{consecutive_failures}** consecutive time(s)."
        ))
        .fields([
            EmbedField::inline("Error Type", status_label),
            EmbedField::inline("Consecutive Failures", consecutive_failures.to_string()),
            EmbedField::new(
                "Diagnostic Snippet",
                format!("```\n{truncated_snippet}\n```"),
            ),
            EmbedField::new("Suggested Check", hint),
        ])
        .build()
}

pub struct HealthWatchdog {
    guild_id: String,
    owner_discord_id: Option<String>,
    health_repo: HealthRepository,
    settings_repo: SettingsRepository,
    dispatcher: Arc<dyn AlertDispatcher>,
    failure_threshold: i64,
    alert_cooldown_ms: i64,
    now_provider: NowProvider,
}

impl HealthWatchdog {
    pub fn new(options: HealthWatchdogOptions) -> Self {
        Self {
            guild_id: options.guild_id,
            owner_discord_id: options.owner_discord_id,
            health_repo: options.health_repo,
            settings_repo: options.settings_repo,
            dispatcher: options.dispatcher,
            failure_threshold: options
                .failure_threshold
                .unwrap_or(DEFAULT_FAILURE_THRESHOLD)
                .max(1),
            alert_cooldown_ms: options
                .alert_cooldown_ms
                .unwrap_or(DEFAULT_ALERT_COOLDOWN_MS)
                .max(0),
            now_provider: options.now_provider.unwrap_or_else(|| Arc::new(Utc::now)),
        }
    }

    pub fn record_success(&self, provider_name: &str) {
        let previous = self
            .health_repo
            .get_provider_health(provider_name)
            .ok()
            .flatten();
        if let Err(err) = self
            .health_repo
            .record_success(provider_name, (self.now_provider)())
        {
            tracing::error!(
                error = %err,
                provider = provider_name,
                "Failed persisting provider health recovery"
            );
            return;
        }

        if let Some(prev) = previous {
            if prev.consecutive_failures >= self.failure_threshold {
                tracing::info!(
                    provider = provider_name,
                    clearedFailures = prev.consecutive_failures,
                    "Feed health recovered"
                );
            }
        }
    }

    pub async fn record_failure(
        &self,
        provider_name: &str,
        err: &BoxError,
        immediate_on_429: bool,
    ) -> bool {
        let now = (self.now_provider)();
        let (http_status, snippet) = extract_error_details(err);
        let updated =
            match self
                .health_repo
                .record_failure(provider_name, http_status, &snippet, now)
            {
                Ok(record) => record,
                Err(db_err) => {
                    tracing::error!(
                        error = %db_err,
                        provider = provider_name,
                        "Failed persisting provider health failure"
                    );
                    return false;
                }
            };

        let is_urgent_burst = http_status.is_some_and(is_urgent_http_status)
            && (updated.consecutive_failures >= 2
                || (immediate_on_429 && http_status == Some(429)));
        let threshold_reached =
            updated.consecutive_failures >= self.failure_threshold || is_urgent_burst;

        if !threshold_reached {
            return false;
        }

        if self.alert_cooldown_ms > 0 {
            if let Some(last_sent) = updated.last_alert_sent_at.as_deref() {
                if let Some(last_sent_ms) = parse_date_ms(last_sent) {
                    if now.timestamp_millis() - last_sent_ms < self.alert_cooldown_ms {
                        return false;
                    }
                }
            }
        }

        let embed = build_health_alert_embed(
            provider_name,
            updated.consecutive_failures,
            http_status,
            updated.last_error_snippet.as_deref().unwrap_or(&snippet),
        );

        let delivered = self.dispatch_alert(provider_name, &embed).await;
        if delivered {
            if let Err(db_err) = self.health_repo.mark_alert_sent(provider_name, now) {
                tracing::error!(
                    error = %db_err,
                    provider = provider_name,
                    "Failed marking health alert timestamp"
                );
            }
        }
        delivered
    }

    async fn dispatch_alert(&self, provider_name: &str, embed: &Embed) -> bool {
        let health_channel_id = self
            .settings_repo
            .get_server_settings(&self.guild_id)
            .ok()
            .flatten()
            .and_then(|s| s.health_channel_id);

        if let Some(channel_id) = health_channel_id {
            match self.dispatcher.send_embed(&channel_id, embed, true).await {
                Ok(_) => {
                    tracing::warn!(
                        provider = provider_name,
                        channelId = %channel_id,
                        "Dispatched feed health alert to health channel"
                    );
                    return true;
                }
                Err(err) => {
                    tracing::error!(
                        error = %err,
                        provider = provider_name,
                        channelId = %channel_id,
                        "Failed sending health alert to configured channel; trying owner DM fallback"
                    );
                }
            }
        }

        let Some(owner_id) = self
            .owner_discord_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            tracing::warn!(
                provider = provider_name,
                "Feed health threshold reached, but no health channel or OWNER_DISCORD_ID is configured"
            );
            return false;
        };

        match self.dispatcher.send_owner_dm(owner_id, embed).await {
            Ok(_) => {
                tracing::warn!(
                    provider = provider_name,
                    ownerDiscordId = %owner_id,
                    "Dispatched feed health alert via owner DM fallback"
                );
                true
            }
            Err(err) => {
                tracing::error!(
                    error = %err,
                    provider = provider_name,
                    ownerDiscordId = %owner_id,
                    "Failed dispatching feed health alert to owner DM"
                );
                false
            }
        }
    }
}
