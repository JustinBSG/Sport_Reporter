import type { NewsRepository, NewsStreamKey } from '../db/news.js';
import type { LeagueCode, TeamSubscription } from '../domain/types.js';
import { limitConcurrency } from '../providers/http.js';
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
