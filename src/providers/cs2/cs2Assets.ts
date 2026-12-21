import { limitConcurrency } from '../http.js';
import type { Cs2SeriesSummary } from './cs2SeriesSummary.js';

const LIQUIPEDIA_API_URL = 'https://liquipedia.net/counterstrike/api.php';
const LIQUIPEDIA_USER_AGENT = 'SportReporterBot/2.4 (+https://github.com/JustinBSG/Sport_Reporter)';
const MAX_IMAGE_BYTES = 2 * 1024 * 1024;
const MAX_IMAGE_CACHE_ENTRIES = 160;
const MAX_IMAGE_CACHE_BYTES = 8 * 1024 * 1024;
const MAX_PORTRAIT_URL_CACHE = 120;
const ASSET_FETCH_TIMEOUT_MS = 6000;
const imageSlot = limitConcurrency(8);

const CS2_MAP_LIQUIPEDIA_FILES: Readonly<Record<string, string>> = {
  dust2: 'File:CS2_Dust_2_A_Site.jpg',
  mirage: 'File:CS2_Mirage_A_site_behind_triple.jpg',
  inferno: 'File:De_infernoCS2BSite.jpeg',
  nuke: 'File:CS2_Nuke_Outside.jpeg',
  anubis: 'File:CS2AnubisWater.jpg',
  ancient: 'File:AncientASite.jpg',
  overpass: 'File:CS2OverpassConnector.jpg',
  vertigo: 'File:CS2VertigoASite.jpeg',
  train: 'File:CS2_de_train.png',
  cache: 'File:CS2_de_cache.png',
};

interface CachedImageEntry {
  dataUri: string | null;
  bytes: number;
}

const imageDataUriCache = new Map<string, CachedImageEntry>();
const inFlightImageFetches = new Map<string, Promise<string | null>>();
let imageCacheBytes = 0;

let cachedMapImageUrls: Map<string, string> | null = null;
let inFlightMapImageUrls: Promise<Map<string, string>> | null = null;

const portraitUrlCache = new Map<string, string | null>();
const inFlightPortraitLookups = new Map<string, Promise<string | null>>();

export interface Cs2ChartAssetBundle {
  teamLogos: Record<string, string>;
  mapImages: Record<string, string>;
  mvpPortrait: string | null;
}

export function createEmptyCs2ChartAssets(): Cs2ChartAssetBundle {
  return {
    teamLogos: {},
    mapImages: {},
    mvpPortrait: null,
  };
}

export function normalizeCs2MapKey(mapName: string): string {
  const cleaned = mapName.toLowerCase().replace(/[^a-z0-9]/g, '');
  if (cleaned === 'dustii' || cleaned === 'dedust2') return 'dust2';
  if (cleaned.startsWith('de') && cleaned.length > 2 && CS2_MAP_LIQUIPEDIA_FILES[cleaned.slice(2)]) {
    return cleaned.slice(2);
  }
  return cleaned;
}

