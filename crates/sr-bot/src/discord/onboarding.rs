//! Automatic Discord category and channel onboarding matching `src/discord/onboarding.ts`.

use sr_core::domain::{BoxError, BoxFuture};
use sr_core::embed::{Embed, EmbedBuilder, NEUTRAL_EMBED_COLOR};
use sr_db::SettingsRepository;
use tracing::{info, warn};

pub const DEFAULT_CATEGORY_NAME: &str = "Sport Reporter";
/// Discord text channels reject spaces and capitals. "SP - " is stored as the "sp-" prefix.
pub const DEFAULT_CHANNEL_NAME: &str = "sp-general";
pub const DEFAULT_NEWS_CHANNEL_NAME: &str = "sp-news";
pub const DEFAULT_HEALTH_CHANNEL_NAME: &str = "sp-health";
pub const DISCORD_GUILD_TEXT_CHANNEL_TYPE: u8 = 0;
pub const DISCORD_GUILD_CATEGORY_CHANNEL_TYPE: u8 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnboardingChannelInfo {
    pub id: String,
    pub name: String,
    pub kind: u8,
    pub parent_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateChannelRequest {
    pub name: String,
    pub kind: u8,
    pub topic: Option<String>,
    pub parent_id: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnboardingResult {
    AlreadyConfigured { channel_id: String },
    LinkedExisting { channel_id: String },
    Created { channel_id: String },
    MissingPermission,
}

/// Abstract guild surface enabling onboarding logic to run against both Twilight HTTP and mocks.
pub trait OnboardingGuild: Send + Sync {
    fn guild_id(&self) -> &str;
    fn guild_name(&self) -> &str;
    fn list_channels(&self) -> BoxFuture<'_, Result<Vec<OnboardingChannelInfo>, BoxError>>;
    fn has_manage_channels_permission(&self) -> BoxFuture<'_, bool>;
    fn create_channel(
        &self,
        req: CreateChannelRequest,
    ) -> BoxFuture<'_, Result<OnboardingChannelInfo, BoxError>>;
    fn move_channel_to_category<'a>(
        &'a self,
        channel_id: &'a str,
        category_id: &'a str,
        reason: &'a str,
    ) -> BoxFuture<'a, Result<(), BoxError>>;
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: &'a Embed,
        silent: bool,
    ) -> BoxFuture<'a, Result<(), BoxError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnboardingSummary {
    pub category_id: Option<String>,
    pub updates: OnboardingResult,
    pub news: OnboardingResult,
    pub health: OnboardingResult,
}

pub fn build_welcome_embed() -> Embed {
    let description = [
        "This channel receives pre-game rosters, live quarter updates, and spoiler-hidden results across **🏀 NBA**, **⚽ English Premier League**, **🎮 LoL Esports**, and **🎯 Valorant Esports**.",
        "Each post shows its sport badge, league header, and league accent color so you can tell every sport apart at a glance.",
        "",
        "**Available commands right now:**",
        "• `/team add` — follow a team (NBA, Premier League, LoL, or Valorant VCT)",
        "• `/team list` — see all followed teams and update channels",
        "• `/team remove` — unfollow a team",
        "• `/nba` — NBA standings, schedules, and last-game graphs",
        "• `/epl` — EPL standings, schedules, and match stats graphs",
        "• `/lol` — LoL standings, schedules, per-game data cards & Series MVP",
        "• `/valorant` — Valorant VCT standings, schedules, per-map cards & Series MVP",
        "• `/channel show` — see where updates currently go",
        "• `/channel set` — change default or per-league channels",
        &format!("• `/channel news` — move scheduled news digests (default: `#{DEFAULT_NEWS_CHANNEL_NAME}`)"),
        &format!("• `/channel health` — move silent feed health alerts (default: `#{DEFAULT_HEALTH_CHANNEL_NAME}`)"),
        "• `/help` — show all available commands and options",
    ]
    .join("\n");

    EmbedBuilder::new()
        .color(NEUTRAL_EMBED_COLOR)
        .title("Sport Reporter is ready")
        .description(description)
        .build()
}

