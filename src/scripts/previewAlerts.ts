import 'dotenv/config';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { REST, Routes, type EmbedBuilder } from 'discord.js';
import { loadEnv } from '../config/env.js';
import {
  renderEplMatchOverviewPngAsync,
  renderEplMatchStatsPngAsync,
} from '../core/eplCharts.js';
import {
  buildEplNewsDigestEmbeds,
  buildEplTransferWatchEmbeds,
  type EplNewsDigestTeamSection,
} from '../core/eplNewsDigest.js';
import { formatEplMatchStatsEmbed } from '../core/eplMatchFormatter.js';
import {
  buildValorantNewsDigestEmbeds,
  buildValorantRosterWatchEmbeds,
  type ValorantNewsDigestTeamSection,
} from '../core/valorantNewsDigest.js';
import {
  fetchValorantGoogleNewsRss,
  isConfirmedValorantRosterMove,
} from '../providers/valorant/newsProvider.js';
import { formatValorantLivingCardEmbed } from '../core/spoilerFormatter.js';
import { buildValorantRevealActionRow } from '../discord/interactions/valorantReveal.js';
import {
  renderValorantMapDataChartPngAsync,
  renderValorantMapStatsChartPngAsync,
  renderValorantSeriesMvpCardPngAsync,
} from '../core/valorantCharts.js';
import { formatValorantSeriesStatsEmbed } from '../core/valorantSeriesFormatter.js';
import { loadValorantChartAssets } from '../providers/valorant/valorantAssets.js';
import { fetchValorantSeriesSummary } from '../providers/valorant/valorantSeriesSummary.js';
import {
  renderCs2MapDataChartPngAsync,
  renderCs2SeriesMvpCardPngAsync,
} from '../core/cs2Charts.js';
import { formatCs2SeriesStatsEmbed } from '../core/cs2SeriesFormatter.js';
import { loadCs2ChartAssets } from '../providers/cs2/cs2Assets.js';
import { fetchCs2SeriesSummary } from '../providers/cs2/cs2SeriesSummary.js';
import { formatCs2LivingCardEmbed } from '../core/spoilerFormatter.js';
import { buildCs2RevealActionRow } from '../discord/interactions/cs2Reveal.js';
import {
  buildCs2NewsDigestEmbeds,
  buildCs2RosterWatchEmbeds,
  type Cs2NewsDigestTeamSection,
} from '../core/cs2NewsDigest.js';
import {
  fetchCs2GoogleNewsRss,
  fetchCs2HltvRss,
  filterCs2NewsForTeam,
  isConfirmedCs2RosterMove,
} from '../providers/cs2/newsProvider.js';
import { formatLolSeriesStatsEmbed } from '../core/lolSeriesFormatter.js';
import { renderLolGameDataChartPngAsync, renderLolSeriesMvpCardPngAsync } from '../core/lolCharts.js';
import {
  buildLolNewsDigestEmbed,
  type LolNewsDigestTeamSection,
} from '../core/lolNewsDigest.js';
import { formatNbaBoxScoreEmbed } from '../core/nbaBoxScoreFormatter.js';
import {
  buildNbaNewsDigestEmbed,
  buildNbaTradeWatchEmbeds,
  type NbaNewsDigestTeamSection,
} from '../core/nbaNewsDigest.js';
import { getNewsReportWindow } from '../core/newsBatch.js';
import {
  buildNewsFingerprintKeys,
  isWithinReportWindow,
  NBA_TRANSACTION_WINDOW_HOURS,
} from '../core/newsDedup.js';
import {
  renderNbaComparisonChartPngAsync,
  renderNbaLeadChartPngAsync,
  renderNbaShotChartPngAsync,
} from '../core/nbaCharts.js';
import {
  assertNoSpoilerLeak,
  formatEplLivingCardEmbed,
  formatFinalResultEmbed,
  formatLolLivingCardEmbed,
  formatNbaLivingCardEmbed,
  formatPreGameEmbed,
} from '../core/spoilerFormatter.js';
import { initDatabase } from '../db/database.js';
import { SettingsRepository } from '../db/repositories.js';
import { buildEplRevealActionRow } from '../discord/interactions/eplReveal.js';
import { buildLolRevealActionRow } from '../discord/interactions/lolReveal.js';
import { buildNbaRevealActionRow } from '../discord/interactions/nbaReveal.js';
import type {
  CanonicalMatch,
  CanonicalRoster,
  LeagueCode,
  LeagueProvider,
  TrackedMatchRecord,
} from '../domain/types.js';
import {
  addUtcDays,
  createEspnEplProvider,
  createEspnNbaProvider,
  fetchEspnScoreboardByDate,
  formatEspnDate,
} from '../providers/espn/espnProvider.js';
import { fetchEplMatchSummary } from '../providers/espn/eplSummary.js';
import {
  fetchEplConfirmedTransfers,
  fetchEplGoogleNewsRss,
  fetchEplTeamNews,
} from '../providers/epl/newsProvider.js';
import { fetchNbaGameSummary } from '../providers/espn/nbaSummary.js';
import { loadLolChartAssets } from '../providers/lol/lolAssets.js';
import { fetchLolSeriesSummary } from '../providers/lol/lolSeriesSummary.js';
import { fetchLolGoogleNewsRss } from '../providers/lol/newsProvider.js';
import {
  fetchNbaRefereeRss,
  fetchNbaShamsBreakingNews,
  fetchNbaTeamNews,
  fetchNbaTransactions,
} from '../providers/nba/newsProvider.js';
import { fetchJson, fetchText, type JsonFetcher, type TextFetcher } from '../providers/http.js';
import {
  createLolLeaguepediaProvider,
  fetchLeaguepediaTournamentMatches,
} from '../providers/lol/leaguepediaProvider.js';
import { createLolRiotProvider, fetchRiotLeagueMatches } from '../providers/lol/riotProvider.js';

export type PreviewTarget =
  | 'nba'
  | 'nba-graphs'
  | 'nba-living'
  | 'nba-news'
  | 'nba-trades'
  | 'epl'
  | 'epl-graphs'
  | 'epl-living'
  | 'epl-news'
  | 'epl-transfers'
  | 'lol'
  | 'lol-graphs'
  | 'lol-living'
  | 'lol-news'
  | 'worlds'
  | 'ewc'
  | 'valorant'
  | 'valorant-graphs'
  | 'valorant-living'
  | 'valorant-news'
  | 'valorant-roster'
  | 'cs2'
  | 'cs2-graphs'
  | 'cs2-living'
  | 'cs2-news'
  | 'cs2-roster';

export interface BuildSampleEmbedsOptions {
  apiKey?: string;
  botUser?: string;
  botPass?: string;
  eventId?: string;
  nowProvider?: () => Date;
  riotFetcher?: JsonFetcher;
  leaguepediaFetcher?: JsonFetcher;
  espnFetcher?: JsonFetcher;
  rssFetcher?: TextFetcher;
  minIntervalMs?: number;
}

