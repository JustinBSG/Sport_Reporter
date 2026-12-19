import type { AppLogger } from '../../core/logger.js';
import type {
  CanonicalMatch,
  CanonicalRoster,
  LeagueProvider,
  TrackedMatchRecord,
} from '../../domain/types.js';

export interface LolHybridProviderOptions {
  riotProvider: LeagueProvider;
  leaguepediaProvider: LeagueProvider;
  logger?: AppLogger;
  failoverThreshold?: number;
  leaguepediaActivePollCooldownMs?: number;
  nowProvider?: () => Date;
}

export interface LolHybridProvider extends LeagueProvider {
  isRiotDegraded(): boolean;
  getConsecutiveRiotFailures(): number;
}

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export function mergeLolMatches(
  leaguepediaMatches: readonly CanonicalMatch[],
  riotMatches: readonly CanonicalMatch[]
): CanonicalMatch[] {
  const byDedupKey = new Map<string, CanonicalMatch>();

  for (const match of leaguepediaMatches) {
    byDedupKey.set(match.dedupKey, match);
  }
  for (const match of riotMatches) {
    byDedupKey.set(match.dedupKey, match);
  }

  return Array.from(byDedupKey.values()).sort(
    (a, b) => Date.parse(a.scheduledStartUtc) - Date.parse(b.scheduledStartUtc)
  );
}

export function createLolHybridProvider(
  options: LolHybridProviderOptions
): LolHybridProvider {
  const failoverThreshold = Math.max(1, options.failoverThreshold ?? 3);
  const lpActiveCooldownMs = Math.max(0, options.leaguepediaActivePollCooldownMs ?? 120_000);
  const nowProvider = options.nowProvider ?? (() => new Date());
  const logger = options.logger;

  let riotConsecutiveFailures = 0;
  let failoverWarned = false;
  let lastLpActivePollMs = -Infinity;
  let cachedLpActiveMatches: CanonicalMatch[] = [];

  function recordRiotSuccess(): void {
    if (riotConsecutiveFailures > 0 || failoverWarned) {
      logger?.info(
        { previousFailures: riotConsecutiveFailures },
        'Riot LoL Esports API recovered; resuming primary official coverage'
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
        'Riot LoL Esports API hit failure threshold; failing over LoL coverage to Leaguepedia'
      );
      return;
    }

    logger?.warn(
      { consecutiveFailures: riotConsecutiveFailures, failoverThreshold, err: msg },
      'Riot LoL Esports API request failed; using Leaguepedia fallback data'
    );
  }

  async function fetchDualSourceMatches(
    operation: string,
    callRiot: () => Promise<CanonicalMatch[]>,
    callLeaguepedia: () => Promise<CanonicalMatch[]>
  ): Promise<CanonicalMatch[]> {
    const [riotSettled, lpSettled] = await Promise.allSettled([callRiot(), callLeaguepedia()]);

    if (riotSettled.status === 'fulfilled') {
      recordRiotSuccess();
    } else {
      recordRiotFailure(riotSettled.reason);
    }

    if (lpSettled.status === 'rejected') {
      logger?.warn(
        { operation, err: errorMessage(lpSettled.reason) },
        'Leaguepedia Cargo request failed'
      );
    }

    if (riotSettled.status === 'rejected' && lpSettled.status === 'rejected') {
      throw new Error(
        `Both LoL sources failed during ${operation}: Riot (${errorMessage(riotSettled.reason)}); Leaguepedia (${errorMessage(lpSettled.reason)})`
      );
    }

    const riotMatches = riotSettled.status === 'fulfilled' ? riotSettled.value : [];
    const lpMatches = lpSettled.status === 'fulfilled' ? lpSettled.value : [];
    return mergeLolMatches(lpMatches, riotMatches);
  }

  async function tryRoster(
    provider: LeagueProvider,
    match: TrackedMatchRecord
  ): Promise<CanonicalRoster | null> {
    try {
      const roster = await provider.fetchPreGameRoster(match);
      return roster.quality === 'unavailable' ? null : roster;
    } catch (err) {
      logger?.warn(
        { provider: provider.name, matchId: match.dedupKey, err: errorMessage(err) },
        'LoL roster fetch failed'
      );
      return null;
    }
  }

  return {
    name: 'lol-hybrid',
    leagueCode: 'lol',
    expectedRostersOnly:
      options.riotProvider.expectedRostersOnly && options.leaguepediaProvider.expectedRostersOnly,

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
        () => options.leaguepediaProvider.fetchSchedule(daysAhead)
      );
    },

    async fetchActiveMatches(matches: TrackedMatchRecord[]): Promise<CanonicalMatch[]> {
      if (matches.length === 0) {
        return [];
      }
      const nowMs = nowProvider().getTime();
      const shouldSkipLpCooldown =
        riotConsecutiveFailures < failoverThreshold &&
        lpActiveCooldownMs > 0 &&
        nowMs - lastLpActivePollMs < lpActiveCooldownMs;

      const riot = options.riotProvider.fetchActiveMatches(matches);
      if (shouldSkipLpCooldown) {
        try {
          const riotMatches = await riot;
          recordRiotSuccess();
          return mergeLolMatches(cachedLpActiveMatches, riotMatches);
        } catch {
          // Reuse the failed attempt below so a tick only counts once toward failover.
        }
      }

      const lpCall = async () => {
        const res = await options.leaguepediaProvider.fetchActiveMatches(matches);
        lastLpActivePollMs = nowProvider().getTime();
        cachedLpActiveMatches = res;
        return res;
      };

      return fetchDualSourceMatches('fetchActiveMatches', () => riot, lpCall);
    },

    async fetchPreGameRoster(match: TrackedMatchRecord): Promise<CanonicalRoster> {
      const preferLeaguepedia =
        match.source === 'lol-leaguepedia' || riotConsecutiveFailures >= failoverThreshold;

      const primary = preferLeaguepedia ? options.leaguepediaProvider : options.riotProvider;
      const secondary = preferLeaguepedia ? options.riotProvider : options.leaguepediaProvider;

      const primaryRoster = await tryRoster(primary, match);
      if (primaryRoster) {
        return primaryRoster;
      }

      const secondaryRoster = await tryRoster(secondary, match);
      if (secondaryRoster) {
        return secondaryRoster;
      }

      return {
        quality: 'unavailable',
        home: { teamId: match.homeTeamId, teamName: match.homeName, players: [] },
        away: { teamId: match.awayTeamId, teamName: match.awayName, players: [] },
        note: 'Pre-game roster unavailable from both Riot API and Leaguepedia.',
      };
    },
  };
}
