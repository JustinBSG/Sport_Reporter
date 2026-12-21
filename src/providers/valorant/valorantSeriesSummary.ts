import { z } from 'zod';
import { fetchJson, fetchText, type JsonFetcher, type TextFetcher } from '../http.js';
import { decodeXmlEntities } from '../xml.js';
import { canonicalizeValorantTeamId, getVlrTeamId, resolveValorantTeam } from './teamMapper.js';

const RIOT_VAL_API_BASE = 'https://esports-api.service.valorantesports.com/persisted/val';
const VLR_BASE_URL = 'https://www.vlr.gg';
const VLR_USER_AGENT = 'SportReporterBot/2.3 (+https://github.com/JustinBSG/Sport_Reporter)';

export interface ValorantRoundOutcome {
  roundNumber: number;
  winnerSide: 'a' | 'b';
  teamSide: 'attack' | 'defense';
  method: 'elim' | 'defuse' | 'boom' | 'time' | 'unknown';
}

export interface ValorantPlayerMapStat {
  ign: string;
  teamTag: string;
  teamSide: 'a' | 'b';
  agent: string;
  vlrProfilePath?: string | null;
  rating: number | null;
  acs: number;
  kills: number;
  deaths: number;
  assists: number;
  kdDiff: number;
  kastPct: number | null;
  adr: number;
  hsPct: number | null;
  firstKills: number;
  firstDeaths: number;
}

export interface ValorantMapTeamStats {
  teamAFirstKills: number;
  teamBFirstKills: number;
  teamAThrifties: number | null;
  teamBThrifties: number | null;
  teamAPostPlantWins: number | null;
  teamAPlants: number | null;
  teamBPostPlantWins: number | null;
  teamBPlants: number | null;
  teamAClutches: number | null;
  teamBClutches: number | null;
}

export interface ValorantTeamSummaryInfo {
  id: string;
  name: string;
  code: string;
  logoUrl: string | null;
  mapWins: number;
  winner: boolean;
}

export interface ValorantMapSummary {
  mapNumber: number;
  gameId: string;
  mapName: string;
  pickedBy: 'a' | 'b' | 'decider' | null;
  duration: string | null;
  teamAScore: number;
  teamBScore: number;
  teamAAttack: number | null;
  teamADefense: number | null;
  teamBAttack: number | null;
  teamBDefense: number | null;
  winnerSide: 'a' | 'b' | null;
  rounds: ValorantRoundOutcome[];
  teamAPlayers: ValorantPlayerMapStat[];
  teamBPlayers: ValorantPlayerMapStat[];
  teamStats: ValorantMapTeamStats;
}

export interface ValorantSeriesMvpMapRow {
  mapNumber: number;
  mapName: string;
  agent: string;
  won: boolean;
  score: string;
}

export interface ValorantSeriesMvp {
  ign: string;
  teamId: string;
  teamName: string;
  teamCode: string;
  primaryAgent: string;
  vlrProfilePath: string | null;
  portraitUrl: string | null;
  avgRating: number | null;
  avgAcs: number;
  avgAdr: number;
  avgHsPct: number | null;
  avgKastPct: number | null;
  totalKills: number;
  totalDeaths: number;
  totalAssists: number;
  maps: ValorantSeriesMvpMapRow[];
}

export interface ValorantMapMvp {
  ign: string;
  teamId: string;
  teamName: string;
  teamCode: string;
  agent: string;
  mapNumber: number;
  mapName: string;
  vlrProfilePath: string | null;
  portraitUrl: string | null;
  acs: number;
  kills: number;
  deaths: number;
  assists: number;
  hsPct: number | null;
  adr: number;
  kastPct: number | null;
  rating: number | null;
}

export interface ValorantSeriesSummary {
  matchId: string;
  source: 'vlr' | 'riot' | 'hybrid';
  tournamentName: string;
  scheduledStartUtc: string;
  bestOf: number;
  completed: boolean;
  veto: string | null;
  teamA: ValorantTeamSummaryInfo;
  teamB: ValorantTeamSummaryInfo;
  maps: ValorantMapSummary[];
  mvp: ValorantSeriesMvp | null;
}

export interface FetchValorantSeriesOptions {
  matchId: string;
  vlrMatchId?: string;
  teamAId?: string;
  teamBId?: string;
  teamAName?: string;
  teamBName?: string;
  tournamentName?: string;
  scheduledStartUtc?: string;
  forLivingCard?: boolean;
  riotApiKey?: string;
  riotFetcher?: JsonFetcher;
  vlrFetcher?: TextFetcher;
}

const riotEventDetailsSchema = z.object({
  data: z.object({
    event: z.object({
      id: z.string(),
      league: z
        .object({
          name: z.string().optional(),
          slug: z.string().optional(),
        })
        .optional(),
      match: z
        .object({
          strategy: z.object({ count: z.number().optional() }).optional(),
          teams: z
            .array(
              z.object({
                id: z.string(),
                name: z.string(),
                code: z.string(),
                image: z.string().optional(),
                result: z.object({ gameWins: z.number().optional() }).optional(),
              })
            )
            .optional(),
          games: z
            .array(
              z.object({
                number: z.number(),
                id: z.string(),
                state: z.string(),
              })
            )
            .optional(),
        })
        .optional(),
    }),
  }),
});

function stripTags(html: string): string {
  return decodeXmlEntities(html.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim());
}

function normalizeUrl(raw: string | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  if (trimmed.startsWith('//')) return `https:${trimmed}`;
  if (trimmed.startsWith('http://')) return `https://${trimmed.slice('http://'.length)}`;
  return trimmed.startsWith('https://') ? trimmed : null;
}

