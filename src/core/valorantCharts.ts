import { escapeXml, svgToPngBuffer, svgToPngBufferAsync } from './svgRenderer.js';
import {
  createEmptyValorantChartAssets,
  type ValorantChartAssetBundle,
} from '../providers/valorant/valorantAssets.js';
import {
  computeValorantMapMvp,
  type ValorantMapSummary,
  type ValorantPlayerMapStat,
  type ValorantRoundOutcome,
  type ValorantSeriesSummary,
} from '../providers/valorant/valorantSeriesSummary.js';

const FONT = 'DejaVu Sans, Arial, Helvetica, sans-serif';
const OUTER_BG = '#0a0a09';
const HEADER_BG = '#060606';
const SURFACE = '#141414';
const ROW_DARK = '#0b0b0b';
const ROW_CENTER = '#171716';
const PURE_BLACK = '#000000';
const GOLD = '#c5b283';
const GOLD_DIM = '#8a7a56';
const WHITE = '#ffffff';
const MUTED = '#9e9788';
const SUBTLE = '#746d5f';
const RULE = '#2b2924';
const HEADER_RULE = '#4a4335';
const DIVIDER_BAR = '#b7b1a4';

function normalizeLookup(raw: string): string {
  return raw.toLowerCase().replace(/[^a-z0-9]/g, '');
}

function sortPlayersForBoard(players: readonly ValorantPlayerMapStat[]): ValorantPlayerMapStat[] {
  return [...players].sort(
    (a, b) => b.acs - a.acs || (b.rating ?? 0) - (a.rating ?? 0) || b.kills - a.kills
  );
}

function formatNumberOrDash(val: number | null, suffix = ''): string {
  if (val === null || !Number.isFinite(val)) {
    return '—';
  }
  return `${val}${suffix}`;
}

function formatDecimalOneOrDash(val: number | null, suffix = ''): string {
  if (val === null || !Number.isFinite(val)) {
    return '—';
  }
  return `${val.toFixed(1)}${suffix}`;
}

function renderVctSparkSvg(cx: number, cy: number, scale: number, color = WHITE): string {
  return `<g transform="translate(${cx.toFixed(1)},${cy.toFixed(1)}) scale(${scale.toFixed(2)})"><polygon points="-32,-11 -24,-18 -6,0 -24,18 -32,11 -20,0" fill="${color}"/><polygon points="32,-11 24,-18 6,0 24,18 32,11 20,0" fill="${color}"/><polygon points="-16,-31 -7,-31 0,-11 -8,-6" fill="${color}"/><polygon points="16,-31 7,-31 0,-11 8,-6" fill="${color}"/><polygon points="-16,31 -7,31 0,11 -8,6" fill="${color}"/><polygon points="16,31 7,31 0,11 8,6" fill="${color}"/></g>`;
}

function renderTeamLogoBox(
  x: number,
  y: number,
  size: number,
  code: string,
  logoUri?: string
): string {
  if (logoUri) {
    return `<image href="${logoUri}" x="${x}" y="${y}" width="${size}" height="${size}" preserveAspectRatio="xMidYMid meet"/>`;
  }
  const label = code.slice(0, 4).toUpperCase();
  const fontSize = Math.max(10, Math.round(size * (label.length >= 4 ? 0.25 : 0.31)));
  return [
    `<rect x="${x}" y="${y}" width="${size}" height="${size}" rx="4" fill="${SURFACE}" stroke="${GOLD_DIM}" stroke-width="1.5"/>`,
    `<text x="${x + size / 2}" y="${y + size / 2 + fontSize * 0.35}" text-anchor="middle" font-family="${FONT}" font-size="${fontSize}" font-weight="700" fill="${WHITE}">${escapeXml(label)}</text>`,
  ].join('\n');
}

function renderRoundMethodIconSvg(
  method: ValorantRoundOutcome['method'],
  cx: number,
  cy: number,
  scale: number,
  color: string,
  cutoutColor: string
): string {
  let inner: string;
  if (method === 'elim') {
    inner = `<path d="M0 -6.2 C3.8 -6.2 6.2 -3.6 6.2 -0.3 C6.2 1.8 5.1 3.3 3.7 4.1 L3.7 6.0 L1.8 6.0 L1.8 4.6 L0.6 4.6 L0.6 6.0 L-0.6 6.0 L-0.6 4.6 L-1.8 4.6 L-1.8 6.0 L-3.7 6.0 L-3.7 4.1 C-5.1 3.3 -6.2 1.8 -6.2 -0.3 C-6.2 -3.6 -3.8 -6.2 0 -6.2 Z" fill="${color}"/><circle cx="-2.3" cy="-0.6" r="1.45" fill="${cutoutColor}"/><circle cx="2.3" cy="-0.6" r="1.45" fill="${cutoutColor}"/><path d="M0 1.0 L0.9 2.7 L-0.9 2.7 Z" fill="${cutoutColor}"/>`;
  } else if (method === 'defuse') {
    inner = `<path d="M-2.2 -6.0 C-4.8 -4.0 -4.8 -0.8 -1.6 0.6 L-4.8 5.6 L-2.6 6.2 L0 1.8 L2.6 6.2 L4.8 5.6 L1.6 0.6 C4.8 -0.8 4.8 -4.0 2.2 -6.0 L1.2 -4.6 C2.7 -3.4 2.5 -1.4 0 -0.8 C-2.5 -1.4 -2.7 -3.4 -1.2 -4.6 Z" fill="${color}"/><circle cx="0" cy="0.3" r="1.1" fill="${cutoutColor}"/>`;
  } else if (method === 'boom') {
    inner = `<polygon points="0,-6.6 1.7,-2.2 6.2,-3.6 2.8,-0.2 6.6,2.2 1.9,2.2 2.4,6.4 0,3.0 -2.4,6.4 -1.9,2.2 -6.6,2.2 -2.8,-0.2 -6.2,-3.6 -1.7,-2.2" fill="${color}"/><circle cx="0" cy="0.1" r="1.5" fill="${cutoutColor}"/>`;
  } else if (method === 'time') {
    inner = `<rect x="-1.8" y="-6.6" width="3.6" height="1.4" rx="0.6" fill="${color}"/><circle cx="0" cy="0.8" r="5.2" fill="none" stroke="${color}" stroke-width="1.7"/><polyline points="0,-2.2 0,0.9 2.6,2.1" fill="none" stroke="${color}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>`;
  } else {
    return `<circle cx="${cx.toFixed(1)}" cy="${cy.toFixed(1)}" r="${(3.4 * scale).toFixed(1)}" fill="${color}"/>`;
  }

  return `<g transform="translate(${cx.toFixed(1)},${cy.toFixed(1)}) scale(${scale.toFixed(2)})">${inner}</g>`;
}

