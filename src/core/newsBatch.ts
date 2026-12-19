import type { NewsRepository } from '../db/news.js';
import type { LeagueCode, TeamSubscription } from '../domain/types.js';
import { limitConcurrency } from '../providers/http.js';
import { buildNewsFingerprintKeys, isWithinFreshnessWindow } from './newsDedup.js';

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

export function newsFilter(league: LeagueCode, repo: NewsRepository, now: Date, seen = new Set<string>()) {
  return (item: Article): string[] | null => {
    const { itemKey, url, publishedAt } = item;
    // Repeated feeds usually retain the original ID. Avoid URL parsing and hashing on that path.
    if (seen.has(itemKey) || !isWithinFreshnessWindow(publishedAt, now) || repo.hasSeen(itemKey)) {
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
