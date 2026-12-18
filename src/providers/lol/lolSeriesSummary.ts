import { DEFAULT_LOL_ESPORTS_API_KEY } from '../../config/env.js';
import { fetchJson, limitConcurrency, type JsonFetcher } from '../http.js';
import { normalizeAssetUrl } from './lolAssets.js';
import { getLeaguepediaTeamNames, getRiotTeamSlug, resolveLolTeamId } from './teamMapper.js';

const RIOT_ESPORTS_BASE_URL = 'https://esports-api.lolesports.com/persisted/gw';
const timelineSlot = limitConcurrency(8);
const RIOT_LIVESTATS_BASE_URL = 'https://feed.lolesports.com/livestats/v1';
const LEAGUEPEDIA_API_URL = 'https://lol.fandom.com/api.php';
const LEAGUEPEDIA_UA = 'SportReporterBot/0.2 (+https://github.com/JustinBSG/Sport_Reporter)';

export type LolRole = 'TOP' | 'JUNGLE' | 'MID' | 'BOTTOM' | 'SUPPORT';
export const LOL_ROLE_ORDER: readonly LolRole[] = ['TOP', 'JUNGLE', 'MID', 'BOTTOM', 'SUPPORT'];

export type LolDragonType =
  | 'infernal'
  | 'mountain'
  | 'ocean'
  | 'cloud'
  | 'hextech'
  | 'chemtech'
  | 'elder'
  | 'unknown';

export interface LolPlayerGameStats {
  name: string;
  champion: string;
  role: LolRole;
  kills: number;
  deaths: number;
  assists: number;
  cs: number;
  gold: number;
  damageToChampions: number;
}

export interface LolTeamGameStats {
  teamId: string;
  code: string;
  name: string;
  logoUrl?: string;
  side: 'blue' | 'red';
  won: boolean;
  seriesScoreAfterGame: number;
  kills: number;
  deaths: number;
  assists: number;
  gold: number;
  towers: number;
  voidGrubs: number;
  heralds: number;
  dragons: number;
  dragonTypes: LolDragonType[];
  elders: number;
  barons: number;
  bans: string[];
  players: LolPlayerGameStats[];
}

export interface LolGoldTimelinePoint {
  minute: number;
  blueGold: number;
  redGold: number;
  goldDiff: number;
}

export interface LolObjectiveMarker {
  minute: number;
  side: 'blue' | 'red';
  type: 'herald' | 'baron' | 'elder';
}

export interface LolGameSummary {
  gameNumber: number;
  riotGameId?: string;
  durationText: string;
  durationMinutes: number;
  playedAtUtc?: string;
  blueTeam: LolTeamGameStats;
  redTeam: LolTeamGameStats;
  goldTimeline: LolGoldTimelinePoint[];
  objectiveMarkers: LolObjectiveMarker[];
}

export interface LolMvpGameHighlight {
  gameNumber: number;
  champion: string;
  won: boolean;
  kills: number;
  deaths: number;
  assists: number;
  damageToChampions: number;
}

export interface LolSeriesMvpSummary {
  playerName: string;
  teamId: string;
  teamCode: string;
  teamName: string;
  teamLogoUrl?: string;
  playerImageUrl?: string;
  role: LolRole;
  source: 'official' | 'stats';
  seriesKills: number;
  seriesDeaths: number;
  seriesAssists: number;
  killParticipationPct: number;
  avgDamageToChampions: number;
  games: LolMvpGameHighlight[];
}

export interface LolSeriesTeamHeader {
  teamId: string;
  code: string;
  name: string;
  logoUrl?: string;
  score: number;
}

export interface LolSeriesSummary {
  matchId: string;
  tournamentName: string;
  stageName?: string;
  bestOf: number;
  dateUtc: string;
  completed: boolean;
  teamA: LolSeriesTeamHeader;
  teamB: LolSeriesTeamHeader;
  winnerTeamId: string | null;
  games: LolGameSummary[];
  /** Strictly null while the BO3/BO5 series is still in progress; populated only after completion. */
  mvp: LolSeriesMvpSummary | null;
}

export interface RawLeaguepediaMatchRow {
  OverviewPage?: string | null;
  'DateTime UTC'?: string | null;
  DateTime_UTC?: string | null;
  Tab?: string | null;
  BestOf?: string | number | null;
  Team1?: string | null;
  Team2?: string | null;
  Team1Score?: string | number | null;
  Team2Score?: string | number | null;
  Winner?: string | number | null;
  MVP?: string | null;
  MatchId?: string | null;
}

export interface RawLeaguepediaGameRow {
  OverviewPage?: string | null;
  GameId?: string | null;
  MatchId?: string | null;
  'N GameInMatch'?: string | number | null;
  N_GameInMatch?: string | number | null;
  'DateTime UTC'?: string | null;
  DateTime_UTC?: string | null;
  Team1?: string | null;
  Team2?: string | null;
  WinTeam?: string | null;
  LossTeam?: string | null;
  Gamelength?: string | null;
  'Gamelength Number'?: string | number | null;
  Gamelength_Number?: string | number | null;
  Team1Kills?: string | number | null;
  Team2Kills?: string | number | null;
  Team1Gold?: string | number | null;
  Team2Gold?: string | number | null;
  Team1Towers?: string | number | null;
  Team2Towers?: string | number | null;
  Team1Dragons?: string | number | null;
  Team2Dragons?: string | number | null;
  Team1Barons?: string | number | null;
  Team2Barons?: string | number | null;
  Team1RiftHeralds?: string | number | null;
  Team2RiftHeralds?: string | number | null;
  Team1VoidGrubs?: string | number | null;
  Team2VoidGrubs?: string | number | null;
  Team1Bans?: string | null;
  Team2Bans?: string | null;
}

