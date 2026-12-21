import type { ActionRowBuilder, ButtonBuilder, EmbedBuilder } from 'discord.js';
import type { AppLogger } from './logger.js';
import {
  assertNoSpoilerLeak,
  formatEplLivingCardEmbed,
  formatFinalResultEmbed,
  formatLolLivingCardEmbed,
  formatNbaLivingCardEmbed,
  formatPreGameEmbed,
  formatValorantLivingCardEmbed,
  formatCs2LivingCardEmbed,
} from './spoilerFormatter.js';
import type { MatchRepository } from '../db/matches.js';
import type { SettingsRepository } from '../db/repositories.js';
import { buildCs2RevealActionRow } from '../discord/interactions/cs2Reveal.js';
import { buildEplRevealActionRow } from '../discord/interactions/eplReveal.js';
import { buildLolRevealActionRow } from '../discord/interactions/lolReveal.js';
import { buildNbaRevealActionRow } from '../discord/interactions/nbaReveal.js';
import { buildValorantRevealActionRow } from '../discord/interactions/valorantReveal.js';
import type {
  CanonicalMatch,
  CanonicalResult,
  LeagueCode,
  LeagueProvider,
  TrackedMatchRecord,
} from '../domain/types.js';
import type { EplMatchSummary } from '../providers/espn/eplSummary.js';
import { inferEplCompetitionSlug } from '../providers/espn/espnProvider.js';
import type { NbaGameSummary } from '../providers/espn/nbaSummary.js';
import type { LolSeriesSummary } from '../providers/lol/lolSeriesSummary.js';
import type { ValorantSeriesSummary } from '../providers/valorant/valorantSeriesSummary.js';
import type { Cs2SeriesSummary } from '../providers/cs2/cs2SeriesSummary.js';

export interface EmbedSender {
  sendEmbed(
    channelId: string,
    embed: EmbedBuilder,
    options?: { silent?: boolean }
  ): Promise<string | null>;
  sendEmbedWithComponents?(
    channelId: string,
    embed: EmbedBuilder,
    components: ActionRowBuilder<ButtonBuilder>[]
  ): Promise<string | null>;
  editEmbed?(
    channelId: string,
    messageId: string,
    embed: EmbedBuilder,
    components?: ActionRowBuilder<ButtonBuilder>[]
  ): Promise<string | null>;
}

export interface MatchEvaluatorOptions {
  nbaSummaryFetcher?: (eventId: string) => Promise<NbaGameSummary>;
  eplSummaryFetcher?: (eventId: string, competitionSlug?: string) => Promise<EplMatchSummary>;
  lolSeriesSummaryFetcher?: (
    match: CanonicalMatch | TrackedMatchRecord,
    isNewGame?: (number: number) => boolean
  ) => Promise<LolSeriesSummary | null>;
  valorantSeriesSummaryFetcher?: (
    match: CanonicalMatch | TrackedMatchRecord
  ) => Promise<ValorantSeriesSummary | null>;
  cs2SeriesSummaryFetcher?: (
    match: CanonicalMatch | TrackedMatchRecord
  ) => Promise<Cs2SeriesSummary | null>;
}

const PRE_GAME_WINDOW_MS = 75 * 60 * 1000;
const LOL_EXPECTED_ROSTER_WINDOW_MS = 30 * 60 * 1000;
const FALLBACK_ROSTER_WINDOW_MS = 15 * 60 * 1000;
const STARTUP_SKIP_CUTOFF_MS = 2 * 60 * 60 * 1000;
const OVERRUN_TIMEOUT_MS = 6 * 60 * 60 * 1000;

const EXPECTED_DURATION_MS: Record<LeagueCode, number> = {
  nba: 4 * 60 * 60 * 1000,
  epl: 3 * 60 * 60 * 1000,
  lol: 5 * 60 * 60 * 1000,
  valorant: 4 * 60 * 60 * 1000,
  cs2: 4 * 60 * 60 * 1000,
};

function computeScoreSignature(result: CanonicalResult): string {
  return `${result.homeScore}-${result.awayScore}-${result.winnerTeamId ?? 'draw'}`;
}

function readPayload(json: string): { period?: number; displayClock?: string; pendingScoreSig?: string } {
  try {
    const { period, displayClock, pendingScoreSig } = JSON.parse(json);
    return {
      period: Number.isFinite(period) ? period : undefined,
      displayClock: typeof displayClock === 'string' ? displayClock : undefined,
      pendingScoreSig: typeof pendingScoreSig === 'string' ? pendingScoreSig : undefined,
    };
  } catch {
    return {};
  }
}

