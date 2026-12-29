import {
  createEmptyLolChartAssets,
  type LolChartAssetBundle,
} from '../providers/lol/lolAssets.js';
import type {
  LolDragonType,
  LolGameSummary,
  LolPlayerGameStats,
  LolSeriesSummary,
} from '../providers/lol/lolSeriesSummary.js';
import { escapeXml, svgToPngBuffer, svgToPngBufferAsync } from './svgRenderer.js';

const WIDTH = 1200;
const HEIGHT = 675;
const FONT_STACK = 'DejaVu Sans, Arial, Helvetica, sans-serif';
const SHORT_MONTHS = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
] as const;

const BLUE_ACCENT = '#5b7cff';
const BLUE_FILL = 'rgba(84, 114, 245, 0.42)';
const RED_ACCENT = '#ef6a63';
const RED_FILL = 'rgba(229, 98, 92, 0.40)';

const DRAGON_COLORS: Record<LolDragonType, string> = {
  infernal: '#ef4444',
  mountain: '#d97706',
  ocean: '#38bdf8',
  cloud: '#cbd5e1',
  hextech: '#22d3ee',
  chemtech: '#84cc16',
  elder: '#facc15',
  unknown: '#5eead4',
};

function formatK(value: number): string {
  if (value >= 1000) {
    return `${(value / 1000).toFixed(1)}K`;
  }
  return String(Math.round(value));
}

function formatShortDate(isoUtc: string): string {
  const d = new Date(isoUtc);
  if (Number.isNaN(d.getTime())) {
    return isoUtc.slice(0, 10);
  }
  const day = String(d.getUTCDate()).padStart(2, '0');
  const month = SHORT_MONTHS[d.getUTCMonth()] ?? 'Jan';
  return `${day} ${month}`;
}

function champShortCode(champ: string): string {
  const letters = champ.replace(/[^a-zA-Z0-9]/g, '');
  return (letters.slice(0, 3) || 'CHM').toUpperCase();
}

function renderTeamBadgeSvg(
  x: number,
  y: number,
  size: number,
  code: string,
  logoUri: string | undefined,
  tint: string
): string {
  if (logoUri) {
    return `<image x="${x}" y="${y}" width="${size}" height="${size}" href="${logoUri}" preserveAspectRatio="xMidYMid meet"/>`;
  }
  const r = size / 2;
  return [
    `<circle cx="${x + r}" cy="${y + r}" r="${r}" fill="rgba(15,23,42,0.85)" stroke="${tint}" stroke-width="2"/>`,
    `<text x="${x + r}" y="${y + r + 5}" text-anchor="middle" font-family="${FONT_STACK}" font-size="${Math.round(size * 0.34)}" font-weight="700" fill="#f8fafc">${escapeXml(code.slice(0, 4))}</text>`,
  ].join('');
}

function renderChampionSquareSvg(
  x: number,
  y: number,
  size: number,
  champName: string,
  iconUri: string | undefined,
  borderColor: string,
  clipId: string,
  dimmed: boolean = false
): string {
  if (!iconUri) {
    return [
      `<rect x="${x}" y="${y}" width="${size}" height="${size}" rx="4" fill="#1b2342" stroke="${borderColor}" stroke-width="1.2"/>`,
      `<text x="${x + size / 2}" y="${y + size / 2 + 4}" text-anchor="middle" font-family="${FONT_STACK}" font-size="10" font-weight="700" fill="#cbd5e1">${escapeXml(champShortCode(champName))}</text>`,
    ].join('');
  }

  return [
    `<defs><clipPath id="${clipId}"><rect x="${x}" y="${y}" width="${size}" height="${size}" rx="4"/></clipPath></defs>`,
    `<image x="${x}" y="${y}" width="${size}" height="${size}" href="${iconUri}" clip-path="url(#${clipId})" preserveAspectRatio="xMidYMid slice"${dimmed ? ' opacity="0.72"' : ''}/>`,
    `<rect x="${x}" y="${y}" width="${size}" height="${size}" rx="4" fill="none" stroke="${borderColor}" stroke-width="1.4"/>`,
  ].join('');
}

