import { fetchJson, fetchText, type JsonFetcher, type TextFetcher } from '../http.js';
import { canonicalizeCs2TeamId, getCs2TeamCode } from './teamMapper.js';

export const CS2_STANDINGS_REGIONS = ['global', 'europe', 'americas', 'asia'] as const;

export type Cs2StandingsRegion = (typeof CS2_STANDINGS_REGIONS)[number];

export const CS2_STANDINGS_REGION_LABELS: Record<Cs2StandingsRegion, string> = {
  global: 'Global (VRS)',
  europe: 'Europe (VRS)',
  americas: 'Americas (VRS)',
  asia: 'Asia (VRS)',
};

export interface Cs2StandingsRow {
  rank: number;
  points: number;
  teamName: string;
  teamCode: string;
  canonicalId: string;
  roster: string[];
}

export interface Cs2StandingsResult {
  region: Cs2StandingsRegion;
  asOfDate: string;
  rows: Cs2StandingsRow[];
}

export interface FetchCs2StandingsOptions {
  fetcher?: JsonFetcher;
  textFetcher?: TextFetcher;
  nowProvider?: () => Date;
}

const VRS_USER_AGENT = 'SportReporterBot/2.4 (+https://github.com/JustinBSG/Sport_Reporter)';
const SIX_HOURS_MS = 6 * 60 * 60 * 1000;

const standingsCache = new Map<Cs2StandingsRegion, { fetchedAtMs: number; result: Cs2StandingsResult }>();

interface GithubDirEntry {
  name?: string;
  download_url?: string | null;
}

export function parseValveVrsMarkdown(
  markdown: string,
  region: Cs2StandingsRegion = 'global'
): Cs2StandingsResult {
  const dateMatch = /Standings as of\s+(\d{4}_\d{2}_\d{2})/i.exec(markdown);
  const asOfDate = dateMatch?.[1] ? dateMatch[1].replaceAll('_', '-') : 'Unknown';

  const rows: Cs2StandingsRow[] = [];
  for (const rawLine of markdown.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line.startsWith('|')) continue;
    const parts = line.split('|').map((p) => p.trim());
    // Expected: ['', rank, points, teamName, rosterCsv, detailsLink, '']
    const rankStr = parts[1] ?? '';
    const pointsStr = parts[2] ?? '';
    const teamName = parts[3] ?? '';
    const rosterCsv = parts[4] ?? '';
    if (!/^\d+$/.test(rankStr) || !/^\d+$/.test(pointsStr) || !teamName) continue;

    const rank = Number.parseInt(rankStr, 10);
    const points = Number.parseInt(pointsStr, 10);
    const roster = rosterCsv
      .split(',')
      .map((p) => p.trim())
      .filter(Boolean);

    rows.push({
      rank,
      points,
      teamName,
      teamCode: getCs2TeamCode(teamName),
      canonicalId: canonicalizeCs2TeamId(teamName),
      roster,
    });
  }

  return { region, asOfDate, rows };
}

async function fetchLatestVrsFileUrl(
  region: Cs2StandingsRegion,
  year: number,
  fetcher: JsonFetcher
): Promise<string | null> {
  const url = `https://api.github.com/repos/ValveSoftware/counter-strike_regional_standings/contents/live/${year}`;
  const data = await fetcher(url, {
    headers: {
      'User-Agent': VRS_USER_AGENT,
      Accept: 'application/vnd.github+json',
    },
  });
  if (!Array.isArray(data)) return null;

  const prefix = `standings_${region}_`;
  const matching = (data as GithubDirEntry[])
    .filter((entry) => typeof entry.name === 'string' && entry.name.startsWith(prefix) && entry.name.endsWith('.md') && typeof entry.download_url === 'string')
    .sort((a, b) => (a.name ?? '').localeCompare(b.name ?? ''));

  return matching[matching.length - 1]?.download_url ?? null;
}

export async function fetchCs2Standings(
  region: Cs2StandingsRegion,
  options: FetchCs2StandingsOptions = {}
): Promise<Cs2StandingsResult> {
  const nowMs = (options.nowProvider ?? (() => new Date()))().getTime();
  const useCache = !options.fetcher && !options.textFetcher;

  if (useCache) {
    const cached = standingsCache.get(region);
    if (cached && nowMs - cached.fetchedAtMs < SIX_HOURS_MS) {
      return cached.result;
    }
  }

  const fetcher = options.fetcher ?? fetchJson;
  const textFetcher = options.textFetcher ?? fetchText;
  const currentYear = new Date(nowMs).getUTCFullYear();

  let downloadUrl: string | null = null;
  for (const year of [currentYear, currentYear - 1]) {
    try {
      downloadUrl = await fetchLatestVrsFileUrl(region, year, fetcher);
      if (downloadUrl) break;
    } catch {
      // Try fallback year.
    }
  }

  if (!downloadUrl) {
    if (useCache) {
      const stale = standingsCache.get(region);
      if (stale) return stale.result;
    }
    throw new Error(`Could not locate Valve VRS standings file for region "${region}"`);
  }

  const markdown = await textFetcher(downloadUrl, {
    headers: { 'User-Agent': VRS_USER_AGENT, Accept: 'text/plain, text/markdown' },
  });
  const result = parseValveVrsMarkdown(markdown, region);

  if (useCache) {
    standingsCache.set(region, { fetchedAtMs: nowMs, result });
  }
  return result;
}

export async function fetchValveVrsRosterForTeam(
  teamNameOrId: string,
  options: FetchCs2StandingsOptions = {}
): Promise<string[]> {
  const targetId = canonicalizeCs2TeamId(teamNameOrId);
  const standings = await fetchCs2Standings('global', options);
  const found = standings.rows.find(
    (row) => row.canonicalId === targetId || row.teamName.toLowerCase() === teamNameOrId.trim().toLowerCase()
  );
  return found ? found.roster.slice(0, 5) : [];
}
