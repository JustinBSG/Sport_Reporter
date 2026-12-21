import { svgToPngBuffer } from '../../core/svgRenderer.js';
import { limitConcurrency, type TextFetcher } from '../http.js';
import {
  computeValorantMapMvp,
  fetchVlrPlayerPortraitUrl,
  type ValorantSeriesSummary,
} from './valorantSeriesSummary.js';

const VALORANT_API_AGENTS_URL = 'https://valorant-api.com/v1/agents?isPlayableCharacter=true';
const VALORANT_API_MAPS_URL = 'https://valorant-api.com/v1/maps';
const MAX_IMAGE_BYTES = 4 * 1024 * 1024;
const MAX_MAP_SPLASH_DOWNLOAD_BYTES = 10 * 1024 * 1024;
const MAX_IMAGE_CACHE_ENTRIES = 160;
const MAX_IMAGE_CACHE_BYTES = 16 * 1024 * 1024;
const ASSET_FETCH_TIMEOUT_MS = 6000;
const imageSlot = limitConcurrency(8);

interface CachedImageEntry {
  dataUri: string | null;
  bytes: number;
}

interface ValorantApiMeta {
  agentIcons: Map<string, string>;
  agentPortraits: Map<string, string>;
  mapSplashes: Map<string, string>;
}

const imageDataUriCache = new Map<string, CachedImageEntry>();
const inFlightImageFetches = new Map<string, Promise<string | null>>();
let imageCacheBytes = 0;
let cachedMeta: ValorantApiMeta | null = null;
let inFlightMeta: Promise<ValorantApiMeta | null> | null = null;

export interface ValorantChartAssetBundle {
  teamLogos: Record<string, string>;
  agentIcons: Record<string, string>;
  agentPortraits: Record<string, string>;
  mapSplashes: Record<string, string>;
  mvpPortrait: string | null;
  mapMvpPortraits: Record<number, string>;
}

export function createEmptyValorantChartAssets(): ValorantChartAssetBundle {
  return {
    teamLogos: {},
    agentIcons: {},
    agentPortraits: {},
    mapSplashes: {},
    mvpPortrait: null,
    mapMvpPortraits: {},
  };
}

function normalizeLookup(raw: string): string {
  return raw.toLowerCase().replace(/[^a-z0-9]/g, '');
}

