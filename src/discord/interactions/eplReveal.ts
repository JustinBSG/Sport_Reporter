import {
  ActionRowBuilder,
  AttachmentBuilder,
  ButtonBuilder,
  ButtonStyle,
  MessageFlags,
  type EmbedBuilder,
} from 'discord.js';
import {
  renderEplMatchOverviewPng,
  renderEplMatchStatsPng,
} from '../../core/eplCharts.js';
import { formatEplMatchStatsEmbed } from '../../core/eplMatchFormatter.js';
import type { AppLogger } from '../../core/logger.js';
import {
  fetchEplMatchSummary,
  type EplMatchSummary,
} from '../../providers/espn/eplSummary.js';
import type { JsonFetcher } from '../../providers/http.js';

export const EPL_REVEAL_BUTTON_PREFIX = 'epl_reveal:';
const MAX_REVEAL_CACHE_ENTRIES = 10;
const REVEAL_CACHE_TTL_MS = 60_000;

interface CachedEplReveal {
  expiresAt: number;
  summary: EplMatchSummary;
  overviewPng: Buffer;
  statsPng: Buffer;
}

const completedEplRevealCache = new Map<string, CachedEplReveal>();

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
): ActionRowBuilder<ButtonBuilder> {
  const slug = competitionSlug?.trim();
  const suffix = slug && slug !== 'eng.1' ? `${slug}:${eventId}` : eventId;
  return new ActionRowBuilder<ButtonBuilder>().addComponents(
    new ButtonBuilder()
      .setCustomId(`${EPL_REVEAL_BUTTON_PREFIX}${suffix}`)
      .setLabel('Reveal Match Stats & Graphs')
      .setStyle(ButtonStyle.Secondary)
  );
}

export interface EplRevealButtonInteraction {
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

export interface EplRevealDeps {
  logger: AppLogger;
  fetcher?: JsonFetcher;
}

export function buildEplRevealPayload(
  summary: EplMatchSummary
): { embeds: [EmbedBuilder]; files: AttachmentBuilder[] } {
  const embed = formatEplMatchStatsEmbed(summary);
  const files = [
    new AttachmentBuilder(renderEplMatchOverviewPng(summary), {
      name: 'epl-match-overview.png',
    }),
    new AttachmentBuilder(renderEplMatchStatsPng(summary), {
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

  const cacheKey = `${target.competitionSlug}:${target.eventId}`;

  try {
    const canUseCache = !deps.fetcher;
    if (canUseCache) {
      const cached = completedEplRevealCache.get(cacheKey);
      if (cached) {
        if (cached.expiresAt > Date.now()) {
          await interaction.editReply({
            embeds: [formatEplMatchStatsEmbed(cached.summary)],
            files: [
              new AttachmentBuilder(cached.overviewPng, { name: 'epl-match-overview.png' }),
              new AttachmentBuilder(cached.statsPng, { name: 'epl-match-stats.png' }),
            ],
          });
          return;
        }
        completedEplRevealCache.delete(cacheKey);
      }
    }

    const summary = await fetchEplMatchSummary(target.eventId, {
      competitionSlug: target.competitionSlug,
      fetcher: deps.fetcher,
    });
    const embed = formatEplMatchStatsEmbed(summary);
    const overviewPng = renderEplMatchOverviewPng(summary);
    const statsPng = renderEplMatchStatsPng(summary);

    if (canUseCache && summary.completed) {
      if (completedEplRevealCache.size >= MAX_REVEAL_CACHE_ENTRIES) {
        const oldestKey = completedEplRevealCache.keys().next().value;
        if (oldestKey !== undefined) {
          completedEplRevealCache.delete(oldestKey);
        }
      }
      completedEplRevealCache.set(cacheKey, {
        expiresAt: Date.now() + REVEAL_CACHE_TTL_MS,
        summary,
        overviewPng,
        statsPng,
      });
    }

    await interaction.editReply({
      embeds: [embed],
      files: [
        new AttachmentBuilder(overviewPng, { name: 'epl-match-overview.png' }),
        new AttachmentBuilder(statsPng, { name: 'epl-match-stats.png' }),
      ],
    });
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
