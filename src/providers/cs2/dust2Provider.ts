import { fetchText, type TextFetcher } from '../http.js';
import { decodeHtmlEntities } from '../xml.js';
import type {
  CanonicalMatch,
  CanonicalRoster,
  LeagueProvider,
  MatchStatus,
  TrackedMatchRecord,
} from '../../domain/types.js';
import { parseDust2MatchHtml } from './cs2SeriesSummary.js';
import { buildCs2DedupKey, canonicalizeCs2TeamId, classifyCs2Circuit } from './teamMapper.js';

const DUST2_BASE = 'https://www.dust2.us';
const DUST2_USER_AGENT = 'SportReporterBot/2.4 (+https://github.com/JustinBSG/Sport_Reporter)';
const DAY_MS = 24 * 60 * 60 * 1000;
const LIST_HREF_RE = /href="\/matches\/(\d+)\//;
const LIST_TIME_RE = /data-item-entry-time="(\d{10,13})"/;
const LIST_TEAM_NAME_RE = /class="match-team-name[^"]*">([^<]+)</g;
const LIST_EVENT_NAME_RE = /class="match-event-name[^"]*">([^<]+)</;
const LIST_EVENT_ALT_RE = /class="match-event"[\s\S]*?<img[^>]+alt="([^"]+)"/;
const LIST_SCORE_RE = /class="match-team match-result[^"]*">(\d+)</g;
const LIST_LIVE_RE = /\blive\b/i;
const LIST_LIVE_CLASS_RE = /class="match-live/;
const LINEUP_TEAM_NAME_RE = /class="lineup-team-name[^"]*">([^<]+)</;
const LINEUP_PLAYER_RE = /class="lineup-player-nickname[^"]*">([\s\S]*?)<\/div>/g;
const HTML_TAG_RE = /<[^>]+>/g;

export interface Dust2ProviderOptions {
  fetcher?: TextFetcher;
  nowProvider?: () => Date;
  minIntervalMs?: number;
  rosterFallback?: (teamNameOrId: string) => Promise<string[]>;
}

function isTbdTeam(name: string): boolean {
  const norm = name.trim().toUpperCase();
  return !norm || norm === 'TBD' || norm === 'TBA' || norm.startsWith('WINNER OF') || norm.startsWith('LOSER OF');
}

export function parseDust2MatchListHtml(
  html: string,
  mode: 'upcoming' | 'results'
): CanonicalMatch[] {
  const matches: CanonicalMatch[] = [];
  const seenIds = new Set<string>();

  const chunks = html.split('<div class="match text-ellipsis').slice(1);
  for (const chunk of chunks) {
    const endIdx = chunk.indexOf('</div> </div>', chunk.indexOf('match-event'));
    const card = endIdx > 0 ? chunk.slice(0, endIdx + 12) : chunk.slice(0, 3200);
    const classPrefixEnd = card.indexOf('>');
    const cardClasses = classPrefixEnd >= 0 ? card.slice(0, classPrefixEnd) : '';

    const hrefMatch = LIST_HREF_RE.exec(card);
    const numericId = hrefMatch?.[1];
    if (!numericId || seenIds.has(numericId)) continue;

    const timeMatch = LIST_TIME_RE.exec(card);
    const rawTs = timeMatch?.[1] ? Number(timeMatch[1]) : NaN;
    const ms = timeMatch?.[1] && timeMatch[1].length <= 10 ? rawTs * 1000 : rawTs;
    const scheduledStartUtc = Number.isFinite(ms) && ms > 0 ? new Date(ms).toISOString() : '';
    if (!scheduledStartUtc) continue;

    const teamNames: string[] = [];
    for (const m of card.matchAll(LIST_TEAM_NAME_RE)) {
      teamNames.push(decodeHtmlEntities(m[1] ?? ''));
    }
    const homeName = teamNames[0] ?? '';
    const awayName = teamNames[1] ?? '';
    if (isTbdTeam(homeName) || isTbdTeam(awayName)) continue;

    const eventNameMatch = LIST_EVENT_NAME_RE.exec(card) ?? LIST_EVENT_ALT_RE.exec(card);
    const tournamentName = eventNameMatch?.[1] ? decodeHtmlEntities(eventNameMatch[1]) : 'CS2 Esports';

    const resultScores: number[] = [];
    for (const m of card.matchAll(LIST_SCORE_RE)) {
      resultScores.push(Number.parseInt(m[1] ?? '0', 10));
    }
    const hasScores = resultScores.length >= 2;
    const homeScore = hasScores ? resultScores[0]! : 0;
    const awayScore = hasScores ? resultScores[1]! : 0;

    const isLive =
      mode === 'upcoming' &&
      (LIST_LIVE_RE.test(cardClasses) || LIST_LIVE_CLASS_RE.test(card));
    const status: MatchStatus =
      mode === 'results' || hasScores ? 'FINAL' : isLive ? 'IN_PROGRESS' : 'SCHEDULED';

    const homeTeamId = canonicalizeCs2TeamId(homeName);
    const awayTeamId = canonicalizeCs2TeamId(awayName);
    const dedupKey = buildCs2DedupKey(homeTeamId, awayTeamId, scheduledStartUtc);

    const team1Won = cardClasses.includes('team-1-won');
    const team2Won = cardClasses.includes('team-2-won');

    let result: CanonicalMatch['result'];
    if (status === 'FINAL' && hasScores) {
      const winnerTeamId = team1Won || homeScore > awayScore
        ? homeTeamId
        : team2Won || awayScore > homeScore
          ? awayTeamId
          : null;
      const winnerName =
        winnerTeamId === homeTeamId ? homeName : winnerTeamId === awayTeamId ? awayName : null;
      result = {
        homeScore,
        awayScore,
        winnerTeamId,
        winnerName,
        isDraw: winnerTeamId === null,
      };
    }

    seenIds.add(numericId);
    matches.push({
      leagueCode: 'cs2',
      source: 'cs2-dust2',
      competitionSlug: classifyCs2Circuit(tournamentName),
      externalMatchId: `dust2:${numericId}`,
      dedupKey,
      tournamentName,
      homeTeamId,
      awayTeamId,
      homeName,
      awayName,
      scheduledStartUtc,
      status,
      result,
    });
  }

  return matches;
}