pub fn build_news_welcome_embed() -> Embed {
    let description = [
        "This shared channel receives scheduled news digests, trades/transfers, and official reports across all followed sports, clearly tagged by sport and league.",
        "",
        "Headlines posted within 24 hours of a match are wrapped in spoiler bars (`||...||`) to protect results.",
        "Use `/channel news` anytime to route news digests elsewhere.",
    ]
    .join("\n");

    EmbedBuilder::new()
        .color(NEUTRAL_EMBED_COLOR)
        .title("Sport Reporter — News Channel Ready")
        .description(description)
        .build()
}

pub fn build_health_welcome_embed() -> Embed {
    let description = [
        "This channel receives diagnostic feed warnings (for example, consecutive API errors or rate limits).",
        "",
        "All messages here are sent silently (`MessageFlags.SuppressNotifications`) so nobody receives push or ping notifications by default.",
        "Use `/channel health` anytime to route health alerts elsewhere.",
    ]
    .join("\n");

    EmbedBuilder::new()
        .color(NEUTRAL_EMBED_COLOR)
        .title("Sport Reporter Health Channel Ready")
        .description(description)
        .build()
}

async fn maybe_move_into_category(
    channel: &OnboardingChannelInfo,
    category_id: Option<&str>,
    guild: &dyn OnboardingGuild,
) {
    let Some(cat_id) = category_id else {
        return;
    };
    if channel.parent_id.as_deref() == Some(cat_id) {
        return;
    }
    if !guild.has_manage_channels_permission().await {
        return;
    }
    if let Err(err) = guild
        .move_channel_to_category(
            &channel.id,
            cat_id,
            "Organize Sport Reporter channels under category",
        )
        .await
    {
        warn!(
            err = %err,
            guild_id = guild.guild_id(),
            channel_id = %channel.id,
            category_id = cat_id,
            "Failed moving Sport Reporter channel into category"
        );
    } else {
        info!(
            guild_id = guild.guild_id(),
            channel_id = %channel.id,
            category_id = cat_id,
            "Moved Sport Reporter channel into category"
        );
    }
}

pub async fn ensure_sport_reporter_category(
    guild: &dyn OnboardingGuild,
    channels: &mut Vec<OnboardingChannelInfo>,
) -> Result<Option<String>, BoxError> {
    if let Some(existing) = channels.iter().find(|ch| {
        if ch.kind != DISCORD_GUILD_CATEGORY_CHANNEL_TYPE {
            return false;
        }
        let lower = ch.name.to_ascii_lowercase();
        lower == "sport reporter" || lower == "sport report"
    }) {
        return Ok(Some(existing.id.clone()));
    }

    if !guild.has_manage_channels_permission().await {
        warn!(
            guild_id = guild.guild_id(),
            guild_name = guild.guild_name(),
            "Skipped creating Sport Reporter category (missing Manage Channels permission)"
        );
        return Ok(None);
    }

    let created = guild
        .create_channel(CreateChannelRequest {
            name: DEFAULT_CATEGORY_NAME.to_owned(),
            kind: DISCORD_GUILD_CATEGORY_CHANNEL_TYPE,
            topic: None,
            parent_id: None,
            reason: "Sport Reporter channel category onboarding".to_owned(),
        })
        .await?;
    info!(
        guild_id = guild.guild_id(),
        category_id = %created.id,
        "Created Sport Reporter category"
    );
    let id = created.id.clone();
    channels.push(created);
    Ok(Some(id))
}

struct OnboardingChannelSpec {
    channel_name: &'static str,
    topic: &'static str,
    reason: &'static str,
    linked_action: &'static str,
    created_action: &'static str,
    audit_label: &'static str,
    silent_welcome: bool,
    saved_id: Option<String>,
    save_fn: fn(&SettingsRepository, &str, &str),
    build_embed: fn() -> Embed,
}

