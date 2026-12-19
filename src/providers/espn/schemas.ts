import { z } from 'zod';

// Reuse immutable field validators across scoreboards, rosters and game summaries.
export const optionalText = z.string().optional();
export const optionalFlag = z.boolean().optional();
export const optionalNumber = z.number().optional();
export const optionalValue = z.union([z.string(), z.number()]).optional();
export const stringValue = z.union([z.string(), z.number()]).transform(String);

const espnCompetitorSchema = z.object({
  homeAway: z.enum(['home', 'away']),
  winner: optionalFlag,
  score: optionalValue,
  team: z.object({
    id: stringValue,
    displayName: z.string(),
    abbreviation: optionalText,
  }),
});

const espnStatusTypeSchema = z.object({
  name: z.string(),
  state: z.enum(['pre', 'in', 'post']),
  completed: optionalFlag,
});

const espnNoteSchema = z.object({
  headline: optionalText,
});

const espnEventStatusSchema = z.object({
  period: z.number().int().nonnegative().optional(),
  displayClock: optionalText,
  type: espnStatusTypeSchema,
});

const espnEventSchema = z.object({
  id: stringValue,
  date: z.string(),
  name: optionalText,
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
        name: optionalText,
        abbreviation: optionalText,
      })
    )
    .optional(),
  events: z.array(espnEventSchema).default([]),
});

const espnBoxscoreAthleteSchema = z.object({
  starter: optionalFlag,
  athlete: z.object({
    displayName: z.string(),
    position: z
      .object({
        abbreviation: optionalText,
      })
      .optional(),
  }),
});

const espnBoxscoreTeamPlayersSchema = z.object({
  team: z.object({
    id: stringValue,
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
  starter: optionalFlag,
  athlete: z.object({
    displayName: z.string(),
  }),
  position: z
    .object({
      abbreviation: optionalText,
    })
    .optional(),
});

const espnSoccerTeamRosterSchema = z.object({
  homeAway: z.enum(['home', 'away']).optional(),
  team: z.object({
    id: stringValue,
    displayName: z.string(),
  }),
  formation: optionalText,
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
