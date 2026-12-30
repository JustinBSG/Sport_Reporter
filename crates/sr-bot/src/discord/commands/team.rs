//! `/team` slash command handler and remove confirm/cancel buttons matching `src/discord/commands/team.ts`.

use sr_core::domain::{BoxError, LeagueCode, LEAGUE_CODES};
use sr_core::embed::{ActionRow, Button, EmbedBuilder, EmbedField, NEUTRAL_EMBED_COLOR};
use sr_db::{AddSubscriptionInput, SettingsRepository, SubscriptionRepository};
use tracing::info;
use twilight_model::application::command::Command;

use crate::discord::commands::{
    league_choices, parse_league_code, AutocompleteInteraction, ButtonInteraction, CommandReply,
    SlashInteraction,
};
use crate::discord::convert::{slash_command, string_opt, subcommand_opt};

pub const TEAM_REMOVE_CONFIRM_PREFIX: &str = "team_remove_confirm:";
pub const TEAM_REMOVE_CANCEL_PREFIX: &str = "team_remove_cancel:";

pub fn team_command_data() -> Command {
    let choices = league_choices();
    slash_command(
        "team",
        "Follow, view, or unfollow sports and esports teams",
        vec![
            subcommand_opt(
                "add",
                "Follow a team for pre-game rosters and spoiler-safe results",
                vec![
                    string_opt(
                        "league",
                        "Sport or esports league",
                        true,
                        false,
                        Some(choices.clone()),
                    ),
                    string_opt(
                        "team",
                        "Search team name or abbreviation (e.g. Lakers, T1, BLG, G2, Arsenal)",
                        true,
                        true,
                        None,
                    ),
                ],
            ),
            subcommand_opt(
                "remove",
                "Unfollow a team",
                vec![
                    string_opt(
                        "league",
                        "Sport or esports league",
                        true,
                        false,
                        Some(choices.clone()),
                    ),
                    string_opt("team", "Select a currently followed team", true, true, None),
                ],
            ),
            subcommand_opt(
                "list",
                "List all currently followed teams and their update channels",
                vec![string_opt(
                    "league",
                    "Optional: show only one league",
                    false,
                    false,
                    Some(choices),
                )],
            ),
        ],
    )
}

pub fn build_remove_confirm_id(
    league_code: LeagueCode,
    external_team_id: &str,
    requester_id: &str,
) -> String {
    format!("{TEAM_REMOVE_CONFIRM_PREFIX}{league_code}:{external_team_id}:{requester_id}")
}

pub fn build_remove_cancel_id(requester_id: &str) -> String {
    format!("{TEAM_REMOVE_CANCEL_PREFIX}{requester_id}")
}

pub async fn handle_team_autocomplete(
    interaction: &dyn AutocompleteInteraction,
    sub_repo: &SubscriptionRepository,
) -> Result<(), BoxError> {
    let Some(guild_id) = interaction.guild_id() else {
        return interaction.respond(Vec::new()).await;
    };
    let Some(league) = interaction.get_string("league").and_then(parse_league_code) else {
        return interaction.respond(Vec::new()).await;
    };
    let query = interaction.focused().map(|(_, v)| v).unwrap_or("");
    let subcommand = interaction.subcommand().unwrap_or("");

    match subcommand {
        "add" => {
            let matches = sub_repo
                .search_catalog(league, query, 25)
                .unwrap_or_default();
            let choices = matches
                .into_iter()
                .map(|entry| (entry.display_name, entry.external_team_id))
                .collect();
            interaction.respond(choices).await
        }
        "remove" => {
            let matches = sub_repo
                .search_subscriptions(guild_id, league, query, 25)
                .unwrap_or_default();
            let choices = matches
                .into_iter()
                .map(|sub| (sub.canonical_name, sub.external_team_id))
                .collect();
            interaction.respond(choices).await
        }
        _ => interaction.respond(Vec::new()).await,
    }
}

