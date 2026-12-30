//! Twilight Discord gateway + HTTP client matching `src/discord/client.ts`.
//!
//! Uses `Intents::GUILDS` with **zero in-memory Discord entity cache**.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use sr_core::domain::{BoxError, BoxFuture};
use sr_core::embed::{ActionRow, Attachment, Embed, MESSAGE_FLAG_SUPPRESS_NOTIFICATIONS};
use sr_db::{
    Database, HealthRepository, MatchRepository, SettingsRepository, SubscriptionRepository,
};
use sr_engine::{AlertDispatcher, EmbedSender, PollingMode};
use sr_render::SvgRenderer;
use tokio::sync::Notify;
use tracing::{error, info, warn};
use twilight_gateway::{Event, EventTypeFlags, Intents, Shard, ShardId, StreamExt as _};
use twilight_http::Client as HttpClient;
use twilight_model::application::command::{
    Command, CommandOptionChoice, CommandOptionChoiceValue,
};
use twilight_model::application::interaction::application_command::{
    CommandDataOption, CommandOptionValue,
};
use twilight_model::application::interaction::{Interaction, InteractionData, InteractionType};
use twilight_model::channel::message::MessageFlags;
use twilight_model::channel::permission_overwrite::PermissionOverwriteType;
use twilight_model::channel::{Channel, ChannelType};
use twilight_model::guild::Permissions;
use twilight_model::http::interaction::{
    InteractionResponse, InteractionResponseData, InteractionResponseType,
};
use twilight_model::id::marker::{
    ApplicationMarker, ChannelMarker, GuildMarker, MessageMarker, UserMarker,
};
use twilight_model::id::Id;

use crate::discord::commands::news::NewsCheckExecutor;
use crate::discord::commands::team::{
    handle_team_button, TEAM_REMOVE_CANCEL_PREFIX, TEAM_REMOVE_CONFIRM_PREFIX,
};
use crate::discord::commands::{
    all_commands, dispatch_autocomplete, dispatch_command, AutocompleteInteraction,
    ButtonInteraction, CommandAttachment, CommandChannel, CommandContext, CommandReply,
    SlashInteraction,
};
use crate::discord::convert::{
    to_twilight_attachments, to_twilight_components, to_twilight_embeds,
};
use crate::discord::interactions::cs2_reveal::{
    handle_cs2_reveal_button, Cs2RevealDeps, CS2_REVEAL_BUTTON_PREFIX,
};
use crate::discord::interactions::epl_reveal::{
    handle_epl_reveal_button, EplRevealDeps, EPL_REVEAL_BUTTON_PREFIX,
};
use crate::discord::interactions::lol_reveal::{
    handle_lol_reveal_button, LolRevealDeps, LOL_REVEAL_BUTTON_PREFIX,
};
use crate::discord::interactions::nba_reveal::{
    handle_nba_reveal_button, NbaRevealDeps, NBA_REVEAL_BUTTON_PREFIX,
};
use crate::discord::interactions::reveal::{RevealCache, RevealInteraction, RevealPayload};
use crate::discord::interactions::valorant_reveal::{
    handle_valorant_reveal_button, ValorantRevealDeps, VALORANT_REVEAL_BUTTON_PREFIX,
};
use crate::discord::onboarding::{
    ensure_all_onboarding_channels, CreateChannelRequest, OnboardingChannelInfo, OnboardingGuild,
};

pub type PollingModeFn = Arc<dyn Fn() -> PollingMode + Send + Sync>;
pub type OnReadyFn = Arc<dyn Fn() + Send + Sync>;

pub struct DiscordBotOptions {
    pub token: String,
    pub client_id: String,
    pub guild_id: String,
    pub db: Database,
    pub settings_repo: SettingsRepository,
    pub sub_repo: SubscriptionRepository,
    pub health_repo: HealthRepository,
    pub match_repo: MatchRepository,
    pub renderer: Arc<dyn SvgRenderer>,
    pub lol_riot_api_key: Option<String>,
    pub valorant_riot_api_key: Option<String>,
    pub started_at_ms: i64,
    pub provider_names: Vec<&'static str>,
    pub get_polling_mode: Option<PollingModeFn>,
    pub execute_news_check: Option<NewsCheckExecutor>,
    pub on_ready: Option<OnReadyFn>,
}

struct BotInner {
    http: Arc<HttpClient>,
    token: String,
    application_id: Id<ApplicationMarker>,
    guild_id: Id<GuildMarker>,
    guild_id_str: String,
    db: Database,
    settings_repo: SettingsRepository,
    sub_repo: SubscriptionRepository,
    health_repo: HealthRepository,
    match_repo: MatchRepository,
    renderer: Arc<dyn SvgRenderer>,
    reveal_cache: RevealCache,
    lol_riot_api_key: Option<String>,
    valorant_riot_api_key: Option<String>,
    started_at_ms: i64,
    provider_names: Vec<&'static str>,
    get_polling_mode: Option<PollingModeFn>,
    execute_news_check: Option<NewsCheckExecutor>,
    on_ready: Option<OnReadyFn>,
    commands: Vec<Command>,
    stopped: AtomicBool,
    stop_notify: Notify,
}

/// Cloneable handle to the Twilight Discord bot (`EmbedSender`, `AlertDispatcher`, and news senders).
#[derive(Clone)]
pub struct DiscordBot {
    inner: Arc<BotInner>,
}

