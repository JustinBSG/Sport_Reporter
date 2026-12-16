import {
  ActionRowBuilder,
  ButtonBuilder,
  ButtonStyle,
  EmbedBuilder,
  MessageFlags,
  SlashCommandBuilder,
} from 'discord.js';
import type { AppLogger } from '../../core/logger.js';
import type { SettingsRepository } from '../../db/repositories.js';
import type { SubscriptionRepository } from '../../db/subscriptions.js';
import { LEAGUE_CODES, LEAGUE_LABELS, type LeagueCode } from '../../domain/types.js';
import { NEUTRAL_EMBED_COLOR } from '../onboarding.js';

export const TEAM_REMOVE_CONFIRM_PREFIX = 'team_remove_confirm:';
export const TEAM_REMOVE_CANCEL_PREFIX = 'team_remove_cancel:';

const LEAGUE_CHOICES = LEAGUE_CODES.map((code) => ({
  name: LEAGUE_LABELS[code],
  value: code,
}));

export const teamCommandData = new SlashCommandBuilder()
  .setName('team')
  .setDescription('Follow, view, or unfollow sports and esports teams')
  .addSubcommand((sub) =>
    sub
      .setName('add')
      .setDescription('Follow a team for pre-game rosters and spoiler-safe results')
      .addStringOption((opt) =>
        opt
          .setName('league')
          .setDescription('Sport or esports league')
          .addChoices(...LEAGUE_CHOICES)
          .setRequired(true)
      )
      .addStringOption((opt) =>
        opt
          .setName('team')
          .setDescription('Search team name or abbreviation (e.g. Lakers, T1, BLG, G2, Arsenal)')
          .setAutocomplete(true)
          .setRequired(true)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('remove')
      .setDescription('Unfollow a team')
      .addStringOption((opt) =>
        opt
          .setName('league')
          .setDescription('Sport or esports league')
          .addChoices(...LEAGUE_CHOICES)
          .setRequired(true)
      )
      .addStringOption((opt) =>
        opt
          .setName('team')
          .setDescription('Select a currently followed team')
          .setAutocomplete(true)
          .setRequired(true)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('list')
      .setDescription('List all currently followed teams and their update channels')
      .addStringOption((opt) =>
        opt
          .setName('league')
          .setDescription('Optional: show only one league')
          .addChoices(...LEAGUE_CHOICES)
          .setRequired(false)
      )
  );

export interface TeamAutocompleteInteraction {
  guildId: string | null;
  options: {
    getSubcommand(): string;
    getString(name: string, required?: boolean): string | null;
    getFocused(): string;
  };
  respond(choices: Array<{ name: string; value: string }>): Promise<unknown>;
}

export interface TeamCommandInteraction {
  guildId: string | null;
  user: {
    id: string;
    username: string;
  };
  member?: {
    displayName?: string;
  } | null;
  options: {
    getSubcommand(): string;
    getString(name: string, required?: boolean): string | null;
  };
  reply(options: {
    content?: string;
    embeds?: EmbedBuilder[];
    components?: Array<ActionRowBuilder<ButtonBuilder>>;
    flags?: MessageFlags.Ephemeral;
  }): Promise<unknown>;
}

export interface TeamButtonInteraction {
  guildId: string | null;
  customId: string;
  user: {
    id: string;
    username: string;
  };
  member?: {
    displayName?: string;
  } | null;
  update(options: {
    content: string;
    components: Array<ActionRowBuilder<ButtonBuilder>>;
  }): Promise<unknown>;
  reply(options: {
    content: string;
    flags?: MessageFlags.Ephemeral;
  }): Promise<unknown>;
  followUp(options: {
    content: string;
    flags?: MessageFlags.Ephemeral;
  }): Promise<unknown>;
}

function isLeagueCode(value: string): value is LeagueCode {
  return (LEAGUE_CODES as readonly string[]).includes(value);
}

function getActorDisplayName(interaction: {
  user: { username: string };
  member?: { displayName?: string } | null;
}): string {
  const displayName = interaction.member?.displayName?.trim();
  return displayName && displayName.length > 0 ? displayName : interaction.user.username;
}

export function buildRemoveConfirmId(
  leagueCode: LeagueCode,
  externalTeamId: string,
  requesterId: string
): string {
  return `${TEAM_REMOVE_CONFIRM_PREFIX}${leagueCode}:${externalTeamId}:${requesterId}`;
}

export function buildRemoveCancelId(requesterId: string): string {
  return `${TEAM_REMOVE_CANCEL_PREFIX}${requesterId}`;
}

export async function handleTeamAutocomplete(
  interaction: TeamAutocompleteInteraction,
  subRepo: SubscriptionRepository
): Promise<void> {
  if (!interaction.guildId) {
    await interaction.respond([]);
    return;
  }

  const subcommand = interaction.options.getSubcommand();
  const leagueRaw = interaction.options.getString('league', false);
  if (!leagueRaw || !isLeagueCode(leagueRaw)) {
    await interaction.respond([]);
    return;
  }

  const query = interaction.options.getFocused();

  if (subcommand === 'add') {
    const matches = subRepo.searchCatalog(leagueRaw, query, 25);
    await interaction.respond(
      matches.map((entry) => ({
        name: entry.displayName,
        value: entry.externalTeamId,
      }))
    );
    return;
  }

  if (subcommand === 'remove') {
    const matches = subRepo.searchSubscriptions(interaction.guildId, leagueRaw, query, 25);
    await interaction.respond(
      matches.map((sub) => ({
        name: sub.canonicalName,
        value: sub.externalTeamId,
      }))
    );
    return;
  }

  await interaction.respond([]);
}

export async function handleTeamCommand(
  interaction: TeamCommandInteraction,
  subRepo: SubscriptionRepository,
  settingsRepo: SettingsRepository,
  logger: AppLogger
): Promise<void> {
  if (!interaction.guildId) {
    await interaction.reply({
      content: 'This command can only be used inside a Discord server.',
      flags: MessageFlags.Ephemeral,
    });
    return;
  }

  const guildId = interaction.guildId;
  const subcommand = interaction.options.getSubcommand();
  const actorName = getActorDisplayName(interaction);

  if (subcommand === 'add') {
    const leagueRaw = interaction.options.getString('league', true);
    const teamInput = interaction.options.getString('team', true);

    if (!leagueRaw || !isLeagueCode(leagueRaw) || !teamInput) {
      await interaction.reply({
        content: 'Please choose a supported league and team.',
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    const team = subRepo.findCatalogTeamByQuery(leagueRaw, teamInput);
    if (!team) {
      await interaction.reply({
        content: `Could not find a team matching "${teamInput}" in **${LEAGUE_LABELS[leagueRaw]}**. Pick a team from the autocomplete suggestions.`,
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    const { created, subscription } = subRepo.addSubscription({
      guildId,
      leagueCode: leagueRaw,
      externalTeamId: team.externalTeamId,
      canonicalName: team.displayName,
      addedById: interaction.user.id,
      addedByName: actorName,
    });

    if (!created) {
      await interaction.reply({
        content: `**${team.displayName}** (${LEAGUE_LABELS[leagueRaw]}) is already followed (added by **${subscription.addedByName}**).`,
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    settingsRepo.recordAudit(
      guildId,
      interaction.user.id,
      actorName,
      'team_add',
      `${LEAGUE_LABELS[leagueRaw]}: ${team.displayName} (${team.externalTeamId})`
    );
    logger.info(
      { guildId, league: leagueRaw, teamId: team.externalTeamId, team: team.displayName, actor: actorName },
      'Added team subscription'
    );

    await interaction.reply({
      content: `**${actorName}** added **${team.displayName}** (${LEAGUE_LABELS[leagueRaw]}).`,
    });
    return;
  }

  if (subcommand === 'remove') {
    const leagueRaw = interaction.options.getString('league', true);
    const teamInput = interaction.options.getString('team', true);

    if (!leagueRaw || !isLeagueCode(leagueRaw) || !teamInput) {
      await interaction.reply({
        content: 'Please choose a supported league and team.',
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    const existing = subRepo.findSubscriptionByQuery(guildId, leagueRaw, teamInput);
    if (!existing) {
      await interaction.reply({
        content: `No followed team matching "${teamInput}" was found in **${LEAGUE_LABELS[leagueRaw]}**.`,
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    if (existing.addedById !== interaction.user.id) {
      const row = new ActionRowBuilder<ButtonBuilder>().addComponents(
        new ButtonBuilder()
          .setCustomId(buildRemoveConfirmId(leagueRaw, existing.externalTeamId, interaction.user.id))
          .setLabel('Confirm Remove')
          .setStyle(ButtonStyle.Danger),
        new ButtonBuilder()
          .setCustomId(buildRemoveCancelId(interaction.user.id))
          .setLabel('Cancel')
          .setStyle(ButtonStyle.Secondary)
      );

      await interaction.reply({
        content: `**${existing.canonicalName}** (${LEAGUE_LABELS[leagueRaw]}) was added by **${existing.addedByName}**. Are you sure you want to remove it?`,
        components: [row],
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    subRepo.removeSubscription(guildId, leagueRaw, existing.externalTeamId);
    settingsRepo.recordAudit(
      guildId,
      interaction.user.id,
      actorName,
      'team_remove',
      `${LEAGUE_LABELS[leagueRaw]}: ${existing.canonicalName} (${existing.externalTeamId})`
    );
    logger.info(
      { guildId, league: leagueRaw, teamId: existing.externalTeamId, team: existing.canonicalName, actor: actorName },
      'Removed team subscription'
    );

    await interaction.reply({
      content: `**${actorName}** removed **${existing.canonicalName}** (${LEAGUE_LABELS[leagueRaw]}).`,
    });
    return;
  }

  if (subcommand === 'list') {
    const leagueRaw = interaction.options.getString('league', false);
    if (leagueRaw !== null && !isLeagueCode(leagueRaw)) {
      await interaction.reply({
        content: 'Unsupported league filter.',
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    const filterLeague = leagueRaw ?? undefined;
    const subs = subRepo.listSubscriptions(guildId, filterLeague);

    const embed = new EmbedBuilder()
      .setColor(NEUTRAL_EMBED_COLOR)
      .setTitle('Sport Reporter — Followed Teams');

    if (subs.length === 0) {
      embed.setDescription(
        filterLeague
          ? `No teams followed in **${LEAGUE_LABELS[filterLeague]}** yet. Use \`/team add\` to follow one.`
          : 'No teams are followed yet. Use `/team add` to start tracking teams.'
      );
      await interaction.reply({ embeds: [embed] });
      return;
    }

    const targetLeagues = filterLeague ? [filterLeague] : LEAGUE_CODES;
    for (const code of targetLeagues) {
      const leagueSubs = subs.filter((s) => s.leagueCode === code);
      if (leagueSubs.length === 0) {
        continue;
      }

      const channelId = settingsRepo.resolveChannelForLeague(guildId, code);
      const channelLabel = channelId ? `<#${channelId}>` : 'Not configured (`/channel set`)';
      const lines = leagueSubs.map(
        (sub) => `• **${sub.canonicalName}** *(added by ${sub.addedByName})*`
      );

      embed.addFields({
        name: `${LEAGUE_LABELS[code]} (${leagueSubs.length})`,
        value: `Updates: ${channelLabel}\n${lines.join('\n')}`,
      });
    }

    await interaction.reply({ embeds: [embed] });
    return;
  }

  await interaction.reply({
    content: `Unknown subcommand: ${subcommand}`,
    flags: MessageFlags.Ephemeral,
  });
}

export async function handleTeamButton(
  interaction: TeamButtonInteraction,
  subRepo: SubscriptionRepository,
  settingsRepo: SettingsRepository,
  logger: AppLogger
): Promise<void> {
  if (!interaction.guildId) {
    await interaction.reply({
      content: 'This action can only be used inside a Discord server.',
      flags: MessageFlags.Ephemeral,
    });
    return;
  }

  if (interaction.customId.startsWith(TEAM_REMOVE_CANCEL_PREFIX)) {
    const requesterId = interaction.customId.slice(TEAM_REMOVE_CANCEL_PREFIX.length);
    if (interaction.user.id !== requesterId) {
      await interaction.reply({
        content: 'Only the person who ran `/team remove` can cancel this action.',
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    await interaction.update({
      content: 'Cancelled — no teams were removed.',
      components: [],
    });
    return;
  }

  if (interaction.customId.startsWith(TEAM_REMOVE_CONFIRM_PREFIX)) {
    const payload = interaction.customId.slice(TEAM_REMOVE_CONFIRM_PREFIX.length);
    const parts = payload.split(':');
    const leagueRaw = parts[0];
    const teamId = parts[1];
    const requesterId = parts[2];

    if (!leagueRaw || !isLeagueCode(leagueRaw) || !teamId || !requesterId) {
      await interaction.reply({
        content: 'Invalid confirmation action.',
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    if (interaction.user.id !== requesterId) {
      await interaction.reply({
        content: 'Only the person who ran `/team remove` can confirm this removal.',
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    const removed = subRepo.removeSubscription(interaction.guildId, leagueRaw, teamId);
    if (!removed) {
      await interaction.update({
        content: 'That team was already removed.',
        components: [],
      });
      return;
    }

    const actorName = getActorDisplayName(interaction);
    settingsRepo.recordAudit(
      interaction.guildId,
      interaction.user.id,
      actorName,
      'team_remove',
      `${LEAGUE_LABELS[leagueRaw]}: ${removed.canonicalName} (${removed.externalTeamId}) [originally added by ${removed.addedByName}]`
    );
    logger.info(
      {
        guildId: interaction.guildId,
        league: leagueRaw,
        teamId: removed.externalTeamId,
        team: removed.canonicalName,
        actor: actorName,
      },
      'Removed cross-user team subscription after confirmation'
    );

    await interaction.update({
      content: `Confirmed removal of **${removed.canonicalName}** (${LEAGUE_LABELS[leagueRaw]}).`,
      components: [],
    });

    await interaction.followUp({
      content: `**${actorName}** removed **${removed.canonicalName}** (${LEAGUE_LABELS[leagueRaw]}) *(originally added by ${removed.addedByName})*.`,
    });
  }
}