function normalizeAssetUrl(rawUrl: string | null | undefined): string | null {
  if (!rawUrl) {
    return null;
  }
  const trimmed = rawUrl.trim();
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
  const cleanHeader = fallbackHeader?.split(';')[0]?.trim().toLowerCase() ?? '';
  if (cleanHeader === 'image/png' || cleanHeader === 'image/jpeg' || cleanHeader === 'image/webp') {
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

function downscaleMapSplashPng(rawDataUri: string): Buffer {
  return svgToPngBuffer(
    `<svg xmlns="http://www.w3.org/2000/svg" width="256" height="650"><image href="${rawDataUri}" x="0" y="0" width="256" height="650" preserveAspectRatio="xMidYMid slice"/></svg>`
  );
}

async function fetchImageDataUri(
  rawUrl: string | null | undefined,
  options?: { maxDownloadBytes?: number; verticalMapCrop?: boolean }
): Promise<string | null> {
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

  const limit = options?.maxDownloadBytes ?? MAX_IMAGE_BYTES;

  const task = imageSlot(async (): Promise<string | null> => {
    try {
      const res = await fetch(url, {
        headers: {
          'User-Agent': 'SportReporterBot/2.3 (+https://github.com/JustinBSG/Sport_Reporter)',
        },
        signal: AbortSignal.timeout(ASSET_FETCH_TIMEOUT_MS),
      });
      if (!res.ok || Number(res.headers.get('content-length')) > limit) {
        await res.body?.cancel();
        if (res.ok || res.status === 404) setBoundedCache(url, null);
        return null;
      }
      const buf = Buffer.from(await res.arrayBuffer());
      if (buf.length === 0 || buf.length > limit) {
        setBoundedCache(url, null);
        return null;
      }
      const mime = sniffImageMime(buf, res.headers.get('content-type'));
      if (!mime) {
        setBoundedCache(url, null);
        return null;
      }
      const rawDataUri = `data:${mime};base64,${buf.toString('base64')}`;
      const dataUri = options?.verticalMapCrop
        ? `data:image/png;base64,${downscaleMapSplashPng(rawDataUri).toString('base64')}`
        : rawDataUri;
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

async function loadValorantApiMeta(): Promise<ValorantApiMeta | null> {
  if (cachedMeta) return cachedMeta;
  if (inFlightMeta) return inFlightMeta;

  inFlightMeta = (async (): Promise<ValorantApiMeta | null> => {
    try {
      const [agentsRes, mapsRes] = await Promise.all([
        fetch(VALORANT_API_AGENTS_URL, { signal: AbortSignal.timeout(ASSET_FETCH_TIMEOUT_MS) }),
        fetch(VALORANT_API_MAPS_URL, { signal: AbortSignal.timeout(ASSET_FETCH_TIMEOUT_MS) }),
      ]);
      const agentIcons = new Map<string, string>();
      const agentPortraits = new Map<string, string>();
      const mapSplashes = new Map<string, string>();

      if (agentsRes.ok) {
        const json = (await agentsRes.json()) as {
          data?: Array<{
            displayName?: string;
            displayIcon?: string;
            displayIconSmall?: string;
            fullPortrait?: string;
            fullPortraitV2?: string;
            bustPortrait?: string;
          }>;
        };
        for (const agent of json.data ?? []) {
          if (!agent.displayName) continue;
          const key = normalizeLookup(agent.displayName);
          const icon = agent.displayIcon ?? agent.displayIconSmall;
          if (icon) {
            agentIcons.set(key, icon);
          }
          const portrait = agent.fullPortrait ?? agent.fullPortraitV2 ?? agent.bustPortrait;
          if (portrait) {
            agentPortraits.set(key, portrait);
          }
        }
      }

      if (mapsRes.ok) {
        const json = (await mapsRes.json()) as {
          data?: Array<{
            displayName?: string;
            splash?: string;
            listViewIconTall?: string;
            listViewIcon?: string;
          }>;
        };
        for (const map of json.data ?? []) {
          const img = map.splash ?? map.listViewIconTall ?? map.listViewIcon;
          if (map.displayName && img) {
            mapSplashes.set(normalizeLookup(map.displayName), img);
          }
        }
      }

      if (agentIcons.size === 0 && mapSplashes.size === 0) {
        return null;
      }
      cachedMeta = { agentIcons, agentPortraits, mapSplashes };
      return cachedMeta;
    } catch {
      return null;
    } finally {
      inFlightMeta = null;
    }
  })();

  return inFlightMeta;
}

export async function loadValorantChartAssets(
  series: ValorantSeriesSummary,
  options: {
    mapNumber?: number;
    includeMvp?: boolean;
    includeMapMvp?: boolean;
    vlrFetcher?: TextFetcher;
  } = {}
): Promise<ValorantChartAssetBundle> {
  const bundle = createEmptyValorantChartAssets();
  const meta = await loadValorantApiMeta();

  const targetMaps =
    options.mapNumber !== undefined
      ? series.maps.filter((m) => m.mapNumber === options.mapNumber)
      : series.maps;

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

  const seenAgents = new Set<string>();
  const seenAgentPortraits = new Set<string>();
  const seenMaps = new Set<string>();

  const queueAgentPortrait = (agentName: string): void => {
    const key = normalizeLookup(agentName);
    if (!key || seenAgentPortraits.has(key)) return;
    seenAgentPortraits.add(key);
    const portraitUrl = meta?.agentPortraits.get(key);
    if (portraitUrl) {
      jobs.push(
        fetchImageDataUri(portraitUrl).then((uri) => {
          if (uri) bundle.agentPortraits[key] = uri;
        })
      );
    }
  };

  for (const map of targetMaps) {
    const mapKey = normalizeLookup(map.mapName);
    if (mapKey && !seenMaps.has(mapKey)) {
      seenMaps.add(mapKey);
      const mapUrl = meta?.mapSplashes.get(mapKey);
      if (mapUrl) {
        jobs.push(
          fetchImageDataUri(mapUrl, {
            maxDownloadBytes: MAX_MAP_SPLASH_DOWNLOAD_BYTES,
            verticalMapCrop: true,
          }).then((uri) => {
            if (uri) bundle.mapSplashes[mapKey] = uri;
          })
        );
      }
    }

    const topA = [...map.teamAPlayers].sort(
      (a, b) => b.acs - a.acs || (b.rating ?? 0) - (a.rating ?? 0) || b.kills - a.kills
    )[0];
    const topB = [...map.teamBPlayers].sort(
      (a, b) => b.acs - a.acs || (b.rating ?? 0) - (a.rating ?? 0) || b.kills - a.kills
    )[0];
    if (topA) queueAgentPortrait(topA.agent);
    if (topB) queueAgentPortrait(topB.agent);

    for (const player of [...map.teamAPlayers, ...map.teamBPlayers]) {
      const agentKey = normalizeLookup(player.agent);
      if (agentKey && !seenAgents.has(agentKey)) {
        seenAgents.add(agentKey);
        const agentUrl = meta?.agentIcons.get(agentKey);
        if (agentUrl) {
          jobs.push(
            fetchImageDataUri(agentUrl).then((uri) => {
              if (uri) bundle.agentIcons[agentKey] = uri;
            })
          );
        }
      }
    }
  }

  if (options.includeMvp && series.completed && series.mvp) {
    queueAgentPortrait(series.mvp.primaryAgent);
    if (series.mvp.portraitUrl) {
      jobs.push(
        fetchImageDataUri(series.mvp.portraitUrl).then((uri) => {
          if (uri) bundle.mvpPortrait = uri;
        })
      );
    }
  }

  if (options.includeMapMvp && options.mapNumber !== undefined) {
    const targetMap = series.maps.find((m) => m.mapNumber === options.mapNumber);
    if (targetMap) {
      const mapMvp = computeValorantMapMvp(targetMap, series.teamA, series.teamB);
      if (mapMvp) {
        queueAgentPortrait(mapMvp.agent);
        const portraitPromise =
          series.mvp?.portraitUrl &&
          series.mvp.ign.toLowerCase() === mapMvp.ign.toLowerCase()
            ? Promise.resolve(series.mvp.portraitUrl)
            : fetchVlrPlayerPortraitUrl(mapMvp.vlrProfilePath, options.vlrFetcher);
        jobs.push(
          portraitPromise
            .then((url) => (url ? fetchImageDataUri(url) : null))
            .then((uri) => {
              if (uri) bundle.mapMvpPortraits[targetMap.mapNumber] = uri;
            })
        );
      }
    }
  }

  await Promise.all(jobs);
  return bundle;
}
