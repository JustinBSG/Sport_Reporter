import { EmbedBuilder, MessageFlags, SlashCommandBuilder } from 'discord.js';
import { LEAGUE_BRANDING } from '../../core/leagueBranding.js';
import type { AppLogger } from '../../core/logger.js';
import type { SubscriptionRepository } from '../../db/subscriptions.js';
import type { CanonicalMatch } from '../../domain/types.js';
import {
  createEmptyCs2ChartAssets,
  loadCs2ChartAssets,
  type Cs2ChartAssetBundle,
} from '../../providers/cs2/cs2Assets.js';
import { createCs2HybridProvider } from '../../providers/cs2/cs2HybridProvider.js';
import {
  fetchCs2SeriesSummary,
  type Cs2SeriesSummary,
  type FetchCs2SeriesOptions,
} from '../../providers/cs2/cs2SeriesSummary.js';
import {
  CS2_STANDINGS_REGION_LABELS,
  fetchCs2Standings,
  type Cs2StandingsRegion,
  type Cs2StandingsResult,
} from '../../providers/cs2/cs2Standings.js';
import { createDust2Provider, parseDust2MatchListHtml } from '../../providers/cs2/dust2Provider.js';
import { createLiquipediaCs2Provider } from '../../providers/cs2/liquipediaProvider.js';
import { fetchText, type TextFetcher } from '../../providers/http.js';
import { buildCs2RevealPayload } from '../interactions/cs2Reveal.js';
import {
  showSchedule,
  teamAutocomplete,
  type SportAutocompleteInteraction,
  type SportCommandInteraction,
} from './sport.js';

const CS2_EMBED_COLOR = LEAGUE_BRANDING.cs2.color;
const MAX_FIELD_LEN = 1024;
const DUST2_USER_AGENT = 'SportReporterBot/2.4 (+https://github.com/JustinBSG/Sport_Reporter)';

