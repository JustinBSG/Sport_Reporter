import { createHash } from 'node:crypto';
import { z } from 'zod';
import { fetchJson, fetchText, type JsonFetcher, type TextFetcher } from '../http.js';

const NBA_TRANSACTIONS_URL =
  'https://site.api.espn.com/apis/site/v2/sports/basketball/nba/transactions';
const NBA_NEWS_URL = 'https://site.api.espn.com/apis/site/v2/sports/basketball/nba/news';
const NBA_L2M_RSS_URL =
  'https://news.google.com/rss/search?q=NBA+%22Last+Two+Minute%22+OR+%22L2M%22&hl=en-US&gl=US&ceid=US:en';

const espnTransactionsSchema = z.object({
  transactions: z
    .array(
      z.object({
        date: z.string(),
        description: z.string(),
        team: z
          .object({
            id: z.union([z.string(), z.number()]).optional(),
            displayName: z.string().optional(),
            abbreviation: z.string().optional(),
          })
          .optional(),
      })
    )
    .default([]),
});

const espnTeamNewsSchema = z.object({
  articles: z
    .array(
      z.object({
        id: z.union([z.string(), z.number()]).optional(),
        dataSourceIdentifier: z.string().optional(),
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

export interface NbaTransactionItem {
  itemKey: string;
  teamId: string | null;
  teamName: string;
  teamAbbrev: string;
  description: string;
  publishedAt: string;
}

export interface NbaTeamNewsItem {
  itemKey: string;
  teamId: string;
  headline: string;
  description: string | null;
  url: string | null;
  publishedAt: string;
}

export interface NbaRefereeRssItem {
  itemKey: string;
  title: string;
  source: string | null;
  url: string | null;
  publishedAt: string;
}

function hashShort(input: string): string {
  return createHash('sha256').update(input).digest('hex').slice(0, 16);
}

function normalizeIsoTimestamp(raw: string): string {
  const parsed = Date.parse(raw);
  return Number.isNaN(parsed) ? new Date(0).toISOString() : new Date(parsed).toISOString();
}

function decodeXmlEntities(raw: string): string {
  const withoutCdata = raw.replace(/^<!\[CDATA\[([\s\S]*?)\]\]>$/, '$1').trim();
  return withoutCdata
    .replace(/&amp;/g, '&')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;|&apos;/g, "'")
    .replace(/&#(\d+);/g, (_match, dec: string) => String.fromCodePoint(Number.parseInt(dec, 10)))
    .replace(/&#x([0-9a-fA-F]+);/g, (_match, hex: string) =>
      String.fromCodePoint(Number.parseInt(hex, 16))
    )
    .replace(/\s+/g, ' ')
    .trim();
}

function extractXmlTag(block: string, tagName: string): string | null {
  const regex = new RegExp(`<${tagName}(?:\\s+[^>]*)?>([\\s\\S]*?)<\\/${tagName}>`, 'i');
  const match = regex.exec(block);
  if (!match || match[1] === undefined) {
    return null;
  }
  const decoded = decodeXmlEntities(match[1]);
  return decoded.length > 0 ? decoded : null;
}

export function parseNbaTransactions(raw: unknown): NbaTransactionItem[] {
  const parsed = espnTransactionsSchema.parse(raw);
  return parsed.transactions.map((tx) => {
    const teamId = tx.team?.id !== undefined ? String(tx.team.id) : null;
    const teamName = tx.team?.displayName ?? 'NBA';
    const teamAbbrev = tx.team?.abbreviation ?? 'NBA';
    const publishedAt = normalizeIsoTimestamp(tx.date);
    const description = tx.description.trim();
    const itemKey = `tx:${teamId ?? 'nba'}:${publishedAt}:${hashShort(description)}`;
    return {
      itemKey,
      teamId,
      teamName,
      teamAbbrev,
      description,
      publishedAt,
    };
  });
}

export async function fetchNbaTransactions(
  limit: number = 30,
  fetcher: JsonFetcher = fetchJson
): Promise<NbaTransactionItem[]> {
  const raw = await fetcher(`${NBA_TRANSACTIONS_URL}?limit=${limit}`);
  return parseNbaTransactions(raw);
}

export function parseNbaTeamNews(teamId: string, raw: unknown): NbaTeamNewsItem[] {
  const parsed = espnTeamNewsSchema.parse(raw);
  return parsed.articles.map((article) => {
    const publishedAt = normalizeIsoTimestamp(article.published);
    const stableId =
      article.id !== undefined
        ? String(article.id)
        : (article.dataSourceIdentifier ?? hashShort(article.headline));
    return {
      itemKey: `news:${teamId}:${stableId}`,
      teamId,
      headline: article.headline.trim(),
      description: article.description?.trim() ?? null,
      url: article.links?.web?.href ?? null,
      publishedAt,
    };
  });
}

export async function fetchNbaTeamNews(
  teamId: string,
  limit: number = 8,
  fetcher: JsonFetcher = fetchJson
): Promise<NbaTeamNewsItem[]> {
  const url = `${NBA_NEWS_URL}?team=${encodeURIComponent(teamId)}&limit=${limit}`;
  const raw = await fetcher(url);
  return parseNbaTeamNews(teamId, raw);
}

export function parseRssItems(xml: string): NbaRefereeRssItem[] {
  const items: NbaRefereeRssItem[] = [];
  const itemRegex = /<item>([\s\S]*?)<\/item>/gi;
  let match: RegExpExecArray | null;

  while ((match = itemRegex.exec(xml)) !== null) {
    const block = match[1] ?? '';
    const title = extractXmlTag(block, 'title');
    if (!title) {
      continue;
    }
    const guid = extractXmlTag(block, 'guid');
    const link = extractXmlTag(block, 'link');
    const pubDate = extractXmlTag(block, 'pubDate');
    const source = extractXmlTag(block, 'source');
    const publishedAt = pubDate ? normalizeIsoTimestamp(pubDate) : new Date(0).toISOString();
    const itemKey = `l2m:${hashShort(guid ?? link ?? `${publishedAt}:${title}`)}`;
    items.push({
      itemKey,
      title,
      source,
      url: link,
      publishedAt,
    });
  }

  return items;
}

export async function fetchNbaRefereeRss(
  fetcher: TextFetcher = fetchText
): Promise<NbaRefereeRssItem[]> {
  const xml = await fetcher(NBA_L2M_RSS_URL);
  return parseRssItems(xml);
}