function renderObjectiveSymbols(
  centerX: number,
  y: number,
  count: number,
  side: 'left' | 'right',
  color: string,
  shape: 'grub' | 'herald' | 'baron' | 'drake',
  dragonTypes?: readonly LolDragonType[]
): string {
  const capped = Math.min(6, Math.max(0, count));
  if (capped === 0) {
    const dashX = side === 'left' ? centerX - 95 : centerX + 95;
    return `<text x="${dashX}" y="${y + 4}" text-anchor="middle" font-family="${FONT_STACK}" font-size="14" fill="#64748b">—</text>`;
  }

  const step = 18;
  const items: string[] = [];
  for (let i = 0; i < capped; i += 1) {
    const cx =
      side === 'left'
        ? centerX - 74 - i * step
        : centerX + 74 + i * step;
    const itemColor = shape === 'drake' && dragonTypes?.[i] ? DRAGON_COLORS[dragonTypes[i]!] : color;
    if (shape === 'grub') {
      items.push(
        `<circle cx="${cx}" cy="${y}" r="5.5" fill="none" stroke="${itemColor}" stroke-width="1.8"/>`,
        `<circle cx="${cx}" cy="${y}" r="2.2" fill="${itemColor}"/>`
      );
    } else if (shape === 'herald') {
      items.push(
        `<polygon points="${cx},${y - 6.5} ${cx + 5.5},${y} ${cx},${y + 6.5} ${cx - 5.5},${y}" fill="none" stroke="${itemColor}" stroke-width="1.7"/>`,
        `<circle cx="${cx}" cy="${y}" r="2" fill="${itemColor}"/>`
      );
    } else if (shape === 'baron') {
      items.push(
        `<polygon points="${cx},${y - 6.5} ${cx + 6},${y - 1} ${cx + 3.5},${y + 6} ${cx - 3.5},${y + 6} ${cx - 6},${y - 1}" fill="${itemColor}" opacity="0.9"/>`,
        `<circle cx="${cx}" cy="${y - 1}" r="1.6" fill="#0f172a"/>`
      );
    } else {
      items.push(
        `<polygon points="${cx},${y - 6.5} ${cx + 5.5},${y} ${cx},${y + 6.5} ${cx - 5.5},${y}" fill="${itemColor}"/>`
      );
    }
  }
  return items.join('');
}

function renderGameStatsPanel(
  game: LolGameSummary,
  assets: LolChartAssetBundle
): string {
  const x0 = 40;
  const x1 = 486;
  const midX = (x0 + x1) / 2;
  const blue = game.blueTeam;
  const red = game.redTeam;

  const lines: string[] = [
    `<text x="${midX}" y="116" text-anchor="middle" font-family="${FONT_STACK}" font-size="11" font-weight="700" letter-spacing="1.2" fill="#94a3b8">GAME STATS</text>`,
    `<line x1="${x0}" y1="126" x2="${x1}" y2="126" stroke="rgba(148,163,184,0.22)" stroke-width="1"/>`,
  ];

  const rows: Array<{ label: string; y: number; custom?: string; left?: string; right?: string }> = [
    {
      label: 'KDA',
      y: 158,
      left: `${blue.kills}/${blue.deaths}/${blue.assists}`,
      right: `${red.kills}/${red.deaths}/${red.assists}`,
    },
    {
      label: 'GOLD',
      y: 204,
      left: formatK(blue.gold),
      right: formatK(red.gold),
    },
    {
      label: 'TOWERS',
      y: 250,
      left: String(blue.towers),
      right: String(red.towers),
    },
    {
      label: 'VOID GRUBS',
      y: 296,
      custom:
        renderObjectiveSymbols(midX, 292, blue.voidGrubs, 'left', '#a855f7', 'grub') +
        renderObjectiveSymbols(midX, 292, red.voidGrubs, 'right', '#a855f7', 'grub'),
    },
    {
      label: 'HERALDS',
      y: 342,
      custom:
        renderObjectiveSymbols(midX, 338, blue.heralds, 'left', '#c084fc', 'herald') +
        renderObjectiveSymbols(midX, 338, red.heralds, 'right', '#c084fc', 'herald'),
    },
    {
      label: 'DRAKES',
      y: 388,
      custom:
        renderObjectiveSymbols(midX, 384, blue.dragons, 'left', '#38bdf8', 'drake', blue.dragonTypes) +
        renderObjectiveSymbols(midX, 384, red.dragons, 'right', '#38bdf8', 'drake', red.dragonTypes),
    },
    {
      label: 'ELDERS',
      y: 434,
      custom:
        renderObjectiveSymbols(midX, 430, blue.elders, 'left', '#facc15', 'drake') +
        renderObjectiveSymbols(midX, 430, red.elders, 'right', '#facc15', 'drake'),
    },
    {
      label: 'BARONS',
      y: 480,
      custom:
        renderObjectiveSymbols(midX, 476, blue.barons, 'left', '#c084fc', 'baron') +
        renderObjectiveSymbols(midX, 476, red.barons, 'right', '#c084fc', 'baron'),
    },
  ];

  for (const row of rows) {
    if (row.custom) {
      lines.push(row.custom);
    } else {
      lines.push(
        `<text x="${midX - 96}" y="${row.y}" text-anchor="middle" font-family="${FONT_STACK}" font-size="18" font-weight="700" fill="#f8fafc">${escapeXml(row.left ?? '')}</text>`,
        `<text x="${midX + 96}" y="${row.y}" text-anchor="middle" font-family="${FONT_STACK}" font-size="18" font-weight="700" fill="#f8fafc">${escapeXml(row.right ?? '')}</text>`
      );
    }
    lines.push(
      `<text x="${midX}" y="${row.y - 2}" text-anchor="middle" font-family="${FONT_STACK}" font-size="10.5" font-weight="700" fill="#94a3b8">${escapeXml(row.label)}</text>`,
      `<line x1="${x0}" y1="${row.y + 18}" x2="${x1}" y2="${row.y + 18}" stroke="rgba(148,163,184,0.16)" stroke-width="1"/>`
    );
  }

  // BANS row
  const banY = 516;
  const banSize = 31;
  const banGap = 4;
  lines.push(
    `<text x="${midX}" y="${banY + 20}" text-anchor="middle" font-family="${FONT_STACK}" font-size="10.5" font-weight="700" fill="#94a3b8">BANS</text>`
  );
  for (let i = 0; i < 5; i += 1) {
    const bx = x0 + 6 + i * (banSize + banGap);
    const blueBan = blue.bans[i];
    if (blueBan) {
      lines.push(
        renderChampionSquareSvg(
          bx,
          banY,
          banSize,
          blueBan,
          assets.championIcons.get(blueBan),
          '#475569',
          `ban-b-${game.gameNumber}-${i}`,
          true
        )
      );
    } else {
      lines.push(`<rect x="${bx}" y="${banY}" width="${banSize}" height="${banSize}" rx="4" fill="rgba(15,23,42,0.5)" stroke="#334155"/>`);
    }

    const rx = midX + 38 + i * (banSize + banGap);
    const redBan = red.bans[i];
    if (redBan) {
      lines.push(
        renderChampionSquareSvg(
          rx,
          banY,
          banSize,
          redBan,
          assets.championIcons.get(redBan),
          '#475569',
          `ban-r-${game.gameNumber}-${i}`,
          true
        )
      );
    } else {
      lines.push(`<rect x="${rx}" y="${banY}" width="${banSize}" height="${banSize}" rx="4" fill="rgba(15,23,42,0.5)" stroke="#334155"/>`);
    }
  }

  return lines.join('\n');
}

