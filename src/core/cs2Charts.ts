import { escapeXml, svgToPngBuffer, svgToPngBufferAsync } from './svgRenderer.js';
import {
  createEmptyCs2ChartAssets,
  normalizeCs2MapKey,
  type Cs2ChartAssetBundle,
} from '../providers/cs2/cs2Assets.js';
import type {
  Cs2MapSummary,
  Cs2PlayerMapStat,
  Cs2RoundOutcome,
  Cs2SeriesMapSlot,
  Cs2SeriesSummary,
} from '../providers/cs2/cs2SeriesSummary.js';

const WIDTH = 1200;
const HEIGHT = 675;
const FONT = 'DejaVu Sans, Arial, Helvetica, sans-serif';

const BG_OUTER = '#070203';
const BG_MID = '#1d0407';
const BG_GLOW = '#4a080f';
const CRIMSON = '#d61f26';
const CRIMSON_BRIGHT = '#e6242b';
const CRIMSON_DEEP = '#99151b';
const CRIMSON_DARK = '#4d1115';
const CRIMSON_BORDER = '#b91c22';
const CRIMSON_LINE = '#7a1015';
const OBSIDIAN = '#050505';
const ROW_DARK = '#0f0c0f';
const ROW_ALT = '#161114';
const WHITE = '#ffffff';
const TEXT_DARK = '#0a0a0a';
const TEXT_SOFT = '#f3cfd1';
const TEXT_MUTED = '#b8a3a5';
const CT_BLUE = '#1877f2';
const T_GOLD = '#f0b429';

const MAP_FALLBACK_COLORS: Readonly<Record<string, [string, string]>> = {
  dust2: ['#6e5028', '#22160a'],
  mirage: ['#6b4c35', '#21150c'],
  inferno: ['#6e3426', '#210e0a'],
  nuke: ['#28526e', '#0c1a24'],
  ancient: ['#2f543b', '#0d1b12'],
  anubis: ['#69522e', '#1f170b'],
  train: ['#414d5c', '#13181f'],
  overpass: ['#385249', '#101a16'],
  cache: ['#355436', '#0e190f'],
  vertigo: ['#3d4f69', '#101721'],
};

function getMapFallbackGradient(mapName: string): [string, string] {
  return MAP_FALLBACK_COLORS[normalizeCs2MapKey(mapName)] ?? ['#4d1419', '#170608'];
}

function truncateText(raw: string, maxLen: number): string {
  const trimmed = raw.trim();
  if (trimmed.length <= maxLen) return trimmed;
  return `${trimmed.slice(0, Math.max(1, maxLen - 1)).trimEnd()}…`;
}

function condensedTextSvg(
  text: string,
  cx: number,
  y: number,
  fontSize: number,
  scaleX: number,
  fill: string,
  letterSpacing = 1
): string {
  return `<g transform="translate(${cx},${y}) scale(${scaleX},1)"><text x="0" y="0" text-anchor="middle" font-family="${FONT}" font-size="${fontSize}" font-weight="700" fill="${fill}" letter-spacing="${letterSpacing}">${escapeXml(text)}</text></g>`;
}

const PGL_BACKDROP_STATIC_SVG = (() => {
  const nodes: string[] = [];

  // Subtle checkerboard accents in top corners (PGL broadcast texture)
  const tileSize = 36;
  for (let row = 0; row < 5; row += 1) {
    for (let col = 0; col < 6; col += 1) {
      if ((row + col) % 2 !== 0) continue;
      const op = Math.max(0.02, 0.11 - row * 0.018 - col * 0.012);
      nodes.push(
        `<rect x="${col * tileSize}" y="${row * tileSize}" width="${tileSize}" height="${tileSize}" fill="${CRIMSON}" fill-opacity="${op.toFixed(3)}"/>`,
        `<rect x="${WIDTH - (col + 1) * tileSize}" y="${row * tileSize}" width="${tileSize}" height="${tileSize}" fill="${CRIMSON}" fill-opacity="${op.toFixed(3)}"/>`
      );
    }
  }

  // Subtle crimson perspective stage grid along bottom (placeholder slot for gradient rect spliced in)
  return {
    corners: nodes.join('\n'),
    stageGridAndChrome: (() => {
      const chrome: string[] = [];
      for (let i = -6; i <= 6; i += 1) {
        const bx = 600 + i * 115;
        chrome.push(
          `<line x1="${600 + i * 32}" y1="510" x2="${bx}" y2="${HEIGHT}" stroke="${CRIMSON}" stroke-opacity="0.14" stroke-width="1"/>`
        );
      }
      for (const hy of [542, 578, 618, 654]) {
        chrome.push(
          `<line x1="0" y1="${hy}" x2="${WIDTH}" y2="${hy}" stroke="${CRIMSON}" stroke-opacity="0.11" stroke-width="1"/>`
        );
      }

      // Outer HUD crosshairs (+)
      for (const [cx, cy] of [
        [22, 170],
        [1178, 170],
        [22, 520],
        [1178, 520],
      ] as const) {
        chrome.push(
          `<line x1="${cx - 6}" y1="${cy}" x2="${cx + 6}" y2="${cy}" stroke="${WHITE}" stroke-opacity="0.72" stroke-width="1.5"/>`,
          `<line x1="${cx}" y1="${cy - 6}" x2="${cx}" y2="${cy + 6}" stroke="${WHITE}" stroke-opacity="0.72" stroke-width="1.5"/>`
        );
      }

      // Corner L-brackets
      chrome.push(
        `<polyline points="22,26 22,14 34,14" fill="none" stroke="${WHITE}" stroke-opacity="0.45" stroke-width="1.5"/>`,
        `<polyline points="1166,14 1178,14 1178,26" fill="none" stroke="${WHITE}" stroke-opacity="0.45" stroke-width="1.5"/>`,
        `<polyline points="22,649 22,661 34,661" fill="none" stroke="${WHITE}" stroke-opacity="0.78" stroke-width="2"/>`,
        `<polyline points="1166,661 1178,661 1178,649" fill="none" stroke="${WHITE}" stroke-opacity="0.78" stroke-width="2"/>`
      );

      // Centered dashed horizontal ticker strip at bottom
      for (let i = 0; i < 11; i += 1) {
        const tx = 536 + i * 12;
        const isCenter = i === 5;
        chrome.push(
          `<rect x="${tx}" y="${isCenter ? 658 : 659}" width="${isCenter ? 9 : 7}" height="${isCenter ? 4 : 3}" fill="${isCenter ? CRIMSON_BRIGHT : WHITE}" fill-opacity="${isCenter ? '0.95' : '0.68'}"/>`
        );
      }

      // Top-right badge shell (dynamic labels inserted after)
      chrome.push(
        `<rect x="1123" y="0" width="12" height="16" fill="${WHITE}" fill-opacity="0.78"/>`,
        `<rect x="1100" y="14" width="58" height="60" rx="5" fill="${WHITE}" fill-opacity="0.96"/>`,
        `<rect x="1100" y="14" width="58" height="16" rx="4" fill="${CRIMSON}"/>`,
        `<rect x="1100" y="24" width="58" height="6" fill="${CRIMSON}"/>`
      );
      return chrome.join('\n');
    })(),
    badgeFooter: `<rect x="1110" y="60" width="38" height="2.5" fill="${TEXT_DARK}" fill-opacity="0.65"/>\n<rect x="1116" y="65" width="26" height="2" fill="${CRIMSON}" fill-opacity="0.8"/>`,
  };
})();

function renderPglBackdropSvg(
  badgeTop: string,
  badgeBottom: string,
  uid: string
): string {
  return [
    `<defs>`,
    `  <radialGradient id="pgl-glow-${uid}" cx="50%" cy="62%" r="68%">`,
    `    <stop offset="0%" stop-color="${BG_GLOW}"/>`,
    `    <stop offset="48%" stop-color="${BG_MID}"/>`,
    `    <stop offset="100%" stop-color="${BG_OUTER}"/>`,
    `  </radialGradient>`,
    `  <linearGradient id="pgl-stage-${uid}" x1="0" y1="0" x2="0" y2="1">`,
    `    <stop offset="0%" stop-color="${CRIMSON}" stop-opacity="0"/>`,
    `    <stop offset="100%" stop-color="${CRIMSON}" stop-opacity="0.20"/>`,
    `  </linearGradient>`,
    `</defs>`,
    `<rect width="${WIDTH}" height="${HEIGHT}" fill="url(#pgl-glow-${uid})"/>`,
    PGL_BACKDROP_STATIC_SVG.corners,
    `<rect x="0" y="510" width="${WIDTH}" height="165" fill="url(#pgl-stage-${uid})"/>`,
    PGL_BACKDROP_STATIC_SVG.stageGridAndChrome,
    `<text x="1129" y="26" text-anchor="middle" font-family="${FONT}" font-size="8.5" font-weight="700" fill="${WHITE}" letter-spacing="0.8">${escapeXml(badgeTop)}</text>`,
    `<rect x="1108" y="36" width="42" height="18" rx="3" fill="${BG_MID}"/>`,
    `<text x="1129" y="48.5" text-anchor="middle" font-family="${FONT}" font-size="9.5" font-weight="700" fill="${WHITE}" letter-spacing="0.5">${escapeXml(badgeBottom)}</text>`,
    PGL_BACKDROP_STATIC_SVG.badgeFooter,
  ].join('\n');
}

