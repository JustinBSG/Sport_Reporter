import type { EmbedBuilder } from 'discord.js';

export const DISCORD_FIELD_VALUE_MAX = 1024;
export const DISCORD_EMBED_SAFE_TOTAL_CHARS = 5600;
export const DISCORD_EMBED_SAFE_MAX_FIELDS = 20;

export function chunkFieldLines(
  lines: readonly string[],
  maxFieldLen: number = DISCORD_FIELD_VALUE_MAX
): string[] {
  const chunks: string[] = [];
  let current: string[] = [];
  let currentLen = 0;

  for (const rawLine of lines) {
    const line =
      rawLine.length > maxFieldLen ? `${rawLine.slice(0, maxFieldLen - 3)}...` : rawLine;
    const addition = (current.length > 0 ? 1 : 0) + line.length;

    if (current.length > 0 && currentLen + addition > maxFieldLen) {
      chunks.push(current.join('\n'));
      current = [line];
      currentLen = line.length;
    } else {
      current.push(line);
      currentLen += addition;
    }
  }

  if (current.length > 0) {
    chunks.push(current.join('\n'));
  }

  return chunks;
}

export function fitLinesWithinSingleField(
  lines: readonly string[],
  maxFieldLen: number = DISCORD_FIELD_VALUE_MAX
): string {
  const kept: string[] = [];
  let len = 0;

  for (const line of lines) {
    const addition = (kept.length > 0 ? 1 : 0) + line.length;
    if (len + addition > maxFieldLen) {
      break;
    }
    kept.push(line);
    len += addition;
  }

  if (kept.length === 0 && lines[0]) {
    return lines[0].slice(0, maxFieldLen);
  }

  return kept.join('\n');
}

function measureBaseEmbed(embed: EmbedBuilder): { chars: number; fieldCount: number } {
  const json = embed.toJSON();
  return {
    chars:
      (json.title?.length ?? 0) +
      (json.description?.length ?? 0) +
      (json.author?.name?.length ?? 0) +
      (json.footer?.text?.length ?? 0),
    fieldCount: json.fields?.length ?? 0,
  };
}

export function paginateEmbedFields(
  createBaseEmbed: (pageIndex: number) => EmbedBuilder,
  fields: ReadonlyArray<{ name: string; value: string }>
): EmbedBuilder[] {
  if (fields.length === 0) {
    return [createBaseEmbed(0)];
  }

  const embeds: EmbedBuilder[] = [];
  let pageIndex = 0;
  let currentEmbed = createBaseEmbed(pageIndex);
  let { chars: currentChars, fieldCount: currentFieldCount } = measureBaseEmbed(currentEmbed);

  for (const field of fields) {
    const fieldChars = field.name.length + field.value.length;
    const exceedsLimits =
      currentFieldCount > 0 &&
      (currentFieldCount >= DISCORD_EMBED_SAFE_MAX_FIELDS ||
        currentChars + fieldChars > DISCORD_EMBED_SAFE_TOTAL_CHARS);

    if (exceedsLimits) {
      embeds.push(currentEmbed);
      pageIndex += 1;
      currentEmbed = createBaseEmbed(pageIndex);
      ({ chars: currentChars, fieldCount: currentFieldCount } = measureBaseEmbed(currentEmbed));
    }

    currentEmbed.addFields(field);
    currentChars += fieldChars;
    currentFieldCount += 1;
  }

  embeds.push(currentEmbed);
  return embeds;
}
