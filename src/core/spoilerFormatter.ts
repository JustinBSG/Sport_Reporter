import { EmbedBuilder } from 'discord.js';
import { getLeagueBranding, LEAGUE_BRANDING } from './leagueBranding.js';
import type { NbaGameSummary } from '../providers/espn/nbaSummary.js';
import type {
  CanonicalMatch,
  CanonicalResult,
  CanonicalRoster,
  LeagueCode,
  TeamLineup,
  TrackedMatchRecord,
} from '../domain/types.js';

const SCORE_PATTERN = /\b\d+\s*[-–:]\s*\d+\b/;
const OUTCOME_WORD_PATTERN = /\b(winner|won|beats?|defeats?|overtime|sweep|draw|upset)\b/i;
const SPOILER_BLOCK_PATTERN = /\|\|[\s\S]*?\|\|/g;
const NON_EMPTY_SPOILER_PATTERN = /\|\|[^|]+?\|\|/;

export function formatDiscordTimestamp(isoUtc: string): string {
  const ms = Date.parse(isoUtc);
  if (Number.isNaN(ms)) {
    return isoUtc;
  }
  const unix = Math.floor(ms / 1000);
  return `<t:${unix}:F> (<t:${unix}:R>)`;
}

function formatLineupField(lineup: TeamLineup): { name: string; value: string; inline: boolean } {
  const title = lineup.formation ? `${lineup.teamName} (${lineup.formation})` : lineup.teamName;
  if (lineup.players.length === 0) {
    return {
      name: title,
      value: '_Roster details not published yet_',
      inline: true,
    };
  }

  const lines = lineup.players.slice(0, 15).map((player) =>
    player.position ? `• ${player.name} (${player.position})` : `• ${player.name}`
  );

  return {
    name: title,
    value: lines.join('\n').slice(0, 1024),
    inline: true,
  };
}

export function formatPreGameEmbed(
  match: Pick<CanonicalMatch | TrackedMatchRecord, 'tournamentName' | 'homeName' | 'awayName' | 'scheduledStartUtc'> & {
    leagueCode?: LeagueCode;
  },
  roster: CanonicalRoster
): EmbedBuilder {
  const branding = getLeagueBranding(match.leagueCode, match.tournamentName);
  const qualityLabel =
    roster.quality === 'confirmed'
      ? 'Confirmed Starting Lineup'
      : roster.quality === 'expected'
        ? 'Expected / Active Roster'
        : 'Match Reminder (Lineup Not Yet Published)';

  const descriptionLines = [
    `**Status:** ${qualityLabel}`,
    `**Start:** ${formatDiscordTimestamp(match.scheduledStartUtc)}`,
  ];
  if (roster.note) {
    descriptionLines.push(`_${roster.note}_`);
  }

  const embed = new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(`${branding.emoji} [${match.tournamentName}] ${match.homeName} vs ${match.awayName} — Pre-Game`)
    .setDescription(descriptionLines.join('\n'));

  if (roster.quality !== 'unavailable') {
    embed.addFields(formatLineupField(roster.home), formatLineupField(roster.away));
  }

  return embed;
}

export function formatFinalResultEmbed(
  match: Pick<CanonicalMatch | TrackedMatchRecord, 'tournamentName' | 'homeName' | 'awayName' | 'scheduledStartUtc'> & {
    leagueCode?: LeagueCode;
  },
  result: CanonicalResult
): EmbedBuilder {
  const branding = getLeagueBranding(match.leagueCode, match.tournamentName);
  const outcomeLine = result.isDraw
    ? `Draw — ${match.homeName} ${result.homeScore} - ${result.awayScore} ${match.awayName}`
    : `Winner: ${result.winnerName ?? 'TBD'} — ${match.homeName} ${result.homeScore} - ${result.awayScore} ${match.awayName}`;

  const ms = Date.parse(match.scheduledStartUtc);
  const startText = Number.isNaN(ms)
    ? match.scheduledStartUtc
    : `<t:${Math.floor(ms / 1000)}:F>`;

  return new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(`${branding.emoji} [${match.tournamentName}] ${match.homeName} vs ${match.awayName} — Final Result`)
    .setDescription(`**Match Time:** ${startText}\n**Result:** ||${outcomeLine}||`);
}

function formatLivingTopPlayers(summary: NbaGameSummary): string {
  const formatSide = (teamAbbr: string, players: NbaGameSummary['home']['players']) => {
    const top = players
      .filter((p) => !p.didNotPlay)
      .sort((a, b) => b.points - a.points || b.rebounds - a.rebounds || b.assists - a.assists)
      .slice(0, 2)
      .map((p) => `${p.shortName} ${p.points}p/${p.rebounds}r/${p.assists}a`);
    return `${teamAbbr}: ${top.length > 0 ? top.join(', ') : 'TBD'}`;
  };
  return `${formatSide(summary.away.abbreviation, summary.away.players)}\n${formatSide(summary.home.abbreviation, summary.home.players)}`;
}

