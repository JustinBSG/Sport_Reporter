import { Writable } from 'node:stream';
import { MessageFlags, type EmbedBuilder } from 'discord.js';
import pino from 'pino';
import { describe, expect, it, vi } from 'vitest';
import { LEAGUE_BRANDING } from '../src/core/leagueBranding.js';
import { createLogger } from '../src/core/logger.js';
import type { MatchEvaluator } from '../src/core/matchEvaluator.js';
import { AdaptiveScheduler } from '../src/core/scheduler.js';
import {
  buildNewsCheckSummaryEmbed,
  handleNewsCommand,
  newsCommandData,
  type NewsCheckLeagueOutcome,
  type NewsCommandInteraction,
} from '../src/discord/commands/news.js';
import { LEAGUE_CODES } from '../src/domain/types.js';

function createCapturingInfoLogger() {
  const entries: Array<Record<string, unknown>> = [];
  const dest = new Writable({
    write(chunk, _encoding, callback) {
      for (const line of chunk.toString('utf8').split(/\r?\n/)) {
        if (!line.trim()) continue;
        entries.push(JSON.parse(line) as Record<string, unknown>);
      }
      callback();
    },
  });
  return {
    logger: pino({ level: 'info', base: { service: 'sport-reporter' } }, dest),
    entries,
  };
}

function createMockInteraction(params: {
  guildId?: string | null;
  subcommand: string;
  league?: string | null;
}) {
  const replies: Array<{ content?: string; embeds?: EmbedBuilder[]; flags?: number }> = [];
  const defers: Array<{ flags?: number } | undefined> = [];
  const edits: Array<{ content?: string; embeds?: EmbedBuilder[] }> = [];
  const interaction: NewsCommandInteraction = {
    guildId: params.guildId === undefined ? 'guild-1' : params.guildId,
    user: { id: 'u1', username: 'Justin' },
    options: {
      getSubcommand: () => params.subcommand,
      getString: (name: string) => (name === 'league' ? (params.league ?? null) : null),
    },
    deferReply: vi.fn(async (opts) => {
      defers.push(opts);
    }),
    reply: vi.fn(async (opts) => {
      replies.push(opts);
    }),
    editReply: vi.fn(async (opts) => {
      edits.push(opts);
    }),
  };
  return { interaction, replies, defers, edits };
}