async fn ensure_named_channel(
    guild: &dyn OnboardingGuild,
    repo: &SettingsRepository,
    channels: &mut Vec<OnboardingChannelInfo>,
    category_id: Option<&str>,
    spec: OnboardingChannelSpec,
) -> Result<OnboardingResult, BoxError> {
    let guild_id = guild.guild_id();

    if let Some(saved_id) = spec.saved_id {
        if let Some(saved_channel) = channels
            .iter()
            .find(|ch| ch.id == saved_id && ch.kind == DISCORD_GUILD_TEXT_CHANNEL_TYPE)
            .cloned()
        {
            let lower_name = saved_channel.name.to_ascii_lowercase();
            if category_id.is_some()
                && ((saved_channel.parent_id.is_none() && lower_name == spec.channel_name)
                    || lower_name.starts_with("sport-reporter"))
            {
                maybe_move_into_category(&saved_channel, category_id, guild).await;
            }
            return Ok(OnboardingResult::AlreadyConfigured {
                channel_id: saved_id,
            });
        }

        warn!(
            guild_id,
            saved_id = %saved_id,
            channel_name = spec.channel_name,
            "Saved onboarding channel no longer exists in guild; re-linking or recreating"
        );
    }

    // When organizing under the Sport Reporter category, only match channels inside that category
    // so we never hijack a server's pre-existing top-level #general channel.
    if let Some(existing) = channels
        .iter()
        .find(|ch| {
            ch.kind == DISCORD_GUILD_TEXT_CHANNEL_TYPE
                && ch.name.eq_ignore_ascii_case(spec.channel_name)
                && (category_id.is_none() || ch.parent_id.as_deref() == category_id)
        })
        .cloned()
    {
        maybe_move_into_category(&existing, category_id, guild).await;
        (spec.save_fn)(repo, guild_id, &existing.id);
        let _ = repo.record_audit(
            guild_id,
            "system:onboarding",
            "Sport Reporter",
            spec.linked_action,
            &format!(
                "Linked existing #{} ({}) as {}",
                existing.name, existing.id, spec.audit_label
            ),
        );
        info!(
            guild_id,
            channel_id = %existing.id,
            channel_name = spec.channel_name,
            "Linked existing onboarding channel"
        );
        return Ok(OnboardingResult::LinkedExisting {
            channel_id: existing.id,
        });
    }

    if !guild.has_manage_channels_permission().await {
        warn!(
            guild_id,
            guild_name = guild.guild_name(),
            channel_name = spec.channel_name,
            "Skipped creating onboarding channel (missing Manage Channels permission)"
        );
        return Ok(OnboardingResult::MissingPermission);
    }

    let created = guild
        .create_channel(CreateChannelRequest {
            name: spec.channel_name.to_owned(),
            kind: DISCORD_GUILD_TEXT_CHANNEL_TYPE,
            topic: Some(spec.topic.to_owned()),
            parent_id: category_id.map(ToOwned::to_owned),
            reason: spec.reason.to_owned(),
        })
        .await?;

    (spec.save_fn)(repo, guild_id, &created.id);
    let _ = repo.record_audit(
        guild_id,
        "system:onboarding",
        "Sport Reporter",
        spec.created_action,
        &format!(
            "Created #{} ({}) as {}",
            created.name, created.id, spec.audit_label
        ),
    );

    let welcome = (spec.build_embed)();
    if let Err(err) = guild
        .send_embed(&created.id, &welcome, spec.silent_welcome)
        .await
    {
        warn!(
            err = %err,
            guild_id,
            channel_id = %created.id,
            channel_name = spec.channel_name,
            "Created onboarding channel but failed to post welcome message"
        );
    }

    info!(
        guild_id,
        channel_id = %created.id,
        channel_name = spec.channel_name,
        "Created onboarding channel"
    );
    let id = created.id.clone();
    channels.push(created);
    Ok(OnboardingResult::Created { channel_id: id })
}

