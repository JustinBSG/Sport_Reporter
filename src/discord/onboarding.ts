import { ChannelType, EmbedBuilder, MessageFlags, PermissionFlagsBits } from 'discord.js';
import type { AppLogger } from '../core/logger.js';
import type { SettingsRepository } from '../db/repositories.js';

export const DEFAULT_CATEGORY_NAME = 'Sport Reporter';
// Discord text channels reject spaces and capitals. "SP - " is stored as the "sp-" prefix.
export const DEFAULT_CHANNEL_NAME = 'sp-general';
export const DEFAULT_NEWS_CHANNEL_NAME = 'sp-news';
export const DEFAULT_HEALTH_CHANNEL_NAME = 'sp-health';
export const NEUTRAL_EMBED_COLOR = 0x4f545c;

export interface OnboardingTextChannel {
  id: string;
  name: string;
  type: number;
  parentId?: string | null;
  setParent?: (
    parent: string | null,
    options?: { lockPermissions?: boolean; reason?: string }
  ) => Promise<unknown>;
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
      type: ChannelType.GuildText | ChannelType.GuildCategory;
      topic?: string;
      parent?: string;
      reason: string;
    }): Promise<OnboardingTextChannel>;
  };
}

export type OnboardingResult =
  | { status: 'already_configured'; channelId: string }
  | { status: 'linked_existing'; channelId: string }
  | { status: 'created'; channelId: string }
  | { status: 'missing_permission' };

const WELCOME_EMBED_DESCRIPTION = [
  'This channel receives pre-game rosters, live quarter updates, and spoiler-hidden results across **🏀 NBA**, **⚽ English Premier League**, **🎮 LoL Esports**, and **🎯 Valorant Esports**.',
  'Each post shows its sport badge, league header, and league accent color so you can tell every sport apart at a glance.',
  '',
  '**Available commands right now:**',
  '• `/team add` — follow a team (NBA, Premier League, LoL, or Valorant VCT)',
  '• `/team list` — see all followed teams and update channels',
  '• `/team remove` — unfollow a team',
  '• `/nba` — NBA standings, schedules, and last-game graphs',
  '• `/epl` — EPL standings, schedules, and match stats graphs',
  '• `/lol` — LoL standings, schedules, per-game data cards & Series MVP',
  '• `/valorant` — Valorant VCT standings, schedules, per-map cards & Series MVP',
  '• `/channel show` — see where updates currently go',
  '• `/channel set` — change default or per-league channels',
  `• \`/channel news\` — move scheduled news digests (default: \`#${DEFAULT_NEWS_CHANNEL_NAME}\`)`,
  `• \`/channel health\` — move silent feed health alerts (default: \`#${DEFAULT_HEALTH_CHANNEL_NAME}\`)`,
  '• `/help` — show all available commands and options',
].join('\n');

const NEWS_WELCOME_EMBED_DESCRIPTION = [
  'This shared channel receives scheduled news digests, trades/transfers, and official reports across all followed sports, clearly tagged by sport and league.',
  '',
  'Headlines posted within 24 hours of a match are wrapped in spoiler bars (`||...||`) to protect results.',
  'Use `/channel news` anytime to route news digests elsewhere.',
].join('\n');

const HEALTH_WELCOME_EMBED_DESCRIPTION = [
  'This channel receives diagnostic feed warnings (for example, consecutive API errors or rate limits).',
  '',
  'All messages here are sent silently (`MessageFlags.SuppressNotifications`) so nobody receives push or ping notifications by default.',
  'Use `/channel health` anytime to route health alerts elsewhere.',
].join('\n');

export function buildWelcomeEmbed(): EmbedBuilder {
  return new EmbedBuilder()
    .setColor(NEUTRAL_EMBED_COLOR)
    .setTitle('Sport Reporter is ready')
    .setDescription(WELCOME_EMBED_DESCRIPTION);
}

export function buildNewsWelcomeEmbed(): EmbedBuilder {
  return new EmbedBuilder()
    .setColor(NEUTRAL_EMBED_COLOR)
    .setTitle('Sport Reporter — News Channel Ready')
    .setDescription(NEWS_WELCOME_EMBED_DESCRIPTION);
}

export function buildHealthWelcomeEmbed(): EmbedBuilder {
  return new EmbedBuilder()
    .setColor(NEUTRAL_EMBED_COLOR)
    .setTitle('Sport Reporter Health Channel Ready')
    .setDescription(HEALTH_WELCOME_EMBED_DESCRIPTION);
}

