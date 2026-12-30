//! `/config` slash command handler matching `src/discord/commands/config.ts`.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use sr_core::domain::{BoxError, BoxFuture};
use sr_core::embed::Attachment;
use sr_core::http::{fetch_text, FetchOptions};
use sr_db::{
    export_config_json, import_config_json, ConfigImportActor, Database, SettingsRepository,
    SubscriptionRepository,
};
use tracing::{info, warn};
use twilight_model::application::command::Command;

use crate::discord::commands::{CommandReply, SlashInteraction};
use crate::discord::convert::{attachment_opt, slash_command, subcommand_opt};

const MAX_IMPORT_BYTES: u64 = 1_048_576;

pub type ConfigTextFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<String, BoxError>> + Send + Sync>;

pub fn config_command_data() -> Command {
    slash_command(
        "config",
        "Export or restore Sport Reporter subscriptions and channel settings",
        vec![
            subcommand_opt(
                "export",
                "Download a JSON snapshot of teams and channel routing",
                vec![],
            ),
            subcommand_opt(
                "import",
                "Restore teams and channel routing from an exported JSON snapshot",
                vec![attachment_opt(
                    "file",
                    "Exported sport_reporter_config_*.json file",
                    true,
                )],
            ),
        ],
    )
}

pub struct ConfigCommandDeps<'a> {
    pub db: &'a Database,
    pub settings_repo: &'a SettingsRepository,
    pub sub_repo: &'a SubscriptionRepository,
    pub fetch_text: Option<ConfigTextFetcher>,
    pub now: Option<DateTime<Utc>>,
}

pub async fn handle_config_command(
    interaction: &dyn SlashInteraction,
    deps: &ConfigCommandDeps<'_>,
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
    let now = deps.now.unwrap_or_else(Utc::now);

    match subcommand {
        "export" => {
            let json_text = export_config_json(deps.settings_repo, deps.sub_repo, guild_id, now)?;
            let routes_count = deps
                .settings_repo
                .get_league_channel_routes(guild_id)?
                .len();
            let subs_count = deps.sub_repo.list_subscriptions(guild_id, None)?.len();
            let file_name = format!("sport_reporter_config_{}.json", now.format("%Y-%m-%d"));

            info!(
                guild_id,
                actor = actor_name,
                routes_count,
                subs_count,
                "Exported configuration JSON snapshot"
            );

            interaction
                .reply(CommandReply {
                    content: Some(format!(
                        "Exported **{subs_count}** team subscription(s) and **{routes_count}** league channel route(s). Save this file somewhere safe to restore later with `/config import`."
                    )),
                    embeds: Vec::new(),
                    components: Vec::new(),
                    files: vec![Attachment::new(file_name, json_text.into_bytes())
                        .with_content_type("application/json")],
                    ephemeral: true,
                })
                .await
        }
        "import" => {
            let Some(attachment) = interaction.get_attachment("file") else {
                return interaction
                    .reply(CommandReply::ephemeral_content(
                        "Please attach a valid `.json` configuration export file.",
                    ))
                    .await;
            };
            if attachment.size > MAX_IMPORT_BYTES {
                return interaction
                    .reply(CommandReply::ephemeral_content(
                        "Configuration file is too large (maximum allowed size is 1 MB).",
                    ))
                    .await;
            }

            let raw_res = match &deps.fetch_text {
                Some(fetcher) => fetcher(attachment.url.clone()).await,
                None => fetch_text(
                    &attachment.url,
                    FetchOptions {
                        timeout: Duration::from_secs(10),
                        ..FetchOptions::default()
                    },
                )
                .await
                .map_err(|e| -> BoxError { Box::new(e) }),
            };
            let raw_text = match raw_res {
                Ok(text) => text,
                Err(err) => {
                    return interaction
                        .reply(CommandReply::ephemeral_content(format!(
                            "Could not download the uploaded configuration file: {err}"
                        )))
                        .await;
                }
            };

            let actor = ConfigImportActor {
                id: interaction.user_id().to_owned(),
                name: actor_name.to_owned(),
            };
            match import_config_json(deps.db, guild_id, &raw_text, &actor) {
                Ok(summary) => {
                    info!(
                        guild_id,
                        actor = actor_name,
                        restored_subscriptions = summary.restored_subscriptions,
                        restored_routes = summary.restored_routes,
                        "Imported configuration JSON snapshot"
                    );
                    interaction
                        .reply(CommandReply::content(format!(
                            "**{actor_name}** restored Sport Reporter configuration from `{}`: **{}** team(s) and **{}** league channel route(s).",
                            attachment.name,
                            summary.restored_subscriptions,
                            summary.restored_routes
                        )))
                        .await
                }
                Err(err) => {
                    let msg: String = err.to_string().chars().take(180).collect();
                    warn!(
                        guild_id,
                        actor = actor_name,
                        err = %msg,
                        "Rejected invalid config import"
                    );
                    interaction
                        .reply(CommandReply::ephemeral_content(format!(
                            "Could not import `{}`: invalid configuration schema ({msg}). Your existing settings were not changed.",
                            attachment.name
                        )))
                        .await
                }
            }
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
