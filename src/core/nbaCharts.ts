import { Resvg } from '@resvg/resvg-js';
import {
  summarizeShotZones,
  type NbaGameSummary,
  type NbaShotEvent,
  type NbaTeamSummary,
} from '../providers/espn/nbaSummary.js';

const FONT_STACK = 'DejaVu Sans, Arial, Helvetica, sans-serif';
const BG_COLOR = '#1e2124';
const PANEL_BG = '#282b30';
const LINE_COLOR = '#4e545c';
const TEXT_PRIMARY = '#f2f3f5';
const TEXT_MUTED = '#b5bac1';
const MADE_COLOR = '#22c55e';
const MISS_COLOR = '#ef4444';

function escapeXml(raw: string): string {
  return raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&apos;');
}

function brightenIfDark(hex: string, fallback: string): string {
  const clean = hex.replace('#', '');
  if (!/^[0-9a-fA-F]{6}$/.test(clean)) return fallback;
  const r = Number.parseInt(clean.slice(0, 2), 16);
  const g = Number.parseInt(clean.slice(2, 4), 16);
  const b = Number.parseInt(clean.slice(4, 6), 16);
  const lum = 0.299 * r + 0.587 * g + 0.114 * b;
  if (lum >= 88) {
    return `#${clean}`;
  }
  const boost = (c: number) => Math.min(255, Math.round(c + (255 - c) * 0.48));
  const toHex = (c: number) => boost(c).toString(16).padStart(2, '0');
  return `#${toHex(r)}${toHex(g)}${toHex(b)}`;
}

function svgToPngBuffer(svg: string): Buffer {
  const resvg = new Resvg(svg, {
    fitTo: { mode: 'original' },
    font: {
      loadSystemFonts: true,
      defaultFontFamily: 'DejaVu Sans',
    },
  });
  return Buffer.from(resvg.render().asPng());
}

