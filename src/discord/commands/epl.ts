import { EmbedBuilder, MessageFlags, SlashCommandBuilder } from 'discord.js';
import { LEAGUE_BRANDING } from '../../core/leagueBranding.js';
import type { AppLogger } from '../../core/logger.js';
import type { SubscriptionRepository } from '../../db/subscriptions.js';
import type { CanonicalMatch } from '../../domain/types.js';
import {
  fetchEplStandings,
  type EplStandingRow,
  type EplStandingsResult,
} from '../../providers/espn/eplStandings.js';
import {
  fetchEplMatchSummary,
  type EplMatchSummary,
} from '../../providers/espn/eplSummary.js';
import {
  createEspnEplProvider,
  fetchEspnScoreboardByDate,
} from '../../providers/espn/espnProvider.js';
import { fetchJson, type JsonFetcher } from '../../providers/http.js';
import { buildEplRevealPayload } from '../interactions/eplReveal.js';
import {
  latestCompletedMatch,
  showSchedule,
  teamAutocomplete,
  type SportAutocompleteInteraction,
  type SportCommandInteraction,
} from './sport.js';

const EPL_EMBED_COLOR = LEAGUE_BRANDING.epl.color;
const MAX_FIELD_LEN = 1024;
const LAST_GAME_LOOKBACK_DAYS = 14;

export const eplCommandData = new SlashCommandBuilder()
  .setName('epl')
  .setDescription('On-demand English Premier League table, upcoming schedule, and match stats/graphs')
  .addSubcommand((sub) =>
    sub.setName('standings').setDescription('View the current 20-team English Premier League table')
  )
  .addSubcommand((sub) =>
    sub
      .setName('schedule')
      .setDescription('View upcoming EPL matches (spoiler-free)')
      .addStringOption((opt) =>
        opt
          .setName('team')
          .setDescription('Optional EPL club filter')
          .setAutocomplete(true)
          .setRequired(false)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('last')
      .setDescription('View ephemeral match breakdown & 2 Premier League PNG graphics for a club’s latest match')
      .addStringOption((opt) =>
        opt
          .setName('team')
          .setDescription('EPL club name or abbreviation')
          .setAutocomplete(true)
          .setRequired(true)
      )
  );

export type EplAutocompleteInteraction = SportAutocompleteInteraction;
export type EplCommandInteraction = SportCommandInteraction;

export interface EplCommandDeps {
  subRepo: SubscriptionRepository;
  logger: AppLogger;
  fetcher?: JsonFetcher;
  nowProvider?: () => Date;
  standingsFetcher?: () => Promise<EplStandingsResult>;
  scheduleFetcher?: (daysAhead: number) => Promise<CanonicalMatch[]>;
  scoreboardDateFetcher?: (dateKey: string) => Promise<CanonicalMatch[]>;
  summaryFetcher?: (eventId: string, competitionSlug?: string) => Promise<EplMatchSummary>;
}

function padRight(text: string, width: number): string {
  return text.length >= width ? text.slice(0, width) : text.padEnd(width, ' ');
}

function padLeft(text: string, width: number): string {
  return text.length >= width ? text.slice(0, width) : text.padStart(width, ' ');
}

function formatTableSlice(rows: readonly EplStandingRow[]): string {
  const header = '#   Club           P  W-D-L     GD  PTS';
  const body = rows.map((r) => {
    const rank = padLeft(String(r.rank), 2);
    const club = padRight(r.teamName, 14);
    const played = padLeft(String(r.played), 2);
    const wdl = padRight(`${r.wins}-${r.draws}-${r.losses}`, 8);
    const gd = padLeft(r.goalDiff, 4);
    const pts = padLeft(String(r.points), 3);
    return `${rank}. ${club} ${played}  ${wdl} ${gd}  ${pts}`;
  });
  const block = `\`\`\`\n${header}\n${body.join('\n')}\n\`\`\``;
  return block.length <= MAX_FIELD_LEN ? block : `${block.slice(0, MAX_FIELD_LEN - 4)}\n\`\`\``;
}

export const findLatestCompletedEplMatch = latestCompletedMatch(LAST_GAME_LOOKBACK_DAYS);
export const handleEplAutocomplete = teamAutocomplete('epl');

export async function handleEplCommand(
  interaction: EplCommandInteraction,
  deps: EplCommandDeps
): Promise<void> {
  const subcommand = interaction.options.getSubcommand();
  const fetcher = deps.fetcher ?? fetchJson;
  const now = (deps.nowProvider ?? (() => new Date()))();

  if (subcommand === 'standings') {
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    const standings = await (deps.standingsFetcher ?? (() => fetchEplStandings(fetcher)))();
    const embed = new EmbedBuilder()
      .setColor(EPL_EMBED_COLOR)
      .setAuthor({ name: LEAGUE_BRANDING.epl.authorText })
      .setTitle(`${LEAGUE_BRANDING.epl.emoji} ${standings.leagueName} Standings`)
      .setDescription(standings.seasonLabel)
      .setTimestamp(now);

    if (standings.rows.length === 0) {
      embed.addFields({ name: 'Table', value: 'No standings data currently available.' });
    } else {
      const topHalf = standings.rows.slice(0, 10);
      const bottomHalf = standings.rows.slice(10, 20);
      embed.addFields({
        name: 'Positions 1–10',
        value: formatTableSlice(topHalf),
      });
      if (bottomHalf.length > 0) {
        embed.addFields({
          name: 'Positions 11–20',
          value: formatTableSlice(bottomHalf),
        });
      }
    }

    await interaction.editReply({ embeds: [embed] });
    return;
  }

  if (subcommand === 'schedule') {
    return showSchedule('epl', interaction, deps.subRepo, now, () =>
      deps.scheduleFetcher?.(14) ?? createEspnEplProvider(fetcher, () => now).fetchSchedule(14)
    );
  }

  if (subcommand === 'last') {
    const rawTeam = interaction.options.getString('team', true);
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    const resolvedTeam = rawTeam ? deps.subRepo.searchCatalog('epl', rawTeam, 1)[0] : null;
    if (!resolvedTeam) {
      await interaction.editReply({
        content: `Could not match EPL club "${rawTeam ?? ''}". Pick a club from the EPL autocomplete list.`,
      });
      return;
    }

    const scoreboardDateFetcher =
      deps.scoreboardDateFetcher ??
      ((dateKey: string) => fetchEspnScoreboardByDate('epl', dateKey, fetcher));

    const lastMatch = await findLatestCompletedEplMatch(
      resolvedTeam.externalTeamId,
      now,
      scoreboardDateFetcher
    );
    if (!lastMatch) {
      await interaction.editReply({
        content: `No completed EPL match found for **${resolvedTeam.displayName}** in the last ${LAST_GAME_LOOKBACK_DAYS} days.`,
      });
      return;
    }

    const summary = await (
      deps.summaryFetcher ??
      ((eventId: string) => fetchEplMatchSummary(eventId, { fetcher }))
    )(lastMatch.externalMatchId);

    const payload = await buildEplRevealPayload(summary);
    await interaction.editReply(payload);
  }
}
