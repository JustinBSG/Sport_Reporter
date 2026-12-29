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
  fetchValorantGoogleNewsRss,
  fetchValorantLeagueRosterNewsRss,
  isConfirmedValorantRosterMove,
  type ValorantNewsItem,
} from '../providers/valorant/newsProvider.js';

const VALORANT_EMBED_COLOR = LEAGUE_BRANDING.valorant.color;
const SERIES_SCORE_PATTERN = /\b\d+\s*[-–:]\s*\d+\b/;
const MATCH_RESULT_VERB_PATTERN = /\b(beats?|defeats?|sweeps?|wins?\s+over|eliminates?|advances?\s+past)\b/i;
const MAX_ITEMS_PER_TEAM = 5;

export interface ValorantNewsDigestTeamSection {
  teamId: string;
  teamName: string;
  spoilerShieldActive: boolean;
  items: ValorantNewsItem[];
}

export interface ValorantNewsDigestPayload {
  generatedAt: Date;
  windowStart?: Date;
  sections: ValorantNewsDigestTeamSection[];
  leagueItems?: ValorantNewsItem[];
}

export interface ValorantNewsDigestDeps {
  guildId: string;
  subRepo: SubscriptionRepository;
  matchRepo: MatchRepository;
  settingsRepo: SettingsRepository;
  newsRepo: NewsRepository;
  dispatcher: EmbedSender;
  logger: AppLogger;
  watchdog?: HealthWatchdog;
  fetchGoogleNews?: (teamName: string) => Promise<ValorantNewsItem[]>;
  fetchLeagueRosterNews?: () => Promise<ValorantNewsItem[]>;
  nowProvider?: () => Date;
}

export interface ValorantNewsDigestRunResult {
  sent: boolean;
  channelId: string | null;
  itemCount: number;
}

export function applyValorantNewsSpoilerShield(headline: string, hasRecentMatch: boolean): string {
  const clean = headline.replace(/\|\|/g, '').trim();
  if (!clean) return clean;
  const hasExplicitResult =
    SERIES_SCORE_PATTERN.test(clean) || MATCH_RESULT_VERB_PATTERN.test(clean);
  return hasRecentMatch || hasExplicitResult ? `||${clean}||` : clean;
}

