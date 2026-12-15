import { ChannelType, EmbedBuilder, MessageFlags, PermissionFlagsBits } from 'discord.js';
import type { AppLogger } from '../core/logger.js';
import type { SettingsRepository } from '../db/repositories.js';

export const DEFAULT_CHANNEL_NAME = 'sport-reporter';
export const DEFAULT_NEWS_CHANNEL_NAME = 'sport-reporter-news';
export const DEFAULT_HEALTH_CHANNEL_NAME = 'sport-reporter-health';
export const NEUTRAL_EMBED_COLOR = 0x4f545c;

export interface OnboardingTextChannel {
  id: string;
  name: string;
  type: number;
  send(options: { embeds: EmbedBuilder[]; flags?: number[] }): Promise<unknown>;
}

export interface OnboardingGuild {
  id: string;
  name: string;
  members: {
    me: {
      permissions: {
        has(permission: bigint): boolean;
      };
    } | null;
    fetchMe?: () => Promise<{
      permissions: {
        has(permission: bigint): boolean;
      };
    }>;
  };
  channels: {
    cache: {
      find(predicate: (channel: OnboardingTextChannel) => boolean): OnboardingTextChannel | undefined;
    };
    fetch?: () => Promise<unknown>;
    create(options: {
      name: string;
      type: ChannelType.GuildText;
      topic: string;
      reason: string;
    }): Promise<OnboardingTextChannel>;
  };
}

export type OnboardingResult =
  | { status: 'already_configured'; channelId: string }
  | { status: 'linked_existing'; channelId: string }
  | { status: 'created'; channelId: string }
  | { status: 'missing_permission' };

export function buildWelcomeEmbed(): EmbedBuilder {
  return new EmbedBuilder()
    .setColor(NEUTRAL_EMBED_COLOR)
    .setTitle('Sport Reporter is ready')
    .setDescription(
      [
        'This channel is now the default place for match rosters and spoiler-hidden results.',
        '',
        '**Available commands right now:**',
        '• `/team add` — follow a team (NBA, Premier League, or LCK)',
        '• `/team list` — see all followed teams and update channels',
        '• `/team remove` — unfollow a team',
        '• `/channel show` — see where updates currently go',
        '• `/channel set` — change the default channel or pick a separate channel per league',
        '• `/channel reset` — send a league back to the default channel',
        '• `/channel news` — choose the channel for scheduled sports news digests',
        '• `/channel health` — choose the silent channel for feed health alerts',
        '• `/help` — show all available commands and options',
      ].join('\n')
    );
}

export function buildNewsWelcomeEmbed(): EmbedBuilder {
  return new EmbedBuilder()
    .setColor(NEUTRAL_EMBED_COLOR)
    .setTitle('Sport Reporter News Channel Ready')
    .setDescription(
      [
        'This shared channel receives scheduled news, trades/transfers, and official reports across all followed sports.',
        '',
        'Headlines posted within 24 hours of a match are wrapped in spoiler bars (`||...||`) to protect results.',
        'Use `/channel news` anytime to move digests to another channel.',
      ].join('\n')
    );
}

export function buildHealthWelcomeEmbed(): EmbedBuilder {
  return new EmbedBuilder()
    .setColor(NEUTRAL_EMBED_COLOR)
    .setTitle('Sport Reporter Health Channel Ready')
    .setDescription(
      [
        'This channel receives diagnostic feed warnings (for example, consecutive API errors or rate limits).',
        '',
        'All messages here are sent silently (`MessageFlags.SuppressNotifications`) so nobody receives push or ping notifications by default.',
        'Use `/channel health` anytime to route health alerts elsewhere.',
      ].join('\n')
    );
}

interface OnboardingChannelSpec {
  channelName: string;
  topic: string;
  reason: string;
  linkedAction: string;
  createdAction: string;
  auditLabel: string;
  silentWelcome?: boolean;
  getSavedId: (guildId: string) => string | null;
  saveChannelId: (guildId: string, channelId: string) => void;
  buildEmbed: () => EmbedBuilder;
}

