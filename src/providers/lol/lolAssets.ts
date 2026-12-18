import { limitConcurrency } from '../http.js';
import { normalizeChampionLookupKey, registerChampionZhTw } from './championNamesZhTw.js';
import type { LolSeriesSummary } from './lolSeriesSummary.js';

const DDRAGON_VERSIONS_URL = 'https://ddragon.leagueoflegends.com/api/versions.json';
const FALLBACK_DDRAGON_VERSION = '16.24.1';
const MAX_IMAGE_BYTES = 2 * 1024 * 1024;
const MAX_IMAGE_CACHE_ENTRIES = 160;
const MAX_IMAGE_CACHE_BYTES = 8 * 1024 * 1024;
const imageSlot = limitConcurrency(8);
const ASSET_FETCH_TIMEOUT_MS = 6000;

const MANUAL_CHAMPION_KEY_MAP: Record<string, string> = {
  wukong: 'MonkeyKing',
  renataglasc: 'Renata',
  nunuwillump: 'Nunu',
  drmundo: 'DrMundo',
  jarvaniv: 'JarvanIV',
  leesin: 'LeeSin',
  masteryi: 'MasterYi',
  missfortune: 'MissFortune',
  tahmkench: 'TahmKench',
  twistedfate: 'TwistedFate',
  xinzhao: 'XinZhao',
  aurelionsol: 'AurelionSol',
  ksante: 'KSante',
  kogmaw: 'KogMaw',
  reksai: 'RekSai',
  khazix: 'Khazix',
  velkoz: 'Velkoz',
  chogath: 'Chogath',
  kaisa: 'Kaisa',
  leblanc: 'Leblanc',
  belveth: 'Belveth',
};

export interface LolChartAssetBundle {
  championIcons: Map<string, string>;
  championSplashes: Map<string, string>;
  teamLogos: Map<string, string>;
  playerPortraitDataUri?: string;
}

export function createEmptyLolChartAssets(): LolChartAssetBundle {
  return {
    championIcons: new Map(),
    championSplashes: new Map(),
    teamLogos: new Map(),
  };
}

export function normalizeAssetUrl(rawUrl: string | null | undefined): string | null {
  const trimmed = rawUrl?.trim();
  if (!trimmed) {
    return null;
  }
  if (trimmed.startsWith('http://')) {
    return `https://${trimmed.slice('http://'.length)}`;
  }
  return trimmed;
}

interface CachedImageEntry {
  dataUri: string | null;
  bytes: number;
}

const imageDataUriCache = new Map<string, CachedImageEntry>();
const inFlightImageFetches = new Map<string, Promise<string | null>>();
let imageCacheBytes = 0;
let cachedDdragonMeta: { version: string; championKeyByNorm: Map<string, string> } | null = null;
let inFlightDdragonMeta: Promise<{
  version: string;
  championKeyByNorm: Map<string, string>;
}> | null = null;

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
    if (oldestKey === undefined) {
      break;
    }
    const oldest = imageDataUriCache.get(oldestKey);
    if (oldest) {
      imageCacheBytes -= oldest.bytes;
    }
    imageDataUriCache.delete(oldestKey);
  }

  imageDataUriCache.set(url, { dataUri, bytes: entryBytes });
  imageCacheBytes += entryBytes;
}

function detectImageMimeType(buf: Buffer, headerContentType: string | null): string | null {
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
    return 'image/webp';
  }
  const cleanHeader = headerContentType?.split(';')[0]?.trim().toLowerCase() ?? '';
  if (cleanHeader.startsWith('image/')) {
    return cleanHeader;
  }
  return null;
}

