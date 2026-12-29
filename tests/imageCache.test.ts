import { AttachmentBuilder } from 'discord.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { clearRevealCache, loadReveal } from '../src/discord/interactions/reveal.js';
import {
  clearSharedImageCache,
  fetchCachedImageDataUri,
  IMAGE_CACHE_TTL_MS,
  sweepExpiredImageCache,
} from '../src/providers/imageCache.js';

const PNG_HEADER = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
const OPTS = { userAgent: 'SportReporterTest/1.0' };

function makePngBuffer(totalBytes: number, marker = 1): Buffer {
  const buf = Buffer.alloc(totalBytes, marker & 0xff);
  PNG_HEADER.copy(buf, 0);
  return buf;
}

function pngResponse(buf: Buffer): Response {
  return new Response(new Uint8Array(buf), {
    status: 200,
    headers: { 'content-type': 'image/png' },
  });
}

describe('shared image cache TTL and eviction', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-01-01T00:00:00.000Z'));
    clearSharedImageCache();
    clearRevealCache();
  });

  afterEach(() => {
    clearSharedImageCache();
    clearRevealCache();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it('refreshes sliding TTL on cache hit and evicts after 20 minutes idle', async () => {
    const fetchMock = vi.fn(async () => pngResponse(makePngBuffer(32, 7)));
    vi.stubGlobal('fetch', fetchMock);

    const url = 'https://example.com/logo-sliding.png';
    const first = await fetchCachedImageDataUri(url, OPTS);
    expect(first).toMatch(/^data:image\/png;base64,/);
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // Hit at 15 min refreshes lastAccessedAt
    vi.advanceTimersByTime(15 * 60 * 1000);
    const second = await fetchCachedImageDataUri(url, OPTS);
    expect(second).toBe(first);
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // At 30 min total (15 min since last hit), entry must still be cached
    vi.advanceTimersByTime(15 * 60 * 1000);
    const third = await fetchCachedImageDataUri(url, OPTS);
    expect(third).toBe(first);
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // At 50 min total (20 min since last hit), entry is expired on lookup (and swept)
    vi.advanceTimersByTime(IMAGE_CACHE_TTL_MS);
    const fourth = await fetchCachedImageDataUri(url, OPTS);
    expect(fourth).toBe(first);
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it('evicts expired entries on periodic unref sweep and stops the timer when empty', async () => {
    const fetchMock = vi.fn(async () => pngResponse(makePngBuffer(32, 3)));
    vi.stubGlobal('fetch', fetchMock);

    const url = 'https://example.com/logo-sweep.png';
    await fetchCachedImageDataUri(url, OPTS);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(1);

    // Advance past 20-minute TTL; periodic 5-minute sweep evicts entry and clears timer
    vi.advanceTimersByTime(IMAGE_CACHE_TTL_MS);
    expect(vi.getTimerCount()).toBe(0);

    await fetchCachedImageDataUri(url, OPTS);
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it('releases cached bytes when expired entries are swept or evicted on lookup', async () => {
    // 1,500,000 raw bytes -> 2,000,000 base64 bytes (+22 prefix = ~2.00 MB per cached data URI)
    let counter = 0;
    const fetchMock = vi.fn(async () => {
      counter += 1;
      return pngResponse(makePngBuffer(1_500_000, counter));
    });
    vi.stubGlobal('fetch', fetchMock);

    // Insert 4 entries (~8 MB) at t=0
    const baseTime = Date.now();
    for (let i = 0; i < 4; i += 1) {
      await fetchCachedImageDataUri(`https://example.com/a-${i}.png`, OPTS);
    }
    // Insert 4 entries (~8 MB) at t=15m (total ~16 MB, fits in 16 MiB cap)
    vi.setSystemTime(baseTime + 15 * 60 * 1000);
    for (let i = 0; i < 4; i += 1) {
      await fetchCachedImageDataUri(`https://example.com/b-${i}.png`, OPTS);
    }
    expect(fetchMock).toHaveBeenCalledTimes(8);

    // At t=19m sweep removes 0 entries; at t=20m explicit sweep removes all 4 a-* entries
    vi.setSystemTime(baseTime + 19 * 60 * 1000);
    expect(sweepExpiredImageCache()).toBe(0);

    vi.setSystemTime(baseTime + IMAGE_CACHE_TTL_MS);
    expect(sweepExpiredImageCache()).toBe(4);

    // Insert 4 new entries (~8 MB). If a-* bytes were not released, b-* would be evicted.
    for (let i = 0; i < 4; i += 1) {
      await fetchCachedImageDataUri(`https://example.com/c-${i}.png`, OPTS);
    }
    expect(fetchMock).toHaveBeenCalledTimes(12);

    // All b-* entries must still be hits
    for (let i = 0; i < 4; i += 1) {
      await fetchCachedImageDataUri(`https://example.com/b-${i}.png`, OPTS);
    }
    expect(fetchMock).toHaveBeenCalledTimes(12);

    // Verify lookup-time expiration also releases bytes
    clearSharedImageCache();
    fetchMock.mockClear();
    const expiredUrl = 'https://example.com/expired-lookup.png';
    await fetchCachedImageDataUri(expiredUrl, OPTS);
    const expiredTimestamp = Date.now();
    // Advance system clock directly without running interval timer
    vi.setSystemTime(expiredTimestamp + 15 * 60 * 1000);
    for (let i = 0; i < 7; i += 1) {
      await fetchCachedImageDataUri(`https://example.com/keep-${i}.png`, OPTS);
    }
    expect(fetchMock).toHaveBeenCalledTimes(8);

    // Jump to t=20m01s from expiredUrl without firing the sweep interval
    vi.setSystemTime(expiredTimestamp + IMAGE_CACHE_TTL_MS + 1000);
    // Lookup evicts expiredUrl (releasing 2 MB) and refetches it; keep-0..6 stay cached
    await fetchCachedImageDataUri(expiredUrl, OPTS);
    expect(fetchMock).toHaveBeenCalledTimes(9);
    for (let i = 0; i < 7; i += 1) {
      await fetchCachedImageDataUri(`https://example.com/keep-${i}.png`, OPTS);
    }
    expect(fetchMock).toHaveBeenCalledTimes(9);
  });

  it('expires negative-cache 404 entries after TTL and supports sweepExpiredImageCache(nowMs)', async () => {
    const fetchMock = vi.fn(async () => new Response('missing', { status: 404 }));
    vi.stubGlobal('fetch', fetchMock);

    const url = 'https://example.com/missing.png';
    const baseTime = Date.now();
    expect(await fetchCachedImageDataUri(url, OPTS)).toBeNull();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // Still negative-cached before TTL
    expect(await fetchCachedImageDataUri(url, OPTS)).toBeNull();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    expect(sweepExpiredImageCache(baseTime + IMAGE_CACHE_TTL_MS - 1)).toBe(0);
    expect(sweepExpiredImageCache(baseTime + IMAGE_CACHE_TTL_MS)).toBe(1);
    expect(vi.getTimerCount()).toBe(0);

    expect(await fetchCachedImageDataUri(url, OPTS)).toBeNull();
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it('clears entries and active sweep timer on clearSharedImageCache()', async () => {
    const fetchMock = vi.fn(async () => pngResponse(makePngBuffer(32, 9)));
    vi.stubGlobal('fetch', fetchMock);

    const url = 'https://example.com/clear-me.png';
    await fetchCachedImageDataUri(url, OPTS);
    expect(vi.getTimerCount()).toBe(1);

    clearSharedImageCache();
    expect(vi.getTimerCount()).toBe(0);

    await fetchCachedImageDataUri(url, OPTS);
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });
});

describe('reveal cache cleanup and bounds', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    clearRevealCache();
  });

  afterEach(() => {
    clearRevealCache();
    vi.useRealTimers();
  });

  it('clears cached entries and timers via clearRevealCache()', async () => {
    const render = vi.fn(async () => ({
      completed: true,
      payload: { files: [new AttachmentBuilder(Buffer.alloc(1024))] },
    }));

    await loadReveal('nba:1', render);
    await loadReveal('epl:2', render);
    expect(render).toHaveBeenCalledTimes(2);
    expect(vi.getTimerCount()).toBe(2);

    clearRevealCache();
    expect(vi.getTimerCount()).toBe(0);

    await loadReveal('nba:1', render);
    expect(render).toHaveBeenCalledTimes(3);
  });

  it('enforces the 10-entry cap, 8 MB byte budget, and 60s TTL', async () => {
    const smallRender = vi.fn(async () => ({
      completed: true,
      payload: { files: [new AttachmentBuilder(Buffer.alloc(16))] },
    }));

    for (let i = 0; i < 11; i += 1) {
      await loadReveal(`k:${i}`, smallRender);
    }
    expect(smallRender).toHaveBeenCalledTimes(11);
    expect(vi.getTimerCount()).toBe(10);

    // k:0 was evicted when k:10 was stored; k:1..k:10 are still cached
    await loadReveal('k:1', smallRender);
    expect(smallRender).toHaveBeenCalledTimes(11);
    await loadReveal('k:0', smallRender);
    expect(smallRender).toHaveBeenCalledTimes(12);

    // Byte budget (8 MB) evicts oldest entries
    clearRevealCache();
    const bigRender = vi.fn(async () => ({
      completed: true,
      payload: { files: [new AttachmentBuilder(Buffer.alloc(5 * 1024 * 1024))] },
    }));
    await loadReveal('big:1', bigRender);
    await loadReveal('big:2', bigRender);
    expect(vi.getTimerCount()).toBe(1);
    await loadReveal('big:1', bigRender);
    expect(bigRender).toHaveBeenCalledTimes(3);

    // 60s TTL clears remaining timer and entry
    vi.advanceTimersByTime(60_000);
    expect(vi.getTimerCount()).toBe(0);
    await loadReveal('big:1', bigRender);
    expect(bigRender).toHaveBeenCalledTimes(4);
  });
});
