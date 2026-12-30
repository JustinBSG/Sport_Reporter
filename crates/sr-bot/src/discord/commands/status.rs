//! `/bot-status` slash command handler matching `src/discord/commands/status.ts`.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use sr_core::domain::{BoxError, LeagueCode, ProviderHealthRecord, LEAGUE_CODES};
use sr_core::embed::{EmbedBuilder, EmbedField, NEUTRAL_EMBED_COLOR};
use sr_core::xml::parse_date_ms;
use sr_db::{HealthRepository, MatchRepository, SettingsRepository, SubscriptionRepository};
use sr_engine::PollingMode;
use twilight_model::application::command::Command;

use crate::discord::commands::{CommandReply, SlashInteraction};
use crate::discord::convert::slash_command;

pub const DEFAULT_PROVIDER_NAMES: [&str; 5] = [
    "espn-nba",
    "espn-epl",
    "lol-hybrid",
    "valorant-hybrid",
    "cs2-hybrid",
];

pub fn status_command_data() -> Command {
    slash_command(
        "bot-status",
        "Show Sport Reporter uptime, feed health, subscriptions, and upcoming matches",
        vec![],
    )
}

pub struct StatusCommandDeps<'a> {
    pub settings_repo: &'a SettingsRepository,
    pub sub_repo: &'a SubscriptionRepository,
    pub health_repo: &'a HealthRepository,
    pub match_repo: &'a MatchRepository,
    pub started_at_ms: i64,
    pub provider_names: &'a [&'static str],
    pub polling_mode: PollingMode,
    pub now: Option<DateTime<Utc>>,
}

pub fn format_uptime(elapsed_ms: i64) -> String {
    let total_seconds = (elapsed_ms.max(0) / 1000) as u64;
    let days = total_seconds / 86_400;
    let hours = (total_seconds % 86_400) / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let seconds = total_seconds % 60;

    let mut parts = Vec::new();
    if days > 0 {
        parts.push(format!("{days}d"));
    }
    if hours > 0 || !parts.is_empty() {
        parts.push(format!("{hours}h"));
    }
    if minutes > 0 || !parts.is_empty() {
        parts.push(format!("{minutes}m"));
    }
    parts.push(format!("{seconds}s"));
    parts.join(" ")
}

fn to_unix_seconds(iso: Option<&str>) -> Option<i64> {
    parse_date_ms(iso?).map(|ms| ms / 1000)
}

fn format_provider_line(name: &str, record: Option<&ProviderHealthRecord>) -> String {
    let Some(rec) = record else {
        return format!("🟡 **{name}** — Waiting for first poll");
    };

    if rec.consecutive_failures > 0 {
        let http_part = rec
            .last_http_status
            .map(|s| format!(" (HTTP {s})"))
            .unwrap_or_default();
        let when_part = to_unix_seconds(rec.last_error_at.as_deref())
            .map(|u| format!(" <t:{u}:R>"))
            .unwrap_or_default();
        let snippet = rec
            .last_error_snippet
            .as_deref()
            .map(|s| {
                let trunc: String = s.chars().take(120).collect();
                format!(" — `{trunc}`")
            })
            .unwrap_or_default();
        return format!(
            "🔴 **{name}** — {} failure(s){http_part}{when_part}{snippet}",
            rec.consecutive_failures
        );
    }

    if let Some(ok_unix) = to_unix_seconds(rec.last_success_at.as_deref()) {
        format!("🟢 **{name}** — Healthy (last poll <t:{ok_unix}:R>)")
    } else {
        format!("🟡 **{name}** — Waiting for first poll")
    }
}

