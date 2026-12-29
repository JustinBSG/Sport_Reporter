import { createHash } from 'node:crypto';

const XML_TAG_REGEX_CACHE = new Map<string, RegExp>();
const ATOM_LINK_HREF_REGEX = /<link\b[^>]*href=["']([^"']+)["'][^>]*\/?>/i;
const RSS_ITEM_REGEX = /<item\b[^>]*>([\s\S]*?)<\/item>/gi;
const ATOM_ENTRY_REGEX = /<entry\b[^>]*>([\s\S]*?)<\/entry>/gi;
const WHITESPACE_RE = /\s+/g;
const HTML_ENTITY_RE = /&(?:amp|quot|#39|apos|lt|gt|nbsp);/g;
const HTML_ENTITY_MAP: Readonly<Record<string, string>> = {
  '&amp;': '&',
  '&quot;': '"',
  '&#39;': "'",
  '&apos;': "'",
  '&lt;': '<',
  '&gt;': '>',
  '&nbsp;': ' ',
};
const XML_CDATA_RE = /^<!\[CDATA\[([\s\S]*?)\]\]>$/;
const XML_ENTITY_RE = /&(?:amp|lt|gt|quot|apos|#39|#(\d+)|#x([0-9a-fA-F]+));/g;
const XML_NAMED_ENTITY_MAP: Readonly<Record<string, string>> = {
  '&amp;': '&',
  '&lt;': '<',
  '&gt;': '>',
  '&quot;': '"',
  '&apos;': "'",
  '&#39;': "'",
};

export function hashShort(input: string): string {
  return createHash('sha256').update(input).digest('hex').slice(0, 16);
}

const EPOCH_ISO = '1970-01-01T00:00:00.000Z';

export function normalizeIsoTimestamp(raw: string | null | undefined): string {
  if (!raw) {
    return EPOCH_ISO;
  }
  const ms = Date.parse(raw);
  return Number.isNaN(ms) ? EPOCH_ISO : new Date(ms).toISOString();
}

export function buildGoogleNewsRssUrl(query: string): string {
  return `https://news.google.com/rss/search?q=${encodeURIComponent(query)}&hl=en-US&gl=US&ceid=US:en`;
}

export function decodeHtmlEntities(raw: string): string {
  const decoded = !raw.includes('&')
    ? raw
    : raw.replace(HTML_ENTITY_RE, (entity) => HTML_ENTITY_MAP[entity] ?? entity);
  return decoded.replace(WHITESPACE_RE, ' ').trim();
}

export interface ParsedFeedEntry {
  title: string;
  url: string | null;
  publishedRaw: string | null;
  id: string;
}

export function decodeXmlEntities(raw: string): string {
  const withoutCdata = raw.startsWith('<![CDATA[')
    ? raw.replace(XML_CDATA_RE, '$1').trim()
    : raw.trim();
  const decoded = !withoutCdata.includes('&')
    ? withoutCdata
    : withoutCdata.replace(XML_ENTITY_RE, (entity, dec?: string, hex?: string) => {
        if (dec !== undefined) {
          return String.fromCodePoint(Number.parseInt(dec, 10));
        }
        if (hex !== undefined) {
          return String.fromCodePoint(Number.parseInt(hex, 16));
        }
        return XML_NAMED_ENTITY_MAP[entity] ?? entity;
      });
  return decoded.replace(WHITESPACE_RE, ' ').trim();
}

export function extractXmlTag(block: string, tagName: string): string | null {
  let regex = XML_TAG_REGEX_CACHE.get(tagName);
  if (!regex) {
    regex = new RegExp(`<${tagName}(?:\\s+[^>]*)?>([\\s\\S]*?)<\\/${tagName}>`, 'i');
    XML_TAG_REGEX_CACHE.set(tagName, regex);
  }
  const match = regex.exec(block);
  if (!match || match[1] === undefined) {
    return null;
  }
  const decoded = decodeXmlEntities(match[1]);
  return decoded.length > 0 ? decoded : null;
}

export function extractAtomLinkHref(block: string): string | null {
  const match = ATOM_LINK_HREF_REGEX.exec(block);
  return match?.[1] ? decodeXmlEntities(match[1]) : null;
}

function parseTimestampMs(raw: string | null): number {
  if (!raw) {
    return Number.NEGATIVE_INFINITY;
  }
  const parsedMs = Date.parse(raw);
  return Number.isNaN(parsedMs) ? Number.NEGATIVE_INFINITY : parsedMs;
}

function finalizeFeedEntries(
  collected: Array<{ entry: ParsedFeedEntry; tsMs: number }>,
  limit: number
): ParsedFeedEntry[] {
  if (collected.length > 1) {
    collected.sort((a, b) => b.tsMs - a.tsMs);
  }
  const count = Math.min(collected.length, limit);
  const result = new Array<ParsedFeedEntry>(count);
  for (let i = 0; i < count; i += 1) {
    result[i] = collected[i]!.entry;
  }
  return result;
}

export function parseRssOrAtomEntries(xml: string, limit: number): ParsedFeedEntry[] {
  if (limit <= 0) {
    return [];
  }

  const collected: Array<{ entry: ParsedFeedEntry; tsMs: number }> = [];

  for (const match of xml.matchAll(RSS_ITEM_REGEX)) {
    const block = match[1] ?? '';
    const title = extractXmlTag(block, 'title');
    if (!title) continue;
    const url = extractXmlTag(block, 'link');
    const publishedRaw = extractXmlTag(block, 'pubDate');
    const id = extractXmlTag(block, 'guid') ?? url ?? title;
    collected.push({ entry: { title, url, publishedRaw, id }, tsMs: parseTimestampMs(publishedRaw) });
  }

  if (collected.length > 0) {
    return finalizeFeedEntries(collected, limit);
  }

  for (const match of xml.matchAll(ATOM_ENTRY_REGEX)) {
    const block = match[1] ?? '';
    const title = extractXmlTag(block, 'title');
    if (!title) continue;
    const url = extractAtomLinkHref(block) ?? extractXmlTag(block, 'link');
    const publishedRaw = extractXmlTag(block, 'updated') ?? extractXmlTag(block, 'published');
    const id = extractXmlTag(block, 'id') ?? url ?? title;
    collected.push({ entry: { title, url, publishedRaw, id }, tsMs: parseTimestampMs(publishedRaw) });
  }

  return finalizeFeedEntries(collected, limit);
}
