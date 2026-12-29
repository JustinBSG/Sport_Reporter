import { sortByPublishedAtDesc } from '../../core/newsBatch.js';
import { deduplicateNbaTransactions } from '../../core/newsDedup.js';
import { fetchJson, fetchText, type JsonFetcher, type TextFetcher } from '../http.js';
import { extractXmlTag, hashShort, normalizeIsoTimestamp } from '../xml.js';

const NBA_TRANSACTIONS_URL =
  'https://site.api.espn.com/apis/site/v2/sports/basketball/nba/transactions';
const NBA_NEWS_URL = 'https://site.api.espn.com/apis/site/v2/sports/basketball/nba/news';
const NBA_L2M_RSS_URL =
  'https://news.google.com/rss/search?q=NBA+%22Last+Two+Minute%22+OR+%22L2M%22&hl=en-US&gl=US&ceid=US:en';

const NBA_RUMOR_OR_NON_FACT_PATTERN =
  /\?|(\b(rumors?|rumours?|linked\s+to|interested\s+in|exploring|targeting|eyeing|considering|could|might|may|mock\s+trade|trade\s+ideas?|trade\s+proposals?|trade\s+grades?|trade\s+tracker|trade\s+guide|wishlist|buzz|power\s+rankings|expansion|award(?:s|ed|ing)?\b[^.?!]*\bfranchises?)\b)/i;
