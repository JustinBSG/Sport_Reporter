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

function toNum(stat: { value?: number; displayValue?: string }): number | undefined {
  if (stat.value !== undefined && Number.isFinite(stat.value)) return stat.value;
  if (stat.displayValue !== undefined) {
    const parsed = Number.parseFloat(stat.displayValue);
    if (Number.isFinite(parsed)) return parsed;
  }
  return undefined;
}

function toDisplay(stat: { value?: number; displayValue?: string }): string | undefined {
  if (stat.displayValue !== undefined && stat.displayValue.trim().length > 0) {
    return stat.displayValue.trim();
  }
  if (stat.value !== undefined && Number.isFinite(stat.value)) {
    return stat.value > 0 ? `+${stat.value}` : String(stat.value);
  }
  return undefined;
}

export function parseEplStandings(raw: unknown): EplStandingsResult {
  const parsed = espnSoccerStandingsSchema.parse(raw);
  const group = parsed.children[0];
  const entries = group?.standings?.entries ?? [];

  const rows: EplStandingRow[] = entries.map((entry, idx) => {
    let rank = idx + 1;
    let played = 0;
    let wins = 0;
    let draws = 0;
    let losses = 0;
    let points = 0;
    let goalDiff = '0';

    for (const s of entry.stats) {
      switch (s.name) {
        case 'rank':
          rank = toNum(s) ?? rank;
          break;
        case 'gamesPlayed':
          played = toNum(s) ?? played;
          break;
        case 'wins':
          wins = toNum(s) ?? wins;
          break;
        case 'ties':
          draws = toNum(s) ?? draws;
          break;
        case 'losses':
          losses = toNum(s) ?? losses;
          break;
        case 'points':
          points = toNum(s) ?? points;
          break;
        case 'pointDifferential':
          goalDiff = toDisplay(s) ?? goalDiff;
          break;
        default:
          break;
      }
    }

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