pub async fn handle_team_command(
    interaction: &dyn SlashInteraction,
    sub_repo: &SubscriptionRepository,
    settings_repo: &SettingsRepository,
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
        "add" => {
            let Some(league) = interaction.get_string("league").and_then(parse_league_code) else {
                return interaction
                    .reply(CommandReply::ephemeral_content(
                        "Please choose a supported league and team.",
                    ))
                    .await;
            };
            let Some(team_input) = interaction
                .get_string("team")
                .filter(|s| !s.trim().is_empty())
            else {
                return interaction
                    .reply(CommandReply::ephemeral_content(
                        "Please choose a supported league and team.",
                    ))
                    .await;
            };

            let Some(team) = sub_repo.find_catalog_team_by_query(league, team_input)? else {
                return interaction
                    .reply(CommandReply::ephemeral_content(format!(
                        "Could not find a team matching \"{team_input}\" in **{}**. Pick a team from the autocomplete suggestions.",
                        league.label()
                    )))
                    .await;
            };

            let res = sub_repo.add_subscription(&AddSubscriptionInput {
                guild_id: guild_id.to_owned(),
                league_code: league,
                external_team_id: team.external_team_id.clone(),
                canonical_name: team.display_name.clone(),
                added_by_id: interaction.user_id().to_owned(),
                added_by_name: actor_name.to_owned(),
            })?;

            if !res.created {
                return interaction
                    .reply(CommandReply::ephemeral_content(format!(
                        "**{}** ({}) is already followed (added by **{}**).",
                        team.display_name,
                        league.label(),
                        res.subscription.added_by_name
                    )))
                    .await;
            }

            settings_repo.record_audit(
                guild_id,
                interaction.user_id(),
                actor_name,
                "team_add",
                &format!(
                    "{}: {} ({})",
                    league.label(),
                    team.display_name,
                    team.external_team_id
                ),
            )?;
            info!(
                guild_id,
                league = %league,
                team_id = %team.external_team_id,
                team = %team.display_name,
                actor = actor_name,
                "Added team subscription"
            );

            interaction
                .reply(CommandReply::content(format!(
                    "**{actor_name}** added **{}** ({}).",
                    team.display_name,
                    league.label()
                )))
                .await
        }
        "remove" => {
            let Some(league) = interaction.get_string("league").and_then(parse_league_code) else {
                return interaction
                    .reply(CommandReply::ephemeral_content(
                        "Please choose a supported league and team.",
                    ))
                    .await;
            };
            let Some(team_input) = interaction
                .get_string("team")
                .filter(|s| !s.trim().is_empty())
            else {
                return interaction
                    .reply(CommandReply::ephemeral_content(
                        "Please choose a supported league and team.",
                    ))
                    .await;
            };

            let Some(existing) =
                sub_repo.find_subscription_by_query(guild_id, league, team_input)?
            else {
                return interaction
                    .reply(CommandReply::ephemeral_content(format!(
                        "No followed team matching \"{team_input}\" was found in **{}**.",
                        league.label()
                    )))
                    .await;
            };

            if existing.added_by_id != interaction.user_id() {
                let row = ActionRow::new(vec![
                    Button::danger(
                        build_remove_confirm_id(
                            league,
                            &existing.external_team_id,
                            interaction.user_id(),
                        ),
                        "Confirm Remove",
                    ),
                    Button::secondary(build_remove_cancel_id(interaction.user_id()), "Cancel"),
                ]);
                return interaction
                    .reply(CommandReply {
                        content: Some(format!(
                            "**{}** ({}) was added by **{}**. Are you sure you want to remove it?",
                            existing.canonical_name,
                            league.label(),
                            existing.added_by_name
                        )),
                        embeds: Vec::new(),
                        components: vec![row],
                        files: Vec::new(),
                        ephemeral: true,
                    })
                    .await;
            }

            sub_repo.remove_subscription(guild_id, league, &existing.external_team_id)?;
            settings_repo.record_audit(
                guild_id,
                interaction.user_id(),
                actor_name,
                "team_remove",
                &format!(
                    "{}: {} ({})",
                    league.label(),
                    existing.canonical_name,
                    existing.external_team_id
                ),
            )?;
            info!(
                guild_id,
                league = %league,
                team_id = %existing.external_team_id,
                team = %existing.canonical_name,
                actor = actor_name,
                "Removed team subscription"
            );

            interaction
                .reply(CommandReply::content(format!(
                    "**{actor_name}** removed **{}** ({}).",
                    existing.canonical_name,
                    league.label()
                )))
                .await
        }
        "list" => {
            let filter_league = match interaction.get_string("league") {
                Some(raw) => match parse_league_code(raw) {
                    Some(code) => Some(code),
                    None => {
                        return interaction
                            .reply(CommandReply::ephemeral_content(
                                "Unsupported league filter.",
                            ))
                            .await;
                    }
                },
                None => None,
            };

            let subs = sub_repo.list_subscriptions(guild_id, filter_league)?;
            let mut builder = EmbedBuilder::new()
                .color(NEUTRAL_EMBED_COLOR)
                .title("Sport Reporter — Followed Teams");

            if subs.is_empty() {
                let desc = match filter_league {
                    Some(code) => format!(
                        "No teams followed in **{}** yet. Use `/team add` to follow one.",
                        code.label()
                    ),
                    None => "No teams are followed yet. Use `/team add` to start tracking teams."
                        .to_owned(),
                };
                builder = builder.description(desc);
                return interaction
                    .reply(CommandReply::embeds(vec![builder.build()]))
                    .await;
            }

            let target_leagues: &[LeagueCode] = match &filter_league {
                Some(code) => std::slice::from_ref(code),
                None => &LEAGUE_CODES,
            };

            for &code in target_leagues {
                let league_subs: Vec<_> = subs.iter().filter(|s| s.league_code == code).collect();
                if league_subs.is_empty() {
                    continue;
                }
                let channel_label = settings_repo
                    .resolve_channel_for_league(guild_id, code)?
                    .map(|id| format!("<#{id}>"))
                    .unwrap_or_else(|| "Not configured (`/channel set`)".to_owned());
                let lines: Vec<String> = league_subs
                    .iter()
                    .map(|sub| {
                        format!(
                            "• **{}** *(added by {})*",
                            sub.canonical_name, sub.added_by_name
                        )
                    })
                    .collect();
                builder = builder.field(
                    format!("{} ({})", code.label(), league_subs.len()),
                    format!("Updates: {channel_label}\n{}", lines.join("\n")),
                    false,
                );
            }

            interaction
                .reply(CommandReply::embeds(vec![builder.build()]))
                .await
        }
        other => {
            let _ = EmbedField::new("", "");
            interaction
                .reply(CommandReply::ephemeral_content(format!(
                    "Unknown subcommand: {other}"
                )))
                .await
        }
    }
}

