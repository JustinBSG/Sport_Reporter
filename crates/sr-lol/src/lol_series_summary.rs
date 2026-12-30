//! LoL series summary domain types, Leaguepedia/Riot fixture parser, and live fetcher
//! matching `src/providers/lol/lolSeriesSummary.ts`.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sr_core::config::DEFAULT_LOL_ESPORTS_API_KEY;
use sr_core::http::{limit_concurrency, ConcurrencyLimiter};
use sr_core::xml::{current_time_ms, format_iso_ms, parse_date_ms};
use tokio::task::JoinSet;

use crate::leaguepedia_schemas::StringOrNumber;
use crate::lol_assets::normalize_asset_url;
use crate::riot_provider::{
    default_json_fetcher, encode_uri_component, JsonFetcherFn, RIOT_ESPORTS_BASE_URL,
};
use crate::team_mapper::{get_leaguepedia_team_names, get_riot_team_slug, resolve_lol_team_id};

const RIOT_LIVESTATS_BASE_URL: &str = "https://feed.lolesports.com/livestats/v1";
const LEAGUEPEDIA_API_URL: &str = "https://lol.fandom.com/api.php";
const LEAGUEPEDIA_UA: &str = "SportReporterBot/0.2 (+https://github.com/JustinBSG/Sport_Reporter)";

static TIMELINE_SLOT: LazyLock<ConcurrencyLimiter> = LazyLock::new(|| limit_concurrency(8));
static TRAILING_PARENS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*\([^)]*\)\s*$").expect("valid regex"));
static CARGO_DATETIME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$").expect("valid regex"));
static YEAR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(20\d{2})\b").expect("valid regex"));
static DIGITS_ONLY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d+$").expect("valid regex"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum LolRole {
    Top,
    Jungle,
    Mid,
    Bottom,
    Support,
}

impl LolRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Top => "TOP",
            Self::Jungle => "JUNGLE",
            Self::Mid => "MID",
            Self::Bottom => "BOTTOM",
            Self::Support => "SUPPORT",
        }
    }

    pub const fn order_rank(self) -> usize {
        match self {
            Self::Top => 0,
            Self::Jungle => 1,
            Self::Mid => 2,
            Self::Bottom => 3,
            Self::Support => 4,
        }
    }
}

