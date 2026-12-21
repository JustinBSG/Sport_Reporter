import fs from 'node:fs';
import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { MatchEvaluator } from '../src/core/matchEvaluator.js';
import {
  assertNoSpoilerLeak,
  formatValorantLivingCardEmbed,
} from '../src/core/spoilerFormatter.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  handleValorantRevealButton,
  type ValorantRevealButtonInteraction,
} from '../src/discord/interactions/valorantReveal.js';
import type { CanonicalMatch, LeagueProvider } from '../src/domain/types.js';
import { createEmptyValorantChartAssets } from '../src/providers/valorant/valorantAssets.js';
import { parseVlrMatchHtml } from '../src/providers/valorant/valorantSeriesSummary.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');
const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');

describe('Valorant BO3/BO5 Living Match Card & Ephemeral Reveal', () => {
  it('enforces spoiler safety and uniform-length map slots across 2-0 and live states', () => {
    const html = fs.readFileSync(
      path.join(FIXTURES_DIR, 'valorant-vlr-100t-fnc-2026.html'),
      'utf8'
    );
    const full = parseVlrMatchHtml(html, { matchId: 'vlr:803557' });
    const live = {
      ...full,
      completed: false,
      mvp: null,
      maps: full.maps.slice(0, 1),
      teamA: { ...full.teamA, mapWins: 1, winner: false },
      teamB: { ...full.teamB, mapWins: 0, winner: false },
    };

    const meta = {
      tournamentName: full.tournamentName,
      homeName: full.teamA.name,
      awayName: full.teamB.name,
      scheduledStartUtc: full.scheduledStartUtc,
    };

    const liveEmbed = formatValorantLivingCardEmbed(meta, live, 'Map 1 Complete');
    const finalEmbed = formatValorantLivingCardEmbed(meta, full, 'Final');
    expect(() => assertNoSpoilerLeak(liveEmbed)).not.toThrow();
    expect(() => assertNoSpoilerLeak(finalEmbed)).not.toThrow();

    expect(liveEmbed.toJSON().description).not.toContain('**MVP:**');
    expect(finalEmbed.toJSON().description).toContain('**MVP:**');

    const liveMapField = liveEmbed.toJSON().fields?.[0]?.value ?? '';
    const finalMapField = finalEmbed.toJSON().fields?.[0]?.value ?? '';
    expect(liveMapField.split('\n')).toHaveLength(3);
    expect(finalMapField.split('\n')).toHaveLength(3);
  });

  it('edits one Living Match Card in place per map and after 2-poll FINAL confirmation', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);

    settingsRepo.setDefaultChannel('g1', 'ch-general', 'Justin');
    subRepo.addSubscription({
      guildId: 'g1',
      leagueCode: 'valorant',
      externalTeamId: '100t',
      canonicalName: '100 Thieves',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const html = fs.readFileSync(
      path.join(FIXTURES_DIR, 'valorant-vlr-100t-fnc-2026.html'),
      'utf8'
    );
    const full = parseVlrMatchHtml(html, { matchId: 'vlr:803557' });
    let currentSeries = {
      ...full,
      completed: false,
      mvp: null,
      maps: full.maps.slice(0, 1),
      teamA: { ...full.teamA, mapWins: 1, winner: false },
      teamB: { ...full.teamB, mapWins: 0, winner: false },
    };
    let currentMatch: CanonicalMatch = {
      leagueCode: 'valorant',
      source: 'valorant-vlr',
      externalMatchId: 'vlr:803557',
      dedupKey: 'valorant:100t_vs_fnc:83001',
      tournamentName: full.tournamentName,
      homeTeamId: '100t',
      awayTeamId: 'fnc',
      homeName: '100 Thieves',
      awayName: 'FNATIC',
      scheduledStartUtc: '2026-12-20T18:30:00Z',
      status: 'IN_PROGRESS',
    };

    const provider: LeagueProvider = {
      name: 'valorant-hybrid',
      leagueCode: 'valorant',
      expectedRostersOnly: true,
      fetchSchedule: async () => [currentMatch],
      fetchActiveMatches: async () => [currentMatch],
      fetchPreGameRoster: async () => ({
        quality: 'expected',
        home: { teamId: '100t', teamName: '100 Thieves', players: [{ name: 'vora' }] },
        away: { teamId: 'fnc', teamName: 'FNATIC', players: [{ name: 'kaajak' }] },
      }),
    };

    const sent: EmbedBuilder[] = [];
    const edited: EmbedBuilder[] = [];
    const evaluator = new MatchEvaluator(
      matchRepo,
      settingsRepo,
      {
        sendEmbed: vi.fn(async (_c, e) => { sent.push(e); return 'm-1'; }),
        sendEmbedWithComponents: vi.fn(async (_c, e) => { sent.push(e); return 'card-1'; }),
        editEmbed: vi.fn(async (_c, id, e) => { edited.push(e); return id; }),
      },
      createLogger('silent'),
      { valorantSeriesSummaryFetcher: async () => currentSeries }
    );

    await evaluator.syncSchedule(provider, 7, new Date('2026-12-20T18:00:00Z'));
    // Map 1 live poll creates Living Match Card
    await evaluator.evaluateActiveMatches('g1', provider, new Date('2026-12-20T19:15:00Z'));
    expect(sent).toHaveLength(1);
    expect(sent[0]?.toJSON().description).toContain('Map 1 Complete');

    // Final requires 2 consecutive FINAL polls and edits the same card
    currentSeries = full;
    currentMatch = {
      ...currentMatch,
      status: 'FINAL',
      result: { homeScore: 2, awayScore: 0, winnerTeamId: '100t', winnerName: '100 Thieves', isDraw: false },
    };
    await evaluator.evaluateActiveMatches('g1', provider, new Date('2026-12-20T20:00:00Z'));
    expect(edited).toHaveLength(0);
    await evaluator.evaluateActiveMatches('g1', provider, new Date('2026-12-20T20:01:00Z'));
    expect(edited).toHaveLength(1);
    expect(edited[0]?.toJSON().title).toContain('Final Result');
    expect(edited[0]?.toJSON().description).toContain('**MVP:**');

    // Ephemeral reveal button omits MVP mid-series and includes MVP when completed
    let liveReplyFiles: Array<{ name?: string | null }> = [];
    const liveInteraction: ValorantRevealButtonInteraction = {
      customId: 'valorant_reveal:vlr:803557',
      user: { id: 'u1' },
      deferReply: vi.fn(async () => undefined),
      editReply: vi.fn(async (payload) => {
        liveReplyFiles = (payload.files ?? []) as Array<{ name?: string | null }>;
      }),
    };
    await handleValorantRevealButton(liveInteraction, {
      logger: createLogger('silent'),
      summaryFetcher: async () => ({ ...full, completed: false, mvp: null, maps: full.maps.slice(0, 1) }),
      assetsLoader: async () => createEmptyValorantChartAssets(),
    });
    expect(liveReplyFiles.map((f) => f.name)).toEqual([
      'valorant-map-1-stats.png',
      'valorant-map-1-players.png',
    ]);

    let finalReplyFiles: Array<{ name?: string | null }> = [];
    const finalInteraction: ValorantRevealButtonInteraction = {
      ...liveInteraction,
      editReply: vi.fn(async (payload) => {
        finalReplyFiles = (payload.files ?? []) as Array<{ name?: string | null }>;
      }),
    };
    await handleValorantRevealButton(finalInteraction, {
      logger: createLogger('silent'),
      summaryFetcher: async () => full,
      assetsLoader: async () => createEmptyValorantChartAssets(),
    });
    expect(finalReplyFiles.map((f) => f.name)).toEqual([
      'valorant-map-1-stats.png',
      'valorant-map-1-players.png',
      'valorant-map-2-stats.png',
      'valorant-map-2-players.png',
      'valorant-series-mvp.png',
    ]);

    db.close();
  });
});
