import {
  EmbedBuilder,
  MessageFlags,
  SlashCommandBuilder,
  type AttachmentBuilder,
} from 'discord.js';
import { LEAGUE_BRANDING } from '../../core/leagueBranding.js';
import type { AppLogger } from '../../core/logger.js';
import { formatDiscordTimestamp } from '../../core/spoilerFormatter.js';
import type { SubscriptionRepository } from '../../db/subscriptions.js';
import type { CanonicalMatch } from '../../domain/types.js';
import {
  addUtcDays,
  createEspnNbaProvider,
  fetchEspnScoreboardByDate,
  formatEspnDate,
} from '../../providers/espn/espnProvider.js';
import {
  fetchNbaStandings,
  type NbaStandingRow,
  type NbaStandingsResult,
} from '../../providers/espn/nbaStandings.js';
import { fetchNbaGameSummary, type NbaGameSummary } from '../../providers/espn/nbaSummary.js';
import { fetchJson, type JsonFetcher } from '../../providers/http.js';
import { buildNbaRevealPayload } from '../interactions/nbaReveal.js';

const NBA_EMBED_COLOR = LEAGUE_BRANDING.nba.color;
const MAX_FIELD_LEN = 1024;
const LAST_GAME_LOOKBACK_DAYS = 10;
const LOOKBACK_BATCH_SIZE = 3;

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

export interface NbaAutocompleteInteraction {
  options: {
    getFocused(required: true): { name: string; value: string };
  };
  respond(choices: Array<{ name: string; value: string }>): Promise<unknown>;
}

export interface NbaCommandInteraction {
  guildId: string | null;
  user: {
    id: string;
    username: string;
  };
  options: {
    getSubcommand(): string;
    getString(name: string, required?: boolean): string | null;
  };
  deferReply(options: { flags?: MessageFlags.Ephemeral }): Promise<unknown>;
  editReply(options: {
    content?: string;
    embeds?: EmbedBuilder[];
    files?: AttachmentBuilder[];
  }): Promise<unknown>;
}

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

function resolveNbaTeam(
  subRepo: SubscriptionRepository,
  rawQuery: string
): { externalTeamId: string; displayName: string } | null {
  const matches = subRepo.searchCatalog('nba', rawQuery, 5);
  if (matches.length === 0) {
    return null;
  }
  const normalized = rawQuery.trim().toLowerCase();
  const exact = matches.find(
    (m) =>
      m.externalTeamId.toLowerCase() === normalized ||
      m.displayName.toLowerCase() === normalized ||
      m.aliases.some((a) => a.toLowerCase() === normalized)
  );
  const picked = exact ?? matches[0]!;
  return { externalTeamId: picked.externalTeamId, displayName: picked.displayName };
}

export async function findLatestCompletedNbaMatch(
  teamId: string,
  now: Date,
  scoreboardDateFetcher: (dateKey: string) => Promise<CanonicalMatch[]>
): Promise<CanonicalMatch | null> {
  const dateKeys = Array.from({ length: LAST_GAME_LOOKBACK_DAYS + 1 }, (_v, idx) =>
    formatEspnDate(addUtcDays(now, -idx))
  );

  for (let i = 0; i < dateKeys.length; i += LOOKBACK_BATCH_SIZE) {
    const batch = dateKeys.slice(i, i + LOOKBACK_BATCH_SIZE);
    const batchResults = await Promise.all(batch.map((dateKey) => scoreboardDateFetcher(dateKey)));

    for (const matches of batchResults) {
      const matching = matches
        .filter(
          (m) => m.status === 'FINAL' && (m.homeTeamId === teamId || m.awayTeamId === teamId)
        )
        .sort((a, b) => Date.parse(b.scheduledStartUtc) - Date.parse(a.scheduledStartUtc));

      if (matching[0]) {
        return matching[0];
      }
    }
  }
  return null;
}

export async function handleNbaAutocomplete(
  interaction: NbaAutocompleteInteraction,
  subRepo: SubscriptionRepository
): Promise<void> {
  const focused = interaction.options.getFocused(true);
  if (focused.name !== 'team') {
    await interaction.respond([]);
    return;
  }

  const matches = subRepo.searchCatalog('nba', focused.value, 25);
  await interaction.respond(
    matches.map((team) => ({
      name: `${team.displayName} (${team.aliases[0] ?? team.externalTeamId})`.slice(0, 100),
      value: team.externalTeamId,
    }))
  );
}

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
    const rawTeam = interaction.options.getString('team', false);
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    let resolvedTeam: { externalTeamId: string; displayName: string } | null = null;
    if (rawTeam) {
      resolvedTeam = resolveNbaTeam(deps.subRepo, rawTeam);
      if (!resolvedTeam) {
        await interaction.editReply({
          content: `Could not match NBA team "${rawTeam}". Use autocomplete or check team spelling.`,
        });
        return;
      }
    }

    const scheduleFetcher =
      deps.scheduleFetcher ??
      ((daysAhead: number) => createEspnNbaProvider(fetcher, () => now).fetchSchedule(daysAhead));
    const allGames = await scheduleFetcher(7);
    const upcoming = allGames
      .filter((m) => m.status === 'SCHEDULED' || m.status === 'IN_PROGRESS')
      .filter((m) =>
        resolvedTeam
          ? m.homeTeamId === resolvedTeam.externalTeamId ||
            m.awayTeamId === resolvedTeam.externalTeamId
          : true
      )
      .sort((a, b) => Date.parse(a.scheduledStartUtc) - Date.parse(b.scheduledStartUtc))
      .slice(0, 10);

    const title = resolvedTeam
      ? `${LEAGUE_BRANDING.nba.emoji} Upcoming NBA Schedule — ${resolvedTeam.displayName}`
      : `${LEAGUE_BRANDING.nba.emoji} Upcoming NBA Schedule (Next 7 Days)`;
    const lines = upcoming.map(
      (m) => `• **${m.awayName} @ ${m.homeName}** — ${formatDiscordTimestamp(m.scheduledStartUtc)}`
    );

    const embed = new EmbedBuilder()
      .setColor(NBA_EMBED_COLOR)
      .setAuthor({ name: LEAGUE_BRANDING.nba.authorText })
      .setTitle(title)
      .setDescription(
        lines.length > 0
          ? lines.join('\n')
          : 'No upcoming scheduled NBA games found in the next 7 days.'
      )
      .setTimestamp(now);

    await interaction.editReply({ embeds: [embed] });
    return;
  }

  if (subcommand === 'last') {
    const rawTeam = interaction.options.getString('team', true);
    const playerFilter = interaction.options.getString('player', false)?.trim() || undefined;
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    const resolvedTeam = rawTeam ? resolveNbaTeam(deps.subRepo, rawTeam) : null;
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

    const payload = buildNbaRevealPayload(summary, playerFilter);
    await interaction.editReply(payload);
    return;
  }

  await interaction.deferReply({ flags: MessageFlags.Ephemeral });
  await interaction.editReply({ content: `Unknown /nba subcommand: ${subcommand}` });
}