function renderTotalDamagePanel(
  game: LolGameSummary,
  assets: LolChartAssetBundle
): string {
  const x0 = 528;
  const x1 = 1160;
  const midX = (x0 + x1) / 2;

  const lines: string[] = [
    `<text x="${midX}" y="116" text-anchor="middle" font-family="${FONT_STACK}" font-size="11" font-weight="700" letter-spacing="1.2" fill="#94a3b8">TOTAL DAMAGE DEALT</text>`,
    `<line x1="${x0}" y1="126" x2="${x1}" y2="126" stroke="rgba(148,163,184,0.22)" stroke-width="1"/>`,
  ];

  const allPlayers = [...game.blueTeam.players, ...game.redTeam.players];
  const maxDamage = Math.max(1000, ...allPlayers.map((p) => p.damageToChampions));
  const rowStartY = 142;
  const rowStep = 47;
  const iconSize = 36;
  const maxBarW = 198;

  for (let i = 0; i < 5; i += 1) {
    const bp: LolPlayerGameStats | undefined = game.blueTeam.players[i];
    const rp: LolPlayerGameStats | undefined = game.redTeam.players[i];
    const y = rowStartY + i * rowStep;

    if (bp) {
      const barW = Math.max(6, Math.round((bp.damageToChampions / maxDamage) * maxBarW));
      const barX = x0 + 48;
      lines.push(
        renderChampionSquareSvg(
          x0,
          y,
          iconSize,
          bp.champion,
          assets.championIcons.get(bp.champion),
          BLUE_ACCENT,
          `dmg-b-${game.gameNumber}-${i}`
        ),
        `<text x="${barX}" y="${y + 13}" font-family="${FONT_STACK}" font-size="13" font-weight="700" fill="#f8fafc">${escapeXml(bp.name)}</text>`,
        `<text x="${barX + 128}" y="${y + 13}" text-anchor="end" font-family="${FONT_STACK}" font-size="12.5" font-weight="700" fill="#cbd5e1">${escapeXml(formatK(bp.damageToChampions))}</text>`,
        `<rect x="${barX}" y="${y + 20}" width="${maxBarW}" height="12" rx="2" fill="rgba(255,255,255,0.06)"/>`,
        `<rect x="${barX}" y="${y + 20}" width="${barW}" height="12" rx="2" fill="${BLUE_ACCENT}"/>`
      );
    }

    if (rp) {
      const barW = Math.max(6, Math.round((rp.damageToChampions / maxDamage) * maxBarW));
      const barEnd = x1 - 48;
      const barStart = barEnd - maxBarW;
      lines.push(
        renderChampionSquareSvg(
          x1 - iconSize,
          y,
          iconSize,
          rp.champion,
          assets.championIcons.get(rp.champion),
          RED_ACCENT,
          `dmg-r-${game.gameNumber}-${i}`
        ),
        `<text x="${barEnd}" y="${y + 13}" text-anchor="end" font-family="${FONT_STACK}" font-size="13" font-weight="700" fill="#f8fafc">${escapeXml(rp.name)}</text>`,
        `<text x="${barEnd - 128}" y="${y + 13}" font-family="${FONT_STACK}" font-size="12.5" font-weight="700" fill="#cbd5e1">${escapeXml(formatK(rp.damageToChampions))}</text>`,
        `<rect x="${barStart}" y="${y + 20}" width="${maxBarW}" height="12" rx="2" fill="rgba(255,255,255,0.06)"/>`,
        `<rect x="${barEnd - barW}" y="${y + 20}" width="${barW}" height="12" rx="2" fill="${RED_ACCENT}"/>`
      );
    }
  }

  return lines.join('\n');
}