function renderCs2SideIconSvg(
  side: 'ct' | 't',
  cx: number,
  cy: number,
  scale: number,
  color: string
): string {
  if (side === 'ct') {
    return `<g transform="translate(${cx.toFixed(1)},${cy.toFixed(1)}) scale(${scale.toFixed(2)})"><path d="M0 -7.2 L5.8 -4.4 L5.0 1.8 C4.2 5.0 2.0 6.8 0 7.6 C-2.0 6.8 -4.2 5.0 -5.0 1.8 L-5.8 -4.4 Z" fill="${color}"/><line x1="0" y1="-3.4" x2="0" y2="3.8" stroke="#081a33" stroke-width="1.5"/><line x1="-3.1" y1="-0.2" x2="3.1" y2="-0.2" stroke="#081a33" stroke-width="1.5"/></g>`;
  }
  return `<g transform="translate(${cx.toFixed(1)},${cy.toFixed(1)}) scale(${scale.toFixed(2)})"><circle cx="0" cy="0" r="6.8" fill="${color}"/><polygon points="0,-4.7 1.25,-1.5 4.6,-1.5 1.9,0.55 2.9,3.9 0,1.9 -2.9,3.9 -1.9,0.55 -4.6,-1.5 -1.25,-1.5" fill="#2c1d02"/></g>`;
}

function renderCs2MethodIconSvg(
  method: Cs2RoundOutcome['method'],
  cx: number,
  cy: number,
  scale: number,
  color: string,
  cutoutColor: string
): string {
  let inner: string;
  if (method === 'elim') {
    inner = `<path d="M0 -6.4 C3.8 -6.4 6.2 -3.8 6.2 -0.3 C6.2 1.8 5.0 3.3 3.6 4.1 L3.6 6.0 L1.7 6.0 L1.7 4.6 L0.6 4.6 L0.6 6.0 L-0.6 6.0 L-0.6 4.6 L-1.7 4.6 L-1.7 6.0 L-3.6 6.0 L-3.6 4.1 C-5.0 3.3 -6.2 1.8 -6.2 -0.3 C-6.2 -3.8 -3.8 -6.4 0 -6.4 Z" fill="${color}"/><circle cx="-2.2" cy="-0.6" r="1.45" fill="${cutoutColor}"/><circle cx="2.2" cy="-0.6" r="1.45" fill="${cutoutColor}"/><path d="M0 1.0 L0.9 2.7 L-0.9 2.7 Z" fill="${cutoutColor}"/>`;
  } else if (method === 'defuse') {
    inner = `<path d="M-2.2 -6.0 C-4.8 -4.0 -4.8 -0.8 -1.6 0.6 L-4.8 5.6 L-2.6 6.2 L0 1.8 L2.6 6.2 L4.8 5.6 L1.6 0.6 C4.8 -0.8 4.8 -4.0 2.2 -6.0 L1.2 -4.6 C2.7 -3.4 2.5 -1.4 0 -0.8 C-2.5 -1.4 -2.7 -3.4 -1.2 -4.6 Z" fill="${color}"/><circle cx="0" cy="0.3" r="1.05" fill="${cutoutColor}"/>`;
  } else if (method === 'bomb') {
    inner = `<polygon points="0,-6.8 1.7,-2.2 6.4,-3.6 2.9,-0.2 6.7,2.2 1.9,2.2 2.4,6.4 0,3.0 -2.4,6.4 -1.9,2.2 -6.7,2.2 -2.9,-0.2 -6.4,-3.6 -1.7,-2.2" fill="${color}"/><circle cx="0" cy="0.1" r="1.45" fill="${cutoutColor}"/>`;
  } else if (method === 'time') {
    inner = `<rect x="-1.8" y="-6.6" width="3.6" height="1.4" rx="0.6" fill="${color}"/><circle cx="0" cy="0.8" r="5.1" fill="none" stroke="${color}" stroke-width="1.7"/><polyline points="0,-2.2 0,0.9 2.6,2.1" fill="none" stroke="${color}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>`;
  } else {
    return `<circle cx="${cx.toFixed(1)}" cy="${cy.toFixed(1)}" r="${(3.2 * scale).toFixed(1)}" fill="${color}"/>`;
  }
  return `<g transform="translate(${cx.toFixed(1)},${cy.toFixed(1)}) scale(${scale.toFixed(2)})">${inner}</g>`;
}

function renderTeamLogoInCrimsonTile(
  x: number,
  y: number,
  size: number,
  code: string,
  logoUri?: string
): string {
  const pad = size <= 24 ? 3 : Math.max(4, Math.round(size * 0.1));
  const innerSize = size - pad * 2;
  const backingPad = size <= 24 ? 2 : Math.max(3, Math.round(size * 0.06));
  const backingSize = size - backingPad * 2;
  const nodes: string[] = [
    `<rect x="${x}" y="${y}" width="${size}" height="${size}" fill="${CRIMSON}"/>`,
    `<rect x="${x + backingPad}" y="${y + backingPad}" width="${backingSize}" height="${backingSize}" rx="${Math.max(2, Math.round(size * 0.06))}" fill="#180406" fill-opacity="0.28"/>`,
  ];
  if (logoUri) {
    nodes.push(
      `<image href="${logoUri}" x="${x + pad}" y="${y + pad}" width="${innerSize}" height="${innerSize}" preserveAspectRatio="xMidYMid meet"/>`
    );
  } else {
    const label = code.slice(0, 4).toUpperCase();
    const fontSize = Math.max(8, Math.round(size * (label.length >= 4 ? 0.24 : 0.30)));
    nodes.push(
      `<text x="${x + size / 2}" y="${y + size / 2 + fontSize * 0.35}" text-anchor="middle" font-family="${FONT}" font-size="${fontSize}" font-weight="700" fill="${WHITE}">${escapeXml(label)}</text>`
    );
  }
  return nodes.join('\n');
}

function sortPlayersForBoard(players: readonly Cs2PlayerMapStat[]): Cs2PlayerMapStat[] {
  return [...players].sort(
    (a, b) => (b.rating ?? 0) - (a.rating ?? 0) || b.adr - a.adr || b.kdDiff - a.kdDiff
  );
}

function resolveSeriesMapSlots(series: Cs2SeriesSummary): Cs2SeriesMapSlot[] {
  if (series.seriesMaps && series.seriesMaps.length > 0) {
    return series.seriesMaps.slice(0, 5);
  }
  return series.maps.slice(0, 5).map((m) => ({
    mapNumber: m.mapNumber,
    mapName: m.mapName,
    pickedBySide: m.pickedBySide ?? null,
    pickedByName: m.pickedBy,
    teamAScore: m.teamAScore,
    teamBScore: m.teamBScore,
    winnerSide: m.winnerSide,
    played: true,
  }));
}

