import { EmbedBuilder } from 'discord.js';
import {
  chunkFieldLines,
  fitLinesWithinSingleField,
  paginateEmbedFields,
} from './embedChunker.js';
import { LEAGUE_BRANDING } from './leagueBranding.js';
import type { AppLogger } from './logger.js';
import type { EmbedSender } from './matchEvaluator.js';
import {
  createNewsStreamLogger,
  fetchTeamBatch,
  getStreamReportWindow,
  newsFilter,
  sortByPublishedAtDesc,
} from './newsBatch.js';
import {
  buildTransactionClauseKeys,
  deduplicateNbaTransactions,
  isWithinReportWindow,
  NBA_TRANSACTION_WINDOW_HOURS,
  SEEN_NEWS_RETENTION_DAYS,
} from './newsDedup.js';
import type { MatchRepository } from '../db/matches.js';
import type { NewsRepository } from '../db/news.js';
import type { SettingsRepository } from '../db/repositories.js';
import type { SubscriptionRepository } from '../db/subscriptions.js';
import {
  fetchNbaRefereeRss,
  fetchNbaShamsBreakingNews,
  fetchNbaTeamNews,
  fetchNbaTransactions,
  type NbaRefereeRssItem,
  type NbaShamsBreakingItem,
  type NbaTeamNewsItem,
  type NbaTransactionItem,
} from '../providers/nba/newsProvider.js';

const NBA_EMBED_COLOR = LEAGUE_BRANDING.nba.color;
const EXPLICIT_SCORE_PATTERN = /\b\d{2,3}\s*[-–:]\s*\d{2,3}\b/;
const SHAMS_BYLINE_PATTERN = /shams\s+charania/i;
const SPOILER_PIPES_RE = /\|\|/g;
const MAX_ITEMS_PER_TEAM = 5;
const MAX_L2M_ITEMS = 3;

export interface NbaNewsDigestTeamSection {
  teamId: string;
  teamName: string;
  spoilerShieldActive: boolean;
  transactions: NbaTransactionItem[];
  news: NbaTeamNewsItem[];
}

export interface NbaNewsDigestPayload {
  generatedAt: Date;
  windowStart?: Date;
  sections: NbaNewsDigestTeamSection[];
  refereeReports: Array<{ item: NbaRefereeRssItem; spoilerShieldActive: boolean }>;
}

export interface NbaNewsDigestDeps {
  guildId: string;
  subRepo: SubscriptionRepository;
  matchRepo: MatchRepository;
  settingsRepo: SettingsRepository;
  newsRepo: NewsRepository;
  dispatcher: EmbedSender;
  logger: AppLogger;
  fetchTransactions?: () => Promise<NbaTransactionItem[]>;
  fetchTeamNews?: (teamId: string) => Promise<NbaTeamNewsItem[]>;
  fetchRefereeRss?: () => Promise<NbaRefereeRssItem[]>;
  nowProvider?: () => Date;
}

export interface NbaNewsDigestRunResult {
  sent: boolean;
  channelId: string | null;
  itemCount: number;
}

export interface NbaTradeWatchPayload {
  generatedAt: Date;
  windowStart?: Date;
  shamsDeals: NbaShamsBreakingItem[];
  teamTransactions: Array<{ teamName: string; transactions: NbaTransactionItem[] }>;
  leagueTransactions?: NbaTransactionItem[];
}

export interface NbaTradeWatchDeps {
  guildId: string;
  subRepo: SubscriptionRepository;
  settingsRepo: SettingsRepository;
  newsRepo: NewsRepository;
  dispatcher: EmbedSender;
  logger: AppLogger;
  fetchShamsBreaking?: () => Promise<NbaShamsBreakingItem[]>;
  fetchTransactions?: () => Promise<NbaTransactionItem[]>;
  nowProvider?: () => Date;
}

export function applyNewsSpoilerShield(headline: string, hasRecentMatch: boolean): string {
  const clean = headline.includes('||') ? headline.replace(SPOILER_PIPES_RE, '').trim() : headline.trim();
  if (!clean) {
    return clean;
  }
  const hasExplicitScore = EXPLICIT_SCORE_PATTERN.test(clean);
  return hasRecentMatch || hasExplicitScore ? `||${clean}||` : clean;
}

export function formatHktTimestampLabel(now: Date): string {
  const hkt = new Date(now.getTime() + 8 * 60 * 60 * 1000);
  const yyyy = hkt.getUTCFullYear();
  const mm = String(hkt.getUTCMonth() + 1).padStart(2, '0');
  const dd = String(hkt.getUTCDate()).padStart(2, '0');
  const hh = String(hkt.getUTCHours()).padStart(2, '0');
  const min = String(hkt.getUTCMinutes()).padStart(2, '0');
  return `${yyyy}-${mm}-${dd} ${hh}:${min} HKT`;
}

