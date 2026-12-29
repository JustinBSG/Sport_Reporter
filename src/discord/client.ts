import type Database from 'better-sqlite3';
import {
  Client,
  EmbedBuilder,
  Events,
  GatewayIntentBits,
  MessageFlags,
  Options,
  Routes,
  type ActionRowBuilder,
  type ButtonBuilder,
} from 'discord.js';
import type { AppConfig } from '../config/env.js';
import type { AlertDispatcher } from '../core/healthWatchdog.js';
import type { AppLogger } from '../core/logger.js';
import type { EmbedSender } from '../core/matchEvaluator.js';
import type { PollingMode } from '../core/scheduler.js';
import type { HealthRepository } from '../db/health.js';
import type { MatchRepository } from '../db/matches.js';
import type { SettingsRepository } from '../db/repositories.js';
import type { SubscriptionRepository } from '../db/subscriptions.js';
import type { Cs2RevealButtonInteraction } from './interactions/cs2Reveal.js';
import type { EplRevealButtonInteraction } from './interactions/eplReveal.js';
import type { LolRevealButtonInteraction } from './interactions/lolReveal.js';
import type { NbaRevealButtonInteraction } from './interactions/nbaReveal.js';
import type { ValorantRevealButtonInteraction } from './interactions/valorantReveal.js';
import {
  channelCommandData,
  handleChannelCommand,
  type ChannelCommandInteraction,
} from './commands/channel.js';
import {
  configCommandData,
  handleConfigCommand,
  type ConfigCommandInteraction,
} from './commands/config.js';
import {
  cs2CommandData,
  handleCs2Autocomplete,
  handleCs2Command,
  type Cs2CommandInteraction,
} from './commands/cs2.js';
import {
  eplCommandData,
  handleEplAutocomplete,
  handleEplCommand,
  type EplCommandInteraction,
} from './commands/epl.js';
import {
  handleHelpCommand,
  helpCommandData,
  type HelpCommandInteraction,
} from './commands/help.js';
import {
  handleLolAutocomplete,
  handleLolCommand,
  lolCommandData,
  type LolCommandInteraction,
} from './commands/lol.js';
import {
  handleValorantAutocomplete,
  handleValorantCommand,
  valorantCommandData,
  type ValorantCommandInteraction,
} from './commands/valorant.js';
import {
  handleNbaAutocomplete,
  handleNbaCommand,
  nbaCommandData,
  type NbaCommandInteraction,
} from './commands/nba.js';
import {
  handleNewsCommand,
  newsCommandData,
  type NewsCheckExecutor,
  type NewsCommandInteraction,
} from './commands/news.js';
import {
  handleStatusCommand,
  statusCommandData,
  type StatusCommandInteraction,
} from './commands/status.js';
import {
  TEAM_REMOVE_CANCEL_PREFIX,
  TEAM_REMOVE_CONFIRM_PREFIX,
  handleTeamAutocomplete,
  handleTeamButton,
  handleTeamCommand,
  teamCommandData,
  type TeamButtonInteraction,
  type TeamCommandInteraction,
} from './commands/team.js';
import {
  ensureAllOnboardingChannels,
  type OnboardingGuild,
} from './onboarding.js';

const NBA_REVEAL_BUTTON_PREFIX = 'nba_reveal:';
const EPL_REVEAL_BUTTON_PREFIX = 'epl_reveal:';
const LOL_REVEAL_BUTTON_PREFIX = 'lol_reveal:';
const VALORANT_REVEAL_BUTTON_PREFIX = 'valorant_reveal:';
const CS2_REVEAL_BUTTON_PREFIX = 'cs2_reveal:';

export interface DiscordBotOptions {
  config: AppConfig;
  db: Database.Database;
  repo: SettingsRepository;
  subRepo: SubscriptionRepository;
  healthRepo: HealthRepository;
  matchRepo: MatchRepository;
  logger: AppLogger;
  startedAtMs?: number;
  providerNames?: readonly string[];
  getPollingMode?: () => PollingMode;
  executeNewsCheck?: NewsCheckExecutor;
  onReady?: () => void;
}

export interface DiscordBotHandle extends AlertDispatcher, EmbedSender {
  client: Client;
  start(): Promise<void>;
  stop(): Promise<void>;
}

