import { Resvg, type ResvgRenderOptions } from '@resvg/resvg-js';
import {
  DEFAULT_SVG_WORKER_IDLE_MS,
  RESVG_FONT_CONFIG,
  type SvgWorkerRequest,
  type SvgWorkerResponse,
} from './svgRenderer.js';

const RESVG_RENDER_OPTIONS: ResvgRenderOptions = {
  fitTo: { mode: 'original' },
  font: RESVG_FONT_CONFIG,
};

function parseIdleMs(): number {
  const raw = process.env.SVG_WORKER_IDLE_MS;
  if (raw !== undefined) {
    const parsed = Number.parseInt(raw, 10);
    if (Number.isFinite(parsed) && parsed > 0) {
      return parsed;
    }
  }
  return DEFAULT_SVG_WORKER_IDLE_MS;
}

function isSvgWorkerRequest(msg: unknown): msg is SvgWorkerRequest {
  if (typeof msg !== 'object' || msg === null) {
    return false;
  }
  const rec = msg as Record<string, unknown>;
  return typeof rec.id === 'number' && typeof rec.svg === 'string';
}

const idleMs = parseIdleMs();
let idleTimer: NodeJS.Timeout | null = null;
let exiting = false;

function clearIdleTimer(): void {
  if (idleTimer) {
    clearTimeout(idleTimer);
    idleTimer = null;
  }
}

function scheduleIdleExit(): void {
  if (exiting) {
    return;
  }
  clearIdleTimer();
  idleTimer = setTimeout(() => {
    exiting = true;
    process.exit(0);
  }, idleMs);
}

function sendResponse(response: SvgWorkerResponse): void {
  if (typeof process.send === 'function' && process.connected) {
    process.send(response);
  }
}

process.once('disconnect', () => {
  exiting = true;
  clearIdleTimer();
  process.exit(0);
});

process.on('message', (rawMsg: unknown) => {
  if (exiting || !isSvgWorkerRequest(rawMsg)) {
    return;
  }
  clearIdleTimer();
  try {
    const resvg = new Resvg(rawMsg.svg, RESVG_RENDER_OPTIONS);
    const png = resvg.render().asPng();
    sendResponse({
      id: rawMsg.id,
      pid: process.pid,
      pngBase64: png.toString('base64'),
    });
  } catch (err) {
    sendResponse({
      id: rawMsg.id,
      pid: process.pid,
      error: err instanceof Error ? err.message : String(err),
    });
  } finally {
    scheduleIdleExit();
  }
});

scheduleIdleExit();
