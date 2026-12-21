import { EmbedBuilder, MessageFlags, SlashCommandBuilder } from 'discord.js';
import { LEAGUE_BRANDING } from '../../core/leagueBranding.js';
import type { AppLogger } from '../../core/logger.js';
import type { SubscriptionRepository } from '../../db/subscriptions.js';
import type { CanonicalMatch } from '../../domain/types.js';
import { fetchText, type JsonFetcher, type TextFetcher } from '../../providers/http.js';
import { createValorantRiotProvider } from '../../providers/valorant/riotProvider.js';
import { getVlrTeamId } from '../../providers/valorant/teamMapper.js';
import {
  createEmptyValorantChartAssets,
  loadValorantChartAssets,
  type ValorantChartAssetBundle,
} from '../../providers/valorant/valorantAssets.js';
import {
  fetchValorantSeriesSummary,
  type FetchValorantSeriesOptions,
  type ValorantSeriesSummary,
} from '../../providers/valorant/valorantSeriesSummary.js';
import {
  fetchValorantStandings,
  VALORANT_STANDINGS_LEAGUE_LABELS,
  type ValorantStandingsLeagueSlug,
  type ValorantStandingsResult,
} from '../../providers/valorant/valorantStandings.js';
import { buildValorantRevealPayload } from '../interactions/valorantReveal.js';
import {
  showSchedule,
  teamAutocomplete,
  type SportAutocompleteInteraction,
  type SportCommandInteraction,
} from './sport.js';

const VALORANT_EMBED_COLOR = LEAGUE_BRANDING.valorant.color;
const MAX_FIELD_LEN = 1024;
const VLR_USER_AGENT = 'SportReporterBot/2.3 (+https://github.com/JustinBSG/Sport_Reporter)';

