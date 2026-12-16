import { z } from 'zod';
import { fetchJson, type JsonFetcher } from '../http.js';

const ESPN_NBA_SUMMARY_URL =
  'https://site.api.espn.com/apis/site/v2/sports/basketball/nba/summary?event=';

const stringOrNum = z.union([z.string(), z.number()]).transform((v) => String(v));

const linescoreSchema = z.object({
  displayValue: stringOrNum.optional(),
  value: z.number().optional(),
});

const headerCompetitorSchema = z.object({
  id: stringOrNum.optional(),
  homeAway: z.enum(['home', 'away']),
  winner: z.boolean().optional(),
  score: stringOrNum.optional(),
  linescores: z.array(linescoreSchema).optional().default([]),
  team: z.object({
    id: stringOrNum,
    displayName: z.string(),
    abbreviation: z.string().optional(),
    color: z.string().optional(),
    alternateColor: z.string().optional(),
  }),
});

const teamStatItemSchema = z.object({
  name: z.string(),
  displayValue: stringOrNum.optional().default(''),
  label: z.string().optional(),
});

const boxscoreTeamSchema = z.object({
  team: z.object({
    id: stringOrNum,
    displayName: z.string().optional(),
    abbreviation: z.string().optional(),
  }),
  statistics: z.array(teamStatItemSchema).optional().default([]),
});

const boxscorePlayerAthleteSchema = z.object({
  starter: z.boolean().optional().default(false),
  didNotPlay: z.boolean().optional().default(false),
  reason: z.string().optional(),
  athlete: z.object({
    id: stringOrNum,
    displayName: z.string(),
    shortName: z.string().optional(),
    position: z
      .object({
        abbreviation: z.string().optional(),
      })
      .optional(),
  }),
  stats: z.array(stringOrNum).optional().default([]),
});

const boxscoreTeamPlayersSchema = z.object({
  team: z.object({
    id: stringOrNum,
    displayName: z.string().optional(),
  }),
  statistics: z
    .array(
      z.object({
        labels: z.array(z.string()).optional().default([]),
        athletes: z.array(boxscorePlayerAthleteSchema).optional().default([]),
      })
    )
    .optional()
    .default([]),
});

const playSchema = z.object({
  id: stringOrNum.optional(),
  type: z
    .object({
      text: z.string().optional(),
    })
    .optional(),
  text: z.string().optional().default(''),
  awayScore: z.number().optional(),
  homeScore: z.number().optional(),
  period: z
    .object({
      number: z.number().int().positive(),
      displayValue: z.string().optional(),
    })
    .optional(),
  clock: z
    .object({
      displayValue: z.string().optional(),
    })
    .optional(),
  scoringPlay: z.boolean().optional().default(false),
  scoreValue: z.number().optional().default(0),
  pointsAttempted: z.number().optional(),
  shootingPlay: z.boolean().optional().default(false),
  team: z
    .object({
      id: stringOrNum,
    })
    .optional(),
  participants: z
    .array(
      z.object({
        athlete: z
          .object({
            id: stringOrNum,
          })
          .optional(),
      })
    )
    .optional()
    .default([]),
  coordinate: z
    .object({
      x: z.number().nullable().optional(),
      y: z.number().nullable().optional(),
    })
    .optional(),
});

const nbaRichSummarySchema = z.object({
  header: z
    .object({
      id: stringOrNum.optional(),
      competitions: z
        .array(
          z.object({
            id: stringOrNum.optional(),
            date: z.string().optional(),
            status: z
              .object({
                period: z.number().int().nonnegative().optional(),
                displayClock: z.string().optional(),
                type: z
                  .object({
                    name: z.string().optional(),
                    state: z.enum(['pre', 'in', 'post']).optional(),
                    completed: z.boolean().optional(),
                    shortDetail: z.string().optional(),
                  })
                  .optional(),
              })
              .optional(),
            competitors: z.array(headerCompetitorSchema).min(2),
          })
        )
        .min(1),
    })
    .optional(),
  gameInfo: z
    .object({
      officials: z
        .array(
          z.object({
            displayName: z.string().optional(),
            fullName: z.string().optional(),
          })
        )
        .optional()
        .default([]),
    })
    .optional(),
  boxscore: z
    .object({
      teams: z.array(boxscoreTeamSchema).optional().default([]),
      players: z.array(boxscoreTeamPlayersSchema).optional().default([]),
    })
    .optional(),
  plays: z.array(playSchema).optional().default([]),
});