export function parseLiquipediaInfoboxImage(wikitext: string): string | null {
  const match = /\|\s*image\s*=[ \t]*([^\n|{}<]+)/i.exec(wikitext);
  if (!match?.[1]) return null;
  const cleaned = match[1]
    .replace(/<!--[\s\S]*?-->/g, '')
    .replace(/^(?:file|image)\s*:/i, '')
    .trim();
  if (!cleaned) return null;
  const lower = cleaned.toLowerCase();
  if (
    lower.includes('placeholder') ||
    lower.includes('noimage') ||
    lower.includes('no_image') ||
    lower.endsWith('.svg') ||
    lower.endsWith('.webp')
  ) {
    return null;
  }
  return cleaned;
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
    // @resvg/resvg-js silently ignores WebP data URIs; reject so callers fall back cleanly.
    return null;
  }
  const headText = buf.subarray(0, Math.min(buf.length, 256)).toString('utf8').trimStart();
  if (headText.startsWith('<svg') || (headText.startsWith('<?xml') && headText.includes('<svg'))) {
    return 'image/svg+xml';
  }
  const cleanHeader = fallbackHeader?.split(';')[0]?.trim().toLowerCase() ?? '';
  if (
    cleanHeader === 'image/png' ||
    cleanHeader === 'image/jpeg' ||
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

function setBoundedPortraitUrlCache(key: string, value: string | null): void {
  if (portraitUrlCache.has(key)) {
    portraitUrlCache.delete(key);
  }
  while (portraitUrlCache.size >= MAX_PORTRAIT_URL_CACHE) {
    const oldest = portraitUrlCache.keys().next().value;
    if (oldest === undefined) break;
    portraitUrlCache.delete(oldest);
  }
  portraitUrlCache.set(key, value);
}

interface LiquipediaImageInfoPage {
  title?: string;
  missing?: unknown;
  imageinfo?: Array<{
    url?: string;
    thumburl?: string;
    mime?: string;
  }>;
  revisions?: Array<{
    '*'?: string;
  }>;
}

interface LiquipediaQueryResponse {
  query?: {
    pages?: Record<string, LiquipediaImageInfoPage>;
  };
}

function isSupportedResvgMime(mime: string | undefined): boolean {
  if (!mime) return true;
  const clean = mime.split(';')[0]?.trim().toLowerCase() ?? '';
  return clean === 'image/png' || clean === 'image/jpeg';
}

async function fetchLiquipediaJson(url: string): Promise<LiquipediaQueryResponse | null> {
  try {
    const res = await fetch(url, {
      headers: {
        'User-Agent': LIQUIPEDIA_USER_AGENT,
        'Accept-Encoding': 'gzip',
      },
      signal: AbortSignal.timeout(ASSET_FETCH_TIMEOUT_MS),
    });
    if (!res.ok) {
      await res.body?.cancel();
      return null;
    }
    return (await res.json()) as LiquipediaQueryResponse;
  } catch {
    return null;
  }
}

async function loadMapImageUrls(): Promise<Map<string, string>> {
  if (cachedMapImageUrls) return cachedMapImageUrls;
  if (inFlightMapImageUrls) return inFlightMapImageUrls;

  inFlightMapImageUrls = (async (): Promise<Map<string, string>> => {
    const fileToMapKey = new Map<string, string>();
    const allFiles: string[] = [];
    for (const [mapKey, fileTitle] of Object.entries(CS2_MAP_LIQUIPEDIA_FILES)) {
      allFiles.push(fileTitle);
      fileToMapKey.set(fileTitle.replace(/[\s_]+/g, '').toLowerCase(), mapKey);
    }
    const url = `${LIQUIPEDIA_API_URL}?action=query&titles=${encodeURIComponent(allFiles.join('|'))}&prop=imageinfo&iiprop=url|mime&iiurlwidth=360&format=json`;
    const json = await fetchLiquipediaJson(url);
    const resolved = new Map<string, string>();
    const pages = Object.values(json?.query?.pages ?? {});
    for (const page of pages) {
      if (!page.title || page.missing !== undefined) continue;
      const mapKey = fileToMapKey.get(page.title.replace(/[\s_]+/g, '').toLowerCase());
      const info = page.imageinfo?.[0];
      const imgUrl = info?.thumburl ?? info?.url;
      if (mapKey && imgUrl && isSupportedResvgMime(info?.mime)) {
        resolved.set(mapKey, imgUrl);
      }
    }
    if (resolved.size > 0) {
      cachedMapImageUrls = resolved;
    }
    return resolved;
  })().finally(() => {
    inFlightMapImageUrls = null;
  });

  return inFlightMapImageUrls;
}

export async function fetchLiquipediaCs2PlayerPortraitUrl(ign: string): Promise<string | null> {
  const trimmed = ign.trim();
  if (!trimmed) return null;
  const cacheKey = trimmed.toLowerCase();

  const cached = portraitUrlCache.get(cacheKey);
  if (cached !== undefined) {
    portraitUrlCache.delete(cacheKey);
    portraitUrlCache.set(cacheKey, cached);
    return cached;
  }

  const inFlight = inFlightPortraitLookups.get(cacheKey);
  if (inFlight) return inFlight;

  const task = (async (): Promise<string | null> => {
    const revUrl = `${LIQUIPEDIA_API_URL}?action=query&redirects=1&titles=${encodeURIComponent(trimmed)}&prop=revisions&rvprop=content&rvsection=0&format=json`;
    const revJson = await fetchLiquipediaJson(revUrl);
    if (!revJson) return null;

    const page = Object.values(revJson.query?.pages ?? {})[0];
    const wikitext = page?.revisions?.[0]?.['*'] ?? '';
    const filename = parseLiquipediaInfoboxImage(wikitext);
    if (!filename) {
      setBoundedPortraitUrlCache(cacheKey, null);
      return null;
    }

    const fileUrl = `${LIQUIPEDIA_API_URL}?action=query&titles=${encodeURIComponent(`File:${filename}`)}&prop=imageinfo&iiprop=url|mime&iiurlwidth=480&format=json`;
    const fileJson = await fetchLiquipediaJson(fileUrl);
    if (!fileJson) return null;

    const filePage = Object.values(fileJson.query?.pages ?? {})[0];
    const info = filePage?.imageinfo?.[0];
    const imgUrl = info?.thumburl ?? info?.url ?? null;
    if (!imgUrl || !isSupportedResvgMime(info?.mime)) {
      setBoundedPortraitUrlCache(cacheKey, null);
      return null;
    }
    setBoundedPortraitUrlCache(cacheKey, imgUrl);
    return imgUrl;
  })().finally(() => {
    inFlightPortraitLookups.delete(cacheKey);
  });

  inFlightPortraitLookups.set(cacheKey, task);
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

  const mapNames = (series.seriesMaps ?? series.maps).map((m) => m.mapName);
  const uniqueMapKeys = [...new Set(mapNames.map(normalizeCs2MapKey).filter(Boolean))];
  if (uniqueMapKeys.length > 0) {
    jobs.push(
      loadMapImageUrls()
        .then(async (urlMap) => {
          await Promise.all(
            uniqueMapKeys.map(async (key) => {
              const url = urlMap.get(key);
              if (!url) return;
              const uri = await fetchImageDataUri(url);
              if (uri) bundle.mapImages[key] = uri;
            })
          );
        })
        .catch(() => undefined)
    );
  }

  if (options.includeMvp && series.completed && series.mvp) {
    const mvp = series.mvp;
    const portraitPromise = mvp.portraitUrl
      ? Promise.resolve(mvp.portraitUrl)
      : fetchLiquipediaCs2PlayerPortraitUrl(mvp.ign);
    jobs.push(
      portraitPromise
        .then((url) => (url ? fetchImageDataUri(url) : null))
        .then((uri) => {
          if (uri) bundle.mvpPortrait = uri;
        })
        .catch(() => undefined)
    );
  }

  await Promise.all(jobs);
  return bundle;
}
