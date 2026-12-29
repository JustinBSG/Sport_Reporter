import { fork, type ChildProcess } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import type { Resvg as ResvgCtor, ResvgRenderOptions } from '@resvg/resvg-js';

export interface ResvgFontConfig {
  loadSystemFonts: boolean;
  fontFiles?: string[];
  defaultFontFamily: string;
}

export interface SvgWorkerRequest {
  id: number;
  svg: string;
}

export type SvgWorkerResponse =
  | { id: number; pid: number; pngBase64: string }
  | { id: number; pid: number; error: string };

export const DEFAULT_SVG_WORKER_IDLE_MS = 20_000;
const DEFAULT_RENDER_TIMEOUT_MS = 30_000;
const SHUTDOWN_FORCE_KILL_MS = 1_000;

const FONT_FILE_CANDIDATES: ReadonlyArray<{ family: string; files: readonly string[] }> = [
  {
    family: 'DejaVu Sans',
    files: [
      '/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf',
      '/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf',
    ],
  },
  {
    family: 'Liberation Sans',
    files: [
      '/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf',
      '/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf',
    ],
  },
  {
    family: 'Arial',
    files: ['C:/Windows/Fonts/arial.ttf', 'C:/Windows/Fonts/arialbd.ttf'],
  },
  {
    family: 'Arial',
    files: [
      '/System/Library/Fonts/Supplemental/Arial.ttf',
      '/System/Library/Fonts/Supplemental/Arial Bold.ttf',
    ],
  },
];

function detectResvgFontConfig(): ResvgFontConfig {
  for (const group of FONT_FILE_CANDIDATES) {
    const existing = group.files.filter((filePath) => fs.existsSync(filePath));
    if (existing.length > 0) {
      return {
        loadSystemFonts: false,
        fontFiles: existing,
        defaultFontFamily: group.family,
      };
    }
  }
  return {
    loadSystemFonts: true,
    defaultFontFamily: 'DejaVu Sans',
  };
}

export const RESVG_FONT_CONFIG = detectResvgFontConfig();

const RESVG_RENDER_OPTIONS: ResvgRenderOptions = {
  fitTo: { mode: 'original' },
  font: RESVG_FONT_CONFIG,
};