function renderVctStatIconSvg(
  kind: 'firstKills' | 'thrifties' | 'postPlants' | 'clutches',
  cx: number,
  cy: number
): string {
  if (kind === 'firstKills') {
    return `<g transform="translate(${cx},${cy})"><path d="M0 -13 L11 -8 L10 3 L5.5 9.5 L3.5 13 L-3.5 13 L-5.5 9.5 L-10 3 L-11 -8 Z" fill="${GOLD}"/><polygon points="-6.5,-2 -2,-0.5 -2,3.5 -6.5,2.5" fill="${SURFACE}"/><polygon points="6.5,-2 2,-0.5 2,3.5 6.5,2.5" fill="${SURFACE}"/><polygon points="0,3.5 2,7.5 -2,7.5" fill="${SURFACE}"/><rect x="-2.2" y="9.8" width="1.2" height="3.2" fill="${SURFACE}"/><rect x="1.0" y="9.8" width="1.2" height="3.2" fill="${SURFACE}"/></g>`;
  }
  if (kind === 'thrifties') {
    return `<g transform="translate(${cx},${cy})"><circle cx="0" cy="0" r="8.2" fill="none" stroke="${GOLD}" stroke-width="3.6"/><line x1="-6.8" y1="-6.8" x2="-11.5" y2="-11.5" stroke="${GOLD}" stroke-width="3.0" stroke-linecap="square"/><line x1="6.8" y1="-6.8" x2="11.5" y2="-11.5" stroke="${GOLD}" stroke-width="3.0" stroke-linecap="square"/><line x1="-6.8" y1="6.8" x2="-11.5" y2="11.5" stroke="${GOLD}" stroke-width="3.0" stroke-linecap="square"/><line x1="6.8" y1="6.8" x2="11.5" y2="11.5" stroke="${GOLD}" stroke-width="3.0" stroke-linecap="square"/></g>`;
  }
  if (kind === 'postPlants') {
    return `<g transform="translate(${cx},${cy})"><polygon points="-13,-10 13,-10 0,13" fill="${GOLD}"/><circle cx="-4.2" cy="-3.8" r="2.6" fill="${SURFACE}"/><circle cx="4.2" cy="-3.8" r="2.6" fill="${SURFACE}"/><circle cx="0" cy="3.8" r="2.6" fill="${SURFACE}"/><line x1="-1.8" y1="-3.8" x2="1.8" y2="-3.8" stroke="${SURFACE}" stroke-width="1.2"/><line x1="-3.1" y1="-1.5" x2="-1.2" y2="1.7" stroke="${SURFACE}" stroke-width="1.2"/><line x1="3.1" y1="-1.5" x2="1.2" y2="1.7" stroke="${SURFACE}" stroke-width="1.2"/></g>`;
  }
  return `<g transform="translate(${cx},${cy})"><path d="M-12 -3 L-12 -12 L-3 -12" fill="none" stroke="${GOLD}" stroke-width="2.6"/><path d="M12 -3 L12 -12 L3 -12" fill="none" stroke="${GOLD}" stroke-width="2.6"/><path d="M-12 3 L-12 12 L-3 12" fill="none" stroke="${GOLD}" stroke-width="2.6"/><path d="M12 3 L12 12 L3 12" fill="none" stroke="${GOLD}" stroke-width="2.6"/><polygon points="0,-6 6,0 0,6 -6,0" fill="${GOLD}"/><circle cx="0" cy="0" r="2" fill="${SURFACE}"/></g>`;
}

function renderVctHeaderSvg(
  series: ValorantSeriesSummary,
  map: ValorantMapSummary,
  assets: ValorantChartAssetBundle,
  height: number
): string {
  const logoA = assets.teamLogos[series.teamA.id] ?? assets.teamLogos[series.teamA.code];
  const logoB = assets.teamLogos[series.teamB.id] ?? assets.teamLogos[series.teamB.code];
  const logoSize = height >= 136 ? 64 : 58;
  const logoY = Math.round((height - logoSize) / 2);
  const midY = Math.round(height / 2);

  const labelA = map.winnerSide === 'a' ? 'WIN' : map.winnerSide === 'b' ? 'LOSS' : 'LIVE';
  const labelB = map.winnerSide === 'b' ? 'WIN' : map.winnerSide === 'a' ? 'LOSS' : 'LIVE';
  const rawTourney = series.tournamentName.replace(/\s+[—-]\s+.*/, '').trim();
  const tourneyShort = rawTourney.length > 22 ? `${rawTourney.slice(0, 21).trimEnd()}…` : rawTourney;
  const crumb = `${tourneyShort.toUpperCase()} • M${map.mapNumber} • BO${series.bestOf}`;

  return [
    `<rect x="0" y="0" width="1200" height="${height}" fill="${HEADER_BG}"/>`,
    // Center charcoal emblem panel with subtle diagonal gold sheen
    `<rect x="510" y="0" width="180" height="${height}" fill="${SURFACE}"/>`,
    `<line x1="510" y1="${height}" x2="625" y2="0" stroke="${GOLD}" stroke-opacity="0.14" stroke-width="1.5"/>`,
    `<line x1="585" y1="${height}" x2="690" y2="0" stroke="${GOLD}" stroke-opacity="0.10" stroke-width="1"/>`,
    `<line x1="510" y1="0" x2="510" y2="${height}" stroke="${RULE}" stroke-width="1"/>`,
    `<line x1="690" y1="0" x2="690" y2="${height}" stroke="${RULE}" stroke-width="1"/>`,
    // Subtle match breadcrumb
    `<text x="600" y="18" text-anchor="middle" font-family="${FONT}" font-size="8.5" font-weight="600" fill="${SUBTLE}" letter-spacing="0.8">${escapeXml(crumb)}</text>`,
    renderVctSparkSvg(600, midY + 9, height >= 136 ? 0.96 : 0.88, WHITE),
    // Subtle diagonal gold lines across header flanks
    `<line x1="360" y1="${height}" x2="480" y2="0" stroke="${GOLD}" stroke-opacity="0.10" stroke-width="1"/>`,
    `<line x1="720" y1="${height}" x2="840" y2="0" stroke="${GOLD}" stroke-opacity="0.10" stroke-width="1"/>`,
    // Team A block
    renderTeamLogoBox(36, logoY, logoSize, series.teamA.code, logoA),
    `<text x="118" y="${midY + 2}" font-family="${FONT}" font-size="30" font-weight="700" fill="${WHITE}" letter-spacing="1">${escapeXml(series.teamA.code.toUpperCase())}</text>`,
    `<text x="118" y="${midY + 24}" font-family="${FONT}" font-size="13" font-weight="600" fill="${map.winnerSide === 'a' ? WHITE : MUTED}" letter-spacing="1.4">${labelA}</text>`,
    `<text x="476" y="${midY + 22}" text-anchor="end" font-family="${FONT}" font-size="62" font-weight="700" fill="${WHITE}">${map.teamAScore}</text>`,
    // Team B block
    `<text x="724" y="${midY + 22}" text-anchor="start" font-family="${FONT}" font-size="62" font-weight="700" fill="${WHITE}">${map.teamBScore}</text>`,
    `<text x="1082" y="${midY + 2}" text-anchor="end" font-family="${FONT}" font-size="30" font-weight="700" fill="${WHITE}" letter-spacing="1">${escapeXml(series.teamB.code.toUpperCase())}</text>`,
    `<text x="1082" y="${midY + 24}" text-anchor="end" font-family="${FONT}" font-size="13" font-weight="600" fill="${map.winnerSide === 'b' ? WHITE : MUTED}" letter-spacing="1.4">${labelB}</text>`,
    renderTeamLogoBox(1164 - logoSize, logoY, logoSize, series.teamB.code, logoB),
    // Bottom champagne-bronze divider
    `<rect x="0" y="${height}" width="1200" height="2" fill="${HEADER_RULE}"/>`,
  ].join('\n');
}

