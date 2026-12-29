import { escapeXml, svgToPngBuffer, svgToPngBufferAsync } from './svgRenderer.js';
import type { EplKeyEvent, EplMatchSummary, EplTeamSummary } from '../providers/espn/eplSummary.js';

const FONT_STACK = 'DejaVu Sans, Arial, Helvetica, sans-serif';
const PL_BG = '#240033';
const PL_CARD = '#37003c';
const PL_CARD_ALT = '#3f0747';
const PL_DIVIDER = '#592061';
const PL_TEXT = '#ffffff';
const PL_MUTED = '#c7a4d1';
const HEX6_PATTERN = /^[0-9a-fA-F]{6}$/;
const SHORT_DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'] as const;
const SHORT_MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'] as const;

function hexToRgb(hex: string): [number, number, number] | null {
  const clean = hex.replace('#', '').trim();
  if (!HEX6_PATTERN.test(clean)) return null;
  return [
    Number.parseInt(clean.slice(0, 2), 16),
    Number.parseInt(clean.slice(2, 4), 16),
    Number.parseInt(clean.slice(4, 6), 16),
  ];
}

function colorDistance(hexA: string, hexB: string): number {
  const a = hexToRgb(hexA);
  const b = hexToRgb(hexB);
  if (!a || !b) return 999;
  return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
}

function resolveContrastPair(homeColor: string, awayColor: string): { home: string; away: string } {
  const dist = colorDistance(homeColor, awayColor);
  if (dist >= 95) {
    return { home: homeColor, away: awayColor };
  }
  // When both clubs wear red (e.g. Arsenal vs Bournemouth), keep bright crimson home and deeper maroon away
  return {
    home: '#ef1c2e',
    away: '#9f1239',
  };
}

function formatScorerSummary(events: readonly EplKeyEvent[], team: EplTeamSummary): string[] {
  const teamNameLower = team.teamName.toLowerCase();
  const byPlayer = new Map<string, string[]>();
  for (const g of events) {
    if (g.kind !== 'goal') continue;
    const isTeamGoal =
      (g.teamId && g.teamId === team.teamId) ||
      (g.teamName && teamNameLower.includes(g.teamName.toLowerCase()));
    if (!isTeamGoal) continue;
    const rawName = g.playerName ?? 'Goal';
    const lastName = rawName.split(/\s+/).at(-1) ?? rawName;
    const min = g.clockDisplay || `${g.minute}'`;
    const suffix = g.isOwnGoal ? ' (OG)' : g.isPenalty ? ' (Pen)' : '';
    const list = byPlayer.get(lastName) ?? [];
    list.push(`${min}${suffix}`);
    byPlayer.set(lastName, list);
  }
  const lines: string[] = [];
  for (const [player, mins] of byPlayer.entries()) {
    lines.push(`${player} ${mins.join(', ')}`);
  }
  return lines;
}

function formatShortMatchDate(isoUtc: string): string {
  const d = new Date(isoUtc);
  if (Number.isNaN(d.getTime())) return isoUtc.slice(0, 10);
  return `${SHORT_DAYS[d.getUTCDay()]} ${d.getUTCDate()} ${SHORT_MONTHS[d.getUTCMonth()]}`;
}

interface StatRowSpec {
  label: string;
  homeDisplay: string;
  awayDisplay: string;
  homeCompare: number;
  awayCompare: number;
  lowerIsBetter?: boolean;
}

