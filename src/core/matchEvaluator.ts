import type { ActionRowBuilder, ButtonBuilder, EmbedBuilder } from 'discord.js';
import type { AppLogger } from './logger.js';
import {
  assertNoSpoilerLeak,
  formatEplLivingCardEmbed,
  formatFinalResultEmbed,
  formatLolLivingCardEmbed,
  formatNbaLivingCardEmbed,
  formatPreGameEmbed,
} from './spoilerFormatter.js';
import type { MatchRepository } from '../db/matches.js';
import type { SettingsRepository } from '../db/repositories.js';
import { buildEplRevealActionRow } from '../discord/interactions/eplReveal.js';
import { buildLolRevealActionRow } from '../discord/interactions/lolReveal.js';
import { buildNbaRevealActionRow } from '../discord/interactions/nbaReveal.js';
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
  lolSeriesSummaryFetcher?: (match: CanonicalMatch | TrackedMatchRecord) => Promise<LolSeriesSummary>;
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
};

function computeScoreSignature(result: CanonicalResult): string {
  return `${result.homeScore}-${result.awayScore}-${result.winnerTeamId ?? 'draw'}`;
}

function readPendingScoreSignature(lastPayloadJson: string): string | null {
  try {
    const parsed = JSON.parse(lastPayloadJson) as { pendingScoreSig?: unknown };
    return typeof parsed.pendingScoreSig === 'string' ? parsed.pendingScoreSig : null;
  } catch {
    return null;
  }
}

function readStoredPeriod(lastPayloadJson: string): number | null {
  try {
    const parsed = JSON.parse(lastPayloadJson) as { period?: unknown };
    return typeof parsed.period === 'number' && Number.isFinite(parsed.period) ? parsed.period : null;
  } catch {
    return null;
  }
}

