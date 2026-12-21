import { escapeXml, svgToPngBuffer } from './svgRenderer.js';
import {
  createEmptyValorantChartAssets,
  type ValorantChartAssetBundle,
} from '../providers/valorant/valorantAssets.js';
import type {
  ValorantMapSummary,
  ValorantPlayerMapStat,
  ValorantRoundOutcome,
  ValorantSeriesSummary,
} from '../providers/valorant/valorantSeriesSummary.js';

const FONT = 'DejaVu Sans, Arial, Helvetica, sans-serif';
const BG = '#0f1923';
const CARD = '#1b2733';
const CARD_ALT = '#223140';
const DIVIDER = '#2d3f50';
const TEXT = '#f8fafc';
const MUTED = '#94a3b8';
const ATTACK_COLOR = '#ff4655';
const DEFENSE_COLOR = '#14b8a6';
const TEAM_A_ACCENT = '#ff4655';
const TEAM_B_ACCENT = '#38bdf8';

function normalizeLookup(raw: string): string {
  return raw.toLowerCase().replace(/[^a-z0-9]/g, '');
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
      `<circle cx="${cx}" cy="${cy}" r="${r}" fill="#131f2a" stroke="${color}" stroke-width="2"/>`,
      `<image href="${logoUri}" x="${cx - r + 6}" y="${cy - r + 6}" width="${(r - 6) * 2}" height="${(r - 6) * 2}" preserveAspectRatio="xMidYMid meet"/>`,
    ].join('\n');
  }
  const label = code.slice(0, 4).toUpperCase();
  return [
    `<circle cx="${cx}" cy="${cy}" r="${r}" fill="${color}" fill-opacity="0.2" stroke="${color}" stroke-width="2"/>`,
    `<text x="${cx}" y="${cy + 5}" text-anchor="middle" font-family="${FONT}" font-size="${label.length >= 4 ? 11 : 13}" font-weight="700" fill="${TEXT}">${escapeXml(label)}</text>`,
  ].join('\n');
}

function roundMethodLetter(method: ValorantRoundOutcome['method']): string {
  if (method === 'defuse') return 'D';
  if (method === 'boom') return 'B';
  if (method === 'time') return 'T';
  if (method === 'elim') return 'E';
  return '';
}

function renderRoundTimelineSvg(
  map: ValorantMapSummary,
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
    `<text x="${x + width - 18}" y="${y + 24}" text-anchor="end" font-family="${FONT}" font-size="10.5" fill="${MUTED}">ATK (red) · DEF (teal)  |  E=Elim  D=Defuse  B=Spike  T=Time</text>`,
    `<text x="${x + 18}" y="${y + 54}" font-family="${FONT}" font-size="12" font-weight="700" fill="${TEAM_A_ACCENT}">${escapeXml(codeA)}</text>`,
    `<text x="${x + 18}" y="${y + 82}" font-family="${FONT}" font-size="12" font-weight="700" fill="${TEAM_B_ACCENT}">${escapeXml(codeB)}</text>`,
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
  const boxW = Math.max(14, Math.min(28, Math.floor((availW - (count - 1) * gap - 18) / count)));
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

    const fill = r.teamSide === 'attack' ? ATTACK_COLOR : DEFENSE_COLOR;
    const winY = r.winnerSide === 'a' ? y + 39 : y + 67;
    const marker = roundMethodLetter(r.method);

    nodes.push(
      `<text x="${cursorX + boxW / 2}" y="${y + 35}" text-anchor="middle" font-family="${FONT}" font-size="8.5" fill="${MUTED}">${r.roundNumber}</text>`,
      `<rect x="${cursorX}" y="${y + 39}" width="${boxW}" height="${boxH}" rx="4" fill="#131f2a"/>`,
      `<rect x="${cursorX}" y="${y + 67}" width="${boxW}" height="${boxH}" rx="4" fill="#131f2a"/>`,
      `<rect x="${cursorX}" y="${winY}" width="${boxW}" height="${boxH}" rx="4" fill="${fill}"/>`
    );
    if (marker) {
      nodes.push(
        `<text x="${cursorX + boxW / 2}" y="${winY + 15}" text-anchor="middle" font-family="${FONT}" font-size="10" font-weight="700" fill="${TEXT}">${marker}</text>`
      );
    }

    cursorX += boxW + gap;
  }

  return nodes.join('\n');
}