function parseIntSafe(raw: string | undefined, fallback = 0): number {
  if (!raw) return fallback;
  const cleaned = raw.replace(/[^0-9-]/g, '');
  const parsed = Number.parseInt(cleaned, 10);
  return Number.isFinite(parsed) ? parsed : fallback;
}

function parseFloatSafe(raw: string | undefined): number | null {
  if (!raw) return null;
  const cleaned = raw.replace(/[^0-9.-]/g, '');
  const parsed = Number.parseFloat(cleaned);
  return Number.isFinite(parsed) ? parsed : null;
}

function parseMethod(src: string | undefined): ValorantRoundOutcome['method'] {
  if (!src) return 'unknown';
  const lower = src.toLowerCase();
  if (lower.includes('defuse')) return 'defuse';
  if (lower.includes('boom')) return 'boom';
  if (lower.includes('time')) return 'time';
  if (lower.includes('elim')) return 'elim';
  return 'unknown';
}

function extractSideBoth(cellHtml: string): string | undefined {
  const match = /<span class="side mod-both[^"]*"[^>]*>([\s\S]*?)<\/span>/i.exec(cellHtml);
  return match?.[1] ? stripTags(match[1]) : undefined;
}

function parseDataColValue(rowHtml: string, colName: string): string | undefined {
  const re = new RegExp(
    `<div class="ovw-cell[^"]*"[^>]*data-col="${colName}"[^>]*>([\\s\\S]*?)<\\/div>`,
    'i'
  );
  const cell = re.exec(rowHtml);
  if (!cell?.[1]) return undefined;
  return extractSideBoth(cell[1]) ?? stripTags(cell[1]);
}

function parseOvwKdaStat(rowHtml: string, colName: string): number {
  const re = new RegExp(
    `<span class="ovw-kda-stat"[^>]*data-col="${colName}"[^>]*>([\\s\\S]*?)<\\/span>`,
    'i'
  );
  const match = re.exec(rowHtml);
  if (!match?.[1]) return 0;
  return parseIntSafe(extractSideBoth(match[1]) ?? stripTags(match[1]), 0);
}

function parsePlayerRowsFromTable(tableHtml: string, teamSide: 'a' | 'b'): ValorantPlayerMapStat[] {
  const parts = tableHtml.split(/<div class="ovw-row">/i).slice(1);
  const players: ValorantPlayerMapStat[] = [];

  for (const rowHtml of parts) {
    const ignMatch = /<div class="ovw-player-name[^"]*"[^>]*>([\s\S]*?)<\/div>/i.exec(rowHtml);
    const ign = ignMatch?.[1] ? stripTags(ignMatch[1]) : '';
    if (!ign) continue;

    const tagMatch = /<div class="ovw-player-tag[^"]*"[^>]*>([\s\S]*?)<\/div>/i.exec(rowHtml);
    const teamTag = tagMatch?.[1] ? stripTags(tagMatch[1]) : '';

    const agentImgMatch = /<img[^>]+src="[^"]*\/agents\/([^."/]+)\.[^"]*"[^>]*>/i.exec(rowHtml);
    const agentAltMatch = /<span class="stats-sq mod-agent[^"]*"[^>]*>[\s\S]*?(?:title|alt)="([^"]+)"/i.exec(rowHtml);
    const rawAgent = agentAltMatch?.[1] ?? agentImgMatch?.[1] ?? 'Unknown';
    const agent = rawAgent.charAt(0).toUpperCase() + rawAgent.slice(1);
    const profileMatch = /href="(\/player\/\d+\/[^"?#]+)"/i.exec(rowHtml);
    const vlrProfilePath = profileMatch?.[1] ?? null;

    const kills = parseOvwKdaStat(rowHtml, 'kills');
    const deaths = parseOvwKdaStat(rowHtml, 'deaths');
    const assists = parseOvwKdaStat(rowHtml, 'assists');

    players.push({
      ign,
      teamTag,
      teamSide,
      agent,
      vlrProfilePath,
      rating: parseFloatSafe(parseDataColValue(rowHtml, 'rating2')),
      acs: parseIntSafe(parseDataColValue(rowHtml, 'acs'), 0),
      kills,
      deaths,
      assists,
      kdDiff: parseIntSafe(parseDataColValue(rowHtml, 'kd-diff'), kills - deaths),
      kastPct: parseFloatSafe(parseDataColValue(rowHtml, 'kast')),
      adr: parseIntSafe(parseDataColValue(rowHtml, 'adr'), 0),
      hsPct: parseFloatSafe(parseDataColValue(rowHtml, 'hsp')),
      firstKills: parseIntSafe(parseDataColValue(rowHtml, 'fb'), 0),
      firstDeaths: parseIntSafe(parseDataColValue(rowHtml, 'fd'), 0),
    });
  }

  return players;
}

function parseRoundsFromChunk(chunk: string): ValorantRoundOutcome[] {
  const rounds: ValorantRoundOutcome[] = [];
  const numSplits = chunk.split(/<div class="rnd-num">/i).slice(1);
  if (numSplits.length === 0) {
    return rounds;
  }

  for (const part of numSplits) {
    const endIdx = part.search(/<\/div>\s*<\/div>\s*(?:<div class="vlr-rounds-row-col|<\/div>)/i);
    const segment = endIdx >= 0 ? part.slice(0, endIdx + 12) : part.slice(0, 500);
    const numMatch = /^\s*(\d+)\s*<\/div>/i.exec(part);
    const roundNumber = numMatch?.[1] ? Number.parseInt(numMatch[1], 10) : 0;
    if (roundNumber <= 0) continue;

    const sqMatches = [...segment.matchAll(/<div class="rnd-sq\s*([^"]*)"[^>]*>([\s\S]*?)<\/div>/gi)];
    if (sqMatches.length < 2) continue;
    const sqA = sqMatches[0];
    const sqB = sqMatches[1];
    const aWon = /\bmod-win\b/i.test(sqA?.[1] ?? '');
    const bWon = /\bmod-win\b/i.test(sqB?.[1] ?? '');
    if (!aWon && !bWon) continue;

    const winnerSide: 'a' | 'b' = aWon ? 'a' : 'b';
    const winClasses = (aWon ? sqA?.[1] : sqB?.[1]) ?? '';
    const winInner = (aWon ? sqA?.[2] : sqB?.[2]) ?? '';
    const teamSide: 'attack' | 'defense' = /\bmod-ct\b/i.test(winClasses) ? 'defense' : 'attack';
    const imgSrc = /<img[^>]+src="([^"]+)"/i.exec(winInner)?.[1];

    rounds.push({
      roundNumber,
      winnerSide,
      teamSide,
      method: parseMethod(imgSrc),
    });
  }

  return rounds.sort((a, b) => a.roundNumber - b.roundNumber);
}

