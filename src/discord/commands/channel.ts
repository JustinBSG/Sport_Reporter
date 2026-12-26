import {
  ChannelType,
  EmbedBuilder,
  MessageFlags,
  PermissionFlagsBits,
  SlashCommandBuilder,
} from 'discord.js';
import type { AppLogger } from '../../core/logger.js';
import type { SettingsRepository } from '../../db/repositories.js';
import { LEAGUE_CODES, LEAGUE_LABELS, type LeagueCode } from '../../domain/types.js';
import {
  DEFAULT_HEALTH_CHANNEL_NAME,
  DEFAULT_NEWS_CHANNEL_NAME,
  NEUTRAL_EMBED_COLOR,
} from '../onboarding.js';

export const REQUIRED_CHANNEL_PERMISSIONS = [
  { flag: PermissionFlagsBits.ViewChannel, label: 'View Channel' },
  { flag: PermissionFlagsBits.SendMessages, label: 'Send Messages' },
  { flag: PermissionFlagsBits.EmbedLinks, label: 'Embed Links' },
] as const;

const REQUIRED_CHANNEL_PERMISSION_LABELS = REQUIRED_CHANNEL_PERMISSIONS.map((p) => p.label);
const LEAGUE_CODE_SET = new Set<string>(LEAGUE_CODES);

const LEAGUE_CHOICES = LEAGUE_CODES.map((code) => ({
  name: LEAGUE_LABELS[code],
  value: code,
}));