async function ensureNamedChannel(
  guild: OnboardingGuild,
  repo: SettingsRepository,
  logger: AppLogger,
  spec: OnboardingChannelSpec
): Promise<OnboardingResult> {
  const savedId = spec.getSavedId(guild.id);
  if (savedId) {
    return {
      status: 'already_configured',
      channelId: savedId,
    };
  }

  if (guild.channels.fetch) {
    await guild.channels.fetch().catch((err: unknown) => {
      logger.warn(
        { err, guildId: guild.id, channelName: spec.channelName },
        'Failed to refresh guild channels before onboarding'
      );
    });
  }

  const existingChannel = guild.channels.cache.find(
    (ch) =>
      ch.type === ChannelType.GuildText &&
      ch.name.toLowerCase() === spec.channelName
  );

  if (existingChannel) {
    spec.saveChannelId(guild.id, existingChannel.id);
    repo.recordAudit(
      guild.id,
      'system:onboarding',
      'Sport Reporter',
      spec.linkedAction,
      `Linked existing #${existingChannel.name} (${existingChannel.id}) as ${spec.auditLabel}`
    );
    logger.info(
      { guildId: guild.id, channelId: existingChannel.id, channelName: spec.channelName },
      'Linked existing onboarding channel'
    );
    return { status: 'linked_existing', channelId: existingChannel.id };
  }

  const me =
    guild.members.me ??
    (guild.members.fetchMe ? await guild.members.fetchMe().catch(() => null) : null);

  if (!me || !me.permissions.has(PermissionFlagsBits.ManageChannels)) {
    logger.warn(
      { guildId: guild.id, guildName: guild.name, channelName: spec.channelName },
      'Skipped creating onboarding channel (missing Manage Channels permission)'
    );
    return { status: 'missing_permission' };
  }

  const created = await guild.channels.create({
    name: spec.channelName,
    type: ChannelType.GuildText,
    topic: spec.topic,
    reason: spec.reason,
  });

  spec.saveChannelId(guild.id, created.id);
  repo.recordAudit(
    guild.id,
    'system:onboarding',
    'Sport Reporter',
    spec.createdAction,
    `Created #${created.name} (${created.id}) as ${spec.auditLabel}`
  );

  try {
    await created.send(
      spec.silentWelcome
        ? { embeds: [spec.buildEmbed()], flags: [MessageFlags.SuppressNotifications] }
        : { embeds: [spec.buildEmbed()] }
    );
  } catch (err) {
    logger.warn(
      { err, guildId: guild.id, channelId: created.id, channelName: spec.channelName },
      'Created onboarding channel but failed to post welcome message'
    );
  }

  logger.info(
    { guildId: guild.id, channelId: created.id, channelName: spec.channelName },
    'Created onboarding channel'
  );
  return { status: 'created', channelId: created.id };
}

export async function ensureOnboardingChannel(
  guild: OnboardingGuild,
  repo: SettingsRepository,
  logger: AppLogger
): Promise<OnboardingResult> {
  return ensureNamedChannel(guild, repo, logger, {
    channelName: DEFAULT_CHANNEL_NAME,
    topic: 'Spoiler-safe rosters and match results for NBA, English Premier League, and LoL Esports.',
    reason: 'Sport Reporter initial server onboarding',
    linkedAction: 'channel_linked',
    createdAction: 'channel_created',
    auditLabel: 'default updates channel',
    getSavedId: (guildId) => repo.getServerSettings(guildId)?.defaultChannelId ?? null,
    saveChannelId: (guildId, channelId) => repo.setDefaultChannel(guildId, channelId, 'system:onboarding'),
    buildEmbed: buildWelcomeEmbed,
  });
}

export async function ensureNewsChannel(
  guild: OnboardingGuild,
  repo: SettingsRepository,
  logger: AppLogger
): Promise<OnboardingResult> {
  return ensureNamedChannel(guild, repo, logger, {
    channelName: DEFAULT_NEWS_CHANNEL_NAME,
    topic: 'Spoiler-safe scheduled news, trades, transfers, and reports across all followed sports.',
    reason: 'Sport Reporter shared sports news channel onboarding',
    linkedAction: 'news_channel_linked',
    createdAction: 'news_channel_created',
    auditLabel: 'sports news digest channel',
    getSavedId: (guildId) => repo.getServerSettings(guildId)?.newsChannelId ?? null,
    saveChannelId: (guildId, channelId) => repo.setNewsChannel(guildId, channelId, 'system:onboarding'),
    buildEmbed: buildNewsWelcomeEmbed,
  });
}

export async function ensureHealthChannel(
  guild: OnboardingGuild,
  repo: SettingsRepository,
  logger: AppLogger
): Promise<OnboardingResult> {
  return ensureNamedChannel(guild, repo, logger, {
    channelName: DEFAULT_HEALTH_CHANNEL_NAME,
    topic: 'Silent diagnostic warnings for upstream feed errors and rate limits.',
    reason: 'Sport Reporter health alert channel onboarding',
    linkedAction: 'health_channel_linked',
    createdAction: 'health_channel_created',
    auditLabel: 'silent feed health channel',
    silentWelcome: true,
    getSavedId: (guildId) => repo.getServerSettings(guildId)?.healthChannelId ?? null,
    saveChannelId: (guildId, channelId) => repo.setHealthChannel(guildId, channelId, 'system:onboarding'),
    buildEmbed: buildHealthWelcomeEmbed,
  });
}