function formatLivingLinescores(summary: NbaGameSummary): string {
  const periods = Math.max(summary.home.linescores.length, summary.away.linescores.length, 4);
  const labels = Array.from({ length: periods }, (_, i) => (i < 4 ? `Q${i + 1}` : `OT${i - 3}`)).join(' | ');
  const awayQ = Array.from({ length: periods }, (_, i) => String(summary.away.linescores[i] ?? 0)).join(' | ');
  const homeQ = Array.from({ length: periods }, (_, i) => String(summary.home.linescores[i] ?? 0)).join(' | ');
  return `${labels}\n${summary.away.abbreviation}: ${awayQ} (Total ${summary.away.score})\n${summary.home.abbreviation}: ${homeQ} (Total ${summary.home.score})`;
}

export function formatNbaLivingCardEmbed(
  match: Pick<CanonicalMatch | TrackedMatchRecord, 'tournamentName' | 'homeName' | 'awayName' | 'scheduledStartUtc'> & {
    leagueCode?: LeagueCode;
  },
  summary: NbaGameSummary,
  stageLabel: string
): EmbedBuilder {
  const branding = LEAGUE_BRANDING.nba;
  const ms = Date.parse(match.scheduledStartUtc);
  const startText = Number.isNaN(ms)
    ? match.scheduledStartUtc
    : `<t:${Math.floor(ms / 1000)}:F>`;

  const titleSuffix = summary.completed ? 'Final Result' : 'Live Updates';
  const scoreLine = summary.completed
    ? `${summary.home.winner ? summary.home.teamName : summary.away.teamName} wins — ${summary.away.teamName} ${summary.away.score} - ${summary.home.score} ${summary.home.teamName}`
    : `${stageLabel}: ${summary.away.teamName} ${summary.away.score} - ${summary.home.score} ${summary.home.teamName}`;

  const teamSplits = [
    `${summary.away.abbreviation}: FG ${summary.away.stats.fg} (${summary.away.stats.fgPct}%), 3PT ${summary.away.stats.threePt}, REB ${summary.away.stats.rebounds}, AST ${summary.away.stats.assists}`,
    `${summary.home.abbreviation}: FG ${summary.home.stats.fg} (${summary.home.stats.fgPct}%), 3PT ${summary.home.stats.threePt}, REB ${summary.home.stats.rebounds}, AST ${summary.home.stats.assists}`,
  ].join('\n');

  return new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(`${branding.emoji} [${match.tournamentName}] ${match.homeName} vs ${match.awayName} — ${titleSuffix}`)
    .setDescription(
      [
        `**Match Time:** ${startText}`,
        `**Progress:** ${stageLabel}`,
        `**Score:** ||${scoreLine}||`,
      ].join('\n')
    )
    .addFields(
      { name: 'Quarter Linescore', value: `||${formatLivingLinescores(summary)}||` },
      { name: 'Team Stats', value: `||${teamSplits}||` },
      { name: 'Top Performers', value: `||${formatLivingTopPlayers(summary)}||` }
    )
    .setFooter({ text: 'Tap spoiler bars to reveal scores, or click below for box score & charts.' });
}

function checkTextForLeaks(label: string, text: string | undefined): void {
  if (!text) {
    return;
  }
  const stripped = text.replace(SPOILER_BLOCK_PATTERN, '');
  if (SCORE_PATTERN.test(stripped)) {
    throw new Error(`Spoiler leak detected in ${label}: score pattern appeared outside ||...||`);
  }
  if (OUTCOME_WORD_PATTERN.test(stripped)) {
    throw new Error(`Spoiler leak detected in ${label}: outcome keyword appeared outside ||...||`);
  }
}

export function assertNoSpoilerLeak(embed: EmbedBuilder): void {
  const data = embed.toJSON();

  if (data.title && NON_EMPTY_SPOILER_PATTERN.test(data.title)) {
    throw new Error('Spoiler tags are not supported in Embed titles');
  }
  if (data.footer?.text && NON_EMPTY_SPOILER_PATTERN.test(data.footer.text)) {
    throw new Error('Spoiler tags are not supported in Embed footers');
  }
  if (data.author?.name && NON_EMPTY_SPOILER_PATTERN.test(data.author.name)) {
    throw new Error('Spoiler tags are not supported in Embed authors');
  }

  checkTextForLeaks('title', data.title);
  checkTextForLeaks('author', data.author?.name);
  checkTextForLeaks('footer', data.footer?.text);

  if (!data.description || !NON_EMPTY_SPOILER_PATTERN.test(data.description)) {
    throw new Error('Final result embed description must contain a non-empty ||...|| spoiler block');
  }
  checkTextForLeaks('description', data.description);

  for (const field of data.fields ?? []) {
    if (NON_EMPTY_SPOILER_PATTERN.test(field.name)) {
      throw new Error('Spoiler tags are not supported in Embed field names');
    }
    checkTextForLeaks(`field.name(${field.name})`, field.name);
    checkTextForLeaks(`field.value(${field.name})`, field.value);
  }
}
