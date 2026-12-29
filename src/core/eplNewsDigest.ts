import { EmbedBuilder } from 'discord.js';
import { chunkFieldLines, paginateEmbedFields } from './embedChunker.js';
import type { HealthWatchdog } from './healthWatchdog.js';
import { LEAGUE_BRANDING } from './leagueBranding.js';
import type { AppLogger } from './logger.js';
import type { EmbedSender } from './matchEvaluator.js';
import { formatHktTimestampLabel } from './nbaNewsDigest.js';
import {
  fetchTeamBatch,
  getStreamReportWindow,
  logNewsRunResult,
  newsFilter,
  sortByPublishedAtDesc,
} from './newsBatch.js';
import { isWithinReportWindow, SEEN_NEWS_RETENTION_DAYS } from './newsDedup.js';
import type { MatchRepository } from '../db/matches.js';
import type { NewsRepository } from '../db/news.js';
import type { SettingsRepository } from '../db/repositories.js';
import type { SubscriptionRepository } from '../db/subscriptions.js';
import {
  fetchEplConfirmedTransfers,
  fetchEplGoogleNewsRss,
  fetchEplLeagueTransferNewsRss,
  fetchEplTeamNews,
  isConfirmedEplTransferHeadline,
  type EplNewsItem,
} from '../providers/epl/newsProvider.js';

const EPL_EMBED_COLOR = LEAGUE_BRANDING.epl.color;
const SCORE_PATTERN = /\b\d+\s*[-–:]\s*\d+\b/;
const MATCH_RESULT_VERB_PATTERN =
  /\b(beats?|defeats?|thrashes?|edges?|draws?\s+with|holds?\s+off|wins?\s+over)\b/i;
const MAX_ITEMS_PER_TEAM = 5;

export interface EplNewsDigestTeamSection {
  teamId: string;
  teamName: string;
  spoilerShieldActive: boolean;
  items: EplNewsItem[];
}

export interface EplNewsDigestPayload {
  generatedAt: Date;
  windowStart?: Date;
  sections: EplNewsDigestTeamSection[];
}

export interface EplTransferWatchPayload {
  generatedAt: Date;
  windowStart?: Date;
  leagueTransfers: EplNewsItem[];
  teamSections: EplNewsDigestTeamSection[];
}

export interface EplNewsDigestDeps {
  guildId: string;
  subRepo: SubscriptionRepository;
  matchRepo: MatchRepository;
  settingsRepo: SettingsRepository;
  newsRepo: NewsRepository;
  dispatcher: EmbedSender;
  logger: AppLogger;
  watchdog?: HealthWatchdog;
  fetchTeamNews?: (teamId: string) => Promise<EplNewsItem[]>;
  fetchConfirmedTransfers?: () => Promise<EplNewsItem[]>;
  fetchGoogleNews?: (teamName: string) => Promise<EplNewsItem[]>;
  fetchLeagueTransferNews?: () => Promise<EplNewsItem[]>;
  nowProvider?: () => Date;
}

export interface EplNewsDigestRunResult {
  sent: boolean;
  channelId: string | null;
  itemCount: number;
}

export function applyEplNewsSpoilerShield(headline: string, hasRecentMatch: boolean): string {
  const clean = headline.replace(/\|\|/g, '').trim();
  if (!clean) {
    return clean;
  }
  const hasExplicitResult = SCORE_PATTERN.test(clean) || MATCH_RESULT_VERB_PATTERN.test(clean);
  return hasRecentMatch || hasExplicitResult ? `||${clean}||` : clean;
}

function formatNewsLine(item: EplNewsItem, spoilerShield: boolean): string {
  const safeHeadline = applyEplNewsSpoilerShield(item.headline, spoilerShield);
  const tag = item.source === 'google_news' ? '**[News]** ' : '';
  return item.url ? `• ${tag}${safeHeadline} ([link](${item.url}))` : `• ${tag}${safeHeadline}`;
}

