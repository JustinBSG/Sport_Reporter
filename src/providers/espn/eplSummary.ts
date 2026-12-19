import { z } from 'zod';
import { optionalText, optionalFlag, optionalNumber, optionalValue } from './schemas.js';
import { fetchJson, type JsonFetcher } from '../http.js';

const ESPN_SOCCER_BASE_URL = 'https://site.api.espn.com/apis/site/v2/sports/soccer';

const COMPETITION_NAMES: Record<string, string> = {
  'eng.1': 'English Premier League',
  'uefa.champions': 'UEFA Champions League',
  'eng.fa': 'FA Cup',
  'eng.league_cup': 'Carabao Cup',
};

const STOPPAGE_CLOCK_REGEX = /(\d+)'\s*\+\s*(\d+)'?/;
const BASE_CLOCK_REGEX = /(\d+)'?/;
const HEX6_REGEX = /^[0-9a-fA-F]{6}$/;
const PENALTY_TYPE_REGEX = /penalty/i;
const PENALTY_TEXT_REGEX = /\(pen\)/i;
const OWN_GOAL_REGEX = /own\s+goal/i;

const espnStatSchema = z.object({
  name: z.string(),
  value: optionalNumber,
  displayValue: optionalText,
});

const espnTeamRefSchema = z.object({
  id: optionalValue,
  displayName: optionalText,
  name: optionalText,
  abbreviation: optionalText,
  color: optionalText,
  logos: z.array(z.object({ href: z.string() })).optional(),
});

const espnEplSummarySchema = z.object({
  header: z
    .object({
      league: z.object({ name: optionalText, abbreviation: optionalText }).optional(),
      competitions: z
        .array(
          z.object({
            date: optionalText,
            status: z
              .object({
                period: optionalNumber,
                displayClock: optionalText,
                type: z
                  .object({
                    name: z.string(),
                    state: optionalText,
                    completed: optionalFlag,
                    detail: optionalText,
                    shortDetail: optionalText,
                  })
                  .optional(),
              })
              .optional(),
            competitors: z
              .array(
                z.object({
                  id: optionalValue,
                  homeAway: z.enum(['home', 'away']),
                  score: optionalValue,
                  winner: optionalFlag,
                  linescores: z
                    .array(
                      z.object({
                        displayValue: optionalText,
                        value: optionalNumber,
                      })
                    )
                    .optional(),
                  team: espnTeamRefSchema.optional(),
                })
              )
              .default([]),
          })
        )
        .default([]),
    })
    .optional(),
  boxscore: z
    .object({
      teams: z
        .array(
          z.object({
            team: espnTeamRefSchema.optional(),
            homeAway: z.enum(['home', 'away']).optional(),
            statistics: z.array(espnStatSchema).default([]),
          })
        )
        .default([]),
    })
    .optional(),
  rosters: z
    .array(
      z.object({
        homeAway: z.enum(['home', 'away']).optional(),
        team: espnTeamRefSchema.optional(),
        formation: optionalText.nullable(),
        roster: z
          .array(
            z.object({
              starter: optionalFlag,
              subbedIn: optionalFlag,
              subbedOut: optionalFlag,
              jersey: optionalText,
              position: z
                .object({
                  abbreviation: optionalText,
                  displayName: optionalText,
                })
                .optional(),
              athlete: z
                .object({
                  displayName: optionalText,
                  shortName: optionalText,
                })
                .optional(),
              stats: z.array(espnStatSchema).optional(),
            })
          )
          .default([]),
      })
    )
    .default([]),
  gameInfo: z
    .object({
      venue: z.object({ fullName: optionalText }).optional(),
      attendance: optionalNumber,
      officials: z.array(z.object({ displayName: optionalText })).optional(),
    })
    .optional(),
  keyEvents: z
    .array(
      z.object({
        clock: z
          .object({
            value: optionalNumber,
            displayValue: optionalText,
          })
          .optional(),
        period: z.object({ number: optionalNumber }).optional(),
        type: z.object({ text: optionalText }).optional(),
        team: z
          .object({
            id: optionalValue,
            displayName: optionalText,
          })
          .optional(),
        scoringPlay: optionalFlag,
        ownGoal: optionalFlag,
        text: optionalText,
        participants: z
          .array(
            z.object({
              type: optionalText,
              athlete: z
                .object({
                  displayName: optionalText,
                  shortName: optionalText,
                })
                .optional(),
            })
          )
          .optional(),
      })
    )
    .default([]),
  commentary: z
    .array(
      z.object({
        sequence: optionalNumber,
        time: z
          .object({
            value: optionalNumber,
            displayValue: optionalText,
          })
          .optional(),
        text: optionalText,
        play: z
          .object({
            id: optionalValue,
            type: z.object({ text: optionalText, type: optionalText }).optional(),
            clock: z
              .object({
                value: optionalNumber,
                displayValue: optionalText,
              })
              .optional(),
            period: z.object({ number: optionalNumber }).optional(),
            team: z
              .object({
                id: optionalValue,
                displayName: optionalText,
              })
              .optional(),
          })
          .optional(),
      })
    )
    .default([]),
});

