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
  fetchCs2GoogleNewsRss,
  fetchCs2HltvRss,
  fetchCs2LeagueRosterNewsRss,
  filterCs2NewsForTeam,
  isConfirmedCs2RosterMove,
  type Cs2NewsItem,
} from '../providers/cs2/newsProvider.js';

const CS2_EMBED_COLOR = LEAGUE_BRANDING.cs2.color;
const SERIES_SCORE_PATTERN = /\b\d+\s*[-–:]\s*\d+\b/;
const MATCH_RESULT_VERB_PATTERN = /\b(beats?|defeats?|sweeps?|wins?\s+over|eliminates?|advances?\s+past)\b/i;
const MAX_ITEMS_PER_TEAM = 5;

export interface Cs2NewsDigestTeamSection {
  teamId: string;
  teamName: string;
  spoilerShieldActive: boolean;
  items: Cs2NewsItem[];
}

export interface Cs2NewsDigestPayload {
  generatedAt: Date;
  windowStart?: Date;
  sections: Cs2NewsDigestTeamSection[];
  leagueItems?: Cs2NewsItem[];
}

export interface Cs2NewsDigestDeps {
  guildId: string;
  subRepo: SubscriptionRepository;
  matchRepo: MatchRepository;
  settingsRepo: SettingsRepository;
  newsRepo: NewsRepository;
  dispatcher: EmbedSender;
  logger: AppLogger;
  watchdog?: HealthWatchdog;
  fetchHltvRss?: () => Promise<Cs2NewsItem[]>;
  fetchGoogleNews?: (teamName: string) => Promise<Cs2NewsItem[]>;
  fetchLeagueRosterNews?: () => Promise<Cs2NewsItem[]>;
  nowProvider?: () => Date;
}

export interface Cs2NewsDigestRunResult {
  sent: boolean;
  channelId: string | null;
  itemCount: number;
}

export function applyCs2NewsSpoilerShield(headline: string, hasRecentMatch: boolean): string {
  const clean = headline.replace(/\|\|/g, '').trim();
  if (!clean) return clean;
  const hasExplicitResult =
    SERIES_SCORE_PATTERN.test(clean) || MATCH_RESULT_VERB_PATTERN.test(clean);
  return hasRecentMatch || hasExplicitResult ? `||${clean}||` : clean;
}