export type ShotZone =
  | 'paint'
  | 'midrange'
  | 'left_corner_3'
  | 'right_corner_3'
  | 'above_break_3';

export interface NbaPlayerBoxLine {
  playerId: string;
  name: string;
  shortName: string;
  position: string;
  starter: boolean;
  didNotPlay: boolean;
  dnpReason?: string;
  minutes: string;
  points: number;
  rebounds: number;
  assists: number;
  steals: number;
  blocks: number;
  turnovers: number;
  fg: string;
  threePt: string;
  ft: string;
  plusMinus: string;
}

export interface NbaTeamBoxStats {
  fg: string;
  fgPct: number;
  threePt: string;
  threePtPct: number;
  ft: string;
  ftPct: number;
  rebounds: number;
  offensiveRebounds: number;
  defensiveRebounds: number;
  assists: number;
  steals: number;
  blocks: number;
  turnovers: number;
  pointsInPaint: number;
  fastBreakPoints: number;
  turnoverPoints: number;
  largestLead: number;
  leadChanges: number;
}

export interface NbaTeamSummary {
  teamId: string;
  teamName: string;
  abbreviation: string;
  colorHex: string;
  score: number;
  winner: boolean;
  linescores: number[];
  stats: NbaTeamBoxStats;
  players: NbaPlayerBoxLine[];
}

export interface NbaShotEvent {
  teamId: string;
  playerId: string | null;
  playerName: string | null;
  period: number;
  clock: string;
  x: number;
  y: number;
  made: boolean;
  pointsAttempted: 2 | 3;
  zone: ShotZone;
  description: string;
}

export interface NbaLeadPoint {
  elapsedSeconds: number;
  period: number;
  clock: string;
  homeScore: number;
  awayScore: number;
  diff: number;
}

export interface ShotZoneSummary {
  zone: ShotZone;
  label: string;
  made: number;
  attempts: number;
  pct: number;
}

export interface NbaGameSummary {
  eventId: string;
  scheduledStartUtc: string;
  statusName: string;
  statusState: 'pre' | 'in' | 'post';
  shortDetail: string;
  period: number;
  displayClock: string;
  completed: boolean;
  home: NbaTeamSummary;
  away: NbaTeamSummary;
  officials: string[];
  shots: NbaShotEvent[];
  leadTimeline: NbaLeadPoint[];
  totalPeriods: number;
}

function parseIntSafe(raw: string | undefined, fallback = 0): number {
  if (!raw) return fallback;
  const n = Number.parseInt(raw, 10);
  return Number.isFinite(n) ? n : fallback;
}

function parseFloatSafe(raw: string | undefined, fallback = 0): number {
  if (!raw) return fallback;
  const n = Number.parseFloat(raw);
  return Number.isFinite(n) ? n : fallback;
}

