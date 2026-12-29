//! Riot LoL Esports API serde schemas and validators matching `src/providers/lol/riotSchemas.ts`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotLeague {
    pub id: String,
    pub slug: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotLeaguesData {
    #[serde(default)]
    pub leagues: Vec<RiotLeague>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotLeaguesResponse {
    pub data: RiotLeaguesData,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiotTeamResult {
    pub outcome: Option<String>,
    pub game_wins: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotScheduleTeam {
    pub name: String,
    #[serde(default)]
    pub code: String,
    pub result: Option<RiotTeamResult>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RiotScheduleEventState {
    #[serde(rename = "unstarted")]
    Unstarted,
    #[serde(rename = "inProgress")]
    InProgress,
    #[serde(rename = "completed")]
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotScheduleEventLeague {
    pub name: String,
    pub slug: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotMatchStrategy {
    #[serde(rename = "type")]
    pub strategy_type: Option<String>,
    pub count: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotScheduleMatch {
    pub id: String,
    pub strategy: Option<RiotMatchStrategy>,
    pub teams: Vec<RiotScheduleTeam>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiotScheduleEvent {
    pub start_time: String,
    pub state: RiotScheduleEventState,
    #[serde(rename = "type")]
    pub event_type: String,
    pub block_name: Option<String>,
    pub league: Option<RiotScheduleEventLeague>,
    #[serde(rename = "match")]
    pub match_data: Option<RiotScheduleMatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotScheduleInner {
    #[serde(default)]
    pub events: Vec<RiotScheduleEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotScheduleData {
    pub schedule: RiotScheduleInner,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotScheduleResponse {
    pub data: RiotScheduleData,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiotPlayer {
    pub summoner_name: String,
    pub role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotTeam {
    pub id: String,
    pub slug: String,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub players: Vec<RiotPlayer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotTeamsData {
    #[serde(default)]
    pub teams: Vec<RiotTeam>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotTeamsResponse {
    pub data: RiotTeamsData,
}

pub fn parse_riot_leagues_response(raw: &Value) -> Result<RiotLeaguesResponse, String> {
    let parsed: RiotLeaguesResponse = serde_json::from_value(raw.clone())
        .map_err(|e| format!("Invalid Riot leagues JSON: {e}"))?;
    for league in &parsed.data.leagues {
        if league.id.is_empty() || league.slug.is_empty() || league.name.is_empty() {
            return Err(
                "Invalid Riot league entry: id, slug, and name must be non-empty".to_owned(),
            );
        }
    }
    Ok(parsed)
}

pub fn parse_riot_schedule_response(raw: &Value) -> Result<RiotScheduleResponse, String> {
    let parsed: RiotScheduleResponse = serde_json::from_value(raw.clone())
        .map_err(|e| format!("Invalid Riot schedule JSON: {e}"))?;
    for event in &parsed.data.schedule.events {
        if let Some(ref m) = event.match_data {
            if m.id.is_empty() {
                return Err("Invalid Riot schedule match: id must be non-empty".to_owned());
            }
            if let Some(ref strategy) = m.strategy {
                if strategy.count == Some(0) {
                    return Err(
                        "Invalid Riot schedule match: strategy.count must be positive".to_owned(),
                    );
                }
            }
        }
    }
    Ok(parsed)
}

pub fn parse_riot_teams_response(raw: &Value) -> Result<RiotTeamsResponse, String> {
    serde_json::from_value(raw.clone()).map_err(|e| format!("Invalid Riot teams JSON: {e}"))
}
