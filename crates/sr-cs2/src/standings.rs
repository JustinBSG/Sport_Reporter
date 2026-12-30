//! Valve Regional Standings (VRS) parser, cached fetcher, and roster fallback
//! matching `src/providers/cs2/cs2Standings.ts`.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use chrono::{DateTime, Datelike, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sr_core::domain::BoxError;
use sr_core::http::{default_http_client, FetchOptions, HttpClient};

use crate::team_mapper::{canonicalize_cs2_team_id, get_cs2_team_code};

pub const CS2_STANDINGS_REGIONS: [Cs2StandingsRegion; 4] = [
    Cs2StandingsRegion::Global,
    Cs2StandingsRegion::Europe,
    Cs2StandingsRegion::Americas,
    Cs2StandingsRegion::Asia,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cs2StandingsRegion {
    Global,
    Europe,
    Americas,
    Asia,
}

impl Cs2StandingsRegion {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Europe => "europe",
            Self::Americas => "americas",
            Self::Asia => "asia",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Global => "Global (VRS)",
            Self::Europe => "Europe (VRS)",
            Self::Americas => "Americas (VRS)",
            Self::Asia => "Asia (VRS)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2StandingsRow {
    pub rank: u32,
    pub points: u32,
    pub team_name: String,
    pub team_code: String,
    pub canonical_id: String,
    pub roster: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2StandingsResult {
    pub region: Cs2StandingsRegion,
    pub as_of_date: String,
    pub rows: Vec<Cs2StandingsRow>,
}

#[derive(Default)]
pub struct FetchCs2StandingsOptions<'a> {
    pub client: Option<&'a dyn HttpClient>,
    pub now: Option<DateTime<Utc>>,
}

const VRS_USER_AGENT: &str = "SportReporterBot/2.4 (+https://github.com/JustinBSG/Sport_Reporter)";
const SIX_HOURS_MS: i64 = 6 * 60 * 60 * 1000;

static AS_OF_DATE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)Standings as of\s+(\d{4}_\d{2}_\d{2})").expect("regex"));

struct CachedStandings {
    fetched_at_ms: i64,
    result: Cs2StandingsResult,
}

static STANDINGS_CACHE: LazyLock<Mutex<HashMap<Cs2StandingsRegion, CachedStandings>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn parse_valve_vrs_markdown(markdown: &str, region: Cs2StandingsRegion) -> Cs2StandingsResult {
    let as_of_date = AS_OF_DATE_RE
        .captures(markdown)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().replace('_', "-"))
        .unwrap_or_else(|| "Unknown".to_owned());

    let mut rows = Vec::new();
    for raw_line in markdown.lines() {
        let line = raw_line.trim();
        if !line.starts_with('|') {
            continue;
        }
        let parts: Vec<&str> = line.split('|').map(str::trim).collect();
        // Expected: ["", rank, points, teamName, rosterCsv, detailsLink, ""]
        let rank_str = parts.get(1).copied().unwrap_or("");
        let points_str = parts.get(2).copied().unwrap_or("");
        let team_name = parts.get(3).copied().unwrap_or("");
        let roster_csv = parts.get(4).copied().unwrap_or("");
        if rank_str.is_empty()
            || !rank_str.bytes().all(|b| b.is_ascii_digit())
            || points_str.is_empty()
            || !points_str.bytes().all(|b| b.is_ascii_digit())
            || team_name.is_empty()
        {
            continue;
        }
        let (Ok(rank), Ok(points)) = (rank_str.parse::<u32>(), points_str.parse::<u32>()) else {
            continue;
        };
        let roster: Vec<String> = roster_csv
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect();

        rows.push(Cs2StandingsRow {
            rank,
            points,
            team_name: team_name.to_owned(),
            team_code: get_cs2_team_code(team_name),
            canonical_id: canonicalize_cs2_team_id(team_name),
            roster,
        });
    }

    Cs2StandingsResult {
        region,
        as_of_date,
        rows,
    }
}

async fn fetch_latest_vrs_file_url(
    region: Cs2StandingsRegion,
    year: i32,
    client: &dyn HttpClient,
) -> Result<Option<String>, BoxError> {
    let url = format!(
        "https://api.github.com/repos/ValveSoftware/counter-strike_regional_standings/contents/live/{year}"
    );
    let data = client
        .fetch_json(
            &url,
            FetchOptions::default()
                .with_header("User-Agent", VRS_USER_AGENT)
                .with_header("Accept", "application/vnd.github+json"),
        )
        .await?;
    let Some(entries) = data.as_array() else {
        return Ok(None);
    };

    let prefix = format!("standings_{}_", region.as_str());
    let mut matching: Vec<(&str, &str)> = entries
        .iter()
        .filter_map(|entry| {
            let name = entry.get("name")?.as_str()?;
            let download_url = entry.get("download_url")?.as_str()?;
            if name.starts_with(&prefix) && name.ends_with(".md") {
                Some((name, download_url))
            } else {
                None
            }
        })
        .collect();
    matching.sort_by(|a, b| a.0.cmp(b.0));

    Ok(matching.last().map(|(_, url)| (*url).to_owned()))
}

pub async fn fetch_cs2_standings(
    region: Cs2StandingsRegion,
    options: FetchCs2StandingsOptions<'_>,
) -> Result<Cs2StandingsResult, BoxError> {
    let now = options.now.unwrap_or_else(Utc::now);
    let now_ms = now.timestamp_millis();
    let use_cache = options.client.is_none();

    if use_cache {
        let guard = STANDINGS_CACHE.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(cached) = guard.get(&region) {
            if now_ms.saturating_sub(cached.fetched_at_ms) < SIX_HOURS_MS {
                return Ok(cached.result.clone());
            }
        }
    }

    let client = options
        .client
        .unwrap_or_else(|| default_http_client() as &dyn HttpClient);
    let current_year = now.year();

    let mut download_url = None;
    for year in [current_year, current_year - 1] {
        if let Ok(Some(url)) = fetch_latest_vrs_file_url(region, year, client).await {
            download_url = Some(url);
            break;
        }
    }

    let Some(download_url) = download_url else {
        if use_cache {
            let guard = STANDINGS_CACHE.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(stale) = guard.get(&region) {
                return Ok(stale.result.clone());
            }
        }
        return Err(format!(
            "Could not locate Valve VRS standings file for region \"{}\"",
            region.as_str()
        )
        .into());
    };

    let markdown = client
        .fetch_text(
            &download_url,
            FetchOptions::default()
                .with_header("User-Agent", VRS_USER_AGENT)
                .with_header("Accept", "text/plain, text/markdown"),
        )
        .await?;
    let result = parse_valve_vrs_markdown(&markdown, region);

    if use_cache {
        let mut guard = STANDINGS_CACHE.lock().unwrap_or_else(|p| p.into_inner());
        guard.insert(
            region,
            CachedStandings {
                fetched_at_ms: now_ms,
                result: result.clone(),
            },
        );
    }

    Ok(result)
}

pub async fn fetch_valve_vrs_roster_for_team(
    team_name_or_id: &str,
    options: FetchCs2StandingsOptions<'_>,
) -> Result<Vec<String>, BoxError> {
    let target_id = canonicalize_cs2_team_id(team_name_or_id);
    let lower_name = team_name_or_id.trim().to_lowercase();
    let standings = fetch_cs2_standings(Cs2StandingsRegion::Global, options).await?;
    let found = standings
        .rows
        .into_iter()
        .find(|row| row.canonical_id == target_id || row.team_name.to_lowercase() == lower_name);
    Ok(found
        .map(|row| row.roster.into_iter().take(5).collect())
        .unwrap_or_default())
}
