import type Database from 'better-sqlite3';
import type { ProviderHealthRecord } from '../domain/types.js';

interface ProviderHealthRow {
  provider_name: string;
  last_success_at: string | null;
  last_error_at: string | null;
  consecutive_failures: number;
  last_http_status: number | null;
  last_error_snippet: string | null;
  last_alert_sent_at: string | null;
}

function mapHealthRow(row: ProviderHealthRow): ProviderHealthRecord {
  return {
    providerName: row.provider_name,
    lastSuccessAt: row.last_success_at,
    lastErrorAt: row.last_error_at,
    consecutiveFailures: row.consecutive_failures,
    lastHttpStatus: row.last_http_status,
    lastErrorSnippet: row.last_error_snippet,
    lastAlertSentAt: row.last_alert_sent_at,
  };
}

const WHITESPACE_RE = /\s+/g;

function sanitizeSnippet(raw: string | null | undefined): string | null {
  if (!raw) {
    return null;
  }
  const normalized = raw.replace(WHITESPACE_RE, ' ').trim();
  return normalized.length > 0 ? normalized.slice(0, 300) : null;
}

export class HealthRepository {
  private readonly getProviderStmt: Database.Statement;
  private readonly listProvidersStmt: Database.Statement;
  private readonly upsertSuccessStmt: Database.Statement;
  private readonly upsertFailureStmt: Database.Statement;
  private readonly markAlertSentStmt: Database.Statement;

  constructor(private readonly db: Database.Database) {
    this.getProviderStmt = this.db.prepare(
      `SELECT provider_name, last_success_at, last_error_at, consecutive_failures,
              last_http_status, last_error_snippet, last_alert_sent_at
       FROM provider_health
       WHERE provider_name = ?`
    );
    this.listProvidersStmt = this.db.prepare(
      `SELECT provider_name, last_success_at, last_error_at, consecutive_failures,
              last_http_status, last_error_snippet, last_alert_sent_at
       FROM provider_health
       ORDER BY provider_name ASC`
    );
    this.upsertSuccessStmt = this.db.prepare(
      `INSERT INTO provider_health (
         provider_name, last_success_at, last_error_at, consecutive_failures,
         last_http_status, last_error_snippet, last_alert_sent_at
       )
       VALUES (?, ?, NULL, 0, NULL, NULL, NULL)
       ON CONFLICT(provider_name) DO UPDATE SET
         last_success_at = excluded.last_success_at,
         consecutive_failures = 0,
         last_http_status = NULL,
         last_error_snippet = NULL
       RETURNING provider_name, last_success_at, last_error_at, consecutive_failures,
                 last_http_status, last_error_snippet, last_alert_sent_at`
    );
    this.upsertFailureStmt = this.db.prepare(
      `INSERT INTO provider_health (
         provider_name, last_success_at, last_error_at, consecutive_failures,
         last_http_status, last_error_snippet, last_alert_sent_at
       )
       VALUES (?, NULL, ?, 1, ?, ?, NULL)
       ON CONFLICT(provider_name) DO UPDATE SET
         last_error_at = excluded.last_error_at,
         consecutive_failures = provider_health.consecutive_failures + 1,
         last_http_status = excluded.last_http_status,
         last_error_snippet = excluded.last_error_snippet
       RETURNING provider_name, last_success_at, last_error_at, consecutive_failures,
                 last_http_status, last_error_snippet, last_alert_sent_at`
    );
    this.markAlertSentStmt = this.db.prepare(
      `UPDATE provider_health
       SET last_alert_sent_at = ?
       WHERE provider_name = ?`
    );
  }

  getProviderHealth(providerName: string): ProviderHealthRecord | null {
    const row = this.getProviderStmt.get(providerName) as ProviderHealthRow | undefined;
    return row ? mapHealthRow(row) : null;
  }

  listProviderHealth(): ProviderHealthRecord[] {
    const rows = this.listProvidersStmt.all() as ProviderHealthRow[];
    return rows.map(mapHealthRow);
  }

  recordSuccess(providerName: string, now: Date = new Date()): ProviderHealthRecord {
    const timestamp = now.toISOString();
    const row = this.upsertSuccessStmt.get(providerName, timestamp) as ProviderHealthRow;
    return mapHealthRow(row);
  }

  recordFailure(
    providerName: string,
    httpStatus: number | null,
    errorSnippet: string,
    now: Date = new Date()
  ): ProviderHealthRecord {
    const timestamp = now.toISOString();
    const snippet = sanitizeSnippet(errorSnippet) ?? 'Unknown upstream error';
    const row = this.upsertFailureStmt.get(providerName, timestamp, httpStatus, snippet) as ProviderHealthRow;
    return mapHealthRow(row);
  }

  markAlertSent(providerName: string, now: Date = new Date()): void {
    this.markAlertSentStmt.run(now.toISOString(), providerName);
  }
}