impl DiscordBot {
    pub fn new(options: DiscordBotOptions) -> Result<Self, BoxError> {
        let application_id =
            parse_snowflake::<ApplicationMarker>(&options.client_id, "DISCORD_CLIENT_ID")?;
        let guild_id = parse_snowflake::<GuildMarker>(&options.guild_id, "DISCORD_GUILD_ID")?;
        let http = Arc::new(HttpClient::new(options.token.clone()));

        Ok(Self {
            inner: Arc::new(BotInner {
                http,
                token: options.token,
                application_id,
                guild_id,
                guild_id_str: options.guild_id,
                db: options.db,
                settings_repo: options.settings_repo,
                sub_repo: options.sub_repo,
                health_repo: options.health_repo,
                match_repo: options.match_repo,
                renderer: options.renderer,
                reveal_cache: RevealCache::default(),
                lol_riot_api_key: options.lol_riot_api_key,
                valorant_riot_api_key: options.valorant_riot_api_key,
                started_at_ms: options.started_at_ms,
                provider_names: options.provider_names,
                get_polling_mode: options.get_polling_mode,
                execute_news_check: options.execute_news_check,
                on_ready: options.on_ready,
                commands: all_commands(),
                stopped: AtomicBool::new(false),
                stop_notify: Notify::new(),
            }),
        })
    }

    pub fn http(&self) -> &Arc<HttpClient> {
        &self.inner.http
    }

    pub fn stop(&self) {
        self.inner.stopped.store(true, Ordering::SeqCst);
        self.inner.stop_notify.notify_waiters();
    }

    pub fn commands(&self) -> &[Command] {
        &self.inner.commands
    }

    pub async fn register_guild_commands(&self) -> Result<(), BoxError> {
        self.inner
            .http
            .interaction(self.inner.application_id)
            .set_guild_commands(self.inner.guild_id, &self.inner.commands)
            .await?;
        info!(guild_id = %self.inner.guild_id_str, "Synced guild slash commands");
        Ok(())
    }

    /// Runs the Twilight gateway shard loop until `stop()` is called or the stream ends.
    pub async fn run(&self) -> Result<(), BoxError> {
        self.inner.stopped.store(false, Ordering::SeqCst);
        let mut shard = Shard::new(ShardId::ONE, self.inner.token.clone(), Intents::GUILDS);
        let wanted = EventTypeFlags::READY
            | EventTypeFlags::GUILD_CREATE
            | EventTypeFlags::INTERACTION_CREATE;

        while !self.inner.stopped.load(Ordering::SeqCst) {
            tokio::select! {
                _ = self.inner.stop_notify.notified() => {
                    info!("Discord gateway loop received stop signal");
                    break;
                }
                next = shard.next_event(wanted) => {
                    let Some(item) = next else {
                        break;
                    };
                    let event = match item {
                        Ok(ev) => ev,
                        Err(err) => {
                            warn!(err = %err, "Error receiving Discord gateway event");
                            continue;
                        }
                    };
                    let bot = self.clone();
                    match event {
                        Event::Ready(ready) => {
                            info!(bot_user = %ready.user.name, "Connected to Discord");
                            tokio::spawn(async move {
                                bot.handle_ready().await;
                            });
                        }
                        Event::GuildCreate(guild_create) => {
                            let guild_id = guild_create.id();
                            tokio::spawn(async move {
                                bot.handle_guild_create(guild_id).await;
                            });
                        }
                        Event::InteractionCreate(interaction) => {
                            tokio::spawn(async move {
                                bot.handle_interaction(interaction.0).await;
                            });
                        }
                        _ => {}
                    }
                }
            }
        }

        shard.close(twilight_gateway::CloseFrame::NORMAL);
        Ok(())
    }

    async fn handle_ready(&self) {
        if let Err(err) = self.register_guild_commands().await {
            error!(err = %err, "Failed to register guild slash commands");
        }
        self.run_onboarding(self.inner.guild_id).await;
        if let Some(on_ready) = &self.inner.on_ready {
            on_ready();
        }
    }

    async fn handle_guild_create(&self, guild_id: Id<GuildMarker>) {
        if guild_id != self.inner.guild_id {
            warn!(
                joined_guild_id = %guild_id,
                expected_guild_id = %self.inner.guild_id_str,
                "Joined unexpected guild; skipping onboarding"
            );
            return;
        }
        if let Err(err) = self.register_guild_commands().await {
            error!(err = %err, guild_id = %guild_id, "Failed to register commands on newly joined guild");
        }
        self.run_onboarding(guild_id).await;
    }

    async fn run_onboarding(&self, guild_id: Id<GuildMarker>) {
        let guild_name = match self.inner.http.guild(guild_id).await {
            Ok(resp) => resp
                .model()
                .await
                .map(|g| g.name)
                .unwrap_or_else(|_| self.inner.guild_id_str.clone()),
            Err(_) => self.inner.guild_id_str.clone(),
        };
        let adapter = TwilightOnboardingGuild {
            http: self.inner.http.clone(),
            guild_id,
            guild_id_str: guild_id.to_string(),
            guild_name,
        };
        if let Err(err) = ensure_all_onboarding_channels(&adapter, &self.inner.settings_repo).await
        {
            error!(
                err = %err,
                guild_id = %guild_id,
                "Failed to inspect or onboard target guild"
            );
        }
    }

    async fn handle_interaction(&self, interaction: Interaction) {
        match interaction.kind {
            InteractionType::ApplicationCommandAutocomplete => {
                self.handle_autocomplete(interaction).await;
            }
            InteractionType::MessageComponent => {
                self.handle_component(interaction).await;
            }
            InteractionType::ApplicationCommand => {
                self.handle_application_command(interaction).await;
            }
            _ => {}
        }
    }

    async fn handle_autocomplete(&self, interaction: Interaction) {
        let Some(InteractionData::ApplicationCommand(data)) = interaction.data.clone() else {
            return;
        };
        let command_name = data.name.clone();
        let wrapper = TwilightAutocompleteInteraction {
            http: self.inner.http.clone(),
            application_id: self.inner.application_id,
            interaction_id: interaction.id,
            interaction_token: interaction.token,
            guild_id: interaction.guild_id.map(|id| id.to_string()),
            command_name: command_name.clone(),
            options: data.options,
        };
        if let Err(err) = dispatch_autocomplete(&wrapper, &self.inner.sub_repo).await {
            error!(err = %err, command_name, "Autocomplete handler failed");
            let _ = wrapper.respond(Vec::new()).await;
        }
    }

