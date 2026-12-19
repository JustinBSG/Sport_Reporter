import fs from 'node:fs';
import path from 'node:path';
import type { ActionRowBuilder, ButtonBuilder, EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { MatchEvaluator, type EmbedSender } from '../src/core/matchEvaluator.js';
import { assertNoSpoilerLeak, formatEplLivingCardEmbed } from '../src/core/spoilerFormatter.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { SettingsRepository } from '../src/db/repositories.js';
import {
  EPL_REVEAL_BUTTON_PREFIX,
  handleEplRevealButton,
} from '../src/discord/interactions/eplReveal.js';
import type { CanonicalMatch, LeagueProvider } from '../src/domain/types.js';
import { parseEplMatchSummary } from '../src/providers/espn/eplSummary.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');
const FIXTURE_PATH = path.resolve(
  process.cwd(),
  'tests/fixtures/espn-epl-arsenal-bournemouth-20261213.json'
);

describe('EPL Living Match Card & Ephemeral Reveal (Arsenal vs Bournemouth)', () => {
  it('edits one Living Match Card in place from Halftime to Final without spoiler leaks and replies ephemerally with 2 PNGs', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    settingsRepo.setDefaultChannel('guild-1', 'chan-epl', 'Justin');
    db.prepare(
      `INSERT INTO subscriptions (guild_id, league_code, external_team_id, canonical_name, added_by_id, added_by_name, created_at)
       VALUES (?, ?, ?, ?, ?, ?, ?)`
    ).run('guild-1', 'epl', '359', 'Arsenal', 'u1', 'Justin', '2026-12-12T00:00:00Z');

    const rawFixture = JSON.parse(fs.readFileSync(FIXTURE_PATH, 'utf8')) as unknown;
    const fullSummary = parseEplMatchSummary(rawFixture, '401878746');
    const htSummary = {
      ...fullSummary,
      completed: false,
      statusName: 'STATUS_HALFTIME',
      statusDetail: 'HT',
      home: { ...fullSummary.home, score: 1, winner: false },
      away: { ...fullSummary.away, score: 1, winner: false },
      keyEvents: fullSummary.keyEvents.filter((k) => k.minute <= 45),
    };

    const posted: Array<{ mode: 'send' | 'edit'; id: string; embed: EmbedBuilder; components: ActionRowBuilder<ButtonBuilder>[] }> = [];
    const sender: EmbedSender = {
      sendEmbed: vi.fn(async () => 'msg-plain'),
      sendEmbedWithComponents: vi.fn(async (_ch, embed, components) => {
        posted.push({ mode: 'send', id: 'msg-living-1', embed, components });
        return 'msg-living-1';
      }),
      editEmbed: vi.fn(async (_ch, id, embed, components = []) => {
        posted.push({ mode: 'edit', id, embed, components });
        return id;
      }),
    };

    let currentPhase: 'ht' | 'final' = 'ht';
    const baseMatch: CanonicalMatch = {
      leagueCode: 'epl',
      source: 'espn-epl',
      externalMatchId: '401878746',
      dedupKey: 'epl:401878746',
      tournamentName: 'English Premier League',
      homeTeamId: '359',
      awayTeamId: '349',
      homeName: 'Arsenal',
      awayName: 'AFC Bournemouth',
      scheduledStartUtc: '2026-12-13T14:00:00Z',
      status: 'IN_PROGRESS',
    };

    const provider: LeagueProvider = {
      name: 'espn-epl',
      leagueCode: 'epl',
      fetchSchedule: async () => [{ ...baseMatch, status: 'SCHEDULED' }],
      fetchActiveMatches: async () =>
        currentPhase === 'ht'
          ? [{ ...baseMatch, status: 'IN_PROGRESS', period: 1, statusDetailName: 'STATUS_HALFTIME' }]
          : [
              {
                ...baseMatch,
                status: 'FINAL',
                period: 2,
                statusDetailName: 'STATUS_FULL_TIME',
                result: {
                  homeScore: 4,
                  awayScore: 1,
                  winnerTeamId: '359',
                  winnerName: 'Arsenal',
                  isDraw: false,
                },
              },
            ],
      fetchPreGameRoster: async () => ({
        quality: 'unavailable',
        home: { teamId: '359', teamName: 'Arsenal', players: [] },
        away: { teamId: '349', teamName: 'AFC Bournemouth', players: [] },
      }),
    };

    const evaluator = new MatchEvaluator(matchRepo, settingsRepo, sender, createLogger('silent'), {
      eplSummaryFetcher: async () => (currentPhase === 'ht' ? htSummary : fullSummary),
    });

    await evaluator.syncSchedule(provider, 7, new Date('2026-12-13T13:00:00Z'));

    // Halftime -> sends Living Card #1
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-13T14:50:00Z'));
    expect(posted).toHaveLength(1);
    expect(posted[0]?.mode).toBe('send');
    assertNoSpoilerLeak(posted[0]!.embed);
    expect(posted[0]?.embed.toJSON().description).toContain('Halftime');

    // Full Time poll 1 (FINAL_PENDING) + poll 2 (confirmed FINAL) -> edits same message
    currentPhase = 'final';
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-13T15:52:00Z'));
    expect(posted).toHaveLength(1);
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-13T15:54:00Z'));
    expect(posted).toHaveLength(2);
    expect(posted[1]?.mode).toBe('edit');
    expect(posted[1]?.id).toBe('msg-living-1');
    assertNoSpoilerLeak(posted[1]!.embed);
    expect(posted[1]?.embed.toJSON().description).toContain('Arsenal 4 - 1 AFC Bournemouth');

    // Ephemeral Reveal interaction returns embed + 2 PNG buffers
    const directCard = formatEplLivingCardEmbed(baseMatch, fullSummary, 'Final');
    assertNoSpoilerLeak(directCard);

    const replies: Array<{ content?: string; embeds?: EmbedBuilder[]; files?: unknown[] }> = [];
    await handleEplRevealButton(
      {
        customId: `${EPL_REVEAL_BUTTON_PREFIX}401878746`,
        user: { id: 'u1', username: 'Justin' },
        deferReply: vi.fn(async () => undefined),
        editReply: vi.fn(async (payload) => {
          replies.push(payload);
        }),
      },
      {
        logger: createLogger('silent'),
        fetcher: async () => rawFixture,
      }
    );

    expect(replies).toHaveLength(1);
    expect(replies[0]?.embeds).toHaveLength(1);
    expect(replies[0]?.files).toHaveLength(2);
    db.close();
  });
});
