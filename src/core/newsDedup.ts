import { createHash } from 'node:crypto';
import type { LeagueCode } from '../domain/types.js';

export const MAX_NEWS_AGE_DAYS = 7;
export const SEEN_NEWS_RETENTION_DAYS = 30;
export const DIGEST_WINDOW_HOURS = 12;
export const DIGEST_JITTER_TOLERANCE_MINUTES = 15;
export const HOURLY_WATCH_WINDOW_HOURS = 2;
export const HOURLY_WATCH_JITTER_TOLERANCE_MINUTES = 5;
export const NBA_TRANSACTION_WINDOW_HOURS = 24;

const MS_PER_DAY = 24 * 60 * 60 * 1000;

export interface NewsReportWindow {
  startMs: number;
  endMs: number;
  usedLastReport: boolean;
}

export function resolveNewsReportWindow(
  now: Date,
  lastReportedAt: string | null | undefined,
  options: { defaultWindowMs: number; maxLookbackMs?: number }
): NewsReportWindow {
  const endMs = now.getTime();
  const defaultStartMs = endMs - options.defaultWindowMs;
  const minAllowedStartMs = endMs - (options.maxLookbackMs ?? options.defaultWindowMs);

  if (lastReportedAt) {
    const lastMs = Date.parse(lastReportedAt);
    if (!Number.isNaN(lastMs) && lastMs > 0 && lastMs <= endMs && lastMs >= minAllowedStartMs) {
      return { startMs: lastMs, endMs, usedLastReport: true };
    }
  }

  return { startMs: defaultStartMs, endMs, usedLastReport: false };
}

export function isWithinReportWindow(
  publishedAt: string,
  window: Pick<NewsReportWindow, 'startMs' | 'endMs'>
): boolean {
  const publishedMs = Date.parse(publishedAt);
  if (Number.isNaN(publishedMs) || publishedMs <= 0) {
    return false;
  }
  return publishedMs > window.startMs && publishedMs <= window.endMs;
}

const TRACKING_QUERY_PARAMS = new Set([
  'oc',
  'ref',
  'fbclid',
  'gclid',
  'share_id',
  's',
  '_ga',
]);

const LEADING_EDITORIAL_PREFIX_REGEX =
  /^\s*(?:\[(?:official|rumor|rumours?|breaking|sources?|report|update)\]\s*:?\s*|(?:sources?|report|breaking|official|update)\s*:\s*)/i;