function renderSeriesMapStripSvg(
  series: Cs2SeriesSummary,
  activeMapNumber: number,
  assets: Cs2ChartAssetBundle
): string {
  const slots = resolveSeriesMapSlots(series);
  if (slots.length === 0) return '';

  const count = slots.length;
  const cardW = count <= 3 ? 196 : count === 4 ? 180 : 168;
  const gap = count === 5 ? 10 : 12;
  const cardH = 100;
  const cardY = 162;
  const totalW = count * cardW + (count - 1) * gap;
  const startX = Math.round((WIDTH - totalW) / 2);

  const logoA = assets.teamLogos[series.teamA.id] ?? assets.teamLogos[series.teamA.code];
  const logoB = assets.teamLogos[series.teamB.id] ?? assets.teamLogos[series.teamB.code];

  const mapByNumber = new Map<number, Cs2MapSummary>();
  for (const m of series.maps) {
    mapByNumber.set(m.mapNumber, m);
  }
  const nodes: string[] = [];

  slots.forEach((slot, idx) => {
    const cx = startX + idx * (cardW + gap);
    const isActive = slot.mapNumber === activeMapNumber;
    const mapKey = normalizeCs2MapKey(slot.mapName);
    const mapImg = assets.mapImages[mapKey];
    const [fbTop, fbBot] = getMapFallbackGradient(slot.mapName);
    const matchingMap = mapByNumber.get(slot.mapNumber);
    const headerFill = isActive ? CRIMSON_BRIGHT : slot.played ? CRIMSON_DEEP : CRIMSON_DARK;
    const borderColor = isActive ? WHITE : slot.played ? CRIMSON_LINE : '#4a1317';
    const borderW = isActive ? 2 : 1;
    const clipId = `cs2-map-card-${idx}`;

    nodes.push(
      `<defs>`,
      `  <linearGradient id="cs2-map-fb-${idx}" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="${fbTop}"/><stop offset="100%" stop-color="${fbBot}"/></linearGradient>`,
      `  <clipPath id="${clipId}"><rect x="${cx}" y="${cardY + 23}" width="${cardW}" height="53"/></clipPath>`,
      `</defs>`,
      `<rect x="${cx}" y="${cardY}" width="${cardW}" height="${cardH}" fill="#120608"/>`,
      // Top header bar
      `<rect x="${cx}" y="${cardY}" width="${cardW}" height="23" fill="${headerFill}"/>`,
      `<text x="${cx + cardW / 2}" y="${cardY + 15.5}" text-anchor="middle" font-family="${FONT}" font-size="11.5" font-weight="700" fill="${slot.played || isActive ? WHITE : TEXT_MUTED}" letter-spacing="1">${escapeXml(slot.mapName.toUpperCase())}</text>`,
      // Middle artwork area
      `<rect x="${cx}" y="${cardY + 23}" width="${cardW}" height="53" fill="url(#cs2-map-fb-${idx})"/>`
    );

    if (mapImg) {
      nodes.push(
        `<image href="${mapImg}" x="${cx}" y="${cardY + 23}" width="${cardW}" height="53" preserveAspectRatio="xMidYMid slice" clip-path="url(#${clipId})"/>`
      );
    }

    const scrimOpacity = isActive ? '0.36' : slot.played ? '0.56' : '0.72';
    const scoreText =
      slot.played && slot.teamAScore !== null && slot.teamBScore !== null
        ? `${slot.teamAScore} - ${slot.teamBScore}`
        : '—';
    nodes.push(
      `<rect x="${cx}" y="${cardY + 23}" width="${cardW}" height="53" fill="#090405" fill-opacity="${scrimOpacity}"/>`,
      condensedTextSvg(
        scoreText,
        cx + cardW / 2,
        cardY + 60,
        slot.played ? 30 : 24,
        0.9,
        slot.played ? WHITE : TEXT_MUTED,
        1
      )
    );

    // Bottom pick/side strip
    const footY = cardY + 76;
    nodes.push(`<rect x="${cx}" y="${footY}" width="${cardW}" height="24" fill="#120608"/>`);

    // Left picker cap
    if (slot.pickedBySide === 'a' || slot.pickedBySide === 'b') {
      const pCode = slot.pickedBySide === 'a' ? series.teamA.code : series.teamB.code;
      const pLogo = slot.pickedBySide === 'a' ? logoA : logoB;
      nodes.push(renderTeamLogoInCrimsonTile(cx, footY, 24, pCode, pLogo));
    } else {
      nodes.push(
        `<rect x="${cx}" y="${footY}" width="26" height="24" fill="#2e0d11"/>`,
        `<text x="${cx + 13}" y="${footY + 15.5}" text-anchor="middle" font-family="${FONT}" font-size="7.5" font-weight="700" fill="${TEXT_SOFT}">DEC</text>`
      );
    }

    const actionLabel = slot.pickedBySide ? 'PICKED' : 'DECIDER';
    const hasSide = Boolean(matchingMap?.firstHalfTeamASide);
    const labelCenterX = hasSide ? cx + cardW / 2 - 11 : cx + cardW / 2;
    nodes.push(
      `<text x="${labelCenterX}" y="${footY + 15.5}" text-anchor="middle" font-family="${FONT}" font-size="9.5" font-weight="700" fill="${slot.played ? WHITE : TEXT_MUTED}" letter-spacing="0.8">${actionLabel}</text>`
    );

    if (hasSide && matchingMap?.firstHalfTeamASide) {
      const sideTeamA = matchingMap.firstHalfTeamASide;
      const shownSide: 'ct' | 't' =
        slot.pickedBySide === 'b' ? (sideTeamA === 'ct' ? 't' : 'ct') : sideTeamA;
      const divX = cx + cardW - 50;
      nodes.push(
        `<line x1="${divX}" y1="${footY + 4}" x2="${divX}" y2="${footY + 20}" stroke="${CRIMSON_LINE}" stroke-width="1"/>`,
        renderCs2SideIconSvg(
          shownSide,
          divX + 13,
          footY + 12,
          0.92,
          shownSide === 'ct' ? CT_BLUE : T_GOLD
        )
      );
    }

    // Right winner cap
    if (slot.played && slot.winnerSide) {
      const wCode = slot.winnerSide === 'a' ? series.teamA.code : series.teamB.code;
      const wLogo = slot.winnerSide === 'a' ? logoA : logoB;
      nodes.push(renderTeamLogoInCrimsonTile(cx + cardW - 24, footY, 24, wCode, wLogo));
    } else {
      nodes.push(`<rect x="${cx + cardW - 24}" y="${footY}" width="24" height="24" fill="#1d0b0e"/>`);
    }

    // Outer frame drawn last for crisp border
    nodes.push(
      `<rect x="${cx}" y="${cardY}" width="${cardW}" height="${cardH}" fill="none" stroke="${borderColor}" stroke-width="${borderW}"/>`
    );
  });

  return nodes.join('\n');
}

function renderScoreboardPlayerRowSvg(
  player: Cs2PlayerMapStat | undefined,
  side: 'a' | 'b',
  isTop: boolean,
  ry: number
): string {
  if (!player) return '';
  const ignUpper = truncateText(player.ign.toUpperCase(), 14);
  const ignSize = ignUpper.length > 12 ? 13.5 : ignUpper.length > 10 ? 15.5 : 17.5;
  const ratingText = player.rating !== null ? player.rating.toFixed(2) : '—';
  const kdText = `${player.kills}-${player.deaths}`;
  const adrText = player.adr.toFixed(1);
  const kastText = player.kastPct !== null ? `${player.kastPct.toFixed(1)}%` : '—';
  const rowH = isTop ? 44 : 42;
  const statY = ry + rowH / 2 + 7;
  const rowFill = isTop ? WHITE : ROW_DARK;
  const numFill = isTop ? TEXT_DARK : WHITE;
  const numSize = isTop ? 19.5 : 18.5;
  const smallNumSize = isTop ? 17 : 16;

  const nodes: string[] = [];

  if (side === 'a') {
    if (isTop) {
      nodes.push(
        `<rect x="46" y="${ry}" width="494" height="${rowH}" fill="${WHITE}"/>`,
        `<text x="58" y="${ry + rowH / 2 + 6}" font-family="${FONT}" font-size="${ignSize}" font-weight="700" fill="${TEXT_DARK}">${escapeXml(ignUpper)}</text>`
      );
    } else {
      nodes.push(
        `<rect x="196" y="${ry}" width="344" height="${rowH}" fill="${rowFill}" stroke="#3a1216" stroke-width="1"/>`,
        `<rect x="46" y="${ry}" width="146" height="${rowH}" fill="${CRIMSON}"/>`,
        `<text x="58" y="${ry + rowH / 2 + 6}" font-family="${FONT}" font-size="${ignSize}" font-weight="700" fill="${WHITE}">${escapeXml(ignUpper)}</text>`
      );
    }
    nodes.push(
      `<text x="244" y="${statY}" text-anchor="middle" font-family="${FONT}" font-size="${numSize}" font-weight="700" fill="${numFill}">${escapeXml(ratingText)}</text>`,
      `<text x="334" y="${statY}" text-anchor="middle" font-family="${FONT}" font-size="${smallNumSize}" font-weight="700" fill="${numFill}">${escapeXml(kdText)}</text>`,
      `<text x="416" y="${statY}" text-anchor="middle" font-family="${FONT}" font-size="${numSize}" font-weight="700" fill="${numFill}">${escapeXml(adrText)}</text>`,
      `<text x="499" y="${statY}" text-anchor="middle" font-family="${FONT}" font-size="${smallNumSize}" font-weight="700" fill="${numFill}">${escapeXml(kastText)}</text>`
    );
  } else {
    if (isTop) {
      nodes.push(
        `<rect x="660" y="${ry}" width="494" height="${rowH}" fill="${WHITE}"/>`,
        `<text x="1142" y="${ry + rowH / 2 + 6}" text-anchor="end" font-family="${FONT}" font-size="${ignSize}" font-weight="700" fill="${TEXT_DARK}">${escapeXml(ignUpper)}</text>`
      );
    } else {
      nodes.push(
        `<rect x="660" y="${ry}" width="344" height="${rowH}" fill="${rowFill}" stroke="#3a1216" stroke-width="1"/>`,
        `<rect x="1008" y="${ry}" width="146" height="${rowH}" fill="${CRIMSON}"/>`,
        `<text x="1142" y="${ry + rowH / 2 + 6}" text-anchor="end" font-family="${FONT}" font-size="${ignSize}" font-weight="700" fill="${WHITE}">${escapeXml(ignUpper)}</text>`
      );
    }
    nodes.push(
      `<text x="706" y="${statY}" text-anchor="middle" font-family="${FONT}" font-size="${numSize}" font-weight="700" fill="${numFill}">${escapeXml(ratingText)}</text>`,
      `<text x="796" y="${statY}" text-anchor="middle" font-family="${FONT}" font-size="${smallNumSize}" font-weight="700" fill="${numFill}">${escapeXml(kdText)}</text>`,
      `<text x="878" y="${statY}" text-anchor="middle" font-family="${FONT}" font-size="${numSize}" font-weight="700" fill="${numFill}">${escapeXml(adrText)}</text>`,
      `<text x="961" y="${statY}" text-anchor="middle" font-family="${FONT}" font-size="${smallNumSize}" font-weight="700" fill="${numFill}">${escapeXml(kastText)}</text>`
    );
  }

  return nodes.join('\n');
}