export function parseEplMatchMinute(displayClock?: string): number | null {
  if (!displayClock) {
    return null;
  }
  const match = /(\d+)/.exec(displayClock.trim());
  if (!match?.[1]) {
    return null;
  }
  return Number.parseInt(match[1], 10);
}

function buildQuarterStage(period: number): { milestoneKey: string; label: string } {
  if (period === 1) {
    return { milestoneKey: 'nba_q_1_end', label: 'End of Q1' };
  }
  if (period === 2) {
    return { milestoneKey: 'nba_q_2_half', label: 'Halftime' };
  }
  if (period === 3) {
    return { milestoneKey: 'nba_q_3_end', label: 'End of Q3' };
  }
  if (period === 4) {
    return { milestoneKey: 'nba_q_4_end', label: 'End of Q4 (OT)' };
  }
  return { milestoneKey: `nba_q_${period}_end`, label: `End of OT${period - 4}` };
}

function detectNbaQuarterMilestone(
  tracked: TrackedMatchRecord,
  snapshot: CanonicalMatch
): { milestoneKey: string; label: string } | null {
  if (snapshot.leagueCode !== 'nba' || snapshot.status !== 'IN_PROGRESS') {
    return null;
  }

  const detail = snapshot.statusDetailName?.toUpperCase() ?? '';
  const currPeriod = snapshot.period ?? 0;

  if (detail === 'STATUS_HALFTIME') {
    return { milestoneKey: 'nba_q_2_half', label: 'Halftime' };
  }
  if (detail === 'STATUS_END_PERIOD' && currPeriod >= 1) {
    return buildQuarterStage(currPeriod);
  }

  const prevPeriod = readPayload(tracked.lastPayloadJson).period;
  if (prevPeriod !== undefined && prevPeriod >= 1 && currPeriod > prevPeriod) {
    return buildQuarterStage(prevPeriod);
  }

  return null;
}

function detectEplHalftimeMilestone(
  tracked: TrackedMatchRecord,
  snapshot: CanonicalMatch
): { milestoneKey: string; label: string } | null {
  if (snapshot.leagueCode !== 'epl' || snapshot.status !== 'IN_PROGRESS') {
    return null;
  }

  const detail = snapshot.statusDetailName?.toUpperCase() ?? '';
  const currPeriod = snapshot.period ?? 0;
  if (detail === 'STATUS_HALFTIME') {
    return { milestoneKey: 'epl_halftime', label: 'Halftime' };
  }

  const prevPeriod = readPayload(tracked.lastPayloadJson).period;
  if (prevPeriod === 1 && currPeriod >= 2) {
    return { milestoneKey: 'epl_halftime', label: 'Halftime' };
  }

  return null;
}

function isOldFinishedMatch(match: CanonicalMatch, nowMs: number, isInitialDbSeed: boolean): boolean {
  if (match.status !== 'FINAL') {
    return false;
  }
  if (isInitialDbSeed) {
    return true;
  }
  const startMs = Date.parse(match.scheduledStartUtc);
  if (Number.isNaN(startMs)) {
    return true;
  }
  const estimatedEndMs = startMs + EXPECTED_DURATION_MS[match.leagueCode];
  return nowMs - estimatedEndMs > STARTUP_SKIP_CUTOFF_MS;
}

export class MatchEvaluator {
  constructor(
    private readonly matchRepo: MatchRepository,
    private readonly settingsRepo: SettingsRepository,
    private readonly sender: EmbedSender,
    private readonly logger: AppLogger,
    private readonly evaluatorOptions: MatchEvaluatorOptions = {}
  ) {}

  hasClosingNbaMatch(guildId: string, now?: Date): boolean {
    return this.hasFastPollMatch(guildId, now, 'nba');
  }

  hasLiveLolMatch(guildId: string, now?: Date): boolean {
    return this.hasFastPollMatch(guildId, now, 'lol');
  }

  hasLiveValorantMatch(guildId: string, now?: Date): boolean {
    return this.hasFastPollMatch(guildId, now, 'valorant');
  }

  hasLiveCs2Match(guildId: string, now?: Date): boolean {
    return this.hasFastPollMatch(guildId, now, 'cs2');
  }

  hasClosingEplMatch(guildId: string, now?: Date): boolean {
    return this.hasFastPollMatch(guildId, now, 'epl');
  }

