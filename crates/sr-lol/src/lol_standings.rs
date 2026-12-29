//! Riot LoL Esports standings parser and fetcher matching `src/providers/lol/lolStandings.ts`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sr_core::config::DEFAULT_LOL_ESPORTS_API_KEY;
use sr_core::domain::BoxError;

use crate::riot_provider::{
    default_json_fetcher, encode_uri_component, get_riot_leagues, JsonFetcherFn,
    RiotLeaguesOptions, RIOT_ESPORTS_BASE_URL,
};

pub const LOL_STANDINGS_LEAGUES: [&str; 4] = ["lck", "lpl", "lec", "lcs"];

#[derive(Debug, Clone, Deserialize)]
struct RiotTeamRecord {
    wins: i64,
    losses: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct RiotStandingTeam {
    #[allow(dead_code)]
    slug: Option<String>,
    name: String,
    code: String,
    record: Option<RiotTeamRecord>,
}

#[derive(Debug, Clone, Deserialize)]
struct RiotRanking {
    ordinal: i64,
    teams: Vec<RiotStandingTeam>,
}

#[derive(Debug, Clone, Deserialize)]
struct RiotSection {
    #[serde(default)]
    rankings: Vec<RiotRanking>,
}

#[derive(Debug, Clone, Deserialize)]
struct RiotStage {
    #[serde(default)]
    sections: Vec<RiotSection>,
}

#[derive(Debug, Clone, Deserialize)]
struct RiotStandingGroup {
    #[serde(default)]
    stages: Vec<RiotStage>,
}

#[derive(Debug, Clone, Deserialize)]
struct RiotStandingsData {
    #[serde(default)]
    standings: Vec<RiotStandingGroup>,
}

#[derive(Debug, Clone, Deserialize)]
struct RiotStandingsResponse {
    data: RiotStandingsData,
}

#[derive(Debug, Clone, Deserialize)]
struct RiotTournamentRef {
    id: String,
    slug: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RiotLeagueTournaments {
    #[serde(default)]
    tournaments: Vec<RiotTournamentRef>,
}

#[derive(Debug, Clone, Deserialize)]
struct RiotTournamentsData {
    #[serde(default)]
    leagues: Vec<RiotLeagueTournaments>,
}

#[derive(Debug, Clone, Deserialize)]
struct RiotTournamentsResponse {
    data: Option<RiotTournamentsData>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolStandingRow {
    pub rank: i64,
    pub team_code: String,
    pub team_name: String,
    pub wins: i64,
    pub losses: i64,
    pub win_pct: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolStandingsResult {
    pub league_slug: String,
    pub league_name: String,
    pub tournament_slug: String,
    pub rows: Vec<LolStandingRow>,
}

pub fn format_win_pct(wins: i64, losses: i64) -> String {
    let total = wins + losses;
    if total <= 0 {
        return ".000".to_owned();
    }
    if wins >= total {
        return "1.000".to_owned();
    }
    let formatted = format!("{:.3}", wins as f64 / total as f64);
    formatted
        .strip_prefix('0')
        .map(ToOwned::to_owned)
        .unwrap_or(formatted)
}

pub fn parse_lol_standings(
    league_slug: &str,
    league_name: &str,
    tournament_slug: &str,
    raw: &Value,
) -> Result<LolStandingsResult, String> {
    let parsed: RiotStandingsResponse = serde_json::from_value(raw.clone())
        .map_err(|e| format!("Invalid Riot standings JSON: {e}"))?;
    let mut rows = Vec::new();

    let main_rankings = parsed
        .data
        .standings
        .first()
        .and_then(|s| s.stages.first())
        .and_then(|st| st.sections.first())
        .map(|sec| sec.rankings.as_slice())
        .unwrap_or(&[]);

    for ranking in main_rankings {
        for team in &ranking.teams {
            let wins = team.record.as_ref().map_or(0, |r| r.wins);
            let losses = team.record.as_ref().map_or(0, |r| r.losses);
            rows.push(LolStandingRow {
                rank: ranking.ordinal,
                team_code: team.code.clone(),
                team_name: team.name.clone(),
                wins,
                losses,
                win_pct: format_win_pct(wins, losses),
            });
        }
    }

    rows.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| b.wins.cmp(&a.wins)));

    Ok(LolStandingsResult {
        league_slug: league_slug.to_owned(),
        league_name: league_name.to_owned(),
        tournament_slug: tournament_slug.to_owned(),
        rows,
    })
}

#[derive(Clone, Default)]
pub struct FetchLolStandingsOptions {
    pub api_key: Option<String>,
    pub fetcher: Option<JsonFetcherFn>,
}

pub async fn fetch_lol_standings(
    league_slug: &str,
    options: &FetchLolStandingsOptions,
) -> Result<LolStandingsResult, BoxError> {
    let api_key = options
        .api_key
        .clone()
        .unwrap_or_else(|| DEFAULT_LOL_ESPORTS_API_KEY.to_owned());
    let fetcher = options.fetcher.clone().unwrap_or_else(default_json_fetcher);
    let headers = vec![("x-api-key".to_owned(), api_key.clone())];

    let leagues = get_riot_leagues(&RiotLeaguesOptions {
        api_key: Some(api_key),
        fetcher: options.fetcher.clone(),
        now_provider: None,
    })
    .await?;

    let Some(league) = leagues.into_iter().find(|l| l.slug == league_slug) else {
        return Ok(LolStandingsResult {
            league_slug: league_slug.to_owned(),
            league_name: league_slug.to_ascii_uppercase(),
            tournament_slug: "unknown".to_owned(),
            rows: Vec::new(),
        });
    };

    let tourn_url = format!(
        "{RIOT_ESPORTS_BASE_URL}/getTournamentsForLeague?hl=en-US&leagueId={}",
        encode_uri_component(&league.id)
    );
    let tourn_raw = fetcher(tourn_url, headers.clone()).await?;
    let tourn_parsed: RiotTournamentsResponse = serde_json::from_value(tourn_raw)?;
    let tournaments = tourn_parsed
        .data
        .and_then(|d| d.leagues.into_iter().next())
        .map(|l| l.tournaments)
        .unwrap_or_default();

    for tourn in tournaments.iter().take(4) {
        let standings_url = format!(
            "{RIOT_ESPORTS_BASE_URL}/getStandings?hl=en-US&tournamentId={}",
            encode_uri_component(&tourn.id)
        );
        let standings_raw = fetcher(standings_url, headers.clone()).await?;
        let result = parse_lol_standings(&league.slug, &league.name, &tourn.slug, &standings_raw)
            .map_err(|e| -> BoxError { e.into() })?;
        if !result.rows.is_empty() {
            return Ok(result);
        }
    }

    Ok(LolStandingsResult {
        league_slug: league.slug,
        league_name: league.name,
        tournament_slug: tournaments
            .first()
            .map_or_else(|| "none".to_owned(), |t| t.slug.clone()),
        rows: Vec::new(),
    })
}
