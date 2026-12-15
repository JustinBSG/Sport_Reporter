import { EmbedBuilder } from 'discord.js';
import type {
  CanonicalMatch,
  CanonicalResult,
  CanonicalRoster,
  TeamLineup,
  TrackedMatchRecord,
} from '../domain/types.js';
import { NEUTRAL_EMBED_COLOR } from '../discord/onboarding.js';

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
  match: Pick<CanonicalMatch | TrackedMatchRecord, 'tournamentName' | 'homeName' | 'awayName' | 'scheduledStartUtc'>,
  roster: CanonicalRoster
): EmbedBuilder {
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
    .setColor(NEUTRAL_EMBED_COLOR)
    .setTitle(`[${match.tournamentName}] ${match.homeName} vs ${match.awayName} — Pre-Game`)
    .setDescription(descriptionLines.join('\n'));

  if (roster.quality !== 'unavailable') {
    embed.addFields(formatLineupField(roster.home), formatLineupField(roster.away));
  }

  return embed;
}

export function formatFinalResultEmbed(
  match: Pick<CanonicalMatch | TrackedMatchRecord, 'tournamentName' | 'homeName' | 'awayName' | 'scheduledStartUtc'>,
  result: CanonicalResult
): EmbedBuilder {
  const outcomeLine = result.isDraw
    ? `Draw — ${match.homeName} ${result.homeScore} - ${result.awayScore} ${match.awayName}`
    : `Winner: ${result.winnerName ?? 'TBD'} — ${match.homeName} ${result.homeScore} - ${result.awayScore} ${match.awayName}`;

  const ms = Date.parse(match.scheduledStartUtc);
  const startText = Number.isNaN(ms)
    ? match.scheduledStartUtc
    : `<t:${Math.floor(ms / 1000)}:F>`;

  return new EmbedBuilder()
    .setColor(NEUTRAL_EMBED_COLOR)
    .setTitle(`[${match.tournamentName}] ${match.homeName} vs ${match.awayName} — Final Result`)
    .setDescription(`**Match Time:** ${startText}\n**Result:** ||${outcomeLine}||`);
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
