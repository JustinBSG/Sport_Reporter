import { fetchText, type TextFetcher } from '../http.js';
import { decodeHtmlEntities } from '../xml.js';
import { canonicalizeCs2TeamId, getCs2TeamCode } from './teamMapper.js';

const DUST2_USER_AGENT = 'SportReporterBot/2.4 (+https://github.com/JustinBSG/Sport_Reporter)';
const NORM_DIACRITICS_RE = /[\u0300-\u036f]/g;
const NORM_NON_ALNUM_RE = /[^a-z0-9]/g;
const HEADER_TEAM_NAME_RE = /class="team-name-container[^"]*">([^<]+)</g;
const HEADER_TEAM_LOGO_RE = /class="team-logo-container"[\s\S]*?<img[^>]+src="([^"]+)"/g;
const HEADER_EVENT_RE = /class="matchpage-header-event-name[^"]*">([^<]+)</;
const HEADER_DATE_RE = /data-date="(\d{10,13})"/;
const HEADER_SCORE_RE = /class="match-page-header-time">(\d+)\s*[-–:]\s*(\d+)</;
const MAP_BOX_SPLIT_RE = /<div class="standard-box map-container/;
const MAP_NAME_RE = /class="map-container-map-name">([^<]+)</;
const MAP_TYPE_RE = /class="map-container-type">([^<]+)</;
const MAP_ACTOR_RE = /class="map-container-team-logo-container">[\s\S]*?<img[^>]+alt="([^"]+)"/;
const MAP_SCORE_LEFT_RE = /class="map-container-score-left">(\d+)</;
const MAP_SCORE_RIGHT_RE = /class="map-container-score-right">(\d+)</;
const TR_MATCH_RE = /<tr[\s\S]*?<\/tr>/g;
const IGN_RE = /<b>([^<]+)<\/b>/;
const KD_RE = /class="match-stat-kd">\s*(\d+)\s*[-–]\s*(\d+)\s*</;
const DIFF_RE = /class="match-stat-kd-ratio">[\s\S]*?([+-]?\d+)\s*</;
const ADR_RE = /class="match-stat-adr">\s*([\d.]+)\s*</;
const KAST_RE = /class="match-stat-kast">\s*([\d.]+)%?\s*</;
const RATING_RE = /class="match-stat-rating">\s*([\d.]+)\s*</;
const IMG_ALT_RE = /<img[^>]+alt="([^"]+)"/;
const RB_CELL_RE = /<div class="round-breakdown-cell">([\s\S]*?)<\/div>/g;
const RB_ICON_RE = /scoreboard\/([^".]+)\.svg/;
const TAB_ID_RE = /data-tab-id="(\d+)"[^>]*>([^<]+)</g;
const RESULT_TABLE_RE = /<div class="standard-box match-result-table[\s\S]*?<\/table>/g;
const TABLE_HDR_RE = /class="match-stat-team-name[^"]*">([^<]+)</;
const NUMERIC_ID_RE = /^\d+$/;

interface NormalizedTeamTarget {
  norm: string;
  canon: string;
}

export interface Cs2RoundOutcome {
  roundNumber: number;
  winnerSide: 'a' | 'b';
  teamSide: 'ct' | 't';
  method: 'elim' | 'defuse' | 'bomb' | 'time' | 'unknown';
}

export interface Cs2PlayerMapStat {
  ign: string;
  teamSide: 'a' | 'b';
  teamTag: string;
  kills: number;
  deaths: number;
  kdDiff: number;
  adr: number;
  kastPct: number | null;
  rating: number | null;
}

export interface Cs2SeriesMapSlot {
  mapNumber: number;
  mapName: string;
  pickedBySide: 'a' | 'b' | null;
  pickedByName: string | null;
  teamAScore: number | null;
  teamBScore: number | null;
  winnerSide: 'a' | 'b' | null;
  played: boolean;
}

export interface Cs2MapSummary {
  mapNumber: number;
  mapName: string;
  pickedBy: string | null;
  pickedBySide?: 'a' | 'b' | null;
  firstHalfTeamASide?: 'ct' | 't' | null;
  teamAScore: number;
  teamBScore: number;
  teamACt: number | null;
  teamAT: number | null;
  teamBCt: number | null;
  teamBT: number | null;
  winnerSide: 'a' | 'b' | null;
  rounds: Cs2RoundOutcome[];
  teamAPlayers: Cs2PlayerMapStat[];
  teamBPlayers: Cs2PlayerMapStat[];
}

export interface Cs2TeamSeriesInfo {
  id: string;
  code: string;
  name: string;
  mapWins: number;
  winner: boolean;
  logoUrl?: string | null;
}

export interface Cs2SeriesMvp {
  ign: string;
  teamId: string;
  teamCode: string;
  teamName: string;
  teamSide?: 'a' | 'b';
  avgRating: number | null;
  avgAdr: number;
  avgKastPct: number | null;
  totalKills: number;
  totalDeaths: number;
  kdDiff: number;
  mapsPlayed: number;
  portraitUrl?: string | null;
  maps: Array<{
    mapNumber: number;
    mapName: string;
    score: string;
    won: boolean;
    rating: number | null;
    kills: number;
    deaths: number;
    adr?: number;
    kastPct?: number | null;
  }>;
}

export interface Cs2SeriesSummary {
  matchId: string;
  dust2MatchId?: string;
  source: 'dust2' | 'liquipedia';
  tournamentName: string;
  bestOf: number;
  scheduledStartUtc: string;
  completed: boolean;
  veto: string | null;
  teamA: Cs2TeamSeriesInfo;
  teamB: Cs2TeamSeriesInfo;
  maps: Cs2MapSummary[];
  seriesMaps?: Cs2SeriesMapSlot[];
  mvp: Cs2SeriesMvp | null;
}

export interface FetchCs2SeriesOptions {
  matchId: string;
  dust2MatchId?: string;
  teamAId?: string;
  teamBId?: string;
  teamAName?: string;
  teamBName?: string;
  tournamentName?: string;
  scheduledStartUtc?: string;
  fetcher?: TextFetcher;
}

function normalizeName(raw: string): string {
  return raw
    .normalize('NFD')
    .replace(NORM_DIACRITICS_RE, '')
    .toLowerCase()
    .replace(NORM_NON_ALNUM_RE, '');
}

function makeTeamTarget(name: string): NormalizedTeamTarget {
  return {
    norm: normalizeName(name),
    canon: canonicalizeCs2TeamId(name),
  };
}

function matchesTargetTeam(candidate: string, target: NormalizedTeamTarget): boolean {
  const normCand = normalizeName(candidate);
  if (!normCand || !target.norm) return false;
  if (normCand === target.norm) return true;
  if (canonicalizeCs2TeamId(candidate) === target.canon) return true;
  return normCand.includes(target.norm) || target.norm.includes(normCand);
}

function parseIconOutcome(iconName: string): { teamSide: 'ct' | 't'; method: Cs2RoundOutcome['method'] } {
  const lower = iconName.toLowerCase();
  if (lower === 'ct_win') return { teamSide: 'ct', method: 'elim' };
  if (lower === 'bomb_defused') return { teamSide: 'ct', method: 'defuse' };
  if (lower === 'stopwatch') return { teamSide: 'ct', method: 'time' };
  if (lower === 't_win') return { teamSide: 't', method: 'elim' };
  if (lower === 'bomb_exploded') return { teamSide: 't', method: 'bomb' };
  return { teamSide: 'ct', method: 'unknown' };
}

function parseHeader(html: string): {
  teamAName: string;
  teamBName: string;
  teamALogo: string | null;
  teamBLogo: string | null;
  eventName: string;
  scheduledStartUtc: string;
  scoreA: number | null;
  scoreB: number | null;
} {
  const start = html.indexOf('match-page-header-teams');
  const chunk = start >= 0 ? html.slice(start, start + 3500) : html.slice(0, 6000);

  const teamNames: string[] = [];
  for (const m of chunk.matchAll(HEADER_TEAM_NAME_RE)) {
    teamNames.push(decodeHtmlEntities(m[1] ?? ''));
  }
  const teamLogos: string[] = [];
  for (const m of chunk.matchAll(HEADER_TEAM_LOGO_RE)) {
    teamLogos.push(decodeHtmlEntities(m[1] ?? ''));
  }

  const eventMatch = HEADER_EVENT_RE.exec(chunk);
  const dateMatch = HEADER_DATE_RE.exec(chunk);
  const scoreMatch = HEADER_SCORE_RE.exec(chunk);

  let scheduledStartUtc = new Date(0).toISOString();
  if (dateMatch?.[1]) {
    const rawNum = Number(dateMatch[1]);
    const ms = dateMatch[1].length <= 10 ? rawNum * 1000 : rawNum;
    if (Number.isFinite(ms) && ms > 0) {
      scheduledStartUtc = new Date(ms).toISOString();
    }
  }

  return {
    teamAName: teamNames[0] ?? 'Team A',
    teamBName: teamNames[1] ?? 'Team B',
    teamALogo: teamLogos[0] || null,
    teamBLogo: teamLogos[1] || null,
    eventName: eventMatch?.[1] ? decodeHtmlEntities(eventMatch[1]) : 'CS2 Esports',
    scheduledStartUtc,
    scoreA: scoreMatch?.[1] ? Number.parseInt(scoreMatch[1], 10) : null,
    scoreB: scoreMatch?.[2] ? Number.parseInt(scoreMatch[2], 10) : null,
  };
}

interface ParsedMapBox {
  mapName: string;
  action: 'BANNED' | 'PICKED' | 'LEFTOVER' | 'OTHER';
  teamName: string | null;
  scoreLeft: number | null;
  scoreRight: number | null;
}

function parseMapsContainer(html: string): ParsedMapBox[] {
  const start = html.indexOf('class="maps-container"');
  if (start < 0) return [];
  const endCandidates = [
    html.indexOf('lineup-lineups-container', start),
    html.indexOf('match-result-wrapper-tabs', start),
  ].filter((idx) => idx > start);
  const end = endCandidates.length > 0 ? Math.min(...endCandidates) : start + 14_000;
  const section = html.slice(start, end);

  const blocks = section.split(MAP_BOX_SPLIT_RE).slice(1);
  return blocks.map((block) => {
    const nameMatch = MAP_NAME_RE.exec(block);
    const typeMatch = MAP_TYPE_RE.exec(block);
    const actorMatch = MAP_ACTOR_RE.exec(block);
    const leftScoreMatch = MAP_SCORE_LEFT_RE.exec(block);
    const rightScoreMatch = MAP_SCORE_RIGHT_RE.exec(block);

    const rawType = (typeMatch?.[1] ?? '').trim().toUpperCase();
    const action: ParsedMapBox['action'] =
      rawType === 'BANNED'
        ? 'BANNED'
        : rawType === 'PICKED'
          ? 'PICKED'
          : rawType === 'LEFTOVER'
            ? 'LEFTOVER'
            : 'OTHER';

    return {
      mapName: nameMatch?.[1] ? decodeHtmlEntities(nameMatch[1]) : 'Unknown',
      action,
      teamName: actorMatch?.[1] ? decodeHtmlEntities(actorMatch[1]) : null,
      scoreLeft: leftScoreMatch?.[1] ? Number.parseInt(leftScoreMatch[1], 10) : null,
      scoreRight: rightScoreMatch?.[1] ? Number.parseInt(rightScoreMatch[1], 10) : null,
    };
  });
}

function parseResultTableRows(
  tableHtml: string,
  teamSide: 'a' | 'b',
  teamTag: string
): Cs2PlayerMapStat[] {
  const players: Cs2PlayerMapStat[] = [];
  const tbodyStart = tableHtml.indexOf('<tbody');
  const tbody = tbodyStart >= 0 ? tableHtml.slice(tbodyStart) : tableHtml;
  const rows = tbody.match(TR_MATCH_RE) ?? [];

  for (const row of rows) {
    const ignMatch = IGN_RE.exec(row);
    const kdMatch = KD_RE.exec(row);
    const diffMatch = DIFF_RE.exec(row);
    const adrMatch = ADR_RE.exec(row);
    const kastMatch = KAST_RE.exec(row);
    const ratingMatch = RATING_RE.exec(row);

    if (!ignMatch?.[1] || !kdMatch?.[1] || !kdMatch?.[2]) continue;

    const kills = Number.parseInt(kdMatch[1], 10);
    const deaths = Number.parseInt(kdMatch[2], 10);
    const kdDiff = diffMatch?.[1] ? Number.parseInt(diffMatch[1], 10) : kills - deaths;
    const adr = adrMatch?.[1] ? Number.parseFloat(adrMatch[1]) : 0;
    const kastPct = kastMatch?.[1] ? Number.parseFloat(kastMatch[1]) : null;
    const rating = ratingMatch?.[1] ? Number.parseFloat(ratingMatch[1]) : null;

    players.push({
      ign: decodeHtmlEntities(ignMatch[1]),
      teamSide,
      teamTag,
      kills,
      deaths,
      kdDiff,
      adr: Number.isFinite(adr) ? adr : 0,
      kastPct: kastPct !== null && Number.isFinite(kastPct) ? kastPct : null,
      rating: rating !== null && Number.isFinite(rating) ? rating : null,
    });
  }

  return players;
}

function parseRoundBreakdown(
  tabHtml: string,
  targetA: NormalizedTeamTarget,
  targetB: NormalizedTeamTarget
): {
  rounds: Cs2RoundOutcome[];
  teamACt: number | null;
  teamAT: number | null;
  teamBCt: number | null;
  teamBT: number | null;
} {
  const rbStart = tabHtml.indexOf('round-breakdown-container');
  if (rbStart < 0) {
    return { rounds: [], teamACt: null, teamAT: null, teamBCt: null, teamBT: null };
  }
  const rbChunk = tabHtml.slice(rbStart);
  const wrappers = rbChunk.split('<div class="round-breakdown-team-wrapper">').slice(1, 3);
  if (wrappers.length < 2) {
    return { rounds: [], teamACt: null, teamAT: null, teamBCt: null, teamBT: null };
  }

  const parsedWrappers = wrappers.map((w) => {
    const logoAltMatch = IMG_ALT_RE.exec(w);
    const teamLabel = logoAltMatch?.[1] ? decodeHtmlEntities(logoAltMatch[1]) : '';
    const halfParts = w.split('<div class="round-breakdown-half');
    const halves: Array<Array<string | null>> = [];
    for (let i = 1; i < halfParts.length; i += 1) {
      const icons: Array<string | null> = [];
      for (const m of halfParts[i]!.matchAll(RB_CELL_RE)) {
        const iconMatch = RB_ICON_RE.exec(m[1] ?? '');
        icons.push(iconMatch?.[1] ?? null);
      }
      halves.push(icons);
    }
    return { teamLabel, halves };
  });

  const w0 = parsedWrappers[0]!;
  const w1 = parsedWrappers[1]!;
  const w0IsA =
    matchesTargetTeam(w0.teamLabel, targetA) ||
    (!matchesTargetTeam(w0.teamLabel, targetB) && !matchesTargetTeam(w1.teamLabel, targetA));
  const sideA = w0IsA ? w0 : w1;
  const sideB = w0IsA ? w1 : w0;

  const rounds: Cs2RoundOutcome[] = [];
  let teamACt = 0;
  let teamAT = 0;
  let teamBCt = 0;
  let teamBT = 0;
  let roundNumber = 0;

  const halfCount = Math.max(sideA.halves.length, sideB.halves.length);
  for (let h = 0; h < halfCount; h += 1) {
    const cellsA = sideA.halves[h] ?? [];
    const cellsB = sideB.halves[h] ?? [];
    const cellCount = Math.max(cellsA.length, cellsB.length);
    for (let c = 0; c < cellCount; c += 1) {
      const iconA = cellsA[c] ?? null;
      const iconB = cellsB[c] ?? null;
      if (!iconA && !iconB) continue;
      roundNumber += 1;
      if (iconA) {
        const outcome = parseIconOutcome(iconA);
        rounds.push({ roundNumber, winnerSide: 'a', teamSide: outcome.teamSide, method: outcome.method });
        if (outcome.teamSide === 'ct') teamACt += 1;
        else teamAT += 1;
      } else if (iconB) {
        const outcome = parseIconOutcome(iconB);
        rounds.push({ roundNumber, winnerSide: 'b', teamSide: outcome.teamSide, method: outcome.method });
        if (outcome.teamSide === 'ct') teamBCt += 1;
        else teamBT += 1;
      }
    }
  }

  if (rounds.length === 0) {
    return { rounds: [], teamACt: null, teamAT: null, teamBCt: null, teamBT: null };
  }

  return { rounds, teamACt, teamAT, teamBCt, teamBT };
}

function computeSeriesMvp(
  completed: boolean,
  teamA: Cs2TeamSeriesInfo,
  teamB: Cs2TeamSeriesInfo,
  maps: readonly Cs2MapSummary[]
): Cs2SeriesMvp | null {
  // Strict rule: Series MVP is ONLY computed after the entire BO1/BO3/BO5 completes.
  if (!completed || maps.length === 0) {
    return null;
  }

  const winningSide: 'a' | 'b' | null = teamA.winner ? 'a' : teamB.winner ? 'b' : null;
  interface Accum {
    ign: string;
    teamSide: 'a' | 'b';
    totalKills: number;
    totalDeaths: number;
    totalAdr: number;
    ratingSum: number;
    ratingCount: number;
    kastSum: number;
    kastCount: number;
    maps: Cs2SeriesMvp['maps'];
  }

  const byPlayer = new Map<string, Accum>();
  for (const map of maps) {
    const entries = [...map.teamAPlayers, ...map.teamBPlayers];
    for (const p of entries) {
      const key = `${p.teamSide}:${p.ign.toLowerCase()}`;
      let acc = byPlayer.get(key);
      if (!acc) {
        acc = {
          ign: p.ign,
          teamSide: p.teamSide,
          totalKills: 0,
          totalDeaths: 0,
          totalAdr: 0,
          ratingSum: 0,
          ratingCount: 0,
          kastSum: 0,
          kastCount: 0,
          maps: [],
        };
        byPlayer.set(key, acc);
      }
      acc.totalKills += p.kills;
      acc.totalDeaths += p.deaths;
      acc.totalAdr += p.adr;
      if (p.rating !== null) {
        acc.ratingSum += p.rating;
        acc.ratingCount += 1;
      }
      if (p.kastPct !== null) {
        acc.kastSum += p.kastPct;
        acc.kastCount += 1;
      }
      const won = map.winnerSide === p.teamSide;
      acc.maps.push({
        mapNumber: map.mapNumber,
        mapName: map.mapName,
        score:
          p.teamSide === 'a'
            ? `${map.teamAScore}-${map.teamBScore}`
            : `${map.teamBScore}-${map.teamAScore}`,
        won,
        rating: p.rating,
        kills: p.kills,
        deaths: p.deaths,
        adr: p.adr,
        kastPct: p.kastPct,
      });
    }
  }

  const candidates = Array.from(byPlayer.values());
  if (candidates.length === 0) return null;

  const winningCandidates = winningSide
    ? candidates.filter((c) => c.teamSide === winningSide)
    : candidates;
  const pool = winningCandidates.length > 0 ? winningCandidates : candidates;

  pool.sort((x, y) => {
    const rx = x.ratingCount > 0 ? x.ratingSum / x.ratingCount : -1;
    const ry = y.ratingCount > 0 ? y.ratingSum / y.ratingCount : -1;
    if (ry !== rx) return ry - rx;
    const ax = x.totalAdr / Math.max(1, x.maps.length);
    const ay = y.totalAdr / Math.max(1, y.maps.length);
    if (ay !== ax) return ay - ax;
    return y.totalKills - y.totalDeaths - (x.totalKills - x.totalDeaths);
  });

  const best = pool[0]!;
  const team = best.teamSide === 'a' ? teamA : teamB;
  const mapsPlayed = Math.max(1, best.maps.length);

  return {
    ign: best.ign,
    teamId: team.id,
    teamCode: team.code,
    teamName: team.name,
    teamSide: best.teamSide,
    avgRating: best.ratingCount > 0 ? Number((best.ratingSum / best.ratingCount).toFixed(2)) : null,
    avgAdr: Number((best.totalAdr / mapsPlayed).toFixed(1)),
    avgKastPct: best.kastCount > 0 ? Number((best.kastSum / best.kastCount).toFixed(1)) : null,
    totalKills: best.totalKills,
    totalDeaths: best.totalDeaths,
    kdDiff: best.totalKills - best.totalDeaths,
    mapsPlayed: best.maps.length,
    portraitUrl: null,
    maps: best.maps,
  };
}

function formatVeto(mapBoxes: readonly ParsedMapBox[]): string | null {
  const parts = mapBoxes
    .filter((m) => m.action !== 'OTHER')
    .map((m) => {
      if (m.action === 'BANNED') {
        const who = m.teamName ? ` ${getCs2TeamCode(m.teamName)}` : '';
        return `${m.mapName} (Ban${who})`;
      }
      if (m.action === 'PICKED') {
        const who = m.teamName ? ` ${getCs2TeamCode(m.teamName)}` : '';
        return `${m.mapName} (Pick${who})`;
      }
      return `${m.mapName} (Decider)`;
    });
  return parts.length > 0 ? parts.join(' · ') : null;
}

function resolvePickedBySide(
  action: ParsedMapBox['action'],
  actorName: string | null,
  targetA: NormalizedTeamTarget,
  targetB: NormalizedTeamTarget
): 'a' | 'b' | null {
  if (action !== 'PICKED' || !actorName) return null;
  const isA = matchesTargetTeam(actorName, targetA);
  const isB = matchesTargetTeam(actorName, targetB);
  if (isA && !isB) return 'a';
  if (isB && !isA) return 'b';
  return null;
}

function deriveFirstHalfTeamASide(rounds: readonly Cs2RoundOutcome[]): 'ct' | 't' | null {
  const first = rounds[0];
  if (!first) return null;
  if (first.winnerSide === 'a') return first.teamSide;
  return first.teamSide === 'ct' ? 't' : 'ct';
}

export function parseDust2MatchHtml(
  html: string,
  matchId: string,
  overrides: Partial<Pick<FetchCs2SeriesOptions, 'teamAId' | 'teamBId' | 'teamAName' | 'teamBName' | 'tournamentName' | 'scheduledStartUtc'>> = {}
): Cs2SeriesSummary {
  const header = parseHeader(html);
  const teamAName = header.teamAName !== 'Team A' ? header.teamAName : (overrides.teamAName ?? header.teamAName);
  const teamBName = header.teamBName !== 'Team B' ? header.teamBName : (overrides.teamBName ?? header.teamBName);
  const targetA = makeTeamTarget(teamAName);
  const targetB = makeTeamTarget(teamBName);
  const teamAId = overrides.teamAId ?? targetA.canon;
  const teamBId = overrides.teamBId ?? targetB.canon;
  const teamACode = getCs2TeamCode(teamAName);
  const teamBCode = getCs2TeamCode(teamBName);

  const mapBoxes = parseMapsContainer(html);
  const playableBoxes = mapBoxes.filter((m) => m.action === 'PICKED' || m.action === 'LEFTOVER');

  // Restrict tab header scanning to the tabs header region when present (avoids scanning full HTML)
  const tabsHeaderStart = html.indexOf('match-result-wrapper-tabs');
  const firstTabContent =
    tabsHeaderStart >= 0 ? html.indexOf('data-tab-content-id="', tabsHeaderStart) : -1;
  const tabsRegion =
    tabsHeaderStart >= 0 && firstTabContent > tabsHeaderStart
      ? html.slice(tabsHeaderStart, firstTabContent)
      : html;
  const tabIdByNormLabel = new Map<string, number>();
  for (const m of tabsRegion.matchAll(TAB_ID_RE)) {
    const tabId = Number.parseInt(m[1] ?? '', 10);
    if (tabId >= 1) {
      const normLabel = normalizeName(decodeHtmlEntities(m[2] ?? ''));
      if (!tabIdByNormLabel.has(normLabel)) {
        tabIdByNormLabel.set(normLabel, tabId);
      }
    }
  }

  const seriesMaps: Cs2SeriesMapSlot[] = playableBoxes.map((box, idx) => {
    const played = box.scoreLeft !== null && box.scoreRight !== null;
    const teamAScore = played ? box.scoreLeft : null;
    const teamBScore = played ? box.scoreRight : null;
    const winnerSide: 'a' | 'b' | null =
      played && teamAScore !== null && teamBScore !== null
        ? teamAScore > teamBScore
          ? 'a'
          : teamBScore > teamAScore
            ? 'b'
            : null
        : null;
    return {
      mapNumber: idx + 1,
      mapName: box.mapName,
      pickedBySide: resolvePickedBySide(box.action, box.teamName, targetA, targetB),
      pickedByName: box.action === 'PICKED' ? box.teamName : null,
      teamAScore,
      teamBScore,
      winnerSide,
      played,
    };
  });

  const maps: Cs2MapSummary[] = [];
  const playedBoxes = playableBoxes.filter((b) => b.scoreLeft !== null && b.scoreRight !== null);

  for (let i = 0; i < playedBoxes.length; i += 1) {
    const box = playedBoxes[i]!;
    const mapNumber = i + 1;
    const scoreA = box.scoreLeft ?? 0;
    const scoreB = box.scoreRight ?? 0;
    const winnerSide: 'a' | 'b' | null = scoreA > scoreB ? 'a' : scoreB > scoreA ? 'b' : null;
    const pickedBySide = resolvePickedBySide(box.action, box.teamName, targetA, targetB);

    // O(1) lookup by normalized map name, falling back to sequential mapNumber
    const tabContentId = tabIdByNormLabel.get(normalizeName(box.mapName)) ?? mapNumber;

    const startMarker = `data-tab-content-id="${tabContentId}"`;
    const tabStart = html.indexOf(startMarker);
    let teamAPlayers: Cs2PlayerMapStat[] = [];
    let teamBPlayers: Cs2PlayerMapStat[] = [];
    let rounds: Cs2RoundOutcome[] = [];
    let teamACt: number | null = null;
    let teamAT: number | null = null;
    let teamBCt: number | null = null;
    let teamBT: number | null = null;

    if (tabStart >= 0) {
      const nextTab = html.indexOf(`data-tab-content-id="${tabContentId + 1}"`, tabStart + startMarker.length);
      const tabEnd = nextTab > tabStart ? nextTab : html.indexOf('</main>', tabStart);
      const tabHtml = html.slice(tabStart, tabEnd > tabStart ? tabEnd : tabStart + 25_000);

      const tables = tabHtml.match(RESULT_TABLE_RE) ?? [];
      for (const tableHtml of tables.slice(0, 2)) {
        const hdrMatch = TABLE_HDR_RE.exec(tableHtml);
        const hdrName = hdrMatch?.[1] ? decodeHtmlEntities(hdrMatch[1]) : '';
        const isTeamA = matchesTargetTeam(hdrName, targetA) && !matchesTargetTeam(hdrName, targetB);
        const isTeamB = matchesTargetTeam(hdrName, targetB) && !matchesTargetTeam(hdrName, targetA);
        const assignedSide: 'a' | 'b' = isTeamA
          ? 'a'
          : isTeamB
            ? 'b'
            : teamAPlayers.length === 0
              ? 'a'
              : 'b';
        const rows = parseResultTableRows(
          tableHtml,
          assignedSide,
          assignedSide === 'a' ? teamACode : teamBCode
        );
        if (assignedSide === 'a') teamAPlayers = rows;
        else teamBPlayers = rows;
      }

      const rb = parseRoundBreakdown(tabHtml, targetA, targetB);
      rounds = rb.rounds;
      teamACt = rb.teamACt;
      teamAT = rb.teamAT;
      teamBCt = rb.teamBCt;
      teamBT = rb.teamBT;
    }

    maps.push({
      mapNumber,
      mapName: box.mapName,
      pickedBy: box.action === 'PICKED' ? box.teamName : null,
      pickedBySide,
      firstHalfTeamASide: deriveFirstHalfTeamASide(rounds),
      teamAScore: scoreA,
      teamBScore: scoreB,
      teamACt,
      teamAT,
      teamBCt,
      teamBT,
      winnerSide,
      rounds,
      teamAPlayers,
      teamBPlayers,
    });
  }

  const countedWinsA = maps.filter((m) => m.winnerSide === 'a').length;
  const countedWinsB = maps.filter((m) => m.winnerSide === 'b').length;
  const mapWinsA = header.scoreA ?? countedWinsA;
  const mapWinsB = header.scoreB ?? countedWinsB;

  const maxMapWins = Math.max(mapWinsA, mapWinsB);
  const bestOf =
    playableBoxes.length >= 4 || maxMapWins >= 3
      ? 5
      : playableBoxes.length === 1
        ? 1
        : 3;

  const neededToWin = Math.ceil(bestOf / 2);
  const bo1Finished =
    bestOf === 1 &&
    maps.length === 1 &&
    Math.max(maps[0]!.teamAScore, maps[0]!.teamBScore) >= 13 &&
    Math.abs(maps[0]!.teamAScore - maps[0]!.teamBScore) >= 2;
  const completed = mapWinsA >= neededToWin || mapWinsB >= neededToWin || bo1Finished;

  const teamA: Cs2TeamSeriesInfo = {
    id: teamAId,
    code: teamACode,
    name: teamAName,
    mapWins: mapWinsA,
    winner: completed && mapWinsA > mapWinsB,
    logoUrl: header.teamALogo,
  };
  const teamB: Cs2TeamSeriesInfo = {
    id: teamBId,
    code: teamBCode,
    name: teamBName,
    mapWins: mapWinsB,
    winner: completed && mapWinsB > mapWinsA,
    logoUrl: header.teamBLogo,
  };

  const numericId = matchId.startsWith('dust2:') ? matchId.slice(6) : matchId;

  return {
    matchId,
    dust2MatchId: NUMERIC_ID_RE.test(numericId) ? numericId : undefined,
    source: 'dust2',
    tournamentName: header.eventName !== 'CS2 Esports' ? header.eventName : (overrides.tournamentName ?? header.eventName),
    bestOf,
    scheduledStartUtc: header.scheduledStartUtc !== new Date(0).toISOString()
      ? header.scheduledStartUtc
      : (overrides.scheduledStartUtc ?? header.scheduledStartUtc),
    completed,
    veto: formatVeto(mapBoxes),
    teamA,
    teamB,
    maps,
    seriesMaps,
    mvp: computeSeriesMvp(completed, teamA, teamB, maps),
  };
}

export async function fetchCs2SeriesSummary(options: FetchCs2SeriesOptions): Promise<Cs2SeriesSummary> {
  const rawId = options.dust2MatchId ?? options.matchId;
  const numericId = rawId.startsWith('dust2:') ? rawId.slice(6).trim() : rawId.trim();
  if (!/^\d+$/.test(numericId)) {
    throw new Error(`Cannot fetch Dust2.us match details for non-numeric CS2 match ID: "${options.matchId}"`);
  }
  const fetcher = options.fetcher ?? fetchText;
  const url = `https://www.dust2.us/matches/${numericId}/match`;
  const html = await fetcher(url, {
    headers: {
      'User-Agent': DUST2_USER_AGENT,
      Accept: 'text/html,application/xhtml+xml',
    },
  });
  return parseDust2MatchHtml(html, options.matchId, {
    teamAId: options.teamAId,
    teamBId: options.teamBId,
    teamAName: options.teamAName,
    teamBName: options.teamBName,
    tournamentName: options.tournamentName,
    scheduledStartUtc: options.scheduledStartUtc,
  });
}