export function computeValorantSeriesMvp(
  completed: boolean,
  teamA: ValorantTeamSummaryInfo,
  teamB: ValorantTeamSummaryInfo,
  maps: readonly ValorantMapSummary[]
): ValorantSeriesMvp | null {
  if (!completed || maps.length === 0) {
    return null;
  }
  const winningSide: 'a' | 'b' | null = teamA.winner
    ? 'a'
    : teamB.winner
      ? 'b'
      : teamA.mapWins > teamB.mapWins
        ? 'a'
        : teamB.mapWins > teamA.mapWins
          ? 'b'
          : null;
  if (!winningSide) {
    return null;
  }

  const winningTeam = winningSide === 'a' ? teamA : teamB;
  const buckets = new Map<
    string,
    {
      ign: string;
      vlrProfilePath: string | null;
      agentStats: Map<string, { count: number; maxAcs: number }>;
      totalAcs: number;
      totalAdr: number;
      ratingSum: number;
      ratingCount: number;
      hsSum: number;
      hsCount: number;
      kastSum: number;
      kastCount: number;
      kills: number;
      deaths: number;
      assists: number;
      maps: ValorantSeriesMvpMapRow[];
    }
  >();

  for (const map of maps) {
    const players = winningSide === 'a' ? map.teamAPlayers : map.teamBPlayers;
    for (const p of players) {
      const key = p.ign.toLowerCase();
      let bucket = buckets.get(key);
      if (!bucket) {
        bucket = {
          ign: p.ign,
          vlrProfilePath: null,
          agentStats: new Map(),
          totalAcs: 0,
          totalAdr: 0,
          ratingSum: 0,
          ratingCount: 0,
          hsSum: 0,
          hsCount: 0,
          kastSum: 0,
          kastCount: 0,
          kills: 0,
          deaths: 0,
          assists: 0,
          maps: [],
        };
        buckets.set(key, bucket);
      }
      if (!bucket.vlrProfilePath && p.vlrProfilePath) {
        bucket.vlrProfilePath = p.vlrProfilePath;
      }
      const prevAgent = bucket.agentStats.get(p.agent);
      if (prevAgent) {
        prevAgent.count += 1;
        prevAgent.maxAcs = Math.max(prevAgent.maxAcs, p.acs);
      } else {
        bucket.agentStats.set(p.agent, { count: 1, maxAcs: p.acs });
      }
      bucket.totalAcs += p.acs;
      bucket.totalAdr += p.adr;
      if (p.rating !== null) {
        bucket.ratingSum += p.rating;
        bucket.ratingCount += 1;
      }
      if (p.hsPct !== null) {
        bucket.hsSum += p.hsPct;
        bucket.hsCount += 1;
      }
      if (p.kastPct !== null) {
        bucket.kastSum += p.kastPct;
        bucket.kastCount += 1;
      }
      bucket.kills += p.kills;
      bucket.deaths += p.deaths;
      bucket.assists += p.assists;
      const myScore = winningSide === 'a' ? map.teamAScore : map.teamBScore;
      const oppScore = winningSide === 'a' ? map.teamBScore : map.teamAScore;
      bucket.maps.push({
        mapNumber: map.mapNumber,
        mapName: map.mapName,
        agent: p.agent,
        won: map.winnerSide === winningSide,
        score: `${myScore}-${oppScore}`,
      });
    }
  }

  let best: ValorantSeriesMvp | null = null;
  let bestImpact = -Infinity;
  for (const b of buckets.values()) {
    const count = Math.max(1, b.maps.length);
    const avgAcs = Math.round(b.totalAcs / count);
    const avgAdr = Math.round(b.totalAdr / count);
    const avgRating = b.ratingCount > 0 ? Number((b.ratingSum / b.ratingCount).toFixed(2)) : null;
    const avgHsPct = b.hsCount > 0 ? Number((b.hsSum / b.hsCount).toFixed(1)) : null;
    const avgKastPct = b.kastCount > 0 ? Number((b.kastSum / b.kastCount).toFixed(1)) : null;
    let primaryAgent = 'Unknown';
    let bestCount = -1;
    let bestAcs = -1;
    for (const [agent, info] of b.agentStats.entries()) {
      if (info.count > bestCount || (info.count === bestCount && info.maxAcs > bestAcs)) {
        primaryAgent = agent;
        bestCount = info.count;
        bestAcs = info.maxAcs;
      }
    }
    const impact = (avgRating ?? 1) * 100 + avgAcs * 0.4 + avgAdr * 0.2;
    if (impact > bestImpact) {
      bestImpact = impact;
      best = {
        ign: b.ign,
        teamId: winningTeam.id,
        teamName: winningTeam.name,
        teamCode: winningTeam.code,
        primaryAgent,
        vlrProfilePath: b.vlrProfilePath,
        portraitUrl: null,
        avgRating,
        avgAcs,
        avgAdr,
        avgHsPct,
        avgKastPct,
        totalKills: b.kills,
        totalDeaths: b.deaths,
        totalAssists: b.assists,
        maps: b.maps,
      };
    }
  }

  return best;
}