function renderScoreboardCenterPedestalSvg(
  series: Cs2SeriesSummary,
  map: Cs2MapSummary,
  assets: Cs2ChartAssetBundle
): string {
  const x = 550;
  const y = 278;
  const w = 100;
  const h = 284;
  const cx = 600;
  const winTeam =
    map.winnerSide === 'a' ? series.teamA : map.winnerSide === 'b' ? series.teamB : null;
  const winLogo = winTeam ? (assets.teamLogos[winTeam.id] ?? assets.teamLogos[winTeam.code]) : undefined;
  const mapUpper = map.mapName.toUpperCase();
  const mapFontSize = mapUpper.length > 7 ? 12.5 : 14.5;

  const nodes: string[] = [
    `<defs>`,
    `  <linearGradient id="cs2-pedestal" x1="0" y1="0" x2="0" y2="1">`,
    `    <stop offset="0%" stop-color="#2b070b"/>`,
    `    <stop offset="55%" stop-color="#120406"/>`,
    `    <stop offset="100%" stop-color="#33080d"/>`,
    `  </linearGradient>`,
    `</defs>`,
    `<rect x="${x}" y="${y}" width="${w}" height="${h}" fill="url(#cs2-pedestal)" stroke="${CRIMSON_LINE}" stroke-width="1.2"/>`,
    `<rect x="${x + 12}" y="${y + 12}" width="${w - 24}" height="22" fill="${CRIMSON}"/>`,
    `<text x="${cx}" y="${y + 27}" text-anchor="middle" font-family="${FONT}" font-size="11" font-weight="700" fill="${WHITE}" letter-spacing="1">MAP ${map.mapNumber}</text>`,
    `<text x="${cx}" y="${y + 60}" text-anchor="middle" font-family="${FONT}" font-size="${mapFontSize}" font-weight="700" fill="${TEXT_SOFT}" letter-spacing="0.8">${escapeXml(mapUpper)}</text>`,
    condensedTextSvg(`${map.teamAScore} - ${map.teamBScore}`, cx, y + 102, 32, 0.88, WHITE, 0.5),
    `<rect x="${cx - 24}" y="${y + 114}" width="48" height="3" fill="${CRIMSON}"/>`,
    `<rect x="${cx - 34}" y="${y + 136}" width="68" height="68" rx="6" fill="#0b0405" stroke="${CRIMSON_BORDER}" stroke-width="1.5"/>`,
  ];

  if (winTeam) {
    if (winLogo) {
      nodes.push(
        `<image href="${winLogo}" x="${cx - 26}" y="${y + 144}" width="52" height="52" preserveAspectRatio="xMidYMid meet"/>`
      );
    } else {
      nodes.push(
        `<text x="${cx}" y="${y + 176}" text-anchor="middle" font-family="${FONT}" font-size="16" font-weight="700" fill="${WHITE}">${escapeXml(winTeam.code.slice(0, 4).toUpperCase())}</text>`
      );
    }
    nodes.push(
      `<text x="${cx}" y="${y + 228}" text-anchor="middle" font-family="${FONT}" font-size="9.5" font-weight="700" fill="${TEXT_SOFT}" letter-spacing="1.1">MAP WIN</text>`,
      `<text x="${cx}" y="${y + 250}" text-anchor="middle" font-family="${FONT}" font-size="14" font-weight="700" fill="${WHITE}" letter-spacing="0.6">${escapeXml(winTeam.code.slice(0, 5).toUpperCase())}</text>`
    );
  } else {
    nodes.push(
      `<text x="${cx}" y="${y + 176}" text-anchor="middle" font-family="${FONT}" font-size="13" font-weight="700" fill="${TEXT_MUTED}">LIVE</text>`,
      `<text x="${cx}" y="${y + 230}" text-anchor="middle" font-family="${FONT}" font-size="9.5" font-weight="700" fill="${TEXT_MUTED}" letter-spacing="1">TIED</text>`
    );
  }

  return nodes.join('\n');
}

function renderCompactMapTimelineSvg(
  map: Cs2MapSummary,
  codeA: string,
  codeB: string
): string {
  const x = 46;
  const y = 582;
  const w = 1108;
  const h = 62;
  const nodes: string[] = [
    `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="5" fill="#0d0708" stroke="${CRIMSON_LINE}" stroke-width="1"/>`,
    `<text x="${x + 14}" y="${y + 15}" font-family="${FONT}" font-size="9" font-weight="700" fill="${TEXT_SOFT}" letter-spacing="1">ROUND TIMELINE</text>`,
    // Compact legend on right (tightly grouped)
    `<rect x="${x + w - 294}" y="${y + 7}" width="8" height="8" rx="1.5" fill="${CT_BLUE}"/>`,
    `<text x="${x + w - 282}" y="${y + 14.5}" font-family="${FONT}" font-size="8.5" font-weight="600" fill="${TEXT_MUTED}">CT</text>`,
    `<rect x="${x + w - 262}" y="${y + 7}" width="8" height="8" rx="1.5" fill="${T_GOLD}"/>`,
    `<text x="${x + w - 250}" y="${y + 14.5}" font-family="${FONT}" font-size="8.5" font-weight="600" fill="${TEXT_MUTED}">T</text>`,
    `<text x="${x + w - 14}" y="${y + 14.5}" text-anchor="end" font-family="${FONT}" font-size="8.5" font-weight="600" fill="${TEXT_MUTED}">•  HT = Halftime  •  Skull / Pliers / Bomb / Clock</text>`,
    `<text x="${x + 14}" y="${y + 34}" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${WHITE}">${escapeXml(codeA.slice(0, 5).toUpperCase())}</text>`,
    `<text x="${x + 14}" y="${y + 53}" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${WHITE}">${escapeXml(codeB.slice(0, 5).toUpperCase())}</text>`,
  ];

  const rounds = map.rounds;
  if (rounds.length === 0) {
    nodes.push(
      `<text x="${x + w / 2 + 20}" y="${y + 42}" text-anchor="middle" font-family="${FONT}" font-size="11.5" fill="${TEXT_MUTED}">Round-by-round timeline unavailable</text>`
    );
    return nodes.join('\n');
  }

  const startX = x + 68;
  const availW = w - 82;
  const count = Math.min(rounds.length, 36);
  const gap = count > 26 ? 2 : 3;
  const dividerW = (count > 12 ? 14 : 0) + (count > 24 ? 14 : 0);
  const cellW = Math.max(16, Math.min(48, Math.floor((availW - (count - 1) * gap - dividerW) / count)));
  const cellH = 16;
  const totalW = count * cellW + (count - 1) * gap + dividerW;

  let cursorX = startX + Math.max(0, Math.floor((availW - totalW) / 2));
  for (let i = 0; i < count; i += 1) {
    const r = rounds[i]!;
    if (r.roundNumber === 13 || r.roundNumber === 25) {
      const divLabel = r.roundNumber === 13 ? 'HT' : 'OT';
      nodes.push(
        `<rect x="${cursorX + 1}" y="${y + 22}" width="10" height="35" rx="1.5" fill="${CRIMSON}"/>`,
        `<text x="${cursorX + 6}" y="${y + 42}" text-anchor="middle" font-family="${FONT}" font-size="6.5" font-weight="700" fill="${WHITE}">${divLabel}</text>`
      );
      cursorX += 14;
    }

    const winY = r.winnerSide === 'a' ? y + 22 : y + 41;
    const fill = r.teamSide === 'ct' ? CT_BLUE : T_GOLD;
    const iconColor = r.teamSide === 'ct' ? WHITE : '#241602';

    nodes.push(
      `<rect x="${cursorX}" y="${y + 22}" width="${cellW}" height="${cellH}" rx="2.5" fill="#171012"/>`,
      `<rect x="${cursorX}" y="${y + 41}" width="${cellW}" height="${cellH}" rx="2.5" fill="#171012"/>`,
      `<rect x="${cursorX}" y="${winY}" width="${cellW}" height="${cellH}" rx="2.5" fill="${fill}"/>`,
      renderCs2MethodIconSvg(r.method, cursorX + cellW / 2, winY + cellH / 2, 0.85, iconColor, fill)
    );

    cursorX += cellW + gap;
  }

  return nodes.join('\n');
}

/**
 * Page 1 — PGL Broadcast Per-Map Scoreboard Card (1200x675)
 */
