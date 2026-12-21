import { escapeXml, svgToPngBuffer } from './svgRenderer.js';
import {
  createEmptyCs2ChartAssets,
  type Cs2ChartAssetBundle,
} from '../providers/cs2/cs2Assets.js';
import type {
  Cs2MapSummary,
  Cs2PlayerMapStat,
  Cs2RoundOutcome,
  Cs2SeriesSummary,
} from '../providers/cs2/cs2SeriesSummary.js';

const FONT = 'DejaVu Sans, Arial, Helvetica, sans-serif';
const BG = '#0d131a';
const CARD = '#16202a';
const CARD_ALT = '#1e2b38';
const DIVIDER = '#2a3a4a';
const TEXT = '#f8fafc';
const MUTED = '#94a3b8';
const CT_COLOR = '#38bdf8';
const T_COLOR = '#f59e0b';
const CS2_GOLD = '#de9b35';
const GOOD = '#4ade80';
const BAD = '#f87171';

const MAP_TINTS: Record<string, string> = {
  dust2: '#c29248',
  mirage: '#b07b4f',
  inferno: '#b8533b',
  nuke: '#3b82a6',
  ancient: '#4f7c5c',
  anubis: '#b59254',
  train: '#64748b',
  overpass: '#5b7268',
  cache: '#4d7c4f',
  vertigo: '#5b7ea8',
};

function getMapTint(mapName: string): string {
  const key = mapName.toLowerCase().replace(/[^a-z0-9]/g, '');
  return MAP_TINTS[key] ?? CS2_GOLD;
}

function ratingColor(rating: number | null): string {
  if (rating === null) return MUTED;
  if (rating >= 1.15) return GOOD;
  if (rating < 0.95) return BAD;
  return TEXT;
}

function renderMonogram(
  cx: number,
  cy: number,
  r: number,
  code: string,
  color: string,
  logoUri?: string
): string {
  if (logoUri) {
    return [
      `<circle cx="${cx}" cy="${cy}" r="${r}" fill="#0f1821" stroke="${color}" stroke-width="2"/>`,
      `<image href="${logoUri}" x="${cx - r + 6}" y="${cy - r + 6}" width="${(r - 6) * 2}" height="${(r - 6) * 2}" preserveAspectRatio="xMidYMid meet"/>`,
    ].join('\n');
  }
  const label = code.slice(0, 4).toUpperCase();
  return [
    `<circle cx="${cx}" cy="${cy}" r="${r}" fill="${color}" fill-opacity="0.2" stroke="${color}" stroke-width="2"/>`,
    `<text x="${cx}" y="${cy + 5}" text-anchor="middle" font-family="${FONT}" font-size="${label.length >= 4 ? 11 : 13}" font-weight="700" fill="${TEXT}">${escapeXml(label)}</text>`,
  ].join('\n');
}

function roundMethodLetter(method: Cs2RoundOutcome['method']): string {
  if (method === 'defuse') return 'D';
  if (method === 'bomb') return 'B';
  if (method === 'time') return 'T';
  if (method === 'elim') return 'E';
  return '';
}

