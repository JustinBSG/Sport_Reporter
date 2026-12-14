import type { HealthWatchdog } from './healthWatchdog.js';
import type { AppLogger } from './logger.js';
import type { MatchEvaluator } from './matchEvaluator.js';
import type { LeagueProvider } from '../domain/types.js';

export interface SchedulerOptions {
  guildId: string;
  providers: LeagueProvider[];
  evaluator: MatchEvaluator;
  logger: AppLogger;
  watchdog?: HealthWatchdog;
  onDailyBackup?: () => Promise<void>;
  scheduleSyncIntervalMs?: number;
  activePollIntervalMs?: number;
  dailyBackupIntervalMs?: number;
}

const SIX_HOURS_MS = 6 * 60 * 60 * 1000;
const TWO_AND_HALF_MINUTES_MS = 150 * 1000;
const TWENTY_FOUR_HOURS_MS = 24 * 60 * 60 * 1000;

export class AdaptiveScheduler {
  private syncTimer: NodeJS.Timeout | undefined;
  private pollTimer: NodeJS.Timeout | undefined;
  private backupTimer: NodeJS.Timeout | undefined;
  private syncing = false;
  private polling = false;
  private backingUp = false;
  private stopped = false;

  constructor(private readonly options: SchedulerOptions) {}

  start(): void {
    this.stopped = false;
    const syncMs = this.options.scheduleSyncIntervalMs ?? SIX_HOURS_MS;
    const pollMs = this.options.activePollIntervalMs ?? TWO_AND_HALF_MINUTES_MS;
    const backupMs = this.options.dailyBackupIntervalMs ?? TWENTY_FOUR_HOURS_MS;

    void this.runScheduleSync().then(() => {
      if (!this.stopped) {
        return this.runActivePoll();
      }
      return undefined;
    });

    if (this.options.onDailyBackup) {
      void this.runDailyBackupTask();
      this.backupTimer = setInterval(() => {
        void this.runDailyBackupTask();
      }, backupMs);
    }

    this.syncTimer = setInterval(() => {
      void this.runScheduleSync();
    }, syncMs);

    this.pollTimer = setInterval(() => {
      void this.runActivePoll();
    }, pollMs);
  }

  stop(): void {
    this.stopped = true;
    if (this.syncTimer) {
      clearInterval(this.syncTimer);
      this.syncTimer = undefined;
    }
    if (this.pollTimer) {
      clearInterval(this.pollTimer);
      this.pollTimer = undefined;
    }
    if (this.backupTimer) {
      clearInterval(this.backupTimer);
      this.backupTimer = undefined;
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
      this.options.logger.error({ err }, 'Failed daily SQLite backup task');
    } finally {
      this.backingUp = false;
    }
  }

  async runScheduleSync(): Promise<void> {
    if (this.syncing || this.stopped) {
      return;
    }
    this.syncing = true;
    try {
      for (const provider of this.options.providers) {
        try {
          const syncedCount = await this.options.evaluator.syncSchedule(provider);
          this.options.watchdog?.recordSuccess(provider.name);
          this.options.logger.info(
            { provider: provider.name, league: provider.leagueCode, syncedCount },
            'Synced upcoming league schedule'
          );
        } catch (err) {
          this.options.logger.error(
            { err, provider: provider.name, league: provider.leagueCode },
            'Failed to sync league schedule'
          );
          await this.options.watchdog?.recordFailure(provider.name, err);
        }
      }
    } finally {
      this.syncing = false;
    }
  }

  async runActivePoll(): Promise<void> {
    if (this.polling || this.stopped) {
      return;
    }
    this.polling = true;
    try {
      for (const provider of this.options.providers) {
        try {
          await this.options.evaluator.evaluateActiveMatches(this.options.guildId, provider);
          this.options.watchdog?.recordSuccess(provider.name);
        } catch (err) {
          this.options.logger.error(
            { err, provider: provider.name, league: provider.leagueCode },
            'Failed active match poll'
          );
          await this.options.watchdog?.recordFailure(provider.name, err);
        }
      }
    } finally {
      this.polling = false;
    }
  }
}
