import { MessageFlags, SlashCommandBuilder, type EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { channelCommandData } from '../src/discord/commands/channel.js';
import { configCommandData } from '../src/discord/commands/config.js';
import {
  buildHelpEmbed,
  handleHelpCommand,
  helpCommandData,
  type HelpCommandInteraction,
} from '../src/discord/commands/help.js';
import { statusCommandData } from '../src/discord/commands/status.js';
import { teamCommandData } from '../src/discord/commands/team.js';

describe('/help slash command', () => {
  const registeredCommands = [
    channelCommandData.toJSON(),
    teamCommandData.toJSON(),
    statusCommandData.toJSON(),
    configCommandData.toJSON(),
    helpCommandData.toJSON(),
  ];

  it('dynamically renders all registered commands, subcommands, and required vs optional parameters', () => {
    const embed = buildHelpEmbed(registeredCommands).toJSON();

    expect(embed.title).toBe('Sport Reporter — Available Commands');
    expect(embed.description).toContain('<brackets>');
    expect(embed.description).toContain('[brackets]');

    const fields = new Map((embed.fields ?? []).map((f) => [f.name, f.value]));

    const channelField = fields.get('/channel');
    expect(channelField).toContain('/channel set <channel> [league]');
    expect(channelField).toContain('/channel reset <league>');
    expect(channelField).toContain('/channel show');
    expect(channelField).toContain('/channel health <channel>');

    const teamField = fields.get('/team');
    expect(teamField).toContain('/team add <league> <team>');
    expect(teamField).toContain('/team remove <league> <team>');
    expect(teamField).toContain('/team list [league]');

    const configField = fields.get('/config');
    expect(configField).toContain('/config export');
    expect(configField).toContain('/config import <file>');

    const generalField = fields.get('General');
    expect(generalField).toContain('/bot-status');
    expect(generalField).toContain('/help');
  });

  it('automatically includes future commands added to the registered payload', () => {
    const futureCommand = new SlashCommandBuilder()
      .setName('standings')
      .setDescription('View league standings')
      .addStringOption((opt) => opt.setName('league').setDescription('League').setRequired(true))
      .toJSON();

    const embed = buildHelpEmbed([...registeredCommands, futureCommand]).toJSON();
    const generalField = (embed.fields ?? []).find((f) => f.name === 'General')?.value;

    expect(generalField).toContain('/standings <league>');
    expect(generalField).toContain('View league standings');
  });

  it('replies ephemerally with the generated help embed', async () => {
    const replies: Array<{ embeds: EmbedBuilder[]; flags?: number }> = [];
    const interaction: HelpCommandInteraction = {
      reply: vi.fn(async (payload) => {
        replies.push(payload);
      }),
    };

    await handleHelpCommand(interaction, registeredCommands);

    expect(replies).toHaveLength(1);
    expect(replies[0]?.flags).toBe(MessageFlags.Ephemeral);
    expect(replies[0]?.embeds).toHaveLength(1);
    expect(replies[0]?.embeds[0]?.toJSON().title).toBe('Sport Reporter — Available Commands');
  });
});