function renderVerticalMapPanelSvg(
  mapName: string,
  mapSplashUri: string | undefined,
  x: number,
  y: number,
  width: number,
  height: number
): string {
  const clipId = `map-panel-clip-${y}`;
  const bannerH = 46;
  const imgH = height - bannerH;
  const nodes: string[] = [
    `<defs>`,
    `  <linearGradient id="map-fb-${y}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#27241d"/><stop offset="100%" stop-color="#111110"/></linearGradient>`,
    `  <clipPath id="${clipId}"><rect x="${x}" y="${y}" width="${width}" height="${imgH}"/></clipPath>`,
    `</defs>`,
    `<rect x="${x}" y="${y}" width="${width}" height="${imgH}" fill="url(#map-fb-${y})"/>`,
  ];

  if (mapSplashUri) {
    nodes.push(
      `<image href="${mapSplashUri}" x="${x}" y="${y}" width="${width}" height="${imgH}" preserveAspectRatio="xMidYMid slice" clip-path="url(#${clipId})"/>`
    );
  } else {
    nodes.push(
      `<text x="${x + width / 2}" y="${y + imgH / 2}" text-anchor="middle" font-family="${FONT}" font-size="14" font-weight="700" fill="${GOLD_DIM}" letter-spacing="2">MAP</text>`
    );
  }

  const label = mapName.toUpperCase();
  const fontSize = label.length > 9 ? 14 : 17;
  nodes.push(
    `<rect x="${x}" y="${y + imgH}" width="${width}" height="${bannerH}" fill="${GOLD}"/>`,
    `<text x="${x + width / 2}" y="${y + imgH + 29}" text-anchor="middle" font-family="${FONT}" font-size="${fontSize}" font-weight="700" fill="${WHITE}" letter-spacing="2.2">${escapeXml(label)}</text>`,
    `<line x1="${x + width}" y1="${y}" x2="${x + width}" y2="${y + height}" stroke="${RULE}" stroke-width="1"/>`
  );
  return nodes.join('\n');
}

function renderRightVctStripSvg(
  x: number,
  y: number,
  width: number,
  height: number,
  sparkScale: number
): string {
  return [
    `<rect x="${x}" y="${y}" width="${width}" height="${height}" fill="${HEADER_BG}"/>`,
    `<line x1="${x}" y1="${y}" x2="${x}" y2="${y + height}" stroke="${RULE}" stroke-width="1"/>`,
    renderVctSparkSvg(x + width / 2, y + height / 2, sparkScale, WHITE),
  ].join('\n');
}

function renderHorizontalRoundStripSvg(
  map: ValorantMapSummary,
  series: ValorantSeriesSummary,
  assets: ValorantChartAssetBundle,
  x: number,
  y: number,
  width: number
): string {
  const baselineY = y + 20;
  const iconY = y + 44;
  const nodes: string[] = [
    `<line x1="${x}" y1="${baselineY}" x2="${x + width}" y2="${baselineY}" stroke="${WHITE}" stroke-width="2" stroke-opacity="0.85"/>`,
  ];

  const rounds = map.rounds;
  if (rounds.length === 0) {
    nodes.push(
      `<text x="${x + width / 2}" y="${iconY + 4}" text-anchor="middle" font-family="${FONT}" font-size="11.5" fill="${MUTED}">Round-by-round timeline unavailable</text>`
    );
    return nodes.join('\n');
  }

  const shown = rounds.slice(0, 36);
  const totalSlots = shown.length + 1; // +1 for WIN mark
  const slotW = width / totalSlots;
  const iconScale = totalSlots > 28 ? 0.85 : totalSlots > 24 ? 1.0 : 1.18;

  shown.forEach((r, idx) => {
    const cx = x + slotW * (idx + 0.5);
    if (r.roundNumber === 13 || r.roundNumber === 25) {
      const sepX = x + slotW * idx;
      nodes.push(
        `<line x1="${sepX.toFixed(1)}" y1="${baselineY - 12}" x2="${sepX.toFixed(1)}" y2="${iconY + 12}" stroke="${GOLD_DIM}" stroke-width="1.2" stroke-dasharray="2,2"/>`
      );
    }

    const iconColor = r.winnerSide === 'a' ? WHITE : GOLD;
    nodes.push(
      `<text x="${cx.toFixed(1)}" y="${baselineY - 6}" text-anchor="middle" font-family="${FONT}" font-size="${totalSlots > 28 ? 8 : 9}" font-weight="600" fill="${r.winnerSide === 'a' ? WHITE : GOLD}">${r.roundNumber}</text>`,
      renderRoundMethodIconSvg(r.method, cx, iconY, iconScale, iconColor, SURFACE)
    );
  });

  // Final WIN slot
  const winCx = x + slotW * (shown.length + 0.5);
  nodes.push(
    `<text x="${winCx.toFixed(1)}" y="${baselineY - 6}" text-anchor="middle" font-family="${FONT}" font-size="8.5" font-weight="700" fill="${GOLD}">WIN</text>`
  );
  const winTeam =
    map.winnerSide === 'a' ? series.teamA : map.winnerSide === 'b' ? series.teamB : null;
  if (winTeam) {
    const winLogo = assets.teamLogos[winTeam.id] ?? assets.teamLogos[winTeam.code];
    if (winLogo) {
      nodes.push(
        `<image href="${winLogo}" x="${(winCx - 11).toFixed(1)}" y="${(iconY - 11).toFixed(1)}" width="22" height="22" preserveAspectRatio="xMidYMid meet"/>`
      );
    } else {
      nodes.push(
        `<text x="${winCx.toFixed(1)}" y="${iconY + 4}" text-anchor="middle" font-family="${FONT}" font-size="9.5" font-weight="700" fill="${map.winnerSide === 'a' ? WHITE : GOLD}">${escapeXml(winTeam.code.slice(0, 4))}</text>`
      );
    }
  }

  return nodes.join('\n');
}

/**
 * Image #2 — Map Team Stats & Horizontal Round Timeline Card (1200x675)
 */