  // Live and pending matches stay active regardless of the scheduled start time.
  hasFastPollMatch(guildId: string, _now?: Date, league?: LeagueCode): boolean {
    return this.matchRepo.listLiveMatches(guildId).some((match) => {
      if (league && match.leagueCode !== league) return false;
      if (
        match.status === 'FINAL_PENDING' ||
        match.leagueCode === 'lol' ||
        match.leagueCode === 'valorant' ||
        match.leagueCode === 'cs2'
      ) {
        return true;
      }
      const { period = 0, displayClock } = readPayload(match.lastPayloadJson);
      if (match.leagueCode === 'nba') return period >= 4;
      return period >= 3 || (period >= 2 && (parseEplMatchMinute(displayClock) ?? 0) >= 75);
    });
  }

  async syncSchedule(
    provider: LeagueProvider,
    daysAhead: number = 7,
    now: Date = new Date()
  ): Promise<number> {
    const isInitialDbSeed = this.matchRepo.countTrackedMatches() === 0;
    const matches = await provider.fetchSchedule(daysAhead);
    const nowMs = now.getTime();

    this.matchRepo.syncSchedule(matches, (match) =>
      isOldFinishedMatch(match, nowMs, isInitialDbSeed) ? 'FINAL_SKIPPED' : 'SCHEDULED'
    );
    return matches.length;
  }

  async evaluateActiveMatches(
    guildId: string,
    provider: LeagueProvider,
    now: Date = new Date()
  ): Promise<{ preGameSent: number; finalSent: number }> {
    const activeMatches = this.matchRepo.listActiveWindowMatches(guildId, provider.leagueCode, now);
    if (activeMatches.length === 0) {
      return { preGameSent: 0, finalSent: 0 };
    }

    const channelId = this.settingsRepo.resolveChannelForLeague(guildId, provider.leagueCode);

    if (!channelId) {
      this.logger.warn(
        { guildId, league: provider.leagueCode },
        'No destination channel configured for league; skipping alert dispatch'
      );
      return { preGameSent: 0, finalSent: 0 };
    }

    const snapshots = await provider.fetchActiveMatches(activeMatches);
    const snapshotByDedup = new Map<string, CanonicalMatch>();
    for (const item of snapshots) snapshotByDedup.set(item.dedupKey, item);

    let preGameSent = 0;
    let finalSent = 0;
    const nowMs = now.getTime();

    for (const tracked of activeMatches) {
      const snapshot = snapshotByDedup.get(tracked.dedupKey);
      if (!snapshot) {
        const startMs = Date.parse(tracked.scheduledStartUtc);
        if (
          tracked.status === 'SCHEDULED' &&
          !Number.isNaN(startMs) &&
          nowMs > startMs + OVERRUN_TIMEOUT_MS
        ) {
          this.matchRepo.updateMatchState(
            tracked.dedupKey,
            'TIMED_OUT',
            tracked.finalConfirmCount,
            tracked.lastPayloadJson,
            now.toISOString()
          );
        }
        continue;
      }

      if (snapshot.status === 'SCHEDULED') {
        if (await this.maybeSendPreGame(guildId, channelId, provider, tracked, snapshot, nowMs)) {
          preGameSent++;
        }
        continue;
      }

      if (snapshot.status === 'POSTPONED' || snapshot.status === 'CANCELLED') {
        this.matchRepo.updateMatchState(
          tracked.dedupKey,
          snapshot.status,
          0,
          JSON.stringify(snapshot),
          now.toISOString()
        );
        continue;
      }

      if (snapshot.status === 'IN_PROGRESS') {
        try {
          const card = await this.buildLivingCard(guildId, channelId, tracked, snapshot);
          if (card) {
            assertNoSpoilerLeak(card.embed);
            await this.sendOrEditLivingCard(guildId, channelId, tracked.dedupKey, [card.button], card.embed);
            for (const key of card.events) {
              this.matchRepo.recordDispatchedEvent(guildId, channelId, tracked.dedupKey, key, null);
            }
            this.logger.info(
              { guildId, channelId, dedupKey: tracked.dedupKey, events: card.events },
              'Updated living match card'
            );
          }
        } catch (err) {
          this.logger.warn({ err, dedupKey: tracked.dedupKey }, 'Failed updating living match card');
        }

        this.matchRepo.updateMatchState(
          tracked.dedupKey,
          'IN_PROGRESS',
          0,
          JSON.stringify(snapshot),
          now.toISOString()
        );
        continue;
      }

      if (snapshot.status === 'FINAL' && snapshot.result) {
        const scoreSig = computeScoreSignature(snapshot.result);
        const prevSig = readPayload(tracked.lastPayloadJson).pendingScoreSig;
        const isConfirmedSecondPoll =
          tracked.status === 'FINAL_PENDING' &&
          prevSig === scoreSig &&
          tracked.finalConfirmCount >= 1;

        if (!isConfirmedSecondPoll) {
          this.matchRepo.updateMatchState(
            tracked.dedupKey,
            'FINAL_PENDING',
            1,
            JSON.stringify({ pendingScoreSig: scoreSig, period: snapshot.period }),
            now.toISOString()
          );
          continue;
        }

        if (
          !this.matchRepo.hasDispatchedEvent(
            guildId,
            channelId,
            tracked.dedupKey,
            'final_result'
          )
        ) {
          const card = await this.buildLivingCard(guildId, channelId, tracked, snapshot).catch((err) => {
            this.logger.warn(
              { err, dedupKey: tracked.dedupKey },
              'Failed fetching final summary, falling back to standard final embed'
            );
            return null;
          });
          const embed = card?.embed ?? formatFinalResultEmbed(snapshot, snapshot.result);
          assertNoSpoilerLeak(embed);
          const messageId = card
            ? await this.sendOrEditLivingCard(guildId, channelId, tracked.dedupKey, [card.button], embed)
            : await this.sender.sendEmbed(channelId, embed);

          this.matchRepo.recordDispatchedEvent(
            guildId,
            channelId,
            tracked.dedupKey,
            'final_result',
            messageId
          );
          finalSent += 1;
          this.logger.info(
            { guildId, channelId, dedupKey: tracked.dedupKey, league: provider.leagueCode },
            'Dispatched spoiler-safe final result'
          );
        }

        this.matchRepo.updateMatchState(
          tracked.dedupKey,
          'FINAL_SENT',
          2,
          JSON.stringify({ pendingScoreSig: scoreSig, period: snapshot.period }),
          now.toISOString()
        );
      }
    }

    return { preGameSent, finalSent };
  }