pub async fn handle_team_button(
    interaction: &dyn ButtonInteraction,
    sub_repo: &SubscriptionRepository,
    settings_repo: &SettingsRepository,
) -> Result<(), BoxError> {
    let Some(guild_id) = interaction.guild_id() else {
        return interaction
            .reply_ephemeral("This action can only be used inside a Discord server.".to_owned())
            .await;
    };

    if let Some(requester_id) = interaction
        .custom_id()
        .strip_prefix(TEAM_REMOVE_CANCEL_PREFIX)
    {
        if interaction.user_id() != requester_id {
            return interaction
                .reply_ephemeral(
                    "Only the person who ran `/team remove` can cancel this action.".to_owned(),
                )
                .await;
        }
        return interaction
            .update("Cancelled — no teams were removed.".to_owned(), Vec::new())
            .await;
    }

    if let Some(payload) = interaction
        .custom_id()
        .strip_prefix(TEAM_REMOVE_CONFIRM_PREFIX)
    {
        let mut parts = payload.split(':');
        let (Some(league_raw), Some(team_id), Some(requester_id)) =
            (parts.next(), parts.next(), parts.next())
        else {
            return interaction
                .reply_ephemeral("Invalid confirmation action.".to_owned())
                .await;
        };
        let Some(league) = parse_league_code(league_raw) else {
            return interaction
                .reply_ephemeral("Invalid confirmation action.".to_owned())
                .await;
        };
        if team_id.is_empty() || requester_id.is_empty() {
            return interaction
                .reply_ephemeral("Invalid confirmation action.".to_owned())
                .await;
        }
        if interaction.user_id() != requester_id {
            return interaction
                .reply_ephemeral(
                    "Only the person who ran `/team remove` can confirm this removal.".to_owned(),
                )
                .await;
        }

        let Some(removed) = sub_repo.remove_subscription(guild_id, league, team_id)? else {
            return interaction
                .update("That team was already removed.".to_owned(), Vec::new())
                .await;
        };

        let actor_name = interaction.actor_display_name();
        settings_repo.record_audit(
            guild_id,
            interaction.user_id(),
            actor_name,
            "team_remove",
            &format!(
                "{}: {} ({}) [originally added by {}]",
                league.label(),
                removed.canonical_name,
                removed.external_team_id,
                removed.added_by_name
            ),
        )?;
        info!(
            guild_id,
            league = %league,
            team_id = %removed.external_team_id,
            team = %removed.canonical_name,
            actor = actor_name,
            "Removed cross-user team subscription after confirmation"
        );

        interaction
            .update(
                format!(
                    "Confirmed removal of **{}** ({}).",
                    removed.canonical_name,
                    league.label()
                ),
                Vec::new(),
            )
            .await?;

        interaction
            .follow_up(format!(
                "**{actor_name}** removed **{}** ({}) *(originally added by {})*.",
                removed.canonical_name,
                league.label(),
                removed.added_by_name
            ))
            .await?;
    }

    Ok(())
}