export const channelCommandData = new SlashCommandBuilder()
  .setName('channel')
  .setDescription('Configure which Discord channels receive Sport Reporter updates')
  .addSubcommand((sub) =>
    sub
      .setName('set')
      .setDescription('Set the default updates channel or a specific channel for one league')
      .addChannelOption((opt) =>
        opt
          .setName('channel')
          .setDescription('Target text channel for match updates')
          .addChannelTypes(ChannelType.GuildText)
          .setRequired(true)
      )
      .addStringOption((opt) =>
        opt
          .setName('league')
          .setDescription('Optional: route only this league to the chosen channel')
          .addChoices(...LEAGUE_CHOICES)
          .setRequired(false)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('reset')
      .setDescription('Send a league back to the server default updates channel')
      .addStringOption((opt) =>
        opt
          .setName('league')
          .setDescription('League override to clear')
          .addChoices(...LEAGUE_CHOICES)
          .setRequired(true)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('show')
      .setDescription('Show the current default channel and per-league channel routes')
  )
  .addSubcommand((sub) =>
    sub
      .setName('health')
      .setDescription('Set the channel for feed health warnings and diagnostic alerts')
      .addChannelOption((opt) =>
        opt
          .setName('channel')
          .setDescription(
            `Target text channel for silent feed health alerts (default: #${DEFAULT_HEALTH_CHANNEL_NAME})`
          )
          .addChannelTypes(ChannelType.GuildText)
          .setRequired(true)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('news')
      .setDescription('Set the dedicated channel for scheduled sports news digests')
      .addChannelOption((opt) =>
        opt
          .setName('channel')
          .setDescription(
            `Target text channel for scheduled sports news digests (default: #${DEFAULT_NEWS_CHANNEL_NAME})`
          )
          .addChannelTypes(ChannelType.GuildText)
          .setRequired(true)
      )
  );

export interface PermissionCheckChannel {
  id: string;
  name?: string;
  type: number;
  permissionsFor(member: unknown): {
    has(permission: bigint): boolean;
  } | null;
}

export interface ChannelCommandInteraction {
  guildId: string | null;
  guild: {
    members: {
      me: unknown;
      fetchMe?: () => Promise<unknown>;
    };
  } | null;
  user: {
    id: string;
    username: string;
  };
  member?: {
    displayName?: string;
  } | null;
  options: {
    getSubcommand(): string;
    getChannel(name: string, required?: boolean): PermissionCheckChannel | null;
    getString(name: string, required?: boolean): string | null;
  };
  reply(options: {
    content?: string;
    embeds?: EmbedBuilder[];
    flags?: MessageFlags.Ephemeral;
  }): Promise<unknown>;
}

export function getMissingChannelPermissions(
  channel: PermissionCheckChannel,
  botMember: unknown
): string[] {
  const perms = channel.permissionsFor(botMember);
  if (!perms) {
    return [...REQUIRED_CHANNEL_PERMISSION_LABELS];
  }

  const missing: string[] = [];
  for (const perm of REQUIRED_CHANNEL_PERMISSIONS) {
    if (!perms.has(perm.flag)) {
      missing.push(perm.label);
    }
  }
  return missing;
}

function getActorDisplayName(interaction: ChannelCommandInteraction): string {
  const displayName = interaction.member?.displayName?.trim();
  return displayName && displayName.length > 0 ? displayName : interaction.user.username;
}

function isLeagueCode(value: string): value is LeagueCode {
  return LEAGUE_CODE_SET.has(value);
}

async function validateTextChannelAndPermissions(
  interaction: ChannelCommandInteraction,
  targetChannel: PermissionCheckChannel | null,
  commandHint: string
): Promise<PermissionCheckChannel | null> {
  if (!targetChannel || targetChannel.type !== ChannelType.GuildText) {
    await interaction.reply({
      content: 'Please choose a standard server text channel.',
      flags: MessageFlags.Ephemeral,
    });
    return null;
  }

  const botMember =
    interaction.guild!.members.me ??
    (interaction.guild!.members.fetchMe
      ? await interaction.guild!.members.fetchMe().catch(() => null)
      : null);

  if (!botMember) {
    await interaction.reply({
      content: 'Could not verify my permissions in this server. Please try again in a moment.',
      flags: MessageFlags.Ephemeral,
    });
    return null;
  }

  const missing = getMissingChannelPermissions(targetChannel, botMember);
  if (missing.length > 0) {
    await interaction.reply({
      content: `Cannot use <#${targetChannel.id}> because I am missing permission(s): **${missing.join(', ')}**. Update that channel's permissions and run \`${commandHint}\` again.`,
      flags: MessageFlags.Ephemeral,
    });
    return null;
  }

  return targetChannel;
}

export async function handleChannelCommand(
  interaction: ChannelCommandInteraction,
  repo: SettingsRepository,
  logger: AppLogger
): Promise<void> {
  if (!interaction.guildId || !interaction.guild) {
    await interaction.reply({
      content: 'This command can only be used inside a Discord server.',
      flags: MessageFlags.Ephemeral,
    });
    return;
  }

  const guildId = interaction.guildId;
  const subcommand = interaction.options.getSubcommand();
  const actorName = getActorDisplayName(interaction);

  if (subcommand === 'set') {
    const rawChannel = interaction.options.getChannel('channel', true);
    const leagueRaw = interaction.options.getString('league', false);
    if (leagueRaw !== null && !isLeagueCode(leagueRaw)) {
      await interaction.reply({
        content: 'Unsupported league selection.',
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    const targetChannel = await validateTextChannelAndPermissions(
      interaction,
      rawChannel,
      '/channel set'
    );
    if (!targetChannel) {
      return;
    }

    if (leagueRaw) {
      repo.setLeagueChannelRoute(guildId, leagueRaw, targetChannel.id, actorName);
      repo.recordAudit(
        guildId,
        interaction.user.id,
        actorName,
        'channel_set_league',
        `${LEAGUE_LABELS[leagueRaw]} -> #${targetChannel.name ?? targetChannel.id} (${targetChannel.id})`
      );
      logger.info(
        { guildId, league: leagueRaw, channelId: targetChannel.id, actor: actorName },
        'Updated league channel route'
      );

      await interaction.reply({
        content: `**${actorName}** set **${LEAGUE_LABELS[leagueRaw]}** updates to <#${targetChannel.id}>.`,
      });
      return;
    }

    repo.setDefaultChannel(guildId, targetChannel.id, actorName);
    repo.recordAudit(
      guildId,
      interaction.user.id,
      actorName,
      'channel_set_default',
      `Default -> #${targetChannel.name ?? targetChannel.id} (${targetChannel.id})`
    );
    logger.info(
      { guildId, channelId: targetChannel.id, actor: actorName },
      'Updated default updates channel'
    );

    await interaction.reply({
      content: `**${actorName}** set the default updates channel to <#${targetChannel.id}>.`,
    });
    return;
  }

  if (subcommand === 'reset') {
    const leagueRaw = interaction.options.getString('league', true);
    if (!leagueRaw || !isLeagueCode(leagueRaw)) {
      await interaction.reply({
        content: 'Please choose a valid league to reset.',
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    const removed = repo.deleteLeagueChannelRoute(guildId, leagueRaw);
    if (!removed) {
      await interaction.reply({
        content: `**${LEAGUE_LABELS[leagueRaw]}** already uses the default updates channel.`,
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    const defaultChannelId = repo.getServerSettings(guildId)?.defaultChannelId;
    const defaultLabel = defaultChannelId ? `<#${defaultChannelId}>` : 'Not configured yet';

    repo.recordAudit(
      guildId,
      interaction.user.id,
      actorName,
      'channel_reset_league',
      `${LEAGUE_LABELS[leagueRaw]} reset to default`
    );
    logger.info({ guildId, league: leagueRaw, actor: actorName }, 'Reset league channel route');

    await interaction.reply({
      content: `**${actorName}** reset **${LEAGUE_LABELS[leagueRaw]}** updates back to the default channel (${defaultLabel}).`,
    });
    return;
  }

  if (subcommand === 'health') {
    const rawChannel = interaction.options.getChannel('channel', true);
    const targetChannel = await validateTextChannelAndPermissions(
      interaction,
      rawChannel,
      '/channel health'
    );
    if (!targetChannel) {
      return;
    }

    repo.setHealthChannel(guildId, targetChannel.id, actorName);
    repo.recordAudit(
      guildId,
      interaction.user.id,
      actorName,
      'channel_set_health',
      `Health -> #${targetChannel.name ?? targetChannel.id} (${targetChannel.id})`
    );
    logger.info(
      { guildId, channelId: targetChannel.id, actor: actorName },
      'Updated feed health alert channel'
    );

    await interaction.reply({
      content: `**${actorName}** set the feed health alert channel to <#${targetChannel.id}>.`,
    });
    return;
  }

  if (subcommand === 'news') {
    const rawChannel = interaction.options.getChannel('channel', true);
    const targetChannel = await validateTextChannelAndPermissions(
      interaction,
      rawChannel,
      '/channel news'
    );
    if (!targetChannel) {
      return;
    }

    repo.setNewsChannel(guildId, targetChannel.id, actorName);
    repo.recordAudit(
      guildId,
      interaction.user.id,
      actorName,
      'channel_set_news',
      `News Digest -> #${targetChannel.name ?? targetChannel.id} (${targetChannel.id})`
    );
    logger.info(
      { guildId, channelId: targetChannel.id, actor: actorName },
      'Updated sports news digest channel'
    );

    await interaction.reply({
      content: `**${actorName}** set the sports news digest channel to <#${targetChannel.id}>.`,
    });
    return;
  }

  if (subcommand === 'show') {
    const settings = repo.getServerSettings(guildId);
    const routes = repo.getLeagueChannelRoutes(guildId);
    const routeByLeague = new Map(routes.map((r) => [r.leagueCode, r.channelId]));

    const defaultText = settings?.defaultChannelId
      ? `<#${settings.defaultChannelId}>`
      : 'Not configured yet — run `/channel set`';
    const healthText = settings?.healthChannelId
      ? `<#${settings.healthChannelId}>`
      : 'Not configured (falls back to owner DM if configured)';
    const newsText = settings?.newsChannelId
      ? `<#${settings.newsChannelId}>`
      : settings?.defaultChannelId
        ? `<#${settings.defaultChannelId}> *(falls back to default channel)*`
        : 'Not configured yet — run `/channel news`';

    const leagueLines = LEAGUE_CODES.map((code) => {
      const overrideId = routeByLeague.get(code);
      if (overrideId) {
        return `• **${LEAGUE_LABELS[code]}:** <#${overrideId}> *(custom channel)*`;
      }
      if (settings?.defaultChannelId) {
        return `• **${LEAGUE_LABELS[code]}:** <#${settings.defaultChannelId}> *(default)*`;
      }
      return `• **${LEAGUE_LABELS[code]}:** Not configured`;
    });

    const embed = new EmbedBuilder()
      .setColor(NEUTRAL_EMBED_COLOR)
      .setTitle('Sport Reporter — Channel Routing')
      .addFields(
        { name: 'Default Channel', value: defaultText },
        { name: 'Health Alert Channel', value: healthText },
        { name: 'News Digest Channel', value: newsText },
        { name: 'League Routes', value: leagueLines.join('\n') }
      );

    await interaction.reply({ embeds: [embed] });
    return;
  }

  await interaction.reply({
    content: `Unknown subcommand: ${subcommand}`,
    flags: MessageFlags.Ephemeral,
  });
}
