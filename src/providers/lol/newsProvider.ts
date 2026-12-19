import { createHash } from 'node:crypto';
import { fetchText, HttpFetchError, type TextFetcher } from '../http.js';
import { parseRssOrAtomEntries } from '../xml.js';

export const REDDIT_429_COOLDOWN_MS = 2 * 60 * 60 * 1000;
const REDDIT_USER_AGENT = 'SportReporterBot/2.1 (+https://github.com/JustinBSG/Sport_Reporter)';

const LOL_RUMOR_PATTERN =
  /\?|(\b(rumors?|rumours?|sources\s+say|in\s+talks|exploring|considering|could|might|tryout|leak|leaked|predicted)\b)/i;
const LOL_CONFIRMED_MOVE_PATTERN =
  /\b(official|officially|welcome|thank\s+you|signs?|signed|re-signs?|re-signed|joins?|joined|parts?\s+ways|departs?|leaves?|left|promoted|extends?|extended|contract|roster|transfer|acquired)\b/i;

let redditCooldownUntilMs = 0;

export function isHttp429Error(err: unknown): boolean {
  if (err instanceof HttpFetchError) {
    return err.status === 429;
  }
  const msg = err instanceof Error ? err.message : String(err);
  return /\b429\b/.test(msg);
}

export function isRedditOnCooldown(now: Date = new Date()): boolean {
  return now.getTime() < redditCooldownUntilMs;
}

export function markRedditRateLimited(now: Date = new Date()): void {
  redditCooldownUntilMs = now.getTime() + REDDIT_429_COOLDOWN_MS;
}

export function resetRedditCooldownForTests(): void {
  redditCooldownUntilMs = 0;
}

export interface LolNewsItem {
  itemKey: string;
  source: 'google_news' | 'reddit';
  headline: string;
  url: string | null;
  publishedAt: string;
}

function hashShort(input: string): string {
  return createHash('sha256').update(input).digest('hex').slice(0, 16);
}

function normalizeIsoTimestamp(raw: string | null): string {
  if (!raw) {
    return new Date(0).toISOString();
  }
  const ms = Date.parse(raw);
  return Number.isNaN(ms) ? new Date(0).toISOString() : new Date(ms).toISOString();
}

export function buildLolGoogleNewsQuery(teamName: string): string {
  const clean = teamName.replace(/"/g, '').trim();
  return `"${clean}" ("League of Legends" OR LCK OR LPL OR LEC OR LCS OR Worlds OR MSI)`;
}

export function buildLolRedditQuery(teamName: string, aliases: readonly string[] = []): string {
  const terms = Array.from(
    new Set([teamName, ...aliases.slice(0, 2)].map((t) => t.replace(/"/g, '').trim()).filter(Boolean))
  );
  return terms.map((t) => `"${t}"`).join(' OR ');
}

export function parseLolRssFeed(
  xml: string,
  source: 'google_news' | 'reddit',
  limit: number = 5
): LolNewsItem[] {
  const prefix = source === 'google_news' ? 'lol_gnews' : 'lol_reddit';
  return parseRssOrAtomEntries(xml, limit).map((entry) => ({
    itemKey: `${prefix}:${hashShort(entry.id)}`,
    source,
    headline: entry.title,
    url: entry.url,
    publishedAt: normalizeIsoTimestamp(entry.publishedRaw),
  }));
}

export async function fetchLolGoogleNewsRss(
  teamName: string,
  limit: number = 5,
  fetcher: TextFetcher = fetchText
): Promise<LolNewsItem[]> {
  const query = encodeURIComponent(buildLolGoogleNewsQuery(teamName));
  const url = `https://news.google.com/rss/search?q=${query}&hl=en-US&gl=US&ceid=US:en`;
  const xml = await fetcher(url);
  return parseLolRssFeed(xml, 'google_news', limit);
}

export async function fetchLolRedditRss(
  teamName: string,
  aliases: readonly string[] = [],
  limit: number = 5,
  fetcher: TextFetcher = fetchText
): Promise<LolNewsItem[]> {
  const query = encodeURIComponent(buildLolRedditQuery(teamName, aliases));
  const url = `https://www.reddit.com/r/leagueoflegends/search.rss?q=${query}&restrict_sr=1&sort=new&t=week`;
  const xml = await fetcher(url, { headers: { 'User-Agent': REDDIT_USER_AGENT } });
  return parseLolRssFeed(xml, 'reddit', limit);
}

export async function fetchLolSubredditNewRss(
  limit: number = 25,
  fetcher: TextFetcher = fetchText
): Promise<LolNewsItem[]> {
  const url = `https://www.reddit.com/r/leagueoflegends/new.rss?limit=${limit}`;
  const xml = await fetcher(url, { headers: { 'User-Agent': REDDIT_USER_AGENT } });
  return parseLolRssFeed(xml, 'reddit', limit);
}

function escapeRegExp(raw: string): string {
  return raw.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

export function filterLolNewsForTeam(
  items: readonly LolNewsItem[],
  teamName: string,
  aliases: readonly string[] = []
): LolNewsItem[] {
  const terms = Array.from(
    new Set([teamName, ...aliases].map((t) => t.trim()).filter((t) => t.length >= 2))
  );
  if (terms.length === 0) {
    return [];
  }
  const patterns = terms.map(
    (term) => new RegExp(`(^|[^a-z0-9])${escapeRegExp(term)}([^a-z0-9]|$)`, 'i')
  );
  return items.filter((item) => patterns.some((re) => re.test(item.headline)));
}

export function isConfirmedLolRosterMove(headline: string): boolean {
  const clean = headline.trim();
  if (!clean || LOL_RUMOR_PATTERN.test(clean)) {
    return false;
  }
  return LOL_CONFIRMED_MOVE_PATTERN.test(clean);
}