function renderPlayerTableSvg(
  title: string,
  accent: string,
  players: readonly ValorantPlayerMapStat[],
  maxAcs: number,
  assets: ValorantChartAssetBundle,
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
    `<text x="${x + 178}" y="${y + 50}" font-family="${FONT}" font-size="10" font-weight="700" fill="${MUTED}">R</text>`,
    `<text x="${x + 228}" y="${y + 50}" font-family="${FONT}" font-size="10" font-weight="700" fill="${MUTED}">ACS</text>`,
    `<text x="${x + 332}" y="${y + 50}" font-family="${FONT}" font-size="10" font-weight="700" fill="${MUTED}">K / D / A</text>`,
    `<text x="${x + 412}" y="${y + 50}" font-family="${FONT}" font-size="10" font-weight="700" fill="${MUTED}">KAST</text>`,
    `<text x="${x + 462}" y="${y + 50}" font-family="${FONT}" font-size="10" font-weight="700" fill="${MUTED}">ADR</text>`,
    `<text x="${x + 508}" y="${y + 50}" font-family="${FONT}" font-size="10" font-weight="700" fill="${MUTED}">HS%</text>`,
    `<text x="${x + 550}" y="${y + 50}" font-family="${FONT}" font-size="10" font-weight="700" fill="${MUTED}">FK/FD</text>`,
    `<line x1="${x + 16}" y1="${y + headerH - 4}" x2="${x + width - 16}" y2="${y + headerH - 4}" stroke="${DIVIDER}" stroke-width="1"/>`,
  ];

  const sorted = [...players].sort((a, b) => (b.rating ?? 0) - (a.rating ?? 0) || b.acs - a.acs);
  sorted.slice(0, 5).forEach((p, idx) => {
    const ry = y + headerH + idx * rowH;
    if (idx % 2 === 1) {
      nodes.push(`<rect x="${x + 10}" y="${ry}" width="${width - 20}" height="${rowH - 2}" rx="6" fill="${CARD_ALT}" fill-opacity="0.55"/>`);
    }
    const agentKey = normalizeLookup(p.agent);
    const agentUri = assets.agentIcons[agentKey];
    if (agentUri) {
      nodes.push(
        `<rect x="${x + 18}" y="${ry + 9}" width="34" height="34" rx="6" fill="#0f1923" stroke="${DIVIDER}" stroke-width="1"/>`,
        `<image href="${agentUri}" x="${x + 20}" y="${ry + 11}" width="30" height="30" preserveAspectRatio="xMidYMid meet"/>`
      );
    } else {
      nodes.push(
        `<rect x="${x + 18}" y="${ry + 9}" width="34" height="34" rx="6" fill="${accent}" fill-opacity="0.18" stroke="${accent}" stroke-width="1"/>`,
        `<text x="${x + 35}" y="${ry + 30}" text-anchor="middle" font-family="${FONT}" font-size="10" font-weight="700" fill="${TEXT}">${escapeXml(p.agent.slice(0, 3).toUpperCase())}</text>`
      );
    }

    const acsBarMaxW = 62;
    const acsW = Math.max(4, Math.round((p.acs / Math.max(1, maxAcs)) * acsBarMaxW));
    const ratingText = p.rating !== null ? p.rating.toFixed(2) : '—';
    const kastText = p.kastPct !== null ? `${Math.round(p.kastPct)}%` : '—';
    const hsText = p.hsPct !== null ? `${Math.round(p.hsPct)}%` : '—';

    nodes.push(
      `<text x="${x + 62}" y="${ry + 25}" font-family="${FONT}" font-size="12.5" font-weight="700" fill="${TEXT}">${escapeXml(p.ign.slice(0, 14))}</text>`,
      `<text x="${x + 62}" y="${ry + 40}" font-family="${FONT}" font-size="10" fill="${MUTED}">${escapeXml(p.agent)}</text>`,
      `<text x="${x + 178}" y="${ry + 31}" font-family="${FONT}" font-size="12" font-weight="700" fill="${TEXT}">${escapeXml(ratingText)}</text>`,
      `<rect x="${x + 228}" y="${ry + 34}" width="${acsBarMaxW}" height="6" rx="3" fill="#0f1923"/>`,
      `<rect x="${x + 228}" y="${ry + 34}" width="${acsW}" height="6" rx="3" fill="${accent}"/>`,
      `<text x="${x + 228}" y="${ry + 26}" font-family="${FONT}" font-size="12" font-weight="700" fill="${TEXT}">${p.acs}</text>`,
      `<text x="${x + 332}" y="${ry + 31}" font-family="${FONT}" font-size="11.5" font-weight="600" fill="${TEXT}">${p.kills}/${p.deaths}/${p.assists}</text>`,
      `<text x="${x + 412}" y="${ry + 31}" font-family="${FONT}" font-size="11.5" fill="${TEXT}">${escapeXml(kastText)}</text>`,
      `<text x="${x + 462}" y="${ry + 31}" font-family="${FONT}" font-size="11.5" fill="${TEXT}">${p.adr}</text>`,
      `<text x="${x + 508}" y="${ry + 31}" font-family="${FONT}" font-size="11.5" fill="${TEXT}">${escapeXml(hsText)}</text>`,
      `<text x="${x + 550}" y="${ry + 31}" font-family="${FONT}" font-size="11.5" fill="${MUTED}">${p.firstKills}/${p.firstDeaths}</text>`
    );
  });

  if (players.length === 0) {
    nodes.push(
      `<text x="${x + width / 2}" y="${y + headerH + 80}" text-anchor="middle" font-family="${FONT}" font-size="12" fill="${MUTED}">Player stats unavailable</text>`
    );
  }

  return nodes.join('\n');
}