function renderStatRowsSvg(
  rows: readonly StatRowSpec[],
  startX: number,
  startY: number,
  cardW: number,
  rowH: number,
  colors: { home: string; away: string }
): string {
  const nodes: string[] = [];
  const centerX = startX + cardW / 2;
  const leftValX = startX + 22;
  const rightValX = startX + cardW - 22;

  rows.forEach((row, idx) => {
    const y = startY + idx * rowH;
    if (idx > 0) {
      nodes.push(
        `<line x1="${startX + 18}" y1="${y}" x2="${startX + cardW - 18}" y2="${y}" stroke="${PL_DIVIDER}" stroke-width="1"/>`
      );
    }

    let winner: 'home' | 'away' | null = null;
    if (row.homeCompare !== row.awayCompare) {
      const homeWins = row.lowerIsBetter
        ? row.homeCompare < row.awayCompare
        : row.homeCompare > row.awayCompare;
      winner = homeWins ? 'home' : 'away';
    }

    if (winner === 'home') {
      nodes.push(
        `<rect x="${startX}" y="${y + 7}" width="5" height="${rowH - 14}" rx="2.5" fill="${colors.home}"/>`
      );
    } else if (winner === 'away') {
      nodes.push(
        `<rect x="${startX + cardW - 5}" y="${y + 7}" width="5" height="${rowH - 14}" rx="2.5" fill="${colors.away}"/>`
      );
    }

    const textY = y + Math.round(rowH / 2) + 5;
    nodes.push(
      `<text x="${leftValX}" y="${textY}" font-family="${FONT_STACK}" font-size="14" font-weight="${winner === 'home' ? '700' : '400'}" fill="${PL_TEXT}">${escapeXml(row.homeDisplay)}</text>`,
      `<text x="${centerX}" y="${textY}" text-anchor="middle" font-family="${FONT_STACK}" font-size="13.5" font-weight="600" fill="${PL_MUTED}">${escapeXml(row.label)}</text>`,
      `<text x="${rightValX}" y="${textY}" text-anchor="end" font-family="${FONT_STACK}" font-size="14" font-weight="${winner === 'away' ? '700' : '400'}" fill="${PL_TEXT}">${escapeXml(row.awayDisplay)}</text>`
    );
  });

  return nodes.join('\n');
}

function renderTeamMonogramSvg(
  cx: number,
  cy: number,
  r: number,
  abbr: string,
  color: string
): string {
  return [
    `<circle cx="${cx}" cy="${cy}" r="${r}" fill="${PL_CARD_ALT}" stroke="${color}" stroke-width="3"/>`,
    `<text x="${cx}" y="${cy + 5}" text-anchor="middle" font-family="${FONT_STACK}" font-size="${Math.round(r * 0.56)}" font-weight="700" fill="${PL_TEXT}">${escapeXml(abbr.slice(0, 4))}</text>`,
  ].join('\n');
}

