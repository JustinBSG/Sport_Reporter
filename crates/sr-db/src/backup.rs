//! Online SQLite backup, 7-day retention pruning, and portable JSON config export/import
//! matching `src/db/backup.ts`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use rusqlite::backup::Backup;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::database::Database;
use crate::error::{format_iso_ms, now_iso, DbError, DbResult};
use crate::repositories::SettingsRepository;
use crate::subscriptions::{AddSubscriptionInput, SubscriptionRepository};
use sr_core::domain::LeagueCode;

pub const DEFAULT_RETENTION_DAYS: i64 = 7;

const BACKUP_FILE_PREFIX: &str = "sport_reporter_";
const BACKUP_FILE_SUFFIX: &str = ".db";
const BACKUP_PAGES_PER_STEP: i32 = 100;

#[derive(Debug, Clone, Default)]
pub struct DailyBackupOptions {
    pub retention_days: Option<i64>,
    pub now: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyBackupResult {
    pub backup_path: PathBuf,
    pub pruned_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigImportActor {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigImportSummary {
    pub restored_routes: usize,
    pub restored_subscriptions: usize,
    pub default_channel_id: Option<String>,
    pub health_channel_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSnapshotSettings {
    pub default_channel_id: Option<String>,
    pub health_channel_id: Option<String>,
    #[serde(default)]
    pub news_channel_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSnapshotRoute {
    pub league_code: LeagueCode,
    pub channel_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSnapshotSubscription {
    pub league_code: LeagueCode,
    pub external_team_id: String,
    pub canonical_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_by_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_by_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSnapshot {
    pub version: u32,
    pub exported_at: String,
    pub guild_id: String,
    pub settings: ConfigSnapshotSettings,
    pub league_routes: Vec<ConfigSnapshotRoute>,
    pub subscriptions: Vec<ConfigSnapshotSubscription>,
}

impl ConfigSnapshot {
    fn validate(&self) -> DbResult<()> {
        if self.version != 1 {
            return Err(DbError::InvalidConfig(format!(
                "Unsupported config snapshot version: {}",
                self.version
            )));
        }
        if self.exported_at.is_empty() {
            return Err(DbError::InvalidConfig(
                "Config snapshot exportedAt must not be empty.".to_owned(),
            ));
        }
        if self.guild_id.is_empty() {
            return Err(DbError::InvalidConfig(
                "Config snapshot guildId must not be empty.".to_owned(),
            ));
        }
        for route in &self.league_routes {
            if route.channel_id.is_empty() {
                return Err(DbError::InvalidConfig(
                    "Config snapshot leagueRoutes channelId must not be empty.".to_owned(),
                ));
            }
        }
        for sub in &self.subscriptions {
            if sub.external_team_id.is_empty() || sub.canonical_name.is_empty() {
                return Err(DbError::InvalidConfig(
                    "Config snapshot subscription externalTeamId and canonicalName must not be empty.".to_owned(),
                ));
            }
        }
        Ok(())
    }
}

fn format_date_ymd(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%d").to_string()
}

fn parse_daily_backup_date(file_name: &str) -> Option<NaiveDate> {
    let date_part = file_name
        .strip_prefix(BACKUP_FILE_PREFIX)?
        .strip_suffix(BACKUP_FILE_SUFFIX)?;
    if date_part.len() != 10 {
        return None;
    }
    let bytes = date_part.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
    {
        return None;
    }
    NaiveDate::parse_from_str(date_part, "%Y-%m-%d").ok()
}

/// Runs SQLite's online backup API from an open source connection to `dst_path`.
pub fn backup_connection_to_path(src: &Connection, dst_path: &Path) -> DbResult<()> {
    if let Some(parent) = dst_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let mut dst = Connection::open(dst_path)?;
    let backup = Backup::new(src, &mut dst)?;
    backup.run_to_completion(BACKUP_PAGES_PER_STEP, Duration::from_millis(0), None)?;
    Ok(())
}

/// Creates `sport_reporter_YYYY-MM-DD.db` via SQLite online backup and prunes daily
/// backups strictly older than `retention_days` (default 7 days).
pub fn run_daily_backup(
    db: &Database,
    backups_dir: impl AsRef<Path>,
    options: DailyBackupOptions,
) -> DbResult<DailyBackupResult> {
    let backups_dir = backups_dir.as_ref();
    let retention_days = options
        .retention_days
        .unwrap_or(DEFAULT_RETENTION_DAYS)
        .max(1);
    let now = options.now.unwrap_or_else(Utc::now);

    fs::create_dir_all(backups_dir)?;
    let file_name = format!(
        "{BACKUP_FILE_PREFIX}{}{BACKUP_FILE_SUFFIX}",
        format_date_ymd(now)
    );
    let backup_path = backups_dir.join(&file_name);

    {
        let conn = db.lock()?;
        backup_connection_to_path(&conn, &backup_path)?;
    }

    let cutoff_date = now.date_naive() - chrono::Duration::days(retention_days);
    let mut pruned_files = Vec::new();

    for entry in fs::read_dir(backups_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(entry_name) = name.to_str() else {
            continue;
        };
        if entry_name == file_name {
            continue;
        }
        let Some(file_date) = parse_daily_backup_date(entry_name) else {
            continue;
        };
        if file_date < cutoff_date {
            fs::remove_file(entry.path())?;
            pruned_files.push(entry_name.to_owned());
        }
    }
    pruned_files.sort();

    info!(
        backup_path = %backup_path.display(),
        ?pruned_files,
        "Completed daily SQLite online backup"
    );
    Ok(DailyBackupResult {
        backup_path,
        pruned_files,
    })
}

/// Exports server settings, league routes, and subscriptions as formatted JSON.
pub fn export_config_json(
    settings_repo: &SettingsRepository,
    sub_repo: &SubscriptionRepository,
    guild_id: &str,
    now: DateTime<Utc>,
) -> DbResult<String> {
    let settings = settings_repo.get_server_settings(guild_id)?;
    let routes = settings_repo.get_league_channel_routes(guild_id)?;
    let subs = sub_repo.list_subscriptions(guild_id, None)?;

    let snapshot = ConfigSnapshot {
        version: 1,
        exported_at: format_iso_ms(now),
        guild_id: guild_id.to_owned(),
        settings: ConfigSnapshotSettings {
            default_channel_id: settings.as_ref().and_then(|s| s.default_channel_id.clone()),
            health_channel_id: settings.as_ref().and_then(|s| s.health_channel_id.clone()),
            news_channel_id: settings.as_ref().and_then(|s| s.news_channel_id.clone()),
        },
        league_routes: routes
            .into_iter()
            .map(|r| ConfigSnapshotRoute {
                league_code: r.league_code,
                channel_id: r.channel_id,
            })
            .collect(),
        subscriptions: subs
            .into_iter()
            .map(|s| ConfigSnapshotSubscription {
                league_code: s.league_code,
                external_team_id: s.external_team_id,
                canonical_name: s.canonical_name,
                added_by_id: Some(s.added_by_id),
                added_by_name: Some(s.added_by_name),
            })
            .collect(),
    };

    Ok(serde_json::to_string_pretty(&snapshot)?)
}

/// Validates and atomically imports a portable JSON config snapshot into SQLite.
pub fn import_config_json(
    db: &Database,
    guild_id: &str,
    raw_json: &str,
    actor: &ConfigImportActor,
) -> DbResult<ConfigImportSummary> {
    let snapshot: ConfigSnapshot = serde_json::from_str(raw_json).map_err(|err| {
        DbError::InvalidConfig(format!("Uploaded file is not valid JSON or schema: {err}"))
    })?;
    snapshot.validate()?;

    let now = now_iso();
    let mut conn = db.lock()?;
    let tx = conn.transaction()?;

    tx.execute(
        "INSERT INTO server_settings (guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(guild_id) DO UPDATE SET
           default_channel_id = excluded.default_channel_id,
           health_channel_id = excluded.health_channel_id,
           news_channel_id = excluded.news_channel_id,
           updated_by = excluded.updated_by,
           updated_at = excluded.updated_at",
        params![
            guild_id,
            snapshot.settings.default_channel_id,
            snapshot.settings.health_channel_id,
            snapshot.settings.news_channel_id,
            actor.name,
            now
        ],
    )?;

    tx.execute(
        "DELETE FROM league_channel_routes WHERE guild_id = ?1",
        params![guild_id],
    )?;

    let mut unique_routes: BTreeMap<LeagueCode, String> = BTreeMap::new();
    for route in snapshot.league_routes {
        unique_routes.insert(route.league_code, route.channel_id);
    }
    for (&league_code, channel_id) in &unique_routes {
        SettingsRepository::set_league_channel_route_with_conn(
            &tx,
            guild_id,
            league_code,
            channel_id,
            &actor.name,
        )?;
    }

    tx.execute(
        "DELETE FROM subscriptions WHERE guild_id = ?1",
        params![guild_id],
    )?;

    let mut restored_subscriptions = 0usize;
    for sub in snapshot.subscriptions {
        let result = SubscriptionRepository::add_subscription_with_conn(
            &tx,
            &AddSubscriptionInput {
                guild_id: guild_id.to_owned(),
                league_code: sub.league_code,
                external_team_id: sub.external_team_id,
                canonical_name: sub.canonical_name,
                added_by_id: sub.added_by_id.unwrap_or_else(|| actor.id.clone()),
                added_by_name: sub.added_by_name.unwrap_or_else(|| actor.name.clone()),
            },
        )?;
        if result.created {
            restored_subscriptions += 1;
        }
    }

    SettingsRepository::record_audit_with_conn(
        &tx,
        guild_id,
        &actor.id,
        &actor.name,
        "config_import",
        &format!(
            "Restored {restored_subscriptions} team(s) and {} route(s)",
            unique_routes.len()
        ),
    )?;

    tx.commit()?;

    Ok(ConfigImportSummary {
        restored_routes: unique_routes.len(),
        restored_subscriptions,
        default_channel_id: snapshot.settings.default_channel_id,
        health_channel_id: snapshot.settings.health_channel_id,
    })
}