export interface RawLeaguepediaPlayerRow {
  GameId?: string | null;
  MatchId?: string | null;
  Side?: string | number | null;
  Team?: string | null;
  Name?: string | null;
  Link?: string | null;
  Champion?: string | null;
  Role?: string | null;
  Kills?: string | number | null;
  Deaths?: string | number | null;
  Assists?: string | number | null;
  CS?: string | number | null;
  Gold?: string | number | null;
  DamageToChampions?: string | number | null;
  PlayerWin?: string | null;
}

export interface RawRiotTimelineSample {
  minute: number;
  rfc460Timestamp?: string;
  gameState?: string;
  blueGold: number;
  redGold: number;
  blueDragons?: string[];
  redDragons?: string[];
  blueBarons?: number;
  redBarons?: number;
}

export interface RawRiotTeamMeta {
  id?: string;
  slug?: string;
  name?: string;
  code?: string;
  image?: string | null;
  players?: Array<{
    summonerName?: string;
    image?: string | null;
    role?: string | null;
  }>;
}

export interface LolSeriesFixtureInput {
  matchId: string;
  eventDetails?: {
    data?: {
      event?: {
        league?: { name?: string };
        match?: {
          strategy?: { count?: number };
          teams?: Array<{
            id?: string;
            name?: string;
            code?: string;
            image?: string | null;
            result?: { gameWins?: number; outcome?: string | null } | null;
          }>;
          games?: Array<{
            id?: string;
            number?: number;
            state?: string;
          }>;
        };
      };
    };
  };
  teams?: Record<string, RawRiotTeamMeta | null | undefined>;
  leaguepedia?: {
    match?: RawLeaguepediaMatchRow | null;
    games?: RawLeaguepediaGameRow[];
    players?: RawLeaguepediaPlayerRow[];
  };
  riotTimelines?: Record<string, RawRiotTimelineSample[]>;
}

function toInt(raw: string | number | null | undefined, fallback: number = 0): number {
  if (typeof raw === 'number') {
    return Number.isFinite(raw) ? Math.trunc(raw) : fallback;
  }
  if (typeof raw === 'string') {
    const n = Number.parseInt(raw.trim(), 10);
    return Number.isFinite(n) ? n : fallback;
  }
  return fallback;
}

function toFloat(raw: string | number | null | undefined, fallback: number = 0): number {
  if (typeof raw === 'number') {
    return Number.isFinite(raw) ? raw : fallback;
  }
  if (typeof raw === 'string') {
    const n = Number.parseFloat(raw.trim());
    return Number.isFinite(n) ? n : fallback;
  }
  return fallback;
}

export function cleanLeaguepediaPlayerName(raw: string | null | undefined): string {
  if (!raw) return '';
  return raw
    .replace(/^\[\[|\]\]$/g, '')
    .split('|')[0]!
    .replace(/\s*\([^)]*\)\s*$/g, '')
    .trim();
}

export function normalizeLolRole(raw: string | null | undefined): LolRole {
  const lower = (raw ?? '').trim().toLowerCase();
  if (lower === 'top') return 'TOP';
  if (lower === 'jungle' || lower === 'jng') return 'JUNGLE';
  if (lower === 'mid' || lower === 'middle') return 'MID';
  if (lower === 'bot' || lower === 'bottom' || lower === 'adc' || lower === 'ad carry') {
    return 'BOTTOM';
  }
  return 'SUPPORT';
}

function normalizeDragonType(raw: string): LolDragonType {
  const lower = raw.trim().toLowerCase();
  if (lower.includes('infernal') || lower.includes('fire')) return 'infernal';
  if (lower.includes('mountain') || lower.includes('earth')) return 'mountain';
  if (lower.includes('ocean') || lower.includes('water')) return 'ocean';
  if (lower.includes('cloud') || lower.includes('air')) return 'cloud';
  if (lower.includes('hextech')) return 'hextech';
  if (lower.includes('chemtech')) return 'chemtech';
  if (lower.includes('elder')) return 'elder';
  return 'unknown';
}

function deriveTeamCode(teamName: string, knownCode?: string): string {
  if (knownCode && knownCode.trim().length > 0) {
    return knownCode.trim().toUpperCase();
  }
  const canonical = resolveLolTeamId('', teamName);
  if (canonical === 'geng') return 'GEN';
  if (canonical.length <= 4) return canonical.toUpperCase();
  const words = teamName.trim().split(/\s+/).filter(Boolean);
  if (words.length >= 2) {
    return words
      .map((w) => w.charAt(0).toUpperCase())
      .join('')
      .slice(0, 4);
  }
  return teamName.trim().slice(0, 3).toUpperCase();
}

function parseCsvList(raw: string | null | undefined): string[] {
  if (!raw) return [];
  return raw
    .split(',')
    .map((item) => item.trim())
    .filter((item) => item.length > 0 && item.toLowerCase() !== 'none');
}

