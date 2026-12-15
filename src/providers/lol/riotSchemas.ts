import { z } from 'zod';

export const riotLeaguesResponseSchema = z.object({
  data: z.object({
    leagues: z
      .array(
        z.object({
          id: z.string().min(1),
          slug: z.string().min(1),
          name: z.string().min(1),
        })
      )
      .default([]),
  }),
});

const riotTeamResultSchema = z
  .object({
    outcome: z.string().nullable().optional(),
    gameWins: z.number().int().nonnegative().optional(),
  })
  .nullable()
  .optional();

const riotScheduleTeamSchema = z.object({
  name: z.string(),
  code: z.string().optional().default(''),
  result: riotTeamResultSchema,
});

const riotScheduleEventSchema = z.object({
  startTime: z.string(),
  state: z.enum(['unstarted', 'inProgress', 'completed']),
  type: z.string(),
  blockName: z.string().optional().nullable(),
  league: z
    .object({
      name: z.string(),
      slug: z.string(),
    })
    .optional(),
  match: z
    .object({
      id: z.string().min(1),
      strategy: z
        .object({
          type: z.string().optional(),
          count: z.number().int().positive().optional(),
        })
        .optional(),
      teams: z.array(riotScheduleTeamSchema),
    })
    .optional()
    .nullable(),
});

export const riotScheduleResponseSchema = z.object({
  data: z.object({
    schedule: z.object({
      events: z.array(riotScheduleEventSchema).default([]),
    }),
  }),
});

const riotPlayerSchema = z.object({
  summonerName: z.string(),
  role: z.string().optional().nullable(),
});

export const riotTeamsResponseSchema = z.object({
  data: z.object({
    teams: z
      .array(
        z.object({
          id: z.string(),
          slug: z.string(),
          code: z.string(),
          name: z.string(),
          players: z.array(riotPlayerSchema).default([]),
        })
      )
      .default([]),
  }),
});

export type RiotLeague = z.infer<typeof riotLeaguesResponseSchema>['data']['leagues'][number];
export type RiotScheduleEvent = z.infer<typeof riotScheduleEventSchema>;
