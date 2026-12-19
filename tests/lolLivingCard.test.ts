import fs from 'node:fs';
import path from 'node:path';
import type { AttachmentBuilder, EmbedBuilder } from 'discord.js';
import { MessageFlags } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { MatchEvaluator, type EmbedSender } from '../src/core/matchEvaluator.js';
import { assertNoSpoilerLeak, formatLolLivingCardEmbed } from '../src/core/spoilerFormatter.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  handleLolRevealButton,
  LOL_REVEAL_BUTTON_PREFIX,
  type LolRevealButtonInteraction,
} from '../src/discord/interactions/lolReveal.js';
import type { CanonicalMatch, LeagueProvider } from '../src/domain/types.js';
import { createEmptyLolChartAssets } from '../src/providers/lol/lolAssets.js';
import {
  fetchLolSeriesSummary,
  parseLolSeriesFromSources,
  type LolSeriesFixtureInput,
  type LolSeriesSummary,
} from '../src/providers/lol/lolSeriesSummary.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');
const FIXTURE_PATH = path.resolve(process.cwd(), 'tests/fixtures/lol-worlds-2026-blg-t1.json');

function loadFixture(): LolSeriesFixtureInput {
  return JSON.parse(fs.readFileSync(FIXTURE_PATH, 'utf8')) as LolSeriesFixtureInput;
}

