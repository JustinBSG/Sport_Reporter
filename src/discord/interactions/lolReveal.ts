import { AttachmentBuilder, MessageFlags, type EmbedBuilder } from 'discord.js';
import type { AppLogger } from '../../core/logger.js';
import { formatLolSeriesStatsEmbed } from '../../core/lolSeriesFormatter.js';
import type { MatchRepository } from '../../db/matches.js';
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
import { loadReveal, revealButton, type RevealInteraction } from './reveal.js';

export const LOL_REVEAL_BUTTON_PREFIX = 'lol_reveal:';

export function buildLolRevealActionRow(matchId: string) {
  return revealButton(`${LOL_REVEAL_BUTTON_PREFIX}${matchId}`);
}

export type LolRevealButtonInteraction = RevealInteraction;

export interface LolRevealDeps {
  logger: AppLogger;
  riotApiKey?: string;
  matchRepo?: MatchRepository;
  summaryFetcher?: (opts: FetchLolSeriesOptions) => Promise<LolSeriesSummary>;
  assetsLoader?: (
    series: LolSeriesSummary,
    opts: { gameNumber?: number; includeMvp?: boolean }
  ) => Promise<LolChartAssetBundle>;
}

export async function buildLolRevealPayload(
  series: LolSeriesSummary,
  options: { gameNumber?: number; assets?: LolChartAssetBundle } = {}
): Promise<{ embeds: [EmbedBuilder]; files: AttachmentBuilder[] }> {
  const { renderLolGameDataChartPngAsync, renderLolSeriesMvpCardPngAsync } =
    await import('../../core/lolCharts.js');
  const assets = options.assets ?? createEmptyLolChartAssets();
  const embed = formatLolSeriesStatsEmbed(series, options.gameNumber);

  const targetGames =
    options.gameNumber !== undefined
      ? series.games.filter((g) => g.gameNumber === options.gameNumber)
      : series.games.slice(0, 5);

  const files: AttachmentBuilder[] = [];
  for (const game of targetGames) {
    files.push(
      new AttachmentBuilder(await renderLolGameDataChartPngAsync(series, game.gameNumber, assets), {
        name: `lol-game-${game.gameNumber}.png`,
      })
    );
  }

  // Strict user rule: MVP card is ONLY generated after the whole BO3/BO5 series ends, never per mid-series game.
  if (series.completed && options.gameNumber === undefined) {
    const mvpPng = await renderLolSeriesMvpCardPngAsync(series, assets);
    if (mvpPng) {
      files.push(new AttachmentBuilder(mvpPng, { name: 'lol-series-mvp.png' }));
    }
  }

  return { embeds: [embed], files };
}

export async function handleLolRevealButton(
  interaction: LolRevealButtonInteraction,
  deps: LolRevealDeps
): Promise<void> {
  if (!interaction.customId.startsWith(LOL_REVEAL_BUTTON_PREFIX)) {
    return;
  }

  const matchId = interaction.customId.slice(LOL_REVEAL_BUTTON_PREFIX.length).trim();
  await interaction.deferReply({ flags: MessageFlags.Ephemeral });

  if (!matchId) {
    await interaction.editReply({
      content: 'Missing match identifier for this Reveal button.',
    });
    return;
  }

  try {
    const key = deps.summaryFetcher || deps.assetsLoader ? undefined : `lol:${matchId}`;
    const payload = await loadReveal(key, async () => {
      const match = deps.matchRepo?.getByExternalMatchId('lol', matchId);
      const series = await (deps.summaryFetcher ?? fetchLolSeriesSummary)({
        matchId,
        teamAId: match?.homeTeamId,
        teamBId: match?.awayTeamId,
        scheduledStartUtc: match?.scheduledStartUtc,
        riotApiKey: deps.riotApiKey,
      });
      if (!series.games.length) {
        return {
          completed: false,
          payload: {
            embeds: [formatLolSeriesStatsEmbed(series)],
            content: 'Detailed per-game stats have not been published yet for this series. Try again after Game 1 finishes.',
          },
        };
      }
      const assets = await (deps.assetsLoader ?? loadLolChartAssets)(series, {
        includeMvp: series.completed,
      });
      return { completed: series.completed, payload: await buildLolRevealPayload(series, { assets }) };
    });
    await interaction.editReply(payload);
  } catch (err) {
    deps.logger.error({ err, matchId, userId: interaction.user.id }, 'Failed building LoL reveal view');
    await interaction.editReply({
      content: 'Could not load LoL match stats and graphs right now. Please try again in a moment.',
    });
  }
}
