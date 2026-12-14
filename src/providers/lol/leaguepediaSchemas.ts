import { z } from 'zod';

const stringOrNumber = z.union([z.string(), z.number()]);

export const leaguepediaApiErrorSchema = z.object({
  code: z.string(),
  info: z.string(),
});

export const leaguepediaMatchRowSchema = z.object({
  Team1: z.string().nullable().optional(),
  Team2: z.string().nullable().optional(),
  'DateTime UTC': z.string().nullable().optional(),
  Team1Score: stringOrNumber.nullable().optional(),
  Team2Score: stringOrNumber.nullable().optional(),
  Winner: stringOrNumber.nullable().optional(),
  BestOf: stringOrNumber.nullable().optional(),
  ShownName: z.string().nullable().optional(),
  Tab: z.string().nullable().optional(),
  OverviewPage: z.string().nullable().optional(),
});

export const leaguepediaMatchCargoResponseSchema = z.object({
  error: leaguepediaApiErrorSchema.optional(),
  cargoquery: z
    .array(
      z.object({
        title: leaguepediaMatchRowSchema,
      })
    )
    .default([]),
});

export const leaguepediaRosterRowSchema = z.object({
  Team: z.string().nullable().optional(),
  OverviewPage: z.string().nullable().optional(),
  RosterLinks: z.string().nullable().optional(),
  Roles: z.string().nullable().optional(),
});

export const leaguepediaRosterCargoResponseSchema = z.object({
  error: leaguepediaApiErrorSchema.optional(),
  cargoquery: z
    .array(
      z.object({
        title: leaguepediaRosterRowSchema,
      })
    )
    .default([]),
});

export const mediaWikiLoginTokenResponseSchema = z.object({
  error: leaguepediaApiErrorSchema.optional(),
  query: z
    .object({
      tokens: z
        .object({
          logintoken: z.string().optional(),
        })
        .optional(),
    })
    .optional(),
});

export const mediaWikiLoginResultResponseSchema = z.object({
  error: leaguepediaApiErrorSchema.optional(),
  login: z
    .object({
      result: z.string(),
      reason: z.string().optional(),
    })
    .optional(),
});

export type LeaguepediaMatchRow = z.infer<typeof leaguepediaMatchRowSchema>;
export type LeaguepediaRosterRow = z.infer<typeof leaguepediaRosterRowSchema>;
