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

export async function fetchJson(
  url: string,
  options: FetchJsonOptions = {}
): Promise<unknown> {
  const timeoutMs = options.timeoutMs ?? 10_000;
  const maxRetries = options.maxRetries ?? 3;
  const baseDelayMs = options.baseDelayMs ?? 500;
  const headers: Record<string, string> = {
    'User-Agent': DEFAULT_USER_AGENT,
    Accept: 'application/json',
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

      return (await response.json()) as unknown;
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