function buildSectionFields(
  sections: readonly ValorantNewsDigestTeamSection[]
): Array<{ name: string; value: string }> {
  const fields: Array<{ name: string; value: string }> = [];

  for (const section of sections) {
    const lines = section.items.map((item) => {
      const safeHeadline = applyValorantNewsSpoilerShield(item.headline, section.spoilerShieldActive);
      return item.url
        ? `• **[News]** ${safeHeadline} ([link](${item.url}))`
        : `• **[News]** ${safeHeadline}`;
    });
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

  return fields;
}

export function buildValorantNewsDigestEmbeds(payload: ValorantNewsDigestPayload): EmbedBuilder[] {
  const branding = LEAGUE_BRANDING.valorant;
  const fields = buildSectionFields(payload.sections);
  const tsLabel = formatHktTimestampLabel(payload.generatedAt);
  const windowLabel = payload.windowStart
    ? `${formatHktTimestampLabel(payload.windowStart)} → ${tsLabel}`
    : tsLabel;

  return paginateEmbedFields((pageIndex) => {
    const pageSuffix = pageIndex > 0 ? ` (Page ${pageIndex + 1})` : '';
    return new EmbedBuilder()
      .setColor(VALORANT_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [Valorant] Scheduled Digest — Team News & RSS${pageSuffix}`)
      .setDescription(
        `Scheduled update (${windowLabel}). Headlines within 24h of a match are spoiler-shielded.`
      )
      .setFooter({ text: 'Valorant Esports • Digest • 09:00 & 21:00 HKT' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

export function buildValorantRosterWatchEmbeds(payload: ValorantNewsDigestPayload): EmbedBuilder[] {
  const branding = LEAGUE_BRANDING.valorant;
  const fields = buildSectionFields(payload.sections);
  const leagueItems = payload.leagueItems ?? [];
  if (leagueItems.length > 0) {
    const lines = leagueItems.map((item) => {
      const safeHeadline = applyValorantNewsSpoilerShield(item.headline, false);
      return item.url
        ? `• **[News]** ${safeHeadline} ([link](${item.url}))`
        : `• **[News]** ${safeHeadline}`;
    });
    chunkFieldLines(lines).forEach((value, idx) => {
      fields.push({
        name:
          idx === 0
            ? 'Valorant Esports — Confirmed Moves'
            : 'Valorant Esports — Confirmed Moves (cont.)',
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
      .setColor(VALORANT_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [Valorant] Confirmed Roster Moves & Signings${pageSuffix}`)
      .setDescription(`Hourly confirmed-facts update (${windowLabel}).`)
      .setFooter({ text: 'Valorant Esports • Hourly Roster Watch' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

async function collectValorantTeamSections(
  deps: ValorantNewsDigestDeps,
  subs: TeamSubscription[],
  factsOnly: boolean,
  window: NewsReportWindow
): Promise<{
  sections: ValorantNewsDigestTeamSection[];
  leagueItems: ValorantNewsItem[];
  itemsToMark: Array<{ itemKeys: string[]; publishedAt: string }>;
  fetchSucceeded: boolean;
}> {
  const fetchGoogle =
    deps.fetchGoogleNews ?? ((teamName: string) => fetchValorantGoogleNewsRss(teamName, 20));
  const shouldFetchLeague = factsOnly && (Boolean(deps.fetchLeagueRosterNews) || !deps.fetchGoogleNews);
  const fetchLeague = deps.fetchLeagueRosterNews ?? (() => fetchValorantLeagueRosterNewsRss(30));
  let successCount = 0;
  let lastErr: unknown;

  const [perSubCandidates, leagueRaw] = await Promise.all([
    fetchTeamBatch(subs, async (sub) => {
      try {
        const raw = await fetchGoogle(sub.canonicalName);
        successCount += 1;
        return factsOnly
          ? raw.filter((item) => isConfirmedValorantRosterMove(item.headline))
          : raw;
      } catch (err: unknown) {
        lastErr = err;
        deps.logger.warn(
          { err, teamId: sub.externalTeamId },
          'Failed fetching Valorant Google News RSS'
        );
        return [];
      }
    }),
    shouldFetchLeague
      ? fetchLeague()
          .then((items) => {
            successCount += 1;
            return items.filter((item) => isConfirmedValorantRosterMove(item.headline));
          })
          .catch((err: unknown): ValorantNewsItem[] => {
            lastErr = err;
            deps.logger.warn(
              { err },
              'Failed fetching league-wide Valorant roster Google News RSS'
            );
            return [];
          })
      : Promise.resolve<ValorantNewsItem[]>([]),
  ]);

  if (successCount > 0) {
    deps.watchdog?.recordSuccess('valorant-google-news-rss');
  } else if (lastErr !== undefined) {
    await deps.watchdog?.recordFailure('valorant-google-news-rss', lastErr);
  }

  const sections: ValorantNewsDigestTeamSection[] = [];
  const itemsToMark: Array<{ itemKeys: string[]; publishedAt: string }> = [];
  const unseenKeys = newsFilter('valorant', deps.newsRepo, window);
  const now = new Date(window.endMs);

  for (let i = 0; i < subs.length; i += 1) {
    const sub = subs[i]!;
    const spoilerShieldActive = factsOnly
      ? false
      : deps.matchRepo.hasRecentMatchWithinHours('valorant', sub.externalTeamId, 24, now);

    const combined = sortByPublishedAtDesc(perSubCandidates[i] ?? []);
    const unseen: ValorantNewsItem[] = [];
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

  const leagueItems: ValorantNewsItem[] = [];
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

export function runValorantNewsDigest(deps: ValorantNewsDigestDeps) {
  return runValorantBatch(deps, false);
}

export function runValorantRosterWatch(deps: ValorantNewsDigestDeps) {
  return runValorantBatch(deps, true);
}

async function runValorantBatch(
  deps: ValorantNewsDigestDeps,
  factsOnly: boolean
): Promise<ValorantNewsDigestRunResult> {
  const now = (deps.nowProvider ?? (() => new Date()))();
  const streamKey = factsOnly ? 'valorant:roster_watch' : 'valorant:digest';
  const label = factsOnly
    ? 'hourly Valorant confirmed roster watch'
    : 'scheduled Valorant news digest';
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'valorant');
  if (subs.length === 0) {
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'valorant',
      streamKey,
      label,
      trackedTeams: 0,
      outcome: 'skipped',
      reason: 'no_tracked_teams',
    });
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const channelId = deps.settingsRepo.resolveNewsChannel(deps.guildId, 'valorant');
  if (!channelId) {
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'valorant',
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
  const { sections, leagueItems, itemsToMark, fetchSucceeded } = await collectValorantTeamSections(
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
      league: 'valorant',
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

  const buildEmbeds = factsOnly ? buildValorantRosterWatchEmbeds : buildValorantNewsDigestEmbeds;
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
      category: factsOnly ? 'valorant_roster' : 'valorant_news',
      publishedAt: item.publishedAt,
    })),
    now
  );
  deps.newsRepo.recordReportRun(deps.guildId, streamKey, now, true);
  deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);

  logNewsRunResult({
    logger: deps.logger,
    guildId: deps.guildId,
    league: 'valorant',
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
