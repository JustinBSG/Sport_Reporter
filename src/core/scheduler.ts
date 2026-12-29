import type { HealthWatchdog } from './healthWatchdog.js';
import type { AppLogger } from './logger.js';
import type { MatchEvaluator } from './matchEvaluator.js';
import type { LeagueProvider } from '../domain/types.js';

export type PollingMode = 'normal' | 'fast-closing';

export interface SchedulerOptions {
  guildId: string;
  providers: LeagueProvider[];
  evaluator: MatchEvaluator;
  logger: AppLogger;
  watchdog?: HealthWatchdog;
  onDailyBackup?: () => Promise<void>;
  onNewsDigest?: (now: Date) => Promise<void>;
  onHourlyTradeWatch?: (now: Date) => Promise<void>;
  scheduleSyncIntervalMs?: number;
  activePollIntervalMs?: number;
  fastPollIntervalMs?: number;
  dailyBackupIntervalMs?: number;
  newsDigestCheckIntervalMs?: number;
  hourlyTradeCheckIntervalMs?: number;
  nowProvider?: () => Date;
}

const SIX_HOURS_MS = 6 * 60 * 60 * 1000;
const TWO_AND_HALF_MINUTES_MS = 150 * 1000;
const TWENTY_FIVE_SECONDS_MS = 25 * 1000;
const SIXTY_SECONDS_MS = 60 * 1000;
const TWENTY_FOUR_HOURS_MS = 24 * 60 * 60 * 1000;
const ONE_HOUR_MS = 60 * 60 * 1000;
const HKT_OFFSET_MS = 8 * 60 * 60 * 1000;

export function getHktDigestSlotKey(now: Date): string | null {
  const hktMs = now.getTime() + HKT_OFFSET_MS;
  const totalMinutes = Math.floor(hktMs / SIXTY_SECONDS_MS);
  const minuteOfDay = ((totalMinutes % 1440) + 1440) % 1440;
  const hour = Math.floor(minuteOfDay / 60);
  const minute = minuteOfDay % 60;
  if ((hour !== 9 && hour !== 21) || minute >= 15) {
    return null;
  }
  const ymd = new Date(hktMs).toISOString().slice(0, 10);
  return `${ymd}@${hour === 9 ? '09' : '21'}:00-HKT`;
}

function summarizeBatchStatus(
  succeeded: number,
  failed: number
): 'ok' | 'partial_failure' | 'failed' {
  if (failed === 0) return 'ok';
  return succeeded === 0 ? 'failed' : 'partial_failure';
}

export class AdaptiveScheduler {
  private syncTimer: NodeJS.Timeout | undefined;
  private pollTimer: NodeJS.Timeout | undefined;
  private backupTimer: NodeJS.Timeout | undefined;
  private newsTimer: NodeJS.Timeout | undefined;
  private tradeWatchTimer: NodeJS.Timeout | undefined;
  private syncing = false;
  private polling = false;
  private backingUp = false;
  private digesting = false;
  private tradeWatching = false;
  private newsTaskChain: Promise<void> = Promise.resolve();
  private lastDigestSlotKey: string | null = null;
  private stopped = false;

  constructor(private readonly options: SchedulerOptions) {}

  runExclusiveNewsTask<T>(task: () => Promise<T>): Promise<T> {
    const run = this.newsTaskChain.then(() => task());
    this.newsTaskChain = run.then(
      () => undefined,
      () => undefined
    );
    return run;
  }

  getPollingMode(): PollingMode {
    const isFast = this.options.evaluator.hasFastPollMatch
      ? this.options.evaluator.hasFastPollMatch(this.options.guildId)
      : this.options.evaluator.hasClosingNbaMatch(this.options.guildId);
    return isFast ? 'fast-closing' : 'normal';
  }

  private getNextPollIntervalMs(): number {
    const mode = this.getPollingMode();
    return mode === 'fast-closing'
      ? (this.options.fastPollIntervalMs ?? TWENTY_FIVE_SECONDS_MS)
      : (this.options.activePollIntervalMs ?? TWO_AND_HALF_MINUTES_MS);
  }