function renderHalfCourtGroup(
  team: NbaTeamSummary,
  shots: readonly NbaShotEvent[],
  offsetX: number,
  offsetY: number,
  courtW: number,
  courtH: number,
  accentColor: string,
  subtitle?: string
): string {
  const scaleX = courtW / 50;
  const scaleY = courtH / 42;
  const toPxX = (x: number) => offsetX + x * scaleX;
  const toPxY = (y: number) => offsetY + courtH - Math.min(42, Math.max(0, y)) * scaleY;

  const rimX = toPxX(25);
  const rimY = toPxY(2);
  const paintX = toPxX(17);
  const paintW = 16 * scaleX;
  const paintTopY = toPxY(15);
  const paintH = toPxY(0) - paintTopY;
  const ftRadiusX = 6 * scaleX;
  const ftRadiusY = 6 * scaleY;
  const arcCornerLeftX = toPxX(3);
  const arcCornerRightX = toPxX(47);
  const arcCornerTopY = toPxY(10);
  const threeRx = 23.75 * scaleX;
  const threeRy = 23.75 * scaleY;
  const restrictedRx = 4 * scaleX;
  const restrictedRy = 4 * scaleY;

  const zones = summarizeShotZones(shots);
  const totalMade = shots.filter((s) => s.made).length;
  const totalPct = shots.length > 0 ? Math.round((totalMade / shots.length) * 100) : 0;

  const shotMarks = shots
    .map((shot) => {
      const cx = toPxX(shot.x).toFixed(1);
      const cy = toPxY(shot.y).toFixed(1);
      if (shot.made) {
        return `<circle cx="${cx}" cy="${cy}" r="4.2" fill="${MADE_COLOR}" fill-opacity="0.88" stroke="#0f172a" stroke-width="0.9"/>`;
      }
      const nCx = Number(cx);
      const nCy = Number(cy);
      const d = 3.2;
      return `<path d="M ${(nCx - d).toFixed(1)} ${(nCy - d).toFixed(1)} L ${(nCx + d).toFixed(1)} ${(nCy + d).toFixed(1)} M ${(nCx + d).toFixed(1)} ${(nCy - d).toFixed(1)} L ${(nCx - d).toFixed(1)} ${(nCy + d).toFixed(1)}" stroke="${MISS_COLOR}" stroke-width="1.6" stroke-opacity="0.72" stroke-linecap="round"/>`;
    })
    .join('\n');

  const zoneBadges = [
    { key: 'paint' as const, x: toPxX(25), y: toPxY(7.5) },
    { key: 'midrange' as const, x: toPxX(25), y: toPxY(19) },
    { key: 'left_corner_3' as const, x: toPxX(6.5), y: toPxY(4.5) },
    { key: 'right_corner_3' as const, x: toPxX(43.5), y: toPxY(4.5) },
    { key: 'above_break_3' as const, x: toPxX(25), y: toPxY(30) },
  ]
    .filter(({ key }) => zones[key].attempts > 0)
    .map(({ key, x, y }) => {
      const z = zones[key];
      const text = `${z.made}/${z.attempts} (${z.pct}%)`;
      const bw = Math.max(76, text.length * 6.4 + 12);
      return `<g>
        <rect x="${(x - bw / 2).toFixed(1)}" y="${(y - 10).toFixed(1)}" width="${bw.toFixed(1)}" height="18" rx="4" fill="#111827" fill-opacity="0.82" stroke="${accentColor}" stroke-width="1"/>
        <text x="${x.toFixed(1)}" y="${(y + 2.5).toFixed(1)}" text-anchor="middle" font-family="${FONT_STACK}" font-size="10.5" font-weight="700" fill="${TEXT_PRIMARY}">${escapeXml(text)}</text>
      </g>`;
    })
    .join('\n');

  const headerTitle = `${team.teamName} (${team.abbreviation})`;
  const headerSub = subtitle ?? `FG ${totalMade}/${shots.length} (${totalPct}%) • 3PT ${team.stats.threePt}`;

  return `
  <g>
    <rect x="${offsetX - 8}" y="${offsetY - 46}" width="${courtW + 16}" height="${courtH + 56}" rx="10" fill="${PANEL_BG}" stroke="#3a3f47" stroke-width="1"/>
    <text x="${offsetX + 4}" y="${offsetY - 24}" font-family="${FONT_STACK}" font-size="15" font-weight="700" fill="${accentColor}">${escapeXml(headerTitle)}</text>
    <text x="${offsetX + 4}" y="${offsetY - 8}" font-family="${FONT_STACK}" font-size="11.5" fill="${TEXT_MUTED}">${escapeXml(headerSub)}</text>

    <rect x="${offsetX}" y="${offsetY}" width="${courtW}" height="${courtH}" fill="#22262b" stroke="${LINE_COLOR}" stroke-width="1.5"/>
    <rect x="${paintX.toFixed(1)}" y="${paintTopY.toFixed(1)}" width="${paintW.toFixed(1)}" height="${paintH.toFixed(1)}" fill="#2b3038" fill-opacity="0.55" stroke="${LINE_COLOR}" stroke-width="1.4"/>
    <ellipse cx="${rimX.toFixed(1)}" cy="${paintTopY.toFixed(1)}" rx="${ftRadiusX.toFixed(1)}" ry="${ftRadiusY.toFixed(1)}" fill="none" stroke="${LINE_COLOR}" stroke-width="1.3" stroke-dasharray="4 4"/>
    <path d="M ${(rimX - restrictedRx).toFixed(1)} ${rimY.toFixed(1)} A ${restrictedRx.toFixed(1)} ${restrictedRy.toFixed(1)} 0 0 1 ${(rimX + restrictedRx).toFixed(1)} ${rimY.toFixed(1)}" fill="none" stroke="${LINE_COLOR}" stroke-width="1.3"/>
    <line x1="${arcCornerLeftX.toFixed(1)}" y1="${toPxY(0).toFixed(1)}" x2="${arcCornerLeftX.toFixed(1)}" y2="${arcCornerTopY.toFixed(1)}" stroke="${LINE_COLOR}" stroke-width="1.5"/>
    <line x1="${arcCornerRightX.toFixed(1)}" y1="${toPxY(0).toFixed(1)}" x2="${arcCornerRightX.toFixed(1)}" y2="${arcCornerTopY.toFixed(1)}" stroke="${LINE_COLOR}" stroke-width="1.5"/>
    <path d="M ${arcCornerLeftX.toFixed(1)} ${arcCornerTopY.toFixed(1)} A ${threeRx.toFixed(1)} ${threeRy.toFixed(1)} 0 0 1 ${arcCornerRightX.toFixed(1)} ${arcCornerTopY.toFixed(1)}" fill="none" stroke="${LINE_COLOR}" stroke-width="1.5"/>
    <line x1="${(rimX - 20).toFixed(1)}" y1="${(rimY + 6).toFixed(1)}" x2="${(rimX + 20).toFixed(1)}" y2="${(rimY + 6).toFixed(1)}" stroke="${TEXT_MUTED}" stroke-width="2"/>
    <circle cx="${rimX.toFixed(1)}" cy="${rimY.toFixed(1)}" r="5" fill="none" stroke="#f97316" stroke-width="2"/>

    ${shotMarks}
    ${zoneBadges}
  </g>`;
}