function renderRoundTimelineSvg(
  map: Cs2MapSummary,
  codeA: string,
  codeB: string,
  x: number,
  y: number,
  width: number
): string {
  const height = 104;
  const nodes: string[] = [
    `<rect x="${x}" y="${y}" width="${width}" height="${height}" rx="12" fill="${CARD}"/>`,
    `<text x="${x + 18}" y="${y + 24}" font-family="${FONT}" font-size="13" font-weight="700" fill="${TEXT}">ROUND TIMELINE</text>`,
    `<text x="${x + width - 18}" y="${y + 24}" text-anchor="end" font-family="${FONT}" font-size="10.5" fill="${MUTED}">CT (blue) · T (gold)  |  E=Elim  D=Defuse  B=Bomb  T=Time</text>`,
    `<text x="${x + 18}" y="${y + 54}" font-family="${FONT}" font-size="12" font-weight="700" fill="${CT_COLOR}">${escapeXml(codeA)}</text>`,
    `<text x="${x + 18}" y="${y + 82}" font-family="${FONT}" font-size="12" font-weight="700" fill="${T_COLOR}">${escapeXml(codeB)}</text>`,
  ];

  const rounds = map.rounds;
  if (rounds.length === 0) {
    nodes.push(
      `<text x="${x + width / 2}" y="${y + 68}" text-anchor="middle" font-family="${FONT}" font-size="12" fill="${MUTED}">Round-by-round timeline unavailable</text>`
    );
    return nodes.join('\n');
  }

  const startX = x + 78;
  const availW = width - 96;
  const count = Math.min(rounds.length, 36);
  const gap = count > 26 ? 2 : 3;
  const dividerBonus = count > 24 ? 18 : count > 12 ? 10 : 0;
  const boxW = Math.max(14, Math.min(28, Math.floor((availW - (count - 1) * gap - dividerBonus) / count)));
  const boxH = 22;

  let cursorX = startX;
  for (let i = 0; i < count; i += 1) {
    const r = rounds[i]!;
    if (r.roundNumber === 13 || r.roundNumber === 25) {
      nodes.push(
        `<line x1="${cursorX + 2}" y1="${y + 38}" x2="${cursorX + 2}" y2="${y + 90}" stroke="${MUTED}" stroke-width="1.5" stroke-dasharray="3,2"/>`
      );
      cursorX += 8;
    }

    const fill = r.teamSide === 'ct' ? CT_COLOR : T_COLOR;
    const textFill = r.teamSide === 'ct' ? '#082f49' : '#271702';
    const winY = r.winnerSide === 'a' ? y + 39 : y + 67;
    const marker = roundMethodLetter(r.method);

    nodes.push(
      `<text x="${cursorX + boxW / 2}" y="${y + 35}" text-anchor="middle" font-family="${FONT}" font-size="8.5" fill="${MUTED}">${r.roundNumber}</text>`,
      `<rect x="${cursorX}" y="${y + 39}" width="${boxW}" height="${boxH}" rx="4" fill="#0f1821"/>`,
      `<rect x="${cursorX}" y="${y + 67}" width="${boxW}" height="${boxH}" rx="4" fill="#0f1821"/>`,
      `<rect x="${cursorX}" y="${winY}" width="${boxW}" height="${boxH}" rx="4" fill="${fill}"/>`
    );
    if (marker) {
      nodes.push(
        `<text x="${cursorX + boxW / 2}" y="${winY + 15}" text-anchor="middle" font-family="${FONT}" font-size="10" font-weight="700" fill="${textFill}">${marker}</text>`
      );
    }

    cursorX += boxW + gap;
  }

  return nodes.join('\n');
}