pub const LOL_ROLE_ORDER: [LolRole; 5] = [
    LolRole::Top,
    LolRole::Jungle,
    LolRole::Mid,
    LolRole::Bottom,
    LolRole::Support,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LolDragonType {
    Infernal,
    Mountain,
    Ocean,
    Cloud,
    Hextech,
    Chemtech,
    Elder,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolPlayerGameStats {
    pub name: String,
    pub champion: String,
    pub role: LolRole,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub cs: i64,
    pub gold: i64,
    pub damage_to_champions: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolTeamGameStats {
    pub team_id: String,
    pub code: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_url: Option<String>,
    pub side: String,
    pub won: bool,
    pub series_score_after_game: i64,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub gold: i64,
    pub towers: i64,
    pub void_grubs: i64,
    pub heralds: i64,
    pub dragons: i64,
    #[serde(default)]
    pub dragon_types: Vec<LolDragonType>,
    pub elders: i64,
    pub barons: i64,
    #[serde(default)]
    pub bans: Vec<String>,
    #[serde(default)]
    pub players: Vec<LolPlayerGameStats>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolGoldTimelinePoint {
    pub minute: i64,
    pub blue_gold: i64,
    pub red_gold: i64,
    pub gold_diff: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolObjectiveMarker {
    pub minute: i64,
    pub side: String,
    #[serde(rename = "type")]
    pub marker_type: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolGameSummary {
    pub game_number: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub riot_game_id: Option<String>,
    pub duration_text: String,
    pub duration_minutes: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_at_utc: Option<String>,
    pub blue_team: LolTeamGameStats,
    pub red_team: LolTeamGameStats,
    #[serde(default)]
    pub gold_timeline: Vec<LolGoldTimelinePoint>,
    #[serde(default)]
    pub objective_markers: Vec<LolObjectiveMarker>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolMvpGameHighlight {
    pub game_number: i64,
    pub champion: String,
    pub won: bool,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub damage_to_champions: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolSeriesMvpSummary {
    pub player_name: String,
    pub team_id: String,
    pub team_code: String,
    pub team_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_logo_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_image_url: Option<String>,
    pub role: LolRole,
    pub source: String,
    pub series_kills: i64,
    pub series_deaths: i64,
    pub series_assists: i64,
    pub kill_participation_pct: i64,
    pub avg_damage_to_champions: i64,
    #[serde(default)]
    pub games: Vec<LolMvpGameHighlight>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolSeriesTeamHeader {
    pub team_id: String,
    pub code: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_url: Option<String>,
    pub score: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolSeriesSummary {
    pub match_id: String,
    pub tournament_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_name: Option<String>,
    pub best_of: i64,
    pub date_utc: String,
    pub completed: bool,
    pub team_a: LolSeriesTeamHeader,
    pub team_b: LolSeriesTeamHeader,
    pub winner_team_id: Option<String>,
    #[serde(default)]
    pub games: Vec<LolGameSummary>,
    /// Strictly `None` while the BO3/BO5 series is still in progress; populated only after completion.
    pub mvp: Option<LolSeriesMvpSummary>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawLeaguepediaMatchRow {
    #[serde(rename = "OverviewPage")]
    pub overview_page: Option<String>,
    #[serde(rename = "DateTime UTC")]
    pub date_time_utc_space: Option<String>,
    #[serde(rename = "DateTime_UTC")]
    pub date_time_utc_underscore: Option<String>,
    #[serde(rename = "Tab")]
    pub tab: Option<String>,
    #[serde(rename = "BestOf")]
    pub best_of: Option<StringOrNumber>,
    #[serde(rename = "Team1")]
    pub team1: Option<String>,
    #[serde(rename = "Team2")]
    pub team2: Option<String>,
    #[serde(rename = "Team1Score")]
    pub team1_score: Option<StringOrNumber>,
    #[serde(rename = "Team2Score")]
    pub team2_score: Option<StringOrNumber>,
    #[serde(rename = "Winner")]
    pub winner: Option<StringOrNumber>,
    #[serde(rename = "MVP")]
    pub mvp: Option<String>,
    #[serde(rename = "MatchId")]
    pub match_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawLeaguepediaGameRow {
    #[serde(rename = "OverviewPage")]
    pub overview_page: Option<String>,
    #[serde(rename = "GameId")]
    pub game_id: Option<String>,
    #[serde(rename = "MatchId")]
    pub match_id: Option<String>,
    #[serde(rename = "N GameInMatch")]
    pub n_game_in_match_space: Option<StringOrNumber>,
    #[serde(rename = "N_GameInMatch")]
    pub n_game_in_match_underscore: Option<StringOrNumber>,
    #[serde(rename = "DateTime UTC")]
    pub date_time_utc_space: Option<String>,
    #[serde(rename = "DateTime_UTC")]
    pub date_time_utc_underscore: Option<String>,
    #[serde(rename = "Team1")]
    pub team1: Option<String>,
    #[serde(rename = "Team2")]
    pub team2: Option<String>,
    #[serde(rename = "WinTeam")]
    pub win_team: Option<String>,
    #[serde(rename = "LossTeam")]
    pub loss_team: Option<String>,
    #[serde(rename = "Gamelength")]
    pub gamelength: Option<String>,
    #[serde(rename = "Gamelength Number")]
    pub gamelength_number_space: Option<StringOrNumber>,
    #[serde(rename = "Gamelength_Number")]
    pub gamelength_number_underscore: Option<StringOrNumber>,
    #[serde(rename = "Team1Kills")]
    pub team1_kills: Option<StringOrNumber>,
    #[serde(rename = "Team2Kills")]
    pub team2_kills: Option<StringOrNumber>,
    #[serde(rename = "Team1Gold")]
    pub team1_gold: Option<StringOrNumber>,
    #[serde(rename = "Team2Gold")]
    pub team2_gold: Option<StringOrNumber>,
    #[serde(rename = "Team1Towers")]
    pub team1_towers: Option<StringOrNumber>,
    #[serde(rename = "Team2Towers")]
    pub team2_towers: Option<StringOrNumber>,
    #[serde(rename = "Team1Dragons")]
    pub team1_dragons: Option<StringOrNumber>,
    #[serde(rename = "Team2Dragons")]
    pub team2_dragons: Option<StringOrNumber>,
    #[serde(rename = "Team1Barons")]
    pub team1_barons: Option<StringOrNumber>,
    #[serde(rename = "Team2Barons")]
    pub team2_barons: Option<StringOrNumber>,
    #[serde(rename = "Team1RiftHeralds")]
    pub team1_rift_heralds: Option<StringOrNumber>,
    #[serde(rename = "Team2RiftHeralds")]
    pub team2_rift_heralds: Option<StringOrNumber>,
    #[serde(rename = "Team1VoidGrubs")]
    pub team1_void_grubs: Option<StringOrNumber>,
    #[serde(rename = "Team2VoidGrubs")]
    pub team2_void_grubs: Option<StringOrNumber>,
    #[serde(rename = "Team1Bans")]
    pub team1_bans: Option<String>,
    #[serde(rename = "Team2Bans")]
    pub team2_bans: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawLeaguepediaPlayerRow {
    #[serde(rename = "GameId")]
    pub game_id: Option<String>,
    #[serde(rename = "MatchId")]
    pub match_id: Option<String>,
    #[serde(rename = "Side")]
    pub side: Option<StringOrNumber>,
    #[serde(rename = "Team")]
    pub team: Option<String>,
    #[serde(rename = "Name")]
    pub name: Option<String>,
    #[serde(rename = "Link")]
    pub link: Option<String>,
    #[serde(rename = "Champion")]
    pub champion: Option<String>,
    #[serde(rename = "Role")]
    pub role: Option<String>,
    #[serde(rename = "Kills")]
    pub kills: Option<StringOrNumber>,
    #[serde(rename = "Deaths")]
    pub deaths: Option<StringOrNumber>,
    #[serde(rename = "Assists")]
    pub assists: Option<StringOrNumber>,
    #[serde(rename = "CS")]
    pub cs: Option<StringOrNumber>,
    #[serde(rename = "Gold")]
    pub gold: Option<StringOrNumber>,
    #[serde(rename = "DamageToChampions")]
    pub damage_to_champions: Option<StringOrNumber>,
    #[serde(rename = "PlayerWin")]
    pub player_win: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawRiotTimelineSample {
    pub minute: i64,
    pub rfc460_timestamp: Option<String>,
    pub game_state: Option<String>,
    pub blue_gold: i64,
    pub red_gold: i64,
    pub blue_dragons: Option<Vec<String>>,
    pub red_dragons: Option<Vec<String>>,
    pub blue_barons: Option<i64>,
    pub red_barons: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawRiotTeamPlayerMeta {
    pub summoner_name: Option<String>,
    pub image: Option<String>,
    pub role: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawRiotTeamMeta {
    pub id: Option<String>,
    pub slug: Option<String>,
    pub name: Option<String>,
    pub code: Option<String>,
    pub image: Option<String>,
    pub players: Option<Vec<RawRiotTeamPlayerMeta>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawRiotEventLeague {
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawRiotEventStrategy {
    pub count: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawRiotEventTeamResult {
    pub game_wins: Option<i64>,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawRiotEventTeam {
    pub id: Option<String>,
    pub name: Option<String>,
    pub code: Option<String>,
    pub image: Option<String>,
    pub result: Option<RawRiotEventTeamResult>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawRiotEventGame {
    pub id: Option<String>,
    pub number: Option<i64>,
    pub state: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawRiotEventMatch {
    pub strategy: Option<RawRiotEventStrategy>,
    pub teams: Option<Vec<RawRiotEventTeam>>,
    pub games: Option<Vec<RawRiotEventGame>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawRiotEventBody {
    pub league: Option<RawRiotEventLeague>,
    #[serde(rename = "match")]
    pub match_data: Option<RawRiotEventMatch>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawRiotEventDetailsData {
    pub event: Option<RawRiotEventBody>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawRiotEventDetails {
    pub data: Option<RawRiotEventDetailsData>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawLeaguepediaFixtureBundle {
    #[serde(rename = "match")]
    pub match_row: Option<RawLeaguepediaMatchRow>,
    #[serde(default)]
    pub games: Option<Vec<RawLeaguepediaGameRow>>,
    #[serde(default)]
    pub players: Option<Vec<RawLeaguepediaPlayerRow>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolSeriesFixtureInput {
    pub match_id: String,
    pub event_details: Option<RawRiotEventDetails>,
    pub teams: Option<HashMap<String, Option<RawRiotTeamMeta>>>,
    pub leaguepedia: Option<RawLeaguepediaFixtureBundle>,
    pub riot_timelines: Option<HashMap<String, Vec<RawRiotTimelineSample>>>,
}

fn to_int(raw: Option<&StringOrNumber>, fallback: i64) -> i64 {
    match raw {
        Some(StringOrNumber::Int(n)) => *n,
        Some(StringOrNumber::Float(f)) if f.is_finite() => *f as i64,
        Some(StringOrNumber::String(s)) => {
            let trimmed = s.trim();
            let mut end = 0;
            let bytes = trimmed.as_bytes();
            if !bytes.is_empty() && (bytes[0] == b'-' || bytes[0] == b'+') {
                end = 1;
            }
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end == 0 || (end == 1 && (bytes[0] == b'-' || bytes[0] == b'+')) {
                fallback
            } else {
                trimmed[..end].parse::<i64>().unwrap_or(fallback)
            }
        }
        _ => fallback,
    }
}

fn to_float(raw: Option<&StringOrNumber>, fallback: f64) -> f64 {
    match raw {
        Some(StringOrNumber::Int(n)) => *n as f64,
        Some(StringOrNumber::Float(f)) if f.is_finite() => *f,
        Some(StringOrNumber::String(s)) => s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .unwrap_or(fallback),
        _ => fallback,
    }
}

fn js_round(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

pub fn clean_leaguepedia_player_name(raw: Option<&str>) -> String {
    let Some(raw) = raw else {
        return String::new();
    };
    let stripped = raw
        .strip_prefix("[[")
        .unwrap_or(raw)
        .strip_suffix("]]")
        .unwrap_or_else(|| raw.strip_prefix("[[").unwrap_or(raw));
    let before_pipe = stripped.split('|').next().unwrap_or("");
    TRAILING_PARENS_RE
        .replace(before_pipe, "")
        .trim()
        .to_owned()
}

pub fn normalize_lol_role(raw: Option<&str>) -> LolRole {
    match raw.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "top" => LolRole::Top,
        "jungle" | "jng" => LolRole::Jungle,
        "mid" | "middle" => LolRole::Mid,
        "bot" | "bottom" | "adc" | "ad carry" => LolRole::Bottom,
        _ => LolRole::Support,
    }
}

fn normalize_dragon_type(raw: &str) -> LolDragonType {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.contains("infernal") || lower.contains("fire") {
        LolDragonType::Infernal
    } else if lower.contains("mountain") || lower.contains("earth") {
        LolDragonType::Mountain
    } else if lower.contains("ocean") || lower.contains("water") {
        LolDragonType::Ocean
    } else if lower.contains("cloud") || lower.contains("air") {
        LolDragonType::Cloud
    } else if lower.contains("hextech") {
        LolDragonType::Hextech
    } else if lower.contains("chemtech") {
        LolDragonType::Chemtech
    } else if lower.contains("elder") {
        LolDragonType::Elder
    } else {
        LolDragonType::Unknown
    }
}

fn derive_team_code(team_name: &str, known_code: Option<&str>) -> String {
    if let Some(code) = known_code {
        let trimmed = code.trim();
        if !trimmed.is_empty() {
            return trimmed.to_ascii_uppercase();
        }
    }
    let canonical = resolve_lol_team_id("", team_name);
    if canonical == "geng" {
        return "GEN".to_owned();
    }
    if canonical.len() <= 4 {
        return canonical.to_ascii_uppercase();
    }
    let words: Vec<&str> = team_name.split_whitespace().collect();
    if words.len() >= 2 {
        return words
            .iter()
            .filter_map(|w| w.chars().next())
            .map(|c| c.to_ascii_uppercase())
            .take(4)
            .collect();
    }
    team_name
        .trim()
        .chars()
        .take(3)
        .collect::<String>()
        .to_ascii_uppercase()
}

fn parse_csv_list(raw: Option<&str>) -> Vec<String> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"))
        .map(ToOwned::to_owned)
        .collect()
}

fn parse_utc_date(raw: Option<&str>) -> String {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return format_iso_ms(current_time_ms());
    };
    let normalized = if CARGO_DATETIME_RE.is_match(trimmed) {
        format!("{}Z", trimmed.replace(' ', "T"))
    } else {
        trimmed.to_owned()
    };
    match parse_date_ms(&normalized) {
        Some(ms) => format_iso_ms(ms),
        None => format_iso_ms(current_time_ms()),
    }
}

fn format_tournament_display(
    overview_page: Option<&str>,
    riot_league_name: Option<&str>,
    tab: Option<&str>,
) -> String {
    if let Some(league_name) = riot_league_name {
        let year_prefix = overview_page
            .and_then(|p| YEAR_RE.captures(p))
            .and_then(|c| c.get(1))
            .map(|m| format!("{} ", m.as_str()))
            .unwrap_or_default();
        let base = if league_name.starts_with("20") {
            league_name.to_owned()
        } else {
            format!("{year_prefix}{league_name}")
        };
        return match tab {
            Some(t) if !t.is_empty() => format!("{base} — {t}"),
            _ => base,
        };
    }
    if let Some(page) = overview_page {
        let without_main = page
            .strip_suffix("/Main Event")
            .or_else(|| page.strip_suffix("/main event"))
            .unwrap_or(page);
        let cleaned = without_main.replace('_', " ").trim().to_owned();
        return match tab {
            Some(t) if !t.is_empty() => format!("{cleaned} — {t}"),
            _ => cleaned,
        };
    }
    match tab {
        Some(t) if !t.is_empty() => format!("LoL Esports — {t}"),
        _ => "LoL Esports".to_owned(),
    }
}

struct TimelineExtraction {
    gold_timeline: Vec<LolGoldTimelinePoint>,
    objective_markers: Vec<LolObjectiveMarker>,
    blue_dragon_types: Vec<LolDragonType>,
    red_dragon_types: Vec<LolDragonType>,
    blue_elders: i64,
    red_elders: i64,
}

fn build_gold_timeline_and_objectives(
    samples: Option<&[RawRiotTimelineSample]>,
) -> TimelineExtraction {
    let Some(samples) = samples.filter(|s| !s.is_empty()) else {
        return TimelineExtraction {
            gold_timeline: Vec::new(),
            objective_markers: Vec::new(),
            blue_dragon_types: Vec::new(),
            red_dragon_types: Vec::new(),
            blue_elders: 0,
            red_elders: 0,
        };
    };

    let mut sorted = samples.to_vec();
    sorted.sort_by_key(|s| s.minute);

    let mut gold_timeline = Vec::with_capacity(sorted.len());
    let mut objective_markers = Vec::new();
    let mut prev_blue_barons = 0;
    let mut prev_red_barons = 0;
    let mut prev_blue_elders = 0;
    let mut prev_red_elders = 0;
    let mut last_blue_dragons: Vec<LolDragonType> = Vec::new();
    let mut last_red_dragons: Vec<LolDragonType> = Vec::new();

    for point in sorted {
        gold_timeline.push(LolGoldTimelinePoint {
            minute: point.minute,
            blue_gold: point.blue_gold,
            red_gold: point.red_gold,
            gold_diff: point.blue_gold - point.red_gold,
        });

        let blue_barons = point.blue_barons.unwrap_or(prev_blue_barons);
        let red_barons = point.red_barons.unwrap_or(prev_red_barons);
        if blue_barons > prev_blue_barons {
            objective_markers.push(LolObjectiveMarker {
                minute: point.minute,
                side: "blue".to_owned(),
                marker_type: "baron".to_owned(),
            });
        }
        if red_barons > prev_red_barons {
            objective_markers.push(LolObjectiveMarker {
                minute: point.minute,
                side: "red".to_owned(),
                marker_type: "baron".to_owned(),
            });
        }
        prev_blue_barons = blue_barons;
        prev_red_barons = red_barons;

        if let Some(ref dragons) = point.blue_dragons {
            last_blue_dragons = dragons.iter().map(|d| normalize_dragon_type(d)).collect();
            let elders_now = last_blue_dragons
                .iter()
                .filter(|&&d| d == LolDragonType::Elder)
                .count() as i64;
            if elders_now > prev_blue_elders {
                objective_markers.push(LolObjectiveMarker {
                    minute: point.minute,
                    side: "blue".to_owned(),
                    marker_type: "elder".to_owned(),
                });
            }
            prev_blue_elders = elders_now;
        }
        if let Some(ref dragons) = point.red_dragons {
            last_red_dragons = dragons.iter().map(|d| normalize_dragon_type(d)).collect();
            let elders_now = last_red_dragons
                .iter()
                .filter(|&&d| d == LolDragonType::Elder)
                .count() as i64;
            if elders_now > prev_red_elders {
                objective_markers.push(LolObjectiveMarker {
                    minute: point.minute,
                    side: "red".to_owned(),
                    marker_type: "elder".to_owned(),
                });
            }
            prev_red_elders = elders_now;
        }
    }

    TimelineExtraction {
        gold_timeline,
        objective_markers,
        blue_dragon_types: last_blue_dragons
            .into_iter()
            .filter(|&d| d != LolDragonType::Elder)
            .collect(),
        red_dragon_types: last_red_dragons
            .into_iter()
            .filter(|&d| d != LolDragonType::Elder)
            .collect(),
        blue_elders: prev_blue_elders,
        red_elders: prev_red_elders,
    }
}

struct PlayerAccumulator {
    name: String,
    team_id: String,
    team_code: String,
    team_name: String,
    team_logo_url: Option<String>,
    role: LolRole,
    kills: i64,
    deaths: i64,
    assists: i64,
    damage_total: i64,
    team_kills_total: i64,
    team_damage_total: i64,
    team_gold_total: i64,
    player_gold_total: i64,
    games: Vec<LolMvpGameHighlight>,
}

fn build_series_mvp(
    games: &[LolGameSummary],
    winner_team_id: Option<&str>,
    official_mvp_raw: Option<&str>,
    team_meta_by_id: &HashMap<String, RawRiotTeamMeta>,
) -> Option<LolSeriesMvpSummary> {
    let winner_team_id = winner_team_id?;
    if games.is_empty() {
        return None;
    }

    let official_name = clean_leaguepedia_player_name(official_mvp_raw);
    let mut accumulators: HashMap<String, PlayerAccumulator> = HashMap::new();
    let mut insertion_order: Vec<String> = Vec::new();

    for game in games {
        let side_team = if game.blue_team.team_id == winner_team_id {
            &game.blue_team
        } else if game.red_team.team_id == winner_team_id {
            &game.red_team
        } else {
            continue;
        };

        let team_total_damage: i64 = side_team
            .players
            .iter()
            .map(|p| p.damage_to_champions)
            .sum();

        for player in &side_team.players {
            let key = player.name.trim().to_lowercase();
            let entry = accumulators.entry(key.clone()).or_insert_with(|| {
                insertion_order.push(key);
                PlayerAccumulator {
                    name: player.name.clone(),
                    team_id: side_team.team_id.clone(),
                    team_code: side_team.code.clone(),
                    team_name: side_team.name.clone(),
                    team_logo_url: side_team.logo_url.clone(),
                    role: player.role,
                    kills: 0,
                    deaths: 0,
                    assists: 0,
                    damage_total: 0,
                    team_kills_total: 0,
                    team_damage_total: 0,
                    team_gold_total: 0,
                    player_gold_total: 0,
                    games: Vec::new(),
                }
            });
            entry.kills += player.kills;
            entry.deaths += player.deaths;
            entry.assists += player.assists;
            entry.damage_total += player.damage_to_champions;
            entry.team_kills_total += side_team.kills.max(1);
            entry.team_damage_total += team_total_damage.max(1);
            entry.team_gold_total += side_team.gold.max(1);
            entry.player_gold_total += player.gold;
            entry.games.push(LolMvpGameHighlight {
                game_number: game.game_number,
                champion: player.champion.clone(),
                won: side_team.won,
                kills: player.kills,
                deaths: player.deaths,
                assists: player.assists,
                damage_to_champions: player.damage_to_champions,
            });
        }
    }

    if accumulators.is_empty() {
        return None;
    }

    let mut source = "stats";
    let selected_key = if !official_name.is_empty() {
        let lookup = official_name.to_lowercase();
        if accumulators.contains_key(&lookup) {
            source = "official";
            Some(lookup)
        } else {
            None
        }
    } else {
        None
    };

    let final_key = selected_key.or_else(|| {
        let mut best_key: Option<String> = None;
        let mut best_score = f64::NEG_INFINITY;
        for key in &insertion_order {
            let acc = &accumulators[key];
            let kda = (acc.kills + acc.assists) as f64 / acc.deaths.max(1) as f64;
            let kp = (acc.kills + acc.assists) as f64 / acc.team_kills_total.max(1) as f64;
            let dmg_share = acc.damage_total as f64 / acc.team_damage_total.max(1) as f64;
            let gold_share = acc.player_gold_total as f64 / acc.team_gold_total.max(1) as f64;
            let impact = kda * 2.2 + kp * 10.0 + dmg_share * 12.0 + gold_share * 5.0;
            if impact > best_score {
                best_score = impact;
                best_key = Some(key.clone());
            }
        }
        best_key
    })?;

    let mut selected = accumulators.remove(&final_key)?;
    selected.games.sort_by_key(|g| g.game_number);

    let team_meta = team_meta_by_id.get(&selected.team_id);
    let matched_player_image = team_meta
        .and_then(|tm| tm.players.as_deref())
        .and_then(|players| {
            players.iter().find(|p| {
                p.summoner_name
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|n| n.eq_ignore_ascii_case(selected.name.trim()))
            })
        })
        .and_then(|p| normalize_asset_url(p.image.as_deref()));

    let kp_pct = js_round(
        ((selected.kills + selected.assists) as f64 / selected.team_kills_total.max(1) as f64)
            * 100.0,
    )
    .min(100);
    let avg_damage = js_round(selected.damage_total as f64 / selected.games.len().max(1) as f64);

    Some(LolSeriesMvpSummary {
        player_name: selected.name,
        team_id: selected.team_id,
        team_code: selected.team_code,
        team_name: selected.team_name,
        team_logo_url: selected
            .team_logo_url
            .or_else(|| team_meta.and_then(|tm| normalize_asset_url(tm.image.as_deref()))),
        player_image_url: matched_player_image,
        role: selected.role,
        source: source.to_owned(),
        series_kills: selected.kills,
        series_deaths: selected.deaths,
        series_assists: selected.assists,
        kill_participation_pct: kp_pct,
        avg_damage_to_champions: avg_damage,
        games: selected.games,
    })
}

fn game_number_of(game: &RawLeaguepediaGameRow, fallback: i64) -> i64 {
    to_int(
        game.n_game_in_match_space
            .as_ref()
            .or(game.n_game_in_match_underscore.as_ref()),
        fallback,
    )
}

pub fn parse_lol_series_from_sources(input: &LolSeriesFixtureInput) -> LolSeriesSummary {
    let lp_match = input
        .leaguepedia
        .as_ref()
        .and_then(|lp| lp.match_row.as_ref());
    let mut lp_games: Vec<&RawLeaguepediaGameRow> = input
        .leaguepedia
        .as_ref()
        .and_then(|lp| lp.games.as_deref())
        .unwrap_or(&[])
        .iter()
        .collect();
    lp_games.sort_by_key(|g| game_number_of(g, 0));

    let lp_players = input
        .leaguepedia
        .as_ref()
        .and_then(|lp| lp.players.as_deref())
        .unwrap_or(&[]);

    let riot_event = input
        .event_details
        .as_ref()
        .and_then(|ed| ed.data.as_ref())
        .and_then(|d| d.event.as_ref());
    let riot_match = riot_event.and_then(|e| e.match_data.as_ref());
    let riot_teams = riot_match.and_then(|m| m.teams.as_deref()).unwrap_or(&[]);

    let mut team_meta_by_id: HashMap<String, RawRiotTeamMeta> = HashMap::new();
    if let Some(ref teams_map) = input.teams {
        for meta in teams_map.values().flatten() {
            let cid = resolve_lol_team_id(
                meta.code.as_deref().unwrap_or(""),
                meta.name.as_deref().unwrap_or(""),
            );
            team_meta_by_id.insert(cid, meta.clone());
        }
    }
    for rt in riot_teams {
        let cid = resolve_lol_team_id(
            rt.code.as_deref().unwrap_or(""),
            rt.name.as_deref().unwrap_or(""),
        );
        if let Some(existing) = team_meta_by_id.get_mut(&cid) {
            if rt.image.is_some() && existing.image.is_none() {
                existing.image = rt.image.clone();
            }
        } else {
            team_meta_by_id.insert(
                cid,
                RawRiotTeamMeta {
                    id: rt.id.clone(),
                    slug: None,
                    name: rt.name.clone(),
                    code: rt.code.clone(),
                    image: rt.image.clone(),
                    players: None,
                },
            );
        }
    }

    let first_non_empty = |a: Option<&str>, b: Option<&str>, c: Option<&str>, fallback: &str| {
        a.map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| b.map(str::trim).filter(|s| !s.is_empty()))
            .or_else(|| c.map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or(fallback)
            .to_owned()
    };

    let team_a_name = first_non_empty(
        lp_match.and_then(|m| m.team1.as_deref()),
        riot_teams.first().and_then(|t| t.name.as_deref()),
        lp_games.first().and_then(|g| g.team1.as_deref()),
        "Team A",
    );
    let team_b_name = first_non_empty(
        lp_match.and_then(|m| m.team2.as_deref()),
        riot_teams.get(1).and_then(|t| t.name.as_deref()),
        lp_games.first().and_then(|g| g.team2.as_deref()),
        "Team B",
    );

    let team_a_id = resolve_lol_team_id(
        riot_teams
            .first()
            .and_then(|t| t.code.as_deref())
            .unwrap_or(""),
        &team_a_name,
    );
    let team_b_id = resolve_lol_team_id(
        riot_teams
            .get(1)
            .and_then(|t| t.code.as_deref())
            .unwrap_or(""),
        &team_b_name,
    );
    let team_a_code = derive_team_code(
        &team_a_name,
        team_meta_by_id
            .get(&team_a_id)
            .and_then(|m| m.code.as_deref()),
    );
    let team_b_code = derive_team_code(
        &team_b_name,
        team_meta_by_id
            .get(&team_b_id)
            .and_then(|m| m.code.as_deref()),
    );

    let riot_games = riot_match.and_then(|m| m.games.as_deref()).unwrap_or(&[]);
    let raw_best_of = to_int(lp_match.and_then(|m| m.best_of.as_ref()), 0);
    let best_of = if raw_best_of != 0 {
        raw_best_of
    } else if let Some(count) = riot_match
        .and_then(|m| m.strategy.as_ref())
        .and_then(|s| s.count)
        .filter(|&c| c != 0)
    {
        count
    } else if lp_games.len() >= 4 {
        5
    } else if lp_games.len() >= 2 {
        3
    } else {
        1
    };

    let mut players_by_game_id: HashMap<String, Vec<&RawLeaguepediaPlayerRow>> = HashMap::new();
    for row in lp_players {
        if let Some(gid) = row
            .game_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            players_by_game_id
                .entry(gid.to_owned())
                .or_default()
                .push(row);
        }
    }

    let mut running_wins: HashMap<String, i64> = HashMap::new();
    running_wins.insert(team_a_id.clone(), 0);
    running_wins.insert(team_b_id.clone(), 0);

    let mut parsed_games = Vec::with_capacity(lp_games.len());
    for (idx, g) in lp_games.iter().enumerate() {
        let game_number = game_number_of(g, (idx + 1) as i64);
        let blue_name = g
            .team1
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&team_a_name)
            .to_owned();
        let red_name = g
            .team2
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&team_b_name)
            .to_owned();
        let blue_id = resolve_lol_team_id("", &blue_name);
        let red_id = resolve_lol_team_id("", &red_name);
        let win_id = g
            .win_team
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|w| resolve_lol_team_id("", w))
            .unwrap_or_default();
        let blue_won = if !win_id.is_empty() {
            win_id == blue_id
        } else {
            to_int(g.team1_kills.as_ref(), 0) >= to_int(g.team2_kills.as_ref(), 0)
        };
        let red_won = !blue_won;

        if blue_won {
            *running_wins.entry(blue_id.clone()).or_insert(0) += 1;
        } else {
            *running_wins.entry(red_id.clone()).or_insert(0) += 1;
        }

        let riot_game = riot_games
            .iter()
            .find(|rg| rg.number == Some(game_number))
            .or_else(|| riot_games.get(idx));
        let timeline_samples = riot_game
            .and_then(|rg| rg.id.as_deref())
            .and_then(|gid| input.riot_timelines.as_ref()?.get(gid))
            .map(Vec::as_slice);
        let timeline = build_gold_timeline_and_objectives(timeline_samples);

        let game_player_rows = g
            .game_id
            .as_deref()
            .and_then(|gid| players_by_game_id.get(gid))
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        let mut blue_players = Vec::new();
        let mut red_players = Vec::new();

        for pr in game_player_rows {
            let side_str = pr
                .side
                .as_ref()
                .map(StringOrNumber::as_trimmed_string)
                .unwrap_or_default();
            let player_team_id = pr
                .team
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|t| resolve_lol_team_id("", t))
                .unwrap_or_default();
            let is_blue = side_str == "1" || (side_str.is_empty() && player_team_id == blue_id);
            let cleaned_name =
                clean_leaguepedia_player_name(pr.name.as_deref().or(pr.link.as_deref()));
            let stat = LolPlayerGameStats {
                name: if cleaned_name.is_empty() {
                    "Player".to_owned()
                } else {
                    cleaned_name
                },
                champion: pr
                    .champion
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Unknown")
                    .to_owned(),
                role: normalize_lol_role(pr.role.as_deref()),
                kills: to_int(pr.kills.as_ref(), 0),
                deaths: to_int(pr.deaths.as_ref(), 0),
                assists: to_int(pr.assists.as_ref(), 0),
                cs: to_int(pr.cs.as_ref(), 0),
                gold: to_int(pr.gold.as_ref(), 0),
                damage_to_champions: to_int(pr.damage_to_champions.as_ref(), 0),
            };
            if is_blue {
                blue_players.push(stat);
            } else {
                red_players.push(stat);
            }
        }

        let raw_blue_kills = to_int(g.team1_kills.as_ref(), -1);
        let blue_kills = if raw_blue_kills >= 0 {
            raw_blue_kills
        } else {
            blue_players.iter().map(|p| p.kills).sum()
        };
        let raw_red_kills = to_int(g.team2_kills.as_ref(), -1);
        let red_kills = if raw_red_kills >= 0 {
            raw_red_kills
        } else {
            red_players.iter().map(|p| p.kills).sum()
        };
        let blue_deaths = if !blue_players.is_empty() {
            blue_players.iter().map(|p| p.deaths).sum()
        } else {
            red_kills
        };
        let red_deaths = if !red_players.is_empty() {
            red_players.iter().map(|p| p.deaths).sum()
        } else {
            blue_kills
        };
        let blue_assists: i64 = blue_players.iter().map(|p| p.assists).sum();
        let red_assists: i64 = red_players.iter().map(|p| p.assists).sum();

        blue_players.sort_by_key(|p| p.role.order_rank());
        red_players.sort_by_key(|p| p.role.order_rank());

        let blue_meta = team_meta_by_id.get(&blue_id);
        let red_meta = team_meta_by_id.get(&red_id);

        let raw_blue_gold = to_int(g.team1_gold.as_ref(), 0);
        let blue_gold = if raw_blue_gold != 0 {
            raw_blue_gold
        } else {
            blue_players.iter().map(|p| p.gold).sum()
        };
        let raw_red_gold = to_int(g.team2_gold.as_ref(), 0);
        let red_gold = if raw_red_gold != 0 {
            raw_red_gold
        } else {
            red_players.iter().map(|p| p.gold).sum()
        };
        let raw_blue_dragons = to_int(g.team1_dragons.as_ref(), 0);
        let blue_dragons = if raw_blue_dragons != 0 {
            raw_blue_dragons
        } else {
            timeline.blue_dragon_types.len() as i64
        };
        let raw_red_dragons = to_int(g.team2_dragons.as_ref(), 0);
        let red_dragons = if raw_red_dragons != 0 {
            raw_red_dragons
        } else {
            timeline.red_dragon_types.len() as i64
        };

        let blue_team = LolTeamGameStats {
            team_id: blue_id.clone(),
            code: derive_team_code(&blue_name, blue_meta.and_then(|m| m.code.as_deref())),
            name: blue_name,
            logo_url: blue_meta.and_then(|m| normalize_asset_url(m.image.as_deref())),
            side: "blue".to_owned(),
            won: blue_won,
            series_score_after_game: running_wins.get(&blue_id).copied().unwrap_or(0),
            kills: blue_kills,
            deaths: blue_deaths,
            assists: blue_assists,
            gold: blue_gold,
            towers: to_int(g.team1_towers.as_ref(), 0),
            void_grubs: to_int(g.team1_void_grubs.as_ref(), 0),
            heralds: to_int(g.team1_rift_heralds.as_ref(), 0),
            dragons: blue_dragons,
            dragon_types: timeline.blue_dragon_types,
            elders: timeline.blue_elders,
            barons: to_int(g.team1_barons.as_ref(), 0),
            bans: parse_csv_list(g.team1_bans.as_deref())
                .into_iter()
                .take(5)
                .collect(),
            players: blue_players,
        };

        let red_team = LolTeamGameStats {
            team_id: red_id.clone(),
            code: derive_team_code(&red_name, red_meta.and_then(|m| m.code.as_deref())),
            name: red_name,
            logo_url: red_meta.and_then(|m| normalize_asset_url(m.image.as_deref())),
            side: "red".to_owned(),
            won: red_won,
            series_score_after_game: running_wins.get(&red_id).copied().unwrap_or(0),
            kills: red_kills,
            deaths: red_deaths,
            assists: red_assists,
            gold: red_gold,
            towers: to_int(g.team2_towers.as_ref(), 0),
            void_grubs: to_int(g.team2_void_grubs.as_ref(), 0),
            heralds: to_int(g.team2_rift_heralds.as_ref(), 0),
            dragons: red_dragons,
            dragon_types: timeline.red_dragon_types,
            elders: timeline.red_elders,
            barons: to_int(g.team2_barons.as_ref(), 0),
            bans: parse_csv_list(g.team2_bans.as_deref())
                .into_iter()
                .take(5)
                .collect(),
            players: red_players,
        };

        let duration_minutes = to_float(
            g.gamelength_number_space
                .as_ref()
                .or(g.gamelength_number_underscore.as_ref()),
            0.0,
        );
        let duration_text = g
            .gamelength
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                if duration_minutes > 0.0 {
                    format!(
                        "{}:{:02}",
                        duration_minutes.floor() as i64,
                        js_round((duration_minutes % 1.0) * 60.0)
                    )
                } else {
                    "0:00".to_owned()
                }
            });

        parsed_games.push(LolGameSummary {
            game_number,
            riot_game_id: riot_game.and_then(|rg| rg.id.clone()),
            duration_text,
            duration_minutes,
            played_at_utc: Some(parse_utc_date(
                g.date_time_utc_space
                    .as_deref()
                    .or(g.date_time_utc_underscore.as_deref()),
            )),
            blue_team,
            red_team,
            gold_timeline: timeline.gold_timeline,
            objective_markers: timeline.objective_markers,
        });
    }

    let wins_to_clinch = (best_of / 2) + 1;
    let score_a = match lp_match.and_then(|m| m.team1_score.as_ref()) {
        Some(raw) => to_int(Some(raw), 0),
        None => running_wins.get(&team_a_id).copied().unwrap_or(0),
    };
    let score_b = match lp_match.and_then(|m| m.team2_score.as_ref()) {
        Some(raw) => to_int(Some(raw), 0),
        None => running_wins.get(&team_b_id).copied().unwrap_or(0),
    };

    let winner_raw = lp_match
        .and_then(|m| m.winner.as_ref())
        .map(StringOrNumber::as_trimmed_string)
        .unwrap_or_default();
    let winner_team_id = if winner_raw == "1" {
        Some(team_a_id.clone())
    } else if winner_raw == "2" {
        Some(team_b_id.clone())
    } else if score_a >= wins_to_clinch {
        Some(team_a_id.clone())
    } else if score_b >= wins_to_clinch {
        Some(team_b_id.clone())
    } else {
        None
    };

    let completed = winner_team_id.is_some();
    let mvp = if completed {
        build_series_mvp(
            &parsed_games,
            winner_team_id.as_deref(),
            lp_match.and_then(|m| m.mvp.as_deref()),
            &team_meta_by_id,
        )
    } else {
        None
    };

    let date_utc = parse_utc_date(
        lp_match
            .and_then(|m| {
                m.date_time_utc_space
                    .as_deref()
                    .or(m.date_time_utc_underscore.as_deref())
            })
            .or_else(|| {
                parsed_games
                    .first()
                    .and_then(|g| g.played_at_utc.as_deref())
            }),
    );

    LolSeriesSummary {
        match_id: input.match_id.clone(),
        tournament_name: format_tournament_display(
            lp_match.and_then(|m| m.overview_page.as_deref()),
            riot_event
                .and_then(|e| e.league.as_ref())
                .and_then(|l| l.name.as_deref()),
            lp_match.and_then(|m| m.tab.as_deref()),
        ),
        stage_name: lp_match
            .and_then(|m| m.tab.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        best_of,
        date_utc,
        completed,
        team_a: LolSeriesTeamHeader {
            team_id: team_a_id.clone(),
            code: team_a_code,
            name: team_a_name,
            logo_url: team_meta_by_id
                .get(&team_a_id)
                .and_then(|m| normalize_asset_url(m.image.as_deref())),
            score: score_a,
        },
        team_b: LolSeriesTeamHeader {
            team_id: team_b_id.clone(),
            code: team_b_code,
            name: team_b_name,
            logo_url: team_meta_by_id
                .get(&team_b_id)
                .and_then(|m| normalize_asset_url(m.image.as_deref())),
            score: score_b,
        },
        winner_team_id,
        games: parsed_games,
        mvp,
    }
}

fn escape_sql(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}

async fn sample_riot_game_timeline(
    riot_game_id: &str,
    duration_minutes: f64,
    fetcher: &JsonFetcherFn,
) -> Vec<RawRiotTimelineSample> {
    let initial_url = format!("{RIOT_LIVESTATS_BASE_URL}/window/{riot_game_id}");
    let initial = match fetcher(initial_url, Vec::new()).await {
        Ok(val) => val,
        Err(_) => return Vec::new(),
    };
    let Some(start_iso) = initial
        .get("frames")
        .and_then(Value::as_array)
        .and_then(|frames| frames.first())
        .and_then(|f| f.get("rfc460Timestamp"))
        .and_then(Value::as_str)
    else {
        return Vec::new();
    };
    let Some(start_ms) = parse_date_ms(start_iso) else {
        return Vec::new();
    };

    let base_dur = if duration_minutes > 0.0 {
        duration_minutes
    } else {
        35.0
    };
    let total_min = (base_dur.ceil() as i64).max(10);
    let step_min = ((total_min as f64 / 14.0).ceil() as i64).max(2);
    let mut offsets = Vec::new();
    let mut m = 0;
    while m <= total_min {
        offsets.push(m);
        m += step_min;
    }
    if offsets.last().copied() != Some(total_min) {
        offsets.push(total_min);
    }

    let mut set = JoinSet::new();
    for minute in offsets {
        let target_ms = ((start_ms + minute * 60_000) / 10_000) * 10_000;
        let iso_full = format_iso_ms(target_ms);
        let iso = iso_full
            .split_once('.')
            .map_or(iso_full.clone(), |(prefix, _)| format!("{prefix}Z"));
        let url = format!(
            "{RIOT_LIVESTATS_BASE_URL}/window/{riot_game_id}?startingTime={}",
            encode_uri_component(&iso)
        );
        let fetcher = Arc::clone(fetcher);
        set.spawn(async move {
            let win = TIMELINE_SLOT.run(|| fetcher(url, Vec::new())).await.ok()?;
            let frame = win.get("frames")?.as_array()?.last()?;
            let blue = frame.get("blueTeam")?;
            let red = frame.get("redTeam")?;
            let parse_dragons = |team: &Value| {
                team.get("dragons").and_then(Value::as_array).map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect()
                })
            };
            Some(RawRiotTimelineSample {
                minute,
                rfc460_timestamp: frame
                    .get("rfc460Timestamp")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                game_state: frame
                    .get("gameState")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                blue_gold: blue.get("totalGold").and_then(Value::as_i64).unwrap_or(0),
                red_gold: red.get("totalGold").and_then(Value::as_i64).unwrap_or(0),
                blue_dragons: parse_dragons(blue),
                red_dragons: parse_dragons(red),
                blue_barons: blue.get("barons").and_then(Value::as_i64),
                red_barons: red.get("barons").and_then(Value::as_i64),
            })
        });
    }

    let mut samples = Vec::new();
    while let Some(res) = set.join_next().await {
        if let Ok(Some(sample)) = res {
            samples.push(sample);
        }
    }
    samples.sort_by_key(|s| s.minute);
    samples
}

#[derive(Clone)]
pub struct FetchLolSeriesOptions {
    pub match_id: String,
    pub team_a_id: Option<String>,
    pub team_b_id: Option<String>,
    pub scheduled_start_utc: Option<String>,
    pub riot_api_key: Option<String>,
    pub fetcher: Option<JsonFetcherFn>,
    pub leaguepedia_pacing_ms: u64,
    pub for_living_card: bool,
    pub game_number: Option<i64>,
}

impl FetchLolSeriesOptions {
    pub fn new(match_id: impl Into<String>) -> Self {
        Self {
            match_id: match_id.into(),
            team_a_id: None,
            team_b_id: None,
            scheduled_start_utc: None,
            riot_api_key: None,
            fetcher: None,
            leaguepedia_pacing_ms: 1550,
            for_living_card: false,
            game_number: None,
        }
    }
}

pub async fn fetch_lol_series_summary(options: &FetchLolSeriesOptions) -> LolSeriesSummary {
    fetch_lol_series_summary_inner(options, None::<fn(i64) -> bool>)
        .await
        .expect("series summary is always Some when no is_new_game predicate is provided")
}

pub async fn fetch_lol_series_summary_if_new<F>(
    options: &FetchLolSeriesOptions,
    is_new_game: F,
) -> Option<LolSeriesSummary>
where
    F: Fn(i64) -> bool,
{
    fetch_lol_series_summary_inner(options, Some(is_new_game)).await
}

async fn get_event_details(
    match_id: &str,
    fetcher: &JsonFetcherFn,
    riot_headers: &[(String, String)],
) -> Option<RawRiotEventDetails> {
    if !DIGITS_ONLY_RE.is_match(match_id.trim()) {
        return None;
    }
    let url = format!(
        "{RIOT_ESPORTS_BASE_URL}/getEventDetails?hl=en-US&id={}",
        encode_uri_component(match_id)
    );
    let raw = fetcher(url, riot_headers.to_vec()).await.ok()?;
    serde_json::from_value(raw).ok()
}

async fn load_series_metadata(
    match_id: &str,
    team_a_id: Option<&str>,
    team_b_id: Option<&str>,
    defer_event: bool,
    fetcher: &JsonFetcherFn,
    riot_headers: &[(String, String)],
) -> (
    Option<RawRiotEventDetails>,
    HashMap<String, Option<RawRiotTeamMeta>>,
) {
    let mut team_meta_map: HashMap<String, Option<RawRiotTeamMeta>> = HashMap::new();
    let fetch_team = |id: String| {
        let fetcher = Arc::clone(fetcher);
        let headers = riot_headers.to_vec();
        async move {
            let slug = encode_uri_component(&get_riot_team_slug(&id));
            let url = format!("{RIOT_ESPORTS_BASE_URL}/getTeams?hl=en-US&id={slug}");
            let meta = fetcher(url, headers).await.ok().and_then(|val| {
                val.get("data")?
                    .get("teams")?
                    .as_array()?
                    .first()
                    .and_then(|t| serde_json::from_value::<RawRiotTeamMeta>(t.clone()).ok())
            });
            (id, meta)
        }
    };

    let (meta_a, meta_b, event_details) = tokio::join!(
        async {
            match team_a_id {
                Some(id) => Some(fetch_team(id.to_owned()).await),
                None => None,
            }
        },
        async {
            match team_b_id {
                Some(id) => Some(fetch_team(id.to_owned()).await),
                None => None,
            }
        },
        async {
            if defer_event {
                get_event_details(match_id, fetcher, riot_headers).await
            } else {
                None
            }
        },
    );

    if let Some((id, meta)) = meta_a {
        team_meta_map.insert(id, meta);
    }
    if let Some((id, meta)) = meta_b {
        team_meta_map.insert(id, meta);
    }
    (event_details, team_meta_map)
}

async fn fetch_lol_series_summary_inner<F>(
    options: &FetchLolSeriesOptions,
    is_new_game: Option<F>,
) -> Option<LolSeriesSummary>
where
    F: Fn(i64) -> bool,
{
    let fetcher = options.fetcher.clone().unwrap_or_else(default_json_fetcher);
    let riot_headers = vec![(
        "x-api-key".to_owned(),
        options
            .riot_api_key
            .clone()
            .unwrap_or_else(|| DEFAULT_LOL_ESPORTS_API_KEY.to_owned()),
    )];
    let lp_headers = vec![("User-Agent".to_owned(), LEAGUEPEDIA_UA.to_owned())];
    let pacing = Duration::from_millis(options.leaguepedia_pacing_ms);

    let defer_event = options.team_a_id.is_some() && options.team_b_id.is_some();
    let mut event_details = if defer_event {
        None
    } else {
        get_event_details(&options.match_id, &fetcher, &riot_headers).await
    };

    let riot_teams = event_details
        .as_ref()
        .and_then(|ed| ed.data.as_ref())
        .and_then(|d| d.event.as_ref())
        .and_then(|e| e.match_data.as_ref())
        .and_then(|m| m.teams.as_deref())
        .unwrap_or(&[]);

    let team_a_id = options.team_a_id.clone().or_else(|| {
        riot_teams.first().map(|t| {
            resolve_lol_team_id(
                t.code.as_deref().unwrap_or(""),
                t.name.as_deref().unwrap_or(""),
            )
        })
    });
    let team_b_id = options.team_b_id.clone().or_else(|| {
        riot_teams.get(1).map(|t| {
            resolve_lol_team_id(
                t.code.as_deref().unwrap_or(""),
                t.name.as_deref().unwrap_or(""),
            )
        })
    });

    // Live polls already know both teams; defer metadata enrichment until a map needs a card.
    let mut lp_players: Vec<RawLeaguepediaPlayerRow> = Vec::new();
    let mut team_meta_map: HashMap<String, Option<RawRiotTeamMeta>> = HashMap::new();

    let query_lp = async {
        let (Some(a_id), Some(b_id)) = (team_a_id.as_deref(), team_b_id.as_deref()) else {
            return (None, Vec::new());
        };
        let in_a = get_leaguepedia_team_names(a_id)
            .into_iter()
            .map(|n| format!("'{}'", escape_sql(&n)))
            .collect::<Vec<_>>()
            .join(",");
        let in_b = get_leaguepedia_team_names(b_id)
            .into_iter()
            .map(|n| format!("'{}'", escape_sql(&n)))
            .collect::<Vec<_>>()
            .join(",");
        let start_filter = options
            .scheduled_start_utc
            .as_deref()
            .and_then(parse_date_ms)
            .map(|ms| {
                let from = format_iso_ms(ms - 48 * 3_600_000)[..19].replace('T', " ");
                let to = format_iso_ms(ms + 48 * 3_600_000)[..19].replace('T', " ");
                format!(" AND DateTime_UTC >= '{from}' AND DateTime_UTC <= '{to}'")
            })
            .unwrap_or_default();
        let where_clause = format!(
            "((Team1 IN ({in_a}) AND Team2 IN ({in_b})) OR (Team1 IN ({in_b}) AND Team2 IN ({in_a}))){start_filter}"
        );
        let ms_url = format!(
            "{LEAGUEPEDIA_API_URL}?action=cargoquery&format=json&tables=MatchSchedule\
             &fields=OverviewPage,DateTime_UTC,Tab,BestOf,Team1,Team2,Team1Score,Team2Score,Winner,MVP,MatchId\
             &where={}&order_by=DateTime_UTC+DESC&limit=5",
            encode_uri_component(&where_clause)
        );
        let ms_row = match fetcher(ms_url, lp_headers.clone()).await {
            Ok(val) => val
                .get("cargoquery")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(|e| e.get("title"))
                .and_then(|t| serde_json::from_value::<RawLeaguepediaMatchRow>(t.clone()).ok()),
            Err(_) => None,
        };

        let mut games = Vec::new();
        if let Some(match_id_lp) = ms_row.as_ref().and_then(|m| m.match_id.as_deref()) {
            if !pacing.is_zero() {
                tokio::time::sleep(pacing).await;
            }
            let sg_url = format!(
                "{LEAGUEPEDIA_API_URL}?action=cargoquery&format=json&tables=ScoreboardGames\
                 &fields=OverviewPage,GameId,MatchId,N_GameInMatch,DateTime_UTC,Team1,Team2,WinTeam,LossTeam,Gamelength,Gamelength_Number,Team1Kills,Team2Kills,Team1Gold,Team2Gold,Team1Towers,Team2Towers,Team1Dragons,Team2Dragons,Team1Barons,Team2Barons,Team1RiftHeralds,Team2RiftHeralds,Team1VoidGrubs,Team2VoidGrubs,Team1Bans,Team2Bans\
                 &where={}&limit=10",
                encode_uri_component(&format!("MatchId='{}'", escape_sql(match_id_lp)))
            );
            if let Ok(sg_val) = fetcher(sg_url, lp_headers.clone()).await {
                if let Some(arr) = sg_val.get("cargoquery").and_then(Value::as_array) {
                    for entry in arr {
                        if let Some(title) = entry.get("title") {
                            if let Ok(row) =
                                serde_json::from_value::<RawLeaguepediaGameRow>(title.clone())
                            {
                                games.push(row);
                            }
                        }
                    }
                }
            }
        }
        (ms_row, games)
    };

    let (lp_match, mut lp_games) = if is_new_game.is_some() {
        query_lp.await
    } else {
        let (lp_res, (deferred_ed, meta)) = tokio::join!(
            query_lp,
            load_series_metadata(
                &options.match_id,
                team_a_id.as_deref(),
                team_b_id.as_deref(),
                defer_event,
                &fetcher,
                &riot_headers,
            ),
        );
        if defer_event {
            event_details = deferred_ed;
        }
        team_meta_map = meta;
        lp_res
    };

    lp_games.sort_by_key(|g| game_number_of(g, 0));

    if let Some(ref pred) = is_new_game {
        let has_new = lp_games
            .iter()
            .enumerate()
            .any(|(i, g)| pred(game_number_of(g, (i + 1) as i64)));
        if !has_new {
            return None;
        }
        let (deferred_ed, meta) = load_series_metadata(
            &options.match_id,
            team_a_id.as_deref(),
            team_b_id.as_deref(),
            defer_event,
            &fetcher,
            &riot_headers,
        )
        .await;
        if defer_event {
            event_details = deferred_ed;
        }
        team_meta_map = meta;
    }

    if let Some(match_id_lp) = lp_match.as_ref().and_then(|m| m.match_id.as_deref()) {
        if !lp_games.is_empty() {
            if !pacing.is_zero() {
                tokio::time::sleep(pacing).await;
            }
            let sp_url = format!(
                "{LEAGUEPEDIA_API_URL}?action=cargoquery&format=json&tables=ScoreboardPlayers\
                 &fields=GameId,MatchId,Side,Team,Name,Link,Champion,Role,Kills,Deaths,Assists,CS,Gold,DamageToChampions,PlayerWin\
                 &where={}&limit=60",
                encode_uri_component(&format!("MatchId='{}'", escape_sql(match_id_lp)))
            );
            if let Ok(sp_val) = fetcher(sp_url, lp_headers).await {
                if let Some(arr) = sp_val.get("cargoquery").and_then(Value::as_array) {
                    for entry in arr {
                        if let Some(title) = entry.get("title") {
                            if let Ok(row) =
                                serde_json::from_value::<RawLeaguepediaPlayerRow>(title.clone())
                            {
                                lp_players.push(row);
                            }
                        }
                    }
                }
            }
        }
    }

    let mut riot_timelines: HashMap<String, Vec<RawRiotTimelineSample>> = HashMap::new();
    let riot_games = event_details
        .as_ref()
        .and_then(|ed| ed.data.as_ref())
        .and_then(|d| d.event.as_ref())
        .and_then(|e| e.match_data.as_ref())
        .and_then(|m| m.games.as_deref())
        .unwrap_or(&[]);

    let mut tl_tasks = JoinSet::new();
    let last_idx = lp_games.len().saturating_sub(1);
    for (index, game) in lp_games.iter().enumerate() {
        let number = game_number_of(game, (index + 1) as i64);
        if let Some(filter_num) = options.game_number {
            if number != filter_num {
                continue;
            }
        }
        if options.for_living_card {
            if index != last_idx {
                continue;
            }
            if to_int(game.team1_dragons.as_ref(), 0) > 0
                && to_int(game.team2_dragons.as_ref(), 0) > 0
            {
                continue;
            }
        }
        let riot_game = riot_games
            .iter()
            .find(|g| g.number == Some(number))
            .or_else(|| riot_games.get(index));
        let Some(rg) = riot_game else {
            continue;
        };
        let state = rg.state.as_deref().unwrap_or("");
        if state != "completed" && state != "inProgress" {
            continue;
        }
        let Some(rg_id) = rg.id.clone() else {
            continue;
        };
        let duration = to_float(
            game.gamelength_number_space
                .as_ref()
                .or(game.gamelength_number_underscore.as_ref()),
            35.0,
        );
        let fetcher = Arc::clone(&fetcher);
        tl_tasks.spawn(async move {
            let samples = sample_riot_game_timeline(&rg_id, duration, &fetcher).await;
            (rg_id, samples)
        });
    }

    while let Some(res) = tl_tasks.join_next().await {
        if let Ok((rg_id, samples)) = res {
            riot_timelines.insert(rg_id, samples);
        }
    }

    Some(parse_lol_series_from_sources(&LolSeriesFixtureInput {
        match_id: options.match_id.clone(),
        event_details,
        teams: Some(team_meta_map),
        leaguepedia: Some(RawLeaguepediaFixtureBundle {
            match_row: lp_match,
            games: Some(lp_games),
            players: Some(lp_players),
        }),
        riot_timelines: Some(riot_timelines),
    }))
}
