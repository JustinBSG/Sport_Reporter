import { EmbedBuilder } from 'discord.js';
import { LEAGUE_BRANDING } from './leagueBranding.js';
import type {
  NbaGameSummary,
  NbaPlayerBoxLine,
  NbaTeamSummary,
} from '../providers/espn/nbaSummary.js';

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

const MAX_FIELD_LEN = 1024;
const NAME_COL_WIDTH = 16;

function formatDnpReason(rawReason: string | undefined): string {
  if (!rawReason) {
    return 'DNP';
  }
  const normalized = rawReason
    .trim()
    .toLowerCase()
    .replace(/\b([a-z])/g, (m) => m.toUpperCase());
  const full = `DNP - ${normalized}`;
  return full.length <= 33 ? full : `${full.slice(0, 30)}...`;
}

function formatPlayerHeaderLine(): string {
  return [
    padRight('PLAYER', NAME_COL_WIDTH),
    padLeft('MIN', 3),
    padLeft('PTS', 3),
    padLeft('REB', 3),
    padLeft('AST', 3),
    padLeft('FG', 5),
    padLeft('3PT', 5),
    padLeft('+/-', 4),
  ].join(' ');
}

function formatPlayerStatLine(player: NbaPlayerBoxLine): string {
  const displayName = player.starter ? `${player.shortName}*` : player.shortName;
  const nameCol = padRight(displayName, NAME_COL_WIDTH);

  if (player.didNotPlay) {
    return `${nameCol} ${formatDnpReason(player.dnpReason)}`;
  }

  return [
    nameCol,
    padLeft(player.minutes, 3),
    padLeft(String(player.points), 3),
    padLeft(String(player.rebounds), 3),
    padLeft(String(player.assists), 3),
    padLeft(player.fg, 5),
    padLeft(player.threePt, 5),
    padLeft(player.plusMinus, 4),
  ].join(' ');
}

function orderRosterPlayers(players: readonly NbaPlayerBoxLine[]): NbaPlayerBoxLine[] {
  const byPointsDesc = (a: NbaPlayerBoxLine, b: NbaPlayerBoxLine) =>
    b.points - a.points || b.rebounds - a.rebounds || b.assists - a.assists;

  const starters = players.filter((p) => !p.didNotPlay && p.starter).sort(byPointsDesc);
  const bench = players.filter((p) => !p.didNotPlay && !p.starter).sort(byPointsDesc);
  const dnp = players.filter((p) => p.didNotPlay);
  return [...starters, ...bench, ...dnp];
}

function buildTeamBoxScoreFields(team: NbaTeamSummary): Array<{ name: string; value: string }> {
  if (team.players.length === 0) {
    return [
      {
        name: `${team.teamName} Box Score`,
        value: '_Player stats not yet available._',
      },
    ];
  }

  const header = formatPlayerHeaderLine();
  const rows = orderRosterPlayers(team.players).map(formatPlayerStatLine);
  const chunks: string[][] = [];
  let currentRows: string[] = [];

  for (const row of rows) {
    const candidate = `\`\`\`\n${header}\n${[...currentRows, row].join('\n')}\n\`\`\``;
    if (candidate.length > MAX_FIELD_LEN && currentRows.length > 0) {
      chunks.push(currentRows);
      currentRows = [row];
    } else {
      currentRows.push(row);
    }
  }
  if (currentRows.length > 0) {
    chunks.push(currentRows);
  }

  return chunks.map((chunk, idx) => ({
    name: idx === 0 ? `${team.teamName} Box Score` : `${team.teamName} Box Score (cont.)`,
    value: `\`\`\`\n${header}\n${chunk.join('\n')}\n\`\`\``,
  }));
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

  const branding = LEAGUE_BRANDING.nba;
  const embed = new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(`${branding.emoji} [NBA Box Score — ${statusTag}] ${a.teamName} ${a.score} - ${h.score} ${h.teamName}`)
    .setDescription(buildLinescoreTable(summary))
    .addFields(
      { name: 'Team Stats', value: teamComparison },
      ...buildTeamBoxScoreFields(a),
      ...buildTeamBoxScoreFields(h)
    );

  if (summary.officials.length > 0) {
    embed.addFields({ name: 'Game Officials', value: summary.officials.join(', ') });
  }

  const footerNote = options.playerFilter
    ? `* Starter  •  Shot chart filtered for: ${options.playerFilter}`
    : '* Starter';
  embed.setFooter({ text: footerNote });

  return embed;
}