const eplCardSchema = espnEplSummarySchema.omit({ commentary: true });

export interface EplTeamStats {
  possessionPct: number;
  totalShots: number;
  shotsOnTarget: number;
  blockedShots: number;
  wonCorners: number;
  saves: number;
  totalPasses: number;
  accuratePasses: number;
  passPct: number;
  totalCrosses: number;
  accurateCrosses: number;
  crossPct: number;
  totalLongBalls: number;
  accurateLongBalls: number;
  longballPct: number;
  totalTackles: number;
  effectiveTackles: number;
  tacklePct: number;
  interceptions: number;
  clearances: number;
  foulsCommitted: number;
  yellowCards: number;
  redCards: number;
  offsides: number;
  xg: number | null;
}

export interface EplRosterPlayer {
  name: string;
  jersey: string;
  position: string;
  starter: boolean;
  subbedIn: boolean;
  subbedOut: boolean;
  goals: number;
  assists: number;
  yellowCards: number;
  redCards: number;
}

export interface EplTeamSummary {
  teamId: string;
  teamName: string;
  abbreviation: string;
  color: string;
  logoUrl: string | null;
  score: number;
  halfTimeScore: number | null;
  winner: boolean;
  formation: string | null;
  stats: EplTeamStats;
  starters: EplRosterPlayer[];
  bench: EplRosterPlayer[];
}

export interface EplKeyEvent {
  minute: number;
  clockDisplay: string;
  period: number;
  type: string;
  kind: 'goal' | 'yellow_card' | 'red_card' | 'substitution' | 'other';
  isPenalty: boolean;
  isOwnGoal: boolean;
  scoringPlay: boolean;
  teamId: string | null;
  teamName: string | null;
  playerName: string | null;
  assistName: string | null;
  text: string;
}

export interface EplMomentumPoint {
  minute: number;
  value: number;
}

export interface EplMatchSummary {
  eventId: string;
  competitionSlug: string;
  competitionName: string;
  scheduledStartUtc: string;
  completed: boolean;
  statusName: string;
  statusDetail: string;
  period: number;
  displayClock: string;
  venue: string | null;
  attendance: number | null;
  referee: string | null;
  home: EplTeamSummary;
  away: EplTeamSummary;
  keyEvents: EplKeyEvent[];
  momentum: EplMomentumPoint[];
}

function parseNumber(raw: string | number | undefined, fallback = 0): number {
  if (typeof raw === 'number') {
    return Number.isFinite(raw) ? raw : fallback;
  }
  if (typeof raw === 'string') {
    const parsed = Number.parseFloat(raw);
    return Number.isFinite(parsed) ? parsed : fallback;
  }
  return fallback;
}