function buildValorantMapStatsChartSvg(
  series: ValorantSeriesSummary,
  mapNumber: number,
  assets: ValorantChartAssetBundle = createEmptyValorantChartAssets()
): string {
  const WIDTH = 1200;
  const HEIGHT = 675;
  const map = series.maps.find((m) => m.mapNumber === mapNumber) ?? series.maps[0];
  if (!map) {
    throw new Error(`Valorant map ${mapNumber} not found in series ${series.matchId}`);
  }

  const headerH = 140;
  const bodyY = headerH + 2;
  const bodyH = HEIGHT - bodyY;
  const leftW = 192;
  const rightW = 192;
  const centerX = leftW;
  const centerW = WIDTH - leftW - rightW;
  const mapSplash = assets.mapSplashes[normalizeLookup(map.mapName)];

  const ts = map.teamStats;
  const postPlantA =
    ts.teamAPostPlantWins !== null && ts.teamAPlants !== null
      ? `${ts.teamAPostPlantWins} / ${ts.teamAPlants}`
      : '—';
  const postPlantB =
    ts.teamBPostPlantWins !== null && ts.teamBPlants !== null
      ? `${ts.teamBPostPlantWins} / ${ts.teamBPlants}`
      : '—';

  const rows: Array<{
    kind: 'firstKills' | 'thrifties' | 'postPlants' | 'clutches';
    label: string;
    valA: string;
    valB: string;
  }> = [
    {
      kind: 'firstKills',
      label: 'FIRST KILLS',
      valA: String(ts.teamAFirstKills),
      valB: String(ts.teamBFirstKills),
    },
    {
      kind: 'thrifties',
      label: 'THRIFTIES',
      valA: formatNumberOrDash(ts.teamAThrifties),
      valB: formatNumberOrDash(ts.teamBThrifties),
    },
    {
      kind: 'postPlants',
      label: 'POST PLANTS',
      valA: postPlantA,
      valB: postPlantB,
    },
    {
      kind: 'clutches',
      label: 'CLUTCHES',
      valA: formatNumberOrDash(ts.teamAClutches),
      valB: formatNumberOrDash(ts.teamBClutches),
    },
  ];

  const nodes: string[] = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    `<rect width="${WIDTH}" height="${HEIGHT}" fill="${OUTER_BG}"/>`,
    renderVctHeaderSvg(series, map, assets, headerH),
    // Center matte charcoal surface with subtle diagonal gold geometric accents
    `<rect x="${centerX}" y="${bodyY}" width="${centerW}" height="${bodyH}" fill="${SURFACE}"/>`,
    `<line x1="${centerX + 40}" y1="${HEIGHT}" x2="${centerX + 240}" y2="${bodyY}" stroke="${GOLD}" stroke-opacity="0.09" stroke-width="1.5"/>`,
    `<line x1="${centerX + 540}" y1="${HEIGHT}" x2="${centerX + 770}" y2="${bodyY}" stroke="${GOLD}" stroke-opacity="0.09" stroke-width="1.5"/>`,
    `<line x1="${centerX + 610}" y1="${HEIGHT}" x2="${centerX + 816}" y2="${bodyY + 120}" stroke="${GOLD}" stroke-opacity="0.06" stroke-width="1"/>`,
    renderVerticalMapPanelSvg(map.mapName, mapSplash, 0, bodyY, leftW, bodyH),
    renderRightVctStripSvg(WIDTH - rightW, bodyY, rightW, bodyH, 1.85),
  ];

  const rowYs = [228, 324, 420, 516];
  rows.forEach((row, idx) => {
    const ry = rowYs[idx]!;
    const numFontSize = row.valA.includes('/') || row.valB.includes('/') ? 44 : 50;
    nodes.push(
      `<text x="492" y="${ry + 12}" text-anchor="end" font-family="${FONT}" font-size="${numFontSize}" font-weight="700" fill="${WHITE}">${escapeXml(row.valA)}</text>`,
      renderVctStatIconSvg(row.kind, 600, ry - 14),
      `<text x="600" y="${ry + 22}" text-anchor="middle" font-family="${FONT}" font-size="13.5" font-weight="700" fill="${WHITE}" letter-spacing="1.2">${escapeXml(row.label)}</text>`,
      `<text x="708" y="${ry + 12}" text-anchor="start" font-family="${FONT}" font-size="${numFontSize}" font-weight="700" fill="${GOLD}">${escapeXml(row.valB)}</text>`
    );
  });

  // Bottom horizontal round timeline strip inside center panel
  nodes.push(
    renderHorizontalRoundStripSvg(map, series, assets, centerX + 18, 594, centerW - 36),
    `</svg>`
  );

  return nodes.join('\n');
}

export function renderValorantMapStatsChartPng(
  series: ValorantSeriesSummary,
  mapNumber: number,
  assets: ValorantChartAssetBundle = createEmptyValorantChartAssets()
): Buffer {
  return svgToPngBuffer(buildValorantMapStatsChartSvg(series, mapNumber, assets));
}

export async function renderValorantMapStatsChartPngAsync(
  series: ValorantSeriesSummary,
  mapNumber: number,
  assets: ValorantChartAssetBundle = createEmptyValorantChartAssets()
): Promise<Buffer> {
  return svgToPngBufferAsync(buildValorantMapStatsChartSvg(series, mapNumber, assets));
}

/**
 * Image #3 — Map Player Scoreboard Comparison Card (1200x675)
 */
