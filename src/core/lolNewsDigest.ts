import { EmbedBuilder } from 'discord.js';
import { LEAGUE_BRANDING } from './leagueBranding.js';
import type { AppLogger } from './logger.js';
import type { EmbedSender } from './matchEvaluator.js';
import { formatHktTimestampLabel } from './nbaNewsDigest.js';
import type { MatchRepository } from '../db/matches.js';
import type { NewsRepository } from '../db/news.js';
import type { SettingsRepository } from '../db/repositories.js';
import type { SubscriptionRepository } from '../db/subscriptions.js';
import {
  fetchLolGoogleNewsRss,
  fetchLolRedditRss,
  type LolNewsItem,
} from '../providers/lol/newsProvider.js';

const LOL_EMBED_COLOR = LEAGUE_BRANDING.lol.color;
const SERIES_SCORE_PATTERN = /\b[0-3]\s*[-–:]\s*[0-3]\b/;
const MATCH_RESULT_VERB_PATTERN = /\b(beats?|defeats?|sweeps?|wins?\s+over|eliminates?|advances?\s+past)\b/i;
const MAX_ITEMS_PER_TEAM = 3;
const MAX_FIELD_LEN = 1024;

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
  fetchGoogleNews?: (teamName: string) => Promise<LolNewsItem[]>;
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

export function buildLolNewsDigestEmbed(payload: LolNewsDigestPayload): EmbedBuilder {
  const branding = LEAGUE_BRANDING.lol;
  const embed = new EmbedBuilder()
    .setColor(LOL_EMBED_COLOR)
    .setAuthor({ name: branding.newsAuthorText })
    .setTitle(`${branding.emoji} [LoL] Scheduled Digest — Team News & Community RSS`)
    .setDescription(
      `Scheduled update (${formatHktTimestampLabel(payload.generatedAt)}). Headlines within 24h of a match are spoiler-shielded.`
    )
    .setFooter({ text: 'LoL Esports • Digest • 09:00 & 21:00 HKT' })
    .setTimestamp(payload.generatedAt);

  for (const section of payload.sections) {
    const lines = section.items.map((item) => {
      const safeHeadline = applyLolNewsSpoilerShield(item.headline, section.spoilerShieldActive);
      const sourceTag = item.source === 'reddit' ? '[Reddit]' : '[News]';
      return item.url
        ? `• **${sourceTag}** ${safeHeadline} ([link](${item.url}))`
        : `• **${sourceTag}** ${safeHeadline}`;
    });

    if (lines.length > 0) {
      embed.addFields({
        name: section.spoilerShieldActive
          ? `${section.teamName} (24h Spoiler Shield)`
          : section.teamName,
        value: clampFieldValue(lines),
      });
    }
  }

  return embed;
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

  const fetchGoogle = deps.fetchGoogleNews ?? ((teamName: string) => fetchLolGoogleNewsRss(teamName, 4));
  const fetchReddit =
    deps.fetchRedditNews ??
    ((teamName: string, aliases: readonly string[]) => fetchLolRedditRss(teamName, aliases, 4));

  const perSubFeeds = await Promise.all(
    subs.map(async (sub) => {
      const catalog = deps.subRepo.getCatalogTeam('lol', sub.externalTeamId);
      const aliases = catalog?.aliases ?? [];
      const [gItems, rItems] = await Promise.all([
        fetchGoogle(sub.canonicalName).catch((err: unknown): LolNewsItem[] => {
          deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching LoL Google News RSS');
          return [];
        }),
        fetchReddit(sub.canonicalName, aliases).catch((err: unknown): LolNewsItem[] => {
          deps.logger.warn({ err, teamId: sub.externalTeamId }, 'Failed fetching LoL Reddit RSS');
          return [];
        }),
      ]);
      return [...gItems, ...rItems];
    })
  );

  const sections: LolNewsDigestTeamSection[] = [];
  const itemsToMark: Array<{ itemKey: string; publishedAt: string }> = [];
  const seenInRun = new Set<string>();

  for (let i = 0; i < subs.length; i += 1) {
    const sub = subs[i]!;
    const spoilerShieldActive = deps.matchRepo.hasRecentMatchWithinHours(
      'lol',
      sub.externalTeamId,
      24,
      now
    );

    const combined = perSubFeeds[i] ?? [];
    const unseen: LolNewsItem[] = [];
    for (const item of combined) {
      if (unseen.length >= MAX_ITEMS_PER_TEAM) break;
      if (seenInRun.has(item.itemKey) || deps.newsRepo.hasSeen(item.itemKey)) continue;
      seenInRun.add(item.itemKey);
      unseen.push(item);
      itemsToMark.push({ itemKey: item.itemKey, publishedAt: item.publishedAt });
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
    deps.newsRepo.pruneOlderThanDays(14, now);
    return { sent: false, channelId, itemCount: 0 };
  }

  const embed = buildLolNewsDigestEmbed({ generatedAt: now, sections });
  await deps.dispatcher.sendEmbed(channelId, embed);

  for (const item of itemsToMark) {
    deps.newsRepo.markSeen(item.itemKey, 'lol_news', item.publishedAt, now);
  }
  deps.newsRepo.pruneOlderThanDays(14, now);

  deps.logger.info(
    { guildId: deps.guildId, channelId, itemCount: itemsToMark.length },
    'Dispatched scheduled LoL news digest'
  );

  return { sent: true, channelId, itemCount: itemsToMark.length };
}
