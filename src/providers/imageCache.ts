import { limitConcurrency } from './http.js';

const MAX_SHARED_IMAGE_CACHE_ENTRIES = 180;
const MAX_SHARED_IMAGE_CACHE_BYTES = 16 * 1024 * 1024;
export const IMAGE_CACHE_TTL_MS = 20 * 60 * 1000;
const IMAGE_CACHE_SWEEP_INTERVAL_MS = 5 * 60 * 1000;
const DEFAULT_MAX_IMAGE_BYTES = 2 * 1024 * 1024;
const DEFAULT_FETCH_TIMEOUT_MS = 6000;
const DEFAULT_NEGATIVE_STATUSES: readonly number[] = [404];
const sharedImageSlot = limitConcurrency(8);

interface CachedImageEntry {
  dataUri: string | null;
  bytes: number;
  lastAccessedAt: number;
}

const sharedImageCache = new Map<string, CachedImageEntry>();
const sharedInFlightFetches = new Map<string, Promise<string | null>>();
let sharedImageCacheBytes = 0;
let imageCacheSweepTimer: NodeJS.Timeout | undefined;

function deleteCacheEntry(cacheKey: string, entry: CachedImageEntry): void {
  sharedImageCacheBytes -= entry.bytes;
  sharedImageCache.delete(cacheKey);
}

function stopSweepTimerIfEmpty(): void {
  if (sharedImageCache.size === 0 && imageCacheSweepTimer) {
    clearInterval(imageCacheSweepTimer);
    imageCacheSweepTimer = undefined;
  }
}

function ensureSweepTimer(): void {
  if (imageCacheSweepTimer) {
    return;
  }
  imageCacheSweepTimer = setInterval(() => {
    sweepExpiredImageCache();
  }, IMAGE_CACHE_SWEEP_INTERVAL_MS);
  imageCacheSweepTimer.unref();
}

export function sweepExpiredImageCache(nowMs = Date.now()): number {
  let evicted = 0;
  for (const [cacheKey, entry] of sharedImageCache) {
    if (nowMs - entry.lastAccessedAt >= IMAGE_CACHE_TTL_MS) {
      deleteCacheEntry(cacheKey, entry);
      evicted += 1;
    }
  }
  stopSweepTimerIfEmpty();
  return evicted;
}

export function clearSharedImageCache(): void {
  sharedImageCache.clear();
  sharedImageCacheBytes = 0;
  if (imageCacheSweepTimer) {
    clearInterval(imageCacheSweepTimer);
    imageCacheSweepTimer = undefined;
  }
}

export interface FetchImageDataUriOptions {
  userAgent: string;
  maxBytes?: number;
  timeoutMs?: number;
  allowWebp?: boolean;
  allowSvg?: boolean;
  allowAnyImageHeader?: boolean;
  negativeCacheStatuses?: readonly number[];
  decodeAmp?: boolean;
  allowNonHttpUrl?: boolean;
  cacheKeySuffix?: string;
  transform?: (rawDataUri: string) => string;
}

export function normalizeImageAssetUrl(
  rawUrl: string | null | undefined,
  options?: Pick<FetchImageDataUriOptions, 'decodeAmp' | 'allowNonHttpUrl'>
): string | null {
  if (!rawUrl) {
    return null;
  }
  const base = rawUrl.trim();
  const trimmed = options?.decodeAmp && base.includes('&amp;') ? base.replaceAll('&amp;', '&') : base;
  if (!trimmed) {
    return null;
  }
  if (trimmed.startsWith('//')) {
    return `https:${trimmed}`;
  }
  if (trimmed.startsWith('http://')) {
    return `https://${trimmed.slice('http://'.length)}`;
  }
  if (trimmed.startsWith('https://')) {
    return trimmed;
  }
  return options?.allowNonHttpUrl ? trimmed : null;
}

function detectImageMime(
  buf: Buffer,
  headerContentType: string | null,
  options: FetchImageDataUriOptions
): string | null {
  if (buf.length >= 4 && buf[0] === 0x89 && buf[1] === 0x50 && buf[2] === 0x4e && buf[3] === 0x47) {
    return 'image/png';
  }
  if (buf.length >= 3 && buf[0] === 0xff && buf[1] === 0xd8 && buf[2] === 0xff) {
    return 'image/jpeg';
  }
  if (
    buf.length >= 12 &&
    buf.subarray(0, 4).toString('ascii') === 'RIFF' &&
    buf.subarray(8, 12).toString('ascii') === 'WEBP'
  ) {
    return (options.allowWebp ?? true) ? 'image/webp' : null;
  }
  if (options.allowSvg) {
    const headText = buf.subarray(0, Math.min(buf.length, 256)).toString('utf8').trimStart();
    if (headText.startsWith('<svg') || (headText.startsWith('<?xml') && headText.includes('<svg'))) {
      return 'image/svg+xml';
    }
  }
  const cleanHeader = headerContentType?.split(';')[0]?.trim().toLowerCase() ?? '';
  if (cleanHeader === 'image/png' || cleanHeader === 'image/jpeg') {
    return cleanHeader;
  }
  if ((options.allowWebp ?? true) && cleanHeader === 'image/webp') {
    return 'image/webp';
  }
  if (options.allowSvg && cleanHeader === 'image/svg+xml') {
    return 'image/svg+xml';
  }
  if (options.allowAnyImageHeader && cleanHeader.startsWith('image/')) {
    return cleanHeader;
  }
  return null;
}

