import { EmbedBuilder } from 'discord.js';
import type { AppLogger } from './logger.js';
import type { HealthRepository } from '../db/health.js';
import type { SettingsRepository } from '../db/repositories.js';
import { HttpFetchError } from '../providers/http.js';

export interface AlertDispatcher {
  sendEmbed(channelId: string, embed: EmbedBuilder, options?: { silent?: boolean }): Promise<string | null>;
  sendOwnerDm(userId: string, embed: EmbedBuilder): Promise<string | null>;
}

export interface HealthWatchdogOptions {
  guildId: string;
  ownerDiscordId?: string;
  healthRepo: HealthRepository;
  settingsRepo: SettingsRepository;
  dispatcher: AlertDispatcher;
  logger: AppLogger;
  failureThreshold?: number;
  alertCooldownMs?: number;
  nowProvider?: () => Date;
}

const DEFAULT_FAILURE_THRESHOLD = 3;
const DEFAULT_ALERT_COOLDOWN_MS = 12 * 60 * 60 * 1000;
const HEALTH_ALERT_COLOR = 0xd97706;

const URGENT_HTTP_STATUSES = new Set([401, 403, 429]);

function extractErrorDetails(err: unknown): { httpStatus: number | null; snippet: string } {
  if (err instanceof HttpFetchError) {
    const combined = err.snippet ? `${err.message} — ${err.snippet}` : err.message;
    return {
      httpStatus: err.status > 0 ? err.status : null,
      snippet: combined,
    };
  }
  const msg = err instanceof Error ? err.message : String(err);
  return {
    httpStatus: null,
    snippet: msg,
  };
}

function buildHealthAlertEmbed(
  providerName: string,
  consecutiveFailures: number,
  httpStatus: number | null,
  snippet: string
): EmbedBuilder {
  const statusLabel = httpStatus !== null ? `HTTP ${httpStatus}` : 'Network / Parse Error';
  const hint =
    httpStatus === 401 || httpStatus === 403
      ? 'Upstream API key or access header may have rotated. Check `.env` / Railway Variables or recent parser logs.'
      : httpStatus === 404 || httpStatus === 410
        ? 'Upstream endpoint returned Not Found / Gone — the feed URL may have moved or been discontinued. Check `/bot-status` and logs.'
        : httpStatus === 429
          ? 'Upstream rate limit hit. Check polling pace or optional Leaguepedia bot credentials.'
          : 'Upstream website format or connectivity may have changed. Check `/bot-status` and logs.';

  return new EmbedBuilder()
    .setColor(HEALTH_ALERT_COLOR)
    .setTitle(`Feed Health Warning — ${providerName}`)
    .setDescription(
      `Upstream sports feed **${providerName}** has failed **${consecutiveFailures}** consecutive time(s).`
    )
    .addFields(
      { name: 'Error Type', value: statusLabel, inline: true },
      { name: 'Consecutive Failures', value: String(consecutiveFailures), inline: true },
      { name: 'Diagnostic Snippet', value: `\`\`\`\n${snippet.slice(0, 300)}\n\`\`\`` },
      { name: 'Suggested Check', value: hint }
    );
}

export class HealthWatchdog {
  private readonly failureThreshold: number;
  private readonly alertCooldownMs: number;
  private readonly nowProvider: () => Date;

  constructor(private readonly options: HealthWatchdogOptions) {
    this.failureThreshold = Math.max(1, options.failureThreshold ?? DEFAULT_FAILURE_THRESHOLD);
    this.alertCooldownMs = Math.max(0, options.alertCooldownMs ?? DEFAULT_ALERT_COOLDOWN_MS);
    this.nowProvider = options.nowProvider ?? (() => new Date());
  }

  recordSuccess(providerName: string): void {
    const previous = this.options.healthRepo.getProviderHealth(providerName);
    this.options.healthRepo.recordSuccess(providerName, this.nowProvider());

    if (previous && previous.consecutiveFailures >= this.failureThreshold) {
      this.options.logger.info(
        { provider: providerName, clearedFailures: previous.consecutiveFailures },
        'Feed health recovered'
      );
    }
  }

  async recordFailure(
    providerName: string,
    err: unknown,
    options?: { immediateOn429?: boolean }
  ): Promise<boolean> {
    const now = this.nowProvider();
    const { httpStatus, snippet } = extractErrorDetails(err);
    const updated = this.options.healthRepo.recordFailure(providerName, httpStatus, snippet, now);

    const isUrgentBurst =
      httpStatus !== null &&
      URGENT_HTTP_STATUSES.has(httpStatus) &&
      (updated.consecutiveFailures >= 2 || (options?.immediateOn429 === true && httpStatus === 429));
    const thresholdReached = updated.consecutiveFailures >= this.failureThreshold || isUrgentBurst;

    if (!thresholdReached) {
      return false;
    }

    if (this.alertCooldownMs > 0 && updated.lastAlertSentAt) {
      const lastSentMs = Date.parse(updated.lastAlertSentAt);
      if (!Number.isNaN(lastSentMs) && now.getTime() - lastSentMs < this.alertCooldownMs) {
        return false;
      }
    }

    const embed = buildHealthAlertEmbed(
      providerName,
      updated.consecutiveFailures,
      httpStatus,
      updated.lastErrorSnippet ?? snippet
    );

    const delivered = await this.dispatchAlert(providerName, embed);
    if (delivered) {
      this.options.healthRepo.markAlertSent(providerName, now);
    }
    return delivered;
  }

  private async dispatchAlert(providerName: string, embed: EmbedBuilder): Promise<boolean> {
    const settings = this.options.settingsRepo.getServerSettings(this.options.guildId);
    const healthChannelId = settings?.healthChannelId;

    if (healthChannelId) {
      try {
        await this.options.dispatcher.sendEmbed(healthChannelId, embed, { silent: true });
        this.options.logger.warn(
          { provider: providerName, channelId: healthChannelId },
          'Dispatched feed health alert to health channel'
        );
        return true;
      } catch (err) {
        this.options.logger.error(
          { err, provider: providerName, channelId: healthChannelId },
          'Failed sending health alert to configured channel; trying owner DM fallback'
        );
      }
    }

    const ownerId = this.options.ownerDiscordId?.trim();
    if (!ownerId) {
      this.options.logger.warn(
        { provider: providerName },
        'Feed health threshold reached, but no health channel or OWNER_DISCORD_ID is configured'
      );
      return false;
    }

    try {
      await this.options.dispatcher.sendOwnerDm(ownerId, embed);
      this.options.logger.warn(
        { provider: providerName, ownerDiscordId: ownerId },
        'Dispatched feed health alert via owner DM fallback'
      );
      return true;
    } catch (err) {
      this.options.logger.error(
        { err, provider: providerName, ownerDiscordId: ownerId },
        'Failed dispatching feed health alert to owner DM'
      );
      return false;
    }
  }
}