function computePct(part: number, total: number, rawPct?: number): number {
  if (total > 0) {
    return Math.round((part / total) * 100);
  }
  if (rawPct !== undefined && Number.isFinite(rawPct)) {
    return rawPct <= 1 ? Math.round(rawPct * 100) : Math.round(rawPct);
  }
  return 0;
}

export function parseSoccerClockMinute(
  clockDisplay: string | undefined,
  clockSeconds: number | undefined
): number {
  if (clockDisplay) {
    const stopMatch = STOPPAGE_CLOCK_REGEX.exec(clockDisplay);
    if (stopMatch?.[1] && stopMatch[2]) {
      return Number.parseInt(stopMatch[1], 10) + Number.parseInt(stopMatch[2], 10);
    }
    const baseMatch = BASE_CLOCK_REGEX.exec(clockDisplay);
    if (baseMatch?.[1]) {
      return Number.parseInt(baseMatch[1], 10);
    }
  }
  if (clockSeconds !== undefined && Number.isFinite(clockSeconds) && clockSeconds > 0) {
    return Math.max(1, Math.round(clockSeconds / 60));
  }
  return 0;
}

function extractTeamStats(statsList: ReadonlyArray<z.infer<typeof espnStatSchema>>): EplTeamStats {
  const map = new Map<string, number>();
  for (const s of statsList) {
    const num =
      s.value !== undefined && Number.isFinite(s.value)
        ? s.value
        : parseNumber(s.displayValue, Number.NaN);
    if (Number.isFinite(num)) {
      map.set(s.name, num);
    }
  }

  const get = (key: string, fallback = 0): number => map.get(key) ?? fallback;
  const totalPasses = get('totalPasses');
  const accuratePasses = get('accuratePasses');
  const totalCrosses = get('totalCrosses');
  const accurateCrosses = get('accurateCrosses');
  const totalLongBalls = get('totalLongBalls');
  const accurateLongBalls = get('accurateLongBalls');
  const totalTackles = get('totalTackles');
  const effectiveTackles = get('effectiveTackles');
  const xgRaw = map.get('expectedGoals') ?? map.get('xg');

  return {
    possessionPct: Number(get('possessionPct', 50).toFixed(1)),
    totalShots: get('totalShots'),
    shotsOnTarget: get('shotsOnTarget'),
    blockedShots: get('blockedShots'),
    wonCorners: get('wonCorners'),
    saves: get('saves'),
    totalPasses,
    accuratePasses,
    passPct: computePct(accuratePasses, totalPasses, map.get('passPct')),
    totalCrosses,
    accurateCrosses,
    crossPct: computePct(accurateCrosses, totalCrosses, map.get('crossPct')),
    totalLongBalls,
    accurateLongBalls,
    longballPct: computePct(accurateLongBalls, totalLongBalls, map.get('longballPct')),
    totalTackles,
    effectiveTackles,
    tacklePct: computePct(effectiveTackles, totalTackles, map.get('tacklePct')),
    interceptions: get('interceptions'),
    clearances: map.get('effectiveClearance') ?? map.get('totalClearance') ?? 0,
    foulsCommitted: get('foulsCommitted'),
    yellowCards: get('yellowCards'),
    redCards: get('redCards'),
    offsides: get('offsides'),
    xg: xgRaw !== undefined && Number.isFinite(xgRaw) ? Number(xgRaw.toFixed(2)) : null,
  };
}