export function createDiscordBot(options: DiscordBotOptions): DiscordBotHandle {
  const { config, db, repo, subRepo, healthRepo, matchRepo, logger, onReady } = options;
  const startedAtMs = options.startedAtMs ?? Date.now();
  const client = new Client({
    intents: [GatewayIntentBits.Guilds],
    makeCache: Options.cacheWithLimits({
      ...Options.DefaultMakeCacheSettings,
      MessageManager: 0,
      GuildEmojiManager: 0,
      GuildStickerManager: 0,
      GuildInviteManager: 0,
      GuildBanManager: 0,
      PresenceManager: 0,
      ReactionManager: 0,
      ReactionUserManager: 0,
      VoiceStateManager: 0,
      StageInstanceManager: 0,
      ThreadManager: 0,
      GuildScheduledEventManager: 0,
      AutoModerationRuleManager: 0,
      BaseGuildEmojiManager: 0,
    }),
  });

  const commandPayload = [
    channelCommandData.toJSON(),
    teamCommandData.toJSON(),
    statusCommandData.toJSON(),
    configCommandData.toJSON(),
    nbaCommandData.toJSON(),
    eplCommandData.toJSON(),
    lolCommandData.toJSON(),
    valorantCommandData.toJSON(),
    cs2CommandData.toJSON(),
    newsCommandData.toJSON(),
    helpCommandData.toJSON(),
  ];

  async function registerGuildCommands(): Promise<void> {
    await client.rest.put(
      Routes.applicationGuildCommands(config.discordClientId, config.discordGuildId),
      { body: commandPayload }
    );
    logger.info({ guildId: config.discordGuildId }, 'Synced guild slash commands');
  }

  client.once(Events.ClientReady, async (readyClient) => {
    logger.info({ botUser: readyClient.user.tag }, 'Connected to Discord');

    try {
      await registerGuildCommands();
    } catch (err) {
      logger.error({ err }, 'Failed to register guild slash commands');
    }

    try {
      const guild = await readyClient.guilds.fetch(config.discordGuildId);
      await ensureAllOnboardingChannels(guild as unknown as OnboardingGuild, repo, logger);
    } catch (err) {
      logger.error(
        { err, guildId: config.discordGuildId },
        'Failed to inspect or onboard target guild on startup'
      );
    }

    onReady?.();
  });

  client.on(Events.GuildCreate, async (guild) => {
    if (guild.id !== config.discordGuildId) {
      logger.warn(
        { joinedGuildId: guild.id, expectedGuildId: config.discordGuildId },
        'Joined unexpected guild; skipping onboarding'
      );
      return;
    }

    try {
      await registerGuildCommands();
    } catch (err) {
      logger.error({ err, guildId: guild.id }, 'Failed to register commands on newly joined guild');
    }

    try {
      await ensureAllOnboardingChannels(guild as unknown as OnboardingGuild, repo, logger);
    } catch (err) {
      logger.error({ err, guildId: guild.id }, 'Failed to onboard newly joined guild');
    }
  });

  client.on(Events.InteractionCreate, async (interaction) => {
    if (interaction.isAutocomplete()) {
      try {
        switch (interaction.commandName) {
          case 'team':
            await handleTeamAutocomplete(interaction, subRepo);
            break;
          case 'nba':
            await handleNbaAutocomplete(interaction, subRepo);
            break;
          case 'epl':
            await handleEplAutocomplete(interaction, subRepo);
            break;
          case 'lol':
            await handleLolAutocomplete(interaction, subRepo);
            break;
          case 'valorant':
            await handleValorantAutocomplete(interaction, subRepo);
            break;
          case 'cs2':
            await handleCs2Autocomplete(interaction, subRepo);
            break;
        }
      } catch (err) {
        logger.error({ err, commandName: interaction.commandName }, 'Autocomplete handler failed');
        await interaction.respond([]).catch(() => undefined);
      }
      return;
    }

    if (interaction.isButton()) {
      const startedAt = Date.now();
      let handled = false;
      try {
        if (
          interaction.customId.startsWith(TEAM_REMOVE_CONFIRM_PREFIX) ||
          interaction.customId.startsWith(TEAM_REMOVE_CANCEL_PREFIX)
        ) {
          handled = true;
          await handleTeamButton(
            interaction as unknown as TeamButtonInteraction,
            subRepo,
            repo,
            logger
          );
        } else if (interaction.customId.startsWith(NBA_REVEAL_BUTTON_PREFIX)) {
          handled = true;
          const { handleNbaRevealButton } = await import('./interactions/nbaReveal.js');
          await handleNbaRevealButton(
            interaction as unknown as NbaRevealButtonInteraction,
            { logger }
          );
        } else if (interaction.customId.startsWith(EPL_REVEAL_BUTTON_PREFIX)) {
          handled = true;
          const { handleEplRevealButton } = await import('./interactions/eplReveal.js');
          await handleEplRevealButton(
            interaction as unknown as EplRevealButtonInteraction,
            { logger }
          );
        } else if (interaction.customId.startsWith(LOL_REVEAL_BUTTON_PREFIX)) {
          handled = true;
          const { handleLolRevealButton } = await import('./interactions/lolReveal.js');
          await handleLolRevealButton(
            interaction as unknown as LolRevealButtonInteraction,
            { logger, riotApiKey: config.lolEsportsApiKey, matchRepo }
          );
        } else if (interaction.customId.startsWith(VALORANT_REVEAL_BUTTON_PREFIX)) {
          handled = true;
          const { handleValorantRevealButton } = await import('./interactions/valorantReveal.js');
          await handleValorantRevealButton(
            interaction as unknown as ValorantRevealButtonInteraction,
            { logger, riotApiKey: config.valorantEsportsApiKey, matchRepo }
          );
        } else if (interaction.customId.startsWith(CS2_REVEAL_BUTTON_PREFIX)) {
          handled = true;
          const { handleCs2RevealButton } = await import('./interactions/cs2Reveal.js');
          await handleCs2RevealButton(
            interaction as unknown as Cs2RevealButtonInteraction,
            { logger, matchRepo }
          );
        }

        if (handled) {
          logger.info(
            {
              operation: 'button_interaction',
              customId: interaction.customId,
              guildId: interaction.guildId,
              userId: interaction.user.id,
              user: interaction.user.username,
              status: 'completed',
              durationMs: Date.now() - startedAt,
            },
            'Completed button interaction'
          );
        }
      } catch (err) {
        logger.error(
          {
            err,
            operation: 'button_interaction',
            customId: interaction.customId,
            guildId: interaction.guildId,
            userId: interaction.user.id,
            status: 'failed',
            durationMs: Date.now() - startedAt,
          },
          'Button handler failed'
        );
        const errorReply = {
          content: 'Something went wrong while processing that confirmation.',
          flags: MessageFlags.Ephemeral,
        } as const;
        if (interaction.replied || interaction.deferred) {
          await interaction.followUp(errorReply).catch(() => undefined);
        } else {
          await interaction.reply(errorReply).catch(() => undefined);
        }
      }
      return;
    }

    if (!interaction.isChatInputCommand()) {
      return;
    }

    const startedAt = Date.now();
    const subcommand =
      typeof interaction.options?.getSubcommand === 'function'
        ? interaction.options.getSubcommand(false)
        : null;

    try {
      let knownCommand = true;
      switch (interaction.commandName) {
        case 'channel':
          await handleChannelCommand(
            interaction as unknown as ChannelCommandInteraction,
            repo,
            logger
          );
          break;
        case 'team':
          await handleTeamCommand(
            interaction as unknown as TeamCommandInteraction,
            subRepo,
            repo,
            logger
          );
          break;
        case 'bot-status':
          await handleStatusCommand(interaction as unknown as StatusCommandInteraction, {
            settingsRepo: repo,
            subRepo,
            healthRepo,
            matchRepo,
            startedAtMs,
            providerNames: options.providerNames,
            getPollingMode: options.getPollingMode,
          });
          break;
        case 'config':
          await handleConfigCommand(interaction as unknown as ConfigCommandInteraction, {
            db,
            settingsRepo: repo,
            subRepo,
            logger,
          });
          break;
        case 'nba':
          await handleNbaCommand(interaction as unknown as NbaCommandInteraction, {
            subRepo,
            logger,
          });
          break;
        case 'epl':
          await handleEplCommand(interaction as unknown as EplCommandInteraction, {
            subRepo,
            logger,
          });
          break;
        case 'lol':
          await handleLolCommand(interaction as unknown as LolCommandInteraction, {
            subRepo,
            logger,
            riotApiKey: config.lolEsportsApiKey,
          });
          break;
        case 'valorant':
          await handleValorantCommand(interaction as unknown as ValorantCommandInteraction, {
            subRepo,
            logger,
            riotApiKey: config.valorantEsportsApiKey,
          });
          break;
        case 'cs2':
          await handleCs2Command(interaction as unknown as Cs2CommandInteraction, {
            subRepo,
            logger,
          });
          break;
        case 'news':
          await handleNewsCommand(interaction as unknown as NewsCommandInteraction, {
            executeNewsCheck: options.executeNewsCheck,
            logger,
          });
          break;
        case 'help':
          await handleHelpCommand(
            interaction as unknown as HelpCommandInteraction,
            commandPayload
          );
          break;
        default:
          knownCommand = false;
          await interaction.reply({
            content: `Unknown command: /${interaction.commandName}`,
            flags: MessageFlags.Ephemeral,
          });
          logger.warn(
            {
              operation: 'slash_command',
              commandName: interaction.commandName,
              guildId: interaction.guildId,
              userId: interaction.user.id,
              status: 'unknown',
              durationMs: Date.now() - startedAt,
            },
            'Received unknown slash command'
          );
          break;
      }

      if (knownCommand) {
        logger.info(
          {
            operation: 'slash_command',
            commandName: interaction.commandName,
            subcommand,
            guildId: interaction.guildId,
            userId: interaction.user.id,
            user: interaction.user.username,
            status: 'completed',
            durationMs: Date.now() - startedAt,
          },
          'Completed slash command'
        );
      }
    } catch (err) {
      logger.error(
        {
          err,
          operation: 'slash_command',
          commandName: interaction.commandName,
          subcommand,
          guildId: interaction.guildId,
          userId: interaction.user.id,
          status: 'failed',
          durationMs: Date.now() - startedAt,
        },
        'Slash command handler failed'
      );
      const errorReply = {
        content: 'Something went wrong while running that command. Please try again.',
        flags: MessageFlags.Ephemeral,
      } as const;

      if (interaction.replied || interaction.deferred) {
        await interaction.followUp(errorReply).catch(() => undefined);
      } else {
        await interaction.reply(errorReply).catch(() => undefined);
      }
    }
  });

  return {
    client,
    async sendEmbed(
      channelId: string,
      embed: EmbedBuilder,
      sendOptions?: { silent?: boolean }
    ): Promise<string | null> {
      const channel = await client.channels.fetch(channelId);
      if (!channel || !channel.isSendable()) {
        throw new Error(`Discord channel ${channelId} is missing or not sendable`);
      }
      const message = await channel.send(
        sendOptions?.silent
          ? { embeds: [embed], flags: [MessageFlags.SuppressNotifications] }
          : { embeds: [embed] }
      );
      return message.id;
    },
    async sendEmbedWithComponents(
      channelId: string,
      embed: EmbedBuilder,
      components: ActionRowBuilder<ButtonBuilder>[]
    ): Promise<string | null> {
      const channel = await client.channels.fetch(channelId);
      if (!channel || !channel.isSendable()) {
        throw new Error(`Discord channel ${channelId} is missing or not sendable`);
      }
      const message = await channel.send({ embeds: [embed], components });
      return message.id;
    },
    async editEmbed(
      channelId: string,
      messageId: string,
      embed: EmbedBuilder,
      components: ActionRowBuilder<ButtonBuilder>[] = []
    ): Promise<string | null> {
      const channel = await client.channels.fetch(channelId);
      if (!channel || !channel.isSendable()) {
        throw new Error(`Discord channel ${channelId} is missing or not sendable`);
      }
      try {
        const edited = await channel.messages.edit(messageId, { embeds: [embed], components });
        return edited.id;
      } catch (err) {
        logger.warn(
          { err, channelId, messageId },
          'Failed to edit living card message; sending replacement card'
        );
        const replacement = await channel.send({ embeds: [embed], components });
        return replacement.id;
      }
    },
    async sendOwnerDm(userId: string, embed: EmbedBuilder): Promise<string | null> {
      const user = await client.users.fetch(userId);
      const dmChannel = await user.createDM();
      const message = await dmChannel.send({ embeds: [embed] });
      return message.id;
    },
    async start(): Promise<void> {
      await client.login(config.discordBotToken);
    },
    async stop(): Promise<void> {
      client.destroy();
    },
  };
}