export const valorantCommandData = new SlashCommandBuilder()
  .setName('valorant')
  .setDescription('On-demand Valorant Esports (VCT) standings, upcoming schedule, and per-map/MVP graphs')
  .addSubcommand((sub) =>
    sub
      .setName('standings')
      .setDescription('View current VCT regional or international standings')
      .addStringOption((opt) =>
        opt
          .setName('region')
          .setDescription('VCT region or tournament (default: VCT Pacific)')
          .addChoices(
            { name: 'VCT Pacific', value: 'vct_pacific' },
            { name: 'VCT Americas', value: 'vct_americas' },
            { name: 'VCT EMEA', value: 'vct_emea' },
            { name: 'VCT CN (China)', value: 'vct_china' },
            { name: 'Masters', value: 'vct_masters' },
            { name: 'Champions', value: 'champions' }
          )
          .setRequired(false)
      )
  )
  .addSubcommand((sub) =>
    sub
      .setName('schedule')
      .setDescription('View upcoming Valorant Esports matches (spoiler-free)')
      .addStringOption((opt) =>
        opt
          .setName('team')
          .setDescription('Optional Valorant team filter')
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
          .setDescription('Valorant team name or abbreviation')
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

export type ValorantAutocompleteInteraction = SportAutocompleteInteraction;
export type ValorantCommandInteraction = SportCommandInteraction & {
  options: { getInteger(name: string, required?: boolean): number | null };
};

export interface ValorantCommandDeps {
  subRepo: SubscriptionRepository;
  logger: AppLogger;
  riotApiKey?: string;
  fetcher?: JsonFetcher;
  vlrFetcher?: TextFetcher;
  nowProvider?: () => Date;
  standingsFetcher?: (slug: ValorantStandingsLeagueSlug) => Promise<ValorantStandingsResult>;
  scheduleFetcher?: () => Promise<CanonicalMatch[]>;
  seriesSummaryFetcher?: (opts: FetchValorantSeriesOptions) => Promise<ValorantSeriesSummary>;
  assetsLoader?: (
    series: ValorantSeriesSummary,
    opts: { mapNumber?: number; includeMvp?: boolean }
  ) => Promise<ValorantChartAssetBundle>;
}

function formatStandingsTable(rows: ValorantStandingsResult['rows']): string {
  const header = '#   Code  Team                  PTS';
  const body = rows.slice(0, 16).map((r) => {
    const rank = String(r.rank).padStart(2, ' ');
    const code = r.teamCode.padEnd(5, ' ');
    const name = r.teamName.slice(0, 20).padEnd(20, ' ');
    return `${rank}. ${code} ${name}  ${String(r.points).padStart(3, ' ')}`;
  });
  const block = `\`\`\`\n${header}\n${body.join('\n')}\n\`\`\``;
  return block.length <= MAX_FIELD_LEN ? block : `${block.slice(0, MAX_FIELD_LEN - 4)}\n\`\`\``;
}

export const handleValorantAutocomplete = teamAutocomplete('valorant');

export async function handleValorantCommand(
  interaction: ValorantCommandInteraction,
  deps: ValorantCommandDeps
): Promise<void> {
  const sub = interaction.options.getSubcommand();
  const now = (deps.nowProvider ?? (() => new Date()))();
  const riotApiKey = deps.riotApiKey ?? '0TvQnueqKa5mxJntVWt0w4LpLfEkrV1Ta8rQBb9Z';

  if (sub === 'standings') {
    const region = (interaction.options.getString('region', false) ?? 'vct_pacific') as ValorantStandingsLeagueSlug;
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    try {
      const result = await (deps.standingsFetcher ??
        ((slug) => fetchValorantStandings(slug, { apiKey: riotApiKey, fetcher: deps.fetcher })))(region);
      const branding = LEAGUE_BRANDING.valorant;
      const embed = new EmbedBuilder()
        .setColor(VALORANT_EMBED_COLOR)
        .setAuthor({ name: branding.authorText })
        .setTitle(
          `${branding.emoji} ${VALORANT_STANDINGS_LEAGUE_LABELS[region] ?? result.leagueName} Standings — ${result.tournamentName}`
        )
        .setDescription(
          result.rows.length > 0
            ? formatStandingsTable(result.rows)
            : 'No completed or active standings rows are available yet for this circuit.'
        )
        .setTimestamp(now);
      await interaction.editReply({ embeds: [embed] });
    } catch (err) {
      deps.logger.error({ err, region }, 'Failed fetching Valorant standings');
      await interaction.editReply({
        content: 'Could not load Valorant standings right now. Please try again shortly.',
      });
    }
    return;
  }

  if (sub === 'schedule') {
    const fetchSchedule =
      deps.scheduleFetcher ??
      (() => createValorantRiotProvider({ apiKey: riotApiKey, fetcher: deps.fetcher, nowProvider: () => now }).fetchSchedule(14));
    await showSchedule('valorant', interaction, deps.subRepo, now, fetchSchedule);
    return;
  }

  if (sub === 'last') {
    const rawTeam = interaction.options.getString('team', true) ?? '';
    const mapNumber = interaction.options.getInteger('map', false) ?? undefined;
    await interaction.deferReply({ flags: MessageFlags.Ephemeral });

    const team = deps.subRepo.searchCatalog('valorant', rawTeam, 1)[0];
    if (!team) {
      await interaction.editReply({
        content: `Could not match Valorant team "${rawTeam}". Use autocomplete or check team spelling.`,
      });
      return;
    }

    try {
      let targetMatchId: string | undefined;
      let targetVlrId: string | undefined;
      let meta: Partial<FetchValorantSeriesOptions> = {
        teamAId: team.externalTeamId,
        teamAName: team.displayName,
      };

      if (deps.scheduleFetcher) {
        const recent = (await deps.scheduleFetcher())
          .filter(
            (m) =>
              m.status === 'FINAL' &&
              (m.homeTeamId === team.externalTeamId || m.awayTeamId === team.externalTeamId)
          )
          .sort((a, b) => Date.parse(b.scheduledStartUtc) - Date.parse(a.scheduledStartUtc))[0];
        if (recent) {
          targetMatchId = recent.externalMatchId;
          if (recent.externalMatchId.startsWith('vlr:')) {
            targetVlrId = recent.externalMatchId.slice(4);
          }
          meta = {
            teamAId: recent.homeTeamId,
            teamBId: recent.awayTeamId,
            teamAName: recent.homeName,
            teamBName: recent.awayName,
            tournamentName: recent.tournamentName,
            scheduledStartUtc: recent.scheduledStartUtc,
          };
        }
      } else {
        const vlrTeamId = getVlrTeamId(team.externalTeamId) ?? getVlrTeamId(team.displayName);
        if (vlrTeamId) {
          const vlrFetcher = deps.vlrFetcher ?? fetchText;
          const html = await vlrFetcher(
            `https://www.vlr.gg/team/matches/${vlrTeamId}/?group=completed`,
            { headers: { 'User-Agent': VLR_USER_AGENT } }
          ).catch(() => null);
          const matchHit = html ? /href="\/(\d+)\/[^"?#]+"/i.exec(html) : null;
          if (matchHit?.[1]) {
            targetVlrId = matchHit[1];
            targetMatchId = `vlr:${matchHit[1]}`;
          }
        }
        if (!targetMatchId) {
          const riotProvider = createValorantRiotProvider({
            apiKey: riotApiKey,
            fetcher: deps.fetcher,
            nowProvider: () => now,
          });
          const recent = (await riotProvider.fetchSchedule(30))
            .filter(
              (m) =>
                m.status === 'FINAL' &&
                (m.homeTeamId === team.externalTeamId || m.awayTeamId === team.externalTeamId)
            )
            .sort((a, b) => Date.parse(b.scheduledStartUtc) - Date.parse(a.scheduledStartUtc))[0];
          if (recent) {
            targetMatchId = recent.externalMatchId;
            meta = {
              teamAId: recent.homeTeamId,
              teamBId: recent.awayTeamId,
              teamAName: recent.homeName,
              teamBName: recent.awayName,
              tournamentName: recent.tournamentName,
              scheduledStartUtc: recent.scheduledStartUtc,
            };
          }
        }
      }

      if (!targetMatchId) {
        await interaction.editReply({
          content: `No recent completed Valorant series found for **${team.displayName}**.`,
        });
        return;
      }

      const series = await (deps.seriesSummaryFetcher ?? fetchValorantSeriesSummary)({
        matchId: targetMatchId,
        vlrMatchId: targetVlrId,
        riotApiKey,
        riotFetcher: deps.fetcher,
        vlrFetcher: deps.vlrFetcher,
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
            mapNumber,
            includeMvp: series.completed && mapNumber === undefined,
          })
        : deps.seriesSummaryFetcher
          ? createEmptyValorantChartAssets()
          : await loadValorantChartAssets(series, {
              mapNumber,
              includeMvp: series.completed && mapNumber === undefined,
              includeMapMvp: mapNumber !== undefined,
              vlrFetcher: deps.vlrFetcher,
            });

      const payload = await buildValorantRevealPayload(series, { mapNumber, assets });
      await interaction.editReply(payload);
    } catch (err) {
      deps.logger.error({ err, team: team.displayName }, 'Failed building /valorant last response');
      await interaction.editReply({
        content: 'Could not load Valorant series stats and graphs right now. Please try again shortly.',
      });
    }
  }
}
