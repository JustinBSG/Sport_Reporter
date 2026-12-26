import { createHash } from 'node:crypto';
import { fetchText, type TextFetcher } from '../http.js';
import { parseRssOrAtomEntries } from '../xml.js';
import { resolveCs2Team } from './teamMapper.js';

const HLTV_RSS_URL = 'https://www.hltv.org/rss/news';
const CS2_RUMOR_PATTERN =
  /\?|(\b(rumors?|rumours?|reportedly|sources\s+say|in\s+talks|exploring|considering|could|might|tryout|leak|leaked|predicted|report:|uncertain|future\s+of|eyeing|linked\s+with|expected\s+to|speculat\w*)\b)/i;
const CS2_CONFIRMED_MOVE_PATTERN =
  /\b(official|officially|welcome|thank\s+you|signs?|signed|re-signs?|re-signed|joins?|joined|parts?\s+ways|departs?|leaves?|left|benched|bench|promoted|extends?|extended|transfer|acquired|released|stand-in|unveils?|adds?|drops?)\b/i;

const GENERIC_ALIASES = new Set([
  'cs2',
  'csgo',
  'counter-strike',
  'eu',
  'europe',
  'na',
  'americas',
  'asia',
  'oceania',
  'major',
  'iem',
  'blast',
  'pgl',
  'esl',
  'samurai',
]);

const CASE_SENSITIVE_AMBIGUOUS_TOKENS = new Map<string, string>([
  ['big', 'BIG'],
  ['saw', 'SAW'],
  ['fut', 'FUT'],
  ['b8', 'B8'],
  ['g2', 'G2'],
  ['9z', '9z'],
  ['1win', '1win'],
  ['ts', 'TS'],
  ['tl', 'TL'],
  ['vp', 'VP'],
  ['gl', 'GL'],
  ['col', 'COL'],
  ['fq', 'FQ'],
  ['bb', 'BB'],
  ['ef', 'EF'],
  ['pv', 'PV'],
  ['lvg', 'LVG'],
  ['vit', 'VIT'],
  ['ast', 'AST'],
  ['fur', 'FUR'],
  ['flc', 'FLC'],
  ['m80', 'M80'],
  ['cw', 'CW'],
  ['imp', 'IMP'],
  ['wc', 'WC'],
  ['lgc', 'LGC'],
  ['nem', 'NEM'],
  ['aur', 'AUR'],
  ['fnc', 'FNC'],
]);

export interface Cs2NewsItem {
  itemKey: string;
  source: 'hltv_rss' | 'google_news';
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

function escapeRegex(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

export function buildCs2GoogleNewsQuery(teamName: string): string {
  const clean = teamName.replace(/"/g, '').trim();
  return `"${clean}" ("CS2" OR "Counter-Strike 2" OR "Counter-Strike" OR HLTV)`;
}

export function buildCs2LeagueRosterNewsQuery(): string {
  return `(CS2 OR "Counter-Strike 2" OR HLTV) (official OR signs OR signed OR "re-signs" OR "re-signed" OR joins OR joined OR "parts ways" OR bench OR benched OR released OR "roster move" OR transfer)`;
}

export function parseCs2RssFeed(
  xml: string,
  source: Cs2NewsItem['source'],
  limit: number = 10
): Cs2NewsItem[] {
  const prefix = source === 'hltv_rss' ? 'cs2_hltv' : 'cs2_gnews';
  return parseRssOrAtomEntries(xml, limit).map((entry) => ({
    itemKey: `${prefix}:${hashShort(entry.id)}`,
    source,
    headline: entry.title,
    url: entry.url,
    publishedAt: normalizeIsoTimestamp(entry.publishedRaw),
  }));
}

export async function fetchCs2HltvRss(
  limit: number = 30,
  fetcher: TextFetcher = fetchText
): Promise<Cs2NewsItem[]> {
  const xml = await fetcher(HLTV_RSS_URL);
  return parseCs2RssFeed(xml, 'hltv_rss', limit);
}

export async function fetchCs2GoogleNewsRss(
  teamName: string,
  limit: number = 5,
  fetcher: TextFetcher = fetchText
): Promise<Cs2NewsItem[]> {
  const query = encodeURIComponent(buildCs2GoogleNewsQuery(teamName));
  const url = `https://news.google.com/rss/search?q=${query}&hl=en-US&gl=US&ceid=US:en`;
  const xml = await fetcher(url);
  return parseCs2RssFeed(xml, 'google_news', limit);
}

export async function fetchCs2LeagueRosterNewsRss(
  limit: number = 30,
  fetcher: TextFetcher = fetchText
): Promise<Cs2NewsItem[]> {
  const query = encodeURIComponent(buildCs2LeagueRosterNewsQuery());
  const url = `https://news.google.com/rss/search?q=${query}&hl=en-US&gl=US&ceid=US:en`;
  const xml = await fetcher(url);
  return parseCs2RssFeed(xml, 'google_news', limit);
}

const MAX_TEAM_PATTERN_CACHE = 120;
const teamPatternCache = new Map<string, RegExp[]>();

function buildTeamPatterns(teamName: string, extraAliases: readonly string[]): RegExp[] {
  const known = resolveCs2Team(teamName);
  const candidates = new Set<string>([
    teamName,
    ...(known ? [known.displayName, known.code, ...known.aliases] : []),
    ...extraAliases,
  ]);

  const seenNeedles = new Set<string>();
  const patterns: RegExp[] = [];
  for (const raw of candidates) {
    const clean = raw.trim();
    if (!clean || clean.length < 2) continue;
    if (GENERIC_ALIASES.has(clean.toLowerCase())) continue;

    const canonicalAmbiguous = CASE_SENSITIVE_AMBIGUOUS_TOKENS.get(clean.toLowerCase());
    const needle = canonicalAmbiguous ?? clean;
    const dedup = needle.toLowerCase();
    if (seenNeedles.has(dedup)) continue;
    seenNeedles.add(dedup);

    const needsExactCase = canonicalAmbiguous !== undefined || needle.length <= 3;
    const flags = needsExactCase ? '' : 'i';
    patterns.push(new RegExp(`(?<![A-Za-z0-9])${escapeRegex(needle)}(?![A-Za-z0-9])`, flags));
  }
  return patterns;
}

export function filterCs2NewsForTeam(
  items: readonly Cs2NewsItem[],
  teamName: string,
  extraAliases: readonly string[] = []
): Cs2NewsItem[] {
  let patterns: RegExp[];
  if (extraAliases.length === 0) {
    const cacheKey = teamName.trim().toLowerCase();
    const cached = teamPatternCache.get(cacheKey);
    if (cached) {
      teamPatternCache.delete(cacheKey);
      teamPatternCache.set(cacheKey, cached);
      patterns = cached;
    } else {
      patterns = buildTeamPatterns(teamName, extraAliases);
      if (teamPatternCache.size >= MAX_TEAM_PATTERN_CACHE) {
        const oldest = teamPatternCache.keys().next().value;
        if (oldest !== undefined) teamPatternCache.delete(oldest);
      }
      teamPatternCache.set(cacheKey, patterns);
    }
  } else {
    patterns = buildTeamPatterns(teamName, extraAliases);
  }

  if (patterns.length === 0) return [];
  return items.filter((item) => patterns.some((re) => re.test(item.headline)));
}

export function isConfirmedCs2RosterMove(headline: string): boolean {
  const clean = headline.trim();
  if (!clean || CS2_RUMOR_PATTERN.test(clean)) {
    return false;
  }
  return CS2_CONFIRMED_MOVE_PATTERN.test(clean);
}