function parseUtcDate(raw: string | null | undefined): string {
  const trimmed = raw?.trim();
  if (!trimmed) {
    return new Date().toISOString();
  }
  const normalized = /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/.test(trimmed)
    ? `${trimmed.replace(' ', 'T')}Z`
    : trimmed;
  const ms = Date.parse(normalized);
  return Number.isNaN(ms) ? new Date().toISOString() : new Date(ms).toISOString();
}

function formatTournamentDisplay(
  overviewPage: string | null | undefined,
  riotLeagueName: string | undefined,
  tab: string | null | undefined
): string {
  if (riotLeagueName) {
    const yearMatch = overviewPage?.match(/\b(20\d{2})\b/);
    const yearPrefix = yearMatch ? `${yearMatch[1]} ` : '';
    const base = riotLeagueName.startsWith('20') ? riotLeagueName : `${yearPrefix}${riotLeagueName}`;
    return tab ? `${base} — ${tab}` : base;
  }
  if (overviewPage) {
    const cleaned = overviewPage.replace(/\/Main Event$/i, '').replace(/_/g, ' ').trim();
    return tab ? `${cleaned} — ${tab}` : cleaned;
  }
  return tab ? `LoL Esports — ${tab}` : 'LoL Esports';
}

function buildGoldTimelineAndObjectives(samples: RawRiotTimelineSample[] | undefined): {
  goldTimeline: LolGoldTimelinePoint[];
  objectiveMarkers: LolObjectiveMarker[];
  blueDragonTypes: LolDragonType[];
  redDragonTypes: LolDragonType[];
  blueElders: number;
  redElders: number;
} {
  if (!samples || samples.length === 0) {
    return {
      goldTimeline: [],
      objectiveMarkers: [],
      blueDragonTypes: [],
      redDragonTypes: [],
      blueElders: 0,
      redElders: 0,
    };
  }

  const sorted = [...samples].sort((a, b) => a.minute - b.minute);
  const goldTimeline: LolGoldTimelinePoint[] = [];
  const objectiveMarkers: LolObjectiveMarker[] = [];

  let prevBlueBarons = 0;
  let prevRedBarons = 0;
  let prevBlueElders = 0;
  let prevRedElders = 0;
  let lastBlueDragons: LolDragonType[] = [];
  let lastRedDragons: LolDragonType[] = [];

  for (const point of sorted) {
    const blueGold = point.blueGold;
    const redGold = point.redGold;
    goldTimeline.push({
      minute: point.minute,
      blueGold,
      redGold,
      goldDiff: blueGold - redGold,
    });

    const blueBarons = point.blueBarons ?? prevBlueBarons;
    const redBarons = point.redBarons ?? prevRedBarons;
    if (blueBarons > prevBlueBarons) {
      objectiveMarkers.push({ minute: point.minute, side: 'blue', type: 'baron' });
    }
    if (redBarons > prevRedBarons) {
      objectiveMarkers.push({ minute: point.minute, side: 'red', type: 'baron' });
    }
    prevBlueBarons = blueBarons;
    prevRedBarons = redBarons;

    if (point.blueDragons) {
      lastBlueDragons = point.blueDragons.map(normalizeDragonType);
      const eldersNow = lastBlueDragons.filter((d) => d === 'elder').length;
      if (eldersNow > prevBlueElders) {
        objectiveMarkers.push({ minute: point.minute, side: 'blue', type: 'elder' });
      }
      prevBlueElders = eldersNow;
    }
    if (point.redDragons) {
      lastRedDragons = point.redDragons.map(normalizeDragonType);
      const eldersNow = lastRedDragons.filter((d) => d === 'elder').length;
      if (eldersNow > prevRedElders) {
        objectiveMarkers.push({ minute: point.minute, side: 'red', type: 'elder' });
      }
      prevRedElders = eldersNow;
    }
  }

  return {
    goldTimeline,
    objectiveMarkers,
    blueDragonTypes: lastBlueDragons.filter((d) => d !== 'elder'),
    redDragonTypes: lastRedDragons.filter((d) => d !== 'elder'),
    blueElders: prevBlueElders,
    redElders: prevRedElders,
  };
}

function sortPlayersByRole(players: LolPlayerGameStats[]): LolPlayerGameStats[] {
  const rank = (role: LolRole): number => {
    const idx = LOL_ROLE_ORDER.indexOf(role);
    return idx >= 0 ? idx : 99;
  };
  return [...players].sort((a, b) => rank(a.role) - rank(b.role));
}