export function renderValorantMapDataChartPng(
  series: ValorantSeriesSummary,
  mapNumber: number,
  assets: ValorantChartAssetBundle = createEmptyValorantChartAssets()
): Buffer {
  const WIDTH = 1200;
  const HEIGHT = 675;
  const map = series.maps.find((m) => m.mapNumber === mapNumber) ?? series.maps[0];
  if (!map) {
    throw new Error(`Valorant map ${mapNumber} not found in series ${series.matchId}`);
  }

  const allPlayers = [...map.teamAPlayers, ...map.teamBPlayers];
  const maxAcs = allPlayers.reduce((acc, p) => Math.max(acc, p.acs), 250);
  const logoA = assets.teamLogos[series.teamA.id] ?? assets.teamLogos[series.teamA.code];
  const logoB = assets.teamLogos[series.teamB.id] ?? assets.teamLogos[series.teamB.code];
  const mapSplash = assets.mapSplashes[normalizeLookup(map.mapName)];

  const halfAText =
    map.teamAAttack !== null && map.teamADefense !== null
      ? `ATK ${map.teamAAttack} / DEF ${map.teamADefense}`
      : '';
  const halfBText =
    map.teamBDefense !== null && map.teamBAttack !== null
      ? `DEF ${map.teamBDefense} / ATK ${map.teamBAttack}`
      : '';
  const metaLabel = [
    series.tournamentName,
    `MAP ${map.mapNumber}: ${map.mapName.toUpperCase()}`,
    map.duration ? `Duration ${map.duration}` : null,
  ]
    .filter(Boolean)
    .join('  •  ');

  const svgParts: string[] = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    `<rect width="${WIDTH}" height="${HEIGHT}" fill="${BG}"/>`,
    `<rect x="20" y="16" width="1160" height="122" rx="14" fill="${CARD}"/>`,
  ];

  if (mapSplash) {
    svgParts.push(
      `<clipPath id="hdr-clip"><rect x="20" y="16" width="1160" height="122" rx="14"/></clipPath>`,
      `<g clip-path="url(#hdr-clip)">`,
      `  <image href="${mapSplash}" x="20" y="16" width="1160" height="122" preserveAspectRatio="xMidYMid slice" opacity="0.22"/>`,
      `  <rect x="20" y="16" width="1160" height="122" fill="${BG}" fill-opacity="0.45"/>`,
      `</g>`
    );
  }

  svgParts.push(
    `<text x="600" y="38" text-anchor="middle" font-family="${FONT}" font-size="12" font-weight="700" fill="${MUTED}">${escapeXml(metaLabel)}</text>`,
    renderMonogram(110, 82, 30, series.teamA.code, TEAM_A_ACCENT, logoA),
    `<text x="158" y="80" font-family="${FONT}" font-size="20" font-weight="700" fill="${TEXT}">${escapeXml(series.teamA.name)}</text>`,
    `<text x="158" y="102" font-family="${FONT}" font-size="12" font-weight="600" fill="${MUTED}">${escapeXml(halfAText)}</text>`,
    renderMonogram(1090, 82, 30, series.teamB.code, TEAM_B_ACCENT, logoB),
    `<text x="1042" y="80" text-anchor="end" font-family="${FONT}" font-size="20" font-weight="700" fill="${TEXT}">${escapeXml(series.teamB.name)}</text>`,
    `<text x="1042" y="102" text-anchor="end" font-family="${FONT}" font-size="12" font-weight="600" fill="${MUTED}">${escapeXml(halfBText)}</text>`,
    `<rect x="502" y="50" width="196" height="62" rx="10" fill="${BG}" stroke="${DIVIDER}" stroke-width="1.5"/>`,
    `<text x="556" y="92" text-anchor="middle" font-family="${FONT}" font-size="34" font-weight="700" fill="${map.winnerSide === 'a' ? TEAM_A_ACCENT : TEXT}">${map.teamAScore}</text>`,
    `<text x="600" y="89" text-anchor="middle" font-family="${FONT}" font-size="22" font-weight="700" fill="${MUTED}">:</text>`,
    `<text x="644" y="92" text-anchor="middle" font-family="${FONT}" font-size="34" font-weight="700" fill="${map.winnerSide === 'b' ? TEAM_B_ACCENT : TEXT}">${map.teamBScore}</text>`,
    `<text x="600" y="128" text-anchor="middle" font-family="${FONT}" font-size="11" fill="${MUTED}">Series Score: ${series.teamA.code} ${series.teamA.mapWins} - ${series.teamB.mapWins} ${series.teamB.code} (BO${series.bestOf})</text>`,
    renderRoundTimelineSvg(map, series.teamA.code, series.teamB.code, 20, 152, 1160),
    renderPlayerTableSvg(series.teamA.name, TEAM_A_ACCENT, map.teamAPlayers, maxAcs, assets, 20, 272, 570),
    renderPlayerTableSvg(series.teamB.name, TEAM_B_ACCENT, map.teamBPlayers, maxAcs, assets, 610, 272, 570),
    `<text x="600" y="660" text-anchor="middle" font-family="${FONT}" font-size="10.5" fill="${MUTED}">Sport Reporter • Valorant Esports • Data: Riot Esports &amp; VLR.gg</text>`,
    `</svg>`
  );

  return svgToPngBuffer(svgParts.join('\n'));
}