describe('/news slash command', () => {
  it('defines trades and digest subcommands with optional 5-league choices', () => {
    const json = newsCommandData.toJSON();
    expect(json.name).toBe('news');
    const subs = json.options ?? [];
    expect(subs.map((o) => o.name)).toEqual(['trades', 'digest']);
    for (const sub of subs) {
      const leagueOpt = (sub as { options?: Array<{ name: string; required?: boolean; choices?: Array<{ value: string }> }> }).options?.[0];
      expect(leagueOpt?.name).toBe('league');
      expect(leagueOpt?.required).toBe(false);
      expect(leagueOpt?.choices?.map((c) => c.value)).toEqual([...LEAGUE_CODES]);
    }
  });

  it('defers ephemerally, runs all 5 leagues for /news trades, formats every outcome, and logs info result', async () => {
    const { logger, entries } = createCapturingInfoLogger();
    const outcomes: NewsCheckLeagueOutcome[] = [
      { league: 'nba', trackedTeams: 1, sent: true, channelId: 'ch-news', itemCount: 3 },
      { league: 'epl', trackedTeams: 0, sent: false, channelId: null, itemCount: 0 },
      { league: 'lol', trackedTeams: 1, sent: false, channelId: 'ch-news', itemCount: 0 },
      { league: 'valorant', trackedTeams: 1, sent: false, channelId: null, itemCount: 0 },
      { league: 'cs2', trackedTeams: 2, sent: false, channelId: 'ch-news', itemCount: 0, error: 'HTTP 503 upstream' },
    ];
    const executeNewsCheck = vi.fn(async () => outcomes);
    const mock = createMockInteraction({ subcommand: 'trades' });

    await handleNewsCommand(mock.interaction, { executeNewsCheck, logger });

    expect(mock.defers).toEqual([{ flags: MessageFlags.Ephemeral }]);
    expect(executeNewsCheck).toHaveBeenCalledWith('guild-1', 'trades', LEAGUE_CODES);
    expect(mock.edits).toHaveLength(1);
    const embed = mock.edits[0]!.embeds![0]!.toJSON();
    expect(embed.title).toBe('Manual Check — Confirmed Trades, Transfers & Roster Moves');
    const results = embed.fields?.[0]?.value ?? '';
    expect(results).toContain('✅ **NBA** — Sent **3** new item(s) to <#ch-news>');
    expect(results).toContain('⏭️ **English Premier League** — Skipped (no tracked teams in this league)');
    expect(results).toContain('ℹ️ **LoL Esports** — Checked (1 tracked team(s)); no new items in report window');
    expect(results).toContain('⚠️ **Valorant Esports** — Skipped (no target news channel configured; run `/channel news`)');
    expect(results).toContain('❌ **CS2 Esports** — Failed: HTTP 503 upstream');
    expect(embed.description).toContain('**1** failed');
    expect(
      entries.some(
        (e) =>
          e.level === 30 &&
          e.operation === 'manual_news_check' &&
          e.kind === 'trades' &&
          e.league === 'all' &&
          e.status === 'partial_failure' &&
          e.sentLeagues === 1 &&
          e.totalItems === 3 &&
          e.failedLeagues === 1
      )
    ).toBe(true);
  });

  it('filters single-league /news trades and /news digest checks and uses league branding color', async () => {
    const logger = createLogger('silent');
    const executeNewsCheck = vi.fn(async (_guildId, kind, leagues) =>
      leagues.map((league: (typeof LEAGUE_CODES)[number]) => ({
        league,
        trackedTeams: 1,
        sent: kind === 'digest',
        channelId: 'ch-news',
        itemCount: kind === 'digest' ? 2 : 0,
      }))
    );

    const nbaTrades = createMockInteraction({ subcommand: 'trades', league: 'nba' });
    await handleNewsCommand(nbaTrades.interaction, { executeNewsCheck, logger });
    expect(executeNewsCheck).toHaveBeenLastCalledWith('guild-1', 'trades', ['nba']);
    const nbaEmbed = nbaTrades.edits[0]!.embeds![0]!.toJSON();
    expect(nbaEmbed.title).toBe('[NBA] Manual Check — Confirmed Trades & Signings');
    expect(nbaEmbed.color).toBe(LEAGUE_BRANDING.nba.color);

    const lolDigest = createMockInteraction({ subcommand: 'digest', league: 'lol' });
    await handleNewsCommand(lolDigest.interaction, { executeNewsCheck, logger });
    expect(executeNewsCheck).toHaveBeenLastCalledWith('guild-1', 'digest', ['lol']);
    const lolEmbed = lolDigest.edits[0]!.embeds![0]!.toJSON();
    expect(lolEmbed.title).toBe('[LoL Esports] Manual Check — Team News Digest');
    expect(lolEmbed.color).toBe(LEAGUE_BRANDING.lol.color);

    // Direct helper check for empty outcomes list
    const emptyEmbed = buildNewsCheckSummaryEmbed({
      kind: 'digest',
      requestedLeague: null,
      actorName: 'Justin',
      outcomes: [],
      durationMs: 1,
    }).toJSON();
    expect(emptyEmbed.fields?.[0]?.value).toBe('No leagues checked.');
  });

  it('rejects DMs and invalid leagues without calling executeNewsCheck', async () => {
    const logger = createLogger('silent');
    const executeNewsCheck = vi.fn(async () => []);

    const dm = createMockInteraction({ guildId: null, subcommand: 'trades' });
    await handleNewsCommand(dm.interaction, { executeNewsCheck, logger });
    expect(dm.replies[0]?.flags).toBe(MessageFlags.Ephemeral);
    expect(dm.replies[0]?.content).toContain('Discord server');

    const bad = createMockInteraction({ subcommand: 'digest', league: 'mlb' });
    await handleNewsCommand(bad.interaction, { executeNewsCheck, logger });
    expect(bad.replies[0]?.flags).toBe(MessageFlags.Ephemeral);
    expect(bad.replies[0]?.content).toContain('Invalid league');
    expect(executeNewsCheck).not.toHaveBeenCalled();
  });

  it('serializes manual runExclusiveNewsTask behind an in-flight hourly trade watch', async () => {
    const logger = createLogger('silent');
    const evaluator = {
      hasFastPollMatch: () => false,
      hasClosingNbaMatch: () => false,
    } as unknown as MatchEvaluator;

    const events: string[] = [];
    let releaseFirst!: () => void;
    const gate = new Promise<void>((resolve) => {
      releaseFirst = resolve;
    });

    const scheduler = new AdaptiveScheduler({
      guildId: 'guild-1',
      providers: [],
      evaluator,
      logger,
      onHourlyTradeWatch: async () => {
        events.push('hourly:start');
        await gate;
        events.push('hourly:end');
      },
    });

    const p1 = scheduler.runHourlyTradeWatch(new Date('2026-12-30T03:00:00Z'));
    const p2 = scheduler.runExclusiveNewsTask(async () => {
      events.push('manual:start');
      events.push('manual:end');
      return 'done';
    });

    await Promise.resolve();
    await Promise.resolve();
    expect(events).toEqual(['hourly:start']);

    releaseFirst();
    const [r1, r2] = await Promise.all([p1, p2]);
    expect(r1).toBe(true);
    expect(r2).toBe('done');
    expect(events).toEqual(['hourly:start', 'hourly:end', 'manual:start', 'manual:end']);
  });
});