function buildSectionFields(
  sections: readonly Cs2NewsDigestTeamSection[]
): Array<{ name: string; value: string }> {
  const fields: Array<{ name: string; value: string }> = [];

  for (const section of sections) {
    const lines = section.items.map((item) => {
      const tag = item.source === 'hltv_rss' ? '[HLTV]' : '[News]';
      const safeHeadline = applyCs2NewsSpoilerShield(item.headline, section.spoilerShieldActive);
      return item.url
        ? `• **${tag}** ${safeHeadline} ([link](${item.url}))`
        : `• **${tag}** ${safeHeadline}`;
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

export function buildCs2NewsDigestEmbeds(payload: Cs2NewsDigestPayload): EmbedBuilder[] {
  const branding = LEAGUE_BRANDING.cs2;
  const fields = buildSectionFields(payload.sections);
  const tsLabel = formatHktTimestampLabel(payload.generatedAt);
  const windowLabel = payload.windowStart
    ? `${formatHktTimestampLabel(payload.windowStart)} → ${tsLabel}`
    : tsLabel;

  return paginateEmbedFields((pageIndex) => {
    const pageSuffix = pageIndex > 0 ? ` (Page ${pageIndex + 1})` : '';
    return new EmbedBuilder()
      .setColor(CS2_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [CS2] Scheduled Digest — Team News & RSS${pageSuffix}`)
      .setDescription(
        `Scheduled update (${windowLabel}). Headlines within 24h of a match are spoiler-shielded.`
      )
      .setFooter({ text: 'CS2 Esports • Digest • 09:00 & 21:00 HKT' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

export function buildCs2RosterWatchEmbeds(payload: Cs2NewsDigestPayload): EmbedBuilder[] {
  const branding = LEAGUE_BRANDING.cs2;
  const fields = buildSectionFields(payload.sections);
  const leagueItems = payload.leagueItems ?? [];
  if (leagueItems.length > 0) {
    const lines = leagueItems.map((item) => {
      const tag = item.source === 'hltv_rss' ? '[HLTV]' : '[News]';
      const safeHeadline = applyCs2NewsSpoilerShield(item.headline, false);
      return item.url
        ? `• **${tag}** ${safeHeadline} ([link](${item.url}))`
        : `• **${tag}** ${safeHeadline}`;
    });
    chunkFieldLines(lines).forEach((value, idx) => {
      fields.push({
        name: idx === 0 ? 'CS2 — Confirmed Moves' : 'CS2 — Confirmed Moves (cont.)',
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
      .setColor(CS2_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [CS2] Confirmed Roster Moves & Signings${pageSuffix}`)
      .setDescription(`Hourly confirmed-facts update (${windowLabel}).`)
      .setFooter({ text: 'CS2 Esports • Hourly Roster Watch' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

async function collectCs2TeamSections(
  deps: Cs2NewsDigestDeps,
  subs: TeamSubscription[],
  factsOnly: boolean,
  window: NewsReportWindow
): Promise<{
  sections: Cs2NewsDigestTeamSection[];
  leagueItems: Cs2NewsItem[];
  itemsToMark: Array<{ itemKeys: string[]; publishedAt: string }>;
  fetchSucceeded: boolean;
}> {
  const fetchHltv = deps.fetchHltvRss ?? (() => fetchCs2HltvRss(30));
  const fetchGoogle =
    deps.fetchGoogleNews ?? ((teamName: string) => fetchCs2GoogleNewsRss(teamName, 20));
  const shouldFetchLeague = factsOnly && (Boolean(deps.fetchLeagueRosterNews) || !deps.fetchGoogleNews);
  const fetchLeague = deps.fetchLeagueRosterNews ?? (() => fetchCs2LeagueRosterNewsRss(30));

  let hltvSuccess = false;
  let gnewsSuccessCount = 0;
  let gnewsLastErr: unknown;

  const [hltvItems, perSubGoogle, leagueGoogleRaw] = await Promise.all([
    fetchHltv()
      .then((items) => {
        hltvSuccess = true;
        deps.watchdog?.recordSuccess('cs2-hltv-rss');
        return items;
      })
      .catch(async (err: unknown): Promise<Cs2NewsItem[]> => {
        deps.logger.warn({ err }, 'Failed fetching HLTV RSS feed');
        await deps.watchdog?.recordFailure('cs2-hltv-rss', err);
        return [];
      }),
    fetchTeamBatch(subs, async (sub) => {
      try {
        const raw = await fetchGoogle(sub.canonicalName);
        gnewsSuccessCount += 1;
        return raw;
      } catch (err: unknown) {
        gnewsLastErr = err;
        deps.logger.warn(
          { err, teamId: sub.externalTeamId },
          'Failed fetching CS2 Google News RSS'
        );
        return [];
      }
    }),
    shouldFetchLeague
      ? fetchLeague()
          .then((items) => {
            gnewsSuccessCount += 1;
            return items;
          })
          .catch((err: unknown): Cs2NewsItem[] => {
            gnewsLastErr = err;
            deps.logger.warn({ err }, 'Failed fetching league-wide CS2 roster Google News RSS');
            return [];
          })
      : Promise.resolve<Cs2NewsItem[]>([]),
  ]);

  if (gnewsSuccessCount > 0) {
    deps.watchdog?.recordSuccess('cs2-google-news-rss');
  } else if (gnewsLastErr !== undefined) {
    await deps.watchdog?.recordFailure('cs2-google-news-rss', gnewsLastErr);
  }

  const sections: Cs2NewsDigestTeamSection[] = [];
  const itemsToMark: Array<{ itemKeys: string[]; publishedAt: string }> = [];
  const unseenKeys = newsFilter('cs2', deps.newsRepo, window);
  const now = new Date(window.endMs);

  for (let i = 0; i < subs.length; i += 1) {
    const sub = subs[i]!;
    const spoilerShieldActive = factsOnly
      ? false
      : deps.matchRepo.hasRecentMatchWithinHours('cs2', sub.externalTeamId, 24, now);

    const teamHltv = filterCs2NewsForTeam(hltvItems, sub.canonicalName);
    const combinedRaw = sortByPublishedAtDesc([...teamHltv, ...(perSubGoogle[i] ?? [])]);
    const filtered = factsOnly
      ? combinedRaw.filter((item) => isConfirmedCs2RosterMove(item.headline))
      : combinedRaw;

    const unseen: Cs2NewsItem[] = [];
    for (const item of filtered) {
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

  const leagueItems: Cs2NewsItem[] = [];
  if (factsOnly) {
    const leagueCandidates = sortByPublishedAtDesc(
      [...hltvItems, ...leagueGoogleRaw].filter((item) => isConfirmedCs2RosterMove(item.headline))
    );
    for (const item of leagueCandidates) {
      const keys = unseenKeys(item);
      if (!keys) continue;
      leagueItems.push(item);
      itemsToMark.push({ itemKeys: keys, publishedAt: item.publishedAt });
    }
  }

  return { sections, leagueItems, itemsToMark, fetchSucceeded: hltvSuccess || gnewsSuccessCount > 0 };
}

export function runCs2NewsDigest(deps: Cs2NewsDigestDeps) {
  return runCs2Batch(deps, false);
}

export function runCs2RosterWatch(deps: Cs2NewsDigestDeps) {
  return runCs2Batch(deps, true);
}

async function runCs2Batch(
  deps: Cs2NewsDigestDeps,
  factsOnly: boolean
): Promise<Cs2NewsDigestRunResult> {
  const now = (deps.nowProvider ?? (() => new Date()))();
  const streamKey = factsOnly ? 'cs2:roster_watch' : 'cs2:digest';
  const label = factsOnly ? 'hourly CS2 confirmed roster watch' : 'scheduled CS2 news digest';
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'cs2');
  if (subs.length === 0) {
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'cs2',
      streamKey,
      label,
      trackedTeams: 0,
      outcome: 'skipped',
      reason: 'no_tracked_teams',
    });
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const channelId = deps.settingsRepo.resolveNewsChannel(deps.guildId, 'cs2');
  if (!channelId) {
    logNewsRunResult({
      logger: deps.logger,
      guildId: deps.guildId,
      league: 'cs2',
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
  const { sections, leagueItems, itemsToMark, fetchSucceeded } = await collectCs2TeamSections(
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
      league: 'cs2',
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

  const buildEmbeds = factsOnly ? buildCs2RosterWatchEmbeds : buildCs2NewsDigestEmbeds;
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
      category: factsOnly ? 'cs2_roster' : 'cs2_news',
      publishedAt: item.publishedAt,
    })),
    now
  );
  deps.newsRepo.recordReportRun(deps.guildId, streamKey, now, true);
  deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);

  logNewsRunResult({
    logger: deps.logger,
    guildId: deps.guildId,
    league: 'cs2',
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