function renderGoldDifferencePanel(game: LolGameSummary): string {
  const x0 = 528;
  const x1 = 1160;
  const midX = (x0 + x1) / 2;

  const lines: string[] = [
    `<text x="${midX}" y="410" text-anchor="middle" font-family="${FONT_STACK}" font-size="11" font-weight="700" letter-spacing="1.2" fill="#94a3b8">GOLD DIFFERENCE</text>`,
  ];

  const chartLeft = 580;
  const chartRight = 1144;
  const chartTop = 428;
  const chartBottom = 562;
  const zeroY = Math.round((chartTop + chartBottom) / 2);

  if (game.goldTimeline.length < 2) {
    const blueGold = Math.max(1, game.blueTeam.gold);
    const redGold = Math.max(1, game.redTeam.gold);
    const totalGold = blueGold + redGold;
    const bluePct = Math.round((blueGold / totalGold) * 100);
    const redPct = 100 - bluePct;
    const diff = blueGold - redGold;
    const leadText =
      diff === 0
        ? 'Even Gold'
        : `${diff > 0 ? game.blueTeam.code : game.redTeam.code} +${formatK(Math.abs(diff))}`;

    const barW = chartRight - chartLeft;
    const blueW = Math.round((blueGold / totalGold) * barW);
    lines.push(
      `<text x="${midX}" y="454" text-anchor="middle" font-family="${FONT_STACK}" font-size="16" font-weight="700" fill="#f8fafc">${escapeXml(leadText)} (${escapeXml(game.blueTeam.code)} ${bluePct}% vs ${escapeXml(game.redTeam.code)} ${redPct}%)</text>`,
      `<rect x="${chartLeft}" y="476" width="${blueW}" height="24" rx="4" fill="${BLUE_ACCENT}"/>`,
      `<rect x="${chartLeft + blueW + 4}" y="476" width="${Math.max(4, barW - blueW - 4)}" height="24" rx="4" fill="${RED_ACCENT}"/>`,
      `<text x="${midX}" y="534" text-anchor="middle" font-family="${FONT_STACK}" font-size="11.5" fill="#94a3b8">Minute-by-minute gold timeline unavailable for this 3rd-party feed</text>`
    );
    return lines.join('\n');
  }

  const diffs = game.goldTimeline.map((p) => p.goldDiff);
  const maxPos = Math.max(1000, ...diffs, 0);
  const maxNeg = Math.max(1000, ...diffs.map((d) => -d), 0);
  const absPeak = Math.max(maxPos, maxNeg, 2000);
  const maxMin = Math.max(1, game.goldTimeline[game.goldTimeline.length - 1]?.minute ?? 35);

  const toX = (m: number) => chartLeft + (m / maxMin) * (chartRight - chartLeft);
  const toY = (diff: number) => zeroY - (diff / absPeak) * ((chartBottom - chartTop) / 2);

  // Axis & grid
  lines.push(
    `<line x1="${chartLeft}" y1="${zeroY}" x2="${chartRight}" y2="${zeroY}" stroke="rgba(226,232,240,0.35)" stroke-width="1"/>`,
    `<text x="${chartLeft - 10}" y="${chartTop + 6}" text-anchor="end" font-family="${FONT_STACK}" font-size="11.5" font-weight="700" fill="#cbd5e1">${escapeXml(formatK(absPeak))}</text>`,
    `<text x="${chartLeft - 10}" y="${zeroY + 4}" text-anchor="end" font-family="${FONT_STACK}" font-size="11.5" font-weight="700" fill="#94a3b8">0</text>`,
    `<text x="${chartLeft - 10}" y="${chartBottom}" text-anchor="end" font-family="${FONT_STACK}" font-size="11.5" font-weight="700" fill="#cbd5e1">${escapeXml(formatK(absPeak))}</text>`
  );

  // Subtle vertical time ticks
  const tickCount = 5;
  for (let i = 1; i <= tickCount; i += 1) {
    const minVal = Math.round((maxMin * i) / tickCount);
    const tx = toX(minVal).toFixed(1);
    lines.push(
      `<line x1="${tx}" y1="${chartTop}" x2="${tx}" y2="${chartBottom}" stroke="rgba(148,163,184,0.16)" stroke-width="1"/>`,
      `<text x="${tx}" y="${chartBottom + 16}" text-anchor="middle" font-family="${FONT_STACK}" font-size="11" fill="#94a3b8">${minVal}m</text>`
    );
  }

  // Positive (Blue) and Negative (Red) clipped areas
  const pts = game.goldTimeline.map((p) => `${toX(p.minute).toFixed(1)},${toY(p.goldDiff).toFixed(1)}`);
  const startX = toX(game.goldTimeline[0]!.minute).toFixed(1);
  const endX = toX(game.goldTimeline[game.goldTimeline.length - 1]!.minute).toFixed(1);
  const areaPath = `M ${startX},${zeroY} L ${pts.join(' L ')} L ${endX},${zeroY} Z`;
  const linePath = `M ${pts.join(' L ')}`;

  const gid = `g${game.gameNumber}`;
  lines.push(
    `<defs>`,
    `  <clipPath id="clip-pos-${gid}"><rect x="${chartLeft}" y="${chartTop - 4}" width="${chartRight - chartLeft}" height="${zeroY - chartTop + 4}"/></clipPath>`,
    `  <clipPath id="clip-neg-${gid}"><rect x="${chartLeft}" y="${zeroY}" width="${chartRight - chartLeft}" height="${chartBottom - zeroY + 4}"/></clipPath>`,
    `</defs>`,
    `<path d="${areaPath}" fill="${BLUE_FILL}" clip-path="url(#clip-pos-${gid})"/>`,
    `<path d="${areaPath}" fill="${RED_FILL}" clip-path="url(#clip-neg-${gid})"/>`,
    `<path d="${linePath}" fill="none" stroke="#93a8ff" stroke-width="2" clip-path="url(#clip-pos-${gid})"/>`,
    `<path d="${linePath}" fill="none" stroke="#f28b82" stroke-width="2" clip-path="url(#clip-neg-${gid})"/>`
  );

  // Objective markers beneath chart
  for (const obj of game.objectiveMarkers) {
    const ox = toX(obj.minute).toFixed(1);
    const oc = obj.side === 'blue' ? BLUE_ACCENT : RED_ACCENT;
    const label = obj.type === 'baron' ? 'B' : obj.type === 'elder' ? 'E' : 'H';
    lines.push(
      `<circle cx="${ox}" cy="${chartBottom + 31}" r="6.5" fill="rgba(15,23,42,0.9)" stroke="${oc}" stroke-width="1.5"/>`,
      `<text x="${ox}" y="${chartBottom + 34.5}" text-anchor="middle" font-family="${FONT_STACK}" font-size="8.5" font-weight="700" fill="${oc}">${label}</text>`
    );
  }

  return lines.join('\n');
}

