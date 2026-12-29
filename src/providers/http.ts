export class HttpFetchError extends Error {
  constructor(
    message: string,
    public readonly status: number,
    public readonly url: string,
    public readonly snippet: string
  ) {
    super(message);
    this.name = 'HttpFetchError';
  }
}

export interface FetchJsonOptions {
  timeoutMs?: number;
  maxRetries?: number;
  headers?: Record<string, string>;
  baseDelayMs?: number;
  skipConditionalCache?: boolean;
}

const DEFAULT_USER_AGENT = 'SportReporterBot/0.1 (+https://github.com/JustinBSG/Sport_Reporter)';
const HTTP_CACHE_MAX_ENTRIES = 200;
const HTTP_CACHE_MAX_TOTAL_BYTES = 8 * 1024 * 1024;
const HTTP_CACHE_MAX_ENTRY_BYTES = 512 * 1024;
const HTTP_CACHE_TTL_MS = 30 * 60 * 1000;
const HTTP_CACHE_SWEEP_INTERVAL_MS = 5 * 60 * 1000;

type HttpCacheKind = 'json' | 'text';

interface CachedHttpEntry {
  body: string;
  bytes: number;
  etag?: string;
  lastModified?: string;
  lastAccessedAt: number;
}

const httpConditionalCache = new Map<string, CachedHttpEntry>();
let httpConditionalCacheBytes = 0;
let httpCacheSweepTimer: NodeJS.Timeout | undefined;

function deleteHttpCacheEntry(cacheKey: string, entry: CachedHttpEntry): void {
  httpConditionalCacheBytes -= entry.bytes;
  httpConditionalCache.delete(cacheKey);
}

function stopHttpSweepTimerIfEmpty(): void {
  if (httpConditionalCache.size === 0 && httpCacheSweepTimer) {
    clearInterval(httpCacheSweepTimer);
    httpCacheSweepTimer = undefined;
  }
}

function ensureHttpSweepTimer(): void {
  if (httpCacheSweepTimer) {
    return;
  }
  httpCacheSweepTimer = setInterval(() => {
    sweepHttpConditionalCache();
  }, HTTP_CACHE_SWEEP_INTERVAL_MS);
  httpCacheSweepTimer.unref();
}

export function sweepHttpConditionalCache(nowMs = Date.now()): number {
  let evicted = 0;
  for (const [cacheKey, entry] of httpConditionalCache) {
    if (nowMs - entry.lastAccessedAt >= HTTP_CACHE_TTL_MS) {
      deleteHttpCacheEntry(cacheKey, entry);
      evicted += 1;
    }
  }
  stopHttpSweepTimerIfEmpty();
  return evicted;
}

export function clearHttpConditionalCache(): void {
  httpConditionalCache.clear();
  httpConditionalCacheBytes = 0;
  if (httpCacheSweepTimer) {
    clearInterval(httpCacheSweepTimer);
    httpCacheSweepTimer = undefined;
  }
}

function hasConditionalRequestHeader(headers: Record<string, string>): boolean {
  for (const key of Object.keys(headers)) {
    const lower = key.toLowerCase();
    if (lower === 'if-none-match' || lower === 'if-modified-since') {
      return true;
    }
  }
  return false;
}

function getValidHttpCacheEntry(cacheKey: string, nowMs: number): CachedHttpEntry | undefined {
  const entry = httpConditionalCache.get(cacheKey);
  if (!entry) {
    return undefined;
  }
  if (nowMs - entry.lastAccessedAt >= HTTP_CACHE_TTL_MS) {
    deleteHttpCacheEntry(cacheKey, entry);
    stopHttpSweepTimerIfEmpty();
    return undefined;
  }
  return entry;
}

function setHttpCacheEntry(
  cacheKey: string,
  body: string,
  bytes: number,
  etag: string | undefined,
  lastModified: string | undefined,
  nowMs: number
): void {
  const existing = httpConditionalCache.get(cacheKey);
  if (existing) {
    deleteHttpCacheEntry(cacheKey, existing);
  }
  while (
    httpConditionalCache.size >= HTTP_CACHE_MAX_ENTRIES ||
    (httpConditionalCache.size > 0 && httpConditionalCacheBytes + bytes > HTTP_CACHE_MAX_TOTAL_BYTES)
  ) {
    const oldestKey = httpConditionalCache.keys().next().value;
    if (oldestKey === undefined) break;
    const oldest = httpConditionalCache.get(oldestKey);
    if (oldest) {
      deleteHttpCacheEntry(oldestKey, oldest);
    }
  }
  httpConditionalCache.set(cacheKey, {
    body,
    bytes,
    etag,
    lastModified,
    lastAccessedAt: nowMs,
  });
  httpConditionalCacheBytes += bytes;
  ensureHttpSweepTimer();
}

function deleteHttpCacheKey(cacheKey: string): void {
  const existing = httpConditionalCache.get(cacheKey);
  if (existing) {
    deleteHttpCacheEntry(cacheKey, existing);
    stopHttpSweepTimerIfEmpty();
  }
}

