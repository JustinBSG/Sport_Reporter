import fs from 'node:fs';
import { Resvg, type ResvgRenderOptions } from '@resvg/resvg-js';

export interface ResvgFontConfig {
  loadSystemFonts: boolean;
  fontFiles?: string[];
  defaultFontFamily: string;
}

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

export function svgToPngBuffer(svg: string): Buffer {
  const resvg = new Resvg(svg, RESVG_RENDER_OPTIONS);
  return resvg.render().asPng();
}
