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
  const withoutCdata = raw.replace(/^<!\[CDATA\[([\s\S]*?)\]\]>$/, '$1').trim();
  const decoded = !withoutCdata.includes('&')
    ? withoutCdata
    : withoutCdata
        .replace(/&amp;/g, '&')
        .replace(/&lt;/g, '<')
        .replace(/&gt;/g, '>')
        .replace(/&quot;/g, '"')
        .replace(/&#39;|&apos;/g, "'")
        .replace(/&#(\d+);/g, (_match, dec: string) =>
          String.fromCodePoint(Number.parseInt(dec, 10))
        )
        .replace(/&#x([0-9a-fA-F]+);/g, (_match, hex: string) =>
          String.fromCodePoint(Number.parseInt(hex, 16))
        );
  return decoded.replace(/\s+/g, ' ').trim();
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

function sortEntriesNewestFirst(entries: ParsedFeedEntry[]): ParsedFeedEntry[] {
  return entries
    .map((entry) => {
      const parsedMs = entry.publishedRaw ? Date.parse(entry.publishedRaw) : Number.NaN;
      return {
        entry,
        tsMs: Number.isNaN(parsedMs) ? Number.NEGATIVE_INFINITY : parsedMs,
      };
    })
    .sort((a, b) => b.tsMs - a.tsMs)
    .map((item) => item.entry);
}

export function parseRssOrAtomEntries(xml: string, limit: number): ParsedFeedEntry[] {
  const entries: ParsedFeedEntry[] = [];

  for (const match of xml.matchAll(RSS_ITEM_REGEX)) {
    const block = match[1] ?? '';
    const title = extractXmlTag(block, 'title');
    if (!title) continue;
    const url = extractXmlTag(block, 'link');
    const publishedRaw = extractXmlTag(block, 'pubDate');
    const id = extractXmlTag(block, 'guid') ?? url ?? title;
    entries.push({ title, url, publishedRaw, id });
  }

  if (entries.length > 0) {
    return (entries.length <= 1 ? entries : sortEntriesNewestFirst(entries)).slice(0, limit);
  }

  for (const match of xml.matchAll(ATOM_ENTRY_REGEX)) {
    const block = match[1] ?? '';
    const title = extractXmlTag(block, 'title');
    if (!title) continue;
    const url = extractAtomLinkHref(block) ?? extractXmlTag(block, 'link');
    const publishedRaw = extractXmlTag(block, 'updated') ?? extractXmlTag(block, 'published');
    const id = extractXmlTag(block, 'id') ?? url ?? title;
    entries.push({ title, url, publishedRaw, id });
  }

  return (entries.length <= 1 ? entries : sortEntriesNewestFirst(entries)).slice(0, limit);
}