export const cs2CommandData = new SlashCommandBuilder()
  .setName('cs2')
  .setDescription('On-demand CS2 Esports Valve VRS standings, upcoming schedule, and per-map/MVP graphs')
  .addSubcommand((sub) =>
    sub
      .setName('standings')
      .setDescription('View official Valve Regional Standings (VRS)')
      .addStringOption((opt) =>
        opt
          .setName('region')
          .setDescription('VRS region (default: Global)')
          .addChoices(
            { name: 'Global (VRS)', value: 'global' },
            { name: 'Europe (VRS)', value: 'europe' },
            { name: 'Americas (VRS)', value: 'americas' },
            { name: 'Asia (VRS)', value: 'asia' }
          )
          .setRequired(false)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('schedule')
      .setDescription('View upcoming CS2 Esports matches (spoiler-free)')
      .addStringOption((opt) =>
        opt
          .setName('team')
          .setDescription('Optional CS2 team filter')
          .setAutocomplete(true)
          .setRequired(false)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('last')
      .setDescription('View ephemeral per-map graphics & Series MVP for a team’s latest final series')
      .addStringOption((opt) =>
        opt
          .setName('team')
          .setDescription('CS2 team name or abbreviation')
          .setAutocomplete(true)
          .setRequired(true)
      )
      .addIntegerOption((opt) =>
        opt
          .setName('map')
          .setDescription('Optional map number (1-5) to view only that map graphic')
          .setMinValue(1)
          .setMaxValue(5)
          .setRequired(false)
      )
  );

export type Cs2AutocompleteInteraction = SportAutocompleteInteraction;
export type Cs2CommandInteraction = SportCommandInteraction & {
  options: { getInteger(name: string, required?: boolean): number | null };
};

export interface Cs2CommandDeps {
  subRepo: SubscriptionRepository;
  logger: AppLogger;
  textFetcher?: TextFetcher;
  nowProvider?: () => Date;
  standingsFetcher?: (region: Cs2StandingsRegion) => Promise<Cs2StandingsResult>;
  scheduleFetcher?: () => Promise<CanonicalMatch[]>;
  seriesSummaryFetcher?: (opts: FetchCs2SeriesOptions) => Promise<Cs2SeriesSummary>;
  assetsLoader?: (
    series: Cs2SeriesSummary,
    opts: { includeMvp?: boolean }
  ) => Promise<Cs2ChartAssetBundle>;
}

function formatStandingsTable(rows: Cs2StandingsResult['rows']): string {
  const header = '#   Code  Team                  PTS';
  const body = rows.slice(0, 20).map((r) => {
    const rank = String(r.rank).padStart(2, ' ');
    const code = r.teamCode.padEnd(5, ' ');
    const name = r.teamName.slice(0, 20).padEnd(20, ' ');
    return `${rank}. ${code} ${name} ${String(r.points).padStart(4, ' ')}`;
  });
  const block = `\`\`\`\n${header}\n${body.join('\n')}\n\`\`\``;
  return block.length <= MAX_FIELD_LEN ? block : `${block.slice(0, MAX_FIELD_LEN - 4)}\n\`\`\``;
}

export const handleCs2Autocomplete = teamAutocomplete('cs2');

export async function handleCs2Command(
  interaction: Cs2CommandInteraction,
  deps: Cs2CommandDeps
): Promise<void> {
  const sub = interaction.options.getSubcommand();
  const now = (deps.nowProvider ?? (() => new Date()))();

  if (sub === 'standings') {
    const region = (interaction.options.getString('region', false) ?? 'global') as Cs2StandingsRegion;
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    try {
      const result = await (deps.standingsFetcher ??
        ((reg) => fetchCs2Standings(reg, { textFetcher: deps.textFetcher, nowProvider: () => now })))(region);
      const branding = LEAGUE_BRANDING.cs2;
      const embed = new EmbedBuilder()
        .setColor(CS2_EMBED_COLOR)
        .setAuthor({ name: branding.authorText })
        .setTitle(
          `${branding.emoji} CS2 Valve Regional Standings — ${CS2_STANDINGS_REGION_LABELS[region]}`
        )
        .setDescription(
          result.rows.length > 0
            ? formatStandingsTable(result.rows)
            : 'No VRS standings rows are available right now.'
        )
        .setFooter({ text: `Valve VRS • As of ${result.asOfDate}` })
        .setTimestamp(now);
      await interaction.editReply({ embeds: [embed] });
    } catch (err) {
      deps.logger.error({ err, region }, 'Failed fetching CS2 Valve VRS standings');
      await interaction.editReply({
        content: 'Could not load CS2 standings right now. Please try again shortly.',
      });
    }
    return;
  }

  if (sub === 'schedule') {
    const fetchSchedule =
      deps.scheduleFetcher ??
      (() =>
        createCs2HybridProvider({
          dust2Provider: createDust2Provider({ fetcher: deps.textFetcher, nowProvider: () => now }),
          liquipediaProvider: createLiquipediaCs2Provider({ nowProvider: () => now }),
          logger: deps.logger,
        }).fetchSchedule(14));
    await showSchedule('cs2', interaction, deps.subRepo, now, fetchSchedule);
    return;
  }

  if (sub === 'last') {
    const rawTeam = interaction.options.getString('team', true) ?? '';
    const mapNumber = interaction.options.getInteger('map', false) ?? undefined;
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    const team = deps.subRepo.searchCatalog('cs2', rawTeam, 1)[0];
    if (!team) {
      await interaction.editReply({
        content: `Could not match CS2 team "${rawTeam}". Use autocomplete or check team spelling.`,
      });
      return;
    }

    try {
      let targetMatchId: string | undefined;
      let meta: Partial<FetchCs2SeriesOptions> = {
        teamAId: team.externalTeamId,
        teamAName: team.displayName,
      };

      const findLatestInList = (matches: CanonicalMatch[]) =>
        matches
          .filter(
            (m) =>
              m.status === 'FINAL' &&
              (m.homeTeamId === team.externalTeamId || m.awayTeamId === team.externalTeamId)
          )
          .sort((a, b) => Date.parse(b.scheduledStartUtc) - Date.parse(a.scheduledStartUtc))[0];

      const candidate = deps.scheduleFetcher
        ? findLatestInList(await deps.scheduleFetcher())
        : findLatestInList(
            parseDust2MatchListHtml(
              await (deps.textFetcher ?? fetchText)('https://www.dust2.us/results?filter=all', {
                headers: { 'User-Agent': DUST2_USER_AGENT },
              }),
              'results'
            )
          );

      if (candidate) {
        targetMatchId = candidate.externalMatchId;
        meta = {
          teamAId: candidate.homeTeamId,
          teamBId: candidate.awayTeamId,
          teamAName: candidate.homeName,
          teamBName: candidate.awayName,
          tournamentName: candidate.tournamentName,
          scheduledStartUtc: candidate.scheduledStartUtc,
        };
      }

      if (!targetMatchId) {
        await interaction.editReply({
          content: `No recent completed CS2 series found for **${team.displayName}**.`,
        });
        return;
      }

      const series = await (deps.seriesSummaryFetcher ?? fetchCs2SeriesSummary)({
        matchId: targetMatchId,
        fetcher: deps.textFetcher,
        ...meta,
      });

      if (mapNumber !== undefined && !series.maps.some((m) => m.mapNumber === mapNumber)) {
        await interaction.editReply({
          content: `Map ${mapNumber} was not played (or has no detailed stats) in **${series.teamA.name} vs ${series.teamB.name}**.`,
        });
        return;
      }

      const assets = deps.assetsLoader
        ? await deps.assetsLoader(series, {
            includeMvp: series.completed && mapNumber === undefined,
          })
        : deps.seriesSummaryFetcher
          ? createEmptyCs2ChartAssets()
          : await loadCs2ChartAssets(series, {
              includeMvp: series.completed && mapNumber === undefined,
            });

      const payload = await buildCs2RevealPayload(series, { mapNumber, assets });
      await interaction.editReply(payload);
    } catch (err) {
      deps.logger.error({ err, team: team.displayName }, 'Failed building /cs2 last response');
      await interaction.editReply({
        content: 'Could not load CS2 series stats and graphs right now. Please try again shortly.',
      });
    }
  }
}
