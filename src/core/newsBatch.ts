import type { NewsRepository, NewsStreamKey } from '../db/news.js';
import type { LeagueCode, TeamSubscription } from '../domain/types.js';
import { limitConcurrency } from '../providers/http.js';
import type { AppLogger } from './logger.js';
import {
  buildNewsFingerprintKeys,
  DIGEST_JITTER_TOLERANCE_MINUTES,
  DIGEST_WINDOW_HOURS,
  HOURLY_WATCH_JITTER_TOLERANCE_MINUTES,
  HOURLY_WATCH_WINDOW_HOURS,
  isWithinReportWindow,
  resolveNewsReportWindow,
  type NewsReportWindow,
} from './newsDedup.js';

const MS_PER_MINUTE = 60 * 1000;
const MS_PER_HOUR = 60 * MS_PER_MINUTE;

export type NewsReportMode = 'digest' | 'hourly_watch';

export function getNewsReportWindow(
  mode: NewsReportMode,
  now: Date,
  lastReportedAt?: string | null
): NewsReportWindow {
  if (mode === 'digest') {
    const defaultWindowMs = DIGEST_WINDOW_HOURS * MS_PER_HOUR;
    return resolveNewsReportWindow(now, lastReportedAt, {
      defaultWindowMs,
      maxLookbackMs: defaultWindowMs + DIGEST_JITTER_TOLERANCE_MINUTES * MS_PER_MINUTE,
    });
  }
  const defaultWindowMs = HOURLY_WATCH_WINDOW_HOURS * MS_PER_HOUR;
  return resolveNewsReportWindow(now, lastReportedAt, {
    defaultWindowMs,
    maxLookbackMs: defaultWindowMs + HOURLY_WATCH_JITTER_TOLERANCE_MINUTES * MS_PER_MINUTE,
  });
}

export function getStreamReportWindow(
  repo: NewsRepository,
  guildId: string,
  streamKey: NewsStreamKey,
  mode: NewsReportMode,
  now: Date
): NewsReportWindow {
  const state = repo.getReportState(guildId, streamKey);
  return getNewsReportWindow(mode, now, state?.lastReportedAt);
}

// All three leagues run together. Bound the combined load while keeping subscription order.
const newsSlot = limitConcurrency(8);

export function fetchTeamBatch<T>(
  subs: TeamSubscription[],
  load: (sub: TeamSubscription, index: number) => Promise<T>
): Promise<T[]> {
  return Promise.all(subs.map((sub, i) => newsSlot(() => load(sub, i))));
}

type Article = { itemKey: string; url: string | null; publishedAt: string }
  & ({ headline: string } | { title: string });

export function sortByPublishedAtDesc<T extends { publishedAt: string }>(items: readonly T[]): T[] {
  if (items.length === 0) {
    return [];
  }
  if (items.length === 1) {
    return [items[0]!];
  }
  const indexed = new Array<{ item: T; tsMs: number }>(items.length);
  for (let i = 0; i < items.length; i += 1) {
    const item = items[i]!;
    const ms = Date.parse(item.publishedAt);
    indexed[i] = { item, tsMs: Number.isNaN(ms) ? 0 : ms };
  }
  indexed.sort((a, b) => b.tsMs - a.tsMs);
  const result = new Array<T>(indexed.length);
  for (let i = 0; i < indexed.length; i += 1) {
    result[i] = indexed[i]!.item;
  }
  return result;
}

export type NewsRunLogParams =
  | {
      logger: AppLogger;
      guildId: string;
      league: LeagueCode;
      streamKey: NewsStreamKey;
      label: string;
      trackedTeams: number;
      outcome: 'skipped';
      reason: 'no_tracked_teams' | 'no_target_channel';
    }
  | {
      logger: AppLogger;
      guildId: string;
      league: LeagueCode;
      streamKey: NewsStreamKey;
      label: string;
      trackedTeams: number;
      channelId: string;
      window: NewsReportWindow;
      outcome: 'completed';
      sent: boolean;
      itemCount: number;
      embeds?: number;
      fetchSucceeded?: boolean;
    };

export function logNewsRunResult(params: NewsRunLogParams): void {
  const { logger, guildId, league, streamKey, label, trackedTeams } = params;

  if (params.outcome === 'skipped') {
    const payload = {
      guildId,
      league,
      streamKey,
      status: 'skipped' as const,
      reason: params.reason,
      trackedTeams,
      sent: false,
      itemCount: 0,
    };
    if (params.reason === 'no_target_channel') {
      logger.warn(payload, `Skipped ${label}: no target channel configured`);
    } else {
      logger.info(payload, `Skipped ${label}: no tracked teams`);
    }
    return;
  }

  const windowStart = new Date(params.window.startMs).toISOString();
  const windowEnd = new Date(params.window.endMs).toISOString();

  if (params.sent) {
    logger.info(
      {
        guildId,
        league,
        streamKey,
        channelId: params.channelId,
        status: 'ok',
        sent: true,
        itemCount: params.itemCount,
        embeds: params.embeds ?? 0,
        trackedTeams,
        windowStart,
        windowEnd,
      },
      `Dispatched ${label}`
    );
    return;
  }

  if (!params.fetchSucceeded) {
    logger.warn(
      {
        guildId,
        league,
        streamKey,
        channelId: params.channelId,
        status: 'failed',
        sent: false,
        itemCount: 0,
        trackedTeams,
        windowStart,
        windowEnd,
      },
      `Completed ${label}: all upstream fetches failed`
    );
    return;
  }

  logger.info(
    {
      guildId,
      league,
      streamKey,
      channelId: params.channelId,
      status: 'ok',
      sent: false,
      itemCount: 0,
      trackedTeams,
      windowStart,
      windowEnd,
    },
    `Completed ${label}: no new items in report window`
  );
}

export function newsFilter(
  league: LeagueCode,
  repo: NewsRepository,
  window: NewsReportWindow,
  seen = new Set<string>()
) {
  return (item: Article): string[] | null => {
    const { itemKey, url, publishedAt } = item;
    // Repeated feeds usually retain the original ID. Avoid URL parsing and hashing on that path.
    if (seen.has(itemKey) || !isWithinReportWindow(publishedAt, window) || repo.hasSeen(itemKey)) {
      return null;
    }
    const headline = 'headline' in item ? item.headline : item.title;
    const keys = buildNewsFingerprintKeys({ league, itemKey, url, headline });
    // The first key is the original ID, already checked above.
    if (keys.some((key) => seen.has(key)) || repo.hasSeenAny(keys, 1)) return null;
    for (const key of keys) seen.add(key);
    return keys;
  };
}