  private async buildLivingCard(
    guildId: string,
    channelId: string,
    tracked: TrackedMatchRecord,
    snapshot: CanonicalMatch
  ) {
    const {
      nbaSummaryFetcher,
      eplSummaryFetcher,
      lolSeriesSummaryFetcher,
      valorantSeriesSummaryFetcher,
      cs2SeriesSummaryFetcher,
    } = this.evaluatorOptions;
    const { leagueCode, externalMatchId } = snapshot;
    const final = snapshot.status === 'FINAL';
    const unseen = (event: string) =>
      !this.matchRepo.hasDispatchedEvent(guildId, channelId, tracked.dedupKey, event);

    if (leagueCode === 'cs2') {
      if (!cs2SeriesSummaryFetcher) return null;
      const series = await cs2SeriesSummaryFetcher(snapshot);
      if (!series) return null;
      const maps = final ? [] : series.maps.filter((m) => unseen(`cs2_map_${m.mapNumber}`));
      const latest = maps.at(-1);
      if (!final && !latest) return null;
      const label = latest ? `Map ${latest.mapNumber} Complete` : 'Final';
      return {
        embed: formatCs2LivingCardEmbed(snapshot, series, label),
        button: buildCs2RevealActionRow(externalMatchId),
        events: maps.map((m) => `cs2_map_${m.mapNumber}`),
      };
    }

    if (leagueCode === 'valorant') {
      if (!valorantSeriesSummaryFetcher) return null;
      const series = await valorantSeriesSummaryFetcher(snapshot);
      if (!series) return null;
      const maps = final ? [] : series.maps.filter((m) => unseen(`valorant_map_${m.mapNumber}`));
      const latest = maps.at(-1);
      if (!final && !latest) return null;
      const label = latest ? `Map ${latest.mapNumber} Complete` : 'Final';
      return {
        embed: formatValorantLivingCardEmbed(snapshot, series, label),
        button: buildValorantRevealActionRow(externalMatchId),
        events: maps.map((m) => `valorant_map_${m.mapNumber}`),
      };
    }

    if (leagueCode === 'lol') {
      if (!lolSeriesSummaryFetcher) return null;
      const isNewGame = (number: number) => unseen(`lol_game_${number}`);
      const series = await lolSeriesSummaryFetcher(snapshot, final ? undefined : isNewGame);
      if (!series) return null;
      const games = final ? [] : series.games.filter((game) => isNewGame(game.gameNumber));
      const latest = games.at(-1);
      if (!final && !latest) return null;
      const label = latest ? `Game ${latest.gameNumber} Complete` : 'Final';
      return {
        embed: formatLolLivingCardEmbed(snapshot, series, label),
        button: buildLolRevealActionRow(externalMatchId),
        events: games.map((game) => `lol_game_${game.gameNumber}`),
      };
    }

    const milestone = final ? null : leagueCode === 'nba'
      ? detectNbaQuarterMilestone(tracked, snapshot)
      : detectEplHalftimeMilestone(tracked, snapshot);
    if (!final && (!milestone || !unseen(milestone.milestoneKey))) return null;
    const label = milestone?.label ?? 'Final';
    const events = milestone ? [milestone.milestoneKey] : [];

    if (leagueCode === 'nba' && nbaSummaryFetcher) {
      const summary = await nbaSummaryFetcher(externalMatchId);
      return {
        embed: formatNbaLivingCardEmbed(snapshot, summary, label),
        button: buildNbaRevealActionRow(externalMatchId),
        events,
      };
    }
    if (leagueCode === 'epl' && eplSummaryFetcher) {
      const slug = inferEplCompetitionSlug(snapshot.tournamentName, snapshot.competitionSlug);
      const summary = await eplSummaryFetcher(externalMatchId, slug);
      return {
        embed: formatEplLivingCardEmbed(snapshot, summary, label),
        button: buildEplRevealActionRow(externalMatchId, summary.competitionSlug),
        events,
      };
    }
    return null;
  }