function buildValorantMapDataChartSvg(
  series: ValorantSeriesSummary,
  mapNumber: number,
  assets: ValorantChartAssetBundle = createEmptyValorantChartAssets()
): string {
  const WIDTH = 1200;
  const HEIGHT = 675;
  const map = series.maps.find((m) => m.mapNumber === mapNumber) ?? series.maps[0];
  if (!map) {
    throw new Error(`Valorant map ${mapNumber} not found in series ${series.matchId}`);
  }

  const headerH = 126;
  const mvpY = headerH + 2;
  const mvpH = 190;
  const lowerY = mvpY + mvpH + 2;
  const lowerH = HEIGHT - lowerY;
  const leftW = 192;
  const rightW = 192;
  const centerBandX = 510;
  const centerBandW = 180;

  const sortedA = sortPlayersForBoard(map.teamAPlayers);
  const sortedB = sortPlayersForBoard(map.teamBPlayers);
  const mvpA = sortedA[0];
  const mvpB = sortedB[0];
  const restA = sortedA.slice(1, 5);
  const restB = sortedB.slice(1, 5);
  const mapSplash = assets.mapSplashes[normalizeLookup(map.mapName)];

  const nodes: string[] = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    `<defs>`,
    `  <linearGradient id="hero-scrim-l" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#000000" stop-opacity="0"/><stop offset="60%" stop-color="#000000" stop-opacity="0.18"/><stop offset="100%" stop-color="#000000" stop-opacity="0.82"/></linearGradient>`,
    `  <clipPath id="hero-clip-l"><rect x="0" y="${mvpY}" width="510" height="${mvpH}"/></clipPath>`,
    `  <clipPath id="hero-clip-r"><rect x="690" y="${mvpY}" width="510" height="${mvpH}"/></clipPath>`,
    `</defs>`,
    `<rect width="${WIDTH}" height="${HEIGHT}" fill="${OUTER_BG}"/>`,
    renderVctHeaderSvg(series, map, assets, headerH),
    // MVP 1v1 hero row backgrounds
    `<rect x="0" y="${mvpY}" width="510" height="${mvpH}" fill="${ROW_DARK}"/>`,
    `<rect x="${centerBandX}" y="${mvpY}" width="${centerBandW}" height="${mvpH}" fill="${SURFACE}"/>`,
    `<rect x="690" y="${mvpY}" width="510" height="${mvpH}" fill="${ROW_DARK}"/>`,
    `<line x1="${centerBandX}" y1="${mvpY}" x2="${centerBandX}" y2="${mvpY + mvpH}" stroke="${RULE}" stroke-width="1"/>`,
    `<line x1="${centerBandX + centerBandW}" y1="${mvpY}" x2="${centerBandX + centerBandW}" y2="${mvpY + mvpH}" stroke="${RULE}" stroke-width="1"/>`,
    // Center MVP comparison labels
    `<text x="600" y="${mvpY + 56}" text-anchor="middle" font-family="${FONT}" font-size="14" font-weight="700" fill="${MUTED}" letter-spacing="1.2">KD</text>`,
    `<text x="600" y="${mvpY + 106}" text-anchor="middle" font-family="${FONT}" font-size="14" font-weight="700" fill="${MUTED}" letter-spacing="1.2">ACS</text>`,
    `<text x="600" y="${mvpY + 156}" text-anchor="middle" font-family="${FONT}" font-size="14" font-weight="700" fill="${MUTED}" letter-spacing="1.2">FIRST KILLS</text>`,
  ];

  if (mvpA) {
    const fullA = assets.agentPortraits[normalizeLookup(mvpA.agent)];
    const iconA = assets.agentIcons[normalizeLookup(mvpA.agent)];
    if (fullA) {
      nodes.push(
        `<image href="${fullA}" x="18" y="${mvpY - 12}" width="460" height="420" preserveAspectRatio="xMidYMin meet" clip-path="url(#hero-clip-l)"/>`,
        `<rect x="0" y="${mvpY}" width="420" height="${mvpH}" fill="url(#hero-scrim-l)" clip-path="url(#hero-clip-l)"/>`
      );
    } else if (iconA) {
      nodes.push(
        `<image href="${iconA}" x="148" y="${mvpY}" width="190" height="190" preserveAspectRatio="xMidYMid meet" clip-path="url(#hero-clip-l)"/>`,
        `<rect x="0" y="${mvpY}" width="380" height="${mvpH}" fill="url(#hero-scrim-l)" clip-path="url(#hero-clip-l)"/>`
      );
    }
    const ignSize = mvpA.ign.length > 10 ? 22 : 28;
    nodes.push(
      `<rect x="0" y="${mvpY + 10}" width="82" height="28" fill="${GOLD}"/>`,
      `<text x="41" y="${mvpY + 29}" text-anchor="middle" font-family="${FONT}" font-size="14" font-weight="700" fill="${WHITE}" letter-spacing="1.2">MVP</text>`,
      `<text x="26" y="${mvpY + 144}" font-family="${FONT}" font-size="12.5" font-weight="600" fill="${GOLD}" letter-spacing="1.2">${escapeXml(mvpA.agent.toUpperCase())}</text>`,
      `<text x="26" y="${mvpY + 174}" font-family="${FONT}" font-size="${ignSize}" font-weight="700" fill="${WHITE}">${escapeXml(mvpA.ign.slice(0, 14).toUpperCase())}</text>`,
      `<text x="488" y="${mvpY + 60}" text-anchor="end" font-family="${FONT}" font-size="30" font-weight="700" fill="${WHITE}">${mvpA.kills}/${mvpA.deaths}</text>`,
      `<text x="488" y="${mvpY + 110}" text-anchor="end" font-family="${FONT}" font-size="30" font-weight="700" fill="${WHITE}">${mvpA.acs}</text>`,
      `<text x="488" y="${mvpY + 160}" text-anchor="end" font-family="${FONT}" font-size="30" font-weight="700" fill="${WHITE}">${mvpA.firstKills}</text>`
    );
  }

  if (mvpB) {
    const fullB = assets.agentPortraits[normalizeLookup(mvpB.agent)];
    const iconB = assets.agentIcons[normalizeLookup(mvpB.agent)];
    if (fullB) {
      nodes.push(
        `<image href="${fullB}" x="722" y="${mvpY - 12}" width="460" height="420" preserveAspectRatio="xMidYMin meet" clip-path="url(#hero-clip-r)"/>`,
        `<rect x="780" y="${mvpY}" width="420" height="${mvpH}" fill="url(#hero-scrim-l)" clip-path="url(#hero-clip-r)"/>`
      );
    } else if (iconB) {
      nodes.push(
        `<image href="${iconB}" x="862" y="${mvpY}" width="190" height="190" preserveAspectRatio="xMidYMid meet" clip-path="url(#hero-clip-r)"/>`,
        `<rect x="820" y="${mvpY}" width="380" height="${mvpH}" fill="url(#hero-scrim-l)" clip-path="url(#hero-clip-r)"/>`
      );
    }
    const ignSize = mvpB.ign.length > 10 ? 22 : 28;
    nodes.push(
      `<rect x="1118" y="${mvpY + 10}" width="82" height="28" fill="${GOLD}"/>`,
      `<text x="1159" y="${mvpY + 29}" text-anchor="middle" font-family="${FONT}" font-size="14" font-weight="700" fill="${WHITE}" letter-spacing="1.2">MVP</text>`,
      `<text x="1174" y="${mvpY + 144}" text-anchor="end" font-family="${FONT}" font-size="12.5" font-weight="600" fill="${GOLD}" letter-spacing="1.2">${escapeXml(mvpB.agent.toUpperCase())}</text>`,
      `<text x="1174" y="${mvpY + 174}" text-anchor="end" font-family="${FONT}" font-size="${ignSize}" font-weight="700" fill="${WHITE}">${escapeXml(mvpB.ign.slice(0, 14).toUpperCase())}</text>`,
      `<text x="712" y="${mvpY + 60}" text-anchor="start" font-family="${FONT}" font-size="30" font-weight="700" fill="${WHITE}">${mvpB.kills}/${mvpB.deaths}</text>`,
      `<text x="712" y="${mvpY + 110}" text-anchor="start" font-family="${FONT}" font-size="30" font-weight="700" fill="${WHITE}">${mvpB.acs}</text>`,
      `<text x="712" y="${mvpY + 160}" text-anchor="start" font-family="${FONT}" font-size="30" font-weight="700" fill="${WHITE}">${mvpB.firstKills}</text>`
    );
  }

  // Horizontal rule between MVP hero row and 4v4 table
  nodes.push(`<rect x="0" y="${lowerY - 2}" width="1200" height="2" fill="${HEADER_RULE}"/>`);

  // Lower section: left vertical map panel, right black VCT strip, center 4v4 rows
  nodes.push(
    `<rect x="${leftW}" y="${lowerY}" width="${WIDTH - leftW - rightW}" height="${lowerH}" fill="${ROW_DARK}"/>`,
    `<rect x="${centerBandX}" y="${lowerY}" width="${centerBandW}" height="${lowerH}" fill="${SURFACE}"/>`,
    `<line x1="${centerBandX}" y1="${lowerY}" x2="${centerBandX}" y2="${HEIGHT}" stroke="${RULE}" stroke-width="1"/>`,
    `<line x1="${centerBandX + centerBandW}" y1="${lowerY}" x2="${centerBandX + centerBandW}" y2="${HEIGHT}" stroke="${RULE}" stroke-width="1"/>`,
    renderVerticalMapPanelSvg(map.mapName, mapSplash, 0, lowerY, leftW, lowerH),
    renderRightVctStripSvg(WIDTH - rightW, lowerY, rightW, lowerH, 1.85)
  );

  const rowH = lowerH / 4;
  for (let i = 0; i < 4; i += 1) {
    const ry = lowerY + i * rowH;
    const pA = restA[i];
    const pB = restB[i];

    if (i > 0) {
      nodes.push(
        `<line x1="${leftW}" y1="${ry}" x2="${WIDTH - rightW}" y2="${ry}" stroke="${RULE}" stroke-width="1"/>`
      );
    }

    // Center KD / ACS labels
    nodes.push(
      `<text x="600" y="${ry + 34}" text-anchor="middle" font-family="${FONT}" font-size="11.5" font-weight="700" fill="${MUTED}" letter-spacing="1.2">KD</text>`,
      `<text x="600" y="${ry + 66}" text-anchor="middle" font-family="${FONT}" font-size="11.5" font-weight="700" fill="${MUTED}" letter-spacing="1.2">ACS</text>`
    );

    if (pA) {
      const iconA = assets.agentIcons[normalizeLookup(pA.agent)];
      const iconSize = Math.floor(rowH) - 4;
      if (iconA) {
        nodes.push(
          `<rect x="${leftW + 2}" y="${ry + 2}" width="${iconSize}" height="${iconSize}" fill="#1a1917"/>`,
          `<image href="${iconA}" x="${leftW + 2}" y="${ry + 2}" width="${iconSize}" height="${iconSize}" preserveAspectRatio="xMidYMid slice"/>`
        );
      } else {
        nodes.push(
          `<rect x="${leftW + 2}" y="${ry + 2}" width="${iconSize}" height="${iconSize}" fill="#1a1917"/>`,
          `<text x="${leftW + rowH / 2}" y="${ry + rowH / 2 + 5}" text-anchor="middle" font-family="${FONT}" font-size="14" font-weight="700" fill="${GOLD}">${escapeXml(pA.agent.slice(0, 3).toUpperCase())}</text>`
        );
      }
      nodes.push(
        `<text x="${leftW + rowH + 10}" y="${ry + 35}" font-family="${FONT}" font-size="11" font-weight="600" fill="${GOLD}" letter-spacing="0.8">${escapeXml(pA.agent.toUpperCase())}</text>`,
        `<text x="${leftW + rowH + 10}" y="${ry + 57}" font-family="${FONT}" font-size="16" font-weight="700" fill="${WHITE}">${escapeXml(pA.ign.slice(0, 13).toUpperCase())}</text>`,
        `<text x="492" y="${ry + 37}" text-anchor="end" font-family="${FONT}" font-size="21" font-weight="700" fill="${WHITE}">${pA.kills}/${pA.deaths}</text>`,
        `<text x="492" y="${ry + 69}" text-anchor="end" font-family="${FONT}" font-size="21" font-weight="700" fill="${WHITE}">${pA.acs}</text>`
      );
    }

    if (pB) {
      const rightEdge = WIDTH - rightW;
      const iconB = assets.agentIcons[normalizeLookup(pB.agent)];
      const iconSize = Math.floor(rowH) - 4;
      const iconX = rightEdge - iconSize - 2;
      if (iconB) {
        nodes.push(
          `<rect x="${iconX}" y="${ry + 2}" width="${iconSize}" height="${iconSize}" fill="#1a1917"/>`,
          `<image href="${iconB}" x="${iconX}" y="${ry + 2}" width="${iconSize}" height="${iconSize}" preserveAspectRatio="xMidYMid slice"/>`
        );
      } else {
        nodes.push(
          `<rect x="${iconX}" y="${ry + 2}" width="${iconSize}" height="${iconSize}" fill="#1a1917"/>`,
          `<text x="${iconX + iconSize / 2}" y="${ry + rowH / 2 + 5}" text-anchor="middle" font-family="${FONT}" font-size="14" font-weight="700" fill="${GOLD}">${escapeXml(pB.agent.slice(0, 3).toUpperCase())}</text>`
        );
      }
      nodes.push(
        `<text x="708" y="${ry + 37}" text-anchor="start" font-family="${FONT}" font-size="21" font-weight="700" fill="${WHITE}">${pB.kills}/${pB.deaths}</text>`,
        `<text x="708" y="${ry + 69}" text-anchor="start" font-family="${FONT}" font-size="21" font-weight="700" fill="${WHITE}">${pB.acs}</text>`,
        `<text x="${iconX - 10}" y="${ry + 35}" text-anchor="end" font-family="${FONT}" font-size="11" font-weight="600" fill="${GOLD}" letter-spacing="0.8">${escapeXml(pB.agent.toUpperCase())}</text>`,
        `<text x="${iconX - 10}" y="${ry + 57}" text-anchor="end" font-family="${FONT}" font-size="16" font-weight="700" fill="${WHITE}">${escapeXml(pB.ign.slice(0, 13).toUpperCase())}</text>`
      );
    }
  }

  if (map.teamAPlayers.length === 0 && map.teamBPlayers.length === 0) {
    nodes.push(
      `<text x="600" y="${lowerY + lowerH / 2}" text-anchor="middle" font-family="${FONT}" font-size="14" fill="${MUTED}">Player stats unavailable</text>`
    );
  }

  nodes.push(`</svg>`);
  return nodes.join('\n');
}