function buildCs2MapDataChartSvg(
  series: Cs2SeriesSummary,
  mapNumber: number,
  assets: Cs2ChartAssetBundle = createEmptyCs2ChartAssets()
): string {
  const map = series.maps.find((m) => m.mapNumber === mapNumber) ?? series.maps[0];
  if (!map) {
    throw new Error(`CS2 map ${mapNumber} not found in series ${series.matchId}`);
  }

  const logoA = assets.teamLogos[series.teamA.id] ?? assets.teamLogos[series.teamA.code];
  const logoB = assets.teamLogos[series.teamB.id] ?? assets.teamLogos[series.teamB.code];

  const halfAText =
    map.teamACt !== null && map.teamAT !== null
      ? `MAP ${map.mapNumber} HALF SPLIT: CT ${map.teamACt} / T ${map.teamAT}`
      : `MAP ${map.mapNumber} SCORE: ${map.teamAScore}`;
  const halfBText =
    map.teamBCt !== null && map.teamBT !== null
      ? `MAP ${map.mapNumber} HALF SPLIT: CT ${map.teamBCt} / T ${map.teamBT}`
      : `MAP ${map.mapNumber} SCORE: ${map.teamBScore}`;

  const nameA = truncateText(series.teamA.name.toUpperCase(), 20);
  const nameB = truncateText(series.teamB.name.toUpperCase(), 20);
  const nameSizeA = nameA.length > 17 ? 19 : nameA.length > 13 ? 23 : 27;
  const nameSizeB = nameB.length > 17 ? 19 : nameB.length > 13 ? 23 : 27;

  const centerScore =
    series.bestOf === 1
      ? `${map.teamAScore} - ${map.teamBScore}`
      : `${series.teamA.mapWins} - ${series.teamB.mapWins}`;

  const tourneyShort = truncateText(series.tournamentName.toUpperCase(), 44);
  const crumb = `${tourneyShort}  •  MAP ${map.mapNumber}: ${map.mapName.toUpperCase()}`;

  const sortedA = sortPlayersForBoard(map.teamAPlayers).slice(0, 5);
  const sortedB = sortPlayersForBoard(map.teamBPlayers).slice(0, 5);

  const svgParts: string[] = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    renderPglBackdropSvg('CS2', `BO${series.bestOf}`, 'sb'),
    // Top breadcrumb & SCOREBOARD display header
    `<text x="600" y="21" text-anchor="middle" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${TEXT_SOFT}" letter-spacing="1.5">${escapeXml(crumb)}</text>`,
    condensedTextSvg('SCOREBOARD', 600, 66, 52, 0.86, CRIMSON, 1.5),
    // Match Header Banner: Team A
    renderTeamLogoInCrimsonTile(46, 76, 72, series.teamA.code, logoA),
    `<rect x="118" y="76" width="388" height="72" fill="${WHITE}"/>`,
    `<text x="136" y="110" font-family="${FONT}" font-size="${nameSizeA}" font-weight="700" fill="${TEXT_DARK}">${escapeXml(nameA)}</text>`,
    `<text x="136" y="133" font-family="${FONT}" font-size="11.5" font-weight="700" fill="${CRIMSON}" letter-spacing="0.5">${escapeXml(halfAText)}</text>`,
    // Match Header Banner: Center Score Box
    `<rect x="522" y="76" width="156" height="72" fill="${CRIMSON}" stroke="#ef4444" stroke-opacity="0.45" stroke-width="1"/>`,
    condensedTextSvg(centerScore, 600, 127, 44, 0.88, WHITE, 1),
    // Match Header Banner: Team B
    `<rect x="694" y="76" width="388" height="72" fill="${WHITE}"/>`,
    `<text x="1064" y="110" text-anchor="end" font-family="${FONT}" font-size="${nameSizeB}" font-weight="700" fill="${TEXT_DARK}">${escapeXml(nameB)}</text>`,
    `<text x="1064" y="133" text-anchor="end" font-family="${FONT}" font-size="11.5" font-weight="700" fill="${CRIMSON}" letter-spacing="0.5">${escapeXml(halfBText)}</text>`,
    renderTeamLogoInCrimsonTile(1082, 76, 72, series.teamB.code, logoB),
    // Series Map Strip
    renderSeriesMapStripSvg(series, map.mapNumber, assets),
    // Column Header Tabs (Left Team A)
    `<rect x="198" y="278" width="92" height="26" fill="${CRIMSON}"/>`,
    `<text x="244" y="295" text-anchor="middle" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${WHITE}" letter-spacing="0.6">RATING 3.0</text>`,
    `<rect x="294" y="278" width="80" height="26" fill="${CRIMSON}"/>`,
    `<text x="334" y="295" text-anchor="middle" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${WHITE}" letter-spacing="0.6">K - D</text>`,
    `<rect x="378" y="278" width="76" height="26" fill="${CRIMSON}"/>`,
    `<text x="416" y="295" text-anchor="middle" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${WHITE}" letter-spacing="0.6">ADR</text>`,
    `<rect x="458" y="278" width="82" height="26" fill="${CRIMSON}"/>`,
    `<text x="499" y="295" text-anchor="middle" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${WHITE}" letter-spacing="0.6">KAST</text>`,
    // Column Header Tabs (Right Team B)
    `<rect x="660" y="278" width="92" height="26" fill="${CRIMSON}"/>`,
    `<text x="706" y="295" text-anchor="middle" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${WHITE}" letter-spacing="0.6">RATING 3.0</text>`,
    `<rect x="756" y="278" width="80" height="26" fill="${CRIMSON}"/>`,
    `<text x="796" y="295" text-anchor="middle" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${WHITE}" letter-spacing="0.6">K - D</text>`,
    `<rect x="840" y="278" width="76" height="26" fill="${CRIMSON}"/>`,
    `<text x="878" y="295" text-anchor="middle" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${WHITE}" letter-spacing="0.6">ADR</text>`,
    `<rect x="920" y="278" width="82" height="26" fill="${CRIMSON}"/>`,
    `<text x="961" y="295" text-anchor="middle" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${WHITE}" letter-spacing="0.6">KAST</text>`,
    // Center showcase pedestal
    renderScoreboardCenterPedestalSvg(series, map, assets),
  ];

  // 5v5 player rows
  for (let i = 0; i < 5; i += 1) {
    const ry = 310 + i * 52;
    svgParts.push(
      renderScoreboardPlayerRowSvg(sortedA[i], 'a', i === 0, ry),
      renderScoreboardPlayerRowSvg(sortedB[i], 'b', i === 0, ry)
    );
  }

  if (sortedA.length === 0) {
    svgParts.push(
      `<rect x="46" y="310" width="494" height="252" fill="${ROW_DARK}" stroke="#3a1216" stroke-width="1"/>`,
      `<text x="293" y="440" text-anchor="middle" font-family="${FONT}" font-size="13" fill="${TEXT_MUTED}">Player stats unavailable</text>`
    );
  }
  if (sortedB.length === 0) {
    svgParts.push(
      `<rect x="660" y="310" width="494" height="252" fill="${ROW_DARK}" stroke="#3a1216" stroke-width="1"/>`,
      `<text x="907" y="440" text-anchor="middle" font-family="${FONT}" font-size="13" fill="${TEXT_MUTED}">Player stats unavailable</text>`
    );
  }

  // Bottom compact round timeline strip
  svgParts.push(
    renderCompactMapTimelineSvg(map, series.teamA.code, series.teamB.code),
    `</svg>`
  );

  return svgParts.join('\n');
}

export function renderCs2MapDataChartPng(
  series: Cs2SeriesSummary,
  mapNumber: number,
  assets: Cs2ChartAssetBundle = createEmptyCs2ChartAssets()
): Buffer {
  return svgToPngBuffer(buildCs2MapDataChartSvg(series, mapNumber, assets));
}

export async function renderCs2MapDataChartPngAsync(
  series: Cs2SeriesSummary,
  mapNumber: number,
  assets: Cs2ChartAssetBundle = createEmptyCs2ChartAssets()
): Promise<Buffer> {
  return svgToPngBufferAsync(buildCs2MapDataChartSvg(series, mapNumber, assets));
}

function selectStandoutMapForMvp(series: Cs2SeriesSummary): {
  map: Cs2MapSummary | null;
  mvpMapEntry: NonNullable<Cs2SeriesSummary['mvp']>['maps'][number] | null;
} {
  const mvp = series.mvp;
  if (!mvp || mvp.maps.length === 0) {
    const fallback = series.maps.find((m) => m.rounds.length > 0) ?? series.maps[0] ?? null;
    return { map: fallback, mvpMapEntry: null };
  }

  const mapByNumber = new Map<number, Cs2MapSummary>();
  for (const m of series.maps) {
    mapByNumber.set(m.mapNumber, m);
  }
  const ranked = [...mvp.maps]
    .map((entry) => ({
      entry,
      map: mapByNumber.get(entry.mapNumber) ?? null,
    }))
    .filter((item) => item.map !== null);

  if (ranked.length === 0) {
    const fallback = series.maps.find((m) => m.rounds.length > 0) ?? series.maps[0] ?? null;
    return { map: fallback, mvpMapEntry: mvp.maps[0] ?? null };
  }

  ranked.sort((x, y) => {
    const hasRoundsX = (x.map?.rounds.length ?? 0) > 0 ? 1 : 0;
    const hasRoundsY = (y.map?.rounds.length ?? 0) > 0 ? 1 : 0;
    if (hasRoundsY !== hasRoundsX) return hasRoundsY - hasRoundsX;
    const rx = x.entry.rating ?? -1;
    const ry = y.entry.rating ?? -1;
    if (ry !== rx) return ry - rx;
    const ax = x.entry.adr ?? 0;
    const ay = y.entry.adr ?? 0;
    if (ay !== ax) return ay - ax;
    if (y.entry.won !== x.entry.won) return y.entry.won ? 1 : -1;
    return (y.entry.kills - y.entry.deaths) - (x.entry.kills - x.entry.deaths);
  });

  const best = ranked[0]!;
  return { map: best.map, mvpMapEntry: best.entry };
}

