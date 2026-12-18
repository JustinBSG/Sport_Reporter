import { EmbedBuilder } from 'discord.js';
import { chunkFieldLines, paginateEmbedFields } from './embedChunker.js';
import type { HealthWatchdog } from './healthWatchdog.js';
import { LEAGUE_BRANDING } from './leagueBranding.js';
import type { AppLogger } from './logger.js';
import type { EmbedSender } from './matchEvaluator.js';
import { formatHktTimestampLabel } from './nbaNewsDigest.js';
import {
  buildNewsFingerprintKeys,
  isWithinFreshnessWindow,
  MAX_NEWS_AGE_DAYS,
  SEEN_NEWS_RETENTION_DAYS,
} from './newsDedup.js';
import type { MatchRepository } from '../db/matches.js';
import type { NewsRepository } from '../db/news.js';
import type { SettingsRepository } from '../db/repositories.js';
import type { SubscriptionRepository } from '../db/subscriptions.js';
import {
  fetchEplConfirmedTransfers,
  fetchEplGoogleNewsRss,
  fetchEplTeamNews,
  fetchSoccerSubredditNewRss,
  filterEplNewsForTeam,
  isConfirmedEplTransferHeadline,
  isHttp429Error,
  isSoccerRedditOnCooldown,
  markSoccerRedditRateLimited,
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
  sections: EplNewsDigestTeamSection[];
}

