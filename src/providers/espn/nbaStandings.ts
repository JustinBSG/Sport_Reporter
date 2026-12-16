import { z } from 'zod';
import { fetchJson, type JsonFetcher } from '../http.js';

const NBA_STANDINGS_URL = 'https://site.api.espn.com/apis/v2/sports/basketball/nba/standings';

const standingStatSchema = z.object({
  name: z.string(),
  value: z.number().optional(),
  displayValue: z.string().optional(),
});

const standingsEntrySchema = z.object({
  team: z.object({
    id: z.union([z.string(), z.number()]),
    displayName: z.string(),
    abbreviation: z.string(),
  }),
  stats: z.array(standingStatSchema).default([]),
});

const standingsResponseSchema = z.object({
  children: z
    .array(
      z.object({
        name: z.string(),
        standings: z.object({
          entries: z.array(standingsEntrySchema).default([]),
        }),
      })
    )
    .default([]),
});

export interface NbaStandingRow {
  seed: number;
  teamId: string;
  teamName: string;
  abbreviation: string;
  wins: number;
  losses: number;
  winPct: string;
  gamesBehind: string;
  streak: string;
  lastTen: string;
  differential: string;
}

export interface NbaStandingsResult {
  east: NbaStandingRow[];
  west: NbaStandingRow[];
}

function parseEntry(rawEntry: z.infer<typeof standingsEntrySchema>): NbaStandingRow {
  const byName = new Map(rawEntry.stats.map((s) => [s.name, s]));
  const wins = Math.round(byName.get('wins')?.value ?? 0);
  const losses = Math.round(byName.get('losses')?.value ?? 0);
  const seed = Math.round(byName.get('playoffSeed')?.value ?? 99);

  return {
    seed,
    teamId: String(rawEntry.team.id),
    teamName: rawEntry.team.displayName,
    abbreviation: rawEntry.team.abbreviation,
    wins,
    losses,
    winPct: byName.get('winPercent')?.displayValue ?? '.000',
    gamesBehind: byName.get('gamesBehind')?.displayValue ?? '-',
    streak: byName.get('streak')?.displayValue ?? '-',
    lastTen: byName.get('Last Ten Games')?.displayValue ?? '-',
    differential: byName.get('differential')?.displayValue ?? '0.0',
  };
}

function sortConferenceRows(rows: NbaStandingRow[]): NbaStandingRow[] {
  return [...rows].sort((a, b) => {
    if (a.seed !== b.seed) {
      return a.seed - b.seed;
    }
    const pctDiff = Number.parseFloat(b.winPct) - Number.parseFloat(a.winPct);
    if (Number.isFinite(pctDiff) && pctDiff !== 0) {
      return pctDiff;
    }
    return b.wins - a.wins;
  });
}

export function parseNbaStandings(raw: unknown): NbaStandingsResult {
  const parsed = standingsResponseSchema.parse(raw);
  let east: NbaStandingRow[] = [];
  let west: NbaStandingRow[] = [];

  for (const child of parsed.children) {
    const lowerName = child.name.toLowerCase();
    const rows = sortConferenceRows(child.standings.entries.map(parseEntry));
    if (lowerName.includes('east')) {
      east = rows;
    } else if (lowerName.includes('west')) {
      west = rows;
    }
  }

  return { east, west };
}

export async function fetchNbaStandings(
  fetcher: JsonFetcher = fetchJson
): Promise<NbaStandingsResult> {
  const raw = await fetcher(NBA_STANDINGS_URL);
  return parseNbaStandings(raw);
}