  private async sendOrEditLivingCard(
    guildId: string,
    channelId: string,
    dedupKey: string,
    components: ActionRowBuilder<ButtonBuilder>[],
    embed: EmbedBuilder
  ): Promise<string | null> {
    const existingMessageId = this.matchRepo.getDispatchedMessageId(
      guildId,
      channelId,
      dedupKey,
      'living_card'
    );

    if (existingMessageId && this.sender.editEmbed) {
      const updatedId = await this.sender.editEmbed(
        channelId,
        existingMessageId,
        embed,
        components
      );
      const resolvedId = updatedId ?? existingMessageId;
      this.matchRepo.upsertDispatchedEvent(
        guildId,
        channelId,
        dedupKey,
        'living_card',
        resolvedId
      );
      return resolvedId;
    }

    const messageId = this.sender.sendEmbedWithComponents
      ? await this.sender.sendEmbedWithComponents(channelId, embed, components)
      : await this.sender.sendEmbed(channelId, embed);

    this.matchRepo.upsertDispatchedEvent(guildId, channelId, dedupKey, 'living_card', messageId);
    return messageId;
  }

  private async maybeSendPreGame(
    guildId: string,
    channelId: string,
    provider: LeagueProvider,
    tracked: TrackedMatchRecord,
    snapshot: CanonicalMatch,
    nowMs: number
  ): Promise<boolean> {
    if (this.matchRepo.hasDispatchedEvent(guildId, channelId, tracked.dedupKey, 'pregame_roster')) {
      return false;
    }

    const startMs = Date.parse(tracked.scheduledStartUtc);
    const windowMs = provider.expectedRostersOnly && provider.leagueCode === 'lol'
      ? LOL_EXPECTED_ROSTER_WINDOW_MS
      : PRE_GAME_WINDOW_MS;
    if (Number.isNaN(startMs) || nowMs < startMs - windowMs) {
      return false;
    }

    const roster = await provider.fetchPreGameRoster(tracked);
    const expectedWindowMs =
      provider.leagueCode === 'lol' && roster.quality === 'expected'
        ? LOL_EXPECTED_ROSTER_WINDOW_MS
        : FALLBACK_ROSTER_WINDOW_MS;
    const inFallbackWindow = nowMs >= startMs - expectedWindowMs;

    if (roster.quality !== 'confirmed' && !inFallbackWindow) {
      return false;
    }

    const embed = formatPreGameEmbed(snapshot, roster);
    const messageId = await this.sender.sendEmbed(channelId, embed);
    this.matchRepo.recordDispatchedEvent(
      guildId,
      channelId,
      tracked.dedupKey,
      'pregame_roster',
      messageId
    );
    this.logger.info(
      {
        guildId,
        channelId,
        dedupKey: tracked.dedupKey,
        league: provider.leagueCode,
        rosterQuality: roster.quality,
      },
      'Dispatched pre-game roster alert'
    );
    return true;
  }
}
