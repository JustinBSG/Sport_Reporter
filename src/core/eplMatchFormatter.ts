import { EmbedBuilder } from 'discord.js';
import { LEAGUE_BRANDING } from './leagueBranding.js';
import type { EplKeyEvent, EplMatchSummary, EplTeamSummary } from '../providers/espn/eplSummary.js';

function formatTeamScorers(events: readonly EplKeyEvent[], team: EplTeamSummary): string {
  const goals = events.filter(
    (e) =>
      e.kind === 'goal' &&
      ((e.teamId && e.teamId === team.teamId) ||
        (e.teamName && team.teamName.toLowerCase().includes(e.teamName.toLowerCase())))
  );
  if (goals.length === 0) {
    return '_No goals_';
  }
  return goals
    .map((g) => {
      const player = g.playerName ?? 'Goal';
      const min = g.clockDisplay || `${g.minute}'`;
      const tag = g.isOwnGoal ? ' (OG)' : g.isPenalty ? ' (Pen)' : '';
      const assist = g.assistName ? ` *(ast: ${g.assistName})*` : '';
      return `• **${player}** ${min}${tag}${assist}`;
    })
    .join('\n');
}

function formatLineupSummary(team: EplTeamSummary): string {
  const formation = team.formation ? `**Formation:** ${team.formation}\n` : '';
  const starters =
    team.starters.length > 0
      ? team.starters
          .slice(0, 11)
          .map((p) => (p.position ? `${p.name} (${p.position})` : p.name))
          .join(', ')
      : '_Starters unavailable_';
  const line = `${formation}${starters}`;
  return line.length <= 1024 ? line : `${line.slice(0, 1021)}...`;
}

export function formatEplMatchStatsEmbed(summary: EplMatchSummary): EmbedBuilder {
  const branding = LEAGUE_BRANDING.epl;
  const ht =
    summary.home.halfTimeScore !== null && summary.away.halfTimeScore !== null
      ? ` (HT ${summary.home.halfTimeScore} - ${summary.away.halfTimeScore})`
      : '';
  const statusLabel = summary.completed ? 'Full Time' : summary.statusDetail || 'Live';

  const keyStatLines = [
    `**Possession:** ${summary.home.stats.possessionPct.toFixed(1)}% vs ${summary.away.stats.possessionPct.toFixed(1)}%`,
    `**Shots (On Target):** ${summary.home.stats.totalShots} (${summary.home.stats.shotsOnTarget}) vs ${summary.away.stats.totalShots} (${summary.away.stats.shotsOnTarget})`,
    `**Pass Accuracy:** ${summary.home.stats.accuratePasses}/${summary.home.stats.totalPasses} (${summary.home.stats.passPct}%) vs ${summary.away.stats.accuratePasses}/${summary.away.stats.totalPasses} (${summary.away.stats.passPct}%)`,
    `**Corners / Fouls / Cards:** ${summary.home.stats.wonCorners} COR · ${summary.home.stats.foulsCommitted} FLS · ${summary.home.stats.yellowCards}Y/${summary.home.stats.redCards}R vs ${summary.away.stats.wonCorners} COR · ${summary.away.stats.foulsCommitted} FLS · ${summary.away.stats.yellowCards}Y/${summary.away.stats.redCards}R`,
  ];

  const metaParts = [
    summary.venue,
    summary.attendance ? `Attendance: ${summary.attendance.toLocaleString('en-US')}` : null,
    summary.referee ? `Ref: ${summary.referee}` : null,
  ].filter(Boolean);

  return new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(
      `${branding.emoji} [${summary.competitionName}] ${summary.home.teamName} ${summary.home.score} - ${summary.away.score} ${summary.away.teamName}`
    )
    .setDescription(`**Status:** ${statusLabel}${ht}\n${keyStatLines.join('\n')}`)
    .addFields(
      {
        name: `${summary.home.teamName} Goals`,
        value: formatTeamScorers(summary.keyEvents, summary.home).slice(0, 1024),
        inline: true,
      },
      {
        name: `${summary.away.teamName} Goals`,
        value: formatTeamScorers(summary.keyEvents, summary.away).slice(0, 1024),
        inline: true,
      },
      {
        name: `${summary.home.abbreviation} Starting XI`,
        value: formatLineupSummary(summary.home),
        inline: false,
      },
      {
        name: `${summary.away.abbreviation} Starting XI`,
        value: formatLineupSummary(summary.away),
        inline: false,
      }
    )
    .setFooter({
      text: metaParts.length > 0 ? metaParts.join(' • ') : `${summary.competitionName} • ESPN Match Stats`,
    })
    .setTimestamp(new Date(summary.scheduledStartUtc));
}
