import { createHash } from 'node:crypto';
import { fetchText, type TextFetcher } from '../http.js';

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

function decodeXmlEntities(raw: string): string {
  const withoutCdata = raw.replace(/^<!\[CDATA\[([\s\S]*?)\]\]>$/, '$1').trim();
  return withoutCdata
    .replace(/&amp;/g, '&')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;|&apos;/g, "'")
    .replace(/&#(\d+);/g, (_m, dec: string) => String.fromCodePoint(Number.parseInt(dec, 10)))
    .replace(/&#x([0-9a-fA-F]+);/g, (_m, hex: string) =>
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

function extractAtomLinkHref(block: string): string | null {
  const match = /<link\b[^>]*href=["']([^"']+)["'][^>]*\/?>/i.exec(block);
  return match?.[1] ? decodeXmlEntities(match[1]) : null;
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
  const items: LolNewsItem[] = [];
  const prefix = source === 'google_news' ? 'lol_gnews' : 'lol_reddit';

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
  const xml = await fetcher(url);
  return parseLolRssFeed(xml, 'reddit', limit);
}