function renderPlayerTableSvg(
  title: string,
  accent: string,
  players: readonly Cs2PlayerMapStat[],
  maxAdr: number,
  x: number,
  y: number,
  width: number
): string {
  const rowH = 54;
  const headerH = 62;
  const totalH = headerH + Math.max(5, players.length) * rowH + 10;

  const nodes: string[] = [
    `<rect x="${x}" y="${y}" width="${width}" height="${totalH}" rx="12" fill="${CARD}"/>`,
    `<rect x="${x}" y="${y}" width="6" height="${totalH}" rx="3" fill="${accent}"/>`,
    `<text x="${x + 20}" y="${y + 28}" font-family="${FONT}" font-size="14" font-weight="700" fill="${TEXT}">${escapeXml(title)}</text>`,
    `<text x="${x + 202}" y="${y + 50}" font-family="${FONT}" font-size="10" font-weight="700" fill="${MUTED}">R3.0</text>`,
    `<text x="${x + 266}" y="${y + 50}" font-family="${FONT}" font-size="10" font-weight="700" fill="${MUTED}">ADR</text>`,
    `<text x="${x + 382}" y="${y + 50}" font-family="${FONT}" font-size="10" font-weight="700" fill="${MUTED}">K - D</text>`,
    `<text x="${x + 448}" y="${y + 50}" font-family="${FONT}" font-size="10" font-weight="700" fill="${MUTED}">+/-</text>`,
    `<text x="${x + 500}" y="${y + 50}" font-family="${FONT}" font-size="10" font-weight="700" fill="${MUTED}">KAST</text>`,
    `<line x1="${x + 16}" y1="${y + headerH - 4}" x2="${x + width - 16}" y2="${y + headerH - 4}" stroke="${DIVIDER}" stroke-width="1"/>`,
  ];

  const sorted = [...players].sort(
    (a, b) => (b.rating ?? 0) - (a.rating ?? 0) || b.adr - a.adr || b.kdDiff - a.kdDiff
  );

  sorted.slice(0, 5).forEach((p, idx) => {
    const ry = y + headerH + idx * rowH;
    if (idx % 2 === 1) {
      nodes.push(
        `<rect x="${x + 10}" y="${ry}" width="${width - 20}" height="${rowH - 2}" rx="6" fill="${CARD_ALT}" fill-opacity="0.55"/>`
      );
    }

    const initials = p.ign.slice(0, 2).toUpperCase();
    const adrBarMaxW = 90;
    const adrW = Math.max(4, Math.round((p.adr / Math.max(1, maxAdr)) * adrBarMaxW));
    const ratingText = p.rating !== null ? p.rating.toFixed(2) : '—';
    const kastText = p.kastPct !== null ? `${p.kastPct.toFixed(1)}%` : '—';
    const diffText = p.kdDiff > 0 ? `+${p.kdDiff}` : String(p.kdDiff);
    const diffColor = p.kdDiff > 0 ? GOOD : p.kdDiff < 0 ? BAD : MUTED;

    nodes.push(
      `<rect x="${x + 18}" y="${ry + 10}" width="34" height="34" rx="8" fill="${accent}" fill-opacity="0.16" stroke="${accent}" stroke-width="1"/>`,
      `<text x="${x + 35}" y="${ry + 31}" text-anchor="middle" font-family="${FONT}" font-size="11" font-weight="700" fill="${TEXT}">${escapeXml(initials)}</text>`,
      `<text x="${x + 62}" y="${ry + 31}" font-family="${FONT}" font-size="13" font-weight="700" fill="${TEXT}">${escapeXml(p.ign.slice(0, 15))}</text>`,
      `<text x="${x + 202}" y="${ry + 31}" font-family="${FONT}" font-size="12.5" font-weight="700" fill="${ratingColor(p.rating)}">${escapeXml(ratingText)}</text>`,
      `<text x="${x + 266}" y="${ry + 25}" font-family="${FONT}" font-size="11.5" font-weight="700" fill="${TEXT}">${p.adr.toFixed(1)}</text>`,
      `<rect x="${x + 266}" y="${ry + 33}" width="${adrBarMaxW}" height="6" rx="3" fill="${BG}"/>`,
      `<rect x="${x + 266}" y="${ry + 33}" width="${adrW}" height="6" rx="3" fill="${accent}"/>`,
      `<text x="${x + 382}" y="${ry + 31}" font-family="${FONT}" font-size="12" font-weight="600" fill="${TEXT}">${p.kills}-${p.deaths}</text>`,
      `<text x="${x + 448}" y="${ry + 31}" font-family="${FONT}" font-size="12" font-weight="700" fill="${diffColor}">${escapeXml(diffText)}</text>`,
      `<text x="${x + 500}" y="${ry + 31}" font-family="${FONT}" font-size="11.5" fill="${TEXT}">${escapeXml(kastText)}</text>`
    );
  });

  if (players.length === 0) {
    nodes.push(
      `<text x="${x + width / 2}" y="${y + headerH + 80}" text-anchor="middle" font-family="${FONT}" font-size="12" fill="${MUTED}">Player stats unavailable</text>`
    );
  }

  return nodes.join('\n');
}

