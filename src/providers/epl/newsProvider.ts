import { createHash } from 'node:crypto';
import { z } from 'zod';
import { fetchJson, fetchText, type JsonFetcher, type TextFetcher } from '../http.js';
import { isHttp429Error } from '../lol/newsProvider.js';
import { extractAtomLinkHref, extractXmlTag } from '../xml.js';

const EPL_NEWS_URL = 'https://site.api.espn.com/apis/site/v2/sports/soccer/eng.1/news';
const REDDIT_SOCCER_NEW_RSS_URL = 'https://www.reddit.com/r/soccer/new.rss';
const REDDIT_USER_AGENT = 'SportReporterBot/2.1 (+https://github.com/JustinBSG/Sport_Reporter)';

export const SOCCER_REDDIT_429_COOLDOWN_MS = 2 * 60 * 60 * 1000;

const EPL_RUMOR_OR_NON_FACT_PATTERN =
  /\?|(\b(rumors?|rumours?|gossip|transfer\s+talk|linked\s+with|interested\s+in|monitoring|exploring|targeting|eyeing|considering|could|might|may|would|reportedly\s+in\s+talks|power\s+rankings)\b)/i;
const EPL_CONFIRMED_TRANSFER_PATTERN =
  /\b(official|officially|signs?|signed|signing|re-signs?|re-signed|joins?|joined|completes?\s+(?:move|signing|transfer|loan)|loan\s+deal|contract\s+extension|extends?|extended|agrees?\s+to|agreed\s+to|appointed|named\s+manager|sacked|departs?|released|unveiled|welcome)\b/i;

let soccerRedditCooldownUntilMs = 0;

export { isHttp429Error };

export function isSoccerRedditOnCooldown(now: Date = new Date()): boolean {
  return now.getTime() < soccerRedditCooldownUntilMs;
}

export function markSoccerRedditRateLimited(now: Date = new Date()): void {
  soccerRedditCooldownUntilMs = now.getTime() + SOCCER_REDDIT_429_COOLDOWN_MS;
}

export function resetSoccerRedditCooldownForTests(): void {
  soccerRedditCooldownUntilMs = 0;
}

const espnEplNewsSchema = z.object({
  articles: z
    .array(
      z.object({
        id: z.union([z.string(), z.number()]).optional(),
        dataSourceIdentifier: z.string().optional(),
        byline: z.string().nullable().optional(),
        type: z.string().optional(),
        headline: z.string(),
        description: z.string().optional(),
        published: z.string(),
        links: z
          .object({
            web: z
              .object({
                href: z.string().optional(),
              })
              .optional(),
          })
          .optional(),
      })
    )
    .default([]),
});

export interface EplNewsItem {
  itemKey: string;
  source: 'espn' | 'espn_transfer' | 'reddit' | 'google_news';
  headline: string;
  url: string | null;
  publishedAt: string;
}

function hashShort(input: string): string {
  return createHash('sha256').update(input).digest('hex').slice(0, 16);
}

function normalizeIsoTimestamp(raw: string | null | undefined): string {
  if (!raw) {
    return new Date(0).toISOString();
  }
  const ms = Date.parse(raw);
  return Number.isNaN(ms) ? new Date(0).toISOString() : new Date(ms).toISOString();
}

