import { AttachmentBuilder } from 'discord.js';
import { expect, it, vi } from 'vitest';
import { loadReveal } from '../src/discord/interactions/reveal.js';

it('shares simultaneous renders, expires idle files, and retries live or failed reveals', async () => {
  vi.useFakeTimers();
  try {
    const render = vi.fn(async () => ({
      completed: true,
      payload: { files: [new AttachmentBuilder(Buffer.alloc(10))] },
    }));
    await Promise.all([loadReveal('nba:a', render), loadReveal('nba:a', render)]);
    await loadReveal('nba:a', render);
    expect(render).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(60_001);
    expect(vi.getTimerCount()).toBe(0);
    await loadReveal('nba:a', render);
    expect(render).toHaveBeenCalledTimes(2);
    const live = vi.fn(async () => ({ completed: false, payload: { files: [] } }));
    await expect(loadReveal('lol:b', async () => { throw new Error('offline'); })).rejects.toThrow('offline');
    await loadReveal('lol:b', live);
    await loadReveal('lol:b', live);
    expect(live).toHaveBeenCalledTimes(2);
  } finally {
    vi.runOnlyPendingTimers();
    vi.useRealTimers();
  }
});

it('evicts the oldest PNGs across sports when the shared byte budget fills', async () => {
  vi.useFakeTimers();
  try {
    const file = new AttachmentBuilder(Buffer.alloc(5 * 1024 * 1024));
    const render = vi.fn(async () => ({ completed: true, payload: { files: [file] } }));
    await loadReveal('nba:large', render);
    await loadReveal('lol:large', render);
    await loadReveal('lol:large', render);
    await loadReveal('nba:large', render);
    expect(render).toHaveBeenCalledTimes(3);
  } finally {
    vi.runOnlyPendingTimers();
    vi.useRealTimers();
  }
});