function isPreviewTarget(value: string | undefined): value is PreviewTarget {
  return (
    value === 'nba' ||
    value === 'nba-graphs' ||
    value === 'nba-living' ||
    value === 'nba-news' ||
    value === 'nba-trades' ||
    value === 'epl' ||
    value === 'epl-graphs' ||
    value === 'epl-living' ||
    value === 'epl-news' ||
    value === 'epl-transfers' ||
    value === 'lol' ||
    value === 'lol-graphs' ||
    value === 'lol-living' ||
    value === 'lol-news' ||
    value === 'worlds' ||
    value === 'ewc' ||
    value === 'valorant' ||
    value === 'valorant-graphs' ||
    value === 'valorant-living' ||
    value === 'valorant-news' ||
    value === 'valorant-roster' ||
    value === 'cs2' ||
    value === 'cs2-graphs' ||
    value === 'cs2-living' ||
    value === 'cs2-news' ||
    value === 'cs2-roster'
  );
}

export function parsePreviewArgs(argv: string[]): {
  target: PreviewTarget;
  league: LeagueCode;
  dryRun: boolean;
  eventId?: string;
} {
  const leagueIdx = argv.indexOf('--league');
  const positional = argv.find((arg) => isPreviewTarget(arg));
  const rawTarget = leagueIdx >= 0 ? argv[leagueIdx + 1] : (positional ?? 'nba');
  const target: PreviewTarget = isPreviewTarget(rawTarget) ? rawTarget : 'nba';
  const league: LeagueCode =
    target === 'cs2' ||
    target === 'cs2-graphs' ||
    target === 'cs2-living' ||
    target === 'cs2-news' ||
    target === 'cs2-roster'
      ? 'cs2'
      : target === 'valorant' ||
    target === 'valorant-graphs' ||
    target === 'valorant-living' ||
    target === 'valorant-news' ||
    target === 'valorant-roster'
      ? 'valorant'
      : target === 'worlds' ||
          target === 'ewc' ||
          target === 'lol-graphs' ||
          target === 'lol-living' ||
          target === 'lol-news'
        ? 'lol'
        : target === 'nba-graphs' ||
            target === 'nba-living' ||
            target === 'nba-news' ||
            target === 'nba-trades'
          ? 'nba'
          : target === 'epl-graphs' ||
              target === 'epl-living' ||
              target === 'epl-news' ||
              target === 'epl-transfers'
            ? 'epl'
            : target;
  const dryRun = argv.includes('--dry-run') || argv.includes('dry-run');
  const eventId = argv.find((arg) => /^\d{6,}$/.test(arg));
  return eventId ? { target, league, dryRun, eventId } : { target, league, dryRun };
}

function toTrackedMatch(match: CanonicalMatch): TrackedMatchRecord {
  return {
    id: 1,
    leagueCode: match.leagueCode,
    source: match.source,
    externalMatchId: match.externalMatchId,
    dedupKey: match.dedupKey,
    tournamentName: match.tournamentName,
    homeTeamId: match.homeTeamId,
    awayTeamId: match.awayTeamId,
    homeName: match.homeName,
    awayName: match.awayName,
    scheduledStartUtc: match.scheduledStartUtc,
    status: 'SCHEDULED',
    finalConfirmCount: 0,
    lastPayloadJson: '{}',
    updatedAt: new Date().toISOString(),
  };
}

async function fetchBestLolRoster(
  match: CanonicalMatch,
  leaguepediaProvider: LeagueProvider,
  riotProvider: LeagueProvider
): Promise<CanonicalRoster> {
  const tracked = toTrackedMatch(match);
  const lpRoster = await leaguepediaProvider.fetchPreGameRoster(tracked);
  if (lpRoster.quality !== 'unavailable') {
    return lpRoster;
  }
  return riotProvider.fetchPreGameRoster(tracked);
}

async function buildWorldsPreview(options: BuildSampleEmbedsOptions) {
  const nowProvider = options.nowProvider ?? (() => new Date());
  const allMatches = await fetchRiotLeagueMatches('worlds', {
    apiKey: options.apiKey,
    fetcher: options.riotFetcher,
    nowProvider,
  });

  const finalMatches = allMatches.filter((m) => m.status === 'FINAL' && m.result);
  const blgVsT1Semi = finalMatches
    .filter(
      (m) =>
        m.tournamentName.toLowerCase().includes('semifinal') &&
        ((m.homeTeamId === 'blg' && m.awayTeamId === 't1') ||
          (m.homeTeamId === 't1' && m.awayTeamId === 'blg'))
    )
    .at(-1);

  const match =
    blgVsT1Semi ??
    finalMatches.filter((m) => m.tournamentName.toLowerCase().includes('semifinal')).at(-1) ??
    finalMatches.at(-1);

  if (!match || !match.result) {
    throw new Error('No completed Worlds match found from live Riot API.');
  }

  const leaguepediaProvider = createLolLeaguepediaProvider({
    botUser: options.botUser,
    botPass: options.botPass,
    minIntervalMs: options.minIntervalMs ?? 1500,
    fetcher: options.leaguepediaFetcher,
    nowProvider,
  });
  const riotProvider = createLolRiotProvider({
    apiKey: options.apiKey,
    fetcher: options.riotFetcher,
    nowProvider,
  });

  const roster = await fetchBestLolRoster(match, leaguepediaProvider, riotProvider);
  const preGameEmbed = formatPreGameEmbed(match, roster);
  const finalEmbed = formatFinalResultEmbed(match, match.result);
  assertNoSpoilerLeak(finalEmbed);
  return { preGameEmbed, finalEmbed };
}

async function buildLolLckPreview(options: BuildSampleEmbedsOptions) {
  const nowProvider = options.nowProvider ?? (() => new Date());
  const allMatches = await fetchRiotLeagueMatches('lck', {
    apiKey: options.apiKey,
    fetcher: options.riotFetcher,
    nowProvider,
  });

  const finished = allMatches.filter((m) => m.status === 'FINAL' && m.result).at(-1);
  if (!finished || !finished.result) {
    throw new Error('No completed LCK match found from live Riot API.');
  }
  const scheduled = allMatches.find((m) => m.status === 'SCHEDULED') ?? finished;

  const leaguepediaProvider = createLolLeaguepediaProvider({
    botUser: options.botUser,
    botPass: options.botPass,
    minIntervalMs: options.minIntervalMs ?? 1500,
    fetcher: options.leaguepediaFetcher,
    nowProvider,
  });
  const riotProvider = createLolRiotProvider({
    apiKey: options.apiKey,
    fetcher: options.riotFetcher,
    nowProvider,
  });

  const roster = await fetchBestLolRoster(scheduled, leaguepediaProvider, riotProvider);
  const preGameEmbed = formatPreGameEmbed(scheduled, roster);
  const finalEmbed = formatFinalResultEmbed(finished, finished.result);
  assertNoSpoilerLeak(finalEmbed);
  return { preGameEmbed, finalEmbed };
}