describe('LoL BO3/BO5 Living Match Card & Ephemeral Reveal', () => {
  it('edits one Living Match Card in place across Game 1 -> Game 2 -> Final without spoiler leaks or premature MVP', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);

    settingsRepo.setDefaultChannel('guild-1', 'chan-lol', 'admin');
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 't1',
      canonicalName: 'T1',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const fixture = loadFixture();
    const baseMatch: CanonicalMatch = {
      leagueCode: 'lol',
      source: 'lol-riot',
      externalMatchId: '115660540726095121',
      dedupKey: 'lol:blg_vs_t1:83000',
      tournamentName: 'Worlds — Semifinals (BO5)',
      homeTeamId: 'blg',
      awayTeamId: 't1',
      homeName: 'Bilibili Gaming',
      awayName: 'T1',
      scheduledStartUtc: '2026-11-08T22:00:00Z',
      status: 'SCHEDULED',
    };

    const g1Series = parseLolSeriesFromSources({
      matchId: fixture.matchId,
      teams: fixture.teams,
      riotTimelines: fixture.riotTimelines,
      leaguepedia: {
        match: {
          ...fixture.leaguepedia?.match,
          Team1Score: '1',
          Team2Score: '0',
          Winner: null,
          MVP: null,
        },
        games: fixture.leaguepedia?.games?.slice(0, 1),
        players: fixture.leaguepedia?.players,
      },
    });
    const g2Series = parseLolSeriesFromSources({
      matchId: fixture.matchId,
      teams: fixture.teams,
      riotTimelines: fixture.riotTimelines,
      leaguepedia: {
        match: {
          ...fixture.leaguepedia?.match,
          Team1Score: '1',
          Team2Score: '1',
          Winner: null,
          MVP: null,
        },
        games: fixture.leaguepedia?.games?.slice(0, 2),
        players: fixture.leaguepedia?.players,
      },
    });
    const finalSeries = parseLolSeriesFromSources(fixture);

    // Seed an active scheduled match (avoid startup cutoff by updating state directly)
    matchRepo.upsertScheduledMatch(baseMatch, 'SCHEDULED');

    let currentStatus: CanonicalMatch = { ...baseMatch, status: 'IN_PROGRESS' };
    let currentSeries: LolSeriesSummary = g1Series;

    const provider: LeagueProvider = {
      name: 'lol-mock',
      leagueCode: 'lol',
      fetchSchedule: vi.fn(async () => [currentStatus]),
      fetchActiveMatches: vi.fn(async () => [currentStatus]),
      fetchPreGameRoster: vi.fn(async () => ({
        quality: 'unavailable' as const,
        home: { teamId: 'blg', teamName: 'Bilibili Gaming', players: [] },
        away: { teamId: 't1', teamName: 'T1', players: [] },
      })),
    };

    const sentWithComponents = vi.fn(async () => 'msg-living-lol-1');
    const edited = vi.fn(async () => 'msg-living-lol-1');
    const sender: EmbedSender = {
      sendEmbed: vi.fn(async () => 'msg-plain'),
      sendEmbedWithComponents: sentWithComponents,
      editEmbed: edited,
    };

    const evaluator = new MatchEvaluator(matchRepo, settingsRepo, sender, createLogger('silent'), {
      lolSeriesSummaryFetcher: vi.fn(async () => currentSeries),
    });

    // Poll 1: Game 1 finished -> sends initial Living Card
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-11-08T22:50:00Z'));
    expect(sentWithComponents).toHaveBeenCalledTimes(1);
    const card1 = (sentWithComponents.mock.calls[0] as unknown[])[1] as EmbedBuilder;
    assertNoSpoilerLeak(card1);
    expect(card1.toJSON().fields?.[0]?.value.split('\n')).toHaveLength(5);

    // Poll 2: Game 2 finished -> edits SAME living card message in place
    currentSeries = g2Series;
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-11-08T23:40:00Z'));
    expect(edited).toHaveBeenCalledTimes(1);
    expect((edited.mock.calls[0] as unknown[])[1]).toBe('msg-living-lol-1');

    // Reveal during mid-series: ONLY Game 1 & Game 2 PNGs, ZERO MVP PNG
    let midReply: { embeds?: EmbedBuilder[]; files?: AttachmentBuilder[] } | undefined;
    const midRevealInteraction: LolRevealButtonInteraction = {
      customId: `${LOL_REVEAL_BUTTON_PREFIX}115660540726095121`,
      user: { id: 'u1', username: 'Justin' },
      deferReply: vi.fn(async () => undefined),
      editReply: vi.fn(async (payload) => {
        midReply = payload;
      }),
    };
    await handleLolRevealButton(midRevealInteraction, {
      logger: createLogger('silent'),
      summaryFetcher: async () => g2Series,
      assetsLoader: async () => createEmptyLolChartAssets(),
    });
    expect(midReply?.files?.map((f) => f.name)).toEqual(['lol-game-1.png', 'lol-game-2.png']);

    // Two consecutive FINAL polls -> edits the same living card to Final
    currentStatus = {
      ...baseMatch,
      status: 'FINAL',
      result: {
        homeScore: 3,
        awayScore: 1,
        winnerTeamId: 'blg',
        winnerName: 'Bilibili Gaming',
        isDraw: false,
      },
    };
    currentSeries = finalSeries;
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-11-09T01:36:00Z'));
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-11-09T01:38:30Z'));

    expect(edited).toHaveBeenCalledTimes(2);
    const finalCard = (edited.mock.calls[1] as unknown[])[2] as EmbedBuilder;
    assertNoSpoilerLeak(finalCard);
    expect(finalCard.toJSON().title).toContain('Final Result');
    expect(finalCard.toJSON().fields?.[0]?.value.split('\n')).toHaveLength(5);

    // Final reveal returns all 4 game PNGs + 1 MVP PNG
    let deferredFlags: number | undefined;
    let finalReply: { embeds?: EmbedBuilder[]; files?: AttachmentBuilder[] } | undefined;
    const finalRevealInteraction: LolRevealButtonInteraction = {
      customId: `${LOL_REVEAL_BUTTON_PREFIX}115660540726095121`,
      user: { id: 'u1', username: 'Justin' },
      deferReply: vi.fn(async (p) => {
        deferredFlags = p.flags;
      }),
      editReply: vi.fn(async (payload) => {
        finalReply = payload;
      }),
    };
    await handleLolRevealButton(finalRevealInteraction, {
      logger: createLogger('silent'),
      summaryFetcher: async () => finalSeries,
      assetsLoader: async () => createEmptyLolChartAssets(),
    });
    expect(deferredFlags).toBe(MessageFlags.Ephemeral);
    expect(finalReply?.files?.map((f) => f.name)).toEqual([
      'lol-game-1.png',
      'lol-game-2.png',
      'lol-game-3.png',
      'lol-game-4.png',
      'lol-series-mvp.png',
    ]);

    // Check formatLolLivingCardEmbed uniformity for BO5
    const directCard = formatLolLivingCardEmbed(baseMatch, finalSeries, 'Final');
    assertNoSpoilerLeak(directCard);

    db.close();
  });

  it('skips unchanged map details and only samples timelines needed by the requested view', async () => {
    const fixture = loadFixture();
    const lp = fixture.leaguepedia!;
    const fetcher = vi.fn(async (url: string) => {
      if (url.includes('getEventDetails')) return fixture.eventDetails;
      if (url.includes('getTeams')) return { data: { teams: [] } };
      if (url.includes('/window/')) {
        return { frames: [{ rfc460Timestamp: '2026-11-08T22:00:00Z', blueTeam: {}, redTeam: {} }] };
      }
      const rows = url.includes('ScoreboardGames') ? lp.games! :
        url.includes('ScoreboardPlayers') ? lp.players! : [lp.match];
      return { cargoquery: rows.map((title) => ({ title })) };
    });
    const opts = {
      matchId: fixture.matchId, teamAId: 'blg', teamBId: 't1', leaguepediaPacingMs: 0, fetcher,
    };
    const cardOpts = { ...opts, forLivingCard: true };
    expect(await fetchLolSeriesSummary(cardOpts, () => false)).toBeNull();
    expect(fetcher).toHaveBeenCalledTimes(2);
    fetcher.mockClear();
    const card = await fetchLolSeriesSummary(cardOpts, (number) => number === 4);
    expect(fetcher).toHaveBeenCalledTimes(6);
    const match = { tournamentName: 'Worlds', homeName: 'BLG', awayName: 'T1', scheduledStartUtc: '2026-11-08T22:00Z' };
    const full = await fetchLolSeriesSummary(opts);
    expect(formatLolLivingCardEmbed(match, card!, 'Final').toJSON())
      .toEqual(formatLolLivingCardEmbed(match, full, 'Final').toJSON());
    expect(full.games.every((game) => game.goldTimeline.length > 0)).toBe(true);
    const single = await fetchLolSeriesSummary({ ...opts, gameNumber: 2 });
    expect(single.games.filter((game) => game.goldTimeline.length).map((g) => g.gameNumber)).toEqual([2]);
  });
});
