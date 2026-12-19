import { EmbedBuilder, MessageFlags, SlashCommandBuilder } from 'discord.js';
import { LEAGUE_BRANDING } from '../../core/leagueBranding.js';
import type { AppLogger } from '../../core/logger.js';
import type { SubscriptionRepository } from '../../db/subscriptions.js';
import type { CanonicalMatch } from '../../domain/types.js';
import {
  createEspnNbaProvider,
  fetchEspnScoreboardByDate,
} from '../../providers/espn/espnProvider.js';
import {
  fetchNbaStandings,
  type NbaStandingRow,
  type NbaStandingsResult,
} from '../../providers/espn/nbaStandings.js';
import { fetchNbaGameSummary, type NbaGameSummary } from '../../providers/espn/nbaSummary.js';
import { fetchJson, type JsonFetcher } from '../../providers/http.js';
import { buildNbaRevealPayload } from '../interactions/nbaReveal.js';
import {
  latestCompletedMatch,
  showSchedule,
  teamAutocomplete,
  type SportAutocompleteInteraction,
  type SportCommandInteraction,
} from './sport.js';

const NBA_EMBED_COLOR = LEAGUE_BRANDING.nba.color;
const MAX_FIELD_LEN = 1024;
const LAST_GAME_LOOKBACK_DAYS = 10;

export const nbaCommandData = new SlashCommandBuilder()
  .setName('nba')
  .setDescription('On-demand NBA standings, upcoming schedule, and box score / graph breakdowns')
  .addSubcommand((sub) =>
    sub
      .setName('standings')
      .setDescription('View current NBA conference standings')
      .addStringOption((opt) =>
        opt
          .setName('conference')
          .setDescription('Conference filter (default: both conferences)')
          .addChoices(
            { name: 'Both Conferences', value: 'all' },
            { name: 'Eastern Conference', value: 'east' },
            { name: 'Western Conference', value: 'west' }
          )
          .setRequired(false)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('schedule')
      .setDescription('View upcoming NBA games (spoiler-free)')
      .addStringOption((opt) =>
        opt
          .setName('team')
          .setDescription('Optional NBA team filter')
          .setAutocomplete(true)
          .setRequired(false)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('last')
      .setDescription('View ephemeral Box Score & 3 PNG graphs for a team’s latest final game')
      .addStringOption((opt) =>
        opt
          .setName('team')
          .setDescription('NBA team name or abbreviation')
          .setAutocomplete(true)
          .setRequired(true)
      )
      .addStringOption((opt) =>
        opt
          .setName('player')
          .setDescription('Optional player name filter for shot chart & highlight row')
          .setRequired(false)
      )
  );

export type NbaAutocompleteInteraction = SportAutocompleteInteraction;
export type NbaCommandInteraction = SportCommandInteraction;

export interface NbaCommandDeps {
  subRepo: SubscriptionRepository;
  logger: AppLogger;
  fetcher?: JsonFetcher;
  nowProvider?: () => Date;
  standingsFetcher?: () => Promise<NbaStandingsResult>;
  scheduleFetcher?: (daysAhead: number) => Promise<CanonicalMatch[]>;
  scoreboardDateFetcher?: (dateKey: string) => Promise<CanonicalMatch[]>;
  summaryFetcher?: (eventId: string) => Promise<NbaGameSummary>;
}

function formatConferenceTable(rows: NbaStandingRow[]): string {
  const header = '#   Team W-L    WIN%    GB  STK  L10';
  const body = rows.slice(0, 15).map((r) => {
    const seed = String(r.seed).padStart(2, ' ');
    const abbr = r.abbreviation.padEnd(4, ' ');
    const wl = `${r.wins}-${r.losses}`.padEnd(6, ' ');
    const winPct = r.winPct.padEnd(5, ' ');
    const gb = r.gamesBehind.padStart(4, ' ');
    const stk = r.streak.padEnd(3, ' ');
    return `${seed}. ${abbr} ${wl} ${winPct} ${gb}  ${stk}  ${r.lastTen}`;
  });
  const block = `\`\`\`\n${header}\n${body.join('\n')}\n\`\`\``;
  return block.length <= MAX_FIELD_LEN ? block : `${block.slice(0, MAX_FIELD_LEN - 4)}\n\`\`\``;
}

export const findLatestCompletedNbaMatch = latestCompletedMatch(LAST_GAME_LOOKBACK_DAYS);
export const handleNbaAutocomplete = teamAutocomplete('nba');

export async function handleNbaCommand(
  interaction: NbaCommandInteraction,
  deps: NbaCommandDeps
): Promise<void> {
  const subcommand = interaction.options.getSubcommand();
  const fetcher = deps.fetcher ?? fetchJson;
  const now = (deps.nowProvider ?? (() => new Date()))();

  if (subcommand === 'standings') {
    const conference = interaction.options.getString('conference', false) ?? 'all';
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    const standings = await (deps.standingsFetcher ?? (() => fetchNbaStandings(fetcher)))();
    const embed = new EmbedBuilder()
      .setColor(NBA_EMBED_COLOR)
      .setAuthor({ name: LEAGUE_BRANDING.nba.authorText })
      .setTitle(`${LEAGUE_BRANDING.nba.emoji} NBA Conference Standings`)
      .setTimestamp(now);

    if (conference === 'east' || conference === 'all') {
      embed.addFields({
        name: 'Eastern Conference',
        value:
          standings.east.length > 0
            ? formatConferenceTable(standings.east)
            : 'No standings data available.',
      });
    }
    if (conference === 'west' || conference === 'all') {
      embed.addFields({
        name: 'Western Conference',
        value:
          standings.west.length > 0
            ? formatConferenceTable(standings.west)
            : 'No standings data available.',
      });
    }

    await interaction.editReply({ embeds: [embed] });
    return;
  }

  if (subcommand === 'schedule') {
    return showSchedule('nba', interaction, deps.subRepo, now, () =>
      deps.scheduleFetcher?.(7) ?? createEspnNbaProvider(fetcher, () => now).fetchSchedule(7)
    );
  }

  if (subcommand === 'last') {
    const rawTeam = interaction.options.getString('team', true);
    const playerFilter = interaction.options.getString('player', false)?.trim() || undefined;
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    const resolvedTeam = rawTeam ? deps.subRepo.searchCatalog('nba', rawTeam, 1)[0] : null;
    if (!resolvedTeam) {
      await interaction.editReply({
        content: `Could not match NBA team "${rawTeam ?? ''}". Pick a team from the NBA autocomplete list.`,
      });
      return;
    }

    const scoreboardDateFetcher =
      deps.scoreboardDateFetcher ??
      ((dateKey: string) => fetchEspnScoreboardByDate('nba', dateKey, fetcher));

    const lastMatch = await findLatestCompletedNbaMatch(
      resolvedTeam.externalTeamId,
      now,
      scoreboardDateFetcher
    );
    if (!lastMatch) {
      await interaction.editReply({
        content: `No completed NBA game found for **${resolvedTeam.displayName}** in the last ${LAST_GAME_LOOKBACK_DAYS} days.`,
      });
      return;
    }

    const summary = await (
      deps.summaryFetcher ?? ((eventId: string) => fetchNbaGameSummary(eventId, fetcher))
    )(lastMatch.externalMatchId);

    const payload = await buildNbaRevealPayload(summary, playerFilter);
    await interaction.editReply(payload);
    return;
  }

  await interaction.deferReply({ flags: MessageFlags.Ephemeral });
  await interaction.editReply({ content: `Unknown /nba subcommand: ${subcommand}` });
}
