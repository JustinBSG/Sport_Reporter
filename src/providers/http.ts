export class HttpFetchError extends Error {
  constructor(
    message: string,
    public readonly status: number,
    public readonly url: string,
    public readonly snippet: string
  ) {
    super(message);
    this.name = 'HttpFetchError';
  }
}

export interface FetchJsonOptions {
  timeoutMs?: number;
  maxRetries?: number;
  headers?: Record<string, string>;
  baseDelayMs?: number;
}

const DEFAULT_USER_AGENT = 'SportReporterBot/0.1 (+https://github.com/JustinBSG/Sport_Reporter)';

function isRetryableStatus(status: number): boolean {
  return status === 429 || (status >= 500 && status <= 599);
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export type JsonFetcher = (url: string, options?: FetchJsonOptions) => Promise<unknown>;
export type TextFetcher = (url: string, options?: FetchJsonOptions) => Promise<string>;

async function fetchWithRetry<T>(
  url: string,
  options: FetchJsonOptions,
  defaultAccept: string,
  parseBody: (response: Response) => Promise<T>
): Promise<T> {
  const timeoutMs = options.timeoutMs ?? 10_000;
  const maxRetries = options.maxRetries ?? 3;
  const baseDelayMs = options.baseDelayMs ?? 500;
  const headers: Record<string, string> = {
    'User-Agent': DEFAULT_USER_AGENT,
    Accept: defaultAccept,
    ...options.headers,
  };

  let lastError: unknown;

  for (let attempt = 1; attempt <= maxRetries; attempt += 1) {
    try {
      const response = await fetch(url, {
        headers,
        signal: AbortSignal.timeout(timeoutMs),
      });

      if (!response.ok) {
        const bodyText = await response.text().catch(() => '');
        const snippet = bodyText.replace(/\s+/g, ' ').trim().slice(0, 300);
        const err = new HttpFetchError(
          `HTTP ${response.status} fetching ${url}`,
          response.status,
          url,
          snippet
        );

        if (isRetryableStatus(response.status) && attempt < maxRetries) {
          lastError = err;
          await sleep(baseDelayMs * Math.pow(2, attempt - 1));
          continue;
        }
        throw err;
      }

      return await parseBody(response);
    } catch (err) {
      if (err instanceof HttpFetchError) {
        throw err;
      }
      lastError = err;
      if (attempt < maxRetries) {
        await sleep(baseDelayMs * Math.pow(2, attempt - 1));
        continue;
      }
      const message = err instanceof Error ? err.message : String(err);
      throw new HttpFetchError(`Network error fetching ${url}: ${message}`, 0, url, message.slice(0, 300));
    }
  }

  throw lastError instanceof Error
    ? lastError
    : new HttpFetchError(`Failed fetching ${url}`, 0, url, '');
}

export async function fetchJson(
  url: string,
  options: FetchJsonOptions = {}
): Promise<unknown> {
  return fetchWithRetry(url, options, 'application/json', async (res) => (await res.json()) as unknown);
}

export async function fetchText(
  url: string,
  options: FetchJsonOptions = {}
): Promise<string> {
  return fetchWithRetry(
    url,
    options,
    'application/rss+xml, application/xml, text/xml;q=0.9, */*;q=0.8',
    async (res) => res.text()
  );
}

// Keep large batches from opening a connection and buffering a response for every item at once.
export function limitConcurrency(max: number) {
  if (!Number.isInteger(max) || max < 1) throw new RangeError('Expected a positive concurrency limit');
  const waiting: Array<() => void> = [];
  let active = 0;
  return async function run<T>(task: () => Promise<T>): Promise<T> {
    if (active < max) active++;
    else await new Promise<void>((resolve) => waiting.push(resolve));
    try {
      return await task();
    } finally {
      const next = waiting.shift();
      if (next) next();
      else active--;
    }
  };
}
