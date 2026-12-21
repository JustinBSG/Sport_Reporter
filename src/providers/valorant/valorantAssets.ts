import { svgToPngBuffer } from '../../core/svgRenderer.js';
import type { TextFetcher } from '../http.js';
import { fetchCachedImageDataUri } from '../imageCache.js';
import {
  computeValorantMapMvp,
  fetchVlrPlayerPortraitUrl,
  type ValorantPlayerMapStat,
  type ValorantSeriesSummary,
} from './valorantSeriesSummary.js';

const VALORANT_API_AGENTS_URL = 'https://valorant-api.com/v1/agents?isPlayableCharacter=true';
const VALORANT_API_MAPS_URL = 'https://valorant-api.com/v1/maps';
const VALORANT_ASSET_USER_AGENT =
  'SportReporterBot/2.3 (+https://github.com/JustinBSG/Sport_Reporter)';
const MAX_IMAGE_BYTES = 4 * 1024 * 1024;
const MAX_MAP_SPLASH_DOWNLOAD_BYTES = 10 * 1024 * 1024;
const ASSET_FETCH_TIMEOUT_MS = 6000;

interface ValorantApiMeta {
  agentIcons: Map<string, string>;
  agentPortraits: Map<string, string>;
  mapSplashes: Map<string, string>;
}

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

function downscaleMapSplashPng(rawDataUri: string): Buffer {
  return svgToPngBuffer(
    `<svg xmlns="http://www.w3.org/2000/svg" width="256" height="650"><image href="${rawDataUri}" x="0" y="0" width="256" height="650" preserveAspectRatio="xMidYMid slice"/></svg>`
  );
}

function fetchImageDataUri(
  rawUrl: string | null | undefined,
  options?: { maxDownloadBytes?: number; verticalMapCrop?: boolean }
): Promise<string | null> {
  return fetchCachedImageDataUri(rawUrl, {
    userAgent: VALORANT_ASSET_USER_AGENT,
    maxBytes: options?.maxDownloadBytes ?? MAX_IMAGE_BYTES,
    timeoutMs: ASSET_FETCH_TIMEOUT_MS,
    allowWebp: true,
    cacheKeySuffix: options?.verticalMapCrop ? ':vmap' : undefined,
    transform: options?.verticalMapCrop
      ? (rawDataUri) => `data:image/png;base64,${downscaleMapSplashPng(rawDataUri).toString('base64')}`
      : undefined,
  });
}

function findTopValorantPlayer(
  players: readonly ValorantPlayerMapStat[]
): ValorantPlayerMapStat | undefined {
  let best: ValorantPlayerMapStat | undefined;
  for (const player of players) {
    if (
      !best ||
      player.acs > best.acs ||
      (player.acs === best.acs && (player.rating ?? 0) > (best.rating ?? 0)) ||
      (player.acs === best.acs &&
        (player.rating ?? 0) === (best.rating ?? 0) &&
        player.kills > best.kills)
    ) {
      best = player;
    }
  }
  return best;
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

    const topA = findTopValorantPlayer(map.teamAPlayers);
    const topB = findTopValorantPlayer(map.teamBPlayers);
    if (topA) queueAgentPortrait(topA.agent);
    if (topB) queueAgentPortrait(topB.agent);

    const queueAgentIcon = (agentName: string): void => {
      const agentKey = normalizeLookup(agentName);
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
    };
    for (const player of map.teamAPlayers) queueAgentIcon(player.agent);
    for (const player of map.teamBPlayers) queueAgentIcon(player.agent);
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
