//! SQLite persistence layer for Sport Reporter.

pub mod backup;
pub mod database;
pub mod error;
pub mod health;
pub mod matches;
pub mod news;
pub mod repositories;
pub mod seed_catalog;
pub mod subscriptions;

pub use backup::{
    export_config_json, import_config_json, run_daily_backup, ConfigImportActor,
    ConfigImportSummary, ConfigSnapshot, ConfigSnapshotRoute, ConfigSnapshotSettings,
    ConfigSnapshotSubscription, DailyBackupOptions, DailyBackupResult, DEFAULT_RETENTION_DAYS,
};
pub use database::{init_database, Database, WalCheckpointMode, WalCheckpointResult};
pub use error::{DbError, DbResult};
pub use health::HealthRepository;
pub use matches::{LiveMatch, MatchRepository};
pub use news::{NewsRepository, SeenNewsEntry};
pub use repositories::SettingsRepository;
pub use seed_catalog::{default_team_catalog, SeedTeamEntry, DEFAULT_TEAM_CATALOG};
pub use sr_core::domain::{NewsCategory, NewsReportState, NewsStreamKey};
pub use sr_core::news_dedup::SEEN_NEWS_RETENTION_DAYS;
pub use subscriptions::{AddSubscriptionInput, AddSubscriptionResult, SubscriptionRepository};
