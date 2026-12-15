import { EmbedBuilder } from 'discord.js';
import { LEAGUE_BRANDING } from './leagueBranding.js';
import type { AppLogger } from './logger.js';
import type { EmbedSender } from './matchEvaluator.js';
import type { MatchRepository } from '../db/matches.js';
import type { NewsRepository } from '../db/news.js';
import type { SettingsRepository } from '../db/repositories.js';
import type { SubscriptionRepository } from '../db/subscriptions.js';
import {
  fetchNbaRefereeRss,
  fetchNbaTeamNews,
  fetchNbaTransactions,
  type NbaRefereeRssItem,
  type NbaTeamNewsItem,
  type NbaTransactionItem,
} from '../providers/nba/newsProvider.js';

const NBA_EMBED_COLOR = LEAGUE_BRANDING.nba.color;
const EXPLICIT_SCORE_PATTERN = /\b\d{2,3}\s*[-–:]\s*\d{2,3}\b/;
const MAX_ITEMS_PER_TEAM = 3;
const MAX_L2M_ITEMS = 3;
const MAX_FIELD_LEN = 1024;

export interface NbaNewsDigestTeamSection {
  teamId: string;
  teamName: string;
  spoilerShieldActive: boolean;
  transactions: NbaTransactionItem[];
  news: NbaTeamNewsItem[];
}