export function renderCs2MapDataChartPng(
  series: Cs2SeriesSummary,
  mapNumber: number,
  assets: Cs2ChartAssetBundle = createEmptyCs2ChartAssets()
): Buffer {
  const WIDTH = 1200;
  const HEIGHT = 675;
  const map = series.maps.find((m) => m.mapNumber === mapNumber) ?? series.maps[0];
  if (!map) {
    throw new Error(`CS2 map ${mapNumber} not found in series ${series.matchId}`);
  }

  const allPlayers = [...map.teamAPlayers, ...map.teamBPlayers];
  const maxAdr = allPlayers.reduce((acc, p) => Math.max(acc, p.adr), 100);
  const logoA = assets.teamLogos[series.teamA.id] ?? assets.teamLogos[series.teamA.code];
  const logoB = assets.teamLogos[series.teamB.id] ?? assets.teamLogos[series.teamB.code];
  const mapTint = getMapTint(map.mapName);

  const halfAText =
    map.teamACt !== null && map.teamAT !== null ? `CT ${map.teamACt} / T ${map.teamAT}` : '';
  const halfBText =
    map.teamBCt !== null && map.teamBT !== null ? `CT ${map.teamBCt} / T ${map.teamBT}` : '';
  const metaLabel = [
    series.tournamentName,
    `MAP ${map.mapNumber}: ${map.mapName.toUpperCase()}`,
    map.pickedBy ? `Pick: ${map.pickedBy}` : 'Decider',
  ].join('  •  ');

  const svgParts: string[] = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    `<defs>`,
    `  <linearGradient id="hdr-tint" x1="0" y1="0" x2="1" y2="1">`,
    `    <stop offset="0%" stop-color="${mapTint}" stop-opacity="0.28"/>`,
    `    <stop offset="50%" stop-color="${CARD}" stop-opacity="0.96"/>`,
    `    <stop offset="100%" stop-color="#0f1821" stop-opacity="1"/>`,
    `  </linearGradient>`,
    `</defs>`,
    `<rect width="${WIDTH}" height="${HEIGHT}" fill="${BG}"/>`,
    `<rect x="20" y="16" width="1160" height="122" rx="14" fill="url(#hdr-tint)" stroke="${DIVIDER}" stroke-width="1"/>`,
    `<rect x="20" y="16" width="1160" height="4" rx="2" fill="${CS2_GOLD}"/>`,
    `<text x="600" y="40" text-anchor="middle" font-family="${FONT}" font-size="12" font-weight="700" fill="${CS2_GOLD}">${escapeXml(metaLabel)}</text>`,
    renderMonogram(110, 82, 30, series.teamA.code, CT_COLOR, logoA),
    `<text x="158" y="80" font-family="${FONT}" font-size="20" font-weight="700" fill="${TEXT}">${escapeXml(series.teamA.name)}</text>`,
    `<text x="158" y="102" font-family="${FONT}" font-size="12" font-weight="600" fill="${MUTED}">${escapeXml(halfAText)}</text>`,
    renderMonogram(1090, 82, 30, series.teamB.code, T_COLOR, logoB),
    `<text x="1042" y="80" text-anchor="end" font-family="${FONT}" font-size="20" font-weight="700" fill="${TEXT}">${escapeXml(series.teamB.name)}</text>`,
    `<text x="1042" y="102" text-anchor="end" font-family="${FONT}" font-size="12" font-weight="600" fill="${MUTED}">${escapeXml(halfBText)}</text>`,
    `<rect x="502" y="50" width="196" height="62" rx="10" fill="${BG}" stroke="${DIVIDER}" stroke-width="1.5"/>`,
    `<text x="556" y="92" text-anchor="middle" font-family="${FONT}" font-size="34" font-weight="700" fill="${map.winnerSide === 'a' ? CT_COLOR : TEXT}">${map.teamAScore}</text>`,
    `<text x="600" y="89" text-anchor="middle" font-family="${FONT}" font-size="22" font-weight="700" fill="${MUTED}">:</text>`,
    `<text x="644" y="92" text-anchor="middle" font-family="${FONT}" font-size="34" font-weight="700" fill="${map.winnerSide === 'b' ? T_COLOR : TEXT}">${map.teamBScore}</text>`,
    `<text x="600" y="128" text-anchor="middle" font-family="${FONT}" font-size="11" fill="${MUTED}">Series Score: ${escapeXml(series.teamA.code)} ${series.teamA.mapWins} - ${series.teamB.mapWins} ${escapeXml(series.teamB.code)} (BO${series.bestOf})</text>`,
    renderRoundTimelineSvg(map, series.teamA.code, series.teamB.code, 20, 152, 1160),
    renderPlayerTableSvg(series.teamA.name, CT_COLOR, map.teamAPlayers, maxAdr, 20, 272, 570),
    renderPlayerTableSvg(series.teamB.name, T_COLOR, map.teamBPlayers, maxAdr, 610, 272, 570),
    `<text x="600" y="660" text-anchor="middle" font-family="${FONT}" font-size="10.5" fill="${MUTED}">Sport Reporter • CS2 Esports • Data: Dust2.us (HLTV) &amp; Liquipedia</text>`,
    `</svg>`,
  ];

  return svgToPngBuffer(svgParts.join('\n'));
}