export function buildEplNewsDigestEmbeds(payload: EplNewsDigestPayload): EmbedBuilder[] {
  const branding = LEAGUE_BRANDING.epl;
  const fields: Array<{ name: string; value: string }> = [];

  for (const section of payload.sections) {
    const lines = section.items.map((item) => formatNewsLine(item, section.spoilerShieldActive));
    if (lines.length === 0) continue;

    const baseName = section.spoilerShieldActive
      ? `${section.teamName} (24h Spoiler Shield)`
      : section.teamName;
    chunkFieldLines(lines).forEach((value, idx) => {
      fields.push({
        name: idx === 0 ? baseName : `${section.teamName} (cont.)`,
        value,
      });
    });
  }

  const tsLabel = formatHktTimestampLabel(payload.generatedAt);
  const windowLabel = payload.windowStart
    ? `${formatHktTimestampLabel(payload.windowStart)} → ${tsLabel}`
    : tsLabel;
  return paginateEmbedFields((pageIndex) => {
    const pageSuffix = pageIndex > 0 ? ` (Page ${pageIndex + 1})` : '';
    return new EmbedBuilder()
      .setColor(EPL_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [EPL] Scheduled Digest — Team News & RSS${pageSuffix}`)
      .setDescription(
        `Scheduled update (${windowLabel}). Articles within 24h of kickoff are spoiler-shielded.`
      )
      .setFooter({ text: 'English Premier League • Digest • 09:00 & 21:00 HKT' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

export function buildEplTransferWatchEmbeds(payload: EplTransferWatchPayload): EmbedBuilder[] {
  const branding = LEAGUE_BRANDING.epl;
  const fields: Array<{ name: string; value: string }> = [];

  if (payload.leagueTransfers.length > 0) {
    const onlyEspn = payload.leagueTransfers.every((item) => item.source === 'espn_transfer');
    const baseName = onlyEspn
      ? 'Premier League — Confirmed Moves (ESPN)'
      : 'Premier League — Confirmed Moves';
    const lines = payload.leagueTransfers.map((item) => formatNewsLine(item, false));
    chunkFieldLines(lines).forEach((value, idx) => {
      fields.push({
        name: idx === 0 ? baseName : `${baseName} (cont.)`,
        value,
      });
    });
  }

  for (const section of payload.teamSections) {
    const lines = section.items.map((item) => formatNewsLine(item, false));
    if (lines.length === 0) continue;
    chunkFieldLines(lines).forEach((value, idx) => {
      fields.push({
        name: idx === 0 ? `${section.teamName} — Transfers & Signings` : `${section.teamName} (cont.)`,
        value,
      });
    });
  }

  const tsLabel = formatHktTimestampLabel(payload.generatedAt);
  const windowLabel = payload.windowStart
    ? `${formatHktTimestampLabel(payload.windowStart)} → ${tsLabel}`
    : tsLabel;
  return paginateEmbedFields((pageIndex) => {
    const pageSuffix = pageIndex > 0 ? ` (Page ${pageIndex + 1})` : '';
    return new EmbedBuilder()
      .setColor(EPL_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [EPL] Confirmed Transfers & Signings${pageSuffix}`)
      .setDescription(`Hourly confirmed-facts update (${windowLabel}).`)
      .setFooter({ text: 'English Premier League • Hourly Transfer Watch' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

export async function runEplNewsDigest(deps: EplNewsDigestDeps): Promise<EplNewsDigestRunResult> {
  const now = (deps.nowProvider ?? (() => new Date()))();
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'epl');
  if (subs.length === 0) {
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'epl',
      streamKey: 'epl:digest',
      label: 'scheduled EPL news digest',
      trackedTeams: 0,
      outcome: 'skipped',
      reason: 'no_tracked_teams',
    });
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const channelId = deps.settingsRepo.resolveNewsChannel(deps.guildId, 'epl');
  if (!channelId) {
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'epl',
      streamKey: 'epl:digest',
      label: 'scheduled EPL news digest',
      trackedTeams: subs.length,
      outcome: 'skipped',
      reason: 'no_target_channel',
    });
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const window = getStreamReportWindow(deps.newsRepo, deps.guildId, 'epl:digest', 'digest', now);
  const fetchEspn = deps.fetchTeamNews ?? ((teamId: string) => fetchEplTeamNews(teamId, 8));
  const fetchGoogle = deps.fetchGoogleNews ?? ((teamName: string) => fetchEplGoogleNewsRss(teamName, 20));

  let espnSuccess = 0;
  let espnErr: unknown;
  const espnPerSub = await fetchTeamBatch(subs, async (sub) => {
    try {
      const items = await fetchEspn(sub.externalTeamId);
      espnSuccess += 1;
      return items;
    } catch (err: unknown) {
      espnErr = err;
      deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching EPL team news');
      return [];
    }
  });

  if (espnSuccess > 0) {
    deps.watchdog?.recordSuccess('espn-epl-news');
  } else if (espnErr !== undefined) {
    await deps.watchdog?.recordFailure('espn-epl-news', espnErr);
  }

  const sections: EplNewsDigestTeamSection[] = [];
  const itemsToMark: Array<{ itemKeys: string[]; publishedAt: string }> = [];
  const unseenKeys = newsFilter('epl', deps.newsRepo, window);

  let googleAttempted = false;
  let googleSuccess = 0;
  let googleErr: unknown;
  const articles = await fetchTeamBatch(subs, async (sub, i) => {
    const espnItems = espnPerSub[i] ?? [];
    const freshEspnCount = espnItems.filter((item) =>
      isWithinReportWindow(item.publishedAt, window)
    ).length;
    if (freshEspnCount < MAX_ITEMS_PER_TEAM || deps.fetchGoogleNews) {
      googleAttempted = true;
      try {
        const googleItems = await fetchGoogle(sub.canonicalName);
        googleSuccess += 1;
        return [...espnItems, ...googleItems];
      } catch (err: unknown) {
        googleErr = err;
        deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching EPL Google News RSS');
        return espnItems;
      }
    }

    return espnItems;
  });

  if (googleAttempted) {
    if (googleSuccess > 0) {
      deps.watchdog?.recordSuccess('epl-google-news-rss');
    } else if (googleErr !== undefined) {
      await deps.watchdog?.recordFailure('epl-google-news-rss', googleErr);
    }
  }

  for (const [i, sub] of subs.entries()) {
    const spoilerShieldActive = deps.matchRepo.hasRecentMatchWithinHours(
      'epl',
      sub.externalTeamId,
      24,
      now
    );

    const sortedArticles = sortByPublishedAtDesc(articles[i]!);
    const unseen: EplNewsItem[] = [];
    for (const item of sortedArticles) {
      if (unseen.length >= MAX_ITEMS_PER_TEAM) break;
      const keys = unseenKeys(item);
      if (!keys) continue;
      unseen.push(item);
      itemsToMark.push({ itemKeys: keys, publishedAt: item.publishedAt });
    }

    if (unseen.length > 0) {
      sections.push({
        teamId: sub.externalTeamId,
        teamName: sub.canonicalName,
        spoilerShieldActive,
        items: unseen,
      });
    }
  }

  if (itemsToMark.length === 0) {
    const fetchSucceeded = espnSuccess > 0 || googleSuccess > 0;
    if (fetchSucceeded) {
      deps.newsRepo.recordReportRun(deps.guildId, 'epl:digest', now, false);
    }
    deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'epl',
      streamKey: 'epl:digest',
      label: 'scheduled EPL news digest',
      trackedTeams: subs.length,
      channelId,
      window,
      outcome: 'completed',
      sent: false,
      itemCount: 0,
      fetchSucceeded,
    });
    return { sent: false, channelId, itemCount: 0 };
  }

  const embeds = buildEplNewsDigestEmbeds({
    generatedAt: now,
    windowStart: new Date(window.startMs),
    sections,
  });
  for (const embed of embeds) {
    await deps.dispatcher.sendEmbed(channelId, embed);
  }

  deps.newsRepo.markSeenMany(
    itemsToMark.map((item) => ({
      itemKeys: item.itemKeys,
      category: 'epl_news',
      publishedAt: item.publishedAt,
    })),
    now
  );
  deps.newsRepo.recordReportRun(deps.guildId, 'epl:digest', now, true);
  deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);

  logNewsRunResult({
    logger: deps.logger,
    guildId: deps.guildId,
    league: 'epl',
    streamKey: 'epl:digest',
    label: 'scheduled EPL news digest',
    trackedTeams: subs.length,
    channelId,
    window,
    outcome: 'completed',
    sent: true,
    itemCount: itemsToMark.length,
    embeds: embeds.length,
  });

  return { sent: true, channelId, itemCount: itemsToMark.length };
}