    async fn handle_component(&self, interaction: Interaction) {
        let Some(InteractionData::MessageComponent(data)) = interaction.data.clone() else {
            return;
        };
        let custom_id = data.custom_id;
        let started = Instant::now();
        let user = interaction
            .member
            .as_ref()
            .and_then(|m| m.user.as_ref())
            .or(interaction.user.as_ref());
        let user_id = user.map(|u| u.id.to_string()).unwrap_or_default();
        let username = user.map(|u| u.name.clone()).unwrap_or_default();
        let display_name = interaction.member.as_ref().and_then(|m| m.nick.clone());
        let guild_id = interaction.guild_id.map(|id| id.to_string());

        let button_wrapper = TwilightButtonInteraction {
            http: self.inner.http.clone(),
            application_id: self.inner.application_id,
            interaction_id: interaction.id,
            interaction_token: interaction.token.clone(),
            guild_id: guild_id.clone(),
            custom_id: custom_id.clone(),
            user_id: user_id.clone(),
            username: username.clone(),
            display_name,
        };

        let reveal_wrapper = TwilightRevealInteraction {
            http: self.inner.http.clone(),
            application_id: self.inner.application_id,
            interaction_id: interaction.id,
            interaction_token: interaction.token.clone(),
            custom_id: custom_id.clone(),
            user_id: user_id.clone(),
            username: username.clone(),
        };

        let mut handled = false;
        let result: Result<(), BoxError> = if custom_id.starts_with(TEAM_REMOVE_CONFIRM_PREFIX)
            || custom_id.starts_with(TEAM_REMOVE_CANCEL_PREFIX)
        {
            handled = true;
            handle_team_button(
                &button_wrapper,
                &self.inner.sub_repo,
                &self.inner.settings_repo,
            )
            .await
        } else if custom_id.starts_with(NBA_REVEAL_BUTTON_PREFIX) {
            handled = true;
            handle_nba_reveal_button(
                &reveal_wrapper,
                &NbaRevealDeps {
                    renderer: self.inner.renderer.as_ref(),
                    cache: &self.inner.reveal_cache,
                    summary_fetcher: None,
                },
            )
            .await;
            Ok(())
        } else if custom_id.starts_with(EPL_REVEAL_BUTTON_PREFIX) {
            handled = true;
            handle_epl_reveal_button(
                &reveal_wrapper,
                &EplRevealDeps {
                    renderer: self.inner.renderer.as_ref(),
                    cache: &self.inner.reveal_cache,
                    summary_fetcher: None,
                },
            )
            .await;
            Ok(())
        } else if custom_id.starts_with(LOL_REVEAL_BUTTON_PREFIX) {
            handled = true;
            handle_lol_reveal_button(
                &reveal_wrapper,
                &LolRevealDeps {
                    renderer: self.inner.renderer.as_ref(),
                    cache: &self.inner.reveal_cache,
                    riot_api_key: self.inner.lol_riot_api_key.as_deref(),
                    match_repo: Some(&self.inner.match_repo),
                    summary_fetcher: None,
                    assets_loader: None,
                },
            )
            .await;
            Ok(())
        } else if custom_id.starts_with(VALORANT_REVEAL_BUTTON_PREFIX) {
            handled = true;
            handle_valorant_reveal_button(
                &reveal_wrapper,
                &ValorantRevealDeps {
                    renderer: self.inner.renderer.as_ref(),
                    cache: &self.inner.reveal_cache,
                    riot_api_key: self.inner.valorant_riot_api_key.as_deref(),
                    match_repo: Some(&self.inner.match_repo),
                    summary_fetcher: None,
                    assets_loader: None,
                },
            )
            .await;
            Ok(())
        } else if custom_id.starts_with(CS2_REVEAL_BUTTON_PREFIX) {
            handled = true;
            handle_cs2_reveal_button(
                &reveal_wrapper,
                &Cs2RevealDeps {
                    renderer: self.inner.renderer.as_ref(),
                    cache: &self.inner.reveal_cache,
                    match_repo: Some(&self.inner.match_repo),
                    summary_fetcher: None,
                    assets_loader: None,
                },
            )
            .await;
            Ok(())
        } else {
            Ok(())
        };

        if let Err(err) = result {
            error!(
                err = %err,
                operation = "button_interaction",
                custom_id,
                guild_id = guild_id.as_deref().unwrap_or(""),
                user_id,
                status = "failed",
                duration_ms = started.elapsed().as_millis() as u64,
                "Button handler failed"
            );
            let _ = button_wrapper
                .reply_ephemeral(
                    "Something went wrong while processing that confirmation.".to_owned(),
                )
                .await;
            return;
        }

        if handled {
            info!(
                operation = "button_interaction",
                custom_id,
                guild_id = guild_id.as_deref().unwrap_or(""),
                user_id,
                user = username,
                status = "completed",
                duration_ms = started.elapsed().as_millis() as u64,
                "Completed button interaction"
            );
        }
    }

