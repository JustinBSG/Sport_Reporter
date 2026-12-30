//! ESPN English Premier League standings parser matching
//! `src/providers/espn/eplStandings.ts`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sr_core::domain::BoxError;

use crate::provider::{default_json_fetcher, JsonFetcher};
use crate::schemas::{deserialize_optional_string_value, format_js_number, js_parse_float};

const EPL_STANDINGS_URL: &str = "https://site.api.espn.com/apis/v2/sports/soccer/eng.1/standings";

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStandingStat {
    name: String,
    value: Option<f64>,
    display_value: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStandingTeam {
    #[allow(dead_code)]
    #[serde(default, deserialize_with = "deserialize_optional_string_value")]
    id: Option<String>,
    display_name: String,
    abbreviation: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStandingEntry {
    team: RawStandingTeam,
    #[serde(default)]
    stats: Vec<RawStandingStat>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStandingsGroup {
    season_display_name: Option<String>,
    #[serde(default)]
    entries: Vec<RawStandingEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStandingsChild {
    name: Option<String>,
    standings: Option<RawStandingsGroup>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStandingsPayload {
    name: Option<String>,
    #[serde(default)]
    children: Vec<RawStandingsChild>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EplStandingRow {
    pub rank: i64,
    pub team_abbrev: String,
    pub team_name: String,
    pub played: i64,
    pub wins: i64,
    pub draws: i64,
    pub losses: i64,
    pub goal_diff: String,
    pub points: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EplStandingsResult {
    pub league_name: String,
    pub season_label: String,
    pub rows: Vec<EplStandingRow>,
}

fn to_num(stat: &RawStandingStat) -> Option<f64> {
    if let Some(v) = stat.value.filter(|v| v.is_finite()) {
        return Some(v);
    }
    stat.display_value.as_deref().and_then(js_parse_float)
}

fn to_display(stat: &RawStandingStat) -> Option<String> {
    if let Some(display) = stat.display_value.as_deref().map(str::trim) {
        if !display.is_empty() {
            return Some(display.to_owned());
        }
    }
    if let Some(v) = stat.value.filter(|v| v.is_finite()) {
        return if v > 0.0 {
            Some(format!("+{}", format_js_number(v)))
        } else {
            Some(format_js_number(v))
        };
    }
    None
}

pub fn parse_epl_standings(raw: Value) -> Result<EplStandingsResult, BoxError> {
    let parsed: RawStandingsPayload = serde_json::from_value(raw)?;
    let group = parsed.children.first();
    let entries = group
        .and_then(|g| g.standings.as_ref())
        .map_or(&[][..], |s| s.entries.as_slice());

    let mut rows: Vec<EplStandingRow> = entries
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let mut rank = (idx + 1) as i64;
            let mut played = 0i64;
            let mut wins = 0i64;
            let mut draws = 0i64;
            let mut losses = 0i64;
            let mut points = 0i64;
            let mut goal_diff = "0".to_owned();

            for s in &entry.stats {
                match s.name.as_str() {
                    "rank" => {
                        if let Some(v) = to_num(s) {
                            rank = v as i64;
                        }
                    }
                    "gamesPlayed" => {
                        if let Some(v) = to_num(s) {
                            played = v as i64;
                        }
                    }
                    "wins" => {
                        if let Some(v) = to_num(s) {
                            wins = v as i64;
                        }
                    }
                    "ties" => {
                        if let Some(v) = to_num(s) {
                            draws = v as i64;
                        }
                    }
                    "losses" => {
                        if let Some(v) = to_num(s) {
                            losses = v as i64;
                        }
                    }
                    "points" => {
                        if let Some(v) = to_num(s) {
                            points = v as i64;
                        }
                    }
                    "pointDifferential" => {
                        if let Some(d) = to_display(s) {
                            goal_diff = d;
                        }
                    }
                    _ => {}
                }
            }

            let team_abbrev = entry
                .team
                .abbreviation
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| {
                    entry
                        .team
                        .display_name
                        .chars()
                        .take(3)
                        .collect::<String>()
                        .to_uppercase()
                });

            EplStandingRow {
                rank,
                team_abbrev,
                team_name: entry.team.display_name.clone(),
                played,
                wins,
                draws,
                losses,
                goal_diff,
                points,
            }
        })
        .collect();

    rows.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| b.points.cmp(&a.points)));

    let league_name = group
        .and_then(|g| g.name.as_deref())
        .or(parsed.name.as_deref())
        .unwrap_or("English Premier League")
        .to_owned();
    let season_label = group
        .and_then(|g| g.standings.as_ref())
        .and_then(|s| s.season_display_name.as_deref())
        .unwrap_or("Premier League Table")
        .to_owned();

    Ok(EplStandingsResult {
        league_name,
        season_label,
        rows,
    })
}

pub async fn fetch_epl_standings(
    fetcher: Option<JsonFetcher>,
) -> Result<EplStandingsResult, BoxError> {
    let f = fetcher.unwrap_or_else(default_json_fetcher);
    let raw = f(EPL_STANDINGS_URL.to_owned()).await?;
    parse_epl_standings(raw)
}