async function buildEwcPreview(options: BuildSampleEmbedsOptions) {
  const nowProvider = options.nowProvider ?? (() => new Date());
  const lpOptions = {
    botUser: options.botUser,
    botPass: options.botPass,
    minIntervalMs: options.minIntervalMs ?? 1500,
    fetcher: options.leaguepediaFetcher,
    nowProvider,
  };

  const allMatches = await fetchLeaguepediaTournamentMatches('Esports World Cup', lpOptions);
  const finished = allMatches.filter((m) => m.status === 'FINAL' && m.result).at(-1);
  if (!finished || !finished.result) {
    throw new Error('No completed Esports World Cup match found from live Leaguepedia API.');
  }
  const scheduled = allMatches.find((m) => m.status === 'SCHEDULED') ?? finished;

  const leaguepediaProvider = createLolLeaguepediaProvider(lpOptions);
  const riotProvider = createLolRiotProvider({
    apiKey: options.apiKey,
    fetcher: options.riotFetcher,
    nowProvider,
  });

  const roster = await fetchBestLolRoster(scheduled, leaguepediaProvider, riotProvider);
  const preGameEmbed = formatPreGameEmbed(scheduled, roster);
  const finalEmbed = formatFinalResultEmbed(finished, finished.result);
  assertNoSpoilerLeak(finalEmbed);
  return { preGameEmbed, finalEmbed };
}

async function buildEspnPreview(
  leagueCode: 'nba' | 'epl',
  options: BuildSampleEmbedsOptions
) {
  const fetcher = options.espnFetcher ?? fetchJson;
  const nowProvider = options.nowProvider ?? (() => new Date());
  const base = nowProvider();
  const provider =
    leagueCode === 'nba'
      ? createEspnNbaProvider(fetcher, nowProvider)
      : createEspnEplProvider(fetcher, nowProvider);

  const dayCache = new Map<string, CanonicalMatch[]>();
  const getDayMatches = async (offset: number): Promise<CanonicalMatch[]> => {
    const dateKey = formatEspnDate(addUtcDays(base, offset));
    const cached = dayCache.get(dateKey);
    if (cached) {
      return cached;
    }
    const fetched = await fetchEspnScoreboardByDate(leagueCode, dateKey, fetcher);
    dayCache.set(dateKey, fetched);
    return fetched;
  };

  let finished: CanonicalMatch | undefined;
  for (let offset = 0; offset >= -7; offset -= 1) {
    const dayMatches = await getDayMatches(offset);
    const finals = dayMatches.filter((m) => m.status === 'FINAL' && m.result);
    if (finals.length > 0) {
      finished = finals[0];
      break;
    }
  }

  if (!finished || !finished.result) {
    throw new Error(`No recent completed ${leagueCode.toUpperCase()} match found from live ESPN API.`);
  }

  let scheduled: CanonicalMatch | undefined;
  for (let offset = 0; offset <= 3; offset += 1) {
    const dayMatches = await getDayMatches(offset);
    const upcoming = dayMatches.find((m) => m.status === 'SCHEDULED');
    if (upcoming) {
      scheduled = upcoming;
      break;
    }
  }

  let preGameMatch = scheduled ?? finished;
  let roster = await provider.fetchPreGameRoster(toTrackedMatch(preGameMatch));
  if (roster.quality === 'unavailable' && scheduled) {
    preGameMatch = finished;
    roster = await provider.fetchPreGameRoster(toTrackedMatch(finished));
  }

  const preGameEmbed = formatPreGameEmbed(preGameMatch, roster);
  const finalEmbed = formatFinalResultEmbed(finished, finished.result);
  assertNoSpoilerLeak(finalEmbed);
  return { preGameEmbed, finalEmbed };
}

export interface PreviewFileAttachment {
  name: string;
  data: Buffer;
  contentType: string;
}

export async function buildLolLivingPreview(options: BuildSampleEmbedsOptions = {}) {
  const matchId = options.eventId ?? '115660540726095121';
  const series = await fetchLolSeriesSummary({
    matchId,
    teamAId: 'blg',
    teamBId: 't1',
    fetcher: options.riotFetcher,
    riotApiKey: options.apiKey,
    leaguepediaPacingMs: options.minIntervalMs ?? 1550,
  });
  const matchInfo = {
    tournamentName: series.tournamentName,
    homeName: series.teamA.name,
    awayName: series.teamB.name,
    scheduledStartUtc: series.dateUtc,
  };
  const stageLabel = series.completed
    ? 'Final'
    : `Game ${Math.max(1, series.games.length)} Complete`;
  const livingEmbed = formatLolLivingCardEmbed(matchInfo, series, stageLabel);
  assertNoSpoilerLeak(livingEmbed);
  const actionRow = buildLolRevealActionRow(matchId);
  return { livingEmbed, actionRow };
}

export interface NewsPreviewResult {
  newsEmbed: EmbedBuilder | null;
  windowStart: Date;
  windowEnd: Date;
}

function isNewsPreviewTarget(target: PreviewTarget): boolean {
  return (
    target === 'nba-news' ||
    target === 'nba-trades' ||
    target === 'lol-news' ||
    target === 'epl-news' ||
    target === 'epl-transfers' ||
    target === 'valorant-news' ||
    target === 'valorant-roster' ||
    target === 'cs2-news' ||
    target === 'cs2-roster'
  );
}

function formatSkippedNewsJson(
  target: PreviewTarget,
  league: LeagueCode,
  windowStart: Date,
  windowEnd: Date
): string {
  return JSON.stringify(
    {
      target,
      league,
      skipped: true,
      reason: 'No news published within the report window.',
      window: {
        start: windowStart.toISOString(),
        end: windowEnd.toISOString(),
      },
    },
    null,
    2
  );
}

export async function buildLolNewsPreview(
  options: BuildSampleEmbedsOptions = {}
): Promise<NewsPreviewResult> {
  const now = (options.nowProvider ?? (() => new Date()))();
  const window = getNewsReportWindow('digest', now);
  const windowStart = new Date(window.startMs);
  const rssFetcher = options.rssFetcher ?? fetchText;
  const t1Gnews = (await fetchLolGoogleNewsRss('T1', 20, rssFetcher).catch(() => []))
    .filter((item) => isWithinReportWindow(item.publishedAt, window))
    .sort((a, b) => Date.parse(b.publishedAt) - Date.parse(a.publishedAt))
    .slice(0, 3);

  if (t1Gnews.length === 0) {
    return { newsEmbed: null, windowStart, windowEnd: now };
  }

  const sections: LolNewsDigestTeamSection[] = [
    {
      teamId: 't1',
      teamName: 'T1',
      spoilerShieldActive: true,
      items: t1Gnews,
    },
  ];
  const newsEmbed = buildLolNewsDigestEmbed({ generatedAt: now, windowStart, sections });
  return { newsEmbed, windowStart, windowEnd: now };
}

export async function buildLolGraphsPreview(
  options: BuildSampleEmbedsOptions = {}
): Promise<{
  statsEmbed: EmbedBuilder;
  files: PreviewFileAttachment[];
}> {
  const matchId = options.eventId ?? '115660540726095121';
  const series = await fetchLolSeriesSummary({
    matchId,
    teamAId: 'blg',
    teamBId: 't1',
    fetcher: options.riotFetcher,
    riotApiKey: options.apiKey,
    leaguepediaPacingMs: options.minIntervalMs ?? 1550,
  });
  const assets = await loadLolChartAssets(series, { includeMvp: series.completed });
  const files: PreviewFileAttachment[] = [];
  for (const g of series.games) {
    files.push({
      name: `lol-game-${g.gameNumber}.png`,
      data: await renderLolGameDataChartPngAsync(series, g.gameNumber, assets),
      contentType: 'image/png',
    });
  }
  const mvpPng = await renderLolSeriesMvpCardPngAsync(series, assets);
  if (mvpPng) {
    files.push({
      name: 'lol-series-mvp.png',
      data: mvpPng,
      contentType: 'image/png',
    });
  }
  return {
    statsEmbed: formatLolSeriesStatsEmbed(series),
    files,
  };
}