export function renderNbaShotChartPng(
  summary: NbaGameSummary,
  options: { playerName?: string } = {}
): Buffer {
  const homeColor = brightenIfDark(summary.home.colorHex, '#a78bfa');
  const awayColor = brightenIfDark(summary.away.colorHex, '#60a5fa');
  const playerQuery = options.playerName?.trim().toLowerCase();

  if (playerQuery) {
    const matchingShots = summary.shots.filter((s) =>
      (s.playerName ?? '').toLowerCase().includes(playerQuery)
    );
    const matchedPlayerName = matchingShots[0]?.playerName ?? options.playerName!.trim();
    const matchedTeamId = matchingShots[0]?.teamId ?? summary.home.teamId;
    const team = matchedTeamId === summary.away.teamId ? summary.away : summary.home;
    const accent = matchedTeamId === summary.away.teamId ? awayColor : homeColor;
    const made = matchingShots.filter((s) => s.made).length;
    const pct = matchingShots.length > 0 ? Math.round((made / matchingShots.length) * 100) : 0;
    const threeAtt = matchingShots.filter((s) => s.pointsAttempted === 3);
    const threeMade = threeAtt.filter((s) => s.made).length;

    const width = 560;
    const height = 490;
    const courtSvg = renderHalfCourtGroup(
      team,
      matchingShots,
      40,
      98,
      480,
      360,
      accent,
      `${matchedPlayerName}: FG ${made}/${matchingShots.length} (${pct}%) • 3PT ${threeMade}/${threeAtt.length}`
    );

    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
      <rect width="${width}" height="${height}" fill="${BG_COLOR}"/>
      <text x="24" y="30" font-family="${FONT_STACK}" font-size="18" font-weight="700" fill="${TEXT_PRIMARY}">NBA Shot Chart — ${escapeXml(matchedPlayerName)}</text>
      <circle cx="420" cy="24" r="4.5" fill="${MADE_COLOR}"/>
      <text x="430" y="28" font-family="${FONT_STACK}" font-size="11.5" fill="${TEXT_MUTED}">Made</text>
      <path d="M 480 20 L 487 27 M 487 20 L 480 27" stroke="${MISS_COLOR}" stroke-width="1.8"/>
      <text x="494" y="28" font-family="${FONT_STACK}" font-size="11.5" fill="${TEXT_MUTED}">Missed</text>
      ${courtSvg}
    </svg>`;
    return svgToPngBuffer(svg);
  }

  const width = 960;
  const height = 490;
  const homeShots = summary.shots.filter((s) => s.teamId === summary.home.teamId);
  const awayShots = summary.shots.filter((s) => s.teamId === summary.away.teamId);

  const leftCourt = renderHalfCourtGroup(summary.home, homeShots, 28, 98, 434, 360, homeColor);
  const rightCourt = renderHalfCourtGroup(summary.away, awayShots, 498, 98, 434, 360, awayColor);

  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
    <rect width="${width}" height="${height}" fill="${BG_COLOR}"/>
    <text x="24" y="32" font-family="${FONT_STACK}" font-size="18" font-weight="700" fill="${TEXT_PRIMARY}">NBA Field Goal Shot Chart &amp; Zone FG%</text>
    <circle cx="775" cy="26" r="4.5" fill="${MADE_COLOR}"/>
    <text x="786" y="30" font-family="${FONT_STACK}" font-size="12" fill="${TEXT_MUTED}">Made</text>
    <path d="M 848 22 L 855 29 M 855 22 L 848 29" stroke="${MISS_COLOR}" stroke-width="1.8"/>
    <text x="862" y="30" font-family="${FONT_STACK}" font-size="12" fill="${TEXT_MUTED}">Missed</text>
    ${leftCourt}
    ${rightCourt}
  </svg>`;

  return svgToPngBuffer(svg);
}

export function renderNbaLeadChartPng(summary: NbaGameSummary): Buffer {
  const width = 900;
  const height = 410;
  const padLeft = 64;
  const padRight = 32;
  const padTop = 76;
  const padBottom = 56;
  const plotW = width - padLeft - padRight;
  const plotH = height - padTop - padBottom;

  const homeColor = brightenIfDark(summary.home.colorHex, '#a78bfa');
  const awayColor = brightenIfDark(summary.away.colorHex, '#60a5fa');

  const totalSec =
    summary.totalPeriods <= 4
      ? 4 * 720
      : 4 * 720 + (summary.totalPeriods - 4) * 300;
  const points = summary.leadTimeline;
  const maxAbsDiff = Math.max(
    10,
    ...points.map((p) => Math.abs(p.diff)),
    summary.home.stats.largestLead,
    summary.away.stats.largestLead
  );
  const yBound = Math.ceil(maxAbsDiff / 5) * 5;

  const toX = (sec: number) => padLeft + (Math.min(totalSec, Math.max(0, sec)) / totalSec) * plotW;
  const toY = (diff: number) => padTop + ((yBound - diff) / (2 * yBound)) * plotH;
  const zeroY = toY(0);

  const pathCoords = points
    .map((p, idx) => `${idx === 0 ? 'M' : 'L'} ${toX(p.elapsedSeconds).toFixed(1)} ${toY(p.diff).toFixed(1)}`)
    .join(' ');
  const areaCoords =
    points.length > 0
      ? `${pathCoords} L ${toX(points[points.length - 1]!.elapsedSeconds).toFixed(1)} ${zeroY.toFixed(1)} L ${toX(points[0]!.elapsedSeconds).toFixed(1)} ${zeroY.toFixed(1)} Z`
      : '';

  const quarterMarkers: Array<{ sec: number; label: string }> = [
    { sec: 0, label: 'Q1' },
    { sec: 720, label: 'Q2' },
    { sec: 1440, label: 'Q3' },
    { sec: 2160, label: 'Q4' },
    { sec: 2880, label: summary.totalPeriods > 4 ? 'OT' : 'End' },
  ];
  for (let ot = 2; ot <= summary.totalPeriods - 4; ot += 1) {
    quarterMarkers.push({ sec: 2880 + (ot - 1) * 300, label: `OT${ot}` });
  }

  const gridLines = [-yBound, -Math.round(yBound / 2), 0, Math.round(yBound / 2), yBound]
    .map((val) => {
      const y = toY(val);
      const label = val === 0 ? '0' : val > 0 ? `+${val}` : `${val}`;
      const stroke = val === 0 ? '#94a3b8' : '#333842';
      const sw = val === 0 ? 1.5 : 1;
      return `<line x1="${padLeft}" y1="${y.toFixed(1)}" x2="${padLeft + plotW}" y2="${y.toFixed(1)}" stroke="${stroke}" stroke-width="${sw}"/>
        <text x="${padLeft - 10}" y="${(y + 4).toFixed(1)}" text-anchor="end" font-family="${FONT_STACK}" font-size="11" fill="${TEXT_MUTED}">${label}</text>`;
    })
    .join('\n');

  const quarterLines = quarterMarkers
    .map((m) => {
      const x = toX(m.sec);
      return `<line x1="${x.toFixed(1)}" y1="${padTop}" x2="${x.toFixed(1)}" y2="${padTop + plotH}" stroke="#333842" stroke-width="1" stroke-dasharray="4 4"/>
        <text x="${x.toFixed(1)}" y="${padTop + plotH + 22}" text-anchor="middle" font-family="${FONT_STACK}" font-size="11.5" fill="${TEXT_MUTED}">${m.label}</text>`;
    })
    .join('\n');

  const leadChanges = Math.max(summary.home.stats.leadChanges, summary.away.stats.leadChanges);
  const subText = `${summary.home.abbreviation} Largest Lead: +${summary.home.stats.largestLead}  |  ${summary.away.abbreviation} Largest Lead: +${summary.away.stats.largestLead}  |  Lead Changes: ${leadChanges}`;

  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
    <defs>
      <clipPath id="aboveZero"><rect x="${padLeft}" y="${padTop}" width="${plotW}" height="${(zeroY - padTop).toFixed(1)}"/></clipPath>
      <clipPath id="belowZero"><rect x="${padLeft}" y="${zeroY.toFixed(1)}" width="${plotW}" height="${(padTop + plotH - zeroY).toFixed(1)}"/></clipPath>
    </defs>
    <rect width="${width}" height="${height}" fill="${BG_COLOR}"/>
    <rect x="${padLeft}" y="${padTop}" width="${plotW}" height="${plotH}" fill="${PANEL_BG}" rx="6"/>
    <text x="24" y="30" font-family="${FONT_STACK}" font-size="18" font-weight="700" fill="${TEXT_PRIMARY}">Scoring Run &amp; Lead-Change Timeline</text>
    <text x="24" y="52" font-family="${FONT_STACK}" font-size="12" fill="${TEXT_MUTED}">${escapeXml(subText)}</text>

    <text x="${padLeft + 10}" y="${padTop + 18}" font-family="${FONT_STACK}" font-size="12" font-weight="700" fill="${homeColor}">▲ ${escapeXml(summary.home.teamName)} Leading</text>
    <text x="${padLeft + 10}" y="${padTop + plotH - 10}" font-family="${FONT_STACK}" font-size="12" font-weight="700" fill="${awayColor}">▼ ${escapeXml(summary.away.teamName)} Leading</text>

    ${gridLines}
    ${quarterLines}

    <path d="${areaCoords}" fill="${homeColor}" fill-opacity="0.28" clip-path="url(#aboveZero)"/>
    <path d="${areaCoords}" fill="${awayColor}" fill-opacity="0.28" clip-path="url(#belowZero)"/>
    <path d="${pathCoords}" fill="none" stroke="${TEXT_PRIMARY}" stroke-width="2.2" stroke-linejoin="round"/>
  </svg>`;

  return svgToPngBuffer(svg);
}

export function renderNbaComparisonChartPng(summary: NbaGameSummary): Buffer {
  const width = 900;
  const height = 470;
  const homeColor = brightenIfDark(summary.home.colorHex, '#a78bfa');
  const awayColor = brightenIfDark(summary.away.colorHex, '#60a5fa');

  const quartersCount = Math.max(summary.home.linescores.length, summary.away.linescores.length, 4);
  const maxQ = Math.max(25, ...summary.home.linescores, ...summary.away.linescores);

  const qTop = 82;
  const qHeight = 140;
  const qLeft = 56;
  const qWidth = 812;
  const groupW = qWidth / quartersCount;
  const barW = Math.min(46, groupW * 0.28);

  const quarterBars = Array.from({ length: quartersCount }, (_, idx) => {
    const label = idx < 4 ? `Q${idx + 1}` : `OT${idx - 3}`;
    const hVal = summary.home.linescores[idx] ?? 0;
    const aVal = summary.away.linescores[idx] ?? 0;
    const cx = qLeft + idx * groupW + groupW / 2;
    const hBarH = (hVal / maxQ) * (qHeight - 24);
    const aBarH = (aVal / maxQ) * (qHeight - 24);
    const hY = qTop + qHeight - hBarH;
    const aY = qTop + qHeight - aBarH;
    return `<g>
      <rect x="${(cx - barW - 4).toFixed(1)}" y="${hY.toFixed(1)}" width="${barW.toFixed(1)}" height="${hBarH.toFixed(1)}" rx="3" fill="${homeColor}"/>
      <text x="${(cx - barW / 2 - 4).toFixed(1)}" y="${(hY - 5).toFixed(1)}" text-anchor="middle" font-family="${FONT_STACK}" font-size="11.5" font-weight="700" fill="${TEXT_PRIMARY}">${hVal}</text>
      <rect x="${(cx + 4).toFixed(1)}" y="${aY.toFixed(1)}" width="${barW.toFixed(1)}" height="${aBarH.toFixed(1)}" rx="3" fill="${awayColor}"/>
      <text x="${(cx + barW / 2 + 4).toFixed(1)}" y="${(aY - 5).toFixed(1)}" text-anchor="middle" font-family="${FONT_STACK}" font-size="11.5" font-weight="700" fill="${TEXT_PRIMARY}">${aVal}</text>
      <text x="${cx.toFixed(1)}" y="${qTop + qHeight + 18}" text-anchor="middle" font-family="${FONT_STACK}" font-size="12" fill="${TEXT_MUTED}">${label}</text>
    </g>`;
  }).join('\n');

  const metrics = [
    { label: 'FG%', hVal: summary.home.stats.fgPct, aVal: summary.away.stats.fgPct, hText: `${summary.home.stats.fgPct}% (${summary.home.stats.fg})`, aText: `${summary.away.stats.fgPct}% (${summary.away.stats.fg})`, max: 100 },
    { label: '3P%', hVal: summary.home.stats.threePtPct, aVal: summary.away.stats.threePtPct, hText: `${summary.home.stats.threePtPct}% (${summary.home.stats.threePt})`, aText: `${summary.away.stats.threePtPct}% (${summary.away.stats.threePt})`, max: 100 },
    { label: 'FT%', hVal: summary.home.stats.ftPct, aVal: summary.away.stats.ftPct, hText: `${summary.home.stats.ftPct}% (${summary.home.stats.ft})`, aText: `${summary.away.stats.ftPct}% (${summary.away.stats.ft})`, max: 100 },
    { label: 'REB', hVal: summary.home.stats.rebounds, aVal: summary.away.stats.rebounds, hText: String(summary.home.stats.rebounds), aText: String(summary.away.stats.rebounds), max: Math.max(50, summary.home.stats.rebounds, summary.away.stats.rebounds) },
    { label: 'AST', hVal: summary.home.stats.assists, aVal: summary.away.stats.assists, hText: String(summary.home.stats.assists), aText: String(summary.away.stats.assists), max: Math.max(35, summary.home.stats.assists, summary.away.stats.assists) },
    { label: 'PAINT', hVal: summary.home.stats.pointsInPaint, aVal: summary.away.stats.pointsInPaint, hText: String(summary.home.stats.pointsInPaint), aText: String(summary.away.stats.pointsInPaint), max: Math.max(60, summary.home.stats.pointsInPaint, summary.away.stats.pointsInPaint) },
  ];

  const centerX = width / 2;
  const maxHalfBar = 240;
  const statStartY = 276;
  const rowStep = 29;

  const statRows = metrics
    .map((m, idx) => {
      const y = statStartY + idx * rowStep;
      const hLen = Math.min(maxHalfBar, (m.hVal / Math.max(1, m.max)) * maxHalfBar);
      const aLen = Math.min(maxHalfBar, (m.aVal / Math.max(1, m.max)) * maxHalfBar);
      return `<g>
        <text x="${centerX}" y="${y + 13}" text-anchor="middle" font-family="${FONT_STACK}" font-size="11.5" font-weight="700" fill="${TEXT_MUTED}">${m.label}</text>
        <rect x="${(centerX - 38 - hLen).toFixed(1)}" y="${y}" width="${hLen.toFixed(1)}" height="16" rx="3" fill="${homeColor}"/>
        <text x="${(centerX - 44 - hLen).toFixed(1)}" y="${y + 12}" text-anchor="end" font-family="${FONT_STACK}" font-size="11" fill="${TEXT_PRIMARY}">${escapeXml(m.hText)}</text>
        <rect x="${centerX + 38}" y="${y}" width="${aLen.toFixed(1)}" height="16" rx="3" fill="${awayColor}"/>
        <text x="${(centerX + 44 + aLen).toFixed(1)}" y="${y + 12}" text-anchor="start" font-family="${FONT_STACK}" font-size="11" fill="${TEXT_PRIMARY}">${escapeXml(m.aText)}</text>
      </g>`;
    })
    .join('\n');

  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
    <rect width="${width}" height="${height}" fill="${BG_COLOR}"/>
    <text x="24" y="30" font-family="${FONT_STACK}" font-size="18" font-weight="700" fill="${TEXT_PRIMARY}">Quarter Scoring &amp; Team Shooting Comparison</text>
    <rect x="24" y="44" width="12" height="12" rx="2" fill="${homeColor}"/>
    <text x="42" y="54" font-family="${FONT_STACK}" font-size="12.5" font-weight="700" fill="${TEXT_PRIMARY}">${escapeXml(summary.home.teamName)} (${summary.home.score})</text>
    <rect x="330" y="44" width="12" height="12" rx="2" fill="${awayColor}"/>
    <text x="348" y="54" font-family="${FONT_STACK}" font-size="12.5" font-weight="700" fill="${TEXT_PRIMARY}">${escapeXml(summary.away.teamName)} (${summary.away.score})</text>

    <rect x="24" y="${qTop - 10}" width="852" height="${qHeight + 36}" rx="8" fill="${PANEL_BG}"/>
    <line x1="${qLeft}" y1="${qTop + qHeight}" x2="${qLeft + qWidth}" y2="${qTop + qHeight}" stroke="${LINE_COLOR}" stroke-width="1"/>
    ${quarterBars}

    <rect x="24" y="262" width="852" height="192" rx="8" fill="${PANEL_BG}"/>
    ${statRows}
  </svg>`;

  return svgToPngBuffer(svg);
}
