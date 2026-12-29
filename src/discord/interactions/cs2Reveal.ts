import { AttachmentBuilder, MessageFlags, type EmbedBuilder } from 'discord.js';
import { formatCs2SeriesStatsEmbed } from '../../core/cs2SeriesFormatter.js';
import type { AppLogger } from '../../core/logger.js';
import type { MatchRepository } from '../../db/matches.js';
import {
  createEmptyCs2ChartAssets,
  loadCs2ChartAssets,
  type Cs2ChartAssetBundle,
} from '../../providers/cs2/cs2Assets.js';
import {
  fetchCs2SeriesSummary,
  type Cs2SeriesSummary,
  type FetchCs2SeriesOptions,
} from '../../providers/cs2/cs2SeriesSummary.js';
import { loadReveal, revealButton, type RevealInteraction } from './reveal.js';

export const CS2_REVEAL_BUTTON_PREFIX = 'cs2_reveal:';

export function buildCs2RevealActionRow(matchId: string) {
  return revealButton(`${CS2_REVEAL_BUTTON_PREFIX}${matchId}`);
}

export type Cs2RevealButtonInteraction = RevealInteraction;

export interface Cs2RevealDeps {
  logger: AppLogger;
  matchRepo?: MatchRepository;
  summaryFetcher?: (opts: FetchCs2SeriesOptions) => Promise<Cs2SeriesSummary>;
  assetsLoader?: (
    series: Cs2SeriesSummary,
    opts: { includeMvp?: boolean }
  ) => Promise<Cs2ChartAssetBundle>;
}

export async function buildCs2RevealPayload(
  series: Cs2SeriesSummary,
  options: { mapNumber?: number; assets?: Cs2ChartAssetBundle } = {}
): Promise<{ embeds: [EmbedBuilder]; files: AttachmentBuilder[] }> {
  const { renderCs2MapDataChartPngAsync, renderCs2SeriesMvpCardPngAsync } =
    await import('../../core/cs2Charts.js');
  const assets = options.assets ?? createEmptyCs2ChartAssets();
  const embed = formatCs2SeriesStatsEmbed(series, options.mapNumber);

  const targetMaps =
    options.mapNumber !== undefined
      ? series.maps.filter((m) => m.mapNumber === options.mapNumber)
      : series.maps.slice(0, 5);

  const files: AttachmentBuilder[] = [];
  for (const map of targetMaps) {
    files.push(
      new AttachmentBuilder(await renderCs2MapDataChartPngAsync(series, map.mapNumber, assets), {
        name: `cs2-map-${map.mapNumber}.png`,
      })
    );
  }

  // Strict rule: Series MVP card is ONLY generated after the whole BO1/BO3/BO5 series ends.
  if (series.completed && options.mapNumber === undefined) {
    const mvpPng = await renderCs2SeriesMvpCardPngAsync(series, assets);
    if (mvpPng) {
      files.push(new AttachmentBuilder(mvpPng, { name: 'cs2-series-mvp.png' }));
    }
  }

  return { embeds: [embed], files };
}

export async function handleCs2RevealButton(
  interaction: Cs2RevealButtonInteraction,
  deps: Cs2RevealDeps
): Promise<void> {
  if (!interaction.customId.startsWith(CS2_REVEAL_BUTTON_PREFIX)) {
    return;
  }

  const matchId = interaction.customId.slice(CS2_REVEAL_BUTTON_PREFIX.length).trim();
  await interaction.deferReply({ flags: MessageFlags.Ephemeral });

  if (!matchId) {
    await interaction.editReply({
      content: 'Missing match identifier for this Reveal button.',
    });
    return;
  }

  try {
    const key = deps.summaryFetcher || deps.assetsLoader ? undefined : `cs2:${matchId}`;
    const payload = await loadReveal(key, async () => {
      const match = deps.matchRepo?.getByExternalMatchId('cs2', matchId);
      const series = await (deps.summaryFetcher ?? fetchCs2SeriesSummary)({
        matchId,
        teamAId: match?.homeTeamId,
        teamBId: match?.awayTeamId,
        teamAName: match?.homeName,
        teamBName: match?.awayName,
        tournamentName: match?.tournamentName,
        scheduledStartUtc: match?.scheduledStartUtc,
      });
      if (!series.maps.length) {
        return {
          completed: false,
          payload: {
            embeds: [formatCs2SeriesStatsEmbed(series)],
            content: 'Detailed per-map stats have not been published yet for this series. Try again after Map 1 finishes.',
          },
        };
      }
      const assets = await (deps.assetsLoader ?? loadCs2ChartAssets)(series, {
        includeMvp: series.completed,
      });
      return { completed: series.completed, payload: await buildCs2RevealPayload(series, { assets }) };
    });
    await interaction.editReply(payload);
  } catch (err) {
    deps.logger.error({ err, matchId, userId: interaction.user.id }, 'Failed building CS2 reveal view');
    await interaction.editReply({
      content: 'Could not load CS2 match stats and graphs right now. Please try again in a moment.',
    });
  }
}
