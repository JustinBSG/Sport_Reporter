import type Database from 'better-sqlite3';
import {
  Client,
  EmbedBuilder,
  Events,
  GatewayIntentBits,
  MessageFlags,
  REST,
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
import {
  EPL_REVEAL_BUTTON_PREFIX,
  handleEplRevealButton,
  type EplRevealButtonInteraction,
} from './interactions/eplReveal.js';
import {
  handleLolRevealButton,
  LOL_REVEAL_BUTTON_PREFIX,
  type LolRevealButtonInteraction,
} from './interactions/lolReveal.js';
import {
  handleNbaRevealButton,
  NBA_REVEAL_BUTTON_PREFIX,
  type NbaRevealButtonInteraction,
} from './interactions/nbaReveal.js';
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
  eplCommandData,
  handleEplAutocomplete,
  handleEplCommand,
  type EplAutocompleteInteraction,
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
  type LolAutocompleteInteraction,
  type LolCommandInteraction,
} from './commands/lol.js';
import {
  handleNbaAutocomplete,
  handleNbaCommand,
  nbaCommandData,
  type NbaAutocompleteInteraction,
  type NbaCommandInteraction,
} from './commands/nba.js';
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
  type TeamAutocompleteInteraction,
  type TeamButtonInteraction,
  type TeamCommandInteraction,
} from './commands/team.js';
import {
  ensureAllOnboardingChannels,
  type OnboardingGuild,
} from './onboarding.js';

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
  });

  const commandPayload = [
    channelCommandData.toJSON(),
    teamCommandData.toJSON(),
    statusCommandData.toJSON(),
    configCommandData.toJSON(),
    nbaCommandData.toJSON(),
    eplCommandData.toJSON(),
    lolCommandData.toJSON(),
    helpCommandData.toJSON(),
  ];

  async function registerGuildCommands(): Promise<void> {
    const rest = new REST({ version: '10' }).setToken(config.discordBotToken);
    await rest.put(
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
      if (interaction.commandName === 'team') {
        try {
          await handleTeamAutocomplete(
            interaction as unknown as TeamAutocompleteInteraction,
            subRepo
          );
        } catch (err) {
          logger.error({ err, commandName: interaction.commandName }, 'Autocomplete handler failed');
          await interaction.respond([]).catch(() => undefined);
        }
      } else if (interaction.commandName === 'nba') {
        try {
          await handleNbaAutocomplete(
            interaction as unknown as NbaAutocompleteInteraction,
            subRepo
          );
        } catch (err) {
          logger.error({ err, commandName: interaction.commandName }, 'Autocomplete handler failed');
          await interaction.respond([]).catch(() => undefined);
        }
      } else if (interaction.commandName === 'epl') {
        try {
          await handleEplAutocomplete(
            interaction as unknown as EplAutocompleteInteraction,
            subRepo
          );
        } catch (err) {
          logger.error({ err, commandName: interaction.commandName }, 'Autocomplete handler failed');
          await interaction.respond([]).catch(() => undefined);
        }
      } else if (interaction.commandName === 'lol') {
        try {
          await handleLolAutocomplete(
            interaction as unknown as LolAutocompleteInteraction,
            subRepo
          );
        } catch (err) {
          logger.error({ err, commandName: interaction.commandName }, 'Autocomplete handler failed');
          await interaction.respond([]).catch(() => undefined);
        }
      }
      return;
    }

    if (interaction.isButton()) {
      if (
        interaction.customId.startsWith(TEAM_REMOVE_CONFIRM_PREFIX) ||
        interaction.customId.startsWith(TEAM_REMOVE_CANCEL_PREFIX)
      ) {
        try {
          await handleTeamButton(
            interaction as unknown as TeamButtonInteraction,
            subRepo,
            repo,
            logger
          );
        } catch (err) {
          logger.error({ err, customId: interaction.customId }, 'Button handler failed');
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

      if (interaction.customId.startsWith(NBA_REVEAL_BUTTON_PREFIX)) {
        await handleNbaRevealButton(
          interaction as unknown as NbaRevealButtonInteraction,
          { logger }
        );
        return;
      }

      if (interaction.customId.startsWith(EPL_REVEAL_BUTTON_PREFIX)) {
        await handleEplRevealButton(
          interaction as unknown as EplRevealButtonInteraction,
          { logger }
        );
        return;
      }

      if (interaction.customId.startsWith(LOL_REVEAL_BUTTON_PREFIX)) {
        await handleLolRevealButton(
          interaction as unknown as LolRevealButtonInteraction,
          { logger, riotApiKey: config.lolEsportsApiKey, matchRepo }
        );
      }
      return;
    }

    if (!interaction.isChatInputCommand()) {
      return;
    }

    try {
      if (interaction.commandName === 'channel') {
        await handleChannelCommand(
          interaction as unknown as ChannelCommandInteraction,
          repo,
          logger
        );
        return;
      }

      if (interaction.commandName === 'team') {
        await handleTeamCommand(
          interaction as unknown as TeamCommandInteraction,
          subRepo,
          repo,
          logger
        );
        return;
      }

      if (interaction.commandName === 'bot-status') {
        await handleStatusCommand(interaction as unknown as StatusCommandInteraction, {
          settingsRepo: repo,
          subRepo,
          healthRepo,
          matchRepo,
          startedAtMs,
          providerNames: options.providerNames,
          getPollingMode: options.getPollingMode,
        });
        return;
      }

      if (interaction.commandName === 'config') {
        await handleConfigCommand(interaction as unknown as ConfigCommandInteraction, {
          db,
          settingsRepo: repo,
          subRepo,
          logger,
        });
        return;
      }

      if (interaction.commandName === 'nba') {
        await handleNbaCommand(interaction as unknown as NbaCommandInteraction, {
          subRepo,
          logger,
        });
        return;
      }

      if (interaction.commandName === 'epl') {
        await handleEplCommand(interaction as unknown as EplCommandInteraction, {
          subRepo,
          logger,
        });
        return;
      }

      if (interaction.commandName === 'lol') {
        await handleLolCommand(interaction as unknown as LolCommandInteraction, {
          subRepo,
          logger,
          riotApiKey: config.lolEsportsApiKey,
        });
        return;
      }

      if (interaction.commandName === 'help') {
        await handleHelpCommand(
          interaction as unknown as HelpCommandInteraction,
          commandPayload
        );
        return;
      }

      await interaction.reply({
        content: `Unknown command: /${interaction.commandName}`,
        flags: MessageFlags.Ephemeral,
      });
    } catch (err) {
      logger.error({ err, commandName: interaction.commandName }, 'Slash command handler failed');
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
        const message = await channel.messages.fetch(messageId);
        const edited = await message.edit({ embeds: [embed], components });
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
