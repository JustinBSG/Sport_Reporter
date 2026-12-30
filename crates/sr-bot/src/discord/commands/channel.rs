//! `/channel` slash command handler matching `src/discord/commands/channel.ts`.

use std::collections::HashMap;

use sr_core::domain::{BoxError, LEAGUE_CODES};
use sr_core::embed::{EmbedBuilder, EmbedField, NEUTRAL_EMBED_COLOR};
use sr_db::SettingsRepository;
use tracing::info;
use twilight_model::application::command::Command;

use crate::discord::commands::{
    league_choices, parse_league_code, CommandChannel, CommandReply, SlashInteraction,
};
use crate::discord::convert::{guild_text_channel_opt, slash_command, string_opt, subcommand_opt};
use crate::discord::onboarding::{
    DEFAULT_HEALTH_CHANNEL_NAME, DEFAULT_NEWS_CHANNEL_NAME, DISCORD_GUILD_TEXT_CHANNEL_TYPE,
};

pub fn channel_command_data() -> Command {
    let choices = league_choices();
    slash_command(
        "channel",
        "Configure which Discord channels receive Sport Reporter updates",
        vec![
            subcommand_opt(
                "set",
                "Set the default updates channel or a specific channel for one league",
                vec![
                    guild_text_channel_opt("channel", "Target text channel for match updates", true),
                    string_opt(
                        "league",
                        "Optional: route only this league to the chosen channel",
                        false,
                        false,
                        Some(choices.clone()),
                    ),
                ],
            ),
            subcommand_opt(
                "reset",
                "Send a league back to the server default updates channel",
                vec![string_opt(
                    "league",
                    "League override to clear",
                    true,
                    false,
                    Some(choices),
                )],
            ),
            subcommand_opt(
                "show",
                "Show the current default channel and per-league channel routes",
                vec![],
            ),
            subcommand_opt(
                "health",
                "Set the channel for feed health warnings and diagnostic alerts",
                vec![guild_text_channel_opt(
                    "channel",
                    &format!(
                        "Target text channel for silent feed health alerts (default: #{DEFAULT_HEALTH_CHANNEL_NAME})"
                    ),
                    true,
                )],
            ),
            subcommand_opt(
                "news",
                "Set the dedicated channel for scheduled sports news digests",
                vec![guild_text_channel_opt(
                    "channel",
                    &format!(
                        "Target text channel for scheduled sports news digests (default: #{DEFAULT_NEWS_CHANNEL_NAME})"
                    ),
                    true,
                )],
            ),
        ],
    )
}

async fn validate_text_channel(
    interaction: &dyn SlashInteraction,
    target: Option<CommandChannel>,
    command_hint: &str,
) -> Result<Option<CommandChannel>, BoxError> {
    let Some(channel) = target else {
        interaction
            .reply(CommandReply::ephemeral_content(
                "Please choose a standard server text channel.",
            ))
            .await?;
        return Ok(None);
    };
    if channel.kind != DISCORD_GUILD_TEXT_CHANNEL_TYPE {
        interaction
            .reply(CommandReply::ephemeral_content(
                "Please choose a standard server text channel.",
            ))
            .await?;
        return Ok(None);
    }
    if !channel.missing_permissions.is_empty() {
        interaction
            .reply(CommandReply::ephemeral_content(format!(
                "Cannot use <#{}> because I am missing permission(s): **{}**. Update that channel's permissions and run `{command_hint}` again.",
                channel.id,
                channel.missing_permissions.join(", ")
            )))
            .await?;
        return Ok(None);
    }
    Ok(Some(channel))
}

