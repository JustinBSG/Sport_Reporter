import { EmbedBuilder, MessageFlags, type AttachmentBuilder } from 'discord.js';
import { LEAGUE_BRANDING } from '../../core/leagueBranding.js';
import { formatDiscordTimestamp } from '../../core/spoilerFormatter.js';
import type { SubscriptionRepository } from '../../db/subscriptions.js';
import type { CanonicalMatch, LeagueCode } from '../../domain/types.js';
import { addUtcDays, formatEspnDate } from '../../providers/espn/espnProvider.js';

export interface SportAutocompleteInteraction {
  options: {
    getFocused(required: true): { name: string; value: string };
  };
  respond(choices: Array<{ name: string; value: string }>): Promise<unknown>;
}

export interface SportCommandInteraction {
  guildId: string | null;
  user: {
    id: string;
    username: string;
  };
  options: {
    getSubcommand(): string;
    getString(name: string, required?: boolean): string | null;
  };
  deferReply(options: { flags?: MessageFlags.Ephemeral }): Promise<unknown>;
  editReply(options: {
    content?: string;
    embeds?: EmbedBuilder[];
    files?: AttachmentBuilder[];
  }): Promise<unknown>;
}

export function teamAutocomplete(league: LeagueCode) {
  return async (interaction: SportAutocompleteInteraction, repo: SubscriptionRepository) => {
    const focused = interaction.options.getFocused(true);
    const teams = focused.name === 'team' ? repo.searchCatalog(league, focused.value) : [];
    await interaction.respond(teams.map((team) => ({
      name: `${team.displayName} (${team.aliases[0] ?? team.externalTeamId})`.slice(0, 100),
      value: team.externalTeamId,
    })));
  };
}

const scheduleLabels = {
  nba: ['NBA team', 'Upcoming NBA Schedule', 'Upcoming NBA Schedule (Next 7 Days)', 'NBA games found in the next 7 days.'],
  epl: ['EPL club', 'Upcoming Schedule', 'Upcoming EPL Schedule (Next 14 Days)', 'EPL matches found in the next 14 days.'],
  lol: ['LoL team', 'Upcoming LoL Schedule', 'Upcoming LoL Esports Schedule', 'LoL Esports matches found.'],
  valorant: ['Valorant team', 'Upcoming Valorant Schedule', 'Upcoming Valorant Esports Schedule', 'Valorant Esports matches found.'],
  cs2: ['CS2 team', 'Upcoming CS2 Schedule', 'Upcoming CS2 Esports Schedule', 'CS2 Esports matches found.'],
} as const;

export async function showSchedule(
  league: LeagueCode,
  interaction: SportCommandInteraction,
  repo: SubscriptionRepository,
  now: Date,
  fetchSchedule: () => Promise<CanonicalMatch[]>
): Promise<void> {
  const rawTeam = interaction.options.getString('team', false);
  await interaction.deferReply({ flags: MessageFlags.Ephemeral });
  const [label, teamTitle, title, empty] = scheduleLabels[league];
  const team = rawTeam ? repo.searchCatalog(league, rawTeam, 1)[0] : undefined;
  if (rawTeam && !team) {
    await interaction.editReply({
      content: `Could not match ${label} "${rawTeam}". Use autocomplete or check team spelling.`,
    });
    return;
  }

  const upcoming = (await fetchSchedule())
    .filter((m) =>
      (m.status === 'SCHEDULED' || m.status === 'IN_PROGRESS') &&
      (!team || m.homeTeamId === team.externalTeamId || m.awayTeamId === team.externalTeamId)
    )
    .sort((a, b) => Date.parse(a.scheduledStartUtc) - Date.parse(b.scheduledStartUtc))
    .slice(0, 10);
  const lines = upcoming.map((m) => {
    const matchup = league === 'nba'
      ? `${m.awayName} @ ${m.homeName}`
      : `[${m.tournamentName}] ${m.homeName} vs ${m.awayName}`;
    return `• **${matchup}** — ${formatDiscordTimestamp(m.scheduledStartUtc)}`;
  });
  const branding = LEAGUE_BRANDING[league];
  const embed = new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(`${branding.emoji} ${team ? `${teamTitle} — ${team.displayName}` : title}`)
    .setDescription(lines.length ? lines.join('\n') : `No upcoming scheduled ${empty}`)
    .setTimestamp(now);
  await interaction.editReply({ embeds: [embed] });
}

const LOOKBACK_BATCH_SIZE = 3;

export function latestCompletedMatch(lookbackDays: number) {
  return async (
    teamId: string,
    now: Date,
    fetchDay: (date: string) => Promise<CanonicalMatch[]>
  ): Promise<CanonicalMatch | null> => {
    for (let offset = 0; offset <= lookbackDays; offset += LOOKBACK_BATCH_SIZE) {
      const requests = [];
      for (let i = offset; i < offset + LOOKBACK_BATCH_SIZE && i <= lookbackDays; i++) {
        requests.push(fetchDay(formatEspnDate(addUtcDays(now, -i))));
      }
      for (const day of await Promise.all(requests)) {
        let latest: CanonicalMatch | null = null;
        for (const match of day) {
          if (match.status !== 'FINAL') continue;
          if (match.homeTeamId !== teamId && match.awayTeamId !== teamId) continue;
          if (!latest || Date.parse(match.scheduledStartUtc) > Date.parse(latest.scheduledStartUtc)) {
            latest = match;
          }
        }
        if (latest) return latest;
      }
    }
    return null;
  };
}
