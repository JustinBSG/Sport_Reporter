import {
  ActionRowBuilder,
  AttachmentBuilder,
  ButtonBuilder,
  ButtonStyle,
  MessageFlags,
  type EmbedBuilder,
} from 'discord.js';
import type { AppLogger } from '../../core/logger.js';
import {
  renderLolGameDataChartPng,
  renderLolSeriesMvpCardPng,
} from '../../core/lolCharts.js';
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

export const LOL_REVEAL_BUTTON_PREFIX = 'lol_reveal:';
const MAX_REVEAL_CACHE_ENTRIES = 10;
const REVEAL_CACHE_TTL_MS = 60_000;

interface CachedLolReveal {
  expiresAt: number;
  series: LolSeriesSummary;
  gameCharts: Array<{ name: string; buffer: Buffer }>;
  mvpBuffer: Buffer | null;
}

const completedLolRevealCache = new Map<string, CachedLolReveal>();

export function buildLolRevealActionRow(matchId: string): ActionRowBuilder<ButtonBuilder> {
  return new ActionRowBuilder<ButtonBuilder>().addComponents(
    new ButtonBuilder()
      .setCustomId(`${LOL_REVEAL_BUTTON_PREFIX}${matchId}`)
      .setLabel('Reveal Match Stats & Graphs')
      .setStyle(ButtonStyle.Secondary)
  );
}

export interface LolRevealButtonInteraction {
  customId: string;
  user: {
    id: string;
    username: string;
  };
  deferReply(options: { flags?: MessageFlags.Ephemeral }): Promise<unknown>;
  editReply(options: {
    content?: string;
    embeds?: EmbedBuilder[];
    files?: AttachmentBuilder[];
  }): Promise<unknown>;
}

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

export function buildLolRevealPayload(
  series: LolSeriesSummary,
  options: { gameNumber?: number; assets?: LolChartAssetBundle } = {}
): { embeds: [EmbedBuilder]; files: AttachmentBuilder[] } {
  const assets = options.assets ?? createEmptyLolChartAssets();
  const embed = formatLolSeriesStatsEmbed(series, options.gameNumber);

  const targetGames =
    options.gameNumber !== undefined
      ? series.games.filter((g) => g.gameNumber === options.gameNumber)
      : series.games.slice(0, 5);

  const files: AttachmentBuilder[] = targetGames.map(
    (game) =>
      new AttachmentBuilder(renderLolGameDataChartPng(series, game.gameNumber, assets), {
        name: `lol-game-${game.gameNumber}.png`,
      })
  );

  // Strict user rule: MVP card is ONLY generated after the whole BO3/BO5 series ends, never per mid-series game.
  if (series.completed && options.gameNumber === undefined) {
    const mvpPng = renderLolSeriesMvpCardPng(series, assets);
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
    const canUseCache = !deps.summaryFetcher && !deps.assetsLoader;
    if (canUseCache) {
      const cached = completedLolRevealCache.get(matchId);
      if (cached) {
        if (cached.expiresAt > Date.now()) {
          const files = cached.gameCharts.map(
            (item) => new AttachmentBuilder(item.buffer, { name: item.name })
          );
          if (cached.mvpBuffer) {
            files.push(new AttachmentBuilder(cached.mvpBuffer, { name: 'lol-series-mvp.png' }));
          }
          await interaction.editReply({
            embeds: [formatLolSeriesStatsEmbed(cached.series)],
            files,
          });
          return;
        }
        completedLolRevealCache.delete(matchId);
      }
    }

    const trackedMeta = deps.matchRepo?.getByExternalMatchId?.('lol', matchId) ?? null;

    const series = await (deps.summaryFetcher ?? fetchLolSeriesSummary)({
      matchId,
      teamAId: trackedMeta?.homeTeamId,
      teamBId: trackedMeta?.awayTeamId,
      scheduledStartUtc: trackedMeta?.scheduledStartUtc,
      riotApiKey: deps.riotApiKey,
    });

    if (series.games.length === 0) {
      await interaction.editReply({
        embeds: [formatLolSeriesStatsEmbed(series)],
        content: 'Detailed per-game stats have not been published yet for this series. Try again after Game 1 finishes.',
      });
      return;
    }

    const assets = await (deps.assetsLoader ?? loadLolChartAssets)(series, {
      includeMvp: series.completed,
    });

    const gameCharts = series.games.slice(0, 5).map((game) => ({
      name: `lol-game-${game.gameNumber}.png`,
      buffer: renderLolGameDataChartPng(series, game.gameNumber, assets),
    }));
    const mvpBuffer = series.completed ? renderLolSeriesMvpCardPng(series, assets) : null;

    if (canUseCache && series.completed) {
      if (completedLolRevealCache.size >= MAX_REVEAL_CACHE_ENTRIES) {
        const oldestKey = completedLolRevealCache.keys().next().value;
        if (oldestKey !== undefined) {
          completedLolRevealCache.delete(oldestKey);
        }
      }
      completedLolRevealCache.set(matchId, {
        expiresAt: Date.now() + REVEAL_CACHE_TTL_MS,
        series,
        gameCharts,
        mvpBuffer,
      });
    }

    const files = gameCharts.map((item) => new AttachmentBuilder(item.buffer, { name: item.name }));
    if (mvpBuffer) {
      files.push(new AttachmentBuilder(mvpBuffer, { name: 'lol-series-mvp.png' }));
    }

    await interaction.editReply({
      embeds: [formatLolSeriesStatsEmbed(series)],
      files,
    });
  } catch (err) {
    deps.logger.error({ err, matchId, userId: interaction.user.id }, 'Failed building LoL reveal view');
    await interaction.editReply({
      content: 'Could not load LoL match stats and graphs right now. Please try again in a moment.',
    });
  }
}
