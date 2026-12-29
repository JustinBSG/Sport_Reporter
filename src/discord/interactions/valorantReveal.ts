import { AttachmentBuilder, MessageFlags, type EmbedBuilder } from 'discord.js';
import type { AppLogger } from '../../core/logger.js';
import { formatValorantSeriesStatsEmbed } from '../../core/valorantSeriesFormatter.js';
import type { MatchRepository } from '../../db/matches.js';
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
import { loadReveal, revealButton, type RevealInteraction } from './reveal.js';

export const VALORANT_REVEAL_BUTTON_PREFIX = 'valorant_reveal:';

export function buildValorantRevealActionRow(matchId: string) {
  return revealButton(`${VALORANT_REVEAL_BUTTON_PREFIX}${matchId}`);
}

export type ValorantRevealButtonInteraction = RevealInteraction;

export interface ValorantRevealDeps {
  logger: AppLogger;
  riotApiKey?: string;
  matchRepo?: MatchRepository;
  summaryFetcher?: (opts: FetchValorantSeriesOptions) => Promise<ValorantSeriesSummary>;
  assetsLoader?: (
    series: ValorantSeriesSummary,
    opts: { mapNumber?: number; includeMvp?: boolean }
  ) => Promise<ValorantChartAssetBundle>;
}

export async function buildValorantRevealPayload(
  series: ValorantSeriesSummary,
  options: { mapNumber?: number; assets?: ValorantChartAssetBundle } = {}
): Promise<{ embeds: [EmbedBuilder]; files: AttachmentBuilder[] }> {
  const {
    renderValorantMapDataChartPngAsync,
    renderValorantMapMvpCardPngAsync,
    renderValorantMapStatsChartPngAsync,
    renderValorantSeriesMvpCardPngAsync,
  } = await import('../../core/valorantCharts.js');
  const assets = options.assets ?? createEmptyValorantChartAssets();
  const embed = formatValorantSeriesStatsEmbed(series, options.mapNumber);

  const targetMaps =
    options.mapNumber !== undefined
      ? series.maps.filter((m) => m.mapNumber === options.mapNumber)
      : series.maps.slice(0, 5);

  const mapFiles: AttachmentBuilder[] = [];
  for (const map of targetMaps) {
    mapFiles.push(
      new AttachmentBuilder(await renderValorantMapStatsChartPngAsync(series, map.mapNumber, assets), {
        name: `valorant-map-${map.mapNumber}-stats.png`,
      }),
      new AttachmentBuilder(await renderValorantMapDataChartPngAsync(series, map.mapNumber, assets), {
        name: `valorant-map-${map.mapNumber}-players.png`,
      })
    );
  }

  if (options.mapNumber !== undefined) {
    const mapMvpPng = await renderValorantMapMvpCardPngAsync(series, options.mapNumber, assets);
    if (mapMvpPng) {
      mapFiles.push(
        new AttachmentBuilder(mapMvpPng, { name: `valorant-map-${options.mapNumber}-mvp.png` })
      );
    }
    return { embeds: [embed], files: mapFiles.slice(0, 10) };
  }

  // Strict rule: Series MVP card is ONLY generated after the whole BO3/BO5 series ends.
  if (series.completed) {
    const mvpPng = await renderValorantSeriesMvpCardPngAsync(series, assets);
    if (mvpPng) {
      return {
        embeds: [embed],
        files: [
          ...mapFiles.slice(0, 9),
          new AttachmentBuilder(mvpPng, { name: 'valorant-series-mvp.png' }),
        ],
      };
    }
  }

  return { embeds: [embed], files: mapFiles.slice(0, 10) };
}

export async function handleValorantRevealButton(
  interaction: ValorantRevealButtonInteraction,
  deps: ValorantRevealDeps
): Promise<void> {
  if (!interaction.customId.startsWith(VALORANT_REVEAL_BUTTON_PREFIX)) {
    return;
  }

  const matchId = interaction.customId.slice(VALORANT_REVEAL_BUTTON_PREFIX.length).trim();
  await interaction.deferReply({ flags: MessageFlags.Ephemeral });

  if (!matchId) {
    await interaction.editReply({
      content: 'Missing match identifier for this Reveal button.',
    });
    return;
  }

  try {
    const key = deps.summaryFetcher || deps.assetsLoader ? undefined : `valorant:${matchId}`;
    const payload = await loadReveal(key, async () => {
      const match = deps.matchRepo?.getByExternalMatchId('valorant', matchId);
      const series = await (deps.summaryFetcher ?? fetchValorantSeriesSummary)({
        matchId,
        teamAId: match?.homeTeamId,
        teamBId: match?.awayTeamId,
        teamAName: match?.homeName,
        teamBName: match?.awayName,
        tournamentName: match?.tournamentName,
        scheduledStartUtc: match?.scheduledStartUtc,
        riotApiKey: deps.riotApiKey,
      });
      if (!series.maps.length) {
        return {
          completed: false,
          payload: {
            embeds: [formatValorantSeriesStatsEmbed(series)],
            content: 'Detailed per-map stats have not been published yet for this series. Try again after Map 1 finishes.',
          },
        };
      }
      const assets = await (deps.assetsLoader ?? loadValorantChartAssets)(series, {
        includeMvp: series.completed,
      });
      return { completed: series.completed, payload: await buildValorantRevealPayload(series, { assets }) };
    });
    await interaction.editReply(payload);
  } catch (err) {
    deps.logger.error({ err, matchId, userId: interaction.user.id }, 'Failed building Valorant reveal view');
    await interaction.editReply({
      content: 'Could not load Valorant match stats and graphs right now. Please try again in a moment.',
    });
  }
}