function buildLolGameDataChartSvg(
  series: LolSeriesSummary,
  gameNumber: number,
  assets: LolChartAssetBundle = createEmptyLolChartAssets()
): string {
  const game = series.games.find((g) => g.gameNumber === gameNumber) ?? series.games[0];
  if (!game) {
    throw new Error(`No game data found for game ${gameNumber}`);
  }

  const blue = game.blueTeam;
  const red = game.redTeam;
  const blueStatus = blue.won ? 'WIN' : 'LOSS';
  const redStatus = red.won ? 'WIN' : 'LOSS';

  const svg = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    `<defs>`,
    `  <linearGradient id="lck-bg" x1="0%" y1="0%" x2="100%" y2="100%">`,
    `    <stop offset="0%" stop-color="#0b1026"/>`,
    `    <stop offset="50%" stop-color="#17204d"/>`,
    `    <stop offset="100%" stop-color="#090d1f"/>`,
    `  </linearGradient>`,
    `  <linearGradient id="hdr-grad" x1="0%" y1="0%" x2="100%" y2="0%">`,
    `    <stop offset="0%" stop-color="#2c3e9e" stop-opacity="0.85"/>`,
    `    <stop offset="50%" stop-color="#0b1026" stop-opacity="0.92"/>`,
    `    <stop offset="100%" stop-color="#4e1d26" stop-opacity="0.80"/>`,
    `  </linearGradient>`,
    `</defs>`,
    `<rect width="${WIDTH}" height="${HEIGHT}" fill="url(#lck-bg)"/>`,
    // Main panel frame
    `<rect x="24" y="18" width="${WIDTH - 48}" height="${HEIGHT - 64}" rx="6" fill="rgba(7,10,24,0.68)" stroke="rgba(148,163,184,0.34)" stroke-width="1.2"/>`,
    // Header bar
    `<rect x="24" y="18" width="${WIDTH - 48}" height="68" rx="6" fill="url(#hdr-grad)"/>`,
    `<line x1="24" y1="86" x2="${WIDTH - 24}" y2="86" stroke="rgba(226,232,240,0.28)" stroke-width="1.2"/>`,
    // Blue team header (left)
    renderTeamBadgeSvg(42, 30, 44, blue.code, assets.teamLogos.get(blue.code), BLUE_ACCENT),
    `<text x="100" y="61" font-family="${FONT_STACK}" font-size="30" font-weight="700" fill="#ffffff">${escapeXml(blue.code)}</text>`,
    `<text x="274" y="62" text-anchor="middle" font-family="${FONT_STACK}" font-size="30" font-weight="700" fill="#ffffff">${blue.seriesScoreAfterGame}</text>`,
    `<text x="415" y="60" text-anchor="middle" font-family="${FONT_STACK}" font-size="22" font-weight="700" fill="${blue.won ? '#f8fafc' : '#94a3b8'}">${blueStatus}</text>`,
    // Game Time center
    `<rect x="520" y="20" width="160" height="64" fill="rgba(9,13,31,0.72)"/>`,
    `<text x="600" y="39" text-anchor="middle" font-family="${FONT_STACK}" font-size="9.5" font-weight="700" letter-spacing="1" fill="#94a3b8">GAME TIME</text>`,
    `<text x="600" y="72" text-anchor="middle" font-family="${FONT_STACK}" font-size="30" font-weight="700" fill="#ffffff">${escapeXml(game.durationText)}</text>`,
    // Red team header (right)
    `<text x="785" y="60" text-anchor="middle" font-family="${FONT_STACK}" font-size="22" font-weight="700" fill="${red.won ? '#f8fafc' : '#94a3b8'}">${redStatus}</text>`,
    `<text x="926" y="62" text-anchor="middle" font-family="${FONT_STACK}" font-size="30" font-weight="700" fill="#ffffff">${red.seriesScoreAfterGame}</text>`,
    `<text x="1100" y="61" text-anchor="end" font-family="${FONT_STACK}" font-size="30" font-weight="700" fill="#ffffff">${escapeXml(red.code)}</text>`,
    renderTeamBadgeSvg(1114, 30, 44, red.code, assets.teamLogos.get(red.code), RED_ACCENT),
    // Vertical divider between left & right columns
    `<line x1="506" y1="100" x2="506" y2="612" stroke="rgba(148,163,184,0.18)" stroke-width="1"/>`,
    renderGameStatsPanel(game, assets),
    renderTotalDamagePanel(game, assets),
    renderGoldDifferencePanel(game),
    // Footer
    `<text x="32" y="655" font-family="${FONT_STACK}" font-size="12" font-weight="700" fill="#cbd5e1">${escapeXml(series.tournamentName.toUpperCase())}</text>`,
    `<text x="600" y="655" text-anchor="middle" font-family="${FONT_STACK}" font-size="12" font-weight="700" fill="#cbd5e1">BO${series.bestOf}  |  GAME ${game.gameNumber}</text>`,
    `<text x="1168" y="655" text-anchor="end" font-family="${FONT_STACK}" font-size="12" font-weight="700" fill="#cbd5e1">${escapeXml(formatShortDate(series.dateUtc))}</text>`,
    `</svg>`,
  ].join('\n');

  return svg;
}

