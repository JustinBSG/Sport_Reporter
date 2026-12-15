import {
  ActionRowBuilder,
  AttachmentBuilder,
  ButtonBuilder,
  ButtonStyle,
  MessageFlags,
  type EmbedBuilder,
} from 'discord.js';
import type { AppLogger } from '../../core/logger.js';
import { formatNbaBoxScoreEmbed } from '../../core/nbaBoxScoreFormatter.js';
import {
  renderNbaComparisonChartPng,
  renderNbaLeadChartPng,
  renderNbaShotChartPng,
} from '../../core/nbaCharts.js';
import type { JsonFetcher } from '../../providers/http.js';
import type { NbaGameSummary } from '../../providers/espn/nbaSummary.js';
import { fetchNbaGameSummary } from '../../providers/espn/nbaSummary.js';

export const NBA_REVEAL_BUTTON_PREFIX = 'nba_reveal:';
const MAX_REVEAL_CACHE_ENTRIES = 10;
const REVEAL_CACHE_TTL_MS = 60_000;

interface CachedCompletedReveal {
  expiresAt: number;
  summary: NbaGameSummary;
  shotPng: Buffer;
  leadPng: Buffer;
  compPng: Buffer;
}

const completedRevealCache = new Map<string, CachedCompletedReveal>();

export function buildNbaRevealActionRow(eventId: string): ActionRowBuilder<ButtonBuilder> {
  return new ActionRowBuilder<ButtonBuilder>().addComponents(
    new ButtonBuilder()
      .setCustomId(`${NBA_REVEAL_BUTTON_PREFIX}${eventId}`)
      .setLabel('Reveal Box Score & Graphs')
      .setStyle(ButtonStyle.Secondary)
  );
}

export interface NbaRevealButtonInteraction {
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

export interface NbaRevealDeps {
  logger: AppLogger;
  fetcher?: JsonFetcher;
}

export function buildNbaRevealPayload(
  summary: NbaGameSummary,
  playerFilter?: string
): { embeds: [EmbedBuilder]; files: AttachmentBuilder[] } {
  const embed = formatNbaBoxScoreEmbed(summary, playerFilter ? { playerFilter } : undefined);
  const files = [
    new AttachmentBuilder(
      renderNbaShotChartPng(summary, playerFilter ? { playerName: playerFilter } : undefined),
      { name: 'nba-shot-chart.png' }
    ),
    new AttachmentBuilder(renderNbaLeadChartPng(summary), { name: 'nba-lead-chart.png' }),
    new AttachmentBuilder(renderNbaComparisonChartPng(summary), {
      name: 'nba-comparison-chart.png',
    }),
  ];
  return { embeds: [embed], files };
}

export async function handleNbaRevealButton(
  interaction: NbaRevealButtonInteraction,
  deps: NbaRevealDeps
): Promise<void> {
  if (!interaction.customId.startsWith(NBA_REVEAL_BUTTON_PREFIX)) {
    return;
  }

  const eventId = interaction.customId.slice(NBA_REVEAL_BUTTON_PREFIX.length).trim();
  await interaction.deferReply({ flags: MessageFlags.Ephemeral });

  if (!eventId) {
    await interaction.editReply({
      content: 'Missing game identifier for this Reveal button.',
    });
    return;
  }

  try {
    const canUseCache = !deps.fetcher;
    if (canUseCache) {
      const cached = completedRevealCache.get(eventId);
      if (cached) {
        if (cached.expiresAt > Date.now()) {
          await interaction.editReply({
            embeds: [formatNbaBoxScoreEmbed(cached.summary)],
            files: [
              new AttachmentBuilder(cached.shotPng, { name: 'nba-shot-chart.png' }),
              new AttachmentBuilder(cached.leadPng, { name: 'nba-lead-chart.png' }),
              new AttachmentBuilder(cached.compPng, { name: 'nba-comparison-chart.png' }),
            ],
          });
          return;
        }
        completedRevealCache.delete(eventId);
      }
    }

    const summary = await fetchNbaGameSummary(eventId, deps.fetcher);
    const embed = formatNbaBoxScoreEmbed(summary);
    const shotPng = renderNbaShotChartPng(summary);
    const leadPng = renderNbaLeadChartPng(summary);
    const compPng = renderNbaComparisonChartPng(summary);

    if (canUseCache && summary.completed) {
      if (completedRevealCache.size >= MAX_REVEAL_CACHE_ENTRIES) {
        const oldestKey = completedRevealCache.keys().next().value;
        if (oldestKey !== undefined) {
          completedRevealCache.delete(oldestKey);
        }
      }
      completedRevealCache.set(eventId, {
        expiresAt: Date.now() + REVEAL_CACHE_TTL_MS,
        summary,
        shotPng,
        leadPng,
        compPng,
      });
    }

    await interaction.editReply({
      embeds: [embed],
      files: [
        new AttachmentBuilder(shotPng, { name: 'nba-shot-chart.png' }),
        new AttachmentBuilder(leadPng, { name: 'nba-lead-chart.png' }),
        new AttachmentBuilder(compPng, { name: 'nba-comparison-chart.png' }),
      ],
    });
  } catch (err) {
    deps.logger.error({ err, eventId, userId: interaction.user.id }, 'Failed building NBA reveal view');
    await interaction.editReply({
      content: 'Could not load box score and graphs right now. Please try again in a moment.',
    });
  }
}
