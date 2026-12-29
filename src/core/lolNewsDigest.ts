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
import { SEEN_NEWS_RETENTION_DAYS, type NewsReportWindow } from './newsDedup.js';
import type { TeamSubscription } from '../domain/types.js';
import type { MatchRepository } from '../db/matches.js';
import type { NewsRepository } from '../db/news.js';
import type { SettingsRepository } from '../db/repositories.js';
import type { SubscriptionRepository } from '../db/subscriptions.js';
import {
  fetchLolGoogleNewsRss,
  fetchLolLeagueRosterNewsRss,
  isConfirmedLolRosterMove,
  type LolNewsItem,
} from '../providers/lol/newsProvider.js';

const LOL_EMBED_COLOR = LEAGUE_BRANDING.lol.color;
const SERIES_SCORE_PATTERN = /\b[0-3]\s*[-–:]\s*[0-3]\b/;
const MATCH_RESULT_VERB_PATTERN = /\b(beats?|defeats?|sweeps?|wins?\s+over|eliminates?|advances?\s+past)\b/i;
const MAX_ITEMS_PER_TEAM = 5;

export interface LolNewsDigestTeamSection {
  teamId: string;
  teamName: string;
  spoilerShieldActive: boolean;
  items: LolNewsItem[];
}

export interface LolNewsDigestPayload {
  generatedAt: Date;
  windowStart?: Date;
  sections: LolNewsDigestTeamSection[];
  leagueItems?: LolNewsItem[];
}

export interface LolNewsDigestDeps {
  guildId: string;
  subRepo: SubscriptionRepository;
  matchRepo: MatchRepository;
  settingsRepo: SettingsRepository;
  newsRepo: NewsRepository;
  dispatcher: EmbedSender;
  logger: AppLogger;
  watchdog?: HealthWatchdog;
  fetchGoogleNews?: (teamName: string) => Promise<LolNewsItem[]>;
  fetchLeagueRosterNews?: () => Promise<LolNewsItem[]>;
  nowProvider?: () => Date;
}

export interface LolNewsDigestRunResult {
  sent: boolean;
  channelId: string | null;
  itemCount: number;
}

export function applyLolNewsSpoilerShield(headline: string, hasRecentMatch: boolean): string {
  const clean = headline.replace(/\|\|/g, '').trim();
  if (!clean) {
    return clean;
  }
  const hasExplicitResult =
    SERIES_SCORE_PATTERN.test(clean) || MATCH_RESULT_VERB_PATTERN.test(clean);
  return hasRecentMatch || hasExplicitResult ? `||${clean}||` : clean;
}

