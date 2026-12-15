import { ChannelType, EmbedBuilder, PermissionFlagsBits } from 'discord.js';
import type { AppLogger } from '../core/logger.js';
import type { SettingsRepository } from '../db/repositories.js';

export const DEFAULT_CHANNEL_NAME = 'sport-reporter';
export const NEUTRAL_EMBED_COLOR = 0x4f545c;

export interface OnboardingTextChannel {
  id: string;
  name: string;
  type: number;
  send(options: { embeds: EmbedBuilder[] }): Promise<unknown>;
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
        '• `/help` — show all available commands and options',
      ].join('\n')
    );
}

export async function ensureOnboardingChannel(
  guild: OnboardingGuild,
  repo: SettingsRepository,
  logger: AppLogger
): Promise<OnboardingResult> {
  const existingSettings = repo.getServerSettings(guild.id);
  if (existingSettings?.defaultChannelId) {
    return {
      status: 'already_configured',
      channelId: existingSettings.defaultChannelId,
    };
  }

  if (guild.channels.fetch) {
    await guild.channels.fetch().catch((err: unknown) => {
      logger.warn({ err, guildId: guild.id }, 'Failed to refresh guild channels before onboarding');
    });
  }

  const existingChannel = guild.channels.cache.find(
    (ch) =>
      ch.type === ChannelType.GuildText &&
      ch.name.toLowerCase() === DEFAULT_CHANNEL_NAME
  );

  if (existingChannel) {
    repo.setDefaultChannel(guild.id, existingChannel.id, 'system:onboarding');
    repo.recordAudit(
      guild.id,
      'system:onboarding',
      'Sport Reporter',
      'channel_linked',
      `Linked existing #${existingChannel.name} (${existingChannel.id}) as default updates channel`
    );
    logger.info(
      { guildId: guild.id, channelId: existingChannel.id },
      'Linked existing #sport-reporter channel'
    );
    return { status: 'linked_existing', channelId: existingChannel.id };
  }

  const me =
    guild.members.me ??
    (guild.members.fetchMe ? await guild.members.fetchMe().catch(() => null) : null);

  if (!me || !me.permissions.has(PermissionFlagsBits.ManageChannels)) {
    logger.warn(
      { guildId: guild.id, guildName: guild.name },
      'Skipped creating #sport-reporter (missing Manage Channels permission). Waiting for /channel set.'
    );
    return { status: 'missing_permission' };
  }

  const created = await guild.channels.create({
    name: DEFAULT_CHANNEL_NAME,
    type: ChannelType.GuildText,
    topic: 'Spoiler-safe rosters and match results for NBA, English Premier League, and LoL Esports.',
    reason: 'Sport Reporter initial server onboarding',
  });

  repo.setDefaultChannel(guild.id, created.id, 'system:onboarding');
  repo.recordAudit(
    guild.id,
    'system:onboarding',
    'Sport Reporter',
    'channel_created',
    `Created #${created.name} (${created.id}) as default updates channel`
  );

  try {
    await created.send({ embeds: [buildWelcomeEmbed()] });
  } catch (err) {
    logger.warn(
      { err, guildId: guild.id, channelId: created.id },
      'Created #sport-reporter but failed to post welcome message'
    );
  }

  logger.info({ guildId: guild.id, channelId: created.id }, 'Created #sport-reporter channel');
  return { status: 'created', channelId: created.id };
}
