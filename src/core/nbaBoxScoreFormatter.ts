import { EmbedBuilder } from 'discord.js';
import type {
  NbaGameSummary,
  NbaPlayerBoxLine,
  NbaTeamSummary,
} from '../providers/espn/nbaSummary.js';
import { NEUTRAL_EMBED_COLOR } from '../discord/onboarding.js';

function padRight(text: string, width: number): string {
  return text.length >= width ? text.slice(0, width) : text.padEnd(width, ' ');
}

function padLeft(text: string, width: number): string {
  return text.length >= width ? text.slice(0, width) : text.padStart(width, ' ');
}

function buildLinescoreTable(summary: NbaGameSummary): string {
  const count = Math.max(summary.home.linescores.length, summary.away.linescores.length, 4);
  const headers = [
    'TEAM',
    ...Array.from({ length: count }, (_, i) => (i < 4 ? `Q${i + 1}` : `OT${i - 3}`)),
    'TOT',
  ];
  const headerLine = `${padRight(headers[0]!, 5)} ${headers.slice(1).map((h) => padLeft(h, 3)).join(' ')}`;

  const formatRow = (team: NbaTeamSummary) => {
    const qs = Array.from({ length: count }, (_, i) => String(team.linescores[i] ?? 0));
    return `${padRight(team.abbreviation, 5)} ${[...qs, String(team.score)].map((v) => padLeft(v, 3)).join(' ')}`;
  };

  return `\`\`\`\n${headerLine}\n${formatRow(summary.away)}\n${formatRow(summary.home)}\n\`\`\``;
}

function formatTeamPlayerLeaders(players: readonly NbaPlayerBoxLine[], limit = 6): string {
  const active = players
    .filter((p) => !p.didNotPlay)
    .sort((a, b) => b.points - a.points || b.rebounds - a.rebounds || b.assists - a.assists)
    .slice(0, limit);

  if (active.length === 0) {
    return '_Player stats not yet available._';
  }

  const lines = active.map(
    (p) =>
      `• **${p.shortName}** (${p.minutes}m): **${p.points}** pts, ${p.rebounds} reb, ${p.assists} ast (${p.fg} FG, ${p.threePt} 3PT, ${p.plusMinus})`
  );
  return lines.join('\n').slice(0, 1024);
}

export function formatNbaBoxScoreEmbed(
  summary: NbaGameSummary,
  options: { playerFilter?: string } = {}
): EmbedBuilder {
  const statusTag = summary.completed
    ? 'Final'
    : summary.shortDetail || `Q${summary.period} ${summary.displayClock}`;

  const h = summary.home;
  const a = summary.away;

  const teamComparison = [
    `**FG:** ${a.abbreviation} ${a.stats.fg} (${a.stats.fgPct}%) vs ${h.abbreviation} ${h.stats.fg} (${h.stats.fgPct}%)`,
    `**3PT:** ${a.abbreviation} ${a.stats.threePt} (${a.stats.threePtPct}%) vs ${h.abbreviation} ${h.stats.threePt} (${h.stats.threePtPct}%)`,
    `**FT:** ${a.abbreviation} ${a.stats.ft} (${a.stats.ftPct}%) vs ${h.abbreviation} ${h.stats.ft} (${h.stats.ftPct}%)`,
    `**REB / AST / TO:** ${a.abbreviation} ${a.stats.rebounds}/${a.stats.assists}/${a.stats.turnovers} vs ${h.abbreviation} ${h.stats.rebounds}/${h.stats.assists}/${h.stats.turnovers}`,
    `**Paint / Fast Break:** ${a.abbreviation} ${a.stats.pointsInPaint}/${a.stats.fastBreakPoints} vs ${h.abbreviation} ${h.stats.pointsInPaint}/${h.stats.fastBreakPoints}`,
  ].join('\n');

  const embed = new EmbedBuilder()
    .setColor(NEUTRAL_EMBED_COLOR)
    .setTitle(`[NBA Box Score — ${statusTag}] ${a.teamName} ${a.score} - ${h.score} ${h.teamName}`)
    .setDescription(buildLinescoreTable(summary))
    .addFields(
      { name: 'Team Stats', value: teamComparison },
      { name: `${a.teamName} Top Performers`, value: formatTeamPlayerLeaders(a.players) },
      { name: `${h.teamName} Top Performers`, value: formatTeamPlayerLeaders(h.players) }
    );

  if (summary.officials.length > 0) {
    embed.addFields({ name: 'Game Officials', value: summary.officials.join(', ') });
  }

  if (options.playerFilter) {
    embed.setFooter({ text: `Shot chart filtered for: ${options.playerFilter}` });
  }

  return embed;
}