function extractRosterPlayers(
  rosterRows: ReadonlyArray<z.infer<typeof espnEplSummarySchema>['rosters'][number]['roster'][number]>
): { starters: EplRosterPlayer[]; bench: EplRosterPlayer[] } {
  const starters: EplRosterPlayer[] = [];
  const bench: EplRosterPlayer[] = [];

  for (const row of rosterRows) {
    const name = row.athlete?.displayName?.trim() || row.athlete?.shortName?.trim();
    if (!name) continue;
    let goals = 0;
    let assists = 0;
    let yellowCards = 0;
    let redCards = 0;
    for (const s of row.stats ?? []) {
      const val = s.value ?? parseNumber(s.displayValue, 0);
      if (s.name === 'totalGoals') goals = val;
      else if (s.name === 'goalAssists') assists = val;
      else if (s.name === 'yellowCards') yellowCards = val;
      else if (s.name === 'redCards') redCards = val;
    }
    const player: EplRosterPlayer = {
      name,
      jersey: row.jersey ?? '',
      position: row.position?.abbreviation ?? row.position?.displayName ?? '',
      starter: Boolean(row.starter),
      subbedIn: Boolean(row.subbedIn),
      subbedOut: Boolean(row.subbedOut),
      goals,
      assists,
      yellowCards,
      redCards,
    };
    if (player.starter) {
      starters.push(player);
    } else {
      bench.push(player);
    }
  }

  return { starters, bench };
}

function classifyEventKind(typeText: string, scoringPlay: boolean): EplKeyEvent['kind'] {
  const lower = typeText.toLowerCase();
  if (scoringPlay || lower.includes('goal') || lower.includes('penalty - scored')) {
    return 'goal';
  }
  if (lower.includes('red card')) {
    return 'red_card';
  }
  if (lower.includes('yellow card')) {
    return 'yellow_card';
  }
  if (lower.includes('substitution')) {
    return 'substitution';
  }
  return 'other';
}

function playMomentumWeight(typeText: string): number {
  const lower = typeText.toLowerCase();
  if (lower.includes('goal') || lower.includes('penalty - scored')) return 36;
  if (lower.includes('woodwork')) return 20;
  if (lower.includes('shot on target') || lower.includes('penalty')) return 18;
  if (lower.includes('shot blocked') || lower.includes('shot off target')) return 10;
  if (lower.includes('corner')) return 8;
  if (lower.includes('foul') || lower.includes('yellow card')) return -5;
  if (lower.includes('red card')) return -18;
  return 0;
}

function buildMomentumTimeline(
  commentary: ReadonlyArray<z.infer<typeof espnEplSummarySchema>['commentary'][number]>,
  keyEvents: readonly EplKeyEvent[],
  homeTeamId: string,
  awayTeamId: string,
  homeName: string,
  awayName: string
): EplMomentumPoint[] {
  const BIN_COUNT = 46; // 0', 2', ..., 90'
  const rawBins = new Array<number>(BIN_COUNT).fill(0);
  const seenPlayIds = new Set<string>();

  const homeLower = homeName.toLowerCase();
  const awayLower = awayName.toLowerCase();
  const resolveSide = (teamId: string | null, teamName: string | null): 1 | -1 | 0 => {
    if (teamId && teamId === homeTeamId) return 1;
    if (teamId && teamId === awayTeamId) return -1;
    const lowerName = (teamName ?? '').toLowerCase();
    if (lowerName && (homeLower.includes(lowerName) || lowerName.includes(homeLower))) return 1;
    if (lowerName && (awayLower.includes(lowerName) || lowerName.includes(awayLower))) return -1;
    return 0;
  };

  let hadCommentaryPlays = false;
  for (const item of commentary) {
    const play = item.play;
    if (!play) continue;
    const playId = play.id !== undefined ? String(play.id) : null;
    if (playId) {
      if (seenPlayIds.has(playId)) continue;
      seenPlayIds.add(playId);
    }

    const typeText = play.type?.text ?? play.type?.type ?? '';
    const weight = playMomentumWeight(typeText);
    if (weight === 0) continue;

    const side = resolveSide(
      play.team?.id !== undefined ? String(play.team.id) : null,
      play.team?.displayName ?? null
    );
    if (side === 0) continue;

    hadCommentaryPlays = true;
    const minute = parseSoccerClockMinute(
      play.clock?.displayValue ?? item.time?.displayValue,
      play.clock?.value ?? item.time?.value
    );
    const binIdx = Math.min(BIN_COUNT - 1, Math.max(0, Math.round(minute / 2)));
    rawBins[binIdx] = (rawBins[binIdx] ?? 0) + side * weight;
  }

  if (!hadCommentaryPlays) {
    for (const ev of keyEvents) {
      const side = resolveSide(ev.teamId, ev.teamName);
      if (side === 0) continue;
      const weight =
        ev.kind === 'goal' ? 35 : ev.kind === 'yellow_card' ? -6 : ev.kind === 'red_card' ? -20 : 0;
      if (weight === 0) continue;
      const binIdx = Math.min(BIN_COUNT - 1, Math.max(0, Math.round(ev.minute / 2)));
      rawBins[binIdx] = (rawBins[binIdx] ?? 0) + side * weight;
    }
  }

  // Smooth slightly across adjacent 2-minute windows and clamp to [-100, 100]
  const points: EplMomentumPoint[] = [];
  for (let i = 0; i < BIN_COUNT; i += 1) {
    const prev = rawBins[i - 1] ?? 0;
    const curr = rawBins[i] ?? 0;
    const next = rawBins[i + 1] ?? 0;
    const smoothed = prev * 0.25 + curr * 0.65 + next * 0.25;
    const clamped = Math.max(-100, Math.min(100, Math.round(smoothed * 2.1)));
    points.push({ minute: i * 2, value: clamped });
  }
  return points;
}