function buildSectionFields(
  sections: readonly LolNewsDigestTeamSection[]
): Array<{ name: string; value: string }> {
  const fields: Array<{ name: string; value: string }> = [];

  for (const section of sections) {
    const lines = section.items.map((item) => {
      const safeHeadline = applyLolNewsSpoilerShield(item.headline, section.spoilerShieldActive);
      return item.url
        ? `• **[News]** ${safeHeadline} ([link](${item.url}))`
        : `• **[News]** ${safeHeadline}`;
    });

    if (lines.length === 0) {
      continue;
    }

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

  return fields;
}

export function buildLolNewsDigestEmbeds(payload: LolNewsDigestPayload): EmbedBuilder[] {
  const branding = LEAGUE_BRANDING.lol;
  const fields = buildSectionFields(payload.sections);
  const tsLabel = formatHktTimestampLabel(payload.generatedAt);
  const windowLabel = payload.windowStart
    ? `${formatHktTimestampLabel(payload.windowStart)} → ${tsLabel}`
    : tsLabel;

  return paginateEmbedFields((pageIndex) => {
    const pageSuffix = pageIndex > 0 ? ` (Page ${pageIndex + 1})` : '';
    return new EmbedBuilder()
      .setColor(LOL_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [LoL] Scheduled Digest — Team News & RSS${pageSuffix}`)
      .setDescription(
        `Scheduled update (${windowLabel}). Headlines within 24h of a match are spoiler-shielded.`
      )
      .setFooter({ text: 'LoL Esports • Digest • 09:00 & 21:00 HKT' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

export function buildLolNewsDigestEmbed(payload: LolNewsDigestPayload): EmbedBuilder {
  return buildLolNewsDigestEmbeds(payload)[0]!;
}

export function buildLolTradeWatchEmbeds(payload: LolNewsDigestPayload): EmbedBuilder[] {
  const branding = LEAGUE_BRANDING.lol;
  const fields = buildSectionFields(payload.sections);
  const leagueItems = payload.leagueItems ?? [];
  if (leagueItems.length > 0) {
    const lines = leagueItems.map((item) => {
      const safeHeadline = applyLolNewsSpoilerShield(item.headline, false);
      return item.url
        ? `• **[News]** ${safeHeadline} ([link](${item.url}))`
        : `• **[News]** ${safeHeadline}`;
    });
    chunkFieldLines(lines).forEach((value, idx) => {
      fields.push({
        name:
          idx === 0 ? 'LoL Esports — Confirmed Moves' : 'LoL Esports — Confirmed Moves (cont.)',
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
      .setColor(LOL_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [LoL] Confirmed Roster Moves & Signings${pageSuffix}`)
      .setDescription(`Hourly confirmed-facts update (${windowLabel}).`)
      .setFooter({ text: 'LoL Esports • Hourly Roster Watch' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

async function collectLolTeamSections(
  deps: LolNewsDigestDeps,
  subs: TeamSubscription[],
  factsOnly: boolean,
  window: NewsReportWindow
): Promise<{
  sections: LolNewsDigestTeamSection[];
  leagueItems: LolNewsItem[];
  itemsToMark: Array<{ itemKeys: string[]; publishedAt: string }>;
  fetchSucceeded: boolean;
}> {
  const fetchGoogle = deps.fetchGoogleNews ?? ((teamName: string) => fetchLolGoogleNewsRss(teamName, 20));
  const shouldFetchLeague = factsOnly && (Boolean(deps.fetchLeagueRosterNews) || !deps.fetchGoogleNews);
  const fetchLeague = deps.fetchLeagueRosterNews ?? (() => fetchLolLeagueRosterNewsRss(30));
  let successCount = 0;
  let lastErr: unknown;

  const [perSubCandidates, leagueRaw] = await Promise.all([
    fetchTeamBatch(subs, async (sub) => {
      try {
        const rawGoogle = await fetchGoogle(sub.canonicalName);
        successCount += 1;
        return factsOnly
          ? rawGoogle.filter((item) => isConfirmedLolRosterMove(item.headline))
          : rawGoogle;
      } catch (err: unknown) {
        lastErr = err;
        deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching LoL Google News RSS');
        return [];
      }
    }),
    shouldFetchLeague
      ? fetchLeague()
          .then((items) => {
            successCount += 1;
            return items.filter((item) => isConfirmedLolRosterMove(item.headline));
          })
          .catch((err: unknown): LolNewsItem[] => {
            lastErr = err;
            deps.logger.warn({ err }, 'Failed fetching league-wide LoL roster Google News RSS');
            return [];
          })
      : Promise.resolve<LolNewsItem[]>([]),
  ]);

  if (successCount > 0) {
    deps.watchdog?.recordSuccess('lol-google-news-rss');
  } else if (lastErr !== undefined) {
    await deps.watchdog?.recordFailure('lol-google-news-rss', lastErr);
  }

  const sections: LolNewsDigestTeamSection[] = [];
  const itemsToMark: Array<{ itemKeys: string[]; publishedAt: string }> = [];
  const unseenKeys = newsFilter('lol', deps.newsRepo, window);
  const now = new Date(window.endMs);

  for (let i = 0; i < subs.length; i += 1) {
    const sub = subs[i]!;
    const spoilerShieldActive = factsOnly
      ? false
      : deps.matchRepo.hasRecentMatchWithinHours('lol', sub.externalTeamId, 24, now);

    const combined = sortByPublishedAtDesc(perSubCandidates[i] ?? []);
    const unseen: LolNewsItem[] = [];
    for (const item of combined) {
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

  const leagueItems: LolNewsItem[] = [];
  if (factsOnly) {
    const sortedLeague = sortByPublishedAtDesc(leagueRaw);
    for (const item of sortedLeague) {
      const keys = unseenKeys(item);
      if (!keys) continue;
      leagueItems.push(item);
      itemsToMark.push({ itemKeys: keys, publishedAt: item.publishedAt });
    }
  }

  return { sections, leagueItems, itemsToMark, fetchSucceeded: successCount > 0 };
}

export function runLolNewsDigest(deps: LolNewsDigestDeps) {
  return runLolBatch(deps, false);
}

export function runLolTradeWatch(deps: LolNewsDigestDeps) {
  return runLolBatch(deps, true);
}

async function runLolBatch(deps: LolNewsDigestDeps, factsOnly: boolean): Promise<LolNewsDigestRunResult> {
  const now = (deps.nowProvider ?? (() => new Date()))();
  const streamKey = factsOnly ? 'lol:trade_watch' : 'lol:digest';
  const label = factsOnly ? 'hourly LoL confirmed roster watch' : 'scheduled LoL news digest';
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'lol');
  if (subs.length === 0) {
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'lol',
      streamKey,
      label,
      trackedTeams: 0,
      outcome: 'skipped',
      reason: 'no_tracked_teams',
    });
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const channelId = deps.settingsRepo.resolveNewsChannel(deps.guildId, 'lol');
  if (!channelId) {
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'lol',
      streamKey,
      label,
      trackedTeams: subs.length,
      outcome: 'skipped',
      reason: 'no_target_channel',
    });
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const mode = factsOnly ? 'hourly_watch' : 'digest';
  const window = getStreamReportWindow(deps.newsRepo, deps.guildId, streamKey, mode, now);
  const { sections, leagueItems, itemsToMark, fetchSucceeded } = await collectLolTeamSections(
    deps,
    subs,
    factsOnly,
    window
  );

  if (itemsToMark.length === 0) {
    if (fetchSucceeded) {
      deps.newsRepo.recordReportRun(deps.guildId, streamKey, now, false);
    }
    deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'lol',
      streamKey,
      label,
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

  const buildEmbeds = factsOnly ? buildLolTradeWatchEmbeds : buildLolNewsDigestEmbeds;
  const embeds = buildEmbeds({
    generatedAt: now,
    windowStart: new Date(window.startMs),
    sections,
    ...(factsOnly ? { leagueItems } : {}),
  });
  for (const embed of embeds) {
    await deps.dispatcher.sendEmbed(channelId, embed);
  }

  deps.newsRepo.markSeenMany(
    itemsToMark.map((item) => ({
      itemKeys: item.itemKeys,
      category: factsOnly ? 'lol_trade' : 'lol_news',
      publishedAt: item.publishedAt,
    })),
    now
  );
  deps.newsRepo.recordReportRun(deps.guildId, streamKey, now, true);
  deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);

  logNewsRunResult({
    logger: deps.logger,
    guildId: deps.guildId,
    league: 'lol',
    streamKey,
    label,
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
