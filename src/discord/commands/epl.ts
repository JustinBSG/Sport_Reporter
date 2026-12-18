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
  fetchEplStandings,
  type EplStandingRow,
  type EplStandingsResult,
} from '../../providers/espn/eplStandings.js';
import {
  fetchEplMatchSummary,
  type EplMatchSummary,
} from '../../providers/espn/eplSummary.js';
import {
  addUtcDays,
  createEspnEplProvider,
  fetchEspnScoreboardByDate,
  formatEspnDate,
} from '../../providers/espn/espnProvider.js';
import { fetchJson, type JsonFetcher } from '../../providers/http.js';
import { buildEplRevealPayload } from '../interactions/eplReveal.js';

const EPL_EMBED_COLOR = LEAGUE_BRANDING.epl.color;
const MAX_FIELD_LEN = 1024;
const LAST_GAME_LOOKBACK_DAYS = 14;
const LOOKBACK_BATCH_SIZE = 3;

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

export interface EplAutocompleteInteraction {
  options: {
    getFocused(required: true): { name: string; value: string };
  };
  respond(choices: Array<{ name: string; value: string }>): Promise<unknown>;
}

export interface EplCommandInteraction {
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

function resolveEplTeam(
  subRepo: SubscriptionRepository,
  rawQuery: string
): { externalTeamId: string; displayName: string } | null {
  const matches = subRepo.searchCatalog('epl', rawQuery, 5);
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

export async function findLatestCompletedEplMatch(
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

export async function handleEplAutocomplete(
  interaction: EplAutocompleteInteraction,
  subRepo: SubscriptionRepository
): Promise<void> {
  const focused = interaction.options.getFocused(true);
  if (focused.name !== 'team') {
    await interaction.respond([]);
    return;
  }

  const matches = subRepo.searchCatalog('epl', focused.value, 25);
  await interaction.respond(
    matches.map((team) => ({
      name: `${team.displayName} (${team.aliases[0] ?? team.externalTeamId})`.slice(0, 100),
      value: team.externalTeamId,
    }))
  );
}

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
    const rawTeam = interaction.options.getString('team', false);
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    let resolvedTeam: { externalTeamId: string; displayName: string } | null = null;
    if (rawTeam) {
      resolvedTeam = resolveEplTeam(deps.subRepo, rawTeam);
      if (!resolvedTeam) {
        await interaction.editReply({
          content: `Could not match EPL club "${rawTeam}". Use autocomplete or check team spelling.`,
        });
        return;
      }
    }

    const scheduleFetcher =
      deps.scheduleFetcher ??
      ((daysAhead: number) => createEspnEplProvider(fetcher, () => now).fetchSchedule(daysAhead));
    const allMatches = await scheduleFetcher(14);
    const upcoming = allMatches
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
      ? `${LEAGUE_BRANDING.epl.emoji} Upcoming Schedule — ${resolvedTeam.displayName}`
      : `${LEAGUE_BRANDING.epl.emoji} Upcoming EPL Schedule (Next 14 Days)`;
    const lines = upcoming.map(
      (m) =>
        `• **[${m.tournamentName}] ${m.homeName} vs ${m.awayName}** — ${formatDiscordTimestamp(m.scheduledStartUtc)}`
    );

    const embed = new EmbedBuilder()
      .setColor(EPL_EMBED_COLOR)
      .setAuthor({ name: LEAGUE_BRANDING.epl.authorText })
      .setTitle(title)
      .setDescription(
        lines.length > 0
          ? lines.join('\n')
          : 'No upcoming scheduled EPL matches found in the next 14 days.'
      )
      .setTimestamp(now);

    await interaction.editReply({ embeds: [embed] });
    return;
  }

  if (subcommand === 'last') {
    const rawTeam = interaction.options.getString('team', true);
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    const resolvedTeam = rawTeam ? resolveEplTeam(deps.subRepo, rawTeam) : null;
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

    const payload = buildEplRevealPayload(summary);
    await interaction.editReply(payload);
  }
}