    async fn handle_application_command(&self, interaction: Interaction) {
        let Some(InteractionData::ApplicationCommand(data)) = interaction.data.clone() else {
            return;
        };
        let started = Instant::now();
        let command_name = data.name.clone();
        let user = interaction
            .member
            .as_ref()
            .and_then(|m| m.user.as_ref())
            .or(interaction.user.as_ref());
        let user_id = user.map(|u| u.id.to_string()).unwrap_or_default();
        let username = user.map(|u| u.name.clone()).unwrap_or_default();
        let display_name = interaction.member.as_ref().and_then(|m| m.nick.clone());
        let guild_id_opt = interaction.guild_id;

        // Pre-resolve missing bot permissions for any channel options without using an entity cache.
        let mut channels = HashMap::new();
        if let (Some(guild_id), Some(resolved)) = (guild_id_opt, &data.resolved) {
            if !resolved.channels.is_empty() {
                let bot_perms_base = compute_bot_base_permissions(&self.inner.http, guild_id).await;
                for (&ch_id, partial) in &resolved.channels {
                    let missing = match &bot_perms_base {
                        Some((roles_map, bot_role_ids, is_admin)) => {
                            if *is_admin {
                                Vec::new()
                            } else {
                                let perms = match self.inner.http.channel(ch_id).await {
                                    Ok(resp) => match resp.model().await {
                                        Ok(full_ch) => compute_channel_permissions(
                                            roles_map,
                                            bot_role_ids,
                                            &full_ch,
                                            guild_id,
                                        ),
                                        Err(_) => partial.permissions,
                                    },
                                    Err(_) => partial.permissions,
                                };
                                missing_required_channel_perms(perms)
                            }
                        }
                        None => vec![
                            "View Channel".to_owned(),
                            "Send Messages".to_owned(),
                            "Embed Links".to_owned(),
                        ],
                    };
                    let kind = channel_type_to_u8(partial.kind);
                    channels.insert(
                        ch_id.to_string(),
                        CommandChannel {
                            id: ch_id.to_string(),
                            name: Some(partial.name.clone()),
                            kind,
                            missing_permissions: missing,
                        },
                    );
                }
            }
        }

        let mut attachments = HashMap::new();
        if let Some(resolved) = &data.resolved {
            for (&att_id, att) in &resolved.attachments {
                attachments.insert(
                    att_id.to_string(),
                    CommandAttachment {
                        name: att.filename.clone(),
                        url: att.url.clone(),
                        size: att.size,
                    },
                );
            }
        }

        let (subcommand, strings, integers, channel_refs, attachment_refs) =
            extract_command_options(&data.options);
        let wrapper = TwilightSlashInteraction {
            http: self.inner.http.clone(),
            application_id: self.inner.application_id,
            interaction_id: interaction.id,
            interaction_token: interaction.token,
            command_name: command_name.clone(),
            guild_id: guild_id_opt.map(|id| id.to_string()),
            user_id: user_id.clone(),
            username: username.clone(),
            display_name,
            subcommand: subcommand.clone(),
            strings,
            integers,
            channel_refs,
            attachment_refs,
            channels,
            attachments,
            deferred_or_replied: AtomicBool::new(false),
        };

        let polling_mode = self
            .inner
            .get_polling_mode
            .as_ref()
            .map(|f| f())
            .unwrap_or(PollingMode::Normal);
        let ctx = CommandContext {
            db: &self.inner.db,
            settings_repo: &self.inner.settings_repo,
            sub_repo: &self.inner.sub_repo,
            health_repo: &self.inner.health_repo,
            match_repo: &self.inner.match_repo,
            renderer: self.inner.renderer.as_ref(),
            reveal_cache: &self.inner.reveal_cache,
            started_at_ms: self.inner.started_at_ms,
            provider_names: &self.inner.provider_names,
            polling_mode,
            lol_riot_api_key: self.inner.lol_riot_api_key.as_deref(),
            valorant_riot_api_key: self.inner.valorant_riot_api_key.as_deref(),
            execute_news_check: self.inner.execute_news_check.as_ref(),
            commands: &self.inner.commands,
        };

        match dispatch_command(&wrapper, &ctx).await {
            Ok(()) => {
                info!(
                    operation = "slash_command",
                    command_name,
                    subcommand = subcommand.as_deref().unwrap_or(""),
                    guild_id = guild_id_opt.map(|g| g.to_string()).unwrap_or_default(),
                    user_id,
                    user = username,
                    status = "completed",
                    duration_ms = started.elapsed().as_millis() as u64,
                    "Completed slash command"
                );
            }
            Err(err) => {
                error!(
                    err = %err,
                    operation = "slash_command",
                    command_name,
                    subcommand = subcommand.as_deref().unwrap_or(""),
                    guild_id = guild_id_opt.map(|g| g.to_string()).unwrap_or_default(),
                    user_id,
                    status = "failed",
                    duration_ms = started.elapsed().as_millis() as u64,
                    "Slash command handler failed"
                );
                let err_reply = CommandReply::ephemeral_content(
                    "Something went wrong while running that command. Please try again.",
                );
                if wrapper.deferred_or_replied.load(Ordering::SeqCst) {
                    let _ = wrapper.follow_up(err_reply).await;
                } else {
                    let _ = wrapper.reply(err_reply).await;
                }
            }
        }
    }

    async fn send_channel_message(
        &self,
        channel_id: &str,
        embeds: &[Embed],
        components: &[ActionRow],
        attachments: &[Attachment],
        silent: bool,
    ) -> Result<Option<String>, BoxError> {
        let ch_id = parse_snowflake::<ChannelMarker>(channel_id, "channel_id")?;
        let tw_embeds = to_twilight_embeds(embeds);
        let tw_components = to_twilight_components(components);
        let tw_attachments = to_twilight_attachments(attachments);

        let mut req = self.inner.http.create_message(ch_id).embeds(&tw_embeds);
        if !tw_components.is_empty() {
            req = req.components(&tw_components);
        }
        if !tw_attachments.is_empty() {
            req = req.attachments(&tw_attachments);
        }
        if silent {
            req = req.flags(MessageFlags::from_bits_truncate(
                MESSAGE_FLAG_SUPPRESS_NOTIFICATIONS,
            ));
        }

        let resp = req.await?;
        let msg = resp.model().await?;
        Ok(Some(msg.id.to_string()))
    }
}

