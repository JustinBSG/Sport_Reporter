//! Riot Valorant Esports persisted API response schemas matching
//! `src/providers/valorant/riotSchemas.ts`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotLeaguesResponse {
    pub data: ValorantRiotLeaguesData,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotLeaguesData {
    #[serde(default)]
    pub leagues: Vec<ValorantRiotLeague>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotLeague {
    pub id: String,
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub region: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotScheduleResponse {
    pub data: ValorantRiotScheduleData,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotScheduleData {
    pub schedule: ValorantRiotSchedule,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotSchedule {
    #[serde(default)]
    pub events: Vec<ValorantRiotScheduleEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotScheduleEvent {
    pub start_time: String,
    pub state: String,
    #[serde(default, rename = "type")]
    pub event_type: Option<String>,
    #[serde(default)]
    pub block_name: Option<String>,
    #[serde(default)]
    pub league: Option<ValorantRiotEventLeague>,
    #[serde(default)]
    pub tournament: Option<ValorantRiotEventTournament>,
    #[serde(default, rename = "match")]
    pub match_info: Option<ValorantRiotEventMatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotEventLeague {
    pub name: String,
    #[serde(default)]
    pub slug: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotEventTournament {
    #[serde(default)]
    pub split: Option<ValorantRiotNamedRef>,
    #[serde(default)]
    pub season: Option<ValorantRiotNamedRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotNamedRef {
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotEventMatch {
    pub id: String,
    #[serde(default)]
    pub strategy: Option<ValorantRiotMatchStrategy>,
    #[serde(default)]
    pub teams: Vec<ValorantRiotMatchTeam>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotMatchStrategy {
    #[serde(default)]
    pub count: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotMatchTeam {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub result: Option<ValorantRiotTeamResult>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRiotTeamResult {
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub game_wins: Option<i64>,
}