function renderMvpMapLogPanelSvg(
  series: Cs2SeriesSummary,
  bestMapNumber: number | null,
  assets: Cs2ChartAssetBundle
): string {
  const mvp = series.mvp!;
  const x = 52;
  const y = 338;
  const w = 404;
  const h = 188;
  const shownMaps = mvp.maps.slice(0, 5);
  const bodyY = y + 24;
  const bodyH = h - 24;

  const nodes: string[] = [
    `<rect x="${x}" y="${y}" width="${w}" height="24" fill="${CRIMSON}"/>`,
    `<text x="${x + 12}" y="${y + 16}" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${WHITE}" letter-spacing="1">SERIES MAP LOG  •  ${mvp.mapsPlayed} MAP${mvp.mapsPlayed === 1 ? '' : 'S'}</text>`,
    `<rect x="${x}" y="${bodyY}" width="${w}" height="${bodyH}" fill="#0c0607" stroke="${CRIMSON_LINE}" stroke-width="1"/>`,
  ];

  if (shownMaps.length === 0) {
    nodes.push(
      `<text x="${x + w / 2}" y="${bodyY + bodyH / 2 + 4}" text-anchor="middle" font-family="${FONT}" font-size="12" fill="${TEXT_MUTED}">Per-map log unavailable</text>`
    );
    return nodes.join('\n');
  }

  const rowH = Math.floor((bodyH - 4) / shownMaps.length);
  const compact = rowH < 36;

  shownMaps.forEach((m, idx) => {
    const ry = bodyY + 2 + idx * rowH;
    const isBest = bestMapNumber !== null && m.mapNumber === bestMapNumber;
    const rowBg = isBest ? '#26070a' : idx % 2 === 1 ? ROW_ALT : 'transparent';
    const mapKey = normalizeCs2MapKey(m.mapName);
    const mapImg = assets.mapImages[mapKey];
    const [fbTop, fbBot] = getMapFallbackGradient(m.mapName);
    const thumbX = x + 8;
    const thumbY = ry + 3;
    const thumbW = 54;
    const thumbH = rowH - 6;
    const clipId = `cs2-log-thumb-${idx}`;
    const rText = m.rating !== null ? `R3.0 ${m.rating.toFixed(2)}` : 'R3.0 —';
    const adrPart = m.adr !== undefined ? `${m.adr.toFixed(0)} ADR` : '';
    const badgeFill = m.won ? '#166534' : '#7f1d1d';
    const badgeLabel = m.won ? 'WIN' : 'LOSS';

    nodes.push(
      `<defs>`,
      `  <linearGradient id="cs2-log-fb-${idx}" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="${fbTop}"/><stop offset="100%" stop-color="${fbBot}"/></linearGradient>`,
      `  <clipPath id="${clipId}"><rect x="${thumbX}" y="${thumbY}" width="${thumbW}" height="${thumbH}" rx="2"/></clipPath>`,
      `</defs>`
    );

    if (rowBg !== 'transparent') {
      nodes.push(`<rect x="${x + 1}" y="${ry}" width="${w - 2}" height="${rowH}" fill="${rowBg}"/>`);
    }
    if (isBest) {
      nodes.push(`<rect x="${x + 1}" y="${ry}" width="4" height="${rowH}" fill="${CRIMSON_BRIGHT}"/>`);
    }
    if (idx > 0) {
      nodes.push(`<line x1="${x + 6}" y1="${ry}" x2="${x + w - 6}" y2="${ry}" stroke="#2f1014" stroke-width="1"/>`);
    }

    nodes.push(
      `<rect x="${thumbX}" y="${thumbY}" width="${thumbW}" height="${thumbH}" rx="2" fill="url(#cs2-log-fb-${idx})"/>`
    );
    if (mapImg) {
      nodes.push(
        `<image href="${mapImg}" x="${thumbX}" y="${thumbY}" width="${thumbW}" height="${thumbH}" preserveAspectRatio="xMidYMid slice" clip-path="url(#${clipId})"/>`
      );
    }

    if (compact) {
      nodes.push(
        `<text x="${x + 70}" y="${ry + rowH / 2 + 4}" font-family="${FONT}" font-size="11" font-weight="700" fill="${WHITE}">${escapeXml(truncateText(m.mapName.toUpperCase(), 9))}</text>`,
        `<rect x="${x + 150}" y="${ry + Math.round((rowH - 16) / 2)}" width="38" height="16" rx="2" fill="${badgeFill}"/>`,
        `<text x="${x + 169}" y="${ry + rowH / 2 + 3.5}" text-anchor="middle" font-family="${FONT}" font-size="8.5" font-weight="700" fill="${WHITE}">${badgeLabel}</text>`,
        `<text x="${x + 196}" y="${ry + rowH / 2 + 4}" font-family="${FONT}" font-size="11" font-weight="700" fill="${TEXT_SOFT}">${escapeXml(m.score)}</text>`,
        `<text x="${x + w - 10}" y="${ry + rowH / 2 + 4}" text-anchor="end" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${WHITE}">${escapeXml(`${rText} • ${m.kills}-${m.deaths}`)}</text>`
      );
    } else {
      nodes.push(
        `<text x="${x + 70}" y="${ry + 16}" font-family="${FONT}" font-size="12" font-weight="700" fill="${WHITE}">${escapeXml(truncateText(m.mapName.toUpperCase(), 11))}</text>`,
        `<rect x="${x + 70}" y="${ry + 21}" width="38" height="14" rx="2" fill="${badgeFill}"/>`,
        `<text x="${x + 89}" y="${ry + 31.5}" text-anchor="middle" font-family="${FONT}" font-size="8" font-weight="700" fill="${WHITE}">${badgeLabel}</text>`,
        `<text x="${x + 115}" y="${ry + 32}" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${TEXT_SOFT}">${escapeXml(m.score)}</text>`,
        `<text x="${x + w - 12}" y="${ry + 16}" text-anchor="end" font-family="${FONT}" font-size="12" font-weight="700" fill="${isBest ? '#ff6b70' : WHITE}">${escapeXml(rText)}</text>`,
        `<text x="${x + w - 12}" y="${ry + 32}" text-anchor="end" font-family="${FONT}" font-size="10" fill="${TEXT_MUTED}">${escapeXml(adrPart ? `${m.kills}-${m.deaths}  •  ${adrPart}` : `${m.kills}-${m.deaths}`)}</text>`
      );
    }
  });

  return nodes.join('\n');
}