export function renderCs2SeriesMvpCardPng(
  series: Cs2SeriesSummary,
  assets: Cs2ChartAssetBundle = createEmptyCs2ChartAssets()
): Buffer | null {
  // Strict rule: Series MVP card is ONLY generated after the entire BO1/BO3/BO5 series completes.
  if (!series.completed || !series.mvp) {
    return null;
  }

  const mvp = series.mvp;
  const WIDTH = 1200;
  const HEIGHT = 675;
  const teamLogo = assets.teamLogos[mvp.teamId] ?? assets.teamLogos[mvp.teamCode];
  const ratingText = mvp.avgRating !== null ? mvp.avgRating.toFixed(2) : '—';
  const kastText = mvp.avgKastPct !== null ? `${mvp.avgKastPct.toFixed(1)}%` : '—';
  const diffStr = mvp.kdDiff >= 0 ? `+${mvp.kdDiff}` : String(mvp.kdDiff);
  const kdText = `${mvp.totalKills}-${mvp.totalDeaths} (${diffStr})`;

  const nodes: string[] = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    `<defs><linearGradient id="cs2-mvp-bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#22190b"/><stop offset="50%" stop-color="${BG}"/><stop offset="100%" stop-color="#0b1f2d"/></linearGradient></defs>`,
    `<rect width="${WIDTH}" height="${HEIGHT}" fill="url(#cs2-mvp-bg)"/>`,
    `<rect x="28" y="28" width="1144" height="619" rx="18" fill="${CARD}" fill-opacity="0.9" stroke="${CS2_GOLD}" stroke-width="2"/>`,
    `<rect x="64" y="64" width="254" height="34" rx="6" fill="${CS2_GOLD}"/>`,
    `<text x="191" y="86" text-anchor="middle" font-family="${FONT}" font-size="14" font-weight="700" fill="#181207">PLAYER OF THE MATCH</text>`,
    `<text x="1132" y="86" text-anchor="end" font-family="${FONT}" font-size="14" font-weight="700" fill="${MUTED}">${escapeXml(series.tournamentName)}  •  BO${series.bestOf}</text>`,
    `<text x="64" y="176" font-family="${FONT}" font-size="68" font-weight="700" fill="${TEXT}">${escapeXml(mvp.ign)}</text>`,
    renderMonogram(90, 224, 24, mvp.teamCode, CS2_GOLD, teamLogo),
    `<text x="128" y="220" font-family="${FONT}" font-size="22" font-weight="700" fill="${TEXT}">${escapeXml(mvp.teamName)}</text>`,
    `<text x="128" y="242" font-family="${FONT}" font-size="13" fill="${MUTED}">Final Series: ${escapeXml(series.teamA.code)} ${series.teamA.mapWins} - ${series.teamB.mapWins} ${escapeXml(series.teamB.code)}</text>`,
  ];

  const statSpecs = [
    { label: 'RATING 3.0', value: ratingText },
    { label: 'AVG ADR', value: mvp.avgAdr.toFixed(1) },
    { label: 'AVG KAST%', value: kastText },
    { label: 'SERIES K-D (+/-)', value: kdText },
  ];
  statSpecs.forEach((stat, idx) => {
    const sx = 64 + idx * 176;
    nodes.push(
      `<rect x="${sx}" y="286" width="160" height="96" rx="12" fill="${BG}" stroke="${DIVIDER}" stroke-width="1.5"/>`,
      `<text x="${sx + 80}" y="318" text-anchor="middle" font-family="${FONT}" font-size="10.5" font-weight="700" fill="${MUTED}">${stat.label}</text>`,
      `<text x="${sx + 80}" y="356" text-anchor="middle" font-family="${FONT}" font-size="${idx === 3 ? 19 : 28}" font-weight="700" fill="${idx === 0 ? CS2_GOLD : TEXT}">${escapeXml(stat.value)}</text>`
    );
  });

  if (assets.mvpPortrait) {
    nodes.push(
      `<clipPath id="cs2-portrait-clip"><rect x="812" y="132" width="320" height="320" rx="16"/></clipPath>`,
      `<rect x="812" y="132" width="320" height="320" rx="16" fill="${BG}" stroke="${DIVIDER}" stroke-width="1.5"/>`,
      `<image href="${assets.mvpPortrait}" x="812" y="132" width="320" height="320" preserveAspectRatio="xMidYMid slice" clip-path="url(#cs2-portrait-clip)"/>`
    );
  } else {
    nodes.push(
      `<rect x="812" y="132" width="320" height="320" rx="16" fill="${BG}" stroke="${CS2_GOLD}" stroke-width="1.5"/>`,
      `<text x="972" y="308" text-anchor="middle" font-family="${FONT}" font-size="76" font-weight="700" fill="${CS2_GOLD}" fill-opacity="0.9">${escapeXml(mvp.ign.slice(0, 2).toUpperCase())}</text>`,
      `<text x="972" y="360" text-anchor="middle" font-family="${FONT}" font-size="16" font-weight="700" fill="${MUTED}">${escapeXml(mvp.teamCode)} MVP</text>`
    );
  }

  const shownMaps = mvp.maps.slice(0, 5);
  const cardW = shownMaps.length > 0 ? Math.min(204, Math.floor(1068 / shownMaps.length) - 12) : 200;
  shownMaps.forEach((m, idx) => {
    const mx = 64 + idx * (cardW + 12);
    const badgeColor = m.won ? GOOD : BAD;
    const rText = m.rating !== null ? `R3.0 ${m.rating.toFixed(2)}` : 'R3.0 —';
    nodes.push(
      `<rect x="${mx}" y="478" width="${cardW}" height="122" rx="12" fill="${BG}" stroke="${badgeColor}" stroke-width="1.5"/>`,
      `<text x="${mx + 14}" y="504" font-family="${FONT}" font-size="11" font-weight="700" fill="${MUTED}">MAP ${m.mapNumber} • ${escapeXml(m.mapName.toUpperCase())}</text>`,
      `<text x="${mx + 14}" y="530" font-family="${FONT}" font-size="15" font-weight="700" fill="${badgeColor}">${m.won ? 'WIN' : 'LOSS'} ${escapeXml(m.score)}</text>`,
      `<text x="${mx + 14}" y="558" font-family="${FONT}" font-size="13" font-weight="700" fill="${ratingColor(m.rating)}">${escapeXml(rText)}</text>`,
      `<text x="${mx + 14}" y="580" font-family="${FONT}" font-size="12" fill="${MUTED}">K-D: ${m.kills}-${m.deaths}</text>`
    );
  });

  nodes.push(
    `<text x="600" y="632" text-anchor="middle" font-family="${FONT}" font-size="10.5" fill="${MUTED}">Sport Reporter • CS2 Esports • Post-Series MVP</text>`,
    `</svg>`
  );

  return svgToPngBuffer(nodes.join('\n'));
}