impl EmbedSender for DiscordBot {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: &'a Embed,
        silent: bool,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        Box::pin(async move {
            self.send_channel_message(channel_id, std::slice::from_ref(embed), &[], &[], silent)
                .await
        })
    }

    fn send_embed_with_components<'a>(
        &'a self,
        channel_id: &'a str,
        embed: &'a Embed,
        components: &'a [ActionRow],
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        Box::pin(async move {
            self.send_channel_message(
                channel_id,
                std::slice::from_ref(embed),
                components,
                &[],
                false,
            )
            .await
        })
    }

    fn edit_embed<'a>(
        &'a self,
        channel_id: &'a str,
        message_id: &'a str,
        embed: &'a Embed,
        components: Option<&'a [ActionRow]>,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        Box::pin(async move {
            let ch_id = parse_snowflake::<ChannelMarker>(channel_id, "channel_id")?;
            let msg_id = parse_snowflake::<MessageMarker>(message_id, "message_id")?;
            let tw_embeds = to_twilight_embeds(std::slice::from_ref(embed));
            let tw_components = components.map(to_twilight_components).unwrap_or_default();

            let edit_res = self
                .inner
                .http
                .update_message(ch_id, msg_id)
                .embeds(Some(&tw_embeds))
                .components(Some(&tw_components))
                .await;

            match edit_res {
                Ok(resp) => Ok(Some(resp.model().await?.id.to_string())),
                Err(err) => {
                    warn!(
                        err = %err,
                        channel_id,
                        message_id,
                        "Failed to edit living card message; sending replacement card"
                    );
                    self.send_channel_message(
                        channel_id,
                        std::slice::from_ref(embed),
                        components.unwrap_or(&[]),
                        &[],
                        false,
                    )
                    .await
                }
            }
        })
    }
}

impl AlertDispatcher for DiscordBot {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: &'a Embed,
        silent: bool,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        Box::pin(async move {
            self.send_channel_message(channel_id, std::slice::from_ref(embed), &[], &[], silent)
                .await
        })
    }

    fn send_owner_dm<'a>(
        &'a self,
        user_id: &'a str,
        embed: &'a Embed,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        Box::pin(async move {
            let uid = parse_snowflake::<UserMarker>(user_id, "user_id")?;
            let dm = self
                .inner
                .http
                .create_private_channel(uid)
                .await?
                .model()
                .await?;
            let tw_embeds = to_twilight_embeds(std::slice::from_ref(embed));
            let msg = self
                .inner
                .http
                .create_message(dm.id)
                .embeds(&tw_embeds)
                .await?
                .model()
                .await?;
            Ok(Some(msg.id.to_string()))
        })
    }
}

impl sr_nba::NewsDispatcher for DiscordBot {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        Box::pin(async move {
            self.send_channel_message(channel_id, &[embed], &[], &[], false)
                .await
        })
    }
}

impl sr_epl::EmbedSender for DiscordBot {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<String, BoxError>> {
        Box::pin(async move {
            Ok(self
                .send_channel_message(channel_id, &[embed], &[], &[], false)
                .await?
                .unwrap_or_default())
        })
    }
}

impl sr_lol::EmbedSender for DiscordBot {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        Box::pin(async move {
            self.send_channel_message(channel_id, &[embed], &[], &[], false)
                .await
        })
    }
}

impl sr_valorant::NewsEmbedDispatcher for DiscordBot {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        Box::pin(async move {
            self.send_channel_message(channel_id, &[embed], &[], &[], false)
                .await
        })
    }
}

impl sr_cs2::EmbedDispatcher for DiscordBot {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<String, BoxError>> {
        Box::pin(async move {
            Ok(self
                .send_channel_message(channel_id, &[embed], &[], &[], false)
                .await?
                .unwrap_or_default())
        })
    }
}

fn parse_snowflake<T>(raw: &str, label: &str) -> Result<Id<T>, BoxError> {
    let val: u64 = raw.trim().parse().map_err(|_| -> BoxError {
        format!("Invalid Discord snowflake for {label}: {raw}").into()
    })?;
    Id::new_checked(val).ok_or_else(|| format!("Discord snowflake for {label} cannot be 0").into())
}

const fn channel_type_to_u8(kind: ChannelType) -> u8 {
    match kind {
        ChannelType::GuildText => 0,
        ChannelType::GuildCategory => 4,
        _ => 255,
    }
}

fn u8_to_channel_type(kind: u8) -> ChannelType {
    match kind {
        4 => ChannelType::GuildCategory,
        _ => ChannelType::GuildText,
    }
}

fn missing_required_channel_perms(perms: Permissions) -> Vec<String> {
    let mut missing = Vec::new();
    if !perms.contains(Permissions::VIEW_CHANNEL) {
        missing.push("View Channel".to_owned());
    }
    if !perms.contains(Permissions::SEND_MESSAGES) {
        missing.push("Send Messages".to_owned());
    }
    if !perms.contains(Permissions::EMBED_LINKS) {
        missing.push("Embed Links".to_owned());
    }
    missing
}

async fn compute_bot_base_permissions(
    http: &HttpClient,
    guild_id: Id<GuildMarker>,
) -> Option<(HashMap<u64, Permissions>, Vec<u64>, bool)> {
    let current_user = http.current_user().await.ok()?.model().await.ok()?;
    let member = http
        .guild_member(guild_id, current_user.id)
        .await
        .ok()?
        .model()
        .await
        .ok()?;
    let roles = http.roles(guild_id).await.ok()?.model().await.ok()?;
    let mut roles_map = HashMap::new();
    let mut combined = Permissions::empty();
    for role in roles {
        let rid = role.id.get();
        if rid == guild_id.get() || member.roles.contains(&role.id) {
            combined |= role.permissions;
        }
        roles_map.insert(rid, role.permissions);
    }
    let bot_role_ids: Vec<u64> = member.roles.iter().map(|r| r.get()).collect();
    let is_admin = combined.contains(Permissions::ADMINISTRATOR);
    Some((roles_map, bot_role_ids, is_admin))
}

fn compute_channel_permissions(
    roles_map: &HashMap<u64, Permissions>,
    bot_role_ids: &[u64],
    channel: &Channel,
    guild_id: Id<GuildMarker>,
) -> Permissions {
    let mut perms = roles_map
        .get(&guild_id.get())
        .copied()
        .unwrap_or_else(Permissions::empty);
    for rid in bot_role_ids {
        if let Some(rp) = roles_map.get(rid) {
            perms |= *rp;
        }
    }
    if perms.contains(Permissions::ADMINISTRATOR) {
        return Permissions::all();
    }
    if let Some(overwrites) = &channel.permission_overwrites {
        if let Some(everyone) = overwrites.iter().find(|ow| ow.id.get() == guild_id.get()) {
            perms &= !everyone.deny;
            perms |= everyone.allow;
        }
        let mut allow = Permissions::empty();
        let mut deny = Permissions::empty();
        for ow in overwrites {
            if ow.kind == PermissionOverwriteType::Role && bot_role_ids.contains(&ow.id.get()) {
                allow |= ow.allow;
                deny |= ow.deny;
            }
        }
        perms &= !deny;
        perms |= allow;
    }
    perms
}