const XML_ESCAPE_TEST_RE = /[&<>"']/;
const XML_ESCAPE_RE = /[&<>"']/g;
const XML_ENTITY_MAP: Record<string, string> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&apos;',
};

export function escapeXml(raw: string): string {
  if (!XML_ESCAPE_TEST_RE.test(raw)) {
    return raw;
  }
  return raw.replace(XML_ESCAPE_RE, (ch) => XML_ENTITY_MAP[ch] ?? ch);
}

const requireFromHere = createRequire(import.meta.url);
let cachedResvgCtor: typeof ResvgCtor | null = null;

function loadResvgSync(): typeof ResvgCtor {
  if (!cachedResvgCtor) {
    const mod = requireFromHere('@resvg/resvg-js') as { Resvg: typeof ResvgCtor };
    cachedResvgCtor = mod.Resvg;
  }
  return cachedResvgCtor;
}

export function svgToPngBuffer(svg: string): Buffer {
  const Resvg = loadResvgSync();
  const resvg = new Resvg(svg, RESVG_RENDER_OPTIONS);
  return resvg.render().asPng();
}

interface PendingJob {
  id: number;
  svg: string;
  attempts: number;
  resolve: (buf: Buffer) => void;
  reject: (err: Error) => void;
}

let nextRequestId = 1;
let worker: ChildProcess | null = null;
let activeJob: PendingJob | null = null;
let activeTimer: NodeJS.Timeout | null = null;
const jobQueue: PendingJob[] = [];
let workerIdleMsOverride: number | undefined;
let workerShuttingDown = false;

export function setSvgWorkerIdleMsForTesting(idleMs: number | undefined): void {
  workerIdleMsOverride = idleMs;
}

export function getSvgWorkerPid(): number | null {
  return worker && worker.exitCode === null && worker.signalCode === null ? (worker.pid ?? null) : null;
}

export function resolveSvgWorkerIdleMs(): number {
  if (workerIdleMsOverride !== undefined && Number.isFinite(workerIdleMsOverride) && workerIdleMsOverride > 0) {
    return Math.floor(workerIdleMsOverride);
  }
  const raw = process.env.SVG_WORKER_IDLE_MS;
  if (raw !== undefined) {
    const parsed = Number.parseInt(raw, 10);
    if (Number.isFinite(parsed) && parsed > 0) {
      return parsed;
    }
  }
  return DEFAULT_SVG_WORKER_IDLE_MS;
}

function isSvgWorkerResponse(msg: unknown): msg is SvgWorkerResponse {
  if (typeof msg !== 'object' || msg === null) {
    return false;
  }
  const rec = msg as Record<string, unknown>;
  if (typeof rec.id !== 'number' || typeof rec.pid !== 'number') {
    return false;
  }
  return typeof rec.pngBase64 === 'string' || typeof rec.error === 'string';
}

function clearActiveTimer(): void {
  if (activeTimer) {
    clearTimeout(activeTimer);
    activeTimer = null;
  }
}

function resolveWorkerLaunch(): { workerPath: string; execArgv: string[] } {
  const currentFile = fileURLToPath(import.meta.url);
  const currentDir = path.dirname(currentFile);
  if (path.extname(currentFile) === '.ts') {
    const tsxEntry = requireFromHere.resolve('tsx');
    return {
      workerPath: path.join(currentDir, 'svgWorker.ts'),
      execArgv: ['--import', pathToFileURL(tsxEntry).href],
    };
  }
  return {
    workerPath: path.join(currentDir, 'svgWorker.js'),
    execArgv: [],
  };
}

function forceTerminate(child: ChildProcess): void {
  if (child.exitCode !== null || child.signalCode !== null) {
    return;
  }
  try {
    child.kill();
  } catch {
    // Process already exited.
  }
}

function ensureWorker(): ChildProcess {
  if (worker && worker.exitCode === null && worker.signalCode === null && worker.connected) {
    return worker;
  }

  const { workerPath, execArgv } = resolveWorkerLaunch();
  const child = fork(workerPath, [], {
    execArgv,
    env: {
      ...process.env,
      SVG_WORKER_IDLE_MS: String(resolveSvgWorkerIdleMs()),
    },
    stdio: ['ignore', 'inherit', 'inherit', 'ipc'],
  });

  worker = child;

  child.on('message', (rawMsg: unknown) => {
    if (worker !== child || !isSvgWorkerResponse(rawMsg)) {
      return;
    }
    const current = activeJob;
    if (!current || current.id !== rawMsg.id) {
      return;
    }
    clearActiveTimer();
    activeJob = null;

    if ('error' in rawMsg) {
      current.reject(new Error(`SVG worker render error: ${rawMsg.error}`));
    } else {
      current.resolve(Buffer.from(rawMsg.pngBase64, 'base64'));
    }

    if (jobQueue.length === 0) {
      child.unref();
    }
    drainQueue();
  });

  child.on('error', (err: Error) => {
    if (worker !== child) {
      return;
    }
    clearActiveTimer();
    const current = activeJob;
    activeJob = null;
    worker = null;
    if (current) {
      current.reject(new Error(`SVG worker process error: ${err.message}`));
    }
    drainQueue();
  });

  child.on('exit', (code: number | null, signal: NodeJS.Signals | null) => {
    if (worker !== child) {
      return;
    }
    clearActiveTimer();
    worker = null;
    const current = activeJob;
    activeJob = null;
    if (current) {
      if (code === 0 && !workerShuttingDown && current.attempts < 2) {
        // Worker hit its idle exit right as the next request was dispatched; retry once on a fresh worker.
        jobQueue.unshift(current);
      } else {
        const detail = signal ? `signal ${signal}` : `code ${String(code)}`;
        current.reject(new Error(`SVG worker exited unexpectedly (${detail})`));
      }
    }
    if (!workerShuttingDown) {
      drainQueue();
    }
  });

  return child;
}

function drainQueue(): void {
  if (workerShuttingDown || activeJob !== null || jobQueue.length === 0) {
    return;
  }

  const job = jobQueue.shift()!;
  let child: ChildProcess;
  try {
    child = ensureWorker();
  } catch (err) {
    job.reject(err instanceof Error ? err : new Error(String(err)));
    drainQueue();
    return;
  }

  job.attempts += 1;
  activeJob = job;
  child.ref();

  activeTimer = setTimeout(() => {
    if (activeJob !== job) {
      return;
    }
    clearActiveTimer();
    activeJob = null;
    if (worker === child) {
      worker = null;
    }
    forceTerminate(child);
    job.reject(new Error(`SVG worker render timed out after ${DEFAULT_RENDER_TIMEOUT_MS}ms`));
    drainQueue();
  }, DEFAULT_RENDER_TIMEOUT_MS);

  const payload: SvgWorkerRequest = { id: job.id, svg: job.svg };
  try {
    child.send(payload, (err: Error | null) => {
      if (!err || activeJob !== job) {
        return;
      }
      clearActiveTimer();
      activeJob = null;
      if (worker === child) {
        worker = null;
      }
      if (!workerShuttingDown && job.attempts < 2) {
        jobQueue.unshift(job);
      } else {
        job.reject(new Error(`Failed dispatching SVG render job: ${err.message}`));
      }
      forceTerminate(child);
      drainQueue();
    });
  } catch (err) {
    clearActiveTimer();
    activeJob = null;
    if (worker === child) {
      worker = null;
    }
    if (!workerShuttingDown && job.attempts < 2) {
      jobQueue.unshift(job);
    } else {
      job.reject(err instanceof Error ? err : new Error(String(err)));
    }
    forceTerminate(child);
    drainQueue();
  }
}

export function svgToPngBufferAsync(svg: string): Promise<Buffer> {
  return new Promise<Buffer>((resolve, reject) => {
    const id = nextRequestId;
    nextRequestId += 1;
    jobQueue.push({ id, svg, attempts: 0, resolve, reject });
    drainQueue();
  });
}

export async function shutdownSvgWorker(): Promise<void> {
  workerShuttingDown = true;
  clearActiveTimer();

  const shutdownErr = new Error('SVG worker shut down');
  if (activeJob) {
    const current = activeJob;
    activeJob = null;
    current.reject(shutdownErr);
  }
  while (jobQueue.length > 0) {
    jobQueue.shift()!.reject(shutdownErr);
  }

  const child = worker;
  worker = null;

  try {
    if (!child || child.exitCode !== null || child.signalCode !== null) {
      return;
    }

    await new Promise<void>((resolve) => {
      let settled = false;
      const done = () => {
        if (settled) return;
        settled = true;
        clearTimeout(forceTimer);
        resolve();
      };

      const forceTimer = setTimeout(() => {
        forceTerminate(child);
        done();
      }, SHUTDOWN_FORCE_KILL_MS);
      forceTimer.unref();

      child.ref();
      child.once('exit', done);
      child.once('error', done);

      try {
        if (child.connected) {
          child.disconnect();
        } else {
          forceTerminate(child);
        }
      } catch {
        forceTerminate(child);
      }
    });
  } finally {
    workerShuttingDown = false;
  }
}