export async function runEplTransferWatch(
  deps: Omit<EplNewsDigestDeps, 'matchRepo'> & { matchRepo?: MatchRepository }
): Promise<EplNewsDigestRunResult> {
  const now = (deps.nowProvider ?? (() => new Date()))();
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'epl');
  if (subs.length === 0) {
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'epl',
      streamKey: 'epl:transfer_watch',
      label: 'hourly EPL confirmed transfer & signing watch',
      trackedTeams: 0,
      outcome: 'skipped',
      reason: 'no_tracked_teams',
    });
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const channelId = deps.settingsRepo.resolveNewsChannel(deps.guildId, 'epl');
  if (!channelId) {
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'epl',
      streamKey: 'epl:transfer_watch',
      label: 'hourly EPL confirmed transfer & signing watch',
      trackedTeams: subs.length,
      outcome: 'skipped',
      reason: 'no_target_channel',
    });
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const window = getStreamReportWindow(
    deps.newsRepo,
    deps.guildId,
    'epl:transfer_watch',
    'hourly_watch',
    now
  );
  const fetchTransfers = deps.fetchConfirmedTransfers ?? (() => fetchEplConfirmedTransfers(50));
  const fetchGoogle = deps.fetchGoogleNews ?? ((teamName: string) => fetchEplGoogleNewsRss(teamName, 20));
  const fetchLeagueTransfers =
    deps.fetchLeagueTransferNews ??
    (deps.fetchGoogleNews ? async (): Promise<EplNewsItem[]> => [] : () => fetchEplLeagueTransferNewsRss(30));

  let espnSuccess = 0;
  let googleSuccess = 0;
  let googleErr: unknown;
  const [espnTransfers, leagueGoogleRaw, teamMoves] = await Promise.all([
    fetchTransfers()
      .then((items) => {
        espnSuccess += 1;
        deps.watchdog?.recordSuccess('espn-epl-news');
        return items;
      })
      .catch(async (err: unknown): Promise<EplNewsItem[]> => {
        deps.logger.warn({ err }, 'Failed fetching ESPN EPL confirmed transfers');
        await deps.watchdog?.recordFailure('espn-epl-news', err);
        return [];
      }),
    fetchLeagueTransfers()
      .then((items) => {
        if (!deps.fetchGoogleNews || deps.fetchLeagueTransferNews) {
          googleSuccess += 1;
        }
        return items.filter((item) => isConfirmedEplTransferHeadline(item.headline));
      })
      .catch((err: unknown): EplNewsItem[] => {
        googleErr = err;
        deps.logger.warn({ err }, 'Failed fetching league-wide EPL transfer Google News RSS');
        return [];
      }),
    fetchTeamBatch(subs, async (sub) => {
      try {
        const googleItems = await fetchGoogle(sub.canonicalName);
        googleSuccess += 1;
        return googleItems.filter((item) => isConfirmedEplTransferHeadline(item.headline));
      } catch (err: unknown) {
        googleErr = err;
        deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching EPL Google News RSS');
        return [];
      }
    }),
  ]);

  if (googleSuccess > 0) {
    deps.watchdog?.recordSuccess('epl-google-news-rss');
  } else if (googleErr !== undefined) {
    await deps.watchdog?.recordFailure('epl-google-news-rss', googleErr);
  }

  const unseenKeys = newsFilter('epl', deps.newsRepo, window);
  const itemsToMark: Array<{ itemKeys: string[]; publishedAt: string }> = [];

  const sortedEspnTransfers = sortByPublishedAtDesc(espnTransfers);
  const leagueTransfers: EplNewsItem[] = [];
  for (const item of sortedEspnTransfers) {
    const keys = unseenKeys(item);
    if (!keys) continue;
    leagueTransfers.push(item);
    itemsToMark.push({ itemKeys: keys, publishedAt: item.publishedAt });
  }

  const teamSections: EplNewsDigestTeamSection[] = [];

  for (const [i, sub] of subs.entries()) {
    const sortedMoves = sortByPublishedAtDesc(teamMoves[i]!);
    const unseen: EplNewsItem[] = [];
    for (const item of sortedMoves) {
      if (unseen.length >= MAX_ITEMS_PER_TEAM) break;
      const keys = unseenKeys(item);
      if (!keys) continue;
      unseen.push(item);
      itemsToMark.push({ itemKeys: keys, publishedAt: item.publishedAt });
    }

    if (unseen.length > 0) {
      teamSections.push({
        teamId: sub.externalTeamId,
        teamName: sub.canonicalName,
        spoilerShieldActive: false,
        items: unseen,
      });
    }
  }

  const sortedLeagueGoogle = sortByPublishedAtDesc(leagueGoogleRaw);
  for (const item of sortedLeagueGoogle) {
    const keys = unseenKeys(item);
    if (!keys) continue;
    leagueTransfers.push(item);
    itemsToMark.push({ itemKeys: keys, publishedAt: item.publishedAt });
  }

  if (itemsToMark.length === 0) {
    const fetchSucceeded = espnSuccess > 0 || googleSuccess > 0;
    if (fetchSucceeded) {
      deps.newsRepo.recordReportRun(deps.guildId, 'epl:transfer_watch', now, false);
    }
    deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'epl',
      streamKey: 'epl:transfer_watch',
      label: 'hourly EPL confirmed transfer & signing watch',
      trackedTeams: subs.length,
      channelId,
      window,
      outcome: 'completed',
      sent: false,
      itemCount: 0,
      fetchSucceeded,
    });
    return { sent: false, channelId, itemCount: 0 };
  }

  const embeds = buildEplTransferWatchEmbeds({
    generatedAt: now,
    windowStart: new Date(window.startMs),
    leagueTransfers,
    teamSections,
  });
  for (const embed of embeds) {
    await deps.dispatcher.sendEmbed(channelId, embed);
  }

  deps.newsRepo.markSeenMany(
    itemsToMark.map((item) => ({
      itemKeys: item.itemKeys,
      category: 'epl_transfer',
      publishedAt: item.publishedAt,
    })),
    now
  );
  deps.newsRepo.recordReportRun(deps.guildId, 'epl:transfer_watch', now, true);
  deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);

  logNewsRunResult({
    logger: deps.logger,
    guildId: deps.guildId,
    league: 'epl',
    streamKey: 'epl:transfer_watch',
    label: 'hourly EPL confirmed transfer & signing watch',
    trackedTeams: subs.length,
    channelId,
    window,
    outcome: 'completed',
    sent: true,
    itemCount: itemsToMark.length,
    embeds: embeds.length,
  });

  return { sent: true, channelId, itemCount: itemsToMark.length };
}