  private scheduleNextPoll(): void {
    if (this.stopped) {
      return;
    }
    if (this.pollTimer) {
      clearTimeout(this.pollTimer);
    }
    const delayMs = this.getNextPollIntervalMs();
    this.pollTimer = setTimeout(() => {
      void this.runActivePoll().then(() => {
        this.scheduleNextPoll();
      });
    }, delayMs);
  }

  start(): void {
    this.stopped = false;
    const syncMs = this.options.scheduleSyncIntervalMs ?? SIX_HOURS_MS;
    const backupMs = this.options.dailyBackupIntervalMs ?? TWENTY_FOUR_HOURS_MS;

    void this.runScheduleSync().then(() => {
      if (!this.stopped) {
        return this.runActivePoll().then(() => {
          this.scheduleNextPoll();
        });
      }
      return undefined;
    });

    if (this.options.onDailyBackup) {
      void this.runDailyBackupTask();
      this.backupTimer = setInterval(() => {
        void this.runDailyBackupTask();
      }, backupMs);
    }

    if (this.options.onNewsDigest) {
      const newsCheckMs = this.options.newsDigestCheckIntervalMs ?? SIXTY_SECONDS_MS;
      void this.runNewsDigestIfDue();
      this.newsTimer = setInterval(() => {
        void this.runNewsDigestIfDue();
      }, newsCheckMs);
    }

    if (this.options.onHourlyTradeWatch) {
      const tradeMs = this.options.hourlyTradeCheckIntervalMs ?? ONE_HOUR_MS;
      void this.runHourlyTradeWatch();
      this.tradeWatchTimer = setInterval(() => {
        void this.runHourlyTradeWatch();
      }, tradeMs);
    }

    this.syncTimer = setInterval(() => {
      void this.runScheduleSync();
    }, syncMs);
  }

  stop(): void {
    this.stopped = true;
    if (this.syncTimer) {
      clearInterval(this.syncTimer);
      this.syncTimer = undefined;
    }
    if (this.pollTimer) {
      clearTimeout(this.pollTimer);
      this.pollTimer = undefined;
    }
    if (this.backupTimer) {
      clearInterval(this.backupTimer);
      this.backupTimer = undefined;
    }
    if (this.newsTimer) {
      clearInterval(this.newsTimer);
      this.newsTimer = undefined;
    }
    if (this.tradeWatchTimer) {
      clearInterval(this.tradeWatchTimer);
      this.tradeWatchTimer = undefined;
    }
  }

  async runHourlyTradeWatch(nowInput?: Date): Promise<boolean> {
    const onHourlyTradeWatch = this.options.onHourlyTradeWatch;
    if (!onHourlyTradeWatch || this.tradeWatching || this.stopped) {
      return false;
    }
    const now = nowInput ?? (this.options.nowProvider ?? (() => new Date()))();
    this.tradeWatching = true;
    const startedAt = Date.now();
    try {
      await this.runExclusiveNewsTask(() => onHourlyTradeWatch(now));
      this.options.logger.info(
        {
          guildId: this.options.guildId,
          operation: 'hourly_trade_watch',
          status: 'ok',
          durationMs: Date.now() - startedAt,
        },
        'Completed hourly confirmed trade & signing watch'
      );
      return true;
    } catch (err) {
      this.options.logger.error(
        {
          err,
          guildId: this.options.guildId,
          operation: 'hourly_trade_watch',
          status: 'failed',
          durationMs: Date.now() - startedAt,
        },
        'Failed hourly confirmed trade & signing watch task'
      );
      return false;
    } finally {
      this.tradeWatching = false;
    }
  }