export async function buildNbaGraphsPreview(options: BuildSampleEmbedsOptions = {}): Promise<{
  boxScoreEmbed: EmbedBuilder;
  files: PreviewFileAttachment[];
}> {
  const eventId = options.eventId ?? '401910114';
  const summary = await fetchNbaGameSummary(eventId, options.espnFetcher ?? fetchJson);
  const boxScoreEmbed = formatNbaBoxScoreEmbed(summary);
  const files: PreviewFileAttachment[] = [
    {
      name: 'nba-shot-chart.png',
      data: await renderNbaShotChartPngAsync(summary),
      contentType: 'image/png',
    },
    {
      name: 'nba-lead-chart.png',
      data: await renderNbaLeadChartPngAsync(summary),
      contentType: 'image/png',
    },
    {
      name: 'nba-comparison-chart.png',
      data: await renderNbaComparisonChartPngAsync(summary),
      contentType: 'image/png',
    },
  ];
  return { boxScoreEmbed, files };
}

export async function buildNbaLivingPreview(options: BuildSampleEmbedsOptions = {}) {
  const eventId = options.eventId ?? '401910114';
  const summary = await fetchNbaGameSummary(eventId, options.espnFetcher ?? fetchJson);
  const matchInfo = {
    tournamentName: 'NBA',
    homeName: summary.home.teamName,
    awayName: summary.away.teamName,
    scheduledStartUtc: summary.scheduledStartUtc,
  };
  const stageLabel = summary.completed ? 'Final' : `End of Q${Math.max(1, summary.period)}`;
  const livingEmbed = formatNbaLivingCardEmbed(matchInfo, summary, stageLabel);
  assertNoSpoilerLeak(livingEmbed);
  const actionRow = buildNbaRevealActionRow(eventId);
  return { livingEmbed, actionRow };
}

export async function buildNbaNewsPreview(
  options: BuildSampleEmbedsOptions = {}
): Promise<NewsPreviewResult> {
  const now = (options.nowProvider ?? (() => new Date()))();
  const window = getNewsReportWindow('digest', now);
  const windowStart = new Date(window.startMs);
  const fetcher = options.espnFetcher ?? fetchJson;
  const rssFetcher = options.rssFetcher ?? fetchText;
  const [lakersNews, pelicansNews, l2m] = await Promise.all([
    fetchNbaTeamNews('13', 10, fetcher),
    fetchNbaTeamNews('3', 10, fetcher),
    fetchNbaRefereeRss(rssFetcher),
  ]);

  const seen = new Set<string>();
  const takeUnique = <T extends { itemKey: string; url?: string | null; headline: string; publishedAt: string }>(
    items: readonly T[],
    limit: number
  ): T[] => {
    const out: T[] = [];
    const sorted = [...items]
      .filter((item) => isWithinReportWindow(item.publishedAt, window))
      .sort((a, b) => Date.parse(b.publishedAt) - Date.parse(a.publishedAt));
    for (const item of sorted) {
      if (out.length >= limit) break;
      const keys = buildNewsFingerprintKeys({
        league: 'nba',
        itemKey: item.itemKey,
        url: item.url,
        headline: item.headline,
      });
      if (keys.some((k) => seen.has(k))) continue;
      for (const k of keys) seen.add(k);
      out.push(item);
    }
    return out;
  };

  const lakersItems = takeUnique(lakersNews, 3);
  const pelicansItems = takeUnique(pelicansNews, 3);
  const sections: NbaNewsDigestTeamSection[] = [];
  if (lakersItems.length > 0) {
    sections.push({
      teamId: '13',
      teamName: 'Los Angeles Lakers',
      spoilerShieldActive: true,
      transactions: [],
      news: lakersItems,
    });
  }
  if (pelicansItems.length > 0) {
    sections.push({
      teamId: '3',
      teamName: 'New Orleans Pelicans',
      spoilerShieldActive: true,
      transactions: [],
      news: pelicansItems,
    });
  }

  const uniqueL2m = l2m
    .filter((item) => isWithinReportWindow(item.publishedAt, window))
    .sort((a, b) => Date.parse(b.publishedAt) - Date.parse(a.publishedAt))
    .filter((item) => {
      const keys = buildNewsFingerprintKeys({
        league: 'nba',
        itemKey: item.itemKey,
        url: item.url,
        headline: item.title,
      });
      if (keys.some((k) => seen.has(k))) return false;
      for (const k of keys) seen.add(k);
      return true;
    })
    .slice(0, 3);

  if (sections.length === 0 && uniqueL2m.length === 0) {
    return { newsEmbed: null, windowStart, windowEnd: now };
  }

  const newsEmbed = buildNbaNewsDigestEmbed({
    generatedAt: now,
    windowStart,
    sections,
    refereeReports: uniqueL2m.map((item) => ({ item, spoilerShieldActive: false })),
  });
  return { newsEmbed, windowStart, windowEnd: now };
}

export async function buildNbaTradesPreview(
  options: BuildSampleEmbedsOptions = {}
): Promise<NewsPreviewResult> {
  const now = (options.nowProvider ?? (() => new Date()))();
  const window = getNewsReportWindow('hourly_watch', now);
  const windowStart = new Date(window.startMs);
  const txWindow = {
    startMs: now.getTime() - NBA_TRANSACTION_WINDOW_HOURS * 60 * 60 * 1000,
    endMs: now.getTime(),
  };
  const fetcher = options.espnFetcher ?? fetchJson;
  const [shamsDeals, transactions] = await Promise.all([
    fetchNbaShamsBreakingNews(50, fetcher),
    fetchNbaTransactions(30, fetcher),
  ]);

  const seen = new Set<string>();
  const uniqueShams = shamsDeals
    .filter((deal) => isWithinReportWindow(deal.publishedAt, window))
    .sort((a, b) => Date.parse(b.publishedAt) - Date.parse(a.publishedAt))
    .filter((deal) => {
      const keys = buildNewsFingerprintKeys({
        league: 'nba',
        itemKey: deal.itemKey,
        url: deal.url,
        headline: deal.headline,
      });
      if (keys.some((k) => seen.has(k))) return false;
      for (const k of keys) seen.add(k);
      return true;
    })
    .slice(0, 5);

  const lakersTx = transactions
    .filter((t) => t.teamId === '13' && isWithinReportWindow(t.publishedAt, txWindow))
    .slice(0, 3);

  if (uniqueShams.length === 0 && lakersTx.length === 0) {
    return { newsEmbed: null, windowStart, windowEnd: now };
  }

  const tradeEmbeds = buildNbaTradeWatchEmbeds({
    generatedAt: now,
    windowStart,
    shamsDeals: uniqueShams,
    teamTransactions:
      lakersTx.length > 0 ? [{ teamName: 'Los Angeles Lakers', transactions: lakersTx }] : [],
  });
  return { newsEmbed: tradeEmbeds[0]!, windowStart, windowEnd: now };
}