function renderStandoutRoundTimelineSvg(
  standoutMap: Cs2MapSummary | null,
  mvpMapEntry: NonNullable<Cs2SeriesSummary['mvp']>['maps'][number] | null,
  mvpSide: 'a' | 'b'
): string {
  const x = 492;
  const w = 656;
  const headerY = 432;

  const mapTitle = standoutMap
    ? `STANDOUT MAP: ${standoutMap.mapName.toUpperCase()}${mvpMapEntry ? ` (${mvpMapEntry.score})` : ''}`
    : 'ROUND TIMELINE';
  const rightStats = mvpMapEntry
    ? `R3.0 ${mvpMapEntry.rating !== null ? mvpMapEntry.rating.toFixed(2) : '—'}  •  ${mvpMapEntry.kills}-${mvpMapEntry.deaths}`
    : '';

  const nodes: string[] = [
    `<line x1="${x}" y1="408" x2="${x + w}" y2="408" stroke="${CRIMSON_LINE}" stroke-width="1"/>`,
    `<text x="${x}" y="${headerY}" font-family="${FONT}" font-size="11.5" font-weight="700" fill="${TEXT_SOFT}" letter-spacing="1">${escapeXml(mapTitle)}</text>`,
    `<text x="${x + w}" y="${headerY}" text-anchor="end" font-family="${FONT}" font-size="11.5" font-weight="700" fill="${WHITE}" letter-spacing="0.6">${escapeXml(rightStats)}</text>`,
  ];

  const rounds = standoutMap?.rounds ?? [];
  if (rounds.length === 0) {
    nodes.push(
      `<rect x="${x}" y="448" width="${w}" height="122" rx="4" fill="#0d0708" stroke="${CRIMSON_LINE}" stroke-width="1"/>`,
      `<text x="${x + w / 2}" y="514" text-anchor="middle" font-family="${FONT}" font-size="13" fill="${TEXT_MUTED}">Round-by-round timeline unavailable</text>`
    );
    return nodes.join('\n');
  }

  const count = Math.min(rounds.length, 36);
  const gap = count > 26 ? 2 : 3;
  const htW = count > 12 ? 22 : 0;
  const otW = count > 24 ? 18 : 0;
  const dividerTotalW = (htW > 0 ? htW + 4 : 0) + (otW > 0 ? otW + 4 : 0);
  const cellW = Math.max(11, Math.min(24, Math.floor((w - (count - 1) * gap - dividerTotalW) / count)));
  const totalRenderedW = count * cellW + (count - 1) * gap + dividerTotalW;
  let cursorX = x + Math.floor((w - totalRenderedW) / 2);

  const topY = 456;
  const topH = 32;
  const midY = 494;
  const midH = 28;
  const botY = 528;
  const botH = 30;
  const iconScale = cellW < 15 ? 0.72 : cellW < 20 ? 0.88 : 1.05;

  for (let i = 0; i < count; i += 1) {
    const r = rounds[i]!;
    if (r.roundNumber === 13 && htW > 0) {
      nodes.push(
        `<rect x="${cursorX + 1}" y="${topY - 2}" width="${htW}" height="106" rx="2" fill="${CRIMSON}"/>`,
        `<text transform="translate(${cursorX + 1 + htW / 2 + 3.5},${topY + 51}) rotate(-90)" text-anchor="middle" font-family="${FONT}" font-size="9.5" font-weight="700" fill="${WHITE}" letter-spacing="1.2">HALF TIME</text>`
      );
      cursorX += htW + 4;
    } else if (r.roundNumber === 25 && otW > 0) {
      nodes.push(
        `<rect x="${cursorX + 1}" y="${topY - 2}" width="${otW}" height="106" rx="2" fill="${CRIMSON_DEEP}"/>`,
        `<text transform="translate(${cursorX + 1 + otW / 2 + 3.5},${topY + 51}) rotate(-90)" text-anchor="middle" font-family="${FONT}" font-size="9" font-weight="700" fill="${WHITE}" letter-spacing="1">OT</text>`
      );
      cursorX += otW + 4;
    }

    const mvpWon = r.winnerSide === mvpSide;
    const mvpSideInRound: 'ct' | 't' = mvpWon
      ? r.teamSide
      : r.teamSide === 'ct'
        ? 't'
        : 'ct';
    const sideColor = mvpSideInRound === 'ct' ? CT_BLUE : T_GOLD;
    const labelText = cellW >= 18 ? `R${r.roundNumber}` : String(r.roundNumber);
    const labelFont = cellW >= 22 ? 8.5 : cellW >= 18 ? 7.2 : 6.8;

    // Top row: MVP team win method badge
    if (mvpWon) {
      nodes.push(
        `<rect x="${cursorX}" y="${topY}" width="${cellW}" height="${topH}" rx="2" fill="${CRIMSON}"/>`,
        renderCs2MethodIconSvg(r.method, cursorX + cellW / 2, topY + topH / 2, iconScale, WHITE, CRIMSON)
      );
    } else {
      nodes.push(
        `<rect x="${cursorX}" y="${topY}" width="${cellW}" height="${topH}" rx="2" fill="#13090b" stroke="#2d1316" stroke-width="1"/>`
      );
    }

    // Middle row: solid filled if won, hollow colored outline if lost
    if (mvpWon) {
      const textFill = mvpSideInRound === 'ct' ? WHITE : '#1f1402';
      nodes.push(
        `<rect x="${cursorX}" y="${midY}" width="${cellW}" height="${midH}" rx="2" fill="${sideColor}"/>`,
        `<text x="${cursorX + cellW / 2}" y="${midY + midH / 2 + 3}" text-anchor="middle" font-family="${FONT}" font-size="${labelFont}" font-weight="700" fill="${textFill}">${labelText}</text>`
      );
    } else {
      nodes.push(
        `<rect x="${cursorX + 0.75}" y="${midY + 0.75}" width="${cellW - 1.5}" height="${midH - 1.5}" rx="2" fill="#0a0607" stroke="${sideColor}" stroke-width="1.5"/>`,
        `<text x="${cursorX + cellW / 2}" y="${midY + midH / 2 + 3}" text-anchor="middle" font-family="${FONT}" font-size="${labelFont}" font-weight="700" fill="#e2d1d3">${labelText}</text>`
      );
    }

    // Bottom row: opponent win method badge when round was lost
    if (!mvpWon) {
      nodes.push(
        `<rect x="${cursorX}" y="${botY}" width="${cellW}" height="${botH}" rx="2" fill="#14080a" stroke="#591a20" stroke-width="1"/>`,
        renderCs2MethodIconSvg(r.method, cursorX + cellW / 2, botY + botH / 2, iconScale, '#e04f55', '#14080a')
      );
    } else {
      nodes.push(
        `<rect x="${cursorX}" y="${botY}" width="${cellW}" height="${botH}" rx="2" fill="#0d0708" stroke="#241013" stroke-width="1"/>`
      );
    }

    cursorX += cellW + gap;
  }

  // Centered legend matching PGL Standout Player silhouette
  const legY = 588;
  nodes.push(
    `<rect x="572" y="${legY}" width="16" height="16" rx="2" fill="${CRIMSON}"/>`,
    renderCs2MethodIconSvg('elim', 580, legY + 8, 0.78, WHITE, CRIMSON),
    `<text x="595" y="${legY + 12}" font-family="${FONT}" font-size="9.5" font-weight="700" fill="${TEXT_SOFT}" letter-spacing="0.6">WIN METHOD</text>`,

    `<rect x="698" y="${legY}" width="9" height="16" fill="${CT_BLUE}"/>`,
    `<rect x="707" y="${legY}" width="9" height="16" fill="${T_GOLD}"/>`,
    `<text x="723" y="${legY + 12}" font-family="${FONT}" font-size="9.5" font-weight="700" fill="${TEXT_SOFT}" letter-spacing="0.6">ROUND WON (CT / T)</text>`,

    `<rect x="880" y="${legY + 1}" width="8" height="14" fill="#0a0607" stroke="${CT_BLUE}" stroke-width="1.5"/>`,
    `<rect x="891" y="${legY + 1}" width="8" height="14" fill="#0a0607" stroke="${T_GOLD}" stroke-width="1.5"/>`,
    `<text x="907" y="${legY + 12}" font-family="${FONT}" font-size="9.5" font-weight="700" fill="${TEXT_SOFT}" letter-spacing="0.6">ROUND LOST</text>`
  );

  return nodes.join('\n');
}

/**
 * Page 2 — PGL Broadcast Post-Series MVP / Standout Player Card (1200x675).
 * Strict rule: ONLY generated after the entire BO1/BO3/BO5 series completes.
 */