function buildEplMatchOverviewSvg(summary: EplMatchSummary): string {
  const WIDTH = 1000;
  const HEIGHT = 720;
  const colors = resolveContrastPair(summary.home.color, summary.away.color);
  const htText =
    summary.home.halfTimeScore !== null && summary.away.halfTimeScore !== null
      ? `HT ${summary.home.halfTimeScore} - ${summary.away.halfTimeScore}`
      : summary.statusDetail || 'FT';

  const homeScorers = formatScorerSummary(summary.keyEvents, summary.home).slice(0, 4);
  const awayScorers = formatScorerSummary(summary.keyEvents, summary.away).slice(0, 4);
  const metaParts = [
    summary.competitionName,
    formatShortMatchDate(summary.scheduledStartUtc),
    summary.venue,
    summary.referee ? `Ref: ${summary.referee}` : null,
  ].filter(Boolean);

  // Header card (y=18..208)
  const headerNodes: string[] = [
    `<rect x="24" y="18" width="952" height="186" rx="14" fill="${PL_CARD}"/>`,
    renderTeamMonogramSvg(160, 74, 28, summary.home.abbreviation, colors.home),
    `<text x="160" y="122" text-anchor="middle" font-family="${FONT_STACK}" font-size="16" font-weight="700" fill="${PL_TEXT}">${escapeXml(summary.home.teamName)}</text>`,
    renderTeamMonogramSvg(840, 74, 28, summary.away.abbreviation, colors.away),
    `<text x="840" y="122" text-anchor="middle" font-family="${FONT_STACK}" font-size="16" font-weight="700" fill="${PL_TEXT}">${escapeXml(summary.away.teamName)}</text>`,
    `<rect x="438" y="40" width="124" height="60" rx="10" fill="#240033" stroke="${PL_DIVIDER}" stroke-width="1.5"/>`,
    `<text x="500" y="74" text-anchor="middle" font-family="${FONT_STACK}" font-size="28" font-weight="700" fill="${PL_TEXT}">${summary.home.score} - ${summary.away.score}</text>`,
    `<text x="500" y="92" text-anchor="middle" font-family="${FONT_STACK}" font-size="11.5" font-weight="600" fill="${PL_MUTED}">${escapeXml(htText)}</text>`,
  ];

  homeScorers.forEach((line, idx) => {
    headerNodes.push(
      `<text x="456" y="${124 + idx * 16}" text-anchor="end" font-family="${FONT_STACK}" font-size="12" fill="#f3e8ff">${escapeXml(line)}</text>`
    );
  });
  awayScorers.forEach((line, idx) => {
    headerNodes.push(
      `<text x="544" y="${124 + idx * 16}" font-family="${FONT_STACK}" font-size="12" fill="#f3e8ff">${escapeXml(line)}</text>`
    );
  });
  headerNodes.push(
    `<circle cx="500" cy="122" r="5" fill="none" stroke="${PL_MUTED}" stroke-width="1.5"/>`,
    `<text x="500" y="192" text-anchor="middle" font-family="${FONT_STACK}" font-size="12" fill="${PL_MUTED}">${escapeXml(metaParts.join('  •  '))}</text>`
  );

  // Momentum card (y=218..412)
  const momCardX = 24;
  const momCardY = 218;
  const momCardW = 952;
  const momCardH = 192;
  const plotX = 56;
  const plotW = 888;
  const midY = momCardY + 104;
  const maxAmp = 54;

  const momPts = summary.momentum.length > 1 ? summary.momentum : [{ minute: 0, value: 0 }, { minute: 90, value: 0 }];
  const minMax = Math.max(90, momPts[momPts.length - 1]?.minute ?? 90);
  const toPlotX = (min: number) => plotX + (Math.min(minMax, Math.max(0, min)) / minMax) * plotW;

  const posCoords: string[] = [`${plotX.toFixed(1)},${midY}`];
  const negCoords: string[] = [`${plotX.toFixed(1)},${midY}`];
  for (const pt of momPts) {
    const px = toPlotX(pt.minute);
    const posH = pt.value > 0 ? (pt.value / 100) * maxAmp : 0;
    const negH = pt.value < 0 ? (Math.abs(pt.value) / 100) * maxAmp : 0;
    posCoords.push(`${px.toFixed(1)},${(midY - posH).toFixed(1)}`);
    negCoords.push(`${px.toFixed(1)},${(midY + negH).toFixed(1)}`);
  }
  posCoords.push(`${(plotX + plotW).toFixed(1)},${midY}`);
  negCoords.push(`${(plotX + plotW).toFixed(1)},${midY}`);

  const homeNameLower = summary.home.teamName.toLowerCase();
  const goalMarkers: string[] = [];
  for (const ev of summary.keyEvents) {
    if (ev.kind !== 'goal') continue;
    const isHome =
      (ev.teamId && ev.teamId === summary.home.teamId) ||
      (ev.teamName && homeNameLower.includes(ev.teamName.toLowerCase()));
    const gx = toPlotX(ev.minute);
    const gy = isHome ? midY - maxAmp - 12 : midY + maxAmp + 14;
    goalMarkers.push(
      `<circle cx="${gx.toFixed(1)}" cy="${gy}" r="7.5" fill="#ffffff" stroke="#1e1b4b" stroke-width="1.5"/>`,
      `<circle cx="${gx.toFixed(1)}" cy="${gy}" r="3" fill="#1e1b4b"/>`
    );
  }

  const momentumNodes: string[] = [
    `<rect x="${momCardX}" y="${momCardY}" width="${momCardW}" height="${momCardH}" rx="14" fill="${PL_CARD}"/>`,
    `<text x="${momCardX + 22}" y="${momCardY + 28}" font-family="${FONT_STACK}" font-size="16" font-weight="700" fill="${PL_TEXT}">Momentum</text>`,
    `<text x="${momCardX + momCardW - 22}" y="${momCardY + 28}" text-anchor="end" font-family="${FONT_STACK}" font-size="11.5" fill="${PL_MUTED}">Above: ${escapeXml(summary.home.abbreviation)}  |  Below: ${escapeXml(summary.away.abbreviation)}</text>`,
    `<polygon points="${posCoords.join(' ')}" fill="${colors.home}" fill-opacity="0.90"/>`,
    `<polygon points="${negCoords.join(' ')}" fill="${colors.away}" fill-opacity="0.88"/>`,
    `<line x1="${plotX}" y1="${midY}" x2="${plotX + plotW}" y2="${midY}" stroke="#ffffff" stroke-width="1" stroke-opacity="0.45"/>`,
    `<line x1="${plotX + 34}" y1="${momCardY + 174}" x2="${plotX + plotW / 2 - 22}" y2="${momCardY + 174}" stroke="${PL_MUTED}" stroke-width="1" stroke-dasharray="3,4"/>`,
    `<line x1="${plotX + plotW / 2 + 22}" y1="${momCardY + 174}" x2="${plotX + plotW - 34}" y2="${momCardY + 174}" stroke="${PL_MUTED}" stroke-width="1" stroke-dasharray="3,4"/>`,
    `<text x="${plotX}" y="${momCardY + 179}" font-family="${FONT_STACK}" font-size="13" font-weight="700" fill="${PL_TEXT}">KO</text>`,
    `<text x="${plotX + plotW / 2}" y="${momCardY + 179}" text-anchor="middle" font-family="${FONT_STACK}" font-size="13" font-weight="700" fill="${PL_TEXT}">HT</text>`,
    `<text x="${plotX + plotW}" y="${momCardY + 179}" text-anchor="end" font-family="${FONT_STACK}" font-size="13" font-weight="700" fill="${PL_TEXT}">FT</text>`,
    ...goalMarkers,
  ];

  // Top Stats card (y=424..704)
  const topY = 424;
  const topCardW = 952;
  const topStatsRows: StatRowSpec[] = [];
  if (summary.home.stats.xg !== null || summary.away.stats.xg !== null) {
    topStatsRows.push({
      label: 'xG',
      homeDisplay: (summary.home.stats.xg ?? 0).toFixed(2),
      awayDisplay: (summary.away.stats.xg ?? 0).toFixed(2),
      homeCompare: summary.home.stats.xg ?? 0,
      awayCompare: summary.away.stats.xg ?? 0,
    });
  }
  topStatsRows.push(
    {
      label: 'Total Shots',
      homeDisplay: String(summary.home.stats.totalShots),
      awayDisplay: String(summary.away.stats.totalShots),
      homeCompare: summary.home.stats.totalShots,
      awayCompare: summary.away.stats.totalShots,
    },
    {
      label: 'Shots On Target',
      homeDisplay: String(summary.home.stats.shotsOnTarget),
      awayDisplay: String(summary.away.stats.shotsOnTarget),
      homeCompare: summary.home.stats.shotsOnTarget,
      awayCompare: summary.away.stats.shotsOnTarget,
    },
    {
      label: 'Corners',
      homeDisplay: String(summary.home.stats.wonCorners),
      awayDisplay: String(summary.away.stats.wonCorners),
      homeCompare: summary.home.stats.wonCorners,
      awayCompare: summary.away.stats.wonCorners,
    },
    {
      label: 'Saves',
      homeDisplay: String(summary.home.stats.saves),
      awayDisplay: String(summary.away.stats.saves),
      homeCompare: summary.home.stats.saves,
      awayCompare: summary.away.stats.saves,
    },
    {
      label: 'Pass Accuracy',
      homeDisplay: `${summary.home.stats.accuratePasses} (${summary.home.stats.passPct}%)`,
      awayDisplay: `${summary.away.stats.accuratePasses} (${summary.away.stats.passPct}%)`,
      homeCompare: summary.home.stats.passPct,
      awayCompare: summary.away.stats.passPct,
    }
  );
  if (topStatsRows.length < 6) {
    topStatsRows.push({
      label: 'Tackles Won',
      homeDisplay: `${summary.home.stats.effectiveTackles} (${summary.home.stats.tacklePct}%)`,
      awayDisplay: `${summary.away.stats.effectiveTackles} (${summary.away.stats.tacklePct}%)`,
      homeCompare: summary.home.stats.tacklePct,
      awayCompare: summary.away.stats.tacklePct,
    });
  }

  const barX = 46;
  const barY = topY + 56;
  const barW = 908;
  const barH = 26;
  const homePoss = Math.min(95, Math.max(5, summary.home.stats.possessionPct));
  const splitW = Math.round((homePoss / 100) * barW);

  const topStatsNodes: string[] = [
    `<rect x="24" y="${topY}" width="${topCardW}" height="${HEIGHT - topY - 16}" rx="14" fill="${PL_CARD}"/>`,
    `<text x="46" y="${topY + 28}" font-family="${FONT_STACK}" font-size="16" font-weight="700" fill="${PL_TEXT}">Top Stats</text>`,
    `<text x="500" y="${topY + 46}" text-anchor="middle" font-family="${FONT_STACK}" font-size="13" font-weight="600" fill="${PL_MUTED}">Possession</text>`,
    `<clipPath id="poss-clip"><rect x="${barX}" y="${barY}" width="${barW}" height="${barH}" rx="7"/></clipPath>`,
    `<g clip-path="url(#poss-clip)">`,
    `  <rect x="${barX}" y="${barY}" width="${splitW}" height="${barH}" fill="${colors.home}"/>`,
    `  <rect x="${barX + splitW}" y="${barY}" width="${barW - splitW}" height="${barH}" fill="${colors.away}"/>`,
    `</g>`,
    `<text x="${barX + 12}" y="${barY + 18}" font-family="${FONT_STACK}" font-size="13" font-weight="700" fill="${PL_TEXT}">${summary.home.stats.possessionPct.toFixed(1)}%</text>`,
    `<text x="${barX + barW - 12}" y="${barY + 18}" text-anchor="end" font-family="${FONT_STACK}" font-size="13" font-weight="700" fill="${PL_TEXT}">${summary.away.stats.possessionPct.toFixed(1)}%</text>`,
    renderStatRowsSvg(
      topStatsRows.slice(0, 6),
      24,
      barY + barH + 8,
      topCardW,
      30,
      colors
    ),
  ];

  const svg = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    `<rect width="${WIDTH}" height="${HEIGHT}" fill="${PL_BG}"/>`,
    ...headerNodes,
    ...momentumNodes,
    ...topStatsNodes,
    `</svg>`,
  ].join('\n');

  return svg;
}

