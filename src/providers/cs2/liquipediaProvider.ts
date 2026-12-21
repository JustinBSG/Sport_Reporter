import { fetchJson, type JsonFetcher } from '../http.js';
import type {
  CanonicalMatch,
  CanonicalRoster,
  LeagueProvider,
  MatchStatus,
  TrackedMatchRecord,
} from '../../domain/types.js';
import { buildCs2DedupKey, canonicalizeCs2TeamId, classifyCs2Circuit } from './teamMapper.js';

const LIQUIPEDIA_MATCHES_URL =
  'https://liquipedia.net/counterstrike/api.php?action=parse&page=Liquipedia:Matches&prop=text&format=json';
const LIQUIPEDIA_USER_AGENT = 'SportReporterBot/2.4 (+https://github.com/JustinBSG/Sport_Reporter)';
const DAY_MS = 24 * 60 * 60 * 1000;

export interface LiquipediaCs2ProviderOptions {
  fetcher?: JsonFetcher;
  nowProvider?: () => Date;
  minIntervalMs?: number;
}

function decodeHtml(raw: string): string {
  return raw
    .replaceAll('&amp;', '&')
    .replaceAll('&quot;', '"')
    .replaceAll('&#39;', "'")
    .replaceAll('&apos;', "'")
    .replaceAll('&#95;', '_')
    .replaceAll('&lt;', '<')
    .replaceAll('&gt;', '>')
    .replaceAll('&nbsp;', ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

function isTbdTeam(name: string): boolean {
  const norm = name.trim().toUpperCase();
  return !norm || norm === 'TBD' || norm === 'TBA' || norm.startsWith('WINNER OF') || norm.startsWith('LOSER OF');
}

function parseSectionCards(sectionHtml: string, isRecent: boolean): CanonicalMatch[] {
  const results: CanonicalMatch[] = [];
  const cards = sectionHtml.split('<div class="match-ticker-card"').slice(1);

  for (const card of cards) {
    const tsMatch = /data-match-timestamp="(\d{9,13})"/.exec(card);
    if (!tsMatch?.[1]) continue;
    const rawTs = Number(tsMatch[1]);
    const ms = tsMatch[1].length <= 10 ? rawTs * 1000 : rawTs;
    if (!Number.isFinite(ms) || ms <= 0) continue;
    const scheduledStartUtc = new Date(ms).toISOString();

    const headerInfoMatch =
      /match-ticker-card(?:__|&#95;&#95;)header-info">([^<]+)</.exec(card);
    const headerInfo = headerInfoMatch?.[1] ? decodeHtml(headerInfoMatch[1]) : '';

    const oppBlocks = card
      .split(/<div class="match-ticker-card(?:__|&#95;&#95;)opponent(?=["\s])/)
      .slice(1, 3);
    if (oppBlocks.length < 2) continue;

    const opponents = oppBlocks.map((block) => {
      const winner = /^[^">]*\bwinner\b/.test(block);
      const nameMatch =
        /class="team-name">([^<]+)</.exec(block) ??
        /class="team-bracketname">([^<]+)</.exec(block) ??
        /class="team-shortname">([^<]+)</.exec(block);
      const scoreMatch =
        /match-ticker-card(?:__|&#95;&#95;)opponent-score">(\d+)</.exec(block);
      return {
        name: nameMatch?.[1] ? decodeHtml(nameMatch[1]) : '',
        score: scoreMatch?.[1] ? Number.parseInt(scoreMatch[1], 10) : null,
        winner,
      };
    });

    const home = opponents[0]!;
    const away = opponents[1]!;
    if (isTbdTeam(home.name) || isTbdTeam(away.name)) continue;

    const tourneyMatch =
      /class="match-ticker-card-tournament-name"[^>]*>([^<]+)</.exec(card) ??
      /league-icon-small-image">[\s\S]*?title="([^"]+)"/.exec(card);
    const rawTourney = tourneyMatch?.[1]
      ? decodeHtml(tourneyMatch[1]).replace(/#.*$/, '').replaceAll('/', ' ').trim()
      : 'CS2 Esports';
    const tournamentName = headerInfo ? `${rawTourney} (${headerInfo})` : rawTourney;

    const homeTeamId = canonicalizeCs2TeamId(home.name);
    const awayTeamId = canonicalizeCs2TeamId(away.name);
    const dedupKey = buildCs2DedupKey(homeTeamId, awayTeamId, scheduledStartUtc);

    const hasScores = home.score !== null && away.score !== null;
    const isFinished = isRecent || /data-finished="finished"/.test(card) || home.winner || away.winner;
    const status: MatchStatus = isFinished
      ? 'FINAL'
      : hasScores && ((home.score ?? 0) > 0 || (away.score ?? 0) > 0)
        ? 'IN_PROGRESS'
        : 'SCHEDULED';

    let result: CanonicalMatch['result'];
    if (status === 'FINAL' && hasScores) {
      const winnerTeamId = home.winner || (home.score ?? 0) > (away.score ?? 0)
        ? homeTeamId
        : away.winner || (away.score ?? 0) > (home.score ?? 0)
          ? awayTeamId
          : null;
      const winnerName =
        winnerTeamId === homeTeamId ? home.name : winnerTeamId === awayTeamId ? away.name : null;
      result = {
        homeScore: home.score ?? 0,
        awayScore: away.score ?? 0,
        winnerTeamId,
        winnerName,
        isDraw: winnerTeamId === null,
      };
    }

    results.push({
      leagueCode: 'cs2',
      source: 'cs2-liquipedia',
      competitionSlug: classifyCs2Circuit(tournamentName),
      externalMatchId: `lp:${dedupKey}`,
      dedupKey,
      tournamentName,
      homeTeamId,
      awayTeamId,
      homeName: home.name,
      awayName: away.name,
      scheduledStartUtc,
      status,
      result,
    });
  }

  return results;
}

export function parseLiquipediaMatchesHtml(html: string): CanonicalMatch[] {
  const recentMarker = html.indexOf('data-match-ticker-type="recent"');
  const upcomingChunk = recentMarker >= 0 ? html.slice(0, recentMarker) : html;
  const recentChunk = recentMarker >= 0 ? html.slice(recentMarker) : '';

  const byDedup = new Map<string, CanonicalMatch>();
  for (const m of [
    ...parseSectionCards(recentChunk, true),
    ...parseSectionCards(upcomingChunk, false),
  ]) {
    const existing = byDedup.get(m.dedupKey);
    if (!existing || m.status === 'FINAL') {
      byDedup.set(m.dedupKey, m);
    }
  }
  return Array.from(byDedup.values()).sort(
    (a, b) => Date.parse(a.scheduledStartUtc) - Date.parse(b.scheduledStartUtc)
  );
}

export function createLiquipediaCs2Provider(
  options: LiquipediaCs2ProviderOptions = {}
): LeagueProvider {
  const fetcher = options.fetcher ?? fetchJson;
  const nowProvider = options.nowProvider ?? (() => new Date());
  const minIntervalMs = options.minIntervalMs ?? 2000;
  let lastRequestMs = 0;
  let queue: Promise<void> = Promise.resolve();

  function fetchMatchesPage(): Promise<CanonicalMatch[]> {
    const task = queue.then(async () => {
      const waitMs = minIntervalMs - (Date.now() - lastRequestMs);
      if (waitMs > 0) {
        await new Promise((resolve) => setTimeout(resolve, waitMs));
      }
      lastRequestMs = Date.now();
      const json = (await fetcher(LIQUIPEDIA_MATCHES_URL, {
        headers: {
          'User-Agent': LIQUIPEDIA_USER_AGENT,
          'Accept-Encoding': 'gzip',
        },
      })) as { parse?: { text?: { '*'?: string } } };
      const html = json.parse?.text?.['*'] ?? '';
      return parseLiquipediaMatchesHtml(html);
    });
    queue = task.then(
      () => undefined,
      () => undefined
    );
    return task;
  }

  return {
    name: 'cs2-liquipedia',
    leagueCode: 'cs2',
    expectedRostersOnly: true,

    async fetchSchedule(daysAhead: number): Promise<CanonicalMatch[]> {
      const all = await fetchMatchesPage();
      const nowMs = nowProvider().getTime();
      const minMs = nowMs - DAY_MS;
      const maxMs = nowMs + Math.max(1, daysAhead) * DAY_MS;
      return all.filter((m) => {
        const ms = Date.parse(m.scheduledStartUtc);
        return !Number.isNaN(ms) && ms >= minMs && ms <= maxMs;
      });
    },

    async fetchActiveMatches(matches: TrackedMatchRecord[]): Promise<CanonicalMatch[]> {
      if (matches.length === 0) return [];
      const wanted = new Set(matches.map((m) => m.dedupKey));
      const all = await fetchMatchesPage();
      return all.filter((m) => wanted.has(m.dedupKey));
    },

    async fetchPreGameRoster(match: TrackedMatchRecord): Promise<CanonicalRoster> {
      return {
        quality: 'unavailable',
        home: { teamId: match.homeTeamId, teamName: match.homeName, players: [] },
        away: { teamId: match.awayTeamId, teamName: match.awayName, players: [] },
        note: 'Liquipedia ticker does not expose pre-game lineups.',
      };
    },
  };
}