struct TwilightOnboardingGuild {
    http: Arc<HttpClient>,
    guild_id: Id<GuildMarker>,
    guild_id_str: String,
    guild_name: String,
}

impl OnboardingGuild for TwilightOnboardingGuild {
    fn guild_id(&self) -> &str {
        &self.guild_id_str
    }

    fn guild_name(&self) -> &str {
        &self.guild_name
    }

    fn list_channels(&self) -> BoxFuture<'_, Result<Vec<OnboardingChannelInfo>, BoxError>> {
        Box::pin(async move {
            let channels = self
                .http
                .guild_channels(self.guild_id)
                .await?
                .model()
                .await?;
            Ok(channels
                .into_iter()
                .map(|ch| OnboardingChannelInfo {
                    id: ch.id.to_string(),
                    name: ch.name.unwrap_or_default(),
                    kind: channel_type_to_u8(ch.kind),
                    parent_id: ch.parent_id.map(|p| p.to_string()),
                })
                .collect())
        })
    }

    fn has_manage_channels_permission(&self) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            let Some((roles_map, bot_role_ids, is_admin)) =
                compute_bot_base_permissions(&self.http, self.guild_id).await
            else {
                return false;
            };
            if is_admin {
                return true;
            }
            let mut perms = roles_map
                .get(&self.guild_id.get())
                .copied()
                .unwrap_or_else(Permissions::empty);
            for rid in bot_role_ids {
                if let Some(rp) = roles_map.get(&rid) {
                    perms |= *rp;
                }
            }
            perms.contains(Permissions::MANAGE_CHANNELS)
        })
    }

    fn create_channel(
        &self,
        req: CreateChannelRequest,
    ) -> BoxFuture<'_, Result<OnboardingChannelInfo, BoxError>> {
        Box::pin(async move {
            let mut builder = self
                .http
                .create_guild_channel(self.guild_id, &req.name)
                .kind(u8_to_channel_type(req.kind));
            if let Some(topic) = req.topic.as_deref() {
                builder = builder.topic(topic);
            }
            if let Some(parent_raw) = req.parent_id.as_deref() {
                if let Ok(pid) = parse_snowflake::<ChannelMarker>(parent_raw, "parent_id") {
                    builder = builder.parent_id(pid);
                }
            }
            let created = builder.await?.model().await?;
            Ok(OnboardingChannelInfo {
                id: created.id.to_string(),
                name: created.name.unwrap_or(req.name),
                kind: channel_type_to_u8(created.kind),
                parent_id: created.parent_id.map(|p| p.to_string()),
            })
        })
    }

    fn move_channel_to_category<'a>(
        &'a self,
        channel_id: &'a str,
        category_id: &'a str,
        _reason: &'a str,
    ) -> BoxFuture<'a, Result<(), BoxError>> {
        Box::pin(async move {
            let ch_id = parse_snowflake::<ChannelMarker>(channel_id, "channel_id")?;
            let cat_id = parse_snowflake::<ChannelMarker>(category_id, "category_id")?;
            self.http
                .update_channel(ch_id)
                .parent_id(Some(cat_id))
                .await?;
            Ok(())
        })
    }

    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: &'a Embed,
        silent: bool,
    ) -> BoxFuture<'a, Result<(), BoxError>> {
        Box::pin(async move {
            let ch_id = parse_snowflake::<ChannelMarker>(channel_id, "channel_id")?;
            let tw_embeds = to_twilight_embeds(std::slice::from_ref(embed));
            let mut req = self.http.create_message(ch_id).embeds(&tw_embeds);
            if silent {
                req = req.flags(MessageFlags::from_bits_truncate(
                    MESSAGE_FLAG_SUPPRESS_NOTIFICATIONS,
                ));
            }
            req.await?;
            Ok(())
        })
    }
}

#[allow(clippy::type_complexity)]
fn extract_command_options(
    options: &[CommandDataOption],
) -> (
    Option<String>,
    HashMap<String, String>,
    HashMap<String, i64>,
    HashMap<String, String>,
    HashMap<String, String>,
) {
    let mut subcommand = None;
    let mut strings = HashMap::new();
    let mut integers = HashMap::new();
    let mut channel_refs = HashMap::new();
    let mut attachment_refs = HashMap::new();

    for opt in options {
        match &opt.value {
            CommandOptionValue::SubCommand(nested) => {
                subcommand = Some(opt.name.clone());
                for inner in nested {
                    match &inner.value {
                        CommandOptionValue::String(s) => {
                            strings.insert(inner.name.clone(), s.clone());
                        }
                        CommandOptionValue::Integer(i) => {
                            integers.insert(inner.name.clone(), *i);
                        }
                        CommandOptionValue::Channel(id) => {
                            channel_refs.insert(inner.name.clone(), id.to_string());
                        }
                        CommandOptionValue::Attachment(id) => {
                            attachment_refs.insert(inner.name.clone(), id.to_string());
                        }
                        _ => {}
                    }
                }
            }
            CommandOptionValue::String(s) => {
                strings.insert(opt.name.clone(), s.clone());
            }
            CommandOptionValue::Integer(i) => {
                integers.insert(opt.name.clone(), *i);
            }
            CommandOptionValue::Channel(id) => {
                channel_refs.insert(opt.name.clone(), id.to_string());
            }
            CommandOptionValue::Attachment(id) => {
                attachment_refs.insert(opt.name.clone(), id.to_string());
            }
            _ => {}
        }
    }

    (subcommand, strings, integers, channel_refs, attachment_refs)
}