export function renderEplMatchOverviewPng(summary: EplMatchSummary): Buffer {
  return svgToPngBuffer(buildEplMatchOverviewSvg(summary));
}

export async function renderEplMatchOverviewPngAsync(summary: EplMatchSummary): Promise<Buffer> {
  return svgToPngBufferAsync(buildEplMatchOverviewSvg(summary));
}

function buildEplMatchStatsSvg(summary: EplMatchSummary): string {
  const WIDTH = 1000;
  const HEIGHT = 640;
  const colors = resolveContrastPair(summary.home.color, summary.away.color);

  const cards: Array<{ title: string; x: number; y: number; rows: StatRowSpec[] }> = [
    {
      title: 'Attack',
      x: 24,
      y: 74,
      rows: [
        {
          label: 'Total Shots',
          homeDisplay: String(summary.home.stats.totalShots),
          awayDisplay: String(summary.away.stats.totalShots),
          homeCompare: summary.home.stats.totalShots,
          awayCompare: summary.away.stats.totalShots,
        },
        {
          label: 'Shots On Target',
          homeDisplay: String(summary.home.stats.shotsOnTarget),
          awayDisplay: String(summary.away.stats.shotsOnTarget),
          homeCompare: summary.home.stats.shotsOnTarget,
          awayCompare: summary.away.stats.shotsOnTarget,
        },
        {
          label: 'Blocked Shots',
          homeDisplay: String(summary.home.stats.blockedShots),
          awayDisplay: String(summary.away.stats.blockedShots),
          homeCompare: summary.home.stats.blockedShots,
          awayCompare: summary.away.stats.blockedShots,
        },
        {
          label: 'Total Crosses',
          homeDisplay: `${summary.home.stats.totalCrosses} (${summary.home.stats.crossPct}%)`,
          awayDisplay: `${summary.away.stats.totalCrosses} (${summary.away.stats.crossPct}%)`,
          homeCompare: summary.home.stats.totalCrosses,
          awayCompare: summary.away.stats.totalCrosses,
        },
        {
          label: 'Corners Won',
          homeDisplay: String(summary.home.stats.wonCorners),
          awayDisplay: String(summary.away.stats.wonCorners),
          homeCompare: summary.home.stats.wonCorners,
          awayCompare: summary.away.stats.wonCorners,
        },
      ],
    },
    {
      title: 'Possession & Passing',
      x: 512,
      y: 74,
      rows: [
        {
          label: 'Possession %',
          homeDisplay: `${summary.home.stats.possessionPct.toFixed(1)}%`,
          awayDisplay: `${summary.away.stats.possessionPct.toFixed(1)}%`,
          homeCompare: summary.home.stats.possessionPct,
          awayCompare: summary.away.stats.possessionPct,
        },
        {
          label: 'Total Passes',
          homeDisplay: `${summary.home.stats.totalPasses} (${summary.home.stats.passPct}%)`,
          awayDisplay: `${summary.away.stats.totalPasses} (${summary.away.stats.passPct}%)`,
          homeCompare: summary.home.stats.totalPasses,
          awayCompare: summary.away.stats.totalPasses,
        },
        {
          label: 'Accurate Passes',
          homeDisplay: String(summary.home.stats.accuratePasses),
          awayDisplay: String(summary.away.stats.accuratePasses),
          homeCompare: summary.home.stats.accuratePasses,
          awayCompare: summary.away.stats.accuratePasses,
        },
        {
          label: 'Long Balls',
          homeDisplay: `${summary.home.stats.totalLongBalls} (${summary.home.stats.longballPct}%)`,
          awayDisplay: `${summary.away.stats.totalLongBalls} (${summary.away.stats.longballPct}%)`,
          homeCompare: summary.home.stats.longballPct,
          awayCompare: summary.away.stats.longballPct,
        },
      ],
    },
    {
      title: 'Defence',
      x: 24,
      y: 362,
      rows: [
        {
          label: 'Tackles Won',
          homeDisplay: `${summary.home.stats.effectiveTackles} (${summary.home.stats.tacklePct}%)`,
          awayDisplay: `${summary.away.stats.effectiveTackles} (${summary.away.stats.tacklePct}%)`,
          homeCompare: summary.home.stats.tacklePct,
          awayCompare: summary.away.stats.tacklePct,
        },
        {
          label: 'Interceptions',
          homeDisplay: String(summary.home.stats.interceptions),
          awayDisplay: String(summary.away.stats.interceptions),
          homeCompare: summary.home.stats.interceptions,
          awayCompare: summary.away.stats.interceptions,
        },
        {
          label: 'Clearances',
          homeDisplay: String(summary.home.stats.clearances),
          awayDisplay: String(summary.away.stats.clearances),
          homeCompare: summary.home.stats.clearances,
          awayCompare: summary.away.stats.clearances,
        },
        {
          label: 'Saves',
          homeDisplay: String(summary.home.stats.saves),
          awayDisplay: String(summary.away.stats.saves),
          homeCompare: summary.home.stats.saves,
          awayCompare: summary.away.stats.saves,
        },
      ],
    },
    {
      title: 'Discipline',
      x: 512,
      y: 362,
      rows: [
        {
          label: 'Red Cards',
          homeDisplay: String(summary.home.stats.redCards),
          awayDisplay: String(summary.away.stats.redCards),
          homeCompare: summary.home.stats.redCards,
          awayCompare: summary.away.stats.redCards,
          lowerIsBetter: true,
        },
        {
          label: 'Yellow Cards',
          homeDisplay: String(summary.home.stats.yellowCards),
          awayDisplay: String(summary.away.stats.yellowCards),
          homeCompare: summary.home.stats.yellowCards,
          awayCompare: summary.away.stats.yellowCards,
          lowerIsBetter: true,
        },
        {
          label: 'Fouls',
          homeDisplay: String(summary.home.stats.foulsCommitted),
          awayDisplay: String(summary.away.stats.foulsCommitted),
          homeCompare: summary.home.stats.foulsCommitted,
          awayCompare: summary.away.stats.foulsCommitted,
          lowerIsBetter: true,
        },
        {
          label: 'Offsides',
          homeDisplay: String(summary.home.stats.offsides),
          awayDisplay: String(summary.away.stats.offsides),
          homeCompare: summary.home.stats.offsides,
          awayCompare: summary.away.stats.offsides,
          lowerIsBetter: true,
        },
      ],
    },
  ];

  const cardW = 464;
  const cardH = 264;
  const cardSvgs = cards.map((card) =>
    [
      `<rect x="${card.x}" y="${card.y}" width="${cardW}" height="${cardH}" rx="14" fill="${PL_CARD}"/>`,
      `<text x="${card.x + 22}" y="${card.y + 30}" font-family="${FONT_STACK}" font-size="16" font-weight="700" fill="${PL_TEXT}">${escapeXml(card.title)}</text>`,
      renderStatRowsSvg(card.rows, card.x, card.y + 42, cardW, 42, colors),
    ].join('\n')
  );

  const svg = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}">`,
    `<rect width="${WIDTH}" height="${HEIGHT}" fill="${PL_BG}"/>`,
    `<rect x="24" y="16" width="952" height="44" rx="10" fill="${PL_CARD}"/>`,
    `<circle cx="46" cy="38" r="8" fill="${colors.home}"/>`,
    `<text x="64" y="43" font-family="${FONT_STACK}" font-size="15" font-weight="700" fill="${PL_TEXT}">${escapeXml(summary.home.teamName)}</text>`,
    `<text x="500" y="43" text-anchor="middle" font-family="${FONT_STACK}" font-size="15" font-weight="700" fill="${PL_MUTED}">${summary.home.score} - ${summary.away.score}  •  MATCH STATS</text>`,
    `<text x="936" y="43" text-anchor="end" font-family="${FONT_STACK}" font-size="15" font-weight="700" fill="${PL_TEXT}">${escapeXml(summary.away.teamName)}</text>`,
    `<circle cx="954" cy="38" r="8" fill="${colors.away}"/>`,
    ...cardSvgs,
    `</svg>`,
  ].join('\n');

  return svg;
}

export function renderEplMatchStatsPng(summary: EplMatchSummary): Buffer {
  return svgToPngBuffer(buildEplMatchStatsSvg(summary));
}

export async function renderEplMatchStatsPngAsync(summary: EplMatchSummary): Promise<Buffer> {
  return svgToPngBufferAsync(buildEplMatchStatsSvg(summary));
}