function escapeRegExp(raw: string): string {
  return raw.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

export function isConfirmedEplTransferHeadline(headline: string): boolean {
  const clean = headline.trim();
  if (!clean || EPL_RUMOR_OR_NON_FACT_PATTERN.test(clean)) {
    return false;
  }
  return EPL_CONFIRMED_TRANSFER_PATTERN.test(clean);
}

export function parseEplTeamNews(teamId: string, raw: unknown): EplNewsItem[] {
  const parsed = espnEplNewsSchema.parse(raw);
  return parsed.articles.map((article) => {
    const stableId =
      article.id !== undefined
        ? String(article.id)
        : (article.dataSourceIdentifier ?? hashShort(article.headline));
    return {
      itemKey: `epl_news:${teamId}:${stableId}`,
      source: 'espn',
      headline: article.headline.trim(),
      url: article.links?.web?.href ?? null,
      publishedAt: normalizeIsoTimestamp(article.published),
    };
  });
}

export async function fetchEplTeamNews(
  teamId: string,
  limit: number = 8,
  fetcher: JsonFetcher = fetchJson
): Promise<EplNewsItem[]> {
  const url = `${EPL_NEWS_URL}?team=${encodeURIComponent(teamId)}&limit=${limit}`;
  const raw = await fetcher(url);
  return parseEplTeamNews(teamId, raw);
}

export function parseEplConfirmedTransfers(raw: unknown): EplNewsItem[] {
  const parsed = espnEplNewsSchema.parse(raw);
  const items: EplNewsItem[] = [];

  for (const article of parsed.articles) {
    const articleType = article.type?.trim();
    if (articleType && articleType !== 'HeadlineNews' && articleType !== 'Story') {
      continue;
    }
    const headline = article.headline.trim();
    if (!isConfirmedEplTransferHeadline(headline)) {
      continue;
    }
    const stableId =
      article.id !== undefined
        ? String(article.id)
        : (article.dataSourceIdentifier ?? hashShort(headline));
    items.push({
      itemKey: `epl_transfer:${stableId}`,
      source: 'espn_transfer',
      headline,
      url: article.links?.web?.href ?? null,
      publishedAt: normalizeIsoTimestamp(article.published),
    });
  }

  return items;
}

export async function fetchEplConfirmedTransfers(
  limit: number = 50,
  fetcher: JsonFetcher = fetchJson
): Promise<EplNewsItem[]> {
  const url = `${EPL_NEWS_URL}?limit=${limit}`;
  const raw = await fetcher(url);
  return parseEplConfirmedTransfers(raw);
}

export function parseEplRssFeed(
  xml: string,
  source: 'reddit' | 'google_news',
  limit: number = 10
): EplNewsItem[] {
  const items: EplNewsItem[] = [];
  const prefix = source === 'google_news' ? 'epl_gnews' : 'epl_reddit';

  const rssItemRegex = /<item\b[^>]*>([\s\S]*?)<\/item>/gi;
  let match: RegExpExecArray | null;
  while ((match = rssItemRegex.exec(xml)) !== null && items.length < limit) {
    const block = match[1] ?? '';
    const title = extractXmlTag(block, 'title');
    if (!title) continue;
    const url = extractXmlTag(block, 'link');
    const pubDate = extractXmlTag(block, 'pubDate');
    const guid = extractXmlTag(block, 'guid') ?? url ?? title;
    items.push({
      itemKey: `${prefix}:${hashShort(guid)}`,
      source,
      headline: title,
      url,
      publishedAt: normalizeIsoTimestamp(pubDate),
    });
  }

  if (items.length > 0) {
    return items;
  }

  const atomEntryRegex = /<entry\b[^>]*>([\s\S]*?)<\/entry>/gi;
  while ((match = atomEntryRegex.exec(xml)) !== null && items.length < limit) {
    const block = match[1] ?? '';
    const title = extractXmlTag(block, 'title');
    if (!title) continue;
    const url = extractAtomLinkHref(block) ?? extractXmlTag(block, 'link');
    const updated = extractXmlTag(block, 'updated') ?? extractXmlTag(block, 'published');
    const entryId = extractXmlTag(block, 'id') ?? url ?? title;
    items.push({
      itemKey: `${prefix}:${hashShort(entryId)}`,
      source,
      headline: title,
      url,
      publishedAt: normalizeIsoTimestamp(updated),
    });
  }

  return items;
}

export async function fetchSoccerSubredditNewRss(
  limit: number = 25,
  fetcher: TextFetcher = fetchText
): Promise<EplNewsItem[]> {
  const url = `${REDDIT_SOCCER_NEW_RSS_URL}?limit=${limit}`;
  const xml = await fetcher(url, { headers: { 'User-Agent': REDDIT_USER_AGENT } });
  return parseEplRssFeed(xml, 'reddit', limit);
}

export function buildEplGoogleNewsQuery(teamName: string): string {
  const clean = teamName.replace(/"/g, '').trim();
  return `"${clean}" ("Premier League" OR "Champions League" OR "FA Cup" OR "Carabao Cup")`;
}

export async function fetchEplGoogleNewsRss(
  teamName: string,
  limit: number = 5,
  fetcher: TextFetcher = fetchText
): Promise<EplNewsItem[]> {
  const query = encodeURIComponent(buildEplGoogleNewsQuery(teamName));
  const url = `https://news.google.com/rss/search?q=${query}&hl=en-US&gl=US&ceid=US:en`;
  const xml = await fetcher(url);
  return parseEplRssFeed(xml, 'google_news', limit);
}

export function filterEplNewsForTeam(
  items: readonly EplNewsItem[],
  teamName: string,
  aliases: readonly string[] = []
): EplNewsItem[] {
  const terms = Array.from(
    new Set([teamName, ...aliases].map((t) => t.trim()).filter((t) => t.length >= 3))
  );
  if (terms.length === 0) {
    return [];
  }
  const patterns = terms.map(
    (term) => new RegExp(`(^|[^a-z0-9])${escapeRegExp(term)}([^a-z0-9]|$)`, 'i')
  );
  return items.filter((item) => patterns.some((re) => re.test(item.headline)));
}