export function computeValorantMapMvp(
  map: ValorantMapSummary,
  teamA: ValorantTeamSummaryInfo,
  teamB: ValorantTeamSummaryInfo,
  portraitUrl: string | null = null
): ValorantMapMvp | null {
  const pool =
    map.winnerSide === 'a'
      ? map.teamAPlayers
      : map.winnerSide === 'b'
        ? map.teamBPlayers
        : [...map.teamAPlayers, ...map.teamBPlayers];
  const top = [...pool].sort(
    (a, b) => b.acs - a.acs || (b.rating ?? 0) - (a.rating ?? 0) || b.kills - a.kills
  )[0];
  if (!top) {
    return null;
  }
  const team = top.teamSide === 'a' ? teamA : teamB;
  return {
    ign: top.ign,
    teamId: team.id,
    teamName: team.name,
    teamCode: team.code,
    agent: top.agent,
    mapNumber: map.mapNumber,
    mapName: map.mapName,
    vlrProfilePath: top.vlrProfilePath ?? null,
    portraitUrl,
    acs: top.acs,
    kills: top.kills,
    deaths: top.deaths,
    assists: top.assists,
    hsPct: top.hsPct,
    adr: top.adr,
    kastPct: top.kastPct,
    rating: top.rating,
  };
}

export function parseVlrEconomyHtml(
  html: string
): Map<string, { teamAThrifties: number; teamBThrifties: number }> {
  const result = new Map<string, { teamAThrifties: number; teamBThrifties: number }>();
  const gameMatches = [...html.matchAll(/<div class="vm-stats-game\b[^>]*data-game-id="(\d+)"[^>]*>/gi)];

  for (let i = 0; i < gameMatches.length; i += 1) {
    const current = gameMatches[i];
    if (!current?.[1] || current.index === undefined) continue;
    const gameId = current[1];
    const nextStart = gameMatches[i + 1]?.index;
    const chunk = html.slice(current.index, nextStart !== undefined ? nextStart : html.length);
    const cols = chunk.split('<div class="vlr-rounds-row-col">').slice(1);

    let teamAThrifties = 0;
    let teamBThrifties = 0;
    let validRounds = 0;

    for (const col of cols) {
      const sqs = [
        ...col.matchAll(
          /<div class="ecc-c mod-(t1|t2)"[^>]*title="([0-9.]+)k"[^>]*>\s*<div class="ecc-sq([^"]*)"/gi
        ),
      ];
      if (sqs.length < 2) continue;
      validRounds += 1;

      const aVal = Number.parseFloat(sqs[0]?.[2] ?? 'NaN');
      const aCls = sqs[0]?.[3] ?? '';
      const bVal = Number.parseFloat(sqs[1]?.[2] ?? 'NaN');
      const bCls = sqs[1]?.[3] ?? '';
      if (!Number.isFinite(aVal) || !Number.isFinite(bVal)) continue;

      if (/\bmod-bp\b/i.test(aCls) || /\bmod-bp\b/i.test(bCls)) continue;

      if (/\bmod-win\b/i.test(aCls) && bVal - aVal >= 12.5) {
        teamAThrifties += 1;
      } else if (/\bmod-win\b/i.test(bCls) && aVal - bVal >= 12.5) {
        teamBThrifties += 1;
      }
    }

    if (validRounds > 0) {
      result.set(gameId, { teamAThrifties, teamBThrifties });
    }
  }

  return result;
}