export function renderValorantMapDataChartPng(
  series: ValorantSeriesSummary,
  mapNumber: number,
  assets: ValorantChartAssetBundle = createEmptyValorantChartAssets()
): Buffer {
  return svgToPngBuffer(buildValorantMapDataChartSvg(series, mapNumber, assets));
}

export async function renderValorantMapDataChartPngAsync(
  series: ValorantSeriesSummary,
  mapNumber: number,
  assets: ValorantChartAssetBundle = createEmptyValorantChartAssets()
): Promise<Buffer> {
  return svgToPngBufferAsync(buildValorantMapDataChartSvg(series, mapNumber, assets));
}

interface VctMvpCardData {
  ign: string;
  teamId: string;
  teamName: string;
  teamCode: string;
  agent: string;
  subtitle: string;
  portraitUri: string | null;
  stats: Array<{ label: string; value: string }>;
}

function buildVctMvpCardSvg(
  data: VctMvpCardData,
  assets: ValorantChartAssetBundle
): string {
  const WIDTH = 1200;
  const HEIGHT = 675;
  const cardX = 76;
  const cardY = 62;
  const cardW = 1048;
  const cardH = 551;
  const leftW = 316;
  const rightX = cardX + leftW;
  const rightW = cardW - leftW;
  const headerH = 162;
  const divBarH = 5;
  const tableY = cardY + headerH + divBarH;
  const tableH = cardH - headerH - divBarH;
  const rowH = tableH / 6;

  const teamLogo = assets.teamLogos[data.teamId] ?? assets.teamLogos[data.teamCode];
  const agentKey = normalizeLookup(data.agent);
  const agentFull = assets.agentPortraits[agentKey];
  const agentIcon = assets.agentIcons[agentKey];
  const ignUpper = data.ign.slice(0, 16).toUpperCase();
  const ignFontSize = ignUpper.length > 10 ? 40 : 52;

  const nodes: string[] = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    `<defs>`,
    `  <linearGradient id="studio-bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#3a3322"/><stop offset="28%" stop-color="#141310"/><stop offset="68%" stop-color="#221e14"/><stop offset="100%" stop-color="#5c5033"/></linearGradient>`,
    `  <linearGradient id="studio-beam-l" x1="0" y1="0" x2="1" y2="0.6"><stop offset="0%" stop-color="#c5b283" stop-opacity="0.28"/><stop offset="55%" stop-color="#c5b283" stop-opacity="0"/></linearGradient>`,
    `  <linearGradient id="studio-beam-r" x1="1" y1="1" x2="0" y2="0.3"><stop offset="0%" stop-color="#c5b283" stop-opacity="0.34"/><stop offset="55%" stop-color="#c5b283" stop-opacity="0"/></linearGradient>`,
    `  <linearGradient id="mvp-hdr-grad" x1="0" y1="0" x2="1" y2="0"><stop offset="0%" stop-color="#1b1b19"/><stop offset="70%" stop-color="#26241f"/><stop offset="100%" stop-color="#332f26"/></linearGradient>`,
    `  <linearGradient id="mvp-left-grad" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#1b1915"/><stop offset="100%" stop-color="#10100f"/></linearGradient>`,
    `  <clipPath id="mvp-portrait-clip"><rect x="${cardX}" y="${cardY}" width="${leftW}" height="${cardH}"/></clipPath>`,
    `  <clipPath id="mvp-agent-clip"><rect x="${rightX}" y="${cardY}" width="${rightW}" height="${headerH}"/></clipPath>`,
    `</defs>`,
    // Warm gold-lit dark ambient studio backdrop
    `<rect width="${WIDTH}" height="${HEIGHT}" fill="url(#studio-bg)"/>`,
    `<polygon points="0,0 560,0 180,${HEIGHT} 0,${HEIGHT}" fill="url(#studio-beam-l)"/>`,
    `<polygon points="620,${HEIGHT} ${WIDTH},160 ${WIDTH},${HEIGHT}" fill="url(#studio-beam-r)"/>`,
    // Subtle card elevation shadow
    `<rect x="${cardX + 6}" y="${cardY + 10}" width="${cardW}" height="${cardH}" rx="4" fill="#000000" fill-opacity="0.48"/>`,
    // Floating card shell
    `<rect x="${cardX}" y="${cardY}" width="${cardW}" height="${cardH}" fill="${SURFACE}" stroke="#353027" stroke-width="1"/>`,
    // Left vertical player portrait panel
    `<rect x="${cardX}" y="${cardY}" width="${leftW}" height="${cardH}" fill="url(#mvp-left-grad)"/>`,
    `<line x1="${cardX}" y1="${cardY + 140}" x2="${cardX + leftW}" y2="${cardY + 20}" stroke="${GOLD}" stroke-opacity="0.12" stroke-width="1.5"/>`,
  ];

  // Faint team logo watermark behind upper portrait panel when no player cutout photo exists
  if (teamLogo && !data.portraitUri) {
    nodes.push(
      `<image href="${teamLogo}" x="${cardX + Math.round((leftW - 200) / 2)}" y="${cardY + 46}" width="200" height="200" preserveAspectRatio="xMidYMid meet" opacity="0.08" clip-path="url(#mvp-portrait-clip)"/>`
    );
  }

  if (data.portraitUri) {
    // Fill vertical height of the left panel like the VCT broadcast MVP card
    nodes.push(
      `<image href="${data.portraitUri}" x="${cardX}" y="${cardY + 12}" width="${leftW}" height="${cardH - 12}" preserveAspectRatio="xMidYMax slice" clip-path="url(#mvp-portrait-clip)"/>`
    );
  } else if (agentFull ?? agentIcon) {
    const fallbackLeft = agentFull ?? agentIcon!;
    nodes.push(
      `<image href="${fallbackLeft}" x="${cardX - 24}" y="${cardY + 34}" width="${leftW + 48}" height="${cardH - 34}" preserveAspectRatio="xMidYMax slice" clip-path="url(#mvp-portrait-clip)"/>`
    );
  } else {
    nodes.push(
      `<text x="${cardX + leftW / 2}" y="${cardY + cardH / 2 + 16}" text-anchor="middle" font-family="${FONT}" font-size="84" font-weight="700" fill="${GOLD}" fill-opacity="0.82">${escapeXml(data.ign.slice(0, 2).toUpperCase())}</text>`,
      `<text x="${cardX + leftW / 2}" y="${cardY + cardH / 2 + 56}" text-anchor="middle" font-family="${FONT}" font-size="14" font-weight="700" fill="${MUTED}" letter-spacing="2">${escapeXml(data.teamCode.toUpperCase())}</text>`
    );
  }

  // Right header panel
  nodes.push(
    `<rect x="${rightX}" y="${cardY}" width="${rightW}" height="${headerH}" fill="url(#mvp-hdr-grad)"/>`
  );
  if (agentFull) {
    nodes.push(
      `<image href="${agentFull}" x="${rightX + rightW - 310}" y="${cardY - 10}" width="372" height="340" preserveAspectRatio="xMidYMin meet" clip-path="url(#mvp-agent-clip)"/>`
    );
  } else if (agentIcon) {
    nodes.push(
      `<image href="${agentIcon}" x="${rightX + rightW - 170}" y="${cardY}" width="162" height="162" preserveAspectRatio="xMidYMid meet" clip-path="url(#mvp-agent-clip)"/>`
    );
  }
  nodes.push(
    renderTeamLogoBox(rightX + 32, cardY + 22, 28, data.teamCode, teamLogo),
    `<text x="${rightX + 72}" y="${cardY + 42}" font-family="${FONT}" font-size="15.5" font-weight="700" fill="${WHITE}" letter-spacing="1.2">${escapeXml(data.teamName.toUpperCase())}</text>`,
    `<text x="${rightX + 32}" y="${cardY + 106}" font-family="${FONT}" font-size="${ignFontSize}" font-weight="700" fill="${WHITE}" letter-spacing="1">${escapeXml(ignUpper)}</text>`,
    `<text x="${rightX + 32}" y="${cardY + 138}" font-family="${FONT}" font-size="14.5" font-weight="600" fill="#d8d2c5" letter-spacing="1.4">${escapeXml(data.subtitle)}</text>`,
    // Crisp silver-champagne divider bar
    `<rect x="${rightX}" y="${cardY + headerH}" width="${rightW}" height="${divBarH}" fill="${DIVIDER_BAR}"/>`,
    // Vertical seam between portrait panel and table
    `<line x1="${rightX}" y1="${cardY}" x2="${rightX}" y2="${cardY + cardH}" stroke="${RULE}" stroke-width="1"/>`
  );

  // 6-row stat table: charcoal left labels, pure black right values
  const halfW = rightW / 2;
  data.stats.slice(0, 6).forEach((stat, idx) => {
    const ry = tableY + idx * rowH;
    nodes.push(
      `<rect x="${rightX}" y="${ry}" width="${halfW}" height="${rowH}" fill="${ROW_CENTER}"/>`,
      `<rect x="${rightX + halfW}" y="${ry}" width="${halfW}" height="${rowH}" fill="${PURE_BLACK}"/>`,
      `<text x="${rightX + 32}" y="${ry + rowH / 2 + 7}" font-family="${FONT}" font-size="18.5" font-weight="700" fill="#f0ede6" letter-spacing="1">${escapeXml(stat.label)}</text>`,
      `<text x="${rightX + halfW + halfW / 2}" y="${ry + rowH / 2 + 11}" text-anchor="middle" font-family="${FONT}" font-size="31" font-weight="700" fill="${WHITE}">${escapeXml(stat.value)}</text>`
    );
    if (idx > 0) {
      nodes.push(
        `<line x1="${rightX}" y1="${ry}" x2="${rightX + rightW}" y2="${ry}" stroke="#292825" stroke-width="1"/>`
      );
    }
  });

  nodes.push(`</svg>`);
  return nodes.join('\n');
}