const NBA_CONFIRMED_MOVE_PATTERN =
  /\b(trading|traded|trade|acquires?|acquired|signs?|signed|signing|re-signs?|re-signed|agrees?\s+(?:to|on)|agreed\s+(?:to|on)|waives?|waived|extension|extends?|contract|finalizes?|finalized|claimed\s+off\s+waivers|two-way|buyout|lands?(?!\s+(?:hard|awkwardly|on)\b)|landed(?!\s+(?:hard|awkwardly|on)\b)|ships?|shipped|dealt|deals?\s+(?!with\b)(?:[a-z0-9'.-]+\s+){1,4}to\b|(?:sends?|sent)\b(?![^,.;]*\b(?:message|warning|locker\s+room|overtime|ot|home|shockwaves|game)\b)[^,.;]*\bto\b|releases?|released)\b/i;

const NBA_L2M_ITEM_REGEX = /<item>([\s\S]*?)<\/item>/gi;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function readEspnRecordArray(raw: unknown, key: 'articles' | 'transactions'): Record<string, unknown>[] {
  if (!isRecord(raw)) {
    throw new Error(`Invalid ESPN NBA payload: expected object containing "${key}"`);
  }
  const list = raw[key];
  if (list === undefined) {
    return [];
  }
  if (!Array.isArray(list)) {
    throw new Error(`Invalid ESPN NBA payload: expected "${key}" to be an array`);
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

export interface NbaShamsBreakingItem {
  itemKey: string;
  headline: string;
  byline: string;
  url: string | null;
  publishedAt: string;
}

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

export function parseNbaTransactions(raw: unknown): NbaTransactionItem[] {
  const rows = readEspnRecordArray(raw, 'transactions');
  const items: NbaTransactionItem[] = [];
  for (let i = 0; i < rows.length; i += 1) {
    const tx = rows[i];
    if (!isRecord(tx) || typeof tx.date !== 'string' || typeof tx.description !== 'string') {
      throw new Error('Invalid ESPN NBA transaction entry');
    }
    const team = isRecord(tx.team) ? tx.team : undefined;
    const rawTeamId = team?.id;
    const teamId =
      typeof rawTeamId === 'string' || typeof rawTeamId === 'number' ? String(rawTeamId) : null;
    const teamName = typeof team?.displayName === 'string' ? team.displayName : 'NBA';
    const teamAbbrev = typeof team?.abbreviation === 'string' ? team.abbreviation : 'NBA';
    const publishedAt = normalizeIsoTimestamp(tx.date);
    const description = tx.description.trim();
    const itemKey = `tx:${teamId ?? 'nba'}:${publishedAt}:${hashShort(description)}`;
    items.push({
      itemKey,
      teamId,
      teamName,
      teamAbbrev,
      description,
      publishedAt,
    });
  }
  return deduplicateNbaTransactions(items);
}

export async function fetchNbaTransactions(
  limit: number = 30,
  fetcher: JsonFetcher = fetchJson
): Promise<NbaTransactionItem[]> {
  const raw = await fetcher(`${NBA_TRANSACTIONS_URL}?limit=${limit}`);
  return parseNbaTransactions(raw);
}

export function parseNbaTeamNews(teamId: string, raw: unknown): NbaTeamNewsItem[] {
  const articles = readEspnRecordArray(raw, 'articles');
  const items = new Array<NbaTeamNewsItem>(articles.length);
  for (let i = 0; i < articles.length; i += 1) {
    const article = articles[i];
    if (
      !isRecord(article) ||
      typeof article.headline !== 'string' ||
      typeof article.published !== 'string'
    ) {
      throw new Error('Invalid ESPN NBA article entry');
    }
    const publishedAt = normalizeIsoTimestamp(article.published);
    const stableId = readStableId(article, article.headline);
    items[i] = {
      itemKey: `news:${teamId}:${stableId}`,
      teamId,
      headline: article.headline.trim(),
      description: typeof article.description === 'string' ? article.description.trim() : null,
      url: readWebHref(article),
      publishedAt,
    };
  }
  return items;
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

export function isConfirmedNbaTradeOrSigningHeadline(headline: string): boolean {
  const clean = headline.trim();
  if (!clean || NBA_RUMOR_OR_NON_FACT_PATTERN.test(clean)) {
    return false;
  }
  return NBA_CONFIRMED_MOVE_PATTERN.test(clean);
}

export function parseNbaShamsBreakingNews(raw: unknown): NbaShamsBreakingItem[] {
  const articles = readEspnRecordArray(raw, 'articles');
  const items: NbaShamsBreakingItem[] = [];

  for (let i = 0; i < articles.length; i += 1) {
    const article = articles[i];
    if (
      !isRecord(article) ||
      typeof article.headline !== 'string' ||
      typeof article.published !== 'string'
    ) {
      throw new Error('Invalid ESPN NBA article entry');
    }
    const articleType = typeof article.type === 'string' ? article.type.trim().toLowerCase() : '';
    if (articleType !== 'headlinenews') {
      continue;
    }
    const headline = article.headline.trim();
    if (!isConfirmedNbaTradeOrSigningHeadline(headline)) {
      continue;
    }

    const byline = (typeof article.byline === 'string' ? article.byline.trim() : '') || 'ESPN';
    const publishedAt = normalizeIsoTimestamp(article.published);
    const stableId = readStableId(article, headline);
    items.push({
      itemKey: `shams:${stableId}`,
      headline,
      byline,
      url: readWebHref(article),
      publishedAt,
    });
  }

  return sortByPublishedAtDesc(items);
}

export async function fetchNbaShamsBreakingNews(
  limit: number = 50,
  fetcher: JsonFetcher = fetchJson
): Promise<NbaShamsBreakingItem[]> {
  const url = `${NBA_NEWS_URL}?limit=${limit}`;
  const raw = await fetcher(url);
  return parseNbaShamsBreakingNews(raw);
}

export function parseRssItems(xml: string): NbaRefereeRssItem[] {
  const items: NbaRefereeRssItem[] = [];

  for (const match of xml.matchAll(NBA_L2M_ITEM_REGEX)) {
    const block = match[1] ?? '';
    const title = extractXmlTag(block, 'title');
    if (!title) {
      continue;
    }
    const guid = extractXmlTag(block, 'guid');
    const link = extractXmlTag(block, 'link');
    const pubDate = extractXmlTag(block, 'pubDate');
    const source = extractXmlTag(block, 'source');
    const publishedAt = pubDate ? normalizeIsoTimestamp(pubDate) : normalizeIsoTimestamp(null);
    const itemKey = `l2m:${hashShort(guid ?? link ?? `${publishedAt}:${title}`)}`;
    items.push({
      itemKey,
      title,
      source,
      url: link,
      publishedAt,
    });
  }

  return sortByPublishedAtDesc(items);
}

export async function fetchNbaRefereeRss(
  fetcher: TextFetcher = fetchText
): Promise<NbaRefereeRssItem[]> {
  const xml = await fetcher(NBA_L2M_RSS_URL);
  return parseRssItems(xml);
}