pub async fn handle_status_command(
    interaction: &dyn SlashInteraction,
    deps: &StatusCommandDeps<'_>,
) -> Result<(), BoxError> {
    let Some(guild_id) = interaction.guild_id() else {
        return interaction
            .reply(CommandReply::ephemeral_content(
                "This command can only be used inside a Discord server.",
            ))
            .await;
    };

    let now = deps.now.unwrap_or_else(Utc::now);
    let uptime_text = format_uptime(now.timestamp_millis() - deps.started_at_ms);

    let records = deps.health_repo.list_provider_health()?;
    let record_by_name: HashMap<&str, &ProviderHealthRecord> = records
        .iter()
        .map(|r| (r.provider_name.as_str(), r))
        .collect();

    let mut seen = HashSet::new();
    let mut provider_lines = Vec::new();
    let base_names = if deps.provider_names.is_empty() {
        &DEFAULT_PROVIDER_NAMES[..]
    } else {
        deps.provider_names
    };
    for &name in base_names {
        if seen.insert(name) {
            provider_lines.push(format_provider_line(
                name,
                record_by_name.get(name).copied(),
            ));
        }
    }
    for rec in &records {
        if seen.insert(rec.provider_name.as_str()) {
            provider_lines.push(format_provider_line(&rec.provider_name, Some(rec)));
        }
    }

    let subscriptions = deps.sub_repo.list_subscriptions(guild_id, None)?;
    let mut counts: HashMap<LeagueCode, usize> = HashMap::new();
    for sub in &subscriptions {
        *counts.entry(sub.league_code).or_insert(0) += 1;
    }
    let sub_summary: String = LEAGUE_CODES
        .iter()
        .map(|code| {
            format!(
                "{}: **{}**",
                code.label(),
                counts.get(code).copied().unwrap_or(0)
            )
        })
        .collect::<Vec<_>>()
        .join(" | ");

    let settings = deps.settings_repo.get_server_settings(guild_id)?;
    let default_channel_text = settings
        .as_ref()
        .and_then(|s| s.default_channel_id.as_deref())
        .map(|id| format!("<#{id}>"))
        .unwrap_or_else(|| "Not configured".to_owned());
    let health_channel_text = settings
        .as_ref()
        .and_then(|s| s.health_channel_id.as_deref())
        .map(|id| format!("<#{id}>"))
        .unwrap_or_else(|| "Owner DM fallback / unset".to_owned());

    let upcoming = deps
        .match_repo
        .list_upcoming_tracked_matches_for_guild(guild_id, 5, now)?;
    let upcoming_lines: Vec<String> = if upcoming.is_empty() {
        vec!["No upcoming or active tracked matches in the current window.".to_owned()]
    } else {
        upcoming
            .iter()
            .map(|m| {
                let time_text = to_unix_seconds(Some(&m.scheduled_start_utc))
                    .map(|u| format!("<t:{u}:F> (<t:{u}:R>)"))
                    .unwrap_or_else(|| m.scheduled_start_utc.clone());
                format!(
                    "• **[{}] {}**: {} vs {} — {time_text} `{}`",
                    m.league_code.label(),
                    m.tournament_name,
                    m.home_name,
                    m.away_name,
                    m.status
                )
            })
            .collect()
    };

    let polling_label = match deps.polling_mode {
        PollingMode::FastClosing => {
            "⚡ Fast-Closing / Live (25s — NBA Q4/OT, EPL 75'+, Live LoL/Valorant/CS2)"
        }
        PollingMode::Normal => "Normal (2.5m)",
    };

    let embed = EmbedBuilder::new()
        .color(NEUTRAL_EMBED_COLOR)
        .title("Sport Reporter — Bot Status")
        .fields([
            EmbedField::inline("Uptime", uptime_text),
            EmbedField::inline("Polling Mode", polling_label),
            EmbedField::inline(
                "Tracked Teams",
                format!("{} total\n{sub_summary}", subscriptions.len()),
            ),
            EmbedField::new(
                "Configured Channels",
                format!("Default: {default_channel_text} | Health: {health_channel_text}"),
            ),
            EmbedField::new("Upstream Feeds", provider_lines.join("\n")),
            EmbedField::new("Next Active Match Windows", upcoming_lines.join("\n")),
        ])
        .build();

    interaction.reply(CommandReply::embeds(vec![embed])).await
}