export async function buildEplGraphsPreview(options: BuildSampleEmbedsOptions = {}) {
  const eventId = options.eventId ?? '401878746';
  const summary = await fetchEplMatchSummary(eventId, {
    fetcher: options.espnFetcher ?? fetchJson,
  });
  const statsEmbed = formatEplMatchStatsEmbed(summary);
  const files: PreviewFileAttachment[] = [
    {
      name: 'epl-match-overview.png',
      data: await renderEplMatchOverviewPngAsync(summary),
      contentType: 'image/png',
    },
    {
      name: 'epl-match-stats.png',
      data: await renderEplMatchStatsPngAsync(summary),
      contentType: 'image/png',
    },
  ];
  return { statsEmbed, files };
}

export async function buildEplLivingPreview(options: BuildSampleEmbedsOptions = {}) {
  const eventId = options.eventId ?? '401878746';
  const summary = await fetchEplMatchSummary(eventId, {
    fetcher: options.espnFetcher ?? fetchJson,
  });
  const matchInfo = {
    tournamentName: summary.competitionName,
    homeName: summary.home.teamName,
    awayName: summary.away.teamName,
    scheduledStartUtc: summary.scheduledStartUtc,
  };
  const stageLabel = summary.completed ? 'Final' : summary.statusDetail || 'Live';
  const livingEmbed = formatEplLivingCardEmbed(matchInfo, summary, stageLabel);
  assertNoSpoilerLeak(livingEmbed);
  const actionRow = buildEplRevealActionRow(eventId, summary.competitionSlug);
  return { livingEmbed, actionRow };
}

export async function buildEplNewsPreview(
  options: BuildSampleEmbedsOptions = {}
): Promise<NewsPreviewResult> {
  const now = (options.nowProvider ?? (() => new Date()))();
  const window = getNewsReportWindow('digest', now);
  const windowStart = new Date(window.startMs);
  const fetcher = options.espnFetcher ?? fetchJson;
  const rssFetcher = options.rssFetcher ?? fetchText;
  const [arsenalNews, arsenalGoogle] = await Promise.all([
    fetchEplTeamNews('359', 8, fetcher),
    fetchEplGoogleNewsRss('Arsenal', 20, rssFetcher).catch(() => []),
  ]);
  const freshEspn = arsenalNews
    .filter((item) => isWithinReportWindow(item.publishedAt, window))
    .sort((a, b) => Date.parse(b.publishedAt) - Date.parse(a.publishedAt))
    .slice(0, 3);
  const freshGoogle = arsenalGoogle
    .filter((item) => isWithinReportWindow(item.publishedAt, window))
    .sort((a, b) => Date.parse(b.publishedAt) - Date.parse(a.publishedAt))
    .slice(0, Math.max(2, 5 - freshEspn.length));
  const combined = [...freshEspn, ...freshGoogle];
  if (combined.length === 0) {
    return { newsEmbed: null, windowStart, windowEnd: now };
  }
  const sections: EplNewsDigestTeamSection[] = [
    {
      teamId: '359',
      teamName: 'Arsenal',
      spoilerShieldActive: true,
      items: combined,
    },
  ];
  const embeds = buildEplNewsDigestEmbeds({ generatedAt: now, windowStart, sections });
  return { newsEmbed: embeds[0]!, windowStart, windowEnd: now };
}

export async function buildEplTransfersPreview(
  options: BuildSampleEmbedsOptions = {}
): Promise<NewsPreviewResult> {
  const now = (options.nowProvider ?? (() => new Date()))();
  const window = getNewsReportWindow('hourly_watch', now);
  const windowStart = new Date(window.startMs);
  const fetcher = options.espnFetcher ?? fetchJson;
  const leagueTransfers = (await fetchEplConfirmedTransfers(50, fetcher))
    .filter((item) => isWithinReportWindow(item.publishedAt, window))
    .sort((a, b) => Date.parse(b.publishedAt) - Date.parse(a.publishedAt))
    .slice(0, 5);
  if (leagueTransfers.length === 0) {
    return { newsEmbed: null, windowStart, windowEnd: now };
  }
  const embeds = buildEplTransferWatchEmbeds({
    generatedAt: now,
    windowStart,
    leagueTransfers,
    teamSections: [],
  });
  return { newsEmbed: embeds[0]!, windowStart, windowEnd: now };
}

export async function buildSampleEmbeds(
  target: PreviewTarget,
  options: BuildSampleEmbedsOptions = {}
) {
  if (target === 'worlds' || target === 'lol-graphs' || target === 'lol-living' || target === 'lol-news') {
    return buildWorldsPreview(options);
  }
  if (target === 'lol') {
    return buildLolLckPreview(options);
  }
  if (target === 'ewc') {
    return buildEwcPreview(options);
  }
  return buildEspnPreview(target === 'epl' ? 'epl' : 'nba', options);
}

export interface RestPoster {
  post(
    fullRoute: `/${string}`,
    options: { body: unknown; files?: PreviewFileAttachment[] }
  ): Promise<unknown>;
}

export async function sendPreviewEmbeds(
  rest: RestPoster,
  channelId: string,
  preGameEmbed: EmbedBuilder,
  finalEmbed: EmbedBuilder
): Promise<void> {
  const route = Routes.channelMessages(channelId);
  await rest.post(route, { body: { embeds: [preGameEmbed.toJSON()] } });
  await rest.post(route, { body: { embeds: [finalEmbed.toJSON()] } });
}

