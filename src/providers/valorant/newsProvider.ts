import { createHash } from 'node:crypto';
import { fetchText, type TextFetcher } from '../http.js';
import { parseRssOrAtomEntries } from '../xml.js';

const VALORANT_RUMOR_PATTERN =
  /\?|(\b(rumors?|rumours?|sources\s+say|in\s+talks|exploring|considering|could|might|tryout|leak|leaked|predicted)\b)/i;
const VALORANT_CONFIRMED_MOVE_PATTERN =
  /\b(official|officially|welcome|thank\s+you|signs?|signed|re-signs?|re-signed|joins?|joined|parts?\s+ways|departs?|leaves?|left|promoted|extends?|extended|contract|roster|transfer|acquired|benched|released)\b/i;

export interface ValorantNewsItem {
  itemKey: string;
  source: 'google_news';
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

export function buildValorantGoogleNewsQuery(teamName: string): string {
  const clean = teamName.replace(/"/g, '').trim();
  return `"${clean}" ("VALORANT" OR VCT OR "Masters" OR "Champions")`;
}

export function buildValorantLeagueRosterNewsQuery(): string {
  return `(VALORANT OR VCT) (official OR signs OR signed OR "re-signs" OR "re-signed" OR joins OR joined OR "parts ways" OR benched OR released OR "roster move" OR transfer)`;
}

export function parseValorantRssFeed(
  xml: string,
  limit: number = 5
): ValorantNewsItem[] {
  return parseRssOrAtomEntries(xml, limit).map((entry) => ({
    itemKey: `val_gnews:${hashShort(entry.id)}`,
    source: 'google_news',
    headline: entry.title,
    url: entry.url,
    publishedAt: normalizeIsoTimestamp(entry.publishedRaw),
  }));
}

export async function fetchValorantGoogleNewsRss(
  teamName: string,
  limit: number = 5,
  fetcher: TextFetcher = fetchText
): Promise<ValorantNewsItem[]> {
  const query = encodeURIComponent(buildValorantGoogleNewsQuery(teamName));
  const url = `https://news.google.com/rss/search?q=${query}&hl=en-US&gl=US&ceid=US:en`;
  const xml = await fetcher(url);
  return parseValorantRssFeed(xml, limit);
}

export async function fetchValorantLeagueRosterNewsRss(
  limit: number = 30,
  fetcher: TextFetcher = fetchText
): Promise<ValorantNewsItem[]> {
  const query = encodeURIComponent(buildValorantLeagueRosterNewsQuery());
  const url = `https://news.google.com/rss/search?q=${query}&hl=en-US&gl=US&ceid=US:en`;
  const xml = await fetcher(url);
  return parseValorantRssFeed(xml, limit);
}

export function isConfirmedValorantRosterMove(headline: string): boolean {
  const clean = headline.trim();
  if (!clean || VALORANT_RUMOR_PATTERN.test(clean)) {
    return false;
  }
  return VALORANT_CONFIRMED_MOVE_PATTERN.test(clean);
}
