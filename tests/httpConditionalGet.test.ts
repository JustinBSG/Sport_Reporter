import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  clearHttpConditionalCache,
  fetchJson,
  fetchText,
  HttpFetchError,
  sweepHttpConditionalCache,
} from '../src/providers/http.js';

const TTL_MS = 30 * 60 * 1000;
const MAX_ENTRY_BYTES = 512 * 1024;

function notModifiedResponse(): { response: Response; cancelSpy: ReturnType<typeof vi.fn> } {
  const cancelSpy = vi.fn(async () => undefined);
  const headers = new Headers();
  const response = {
    status: 304,
    ok: false,
    headers,
    body: { cancel: cancelSpy },
    text: vi.fn(async () => {
      throw new Error('304 response body must not be read');
    }),
    json: vi.fn(async () => {
      throw new Error('304 response body must not be read');
    }),
    arrayBuffer: vi.fn(async () => {
      throw new Error('304 response body must not be read');
    }),
  } as unknown as Response;
  return { response, cancelSpy };
}

function getHeader(init: RequestInit | undefined, name: string): string | undefined {
  const headers = init?.headers as Record<string, string> | undefined;
  return headers?.[name];
}

describe('HTTP conditional GET ETag / Last-Modified caching', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-01-01T00:00:00.000Z'));
    clearHttpConditionalCache();
  });

  afterEach(() => {
    clearHttpConditionalCache();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it('caches ETag responses, sends If-None-Match, skips 304 body read, and isolates JSON mutations', async () => {
    const nm = notModifiedResponse();
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ score: 1, nested: { team: 'LAL' } }), {
          status: 200,
          headers: { ETag: '"v1"' },
        })
      )
      .mockResolvedValueOnce(nm.response)
      .mockResolvedValueOnce(notModifiedResponse().response);
    vi.stubGlobal('fetch', fetchMock);

    const url = 'https://api.example.com/game/1';
    const first = (await fetchJson(url)) as { score: number; nested: { team: string } };
    expect(first).toEqual({ score: 1, nested: { team: 'LAL' } });
    expect(getHeader(fetchMock.mock.calls[0]?.[1], 'If-None-Match')).toBeUndefined();

    // Mutate returned object — cached raw text must remain pristine
    first.score = 999;
    first.nested.team = 'MUTATED';

    const second = (await fetchJson(url)) as { score: number; nested: { team: string } };
    expect(getHeader(fetchMock.mock.calls[1]?.[1], 'If-None-Match')).toBe('"v1"');
    expect(nm.cancelSpy).toHaveBeenCalledTimes(1);
    expect(second).toEqual({ score: 1, nested: { team: 'LAL' } });

    // Mutating the 304-returned copy must also not affect subsequent 304 hits
    second.nested.team = 'ALSO_MUTATED';
    const third = (await fetchJson(url)) as { score: number; nested: { team: string } };
    expect(third).toEqual({ score: 1, nested: { team: 'LAL' } });
  });

  it('caches Last-Modified responses and sends If-Modified-Since for fetchText without colliding with fetchJson', async () => {
    const lastModified = 'Wed, 01 Jan 2026 00:00:00 GMT';
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(
        new Response('<rss>feed</rss>', {
          status: 200,
          headers: { 'Last-Modified': lastModified },
        })
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ kind: 'json' }), {
          status: 200,
          headers: { ETag: '"json-1"' },
        })
      )
      .mockResolvedValueOnce(notModifiedResponse().response)
      .mockResolvedValueOnce(notModifiedResponse().response);
    vi.stubGlobal('fetch', fetchMock);

    const url = 'https://api.example.com/dual';
    expect(await fetchText(url)).toBe('<rss>feed</rss>');
    expect(await fetchJson(url)).toEqual({ kind: 'json' });

    expect(await fetchText(url)).toBe('<rss>feed</rss>');
    expect(getHeader(fetchMock.mock.calls[2]?.[1], 'If-Modified-Since')).toBe(lastModified);
    expect(getHeader(fetchMock.mock.calls[2]?.[1], 'If-None-Match')).toBeUndefined();

    expect(await fetchJson(url)).toEqual({ kind: 'json' });
    expect(getHeader(fetchMock.mock.calls[3]?.[1], 'If-None-Match')).toBe('"json-1"');
    expect(getHeader(fetchMock.mock.calls[3]?.[1], 'If-Modified-Since')).toBeUndefined();
  });

  it('does not cache responses without validators and clears any stale entry for that key', async () => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(
        new Response('v1', {
          status: 200,
          headers: { ETag: '"v1"' },
        })
      )
      .mockResolvedValueOnce(
        new Response('v2-no-validator', {
          status: 200,
        })
      )
      .mockResolvedValueOnce(
        new Response('v3', {
          status: 200,
        })
      );
    vi.stubGlobal('fetch', fetchMock);

    const url = 'https://api.example.com/no-validator';
    expect(await fetchText(url)).toBe('v1');
    expect(await fetchText(url)).toBe('v2-no-validator');
    expect(getHeader(fetchMock.mock.calls[1]?.[1], 'If-None-Match')).toBe('"v1"');

    // Stale entry must have been deleted when v2 had no validator headers
    expect(await fetchText(url)).toBe('v3');
    expect(getHeader(fetchMock.mock.calls[2]?.[1], 'If-None-Match')).toBeUndefined();
    expect(getHeader(fetchMock.mock.calls[2]?.[1], 'If-Modified-Since')).toBeUndefined();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('caches exact 512 KB bodies, skips >512 KB UTF-8 bodies, and deletes stale entries', async () => {
    const exactBody = 'a'.repeat(MAX_ENTRY_BYTES);
    // 200,000 3-byte UTF-8 chars = 200,000 JS chars, 600,000 UTF-8 bytes (> 512 KB)
    const multiByteTooLarge = '中'.repeat(200_000);
    expect(Buffer.byteLength(exactBody, 'utf8')).toBe(MAX_ENTRY_BYTES);
    expect(multiByteTooLarge.length).toBeLessThan(MAX_ENTRY_BYTES);
    expect(Buffer.byteLength(multiByteTooLarge, 'utf8')).toBeGreaterThan(MAX_ENTRY_BYTES);

    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(
        new Response(exactBody, {
          status: 200,
          headers: { ETag: '"exact"' },
        })
      )
      .mockResolvedValueOnce(notModifiedResponse().response)
      .mockResolvedValueOnce(
        new Response(multiByteTooLarge, {
          status: 200,
          headers: { ETag: '"too-big"' },
        })
      )
      .mockResolvedValueOnce(
        new Response('fresh', {
          status: 200,
        })
      );
    vi.stubGlobal('fetch', fetchMock);

    const url = 'https://api.example.com/sized';
    expect(await fetchText(url)).toBe(exactBody);
    expect(await fetchText(url)).toBe(exactBody);
    expect(getHeader(fetchMock.mock.calls[1]?.[1], 'If-None-Match')).toBe('"exact"');

    // Fresh >512 KB response evicts stale entry instead of caching
    expect(await fetchText(url)).toBe(multiByteTooLarge);
    expect(await fetchText(url)).toBe('fresh');
    expect(getHeader(fetchMock.mock.calls[3]?.[1], 'If-None-Match')).toBeUndefined();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('evicts least-recently-used entries at the 200-entry cap and enforces the 8 MB byte budget', async () => {
    const fetchMock = vi.fn<typeof fetch>(async (input) => {
      const url = String(input);
      return new Response(`body-${url}`, {
        status: 200,
        headers: { ETag: `"${url}"` },
      });
    });
    vi.stubGlobal('fetch', fetchMock);

    for (let i = 0; i < 200; i += 1) {
      await fetchText(`https://api.example.com/item/${i}`);
    }
    // Touch item/0 via 304 so item/1 becomes the oldest LRU entry
    fetchMock.mockResolvedValueOnce(notModifiedResponse().response);
    await fetchText('https://api.example.com/item/0');
    expect(getHeader(fetchMock.mock.calls[200]?.[1], 'If-None-Match')).toBe(
      '"https://api.example.com/item/0"'
    );

    // Insert item/200 -> evicts item/1, keeps item/0
    await fetchText('https://api.example.com/item/200');
    await fetchText('https://api.example.com/item/1');
    expect(getHeader(fetchMock.mock.calls[202]?.[1], 'If-None-Match')).toBeUndefined();
    await fetchText('https://api.example.com/item/0');
    expect(getHeader(fetchMock.mock.calls[203]?.[1], 'If-None-Match')).toBe(
      '"https://api.example.com/item/0"'
    );

    // 8 MB byte budget: 17 * 512 KB = 8.5 MB, so entry 0 must be evicted
    clearHttpConditionalCache();
    fetchMock.mockReset();
    const chunk = 'x'.repeat(MAX_ENTRY_BYTES);
    fetchMock.mockImplementation(async (input) => {
      const url = String(input);
      return new Response(chunk, {
        status: 200,
        headers: { ETag: `"${url}"` },
      });
    });
    for (let i = 0; i < 17; i += 1) {
      await fetchText(`https://api.example.com/big/${i}`);
    }
    await fetchText('https://api.example.com/big/0');
    expect(getHeader(fetchMock.mock.calls[17]?.[1], 'If-None-Match')).toBeUndefined();
    await fetchText('https://api.example.com/big/16');
    expect(getHeader(fetchMock.mock.calls[18]?.[1], 'If-None-Match')).toBe(
      '"https://api.example.com/big/16"'
    );
  });

  it('expires entries after 30 minutes via sliding TTL sweep and stops timer when empty', async () => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(
        new Response('cached', {
          status: 200,
          headers: { ETag: '"t1"' },
        })
      )
      .mockResolvedValueOnce(notModifiedResponse().response)
      .mockResolvedValueOnce(
        new Response('refreshed', {
          status: 200,
          headers: { ETag: '"t2"' },
        })
      );
    vi.stubGlobal('fetch', fetchMock);

    const url = 'https://api.example.com/ttl';
    const start = Date.now();
    await fetchText(url);
    expect(vi.getTimerCount()).toBe(1);

    // Hit at 20 min refreshes TTL to start + 50 min
    vi.advanceTimersByTime(20 * 60 * 1000);
    expect(await fetchText(url)).toBe('cached');
    expect(sweepHttpConditionalCache(start + TTL_MS)).toBe(0);

    // Advance 30 min from last hit -> periodic sweep evicts entry and clears timer
    vi.advanceTimersByTime(TTL_MS);
    expect(vi.getTimerCount()).toBe(0);

    expect(await fetchText(url)).toBe('refreshed');
    expect(getHeader(fetchMock.mock.calls[2]?.[1], 'If-None-Match')).toBeUndefined();
  });

  it('bypasses conditional cache when skipConditionalCache or custom conditional headers are passed', async () => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(
        new Response('cached', {
          status: 200,
          headers: { ETag: '"e1"' },
        })
      )
      .mockResolvedValueOnce(
        new Response('skipped', {
          status: 200,
          headers: { ETag: '"e2"' },
        })
      )
      .mockResolvedValueOnce(new Response(null, { status: 304 }));
    vi.stubGlobal('fetch', fetchMock);

    const url = 'https://api.example.com/bypass';
    await fetchText(url);

    // skipConditionalCache omits If-None-Match and does not overwrite cached entry
    expect(await fetchText(url, { skipConditionalCache: true })).toBe('skipped');
    expect(getHeader(fetchMock.mock.calls[1]?.[1], 'If-None-Match')).toBeUndefined();

    // Caller-provided if-none-match (case-insensitive) bypasses cache; uncached 304 throws HttpFetchError
    await expect(
      fetchText(url, { headers: { 'if-none-match': '"custom"' }, maxRetries: 1 })
    ).rejects.toMatchObject({ name: 'HttpFetchError', status: 304 });
    expect(getHeader(fetchMock.mock.calls[2]?.[1], 'if-none-match')).toBe('"custom"');
    expect(getHeader(fetchMock.mock.calls[2]?.[1], 'If-None-Match')).toBeUndefined();
  });

  it('preserves HttpFetchError semantics for 404, 500 retries, uncached 304, and invalid JSON', async () => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(new Response('not found', { status: 404 }))
      .mockResolvedValueOnce(new Response('boom', { status: 500 }))
      .mockResolvedValueOnce(new Response('boom again', { status: 500 }))
      .mockResolvedValueOnce(new Response(null, { status: 304 }))
      .mockResolvedValueOnce(
        new Response('{bad json', {
          status: 200,
          headers: { ETag: '"bad"' },
        })
      )
      .mockResolvedValueOnce(
        new Response('{"ok":true}', {
          status: 200,
        })
      );
    vi.stubGlobal('fetch', fetchMock);

    await expect(fetchJson('https://api.example.com/404')).rejects.toBeInstanceOf(HttpFetchError);
    expect(fetchMock).toHaveBeenCalledTimes(1);

    const retryPromise = fetchText('https://api.example.com/500', { maxRetries: 2, baseDelayMs: 10 });
    const retryExpectation = expect(retryPromise).rejects.toMatchObject({ status: 500 });
    await vi.advanceTimersByTimeAsync(10);
    await retryExpectation;
    expect(fetchMock).toHaveBeenCalledTimes(3);

    await expect(fetchText('https://api.example.com/304')).rejects.toMatchObject({
      name: 'HttpFetchError',
      status: 304,
    });

    await expect(
      fetchJson('https://api.example.com/bad-json', { maxRetries: 1 })
    ).rejects.toMatchObject({ name: 'HttpFetchError', status: 0 });
    expect(await fetchJson('https://api.example.com/bad-json', { maxRetries: 1 })).toEqual({
      ok: true,
    });
    expect(getHeader(fetchMock.mock.calls[5]?.[1], 'If-None-Match')).toBeUndefined();
  });
});