async function fetchImageDataUri(rawUrl: string | null | undefined): Promise<string | null> {
  const url = normalizeAssetUrl(rawUrl);
  if (!url) {
    return null;
  }
  const cached = imageDataUriCache.get(url);
  if (cached !== undefined) {
    imageDataUriCache.delete(url);
    imageDataUriCache.set(url, cached);
    return cached.dataUri;
  }
  const existingInFlight = inFlightImageFetches.get(url);
  if (existingInFlight) {
    return existingInFlight;
  }

  const task = imageSlot(async (): Promise<string | null> => {
    try {
      const res = await fetch(url, {
        headers: {
          'User-Agent': 'SportReporterBot/0.2 (+https://github.com/JustinBSG/Sport_Reporter)',
        },
        signal: AbortSignal.timeout(ASSET_FETCH_TIMEOUT_MS),
      });
      if (!res.ok || Number(res.headers.get('content-length')) > MAX_IMAGE_BYTES) {
        await res.body?.cancel();
        if (res.ok || res.status === 404) setBoundedCache(url, null);
        return null;
      }
      const buf = Buffer.from(await res.arrayBuffer());
      if (buf.length === 0 || buf.length > MAX_IMAGE_BYTES) {
        setBoundedCache(url, null);
        return null;
      }
      const mime = detectImageMimeType(buf, res.headers.get('content-type'));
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

async function getDdragonMetadata(): Promise<{
  version: string;
  championKeyByNorm: Map<string, string>;
}> {
  if (cachedDdragonMeta) {
    return cachedDdragonMeta;
  }
  if (inFlightDdragonMeta) {
    return inFlightDdragonMeta;
  }

  inFlightDdragonMeta = (async () => {
    let version = FALLBACK_DDRAGON_VERSION;
    const championKeyByNorm = new Map<string, string>();
    try {
      const verRes = await fetch(DDRAGON_VERSIONS_URL, {
        signal: AbortSignal.timeout(ASSET_FETCH_TIMEOUT_MS),
      });
      if (verRes.ok) {
        const versions = (await verRes.json()) as unknown;
        if (Array.isArray(versions) && typeof versions[0] === 'string') {
          version = versions[0];
        }
      }
      const [champRes, champTwRes] = await Promise.all([
        fetch(`https://ddragon.leagueoflegends.com/cdn/${version}/data/en_US/champion.json`, {
          signal: AbortSignal.timeout(ASSET_FETCH_TIMEOUT_MS),
        }),
        fetch(`https://ddragon.leagueoflegends.com/cdn/${version}/data/zh_TW/champion.json`, {
          signal: AbortSignal.timeout(ASSET_FETCH_TIMEOUT_MS),
        }).catch(() => null),
      ]);
      let twData: Record<string, { id?: string; name?: string }> = {};
      if (champTwRes?.ok) {
        const twJson = (await champTwRes.json()) as {
          data?: Record<string, { id?: string; name?: string }>;
        };
        twData = twJson.data ?? {};
      }
      if (champRes.ok) {
        const json = (await champRes.json()) as {
          data?: Record<string, { id?: string; name?: string }>;
        };
        for (const entry of Object.values(json.data ?? {})) {
          if (entry.id) {
            championKeyByNorm.set(normalizeChampionLookupKey(entry.id), entry.id);
            if (entry.name) {
              championKeyByNorm.set(normalizeChampionLookupKey(entry.name), entry.id);
            }
            const twName = twData[entry.id]?.name;
            if (twName) {
              registerChampionZhTw(entry.id, twName);
              if (entry.name) {
                registerChampionZhTw(entry.name, twName);
              }
            }
          }
        }
      }
    } catch {
      // Keep fallback version & manual champion key mapping
    }

    cachedDdragonMeta = { version, championKeyByNorm };
    return cachedDdragonMeta;
  })().finally(() => {
    inFlightDdragonMeta = null;
  });

  return inFlightDdragonMeta;
}

export function resolveDdragonChampionKey(
  championName: string,
  championKeyByNorm?: ReadonlyMap<string, string>
): string {
  const norm = normalizeChampionLookupKey(championName);
  const fromDdragon = championKeyByNorm?.get(norm);
  if (fromDdragon) {
    return fromDdragon;
  }
  const fromManual = MANUAL_CHAMPION_KEY_MAP[norm];
  if (fromManual) {
    return fromManual;
  }
  return championName
    .trim()
    .replace(/[^a-zA-Z0-9]+/g, ' ')
    .split(/\s+/)
    .filter(Boolean)
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join('');
}

export async function loadLolChartAssets(
  series: LolSeriesSummary,
  options: { gameNumber?: number; includeMvp?: boolean; offline?: boolean } = {}
): Promise<LolChartAssetBundle> {
  const bundle = createEmptyLolChartAssets();
  if (options.offline) {
    return bundle;
  }

  const meta = await getDdragonMetadata();
  const targetGames =
    options.gameNumber !== undefined
      ? series.games.filter((g) => g.gameNumber === options.gameNumber)
      : series.games;

  const iconChampions = new Set<string>();
  const splashChampions = new Set<string>();
  const teamLogoJobs = new Map<string, string>();

  if (series.teamA.logoUrl) {
    teamLogoJobs.set(series.teamA.code, series.teamA.logoUrl);
  }
  if (series.teamB.logoUrl) {
    teamLogoJobs.set(series.teamB.code, series.teamB.logoUrl);
  }

  for (const game of targetGames) {
    for (const champ of [...game.blueTeam.bans, ...game.redTeam.bans]) {
      if (champ) iconChampions.add(champ);
    }
    for (const player of [...game.blueTeam.players, ...game.redTeam.players]) {
      if (player.champion) iconChampions.add(player.champion);
    }
    if (game.blueTeam.logoUrl) {
      teamLogoJobs.set(game.blueTeam.code, game.blueTeam.logoUrl);
    }
    if (game.redTeam.logoUrl) {
      teamLogoJobs.set(game.redTeam.code, game.redTeam.logoUrl);
    }
  }

  if (options.includeMvp && series.mvp) {
    for (const highlight of series.mvp.games) {
      if (highlight.champion) {
        splashChampions.add(highlight.champion);
      }
    }
  }

  const tasks: Array<Promise<void>> = [];

  for (const champ of iconChampions) {
    const key = resolveDdragonChampionKey(champ, meta.championKeyByNorm);
    const url = `https://ddragon.leagueoflegends.com/cdn/${meta.version}/img/champion/${encodeURIComponent(key)}.png`;
    tasks.push(
      fetchImageDataUri(url).then((uri) => {
        if (uri) {
          bundle.championIcons.set(champ, uri);
        }
      })
    );
  }

  for (const champ of splashChampions) {
    const key = resolveDdragonChampionKey(champ, meta.championKeyByNorm);
    const url = `https://ddragon.leagueoflegends.com/cdn/img/champion/splash/${encodeURIComponent(key)}_0.jpg`;
    tasks.push(
      fetchImageDataUri(url).then((uri) => {
        if (uri) {
          bundle.championSplashes.set(champ, uri);
        }
      })
    );
  }

  for (const [code, url] of teamLogoJobs.entries()) {
    tasks.push(
      fetchImageDataUri(url).then((uri) => {
        if (uri) {
          bundle.teamLogos.set(code, uri);
        }
      })
    );
  }

  if (options.includeMvp && series.mvp?.playerImageUrl) {
    tasks.push(
      fetchImageDataUri(series.mvp.playerImageUrl).then((uri) => {
        if (uri) {
          bundle.playerPortraitDataUri = uri;
        }
      })
    );
  }

  await Promise.all(tasks);
  return bundle;
}
