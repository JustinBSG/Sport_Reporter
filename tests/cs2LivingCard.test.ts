import fs from 'node:fs';
import path from 'node:path';
import type { ActionRowBuilder, AttachmentBuilder, ButtonBuilder, EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { MatchEvaluator, type EmbedSender } from '../src/core/matchEvaluator.js';
import { assertNoSpoilerLeak, formatCs2LivingCardEmbed } from '../src/core/spoilerFormatter.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  handleCs2RevealButton,
  type Cs2RevealButtonInteraction,
} from '../src/discord/interactions/cs2Reveal.js';
import type { CanonicalMatch, LeagueProvider } from '../src/domain/types.js';
import { createEmptyCs2ChartAssets } from '../src/providers/cs2/cs2Assets.js';
import { parseDust2MatchHtml } from '../src/providers/cs2/cs2SeriesSummary.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');
const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');

function loadFixture() {
  return parseDust2MatchHtml(
    fs.readFileSync(path.join(FIXTURES_DIR, 'cs2-dust2-navi-furia-2026.html'), 'utf8'),
    'dust2:2400796'
  );
}

describe('CS2 Living Match Card and ephemeral Reveal button', () => {
  it('enforces zero spoiler leaks and uniform BO5 map slots mid-series and at final', () => {
    const full = loadFixture();
    const mid = {
      ...full,
      completed: false,
      mvp: null,
      teamA: { ...full.teamA, mapWins: 0, winner: false },
      teamB: { ...full.teamB, mapWins: 1, winner: false },
      maps: full.maps.slice(0, 1),
    };

    const meta = {
      tournamentName: full.tournamentName,
      homeName: full.teamA.name,
      awayName: full.teamB.name,
      scheduledStartUtc: full.scheduledStartUtc,
    };

    const midEmbed = formatCs2LivingCardEmbed(meta, mid, 'Map 1 Complete');
    const finalEmbed = formatCs2LivingCardEmbed(meta, full, 'Final');
    assertNoSpoilerLeak(midEmbed);
    assertNoSpoilerLeak(finalEmbed);

    const midMapsField = midEmbed.toJSON().fields?.find((f) => f.name === 'Series Maps')?.value ?? '';
    const finalMapsField = finalEmbed.toJSON().fields?.find((f) => f.name === 'Series Maps')?.value ?? '';
    expect(midMapsField.split('\n')).toHaveLength(5);
    expect(finalMapsField.split('\n')).toHaveLength(5);
    expect(midEmbed.toJSON().description).not.toContain('**MVP:**');
    expect(finalEmbed.toJSON().description).toContain('**MVP:** ||');
  });

  it('edits one Living Match Card in place across maps and replies ephemerally on Reveal', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);

    settingsRepo.setDefaultChannel('g1', 'chan-main', 'Justin');
    subRepo.addSubscription({
      guildId: 'g1',
      leagueCode: 'cs2',
      externalTeamId: 'navi',
      canonicalName: 'Natus Vincere',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const full = loadFixture();
    let currentSeries = {
      ...full,
      completed: false,
      mvp: null,
      teamA: { ...full.teamA, mapWins: 0, winner: false },
      teamB: { ...full.teamB, mapWins: 1, winner: false },
      maps: full.maps.slice(0, 1),
    };

    const baseMatch: CanonicalMatch = {
      leagueCode: 'cs2',
      source: 'cs2-dust2',
      externalMatchId: 'dust2:2400796',
      dedupKey: 'cs2:furia_vs_navi:83200',
      tournamentName: full.tournamentName,
      homeTeamId: 'navi',
      awayTeamId: 'furia',
      homeName: 'Natus Vincere',
      awayName: 'FURIA',
      scheduledStartUtc: full.scheduledStartUtc,
      status: 'IN_PROGRESS',
    };

    let currentMatch: CanonicalMatch = baseMatch;
    const provider: LeagueProvider = {
      name: 'cs2-hybrid',
      leagueCode: 'cs2',
      fetchSchedule: async () => [currentMatch],
      fetchActiveMatches: async () => [currentMatch],
      fetchPreGameRoster: async () => ({
        quality: 'unavailable',
        home: { teamId: 'navi', teamName: 'Natus Vincere', players: [] },
        away: { teamId: 'furia', teamName: 'FURIA', players: [] },
      }),
    };

    const sendWithComponents = vi.fn<
      (channelId: string, embed: EmbedBuilder, components: ActionRowBuilder<ButtonBuilder>[]) => Promise<string | null>
    >(async () => 'msg-living-cs2');
    const editEmbed = vi.fn<
      (channelId: string, messageId: string, embed: EmbedBuilder, components?: ActionRowBuilder<ButtonBuilder>[]) => Promise<string | null>
    >(async () => 'msg-living-cs2');
    const sender: EmbedSender = {
      sendEmbed: vi.fn(async () => 'msg-fallback'),
      sendEmbedWithComponents: sendWithComponents,
      editEmbed,
    };

    const evaluator = new MatchEvaluator(
      matchRepo,
      settingsRepo,
      sender,
      createLogger('silent'),
      { cs2SeriesSummaryFetcher: async () => currentSeries }
    );

    const now = new Date('2026-12-13T11:30:00.000Z');
    await evaluator.syncSchedule(provider, 7, now);

    // Map 1 complete -> posts initial Living Card
    await evaluator.evaluateActiveMatches('g1', provider, now);
    expect(sendWithComponents).toHaveBeenCalledTimes(1);
    expect(editEmbed).toHaveBeenCalledTimes(0);

    // Map 2 complete -> edits the same card in place
    currentSeries = {
      ...full,
      completed: false,
      mvp: null,
      teamA: { ...full.teamA, mapWins: 0, winner: false },
      teamB: { ...full.teamB, mapWins: 2, winner: false },
      maps: full.maps.slice(0, 2),
    };
    await evaluator.evaluateActiveMatches('g1', provider, new Date(now.getTime() + 60_000));
    expect(sendWithComponents).toHaveBeenCalledTimes(1);
    expect(editEmbed).toHaveBeenCalledTimes(1);

    // Final requires 2 consecutive FINAL polls
    currentSeries = full;
    currentMatch = {
      ...baseMatch,
      status: 'FINAL',
      result: {
        homeScore: 1,
        awayScore: 3,
        winnerTeamId: 'furia',
        winnerName: 'FURIA',
        isDraw: false,
      },
    };
    await evaluator.evaluateActiveMatches('g1', provider, new Date(now.getTime() + 120_000));
    const finalRes = await evaluator.evaluateActiveMatches('g1', provider, new Date(now.getTime() + 180_000));
    expect(finalRes.finalSent).toBe(1);
    expect(sendWithComponents).toHaveBeenCalledTimes(1);
    expect(editEmbed).toHaveBeenCalledTimes(2);

    // Ephemeral Reveal mid-series (omits MVP PNG)
    const liveReplies: Array<{ files?: AttachmentBuilder[] }> = [];
    const liveInteraction: Cs2RevealButtonInteraction = {
      customId: 'cs2_reveal:dust2:2400796',
      user: { id: 'u1' },
      deferReply: vi.fn(async () => undefined),
      editReply: vi.fn(async (payload) => {
        liveReplies.push(payload);
      }),
    };
    await handleCs2RevealButton(liveInteraction, {
      logger: createLogger('silent'),
      summaryFetcher: async () => ({ ...full, completed: false, mvp: null, maps: full.maps.slice(0, 1) }),
      assetsLoader: async () => createEmptyCs2ChartAssets(),
    });
    expect(liveReplies[0]?.files?.map((f) => f.name)).toEqual(['cs2-map-1.png']);

    // Ephemeral Reveal after series completion (4 map PNGs + MVP PNG)
    const finalReplies: Array<{ files?: AttachmentBuilder[] }> = [];
    const finalInteraction: Cs2RevealButtonInteraction = {
      customId: 'cs2_reveal:dust2:2400796',
      user: { id: 'u1' },
      deferReply: vi.fn(async () => undefined),
      editReply: vi.fn(async (payload) => {
        finalReplies.push(payload);
      }),
    };
    await handleCs2RevealButton(finalInteraction, {
      logger: createLogger('silent'),
      summaryFetcher: async () => full,
      assetsLoader: async () => createEmptyCs2ChartAssets(),
    });
    expect(finalReplies[0]?.files?.map((f) => f.name)).toEqual([
      'cs2-map-1.png',
      'cs2-map-2.png',
      'cs2-map-3.png',
      'cs2-map-4.png',
      'cs2-series-mvp.png',
    ]);

    db.close();
  });
});
