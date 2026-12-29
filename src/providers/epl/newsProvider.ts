import { fetchJson, fetchText, type JsonFetcher, type TextFetcher } from '../http.js';
import {
  buildGoogleNewsRssUrl,
  hashShort,
  normalizeIsoTimestamp,
  parseRssOrAtomEntries,
} from '../xml.js';

const EPL_NEWS_URL = 'https://site.api.espn.com/apis/site/v2/sports/soccer/eng.1/news';

const EPL_RUMOR_OR_NON_FACT_PATTERN =
  /\?|(\b(rumors?|rumours?|gossip|transfer\s+talk|linked\s+with|interested\s+in|monitoring|exploring|targeting|eyeing|considering|could|might|may|would|reportedly\s+in\s+talks|power\s+rankings)\b)/i;
const EPL_CONFIRMED_TRANSFER_PATTERN =
  /\b(official|officially|signs?|signed|signing|re-signs?|re-signed|joins?|joined|completes?\s+(?:move|signing|transfer|loan)|loan\s+deal|contract\s+extension|extends?|extended|agrees?\s+to|agreed\s+to|appointed|named\s+manager|sacked|departs?|released|unveiled|welcome)\b/i;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function readEspnArticles(raw: unknown): Record<string, unknown>[] {
  if (!isRecord(raw)) {
    throw new Error('Invalid ESPN EPL payload: expected object containing "articles"');
  }
  const list = raw.articles;
  if (list === undefined) {
    return [];
  }
  if (!Array.isArray(list)) {
    throw new Error('Invalid ESPN EPL payload: expected "articles" to be an array');
  }
  return list as Record<string, unknown>[];
}

function readWebHref(article: Record<string, unknown>): string | null {
  const links = article.links;
  if (!isRecord(links)) {
    return null;
  }
  const web = links.web;
  if (!isRecord(web)) {
    return null;
  }
  return typeof web.href === 'string' ? web.href : null;
}

function readStableId(article: Record<string, unknown>, fallbackText: string): string {
  const { id, dataSourceIdentifier } = article;
  if (typeof id === 'string' || typeof id === 'number') {
    return String(id);
  }
  if (typeof dataSourceIdentifier === 'string') {
    return dataSourceIdentifier;
  }
  return hashShort(fallbackText);
}

export interface EplNewsItem {
  itemKey: string;
  source: 'espn' | 'espn_transfer' | 'google_news';
  headline: string;
  url: string | null;
  publishedAt: string;
}

export function isConfirmedEplTransferHeadline(headline: string): boolean {
  const clean = headline.trim();
  if (!clean || EPL_RUMOR_OR_NON_FACT_PATTERN.test(clean)) {
    return false;
  }
  return EPL_CONFIRMED_TRANSFER_PATTERN.test(clean);
}

export function parseEplTeamNews(teamId: string, raw: unknown): EplNewsItem[] {
  const articles = readEspnArticles(raw);
  const items = new Array<EplNewsItem>(articles.length);
  for (let i = 0; i < articles.length; i += 1) {
    const article = articles[i];
    if (
      !isRecord(article) ||
      typeof article.headline !== 'string' ||
      typeof article.published !== 'string'
    ) {
      throw new Error('Invalid ESPN EPL article entry');
    }
    const stableId = readStableId(article, article.headline);
    items[i] = {
      itemKey: `epl_news:${teamId}:${stableId}`,
      source: 'espn',
      headline: article.headline.trim(),
      url: readWebHref(article),
      publishedAt: normalizeIsoTimestamp(article.published),
    };
  }
  return items;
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
  const articles = readEspnArticles(raw);
  const items: EplNewsItem[] = [];

  for (let i = 0; i < articles.length; i += 1) {
    const article = articles[i];
    if (
      !isRecord(article) ||
      typeof article.headline !== 'string' ||
      typeof article.published !== 'string'
    ) {
      throw new Error('Invalid ESPN EPL article entry');
    }
    const articleType = typeof article.type === 'string' ? article.type.trim() : '';
    if (articleType && articleType !== 'HeadlineNews' && articleType !== 'Story') {
      continue;
    }
    const headline = article.headline.trim();
    if (!isConfirmedEplTransferHeadline(headline)) {
      continue;
    }
    const stableId = readStableId(article, headline);
    items.push({
      itemKey: `epl_transfer:${stableId}`,
      source: 'espn_transfer',
      headline,
      url: readWebHref(article),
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
  const xml = await fetcher(buildGoogleNewsRssUrl(buildEplGoogleNewsQuery(teamName)));
  return parseEplRssFeed(xml, limit);
}

export async function fetchEplLeagueTransferNewsRss(
  limit: number = 30,
  fetcher: TextFetcher = fetchText
): Promise<EplNewsItem[]> {
  const xml = await fetcher(buildGoogleNewsRssUrl(buildEplLeagueTransferNewsQuery()));
  return parseEplRssFeed(xml, limit);
}