function buildValorantSeriesMvpCardData(
  series: ValorantSeriesSummary,
  assets: ValorantChartAssetBundle
): VctMvpCardData | null {
  if (!series.completed || !series.mvp) {
    return null;
  }
  const mvp = series.mvp;
  return {
    ign: mvp.ign,
    teamId: mvp.teamId,
    teamName: mvp.teamName,
    teamCode: mvp.teamCode,
    agent: mvp.primaryAgent,
    subtitle: `MVP OF THE SERIES  •  ${series.teamA.code.toUpperCase()} ${series.teamA.mapWins}-${series.teamB.mapWins} ${series.teamB.code.toUpperCase()}`,
    portraitUri: assets.mvpPortrait,
    stats: [
      { label: 'ACS', value: String(mvp.avgAcs) },
      { label: 'KILLS', value: String(mvp.totalKills) },
      { label: 'DEATHS', value: String(mvp.totalDeaths) },
      { label: 'HS%', value: formatDecimalOneOrDash(mvp.avgHsPct) },
      { label: 'DMG/RND', value: String(mvp.avgAdr) },
      { label: 'KAST %', value: formatDecimalOneOrDash(mvp.avgKastPct) },
    ],
  };
}

function buildValorantMapMvpCardData(
  series: ValorantSeriesSummary,
  mapNumber: number,
  assets: ValorantChartAssetBundle
): VctMvpCardData | null {
  const map = series.maps.find((m) => m.mapNumber === mapNumber);
  if (!map) {
    return null;
  }
  const mapMvp = computeValorantMapMvp(map, series.teamA, series.teamB);
  if (!mapMvp) {
    return null;
  }
  const fallbackSeriesPortrait =
    series.mvp && series.mvp.ign.toLowerCase() === mapMvp.ign.toLowerCase()
      ? assets.mvpPortrait
      : null;
  return {
    ign: mapMvp.ign,
    teamId: mapMvp.teamId,
    teamName: mapMvp.teamName,
    teamCode: mapMvp.teamCode,
    agent: mapMvp.agent,
    subtitle: `MVP OF THE MAP  •  ${map.mapName.toUpperCase()}`,
    portraitUri: assets.mapMvpPortraits[mapNumber] ?? fallbackSeriesPortrait,
    stats: [
      { label: 'ACS', value: String(mapMvp.acs) },
      { label: 'KILLS', value: String(mapMvp.kills) },
      { label: 'DEATHS', value: String(mapMvp.deaths) },
      { label: 'HS%', value: formatDecimalOneOrDash(mapMvp.hsPct) },
      { label: 'DMG/RND', value: String(mapMvp.adr) },
      { label: 'KAST %', value: formatDecimalOneOrDash(mapMvp.kastPct) },
    ],
  };
}

