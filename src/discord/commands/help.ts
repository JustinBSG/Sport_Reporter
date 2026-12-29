import {
  ApplicationCommandOptionType,
  EmbedBuilder,
  MessageFlags,
  SlashCommandBuilder,
  type APIApplicationCommandBasicOption,
  type APIApplicationCommandOption,
  type RESTPostAPIChatInputApplicationCommandsJSONBody,
} from 'discord.js';
import { NEUTRAL_EMBED_COLOR } from '../onboarding.js';

export const helpCommandData = new SlashCommandBuilder()
  .setName('help')
  .setDescription('Show all available Sport Reporter slash commands');

export interface HelpCommandInteraction {
  reply(options: {
    embeds: EmbedBuilder[];
    flags?: MessageFlags.Ephemeral;
  }): Promise<unknown>;
}

function formatBasicOptions(
  options: readonly APIApplicationCommandBasicOption[] | undefined
): string {
  if (!options || options.length === 0) {
    return '';
  }

  let out = '';
  for (let i = 0; i < options.length; i += 1) {
    const opt = options[i]!;
    out += opt.required ? ` <${opt.name}>` : ` [${opt.name}]`;
  }
  return out;
}

function isBasicOption(opt: APIApplicationCommandOption): opt is APIApplicationCommandBasicOption {
  return (
    opt.type !== ApplicationCommandOptionType.Subcommand &&
    opt.type !== ApplicationCommandOptionType.SubcommandGroup
  );
}

export function buildHelpEmbed(
  commands: readonly RESTPostAPIChatInputApplicationCommandsJSONBody[]
): EmbedBuilder {
  const fields: Array<{ name: string; value: string }> = [];
  const generalLines: string[] = [];

  for (const cmd of commands) {
    const options = cmd.options ?? [];
    const subLines: string[] = [];

    for (const opt of options) {
      if (opt.type === ApplicationCommandOptionType.Subcommand) {
        const argSuffix = formatBasicOptions(opt.options);
        subLines.push(`• \`/${cmd.name} ${opt.name}${argSuffix}\` — ${opt.description}`);
      } else if (opt.type === ApplicationCommandOptionType.SubcommandGroup) {
        for (const nested of opt.options ?? []) {
          const argSuffix = formatBasicOptions(nested.options);
          subLines.push(
            `• \`/${cmd.name} ${opt.name} ${nested.name}${argSuffix}\` — ${nested.description}`
          );
        }
      }
    }

    if (subLines.length > 0) {
      fields.push({
        name: `/${cmd.name}`,
        value: subLines.join('\n').slice(0, 1024),
      });
    } else {
      let argSuffix = '';
      for (let i = 0; i < options.length; i += 1) {
        const opt = options[i]!;
        if (isBasicOption(opt)) {
          argSuffix += opt.required ? ` <${opt.name}>` : ` [${opt.name}]`;
        }
      }
      generalLines.push(`• \`/${cmd.name}${argSuffix}\` — ${cmd.description}`);
    }
  }

  if (generalLines.length > 0) {
    fields.push({
      name: 'General',
      value: generalLines.join('\n').slice(0, 1024),
    });
  }

  const embed = new EmbedBuilder()
    .setColor(NEUTRAL_EMBED_COLOR)
    .setTitle('Sport Reporter — Available Commands')
    .setDescription('Parameters in `<brackets>` are required; `[brackets]` are optional.');

  if (fields.length > 0) {
    embed.addFields(fields);
  } else {
    embed.setDescription('No slash commands registered yet.');
  }

  return embed;
}

export async function handleHelpCommand(
  interaction: HelpCommandInteraction,
  commands: readonly RESTPostAPIChatInputApplicationCommandsJSONBody[]
): Promise<void> {
  const embed = buildHelpEmbed(commands);
  await interaction.reply({
    embeds: [embed],
    flags: MessageFlags.Ephemeral,
  });
}
