import { AttachmentBuilder, MessageFlags, type EmbedBuilder } from 'discord.js';
import type { AppLogger } from '../../core/logger.js';
import { formatNbaBoxScoreEmbed } from '../../core/nbaBoxScoreFormatter.js';
import type { JsonFetcher } from '../../providers/http.js';
import type { NbaGameSummary } from '../../providers/espn/nbaSummary.js';
import { fetchNbaGameSummary } from '../../providers/espn/nbaSummary.js';
import { loadReveal, revealButton, type RevealInteraction } from './reveal.js';

export const NBA_REVEAL_BUTTON_PREFIX = 'nba_reveal:';

export function buildNbaRevealActionRow(eventId: string) {
  return revealButton(`${NBA_REVEAL_BUTTON_PREFIX}${eventId}`, 'Reveal Box Score & Graphs');
}

export type NbaRevealButtonInteraction = RevealInteraction;

export interface NbaRevealDeps {
  logger: AppLogger;
  fetcher?: JsonFetcher;
}

export async function buildNbaRevealPayload(
  summary: NbaGameSummary,
  playerFilter?: string
): Promise<{ embeds: [EmbedBuilder]; files: AttachmentBuilder[] }> {
  const {
    renderNbaComparisonChartPngAsync,
    renderNbaLeadChartPngAsync,
    renderNbaShotChartPngAsync,
  } = await import('../../core/nbaCharts.js');
  const embed = formatNbaBoxScoreEmbed(summary, playerFilter ? { playerFilter } : undefined);
  const files = [
    new AttachmentBuilder(
      await renderNbaShotChartPngAsync(summary, playerFilter ? { playerName: playerFilter } : undefined),
      { name: 'nba-shot-chart.png' }
    ),
    new AttachmentBuilder(await renderNbaLeadChartPngAsync(summary), { name: 'nba-lead-chart.png' }),
    new AttachmentBuilder(await renderNbaComparisonChartPngAsync(summary), {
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
    const payload = await loadReveal(deps.fetcher ? undefined : `nba:${eventId}`, async () => {
      const summary = await fetchNbaGameSummary(eventId, deps.fetcher);
      return { completed: summary.completed, payload: await buildNbaRevealPayload(summary) };
    });
    await interaction.editReply(payload);
  } catch (err) {
    deps.logger.error({ err, eventId, userId: interaction.user.id }, 'Failed building NBA reveal view');
    await interaction.editReply({
      content: 'Could not load box score and graphs right now. Please try again in a moment.',
    });
  }
}
