//! Leaguepedia MediaWiki Cargo serde schemas matching `src/providers/lol/leaguepediaSchemas.ts`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StringOrNumber {
    String(String),
    Int(i64),
    Float(f64),
}

impl StringOrNumber {
    pub fn as_trimmed_string(&self) -> String {
        match self {
            Self::String(s) => s.trim().to_owned(),
            Self::Int(n) => n.to_string(),
            Self::Float(f) => f.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaguepediaApiError {
    pub code: String,
    pub info: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LeaguepediaMatchRow {
    #[serde(rename = "Team1")]
    pub team1: Option<String>,
    #[serde(rename = "Team2")]
    pub team2: Option<String>,
    #[serde(rename = "DateTime UTC", alias = "DateTime_UTC")]
    pub date_time_utc: Option<String>,
    #[serde(rename = "Team1Score")]
    pub team1_score: Option<StringOrNumber>,
    #[serde(rename = "Team2Score")]
    pub team2_score: Option<StringOrNumber>,
    #[serde(rename = "Winner")]
    pub winner: Option<StringOrNumber>,
    #[serde(rename = "BestOf")]
    pub best_of: Option<StringOrNumber>,
    #[serde(rename = "ShownName")]
    pub shown_name: Option<String>,
    #[serde(rename = "Tab")]
    pub tab: Option<String>,
    #[serde(rename = "OverviewPage")]
    pub overview_page: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaguepediaMatchCargoEntry {
    pub title: LeaguepediaMatchRow,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaguepediaMatchCargoResponse {
    pub error: Option<LeaguepediaApiError>,
    #[serde(default)]
    pub cargoquery: Vec<LeaguepediaMatchCargoEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaguepediaRosterRow {
    #[serde(rename = "Team")]
    pub team: Option<String>,
    #[serde(rename = "OverviewPage")]
    pub overview_page: Option<String>,
    #[serde(rename = "RosterLinks")]
    pub roster_links: Option<String>,
    #[serde(rename = "Roles")]
    pub roles: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaguepediaRosterCargoEntry {
    pub title: LeaguepediaRosterRow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaguepediaRosterCargoResponse {
    pub error: Option<LeaguepediaApiError>,
    #[serde(default)]
    pub cargoquery: Vec<LeaguepediaRosterCargoEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaWikiLoginTokens {
    pub logintoken: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaWikiLoginQuery {
    pub tokens: Option<MediaWikiLoginTokens>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaWikiLoginTokenResponse {
    pub error: Option<LeaguepediaApiError>,
    pub query: Option<MediaWikiLoginQuery>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaWikiLoginPayload {
    pub result: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaWikiLoginResultResponse {
    pub error: Option<LeaguepediaApiError>,
    pub login: Option<MediaWikiLoginPayload>,
}

pub fn parse_leaguepedia_match_cargo_response(
    raw: &Value,
) -> Result<LeaguepediaMatchCargoResponse, String> {
    serde_json::from_value(raw.clone())
        .map_err(|e| format!("Invalid Leaguepedia match cargo JSON: {e}"))
}

pub fn parse_leaguepedia_roster_cargo_response(
    raw: &Value,
) -> Result<LeaguepediaRosterCargoResponse, String> {
    serde_json::from_value(raw.clone())
        .map_err(|e| format!("Invalid Leaguepedia roster cargo JSON: {e}"))
}

pub fn parse_mediawiki_login_token_response(
    raw: &Value,
) -> Result<MediaWikiLoginTokenResponse, String> {
    serde_json::from_value(raw.clone())
        .map_err(|e| format!("Invalid MediaWiki login token JSON: {e}"))
}

pub fn parse_mediawiki_login_result_response(
    raw: &Value,
) -> Result<MediaWikiLoginResultResponse, String> {
    serde_json::from_value(raw.clone())
        .map_err(|e| format!("Invalid MediaWiki login result JSON: {e}"))
}