/**
 * Image #1 — Post-Series MVP Card (1200x675).
 * Strict rule: ONLY generated after the entire BO3/BO5 series completes.
 */
export function renderValorantSeriesMvpCardPng(
  series: ValorantSeriesSummary,
  assets: ValorantChartAssetBundle = createEmptyValorantChartAssets()
): Buffer | null {
  const data = buildValorantSeriesMvpCardData(series, assets);
  return data === null ? null : svgToPngBuffer(buildVctMvpCardSvg(data, assets));
}

export async function renderValorantSeriesMvpCardPngAsync(
  series: ValorantSeriesSummary,
  assets: ValorantChartAssetBundle = createEmptyValorantChartAssets()
): Promise<Buffer | null> {
  const data = buildValorantSeriesMvpCardData(series, assets);
  return data === null ? null : svgToPngBufferAsync(buildVctMvpCardSvg(data, assets));
}

/**
 * Image #1 — Per-Map MVP Card (1200x675).
 */
export function renderValorantMapMvpCardPng(
  series: ValorantSeriesSummary,
  mapNumber: number,
  assets: ValorantChartAssetBundle = createEmptyValorantChartAssets()
): Buffer | null {
  const data = buildValorantMapMvpCardData(series, mapNumber, assets);
  return data === null ? null : svgToPngBuffer(buildVctMvpCardSvg(data, assets));
}

export async function renderValorantMapMvpCardPngAsync(
  series: ValorantSeriesSummary,
  mapNumber: number,
  assets: ValorantChartAssetBundle = createEmptyValorantChartAssets()
): Promise<Buffer | null> {
  const data = buildValorantMapMvpCardData(series, mapNumber, assets);
  return data === null ? null : svgToPngBufferAsync(buildVctMvpCardSvg(data, assets));
}
