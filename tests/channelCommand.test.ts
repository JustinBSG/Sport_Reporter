import path from 'node:path';
import { ChannelType, MessageFlags, PermissionFlagsBits } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { initDatabase } from '../src/db/database.js';
import { SettingsRepository } from '../src/db/repositories.js';
import {
  handleChannelCommand,
  type ChannelCommandInteraction,
  type PermissionCheckChannel,
} from '../src/discord/commands/channel.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

function makeInteraction(opts: {
  subcommand: string;
  channel?: PermissionCheckChannel | null;
  league?: string | null;
  actorName?: string;
}) {
  const replies: Array<{ content?: string; embeds?: unknown[]; flags?: number }> = [];

  const interaction: ChannelCommandInteraction = {
    guildId: 'guild-1',
    guild: {
      members: {
        me: { id: 'bot-1' },
      },
    },
    user: {
      id: 'user-1',
      username: opts.actorName ?? 'Justin',
    },
    member: {
      displayName: opts.actorName ?? 'Justin',
    },
    options: {
      getSubcommand: () => opts.subcommand,
      getChannel: () => opts.channel ?? null,
      getString: () => opts.league ?? null,
    },
    reply: vi.fn(async (payload) => {
      replies.push(payload);
    }),
  };

  return { interaction, replies };
}

function makeTextChannel(
  id: string,
  name: string,
  grantedFlags: bigint[]
): PermissionCheckChannel {
  const flagSet = new Set(grantedFlags);
  return {
    id,
    name,
    type: ChannelType.GuildText,
    permissionsFor: () => ({
      has: (flag: bigint) => flagSet.has(flag),
    }),
  };
}

describe('/channel slash commands', () => {
  const fullPerms = [
    PermissionFlagsBits.ViewChannel,
    PermissionFlagsBits.SendMessages,
    PermissionFlagsBits.EmbedLinks,
  ];

  it('rejects /channel set when bot lacks required permissions and leaves DB unchanged', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    const restrictedChannel = makeTextChannel('chan-bad', 'locked', [
      PermissionFlagsBits.ViewChannel,
    ]);

    const { interaction, replies } = makeInteraction({
      subcommand: 'set',
      channel: restrictedChannel,
      league: null,
    });

    await handleChannelCommand(interaction, repo, createLogger('silent'));

    expect(replies).toHaveLength(1);
    expect(replies[0]?.flags).toBe(MessageFlags.Ephemeral);
    expect(replies[0]?.content).toContain('Send Messages');
    expect(replies[0]?.content).toContain('Embed Links');
    expect(repo.getServerSettings('guild-1')).toBeNull();
    db.close();
  });

  it('sets default channel and per-league override, shows routes, and resets override', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    const defaultChannel = makeTextChannel('chan-default', 'sport-reporter', fullPerms);
    const nbaChannel = makeTextChannel('chan-nba', 'nba-alerts', fullPerms);

    // 1. Set default channel
    const setDefault = makeInteraction({
      subcommand: 'set',
      channel: defaultChannel,
      league: null,
      actorName: 'Justin',
    });
    await handleChannelCommand(setDefault.interaction, repo, createLogger('silent'));
    expect(setDefault.replies[0]?.flags).toBeUndefined();
    expect(setDefault.replies[0]?.content).toContain('<#chan-default>');

    // 2. Set NBA override
    const setNba = makeInteraction({
      subcommand: 'set',
      channel: nbaChannel,
      league: 'nba',
      actorName: 'Alex',
    });
    await handleChannelCommand(setNba.interaction, repo, createLogger('silent'));
    expect(repo.resolveChannelForLeague('guild-1', 'nba')).toBe('chan-nba');
    expect(repo.resolveChannelForLeague('guild-1', 'epl')).toBe('chan-default');

    // 3. Show routes
    const show = makeInteraction({ subcommand: 'show' });
    await handleChannelCommand(show.interaction, repo, createLogger('silent'));
    expect(show.replies[0]?.embeds).toHaveLength(1);

    // 4. Reset NBA override
    const resetNba = makeInteraction({
      subcommand: 'reset',
      league: 'nba',
      actorName: 'Alex',
    });
    await handleChannelCommand(resetNba.interaction, repo, createLogger('silent'));
    expect(repo.resolveChannelForLeague('guild-1', 'nba')).toBe('chan-default');
    expect(resetNba.replies[0]?.content).toContain('reset **NBA**');

    // 5. Resetting again informs user ephemerally
    const resetAgain = makeInteraction({
      subcommand: 'reset',
      league: 'nba',
    });
    await handleChannelCommand(resetAgain.interaction, repo, createLogger('silent'));
    expect(resetAgain.replies[0]?.flags).toBe(MessageFlags.Ephemeral);

    // Audit log recorded all 3 mutations
    const audits = repo.listRecentAudit('guild-1');
    expect(audits).toHaveLength(3);
    db.close();
  });

  it('validates and sets health alert channel via /channel health without overwriting default channel', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    const defaultChannel = makeTextChannel('chan-default', 'sport-reporter', fullPerms);
    const restrictedChannel = makeTextChannel('chan-bad', 'locked', [
      PermissionFlagsBits.ViewChannel,
    ]);
    const healthChannel = makeTextChannel('chan-health', 'bot-health', fullPerms);

    const setDefault = makeInteraction({
      subcommand: 'set',
      channel: defaultChannel,
      actorName: 'Justin',
    });
    await handleChannelCommand(setDefault.interaction, repo, createLogger('silent'));

    const badHealth = makeInteraction({
      subcommand: 'health',
      channel: restrictedChannel,
      actorName: 'Justin',
    });
    await handleChannelCommand(badHealth.interaction, repo, createLogger('silent'));
    expect(badHealth.replies[0]?.flags).toBe(MessageFlags.Ephemeral);
    expect(repo.getServerSettings('guild-1')?.healthChannelId).toBeNull();

    const goodHealth = makeInteraction({
      subcommand: 'health',
      channel: healthChannel,
      actorName: 'Justin',
    });
    await handleChannelCommand(goodHealth.interaction, repo, createLogger('silent'));
    expect(goodHealth.replies[0]?.flags).toBeUndefined();
    expect(goodHealth.replies[0]?.content).toContain('<#chan-health>');

    const saved = repo.getServerSettings('guild-1');
    expect(saved?.defaultChannelId).toBe('chan-default');
    expect(saved?.healthChannelId).toBe('chan-health');

    const show = makeInteraction({ subcommand: 'show' });
    await handleChannelCommand(show.interaction, repo, createLogger('silent'));
    const embedJson = (show.replies[0]?.embeds?.[0] as { toJSON: () => { fields?: Array<{ name: string; value: string }> } }).toJSON();
    expect(embedJson.fields?.find((f) => f.name === 'Health Alert Channel')?.value).toContain(
      '<#chan-health>'
    );

    db.close();
  });
});