struct TwilightAutocompleteInteraction {
    http: Arc<HttpClient>,
    application_id: Id<ApplicationMarker>,
    interaction_id: Id<twilight_model::id::marker::InteractionMarker>,
    interaction_token: String,
    guild_id: Option<String>,
    command_name: String,
    options: Vec<CommandDataOption>,
}

impl AutocompleteInteraction for TwilightAutocompleteInteraction {
    fn command_name(&self) -> &str {
        &self.command_name
    }

    fn guild_id(&self) -> Option<&str> {
        self.guild_id.as_deref()
    }

    fn subcommand(&self) -> Option<&str> {
        self.options
            .iter()
            .find(|o| matches!(o.value, CommandOptionValue::SubCommand(_)))
            .map(|o| o.name.as_str())
    }

    fn get_string(&self, name: &str) -> Option<&str> {
        for opt in &self.options {
            if let CommandOptionValue::SubCommand(nested) = &opt.value {
                for inner in nested {
                    if inner.name == name {
                        if let CommandOptionValue::String(s) = &inner.value {
                            return Some(s.as_str());
                        }
                    }
                }
            } else if opt.name == name {
                if let CommandOptionValue::String(s) = &opt.value {
                    return Some(s.as_str());
                }
            }
        }
        None
    }

    fn focused(&self) -> Option<(&str, &str)> {
        for opt in &self.options {
            if let CommandOptionValue::SubCommand(nested) = &opt.value {
                for inner in nested {
                    if let CommandOptionValue::Focused(value, _) = &inner.value {
                        return Some((inner.name.as_str(), value.as_str()));
                    }
                }
            } else if let CommandOptionValue::Focused(value, _) = &opt.value {
                return Some((opt.name.as_str(), value.as_str()));
            }
        }
        None
    }

    fn respond(&self, choices: Vec<(String, String)>) -> BoxFuture<'_, Result<(), BoxError>> {
        Box::pin(async move {
            let tw_choices: Vec<CommandOptionChoice> = choices
                .into_iter()
                .take(25)
                .map(|(name, value)| CommandOptionChoice {
                    name,
                    name_localizations: None,
                    value: CommandOptionChoiceValue::String(value),
                })
                .collect();
            let response = InteractionResponse {
                kind: InteractionResponseType::ApplicationCommandAutocompleteResult,
                data: Some(InteractionResponseData {
                    choices: Some(tw_choices),
                    ..InteractionResponseData::default()
                }),
            };
            self.http
                .interaction(self.application_id)
                .create_response(self.interaction_id, &self.interaction_token, &response)
                .await?;
            Ok(())
        })
    }
}

struct TwilightSlashInteraction {
    http: Arc<HttpClient>,
    application_id: Id<ApplicationMarker>,
    interaction_id: Id<twilight_model::id::marker::InteractionMarker>,
    interaction_token: String,
    command_name: String,
    guild_id: Option<String>,
    user_id: String,
    username: String,
    display_name: Option<String>,
    subcommand: Option<String>,
    strings: HashMap<String, String>,
    integers: HashMap<String, i64>,
    channel_refs: HashMap<String, String>,
    attachment_refs: HashMap<String, String>,
    channels: HashMap<String, CommandChannel>,
    attachments: HashMap<String, CommandAttachment>,
    deferred_or_replied: AtomicBool,
}

impl SlashInteraction for TwilightSlashInteraction {
    fn command_name(&self) -> &str {
        &self.command_name
    }

    fn guild_id(&self) -> Option<&str> {
        self.guild_id.as_deref()
    }

    fn user_id(&self) -> &str {
        &self.user_id
    }

    fn username(&self) -> &str {
        &self.username
    }

    fn member_display_name(&self) -> Option<&str> {
        self.display_name.as_deref()
    }

    fn subcommand(&self) -> Option<&str> {
        self.subcommand.as_deref()
    }

    fn get_string(&self, name: &str) -> Option<&str> {
        self.strings.get(name).map(String::as_str)
    }

    fn get_integer(&self, name: &str) -> Option<i64> {
        self.integers.get(name).copied()
    }

    fn get_channel(&self, name: &str) -> Option<CommandChannel> {
        let id = self.channel_refs.get(name)?;
        self.channels.get(id).cloned()
    }

    fn get_attachment(&self, name: &str) -> Option<CommandAttachment> {
        let id = self.attachment_refs.get(name)?;
        self.attachments.get(id).cloned()
    }