function buildCs2SeriesMvpCardSvg(
  series: Cs2SeriesSummary,
  assets: Cs2ChartAssetBundle = createEmptyCs2ChartAssets()
): string | null {
  if (!series.completed || !series.mvp) {
    return null;
  }

  const mvp = series.mvp;
  const teamLogo = assets.teamLogos[mvp.teamId] ?? assets.teamLogos[mvp.teamCode];
  const mvpSide: 'a' | 'b' =
    mvp.teamSide ?? (mvp.teamId === series.teamA.id ? 'a' : 'b');

  const { map: standoutMap, mvpMapEntry } = selectStandoutMapForMvp(series);
  const bestMapNumber = mvpMapEntry?.mapNumber ?? null;

  const ratingText = mvp.avgRating !== null ? mvp.avgRating.toFixed(2) : '—';
  const kpi3Label = mvp.avgKastPct !== null ? 'KAST %' : 'KILLS';
  const kpi3Value =
    mvp.avgKastPct !== null ? `${mvp.avgKastPct.toFixed(1)}%` : String(mvp.totalKills);
  const diffStr = mvp.kdDiff >= 0 ? `+${mvp.kdDiff}` : String(mvp.kdDiff);
  const bestMapLabel = mvpMapEntry
    ? `${mvpMapEntry.mapName.toUpperCase()} (${mvpMapEntry.rating !== null ? mvpMapEntry.rating.toFixed(2) : '—'})`
    : '—';

  const ignUpper = truncateText(mvp.ign.toUpperCase(), 14);
  const ignSize = ignUpper.length > 11 ? 24 : ignUpper.length > 8 ? 30 : 36;
  const teamNameUpper = truncateText(mvp.teamName.toUpperCase(), 22);
  const tourneyUpper = truncateText(series.tournamentName.toUpperCase(), 42);
  const scorePill = `${series.teamA.code.toUpperCase()} ${series.teamA.mapWins} - ${series.teamB.mapWins} ${series.teamB.code.toUpperCase()}  •  BO${series.bestOf}`;

  const kpiCards = [
    { label: 'RATING 3.0', value: ratingText, x: 492 },
    { label: 'ADR', value: mvp.avgAdr.toFixed(1), x: 715 },
    { label: kpi3Label, value: kpi3Value, x: 938 },
  ];

  const nodes: string[] = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    `<defs>`,
    `  <radialGradient id="cs2-mvp-backlight" cx="50%" cy="38%" r="58%">`,
    `    <stop offset="0%" stop-color="${CRIMSON}" stop-opacity="0.34"/>`,
    `    <stop offset="60%" stop-color="#220508" stop-opacity="0.92"/>`,
    `    <stop offset="100%" stop-color="#0b0506" stop-opacity="1"/>`,
    `  </radialGradient>`,
    `  <linearGradient id="cs2-portrait-scrim" x1="0" y1="0" x2="0" y2="1">`,
    `    <stop offset="0%" stop-color="#0b0506" stop-opacity="0"/>`,
    `    <stop offset="65%" stop-color="#0b0506" stop-opacity="0.12"/>`,
    `    <stop offset="100%" stop-color="#0b0506" stop-opacity="0.82"/>`,
    `  </linearGradient>`,
    `  <clipPath id="cs2-mvp-portrait-clip"><rect x="52" y="42" width="404" height="284"/></clipPath>`,
    `</defs>`,
    renderPglBackdropSvg('CS2', 'MVP', 'mvp'),
    // Left Column: Player Portrait Showcase
    `<rect x="52" y="42" width="404" height="284" fill="url(#cs2-mvp-backlight)" stroke="${CRIMSON_BORDER}" stroke-width="1.5"/>`,
  ];

  if (teamLogo && !assets.mvpPortrait) {
    nodes.push(
      `<image href="${teamLogo}" x="164" y="94" width="180" height="180" preserveAspectRatio="xMidYMid meet" opacity="0.12" clip-path="url(#cs2-mvp-portrait-clip)"/>`
    );
  }

  if (assets.mvpPortrait) {
    nodes.push(
      `<image href="${assets.mvpPortrait}" x="52" y="42" width="404" height="284" preserveAspectRatio="xMidYMin slice" clip-path="url(#cs2-mvp-portrait-clip)"/>`,
      `<rect x="52" y="42" width="404" height="284" fill="url(#cs2-portrait-scrim)" clip-path="url(#cs2-mvp-portrait-clip)"/>`
    );
  } else if (teamLogo) {
    nodes.push(
      `<image href="${teamLogo}" x="186" y="106" width="136" height="136" preserveAspectRatio="xMidYMid meet"/>`,
      `<rect x="194" y="256" width="120" height="26" rx="3" fill="${CRIMSON}"/>`,
      `<text x="254" y="273" text-anchor="middle" font-family="${FONT}" font-size="12" font-weight="700" fill="${WHITE}" letter-spacing="1.4">${escapeXml(mvp.teamCode.toUpperCase())} MVP</text>`
    );
  } else {
    nodes.push(
      `<text x="254" y="204" text-anchor="middle" font-family="${FONT}" font-size="88" font-weight="700" fill="${WHITE}" fill-opacity="0.9">${escapeXml(mvp.ign.slice(0, 2).toUpperCase())}</text>`,
      `<rect x="194" y="246" width="120" height="26" rx="3" fill="${CRIMSON}"/>`,
      `<text x="254" y="263" text-anchor="middle" font-family="${FONT}" font-size="12" font-weight="700" fill="${WHITE}" letter-spacing="1.4">${escapeXml(mvp.teamCode.toUpperCase())} MVP</text>`
    );
  }

  // Top-left SERIES MVP ribbon
  nodes.push(
    `<rect x="52" y="42" width="118" height="26" fill="${CRIMSON}"/>`,
    `<text x="111" y="59" text-anchor="middle" font-family="${FONT}" font-size="11" font-weight="700" fill="${WHITE}" letter-spacing="1.1">SERIES MVP</text>`,
    // Left Column: Series Map Breakdown Panel
    renderMvpMapLogPanelSvg(series, bestMapNumber, assets),
    // Left Column: Bottom-Left Player Nameplate (exact PGL silhouette)
    renderTeamLogoInCrimsonTile(52, 540, 84, mvp.teamCode, teamLogo),
    `<rect x="140" y="540" width="4" height="84" fill="${WHITE}"/>`,
    `<rect x="148" y="540" width="6" height="84" fill="${CRIMSON}"/>`,
    `<rect x="158" y="540" width="292" height="84" fill="${WHITE}"/>`,
    `<rect x="450" y="540" width="6" height="84" fill="${CRIMSON}"/>`,
    `<text x="174" y="584" font-family="${FONT}" font-size="${ignSize}" font-weight="700" fill="${TEXT_DARK}" letter-spacing="0.5">${escapeXml(ignUpper)}</text>`,
    `<text x="174" y="608" font-family="${FONT}" font-size="14" font-weight="700" fill="${CRIMSON}" letter-spacing="0.8">${escapeXml(teamNameUpper)}</text>`,
    // Right Column: Header
    `<text x="820" y="54" text-anchor="middle" font-family="${FONT}" font-size="12" font-weight="700" fill="${TEXT_SOFT}" letter-spacing="1.5">${escapeXml(tourneyUpper)}</text>`,
    condensedTextSvg('STANDOUT PLAYER', 820, 110, 56, 0.84, CRIMSON, 1.2),
    `<rect x="675" y="124" width="290" height="30" rx="3" fill="${WHITE}"/>`,
    `<text x="820" y="144" text-anchor="middle" font-family="${FONT}" font-size="13.5" font-weight="700" fill="${TEXT_DARK}" letter-spacing="1">${escapeXml(scorePill)}</text>`
  );

  // Right Column: 3 Giant KPI Cards
  for (const card of kpiCards) {
    const valSize = card.value.length >= 5 ? 50 : 58;
    nodes.push(
      `<rect x="${card.x}" y="172" width="210" height="34" fill="${CRIMSON}"/>`,
      `<text x="${card.x + 105}" y="195" text-anchor="middle" font-family="${FONT}" font-size="14.5" font-weight="700" fill="${WHITE}" letter-spacing="1">${escapeXml(card.label)}</text>`,
      `<rect x="${card.x}" y="206" width="210" height="136" fill="${OBSIDIAN}" stroke="${CRIMSON_BORDER}" stroke-width="1.5"/>`,
      condensedTextSvg(card.value, card.x + 105, 294, valSize, 0.84, WHITE, 0.5)
    );
  }

  // Right Column: Compact Series Stat Strip
  nodes.push(
    `<rect x="492" y="354" width="656" height="36" rx="3" fill="#120709" stroke="${CRIMSON_LINE}" stroke-width="1"/>`,
    `<text x="562" y="376" text-anchor="middle" font-family="${FONT}" font-size="11" font-weight="700" fill="${WHITE}" letter-spacing="0.6">${escapeXml(`K-D: ${mvp.totalKills}-${mvp.totalDeaths}`)}</text>`,
    `<line x1="636" y1="362" x2="636" y2="382" stroke="${CRIMSON_LINE}" stroke-width="1"/>`,
    `<text x="700" y="376" text-anchor="middle" font-family="${FONT}" font-size="11" font-weight="700" fill="${mvp.kdDiff >= 0 ? '#4ade80' : '#f87171'}" letter-spacing="0.6">${escapeXml(`DIFF: ${diffStr}`)}</text>`,
    `<line x1="764" y1="362" x2="764" y2="382" stroke="${CRIMSON_LINE}" stroke-width="1"/>`,
    `<text x="822" y="376" text-anchor="middle" font-family="${FONT}" font-size="11" font-weight="700" fill="${TEXT_SOFT}" letter-spacing="0.6">${escapeXml(`MAPS: ${mvp.mapsPlayed}`)}</text>`,
    `<line x1="880" y1="362" x2="880" y2="382" stroke="${CRIMSON_LINE}" stroke-width="1"/>`,
    `<text x="1014" y="376" text-anchor="middle" font-family="${FONT}" font-size="11" font-weight="700" fill="${WHITE}" letter-spacing="0.6">${escapeXml(`BEST: ${truncateText(bestMapLabel, 18)}`)}</text>`,
    // Bottom-Right Standout Map Round Timeline
    renderStandoutRoundTimelineSvg(standoutMap, mvpMapEntry, mvpSide),
    `</svg>`
  );

  return nodes.join('\n');
}

export function renderCs2SeriesMvpCardPng(
  series: Cs2SeriesSummary,
  assets: Cs2ChartAssetBundle = createEmptyCs2ChartAssets()
): Buffer | null {
  const svg = buildCs2SeriesMvpCardSvg(series, assets);
  return svg === null ? null : svgToPngBuffer(svg);
}

export async function renderCs2SeriesMvpCardPngAsync(
  series: Cs2SeriesSummary,
  assets: Cs2ChartAssetBundle = createEmptyCs2ChartAssets()
): Promise<Buffer | null> {
  const svg = buildCs2SeriesMvpCardSvg(series, assets);
  return svg === null ? null : svgToPngBufferAsync(svg);
}