export function renderValorantSeriesMvpCardPng(
  series: ValorantSeriesSummary,
  assets: ValorantChartAssetBundle = createEmptyValorantChartAssets()
): Buffer | null {
  // Strict rule: Series MVP card is ONLY generated after the entire BO3/BO5 series completes.
  if (!series.completed || !series.mvp) {
    return null;
  }

  const mvp = series.mvp;
  const WIDTH = 1200;
  const HEIGHT = 675;
  const teamLogo = assets.teamLogos[mvp.teamId] ?? assets.teamLogos[mvp.teamCode];
  const ratingText = mvp.avgRating !== null ? mvp.avgRating.toFixed(2) : '—';
  const kdaText = `${mvp.totalKills} / ${mvp.totalDeaths} / ${mvp.totalAssists}`;

  const nodes: string[] = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    `<defs><linearGradient id="mvp-bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#1a0b12"/><stop offset="55%" stop-color="${BG}"/><stop offset="100%" stop-color="#0a1f24"/></linearGradient></defs>`,
    `<rect width="${WIDTH}" height="${HEIGHT}" fill="url(#mvp-bg)"/>`,
    `<rect x="28" y="28" width="1144" height="619" rx="18" fill="${CARD}" fill-opacity="0.88" stroke="${ATTACK_COLOR}" stroke-width="2"/>`,
    `<rect x="64" y="64" width="250" height="34" rx="6" fill="${ATTACK_COLOR}"/>`,
    `<text x="189" y="86" text-anchor="middle" font-family="${FONT}" font-size="14" font-weight="700" fill="${TEXT}">PLAYER OF THE MATCH</text>`,
    `<text x="1132" y="86" text-anchor="end" font-family="${FONT}" font-size="14" font-weight="700" fill="${MUTED}">${escapeXml(series.tournamentName)}  •  BO${series.bestOf}</text>`,
    `<text x="64" y="176" font-family="${FONT}" font-size="68" font-weight="700" fill="${TEXT}">${escapeXml(mvp.ign)}</text>`,
    renderMonogram(90, 224, 24, mvp.teamCode, ATTACK_COLOR, teamLogo),
    `<text x="128" y="220" font-family="${FONT}" font-size="22" font-weight="700" fill="${TEXT}">${escapeXml(mvp.teamName)}</text>`,
    `<text x="128" y="242" font-family="${FONT}" font-size="13" fill="${MUTED}">Final Series: ${escapeXml(series.teamA.code)} ${series.teamA.mapWins} - ${series.teamB.mapWins} ${escapeXml(series.teamB.code)}</text>`,
  ];

  // Stat boxes
  const statSpecs = [
    { label: 'AVG RATING', value: ratingText },
    { label: 'AVG ACS', value: String(mvp.avgAcs) },
    { label: 'AVG ADR', value: String(mvp.avgAdr) },
    { label: 'SERIES K/D/A', value: kdaText },
  ];
  statSpecs.forEach((stat, idx) => {
    const sx = 64 + idx * 176;
    nodes.push(
      `<rect x="${sx}" y="286" width="160" height="96" rx="12" fill="${BG}" stroke="${DIVIDER}" stroke-width="1.5"/>`,
      `<text x="${sx + 80}" y="318" text-anchor="middle" font-family="${FONT}" font-size="11" font-weight="700" fill="${MUTED}">${stat.label}</text>`,
      `<text x="${sx + 80}" y="356" text-anchor="middle" font-family="${FONT}" font-size="${idx === 3 ? 20 : 28}" font-weight="700" fill="${TEXT}">${escapeXml(stat.value)}</text>`
    );
  });

  // Portrait panel on the right
  if (assets.mvpPortrait) {
    nodes.push(
      `<clipPath id="portrait-clip"><rect x="812" y="132" width="320" height="320" rx="16"/></clipPath>`,
      `<rect x="812" y="132" width="320" height="320" rx="16" fill="${BG}" stroke="${DIVIDER}" stroke-width="1.5"/>`,
      `<image href="${assets.mvpPortrait}" x="812" y="132" width="320" height="320" preserveAspectRatio="xMidYMid slice" clip-path="url(#portrait-clip)"/>`
    );
  } else {
    nodes.push(
      `<rect x="812" y="132" width="320" height="320" rx="16" fill="${BG}" stroke="${ATTACK_COLOR}" stroke-width="1.5"/>`,
      `<text x="972" y="308" text-anchor="middle" font-family="${FONT}" font-size="76" font-weight="700" fill="${ATTACK_COLOR}" fill-opacity="0.85">${escapeXml(mvp.ign.slice(0, 2).toUpperCase())}</text>`,
      `<text x="972" y="360" text-anchor="middle" font-family="${FONT}" font-size="16" font-weight="700" fill="${MUTED}">${escapeXml(mvp.teamCode)} MVP</text>`
    );
  }

  // Per-map agent cards at the bottom
  const shownMaps = mvp.maps.slice(0, 5);
  const cardW = shownMaps.length > 0 ? Math.min(204, Math.floor(1068 / shownMaps.length) - 12) : 200;
  shownMaps.forEach((m, idx) => {
    const mx = 64 + idx * (cardW + 12);
    const agentUri = assets.agentIcons[normalizeLookup(m.agent)];
    const badgeColor = m.won ? DEFENSE_COLOR : ATTACK_COLOR;
    nodes.push(
      `<rect x="${mx}" y="478" width="${cardW}" height="122" rx="12" fill="${BG}" stroke="${badgeColor}" stroke-width="1.5"/>`,
      `<text x="${mx + 14}" y="502" font-family="${FONT}" font-size="11" font-weight="700" fill="${MUTED}">MAP ${m.mapNumber} • ${escapeXml(m.mapName.toUpperCase())}</text>`,
      `<text x="${mx + 14}" y="524" font-family="${FONT}" font-size="14" font-weight="700" fill="${badgeColor}">${m.won ? 'WIN' : 'LOSS'} ${escapeXml(m.score)}</text>`
    );
    if (agentUri) {
      nodes.push(
        `<image href="${agentUri}" x="${mx + 14}" y="538" width="48" height="48" preserveAspectRatio="xMidYMid meet"/>`,
        `<text x="${mx + 72}" y="568" font-family="${FONT}" font-size="14" font-weight="700" fill="${TEXT}">${escapeXml(m.agent)}</text>`
      );
    } else {
      nodes.push(
        `<text x="${mx + 14}" y="570" font-family="${FONT}" font-size="16" font-weight="700" fill="${TEXT}">${escapeXml(m.agent)}</text>`
      );
    }
  });

  nodes.push(
    `<text x="600" y="632" text-anchor="middle" font-family="${FONT}" font-size="10.5" fill="${MUTED}">Sport Reporter • Valorant Esports • Post-Series MVP</text>`,
    `</svg>`
  );

  return svgToPngBuffer(nodes.join('\n'));
}
