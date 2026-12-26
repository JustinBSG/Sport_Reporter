import { createHash } from 'node:crypto';
import { z } from 'zod';
import { fetchJson, fetchText, type JsonFetcher, type TextFetcher } from '../http.js';
import { parseRssOrAtomEntries } from '../xml.js';

const EPL_NEWS_URL = 'https://site.api.espn.com/apis/site/v2/sports/soccer/eng.1/news';

const EPL_RUMOR_OR_NON_FACT_PATTERN =
  /\?|(\b(rumors?|rumours?|gossip|transfer\s+talk|linked\s+with|interested\s+in|monitoring|exploring|targeting|eyeing|considering|could|might|may|would|reportedly\s+in\s+talks|power\s+rankings)\b)/i;
const EPL_CONFIRMED_TRANSFER_PATTERN =
  /\b(official|officially|signs?|signed|signing|re-signs?|re-signed|joins?|joined|completes?\s+(?:move|signing|transfer|loan)|loan\s+deal|contract\s+extension|extends?|extended|agrees?\s+to|agreed\s+to|appointed|named\s+manager|sacked|departs?|released|unveiled|welcome)\b/i;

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
  source: 'espn' | 'espn_transfer' | 'google_news';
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
  limit: number = 10
): EplNewsItem[] {
  return parseRssOrAtomEntries(xml, limit).map((entry) => ({
    itemKey: `epl_gnews:${hashShort(entry.id)}`,
    source: 'google_news',
    headline: entry.title,
    url: entry.url,
    publishedAt: normalizeIsoTimestamp(entry.publishedRaw),
  }));
}

export function buildEplGoogleNewsQuery(teamName: string): string {
  const clean = teamName.replace(/"/g, '').trim();
  return `"${clean}" ("Premier League" OR "Champions League" OR "FA Cup" OR "Carabao Cup")`;
}

export function buildEplLeagueTransferNewsQuery(): string {
  return `"Premier League" (transfer OR signing OR signed OR "signs" OR "joins" OR "loan deal" OR "contract extension" OR "official")`;
}

export async function fetchEplGoogleNewsRss(
  teamName: string,
  limit: number = 5,
  fetcher: TextFetcher = fetchText
): Promise<EplNewsItem[]> {
  const query = encodeURIComponent(buildEplGoogleNewsQuery(teamName));
  const url = `https://news.google.com/rss/search?q=${query}&hl=en-US&gl=US&ceid=US:en`;
  const xml = await fetcher(url);
  return parseEplRssFeed(xml, limit);
}

export async function fetchEplLeagueTransferNewsRss(
  limit: number = 30,
  fetcher: TextFetcher = fetchText
): Promise<EplNewsItem[]> {
  const query = encodeURIComponent(buildEplLeagueTransferNewsQuery());
  const url = `https://news.google.com/rss/search?q=${query}&hl=en-US&gl=US&ceid=US:en`;
  const xml = await fetcher(url);
  return parseEplRssFeed(xml, limit);
}