interface OnboardingChannelOptions {
  categoryId?: string | null;
  skipFetch?: boolean;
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

async function hasManageChannelsPermission(guild: OnboardingGuild): Promise<boolean> {
  const me =
    guild.members.me ??
    (guild.members.fetchMe ? await guild.members.fetchMe().catch(() => null) : null);
  return Boolean(me?.permissions.has(PermissionFlagsBits.ManageChannels));
}

async function maybeMoveIntoCategory(
  channel: OnboardingTextChannel,
  categoryId: string | null | undefined,
  guild: OnboardingGuild,
  logger: AppLogger
): Promise<void> {
  if (!categoryId || channel.parentId === categoryId || !channel.setParent) {
    return;
  }
  if (!(await hasManageChannelsPermission(guild))) {
    return;
  }
  try {
    await channel.setParent(categoryId, {
      lockPermissions: false,
      reason: 'Organize Sport Reporter channels under category',
    });
    logger.info(
      { guildId: guild.id, channelId: channel.id, categoryId },
      'Moved Sport Reporter channel into category'
    );
  } catch (err) {
    logger.warn(
      { err, guildId: guild.id, channelId: channel.id, categoryId },
      'Failed moving Sport Reporter channel into category'
    );
  }
}

export async function ensureSportReporterCategory(
  guild: OnboardingGuild,
  logger: AppLogger,
  options: { skipFetch?: boolean } = {}
): Promise<string | null> {
  if (!options.skipFetch && guild.channels.fetch) {
    await guild.channels.fetch().catch((err: unknown) => {
      logger.warn({ err, guildId: guild.id }, 'Failed to refresh guild channels before category lookup');
    });
  }

  const existingCategory = guild.channels.cache.find((ch) => {
    if (ch.type !== ChannelType.GuildCategory) return false;
    const name = ch.name.toLowerCase();
    return name === 'sport reporter' || name === 'sport report';
  });
  if (existingCategory) {
    return existingCategory.id;
  }

  if (!(await hasManageChannelsPermission(guild))) {
    logger.warn(
      { guildId: guild.id, guildName: guild.name },
      'Skipped creating Sport Reporter category (missing Manage Channels permission)'
    );
    return null;
  }

  const created = await guild.channels.create({
    name: DEFAULT_CATEGORY_NAME,
    type: ChannelType.GuildCategory,
    reason: 'Sport Reporter channel category onboarding',
  });
  logger.info({ guildId: guild.id, categoryId: created.id }, 'Created Sport Reporter category');
  return created.id;
}

async function ensureNamedChannel(
  guild: OnboardingGuild,
  repo: SettingsRepository,
  logger: AppLogger,
  spec: OnboardingChannelSpec,
  options: OnboardingChannelOptions = {}
): Promise<OnboardingResult> {
  if (!options.skipFetch && guild.channels.fetch) {
    await guild.channels.fetch().catch((err: unknown) => {
      logger.warn(
        { err, guildId: guild.id, channelName: spec.channelName },
        'Failed to refresh guild channels before onboarding'
      );
    });
  }

  const savedId = spec.getSavedId(guild.id);
  if (savedId) {
    const savedChannel = guild.channels.cache.find(
      (ch) => ch.id === savedId && ch.type === ChannelType.GuildText
    );
    if (savedChannel) {
      if (
        options.categoryId &&
        ((savedChannel.parentId == null && savedChannel.name.toLowerCase() === spec.channelName) ||
          savedChannel.name.toLowerCase().startsWith('sport-reporter'))
      ) {
        await maybeMoveIntoCategory(savedChannel, options.categoryId, guild, logger);
      }
      return {
        status: 'already_configured',
        channelId: savedId,
      };
    }

    logger.warn(
      { guildId: guild.id, savedId, channelName: spec.channelName },
      'Saved onboarding channel no longer exists in guild; re-linking or recreating'
    );
  }

  // When organizing under the Sport Reporter category, only match channels inside that category
  // so we never hijack a server's pre-existing top-level #general channel.
  const existingChannel = guild.channels.cache.find(
    (ch) =>
      ch.type === ChannelType.GuildText &&
      ch.name.toLowerCase() === spec.channelName &&
      (!options.categoryId || ch.parentId === options.categoryId)
  );

  if (existingChannel) {
    await maybeMoveIntoCategory(existingChannel, options.categoryId, guild, logger);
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

  if (!(await hasManageChannelsPermission(guild))) {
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
    ...(options.categoryId ? { parent: options.categoryId } : {}),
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
  logger: AppLogger,
  options: OnboardingChannelOptions = {}
): Promise<OnboardingResult> {
  return ensureNamedChannel(
    guild,
    repo,
    logger,
    {
      channelName: DEFAULT_CHANNEL_NAME,
      topic: 'Spoiler-safe rosters and match results for NBA, English Premier League, and LoL Esports.',
      reason: 'Sport Reporter initial server onboarding',
      linkedAction: 'channel_linked',
      createdAction: 'channel_created',
      auditLabel: 'default updates channel',
      getSavedId: (guildId) => repo.getServerSettings(guildId)?.defaultChannelId ?? null,
      saveChannelId: (guildId, channelId) =>
        repo.setDefaultChannel(guildId, channelId, 'system:onboarding'),
      buildEmbed: buildWelcomeEmbed,
    },
    options
  );
}

export async function ensureNewsChannel(
  guild: OnboardingGuild,
  repo: SettingsRepository,
  logger: AppLogger,
  options: OnboardingChannelOptions = {}
): Promise<OnboardingResult> {
  return ensureNamedChannel(
    guild,
    repo,
    logger,
    {
      channelName: DEFAULT_NEWS_CHANNEL_NAME,
      topic: 'Spoiler-safe scheduled news, trades, transfers, and reports across all followed sports.',
      reason: 'Sport Reporter shared sports news channel onboarding',
      linkedAction: 'news_channel_linked',
      createdAction: 'news_channel_created',
      auditLabel: 'sports news digest channel',
      getSavedId: (guildId) => repo.getServerSettings(guildId)?.newsChannelId ?? null,
      saveChannelId: (guildId, channelId) =>
        repo.setNewsChannel(guildId, channelId, 'system:onboarding'),
      buildEmbed: buildNewsWelcomeEmbed,
    },
    options
  );
}

export async function ensureHealthChannel(
  guild: OnboardingGuild,
  repo: SettingsRepository,
  logger: AppLogger,
  options: OnboardingChannelOptions = {}
): Promise<OnboardingResult> {
  return ensureNamedChannel(
    guild,
    repo,
    logger,
    {
      channelName: DEFAULT_HEALTH_CHANNEL_NAME,
      topic: 'Silent diagnostic warnings for upstream feed errors and rate limits.',
      reason: 'Sport Reporter health alert channel onboarding',
      linkedAction: 'health_channel_linked',
      createdAction: 'health_channel_created',
      auditLabel: 'silent feed health channel',
      silentWelcome: true,
      getSavedId: (guildId) => repo.getServerSettings(guildId)?.healthChannelId ?? null,
      saveChannelId: (guildId, channelId) =>
        repo.setHealthChannel(guildId, channelId, 'system:onboarding'),
      buildEmbed: buildHealthWelcomeEmbed,
    },
    options
  );
}

export async function ensureAllOnboardingChannels(
  guild: OnboardingGuild,
  repo: SettingsRepository,
  logger: AppLogger
): Promise<{
  categoryId: string | null;
  updates: OnboardingResult;
  news: OnboardingResult;
  health: OnboardingResult;
}> {
  if (guild.channels.fetch) {
    await guild.channels.fetch().catch((err: unknown) => {
      logger.warn({ err, guildId: guild.id }, 'Failed to refresh guild channels before onboarding');
    });
  }

  const categoryId = await ensureSportReporterCategory(guild, logger, { skipFetch: true });
  const childOpts: OnboardingChannelOptions = { categoryId, skipFetch: true };

  const updates = await ensureOnboardingChannel(guild, repo, logger, childOpts);
  const news = await ensureNewsChannel(guild, repo, logger, childOpts);
  const health = await ensureHealthChannel(guild, repo, logger, childOpts);

  for (const route of repo.getLeagueChannelRoutes(guild.id)) {
    const exists = guild.channels.cache.find(
      (ch) => ch.id === route.channelId && ch.type === ChannelType.GuildText
    );
    if (!exists) {
      repo.deleteLeagueChannelRoute(guild.id, route.leagueCode);
      repo.recordAudit(
        guild.id,
        'system:onboarding',
        'Sport Reporter',
        'league_route_pruned',
        `Pruned deleted ${route.leagueCode} channel override (${route.channelId}); fell back to default channel`
      );
      logger.warn(
        { guildId: guild.id, leagueCode: route.leagueCode, channelId: route.channelId },
        'Pruned deleted league channel override on startup'
      );
    }
  }

  return { categoryId, updates, news, health };
}
