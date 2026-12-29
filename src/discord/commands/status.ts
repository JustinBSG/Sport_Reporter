import { EmbedBuilder, MessageFlags, SlashCommandBuilder } from 'discord.js';
import type { PollingMode } from '../../core/scheduler.js';
import type { HealthRepository } from '../../db/health.js';
import type { MatchRepository } from '../../db/matches.js';
import type { SettingsRepository } from '../../db/repositories.js';
import type { SubscriptionRepository } from '../../db/subscriptions.js';
import {
  LEAGUE_CODES,
  LEAGUE_LABELS,
  type LeagueCode,
  type ProviderHealthRecord,
} from '../../domain/types.js';
import { NEUTRAL_EMBED_COLOR } from '../onboarding.js';

export const DEFAULT_PROVIDER_NAMES = ['espn-nba', 'espn-epl', 'lol-hybrid', 'valorant-hybrid', 'cs2-hybrid'] as const;

export const statusCommandData = new SlashCommandBuilder()
  .setName('bot-status')
  .setDescription('Show Sport Reporter uptime, feed health, subscriptions, and upcoming matches');

export interface StatusCommandInteraction {
  guildId: string | null;
  reply(options: {
    content?: string;
    embeds?: EmbedBuilder[];
    flags?: MessageFlags.Ephemeral;
  }): Promise<unknown>;
}

export interface StatusCommandDeps {
  settingsRepo: SettingsRepository;
  subRepo: SubscriptionRepository;
  healthRepo: HealthRepository;
  matchRepo: MatchRepository;
  startedAtMs: number;
  providerNames?: readonly string[];
  getPollingMode?: () => PollingMode;
  nowProvider?: () => Date;
}

