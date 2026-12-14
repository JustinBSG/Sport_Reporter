import type Database from 'better-sqlite3';
import { AttachmentBuilder, MessageFlags, SlashCommandBuilder } from 'discord.js';
import type { AppLogger } from '../../core/logger.js';
import { exportConfigJson, importConfigJson } from '../../db/backup.js';
import type { SettingsRepository } from '../../db/repositories.js';
import type { SubscriptionRepository } from '../../db/subscriptions.js';

const MAX_IMPORT_BYTES = 1_048_576;

export const configCommandData = new SlashCommandBuilder()
  .setName('config')
  .setDescription('Export or restore Sport Reporter subscriptions and channel settings')
  .addSubcommand((sub) =>
    sub
      .setName('export')
      .setDescription('Download a JSON snapshot of teams and channel routing')
  )
  .addSubcommand((sub) =>
    sub
      .setName('import')
      .setDescription('Restore teams and channel routing from an exported JSON snapshot')
      .addAttachmentOption((opt) =>
        opt
          .setName('file')
          .setDescription('Exported sport_reporter_config_*.json file')
          .setRequired(true)
      )
  );

export interface ConfigAttachment {
  name: string;
  url: string;
  size: number;
}

export interface ConfigCommandInteraction {
  guildId: string | null;
  user: {
    id: string;
    username: string;
  };
  member?: {
    displayName?: string;
  } | null;
  options: {
    getSubcommand(): string;
    getAttachment(name: string, required?: boolean): ConfigAttachment | null;
  };
  reply(options: {
    content?: string;
    files?: AttachmentBuilder[];
    flags?: MessageFlags.Ephemeral;
  }): Promise<unknown>;
}

export interface ConfigCommandDeps {
  db: Database.Database;
  settingsRepo: SettingsRepository;
  subRepo: SubscriptionRepository;
  logger: AppLogger;
  fetchText?: (url: string) => Promise<string>;
  nowProvider?: () => Date;
}

function getActorDisplayName(interaction: ConfigCommandInteraction): string {
  const displayName = interaction.member?.displayName?.trim();
  return displayName && displayName.length > 0 ? displayName : interaction.user.username;
}

async function defaultFetchText(url: string): Promise<string> {
  const response = await fetch(url, {
    signal: AbortSignal.timeout(10_000),
  });
  if (!response.ok) {
    throw new Error(`HTTP ${response.status} downloading attachment`);
  }
  return response.text();
}

export async function handleConfigCommand(
  interaction: ConfigCommandInteraction,
  deps: ConfigCommandDeps
): Promise<void> {
  if (!interaction.guildId) {
    await interaction.reply({
      content: 'This command can only be used inside a Discord server.',
      flags: MessageFlags.Ephemeral,
    });
    return;
  }

  const guildId = interaction.guildId;
  const subcommand = interaction.options.getSubcommand();
  const actorName = getActorDisplayName(interaction);
  const now = (deps.nowProvider ?? (() => new Date()))();

  if (subcommand === 'export') {
    const jsonText = exportConfigJson(deps.settingsRepo, deps.subRepo, guildId, now);
    const routesCount = deps.settingsRepo.getLeagueChannelRoutes(guildId).length;
    const subsCount = deps.subRepo.listSubscriptions(guildId).length;
    const fileName = `sport_reporter_config_${now.toISOString().slice(0, 10)}.json`;
    const attachment = new AttachmentBuilder(Buffer.from(jsonText, 'utf8'), { name: fileName });

    deps.logger.info(
      { guildId, actor: actorName, routesCount, subsCount },
      'Exported configuration JSON snapshot'
    );

    await interaction.reply({
      content: `Exported **${subsCount}** team subscription(s) and **${routesCount}** league channel route(s). Save this file somewhere safe to restore later with \`/config import\`.`,
      files: [attachment],
      flags: MessageFlags.Ephemeral,
    });
    return;
  }

  if (subcommand === 'import') {
    const attachment = interaction.options.getAttachment('file', true);
    if (!attachment) {
      await interaction.reply({
        content: 'Please attach a valid `.json` configuration export file.',
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    if (attachment.size > MAX_IMPORT_BYTES) {
      await interaction.reply({
        content: 'Configuration file is too large (maximum allowed size is 1 MB).',
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    let rawText: string;
    try {
      rawText = await (deps.fetchText ?? defaultFetchText)(attachment.url);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      await interaction.reply({
        content: `Could not download the uploaded configuration file: ${msg}`,
        flags: MessageFlags.Ephemeral,
      });
      return;
    }

    try {
      const summary = importConfigJson(
        deps.db,
        deps.settingsRepo,
        deps.subRepo,
        guildId,
        rawText,
        { id: interaction.user.id, name: actorName }
      );

      deps.logger.info(
        { guildId, actor: actorName, ...summary },
        'Imported configuration JSON snapshot'
      );

      await interaction.reply({
        content: `**${actorName}** restored Sport Reporter configuration from \`${attachment.name}\`: **${summary.restoredSubscriptions}** team(s) and **${summary.restoredRoutes}** league channel route(s).`,
      });
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      deps.logger.warn({ guildId, actor: actorName, err: msg }, 'Rejected invalid config import');
      await interaction.reply({
        content: `Could not import \`${attachment.name}\`: invalid configuration schema (${msg.slice(0, 180)}). Your existing settings were not changed.`,
        flags: MessageFlags.Ephemeral,
      });
    }
    return;
  }

  await interaction.reply({
    content: `Unknown subcommand: ${subcommand}`,
    flags: MessageFlags.Ephemeral,
  });
}
