//! Slash command definitions, shared interaction traits, autocomplete routing, and dispatch.

pub mod channel;
pub mod config;
pub mod cs2;
pub mod epl;
pub mod help;
pub mod lol;
pub mod nba;
pub mod news;
pub mod sport;
pub mod status;
pub mod team;
pub mod valorant;

use std::sync::Arc;

use sr_core::domain::{BoxError, BoxFuture, LeagueCode, LEAGUE_CODES};
use sr_core::embed::{ActionRow, Attachment, Embed};
use sr_db::{
    Database, HealthRepository, MatchRepository, SettingsRepository, SubscriptionRepository,
};
use sr_engine::PollingMode;
use sr_render::SvgRenderer;
use twilight_model::application::command::{Command, CommandOptionChoice};

use crate::discord::convert::string_choice;
use crate::discord::interactions::reveal::RevealCache;

pub const REQUIRED_CHANNEL_PERMISSION_LABELS: [&str; 3] =
    ["View Channel", "Send Messages", "Embed Links"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandAttachment {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandChannel {
    pub id: String,
    pub name: Option<String>,
    pub kind: u8,
    pub missing_permissions: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandReply {
    pub content: Option<String>,
    pub embeds: Vec<Embed>,
    pub components: Vec<ActionRow>,
    pub files: Vec<Attachment>,
    pub ephemeral: bool,
}

impl CommandReply {
    pub fn content(text: impl Into<String>) -> Self {
        Self {
            content: Some(text.into()),
            ..Self::default()
        }
    }

    pub fn ephemeral_content(text: impl Into<String>) -> Self {
        Self {
            content: Some(text.into()),
            ephemeral: true,
            ..Self::default()
        }
    }

    pub fn embeds(embeds: Vec<Embed>) -> Self {
        Self {
            embeds,
            ..Self::default()
        }
    }

    pub fn ephemeral_embeds(embeds: Vec<Embed>) -> Self {
        Self {
            embeds,
            ephemeral: true,
            ..Self::default()
        }
    }
}

/// Abstract slash-command interaction surface usable by Twilight and unit test mocks.
pub trait SlashInteraction: Send + Sync {
    fn command_name(&self) -> &str;
    fn guild_id(&self) -> Option<&str>;
    fn user_id(&self) -> &str;
    fn username(&self) -> &str;
    fn member_display_name(&self) -> Option<&str> {
        None
    }
    fn subcommand(&self) -> Option<&str>;
    fn get_string(&self, name: &str) -> Option<&str>;
    fn get_integer(&self, name: &str) -> Option<i64>;
    fn get_channel(&self, name: &str) -> Option<CommandChannel>;
    fn get_attachment(&self, name: &str) -> Option<CommandAttachment>;
    fn reply(&self, reply: CommandReply) -> BoxFuture<'_, Result<(), BoxError>>;
    fn defer_ephemeral(&self) -> BoxFuture<'_, Result<(), BoxError>>;
    fn edit_reply(&self, reply: CommandReply) -> BoxFuture<'_, Result<(), BoxError>>;
    fn follow_up(&self, reply: CommandReply) -> BoxFuture<'_, Result<(), BoxError>> {
        self.reply(reply)
    }

    fn actor_display_name(&self) -> &str {
        self.member_display_name()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.username())
    }
}

/// Abstract autocomplete interaction surface.
pub trait AutocompleteInteraction: Send + Sync {
    fn command_name(&self) -> &str;
    fn guild_id(&self) -> Option<&str>;
    fn subcommand(&self) -> Option<&str>;
    fn get_string(&self, name: &str) -> Option<&str>;
    fn focused(&self) -> Option<(&str, &str)>;
    fn respond(&self, choices: Vec<(String, String)>) -> BoxFuture<'_, Result<(), BoxError>>;
}

/// Abstract button component interaction surface (used for `/team remove` confirmations).
pub trait ButtonInteraction: Send + Sync {
    fn guild_id(&self) -> Option<&str>;
    fn custom_id(&self) -> &str;
    fn user_id(&self) -> &str;
    fn username(&self) -> &str;
    fn member_display_name(&self) -> Option<&str> {
        None
    }
    fn update(
        &self,
        content: String,
        components: Vec<ActionRow>,
    ) -> BoxFuture<'_, Result<(), BoxError>>;
    fn reply_ephemeral(&self, content: String) -> BoxFuture<'_, Result<(), BoxError>>;
    fn follow_up(&self, content: String) -> BoxFuture<'_, Result<(), BoxError>>;

    fn actor_display_name(&self) -> &str {
        self.member_display_name()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.username())
    }
}

pub fn league_choices() -> Vec<CommandOptionChoice> {
    LEAGUE_CODES
        .iter()
        .map(|code| string_choice(code.label(), code.as_str()))
        .collect()
}

pub fn parse_league_code(raw: &str) -> Option<LeagueCode> {
    raw.trim().parse::<LeagueCode>().ok()
}

/// Returns all 11 guild slash command definitions in the exact TS registration order.
pub fn all_commands() -> Vec<Command> {
    vec![
        channel::channel_command_data(),
        team::team_command_data(),
        status::status_command_data(),
        config::config_command_data(),
        nba::nba_command_data(),
        epl::epl_command_data(),
        lol::lol_command_data(),
        valorant::valorant_command_data(),
        cs2::cs2_command_data(),
        news::news_command_data(),
        help::help_command_data(),
    ]
}