export interface NbaNewsDigestPayload {
  generatedAt: Date;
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

export function applyNewsSpoilerShield(headline: string, hasRecentMatch: boolean): string {
  const clean = headline.replace(/\|\|/g, '').trim();
  if (!clean) {
    return clean;
  }
  const hasExplicitScore = EXPLICIT_SCORE_PATTERN.test(clean);
  return hasRecentMatch || hasExplicitScore ? `||${clean}||` : clean;
}

function clampFieldValue(lines: string[]): string {
  const joined = lines.join('\n');
  if (joined.length <= MAX_FIELD_LEN) {
    return joined;
  }
  const kept: string[] = [];
  let len = 0;
  for (const line of lines) {
    const addition = (kept.length > 0 ? 1 : 0) + line.length;
    if (len + addition > MAX_FIELD_LEN - 4) {
      break;
    }
    kept.push(line);
    len += addition;
  }
  if (kept.length === 0) {
    return `${joined.slice(0, MAX_FIELD_LEN - 3)}...`;
  }
  return `${kept.join('\n')}\n…`;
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

export function buildNbaNewsDigestEmbed(payload: NbaNewsDigestPayload): EmbedBuilder {
  const branding = LEAGUE_BRANDING.nba;
  const embed = new EmbedBuilder()
    .setColor(NBA_EMBED_COLOR)
    .setAuthor({ name: branding.newsAuthorText })
    .setTitle(`${branding.emoji} [NBA] Scheduled Digest — Trades, News & L2M Reports`)
    .setDescription(
      `Scheduled update (${formatHktTimestampLabel(payload.generatedAt)}). Articles within 24h of tipoff are spoiler-shielded.`
    )
    .setFooter({ text: 'NBA • Basketball Digest • 09:00 & 21:00 HKT' })
    .setTimestamp(payload.generatedAt);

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
    if (lines.length > 0) {
      embed.addFields({
        name: section.spoilerShieldActive ? `${section.teamName} (24h Spoiler Shield)` : section.teamName,
        value: clampFieldValue(lines),
      });
    }
  }

  if (payload.refereeReports.length > 0) {
    const refLines = payload.refereeReports.map(({ item, spoilerShieldActive }) => {
      const safeTitle = applyNewsSpoilerShield(item.title, spoilerShieldActive);
      return item.url ? `• ${safeTitle} ([link](${item.url}))` : `• ${safeTitle}`;
    });
    embed.addFields({
      name: 'Referee & Last Two Minute (L2M) Reports',
      value: clampFieldValue(refLines),
    });
  }

  return embed;
}

function matchesAnySubscribedTeam(
  title: string,
  subscribedTeamNames: string[]
): { matches: boolean; anyRecentMatch: boolean } {
  const lowerTitle = title.toLowerCase();
  const matched = subscribedTeamNames.filter((name) => {
    const parts = name.toLowerCase().split(/\s+/);
    const shortName = parts[parts.length - 1] ?? name.toLowerCase();
    return lowerTitle.includes(name.toLowerCase()) || lowerTitle.includes(shortName);
  });
  return {
    matches: matched.length > 0,
    anyRecentMatch: matched.length > 0,
  };
}

export async function runNbaNewsDigest(deps: NbaNewsDigestDeps): Promise<NbaNewsDigestRunResult> {
  const now = (deps.nowProvider ?? (() => new Date()))();
  const subs = deps.subRepo.listSubscriptions(deps.guildId, 'nba');
  if (subs.length === 0) {
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const channelId = deps.settingsRepo.resolveNewsChannel(deps.guildId, 'nba');
  if (!channelId) {
    deps.logger.warn({ guildId: deps.guildId }, 'Skipping NBA news digest: no target channel configured');
    return { sent: false, channelId: null, itemCount: 0 };
  }

  const fetchTx = deps.fetchTransactions ?? (() => fetchNbaTransactions(30));
  const fetchNews = deps.fetchTeamNews ?? ((teamId: string) => fetchNbaTeamNews(teamId, 8));
  const fetchRss = deps.fetchRefereeRss ?? (() => fetchNbaRefereeRss());

  const [transactions, teamNewsPerSub, rssItems] = await Promise.all([
    fetchTx().catch((err: unknown): NbaTransactionItem[] => {
      deps.logger.warn({ err }, 'Failed fetching NBA transactions for news digest');
      return [];
    }),
    Promise.all(
      subs.map((sub) =>
        fetchNews(sub.externalTeamId).catch((err: unknown): NbaTeamNewsItem[] => {
          deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching NBA team news');
          return [];
        })
      )
    ),
    fetchRss().catch((err: unknown): NbaRefereeRssItem[] => {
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
  const itemsToMark: Array<{
    itemKey: string;
    category: 'transaction' | 'team_news' | 'referee_l2m';
    publishedAt: string;
  }> = [];

  for (let i = 0; i < subs.length; i += 1) {
    const sub = subs[i]!;
    const recentMatch = recentMatchByTeamId.get(sub.externalTeamId) ?? false;
    const unseenTx = transactions
      .filter((tx) => tx.teamId === sub.externalTeamId && !deps.newsRepo.hasSeen(tx.itemKey))
      .slice(0, MAX_ITEMS_PER_TEAM);

    const teamNews = teamNewsPerSub[i] ?? [];
    const unseenNews = teamNews
      .filter((item) => !deps.newsRepo.hasSeen(item.itemKey))
      .slice(0, Math.max(0, MAX_ITEMS_PER_TEAM - unseenTx.length));

    if (unseenTx.length === 0 && unseenNews.length === 0) {
      continue;
    }

    sections.push({
      teamId: sub.externalTeamId,
      teamName: sub.canonicalName,
      spoilerShieldActive: recentMatch,
      transactions: unseenTx,
      news: unseenNews,
    });

    for (const tx of unseenTx) {
      itemsToMark.push({ itemKey: tx.itemKey, category: 'transaction', publishedAt: tx.publishedAt });
    }
    for (const article of unseenNews) {
      itemsToMark.push({
        itemKey: article.itemKey,
        category: 'team_news',
        publishedAt: article.publishedAt,
      });
    }
  }

  const subscribedNames = subs.map((s) => s.canonicalName);
  const recentAnySubscribed = Array.from(recentMatchByTeamId.values()).some(Boolean);
  const unseenL2m = rssItems
    .filter((item) => !deps.newsRepo.hasSeen(item.itemKey))
    .filter((item) => matchesAnySubscribedTeam(item.title, subscribedNames).matches || subs.length > 0)
    .slice(0, MAX_L2M_ITEMS);

  const refereeReports = unseenL2m.map((item) => {
    const teamMatch = matchesAnySubscribedTeam(item.title, subscribedNames);
    const spoilerShieldActive = recentAnySubscribed || teamMatch.anyRecentMatch;
    itemsToMark.push({
      itemKey: item.itemKey,
      category: 'referee_l2m',
      publishedAt: item.publishedAt,
    });
    return { item, spoilerShieldActive };
  });

  if (itemsToMark.length === 0) {
    deps.newsRepo.pruneOlderThanDays(14, now);
    return { sent: false, channelId, itemCount: 0 };
  }

  const embed = buildNbaNewsDigestEmbed({
    generatedAt: now,
    sections,
    refereeReports,
  });

  await deps.dispatcher.sendEmbed(channelId, embed);

  for (const item of itemsToMark) {
    deps.newsRepo.markSeen(item.itemKey, item.category, item.publishedAt, now);
  }
  deps.newsRepo.pruneOlderThanDays(14, now);

  deps.logger.info(
    { guildId: deps.guildId, channelId, itemCount: itemsToMark.length },
    'Dispatched scheduled NBA news digest'
  );

  return { sent: true, channelId, itemCount: itemsToMark.length };
}