    fn reply(&self, reply: CommandReply) -> BoxFuture<'_, Result<(), BoxError>> {
        Box::pin(async move {
            self.deferred_or_replied.store(true, Ordering::SeqCst);
            let data = InteractionResponseData {
                content: reply.content,
                embeds: (!reply.embeds.is_empty()).then(|| to_twilight_embeds(&reply.embeds)),
                components: (!reply.components.is_empty())
                    .then(|| to_twilight_components(&reply.components)),
                attachments: (!reply.files.is_empty())
                    .then(|| to_twilight_attachments(&reply.files)),
                flags: reply.ephemeral.then_some(MessageFlags::EPHEMERAL),
                ..InteractionResponseData::default()
            };
            let response = InteractionResponse {
                kind: InteractionResponseType::ChannelMessageWithSource,
                data: Some(data),
            };
            self.http
                .interaction(self.application_id)
                .create_response(self.interaction_id, &self.interaction_token, &response)
                .await?;
            Ok(())
        })
    }

    fn defer_ephemeral(&self) -> BoxFuture<'_, Result<(), BoxError>> {
        Box::pin(async move {
            self.deferred_or_replied.store(true, Ordering::SeqCst);
            let response = InteractionResponse {
                kind: InteractionResponseType::DeferredChannelMessageWithSource,
                data: Some(InteractionResponseData {
                    flags: Some(MessageFlags::EPHEMERAL),
                    ..InteractionResponseData::default()
                }),
            };
            self.http
                .interaction(self.application_id)
                .create_response(self.interaction_id, &self.interaction_token, &response)
                .await?;
            Ok(())
        })
    }

    fn edit_reply(&self, reply: CommandReply) -> BoxFuture<'_, Result<(), BoxError>> {
        Box::pin(async move {
            let tw_embeds = to_twilight_embeds(&reply.embeds);
            let tw_components = to_twilight_components(&reply.components);
            let tw_attachments = to_twilight_attachments(&reply.files);
            let client = self.http.interaction(self.application_id);
            let mut req = client.update_response(&self.interaction_token);
            if let Some(content) = reply.content.as_deref() {
                req = req.content(Some(content));
            }
            if !tw_embeds.is_empty() {
                req = req.embeds(Some(&tw_embeds));
            }
            if !tw_components.is_empty() {
                req = req.components(Some(&tw_components));
            }
            if !tw_attachments.is_empty() {
                req = req.attachments(&tw_attachments);
            }
            req.await?;
            Ok(())
        })
    }

    fn follow_up(&self, reply: CommandReply) -> BoxFuture<'_, Result<(), BoxError>> {
        Box::pin(async move {
            let tw_embeds = to_twilight_embeds(&reply.embeds);
            let tw_components = to_twilight_components(&reply.components);
            let tw_attachments = to_twilight_attachments(&reply.files);
            let client = self.http.interaction(self.application_id);
            let mut req = client.create_followup(&self.interaction_token);
            if let Some(content) = reply.content.as_deref() {
                req = req.content(content);
            }
            if !tw_embeds.is_empty() {
                req = req.embeds(&tw_embeds);
            }
            if !tw_components.is_empty() {
                req = req.components(&tw_components);
            }
            if !tw_attachments.is_empty() {
                req = req.attachments(&tw_attachments);
            }
            if reply.ephemeral {
                req = req.flags(MessageFlags::EPHEMERAL);
            }
            req.await?;
            Ok(())
        })
    }
}

struct TwilightButtonInteraction {
    http: Arc<HttpClient>,
    application_id: Id<ApplicationMarker>,
    interaction_id: Id<twilight_model::id::marker::InteractionMarker>,
    interaction_token: String,
    guild_id: Option<String>,
    custom_id: String,
    user_id: String,
    username: String,
    display_name: Option<String>,
}

impl ButtonInteraction for TwilightButtonInteraction {
    fn guild_id(&self) -> Option<&str> {
        self.guild_id.as_deref()
    }

    fn custom_id(&self) -> &str {
        &self.custom_id
    }

    fn user_id(&self) -> &str {
        &self.user_id
    }

    fn username(&self) -> &str {
        &self.username
    }

    fn member_display_name(&self) -> Option<&str> {
        self.display_name.as_deref()
    }

    fn update(
        &self,
        content: String,
        components: Vec<ActionRow>,
    ) -> BoxFuture<'_, Result<(), BoxError>> {
        Box::pin(async move {
            let response = InteractionResponse {
                kind: InteractionResponseType::UpdateMessage,
                data: Some(InteractionResponseData {
                    content: Some(content),
                    components: Some(to_twilight_components(&components)),
                    ..InteractionResponseData::default()
                }),
            };
            self.http
                .interaction(self.application_id)
                .create_response(self.interaction_id, &self.interaction_token, &response)
                .await?;
            Ok(())
        })
    }

    fn reply_ephemeral(&self, content: String) -> BoxFuture<'_, Result<(), BoxError>> {
        Box::pin(async move {
            let response = InteractionResponse {
                kind: InteractionResponseType::ChannelMessageWithSource,
                data: Some(InteractionResponseData {
                    content: Some(content),
                    flags: Some(MessageFlags::EPHEMERAL),
                    ..InteractionResponseData::default()
                }),
            };
            self.http
                .interaction(self.application_id)
                .create_response(self.interaction_id, &self.interaction_token, &response)
                .await?;
            Ok(())
        })
    }

    fn follow_up(&self, content: String) -> BoxFuture<'_, Result<(), BoxError>> {
        Box::pin(async move {
            self.http
                .interaction(self.application_id)
                .create_followup(&self.interaction_token)
                .content(&content)
                .await?;
            Ok(())
        })
    }
}

struct TwilightRevealInteraction {
    http: Arc<HttpClient>,
    application_id: Id<ApplicationMarker>,
    interaction_id: Id<twilight_model::id::marker::InteractionMarker>,
    interaction_token: String,
    custom_id: String,
    user_id: String,
    username: String,
}

impl RevealInteraction for TwilightRevealInteraction {
    fn custom_id(&self) -> &str {
        &self.custom_id
    }

    fn user_id(&self) -> &str {
        &self.user_id
    }

    fn username(&self) -> &str {
        &self.username
    }

    fn defer_ephemeral(&self) -> BoxFuture<'_, Result<(), BoxError>> {
        Box::pin(async move {
            let response = InteractionResponse {
                kind: InteractionResponseType::DeferredChannelMessageWithSource,
                data: Some(InteractionResponseData {
                    flags: Some(MessageFlags::EPHEMERAL),
                    ..InteractionResponseData::default()
                }),
            };
            self.http
                .interaction(self.application_id)
                .create_response(self.interaction_id, &self.interaction_token, &response)
                .await?;
            Ok(())
        })
    }

    fn edit_reply(&self, payload: RevealPayload) -> BoxFuture<'_, Result<(), BoxError>> {
        Box::pin(async move {
            let tw_embeds = to_twilight_embeds(&payload.embeds);
            let tw_attachments = to_twilight_attachments(&payload.files);
            let client = self.http.interaction(self.application_id);
            let mut req = client.update_response(&self.interaction_token);
            if let Some(content) = payload.content.as_deref() {
                req = req.content(Some(content));
            }
            if !tw_embeds.is_empty() {
                req = req.embeds(Some(&tw_embeds));
            }
            if !tw_attachments.is_empty() {
                req = req.attachments(&tw_attachments);
            }
            req.await?;
            Ok(())
        })
    }
}
