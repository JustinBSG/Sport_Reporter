//! ESPN NBA conference standings parser matching `src/providers/espn/nbaStandings.ts`.

use std::cmp::Ordering;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sr_core::domain::BoxError;
use sr_core::http::{FetchOptions, HttpClient};

use crate::espn_schemas::{deserialize_string_value, js_round, parse_float_js};

const NBA_STANDINGS_URL: &str = "https://site.api.espn.com/apis/v2/sports/basketball/nba/standings";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NbaStandingRow {
    pub seed: i64,
    pub team_id: String,
    pub team_name: String,
    pub abbreviation: String,
    pub wins: i64,
    pub losses: i64,
    pub win_pct: String,
    pub games_behind: String,
    pub streak: String,
    pub last_ten: String,
    pub differential: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NbaStandingsResult {
    pub east: Vec<NbaStandingRow>,
    pub west: Vec<NbaStandingRow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStandingStat {
    name: String,
    #[serde(default)]
    value: Option<f64>,
    #[serde(default)]
    display_value: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStandingTeam {
    #[serde(deserialize_with = "deserialize_string_value")]
    id: String,
    display_name: String,
    abbreviation: String,
}

#[derive(Deserialize)]
struct RawStandingEntry {
    team: RawStandingTeam,
    #[serde(default)]
    stats: Vec<RawStandingStat>,
}

#[derive(Deserialize)]
struct RawStandingsContainer {
    #[serde(default)]
    entries: Vec<RawStandingEntry>,
}

#[derive(Deserialize)]
struct RawStandingsChild {
    name: String,
    standings: RawStandingsContainer,
}

#[derive(Deserialize)]
struct RawStandingsResponse {
    #[serde(default)]
    children: Vec<RawStandingsChild>,
}

fn parse_entry(raw_entry: RawStandingEntry) -> NbaStandingRow {
    let by_name: HashMap<&str, &RawStandingStat> = raw_entry
        .stats
        .iter()
        .map(|s| (s.name.as_str(), s))
        .collect();
    let val = |key: &str, fallback: f64| -> i64 {
        js_round(by_name.get(key).and_then(|s| s.value).unwrap_or(fallback))
    };
    let display = |key: &str, fallback: &str| -> String {
        by_name
            .get(key)
            .and_then(|s| s.display_value.as_deref())
            .unwrap_or(fallback)
            .to_owned()
    };

    NbaStandingRow {
        seed: val("playoffSeed", 99.0),
        team_id: raw_entry.team.id,
        team_name: raw_entry.team.display_name,
        abbreviation: raw_entry.team.abbreviation,
        wins: val("wins", 0.0),
        losses: val("losses", 0.0),
        win_pct: display("winPercent", ".000"),
        games_behind: display("gamesBehind", "-"),
        streak: display("streak", "-"),
        last_ten: display("Last Ten Games", "-"),
        differential: display("differential", "0.0"),
    }
}

fn sort_conference_rows(mut rows: Vec<NbaStandingRow>) -> Vec<NbaStandingRow> {
    rows.sort_by(|a, b| {
        if a.seed != b.seed {
            return a.seed.cmp(&b.seed);
        }
        let a_pct = parse_float_js(Some(&a.win_pct), f64::NAN);
        let b_pct = parse_float_js(Some(&b.win_pct), f64::NAN);
        let diff = b_pct - a_pct;
        if diff.is_finite() && diff != 0.0 {
            return diff.partial_cmp(&0.0).unwrap_or(Ordering::Equal);
        }
        b.wins.cmp(&a.wins)
    });
    rows
}

pub fn parse_nba_standings(raw: &Value) -> Result<NbaStandingsResult, BoxError> {
    let parsed: RawStandingsResponse = serde_json::from_value(raw.clone())?;
    let mut east = Vec::new();
    let mut west = Vec::new();

    for child in parsed.children {
        let lower_name = child.name.to_lowercase();
        let rows = sort_conference_rows(
            child
                .standings
                .entries
                .into_iter()
                .map(parse_entry)
                .collect(),
        );
        if lower_name.contains("east") {
            east = rows;
        } else if lower_name.contains("west") {
            west = rows;
        }
    }

    Ok(NbaStandingsResult { east, west })
}

pub async fn fetch_nba_standings(http: &dyn HttpClient) -> Result<NbaStandingsResult, BoxError> {
    let raw = http
        .fetch_json(NBA_STANDINGS_URL, FetchOptions::default())
        .await?;
    parse_nba_standings(&raw)
}