export function parseEplMatchSummary(
  raw: unknown,
  eventId: string,
  competitionSlug: string = 'eng.1',
  forLivingCard = false
): EplMatchSummary {
  const parsed = forLivingCard
    ? { ...eplCardSchema.parse(raw), commentary: [] }
    : espnEplSummarySchema.parse(raw);
  const comp = parsed.header?.competitions?.[0];
  const competitors = comp?.competitors ?? [];
  const homeComp = competitors.find((c) => c.homeAway === 'home') ?? competitors[0];
  const awayComp = competitors.find((c) => c.homeAway === 'away') ?? competitors[1];

  const boxTeams = parsed.boxscore?.teams ?? [];
  const matchBoxTeam = (compSide: typeof homeComp, side: 'home' | 'away') =>
    boxTeams.find(
      (bt) =>
        bt.homeAway === side ||
        (compSide?.id !== undefined && bt.team?.id !== undefined && String(bt.team.id) === String(compSide.id))
    ) ?? boxTeams[side === 'home' ? 0 : 1];

  const matchRoster = (compSide: typeof homeComp, side: 'home' | 'away') =>
    parsed.rosters.find(
      (r) =>
        r.homeAway === side ||
        (compSide?.id !== undefined && r.team?.id !== undefined && String(r.team.id) === String(compSide.id))
    ) ?? parsed.rosters[side === 'home' ? 0 : 1];

  const buildTeamSummary = (
    compSide: typeof homeComp,
    side: 'home' | 'away',
    fallbackColor: string
  ): EplTeamSummary => {
    const box = matchBoxTeam(compSide, side);
    const roster = matchRoster(compSide, side);
    const teamRef = compSide?.team ?? box?.team ?? roster?.team;
    const teamId = String(compSide?.id ?? teamRef?.id ?? side);
    const teamName = teamRef?.displayName ?? teamRef?.name ?? (side === 'home' ? 'Home' : 'Away');
    const abbreviation =
      teamRef?.abbreviation ?? teamName.slice(0, 3).toUpperCase();
    const rawColor = teamRef?.color?.replace(/^#/, '').trim();
    const color = rawColor && HEX6_REGEX.test(rawColor) ? `#${rawColor}` : fallbackColor;
    const logoUrl = teamRef?.logos?.[0]?.href ?? null;
    const score = parseNumber(compSide?.score, 0);
    const htRaw = compSide?.linescores?.[0];
    const halfTimeScore =
      htRaw !== undefined ? parseNumber(htRaw.value ?? htRaw.displayValue, 0) : null;
    const players = extractRosterPlayers(forLivingCard ? [] : roster?.roster ?? []);

    return {
      teamId,
      teamName,
      abbreviation,
      color,
      logoUrl,
      score,
      halfTimeScore,
      winner: Boolean(compSide?.winner),
      formation: roster?.formation?.trim() || null,
      stats: extractTeamStats(box?.statistics ?? []),
      starters: players.starters,
      bench: players.bench,
    };
  };

  const home = buildTeamSummary(homeComp, 'home', '#e20520');
  const away = buildTeamSummary(awayComp, 'away', '#38bdf8');

  const statusType = comp?.status?.type;
  const statusName = statusType?.name ?? 'STATUS_SCHEDULED';
  const statusDetail = statusType?.shortDetail ?? statusType?.detail ?? '';
  const completed =
    Boolean(statusType?.completed) ||
    statusType?.state === 'post' ||
    statusName.toUpperCase() === 'STATUS_FINAL' ||
    statusName.toUpperCase() === 'STATUS_FULL_TIME';

  const keyEvents: EplKeyEvent[] = parsed.keyEvents.map((ev) => {
    const typeText = ev.type?.text ?? '';
    const scoringPlay = Boolean(ev.scoringPlay);
    const clockDisplay = ev.clock?.displayValue?.trim() ?? '';
    const minute = parseSoccerClockMinute(clockDisplay, ev.clock?.value);
    const kind = classifyEventKind(typeText, scoringPlay);
    const playerName = ev.participants?.[0]?.athlete?.displayName?.trim() ?? null;
    const assistName = ev.participants?.[1]?.athlete?.displayName?.trim() ?? null;
    const text = ev.text?.trim() ?? typeText;
    return {
      minute,
      clockDisplay: clockDisplay || (minute > 0 ? `${minute}'` : ''),
      period: ev.period?.number ?? 1,
      type: typeText,
      kind,
      isPenalty: PENALTY_TYPE_REGEX.test(typeText) || PENALTY_TEXT_REGEX.test(text),
      isOwnGoal: Boolean(ev.ownGoal) || OWN_GOAL_REGEX.test(typeText),
      scoringPlay,
      teamId: ev.team?.id !== undefined ? String(ev.team.id) : null,
      teamName: ev.team?.displayName?.trim() ?? null,
      playerName,
      assistName,
      text,
    };
  });

  const momentum = forLivingCard ? [] : buildMomentumTimeline(
    parsed.commentary,
    keyEvents,
    home.teamId,
    away.teamId,
    home.teamName,
    away.teamName
  );

  const competitionName =
    COMPETITION_NAMES[competitionSlug] ??
    parsed.header?.league?.name ??
    'English Premier League';

  return {
    eventId,
    competitionSlug,
    competitionName,
    scheduledStartUtc: comp?.date ?? new Date(0).toISOString(),
    completed,
    statusName,
    statusDetail,
    period: comp?.status?.period ?? 1,
    displayClock: comp?.status?.displayClock ?? '',
    venue: parsed.gameInfo?.venue?.fullName?.trim() ?? null,
    attendance: parsed.gameInfo?.attendance ?? null,
    referee: parsed.gameInfo?.officials?.[0]?.displayName?.trim() ?? null,
    home,
    away,
    keyEvents,
    momentum,
  };
}

export async function fetchEplMatchSummary(
  eventId: string,
  options: { competitionSlug?: string; fetcher?: JsonFetcher; forLivingCard?: boolean } = {}
): Promise<EplMatchSummary> {
  const slug = options.competitionSlug?.trim() || 'eng.1';
  const fetcher = options.fetcher ?? fetchJson;
  const url = `${ESPN_SOCCER_BASE_URL}/${encodeURIComponent(slug)}/summary?event=${encodeURIComponent(eventId)}`;
  const raw = await fetcher(url);
  return parseEplMatchSummary(raw, eventId, slug, options.forLivingCard);
}