function isRetryableStatus(status: number): boolean {
  return status === 429 || (status >= 500 && status <= 599);
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export type JsonFetcher = (url: string, options?: FetchJsonOptions) => Promise<unknown>;
export type TextFetcher = (url: string, options?: FetchJsonOptions) => Promise<string>;

async function fetchWithRetry<T>(
  kind: HttpCacheKind,
  url: string,
  options: FetchJsonOptions,
  defaultAccept: string,
  parseText: (rawText: string) => T
): Promise<T> {
  const timeoutMs = options.timeoutMs ?? 10_000;
  const maxRetries = options.maxRetries ?? 3;
  const baseDelayMs = options.baseDelayMs ?? 500;
  const baseHeaders: Record<string, string> = {
    'User-Agent': DEFAULT_USER_AGENT,
    Accept: defaultAccept,
    ...options.headers,
  };
  const useConditionalCache =
    !options.skipConditionalCache && !hasConditionalRequestHeader(baseHeaders);
  const cacheKey = `${kind}:${url}`;

  let lastError: unknown;

  for (let attempt = 1; attempt <= maxRetries; attempt += 1) {
    try {
      const nowMs = Date.now();
      const cachedEntry = useConditionalCache ? getValidHttpCacheEntry(cacheKey, nowMs) : undefined;
      const requestHeaders: Record<string, string> = cachedEntry
        ? {
            ...baseHeaders,
            ...(cachedEntry.etag ? { 'If-None-Match': cachedEntry.etag } : {}),
            ...(cachedEntry.lastModified ? { 'If-Modified-Since': cachedEntry.lastModified } : {}),
          }
        : baseHeaders;

      const response = await fetch(url, {
        headers: requestHeaders,
        signal: AbortSignal.timeout(timeoutMs),
      });

      if (response.status === 304 && useConditionalCache && cachedEntry) {
        await response.body?.cancel().catch(() => undefined);
        if (httpConditionalCache.get(cacheKey) === cachedEntry) {
          cachedEntry.lastAccessedAt = Date.now();
          httpConditionalCache.delete(cacheKey);
          httpConditionalCache.set(cacheKey, cachedEntry);
        }
        return parseText(cachedEntry.body);
      }

      if (!response.ok) {
        const bodyText = await response.text().catch(() => '');
        const snippet = bodyText.replace(/\s+/g, ' ').trim().slice(0, 300);
        const err = new HttpFetchError(
          `HTTP ${response.status} fetching ${url}`,
          response.status,
          url,
          snippet
        );

        if (isRetryableStatus(response.status) && attempt < maxRetries) {
          lastError = err;
          await sleep(baseDelayMs * Math.pow(2, attempt - 1));
          continue;
        }
        throw err;
      }

      const rawText = await response.text();
      const parsed = parseText(rawText);

      if (useConditionalCache && response.status === 200) {
        const etag = response.headers.get('etag')?.trim() || undefined;
        const lastModified = response.headers.get('last-modified')?.trim() || undefined;
        const byteLength = Buffer.byteLength(rawText, 'utf8');
        if ((etag || lastModified) && byteLength <= HTTP_CACHE_MAX_ENTRY_BYTES) {
          setHttpCacheEntry(cacheKey, rawText, byteLength, etag, lastModified, Date.now());
        } else {
          deleteHttpCacheKey(cacheKey);
        }
      }

      return parsed;
    } catch (err) {
      if (err instanceof HttpFetchError) {
        throw err;
      }
      lastError = err;
      if (attempt < maxRetries) {
        await sleep(baseDelayMs * Math.pow(2, attempt - 1));
        continue;
      }
      const message = err instanceof Error ? err.message : String(err);
      throw new HttpFetchError(`Network error fetching ${url}: ${message}`, 0, url, message.slice(0, 300));
    }
  }

  throw lastError instanceof Error
    ? lastError
    : new HttpFetchError(`Failed fetching ${url}`, 0, url, '');
}

export async function fetchJson(
  url: string,
  options: FetchJsonOptions = {}
): Promise<unknown> {
  return fetchWithRetry('json', url, options, 'application/json', (rawText) => JSON.parse(rawText) as unknown);
}

export async function fetchText(
  url: string,
  options: FetchJsonOptions = {}
): Promise<string> {
  return fetchWithRetry(
    'text',
    url,
    options,
    'application/rss+xml, application/xml, text/xml;q=0.9, */*;q=0.8',
    (rawText) => rawText
  );
}

// Keep large batches from opening a connection and buffering a response for every item at once.
export function limitConcurrency(max: number) {
  if (!Number.isInteger(max) || max < 1) throw new RangeError('Expected a positive concurrency limit');
  const waiting: Array<() => void> = [];
  let active = 0;
  return async function run<T>(task: () => Promise<T>): Promise<T> {
    if (active < max) active++;
    else await new Promise<void>((resolve) => waiting.push(resolve));
    try {
      return await task();
    } finally {
      const next = waiting.shift();
      if (next) next();
      else active--;
    }
  };
}