function buildSeriesMvp(
  games: LolGameSummary[],
  winnerTeamId: string | null,
  officialMvpRaw: string | null | undefined,
  teamMetaById: ReadonlyMap<string, RawRiotTeamMeta>
): LolSeriesMvpSummary | null {
  if (!winnerTeamId || games.length === 0) {
    return null;
  }

  const officialName = cleanLeaguepediaPlayerName(officialMvpRaw);

  interface PlayerAccumulator {
    name: string;
    teamId: string;
    teamCode: string;
    teamName: string;
    teamLogoUrl?: string;
    role: LolRole;
    kills: number;
    deaths: number;
    assists: number;
    damageTotal: number;
    teamKillsTotal: number;
    teamDamageTotal: number;
    teamGoldTotal: number;
    playerGoldTotal: number;
    games: LolMvpGameHighlight[];
  }

  const accumulators = new Map<string, PlayerAccumulator>();

  for (const game of games) {
    const sideTeam =
      game.blueTeam.teamId === winnerTeamId
        ? game.blueTeam
        : game.redTeam.teamId === winnerTeamId
          ? game.redTeam
          : null;
    if (!sideTeam) continue;

    const teamTotalDamage = sideTeam.players.reduce((s, p) => s + p.damageToChampions, 0);

    for (const player of sideTeam.players) {
      const key = player.name.trim().toLowerCase();
      const existing = accumulators.get(key) ?? {
        name: player.name,
        teamId: sideTeam.teamId,
        teamCode: sideTeam.code,
        teamName: sideTeam.name,
        teamLogoUrl: sideTeam.logoUrl,
        role: player.role,
        kills: 0,
        deaths: 0,
        assists: 0,
        damageTotal: 0,
        teamKillsTotal: 0,
        teamDamageTotal: 0,
        teamGoldTotal: 0,
        playerGoldTotal: 0,
        games: [],
      };
      existing.kills += player.kills;
      existing.deaths += player.deaths;
      existing.assists += player.assists;
      existing.damageTotal += player.damageToChampions;
      existing.teamKillsTotal += Math.max(1, sideTeam.kills);
      existing.teamDamageTotal += Math.max(1, teamTotalDamage);
      existing.teamGoldTotal += Math.max(1, sideTeam.gold);
      existing.playerGoldTotal += player.gold;
      existing.games.push({
        gameNumber: game.gameNumber,
        champion: player.champion,
        won: sideTeam.won,
        kills: player.kills,
        deaths: player.deaths,
        assists: player.assists,
        damageToChampions: player.damageToChampions,
      });
      accumulators.set(key, existing);
    }
  }

  if (accumulators.size === 0) {
    return null;
  }

  let selected: PlayerAccumulator | null = null;
  let source: 'official' | 'stats' = 'stats';

  if (officialName) {
    const matched = accumulators.get(officialName.toLowerCase());
    if (matched) {
      selected = matched;
      source = 'official';
    }
  }

  if (!selected) {
    let bestScore = -Infinity;
    for (const acc of accumulators.values()) {
      const kda = (acc.kills + acc.assists) / Math.max(1, acc.deaths);
      const kp = (acc.kills + acc.assists) / Math.max(1, acc.teamKillsTotal);
      const dmgShare = acc.damageTotal / Math.max(1, acc.teamDamageTotal);
      const goldShare = acc.playerGoldTotal / Math.max(1, acc.teamGoldTotal);
      const impact = kda * 2.2 + kp * 10 + dmgShare * 12 + goldShare * 5;
      if (impact > bestScore) {
        bestScore = impact;
        selected = acc;
      }
    }
  }

  if (!selected) {
    return null;
  }

  const teamMeta = teamMetaById.get(selected.teamId);
  const matchedPlayerMeta = teamMeta?.players?.find(
    (p) => p.summonerName?.trim().toLowerCase() === selected!.name.trim().toLowerCase()
  );

  return {
    playerName: selected.name,
    teamId: selected.teamId,
    teamCode: selected.teamCode,
    teamName: selected.teamName,
    teamLogoUrl: selected.teamLogoUrl ?? normalizeAssetUrl(teamMeta?.image) ?? undefined,
    playerImageUrl: normalizeAssetUrl(matchedPlayerMeta?.image) ?? undefined,
    role: selected.role,
    source,
    seriesKills: selected.kills,
    seriesDeaths: selected.deaths,
    seriesAssists: selected.assists,
    killParticipationPct: Math.min(
      100,
      Math.round(((selected.kills + selected.assists) / Math.max(1, selected.teamKillsTotal)) * 100)
    ),
    avgDamageToChampions: Math.round(selected.damageTotal / Math.max(1, selected.games.length)),
    games: selected.games.sort((a, b) => a.gameNumber - b.gameNumber),
  };
}

function gameNumberOf(game: RawLeaguepediaGameRow, fallback = 0): number {
  return toInt(game['N GameInMatch'] ?? game.N_GameInMatch, fallback);
}

function byGameNumber(a: RawLeaguepediaGameRow, b: RawLeaguepediaGameRow): number {
  return gameNumberOf(a) - gameNumberOf(b);
}

