//! Valorant VCT standings fetcher matching
//! `src/providers/valorant/valorantStandings.ts`.

use std::sync::Arc;

use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::{Deserialize, Serialize};
use sr_core::domain::BoxError;
use sr_core::http::{default_http_client, FetchOptions, HttpClient};

use crate::riot_provider::RIOT_VAL_API_BASE;

const DEFAULT_RIOT_VAL_API_KEY: &str = "0TvQnueqKa5mxJntVWt0w4LpLfEkrV1Ta8rQBb9Z";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ValorantStandingsLeagueSlug {
    #[serde(rename = "vct_americas")]
    VctAmericas,
    #[serde(rename = "vct_emea")]
    VctEmea,
    #[serde(rename = "vct_pacific")]
    VctPacific,
    #[serde(rename = "vct_china")]
    VctChina,
    #[serde(rename = "vct_masters")]
    VctMasters,
    #[serde(rename = "champions")]
    Champions,
}

impl ValorantStandingsLeagueSlug {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VctAmericas => "vct_americas",
            Self::VctEmea => "vct_emea",
            Self::VctPacific => "vct_pacific",
            Self::VctChina => "vct_china",
            Self::VctMasters => "vct_masters",
            Self::Champions => "champions",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::VctPacific => "VCT Pacific",
            Self::VctAmericas => "VCT Americas",
            Self::VctEmea => "VCT EMEA",
            Self::VctChina => "VCT CN",
            Self::VctMasters => "Masters",
            Self::Champions => "Champions",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantStandingRow {
    pub rank: i64,
    pub team_id: String,
    pub team_code: String,
    pub team_name: String,
    pub points: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantStandingsResult {
    pub league_slug: ValorantStandingsLeagueSlug,
    pub league_name: String,
    pub tournament_name: String,
    pub rows: Vec<ValorantStandingRow>,
}

#[derive(Debug, Deserialize)]
struct LeaguesForStandingsResponse {
    data: LeaguesForStandingsData,
}

#[derive(Debug, Deserialize)]
struct LeaguesForStandingsData {
    #[serde(default)]
    leagues: Vec<StandingLeagueEntry>,
}

#[derive(Debug, Deserialize)]
struct StandingLeagueEntry {
    #[allow(dead_code)]
    id: String,
    slug: String,
    name: String,
    #[serde(default)]
    tournaments: Vec<StandingTournamentRef>,
}

#[derive(Debug, Deserialize)]
struct StandingTournamentRef {
    id: String,
}

#[derive(Debug, Deserialize)]
struct StandingsResponse {
    data: StandingsData,
}

#[derive(Debug, Deserialize)]
struct StandingsData {
    #[serde(default)]
    standings: Vec<StandingsStage>,
}

#[derive(Debug, Deserialize)]
struct StandingsStage {
    #[allow(dead_code)]
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    scores: Vec<StandingScore>,
}

#[derive(Debug, Deserialize)]
struct StandingScore {
    position: i64,
    #[serde(default)]
    points: Option<i64>,
    team: StandingTeam,
}

#[derive(Debug, Deserialize)]
struct StandingTeam {
    id: String,
    #[serde(default)]
    code: Option<String>,
    name: String,
}

#[derive(Clone, Default)]
pub struct FetchValorantStandingsOptions {
    pub api_key: Option<String>,
    pub client: Option<Arc<dyn HttpClient>>,
}

fn encode_query_component(value: &str) -> String {
    utf8_percent_encode(value, NON_ALPHANUMERIC).to_string()
}

pub async fn fetch_valorant_standings(
    league_slug: ValorantStandingsLeagueSlug,
    options: &FetchValorantStandingsOptions,
) -> Result<ValorantStandingsResult, BoxError> {
    let api_key = options
        .api_key
        .as_deref()
        .unwrap_or(DEFAULT_RIOT_VAL_API_KEY);
    let client: &dyn HttpClient = match options.client.as_deref() {
        Some(c) => c,
        None => default_http_client(),
    };
    let leagues_url = format!("{RIOT_VAL_API_BASE}/getLeaguesForStandings?hl=en-US&sport=val");
    let raw_leagues = client
        .fetch_json(
            &leagues_url,
            FetchOptions::default().with_header("x-api-key", api_key),
        )
        .await?;
    let parsed_leagues: LeaguesForStandingsResponse = serde_json::from_value(raw_leagues)?;
    let league = parsed_leagues
        .data
        .leagues
        .iter()
        .find(|l| l.slug == league_slug.as_str());
    let league_name = league
        .map(|l| l.name.clone())
        .unwrap_or_else(|| league_slug.label().to_owned());

    let Some(league) = league else {
        return Ok(ValorantStandingsResult {
            league_slug,
            league_name: league_name.clone(),
            tournament_name: league_name,
            rows: Vec::new(),
        });
    };
    if league.tournaments.is_empty() {
        return Ok(ValorantStandingsResult {
            league_slug,
            league_name: league_name.clone(),
            tournament_name: league_name,
            rows: Vec::new(),
        });
    }

    // Upcoming tournaments often appear first with only TBD rows (id="0").
    // Walk newest-first and select the first tournament with at least 4 real teams.
    for tournament in league.tournaments.iter().take(12) {
        let standings_url = format!(
            "{RIOT_VAL_API_BASE}/getStandings?hl=en-US&sport=val&tournamentId={}",
            encode_query_component(&tournament.id)
        );
        let raw_standings = client
            .fetch_json(
                &standings_url,
                FetchOptions::default().with_header("x-api-key", api_key),
            )
            .await?;
        let parsed: StandingsResponse = serde_json::from_value(raw_standings)?;
        let Some(stage) = parsed.data.standings.first() else {
            continue;
        };

        let real_scores: Vec<&StandingScore> = stage
            .scores
            .iter()
            .filter(|s| {
                s.team.id != "0"
                    && !s
                        .team
                        .code
                        .as_deref()
                        .unwrap_or("")
                        .trim()
                        .eq_ignore_ascii_case("TBD")
            })
            .collect();
        if real_scores.len() < 4 {
            continue;
        }

        let mut rows: Vec<ValorantStandingRow> = real_scores
            .into_iter()
            .map(|s| {
                let code_src = s
                    .team
                    .code
                    .as_deref()
                    .filter(|c| !c.is_empty())
                    .unwrap_or_else(|| {
                        let end = s
                            .team
                            .name
                            .char_indices()
                            .nth(4)
                            .map_or(s.team.name.len(), |(i, _)| i);
                        &s.team.name[..end]
                    });
                ValorantStandingRow {
                    rank: s.position,
                    team_id: s.team.id.clone(),
                    team_code: code_src.to_uppercase(),
                    team_name: s.team.name.clone(),
                    points: s.points.unwrap_or(0),
                }
            })
            .collect();
        rows.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| b.points.cmp(&a.points)));

        let tournament_name = stage
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| league_name.clone());

        return Ok(ValorantStandingsResult {
            league_slug,
            league_name,
            tournament_name,
            rows,
        });
    }

    Ok(ValorantStandingsResult {
        league_slug,
        league_name: league_name.clone(),
        tournament_name: league_name,
        rows: Vec::new(),
    })
}