async function run(): Promise<void> {
  const { target, league, dryRun, eventId } = parsePreviewArgs(process.argv.slice(2));
  const opts: BuildSampleEmbedsOptions = {
    apiKey: process.env.LOL_ESPORTS_API_KEY?.trim() || undefined,
    botUser: process.env.LEAGUEPEDIA_BOT_USER?.trim() || undefined,
    botPass: process.env.LEAGUEPEDIA_BOT_PASS?.trim() || undefined,
    eventId,
  };

  let graphsBundle:
    | { boxScoreEmbed: EmbedBuilder; files: PreviewFileAttachment[] }
    | undefined;
  let livingBundle:
    | { livingEmbed: EmbedBuilder; actionRow: ReturnType<typeof buildNbaRevealActionRow> }
    | undefined;
  let newsEmbed: EmbedBuilder | null | undefined;
  let preGameEmbed: EmbedBuilder | undefined;
  let finalEmbed: EmbedBuilder | undefined;

  if (target === 'nba-graphs') {
    graphsBundle = await buildNbaGraphsPreview(opts);
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          eventId: eventId ?? '401910114',
          boxScoreEmbed: graphsBundle.boxScoreEmbed.toJSON(),
          charts: graphsBundle.files.map((f) => ({ name: f.name, bytes: f.data.length })),
        },
        null,
        2
      )}\n`
    );
  } else if (target === 'epl-graphs') {
    const eplGraphs = await buildEplGraphsPreview(opts);
    graphsBundle = { boxScoreEmbed: eplGraphs.statsEmbed, files: eplGraphs.files };
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          eventId: eventId ?? '401878746',
          statsEmbed: eplGraphs.statsEmbed.toJSON(),
          charts: eplGraphs.files.map((f) => ({ name: f.name, bytes: f.data.length })),
        },
        null,
        2
      )}\n`
    );
  } else if (target === 'valorant-news') {
    const now = (opts.nowProvider ?? (() => new Date()))();
    const window = getNewsReportWindow('digest', now);
    const windowStart = new Date(window.startMs);
    const rssFetcher = opts.rssFetcher ?? fetchText;
    const prxItems = (await fetchValorantGoogleNewsRss('Paper Rex', 20, rssFetcher).catch(() => []))
      .filter((item) => isWithinReportWindow(item.publishedAt, window))
      .sort((a, b) => Date.parse(b.publishedAt) - Date.parse(a.publishedAt))
      .slice(0, 3);
    if (prxItems.length === 0) {
      newsEmbed = null;
      process.stdout.write(`${formatSkippedNewsJson(target, league, windowStart, now)}\n`);
    } else {
      const sections: ValorantNewsDigestTeamSection[] = [
        {
          teamId: 'prx',
          teamName: 'Paper Rex',
          spoilerShieldActive: true,
          items: prxItems,
        },
      ];
      newsEmbed = buildValorantNewsDigestEmbeds({ generatedAt: now, windowStart, sections })[0]!;
      process.stdout.write(
        `${JSON.stringify(
          {
            target,
            league,
            newsDigestEmbed: newsEmbed.toJSON(),
          },
          null,
          2
        )}\n`
      );
    }
  } else if (target === 'valorant-roster') {
    const now = (opts.nowProvider ?? (() => new Date()))();
    const window = getNewsReportWindow('hourly_watch', now);
    const windowStart = new Date(window.startMs);
    const rssFetcher = opts.rssFetcher ?? fetchText;
    const raw = await fetchValorantGoogleNewsRss('Sentinels', 20, rssFetcher).catch(() => []);
    const confirmed = raw
      .filter(
        (item) =>
          isWithinReportWindow(item.publishedAt, window) &&
          isConfirmedValorantRosterMove(item.headline)
      )
      .sort((a, b) => Date.parse(b.publishedAt) - Date.parse(a.publishedAt))
      .slice(0, 5);
    if (confirmed.length === 0) {
      newsEmbed = null;
      process.stdout.write(`${formatSkippedNewsJson(target, league, windowStart, now)}\n`);
    } else {
      const sections: ValorantNewsDigestTeamSection[] = [
        { teamId: 'sen', teamName: 'Sentinels', spoilerShieldActive: false, items: confirmed },
      ];
      newsEmbed = buildValorantRosterWatchEmbeds({ generatedAt: now, windowStart, sections })[0]!;
      process.stdout.write(
        `${JSON.stringify(
          {
            target,
            league,
            rosterWatchEmbed: newsEmbed.toJSON(),
          },
          null,
          2
        )}\n`
      );
    }
  } else if (target === 'valorant-living') {
    const valId = eventId ?? '803557';
    const series = await fetchValorantSeriesSummary({
      matchId: `vlr:${valId}`,
      vlrMatchId: valId,
      riotApiKey: opts.apiKey,
      riotFetcher: opts.riotFetcher,
      vlrFetcher: opts.rssFetcher,
    });
    const livingEmbed = formatValorantLivingCardEmbed(
      {
        tournamentName: series.tournamentName,
        homeName: series.teamA.name,
        awayName: series.teamB.name,
        scheduledStartUtc: series.scheduledStartUtc,
      },
      series,
      series.completed ? 'Final' : 'Map 1 Complete'
    );
    assertNoSpoilerLeak(livingEmbed);
    livingBundle = { livingEmbed, actionRow: buildValorantRevealActionRow(`vlr:${valId}`) };
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          eventId: valId,
          livingCardEmbed: livingBundle.livingEmbed.toJSON(),
          components: [livingBundle.actionRow.toJSON()],
        },
        null,
        2
      )}\n`
    );
  } else if (target === 'valorant') {
    const valId = eventId ?? '803557';
    const series = await fetchValorantSeriesSummary({
      matchId: `vlr:${valId}`,
      vlrMatchId: valId,
      riotApiKey: opts.apiKey,
      riotFetcher: opts.riotFetcher,
      vlrFetcher: opts.rssFetcher,
    });
    preGameEmbed = formatPreGameEmbed(
      {
        leagueCode: 'valorant',
        tournamentName: series.tournamentName,
        homeName: series.teamA.name,
        awayName: series.teamB.name,
        scheduledStartUtc: series.scheduledStartUtc,
      },
      {
        quality: 'expected',
        home: {
          teamId: series.teamA.id,
          teamName: series.teamA.name,
          players: (series.maps[0]?.teamAPlayers ?? []).map((p) => ({ name: p.ign })),
        },
        away: {
          teamId: series.teamB.id,
          teamName: series.teamB.name,
          players: (series.maps[0]?.teamBPlayers ?? []).map((p) => ({ name: p.ign })),
        },
      }
    );
    finalEmbed = formatFinalResultEmbed(
      {
        leagueCode: 'valorant',
        tournamentName: series.tournamentName,
        homeName: series.teamA.name,
        awayName: series.teamB.name,
        scheduledStartUtc: series.scheduledStartUtc,
      },
      {
        homeScore: series.teamA.mapWins,
        awayScore: series.teamB.mapWins,
        winnerTeamId: series.teamA.winner ? series.teamA.id : series.teamB.winner ? series.teamB.id : null,
        winnerName: series.teamA.winner ? series.teamA.name : series.teamB.winner ? series.teamB.name : null,
        isDraw: !series.teamA.winner && !series.teamB.winner,
      }
    );
    assertNoSpoilerLeak(preGameEmbed);
    assertNoSpoilerLeak(finalEmbed);
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          preGamePreview: preGameEmbed.toJSON(),
          finalResultPreview: finalEmbed.toJSON(),
        },
        null,
        2
      )}\n`
    );
  } else if (target === 'valorant-graphs') {
    const valId = eventId ?? '803557';
    const series = await fetchValorantSeriesSummary({
      matchId: `vlr:${valId}`,
      vlrMatchId: valId,
      riotApiKey: opts.apiKey,
      riotFetcher: opts.riotFetcher,
      vlrFetcher: opts.rssFetcher,
    });
    const assets = await loadValorantChartAssets(series, { includeMvp: series.completed });
    const statsEmbed = formatValorantSeriesStatsEmbed(series);
    const mapFiles: PreviewFileAttachment[] = [];
    for (const m of series.maps.slice(0, 5)) {
      mapFiles.push(
        {
          name: `valorant-map-${m.mapNumber}-stats.png`,
          data: await renderValorantMapStatsChartPngAsync(series, m.mapNumber, assets),
          contentType: 'image/png',
        },
        {
          name: `valorant-map-${m.mapNumber}-players.png`,
          data: await renderValorantMapDataChartPngAsync(series, m.mapNumber, assets),
          contentType: 'image/png',
        }
      );
    }
    let files: PreviewFileAttachment[] = mapFiles.slice(0, 10);
    if (series.completed) {
      const mvpPng = await renderValorantSeriesMvpCardPngAsync(series, assets);
      if (mvpPng) {
        files = [
          ...mapFiles.slice(0, 9),
          { name: 'valorant-series-mvp.png', data: mvpPng, contentType: 'image/png' },
        ];
      }
    }
    graphsBundle = { boxScoreEmbed: statsEmbed, files };
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          eventId: valId,
          statsEmbed: statsEmbed.toJSON(),
          charts: files.map((f) => ({ name: f.name, bytes: f.data.length })),
        },
        null,
        2
      )}\n`
    );
  } else if (target === 'cs2-news') {
    const now = (opts.nowProvider ?? (() => new Date()))();
    const window = getNewsReportWindow('digest', now);
    const windowStart = new Date(window.startMs);
    const rssFetcher = opts.rssFetcher ?? fetchText;
    const hltvItems = await fetchCs2HltvRss(30, rssFetcher).catch(() => []);
    const naviHltv = filterCs2NewsForTeam(hltvItems, 'Natus Vincere');
    const naviGnews = await fetchCs2GoogleNewsRss('Natus Vincere', 20, rssFetcher).catch(() => []);
    const items = [...naviHltv, ...naviGnews]
      .filter((item) => isWithinReportWindow(item.publishedAt, window))
      .sort((a, b) => Date.parse(b.publishedAt) - Date.parse(a.publishedAt))
      .slice(0, 4);
    if (items.length === 0) {
      newsEmbed = null;
      process.stdout.write(`${formatSkippedNewsJson(target, league, windowStart, now)}\n`);
    } else {
      const sections: Cs2NewsDigestTeamSection[] = [
        {
          teamId: 'navi',
          teamName: 'Natus Vincere',
          spoilerShieldActive: true,
          items,
        },
      ];
      newsEmbed = buildCs2NewsDigestEmbeds({ generatedAt: now, windowStart, sections })[0]!;
      process.stdout.write(
        `${JSON.stringify(
          {
            target,
            league,
            newsDigestEmbed: newsEmbed.toJSON(),
          },
          null,
          2
        )}\n`
      );
    }
  } else if (target === 'cs2-roster') {
    const now = (opts.nowProvider ?? (() => new Date()))();
    const window = getNewsReportWindow('hourly_watch', now);
    const windowStart = new Date(window.startMs);
    const rssFetcher = opts.rssFetcher ?? fetchText;
    const hltvItems = await fetchCs2HltvRss(30, rssFetcher).catch(() => []);
    const gnewsItems = await fetchCs2GoogleNewsRss('FaZe', 20, rssFetcher).catch(() => []);
    const confirmed = [...filterCs2NewsForTeam(hltvItems, 'FaZe'), ...gnewsItems]
      .filter(
        (item) =>
          isWithinReportWindow(item.publishedAt, window) &&
          isConfirmedCs2RosterMove(item.headline)
      )
      .sort((a, b) => Date.parse(b.publishedAt) - Date.parse(a.publishedAt))
      .slice(0, 5);
    if (confirmed.length === 0) {
      newsEmbed = null;
      process.stdout.write(`${formatSkippedNewsJson(target, league, windowStart, now)}\n`);
    } else {
      const sections: Cs2NewsDigestTeamSection[] = [
        { teamId: 'faze', teamName: 'FaZe', spoilerShieldActive: false, items: confirmed },
      ];
      newsEmbed = buildCs2RosterWatchEmbeds({ generatedAt: now, windowStart, sections })[0]!;
      process.stdout.write(
        `${JSON.stringify(
          {
            target,
            league,
            rosterWatchEmbed: newsEmbed.toJSON(),
          },
          null,
          2
        )}\n`
      );
    }
  } else if (target === 'cs2-living') {
    const cs2Id = eventId ?? '2400796';
    const series = await fetchCs2SeriesSummary({
      matchId: `dust2:${cs2Id}`,
      dust2MatchId: cs2Id,
      fetcher: opts.rssFetcher,
    });
    const livingEmbed = formatCs2LivingCardEmbed(
      {
        tournamentName: series.tournamentName,
        homeName: series.teamA.name,
        awayName: series.teamB.name,
        scheduledStartUtc: series.scheduledStartUtc,
      },
      series,
      series.completed ? 'Final' : 'Map 1 Complete'
    );
    assertNoSpoilerLeak(livingEmbed);
    livingBundle = { livingEmbed, actionRow: buildCs2RevealActionRow(`dust2:${cs2Id}`) };
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          eventId: cs2Id,
          livingCardEmbed: livingBundle.livingEmbed.toJSON(),
          components: [livingBundle.actionRow.toJSON()],
        },
        null,
        2
      )}\n`
    );
  } else if (target === 'cs2') {
    const cs2Id = eventId ?? '2400796';
    const series = await fetchCs2SeriesSummary({
      matchId: `dust2:${cs2Id}`,
      dust2MatchId: cs2Id,
      fetcher: opts.rssFetcher,
    });
    preGameEmbed = formatPreGameEmbed(
      {
        leagueCode: 'cs2',
        tournamentName: series.tournamentName,
        homeName: series.teamA.name,
        awayName: series.teamB.name,
        scheduledStartUtc: series.scheduledStartUtc,
      },
      {
        quality: 'expected',
        home: {
          teamId: series.teamA.id,
          teamName: series.teamA.name,
          players: (series.maps[0]?.teamAPlayers ?? []).map((p) => ({ name: p.ign })),
        },
        away: {
          teamId: series.teamB.id,
          teamName: series.teamB.name,
          players: (series.maps[0]?.teamBPlayers ?? []).map((p) => ({ name: p.ign })),
        },
      }
    );
    finalEmbed = formatFinalResultEmbed(
      {
        leagueCode: 'cs2',
        tournamentName: series.tournamentName,
        homeName: series.teamA.name,
        awayName: series.teamB.name,
        scheduledStartUtc: series.scheduledStartUtc,
      },
      {
        homeScore: series.teamA.mapWins,
        awayScore: series.teamB.mapWins,
        winnerTeamId: series.teamA.winner ? series.teamA.id : series.teamB.winner ? series.teamB.id : null,
        winnerName: series.teamA.winner ? series.teamA.name : series.teamB.winner ? series.teamB.name : null,
        isDraw: !series.teamA.winner && !series.teamB.winner,
      }
    );
    assertNoSpoilerLeak(finalEmbed);
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          preGamePreview: preGameEmbed.toJSON(),
          finalResultPreview: finalEmbed.toJSON(),
        },
        null,
        2
      )}\n`
    );
  } else if (target === 'cs2-graphs') {
    const cs2Id = eventId ?? '2400796';
    const series = await fetchCs2SeriesSummary({
      matchId: `dust2:${cs2Id}`,
      dust2MatchId: cs2Id,
      fetcher: opts.rssFetcher,
    });
    const assets = await loadCs2ChartAssets(series, { includeMvp: series.completed });
    const statsEmbed = formatCs2SeriesStatsEmbed(series);
    const files: PreviewFileAttachment[] = [];
    for (const m of series.maps.slice(0, 5)) {
      files.push({
        name: `cs2-map-${m.mapNumber}.png`,
        data: await renderCs2MapDataChartPngAsync(series, m.mapNumber, assets),
        contentType: 'image/png',
      });
    }
    if (series.completed) {
      const mvpPng = await renderCs2SeriesMvpCardPngAsync(series, assets);
      if (mvpPng) files.push({ name: 'cs2-series-mvp.png', data: mvpPng, contentType: 'image/png' });
    }
    graphsBundle = { boxScoreEmbed: statsEmbed, files };
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          eventId: cs2Id,
          statsEmbed: statsEmbed.toJSON(),
          charts: files.map((f) => ({ name: f.name, bytes: f.data.length })),
        },
        null,
        2
      )}\n`
    );
  } else if (target === 'lol-graphs') {
    const lolGraphs = await buildLolGraphsPreview(opts);
    graphsBundle = { boxScoreEmbed: lolGraphs.statsEmbed, files: lolGraphs.files };
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          eventId: eventId ?? '115660540726095121',
          statsEmbed: lolGraphs.statsEmbed.toJSON(),
          charts: lolGraphs.files.map((f) => ({ name: f.name, bytes: f.data.length })),
        },
        null,
        2
      )}\n`
    );
  } else if (target === 'lol-living') {
    livingBundle = await buildLolLivingPreview(opts);
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          eventId: eventId ?? '115660540726095121',
          livingCardEmbed: livingBundle.livingEmbed.toJSON(),
          components: [livingBundle.actionRow.toJSON()],
        },
        null,
        2
      )}\n`
    );
  } else if (target === 'epl-living') {
    livingBundle = await buildEplLivingPreview(opts);
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          eventId: eventId ?? '401878746',
          livingCardEmbed: livingBundle.livingEmbed.toJSON(),
          components: [livingBundle.actionRow.toJSON()],
        },
        null,
        2
      )}\n`
    );
  } else if (target === 'nba-living') {
    livingBundle = await buildNbaLivingPreview(opts);
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          eventId: eventId ?? '401910114',
          livingCardEmbed: livingBundle.livingEmbed.toJSON(),
          components: [livingBundle.actionRow.toJSON()],
        },
        null,
        2
      )}\n`
    );
  } else if (target === 'epl-news') {
    const builtEplNews = await buildEplNewsPreview(opts);
    newsEmbed = builtEplNews.newsEmbed;
    process.stdout.write(
      `${
        newsEmbed
          ? JSON.stringify({ target, league, newsDigestEmbed: newsEmbed.toJSON() }, null, 2)
          : formatSkippedNewsJson(target, league, builtEplNews.windowStart, builtEplNews.windowEnd)
      }\n`
    );
  } else if (target === 'epl-transfers') {
    const builtEplTransfers = await buildEplTransfersPreview(opts);
    newsEmbed = builtEplTransfers.newsEmbed;
    process.stdout.write(
      `${
        newsEmbed
          ? JSON.stringify({ target, league, transferWatchEmbed: newsEmbed.toJSON() }, null, 2)
          : formatSkippedNewsJson(
              target,
              league,
              builtEplTransfers.windowStart,
              builtEplTransfers.windowEnd
            )
      }\n`
    );
  } else if (target === 'lol-news') {
    const builtLolNews = await buildLolNewsPreview(opts);
    newsEmbed = builtLolNews.newsEmbed;
    process.stdout.write(
      `${
        newsEmbed
          ? JSON.stringify({ target, league, newsDigestEmbed: newsEmbed.toJSON() }, null, 2)
          : formatSkippedNewsJson(target, league, builtLolNews.windowStart, builtLolNews.windowEnd)
      }\n`
    );
  } else if (target === 'nba-trades') {
    const builtTrades = await buildNbaTradesPreview(opts);
    newsEmbed = builtTrades.newsEmbed;
    process.stdout.write(
      `${
        newsEmbed
          ? JSON.stringify({ target, league, tradeWatchEmbed: newsEmbed.toJSON() }, null, 2)
          : formatSkippedNewsJson(target, league, builtTrades.windowStart, builtTrades.windowEnd)
      }\n`
    );
  } else if (target === 'nba-news') {
    const builtNews = await buildNbaNewsPreview(opts);
    newsEmbed = builtNews.newsEmbed;
    process.stdout.write(
      `${
        newsEmbed
          ? JSON.stringify({ target, league, newsDigestEmbed: newsEmbed.toJSON() }, null, 2)
          : formatSkippedNewsJson(target, league, builtNews.windowStart, builtNews.windowEnd)
      }\n`
    );
  } else {
    const built = await buildSampleEmbeds(target, opts);
    preGameEmbed = built.preGameEmbed;
    finalEmbed = built.finalEmbed;
    process.stdout.write(
      `${JSON.stringify(
        {
          target,
          league,
          preGamePreview: preGameEmbed.toJSON(),
          finalResultPreview: finalEmbed.toJSON(),
        },
        null,
        2
      )}\n`
    );
  }

  if (isNewsPreviewTarget(target) && !newsEmbed) {
    process.stdout.write('No news published within the report window — skipped posting to Discord.\n');
    return;
  }

  if (dryRun) {
    process.stdout.write('Dry run only — skipped posting to Discord.\n');
    return;
  }

  const config = loadEnv();
  const migrationsDir = path.resolve(process.cwd(), 'migrations');
  const db = await initDatabase({
    dbPath: config.dbPath,
    migrationsDir,
    backupsDir: config.backupsDir,
  });

  try {
    const repo = new SettingsRepository(db);
    const channelId = isNewsPreviewTarget(target)
      ? repo.resolveNewsChannel(config.discordGuildId, league)
      : repo.resolveChannelForLeague(config.discordGuildId, league);
    if (!channelId) {
      throw new Error(
        `No target Discord channel configured for ${league}. Start the bot or run /channel set first.`
      );
    }

    const rest = new REST({ version: '10' }).setToken(config.discordBotToken);
    if (graphsBundle) {
      await rest.post(Routes.channelMessages(channelId), {
        body: { embeds: [graphsBundle.boxScoreEmbed.toJSON()] },
        files: graphsBundle.files,
      });
    } else if (livingBundle) {
      await rest.post(Routes.channelMessages(channelId), {
        body: {
          embeds: [livingBundle.livingEmbed.toJSON()],
          components: [livingBundle.actionRow.toJSON()],
        },
      });
    } else if (newsEmbed) {
      await rest.post(Routes.channelMessages(channelId), {
        body: { embeds: [newsEmbed.toJSON()] },
      });
    } else if (preGameEmbed && finalEmbed) {
      await sendPreviewEmbeds(rest, channelId, preGameEmbed, finalEmbed);
    }
    process.stdout.write(
      `Sent ${target.toUpperCase()} preview cards to Discord channel ${channelId}.\n`
    );
  } finally {
    db.close();
  }
}

const isDirectRun =
  process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href;

if (isDirectRun) {
  run().catch((err: unknown) => {
    const msg = err instanceof Error ? err.message : String(err);
    process.stderr.write(`Preview error: ${msg}\n`);
    process.exit(1);
  });
}
