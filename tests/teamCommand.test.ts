import path from 'node:path';
import { MessageFlags } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  buildRemoveCancelId,
  buildRemoveConfirmId,
  handleTeamAutocomplete,
  handleTeamButton,
  handleTeamCommand,
  type TeamAutocompleteInteraction,
  type TeamButtonInteraction,
  type TeamCommandInteraction,
} from '../src/discord/commands/team.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

async function setupRepos() {
  const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
  const settingsRepo = new SettingsRepository(db);
  const subRepo = new SubscriptionRepository(db);
  subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
  settingsRepo.setDefaultChannel('guild-1', 'chan-default', 'Justin');
  return { db, settingsRepo, subRepo };
}

function makeTeamInteraction(opts: {
  subcommand: string;
  league?: string | null;
  team?: string | null;
  userId?: string;
  actorName?: string;
}) {
  const replies: Array<{
    content?: string;
    embeds?: Array<{ toJSON(): { title?: string; description?: string; fields?: Array<{ name: string; value: string }> } }>;
    components?: unknown[];
    flags?: number;
  }> = [];

  const interaction: TeamCommandInteraction = {
    guildId: 'guild-1',
    user: {
      id: opts.userId ?? 'user-1',
      username: opts.actorName ?? 'Justin',
    },
    member: {
      displayName: opts.actorName ?? 'Justin',
    },
    options: {
      getSubcommand: () => opts.subcommand,
      getString: (name: string) => {
        if (name === 'league') return opts.league ?? null;
        if (name === 'team') return opts.team ?? null;
        return null;
      },
    },
    reply: vi.fn(async (payload) => {
      replies.push(payload);
    }),
  };

  return { interaction, replies };
}

function makeAutocompleteInteraction(opts: {
  subcommand: string;
  league: string | null;
  focused: string;
}) {
  const responded: Array<Array<{ name: string; value: string }>> = [];
  const interaction: TeamAutocompleteInteraction = {
    guildId: 'guild-1',
    options: {
      getSubcommand: () => opts.subcommand,
      getString: () => opts.league,
      getFocused: () => opts.focused,
    },
    respond: vi.fn(async (choices) => {
      responded.push(choices);
    }),
  };
  return { interaction, responded };
}

function makeButtonInteraction(opts: {
  customId: string;
  userId: string;
  actorName: string;
}) {
  const updates: Array<{ content: string; components: unknown[] }> = [];
  const replies: Array<{ content: string; flags?: number }> = [];
  const followUps: Array<{ content: string; flags?: number }> = [];

  const interaction: TeamButtonInteraction = {
    guildId: 'guild-1',
    customId: opts.customId,
    user: {
      id: opts.userId,
      username: opts.actorName,
    },
    member: {
      displayName: opts.actorName,
    },
    update: vi.fn(async (payload) => {
      updates.push(payload);
    }),
    reply: vi.fn(async (payload) => {
      replies.push(payload);
    }),
    followUp: vi.fn(async (payload) => {
      followUps.push(payload);
    }),
  };

  return { interaction, updates, replies, followUps };
}

