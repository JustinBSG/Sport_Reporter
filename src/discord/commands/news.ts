import { EmbedBuilder, MessageFlags, SlashCommandBuilder } from 'discord.js';
import { LEAGUE_BRANDING } from '../../core/leagueBranding.js';
import type { AppLogger } from '../../core/logger.js';
import { LEAGUE_CODES, LEAGUE_LABELS, type LeagueCode } from '../../domain/types.js';
import { NEUTRAL_EMBED_COLOR } from '../onboarding.js';

export type NewsCheckKind = 'trades' | 'digest';

export interface NewsCheckLeagueOutcome {
  league: LeagueCode;
  trackedTeams: number;
  sent: boolean;
  channelId: string | null;
  itemCount: number;
  error?: string;
}

export type NewsCheckExecutor = (
  guildId: string,
  kind: NewsCheckKind,
  leagues: readonly LeagueCode[]
) => Promise<NewsCheckLeagueOutcome[]>;

export interface NewsCommandInteraction {
  guildId: string | null;
  user: { id: string; username: string };
  options: {
    getSubcommand(): string;
    getString(name: string, required?: boolean): string | null;
  };
  deferReply(options?: { flags?: MessageFlags.Ephemeral }): Promise<unknown>;
  reply(options: {
    content?: string;
    embeds?: EmbedBuilder[];
    flags?: MessageFlags.Ephemeral;
  }): Promise<unknown>;
  editReply(options: { content?: string; embeds?: EmbedBuilder[] }): Promise<unknown>;
}

export interface NewsCommandDeps {
  executeNewsCheck?: NewsCheckExecutor;
  logger: AppLogger;
}

const LEAGUE_CHOICES = LEAGUE_CODES.map((code) => ({
  name: LEAGUE_LABELS[code],
  value: code,
}));

const LEAGUE_CODE_SET = new Set<string>(LEAGUE_CODES);

function isLeagueCode(value: string): value is LeagueCode {
  return LEAGUE_CODE_SET.has(value);
}