pub async fn handle_channel_command(
    interaction: &dyn SlashInteraction,
    repo: &SettingsRepository,
) -> Result<(), BoxError> {
    let Some(guild_id) = interaction.guild_id() else {
        return interaction
            .reply(CommandReply::ephemeral_content(
                "This command can only be used inside a Discord server.",
            ))
            .await;
    };
    let subcommand = interaction.subcommand().unwrap_or("");
    let actor_name = interaction.actor_display_name();

    match subcommand {
        "set" => {
            let league_raw = interaction.get_string("league");
            let league = match league_raw {
                Some(raw) => match parse_league_code(raw) {
                    Some(code) => Some(code),
                    None => {
                        return interaction
                            .reply(CommandReply::ephemeral_content(
                                "Unsupported league selection.",
                            ))
                            .await;
                    }
                },
                None => None,
            };

            let Some(target) = validate_text_channel(
                interaction,
                interaction.get_channel("channel"),
                "/channel set",
            )
            .await?
            else {
                return Ok(());
            };
            let name_or_id = target.name.as_deref().unwrap_or(&target.id);

            if let Some(code) = league {
                repo.set_league_channel_route(guild_id, code, &target.id, actor_name)?;
                repo.record_audit(
                    guild_id,
                    interaction.user_id(),
                    actor_name,
                    "channel_set_league",
                    &format!("{} -> #{name_or_id} ({})", code.label(), target.id),
                )?;
                info!(
                    guild_id,
                    league = %code,
                    channel_id = %target.id,
                    actor = actor_name,
                    "Updated league channel route"
                );
                interaction
                    .reply(CommandReply::content(format!(
                        "**{actor_name}** set **{}** updates to <#{}>.",
                        code.label(),
                        target.id
                    )))
                    .await
            } else {
                repo.set_default_channel(guild_id, &target.id, actor_name)?;
                repo.record_audit(
                    guild_id,
                    interaction.user_id(),
                    actor_name,
                    "channel_set_default",
                    &format!("Default -> #{name_or_id} ({})", target.id),
                )?;
                info!(
                    guild_id,
                    channel_id = %target.id,
                    actor = actor_name,
                    "Updated default updates channel"
                );
                interaction
                    .reply(CommandReply::content(format!(
                        "**{actor_name}** set the default updates channel to <#{}>.",
                        target.id
                    )))
                    .await
            }
        }
        "reset" => {
            let Some(code) = interaction.get_string("league").and_then(parse_league_code) else {
                return interaction
                    .reply(CommandReply::ephemeral_content(
                        "Please choose a valid league to reset.",
                    ))
                    .await;
            };
            let removed = repo.delete_league_channel_route(guild_id, code)?;
            if !removed {
                return interaction
                    .reply(CommandReply::ephemeral_content(format!(
                        "**{}** already uses the default updates channel.",
                        code.label()
                    )))
                    .await;
            }
            let default_label = repo
                .get_server_settings(guild_id)?
                .and_then(|s| s.default_channel_id)
                .map(|id| format!("<#{id}>"))
                .unwrap_or_else(|| "Not configured yet".to_owned());

            repo.record_audit(
                guild_id,
                interaction.user_id(),
                actor_name,
                "channel_reset_league",
                &format!("{} reset to default", code.label()),
            )?;
            info!(
                guild_id,
                league = %code,
                actor = actor_name,
                "Reset league channel route"
            );
            interaction
                .reply(CommandReply::content(format!(
                    "**{actor_name}** reset **{}** updates back to the default channel ({default_label}).",
                    code.label()
                )))
                .await
        }
        "health" => {
            let Some(target) = validate_text_channel(
                interaction,
                interaction.get_channel("channel"),
                "/channel health",
            )
            .await?
            else {
                return Ok(());
            };
            let name_or_id = target.name.as_deref().unwrap_or(&target.id);
            repo.set_health_channel(guild_id, Some(&target.id), actor_name)?;
            repo.record_audit(
                guild_id,
                interaction.user_id(),
                actor_name,
                "channel_set_health",
                &format!("Health -> #{name_or_id} ({})", target.id),
            )?;
            info!(
                guild_id,
                channel_id = %target.id,
                actor = actor_name,
                "Updated feed health alert channel"
            );
            interaction
                .reply(CommandReply::content(format!(
                    "**{actor_name}** set the feed health alert channel to <#{}>.",
                    target.id
                )))
                .await
        }
        "news" => {
            let Some(target) = validate_text_channel(
                interaction,
                interaction.get_channel("channel"),
                "/channel news",
            )
            .await?
            else {
                return Ok(());
            };
            let name_or_id = target.name.as_deref().unwrap_or(&target.id);
            repo.set_news_channel(guild_id, Some(&target.id), actor_name)?;
            repo.record_audit(
                guild_id,
                interaction.user_id(),
                actor_name,
                "channel_set_news",
                &format!("News Digest -> #{name_or_id} ({})", target.id),
            )?;
            info!(
                guild_id,
                channel_id = %target.id,
                actor = actor_name,
                "Updated sports news digest channel"
            );
            interaction
                .reply(CommandReply::content(format!(
                    "**{actor_name}** set the sports news digest channel to <#{}>.",
                    target.id
                )))
                .await
        }
        "show" => {
            let settings = repo.get_server_settings(guild_id)?;
            let routes = repo.get_league_channel_routes(guild_id)?;
            let route_by_league: HashMap<_, _> = routes
                .into_iter()
                .map(|r| (r.league_code, r.channel_id))
                .collect();

            let default_id = settings
                .as_ref()
                .and_then(|s| s.default_channel_id.as_deref());
            let default_text = match default_id {
                Some(id) => format!("<#{id}>"),
                None => "Not configured yet — run `/channel set`".to_owned(),
            };
            let health_text = match settings
                .as_ref()
                .and_then(|s| s.health_channel_id.as_deref())
            {
                Some(id) => format!("<#{id}>"),
                None => "Not configured (falls back to owner DM if configured)".to_owned(),
            };
            let news_text = match settings.as_ref().and_then(|s| s.news_channel_id.as_deref()) {
                Some(id) => format!("<#{id}>"),
                None => match default_id {
                    Some(id) => format!("<#{id}> *(falls back to default channel)*"),
                    None => "Not configured yet — run `/channel news`".to_owned(),
                },
            };

            let league_lines: Vec<String> = LEAGUE_CODES
                .iter()
                .map(|code| {
                    if let Some(override_id) = route_by_league.get(code) {
                        format!(
                            "• **{}:** <#{override_id}> *(custom channel)*",
                            code.label()
                        )
                    } else if let Some(id) = default_id {
                        format!("• **{}:** <#{id}> *(default)*", code.label())
                    } else {
                        format!("• **{}:** Not configured", code.label())
                    }
                })
                .collect();

            let embed = EmbedBuilder::new()
                .color(NEUTRAL_EMBED_COLOR)
                .title("Sport Reporter — Channel Routing")
                .fields([
                    EmbedField::new("Default Channel", default_text),
                    EmbedField::new("Health Alert Channel", health_text),
                    EmbedField::new("News Digest Channel", news_text),
                    EmbedField::new("League Routes", league_lines.join("\n")),
                ])
                .build();

            interaction.reply(CommandReply::embeds(vec![embed])).await
        }
        other => {
            interaction
                .reply(CommandReply::ephemeral_content(format!(
                    "Unknown subcommand: {other}"
                )))
                .await
        }
    }
}