export function formatUptime(elapsedMs: number): string {
  const totalSeconds = Math.max(0, Math.floor(elapsedMs / 1000));
  const days = Math.floor(totalSeconds / 86400);
  const hours = Math.floor((totalSeconds % 86400) / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;

  const parts: string[] = [];
  if (days > 0) parts.push(`${days}d`);
  if (hours > 0 || parts.length > 0) parts.push(`${hours}h`);
  if (minutes > 0 || parts.length > 0) parts.push(`${minutes}m`);
  parts.push(`${seconds}s`);
  return parts.join(' ');
}

function toUnixSeconds(iso: string | null | undefined): number | null {
  if (!iso) {
    return null;
  }
  const ms = Date.parse(iso);
  return Number.isNaN(ms) ? null : Math.floor(ms / 1000);
}

function formatProviderLine(
  name: string,
  record: ProviderHealthRecord | undefined
): string {
  if (!record) {
    return `🟡 **${name}** — Waiting for first poll`;
  }

  if (record.consecutiveFailures > 0) {
    const httpPart = record.lastHttpStatus ? ` (HTTP ${record.lastHttpStatus})` : '';
    const errUnix = toUnixSeconds(record.lastErrorAt);
    const whenPart = errUnix ? ` <t:${errUnix}:R>` : '';
    const snippet = record.lastErrorSnippet
      ? ` — \`${record.lastErrorSnippet.slice(0, 120)}\``
      : '';
    return `🔴 **${name}** — ${record.consecutiveFailures} failure(s)${httpPart}${whenPart}${snippet}`;
  }

  const okUnix = toUnixSeconds(record.lastSuccessAt);
  if (okUnix) {
    return `🟢 **${name}** — Healthy (last poll <t:${okUnix}:R>)`;
  }
  return `🟡 **${name}** — Waiting for first poll`;
}

export async function handleStatusCommand(
  interaction: StatusCommandInteraction,
  deps: StatusCommandDeps
): Promise<void> {
  if (!interaction.guildId) {
    await interaction.reply({
      content: 'This command can only be used inside a Discord server.',
      flags: MessageFlags.Ephemeral,
    });
    return;
  }

  const guildId = interaction.guildId;
  const now = (deps.nowProvider ?? (() => new Date()))();
  const uptimeText = formatUptime(now.getTime() - deps.startedAtMs);

  const records = deps.healthRepo.listProviderHealth();
  const recordByName = new Map<string, ProviderHealthRecord>();
  const baseNames = deps.providerNames ?? DEFAULT_PROVIDER_NAMES;
  const seenNames = new Set<string>();
  for (let i = 0; i < records.length; i += 1) {
    const rec = records[i]!;
    recordByName.set(rec.providerName, rec);
  }
  const providerLines: string[] = [];
  for (let i = 0; i < baseNames.length; i += 1) {
    const name = baseNames[i]!;
    if (seenNames.has(name)) continue;
    seenNames.add(name);
    providerLines.push(formatProviderLine(name, recordByName.get(name)));
  }
  for (let i = 0; i < records.length; i += 1) {
    const name = records[i]!.providerName;
    if (seenNames.has(name)) continue;
    seenNames.add(name);
    providerLines.push(formatProviderLine(name, recordByName.get(name)));
  }

  const subscriptions = deps.subRepo.listSubscriptions(guildId);
  const countsByLeague: Record<LeagueCode, number> = { nba: 0, epl: 0, lol: 0, valorant: 0, cs2: 0 };
  for (let i = 0; i < subscriptions.length; i += 1) {
    countsByLeague[subscriptions[i]!.leagueCode] += 1;
  }
  let subSummary = '';
  for (let i = 0; i < LEAGUE_CODES.length; i += 1) {
    const code = LEAGUE_CODES[i]!;
    if (i > 0) subSummary += ' | ';
    subSummary += `${LEAGUE_LABELS[code]}: **${countsByLeague[code]}**`;
  }

  const settings = deps.settingsRepo.getServerSettings(guildId);
  const defaultChannelText = settings?.defaultChannelId
    ? `<#${settings.defaultChannelId}>`
    : 'Not configured';
  const healthChannelText = settings?.healthChannelId
    ? `<#${settings.healthChannelId}>`
    : 'Owner DM fallback / unset';

  const upcomingMatches = deps.matchRepo.listUpcomingTrackedMatchesForGuild(guildId, 5, now);
  const upcomingLines =
    upcomingMatches.length > 0
      ? upcomingMatches.map((match) => {
          const unix = toUnixSeconds(match.scheduledStartUtc);
          const timeText = unix ? `<t:${unix}:F> (<t:${unix}:R>)` : match.scheduledStartUtc;
          return `• **[${LEAGUE_LABELS[match.leagueCode]}] ${match.tournamentName}**: ${match.homeName} vs ${match.awayName} — ${timeText} \`${match.status}\``;
        })
      : ['No upcoming or active tracked matches in the current window.'];

  const pollingMode = deps.getPollingMode?.() ?? 'normal';
  const pollingLabel =
    pollingMode === 'fast-closing'
      ? "⚡ Fast-Closing / Live (25s — NBA Q4/OT, EPL 75'+, Live LoL/Valorant/CS2)"
      : 'Normal (2.5m)';

  const embed = new EmbedBuilder()
    .setColor(NEUTRAL_EMBED_COLOR)
    .setTitle('Sport Reporter — Bot Status')
    .addFields(
      { name: 'Uptime', value: uptimeText, inline: true },
      { name: 'Polling Mode', value: pollingLabel, inline: true },
      { name: 'Tracked Teams', value: `${subscriptions.length} total\n${subSummary}`, inline: true },
      {
        name: 'Configured Channels',
        value: `Default: ${defaultChannelText} | Health: ${healthChannelText}`,
      },
      { name: 'Upstream Feeds', value: providerLines.join('\n') },
      { name: 'Next Active Match Windows', value: upcomingLines.join('\n') }
    );

  await interaction.reply({ embeds: [embed] });
}