export function parseDust2LineupHtml(
  html: string,
  homeTeamId: string,
  homeName: string,
  awayTeamId: string,
  awayName: string
): CanonicalRoster {
  const start = html.indexOf('lineup-lineups-container');
  const section = start >= 0 ? html.slice(start, start + 18_000) : '';
  const blocks = section.split('class="standard-box lineup-container').slice(1, 3);

  const parsed = blocks.map((block) => {
    const tName = LINEUP_TEAM_NAME_RE.exec(block)?.[1];
    const players: Array<{ name: string }> = [];
    for (const m of block.matchAll(LINEUP_PLAYER_RE)) {
      const name = decodeHtmlEntities((m[1] ?? '').replace(HTML_TAG_RE, ''));
      if (!name) continue;
      players.push({ name });
      if (players.length >= 5) break;
    }
    return { teamName: tName ? decodeHtmlEntities(tName) : '', players };
  });

  const homePlayers = parsed[0]?.players ?? [];
  const awayPlayers = parsed[1]?.players ?? [];
  if (homePlayers.length === 0 && awayPlayers.length === 0) {
    return {
      quality: 'unavailable',
      home: { teamId: homeTeamId, teamName: homeName, players: [] },
      away: { teamId: awayTeamId, teamName: awayName, players: [] },
      note: 'No published lineup found on Dust2.us match page.',
    };
  }

  const confirmed = homePlayers.length >= 5 && awayPlayers.length >= 5;
  return {
    quality: confirmed ? 'confirmed' : 'expected',
    home: { teamId: homeTeamId, teamName: homeName, players: homePlayers },
    away: { teamId: awayTeamId, teamName: awayName, players: awayPlayers },
    note: confirmed
      ? 'Confirmed match lineup from Dust2.us (HLTV).'
      : 'Expected lineup from Dust2.us (HLTV).',
  };
}