function normalizeColorHex(raw: string | undefined, fallback: string): string {
  const clean = raw?.replace(/^#/, '').trim();
  if (clean && /^[0-9a-fA-F]{6}$/.test(clean)) {
    return `#${clean.toLowerCase()}`;
  }
  return fallback;
}

export const ESPN_RIM_X = 25;
export const ESPN_RIM_Y = 1.0;
export const ESPN_BASELINE_Y = -4.25;
export const ESPN_HALF_COURT_Y = 42.75;
export const ESPN_PAINT_TOP_Y = 14.75;
export const ESPN_CORNER_BREAK_Y = 9.95;

export function classifyNbaShotZone(x: number, y: number, isThree: boolean): ShotZone {
  if (isThree) {
    if (x <= 5 && y <= 10.5) {
      return 'left_corner_3';
    }
    if (x >= 45 && y <= 10.5) {
      return 'right_corner_3';
    }
    return 'above_break_3';
  }

  if (x >= 17 && x <= 33 && y <= ESPN_PAINT_TOP_Y) {
    return 'paint';
  }
  return 'midrange';
}

const ZONE_LABELS: Record<ShotZone, string> = {
  paint: 'Paint',
  midrange: 'Mid-Range',
  left_corner_3: 'L Corner 3',
  right_corner_3: 'R Corner 3',
  above_break_3: 'Above Break 3',
};

export function summarizeShotZones(shots: readonly NbaShotEvent[]): Record<ShotZone, ShotZoneSummary> {
  const zones: ShotZone[] = [
    'paint',
    'midrange',
    'left_corner_3',
    'right_corner_3',
    'above_break_3',
  ];

  const counts = new Map<ShotZone, { made: number; attempts: number }>();
  for (const z of zones) {
    counts.set(z, { made: 0, attempts: 0 });
  }

  for (const shot of shots) {
    const entry = counts.get(shot.zone)!;
    entry.attempts += 1;
    if (shot.made) {
      entry.made += 1;
    }
  }

  const result = {} as Record<ShotZone, ShotZoneSummary>;
  for (const zone of zones) {
    const { made, attempts } = counts.get(zone)!;
    result[zone] = {
      zone,
      label: ZONE_LABELS[zone],
      made,
      attempts,
      pct: attempts > 0 ? Math.round((made / attempts) * 100) : 0,
    };
  }
  return result;
}

function parseClockRemainingSeconds(clock: string | undefined): number {
  if (!clock) return 0;
  const trimmed = clock.trim();
  if (trimmed.includes(':')) {
    const [mStr, sStr] = trimmed.split(':');
    const mins = Number.parseInt(mStr ?? '0', 10);
    const secs = Number.parseFloat(sStr ?? '0');
    return (Number.isFinite(mins) ? mins : 0) * 60 + (Number.isFinite(secs) ? secs : 0);
  }
  const secs = Number.parseFloat(trimmed);
  return Number.isFinite(secs) ? secs : 0;
}

function computeElapsedSeconds(period: number, clock: string | undefined): number {
  const remaining = parseClockRemainingSeconds(clock);
  if (period <= 4) {
    const periodLen = 12 * 60;
    return (period - 1) * periodLen + Math.max(0, periodLen - remaining);
  }
  const regTotal = 4 * 12 * 60;
  const otLen = 5 * 60;
  return regTotal + (period - 5) * otLen + Math.max(0, otLen - remaining);
}

function parseTeamStats(
  statsList: ReadonlyArray<{ name: string; displayValue: string }>
): NbaTeamBoxStats {
  const byName = new Map(statsList.map((s) => [s.name, s.displayValue]));
  return {
    fg: byName.get('fieldGoalsMade-fieldGoalsAttempted') ?? '0-0',
    fgPct: parseFloatSafe(byName.get('fieldGoalPct')),
    threePt: byName.get('threePointFieldGoalsMade-threePointFieldGoalsAttempted') ?? '0-0',
    threePtPct: parseFloatSafe(byName.get('threePointFieldGoalPct')),
    ft: byName.get('freeThrowsMade-freeThrowsAttempted') ?? '0-0',
    ftPct: parseFloatSafe(byName.get('freeThrowPct')),
    rebounds: parseIntSafe(byName.get('totalRebounds')),
    offensiveRebounds: parseIntSafe(byName.get('offensiveRebounds')),
    defensiveRebounds: parseIntSafe(byName.get('defensiveRebounds')),
    assists: parseIntSafe(byName.get('assists')),
    steals: parseIntSafe(byName.get('steals')),
    blocks: parseIntSafe(byName.get('blocks')),
    turnovers: parseIntSafe(byName.get('totalTurnovers') ?? byName.get('turnovers')),
    pointsInPaint: parseIntSafe(byName.get('pointsInPaint')),
    fastBreakPoints: parseIntSafe(byName.get('fastBreakPoints')),
    turnoverPoints: parseIntSafe(byName.get('turnoverPoints')),
    largestLead: parseIntSafe(byName.get('largestLead')),
    leadChanges: parseIntSafe(byName.get('leadChanges')),
  };
}

function parsePlayers(
  block: z.infer<typeof boxscoreTeamPlayersSchema> | undefined
): NbaPlayerBoxLine[] {
  const statGroup = block?.statistics[0];
  if (!statGroup) {
    return [];
  }

  const labelIdx = new Map<string, number>();
  statGroup.labels.forEach((label, idx) => {
    labelIdx.set(label.toUpperCase(), idx);
  });

  const read = (stats: string[], key: string, fallback = ''): string => {
    const idx = labelIdx.get(key);
    if (idx === undefined) return fallback;
    return stats[idx] ?? fallback;
  };

  return statGroup.athletes.map((entry) => {
    const stats = entry.stats;
    const didNotPlay = entry.didNotPlay || stats.length === 0;
    const reasonText = entry.reason?.trim();
    return {
      playerId: entry.athlete.id,
      name: entry.athlete.displayName,
      shortName: entry.athlete.shortName ?? entry.athlete.displayName,
      position: entry.athlete.position?.abbreviation ?? '',
      starter: entry.starter,
      didNotPlay,
      dnpReason: didNotPlay && reasonText ? reasonText : undefined,
      minutes: read(stats, 'MIN', '0'),
      points: parseIntSafe(read(stats, 'PTS')),
      rebounds: parseIntSafe(read(stats, 'REB')),
      assists: parseIntSafe(read(stats, 'AST')),
      steals: parseIntSafe(read(stats, 'STL')),
      blocks: parseIntSafe(read(stats, 'BLK')),
      turnovers: parseIntSafe(read(stats, 'TO')),
      fg: read(stats, 'FG', '0-0'),
      threePt: read(stats, '3PT', '0-0'),
      ft: read(stats, 'FT', '0-0'),
      plusMinus: read(stats, '+/-', '0'),
    };
  });
}

export function parseNbaGameSummary(raw: unknown, fallbackEventId = ''): NbaGameSummary {
  const parsed = nbaRichSummarySchema.parse(raw);
  const comp = parsed.header?.competitions[0];
  if (!comp) {
    throw new Error('ESPN NBA summary missing header competition data.');
  }

  const homeComp = comp.competitors.find((c) => c.homeAway === 'home');
  const awayComp = comp.competitors.find((c) => c.homeAway === 'away');
  if (!homeComp || !awayComp) {
    throw new Error('ESPN NBA summary missing home or away competitor.');
  }

  const teamStatsMap = new Map(
    (parsed.boxscore?.teams ?? []).map((t) => [t.team.id, parseTeamStats(t.statistics)])
  );
  const teamPlayersMap = new Map(
    (parsed.boxscore?.players ?? []).map((p) => [p.team.id, parsePlayers(p)])
  );

  const buildTeam = (
    c: z.infer<typeof headerCompetitorSchema>,
    defaultColor: string
  ): NbaTeamSummary => {
    const linescores = c.linescores.map((ls) =>
      ls.value !== undefined ? Math.trunc(ls.value) : parseIntSafe(ls.displayValue)
    );
    return {
      teamId: c.team.id,
      teamName: c.team.displayName,
      abbreviation: c.team.abbreviation ?? c.team.displayName.slice(0, 3).toUpperCase(),
      colorHex: normalizeColorHex(c.team.color, defaultColor),
      score: parseIntSafe(c.score),
      winner: c.winner === true,
      linescores,
      stats: teamStatsMap.get(c.team.id) ?? parseTeamStats([]),
      players: teamPlayersMap.get(c.team.id) ?? [],
    };
  };

  const home = buildTeam(homeComp, '#5865f2');
  const away = buildTeam(awayComp, '#f59e0b');

  const playerNameById = new Map<string, string>();
  for (const player of [...home.players, ...away.players]) {
    playerNameById.set(player.playerId, player.name);
  }

  const shots: NbaShotEvent[] = [];
  const leadTimeline: NbaLeadPoint[] = [
    { elapsedSeconds: 0, period: 1, clock: '12:00', homeScore: 0, awayScore: 0, diff: 0 },
  ];

  let maxPeriod = Math.max(
    comp.status?.period ?? 4,
    home.linescores.length,
    away.linescores.length,
    4
  );

  for (const play of parsed.plays) {
    const period = play.period?.number ?? 1;
    if (period > maxPeriod) {
      maxPeriod = period;
    }

    const clock = play.clock?.displayValue ?? '0:00';
    if (play.homeScore !== undefined && play.awayScore !== undefined) {
      const elapsedSeconds = computeElapsedSeconds(period, clock);
      const diff = play.homeScore - play.awayScore;
      const last = leadTimeline[leadTimeline.length - 1];
      if (!last || last.diff !== diff || elapsedSeconds - last.elapsedSeconds >= 20) {
        leadTimeline.push({
          elapsedSeconds,
          period,
          clock,
          homeScore: play.homeScore,
          awayScore: play.awayScore,
          diff,
        });
      }
    }

    if (!play.shootingPlay) {
      continue;
    }

    const typeText = play.type?.text ?? '';
    const desc = play.text;
    const isFreeThrow =
      play.pointsAttempted === 1 ||
      play.scoreValue === 1 ||
      /free throw/i.test(typeText) ||
      /free throw/i.test(desc);
    if (isFreeThrow) {
      continue;
    }

    const x = play.coordinate?.x;
    const y = play.coordinate?.y;
    if (
      x === null ||
      x === undefined ||
      y === null ||
      y === undefined ||
      x < 0 ||
      x > 50 ||
      y < -4.5 ||
      y > 43
    ) {
      continue;
    }

    const teamId = play.team?.id;
    if (!teamId) {
      continue;
    }

    const dist = Math.hypot(x - ESPN_RIM_X, y - ESPN_RIM_Y);
    const isThree =
      play.pointsAttempted === 3
        ? true
        : play.pointsAttempted === 2
          ? false
          : play.scoreValue === 3 || /three point|3-pt/i.test(desc) || dist >= 23.75;

    const playerId = play.participants[0]?.athlete?.id ?? null;
    const playerName = playerId ? (playerNameById.get(playerId) ?? null) : null;

    shots.push({
      teamId,
      playerId,
      playerName,
      period,
      clock,
      x,
      y,
      made: play.scoringPlay === true,
      pointsAttempted: isThree ? 3 : 2,
      zone: classifyNbaShotZone(x, y, isThree),
      description: desc,
    });
  }

  const finalElapsed = maxPeriod <= 4 ? 4 * 12 * 60 : 4 * 12 * 60 + (maxPeriod - 4) * 5 * 60;
  const lastLead = leadTimeline[leadTimeline.length - 1];
  if (lastLead && (lastLead.homeScore !== home.score || lastLead.awayScore !== away.score)) {
    leadTimeline.push({
      elapsedSeconds: finalElapsed,
      period: maxPeriod,
      clock: '0:00',
      homeScore: home.score,
      awayScore: away.score,
      diff: home.score - away.score,
    });
  }

  const officials = (parsed.gameInfo?.officials ?? [])
    .map((o) => o.displayName?.trim() || o.fullName?.trim() || '')
    .filter((name) => name.length > 0);

  return {
    eventId: comp.id ?? parsed.header?.id ?? fallbackEventId,
    scheduledStartUtc: comp.date ? new Date(comp.date).toISOString() : new Date().toISOString(),
    statusName: comp.status?.type?.name ?? 'STATUS_SCHEDULED',
    statusState: comp.status?.type?.state ?? 'pre',
    shortDetail: comp.status?.type?.shortDetail ?? '',
    period: comp.status?.period ?? 0,
    displayClock: comp.status?.displayClock ?? '0:00',
    completed: comp.status?.type?.completed === true || comp.status?.type?.state === 'post',
    home,
    away,
    officials,
    shots,
    leadTimeline,
    totalPeriods: maxPeriod,
  };
}

export async function fetchNbaGameSummary(
  eventId: string,
  fetcher: JsonFetcher = fetchJson
): Promise<NbaGameSummary> {
  const raw = await fetcher(`${ESPN_NBA_SUMMARY_URL}${encodeURIComponent(eventId)}`);
  return parseNbaGameSummary(raw, eventId);
}
