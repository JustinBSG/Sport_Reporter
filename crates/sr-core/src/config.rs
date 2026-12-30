//! Environment configuration loader matching `src/config/env.ts`.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

pub const DEFAULT_LOL_ESPORTS_API_KEY: &str = "0TvQnueqKa5mxJntVWt0w4LpLfEkrV1Ta8rQBb9Z";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Fatal,
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fatal => "fatal",
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }

    /// Maps `LogLevel` to a `tracing` directive level (`fatal` maps to `error`).
    pub const fn to_tracing_directive(self) -> &'static str {
        match self {
            Self::Fatal | Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LogLevel {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "fatal" => Ok(Self::Fatal),
            "error" => Ok(Self::Error),
            "warn" => Ok(Self::Warn),
            "info" => Ok(Self::Info),
            "debug" => Ok(Self::Debug),
            "trace" => Ok(Self::Trace),
            other => Err(format!(
                "Invalid enum value '{other}'. Expected 'fatal' | 'error' | 'warn' | 'info' | 'debug' | 'trace'"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub message: String,
}

impl ConfigError {
    fn from_issues(issues: &[String]) -> Self {
        Self {
            message: format!(
                "Invalid environment configuration ({}). Copy .env.example to .env and fill in the required values.",
                issues.join("; ")
            ),
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ConfigError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub node_env: String,
    pub discord_bot_token: String,
    pub discord_client_id: String,
    pub discord_guild_id: String,
    pub owner_discord_id: Option<String>,
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub backups_dir: PathBuf,
    pub railway_volume_mount_path: Option<String>,
    pub data_dir_warning: Option<String>,
    pub lol_esports_api_key: String,
    pub valorant_esports_api_key: String,
    pub leaguepedia_bot_user: Option<String>,
    pub leaguepedia_bot_pass: Option<String>,
    pub log_level: LogLevel,
}

fn optional_non_empty(map: &BTreeMap<String, String>, key: &str) -> Option<String> {
    map.get(key)
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .map(ToOwned::to_owned)
}

fn required_non_empty(
    map: &BTreeMap<String, String>,
    key: &str,
    issues: &mut Vec<String>,
) -> String {
    match map.get(key) {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                issues.push(format!("{key}: {key} is required"));
                String::new()
            } else {
                trimmed.to_owned()
            }
        }
        None => {
            issues.push(format!("{key}: Required"));
            String::new()
        }
    }
}

/// Lexically resolves a path against `cwd` (matching Node's `path.resolve` without hitting disk).
pub fn resolve_path_from_cwd(raw: &str, cwd: &Path) -> PathBuf {
    let joined = {
        let p = Path::new(raw);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.join(p)
        }
    };

    let mut normalized = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                // Do not pop past a root directory or drive prefix.
                let last = normalized.components().next_back();
                if matches!(last, Some(Component::Normal(_))) {
                    normalized.pop();
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

/// Loads and validates `AppConfig` from any key-value iterator using the process working directory.
pub fn load_env<I, K, V>(source: I) -> Result<AppConfig, ConfigError>
where
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<str>,
    V: AsRef<str>,
{
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    load_env_with_cwd(source, &cwd)
}

/// Loads and validates `AppConfig` from any key-value iterator, resolving relative paths from `cwd`.
pub fn load_env_with_cwd<I, K, V>(source: I, cwd: &Path) -> Result<AppConfig, ConfigError>
where
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<str>,
    V: AsRef<str>,
{
    let mut map = BTreeMap::new();
    for (k, v) in source {
        map.insert(k.as_ref().to_owned(), v.as_ref().to_owned());
    }

    let mut issues = Vec::new();
    let discord_bot_token = required_non_empty(&map, "DISCORD_BOT_TOKEN", &mut issues);
    let discord_client_id = required_non_empty(&map, "DISCORD_CLIENT_ID", &mut issues);
    let discord_guild_id = required_non_empty(&map, "DISCORD_GUILD_ID", &mut issues);

    let log_level = match map.get("LOG_LEVEL") {
        None => LogLevel::Info,
        Some(raw) => match LogLevel::from_str(raw) {
            Ok(level) => level,
            Err(err) => {
                issues.push(format!("LOG_LEVEL: {err}"));
                LogLevel::Info
            }
        },
    };

    if !issues.is_empty() {
        return Err(ConfigError::from_issues(&issues));
    }

    let node_env = optional_non_empty(&map, "NODE_ENV").unwrap_or_else(|| "development".to_owned());
    let railway_volume_mount_path = optional_non_empty(&map, "RAILWAY_VOLUME_MOUNT_PATH");
    let configured_data_dir = optional_non_empty(&map, "DATA_DIR");

    let (data_dir, data_dir_warning) = if let Some(ref mount_path) = railway_volume_mount_path {
        let volume_root = resolve_path_from_cwd(mount_path, cwd);
        match configured_data_dir {
            None => (volume_root, None),
            Some(ref configured) => {
                let candidate = resolve_path_from_cwd(configured, cwd);
                // Path::starts_with compares path components, preventing `/data2` matching `/data`.
                let is_inside_volume =
                    candidate == volume_root || candidate.starts_with(&volume_root);
                if is_inside_volume {
                    (candidate, None)
                } else {
                    let warning = format!(
                        "DATA_DIR ({configured} -> {}) points outside RAILWAY_VOLUME_MOUNT_PATH ({}); using persistent volume {} instead to prevent data loss on redeploy",
                        candidate.display(),
                        volume_root.display(),
                        volume_root.display()
                    );
                    (volume_root, Some(warning))
                }
            }
        }
    } else {
        let default_data_dir = if node_env == "production" {
            "/data"
        } else {
            "./data"
        };
        let target = configured_data_dir.as_deref().unwrap_or(default_data_dir);
        (resolve_path_from_cwd(target, cwd), None)
    };

    let lol_esports_api_key = optional_non_empty(&map, "LOL_ESPORTS_API_KEY")
        .unwrap_or_else(|| DEFAULT_LOL_ESPORTS_API_KEY.to_owned());
    let valorant_esports_api_key = optional_non_empty(&map, "VALORANT_ESPORTS_API_KEY")
        .or_else(|| optional_non_empty(&map, "LOL_ESPORTS_API_KEY"))
        .unwrap_or_else(|| DEFAULT_LOL_ESPORTS_API_KEY.to_owned());

    let db_path = data_dir.join("sport_reporter.db");
    let backups_dir = data_dir.join("backups");

    Ok(AppConfig {
        node_env,
        discord_bot_token,
        discord_client_id,
        discord_guild_id,
        owner_discord_id: optional_non_empty(&map, "OWNER_DISCORD_ID"),
        data_dir,
        db_path,
        backups_dir,
        railway_volume_mount_path,
        data_dir_warning,
        lol_esports_api_key,
        valorant_esports_api_key,
        leaguepedia_bot_user: optional_non_empty(&map, "LEAGUEPEDIA_BOT_USER"),
        leaguepedia_bot_pass: optional_non_empty(&map, "LEAGUEPEDIA_BOT_PASS"),
        log_level,
    })
}

/// Loads and validates `AppConfig` directly from the current process environment.
pub fn load_env_from_process() -> Result<AppConfig, ConfigError> {
    load_env(std::env::vars())
}