  async runNewsDigestIfDue(nowInput?: Date): Promise<boolean> {
    const onNewsDigest = this.options.onNewsDigest;
    if (!onNewsDigest || this.digesting || this.stopped) {
      return false;
    }
    const now = nowInput ?? (this.options.nowProvider ?? (() => new Date()))();
    const slotKey = getHktDigestSlotKey(now);
    if (!slotKey || slotKey === this.lastDigestSlotKey) {
      return false;
    }
    this.digesting = true;
    this.lastDigestSlotKey = slotKey;
    const startedAt = Date.now();
    try {
      await this.runExclusiveNewsTask(() => onNewsDigest(now));
      this.options.logger.info(
        {
          guildId: this.options.guildId,
          operation: 'news_digest',
          slotKey,
          status: 'ok',
          durationMs: Date.now() - startedAt,
        },
        'Completed scheduled news digest'
      );
      return true;
    } catch (err) {
      this.options.logger.error(
        {
          err,
          guildId: this.options.guildId,
          operation: 'news_digest',
          slotKey,
          status: 'failed',
          durationMs: Date.now() - startedAt,
        },
        'Failed scheduled news digest task'
      );
      return false;
    } finally {
      this.digesting = false;
    }
  }

  async runDailyBackupTask(): Promise<void> {
    if (!this.options.onDailyBackup || this.backingUp || this.stopped) {
      return;
    }
    this.backingUp = true;
    try {
      await this.options.onDailyBackup();
    } catch (err) {
      this.options.logger.error(
        { err, guildId: this.options.guildId, operation: 'daily_backup', status: 'failed' },
        'Failed daily SQLite backup task'
      );
    } finally {
      this.backingUp = false;
    }
  }

  async runScheduleSync(): Promise<void> {
    if (this.syncing || this.stopped) {
      return;
    }
    this.syncing = true;
    const startedAt = Date.now();
    let succeededCount = 0;
    let failedCount = 0;
    let totalSynced = 0;
    try {
      for (const provider of this.options.providers) {
        try {
          const syncedCount = await this.options.evaluator.syncSchedule(provider);
          succeededCount += 1;
          totalSynced += syncedCount;
          this.options.watchdog?.recordSuccess(provider.name);
          this.options.logger.info(
            { provider: provider.name, league: provider.leagueCode, syncedCount, status: 'ok' },
            'Synced upcoming league schedule'
          );
        } catch (err) {
          failedCount += 1;
          this.options.logger.error(
            { err, provider: provider.name, league: provider.leagueCode, status: 'failed' },
            'Failed to sync league schedule'
          );
          await this.options.watchdog?.recordFailure(provider.name, err);
        }
      }
      this.options.logger.info(
        {
          guildId: this.options.guildId,
          operation: 'schedule_sync',
          status: summarizeBatchStatus(succeededCount, failedCount),
          providersSucceeded: succeededCount,
          providersFailed: failedCount,
          totalSynced,
          durationMs: Date.now() - startedAt,
        },
        'Completed league schedule sync'
      );
    } finally {
      this.syncing = false;
    }
  }

  async runActivePoll(): Promise<void> {
    if (this.polling || this.stopped) {
      return;
    }
    this.polling = true;
    const startedAt = Date.now();
    let succeededCount = 0;
    let failedCount = 0;
    let preGameSent = 0;
    let finalSent = 0;
    try {
      for (const provider of this.options.providers) {
        try {
          const res = await this.options.evaluator.evaluateActiveMatches(
            this.options.guildId,
            provider
          );
          succeededCount += 1;
          preGameSent += res?.preGameSent ?? 0;
          finalSent += res?.finalSent ?? 0;
          this.options.watchdog?.recordSuccess(provider.name);
        } catch (err) {
          failedCount += 1;
          this.options.logger.error(
            { err, provider: provider.name, league: provider.leagueCode, status: 'failed' },
            'Failed active match poll'
          );
          await this.options.watchdog?.recordFailure(provider.name, err);
        }
      }
      const pollingMode = this.getPollingMode();
      const isIdle =
        failedCount === 0 &&
        preGameSent === 0 &&
        finalSent === 0 &&
        pollingMode === 'normal';
      const pollLog = {
        guildId: this.options.guildId,
        operation: 'active_poll',
        status: summarizeBatchStatus(succeededCount, failedCount),
        pollingMode,
        providersSucceeded: succeededCount,
        providersFailed: failedCount,
        preGameSent,
        finalSent,
        durationMs: Date.now() - startedAt,
      };
      if (isIdle) {
        this.options.logger.debug(pollLog, 'Completed active match poll');
      } else {
        this.options.logger.info(pollLog, 'Completed active match poll');
      }
    } finally {
      this.polling = false;
    }
  }
}
