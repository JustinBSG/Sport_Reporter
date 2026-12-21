import type { AppLogger } from '../../core/logger.js';
import type {
  CanonicalMatch,
  CanonicalRoster,
  LeagueProvider,
  TrackedMatchRecord,
} from '../../domain/types.js';

export interface ValorantHybridProviderOptions {
  riotProvider: LeagueProvider;
  vlrProvider: LeagueProvider;
  logger?: AppLogger;
  failoverThreshold?: number;
  vlrActivePollCooldownMs?: number;
  nowProvider?: () => Date;
}

export interface ValorantHybridProvider extends LeagueProvider {
  isRiotDegraded(): boolean;
  getConsecutiveRiotFailures(): number;
}

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export function mergeValorantMatches(
  vlrMatches: readonly CanonicalMatch[],
  riotMatches: readonly CanonicalMatch[]
): CanonicalMatch[] {
  const byDedupKey = new Map<string, CanonicalMatch>();
  for (const match of vlrMatches) {
    byDedupKey.set(match.dedupKey, match);
  }
  for (const match of riotMatches) {
    byDedupKey.set(match.dedupKey, match);
  }
  return Array.from(byDedupKey.values()).sort(
    (a, b) => Date.parse(a.scheduledStartUtc) - Date.parse(b.scheduledStartUtc)
  );
}

export function createValorantHybridProvider(
  options: ValorantHybridProviderOptions
): ValorantHybridProvider {
  const failoverThreshold = Math.max(1, options.failoverThreshold ?? 3);
  const vlrCooldownMs = Math.max(0, options.vlrActivePollCooldownMs ?? 120_000);
  const nowProvider = options.nowProvider ?? (() => new Date());
  const logger = options.logger;

  let riotConsecutiveFailures = 0;
  let failoverWarned = false;
  let lastVlrActivePollMs = -Infinity;
  let cachedVlrActiveMatches: CanonicalMatch[] = [];

  function recordRiotSuccess(): void {
    if (riotConsecutiveFailures > 0 || failoverWarned) {
      logger?.info(
        { previousFailures: riotConsecutiveFailures },
        'Riot Valorant Esports API recovered; resuming primary official coverage'
      );
    }
    riotConsecutiveFailures = 0;
    failoverWarned = false;
  }

  function recordRiotFailure(err: unknown): void {
    riotConsecutiveFailures += 1;
    const msg = errorMessage(err);
    if (riotConsecutiveFailures >= failoverThreshold && !failoverWarned) {
      failoverWarned = true;
      logger?.warn(
        { consecutiveFailures: riotConsecutiveFailures, failoverThreshold, err: msg },
        'Riot Valorant Esports API hit failure threshold; failing over Valorant coverage to VLR.gg'
      );
      return;
    }
    logger?.warn(
      { consecutiveFailures: riotConsecutiveFailures, failoverThreshold, err: msg },
      'Riot Valorant Esports API request failed; using VLR.gg fallback data'
    );
  }

  async function fetchDualSourceMatches(
    operation: string,
    callRiot: () => Promise<CanonicalMatch[]>,
    callVlr: () => Promise<CanonicalMatch[]>
  ): Promise<CanonicalMatch[]> {
    const [riotSettled, vlrSettled] = await Promise.allSettled([callRiot(), callVlr()]);

    if (riotSettled.status === 'fulfilled') {
      recordRiotSuccess();
    } else {
      recordRiotFailure(riotSettled.reason);
    }

    if (vlrSettled.status === 'rejected') {
      logger?.warn({ operation, err: errorMessage(vlrSettled.reason) }, 'VLR.gg request failed');
    }

    if (riotSettled.status === 'rejected' && vlrSettled.status === 'rejected') {
      throw new Error(
        `Both Valorant sources failed during ${operation}: Riot (${errorMessage(riotSettled.reason)}); VLR (${errorMessage(vlrSettled.reason)})`
      );
    }

    const riotMatches = riotSettled.status === 'fulfilled' ? riotSettled.value : [];
    const vlrMatches = vlrSettled.status === 'fulfilled' ? vlrSettled.value : [];
    return mergeValorantMatches(vlrMatches, riotMatches);
  }

  return {
    name: 'valorant-hybrid',
    leagueCode: 'valorant',
    expectedRostersOnly: true,

    isRiotDegraded(): boolean {
      return riotConsecutiveFailures >= failoverThreshold;
    },

    getConsecutiveRiotFailures(): number {
      return riotConsecutiveFailures;
    },

    async fetchSchedule(daysAhead: number): Promise<CanonicalMatch[]> {
      return fetchDualSourceMatches(
        'fetchSchedule',
        () => options.riotProvider.fetchSchedule(daysAhead),
        () => options.vlrProvider.fetchSchedule(daysAhead)
      );
    },

    async fetchActiveMatches(matches: TrackedMatchRecord[]): Promise<CanonicalMatch[]> {
      if (matches.length === 0) return [];
      const nowMs = nowProvider().getTime();
      const shouldSkipVlr =
        riotConsecutiveFailures < failoverThreshold &&
        vlrCooldownMs > 0 &&
        nowMs - lastVlrActivePollMs < vlrCooldownMs;

      const riot = options.riotProvider.fetchActiveMatches(matches);
      if (shouldSkipVlr) {
        try {
          const riotMatches = await riot;
          recordRiotSuccess();
          return mergeValorantMatches(cachedVlrActiveMatches, riotMatches);
        } catch {
          // Reuse failed attempt below so one tick counts once toward failover.
        }
      }

      const vlrCall = async () => {
        const res = await options.vlrProvider.fetchActiveMatches(matches);
        lastVlrActivePollMs = nowProvider().getTime();
        cachedVlrActiveMatches = res;
        return res;
      };

      return fetchDualSourceMatches('fetchActiveMatches', () => riot, vlrCall);
    },

    async fetchPreGameRoster(match: TrackedMatchRecord): Promise<CanonicalRoster> {
      try {
        const roster = await options.vlrProvider.fetchPreGameRoster(match);
        if (roster.quality !== 'unavailable') return roster;
      } catch (err) {
        logger?.warn(
          { provider: options.vlrProvider.name, matchId: match.dedupKey, err: errorMessage(err) },
          'VLR pre-game roster fetch failed'
        );
      }
      return {
        quality: 'unavailable',
        home: { teamId: match.homeTeamId, teamName: match.homeName, players: [] },
        away: { teamId: match.awayTeamId, teamName: match.awayName, players: [] },
        note: 'Pre-game roster unavailable from VLR.gg.',
      };
    },
  };
}