export const newsCommandData = new SlashCommandBuilder()
  .setName('news')
  .setDescription('Manually trigger confirmed trade/signing watches or team news digests')
  .addSubcommand((sub) =>
    sub
      .setName('trades')
      .setDescription('Trigger confirmed trading, signing, transfer, and roster watch')
      .addStringOption((opt) =>
        opt
          .setName('league')
          .setDescription('Optional league filter (defaults to all leagues)')
          .addChoices(...LEAGUE_CHOICES)
          .setRequired(false)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('digest')
      .setDescription('Trigger team news digest check')
      .addStringOption((opt) =>
        opt
          .setName('league')
          .setDescription('Optional league filter (defaults to all leagues)')
          .addChoices(...LEAGUE_CHOICES)
          .setRequired(false)
      )
  );

export function buildNewsCheckSummaryEmbed(params: {
  kind: NewsCheckKind;
  requestedLeague: LeagueCode | null;
  actorName: string;
  outcomes: readonly NewsCheckLeagueOutcome[];
  durationMs: number;
}): EmbedBuilder {
  const { kind, requestedLeague, actorName, outcomes, durationMs } = params;
  const kindTitle =
    kind === 'trades'
      ? requestedLeague
        ? 'Confirmed Trades & Signings'
        : 'Confirmed Trades, Transfers & Roster Moves'
      : 'Team News Digest';
  const title = requestedLeague
    ? `[${LEAGUE_LABELS[requestedLeague]}] Manual Check — ${kindTitle}`
    : `Manual Check — ${kindTitle}`;
  const color = requestedLeague ? LEAGUE_BRANDING[requestedLeague].color : NEUTRAL_EMBED_COLOR;

  const lines: string[] = new Array<string>(outcomes.length);
  let sentLeagues = 0;
  let totalItems = 0;
  let failedLeagues = 0;
  for (let i = 0; i < outcomes.length; i += 1) {
    const outcome = outcomes[i]!;
    const label = LEAGUE_LABELS[outcome.league];
    if (outcome.error) {
      failedLeagues += 1;
      lines[i] = `❌ **${label}** — Failed: ${outcome.error.slice(0, 160)}`;
    } else if (outcome.sent) {
      sentLeagues += 1;
      totalItems += outcome.itemCount;
      lines[i] = `✅ **${label}** — Sent **${outcome.itemCount}** new item(s) to <#${outcome.channelId}>`;
    } else if (outcome.trackedTeams === 0) {
      lines[i] = `⏭️ **${label}** — Skipped (no tracked teams in this league)`;
    } else if (!outcome.channelId) {
      lines[i] = `⚠️ **${label}** — Skipped (no target news channel configured; run \`/channel news\`)`;
    } else {
      lines[i] = `ℹ️ **${label}** — Checked (${outcome.trackedTeams} tracked team(s)); no new items in report window`;
    }
  }

  const summaryParts = [
    `Triggered by **${actorName}**`,
    `Sent **${totalItems}** item(s) across **${sentLeagues}** league(s)`,
  ];
  if (failedLeagues > 0) {
    summaryParts.push(`**${failedLeagues}** failed`);
  }
  summaryParts.push(`${durationMs} ms`);

  return new EmbedBuilder()
    .setColor(color)
    .setTitle(title)
    .setDescription(summaryParts.join(' • '))
    .addFields({
      name: 'Results',
      value: (lines.length > 0 ? lines.join('\n') : 'No leagues checked.').slice(0, 1024),
    });
}

export async function handleNewsCommand(
  interaction: NewsCommandInteraction,
  deps: NewsCommandDeps
): Promise<void> {
  if (!interaction.guildId) {
    await interaction.reply({
      content: 'This command can only be used inside a Discord server.',
      flags: MessageFlags.Ephemeral,
    });
    return;
  }

  if (!deps.executeNewsCheck) {
    await interaction.reply({
      content: 'News check trigger is not available right now.',
      flags: MessageFlags.Ephemeral,
    });
    return;
  }

  const subcommand = interaction.options.getSubcommand();
  if (subcommand !== 'trades' && subcommand !== 'digest') {
    await interaction.reply({
      content: `Unsupported /news subcommand: ${subcommand}`,
      flags: MessageFlags.Ephemeral,
    });
    return;
  }
  const kind: NewsCheckKind = subcommand;

  const rawLeague = interaction.options.getString('league');
  let requestedLeague: LeagueCode | null = null;
  if (rawLeague !== null) {
    const normalized = rawLeague.trim().toLowerCase();
    if (!isLeagueCode(normalized)) {
      await interaction.reply({
        content: `Invalid league \`${rawLeague}\`. Choose one of: ${LEAGUE_CODES.join(', ')}.`,
        flags: MessageFlags.Ephemeral,
      });
      return;
    }
    requestedLeague = normalized;
  }

  await interaction.deferReply({ flags: MessageFlags.Ephemeral });

  const startedAt = Date.now();
  const targetLeagues = requestedLeague ? [requestedLeague] : LEAGUE_CODES;
  const outcomes = await deps.executeNewsCheck(interaction.guildId, kind, targetLeagues);
  const durationMs = Date.now() - startedAt;

  let sentLeagues = 0;
  let totalItems = 0;
  let failedCount = 0;
  for (const outcome of outcomes) {
    if (outcome.error) {
      failedCount += 1;
    } else if (outcome.sent) {
      sentLeagues += 1;
      totalItems += outcome.itemCount;
    }
  }

  deps.logger.info(
    {
      operation: 'manual_news_check',
      kind,
      league: requestedLeague ?? 'all',
      guildId: interaction.guildId,
      userId: interaction.user.id,
      actor: interaction.user.username,
      status:
        failedCount === 0
          ? 'ok'
          : failedCount === outcomes.length
            ? 'failed'
            : 'partial_failure',
      sentLeagues,
      totalItems,
      failedLeagues: failedCount,
      durationMs,
    },
    'Completed manual news check'
  );

  const embed = buildNewsCheckSummaryEmbed({
    kind,
    requestedLeague,
    actorName: interaction.user.username,
    outcomes,
    durationMs,
  });
  await interaction.editReply({ embeds: [embed] });
}