/// Shared runtime context passed to slash command dispatch.
pub struct CommandContext<'a> {
    pub db: &'a Database,
    pub settings_repo: &'a SettingsRepository,
    pub sub_repo: &'a SubscriptionRepository,
    pub health_repo: &'a HealthRepository,
    pub match_repo: &'a MatchRepository,
    pub renderer: &'a dyn SvgRenderer,
    pub reveal_cache: &'a RevealCache,
    pub started_at_ms: i64,
    pub provider_names: &'a [&'static str],
    pub polling_mode: PollingMode,
    pub lol_riot_api_key: Option<&'a str>,
    pub valorant_riot_api_key: Option<&'a str>,
    pub execute_news_check: Option<&'a news::NewsCheckExecutor>,
    pub commands: &'a [Command],
}

pub async fn dispatch_autocomplete(
    interaction: &dyn AutocompleteInteraction,
    sub_repo: &SubscriptionRepository,
) -> Result<(), BoxError> {
    match interaction.command_name() {
        "team" => team::handle_team_autocomplete(interaction, sub_repo).await,
        "nba" => sport::handle_team_autocomplete(LeagueCode::Nba, interaction, sub_repo).await,
        "epl" => sport::handle_team_autocomplete(LeagueCode::Epl, interaction, sub_repo).await,
        "lol" => sport::handle_team_autocomplete(LeagueCode::Lol, interaction, sub_repo).await,
        "valorant" => {
            sport::handle_team_autocomplete(LeagueCode::Valorant, interaction, sub_repo).await
        }
        "cs2" => sport::handle_team_autocomplete(LeagueCode::Cs2, interaction, sub_repo).await,
        _ => Ok(()),
    }
}

pub async fn dispatch_command(
    interaction: &dyn SlashInteraction,
    ctx: &CommandContext<'_>,
) -> Result<(), BoxError> {
    match interaction.command_name() {
        "channel" => channel::handle_channel_command(interaction, ctx.settings_repo).await,
        "team" => team::handle_team_command(interaction, ctx.sub_repo, ctx.settings_repo).await,
        "bot-status" => {
            status::handle_status_command(
                interaction,
                &status::StatusCommandDeps {
                    settings_repo: ctx.settings_repo,
                    sub_repo: ctx.sub_repo,
                    health_repo: ctx.health_repo,
                    match_repo: ctx.match_repo,
                    started_at_ms: ctx.started_at_ms,
                    provider_names: ctx.provider_names,
                    polling_mode: ctx.polling_mode,
                    now: None,
                },
            )
            .await
        }
        "config" => {
            config::handle_config_command(
                interaction,
                &config::ConfigCommandDeps {
                    db: ctx.db,
                    settings_repo: ctx.settings_repo,
                    sub_repo: ctx.sub_repo,
                    fetch_text: None,
                    now: None,
                },
            )
            .await
        }
        "nba" => {
            nba::handle_nba_command(
                interaction,
                &nba::NbaCommandDeps {
                    sub_repo: ctx.sub_repo,
                    renderer: ctx.renderer,
                    now: None,
                    standings_fetcher: None,
                    schedule_fetcher: None,
                    scoreboard_date_fetcher: None,
                    summary_fetcher: None,
                },
            )
            .await
        }
        "epl" => {
            epl::handle_epl_command(
                interaction,
                &epl::EplCommandDeps {
                    sub_repo: ctx.sub_repo,
                    renderer: ctx.renderer,
                    now: None,
                    standings_fetcher: None,
                    schedule_fetcher: None,
                    scoreboard_date_fetcher: None,
                    summary_fetcher: None,
                },
            )
            .await
        }
        "lol" => {
            lol::handle_lol_command(
                interaction,
                &lol::LolCommandDeps {
                    sub_repo: ctx.sub_repo,
                    renderer: ctx.renderer,
                    riot_api_key: ctx.lol_riot_api_key,
                    now: None,
                    standings_fetcher: None,
                    schedule_fetcher: None,
                    series_summary_fetcher: None,
                    assets_loader: None,
                },
            )
            .await
        }
        "valorant" => {
            valorant::handle_valorant_command(
                interaction,
                &valorant::ValorantCommandDeps {
                    sub_repo: ctx.sub_repo,
                    renderer: ctx.renderer,
                    riot_api_key: ctx.valorant_riot_api_key,
                    now: None,
                    standings_fetcher: None,
                    schedule_fetcher: None,
                    series_summary_fetcher: None,
                    assets_loader: None,
                },
            )
            .await
        }
        "cs2" => {
            cs2::handle_cs2_command(
                interaction,
                &cs2::Cs2CommandDeps {
                    sub_repo: ctx.sub_repo,
                    renderer: ctx.renderer,
                    now: None,
                    standings_fetcher: None,
                    schedule_fetcher: None,
                    results_fetcher: None,
                    series_summary_fetcher: None,
                    assets_loader: None,
                },
            )
            .await
        }
        "news" => {
            news::handle_news_command(
                interaction,
                &news::NewsCommandDeps {
                    execute_news_check: ctx.execute_news_check.cloned(),
                },
            )
            .await
        }
        "help" => help::handle_help_command(interaction, ctx.commands).await,
        unknown => {
            interaction
                .reply(CommandReply::ephemeral_content(format!(
                    "Unknown command: /{unknown}"
                )))
                .await
        }
    }
}

pub type SharedNewsCheckExecutor = Arc<news::NewsCheckExecutor>;