export function parseLolSeriesFromSources(input: LolSeriesFixtureInput): LolSeriesSummary {
  const lpMatch = input.leaguepedia?.match ?? null;
  const lpGames = [...(input.leaguepedia?.games ?? [])].sort(byGameNumber);
  const lpPlayers = input.leaguepedia?.players ?? [];
  const riotEvent = input.eventDetails?.data?.event;
  const riotMatch = riotEvent?.match;

  const teamMetaById = new Map<string, RawRiotTeamMeta>();
  for (const meta of Object.values(input.teams ?? {})) {
    if (!meta) continue;
    const cid = resolveLolTeamId(meta.code ?? '', meta.name ?? '');
    teamMetaById.set(cid, meta);
  }
  for (const rt of riotMatch?.teams ?? []) {
    const cid = resolveLolTeamId(rt.code ?? '', rt.name ?? '');
    if (!teamMetaById.has(cid)) {
      teamMetaById.set(cid, {
        id: rt.id,
        name: rt.name,
        code: rt.code,
        image: rt.image,
      });
    } else if (rt.image && !teamMetaById.get(cid)?.image) {
      teamMetaById.get(cid)!.image = rt.image;
    }
  }

  const teamAName =
    lpMatch?.Team1?.trim() || riotMatch?.teams?.[0]?.name?.trim() || lpGames[0]?.Team1?.trim() || 'Team A';
  const teamBName =
    lpMatch?.Team2?.trim() || riotMatch?.teams?.[1]?.name?.trim() || lpGames[0]?.Team2?.trim() || 'Team B';
  const teamAId = resolveLolTeamId(riotMatch?.teams?.[0]?.code ?? '', teamAName);
  const teamBId = resolveLolTeamId(riotMatch?.teams?.[1]?.code ?? '', teamBName);
  const teamACode = deriveTeamCode(teamAName, teamMetaById.get(teamAId)?.code);
  const teamBCode = deriveTeamCode(teamBName, teamMetaById.get(teamBId)?.code);

  const riotGames = riotMatch?.games ?? [];
  const bestOf =
    toInt(lpMatch?.BestOf, 0) ||
    riotMatch?.strategy?.count ||
    (lpGames.length >= 4 ? 5 : lpGames.length >= 2 ? 3 : 1);

  const playersByGameId = new Map<string, RawLeaguepediaPlayerRow[]>();
  for (const row of lpPlayers) {
    const gid = row.GameId?.trim();
    if (!gid) continue;
    const list = playersByGameId.get(gid) ?? [];
    list.push(row);
    playersByGameId.set(gid, list);
  }

  const runningWins = new Map<string, number>([
    [teamAId, 0],
    [teamBId, 0],
  ]);

  const parsedGames: LolGameSummary[] = lpGames.map((g, idx) => {
    const gameNumber = gameNumberOf(g, idx + 1);
    const blueName = g.Team1?.trim() || teamAName;
    const redName = g.Team2?.trim() || teamBName;
    const blueId = resolveLolTeamId('', blueName);
    const redId = resolveLolTeamId('', redName);
    const winId = g.WinTeam ? resolveLolTeamId('', g.WinTeam) : '';
    const blueWon = winId ? winId === blueId : toInt(g.Team1Kills) >= toInt(g.Team2Kills);
    const redWon = !blueWon;

    if (blueWon) {
      runningWins.set(blueId, (runningWins.get(blueId) ?? 0) + 1);
    } else {
      runningWins.set(redId, (runningWins.get(redId) ?? 0) + 1);
    }

    const riotGame = riotGames.find((rg) => rg.number === gameNumber) ?? riotGames[idx];
    const timelineData = buildGoldTimelineAndObjectives(
      riotGame?.id ? input.riotTimelines?.[riotGame.id] : undefined
    );

    const gamePlayerRows = g.GameId ? (playersByGameId.get(g.GameId) ?? []) : [];
    const bluePlayers: LolPlayerGameStats[] = [];
    const redPlayers: LolPlayerGameStats[] = [];

    for (const pr of gamePlayerRows) {
      const sideStr = String(pr.Side ?? '').trim();
      const playerTeamId = pr.Team ? resolveLolTeamId('', pr.Team) : '';
      const isBlue = sideStr === '1' || (!sideStr && playerTeamId === blueId);
      const stat: LolPlayerGameStats = {
        name: cleanLeaguepediaPlayerName(pr.Name || pr.Link) || 'Player',
        champion: pr.Champion?.trim() || 'Unknown',
        role: normalizeLolRole(pr.Role),
        kills: toInt(pr.Kills),
        deaths: toInt(pr.Deaths),
        assists: toInt(pr.Assists),
        cs: toInt(pr.CS),
        gold: toInt(pr.Gold),
        damageToChampions: toInt(pr.DamageToChampions),
      };
      if (isBlue) {
        bluePlayers.push(stat);
      } else {
        redPlayers.push(stat);
      }
    }

    const blueKills =
      toInt(g.Team1Kills, -1) >= 0
        ? toInt(g.Team1Kills)
        : bluePlayers.reduce((s, p) => s + p.kills, 0);
    const redKills =
      toInt(g.Team2Kills, -1) >= 0
        ? toInt(g.Team2Kills)
        : redPlayers.reduce((s, p) => s + p.kills, 0);
    const blueDeaths =
      bluePlayers.length > 0 ? bluePlayers.reduce((s, p) => s + p.deaths, 0) : redKills;
    const redDeaths =
      redPlayers.length > 0 ? redPlayers.reduce((s, p) => s + p.deaths, 0) : blueKills;
    const blueAssists = bluePlayers.reduce((s, p) => s + p.assists, 0);
    const redAssists = redPlayers.reduce((s, p) => s + p.assists, 0);

    const blueMeta = teamMetaById.get(blueId);
    const redMeta = teamMetaById.get(redId);

    const blueTeam: LolTeamGameStats = {
      teamId: blueId,
      code: deriveTeamCode(blueName, blueMeta?.code),
      name: blueName,
      logoUrl: normalizeAssetUrl(blueMeta?.image) ?? undefined,
      side: 'blue',
      won: blueWon,
      seriesScoreAfterGame: runningWins.get(blueId) ?? 0,
      kills: blueKills,
      deaths: blueDeaths,
      assists: blueAssists,
      gold: toInt(g.Team1Gold) || bluePlayers.reduce((s, p) => s + p.gold, 0),
      towers: toInt(g.Team1Towers),
      voidGrubs: toInt(g.Team1VoidGrubs),
      heralds: toInt(g.Team1RiftHeralds),
      dragons: toInt(g.Team1Dragons) || timelineData.blueDragonTypes.length,
      dragonTypes: timelineData.blueDragonTypes,
      elders: timelineData.blueElders,
      barons: toInt(g.Team1Barons),
      bans: parseCsvList(g.Team1Bans).slice(0, 5),
      players: sortPlayersByRole(bluePlayers),
    };

    const redTeam: LolTeamGameStats = {
      teamId: redId,
      code: deriveTeamCode(redName, redMeta?.code),
      name: redName,
      logoUrl: normalizeAssetUrl(redMeta?.image) ?? undefined,
      side: 'red',
      won: redWon,
      seriesScoreAfterGame: runningWins.get(redId) ?? 0,
      kills: redKills,
      deaths: redDeaths,
      assists: redAssists,
      gold: toInt(g.Team2Gold) || redPlayers.reduce((s, p) => s + p.gold, 0),
      towers: toInt(g.Team2Towers),
      voidGrubs: toInt(g.Team2VoidGrubs),
      heralds: toInt(g.Team2RiftHeralds),
      dragons: toInt(g.Team2Dragons) || timelineData.redDragonTypes.length,
      dragonTypes: timelineData.redDragonTypes,
      elders: timelineData.redElders,
      barons: toInt(g.Team2Barons),
      bans: parseCsvList(g.Team2Bans).slice(0, 5),
      players: sortPlayersByRole(redPlayers),
    };

    const durationMinutes = toFloat(g['Gamelength Number'] ?? g.Gamelength_Number, 0);
    const durationText =
      g.Gamelength?.trim() ||
      (durationMinutes > 0
        ? `${Math.floor(durationMinutes)}:${String(Math.round((durationMinutes % 1) * 60)).padStart(2, '0')}`
        : '0:00');

    return {
      gameNumber,
      riotGameId: riotGame?.id,
      durationText,
      durationMinutes,
      playedAtUtc: parseUtcDate(g['DateTime UTC'] ?? g.DateTime_UTC),
      blueTeam,
      redTeam,
      goldTimeline: timelineData.goldTimeline,
      objectiveMarkers: timelineData.objectiveMarkers,
    };
  });

  const winsToClinch = Math.floor(bestOf / 2) + 1;
  const scoreA =
    lpMatch?.Team1Score !== undefined && lpMatch?.Team1Score !== null
      ? toInt(lpMatch.Team1Score)
      : (runningWins.get(teamAId) ?? 0);
  const scoreB =
    lpMatch?.Team2Score !== undefined && lpMatch?.Team2Score !== null
      ? toInt(lpMatch.Team2Score)
      : (runningWins.get(teamBId) ?? 0);

  const winnerRaw = lpMatch?.Winner !== undefined && lpMatch?.Winner !== null ? String(lpMatch.Winner).trim() : '';
  let winnerTeamId: string | null = null;
  if (winnerRaw === '1') {
    winnerTeamId = teamAId;
  } else if (winnerRaw === '2') {
    winnerTeamId = teamBId;
  } else if (scoreA >= winsToClinch) {
    winnerTeamId = teamAId;
  } else if (scoreB >= winsToClinch) {
    winnerTeamId = teamBId;
  }

  const completed = winnerTeamId !== null;
  const mvp = completed
    ? buildSeriesMvp(parsedGames, winnerTeamId, lpMatch?.MVP, teamMetaById)
    : null;

  return {
    matchId: input.matchId,
    tournamentName: formatTournamentDisplay(
      lpMatch?.OverviewPage,
      riotEvent?.league?.name,
      lpMatch?.Tab
    ),
    stageName: lpMatch?.Tab?.trim() || undefined,
    bestOf,
    dateUtc: parseUtcDate(lpMatch?.['DateTime UTC'] ?? lpMatch?.DateTime_UTC ?? parsedGames[0]?.playedAtUtc),
    completed,
    teamA: {
      teamId: teamAId,
      code: teamACode,
      name: teamAName,
      logoUrl: normalizeAssetUrl(teamMetaById.get(teamAId)?.image) ?? undefined,
      score: scoreA,
    },
    teamB: {
      teamId: teamBId,
      code: teamBCode,
      name: teamBName,
      logoUrl: normalizeAssetUrl(teamMetaById.get(teamBId)?.image) ?? undefined,
      score: scoreB,
    },
    winnerTeamId,
    games: parsedGames,
    mvp,
  };
}

