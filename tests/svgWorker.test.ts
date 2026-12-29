import { execFile } from 'node:child_process';
import { createRequire } from 'node:module';
import { pathToFileURL } from 'node:url';
import { promisify } from 'node:util';
import { afterEach, describe, expect, it } from 'vitest';
import {
  RESVG_FONT_CONFIG,
  getSvgWorkerPid,
  setSvgWorkerIdleMsForTesting,
  shutdownSvgWorker,
  svgToPngBufferAsync,
} from '../src/core/svgRenderer.js';

const execFileAsync = promisify(execFile);
const requireFromTest = createRequire(import.meta.url);

const SAMPLE_SVG_A = `<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60"><rect width="120" height="60" fill="#1e2124"/><text x="60" y="36" text-anchor="middle" font-family="DejaVu Sans, Arial, Helvetica, sans-serif" font-size="16" font-weight="700" fill="#f2f3f5">ALPHA</text></svg>`;
const SAMPLE_SVG_B = `<svg xmlns="http://www.w3.org/2000/svg" width="140" height="80"><rect width="140" height="80" fill="#37003c"/><circle cx="70" cy="40" r="24" fill="#ef1c2e"/></svg>`;

function isPidAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

async function waitForPidExit(pid: number, timeoutMs: number): Promise<boolean> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (!isPidAlive(pid) && getSvgWorkerPid() === null) {
      return true;
    }
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
  return !isPidAlive(pid) && getSvgWorkerPid() === null;
}

describe('svgWorker isolation', () => {
  afterEach(async () => {
    setSvgWorkerIdleMsForTesting(undefined);
    await shutdownSvgWorker();
  });

  it('returns PNG bytes identical to direct Resvg rendering', async () => {
    const { Resvg } = requireFromTest('@resvg/resvg-js') as typeof import('@resvg/resvg-js');
    const expected = new Resvg(SAMPLE_SVG_A, {
      fitTo: { mode: 'original' },
      font: RESVG_FONT_CONFIG,
    })
      .render()
      .asPng();

    const actual = await svgToPngBufferAsync(SAMPLE_SVG_A);
    expect(actual.equals(expected)).toBe(true);
  });

  it('reuses the same child worker PID for consecutive and concurrent renders', async () => {
    const { Resvg } = requireFromTest('@resvg/resvg-js') as typeof import('@resvg/resvg-js');
    const expectedA = new Resvg(SAMPLE_SVG_A, {
      fitTo: { mode: 'original' },
      font: RESVG_FONT_CONFIG,
    })
      .render()
      .asPng();
    const expectedB = new Resvg(SAMPLE_SVG_B, {
      fitTo: { mode: 'original' },
      font: RESVG_FONT_CONFIG,
    })
      .render()
      .asPng();

    const first = await svgToPngBufferAsync(SAMPLE_SVG_A);
    const pid1 = getSvgWorkerPid();
    expect(pid1).not.toBeNull();
    expect(first.equals(expectedA)).toBe(true);

    const [second, third] = await Promise.all([
      svgToPngBufferAsync(SAMPLE_SVG_B),
      svgToPngBufferAsync(SAMPLE_SVG_A),
    ]);
    const pid2 = getSvgWorkerPid();
    expect(pid2).toBe(pid1);
    expect(second.equals(expectedB)).toBe(true);
    expect(third.equals(expectedA)).toBe(true);
  });

  it('exits after configurable idle timeout and respawns cleanly with a new PID', async () => {
    setSvgWorkerIdleMsForTesting(150);

    const first = await svgToPngBufferAsync(SAMPLE_SVG_A);
    expect(first.subarray(0, 8).toString('hex')).toBe('89504e470d0a1a0a');
    const firstPid = getSvgWorkerPid();
    expect(firstPid).not.toBeNull();

    const exited = await waitForPidExit(firstPid!, 3_000);
    expect(exited).toBe(true);

    const second = await svgToPngBufferAsync(SAMPLE_SVG_B);
    expect(second.subarray(0, 8).toString('hex')).toBe('89504e470d0a1a0a');
    const secondPid = getSvgWorkerPid();
    expect(secondPid).not.toBeNull();
    expect(secondPid).not.toBe(firstPid);
  });

  it('rejects malformed SVG errors and recovers for the next valid render', async () => {
    await expect(svgToPngBufferAsync('<svg><unclosed>')).rejects.toThrow(/SVG worker render error/i);
    const valid = await svgToPngBufferAsync(SAMPLE_SVG_B);
    expect(valid.subarray(0, 8).toString('hex')).toBe('89504e470d0a1a0a');
  });

  it('never loads @resvg/resvg-js into the main process when only using svgToPngBufferAsync', async () => {
    const tsxEntry = pathToFileURL(requireFromTest.resolve('tsx')).href;
    const rendererUrl = pathToFileURL(`${process.cwd()}/src/core/svgRenderer.ts`).href;
    const script = `
      import { createRequire } from 'node:module';
      const req = createRequire(import.meta.url);
      const { svgToPngBufferAsync, shutdownSvgWorker, getSvgWorkerPid } = await import(${JSON.stringify(rendererUrl)});
      const png = await svgToPngBufferAsync(${JSON.stringify(SAMPLE_SVG_A)});
      const workerPid = getSvgWorkerPid();
      const cacheKeys = Object.keys(req.cache).filter((k) => k.toLowerCase().includes('resvg'));
      const sharedObjects = (process.report?.getReport?.()?.sharedObjects ?? []).filter((s) =>
        String(s).toLowerCase().includes('resvg')
      );
      await shutdownSvgWorker();
      process.stdout.write(JSON.stringify({
        pngHeader: png.subarray(0, 8).toString('hex'),
        workerPid,
        parentPid: process.pid,
        cacheKeys,
        sharedObjects,
      }));
    `;

    const { stdout } = await execFileAsync(
      process.execPath,
      ['--import', tsxEntry, '--input-type=module', '-e', script],
      { cwd: process.cwd(), timeout: 15_000 }
    );
    const result = JSON.parse(stdout) as {
      pngHeader: string;
      workerPid: number | null;
      parentPid: number;
      cacheKeys: string[];
      sharedObjects: string[];
    };
    expect(result.pngHeader).toBe('89504e470d0a1a0a');
    expect(result.workerPid).not.toBeNull();
    expect(result.workerPid).not.toBe(result.parentPid);
    expect(result.cacheKeys).toEqual([]);
    expect(result.sharedObjects).toEqual([]);
  });
});
