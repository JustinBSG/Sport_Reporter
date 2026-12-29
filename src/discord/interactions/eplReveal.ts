import { AttachmentBuilder, MessageFlags, type EmbedBuilder } from 'discord.js';
import { formatEplMatchStatsEmbed } from '../../core/eplMatchFormatter.js';
import type { AppLogger } from '../../core/logger.js';
import {
  fetchEplMatchSummary,
  type EplMatchSummary,
} from '../../providers/espn/eplSummary.js';
import type { JsonFetcher } from '../../providers/http.js';
import { loadReveal, revealButton, type RevealInteraction } from './reveal.js';

export const EPL_REVEAL_BUTTON_PREFIX = 'epl_reveal:';

export function parseEplRevealTarget(
  customId: string
): { competitionSlug: string; eventId: string } | null {
  if (!customId.startsWith(EPL_REVEAL_BUTTON_PREFIX)) {
    return null;
  }
  const rest = customId.slice(EPL_REVEAL_BUTTON_PREFIX.length).trim();
  if (!rest) {
    return null;
  }
  const parts = rest.split(':').map((p) => p.trim()).filter(Boolean);
  if (parts.length >= 2) {
    return {
      competitionSlug: parts[0]!,
      eventId: parts[1]!,
    };
  }
  return {
    competitionSlug: 'eng.1',
    eventId: parts[0]!,
  };
}

export function buildEplRevealActionRow(
  eventId: string,
  competitionSlug?: string
) {
  const slug = competitionSlug?.trim();
  const suffix = slug && slug !== 'eng.1' ? `${slug}:${eventId}` : eventId;
  return revealButton(`${EPL_REVEAL_BUTTON_PREFIX}${suffix}`);
}

export type EplRevealButtonInteraction = RevealInteraction;

export interface EplRevealDeps {
  logger: AppLogger;
  fetcher?: JsonFetcher;
}

export async function buildEplRevealPayload(
  summary: EplMatchSummary
): Promise<{ embeds: [EmbedBuilder]; files: AttachmentBuilder[] }> {
  const { renderEplMatchOverviewPngAsync, renderEplMatchStatsPngAsync } =
    await import('../../core/eplCharts.js');
  const embed = formatEplMatchStatsEmbed(summary);
  const files = [
    new AttachmentBuilder(await renderEplMatchOverviewPngAsync(summary), {
      name: 'epl-match-overview.png',
    }),
    new AttachmentBuilder(await renderEplMatchStatsPngAsync(summary), {
      name: 'epl-match-stats.png',
    }),
  ];
  return { embeds: [embed], files };
}

export async function handleEplRevealButton(
  interaction: EplRevealButtonInteraction,
  deps: EplRevealDeps
): Promise<void> {
  const target = parseEplRevealTarget(interaction.customId);
  if (!target) {
    return;
  }

  await interaction.deferReply({ flags: MessageFlags.Ephemeral });

  const cacheKey = deps.fetcher ? undefined : `epl:${target.competitionSlug}:${target.eventId}`;
  try {
    const payload = await loadReveal(cacheKey, async () => {
      const summary = await fetchEplMatchSummary(target.eventId, {
        competitionSlug: target.competitionSlug,
        fetcher: deps.fetcher,
      });
      return { completed: summary.completed, payload: await buildEplRevealPayload(summary) };
    });
    await interaction.editReply(payload);
  } catch (err) {
    deps.logger.error(
      { err, eventId: target.eventId, competitionSlug: target.competitionSlug, userId: interaction.user.id },
      'Failed building EPL reveal view'
    );
    await interaction.editReply({
      content: 'Could not load match stats and graphs right now. Please try again in a moment.',
    });
  }
}