pub async fn ensure_all_onboarding_channels(
    guild: &dyn OnboardingGuild,
    repo: &SettingsRepository,
) -> Result<OnboardingSummary, BoxError> {
    let guild_id = guild.guild_id();
    let mut channels = match guild.list_channels().await {
        Ok(list) => list,
        Err(err) => {
            warn!(
                err = %err,
                guild_id,
                "Failed to refresh guild channels before onboarding"
            );
            Vec::new()
        }
    };

    let category_id = ensure_sport_reporter_category(guild, &mut channels).await?;
    let cat_ref = category_id.as_deref();
    let settings = repo.get_server_settings(guild_id).ok().flatten();

    let updates = ensure_named_channel(
        guild,
        repo,
        &mut channels,
        cat_ref,
        OnboardingChannelSpec {
            channel_name: DEFAULT_CHANNEL_NAME,
            topic: "Spoiler-safe rosters and match results for NBA, English Premier League, and LoL Esports.",
            reason: "Sport Reporter initial server onboarding",
            linked_action: "channel_linked",
            created_action: "channel_created",
            audit_label: "default updates channel",
            silent_welcome: false,
            saved_id: settings
                .as_ref()
                .and_then(|s| s.default_channel_id.clone()),
            save_fn: |r, g, c| {
                let _ = r.set_default_channel(g, c, "system:onboarding");
            },
            build_embed: build_welcome_embed,
        },
    )
    .await?;

    let news = ensure_named_channel(
        guild,
        repo,
        &mut channels,
        cat_ref,
        OnboardingChannelSpec {
            channel_name: DEFAULT_NEWS_CHANNEL_NAME,
            topic: "Spoiler-safe scheduled news, trades, transfers, and reports across all followed sports.",
            reason: "Sport Reporter shared sports news channel onboarding",
            linked_action: "news_channel_linked",
            created_action: "news_channel_created",
            audit_label: "sports news digest channel",
            silent_welcome: false,
            saved_id: settings.as_ref().and_then(|s| s.news_channel_id.clone()),
            save_fn: |r, g, c| {
                let _ = r.set_news_channel(g, Some(c), "system:onboarding");
            },
            build_embed: build_news_welcome_embed,
        },
    )
    .await?;

    let health = ensure_named_channel(
        guild,
        repo,
        &mut channels,
        cat_ref,
        OnboardingChannelSpec {
            channel_name: DEFAULT_HEALTH_CHANNEL_NAME,
            topic: "Silent diagnostic warnings for upstream feed errors and rate limits.",
            reason: "Sport Reporter health alert channel onboarding",
            linked_action: "health_channel_linked",
            created_action: "health_channel_created",
            audit_label: "silent feed health channel",
            silent_welcome: true,
            saved_id: settings.as_ref().and_then(|s| s.health_channel_id.clone()),
            save_fn: |r, g, c| {
                let _ = r.set_health_channel(g, Some(c), "system:onboarding");
            },
            build_embed: build_health_welcome_embed,
        },
    )
    .await?;

    if let Ok(routes) = repo.get_league_channel_routes(guild_id) {
        for route in routes {
            let exists = channels
                .iter()
                .any(|ch| ch.id == route.channel_id && ch.kind == DISCORD_GUILD_TEXT_CHANNEL_TYPE);
            if !exists {
                let _ = repo.delete_league_channel_route(guild_id, route.league_code);
                let _ = repo.record_audit(
                    guild_id,
                    "system:onboarding",
                    "Sport Reporter",
                    "league_route_pruned",
                    &format!(
                        "Pruned deleted {} channel override ({}); fell back to default channel",
                        route.league_code, route.channel_id
                    ),
                );
                warn!(
                    guild_id,
                    league_code = %route.league_code,
                    channel_id = %route.channel_id,
                    "Pruned deleted league channel override on startup"
                );
            }
        }
    }

    Ok(OnboardingSummary {
        category_id,
        updates,
        news,
        health,
    })
}