export function createDust2Provider(options: Dust2ProviderOptions = {}): LeagueProvider {
  const fetcher = options.fetcher ?? fetchText;
  const nowProvider = options.nowProvider ?? (() => new Date());
  const minIntervalMs = options.minIntervalMs ?? 0;
  let lastFetchMs = 0;

  async function politeFetch(url: string): Promise<string> {
    if (minIntervalMs > 0) {
      const waitMs = minIntervalMs - (Date.now() - lastFetchMs);
      if (waitMs > 0) {
        await new Promise((resolve) => setTimeout(resolve, waitMs));
      }
      lastFetchMs = Date.now();
    }
    return fetcher(url, {
      headers: {
        'User-Agent': DUST2_USER_AGENT,
        Accept: 'text/html,application/xhtml+xml',
      },
    });
  }

  return {
    name: 'cs2-dust2',
    leagueCode: 'cs2',
    expectedRostersOnly: true,

    async fetchSchedule(daysAhead: number): Promise<CanonicalMatch[]> {
      const [upcomingHtml, resultsHtml] = await Promise.all([
        politeFetch(`${DUST2_BASE}/matches?filter=all`),
        politeFetch(`${DUST2_BASE}/results?filter=all`),
      ]);
      const upcoming = parseDust2MatchListHtml(upcomingHtml, 'upcoming');
      const results = parseDust2MatchListHtml(resultsHtml, 'results');

      const nowMs = nowProvider().getTime();
      const minMs = nowMs - DAY_MS;
      const maxMs = nowMs + Math.max(1, daysAhead) * DAY_MS;

      const byDedup = new Map<string, CanonicalMatch>();
      for (const m of [...results, ...upcoming]) {
        const ms = Date.parse(m.scheduledStartUtc);
        if (!Number.isNaN(ms) && ms >= minMs && ms <= maxMs) {
          byDedup.set(m.dedupKey, m);
        }
      }
      return Array.from(byDedup.values()).sort(
        (a, b) => Date.parse(a.scheduledStartUtc) - Date.parse(b.scheduledStartUtc)
      );
    },

    async fetchActiveMatches(matches: TrackedMatchRecord[]): Promise<CanonicalMatch[]> {
      if (matches.length === 0) return [];
      const [upcomingHtml, resultsHtml] = await Promise.all([
        politeFetch(`${DUST2_BASE}/matches?filter=all`),
        politeFetch(`${DUST2_BASE}/results?filter=all`),
      ]);

      const byDedup = new Map<string, CanonicalMatch>();
      for (const m of [
        ...parseDust2MatchListHtml(upcomingHtml, 'upcoming'),
        ...parseDust2MatchListHtml(resultsHtml, 'results'),
      ]) {
        byDedup.set(m.dedupKey, m);
      }

      const resolved: CanonicalMatch[] = [];
      for (const tracked of matches) {
        const listed = byDedup.get(tracked.dedupKey);
        if (listed) {
          resolved.push(listed);
          continue;
        }
        const numericId = tracked.externalMatchId.startsWith('dust2:')
          ? tracked.externalMatchId.slice(6)
          : tracked.externalMatchId;
        if (/^\d+$/.test(numericId)) {
          try {
            const pageHtml = await politeFetch(`${DUST2_BASE}/matches/${numericId}/match`);
            const summary = parseDust2MatchHtml(pageHtml, tracked.externalMatchId, {
              teamAId: tracked.homeTeamId,
              teamBId: tracked.awayTeamId,
              teamAName: tracked.homeName,
              teamBName: tracked.awayName,
              tournamentName: tracked.tournamentName,
              scheduledStartUtc: tracked.scheduledStartUtc,
            });
            const status: MatchStatus = summary.completed
              ? 'FINAL'
              : summary.maps.length > 0
                ? 'IN_PROGRESS'
                : 'SCHEDULED';
            resolved.push({
              leagueCode: 'cs2',
              source: 'cs2-dust2',
              competitionSlug: classifyCs2Circuit(summary.tournamentName),
              externalMatchId: tracked.externalMatchId,
              dedupKey: tracked.dedupKey,
              tournamentName: summary.tournamentName,
              homeTeamId: tracked.homeTeamId,
              awayTeamId: tracked.awayTeamId,
              homeName: tracked.homeName,
              awayName: tracked.awayName,
              scheduledStartUtc: summary.scheduledStartUtc,
              status,
              result:
                status === 'FINAL'
                  ? {
                      homeScore: summary.teamA.mapWins,
                      awayScore: summary.teamB.mapWins,
                      winnerTeamId: summary.teamA.winner
                        ? tracked.homeTeamId
                        : summary.teamB.winner
                          ? tracked.awayTeamId
                          : null,
                      winnerName: summary.teamA.winner
                        ? tracked.homeName
                        : summary.teamB.winner
                          ? tracked.awayName
                          : null,
                      isDraw: !summary.teamA.winner && !summary.teamB.winner,
                    }
                  : undefined,
            });
          } catch {
            // Skip unreachable individual match page; next poll will retry.
          }
        }
      }
      return resolved;
    },

    async fetchPreGameRoster(match: TrackedMatchRecord): Promise<CanonicalRoster> {
      const numericId = match.externalMatchId.startsWith('dust2:')
        ? match.externalMatchId.slice(6)
        : match.externalMatchId;
      if (/^\d+$/.test(numericId)) {
        try {
          const html = await politeFetch(`${DUST2_BASE}/matches/${numericId}/match`);
          const roster = parseDust2LineupHtml(
            html,
            match.homeTeamId,
            match.homeName,
            match.awayTeamId,
            match.awayName
          );
          if (roster.quality !== 'unavailable') {
            return roster;
          }
        } catch {
          // Fall through to VRS roster fallback.
        }
      }

      if (options.rosterFallback) {
        const [homeNames, awayNames] = await Promise.all([
          options.rosterFallback(match.homeName).catch(() => []),
          options.rosterFallback(match.awayName).catch(() => []),
        ]);
        if (homeNames.length > 0 || awayNames.length > 0) {
          return {
            quality: 'expected',
            home: {
              teamId: match.homeTeamId,
              teamName: match.homeName,
              players: homeNames.slice(0, 5).map((name) => ({ name })),
            },
            away: {
              teamId: match.awayTeamId,
              teamName: match.awayName,
              players: awayNames.slice(0, 5).map((name) => ({ name })),
            },
            note: 'Expected active 5-player roster from Valve Regional Standings (VRS).',
          };
        }
      }

      return {
        quality: 'unavailable',
        home: { teamId: match.homeTeamId, teamName: match.homeName, players: [] },
        away: { teamId: match.awayTeamId, teamName: match.awayName, players: [] },
        note: 'Pre-game roster unavailable from Dust2.us.',
      };
    },
  };
}
