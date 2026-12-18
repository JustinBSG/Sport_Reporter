import { z } from 'zod';
import { fetchJson, type JsonFetcher } from '../http.js';

const EPL_STANDINGS_URL =
  'https://site.api.espn.com/apis/v2/sports/soccer/eng.1/standings';

const espnSoccerStandingsSchema = z.object({
  name: z.string().optional(),
  children: z
    .array(
      z.object({
        name: z.string().optional(),
        standings: z
          .object({
            seasonDisplayName: z.string().optional(),
            entries: z
              .array(
                z.object({
                  team: z.object({
                    id: z.union([z.string(), z.number()]).optional(),
                    displayName: z.string(),
                    abbreviation: z.string().optional(),
                  }),
                  stats: z
                    .array(
                      z.object({
                        name: z.string(),
                        value: z.number().optional(),
                        displayValue: z.string().optional(),
                      })
                    )
                    .default([]),
                })
              )
              .default([]),
          })
          .optional(),
      })
    )
    .default([]),
});

export interface EplStandingRow {
  rank: number;
  teamAbbrev: string;
  teamName: string;
  played: number;
  wins: number;
  draws: number;
  losses: number;
  goalDiff: string;
  points: number;
}

export interface EplStandingsResult {
  leagueName: string;
  seasonLabel: string;
  rows: EplStandingRow[];
}

function readNumStat(
  stats: ReadonlyArray<{ name: string; value?: number; displayValue?: string }>,
  name: string,
  fallback: number = 0
): number {
  const found = stats.find((s) => s.name === name);
  if (!found) return fallback;
  if (found.value !== undefined && Number.isFinite(found.value)) return found.value;
  if (found.displayValue !== undefined) {
    const parsed = Number.parseFloat(found.displayValue);
    if (Number.isFinite(parsed)) return parsed;
  }
  return fallback;
}

function readDisplayStat(
  stats: ReadonlyArray<{ name: string; value?: number; displayValue?: string }>,
  name: string,
  fallback: string = '0'
): string {
  const found = stats.find((s) => s.name === name);
  if (!found) return fallback;
  if (found.displayValue !== undefined && found.displayValue.trim().length > 0) {
    return found.displayValue.trim();
  }
  if (found.value !== undefined && Number.isFinite(found.value)) {
    return found.value > 0 ? `+${found.value}` : String(found.value);
  }
  return fallback;
}

export function parseEplStandings(raw: unknown): EplStandingsResult {
  const parsed = espnSoccerStandingsSchema.parse(raw);
  const group = parsed.children[0];
  const entries = group?.standings?.entries ?? [];

  const rows: EplStandingRow[] = entries.map((entry, idx) => {
    const stats = entry.stats;
    const rank = readNumStat(stats, 'rank', idx + 1);
    const played = readNumStat(stats, 'gamesPlayed', 0);
    const wins = readNumStat(stats, 'wins', 0);
    const draws = readNumStat(stats, 'ties', 0);
    const losses = readNumStat(stats, 'losses', 0);
    const points = readNumStat(stats, 'points', 0);
    const goalDiff = readDisplayStat(stats, 'pointDifferential', '0');

    return {
      rank,
      teamAbbrev:
        entry.team.abbreviation?.trim() || entry.team.displayName.slice(0, 3).toUpperCase(),
      teamName: entry.team.displayName,
      played,
      wins,
      draws,
      losses,
      goalDiff,
      points,
    };
  });

  rows.sort((a, b) => a.rank - b.rank || b.points - a.points);

  return {
    leagueName: group?.name ?? parsed.name ?? 'English Premier League',
    seasonLabel: group?.standings?.seasonDisplayName ?? 'Premier League Table',
    rows,
  };
}

export async function fetchEplStandings(
  fetcher: JsonFetcher = fetchJson
): Promise<EplStandingsResult> {
  const raw = await fetcher(EPL_STANDINGS_URL);
  return parseEplStandings(raw);
}