export function buildNbaNewsDigestEmbeds(payload: NbaNewsDigestPayload): EmbedBuilder[] {
  const branding = LEAGUE_BRANDING.nba;
  const fields: Array<{ name: string; value: string }> = [];

  for (const section of payload.sections) {
    const lines: string[] = [];
    for (const tx of section.transactions) {
      const safeDesc = applyNewsSpoilerShield(tx.description, false);
      lines.push(`• **[Trade/Roster]** ${safeDesc}`);
    }
    for (const article of section.news) {
      const safeHeadline = applyNewsSpoilerShield(article.headline, section.spoilerShieldActive);
      lines.push(article.url ? `• ${safeHeadline} ([link](${article.url}))` : `• ${safeHeadline}`);
    }
    if (lines.length === 0) {
      continue;
    }

    const baseName = section.spoilerShieldActive
      ? `${section.teamName} (24h Spoiler Shield)`
      : section.teamName;
    const chunks = chunkFieldLines(lines);
    for (let idx = 0; idx < chunks.length; idx += 1) {
      fields.push({
        name: idx === 0 ? baseName : `${section.teamName} (cont.)`,
        value: chunks[idx]!,
      });
    }
  }

  if (payload.refereeReports.length > 0) {
    const refLines = new Array<string>(payload.refereeReports.length);
    for (let i = 0; i < payload.refereeReports.length; i += 1) {
      const { item, spoilerShieldActive } = payload.refereeReports[i]!;
      const safeTitle = applyNewsSpoilerShield(item.title, spoilerShieldActive);
      refLines[i] = item.url ? `• ${safeTitle} ([link](${item.url}))` : `• ${safeTitle}`;
    }
    const fitted = fitLinesWithinSingleField(refLines);
    if (fitted) {
      fields.push({
        name: 'Referee & Last Two Minute (L2M) Reports',
        value: fitted,
      });
    }
  }

  const tsLabel = formatHktTimestampLabel(payload.generatedAt);
  const windowLabel = payload.windowStart
    ? `${formatHktTimestampLabel(payload.windowStart)} → ${tsLabel}`
    : tsLabel;
  return paginateEmbedFields((pageIndex) => {
    const pageSuffix = pageIndex > 0 ? ` (Page ${pageIndex + 1})` : '';
    return new EmbedBuilder()
      .setColor(NBA_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [NBA] Scheduled Digest — Team News & L2M Reports${pageSuffix}`)
      .setDescription(
        `Scheduled update (${windowLabel}). Articles within 24h of tipoff are spoiler-shielded.`
      )
      .setFooter({ text: 'NBA • Basketball Digest • 09:00 & 21:00 HKT' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

export function buildNbaNewsDigestEmbed(payload: NbaNewsDigestPayload): EmbedBuilder {
  return buildNbaNewsDigestEmbeds(payload)[0]!;
}

export function buildNbaTradeWatchEmbeds(payload: NbaTradeWatchPayload): EmbedBuilder[] {
  const branding = LEAGUE_BRANDING.nba;
  const fields: Array<{ name: string; value: string }> = [];

  if (payload.shamsDeals.length > 0) {
    const onlyShams = payload.shamsDeals.every((deal) => SHAMS_BYLINE_PATTERN.test(deal.byline));
    const baseName = onlyShams ? 'Shams Charania (ESPN)' : 'Breaking News (ESPN)';
    const lines = new Array<string>(payload.shamsDeals.length);
    for (let i = 0; i < payload.shamsDeals.length; i += 1) {
      const deal = payload.shamsDeals[i]!;
      const safeHeadline = applyNewsSpoilerShield(deal.headline, false);
      lines[i] = deal.url ? `• ${safeHeadline} ([link](${deal.url}))` : `• ${safeHeadline}`;
    }
    const chunks = chunkFieldLines(lines);
    for (let idx = 0; idx < chunks.length; idx += 1) {
      fields.push({
        name: idx === 0 ? baseName : `${baseName} (cont.)`,
        value: chunks[idx]!,
      });
    }
  }

  for (const group of payload.teamTransactions) {
    if (group.transactions.length === 0) {
      continue;
    }
    const lines = new Array<string>(group.transactions.length);
    for (let i = 0; i < group.transactions.length; i += 1) {
      lines[i] = `• ${applyNewsSpoilerShield(group.transactions[i]!.description, false)}`;
    }
    const chunks = chunkFieldLines(lines);
    for (let idx = 0; idx < chunks.length; idx += 1) {
      fields.push({
        name: idx === 0 ? `${group.teamName} — Official Transactions` : `${group.teamName} (cont.)`,
        value: chunks[idx]!,
      });
    }
  }

  const leagueTransactions = payload.leagueTransactions ?? [];
  if (leagueTransactions.length > 0) {
    const lines = new Array<string>(leagueTransactions.length);
    for (let i = 0; i < leagueTransactions.length; i += 1) {
      const tx = leagueTransactions[i]!;
      const safeDesc = applyNewsSpoilerShield(tx.description, false);
      const label =
        tx.teamAbbrev && tx.teamAbbrev !== 'NBA'
          ? tx.teamAbbrev
          : tx.teamName && tx.teamName !== 'NBA'
            ? tx.teamName
            : null;
      lines[i] = label ? `• **${label}** — ${safeDesc}` : `• ${safeDesc}`;
    }
    const chunks = chunkFieldLines(lines);
    for (let idx = 0; idx < chunks.length; idx += 1) {
      fields.push({
        name: idx === 0 ? 'League — Official Transactions' : 'League — Official Transactions (cont.)',
        value: chunks[idx]!,
      });
    }
  }

  const tsLabel = formatHktTimestampLabel(payload.generatedAt);
  const windowLabel = payload.windowStart
    ? `${formatHktTimestampLabel(payload.windowStart)} → ${tsLabel}`
    : tsLabel;
  return paginateEmbedFields((pageIndex) => {
    const pageSuffix = pageIndex > 0 ? ` (Page ${pageIndex + 1})` : '';
    return new EmbedBuilder()
      .setColor(NBA_EMBED_COLOR)
      .setAuthor({ name: branding.newsAuthorText })
      .setTitle(`${branding.emoji} [NBA] Confirmed Trades & Signings${pageSuffix}`)
      .setDescription(`Hourly confirmed-facts update (${windowLabel}).`)
      .setFooter({ text: 'NBA • Hourly Trade & Signing Watch (ESPN)' })
      .setTimestamp(payload.generatedAt);
  }, fields);
}

interface SubscribedTeamTerms {
  fullName: string;
  shortName: string;
}

function buildSubscribedTeamTerms(subs: ReadonlyArray<{ canonicalName: string }>): SubscribedTeamTerms[] {
  const terms = new Array<SubscribedTeamTerms>(subs.length);
  for (let i = 0; i < subs.length; i += 1) {
    const fullName = subs[i]!.canonicalName.toLowerCase();
    const parts = fullName.split(/\s+/);
    terms[i] = { fullName, shortName: parts[parts.length - 1] ?? fullName };
  }
  return terms;
}

function matchesAnySubscribedTeam(
  title: string,
  teamTerms: readonly SubscribedTeamTerms[]
): boolean {
  const lowerTitle = title.toLowerCase();
  for (let i = 0; i < teamTerms.length; i += 1) {
    const { fullName, shortName } = teamTerms[i]!;
    if (lowerTitle.includes(fullName) || lowerTitle.includes(shortName)) {
      return true;
    }
  }
  return false;
}

export async function runNbaNewsDigest(deps: NbaNewsDigestDeps): Promise<NbaNewsDigestRunResult> {
  const now = (deps.nowProvider ?? (() => new Date()))();
  const logResult = createNewsStreamLogger({
    logger: deps.logger,
    guildId: deps.guildId,
    league: 'nba',
    streamKey: 'nba:digest',
    label: 'scheduled NBA news digest',
  });
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'nba');
  if (subs.length === 0) {
    logResult.skipped('no_tracked_teams', 0);
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const channelId = deps.settingsRepo.resolveNewsChannel(deps.guildId, 'nba');
  if (!channelId) {
    logResult.skipped('no_target_channel', subs.length);
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const window = getStreamReportWindow(deps.newsRepo, deps.guildId, 'nba:digest', 'digest', now);
  const fetchNews = deps.fetchTeamNews ?? ((teamId: string) => fetchNbaTeamNews(teamId, 10));
  const fetchRss = deps.fetchRefereeRss ?? (() => fetchNbaRefereeRss());
  let fetchSucceeded = false;

  const [teamNewsPerSub, rssItems] = await Promise.all([
    fetchTeamBatch(subs, (sub) =>
      fetchNews(sub.externalTeamId)
        .then((items) => {
          fetchSucceeded = true;
          return items;
        })
        .catch((err: unknown): NbaTeamNewsItem[] => {
          deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching NBA team news');
          return [];
        })
    ),
    fetchRss()
      .then((items) => {
        fetchSucceeded = true;
        return items;
      })
      .catch((err: unknown): NbaRefereeRssItem[] => {
        deps.logger.warn({ err }, 'Failed fetching NBA L2M Google News RSS');
        return [];
      }),
  ]);

  const recentMatchByTeamId = new Map<string, boolean>(
    subs.map((sub) => [
      sub.externalTeamId,
      deps.matchRepo.hasRecentMatchWithinHours('nba', sub.externalTeamId, 24, now),
    ])
  );

  const sections: NbaNewsDigestTeamSection[] = [];
  const unseenKeys = newsFilter('nba', deps.newsRepo, window);
  const itemsToMark: Array<{
    itemKeys: string[];
    category: 'team_news' | 'referee_l2m';
    publishedAt: string;
  }> = [];

  for (let i = 0; i < subs.length; i += 1) {
    const sub = subs[i]!;
    const recentMatch = recentMatchByTeamId.get(sub.externalTeamId) ?? false;
    const teamNews = sortByPublishedAtDesc(teamNewsPerSub[i] ?? []);
    const unseenNews: NbaTeamNewsItem[] = [];

    for (const article of teamNews) {
      if (unseenNews.length >= MAX_ITEMS_PER_TEAM) break;
      const keys = unseenKeys(article);
      if (!keys) continue;
      unseenNews.push(article);
      itemsToMark.push({
        itemKeys: keys,
        category: 'team_news',
        publishedAt: article.publishedAt,
      });
    }

    if (unseenNews.length === 0) {
      continue;
    }

    sections.push({
      teamId: sub.externalTeamId,
      teamName: sub.canonicalName,
      spoilerShieldActive: recentMatch,
      transactions: [],
      news: unseenNews,
    });
  }

  const subscribedTerms = buildSubscribedTeamTerms(subs);
  const recentAnySubscribed = Array.from(recentMatchByTeamId.values()).some(Boolean);
  const refereeReports: Array<{ item: NbaRefereeRssItem; spoilerShieldActive: boolean }> = [];

  for (const item of rssItems) {
    if (refereeReports.length >= MAX_L2M_ITEMS) break;
    const keys = unseenKeys(item);
    if (!keys) continue;
    const spoilerShieldActive = recentAnySubscribed || matchesAnySubscribedTeam(item.title, subscribedTerms);
    itemsToMark.push({
      itemKeys: keys,
      category: 'referee_l2m',
      publishedAt: item.publishedAt,
    });
    refereeReports.push({ item, spoilerShieldActive });
  }

  if (itemsToMark.length === 0) {
    if (fetchSucceeded) {
      deps.newsRepo.recordReportRun(deps.guildId, 'nba:digest', now, false);
    }
    deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);
    logResult.completed({
      trackedTeams: subs.length,
      channelId,
      window,
      sent: false,
      itemCount: 0,
      fetchSucceeded,
    });
    return { sent: false, channelId, itemCount: 0 };
  }

  const embeds = buildNbaNewsDigestEmbeds({
    generatedAt: now,
    windowStart: new Date(window.startMs),
    sections,
    refereeReports,
  });

  for (const embed of embeds) {
    await deps.dispatcher.sendEmbed(channelId, embed);
  }

  deps.newsRepo.markSeenMany(itemsToMark, now);
  deps.newsRepo.recordReportRun(deps.guildId, 'nba:digest', now, true);
  deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);

  logResult.completed({
    trackedTeams: subs.length,
    channelId,
    window,
    sent: true,
    itemCount: itemsToMark.length,
    embeds: embeds.length,
  });

  return { sent: true, channelId, itemCount: itemsToMark.length };
}

export async function runNbaTradeWatch(deps: NbaTradeWatchDeps): Promise<NbaNewsDigestRunResult> {
  const now = (deps.nowProvider ?? (() => new Date()))();
  const logResult = createNewsStreamLogger({
    logger: deps.logger,
    guildId: deps.guildId,
    league: 'nba',
    streamKey: 'nba:trade_watch',
    label: 'hourly NBA confirmed trade & signing watch',
  });
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'nba');
  if (subs.length === 0) {
    logResult.skipped('no_tracked_teams', 0);
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const channelId = deps.settingsRepo.resolveNewsChannel(deps.guildId, 'nba');
  if (!channelId) {
    logResult.skipped('no_target_channel', subs.length);
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const window = getStreamReportWindow(
    deps.newsRepo,
    deps.guildId,
    'nba:trade_watch',
    'hourly_watch',
    now
  );
  const fetchShams = deps.fetchShamsBreaking ?? (() => fetchNbaShamsBreakingNews(50));
  const fetchTx = deps.fetchTransactions ?? (() => fetchNbaTransactions(50));
  let fetchSucceeded = false;

  const [shamsItems, rawTransactions] = await Promise.all([
    fetchShams()
      .then((items) => {
        fetchSucceeded = true;
        return items;
      })
      .catch((err: unknown): NbaShamsBreakingItem[] => {
        deps.logger.warn({ err }, 'Failed fetching ESPN Shams breaking trade news');
        return [];
      }),
    fetchTx()
      .then((items) => {
        fetchSucceeded = true;
        return items;
      })
      .catch((err: unknown): NbaTransactionItem[] => {
        deps.logger.warn({ err }, 'Failed fetching ESPN NBA transactions');
        return [];
      }),
  ]);

  const seenInRun = new Set<string>();
  const unseenKeys = newsFilter('nba', deps.newsRepo, window, seenInRun);
  const itemsToMark: Array<{
    itemKeys: string[];
    category: 'shams_trade' | 'transaction';
    publishedAt: string;
  }> = [];

  const sortedShams = sortByPublishedAtDesc(shamsItems);
  const unseenShams: NbaShamsBreakingItem[] = [];
  for (const deal of sortedShams) {
    const keys = unseenKeys(deal);
    if (!keys) continue;
    unseenShams.push(deal);
    itemsToMark.push({
      itemKeys: keys,
      category: 'shams_trade',
      publishedAt: deal.publishedAt,
    });
  }

  const txWindow = {
    startMs: now.getTime() - NBA_TRANSACTION_WINDOW_HOURS * 60 * 60 * 1000,
    endMs: now.getTime(),
  };
  const transactions = deduplicateNbaTransactions(rawTransactions);
  const trackedBuckets = new Map<string, { teamName: string; transactions: NbaTransactionItem[] }>();
  for (const sub of subs) {
    trackedBuckets.set(sub.externalTeamId, { teamName: sub.canonicalName, transactions: [] });
  }
  const leagueTransactions: NbaTransactionItem[] = [];

  for (const tx of transactions) {
    if (!isWithinReportWindow(tx.publishedAt, txWindow)) continue;
    if (seenInRun.has(tx.itemKey) || deps.newsRepo.hasSeen(tx.itemKey)) continue;
    const clauseKeys = buildTransactionClauseKeys(tx.teamId, tx.description);
    const allClausesSeen =
      clauseKeys.length > 0 &&
      clauseKeys.every((k) => seenInRun.has(k) || deps.newsRepo.hasSeen(k));
    if (allClausesSeen) continue;

    const allKeys = [tx.itemKey, ...clauseKeys];
    for (const k of allKeys) seenInRun.add(k);
    itemsToMark.push({
      itemKeys: allKeys,
      category: 'transaction',
      publishedAt: tx.publishedAt,
    });

    const trackedBucket = tx.teamId ? trackedBuckets.get(tx.teamId) : undefined;
    if (trackedBucket) {
      trackedBucket.transactions.push(tx);
    } else {
      leagueTransactions.push(tx);
    }
  }

  const teamTransactions = Array.from(trackedBuckets.values()).filter(
    (group) => group.transactions.length > 0
  );

  if (itemsToMark.length === 0) {
    if (fetchSucceeded) {
      deps.newsRepo.recordReportRun(deps.guildId, 'nba:trade_watch', now, false);
    }
    deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);
    logResult.completed({
      trackedTeams: subs.length,
      channelId,
      window,
      sent: false,
      itemCount: 0,
      fetchSucceeded,
    });
    return { sent: false, channelId, itemCount: 0 };
  }

  const embeds = buildNbaTradeWatchEmbeds({
    generatedAt: now,
    windowStart: new Date(window.startMs),
    shamsDeals: unseenShams,
    teamTransactions,
    leagueTransactions,
  });

  for (const embed of embeds) {
    await deps.dispatcher.sendEmbed(channelId, embed);
  }

  deps.newsRepo.markSeenMany(itemsToMark, now);
  deps.newsRepo.recordReportRun(deps.guildId, 'nba:trade_watch', now, true);
  deps.newsRepo.pruneOlderThanDays(SEEN_NEWS_RETENTION_DAYS, now);

  logResult.completed({
    trackedTeams: subs.length,
    channelId,
    window,
    sent: true,
    itemCount: itemsToMark.length,
    embeds: embeds.length,
  });

  return { sent: true, channelId, itemCount: itemsToMark.length };
}