function readStoredClock(lastPayloadJson: string): string | undefined {
  try {
    const parsed = JSON.parse(lastPayloadJson) as { displayClock?: unknown };
    return typeof parsed.displayClock === 'string' ? parsed.displayClock : undefined;
  } catch {
    return undefined;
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

  const prevPeriod = readStoredPeriod(tracked.lastPayloadJson);
  if (prevPeriod !== null && prevPeriod >= 1 && currPeriod > prevPeriod) {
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

  const prevPeriod = readStoredPeriod(tracked.lastPayloadJson);
  if (prevPeriod !== null && prevPeriod === 1 && currPeriod >= 2) {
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

  hasClosingNbaMatch(guildId: string, now: Date = new Date()): boolean {
    const activeNba = this.matchRepo.listActiveWindowMatches(guildId, 'nba', now);
    return activeNba.some((match) => {
      if (match.status === 'FINAL_PENDING') {
        return true;
      }
      if (match.status === 'IN_PROGRESS') {
        return (readStoredPeriod(match.lastPayloadJson) ?? 0) >= 4;
      }
      return false;
    });
  }

  hasLiveLolMatch(guildId: string, now: Date = new Date()): boolean {
    const activeLol = this.matchRepo.listActiveWindowMatches(guildId, 'lol', now);
    return activeLol.some(
      (match) => match.status === 'IN_PROGRESS' || match.status === 'FINAL_PENDING'
    );
  }

  hasClosingEplMatch(guildId: string, now: Date = new Date()): boolean {
    const activeEpl = this.matchRepo.listActiveWindowMatches(guildId, 'epl', now);
    return activeEpl.some((match) => {
      if (match.status === 'FINAL_PENDING') {
        return true;
      }
      if (match.status === 'IN_PROGRESS') {
        const period = readStoredPeriod(match.lastPayloadJson) ?? 0;
        if (period >= 3) {
          return true;
        }
        const minute = parseEplMatchMinute(readStoredClock(match.lastPayloadJson));
        return period >= 2 && minute !== null && minute >= 75;
      }
      return false;
    });
  }

  hasFastPollMatch(guildId: string, now: Date = new Date()): boolean {
    return (
      this.hasClosingNbaMatch(guildId, now) ||
      this.hasLiveLolMatch(guildId, now) ||
      this.hasClosingEplMatch(guildId, now)
    );
  }

  async syncSchedule(
    provider: LeagueProvider,
    daysAhead: number = 7,
    now: Date = new Date()
  ): Promise<number> {
    const isInitialDbSeed = this.matchRepo.countTrackedMatches() === 0;
    const matches = await provider.fetchSchedule(daysAhead);
    const nowMs = now.getTime();

    for (const match of matches) {
      const initialState = isOldFinishedMatch(match, nowMs, isInitialDbSeed)
        ? 'FINAL_SKIPPED'
        : 'SCHEDULED';
      this.matchRepo.upsertScheduledMatch(match, initialState);
    }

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

    const snapshots = await provider.fetchActiveMatches(activeMatches);
    const snapshotByDedup = new Map(snapshots.map((item) => [item.dedupKey, item]));
    const channelId = this.settingsRepo.resolveChannelForLeague(guildId, provider.leagueCode);

    if (!channelId) {
      this.logger.warn(
        { guildId, league: provider.leagueCode },
        'No destination channel configured for league; skipping alert dispatch'
      );
      return { preGameSent: 0, finalSent: 0 };
    }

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

      const sentPre = await this.maybeSendPreGame(
        guildId,
        channelId,
        provider,
        tracked,
        snapshot,
        nowMs
      );
      if (sentPre) {
        preGameSent += 1;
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
        const milestone = detectNbaQuarterMilestone(tracked, snapshot);
        if (
          milestone &&
          this.evaluatorOptions.nbaSummaryFetcher &&
          !this.matchRepo.hasDispatchedEvent(
            guildId,
            channelId,
            tracked.dedupKey,
            milestone.milestoneKey
          )
        ) {
          try {
            const summary = await this.evaluatorOptions.nbaSummaryFetcher(snapshot.externalMatchId);
            const embed = formatNbaLivingCardEmbed(snapshot, summary, milestone.label);
            assertNoSpoilerLeak(embed);
            await this.sendOrEditLivingCard(
              guildId,
              channelId,
              tracked.dedupKey,
              [buildNbaRevealActionRow(snapshot.externalMatchId)],
              embed
            );
            this.matchRepo.recordDispatchedEvent(
              guildId,
              channelId,
              tracked.dedupKey,
              milestone.milestoneKey,
              null
            );
            this.logger.info(
              { guildId, channelId, dedupKey: tracked.dedupKey, stage: milestone.label },
              'Updated NBA living match card at quarter break'
            );
          } catch (err) {
            this.logger.warn(
              { err, dedupKey: tracked.dedupKey, stage: milestone.label },
              'Failed updating NBA living match card at quarter break'
            );
          }
        }

        const eplMilestone = detectEplHalftimeMilestone(tracked, snapshot);
        if (
          eplMilestone &&
          this.evaluatorOptions.eplSummaryFetcher &&
          !this.matchRepo.hasDispatchedEvent(
            guildId,
            channelId,
            tracked.dedupKey,
            eplMilestone.milestoneKey
          )
        ) {
          try {
            const summary = await this.evaluatorOptions.eplSummaryFetcher(
              snapshot.externalMatchId,
              inferEplCompetitionSlug(snapshot.tournamentName, snapshot.competitionSlug)
            );
            const embed = formatEplLivingCardEmbed(snapshot, summary, eplMilestone.label);
            assertNoSpoilerLeak(embed);
            await this.sendOrEditLivingCard(
              guildId,
              channelId,
              tracked.dedupKey,
              [buildEplRevealActionRow(snapshot.externalMatchId, summary.competitionSlug)],
              embed
            );
            this.matchRepo.recordDispatchedEvent(
              guildId,
              channelId,
              tracked.dedupKey,
              eplMilestone.milestoneKey,
              null
            );
            this.logger.info(
              { guildId, channelId, dedupKey: tracked.dedupKey, stage: eplMilestone.label },
              'Updated EPL living match card at halftime'
            );
          } catch (err) {
            this.logger.warn(
              { err, dedupKey: tracked.dedupKey, stage: eplMilestone.label },
              'Failed updating EPL living match card at halftime'
            );
          }
        }

        if (snapshot.leagueCode === 'lol' && this.evaluatorOptions.lolSeriesSummaryFetcher) {
          try {
            const series = await this.evaluatorOptions.lolSeriesSummaryFetcher(snapshot);
            const newGames = series.games.filter(
              (g) =>
                !this.matchRepo.hasDispatchedEvent(
                  guildId,
                  channelId,
                  tracked.dedupKey,
                  `lol_game_${g.gameNumber}`
                )
            );
            if (newGames.length > 0) {
              const latestGame = newGames[newGames.length - 1]!;
              const stageLabel = `Game ${latestGame.gameNumber} Complete`;
              const embed = formatLolLivingCardEmbed(snapshot, series, stageLabel);
              assertNoSpoilerLeak(embed);
              await this.sendOrEditLivingCard(
                guildId,
                channelId,
                tracked.dedupKey,
                [buildLolRevealActionRow(snapshot.externalMatchId)],
                embed
              );
              for (const g of newGames) {
                this.matchRepo.recordDispatchedEvent(
                  guildId,
                  channelId,
                  tracked.dedupKey,
                  `lol_game_${g.gameNumber}`,
                  null
                );
              }
              this.logger.info(
                { guildId, channelId, dedupKey: tracked.dedupKey, stage: stageLabel },
                'Updated LoL living match card after map completion'
              );
            }
          } catch (err) {
            this.logger.warn(
              { err, dedupKey: tracked.dedupKey },
              'Failed updating LoL living match card mid-series'
            );
          }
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
        const prevSig = readPendingScoreSignature(tracked.lastPayloadJson);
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
          let embed = formatFinalResultEmbed(snapshot, snapshot.result);
          let useLivingCard = false;
          let livingComponents = [buildNbaRevealActionRow(snapshot.externalMatchId)];

          if (provider.leagueCode === 'nba' && this.evaluatorOptions.nbaSummaryFetcher) {
            try {
              const summary = await this.evaluatorOptions.nbaSummaryFetcher(
                snapshot.externalMatchId
              );
              embed = formatNbaLivingCardEmbed(snapshot, summary, 'Final');
              useLivingCard = true;
            } catch (err) {
              this.logger.warn(
                { err, dedupKey: tracked.dedupKey },
                'Failed fetching rich NBA final summary; falling back to standard final embed'
              );
            }
          } else if (provider.leagueCode === 'epl' && this.evaluatorOptions.eplSummaryFetcher) {
            try {
              const summary = await this.evaluatorOptions.eplSummaryFetcher(
                snapshot.externalMatchId,
                inferEplCompetitionSlug(snapshot.tournamentName, snapshot.competitionSlug)
              );
              embed = formatEplLivingCardEmbed(snapshot, summary, 'Final');
              livingComponents = [
                buildEplRevealActionRow(snapshot.externalMatchId, summary.competitionSlug),
              ];
              useLivingCard = true;
            } catch (err) {
              this.logger.warn(
                { err, dedupKey: tracked.dedupKey },
                'Failed fetching rich EPL final summary; falling back to standard final embed'
              );
            }
          } else if (provider.leagueCode === 'lol' && this.evaluatorOptions.lolSeriesSummaryFetcher) {
            try {
              const series = await this.evaluatorOptions.lolSeriesSummaryFetcher(snapshot);
              embed = formatLolLivingCardEmbed(snapshot, series, 'Final');
              livingComponents = [buildLolRevealActionRow(snapshot.externalMatchId)];
              useLivingCard = true;
            } catch (err) {
              this.logger.warn(
                { err, dedupKey: tracked.dedupKey },
                'Failed fetching rich LoL final summary; falling back to standard final embed'
              );
            }
          }

          assertNoSpoilerLeak(embed);
          const messageId = useLivingCard
            ? await this.sendOrEditLivingCard(
                guildId,
                channelId,
                tracked.dedupKey,
                livingComponents,
                embed
              )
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
    if (snapshot.status !== 'SCHEDULED') {
      return false;
    }

    if (this.matchRepo.hasDispatchedEvent(guildId, channelId, tracked.dedupKey, 'pregame_roster')) {
      return false;
    }

    const startMs = Date.parse(tracked.scheduledStartUtc);
    if (Number.isNaN(startMs) || nowMs < startMs - PRE_GAME_WINDOW_MS) {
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
