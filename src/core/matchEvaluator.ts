import type { EmbedBuilder } from 'discord.js';
import type { AppLogger } from './logger.js';
import {
  assertNoSpoilerLeak,
  formatFinalResultEmbed,
  formatPreGameEmbed,
} from './spoilerFormatter.js';
import type { MatchRepository } from '../db/matches.js';
import type { SettingsRepository } from '../db/repositories.js';
import type {
  CanonicalMatch,
  CanonicalResult,
  LeagueCode,
  LeagueProvider,
  TrackedMatchRecord,
} from '../domain/types.js';

export interface EmbedSender {
  sendEmbed(channelId: string, embed: EmbedBuilder): Promise<string | null>;
}

const PRE_GAME_WINDOW_MS = 75 * 60 * 1000;
const LOL_EXPECTED_ROSTER_WINDOW_MS = 30 * 60 * 1000;
const FALLBACK_ROSTER_WINDOW_MS = 15 * 60 * 1000;
const STARTUP_SKIP_CUTOFF_MS = 2 * 60 * 60 * 1000;
const OVERRUN_TIMEOUT_MS = 6 * 60 * 60 * 1000;

const EXPECTED_DURATION_MS: Record<LeagueCode, number> = {
  nba: 4 * 60 * 60 * 1000,
  epl: 3 * 60 * 60 * 1000,
  lol: 5 * 60 * 60 * 1000,
};

function computeScoreSignature(result: CanonicalResult): string {
  return `${result.homeScore}-${result.awayScore}-${result.winnerTeamId ?? 'draw'}`;
}

function readPendingScoreSignature(lastPayloadJson: string): string | null {
  try {
    const parsed = JSON.parse(lastPayloadJson) as { pendingScoreSig?: unknown };
    return typeof parsed.pendingScoreSig === 'string' ? parsed.pendingScoreSig : null;
  } catch {
    return null;
  }
}

function isOldFinishedMatch(match: CanonicalMatch, nowMs: number, isInitialDbSeed: boolean): boolean {
  if (match.status !== 'FINAL') {
    return false;
  }
  if (isInitialDbSeed) {
    return true;
  }
  const startMs = Date.parse(match.scheduledStartUtc);
  if (Number.isNaN(startMs)) {
    return true;
  }
  const estimatedEndMs = startMs + EXPECTED_DURATION_MS[match.leagueCode];
  return nowMs - estimatedEndMs > STARTUP_SKIP_CUTOFF_MS;
}

export class MatchEvaluator {
  constructor(
    private readonly matchRepo: MatchRepository,
    private readonly settingsRepo: SettingsRepository,
    private readonly sender: EmbedSender,
    private readonly logger: AppLogger
  ) {}

  async syncSchedule(
    provider: LeagueProvider,
    daysAhead: number = 7,
    now: Date = new Date()
  ): Promise<number> {
    const isInitialDbSeed = this.matchRepo.countTrackedMatches() === 0;
    const matches = await provider.fetchSchedule(daysAhead);
    const nowMs = now.getTime();

    for (const match of matches) {
      const initialState = isOldFinishedMatch(match, nowMs, isInitialDbSeed)
        ? 'FINAL_SKIPPED'
        : 'SCHEDULED';
      this.matchRepo.upsertScheduledMatch(match, initialState);
    }

    return matches.length;
  }