export function parseVlrPerformanceHtml(
  html: string
): Map<string, Map<string, { clutches: number; plants: number; defuses: number }>> {
  const result = new Map<string, Map<string, { clutches: number; plants: number; defuses: number }>>();
  const gameMatches = [...html.matchAll(/<div class="vm-stats-game\b[^>]*data-game-id="(\d+)"[^>]*>/gi)];

  const parseAdvCellInt = (cellHtml: string | undefined): number => {
    if (!cellHtml) return 0;
    const sqMatch = /<div class="stats-sq[^"]*"[^>]*>\s*(\d+)/i.exec(cellHtml);
    if (sqMatch?.[1]) {
      return Number.parseInt(sqMatch[1], 10);
    }
    const plain = stripTags(cellHtml);
    const numMatch = /^(\d+)/.exec(plain);
    return numMatch?.[1] ? Number.parseInt(numMatch[1], 10) : 0;
  };

  for (let i = 0; i < gameMatches.length; i += 1) {
    const current = gameMatches[i];
    if (!current?.[1] || current.index === undefined) continue;
    const gameId = current[1];
    const nextStart = gameMatches[i + 1]?.index;
    const chunk = html.slice(current.index, nextStart !== undefined ? nextStart : html.length);

    const tableMatch = /<table[^>]*class="[^"]*mod-adv-stats[^"]*"[^>]*>([\s\S]*?)<\/table>/i.exec(chunk);
    if (!tableMatch?.[1]) continue;

    const rows = [...tableMatch[1].matchAll(/<tr[^>]*>([\s\S]*?)<\/tr>/gi)];
    if (rows.length < 2) continue;

    const headers = [...(rows[0]?.[1] ?? '').matchAll(/<th[^>]*>([\s\S]*?)<\/th>/gi)].map((m) =>
      stripTags(m[1] ?? '')
    );
    const clutchIndices: number[] = [];
    let plIdx = -1;
    let deIdx = -1;
    headers.forEach((h, idx) => {
      if (/^1v[1-5]$/i.test(h)) clutchIndices.push(idx);
      else if (/^PL$/i.test(h)) plIdx = idx;
      else if (/^DE$/i.test(h)) deIdx = idx;
    });

    const playersMap = new Map<string, { clutches: number; plants: number; defuses: number }>();
    for (const row of rows.slice(1)) {
      const tds = [...(row[1] ?? '').matchAll(/<td[^>]*>([\s\S]*?)<\/td>/gi)].map((m) => m[1] ?? '');
      if (tds.length === 0) continue;
      const nameHtml = (tds[0] ?? '').replace(/<div class="team-tag[^"]*"[^>]*>[\s\S]*?<\/div>/gi, '');
      const ign = stripTags(nameHtml).toLowerCase();
      if (!ign) continue;

      let clutches = 0;
      for (const idx of clutchIndices) {
        clutches += parseAdvCellInt(tds[idx]);
      }
      const plants = plIdx >= 0 ? parseAdvCellInt(tds[plIdx]) : 0;
      const defuses = deIdx >= 0 ? parseAdvCellInt(tds[deIdx]) : 0;
      playersMap.set(ign, { clutches, plants, defuses });
    }

    if (playersMap.size > 0) {
      result.set(gameId, playersMap);
    }
  }

  return result;
}

export function parseVlrPlayerPortraitUrl(html: string): string | null {
  const match = /<div class="wf-avatar[^"]*"[^>]*>[\s\S]*?<img[^>]+src="([^"]+)"/i.exec(html);
  const url = normalizeUrl(match?.[1]);
  if (!url) return null;
  const lower = url.toLowerCase();
  if (lower.includes('/img/base/ph/') || lower.includes('sil.png')) {
    return null;
  }
  return url;
}

export function applyVlrAdvancedStats(
  series: ValorantSeriesSummary,
  perfMap: Map<string, Map<string, { clutches: number; plants: number; defuses: number }>>,
  econMap: Map<string, { teamAThrifties: number; teamBThrifties: number }>
): void {
  for (const map of series.maps) {
    const econ = econMap.get(map.gameId);
    if (econ) {
      map.teamStats.teamAThrifties = econ.teamAThrifties;
      map.teamStats.teamBThrifties = econ.teamBThrifties;
    }

    const perf = perfMap.get(map.gameId);
    if (perf) {
      let teamAClutches = 0;
      let teamAPlants = 0;
      let teamADefuses = 0;
      for (const p of map.teamAPlayers) {
        const adv = perf.get(p.ign.toLowerCase());
        if (adv) {
          teamAClutches += adv.clutches;
          teamAPlants += adv.plants;
          teamADefuses += adv.defuses;
        }
      }

      let teamBClutches = 0;
      let teamBPlants = 0;
      let teamBDefuses = 0;
      for (const p of map.teamBPlayers) {
        const adv = perf.get(p.ign.toLowerCase());
        if (adv) {
          teamBClutches += adv.clutches;
          teamBPlants += adv.plants;
          teamBDefuses += adv.defuses;
        }
      }

      const defusedByB =
        map.rounds.length > 0
          ? map.rounds.filter((r) => r.winnerSide === 'b' && r.method === 'defuse').length
          : teamBDefuses;
      const defusedByA =
        map.rounds.length > 0
          ? map.rounds.filter((r) => r.winnerSide === 'a' && r.method === 'defuse').length
          : teamADefuses;

      map.teamStats.teamAClutches = teamAClutches;
      map.teamStats.teamBClutches = teamBClutches;
      map.teamStats.teamAPlants = teamAPlants;
      map.teamStats.teamBPlants = teamBPlants;
      map.teamStats.teamAPostPlantWins = Math.max(
        0,
        Math.min(teamAPlants - defusedByB, map.teamAAttack ?? teamAPlants)
      );
      map.teamStats.teamBPostPlantWins = Math.max(
        0,
        Math.min(teamBPlants - defusedByA, map.teamBAttack ?? teamBPlants)
      );
    }
  }
}

const MAX_PORTRAIT_CACHE_ENTRIES = 100;
const vlrPlayerPortraitCache = new Map<string, string | null>();

export async function fetchVlrPlayerPortraitUrl(
  vlrProfilePath: string | null | undefined,
  vlrFetcher?: TextFetcher
): Promise<string | null> {
  if (!vlrProfilePath || !vlrProfilePath.startsWith('/player/')) {
    return null;
  }
  const useCache = vlrFetcher === undefined;
  if (useCache && vlrPlayerPortraitCache.has(vlrProfilePath)) {
    const cached = vlrPlayerPortraitCache.get(vlrProfilePath) ?? null;
    vlrPlayerPortraitCache.delete(vlrProfilePath);
    vlrPlayerPortraitCache.set(vlrProfilePath, cached);
    return cached;
  }

  const fetcher = vlrFetcher ?? fetchText;
  const html = await fetcher(`${VLR_BASE_URL}${vlrProfilePath}`, {
    headers: { 'User-Agent': VLR_USER_AGENT },
  }).catch(() => null);
  const portraitUrl = html ? parseVlrPlayerPortraitUrl(html) : null;

  if (useCache) {
    if (vlrPlayerPortraitCache.size >= MAX_PORTRAIT_CACHE_ENTRIES) {
      const oldestKey = vlrPlayerPortraitCache.keys().next().value;
      if (oldestKey !== undefined) {
        vlrPlayerPortraitCache.delete(oldestKey);
      }
    }
    vlrPlayerPortraitCache.set(vlrProfilePath, portraitUrl);
  }
  return portraitUrl;
}

export function parseVlrMatchHtml(
  html: string,
  options: { matchId: string; tournamentName?: string; scheduledStartUtc?: string } = { matchId: 'unknown' }
): ValorantSeriesSummary {
  const headerIdx = html.indexOf('match-header-vs');
  const headerChunk = headerIdx >= 0 ? html.slice(headerIdx, headerIdx + 3000) : html.slice(0, 3000);

  const teamNameMatches = [...headerChunk.matchAll(/<div class="wf-title-med[^"]*"[^>]*>([\s\S]*?)<\/div>/gi)];
  const teamAName = teamNameMatches[0]?.[1] ? stripTags(teamNameMatches[0][1]) : 'Team A';
  const teamBName = teamNameMatches[1]?.[1] ? stripTags(teamNameMatches[1][1]) : 'Team B';

  const logoMatches = [...headerChunk.matchAll(/<img[^>]+src="([^"]*owcdn\.net[^"]*)"/gi)];
  const teamALogo = normalizeUrl(logoMatches[0]?.[1]);
  const teamBLogo = normalizeUrl(logoMatches[1]?.[1]);

  const titleMatch = /<title>([\s\S]*?)<\/title>/i.exec(html);
  const titleParts = titleMatch?.[1] ? stripTags(titleMatch[1]).split('|').map((s) => s.trim()) : [];
  const tournamentName =
    options.tournamentName ??
    (titleParts.length >= 2 ? titleParts.slice(1, -1).join(' — ').replace(/\s*—\s*Valorant match$/i, '') : 'Valorant Match');

  const dateMatch = /data-utc-ts="(\d{4}-\d{2}-\d{2})\s+(\d{2}:\d{2}:\d{2})"/i.exec(html);
  const scheduledStartUtc =
    options.scheduledStartUtc ??
    (dateMatch?.[1] && dateMatch[2] ? `${dateMatch[1]}T${dateMatch[2]}Z` : new Date(0).toISOString());

  const boMatch = /<div class="match-header-vs-note"[^>]*>\s*Bo(\d)\s*<\/div>/i.exec(headerChunk);
  const bestOf = boMatch?.[1] ? Number.parseInt(boMatch[1], 10) : 3;

  const isFinal = /<div class="match-header-vs-note"[^>]*>\s*final\s*<\/div>/i.test(headerChunk);
  const spHideIdx = headerChunk.indexOf('sp-hide');
  const scoreChunk = spHideIdx >= 0 ? headerChunk.slice(spHideIdx, spHideIdx + 400) : '';
  const scoreSpans = [...scoreChunk.matchAll(/<span class="match-header-vs-score-(?:winner|loser)"[^>]*>([\s\S]*?)<\/span>/gi)];
  const teamAWins = parseIntSafe(scoreSpans[0]?.[1] ? stripTags(scoreSpans[0][1]) : undefined, 0);
  const teamBWins = parseIntSafe(scoreSpans[1]?.[1] ? stripTags(scoreSpans[1][1]) : undefined, 0);

  const vetoMatch = /<div class="match-header-note"[^>]*>([\s\S]*?)<\/div>/i.exec(headerChunk);
  const veto = vetoMatch?.[1] ? stripTags(vetoMatch[1]) : null;

  // Map navigation names (map index -> map name)
  const gameNamesById = new Map<string, string>();
  const navMatches = [...html.matchAll(/data-game-id="(\d+)"[^>]*data-disabled="0"[^>]*>([\s\S]*?)<\/a>/gi)];
  for (const nav of navMatches) {
    const id = nav[1];
    const label = nav[2] ? stripTags(nav[2]).replace(/^\d+\s+/, '') : '';
    if (id && label) gameNamesById.set(id, label);
  }

  // Per-map containers: strictly match <div class="vm-stats-game ..." data-game-id="DIGITS">
  const gameDivMatches = [...html.matchAll(/<div class="vm-stats-game\b[^>]*data-game-id="(\d+)"[^>]*>/gi)];
  const maps: ValorantMapSummary[] = [];

  for (let i = 0; i < gameDivMatches.length; i += 1) {
    const current = gameDivMatches[i];
    if (!current?.[1] || current.index === undefined) continue;
    const gameId = current[1];
    const nextStart = gameDivMatches[i + 1]?.index;
    const endIdx = nextStart !== undefined ? nextStart : html.length;
    const chunk = html.slice(current.index, endIdx);

    const mapHeaderEnd = chunk.indexOf('vlr-rounds');
    const mapHeader = mapHeaderEnd > 0 ? chunk.slice(0, mapHeaderEnd) : chunk.slice(0, 2200);

    const scores = [...mapHeader.matchAll(/<div class="score\b([^"]*)"[^>]*>([\s\S]*?)<\/div>/gi)];
    const teamAScore = parseIntSafe(scores[0]?.[2] ? stripTags(scores[0][2]) : undefined, 0);
    const teamBScore = parseIntSafe(scores[1]?.[2] ? stripTags(scores[1][2]) : undefined, 0);
    const aWinClass = /\bmod-win\b/i.test(scores[0]?.[1] ?? '');
    const bWinClass = /\bmod-win\b/i.test(scores[1]?.[1] ?? '');

    const teamHeaderBlocks = mapHeader.split(/<div class="team(?:\s+mod-right)?\s*"/i).slice(1);
    const parseHalf = (block: string | undefined, cls: 'mod-t' | 'mod-ct'): number | null => {
      if (!block) return null;
      const m = new RegExp(`<span class="${cls}"[^>]*>(\\d+)<\\/span>`, 'i').exec(block);
      return m?.[1] ? Number.parseInt(m[1], 10) : null;
    };

    const mapNameDiv = /<div class="map-name"[^>]*>([\s\S]*?)<\/div>/i.exec(mapHeader);
    const rawMapText = mapNameDiv?.[1] ? stripTags(mapNameDiv[1]) : (gameNamesById.get(gameId) ?? `Map ${i + 1}`);
    const pickedMatch = /<span class="picked\s*(mod-1|mod-2)?[^"]*"[^>]*>/i.exec(mapNameDiv?.[1] ?? '');
    const pickedBy: ValorantMapSummary['pickedBy'] = pickedMatch
      ? pickedMatch[1] === 'mod-1'
        ? 'a'
        : pickedMatch[1] === 'mod-2'
          ? 'b'
          : 'decider'
      : null;
    const mapName = rawMapText.replace(/\bPICK\b/i, '').trim() || `Map ${i + 1}`;

    const durationMatch = /<div class="map-duration[^"]*"[^>]*>([\s\S]*?)<\/div>/i.exec(mapHeader);
    const duration = durationMatch?.[1] ? stripTags(durationMatch[1]) || null : null;

    const rounds = parseRoundsFromChunk(chunk);
    const ovwTables = chunk.split(/<div class="ovw-table">/i).slice(1);
    const teamAPlayers = ovwTables[0] ? parsePlayerRowsFromTable(ovwTables[0], 'a') : [];
    const teamBPlayers = ovwTables[1] ? parsePlayerRowsFromTable(ovwTables[1], 'b') : [];

    const winnerSide: 'a' | 'b' | null = aWinClass
      ? 'a'
      : bWinClass
        ? 'b'
        : teamAScore > teamBScore
          ? 'a'
          : teamBScore > teamAScore
            ? 'b'
            : null;

    maps.push({
      mapNumber: i + 1,
      gameId,
      mapName,
      pickedBy,
      duration,
      teamAScore,
      teamBScore,
      teamAAttack: parseHalf(teamHeaderBlocks[0], 'mod-t'),
      teamADefense: parseHalf(teamHeaderBlocks[0], 'mod-ct'),
      teamBAttack: parseHalf(teamHeaderBlocks[1], 'mod-t'),
      teamBDefense: parseHalf(teamHeaderBlocks[1], 'mod-ct'),
      winnerSide,
      rounds,
      teamAPlayers,
      teamBPlayers,
      teamStats: {
        teamAFirstKills: teamAPlayers.reduce((sum, p) => sum + p.firstKills, 0),
        teamBFirstKills: teamBPlayers.reduce((sum, p) => sum + p.firstKills, 0),
        teamAThrifties: null,
        teamBThrifties: null,
        teamAPostPlantWins: null,
        teamAPlants: null,
        teamBPostPlantWins: null,
        teamBPlants: null,
        teamAClutches: null,
        teamBClutches: null,
      },
    });
  }

  const teamAMeta = resolveValorantTeam(teamAName);
  const teamBMeta = resolveValorantTeam(teamBName);
  const neededWins = Math.ceil(bestOf / 2);
  const completed = isFinal || teamAWins >= neededWins || teamBWins >= neededWins;

  const teamA: ValorantTeamSummaryInfo = {
    id: canonicalizeValorantTeamId(teamAName),
    name: teamAName,
    code: teamAMeta?.code ?? teamAName.slice(0, 4).toUpperCase(),
    logoUrl: teamALogo,
    mapWins: teamAWins,
    winner: completed && teamAWins > teamBWins,
  };
  const teamB: ValorantTeamSummaryInfo = {
    id: canonicalizeValorantTeamId(teamBName),
    name: teamBName,
    code: teamBMeta?.code ?? teamBName.slice(0, 4).toUpperCase(),
    logoUrl: teamBLogo,
    mapWins: teamBWins,
    winner: completed && teamBWins > teamAWins,
  };

  return {
    matchId: options.matchId,
    source: 'vlr',
    tournamentName,
    scheduledStartUtc,
    bestOf,
    completed,
    veto,
    teamA,
    teamB,
    maps,
    mvp: computeValorantSeriesMvp(completed, teamA, teamB, maps),
  };
}

async function resolveVlrMatchPath(
  teamAId: string | undefined,
  teamBId: string | undefined,
  vlrFetcher: TextFetcher
): Promise<string | null> {
  const vlrA = teamAId ? getVlrTeamId(teamAId) : undefined;
  const vlrB = teamBId ? getVlrTeamId(teamBId) : undefined;
  if (!vlrA) return null;

  const html = await vlrFetcher(`${VLR_BASE_URL}/team/matches/${vlrA}/?group=completed`, {
    headers: { 'User-Agent': VLR_USER_AGENT },
  }).catch(() => null);
  if (!html) return null;

  const oppAlias = teamBId ? resolveValorantTeam(teamBId) : undefined;
  const oppTerms = oppAlias
    ? [oppAlias.displayName.toLowerCase(), oppAlias.code.toLowerCase(), ...oppAlias.aliases]
    : [];

  const urls = [...html.matchAll(/href="(\/\d+\/[^"?#]+)"/gi)].map((m) => m[1]!).slice(0, 25);
  if (oppTerms.length === 0 && !vlrB) {
    return urls[0] ?? null;
  }

  for (const rel of urls) {
    const slug = rel.toLowerCase().replace(/-/g, ' ');
    if (oppTerms.some((term) => term.length >= 2 && slug.includes(term.toLowerCase()))) {
      return rel;
    }
  }
  return null;
}

export async function fetchValorantSeriesSummary(
  options: FetchValorantSeriesOptions
): Promise<ValorantSeriesSummary> {
  const riotFetcher = options.riotFetcher ?? fetchJson;
  const vlrFetcher = options.vlrFetcher ?? fetchText;

  // Direct VLR match ID (`vlr:803557` or explicit vlrMatchId)
  const directVlrId =
    options.vlrMatchId ??
    (options.matchId.startsWith('vlr:') ? options.matchId.slice(4).trim() : undefined);
  if (directVlrId && /^\d+$/.test(directVlrId)) {
    const vlrBase = `${VLR_BASE_URL}/${directVlrId}`;
    const html = await vlrFetcher(vlrBase, {
      headers: { 'User-Agent': VLR_USER_AGENT },
    });
    const series = parseVlrMatchHtml(html, {
      matchId: options.matchId,
      tournamentName: options.tournamentName,
      scheduledStartUtc: options.scheduledStartUtc,
    });
    if (!options.forLivingCard && series.maps.length > 0) {
      const [perfHtml, econHtml] = await Promise.all([
        vlrFetcher(`${vlrBase}/?tab=performance`, {
          headers: { 'User-Agent': VLR_USER_AGENT },
        }).catch(() => null),
        vlrFetcher(`${vlrBase}/?tab=economy`, {
          headers: { 'User-Agent': VLR_USER_AGENT },
        }).catch(() => null),
      ]);
      applyVlrAdvancedStats(
        series,
        perfHtml ? parseVlrPerformanceHtml(perfHtml) : new Map(),
        econHtml ? parseVlrEconomyHtml(econHtml) : new Map()
      );
      if (series.mvp?.vlrProfilePath) {
        series.mvp.portraitUrl = await fetchVlrPlayerPortraitUrl(
          series.mvp.vlrProfilePath,
          options.vlrFetcher
        );
      }
    }
    return series;
  }

  // Otherwise try official Riot getEventDetails and enrich from VLR when available
  const apiKey = options.riotApiKey ?? '0TvQnueqKa5mxJntVWt0w4LpLfEkrV1Ta8rQBb9Z';
  const riotRaw = await riotFetcher(
    `${RIOT_VAL_API_BASE}/getEventDetails?hl=en-US&sport=val&id=${encodeURIComponent(options.matchId)}`,
    { headers: { 'x-api-key': apiKey } }
  );
  const parsed = riotEventDetailsSchema.parse(riotRaw);
  const ev = parsed.data.event;
  const rawTeams = ev.match?.teams ?? [];
  const tA = rawTeams[0];
  const tB = rawTeams[1];
  const bestOf = ev.match?.strategy?.count ?? 3;
  const winsA = tA?.result?.gameWins ?? 0;
  const winsB = tB?.result?.gameWins ?? 0;
  const needed = Math.ceil(bestOf / 2);
  const completed =
    winsA >= needed ||
    winsB >= needed ||
    (ev.match?.games?.length ?? 0) > 0 && (ev.match?.games ?? []).every((g) => g.state === 'completed');

  const teamA: ValorantTeamSummaryInfo = {
    id: canonicalizeValorantTeamId(tA?.id ?? options.teamAId ?? 'team-a'),
    name: tA?.name ?? options.teamAName ?? 'Team A',
    code: tA?.code ?? 'TMA',
    logoUrl: normalizeUrl(tA?.image),
    mapWins: winsA,
    winner: completed && winsA > winsB,
  };
  const teamB: ValorantTeamSummaryInfo = {
    id: canonicalizeValorantTeamId(tB?.id ?? options.teamBId ?? 'team-b'),
    name: tB?.name ?? options.teamBName ?? 'Team B',
    code: tB?.code ?? 'TMB',
    logoUrl: normalizeUrl(tB?.image),
    mapWins: winsB,
    winner: completed && winsB > winsA,
  };

  // Attempt best-effort VLR enrichment for map/round/ACS details
  const vlrRel = await resolveVlrMatchPath(teamA.id, teamB.id, vlrFetcher).catch(() => null);
  if (vlrRel) {
    const html = await vlrFetcher(`${VLR_BASE_URL}${vlrRel}`, {
      headers: { 'User-Agent': VLR_USER_AGENT },
    }).catch(() => null);
    if (html) {
      const enriched = parseVlrMatchHtml(html, {
        matchId: options.matchId,
        tournamentName: options.tournamentName ?? ev.league?.name ?? 'VCT',
        scheduledStartUtc: options.scheduledStartUtc,
      });
      if (
        (enriched.teamA.id === teamA.id && enriched.teamB.id === teamB.id) ||
        (enriched.teamA.id === teamB.id && enriched.teamB.id === teamA.id)
      ) {
        const series: ValorantSeriesSummary = {
          ...enriched,
          source: 'hybrid',
          bestOf,
          completed,
          mvp: computeValorantSeriesMvp(completed, enriched.teamA, enriched.teamB, enriched.maps),
        };
        if (!options.forLivingCard && series.maps.length > 0) {
          const vlrBase = `${VLR_BASE_URL}${vlrRel.replace(/\/$/, '')}`;
          const [perfHtml, econHtml] = await Promise.all([
            vlrFetcher(`${vlrBase}/?tab=performance`, {
              headers: { 'User-Agent': VLR_USER_AGENT },
            }).catch(() => null),
            vlrFetcher(`${vlrBase}/?tab=economy`, {
              headers: { 'User-Agent': VLR_USER_AGENT },
            }).catch(() => null),
          ]);
          applyVlrAdvancedStats(
            series,
            perfHtml ? parseVlrPerformanceHtml(perfHtml) : new Map(),
            econHtml ? parseVlrEconomyHtml(econHtml) : new Map()
          );
          if (series.mvp?.vlrProfilePath) {
            series.mvp.portraitUrl = await fetchVlrPlayerPortraitUrl(
              series.mvp.vlrProfilePath,
              options.vlrFetcher
            );
          }
        }
        return series;
      }
    }
  }

  return {
    matchId: options.matchId,
    source: 'riot',
    tournamentName: options.tournamentName ?? ev.league?.name ?? 'VCT',
    scheduledStartUtc: options.scheduledStartUtc ?? new Date(0).toISOString(),
    bestOf,
    completed,
    veto: null,
    teamA,
    teamB,
    maps: [],
    mvp: null,
  };
}