const TRAILING_PUBLISHER_REGEX = /^(.*)\s+(?:-|—|\|)\s+[^-|—]+$/;
const SPOILER_PIPES_RE = /\|\|/g;
const CURLY_SINGLE_QUOTES_RE = /[\u2018\u2019]/g;
const CURLY_DOUBLE_QUOTES_RE = /[\u201C\u201D]/g;
const APOSTROPHE_RE = /'/g;
const NON_ALNUM_RE = /[^a-z0-9]+/g;
const ESPN_KEY_ID_RE = /^(?:news:\d+|shams|epl_news:\d+|epl_transfer):(\d+)$/;
const ESPN_URL_ID_RE = /espn\.com\/[^\s?#]*\/id\/(\d+)\b/i;
const ESPN_URL_GAME_ID_RE = /espn\.com\/[^\s?#]*[?&]gameId=(\d+)\b/i;
const TX_CLAUSE_SPLIT_RE = /\s*\.\s+|\s*;\s*/;
const TX_TRAILING_PUNCT_RE = /[.!?;,:\s]+$/;

function hashShort(input: string): string {
  return createHash('sha256').update(input).digest('hex').slice(0, 16);
}

export function isWithinFreshnessWindow(
  publishedAt: string,
  now: Date,
  maxAgeDays: number = MAX_NEWS_AGE_DAYS
): boolean {
  const publishedMs = Date.parse(publishedAt);
  if (Number.isNaN(publishedMs) || publishedMs <= 0) {
    return false;
  }
  const nowMs = now.getTime();
  const maxAgeMs = maxAgeDays * MS_PER_DAY;
  return publishedMs <= nowMs && nowMs - publishedMs <= maxAgeMs;
}

export function normalizeNewsUrl(rawUrl: string | null | undefined): string | null {
  if (!rawUrl) {
    return null;
  }
  const trimmed = rawUrl.trim();
  if (!trimmed) {
    return null;
  }

  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return null;
  }

  const hostname = parsed.hostname.toLowerCase().replace(/^www\./, '');
  if (!hostname) {
    return null;
  }

  const pathname = parsed.pathname.replace(/\/+$/, '');
  const keptParams: Array<[string, string]> = [];
  for (const [key, value] of parsed.searchParams.entries()) {
    const lowerKey = key.toLowerCase();
    if (lowerKey.startsWith('utm_') || TRACKING_QUERY_PARAMS.has(lowerKey)) {
      continue;
    }
    keptParams.push([key, value]);
  }
  keptParams.sort(([aKey, aVal], [bKey, bVal]) =>
    aKey === bKey ? aVal.localeCompare(bVal) : aKey.localeCompare(bKey)
  );

  const searchParams = new URLSearchParams(keptParams);
  const queryString = searchParams.toString();
  return `${hostname}${pathname}${queryString ? `?${queryString}` : ''}`;
}

export function normalizeNewsHeadline(rawTitle: string): string {
  let text = rawTitle;
  if (text.includes('||')) {
    text = text.replace(SPOILER_PIPES_RE, '');
  }
  if (text.includes('\u2018') || text.includes('\u2019')) {
    text = text.replace(CURLY_SINGLE_QUOTES_RE, "'");
  }
  if (text.includes('\u201C') || text.includes('\u201D')) {
    text = text.replace(CURLY_DOUBLE_QUOTES_RE, '"');
  }
  text = text.trim();

  if (text.startsWith('[') || text.includes(':')) {
    while (LEADING_EDITORIAL_PREFIX_REGEX.test(text)) {
      text = text.replace(LEADING_EDITORIAL_PREFIX_REGEX, '').trim();
    }
  }

  if (text.length >= 23) {
    const publisherMatch = TRAILING_PUBLISHER_REGEX.exec(text);
    if (publisherMatch?.[1] && publisherMatch[1].trim().length >= 20) {
      text = publisherMatch[1].trim();
    }
  }

  const lower = text.toLowerCase();
  const noApostrophes = lower.includes("'") ? lower.replace(APOSTROPHE_RE, '') : lower;
  return noApostrophes.replace(NON_ALNUM_RE, ' ').trim();
}

export function extractEspnArticleId(itemKey: string, url?: string | null): string | null {
  const keyMatch = ESPN_KEY_ID_RE.exec(itemKey.trim());
  if (keyMatch?.[1]) {
    return keyMatch[1];
  }

  if (url) {
    const pathMatch = ESPN_URL_ID_RE.exec(url);
    if (pathMatch?.[1]) {
      return pathMatch[1];
    }
    const queryMatch = ESPN_URL_GAME_ID_RE.exec(url);
    if (queryMatch?.[1]) {
      return queryMatch[1];
    }
  }

  return null;
}

export function buildNewsFingerprintKeys(params: {
  league: LeagueCode;
  itemKey: string;
  url?: string | null;
  headline: string;
}): string[] {
  const keys = new Set<string>();
  keys.add(params.itemKey);

  if (params.league === 'nba' || params.league === 'epl') {
    const espnId = extractEspnArticleId(params.itemKey, params.url);
    if (espnId) {
      keys.add(`fp:espn:${espnId}`);
    }
  }

  const normUrl = normalizeNewsUrl(params.url);
  if (normUrl) {
    keys.add(`fp:url:${hashShort(normUrl)}`);
  }

  const normTitle = normalizeNewsHeadline(params.headline);
  if (normTitle.length >= 12) {
    keys.add(`fp:title:${params.league}:${hashShort(normTitle)}`);
  }

  return Array.from(keys);
}

export function extractTransactionClauses(description: string): string[] {
  const parts = description.split(TX_CLAUSE_SPLIT_RE);
  const clauses: string[] = [];
  for (const part of parts) {
    const normalized = part
      .replace(TX_TRAILING_PUNCT_RE, '')
      .toLowerCase()
      .replace(NON_ALNUM_RE, ' ')
      .trim();
    if (normalized.length >= 4) {
      clauses.push(normalized);
    }
  }
  return clauses;
}

export function buildTransactionClauseKeys(
  teamId: string | null,
  description: string
): string[] {
  const teamScope = teamId ?? 'nba';
  const uniqueClauses = Array.from(new Set(extractTransactionClauses(description)));
  return uniqueClauses.map((clause) => `fp:tx_clause:${teamScope}:${hashShort(clause)}`);
}

export function deduplicateNbaTransactions<
  T extends { teamId: string | null; description: string; publishedAt: string },
>(transactions: readonly T[], windowDays: number = MAX_NEWS_AGE_DAYS): T[] {
  if (transactions.length === 0) {
    return [];
  }
  if (transactions.length === 1) {
    return [transactions[0]!];
  }
  const windowMs = windowDays * MS_PER_DAY;
  const indexed = transactions.map((tx, index) => {
    const parsedMs = Date.parse(tx.publishedAt);
    return {
      tx,
      index,
      tsMs: Number.isNaN(parsedMs) ? 0 : parsedMs,
    };
  });

  indexed.sort((a, b) => (b.tsMs !== a.tsMs ? b.tsMs - a.tsMs : a.index - b.index));

  const keptByTeam = new Map<string, Map<string, number>>();
  const kept: T[] = [];

  for (const entry of indexed) {
    const teamScope = entry.tx.teamId ?? 'nba';
    let teamClauses = keptByTeam.get(teamScope);
    if (!teamClauses) {
      teamClauses = new Map<string, number>();
      keptByTeam.set(teamScope, teamClauses);
    }

    const clauses = extractTransactionClauses(entry.tx.description);
    if (clauses.length > 0) {
      const allCovered = clauses.every((clause) => {
        const coveredTs = teamClauses.get(clause);
        return coveredTs !== undefined && Math.abs(coveredTs - entry.tsMs) <= windowMs;
      });
      if (allCovered) {
        continue;
      }
      for (const clause of clauses) {
        const prev = teamClauses.get(clause);
        if (prev === undefined || entry.tsMs > prev) {
          teamClauses.set(clause, entry.tsMs);
        }
      }
    }

    kept.push(entry.tx);
  }

  return kept;
}
