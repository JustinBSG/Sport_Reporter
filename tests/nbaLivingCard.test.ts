import fs from 'node:fs';
import path from 'node:path';
import type { ActionRowBuilder, AttachmentBuilder, ButtonBuilder, EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { MatchEvaluator, type EmbedSender } from '../src/core/matchEvaluator.js';
import { assertNoSpoilerLeak } from '../src/core/spoilerFormatter.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  handleNbaRevealButton,
  type NbaRevealButtonInteraction,
} from '../src/discord/interactions/nbaReveal.js';
import type { CanonicalMatch, LeagueProvider } from '../src/domain/types.js';
import { parseNbaGameSummary } from '../src/providers/espn/nbaSummary.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');
const FIXTURE_PATH = path.resolve(
  process.cwd(),
  'tests',
  'fixtures',
  'espn-nba-lakers-pelicans-20261215.json'
);

function loadLakersFixtureRaw(): unknown {
  return JSON.parse(fs.readFileSync(FIXTURE_PATH, 'utf8')) as unknown;
}

describe('NBA Quarter Living Match Card and Reveal button (Dec 15, 2026 LAL vs NOP)', () => {
  it('posts one Living Match Card at Q1 end, edits it in place at Halftime, Q3, and Final without spoiler leaks', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    try {
      const settingsRepo = new SettingsRepository(db);
      const subRepo = new SubscriptionRepository(db);
      const matchRepo = new MatchRepository(db);
      subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
      settingsRepo.setDefaultChannel('guild-1', 'chan-nba', 'Justin');

      subRepo.addSubscription({
        guildId: 'guild-1',
        leagueCode: 'nba',
        externalTeamId: '13',
        canonicalName: 'Los Angeles Lakers',
        addedById: 'u1',
        addedByName: 'Justin',
      });

      const baseMatch: CanonicalMatch = {
        leagueCode: 'nba',
        source: 'espn-nba',
        externalMatchId: '401910114',
        dedupKey: 'nba:401910114',
        tournamentName: 'NBA',
        homeTeamId: '13',
        awayTeamId: '3',
        homeName: 'Los Angeles Lakers',
        awayName: 'New Orleans Pelicans',
        scheduledStartUtc: '2026-12-15T03:00:00Z',
        status: 'SCHEDULED',
      };

      const fullSummary = parseNbaGameSummary(loadLakersFixtureRaw(), '401910114');
      let currentSnapshot: CanonicalMatch = { ...baseMatch };

      const provider: LeagueProvider = {
        name: 'espn-nba',
        leagueCode: 'nba',
        fetchSchedule: vi.fn(async () => [currentSnapshot]),
        fetchActiveMatches: vi.fn(async () => [currentSnapshot]),
        fetchPreGameRoster: vi.fn(async () => ({
          quality: 'confirmed',
          home: { teamId: '13', teamName: 'Los Angeles Lakers', players: [] },
          away: { teamId: '3', teamName: 'New Orleans Pelicans', players: [] },
        })),
      };

      const sentCards: Array<{ embed: EmbedBuilder; components: ActionRowBuilder<ButtonBuilder>[] }> =
        [];
      const editedCards: Array<{
        messageId: string;
        embed: EmbedBuilder;
        components?: ActionRowBuilder<ButtonBuilder>[];
      }> = [];

      const sender: EmbedSender = {
        sendEmbed: vi.fn(async () => 'pregame-msg-1'),
        sendEmbedWithComponents: vi.fn(async (_ch, embed, components) => {
          sentCards.push({ embed, components });
          return 'living-card-msg-99';
        }),
        editEmbed: vi.fn(async (_ch, messageId, embed, components) => {
          editedCards.push({ messageId, embed, components });
          return messageId;
        }),
      };

      let summaryStage = fullSummary;
      const evaluator = new MatchEvaluator(matchRepo, settingsRepo, sender, createLogger('silent'), {
        nbaSummaryFetcher: vi.fn(async () => summaryStage),
      });

      // Sync upcoming Lakers vs Pelicans match
      await evaluator.syncSchedule(provider, 7, new Date('2026-12-15T01:00:00Z'));

      // 1. End of Q1 -> creates the single Living Match Card
      summaryStage = {
        ...fullSummary,
        completed: false,
        period: 1,
        home: { ...fullSummary.home, score: 28, linescores: [28] },
        away: { ...fullSummary.away, score: 30, linescores: [30] },
      };
      currentSnapshot = {
        ...baseMatch,
        status: 'IN_PROGRESS',
        period: 1,
        displayClock: '0:00',
        statusDetailName: 'STATUS_END_PERIOD',
      };
      await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T03:35:00Z'));
      expect(sentCards).toHaveLength(1);
      expect(editedCards).toHaveLength(0);
      assertNoSpoilerLeak(sentCards[0]!.embed);
      expect(sentCards[0]!.embed.toJSON().description).toContain('End of Q1');
      expect(sentCards[0]!.components[0]!.toJSON().components[0]).toMatchObject({
        custom_id: 'nba_reveal:401910114',
        label: 'Reveal Box Score & Graphs',
      });

      // Duplicate Q1 poll does NOT re-edit or duplicate
      await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T03:37:00Z'));
      expect(editedCards).toHaveLength(0);

      // 2. Halftime -> edits message living-card-msg-99 in place
      summaryStage = {
        ...fullSummary,
        completed: false,
        period: 2,
        home: { ...fullSummary.home, score: 57, linescores: [28, 29] },
        away: { ...fullSummary.away, score: 55, linescores: [30, 25] },
      };
      currentSnapshot = {
        ...baseMatch,
        status: 'IN_PROGRESS',
        period: 2,
        displayClock: '0:00',
        statusDetailName: 'STATUS_HALFTIME',
      };
      await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T04:05:00Z'));
      expect(sentCards).toHaveLength(1);
      expect(editedCards).toHaveLength(1);
      expect(editedCards[0]?.messageId).toBe('living-card-msg-99');
      assertNoSpoilerLeak(editedCards[0]!.embed);
      expect(editedCards[0]!.embed.toJSON().description).toContain('Halftime');

      // 3. End of Q3 -> edits the same message
      currentSnapshot = {
        ...baseMatch,
        status: 'IN_PROGRESS',
        period: 3,
        displayClock: '0:00',
        statusDetailName: 'STATUS_END_PERIOD',
      };
      await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T04:40:00Z'));
      expect(editedCards).toHaveLength(2);

      // 4. Final Result (2 consecutive polls required) -> edits the same Living Card to Final
      summaryStage = fullSummary;
      currentSnapshot = {
        ...baseMatch,
        status: 'FINAL',
        period: 4,
        statusDetailName: 'STATUS_FINAL',
        result: {
          homeScore: 111,
          awayScore: 103,
          winnerTeamId: '13',
          winnerName: 'Los Angeles Lakers',
          isDraw: false,
        },
      };
      await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T05:15:00Z'));
      expect(editedCards).toHaveLength(2); // FINAL_PENDING

      const secondFinal = await evaluator.evaluateActiveMatches(
        'guild-1',
        provider,
        new Date('2026-12-15T05:16:00Z')
      );
      expect(secondFinal.finalSent).toBe(1);
      expect(editedCards).toHaveLength(3);
      expect(editedCards[2]?.messageId).toBe('living-card-msg-99');
      const finalJson = editedCards[2]!.embed.toJSON();
      expect(finalJson.title).toContain('Final Result');
      expect(finalJson.description).toContain('||Los Angeles Lakers wins — New Orleans Pelicans 103 - 111 Los Angeles Lakers||');
      assertNoSpoilerLeak(editedCards[2]!.embed);
    } finally {
      db.close();
    }
  });

  it('replies ephemerally with Box Score and 3 PNG charts when Reveal Box Score & Graphs button is clicked', async () => {
    const rawFixture = loadLakersFixtureRaw();
    let deferFlags: number | undefined;
    let editedPayload:
      | { content?: string; embeds?: EmbedBuilder[]; files?: AttachmentBuilder[] }
      | undefined;

    const interaction: NbaRevealButtonInteraction = {
      customId: 'nba_reveal:401910114',
      user: { id: 'u1', username: 'Justin' },
      deferReply: vi.fn(async (opts) => {
        deferFlags = opts.flags;
      }),
      editReply: vi.fn(async (payload) => {
        editedPayload = payload;
      }),
    };

    await handleNbaRevealButton(interaction, {
      logger: createLogger('silent'),
      fetcher: vi.fn(async () => rawFixture),
    });

    expect(deferFlags).toBeDefined();
    expect(editedPayload?.embeds).toHaveLength(1);
    expect(editedPayload?.embeds?.[0]?.toJSON().title).toContain(
      'New Orleans Pelicans 103 - 111 Los Angeles Lakers'
    );
    expect(editedPayload?.files?.map((f) => f.name)).toEqual([
      'nba-shot-chart.png',
      'nba-lead-chart.png',
      'nba-comparison-chart.png',
    ]);
  });
});
