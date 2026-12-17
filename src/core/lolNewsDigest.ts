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
  fetchLolGoogleNewsRss,
  fetchLolSubredditNewRss,
  filterLolNewsForTeam,
  isConfirmedLolRosterMove,
  isHttp429Error,
  isRedditOnCooldown,
  markRedditRateLimited,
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
  sections: LolNewsDigestTeamSection[];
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
  fetchSubredditRss?: () => Promise<LolNewsItem[]>;
  fetchRedditNews?: (teamName: string, aliases: readonly string[]) => Promise<LolNewsItem[]>;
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
      const sourceTag = item.source === 'reddit' ? '[Reddit]' : '[News]';
      return item.url
        ? `• **${sourceTag}** ${safeHeadline} ([link](${item.url}))`
        : `• **${sourceTag}** ${safeHeadline}`;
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

  return paginateEmbedFields((pageIndex) => {
    const pageSuffix = pageIndex > 0 ? ` (Page ${pageIndex + 1})` : '';
    return new EmbedBuilder()
      .setColor(LOL_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [LoL] Scheduled Digest — Team News & Community RSS${pageSuffix}`)
      .setDescription(
        `Scheduled update (${tsLabel}). Headlines within 24h of a match are spoiler-shielded.`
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
  const tsLabel = formatHktTimestampLabel(payload.generatedAt);

  return paginateEmbedFields((pageIndex) => {
    const pageSuffix = pageIndex > 0 ? ` (Page ${pageIndex + 1})` : '';
    return new EmbedBuilder()
      .setColor(LOL_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [LoL] Confirmed Roster Moves & Signings${pageSuffix}`)
      .setDescription(`Hourly confirmed-facts update (${tsLabel}).`)
      .setFooter({ text: 'LoL Esports • Hourly Roster Watch' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

async function fetchSubredditSingleCallSafely(
  deps: Pick<LolNewsDigestDeps, 'logger' | 'watchdog' | 'fetchSubredditRss'>,
  now: Date
): Promise<LolNewsItem[]> {
  if (isRedditOnCooldown(now)) {
    deps.logger.info('Skipping LoL Reddit RSS poll during HTTP 429 cooldown');
    return [];
  }

  const fetchSubreddit = deps.fetchSubredditRss ?? (() => fetchLolSubredditNewRss(25));
  try {
    const items = await fetchSubreddit();
    deps.watchdog?.recordSuccess('lol-reddit-rss');
    return items;
  } catch (err: unknown) {
    if (isHttp429Error(err)) {
      markRedditRateLimited(now);
      deps.logger.warn(
        { err },
        'LoL Reddit RSS hit HTTP 429; activating 2h cooldown and alerting health channel'
      );
      await deps.watchdog?.recordFailure('lol-reddit-rss', err, { immediateOn429: true });
    } else {
      deps.logger.warn({ err }, 'Failed fetching LoL Reddit RSS');
    }
    return [];
  }
}

async function collectLolTeamSections(
  deps: LolNewsDigestDeps,
  now: Date,
  options: { factsOnly: boolean }
): Promise<{
  sections: LolNewsDigestTeamSection[];
  itemsToMark: Array<{ itemKeys: string[]; publishedAt: string }>;
}> {
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'lol');
  const fetchGoogle = deps.fetchGoogleNews ?? ((teamName: string) => fetchLolGoogleNewsRss(teamName, 5));

  // Primary direct short-URL feed: 1 single Reddit request across all subscribed teams (when not in 429 cooldown)
  const sharedRedditItems = deps.fetchRedditNews
    ? []
    : await fetchSubredditSingleCallSafely(deps, now);

  const perSubCandidates = await Promise.all(
    subs.map(async (sub) => {
      const catalog = deps.subRepo.getCatalogTeam('lol', sub.externalTeamId);
      const aliases = catalog?.aliases ?? [];

      const redditForTeam = deps.fetchRedditNews
        ? await deps.fetchRedditNews(sub.canonicalName, aliases).catch((err: unknown): LolNewsItem[] => {
            if (isHttp429Error(err)) {
              markRedditRateLimited(now);
              void deps.watchdog?.recordFailure('lol-reddit-rss', err, { immediateOn429: true });
            } else {
              deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching LoL Reddit RSS');
            }
            return [];
          })
        : filterLolNewsForTeam(sharedRedditItems, sub.canonicalName, aliases);

      const directFiltered = options.factsOnly
        ? redditForTeam.filter((item) => isConfirmedLolRosterMove(item.headline))
        : redditForTeam;

      // Only fall back to Google News RSS if direct Reddit feed returned fewer than MAX_ITEMS_PER_TEAM
      let googleItems: LolNewsItem[] = [];
      if (directFiltered.length < MAX_ITEMS_PER_TEAM || deps.fetchGoogleNews) {
        const rawGoogle = await fetchGoogle(sub.canonicalName).catch((err: unknown): LolNewsItem[] => {
          deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching LoL Google News RSS');
          return [];
        });
        googleItems = options.factsOnly
          ? rawGoogle.filter((item) => isConfirmedLolRosterMove(item.headline))
          : rawGoogle;
      }

      // Direct short URLs first, Google News fallback second
      return [...directFiltered, ...googleItems];
    })
  );

  const sections: LolNewsDigestTeamSection[] = [];
  const itemsToMark: Array<{ itemKeys: string[]; publishedAt: string }> = [];
  const seenInRun = new Set<string>();

  for (let i = 0; i < subs.length; i += 1) {
    const sub = subs[i]!;
    const spoilerShieldActive = options.factsOnly
      ? false
      : deps.matchRepo.hasRecentMatchWithinHours('lol', sub.externalTeamId, 24, now);

    const combined = perSubCandidates[i] ?? [];
    const unseen: LolNewsItem[] = [];
    for (const item of combined) {
      if (unseen.length >= MAX_ITEMS_PER_TEAM) break;
      if (!isWithinFreshnessWindow(item.publishedAt, now, MAX_NEWS_AGE_DAYS)) continue;
      const keys = buildNewsFingerprintKeys({
        league: 'lol',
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

  return { sections, itemsToMark };
}

export async function runLolNewsDigest(deps: LolNewsDigestDeps): Promise<LolNewsDigestRunResult> {
  const now = (deps.nowProvider ?? (() => new Date()))();
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'lol');
  if (subs.length === 0) {
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const channelId = deps.settingsRepo.resolveNewsChannel(deps.guildId, 'lol');
  if (!channelId) {
    deps.logger.warn({ guildId: deps.guildId }, 'Skipping LoL news digest: no target channel configured');
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const { sections, itemsToMark } = await collectLolTeamSections(deps, now, { factsOnly: false });

  if (itemsToMark.length === 0) {
    deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);
    return { sent: false, channelId, itemCount: 0 };
  }

  const embeds = buildLolNewsDigestEmbeds({ generatedAt: now, sections });
  for (const embed of embeds) {
    await deps.dispatcher.sendEmbed(channelId, embed);
  }

  deps.newsRepo.markSeenMany(
    itemsToMark.map((item) => ({
      itemKeys: item.itemKeys,
      category: 'lol_news',
      publishedAt: item.publishedAt,
    })),
    now
  );
  deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);

  deps.logger.info(
    { guildId: deps.guildId, channelId, itemCount: itemsToMark.length, embeds: embeds.length },
    'Dispatched scheduled LoL news digest'
  );

  return { sent: true, channelId, itemCount: itemsToMark.length };
}

export async function runLolTradeWatch(deps: LolNewsDigestDeps): Promise<LolNewsDigestRunResult> {
  const now = (deps.nowProvider ?? (() => new Date()))();
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'lol');
  if (subs.length === 0) {
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const channelId = deps.settingsRepo.resolveNewsChannel(deps.guildId, 'lol');
  if (!channelId) {
    deps.logger.warn({ guildId: deps.guildId }, 'Skipping LoL roster watch: no target channel configured');
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const { sections, itemsToMark } = await collectLolTeamSections(deps, now, { factsOnly: true });

  if (itemsToMark.length === 0) {
    deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);
    return { sent: false, channelId, itemCount: 0 };
  }

  const embeds = buildLolTradeWatchEmbeds({ generatedAt: now, sections });
  for (const embed of embeds) {
    await deps.dispatcher.sendEmbed(channelId, embed);
  }

  deps.newsRepo.markSeenMany(
    itemsToMark.map((item) => ({
      itemKeys: item.itemKeys,
      category: 'lol_trade',
      publishedAt: item.publishedAt,
    })),
    now
  );
  deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);

  deps.logger.info(
    { guildId: deps.guildId, channelId, itemCount: itemsToMark.length, embeds: embeds.length },
    'Dispatched hourly LoL confirmed roster update'
  );

  return { sent: true, channelId, itemCount: itemsToMark.length };
}
