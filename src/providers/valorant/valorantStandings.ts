import { z } from 'zod';
import { fetchJson, type JsonFetcher } from '../http.js';

const RIOT_VAL_API_BASE = 'https://esports-api.service.valorantesports.com/persisted/val';

export type ValorantStandingsLeagueSlug =
  | 'vct_americas'
  | 'vct_emea'
  | 'vct_pacific'
  | 'vct_china'
  | 'vct_masters'
  | 'champions';

export const VALORANT_STANDINGS_LEAGUE_LABELS: Record<ValorantStandingsLeagueSlug, string> = {
  vct_pacific: 'VCT Pacific',
  vct_americas: 'VCT Americas',
  vct_emea: 'VCT EMEA',
  vct_china: 'VCT CN',
  vct_masters: 'Masters',
  champions: 'Champions',
};

export interface ValorantStandingRow {
  rank: number;
  teamId: string;
  teamCode: string;
  teamName: string;
  points: number;
}

export interface ValorantStandingsResult {
  leagueSlug: ValorantStandingsLeagueSlug;
  leagueName: string;
  tournamentName: string;
  rows: ValorantStandingRow[];
}

const leaguesForStandingsSchema = z.object({
  data: z.object({
    leagues: z
      .array(
        z.object({
          id: z.string(),
          slug: z.string(),
          name: z.string(),
          tournaments: z
            .array(
              z.object({
                id: z.string(),
              })
            )
            .default([]),
        })
      )
      .default([]),
  }),
});

const standingsResponseSchema = z.object({
  data: z.object({
    standings: z
      .array(
        z.object({
          id: z.string().optional(),
          name: z.string().optional(),
          scores: z
            .array(
              z.object({
                position: z.number(),
                points: z.number().optional(),
                team: z.object({
                  id: z.string(),
                  code: z.string().optional(),
                  name: z.string(),
                }),
              })
            )
            .default([]),
        })
      )
      .default([]),
  }),
});

export interface FetchValorantStandingsOptions {
  apiKey?: string;
  fetcher?: JsonFetcher;
}

export async function fetchValorantStandings(
  leagueSlug: ValorantStandingsLeagueSlug,
  options: FetchValorantStandingsOptions = {}
): Promise<ValorantStandingsResult> {
  const apiKey = options.apiKey ?? '0TvQnueqKa5mxJntVWt0w4LpLfEkrV1Ta8rQBb9Z';
  const fetcher = options.fetcher ?? fetchJson;
  const headers = { 'x-api-key': apiKey };

  const rawLeagues = await fetcher(`${RIOT_VAL_API_BASE}/getLeaguesForStandings?hl=en-US&sport=val`, {
    headers,
  });
  const parsedLeagues = leaguesForStandingsSchema.parse(rawLeagues);
  const league = parsedLeagues.data.leagues.find((l) => l.slug === leagueSlug);
  const leagueName = league?.name ?? VALORANT_STANDINGS_LEAGUE_LABELS[leagueSlug];

  if (!league || league.tournaments.length === 0) {
    return {
      leagueSlug,
      leagueName,
      tournamentName: leagueName,
      rows: [],
    };
  }

  // Upcoming tournaments (e.g. 2027 Kickoff) often appear first with only TBD rows (id="0").
  // Walk newest-first and select the first tournament with at least 4 real teams.
  for (const tournament of league.tournaments.slice(0, 12)) {
    const rawStandings = await fetcher(
      `${RIOT_VAL_API_BASE}/getStandings?hl=en-US&sport=val&tournamentId=${encodeURIComponent(tournament.id)}`,
      { headers }
    );
    const parsed = standingsResponseSchema.parse(rawStandings);
    const stage = parsed.data.standings[0];
    if (!stage) continue;

    const realScores = stage.scores.filter(
      (s) => s.team.id !== '0' && (s.team.code ?? '').trim().toUpperCase() !== 'TBD'
    );
    if (realScores.length < 4) continue;

    const rows: ValorantStandingRow[] = realScores
      .map((s) => ({
        rank: s.position,
        teamId: s.team.id,
        teamCode: (s.team.code ?? s.team.name.slice(0, 4)).toUpperCase(),
        teamName: s.team.name,
        points: s.points ?? 0,
      }))
      .sort((a, b) => a.rank - b.rank || b.points - a.points);

    return {
      leagueSlug,
      leagueName,
      tournamentName: stage.name?.trim() || leagueName,
      rows,
    };
  }

  return {
    leagueSlug,
    leagueName,
    tournamentName: leagueName,
    rows: [],
  };
}