function setBoundedCacheEntry(cacheKey: string, dataUri: string | null): void {
  const nowMs = Date.now();
  const existing = sharedImageCache.get(cacheKey);
  if (existing) {
    deleteCacheEntry(cacheKey, existing);
  }
  const entryBytes = dataUri ? Buffer.byteLength(dataUri, 'utf8') : 0;
  if (
    sharedImageCache.size >= MAX_SHARED_IMAGE_CACHE_ENTRIES ||
    (sharedImageCache.size > 0 && sharedImageCacheBytes + entryBytes > MAX_SHARED_IMAGE_CACHE_BYTES)
  ) {
    sweepExpiredImageCache(nowMs);
  }
  while (
    sharedImageCache.size >= MAX_SHARED_IMAGE_CACHE_ENTRIES ||
    (sharedImageCache.size > 0 && sharedImageCacheBytes + entryBytes > MAX_SHARED_IMAGE_CACHE_BYTES)
  ) {
    const oldestKey = sharedImageCache.keys().next().value;
    if (oldestKey === undefined) break;
    const oldest = sharedImageCache.get(oldestKey);
    if (oldest) deleteCacheEntry(oldestKey, oldest);
  }
  sharedImageCache.set(cacheKey, { dataUri, bytes: entryBytes, lastAccessedAt: nowMs });
  sharedImageCacheBytes += entryBytes;
  ensureSweepTimer();
}

export async function fetchCachedImageDataUri(
  rawUrl: string | null | undefined,
  options: FetchImageDataUriOptions
): Promise<string | null> {
  const url = normalizeImageAssetUrl(rawUrl, options);
  if (!url) {
    return null;
  }
  const cacheKey = options.cacheKeySuffix ? `${url}${options.cacheKeySuffix}` : url;

  const cached = sharedImageCache.get(cacheKey);
  if (cached !== undefined) {
    const nowMs = Date.now();
    if (nowMs - cached.lastAccessedAt >= IMAGE_CACHE_TTL_MS) {
      deleteCacheEntry(cacheKey, cached);
      stopSweepTimerIfEmpty();
    } else {
      cached.lastAccessedAt = nowMs;
      sharedImageCache.delete(cacheKey);
      sharedImageCache.set(cacheKey, cached);
      return cached.dataUri;
    }
  }

  const inFlight = sharedInFlightFetches.get(cacheKey);
  if (inFlight) {
    return inFlight;
  }

  const maxBytes = options.maxBytes ?? DEFAULT_MAX_IMAGE_BYTES;
  const timeoutMs = options.timeoutMs ?? DEFAULT_FETCH_TIMEOUT_MS;
  const negativeStatuses = options.negativeCacheStatuses ?? DEFAULT_NEGATIVE_STATUSES;

  const task = sharedImageSlot(async (): Promise<string | null> => {
    try {
      const res = await fetch(url, {
        headers: { 'User-Agent': options.userAgent },
        signal: AbortSignal.timeout(timeoutMs),
      });
      if (!res.ok || Number(res.headers.get('content-length')) > maxBytes) {
        await res.body?.cancel();
        if (res.ok || negativeStatuses.includes(res.status)) {
          setBoundedCacheEntry(cacheKey, null);
        }
        return null;
      }
      const buf = Buffer.from(await res.arrayBuffer());
      if (buf.length === 0 || buf.length > maxBytes) {
        setBoundedCacheEntry(cacheKey, null);
        return null;
      }
      const mime = detectImageMime(buf, res.headers.get('content-type'), options);
      if (!mime) {
        setBoundedCacheEntry(cacheKey, null);
        return null;
      }
      const rawDataUri = `data:${mime};base64,${buf.toString('base64')}`;
      const dataUri = options.transform ? options.transform(rawDataUri) : rawDataUri;
      setBoundedCacheEntry(cacheKey, dataUri);
      return dataUri;
    } catch {
      return null;
    }
  }).finally(() => {
    sharedInFlightFetches.delete(cacheKey);
  });

  sharedInFlightFetches.set(cacheKey, task);
  return task;
}
