import { fetchText, type TextFetcher } from '../http.js';
import { decodeXmlEntities } from '../xml.js';
import type {
  CanonicalMatch,
  CanonicalRoster,
  LeagueProvider,
  MatchStatus,
  TrackedMatchRecord,
} from '../../domain/types.js';
import {
  buildValorantDedupKey,
  canonicalizeValorantTeamId,
  getVlrTeamId,
} from './teamMapper.js';

const VLR_BASE_URL = 'https://www.vlr.gg';
const VLR_USER_AGENT = 'SportReporterBot/2.3 (+https://github.com/JustinBSG/Sport_Reporter)';

export interface VlrProviderOptions {
  fetcher?: TextFetcher;
  minIntervalMs?: number;
  nowProvider?: () => Date;
}

function stripTags(html: string): string {
  return decodeXmlEntities(html.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim());
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function parseEtaToIso(etaText: string, now: Date): string {
  const lower = etaText.toLowerCase();
  if (lower.includes('live')) {
    return now.toISOString();
  }
  const days = /(\d+)\s*d/.exec(lower)?.[1];
  const hours = /(\d+)\s*h/.exec(lower)?.[1];
  const mins = /(\d+)\s*m/.exec(lower)?.[1];
  const offsetMs =
    (days ? Number.parseInt(days, 10) * 86_400_000 : 0) +
    (hours ? Number.parseInt(hours, 10) * 3_600_000 : 0) +
    (mins ? Number.parseInt(mins, 10) * 60_000 : 0);
  if (offsetMs > 0) {
    return new Date(now.getTime() + offsetMs).toISOString();
  }
  return now.toISOString();
}

export function parseVlrMatchListHtml(
  html: string,
  options: { isResultsPage?: boolean; now?: Date } = {}
): CanonicalMatch[] {
  const now = options.now ?? new Date();
  const matches: CanonicalMatch[] = [];
  const itemRegex = /<a\s+href="\/(\d+)\/([^"?#]*)"\s+class="[^"]*\bmatch-item\b[^"]*"[^>]*>([\s\S]*?)<\/a>/gi;

  for (const hit of html.matchAll(itemRegex)) {
    const vlrId = hit[1];
    const body = hit[3] ?? '';
    if (!vlrId) continue;

    const teamNames = [...body.matchAll(/<div class="match-item-vs-team-name"[^>]*>([\s\S]*?)<\/div>/gi)]
      .map((m) => stripTags(m[1] ?? ''))
      .filter(Boolean);
    const homeName = teamNames[0];
    const awayName = teamNames[1];
    if (!homeName || !awayName || homeName.toUpperCase() === 'TBD' || awayName.toUpperCase() === 'TBD') {
      continue;
    }

    const rawScores = [...body.matchAll(/<div class="match-item-vs-team-score[^"]*"[^>]*>([\s\S]*?)<\/div>/gi)]
      .map((m) => stripTags(m[1] ?? ''));
    const statusText = stripTags(/<div class="ml-status"[^>]*>([\s\S]*?)<\/div>/i.exec(body)?.[1] ?? '');
    const etaText = stripTags(/<div class="ml-eta"[^>]*>([\s\S]*?)<\/div>/i.exec(body)?.[1] ?? '');
    const eventName =
      stripTags(/<div class="match-item-event-series[^"]*"[^>]*>([\s\S]*?)<\/div>/i.exec(body)?.[1] ?? '') ||
      'Valorant Esports';

    const statusLower = statusText.toLowerCase();
    const status: MatchStatus =
      options.isResultsPage || statusLower === 'completed' || statusLower === 'final'
        ? 'FINAL'
        : statusLower === 'live'
          ? 'IN_PROGRESS'
          : 'SCHEDULED';

    const homeScore = Number.parseInt(rawScores[0] ?? '', 10);
    const awayScore = Number.parseInt(rawScores[1] ?? '', 10);
    const hasValidScores = Number.isFinite(homeScore) && Number.isFinite(awayScore);

    const homeTeamId = canonicalizeValorantTeamId(homeName);
    const awayTeamId = canonicalizeValorantTeamId(awayName);
    const scheduledStartUtc =
      status === 'FINAL'
        ? new Date(now.getTime() - 2 * 60 * 60 * 1000).toISOString()
        : parseEtaToIso(etaText || statusText, now);

    const winnerTeamId =
      status === 'FINAL' && hasValidScores
        ? homeScore > awayScore
          ? homeTeamId
          : awayScore > homeScore
            ? awayTeamId
            : null
        : null;

    matches.push({
      leagueCode: 'valorant',
      source: 'valorant-vlr',
      externalMatchId: `vlr:${vlrId}`,
      dedupKey: buildValorantDedupKey(homeTeamId, awayTeamId, scheduledStartUtc),
      tournamentName: eventName,
      homeTeamId,
      awayTeamId,
      homeName,
      awayName,
      scheduledStartUtc,
      status,
      result:
        status === 'FINAL' && hasValidScores
          ? {
              homeScore,
              awayScore,
              winnerTeamId,
              winnerName:
                winnerTeamId === homeTeamId
                  ? homeName
                  : winnerTeamId === awayTeamId
                    ? awayName
                    : null,
              isDraw: winnerTeamId === null,
            }
          : undefined,
    });
  }

  return matches;
}

export function parseVlrTeamRosterHtml(html: string): Array<{ name: string; position?: string }> {
  const players: Array<{ name: string; position?: string }> = [];
  const itemMatches = [...html.matchAll(/<div class="team-roster-item(?:\s+([^"]*))?"[^>]*>/gi)];
  for (let i = 0; i < itemMatches.length; i += 1) {
    const match = itemMatches[i];
    if (!match || match.index === undefined) continue;
    const classes = match[1] ?? '';
    const nextStart = itemMatches[i + 1]?.index ?? html.length;
    const chunk = html.slice(match.index, nextStart);
    const aliasMatch = /<div class="team-roster-item-name-alias"[^>]*>([\s\S]*?)<\/div>/i.exec(chunk);
    const name = aliasMatch?.[1] ? stripTags(aliasMatch[1]) : '';
    if (!name) continue;
    const isCoach =
      /\bmod-coach\b/i.test(classes) ||
      /title="Coach"|head coach|assistant coach/i.test(chunk);
    if (isCoach) continue;
    players.push({ name });
    if (players.length >= 6) break;
  }
  return players;
}

export function createVlrProvider(options: VlrProviderOptions = {}): LeagueProvider {
  const fetcher = options.fetcher ?? fetchText;
  const minIntervalMs = Math.max(0, options.minIntervalMs ?? 1500);
  const nowProvider = options.nowProvider ?? (() => new Date());

  let lastRequestMs = 0;
  let queue: Promise<void> = Promise.resolve();

  function fetchPaced(url: string): Promise<string> {
    const run = queue.then(async () => {
      const wait = minIntervalMs - (Date.now() - lastRequestMs);
      if (wait > 0) await sleep(wait);
      lastRequestMs = Date.now();
      return fetcher(url, { headers: { 'User-Agent': VLR_USER_AGENT } });
    });
    queue = run.then(
      () => undefined,
      () => undefined
    );
    return run;
  }

  async function fetchTeamLineup(teamId: string, teamName: string) {
    const vlrId = getVlrTeamId(teamId) ?? getVlrTeamId(teamName);
    if (!vlrId) {
      return { teamId, teamName, players: [] };
    }
    const html = await fetchPaced(`${VLR_BASE_URL}/team/${vlrId}`);
    return { teamId, teamName, players: parseVlrTeamRosterHtml(html) };
  }

  return {
    name: 'valorant-vlr',
    leagueCode: 'valorant',
    expectedRostersOnly: true,

    async fetchSchedule(): Promise<CanonicalMatch[]> {
      const now = nowProvider();
      const upcomingHtml = await fetchPaced(`${VLR_BASE_URL}/matches`);
      const resultsHtml = await fetchPaced(`${VLR_BASE_URL}/matches/results`);
      const combined = [
        ...parseVlrMatchListHtml(upcomingHtml, { isResultsPage: false, now }),
        ...parseVlrMatchListHtml(resultsHtml, { isResultsPage: true, now }),
      ];
      const dedup = new Map<string, CanonicalMatch>();
      for (const match of combined) {
        if (!dedup.has(match.dedupKey)) dedup.set(match.dedupKey, match);
      }
      return Array.from(dedup.values());
    },

    async fetchActiveMatches(matches: TrackedMatchRecord[]): Promise<CanonicalMatch[]> {
      if (matches.length === 0) return [];
      const wanted = new Set(matches.map((m) => m.dedupKey));
      const now = nowProvider();
      const upcomingHtml = await fetchPaced(`${VLR_BASE_URL}/matches`);
      const resultsHtml = await fetchPaced(`${VLR_BASE_URL}/matches/results`);
      const all = [
        ...parseVlrMatchListHtml(upcomingHtml, { isResultsPage: false, now }),
        ...parseVlrMatchListHtml(resultsHtml, { isResultsPage: true, now }),
      ];
      return all.filter((m) => wanted.has(m.dedupKey));
    },

    async fetchPreGameRoster(match: TrackedMatchRecord): Promise<CanonicalRoster> {
      const home = await fetchTeamLineup(match.homeTeamId, match.homeName);
      const away = await fetchTeamLineup(match.awayTeamId, match.awayName);
      const hasAny = home.players.length > 0 || away.players.length > 0;
      return {
        quality: hasAny ? 'expected' : 'unavailable',
        home,
        away,
        note: hasAny
          ? 'Expected active roster from VLR.gg team page.'
          : 'Roster unavailable on VLR.gg.',
      };
    },
  };
}
