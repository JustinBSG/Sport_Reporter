import type { AppLogger } from '../../core/logger.js';
import type {
  CanonicalMatch,
  CanonicalRoster,
  LeagueProvider,
  TrackedMatchRecord,
} from '../../domain/types.js';

export interface Cs2HybridProviderOptions {
  dust2Provider: LeagueProvider;
  liquipediaProvider: LeagueProvider;
  logger?: AppLogger;
  failoverThreshold?: number;
  liquipediaActivePollCooldownMs?: number;
  nowProvider?: () => Date;
}

export interface Cs2HybridProvider extends LeagueProvider {
  isDust2Degraded(): boolean;
  getConsecutiveDust2Failures(): number;
}

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export function mergeCs2Matches(
  liquipediaMatches: readonly CanonicalMatch[],
  dust2Matches: readonly CanonicalMatch[]
): CanonicalMatch[] {
  const byDedupKey = new Map<string, CanonicalMatch>();
  for (const match of liquipediaMatches) {
    byDedupKey.set(match.dedupKey, match);
  }
  for (const match of dust2Matches) {
    byDedupKey.set(match.dedupKey, match);
  }
  return Array.from(byDedupKey.values()).sort(
    (a, b) => Date.parse(a.scheduledStartUtc) - Date.parse(b.scheduledStartUtc)
  );
}

export function createCs2HybridProvider(
  options: Cs2HybridProviderOptions
): Cs2HybridProvider {
  const failoverThreshold = Math.max(1, options.failoverThreshold ?? 3);
  const lpCooldownMs = Math.max(0, options.liquipediaActivePollCooldownMs ?? 120_000);
  const nowProvider = options.nowProvider ?? (() => new Date());
  const logger = options.logger;

  let dust2ConsecutiveFailures = 0;
  let failoverWarned = false;
  let lastLpActivePollMs = -Infinity;
  let cachedLpActiveMatches: CanonicalMatch[] = [];

  function recordDust2Success(): void {
    if (dust2ConsecutiveFailures > 0 || failoverWarned) {
      logger?.info(
        { previousFailures: dust2ConsecutiveFailures },
        'Dust2.us CS2 feed recovered; resuming primary coverage'
      );
    }
    dust2ConsecutiveFailures = 0;
    failoverWarned = false;
  }

  function recordDust2Failure(err: unknown): void {
    dust2ConsecutiveFailures += 1;
    const msg = errorMessage(err);
    if (dust2ConsecutiveFailures >= failoverThreshold && !failoverWarned) {
      failoverWarned = true;
      logger?.warn(
        { consecutiveFailures: dust2ConsecutiveFailures, failoverThreshold, err: msg },
        'Dust2.us CS2 feed hit failure threshold; failing over CS2 coverage to Liquipedia'
      );
      return;
    }
    logger?.warn(
      { consecutiveFailures: dust2ConsecutiveFailures, failoverThreshold, err: msg },
      'Dust2.us CS2 request failed; using Liquipedia fallback data'
    );
  }

  async function fetchDualSourceMatches(
    operation: string,
    callDust2: () => Promise<CanonicalMatch[]>,
    callLiquipedia: () => Promise<CanonicalMatch[]>
  ): Promise<CanonicalMatch[]> {
    const [dust2Settled, lpSettled] = await Promise.allSettled([callDust2(), callLiquipedia()]);

    if (dust2Settled.status === 'fulfilled') {
      recordDust2Success();
    } else {
      recordDust2Failure(dust2Settled.reason);
    }

    if (lpSettled.status === 'rejected') {
      logger?.warn(
        { operation, err: errorMessage(lpSettled.reason) },
        'Liquipedia CS2 request failed'
      );
    }

    if (dust2Settled.status === 'rejected' && lpSettled.status === 'rejected') {
      throw new Error(
        `Both CS2 sources failed during ${operation}: Dust2 (${errorMessage(dust2Settled.reason)}); Liquipedia (${errorMessage(lpSettled.reason)})`
      );
    }

    const dust2Matches = dust2Settled.status === 'fulfilled' ? dust2Settled.value : [];
    const lpMatches = lpSettled.status === 'fulfilled' ? lpSettled.value : [];
    return mergeCs2Matches(lpMatches, dust2Matches);
  }

  return {
    name: 'cs2-hybrid',
    leagueCode: 'cs2',
    expectedRostersOnly: true,

    isDust2Degraded(): boolean {
      return dust2ConsecutiveFailures >= failoverThreshold;
    },

    getConsecutiveDust2Failures(): number {
      return dust2ConsecutiveFailures;
    },

    async fetchSchedule(daysAhead: number): Promise<CanonicalMatch[]> {
      return fetchDualSourceMatches(
        'fetchSchedule',
        () => options.dust2Provider.fetchSchedule(daysAhead),
        () => options.liquipediaProvider.fetchSchedule(daysAhead)
      );
    },

    async fetchActiveMatches(matches: TrackedMatchRecord[]): Promise<CanonicalMatch[]> {
      if (matches.length === 0) return [];
      const nowMs = nowProvider().getTime();
      const shouldSkipLp =
        dust2ConsecutiveFailures < failoverThreshold &&
        lpCooldownMs > 0 &&
        nowMs - lastLpActivePollMs < lpCooldownMs;

      const dust2 = options.dust2Provider.fetchActiveMatches(matches);
      if (shouldSkipLp) {
        try {
          const dust2Matches = await dust2;
          recordDust2Success();
          return mergeCs2Matches(cachedLpActiveMatches, dust2Matches);
        } catch {
          // Reuse failed attempt below so one tick counts once toward failover.
        }
      }

      const lpCall = async () => {
        const res = await options.liquipediaProvider.fetchActiveMatches(matches);
        lastLpActivePollMs = nowProvider().getTime();
        cachedLpActiveMatches = res;
        return res;
      };

      return fetchDualSourceMatches('fetchActiveMatches', () => dust2, lpCall);
    },

    async fetchPreGameRoster(match: TrackedMatchRecord): Promise<CanonicalRoster> {
      try {
        const roster = await options.dust2Provider.fetchPreGameRoster(match);
        if (roster.quality !== 'unavailable') return roster;
      } catch (err) {
        logger?.warn(
          { provider: options.dust2Provider.name, matchId: match.dedupKey, err: errorMessage(err) },
          'Dust2.us pre-game roster fetch failed'
        );
      }

      try {
        const fallback = await options.liquipediaProvider.fetchPreGameRoster(match);
        if (fallback.quality !== 'unavailable') return fallback;
      } catch (err) {
        logger?.warn(
          {
            provider: options.liquipediaProvider.name,
            matchId: match.dedupKey,
            err: errorMessage(err),
          },
          'Liquipedia pre-game roster fetch failed'
        );
      }

      return {
        quality: 'unavailable',
        home: { teamId: match.homeTeamId, teamName: match.homeName, players: [] },
        away: { teamId: match.awayTeamId, teamName: match.awayName, players: [] },
        note: 'Pre-game roster unavailable from Dust2.us and Liquipedia.',
      };
    },
  };
}