export interface EplTransferWatchPayload {
  generatedAt: Date;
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
  fetchSubredditRss?: () => Promise<EplNewsItem[]>;
  fetchGoogleNews?: (teamName: string) => Promise<EplNewsItem[]>;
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
  const tag =
    item.source === 'reddit'
      ? '**[Reddit]** '
      : item.source === 'google_news'
        ? '**[News]** '
        : '';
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
  return paginateEmbedFields((pageIndex) => {
    const pageSuffix = pageIndex > 0 ? ` (Page ${pageIndex + 1})` : '';
    return new EmbedBuilder()
      .setColor(EPL_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [EPL] Scheduled Digest — Team News & Community RSS${pageSuffix}`)
      .setDescription(
        `Scheduled update (${tsLabel}). Articles within 24h of kickoff are spoiler-shielded.`
      )
      .setFooter({ text: 'English Premier League • Digest • 09:00 & 21:00 HKT' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

export function buildEplTransferWatchEmbeds(payload: EplTransferWatchPayload): EmbedBuilder[] {
  const branding = LEAGUE_BRANDING.epl;
  const fields: Array<{ name: string; value: string }> = [];

  if (payload.leagueTransfers.length > 0) {
    const lines = payload.leagueTransfers.map((item) => formatNewsLine(item, false));
    chunkFieldLines(lines).forEach((value, idx) => {
      fields.push({
        name:
          idx === 0 ? 'Premier League — Confirmed Moves (ESPN)' : 'Premier League — Confirmed Moves (cont.)',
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
  return paginateEmbedFields((pageIndex) => {
    const pageSuffix = pageIndex > 0 ? ` (Page ${pageIndex + 1})` : '';
    return new EmbedBuilder()
      .setColor(EPL_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [EPL] Confirmed Transfers & Signings${pageSuffix}`)
      .setDescription(`Hourly confirmed-facts update (${tsLabel}).`)
      .setFooter({ text: 'English Premier League • Hourly Transfer Watch' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

async function fetchSoccerSubredditSingleCallSafely(
  deps: Pick<EplNewsDigestDeps, 'logger' | 'watchdog' | 'fetchSubredditRss'>,
  now: Date
): Promise<EplNewsItem[]> {
  if (isSoccerRedditOnCooldown(now)) {
    deps.logger.info('Skipping EPL Reddit RSS poll during HTTP 429 cooldown');
    return [];
  }

  const fetchSubreddit = deps.fetchSubredditRss ?? (() => fetchSoccerSubredditNewRss(25));
  try {
    const items = await fetchSubreddit();
    deps.watchdog?.recordSuccess('epl-reddit-rss');
    return items;
  } catch (err: unknown) {
    if (isHttp429Error(err)) {
      markSoccerRedditRateLimited(now);
      deps.logger.warn(
        { err },
        'EPL Reddit r/soccer RSS hit HTTP 429; activating 2h cooldown and alerting health channel'
      );
      await deps.watchdog?.recordFailure('epl-reddit-rss', err, { immediateOn429: true });
    } else {
      deps.logger.warn({ err }, 'Failed fetching EPL Reddit r/soccer RSS');
    }
    return [];
  }
}

export async function runEplNewsDigest(deps: EplNewsDigestDeps): Promise<EplNewsDigestRunResult> {
  const now = (deps.nowProvider ?? (() => new Date()))();
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'epl');
  if (subs.length === 0) {
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const channelId = deps.settingsRepo.resolveNewsChannel(deps.guildId, 'epl');
  if (!channelId) {
    deps.logger.warn({ guildId: deps.guildId }, 'Skipping EPL news digest: no target channel configured');
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const fetchEspn = deps.fetchTeamNews ?? ((teamId: string) => fetchEplTeamNews(teamId, 8));
  const fetchGoogle = deps.fetchGoogleNews ?? ((teamName: string) => fetchEplGoogleNewsRss(teamName, 5));

  const [espnPerSub, sharedRedditItems] = await Promise.all([
    Promise.all(
      subs.map((sub) =>
        fetchEspn(sub.externalTeamId).catch((err: unknown): EplNewsItem[] => {
          deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching EPL team news');
          return [];
        })
      )
    ),
    fetchSoccerSubredditSingleCallSafely(deps, now),
  ]);

  const sections: EplNewsDigestTeamSection[] = [];
  const itemsToMark: Array<{ itemKeys: string[]; publishedAt: string }> = [];
  const seenInRun = new Set<string>();

  for (let i = 0; i < subs.length; i += 1) {
    const sub = subs[i]!;
    const catalog = deps.subRepo.getCatalogTeam('epl', sub.externalTeamId);
    const aliases = catalog?.aliases ?? [];
    const espnItems = espnPerSub[i] ?? [];
    const redditForTeam = filterEplNewsForTeam(sharedRedditItems, sub.canonicalName, aliases);

    let combined: EplNewsItem[] = [...espnItems, ...redditForTeam];
    if (combined.length < MAX_ITEMS_PER_TEAM || deps.fetchGoogleNews) {
      const googleItems = await fetchGoogle(sub.canonicalName).catch((err: unknown): EplNewsItem[] => {
        deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching EPL Google News RSS');
        return [];
      });
      combined = [...combined, ...googleItems];
    }

    const spoilerShieldActive = deps.matchRepo.hasRecentMatchWithinHours(
      'epl',
      sub.externalTeamId,
      24,
      now
    );

    const unseen: EplNewsItem[] = [];
    for (const item of combined) {
      if (unseen.length >= MAX_ITEMS_PER_TEAM) break;
      if (!isWithinFreshnessWindow(item.publishedAt, now, MAX_NEWS_AGE_DAYS)) continue;
      const keys = buildNewsFingerprintKeys({
        league: 'epl',
        itemKey: item.itemKey,
        url: item.url,
        headline: item.headline,
      });
      if (keys.some((k) => seenInRun.has(k)) || deps.newsRepo.hasSeenAny(keys)) continue;
      for (const k of keys) seenInRun.add(k);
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
    deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);
    return { sent: false, channelId, itemCount: 0 };
  }

  const embeds = buildEplNewsDigestEmbeds({ generatedAt: now, sections });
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
  deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);

  deps.logger.info(
    { guildId: deps.guildId, channelId, itemCount: itemsToMark.length, embeds: embeds.length },
    'Dispatched scheduled EPL news digest'
  );

  return { sent: true, channelId, itemCount: itemsToMark.length };
}

export async function runEplTransferWatch(
  deps: Omit<EplNewsDigestDeps, 'matchRepo'> & { matchRepo?: MatchRepository }
): Promise<EplNewsDigestRunResult> {
  const now = (deps.nowProvider ?? (() => new Date()))();
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'epl');
  if (subs.length === 0) {
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const channelId = deps.settingsRepo.resolveNewsChannel(deps.guildId, 'epl');
  if (!channelId) {
    deps.logger.warn(
      { guildId: deps.guildId },
      'Skipping EPL transfer watch: no target channel configured'
    );
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const fetchTransfers = deps.fetchConfirmedTransfers ?? (() => fetchEplConfirmedTransfers(50));
  const fetchGoogle = deps.fetchGoogleNews ?? ((teamName: string) => fetchEplGoogleNewsRss(teamName, 5));

  const [espnTransfers, sharedRedditItems] = await Promise.all([
    fetchTransfers().catch((err: unknown): EplNewsItem[] => {
      deps.logger.warn({ err }, 'Failed fetching ESPN EPL confirmed transfers');
      return [];
    }),
    fetchSoccerSubredditSingleCallSafely(deps, now),
  ]);

  const seenInRun = new Set<string>();
  const itemsToMark: Array<{ itemKeys: string[]; publishedAt: string }> = [];

  const leagueTransfers: EplNewsItem[] = [];
  for (const item of espnTransfers) {
    if (!isWithinFreshnessWindow(item.publishedAt, now, MAX_NEWS_AGE_DAYS)) continue;
    const keys = buildNewsFingerprintKeys({
      league: 'epl',
      itemKey: item.itemKey,
      url: item.url,
      headline: item.headline,
    });
    if (keys.some((k) => seenInRun.has(k)) || deps.newsRepo.hasSeenAny(keys)) continue;
    for (const k of keys) seenInRun.add(k);
    leagueTransfers.push(item);
    itemsToMark.push({ itemKeys: keys, publishedAt: item.publishedAt });
  }

  const teamSections: EplNewsDigestTeamSection[] = [];
  for (const sub of subs) {
    const catalog = deps.subRepo.getCatalogTeam('epl', sub.externalTeamId);
    const aliases = catalog?.aliases ?? [];
    const redditConfirmed = filterEplNewsForTeam(sharedRedditItems, sub.canonicalName, aliases).filter(
      (item) => isConfirmedEplTransferHeadline(item.headline)
    );

    let candidates = redditConfirmed;
    if (candidates.length === 0 || deps.fetchGoogleNews) {
      const googleItems = await fetchGoogle(sub.canonicalName).catch((err: unknown): EplNewsItem[] => {
        deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching EPL Google News RSS');
        return [];
      });
      const googleConfirmed = googleItems.filter((item) =>
        isConfirmedEplTransferHeadline(item.headline)
      );
      candidates = [...candidates, ...googleConfirmed];
    }

    const unseen: EplNewsItem[] = [];
    for (const item of candidates) {
      if (unseen.length >= MAX_ITEMS_PER_TEAM) break;
      if (!isWithinFreshnessWindow(item.publishedAt, now, MAX_NEWS_AGE_DAYS)) continue;
      const keys = buildNewsFingerprintKeys({
        league: 'epl',
        itemKey: item.itemKey,
        url: item.url,
        headline: item.headline,
      });
      if (keys.some((k) => seenInRun.has(k)) || deps.newsRepo.hasSeenAny(keys)) continue;
      for (const k of keys) seenInRun.add(k);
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

  if (itemsToMark.length === 0) {
    deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);
    return { sent: false, channelId, itemCount: 0 };
  }

  const embeds = buildEplTransferWatchEmbeds({
    generatedAt: now,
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
  deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);

  deps.logger.info(
    { guildId: deps.guildId, channelId, itemCount: itemsToMark.length, embeds: embeds.length },
    'Dispatched hourly EPL confirmed transfer & signing update'
  );

  return { sent: true, channelId, itemCount: itemsToMark.length };
}