describe('/team slash commands, autocomplete, and confirmation buttons', () => {
  it('autocompletes catalog teams for add and only subscribed teams for remove', async () => {
    const { db, subRepo } = await setupRepos();

    const addLakers = makeAutocompleteInteraction({
      subcommand: 'add',
      league: 'nba',
      focused: 'LAL',
    });
    await handleTeamAutocomplete(addLakers.interaction, subRepo);
    expect(addLakers.responded[0]?.[0]).toEqual({
      name: 'Los Angeles Lakers',
      value: '13',
    });

    const addUtd = makeAutocompleteInteraction({
      subcommand: 'add',
      league: 'epl',
      focused: 'Man Utd',
    });
    await handleTeamAutocomplete(addUtd.interaction, subRepo);
    expect(addUtd.responded[0]?.[0]).toEqual({
      name: 'Manchester United',
      value: '360',
    });

    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 't1',
      canonicalName: 'T1',
      addedById: 'user-1',
      addedByName: 'Justin',
    });

    const removeLol = makeAutocompleteInteraction({
      subcommand: 'remove',
      league: 'lol',
      focused: '',
    });
    await handleTeamAutocomplete(removeLol.interaction, subRepo);
    expect(removeLol.responded[0]).toEqual([{ name: 'T1', value: 't1' }]);

    db.close();
  });

  it('adds teams by alias or ID, rejects duplicates and unknowns, and lists routes', async () => {
    const { db, settingsRepo, subRepo } = await setupRepos();
    const logger = createLogger('silent');

    // Empty list first
    const emptyList = makeTeamInteraction({ subcommand: 'list' });
    await handleTeamCommand(emptyList.interaction, subRepo, settingsRepo, logger);
    expect(emptyList.replies[0]?.embeds?.[0]?.toJSON().description).toContain('No teams are followed yet');

    // Unknown team
    const unknownAdd = makeTeamInteraction({
      subcommand: 'add',
      league: 'nba',
      team: 'Nonexistent Team',
    });
    await handleTeamCommand(unknownAdd.interaction, subRepo, settingsRepo, logger);
    expect(unknownAdd.replies[0]?.flags).toBe(MessageFlags.Ephemeral);

    // Add by typed alias without clicking autocomplete
    const addLakers = makeTeamInteraction({
      subcommand: 'add',
      league: 'nba',
      team: 'LAL',
      userId: 'user-1',
      actorName: 'Justin',
    });
    await handleTeamCommand(addLakers.interaction, subRepo, settingsRepo, logger);
    expect(addLakers.replies[0]?.flags).toBeUndefined();
    expect(addLakers.replies[0]?.content).toContain('Los Angeles Lakers');

    // Duplicate add rejected ephemerally
    const dupLakers = makeTeamInteraction({
      subcommand: 'add',
      league: 'nba',
      team: '13',
      userId: 'user-2',
      actorName: 'Alex',
    });
    await handleTeamCommand(dupLakers.interaction, subRepo, settingsRepo, logger);
    expect(dupLakers.replies[0]?.flags).toBe(MessageFlags.Ephemeral);
    expect(dupLakers.replies[0]?.content).toContain('already followed');

    // Add T1 and route LoL to custom channel
    settingsRepo.setLeagueChannelRoute('guild-1', 'lol', 'chan-lol', 'Justin');
    const addT1 = makeTeamInteraction({
      subcommand: 'add',
      league: 'lol',
      team: 't1',
      userId: 'user-2',
      actorName: 'Alex',
    });
    await handleTeamCommand(addT1.interaction, subRepo, settingsRepo, logger);

    // List all teams
    const listAll = makeTeamInteraction({ subcommand: 'list' });
    await handleTeamCommand(listAll.interaction, subRepo, settingsRepo, logger);
    const embedJson = listAll.replies[0]?.embeds?.[0]?.toJSON();
    expect(embedJson?.fields).toHaveLength(2);
    expect(embedJson?.fields?.[0]?.value).toContain('<#chan-default>');
    expect(embedJson?.fields?.[1]?.value).toContain('<#chan-lol>');
    expect(embedJson?.fields?.[1]?.value).toContain('added by Alex');

    db.close();
  });

  it('removes own team immediately and guards cross-user removal with confirmation buttons', async () => {
    const { db, settingsRepo, subRepo } = await setupRepos();
    const logger = createLogger('silent');

    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'nba',
      externalTeamId: '13',
      canonicalName: 'Los Angeles Lakers',
      addedById: 'user-1',
      addedByName: 'Justin',
    });
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'epl',
      externalTeamId: '359',
      canonicalName: 'Arsenal',
      addedById: 'user-1',
      addedByName: 'Justin',
    });

    // Same user removes Lakers -> immediate removal
    const selfRemove = makeTeamInteraction({
      subcommand: 'remove',
      league: 'nba',
      team: '13',
      userId: 'user-1',
      actorName: 'Justin',
    });
    await handleTeamCommand(selfRemove.interaction, subRepo, settingsRepo, logger);
    expect(selfRemove.replies[0]?.flags).toBeUndefined();
    expect(selfRemove.replies[0]?.content).toContain('removed **Los Angeles Lakers**');
    expect(subRepo.getSubscription('guild-1', 'nba', '13')).toBeNull();

    // Different user tries to remove Arsenal -> confirmation prompt
    const crossRemove = makeTeamInteraction({
      subcommand: 'remove',
      league: 'epl',
      team: '359',
      userId: 'user-2',
      actorName: 'Alex',
    });
    await handleTeamCommand(crossRemove.interaction, subRepo, settingsRepo, logger);
    expect(crossRemove.replies[0]?.flags).toBe(MessageFlags.Ephemeral);
    expect(crossRemove.replies[0]?.components).toHaveLength(1);
    expect(subRepo.getSubscription('guild-1', 'epl', '359')).not.toBeNull();

    // Wrong user clicks confirm -> rejected
    const wrongClick = makeButtonInteraction({
      customId: buildRemoveConfirmId('epl', '359', 'user-2'),
      userId: 'user-3',
      actorName: 'Sam',
    });
    await handleTeamButton(wrongClick.interaction, subRepo, settingsRepo, logger);
    expect(wrongClick.replies[0]?.flags).toBe(MessageFlags.Ephemeral);
    expect(subRepo.getSubscription('guild-1', 'epl', '359')).not.toBeNull();

    // Cancel click keeps Arsenal
    const cancelClick = makeButtonInteraction({
      customId: buildRemoveCancelId('user-2'),
      userId: 'user-2',
      actorName: 'Alex',
    });
    await handleTeamButton(cancelClick.interaction, subRepo, settingsRepo, logger);
    expect(cancelClick.updates[0]?.content).toContain('Cancelled');
    expect(subRepo.getSubscription('guild-1', 'epl', '359')).not.toBeNull();

    // Confirm click removes Arsenal and posts public audit notice
    const confirmClick = makeButtonInteraction({
      customId: buildRemoveConfirmId('epl', '359', 'user-2'),
      userId: 'user-2',
      actorName: 'Alex',
    });
    await handleTeamButton(confirmClick.interaction, subRepo, settingsRepo, logger);
    expect(confirmClick.updates[0]?.content).toContain('Confirmed removal of **Arsenal**');
    expect(confirmClick.followUps[0]?.content).toContain('**Alex** removed **Arsenal**');
    expect(subRepo.getSubscription('guild-1', 'epl', '359')).toBeNull();

    const audits = settingsRepo.listRecentAudit('guild-1');
    expect(audits.filter((a) => a.action === 'team_remove')).toHaveLength(2);
    db.close();
  });
});
