import { fetchText, type TextFetcher } from '../http.js';
import {
  buildGoogleNewsRssUrl,
  hashShort,
  normalizeIsoTimestamp,
  parseRssOrAtomEntries,
} from '../xml.js';

const LOL_RUMOR_PATTERN =
  /\?|(\b(rumors?|rumours?|sources\s+say|in\s+talks|exploring|considering|could|might|tryout|leak|leaked|predicted)\b)/i;
const LOL_CONFIRMED_MOVE_PATTERN =
  /\b(official|officially|welcome|thank\s+you|signs?|signed|re-signs?|re-signed|joins?|joined|parts?\s+ways|departs?|leaves?|left|promoted|extends?|extended|contract|roster|transfer|acquired)\b/i;

export interface LolNewsItem {
  itemKey: string;
  source: 'google_news';
  headline: string;
  url: string | null;
  publishedAt: string;
}

export function buildLolGoogleNewsQuery(teamName: string): string {
  const clean = teamName.replace(/"/g, '').trim();
  return `"${clean}" ("League of Legends" OR LCK OR LPL OR LEC OR LCS OR Worlds OR MSI)`;
}

export function buildLolLeagueRosterNewsQuery(): string {
  return `("League of Legends" OR LCK OR LPL OR LEC OR LCS OR LTA OR LCP) (official OR signs OR signed OR "re-signs" OR "re-signed" OR joins OR joined OR "parts ways" OR "contract extension" OR "roster move" OR transfer)`;
}

export function parseLolRssFeed(
  xml: string,
  limit: number = 5
): LolNewsItem[] {
  return parseRssOrAtomEntries(xml, limit).map((entry) => ({
    itemKey: `lol_gnews:${hashShort(entry.id)}`,
    source: 'google_news',
    headline: entry.title,
    url: entry.url,
    publishedAt: normalizeIsoTimestamp(entry.publishedRaw),
  }));
}

export async function fetchLolGoogleNewsRss(
  teamName: string,
  limit: number = 5,
  fetcher: TextFetcher = fetchText
): Promise<LolNewsItem[]> {
  const xml = await fetcher(buildGoogleNewsRssUrl(buildLolGoogleNewsQuery(teamName)));
  return parseLolRssFeed(xml, limit);
}

export async function fetchLolLeagueRosterNewsRss(
  limit: number = 30,
  fetcher: TextFetcher = fetchText
): Promise<LolNewsItem[]> {
  const xml = await fetcher(buildGoogleNewsRssUrl(buildLolLeagueRosterNewsQuery()));
  return parseLolRssFeed(xml, limit);
}

export function isConfirmedLolRosterMove(headline: string): boolean {
  const clean = headline.trim();
  if (!clean || LOL_RUMOR_PATTERN.test(clean)) {
    return false;
  }
  return LOL_CONFIRMED_MOVE_PATTERN.test(clean);
}
