import { z } from 'zod';
import { DEFAULT_LOL_ESPORTS_API_KEY } from '../../config/env.js';
import { fetchJson, type JsonFetcher } from '../http.js';

const RIOT_ESPORTS_BASE_URL = 'https://esports-api.lolesports.com/persisted/gw';

export const LOL_STANDINGS_LEAGUES = ['lck', 'lpl', 'lec', 'lcs'] as const;
export type LolStandingsLeagueSlug = (typeof LOL_STANDINGS_LEAGUES)[number];

const riotStandingsSchema = z.object({
  data: z.object({
    standings: z
      .array(
        z.object({
          stages: z
            .array(
              z.object({
                sections: z
                  .array(
                    z.object({
                      rankings: z
                        .array(
                          z.object({
                            ordinal: z.number(),
                            teams: z.array(
                              z.object({
                                slug: z.string().optional(),
                                name: z.string(),
                                code: z.string(),
                                record: z
                                  .object({
                                    wins: z.number(),
                                    losses: z.number(),
                                  })
                                  .nullable()
                                  .optional(),
                              })
                            ),
                          })
                        )
                        .default([]),
                    })
                  )
                  .default([]),
              })
            )
            .default([]),
        })
      )
      .default([]),
  }),
});

export interface LolStandingRow {
  rank: number;
  teamCode: string;
  teamName: string;
  wins: number;
  losses: number;
  winPct: string;
}

export interface LolStandingsResult {
  leagueSlug: string;
  leagueName: string;
  tournamentSlug: string;
  rows: LolStandingRow[];
}

export function formatWinPct(wins: number, losses: number): string {
  const total = wins + losses;
  if (total <= 0) return '.000';
  if (wins >= total) return '1.000';
  return (wins / total).toFixed(3).replace(/^0/, '');
}

export function parseLolStandings(
  leagueSlug: string,
  leagueName: string,
  tournamentSlug: string,
  raw: unknown
): LolStandingsResult {
  const parsed = riotStandingsSchema.parse(raw);
  const rows: LolStandingRow[] = [];

  const stages = parsed.data.standings[0]?.stages ?? [];
  const mainSection = stages[0]?.sections?.[0];

  for (const ranking of mainSection?.rankings ?? []) {
    for (const team of ranking.teams) {
      const wins = team.record?.wins ?? 0;
      const losses = team.record?.losses ?? 0;
      rows.push({
        rank: ranking.ordinal,
        teamCode: team.code,
        teamName: team.name,
        wins,
        losses,
        winPct: formatWinPct(wins, losses),
      });
    }
  }

  rows.sort((a, b) => a.rank - b.rank || b.wins - a.wins);

  return {
    leagueSlug,
    leagueName,
    tournamentSlug,
    rows,
  };
}

export async function fetchLolStandings(
  leagueSlug: LolStandingsLeagueSlug,
  options: { apiKey?: string; fetcher?: JsonFetcher } = {}
): Promise<LolStandingsResult> {
  const fetcher = options.fetcher ?? fetchJson;
  const headers = { 'x-api-key': options.apiKey ?? DEFAULT_LOL_ESPORTS_API_KEY };

  const leaguesRaw = (await fetcher(`${RIOT_ESPORTS_BASE_URL}/getLeagues?hl=en-US`, {
    headers,
  })) as {
    data?: { leagues?: Array<{ id: string; slug: string; name: string }> };
  };
  const league = leaguesRaw.data?.leagues?.find((l) => l.slug === leagueSlug);
  if (!league) {
    return {
      leagueSlug,
      leagueName: leagueSlug.toUpperCase(),
      tournamentSlug: 'unknown',
      rows: [],
    };
  }

  const tournRaw = (await fetcher(
    `${RIOT_ESPORTS_BASE_URL}/getTournamentsForLeague?hl=en-US&leagueId=${encodeURIComponent(league.id)}`,
    { headers }
  )) as {
    data?: {
      leagues?: Array<{ tournaments?: Array<{ id: string; slug: string }> }>;
    };
  };
  const tournaments = tournRaw.data?.leagues?.[0]?.tournaments ?? [];

  for (const tourn of tournaments.slice(0, 4)) {
    const standingsRaw = await fetcher(
      `${RIOT_ESPORTS_BASE_URL}/getStandings?hl=en-US&tournamentId=${encodeURIComponent(tourn.id)}`,
      { headers }
    );
    const result = parseLolStandings(league.slug, league.name, tourn.slug, standingsRaw);
    if (result.rows.length > 0) {
      return result;
    }
  }

  return {
    leagueSlug: league.slug,
    leagueName: league.name,
    tournamentSlug: tournaments[0]?.slug ?? 'none',
    rows: [],
  };
}
