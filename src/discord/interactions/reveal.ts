import {
  ActionRowBuilder,
  ButtonBuilder,
  ButtonStyle,
  type AttachmentBuilder,
  type EmbedBuilder,
  type MessageFlags,
} from 'discord.js';

interface RevealPayload {
  content?: string;
  embeds?: EmbedBuilder[];
  files?: AttachmentBuilder[];
}

export interface RevealInteraction {
  customId: string;
  user: { id: string; username: string };
  deferReply(options: { flags?: MessageFlags.Ephemeral }): Promise<unknown>;
  editReply(options: RevealPayload): Promise<unknown>;
}

export function revealButton(customId: string, label = 'Reveal Match Stats & Graphs') {
  return new ActionRowBuilder<ButtonBuilder>().addComponents(
    new ButtonBuilder().setCustomId(customId).setLabel(label).setStyle(ButtonStyle.Secondary)
  );
}

const MAX_BYTES = 8 * 1024 * 1024;
const MAX_ENTRIES = 10;
const completed = new Map<string, { payload: RevealPayload; bytes: number; timer: NodeJS.Timeout }>();
const pending = new Map<string, Promise<RevealPayload>>();
let cachedBytes = 0;

function evict(key: string): void {
  const entry = completed.get(key);
  if (!entry) return;
  cachedBytes -= entry.bytes;
  clearTimeout(entry.timer);
  completed.delete(key);
}

function remember(key: string, payload: RevealPayload): void {
  let bytes = 0;
  for (const file of payload.files ?? []) {
    if (!Buffer.isBuffer(file.attachment)) return;
    bytes += file.attachment.length;
  }
  if (bytes > MAX_BYTES) return;
  evict(key);
  while (completed.size >= MAX_ENTRIES || cachedBytes + bytes > MAX_BYTES) {
    const oldestKey = completed.keys().next().value;
    if (oldestKey === undefined) break;
    evict(oldestKey);
  }
  // Release the PNGs even if nobody clicks the button again.
  const timer = setTimeout(evict, 60_000, key).unref();
  completed.set(key, { payload, bytes, timer });
  cachedBytes += bytes;
}

export function clearRevealCache(): void {
  for (const key of Array.from(completed.keys())) {
    evict(key);
  }
  cachedBytes = 0;
  pending.clear();
}

// Share only the read-only reply data. Each click still gets its own ephemeral response.
export async function loadReveal(
  key: string | undefined,
  load: () => Promise<{ payload: RevealPayload; completed: boolean }>
): Promise<RevealPayload> {
  if (!key) return (await load()).payload;
  const existing = completed.get(key)?.payload ?? pending.get(key);
  if (existing) return existing;

  const task = load().then((result) => {
    if (result.completed) remember(key, result.payload);
    return result.payload;
  }).finally(() => pending.delete(key));
  pending.set(key, task);
  return task;
}
