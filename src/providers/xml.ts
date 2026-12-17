const XML_TAG_REGEX_CACHE = new Map<string, RegExp>();
const ATOM_LINK_HREF_REGEX = /<link\b[^>]*href=["']([^"']+)["'][^>]*\/?>/i;

export function decodeXmlEntities(raw: string): string {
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
