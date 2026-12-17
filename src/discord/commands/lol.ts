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
  createEmptyLolChartAssets,
  loadLolChartAssets,
  type LolChartAssetBundle,
} from '../../providers/lol/lolAssets.js';
import {
  fetchLolSeriesSummary,
  type FetchLolSeriesOptions,
  type LolSeriesSummary,
} from '../../providers/lol/lolSeriesSummary.js';
import {
  fetchLolStandings,
  type LolStandingsLeagueSlug,
  type LolStandingsResult,
} from '../../providers/lol/lolStandings.js';
import { createLolRiotProvider } from '../../providers/lol/riotProvider.js';
import { fetchJson, type JsonFetcher } from '../../providers/http.js';
import { buildLolRevealPayload } from '../interactions/lolReveal.js';

const LOL_EMBED_COLOR = LEAGUE_BRANDING.lol.color;
const MAX_FIELD_LEN = 1024;

export const lolCommandData = new SlashCommandBuilder()
  .setName('lol')
  .setDescription('On-demand LoL Esports standings, upcoming schedule, and per-game/MVP graphs')
  .addSubcommand((sub) =>
    sub
      .setName('standings')
      .setDescription('View current LoL regional split standings')
      .addStringOption((opt) =>
        opt
          .setName('league')
          .setDescription('LoL league region (default: LCK)')
          .addChoices(
            { name: 'LCK (Korea)', value: 'lck' },
            { name: 'LPL (China)', value: 'lpl' },
            { name: 'LEC (EMEA)', value: 'lec' },
            { name: 'LCS (North America)', value: 'lcs' }
          )
          .setRequired(false)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('schedule')
      .setDescription('View upcoming LoL Esports matches (spoiler-free)')
      .addStringOption((opt) =>
        opt
          .setName('team')
          .setDescription('Optional LoL team filter')
          .setAutocomplete(true)
          .setRequired(false)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('last')
      .setDescription('View ephemeral per-game data graphics & Series MVP for a team’s latest final series')
      .addStringOption((opt) =>
        opt
          .setName('team')
          .setDescription('LoL team name or abbreviation')
          .setAutocomplete(true)
          .setRequired(true)
      )
      .addIntegerOption((opt) =>
        opt
          .setName('game')
          .setDescription('Optional map number (1-5) to view only that game graphic')
          .setMinValue(1)
          .setMaxValue(5)
          .setRequired(false)
      )
  );

export interface LolAutocompleteInteraction {
  options: {
    getFocused(required: true): { name: string; value: string };
  };
  respond(choices: Array<{ name: string; value: string }>): Promise<unknown>;
}

export interface LolCommandInteraction {
  guildId: string | null;
  user: {
    id: string;
    username: string;
  };
  options: {
    getSubcommand(): string;
    getString(name: string, required?: boolean): string | null;
    getInteger(name: string, required?: boolean): number | null;
  };
  deferReply(options: { flags?: MessageFlags.Ephemeral }): Promise<unknown>;
  editReply(options: {
    content?: string;
    embeds?: EmbedBuilder[];
    files?: AttachmentBuilder[];
  }): Promise<unknown>;
}

export interface LolCommandDeps {
  subRepo: SubscriptionRepository;
  logger: AppLogger;
  riotApiKey?: string;
  fetcher?: JsonFetcher;
  nowProvider?: () => Date;
  standingsFetcher?: (leagueSlug: LolStandingsLeagueSlug) => Promise<LolStandingsResult>;
  scheduleFetcher?: () => Promise<CanonicalMatch[]>;
  seriesSummaryFetcher?: (opts: FetchLolSeriesOptions) => Promise<LolSeriesSummary>;
  assetsLoader?: (
    series: LolSeriesSummary,
    opts: { gameNumber?: number; includeMvp?: boolean }
  ) => Promise<LolChartAssetBundle>;
}

function formatStandingsTable(rows: LolStandingsResult['rows']): string {
  const header = '#   Team  Name                  W-L    WIN%';
  const body = rows.slice(0, 16).map((r) => {
    const rank = String(r.rank).padStart(2, ' ');
    const code = r.teamCode.padEnd(5, ' ');
    const name = r.teamName.slice(0, 20).padEnd(20, ' ');
    const wl = `${r.wins}-${r.losses}`.padEnd(6, ' ');
    return `${rank}. ${code} ${name}  ${wl} ${r.winPct}`;
  });
  const block = `\`\`\`\n${header}\n${body.join('\n')}\n\`\`\``;
  return block.length <= MAX_FIELD_LEN ? block : `${block.slice(0, MAX_FIELD_LEN - 4)}\n\`\`\``;
}

function resolveLolTeam(
  subRepo: SubscriptionRepository,
  rawQuery: string
): { externalTeamId: string; displayName: string } | null {
  const matches = subRepo.searchCatalog('lol', rawQuery, 5);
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

export async function handleLolAutocomplete(
  interaction: LolAutocompleteInteraction,
  subRepo: SubscriptionRepository
): Promise<void> {
  const focused = interaction.options.getFocused(true);
  if (focused.name !== 'team') {
    await interaction.respond([]);
    return;
  }

  const matches = subRepo.searchCatalog('lol', focused.value, 25);
  await interaction.respond(
    matches.map((team) => ({
      name: `${team.displayName} (${team.aliases[0] ?? team.externalTeamId})`.slice(0, 100),
      value: team.externalTeamId,
    }))
  );
}

export async function handleLolCommand(
  interaction: LolCommandInteraction,
  deps: LolCommandDeps
): Promise<void> {
  const subcommand = interaction.options.getSubcommand();
  const fetcher = deps.fetcher ?? fetchJson;
  const now = (deps.nowProvider ?? (() => new Date()))();

  if (subcommand === 'standings') {
    const leagueSlug = (interaction.options.getString('league', false) ??
      'lck') as LolStandingsLeagueSlug;
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    const standings = await (
      deps.standingsFetcher ??
      ((slug: LolStandingsLeagueSlug) =>
        fetchLolStandings(slug, { apiKey: deps.riotApiKey, fetcher }))
    )(leagueSlug);

    const embed = new EmbedBuilder()
      .setColor(LOL_EMBED_COLOR)
      .setAuthor({ name: LEAGUE_BRANDING.lol.authorText })
      .setTitle(`${LEAGUE_BRANDING.lol.emoji} ${standings.leagueName} Standings`)
      .setDescription(`Split: \`${standings.tournamentSlug}\``)
      .addFields({
        name: 'Rankings',
        value:
          standings.rows.length > 0
            ? formatStandingsTable(standings.rows)
            : 'No standings data currently available for this split.',
      })
      .setTimestamp(now);

    await interaction.editReply({ embeds: [embed] });
    return;
  }

  if (subcommand === 'schedule') {
    const rawTeam = interaction.options.getString('team', false);
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    let resolvedTeam: { externalTeamId: string; displayName: string } | null = null;
    if (rawTeam) {
      resolvedTeam = resolveLolTeam(deps.subRepo, rawTeam);
      if (!resolvedTeam) {
        await interaction.editReply({
          content: `Could not match LoL team "${rawTeam}". Use autocomplete or check team spelling.`,
        });
        return;
      }
    }

    const scheduleFetcher =
      deps.scheduleFetcher ??
      (() => createLolRiotProvider({ apiKey: deps.riotApiKey, fetcher, nowProvider: () => now }).fetchSchedule(14));
    const allMatches = await scheduleFetcher();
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
      ? `${LEAGUE_BRANDING.lol.emoji} Upcoming LoL Schedule — ${resolvedTeam.displayName}`
      : `${LEAGUE_BRANDING.lol.emoji} Upcoming LoL Esports Schedule`;
    const lines = upcoming.map(
      (m) => `• **[${m.tournamentName}] ${m.homeName} vs ${m.awayName}** — ${formatDiscordTimestamp(m.scheduledStartUtc)}`
    );

    const embed = new EmbedBuilder()
      .setColor(LOL_EMBED_COLOR)
      .setAuthor({ name: LEAGUE_BRANDING.lol.authorText })
      .setTitle(title)
      .setDescription(
        lines.length > 0
          ? lines.join('\n')
          : 'No upcoming scheduled LoL Esports matches found.'
      )
      .setTimestamp(now);

    await interaction.editReply({ embeds: [embed] });
    return;
  }

  if (subcommand === 'last') {
    const rawTeam = interaction.options.getString('team', true);
    const gameNumber = interaction.options.getInteger('game', false) ?? undefined;
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    const resolvedTeam = rawTeam ? resolveLolTeam(deps.subRepo, rawTeam) : null;
    if (!resolvedTeam) {
      await interaction.editReply({
        content: `Could not match LoL team "${rawTeam ?? ''}". Pick a team from the LoL autocomplete list.`,
      });
      return;
    }

    const scheduleFetcher =
      deps.scheduleFetcher ??
      (() => createLolRiotProvider({ apiKey: deps.riotApiKey, fetcher, nowProvider: () => now }).fetchSchedule(30));
    const allMatches = await scheduleFetcher();
    const latestFinal = allMatches
      .filter(
        (m) =>
          m.status === 'FINAL' &&
          (m.homeTeamId === resolvedTeam.externalTeamId ||
            m.awayTeamId === resolvedTeam.externalTeamId)
      )
      .sort((a, b) => Date.parse(b.scheduledStartUtc) - Date.parse(a.scheduledStartUtc))[0];

    if (!latestFinal) {
      await interaction.editReply({
        content: `No completed LoL Esports series found for **${resolvedTeam.displayName}** in current feeds.`,
      });
      return;
    }

    const series = await (deps.seriesSummaryFetcher ?? fetchLolSeriesSummary)({
      matchId: latestFinal.externalMatchId,
      teamAId: latestFinal.homeTeamId,
      teamBId: latestFinal.awayTeamId,
      scheduledStartUtc: latestFinal.scheduledStartUtc,
      riotApiKey: deps.riotApiKey,
      fetcher,
    });

    if (series.games.length === 0) {
      await interaction.editReply({
        content: `Found **${latestFinal.homeName} vs ${latestFinal.awayName}**, but detailed per-game stats have not been published yet.`,
      });
      return;
    }

    const assets = deps.assetsLoader
      ? await deps.assetsLoader(series, {
          gameNumber,
          includeMvp: series.completed && gameNumber === undefined,
        })
      : await loadLolChartAssets(series, {
          gameNumber,
          includeMvp: series.completed && gameNumber === undefined,
        }).catch(() => createEmptyLolChartAssets());

    const payload = buildLolRevealPayload(series, { gameNumber, assets });
    await interaction.editReply(payload);
  }
}