function escapeSql(value: string): string {
  return value.replace(/\\/g, '\\\\').replace(/'/g, "\\'");
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function sampleRiotGameTimeline(
  riotGameId: string,
  durationMinutes: number,
  fetcher: JsonFetcher
): Promise<RawRiotTimelineSample[]> {
  try {
    const initial = (await fetcher(`${RIOT_LIVESTATS_BASE_URL}/window/${riotGameId}`)) as {
      frames?: Array<{ rfc460Timestamp?: string }>;
    };
    const startIso = initial.frames?.[0]?.rfc460Timestamp;
    if (!startIso) return [];
    const startMs = Date.parse(startIso);
    if (Number.isNaN(startMs)) return [];

    const totalMin = Math.max(10, Math.ceil(durationMinutes || 35));
    const stepMin = Math.max(2, Math.ceil(totalMin / 14));
    const offsets: number[] = [];
    for (let m = 0; m <= totalMin; m += stepMin) offsets.push(m);
    if (offsets[offsets.length - 1] !== totalMin) offsets.push(totalMin);

    const results = await Promise.all(
      offsets.map(async (minute): Promise<RawRiotTimelineSample | null> => {
        const targetMs = Math.floor((startMs + minute * 60_000) / 10_000) * 10_000;
        const iso = new Date(targetMs).toISOString().replace(/\.\d{3}Z$/, 'Z');
        try {
          const win = (await fetcher(
            `${RIOT_LIVESTATS_BASE_URL}/window/${riotGameId}?startingTime=${encodeURIComponent(iso)}`
          )) as {
            frames?: Array<{
              rfc460Timestamp?: string;
              gameState?: string;
              blueTeam?: { totalGold?: number; dragons?: string[]; barons?: number };
              redTeam?: { totalGold?: number; dragons?: string[]; barons?: number };
            }>;
          };
          const frame = win.frames?.[win.frames.length - 1];
          if (!frame?.blueTeam || !frame?.redTeam) return null;
          return {
            minute,
            rfc460Timestamp: frame.rfc460Timestamp,
            gameState: frame.gameState,
            blueGold: frame.blueTeam.totalGold ?? 0,
            redGold: frame.redTeam.totalGold ?? 0,
            blueDragons: frame.blueTeam.dragons,
            redDragons: frame.redTeam.dragons,
            blueBarons: frame.blueTeam.barons,
            redBarons: frame.redTeam.barons,
          };
        } catch {
          return null;
        }
      })
    );

    return results.filter((r): r is RawRiotTimelineSample => r !== null);
  } catch {
    return [];
  }
}

export interface FetchLolSeriesOptions {
  matchId: string;
  teamAId?: string;
  teamBId?: string;
  scheduledStartUtc?: string;
  riotApiKey?: string;
  fetcher?: JsonFetcher;
  leaguepediaPacingMs?: number;
  forLivingCard?: boolean;
  gameNumber?: number;
}

export function fetchLolSeriesSummary(options: FetchLolSeriesOptions): Promise<LolSeriesSummary>;
export function fetchLolSeriesSummary(
  options: FetchLolSeriesOptions,
  isNewGame: ((number: number) => boolean) | undefined
): Promise<LolSeriesSummary | null>;
export async function fetchLolSeriesSummary(
  options: FetchLolSeriesOptions,
  isNewGame?: (number: number) => boolean
): Promise<LolSeriesSummary | null> {
  const fetcher = options.fetcher ?? fetchJson;
  const riotHeaders = { 'x-api-key': options.riotApiKey ?? DEFAULT_LOL_ESPORTS_API_KEY };
  const lpHeaders = { 'User-Agent': LEAGUEPEDIA_UA };
  const pacingMs = options.leaguepediaPacingMs ?? 1550;

  async function getEventDetails(): Promise<LolSeriesFixtureInput['eventDetails']> {
    if (!/^\d+$/.test(options.matchId.trim())) return;
    const url = `${RIOT_ESPORTS_BASE_URL}/getEventDetails?hl=en-US&id=${encodeURIComponent(options.matchId)}`;
    return (await fetcher(url, { headers: riotHeaders }).catch(() => undefined)) as
      LolSeriesFixtureInput['eventDetails'];
  }

  const deferEvent = Boolean(options.teamAId && options.teamBId);
  let eventDetails = deferEvent ? undefined : await getEventDetails();
  const riotTeams = eventDetails?.data?.event?.match?.teams ?? [];
  const teamAId =
    options.teamAId ??
    (riotTeams[0] ? resolveLolTeamId(riotTeams[0].code ?? '', riotTeams[0].name ?? '') : undefined);
  const teamBId =
    options.teamBId ??
    (riotTeams[1] ? resolveLolTeamId(riotTeams[1].code ?? '', riotTeams[1].name ?? '') : undefined);

  const teamMetaMap: Record<string, RawRiotTeamMeta | null> = {};
  async function loadMetadata() {
    const tasks = [teamAId, teamBId].map(async (id) => {
      if (!id) return;
      const slug = encodeURIComponent(getRiotTeamSlug(id));
      const url = `${RIOT_ESPORTS_BASE_URL}/getTeams?hl=en-US&id=${slug}`;
      const raw = (await fetcher(url, { headers: riotHeaders }).catch(() => null)) as {
        data?: { teams?: RawRiotTeamMeta[] };
      } | null;
      teamMetaMap[id] = raw?.data?.teams?.[0] ?? null;
    });
    if (deferEvent) eventDetails = await getEventDetails();
    await Promise.all(tasks);
  }

  // Live polls already know both teams. Defer enrichment until a map needs a card.
  let metadata = isNewGame ? undefined : loadMetadata();
  let lpMatch: RawLeaguepediaMatchRow | null = null;
  let lpGames: RawLeaguepediaGameRow[] = [];
  let lpPlayers: RawLeaguepediaPlayerRow[] = [];

  if (teamAId && teamBId) {
    const namesA = getLeaguepediaTeamNames(teamAId);
    const namesB = getLeaguepediaTeamNames(teamBId);
    const inA = namesA.map((n) => `'${escapeSql(n)}'`).join(',');
    const inB = namesB.map((n) => `'${escapeSql(n)}'`).join(',');
    const startFilter = options.scheduledStartUtc
      ? (() => {
          const ms = Date.parse(options.scheduledStartUtc);
          if (Number.isNaN(ms)) return '';
          const from = new Date(ms - 48 * 3600_000).toISOString().slice(0, 19).replace('T', ' ');
          const to = new Date(ms + 48 * 3600_000).toISOString().slice(0, 19).replace('T', ' ');
          return ` AND DateTime_UTC >= '${from}' AND DateTime_UTC <= '${to}'`;
        })()
      : '';

    const whereClause = `((Team1 IN (${inA}) AND Team2 IN (${inB})) OR (Team1 IN (${inB}) AND Team2 IN (${inA})))${startFilter}`;
    const msUrl =
      `${LEAGUEPEDIA_API_URL}?action=cargoquery&format=json&tables=MatchSchedule` +
      `&fields=OverviewPage,DateTime_UTC,Tab,BestOf,Team1,Team2,Team1Score,Team2Score,Winner,MVP,MatchId` +
      `&where=${encodeURIComponent(whereClause)}&order_by=DateTime_UTC+DESC&limit=5`;

    try {
      const msRaw = (await fetcher(msUrl, { headers: lpHeaders })) as {
        cargoquery?: Array<{ title?: RawLeaguepediaMatchRow }>;
      };
      lpMatch = msRaw.cargoquery?.[0]?.title ?? null;

      if (lpMatch?.MatchId) {
        await sleep(pacingMs);
        const sgUrl =
          `${LEAGUEPEDIA_API_URL}?action=cargoquery&format=json&tables=ScoreboardGames` +
          `&fields=OverviewPage,GameId,MatchId,N_GameInMatch,DateTime_UTC,Team1,Team2,WinTeam,LossTeam,Gamelength,Gamelength_Number,Team1Kills,Team2Kills,Team1Gold,Team2Gold,Team1Towers,Team2Towers,Team1Dragons,Team2Dragons,Team1Barons,Team2Barons,Team1RiftHeralds,Team2RiftHeralds,Team1VoidGrubs,Team2VoidGrubs,Team1Bans,Team2Bans` +
          `&where=${encodeURIComponent(`MatchId='${escapeSql(lpMatch.MatchId)}'`)}&limit=10`;
        const sgRaw = (await fetcher(sgUrl, { headers: lpHeaders })) as {
          cargoquery?: Array<{ title?: RawLeaguepediaGameRow }>;
        };
        lpGames = (sgRaw.cargoquery ?? [])
          .map((r) => r.title)
          .filter((r): r is RawLeaguepediaGameRow => Boolean(r));
      }
    } catch {
      // Fall back to Riot event data when Leaguepedia is unavailable.
    }
  }

  lpGames.sort(byGameNumber);
  if (isNewGame && !lpGames.some((game, i) => isNewGame(gameNumberOf(game, i + 1)))) {
    return null;
  }
  metadata ??= loadMetadata();
  if (lpMatch?.MatchId && lpGames.length) {
    try {
      await sleep(pacingMs);
      const spUrl =
        `${LEAGUEPEDIA_API_URL}?action=cargoquery&format=json&tables=ScoreboardPlayers` +
        `&fields=GameId,MatchId,Side,Team,Name,Link,Champion,Role,Kills,Deaths,Assists,CS,Gold,DamageToChampions,PlayerWin` +
        `&where=${encodeURIComponent(`MatchId='${escapeSql(lpMatch.MatchId)}'`)}&limit=60`;
      const spRaw = (await fetcher(spUrl, { headers: lpHeaders })) as {
        cargoquery?: Array<{ title?: RawLeaguepediaPlayerRow }>;
      };
      lpPlayers = (spRaw.cargoquery ?? [])
        .map((r) => r.title)
        .filter((r): r is RawLeaguepediaPlayerRow => Boolean(r));
    } catch {
      // Gracefully degrade if Leaguepedia is temporarily unavailable
    }
  }

  await metadata;

  const riotTimelines: Record<string, RawRiotTimelineSample[]> = {};
  const riotGames = eventDetails?.data?.event?.match?.games ?? [];
  // The text card only uses the latest map's dragon totals. Retain its timeline
  // fallback when Leaguepedia has not published those counts.
  const timelineFetcher: JsonFetcher = (url) => timelineSlot(() => fetcher(url));
  await Promise.all(lpGames.map(async (game, index) => {
    const number = gameNumberOf(game, index + 1);
    if (options.gameNumber !== undefined && number !== options.gameNumber) return;
    if (options.forLivingCard) {
      if (index !== lpGames.length - 1) return;
      if (toInt(game.Team1Dragons) > 0 && toInt(game.Team2Dragons) > 0) return;
    }
    const riotGame = riotGames.find((g) => g.number === number) ?? riotGames[index];
    if (!riotGame?.id || !['completed', 'inProgress'].includes(riotGame.state ?? '')) return;
    const duration = toFloat(game['Gamelength Number'] ?? game.Gamelength_Number, 35);
    riotTimelines[riotGame.id] = await sampleRiotGameTimeline(riotGame.id, duration, timelineFetcher);
  }));

  return parseLolSeriesFromSources({
    matchId: options.matchId,
    eventDetails,
    teams: teamMetaMap,
    leaguepedia: {
      match: lpMatch,
      games: lpGames,
      players: lpPlayers,
    },
    riotTimelines,
  });
}
