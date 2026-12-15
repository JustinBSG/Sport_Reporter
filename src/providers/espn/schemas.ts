import { z } from 'zod';

const espnCompetitorSchema = z.object({
  homeAway: z.enum(['home', 'away']),
  winner: z.boolean().optional(),
  score: z.union([z.string(), z.number()]).optional(),
  team: z.object({
    id: z.union([z.string(), z.number()]).transform((v) => String(v)),
    displayName: z.string(),
    abbreviation: z.string().optional(),
  }),
});

const espnStatusTypeSchema = z.object({
  name: z.string(),
  state: z.enum(['pre', 'in', 'post']),
  completed: z.boolean().optional(),
});

const espnNoteSchema = z.object({
  headline: z.string().optional(),
});

const espnEventStatusSchema = z.object({
  period: z.number().int().nonnegative().optional(),
  displayClock: z.string().optional(),
  type: espnStatusTypeSchema,
});

const espnEventSchema = z.object({
  id: z.union([z.string(), z.number()]).transform((v) => String(v)),
  date: z.string(),
  name: z.string().optional(),
  status: espnEventStatusSchema,
  competitions: z
    .array(
      z.object({
        competitors: z.array(espnCompetitorSchema).min(2),
        notes: z.array(espnNoteSchema).optional(),
        status: espnEventStatusSchema.optional(),
      })
    )
    .min(1),
});

export const espnScoreboardSchema = z.object({
  leagues: z
    .array(
      z.object({
        name: z.string().optional(),
        abbreviation: z.string().optional(),
      })
    )
    .optional(),
  events: z.array(espnEventSchema).default([]),
});

const espnBoxscoreAthleteSchema = z.object({
  starter: z.boolean().optional(),
  athlete: z.object({
    displayName: z.string(),
    position: z
      .object({
        abbreviation: z.string().optional(),
      })
      .optional(),
  }),
});

const espnBoxscoreTeamPlayersSchema = z.object({
  team: z.object({
    id: z.union([z.string(), z.number()]).transform((v) => String(v)),
    displayName: z.string(),
  }),
  statistics: z
    .array(
      z.object({
        athletes: z.array(espnBoxscoreAthleteSchema).default([]),
      })
    )
    .default([]),
});

const espnSoccerRosterEntrySchema = z.object({
  starter: z.boolean().optional(),
  athlete: z.object({
    displayName: z.string(),
  }),
  position: z
    .object({
      abbreviation: z.string().optional(),
    })
    .optional(),
});

const espnSoccerTeamRosterSchema = z.object({
  homeAway: z.enum(['home', 'away']).optional(),
  team: z.object({
    id: z.union([z.string(), z.number()]).transform((v) => String(v)),
    displayName: z.string(),
  }),
  formation: z.string().optional(),
  roster: z.array(espnSoccerRosterEntrySchema).optional(),
});

export const espnSummarySchema = z.object({
  boxscore: z
    .object({
      players: z.array(espnBoxscoreTeamPlayersSchema).optional(),
    })
    .optional(),
  rosters: z.array(espnSoccerTeamRosterSchema).optional(),
});

export type EspnScoreboard = z.infer<typeof espnScoreboardSchema>;
export type EspnEvent = z.infer<typeof espnEventSchema>;
export type EspnSummary = z.infer<typeof espnSummarySchema>;