  async evaluateActiveMatches(
    guildId: string,
    provider: LeagueProvider,
    now: Date = new Date()
  ): Promise<{ preGameSent: number; finalSent: number }> {
    const activeMatches = this.matchRepo.listActiveWindowMatches(guildId, provider.leagueCode, now);
    if (activeMatches.length === 0) {
      return { preGameSent: 0, finalSent: 0 };
    }

    const snapshots = await provider.fetchActiveMatches(activeMatches);
    const snapshotByDedup = new Map(snapshots.map((item) => [item.dedupKey, item]));
    const channelId = this.settingsRepo.resolveChannelForLeague(guildId, provider.leagueCode);

    if (!channelId) {
      this.logger.warn(
        { guildId, league: provider.leagueCode },
        'No destination channel configured for league; skipping alert dispatch'
      );
      return { preGameSent: 0, finalSent: 0 };
    }

    let preGameSent = 0;
    let finalSent = 0;
    const nowMs = now.getTime();

    for (const tracked of activeMatches) {
      const snapshot = snapshotByDedup.get(tracked.dedupKey);
      if (!snapshot) {
        const startMs = Date.parse(tracked.scheduledStartUtc);
        if (
          tracked.status === 'SCHEDULED' &&
          !Number.isNaN(startMs) &&
          nowMs > startMs + OVERRUN_TIMEOUT_MS
        ) {
          this.matchRepo.updateMatchState(
            tracked.dedupKey,
            'TIMED_OUT',
            tracked.finalConfirmCount,
            tracked.lastPayloadJson,
            now.toISOString()
          );
        }
        continue;
      }

      const sentPre = await this.maybeSendPreGame(
        guildId,
        channelId,
        provider,
        tracked,
        snapshot,
        nowMs
      );
      if (sentPre) {
        preGameSent += 1;
      }

      if (snapshot.status === 'POSTPONED' || snapshot.status === 'CANCELLED') {
        this.matchRepo.updateMatchState(
          tracked.dedupKey,
          snapshot.status,
          0,
          JSON.stringify(snapshot),
          now.toISOString()
        );
        continue;
      }

      if (snapshot.status === 'IN_PROGRESS') {
        this.matchRepo.updateMatchState(
          tracked.dedupKey,
          'IN_PROGRESS',
          0,
          JSON.stringify(snapshot),
          now.toISOString()
        );
        continue;
      }

      if (snapshot.status === 'FINAL' && snapshot.result) {
        const scoreSig = computeScoreSignature(snapshot.result);
        const prevSig = readPendingScoreSignature(tracked.lastPayloadJson);
        const isConfirmedSecondPoll =
          tracked.status === 'FINAL_PENDING' &&
          prevSig === scoreSig &&
          tracked.finalConfirmCount >= 1;

        if (!isConfirmedSecondPoll) {
          this.matchRepo.updateMatchState(
            tracked.dedupKey,
            'FINAL_PENDING',
            1,
            JSON.stringify({ pendingScoreSig: scoreSig }),
            now.toISOString()
          );
          continue;
        }

        if (
          !this.matchRepo.hasDispatchedEvent(
            guildId,
            channelId,
            tracked.dedupKey,
            'final_result'
          )
        ) {
          const embed = formatFinalResultEmbed(snapshot, snapshot.result);
          assertNoSpoilerLeak(embed);
          const messageId = await this.sender.sendEmbed(channelId, embed);
          this.matchRepo.recordDispatchedEvent(
            guildId,
            channelId,
            tracked.dedupKey,
            'final_result',
            messageId
          );
          finalSent += 1;
          this.logger.info(
            { guildId, channelId, dedupKey: tracked.dedupKey, league: provider.leagueCode },
            'Dispatched spoiler-safe final result'
          );
        }

        this.matchRepo.updateMatchState(
          tracked.dedupKey,
          'FINAL_SENT',
          2,
          JSON.stringify({ pendingScoreSig: scoreSig }),
          now.toISOString()
        );
      }
    }

    return { preGameSent, finalSent };
  }

  private async maybeSendPreGame(
    guildId: string,
    channelId: string,
    provider: LeagueProvider,
    tracked: TrackedMatchRecord,
    snapshot: CanonicalMatch,
    nowMs: number
  ): Promise<boolean> {
    if (snapshot.status !== 'SCHEDULED') {
      return false;
    }

    if (this.matchRepo.hasDispatchedEvent(guildId, channelId, tracked.dedupKey, 'pregame_roster')) {
      return false;
    }

    const startMs = Date.parse(tracked.scheduledStartUtc);
    if (Number.isNaN(startMs) || nowMs < startMs - PRE_GAME_WINDOW_MS) {
      return false;
    }

    const roster = await provider.fetchPreGameRoster(tracked);
    const expectedWindowMs =
      provider.leagueCode === 'lol' && roster.quality === 'expected'
        ? LOL_EXPECTED_ROSTER_WINDOW_MS
        : FALLBACK_ROSTER_WINDOW_MS;
    const inFallbackWindow = nowMs >= startMs - expectedWindowMs;

    if (roster.quality !== 'confirmed' && !inFallbackWindow) {
      return false;
    }

    const embed = formatPreGameEmbed(snapshot, roster);
    const messageId = await this.sender.sendEmbed(channelId, embed);
    this.matchRepo.recordDispatchedEvent(
      guildId,
      channelId,
      tracked.dedupKey,
      'pregame_roster',
      messageId
    );
    this.logger.info(
      {
        guildId,
        channelId,
        dedupKey: tracked.dedupKey,
        league: provider.leagueCode,
        rosterQuality: roster.quality,
      },
      'Dispatched pre-game roster alert'
    );
    return true;
  }
}
