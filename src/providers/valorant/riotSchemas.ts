import { z } from 'zod';

export const valorantRiotLeaguesResponseSchema = z.object({
  data: z.object({
    leagues: z
      .array(
        z.object({
          id: z.string(),
          slug: z.string(),
          name: z.string(),
          region: z.string().optional(),
        })
      )
      .default([]),
  }),
});

export const valorantRiotScheduleResponseSchema = z.object({
  data: z.object({
    schedule: z.object({
      events: z
        .array(
          z.object({
            startTime: z.string(),
            state: z.string(),
            type: z.string().optional(),
            blockName: z.string().optional(),
            league: z
              .object({
                name: z.string(),
                slug: z.string().optional(),
              })
              .optional(),
            tournament: z
              .object({
                split: z.object({ name: z.string().optional() }).optional(),
                season: z.object({ name: z.string().optional() }).optional(),
              })
              .optional(),
            match: z
              .object({
                id: z.string(),
                strategy: z.object({ count: z.number().optional() }).optional(),
                teams: z
                  .array(
                    z.object({
                      id: z.string().optional(),
                      name: z.string(),
                      code: z.string().optional(),
                      image: z.string().optional(),
                      result: z
                        .object({
                          outcome: z.string().nullable().optional(),
                          gameWins: z.number().optional(),
                        })
                        .nullable()
                        .optional(),
                    })
                  )
                  .default([]),
              })
              .optional(),
          })
        )
        .default([]),
    }),
  }),
});

export type ValorantRiotLeague = z.infer<
  typeof valorantRiotLeaguesResponseSchema
>['data']['leagues'][number];
export type ValorantRiotScheduleEvent = z.infer<
  typeof valorantRiotScheduleResponseSchema
>['data']['schedule']['events'][number];
