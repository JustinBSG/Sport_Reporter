import { limitConcurrency } from '../http.js';
import type { Cs2SeriesSummary } from './cs2SeriesSummary.js';

const MAX_IMAGE_BYTES = 2 * 1024 * 1024;
const MAX_IMAGE_CACHE_ENTRIES = 160;
const MAX_IMAGE_CACHE_BYTES = 8 * 1024 * 1024;
const ASSET_FETCH_TIMEOUT_MS = 6000;
const imageSlot = limitConcurrency(8);

interface CachedImageEntry {
  dataUri: string | null;
  bytes: number;
}

const imageDataUriCache = new Map<string, CachedImageEntry>();
const inFlightImageFetches = new Map<string, Promise<string | null>>();
let imageCacheBytes = 0;

export interface Cs2ChartAssetBundle {
  teamLogos: Record<string, string>;
  mvpPortrait: string | null;
}

export function createEmptyCs2ChartAssets(): Cs2ChartAssetBundle {
  return {
    teamLogos: {},
    mvpPortrait: null,
  };
}

function normalizeAssetUrl(rawUrl: string | null | undefined): string | null {
  if (!rawUrl) {
    return null;
  }
  const trimmed = rawUrl.trim().replaceAll('&amp;', '&');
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
  return null;
}

function sniffImageMime(buf: Buffer, fallbackHeader: string | null): string | null {
  if (buf.length >= 8 && buf[0] === 0x89 && buf[1] === 0x50 && buf[2] === 0x4e && buf[3] === 0x47) {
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
    return 'image/webp';
  }
  const headText = buf.subarray(0, Math.min(buf.length, 256)).toString('utf8').trimStart();
  if (headText.startsWith('<svg') || (headText.startsWith('<?xml') && headText.includes('<svg'))) {
    return 'image/svg+xml';
  }
  const cleanHeader = fallbackHeader?.split(';')[0]?.trim().toLowerCase() ?? '';
  if (
    cleanHeader === 'image/png' ||
    cleanHeader === 'image/jpeg' ||
    cleanHeader === 'image/webp' ||
    cleanHeader === 'image/svg+xml'
  ) {
    return cleanHeader;
  }
  return null;
}

function setBoundedCache(url: string, dataUri: string | null): void {
  const existing = imageDataUriCache.get(url);
  if (existing) {
    imageCacheBytes -= existing.bytes;
    imageDataUriCache.delete(url);
  }
  const entryBytes = dataUri ? Buffer.byteLength(dataUri, 'utf8') : 0;
  while (
    imageDataUriCache.size >= MAX_IMAGE_CACHE_ENTRIES ||
    (imageDataUriCache.size > 0 && imageCacheBytes + entryBytes > MAX_IMAGE_CACHE_BYTES)
  ) {
    const oldestKey = imageDataUriCache.keys().next().value;
    if (oldestKey === undefined) break;
    const oldest = imageDataUriCache.get(oldestKey);
    if (oldest) imageCacheBytes -= oldest.bytes;
    imageDataUriCache.delete(oldestKey);
  }
  imageDataUriCache.set(url, { dataUri, bytes: entryBytes });
  imageCacheBytes += entryBytes;
}

async function fetchImageDataUri(rawUrl: string | null | undefined): Promise<string | null> {
  const url = normalizeAssetUrl(rawUrl);
  if (!url) return null;

  const cached = imageDataUriCache.get(url);
  if (cached !== undefined) {
    imageDataUriCache.delete(url);
    imageDataUriCache.set(url, cached);
    return cached.dataUri;
  }

  const inFlight = inFlightImageFetches.get(url);
  if (inFlight) return inFlight;

  const task = imageSlot(async (): Promise<string | null> => {
    try {
      const res = await fetch(url, {
        headers: {
          'User-Agent': 'SportReporterBot/2.4 (+https://github.com/JustinBSG/Sport_Reporter)',
        },
        signal: AbortSignal.timeout(ASSET_FETCH_TIMEOUT_MS),
      });
      if (!res.ok || Number(res.headers.get('content-length')) > MAX_IMAGE_BYTES) {
        await res.body?.cancel();
        if (res.ok || res.status === 403 || res.status === 404) setBoundedCache(url, null);
        return null;
      }
      const buf = Buffer.from(await res.arrayBuffer());
      if (buf.length === 0 || buf.length > MAX_IMAGE_BYTES) {
        setBoundedCache(url, null);
        return null;
      }
      const mime = sniffImageMime(buf, res.headers.get('content-type'));
      if (!mime) {
        setBoundedCache(url, null);
        return null;
      }
      const dataUri = `data:${mime};base64,${buf.toString('base64')}`;
      setBoundedCache(url, dataUri);
      return dataUri;
    } catch {
      return null;
    }
  }).finally(() => {
    inFlightImageFetches.delete(url);
  });

  inFlightImageFetches.set(url, task);
  return task;
}

export async function loadCs2ChartAssets(
  series: Cs2SeriesSummary,
  options: { includeMvp?: boolean } = {}
): Promise<Cs2ChartAssetBundle> {
  const bundle = createEmptyCs2ChartAssets();
  const jobs: Array<Promise<void>> = [];

  for (const team of [series.teamA, series.teamB]) {
    if (team.logoUrl) {
      jobs.push(
        fetchImageDataUri(team.logoUrl).then((uri) => {
          if (uri) {
            bundle.teamLogos[team.id] = uri;
            bundle.teamLogos[team.code] = uri;
          }
        })
      );
    }
  }

  if (options.includeMvp && series.completed && series.mvp?.portraitUrl) {
    jobs.push(
      fetchImageDataUri(series.mvp.portraitUrl).then((uri) => {
        if (uri) bundle.mvpPortrait = uri;
      })
    );
  }

  await Promise.all(jobs);
  return bundle;
}