export function renderLolGameDataChartPng(
  series: LolSeriesSummary,
  gameNumber: number,
  assets: LolChartAssetBundle = createEmptyLolChartAssets()
): Buffer {
  return svgToPngBuffer(buildLolGameDataChartSvg(series, gameNumber, assets));
}

export async function renderLolGameDataChartPngAsync(
  series: LolSeriesSummary,
  gameNumber: number,
  assets: LolChartAssetBundle = createEmptyLolChartAssets()
): Promise<Buffer> {
  return svgToPngBufferAsync(buildLolGameDataChartSvg(series, gameNumber, assets));
}

function buildLolSeriesMvpCardSvg(
  series: LolSeriesSummary,
  assets: LolChartAssetBundle = createEmptyLolChartAssets()
): string | null {
  if (!series.completed || !series.mvp) {
    return null;
  }

  const mvp = series.mvp;
  const headerSub = `${series.tournamentName.toUpperCase()}  |  ${series.teamA.code} ${series.teamA.score}-${series.teamB.score} ${series.teamB.code}  |  ${formatShortDate(series.dateUtc)}`;
  const mvpBadgeLabel = mvp.source === 'official' ? 'OFFICIAL MVP' : 'SERIES MVP';

  // Left player spotlight
  const leftNodes: string[] = [];
  if (assets.playerPortraitDataUri) {
    leftNodes.push(
      `<defs><clipPath id="portrait-clip"><rect x="100" y="128" width="340" height="328" rx="6"/></clipPath></defs>`,
      `<image x="100" y="128" width="340" height="328" href="${assets.playerPortraitDataUri}" clip-path="url(#portrait-clip)" preserveAspectRatio="xMidYMax meet"/>`
    );
  } else {
    leftNodes.push(
      `<circle cx="270" cy="285" r="95" fill="rgba(59,130,246,0.16)" stroke="rgba(147,197,253,0.45)" stroke-width="2"/>`,
      `<text x="270" y="298" text-anchor="middle" font-family="${FONT_STACK}" font-size="42" font-weight="700" fill="#e2e8f0">${escapeXml(mvp.playerName.toUpperCase())}</text>`,
      `<text x="270" y="330" text-anchor="middle" font-family="${FONT_STACK}" font-size="14" font-weight="700" fill="#93c5fd">${escapeXml(mvp.role)}</text>`
    );
  }

  const logoUri = assets.teamLogos.get(mvp.teamCode);
  const nameBarY = 486;
  leftNodes.push(
    renderTeamBadgeSvg(112, nameBarY - 30, 38, mvp.teamCode, logoUri, '#93c5fd'),
    `<text x="164" y="${nameBarY}" font-family="${FONT_STACK}" font-size="34" font-weight="700" letter-spacing="1" fill="#ffffff">${escapeXml(mvp.playerName.toUpperCase())}</text>`,
    `<rect x="380" y="${nameBarY - 26}" width="76" height="24" rx="4" fill="rgba(59,130,246,0.28)" stroke="rgba(147,197,253,0.5)" stroke-width="1"/>`,
    `<text x="418" y="${nameBarY - 10}" text-anchor="middle" font-family="${FONT_STACK}" font-size="11.5" font-weight="700" fill="#dbeafe">${escapeXml(mvp.role)}</text>`,
    // Diamond divider line
    `<line x1="90" y1="510" x2="480" y2="510" stroke="rgba(226,232,240,0.55)" stroke-width="1.2"/>`,
    `<polygon points="90,506 94,510 90,514 86,510" fill="#e2e8f0"/>`,
    `<polygon points="480,506 484,510 480,514 476,510" fill="#e2e8f0"/>`,
    // Stats readout
    `<text x="112" y="544" font-family="${FONT_STACK}" font-size="13" font-weight="700" fill="#93c5fd">${escapeXml(mvpBadgeLabel)}</text>`,
    `<text x="112" y="576" font-family="${FONT_STACK}" font-size="26" font-weight="700" fill="#ffffff">${mvp.seriesKills}/${mvp.seriesDeaths}/${mvp.seriesAssists} KDA</text>`,
    `<text x="112" y="604" font-family="${FONT_STACK}" font-size="13.5" font-weight="700" fill="#cbd5e1">KP ${mvp.killParticipationPct}%   •   AVG DMG ${escapeXml(formatK(mvp.avgDamageToChampions))}</text>`
  );

  // Right per-game champion banners
  const gameCount = mvp.games.length;
  const areaTop = 148;
  const areaH = 468;
  const labelH = 22;
  const gap = 14;
  const bannerH = Math.min(126, Math.max(66, Math.floor((areaH - gameCount * (labelH + gap)) / Math.max(1, gameCount))));
  const bannerX = 560;
  const bannerW = 556;

  const gameNodes: string[] = [];
  for (let i = 0; i < gameCount; i += 1) {
    const g = mvp.games[i]!;
    const blockY = areaTop + i * (labelH + bannerH + gap);
    const bannerY = blockY + labelH;
    const outcomeText = g.won ? 'W' : 'L';
    const outcomeColor = g.won ? '#f8fafc' : '#94a3b8';
    const splashUri = assets.championSplashes.get(g.champion);
    const iconUri = assets.championIcons.get(g.champion);
    const cid = `mvp-g-${g.gameNumber}`;

    gameNodes.push(
      `<text x="${bannerX}" y="${blockY + 14}" font-family="${FONT_STACK}" font-size="13" font-weight="700" letter-spacing="0.8" fill="${outcomeColor}">GAME ${g.gameNumber} - ${outcomeText}</text>`,
      `<defs><clipPath id="${cid}"><rect x="${bannerX}" y="${bannerY}" width="${bannerW}" height="${bannerH}" rx="4"/></clipPath></defs>`
    );

    if (splashUri) {
      gameNodes.push(
        `<image x="${bannerX}" y="${bannerY}" width="${bannerW}" height="${bannerH}" href="${splashUri}" clip-path="url(#${cid})" preserveAspectRatio="xMidYMin slice"/>`,
        `<rect x="${bannerX}" y="${bannerY}" width="${bannerW}" height="${bannerH}" rx="4" fill="url(#banner-scrim)"/>`
      );
    } else if (iconUri) {
      gameNodes.push(
        `<rect x="${bannerX}" y="${bannerY}" width="${bannerW}" height="${bannerH}" rx="4" fill="#172452"/>`,
        `<image x="${bannerX + 12}" y="${bannerY + 8}" width="${bannerH - 16}" height="${bannerH - 16}" href="${iconUri}" preserveAspectRatio="xMidYMid slice"/>`
      );
    } else {
      gameNodes.push(`<rect x="${bannerX}" y="${bannerY}" width="${bannerW}" height="${bannerH}" rx="4" fill="#172452"/>`);
    }

    gameNodes.push(
      `<rect x="${bannerX}" y="${bannerY}" width="${bannerW}" height="${bannerH}" rx="4" fill="none" stroke="rgba(148,163,184,0.38)" stroke-width="1.2"/>`,
      `<text x="${bannerX + bannerW - 18}" y="${bannerY + Math.round(bannerH * 0.34)}" text-anchor="end" font-family="${FONT_STACK}" font-size="14" font-weight="700" fill="#e2e8f0">${escapeXml(g.champion)}</text>`,
      `<text x="${bannerX + bannerW - 18}" y="${bannerY + Math.round(bannerH * 0.54)}" text-anchor="end" font-family="${FONT_STACK}" font-size="10.5" font-weight="700" fill="#cbd5e1">K/D/A</text>`,
      `<text x="${bannerX + bannerW - 18}" y="${bannerY + Math.round(bannerH * 0.84)}" text-anchor="end" font-family="${FONT_STACK}" font-size="${bannerH >= 96 ? 30 : 24}" font-weight="700" fill="#ffffff">${g.kills}/${g.deaths}/${g.assists}</text>`
    );
  }

  const svg = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    `<defs>`,
    `  <linearGradient id="mvp-bg" x1="0%" y1="0%" x2="100%" y2="100%">`,
    `    <stop offset="0%" stop-color="#0b1236"/>`,
    `    <stop offset="55%" stop-color="#192a6b"/>`,
    `    <stop offset="100%" stop-color="#0b102b"/>`,
    `  </linearGradient>`,
    `  <linearGradient id="banner-scrim" x1="0%" y1="0%" x2="100%" y2="0%">`,
    `    <stop offset="0%" stop-color="#090d24" stop-opacity="0.10"/>`,
    `    <stop offset="52%" stop-color="#090d24" stop-opacity="0.45"/>`,
    `    <stop offset="100%" stop-color="#090d24" stop-opacity="0.88"/>`,
    `  </linearGradient>`,
    `</defs>`,
    `<rect width="${WIDTH}" height="${HEIGHT}" fill="url(#mvp-bg)"/>`,
    // Inner architectural border
    `<rect x="26" y="22" width="${WIDTH - 52}" height="${HEIGHT - 44}" rx="4" fill="none" stroke="rgba(226,232,240,0.42)" stroke-width="1.2"/>`,
    `<text x="64" y="82" font-family="${FONT_STACK}" font-size="38" font-weight="700" letter-spacing="1.5" fill="#ffffff">PLAYER OF THE MATCH</text>`,
    `<text x="66" y="106" font-family="${FONT_STACK}" font-size="13.5" font-weight="700" fill="#cbd5e1">${escapeXml(headerSub)}</text>`,
    `<text x="1136" y="74" text-anchor="end" font-family="${FONT_STACK}" font-size="18" font-weight="700" letter-spacing="1" fill="#93c5fd">BO${series.bestOf}</text>`,
    ...leftNodes,
    ...gameNodes,
    `</svg>`,
  ].join('\n');

  return svg;
}

export function renderLolSeriesMvpCardPng(
  series: LolSeriesSummary,
  assets: LolChartAssetBundle = createEmptyLolChartAssets()
): Buffer | null {
  const svg = buildLolSeriesMvpCardSvg(series, assets);
  return svg === null ? null : svgToPngBuffer(svg);
}

export async function renderLolSeriesMvpCardPngAsync(
  series: LolSeriesSummary,
  assets: LolChartAssetBundle = createEmptyLolChartAssets()
): Promise<Buffer | null> {
  const svg = buildLolSeriesMvpCardSvg(series, assets);
  return svg === null ? null : svgToPngBufferAsync(svg);
}
