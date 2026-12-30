//! Rich ESPN NBA game summary parser matching `src/providers/espn/nbaSummary.ts`.

use std::collections::HashMap;
use std::sync::LazyLock;

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sr_core::domain::BoxError;
use sr_core::http::{default_http_client, FetchOptions, HttpClient};
use sr_core::xml::normalize_iso_timestamp;

use crate::espn_schemas::{
    deserialize_optional_string_value, deserialize_string_value, deserialize_string_value_vec,
    encode_uri_component, js_round, parse_float_js, parse_int_js, EspnHomeAway, EspnStatusState,
};

const ESPN_NBA_SUMMARY_URL: &str =
    "https://site.api.espn.com/apis/site/v2/sports/basketball/nba/summary?event=";

pub const ESPN_RIM_X: f64 = 25.0;
pub const ESPN_RIM_Y: f64 = 1.0;
pub const ESPN_BASELINE_Y: f64 = -4.25;
pub const ESPN_HALF_COURT_Y: f64 = 42.75;
pub const ESPN_PAINT_TOP_Y: f64 = 14.75;
pub const ESPN_CORNER_BREAK_Y: f64 = 9.95;

static FREE_THROW_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)free throw").expect("valid regex"));
static THREE_POINT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)three point|3-pt").expect("valid regex"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShotZone {
    #[serde(rename = "paint")]
    Paint,
    #[serde(rename = "midrange")]
    Midrange,
    #[serde(rename = "left_corner_3")]
    LeftCorner3,
    #[serde(rename = "right_corner_3")]
    RightCorner3,
    #[serde(rename = "above_break_3")]
    AboveBreak3,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NbaPlayerBoxLine {
    pub player_id: String,
    pub name: String,
    pub short_name: String,
    pub position: String,
    pub starter: bool,
    pub did_not_play: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dnp_reason: Option<String>,
    pub minutes: String,
    pub points: i64,
    pub rebounds: i64,
    pub assists: i64,
    pub steals: i64,
    pub blocks: i64,
    pub turnovers: i64,
    pub fg: String,
    pub three_pt: String,
    pub ft: String,
    pub plus_minus: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NbaTeamBoxStats {
    pub fg: String,
    pub fg_pct: f64,
    pub three_pt: String,
    pub three_pt_pct: f64,
    pub ft: String,
    pub ft_pct: f64,
    pub rebounds: i64,
    pub offensive_rebounds: i64,
    pub defensive_rebounds: i64,
    pub assists: i64,
    pub steals: i64,
    pub blocks: i64,
    pub turnovers: i64,
    pub points_in_paint: i64,
    pub fast_break_points: i64,
    pub turnover_points: i64,
    pub largest_lead: i64,
    pub lead_changes: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NbaTeamSummary {
    pub team_id: String,
    pub team_name: String,
    pub abbreviation: String,
    pub color_hex: String,
    pub score: i64,
    pub winner: bool,
    pub linescores: Vec<i64>,
    pub stats: NbaTeamBoxStats,
    pub players: Vec<NbaPlayerBoxLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NbaShotEvent {
    pub team_id: String,
    pub player_id: Option<String>,
    pub player_name: Option<String>,
    pub period: u32,
    pub clock: String,
    pub x: f64,
    pub y: f64,
    pub made: bool,
    pub points_attempted: u8,
    pub zone: ShotZone,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NbaLeadPoint {
    pub elapsed_seconds: f64,
    pub period: u32,
    pub clock: String,
    pub home_score: i64,
    pub away_score: i64,
    pub diff: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotZoneSummary {
    pub zone: ShotZone,
    pub label: String,
    pub made: usize,
    pub attempts: usize,
    pub pct: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShotZoneSummaries {
    pub paint: ShotZoneSummary,
    pub midrange: ShotZoneSummary,
    pub left_corner_3: ShotZoneSummary,
    pub right_corner_3: ShotZoneSummary,
    pub above_break_3: ShotZoneSummary,
}

impl ShotZoneSummaries {
    pub fn get(&self, zone: ShotZone) -> &ShotZoneSummary {
        match zone {
            ShotZone::Paint => &self.paint,
            ShotZone::Midrange => &self.midrange,
            ShotZone::LeftCorner3 => &self.left_corner_3,
            ShotZone::RightCorner3 => &self.right_corner_3,
            ShotZone::AboveBreak3 => &self.above_break_3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NbaGameSummary {
    pub event_id: String,
    pub scheduled_start_utc: String,
    pub status_name: String,
    pub status_state: EspnStatusState,
    pub short_detail: String,
    pub period: u32,
    pub display_clock: String,
    pub completed: bool,
    pub home: NbaTeamSummary,
    pub away: NbaTeamSummary,
    pub officials: Vec<String>,
    pub shots: Vec<NbaShotEvent>,
    pub lead_timeline: Vec<NbaLeadPoint>,
    pub total_periods: u32,
}

// --- Raw ESPN summary deserialization types ---

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLinescore {
    #[serde(default, deserialize_with = "deserialize_optional_string_value")]
    display_value: Option<String>,
    #[serde(default)]
    value: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderTeam {
    #[serde(deserialize_with = "deserialize_string_value")]
    id: String,
    display_name: String,
    #[serde(default)]
    abbreviation: Option<String>,
    #[serde(default)]
    color: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderCompetitor {
    home_away: EspnHomeAway,
    #[serde(default)]
    winner: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_optional_string_value")]
    score: Option<String>,
    #[serde(default)]
    linescores: Vec<RawLinescore>,
    team: RawHeaderTeam,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderStatusType {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    state: Option<EspnStatusState>,
    #[serde(default)]
    completed: Option<bool>,
    #[serde(default)]
    short_detail: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderStatus {
    #[serde(default)]
    period: Option<u32>,
    #[serde(default)]
    display_clock: Option<String>,
    #[serde(default, rename = "type")]
    status_type: Option<RawHeaderStatusType>,
}

#[derive(Deserialize)]
struct RawHeaderCompetition {
    #[serde(default, deserialize_with = "deserialize_optional_string_value")]
    id: Option<String>,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    status: Option<RawHeaderStatus>,
    competitors: Vec<RawHeaderCompetitor>,
}

#[derive(Deserialize)]
struct RawHeader {
    #[serde(default, deserialize_with = "deserialize_optional_string_value")]
    id: Option<String>,
    competitions: Vec<RawHeaderCompetition>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOfficial {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    full_name: Option<String>,
}

#[derive(Deserialize)]
struct RawGameInfo {
    #[serde(default)]
    officials: Vec<RawOfficial>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTeamStatItem {
    name: String,
    #[serde(default, deserialize_with = "deserialize_optional_string_value")]
    display_value: Option<String>,
}

#[derive(Deserialize)]
struct RawTeamRef {
    #[serde(deserialize_with = "deserialize_string_value")]
    id: String,
}

#[derive(Deserialize)]
struct RawBoxscoreTeam {
    team: RawTeamRef,
    #[serde(default)]
    statistics: Vec<RawTeamStatItem>,
}

#[derive(Deserialize)]
struct RawPos {
    #[serde(default)]
    abbreviation: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAthleteInfo {
    #[serde(deserialize_with = "deserialize_string_value")]
    id: String,
    display_name: String,
    #[serde(default)]
    short_name: Option<String>,
    #[serde(default)]
    position: Option<RawPos>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBoxscorePlayerAthlete {
    #[serde(default)]
    starter: bool,
    #[serde(default)]
    did_not_play: bool,
    #[serde(default)]
    reason: Option<String>,
    athlete: RawAthleteInfo,
    #[serde(default, deserialize_with = "deserialize_string_value_vec")]
    stats: Vec<String>,
}

#[derive(Deserialize)]
struct RawPlayerStatGroup {
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    athletes: Vec<RawBoxscorePlayerAthlete>,
}

#[derive(Deserialize)]
struct RawBoxscoreTeamPlayers {
    team: RawTeamRef,
    #[serde(default)]
    statistics: Vec<RawPlayerStatGroup>,
}

#[derive(Deserialize)]
struct RawRichBoxscore {
    #[serde(default)]
    teams: Vec<RawBoxscoreTeam>,
    #[serde(default)]
    players: Vec<RawBoxscoreTeamPlayers>,
}

#[derive(Deserialize)]
struct RawPlayType {
    #[serde(default)]
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPlayPeriod {
    number: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPlayClock {
    #[serde(default)]
    display_value: Option<String>,
}

#[derive(Deserialize)]
struct RawParticipantAthlete {
    #[serde(deserialize_with = "deserialize_string_value")]
    id: String,
}

#[derive(Deserialize)]
struct RawParticipant {
    #[serde(default)]
    athlete: Option<RawParticipantAthlete>,
}

#[derive(Deserialize)]
struct RawCoordinate {
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPlay {
    #[serde(default, rename = "type")]
    play_type: Option<RawPlayType>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    away_score: Option<f64>,
    #[serde(default)]
    home_score: Option<f64>,
    #[serde(default)]
    period: Option<RawPlayPeriod>,
    #[serde(default)]
    clock: Option<RawPlayClock>,
    #[serde(default)]
    scoring_play: bool,
    #[serde(default)]
    score_value: f64,
    #[serde(default)]
    points_attempted: Option<f64>,
    #[serde(default)]
    shooting_play: bool,
    #[serde(default)]
    team: Option<RawTeamRef>,
    #[serde(default)]
    participants: Vec<RawParticipant>,
    #[serde(default)]
    coordinate: Option<RawCoordinate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRichSummary {
    #[serde(default)]
    header: Option<RawHeader>,
    #[serde(default)]
    game_info: Option<RawGameInfo>,
    #[serde(default)]
    boxscore: Option<RawRichBoxscore>,
    #[serde(default)]
    plays: Vec<RawPlay>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCardSummary {
    #[serde(default)]
    header: Option<RawHeader>,
    #[serde(default)]
    game_info: Option<RawGameInfo>,
    #[serde(default)]
    boxscore: Option<RawRichBoxscore>,
}

fn normalize_color_hex(raw: Option<&str>, fallback: &str) -> String {
    if let Some(raw) = raw {
        let clean = raw.strip_prefix('#').unwrap_or(raw).trim();
        if clean.len() == 6 && clean.bytes().all(|b| b.is_ascii_hexdigit()) {
            return format!("#{}", clean.to_ascii_lowercase());
        }
    }
    fallback.to_owned()
}

pub fn classify_nba_shot_zone(x: f64, y: f64, is_three: bool) -> ShotZone {
    if is_three {
        if x <= 5.0 && y <= 10.5 {
            return ShotZone::LeftCorner3;
        }
        if x >= 45.0 && y <= 10.5 {
            return ShotZone::RightCorner3;
        }
        return ShotZone::AboveBreak3;
    }

    if (17.0..=33.0).contains(&x) && y <= ESPN_PAINT_TOP_Y {
        ShotZone::Paint
    } else {
        ShotZone::Midrange
    }
}

pub fn summarize_shot_zones(shots: &[NbaShotEvent]) -> ShotZoneSummaries {
    let mut paint = (0usize, 0usize);
    let mut midrange = (0usize, 0usize);
    let mut left_corner_3 = (0usize, 0usize);
    let mut right_corner_3 = (0usize, 0usize);
    let mut above_break_3 = (0usize, 0usize);

    for shot in shots {
        let entry = match shot.zone {
            ShotZone::Paint => &mut paint,
            ShotZone::Midrange => &mut midrange,
            ShotZone::LeftCorner3 => &mut left_corner_3,
            ShotZone::RightCorner3 => &mut right_corner_3,
            ShotZone::AboveBreak3 => &mut above_break_3,
        };
        entry.1 += 1;
        if shot.made {
            entry.0 += 1;
        }
    }

    let make = |zone: ShotZone, label: &str, (made, attempts): (usize, usize)| ShotZoneSummary {
        zone,
        label: label.to_owned(),
        made,
        attempts,
        pct: if attempts > 0 {
            js_round((made as f64 / attempts as f64) * 100.0)
        } else {
            0
        },
    };

    ShotZoneSummaries {
        paint: make(ShotZone::Paint, "Paint", paint),
        midrange: make(ShotZone::Midrange, "Mid-Range", midrange),
        left_corner_3: make(ShotZone::LeftCorner3, "L Corner 3", left_corner_3),
        right_corner_3: make(ShotZone::RightCorner3, "R Corner 3", right_corner_3),
        above_break_3: make(ShotZone::AboveBreak3, "Above Break 3", above_break_3),
    }
}

fn parse_clock_remaining_seconds(clock: Option<&str>) -> f64 {
    let Some(clock) = clock else {
        return 0.0;
    };
    let trimmed = clock.trim();
    if let Some((m_str, s_str)) = trimmed.split_once(':') {
        let mins = parse_int_js(Some(m_str), 0) as f64;
        let secs = parse_float_js(Some(s_str), 0.0);
        mins * 60.0 + secs
    } else {
        parse_float_js(Some(trimmed), 0.0)
    }
}

fn compute_elapsed_seconds(period: u32, clock: Option<&str>) -> f64 {
    let remaining = parse_clock_remaining_seconds(clock);
    if period <= 4 {
        let period_len = 12.0 * 60.0;
        (period.saturating_sub(1) as f64) * period_len + (period_len - remaining).max(0.0)
    } else {
        let reg_total = 4.0 * 12.0 * 60.0;
        let ot_len = 5.0 * 60.0;
        reg_total + (period - 5) as f64 * ot_len + (ot_len - remaining).max(0.0)
    }
}

fn parse_team_stats(stats_list: &[RawTeamStatItem]) -> NbaTeamBoxStats {
    let by_name: HashMap<&str, &str> = stats_list
        .iter()
        .map(|s| (s.name.as_str(), s.display_value.as_deref().unwrap_or("")))
        .collect();
    let get = |key: &str| by_name.get(key).copied();
    NbaTeamBoxStats {
        fg: get("fieldGoalsMade-fieldGoalsAttempted")
            .unwrap_or("0-0")
            .to_owned(),
        fg_pct: parse_float_js(get("fieldGoalPct"), 0.0),
        three_pt: get("threePointFieldGoalsMade-threePointFieldGoalsAttempted")
            .unwrap_or("0-0")
            .to_owned(),
        three_pt_pct: parse_float_js(get("threePointFieldGoalPct"), 0.0),
        ft: get("freeThrowsMade-freeThrowsAttempted")
            .unwrap_or("0-0")
            .to_owned(),
        ft_pct: parse_float_js(get("freeThrowPct"), 0.0),
        rebounds: parse_int_js(get("totalRebounds"), 0),
        offensive_rebounds: parse_int_js(get("offensiveRebounds"), 0),
        defensive_rebounds: parse_int_js(get("defensiveRebounds"), 0),
        assists: parse_int_js(get("assists"), 0),
        steals: parse_int_js(get("steals"), 0),
        blocks: parse_int_js(get("blocks"), 0),
        turnovers: parse_int_js(get("totalTurnovers").or_else(|| get("turnovers")), 0),
        points_in_paint: parse_int_js(get("pointsInPaint"), 0),
        fast_break_points: parse_int_js(get("fastBreakPoints"), 0),
        turnover_points: parse_int_js(get("turnoverPoints"), 0),
        largest_lead: parse_int_js(get("largestLead"), 0),
        lead_changes: parse_int_js(get("leadChanges"), 0),
    }
}

fn parse_players(block: Option<&RawBoxscoreTeamPlayers>) -> Vec<NbaPlayerBoxLine> {
    let Some(stat_group) = block.and_then(|b| b.statistics.first()) else {
        return Vec::new();
    };

    let mut label_idx = HashMap::with_capacity(stat_group.labels.len());
    for (idx, label) in stat_group.labels.iter().enumerate() {
        label_idx.insert(label.to_ascii_uppercase(), idx);
    }

    let read = |stats: &[String], key: &str, fallback: &str| -> String {
        label_idx
            .get(key)
            .and_then(|idx| stats.get(*idx))
            .map(String::as_str)
            .unwrap_or(fallback)
            .to_owned()
    };

    stat_group
        .athletes
        .iter()
        .map(|entry| {
            let stats = &entry.stats;
            let did_not_play = entry.did_not_play || stats.is_empty();
            let dnp_reason = if did_not_play {
                entry
                    .reason
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
            } else {
                None
            };
            NbaPlayerBoxLine {
                player_id: entry.athlete.id.clone(),
                name: entry.athlete.display_name.clone(),
                short_name: entry
                    .athlete
                    .short_name
                    .clone()
                    .unwrap_or_else(|| entry.athlete.display_name.clone()),
                position: entry
                    .athlete
                    .position
                    .as_ref()
                    .and_then(|p| p.abbreviation.clone())
                    .unwrap_or_default(),
                starter: entry.starter,
                did_not_play,
                dnp_reason,
                minutes: read(stats, "MIN", "0"),
                points: parse_int_js(Some(&read(stats, "PTS", "")), 0),
                rebounds: parse_int_js(Some(&read(stats, "REB", "")), 0),
                assists: parse_int_js(Some(&read(stats, "AST", "")), 0),
                steals: parse_int_js(Some(&read(stats, "STL", "")), 0),
                blocks: parse_int_js(Some(&read(stats, "BLK", "")), 0),
                turnovers: parse_int_js(Some(&read(stats, "TO", "")), 0),
                fg: read(stats, "FG", "0-0"),
                three_pt: read(stats, "3PT", "0-0"),
                ft: read(stats, "FT", "0-0"),
                plus_minus: read(stats, "+/-", "0"),
            }
        })
        .collect()
}

pub fn parse_nba_game_summary(
    raw: &Value,
    fallback_event_id: &str,
    for_living_card: bool,
) -> Result<NbaGameSummary, BoxError> {
    let parsed = if for_living_card {
        let card: RawCardSummary = serde_json::from_value(raw.clone())?;
        RawRichSummary {
            header: card.header,
            game_info: card.game_info,
            boxscore: card.boxscore,
            plays: Vec::new(),
        }
    } else {
        serde_json::from_value(raw.clone())?
    };

    build_nba_game_summary(parsed, fallback_event_id, for_living_card)
}

pub fn parse_nba_game_summary_str(
    raw_json: &str,
    fallback_event_id: &str,
    for_living_card: bool,
) -> Result<NbaGameSummary, BoxError> {
    let parsed = if for_living_card {
        let card: RawCardSummary = serde_json::from_str(raw_json)?;
        RawRichSummary {
            header: card.header,
            game_info: card.game_info,
            boxscore: card.boxscore,
            plays: Vec::new(),
        }
    } else {
        serde_json::from_str(raw_json)?
    };

    build_nba_game_summary(parsed, fallback_event_id, for_living_card)
}

fn build_nba_game_summary(
    parsed: RawRichSummary,
    fallback_event_id: &str,
    _for_living_card: bool,
) -> Result<NbaGameSummary, BoxError> {
    let header = parsed
        .header
        .as_ref()
        .ok_or("ESPN NBA summary missing header competition data.")?;
    let comp = header
        .competitions
        .first()
        .ok_or("ESPN NBA summary missing header competition data.")?;
    if comp.competitors.len() < 2 {
        return Err("ESPN NBA summary missing home or away competitor.".into());
    }

    let home_comp = comp
        .competitors
        .iter()
        .find(|c| c.home_away == EspnHomeAway::Home)
        .ok_or("ESPN NBA summary missing home or away competitor.")?;
    let away_comp = comp
        .competitors
        .iter()
        .find(|c| c.home_away == EspnHomeAway::Away)
        .ok_or("ESPN NBA summary missing home or away competitor.")?;

    let mut team_stats_map: HashMap<&str, NbaTeamBoxStats> = HashMap::new();
    let mut team_players_map: HashMap<&str, Vec<NbaPlayerBoxLine>> = HashMap::new();
    if let Some(boxscore) = &parsed.boxscore {
        for t in &boxscore.teams {
            team_stats_map.insert(&t.team.id, parse_team_stats(&t.statistics));
        }
        for p in &boxscore.players {
            team_players_map.insert(&p.team.id, parse_players(Some(p)));
        }
    }

    let mut build_team = |c: &RawHeaderCompetitor, default_color: &str| -> NbaTeamSummary {
        let linescores = c
            .linescores
            .iter()
            .map(|ls| match ls.value {
                Some(v) if v.is_finite() => v.trunc() as i64,
                _ => parse_int_js(ls.display_value.as_deref(), 0),
            })
            .collect();
        let abbreviation = c.team.abbreviation.clone().unwrap_or_else(|| {
            c.team
                .display_name
                .chars()
                .take(3)
                .collect::<String>()
                .to_uppercase()
        });
        NbaTeamSummary {
            team_id: c.team.id.clone(),
            team_name: c.team.display_name.clone(),
            abbreviation,
            color_hex: normalize_color_hex(c.team.color.as_deref(), default_color),
            score: parse_int_js(c.score.as_deref(), 0),
            winner: c.winner == Some(true),
            linescores,
            stats: team_stats_map
                .remove(c.team.id.as_str())
                .unwrap_or_else(|| parse_team_stats(&[])),
            players: team_players_map
                .remove(c.team.id.as_str())
                .unwrap_or_default(),
        }
    };

    let home = build_team(home_comp, "#5865f2");
    let away = build_team(away_comp, "#f59e0b");

    let mut player_name_by_id: HashMap<&str, &str> = HashMap::new();
    for player in home.players.iter().chain(away.players.iter()) {
        player_name_by_id.insert(player.player_id.as_str(), player.name.as_str());
    }

    let mut shots = Vec::new();
    let mut lead_timeline = vec![NbaLeadPoint {
        elapsed_seconds: 0.0,
        period: 1,
        clock: "12:00".to_owned(),
        home_score: 0,
        away_score: 0,
        diff: 0,
    }];

    let mut max_period = comp
        .status
        .as_ref()
        .and_then(|s| s.period)
        .unwrap_or(4)
        .max(home.linescores.len() as u32)
        .max(away.linescores.len() as u32)
        .max(4);

    for play in &parsed.plays {
        let period = play.period.as_ref().map(|p| p.number).unwrap_or(1).max(1);
        if period > max_period {
            max_period = period;
        }

        let clock = play
            .clock
            .as_ref()
            .and_then(|c| c.display_value.as_deref())
            .unwrap_or("0:00");
        if let (Some(home_score_f), Some(away_score_f)) = (play.home_score, play.away_score) {
            let elapsed_seconds = compute_elapsed_seconds(period, Some(clock));
            let home_score = home_score_f as i64;
            let away_score = away_score_f as i64;
            let diff = home_score - away_score;
            let should_push = match lead_timeline.last() {
                None => true,
                Some(last) => last.diff != diff || elapsed_seconds - last.elapsed_seconds >= 20.0,
            };
            if should_push {
                lead_timeline.push(NbaLeadPoint {
                    elapsed_seconds,
                    period,
                    clock: clock.to_owned(),
                    home_score,
                    away_score,
                    diff,
                });
            }
        }

        if !play.shooting_play {
            continue;
        }

        let type_text = play
            .play_type
            .as_ref()
            .and_then(|t| t.text.as_deref())
            .unwrap_or("");
        let desc = play.text.as_deref().unwrap_or("");
        let is_free_throw = play.points_attempted == Some(1.0)
            || play.score_value == 1.0
            || FREE_THROW_RE.is_match(type_text)
            || FREE_THROW_RE.is_match(desc);
        if is_free_throw {
            continue;
        }

        let (Some(x), Some(y)) = (
            play.coordinate.as_ref().and_then(|c| c.x),
            play.coordinate.as_ref().and_then(|c| c.y),
        ) else {
            continue;
        };
        if !(0.0..=50.0).contains(&x) || !(-4.5..=43.0).contains(&y) {
            continue;
        }

        let Some(team_id) = play.team.as_ref().map(|t| t.id.as_str()) else {
            continue;
        };

        let dist = (x - ESPN_RIM_X).hypot(y - ESPN_RIM_Y);
        let is_three = if play.points_attempted == Some(3.0) {
            true
        } else if play.points_attempted == Some(2.0) {
            false
        } else {
            play.score_value == 3.0 || THREE_POINT_RE.is_match(desc) || dist >= 23.75
        };

        let player_id = play
            .participants
            .first()
            .and_then(|p| p.athlete.as_ref())
            .map(|a| a.id.clone());
        let player_name = player_id
            .as_deref()
            .and_then(|id| player_name_by_id.get(id).copied())
            .map(ToOwned::to_owned);

        shots.push(NbaShotEvent {
            team_id: team_id.to_owned(),
            player_id,
            player_name,
            period,
            clock: clock.to_owned(),
            x,
            y,
            made: play.scoring_play,
            points_attempted: if is_three { 3 } else { 2 },
            zone: classify_nba_shot_zone(x, y, is_three),
            description: desc.to_owned(),
        });
    }

    let final_elapsed = if max_period <= 4 {
        4.0 * 12.0 * 60.0
    } else {
        4.0 * 12.0 * 60.0 + (max_period - 4) as f64 * 5.0 * 60.0
    };
    if let Some(last_lead) = lead_timeline.last() {
        if last_lead.home_score != home.score || last_lead.away_score != away.score {
            lead_timeline.push(NbaLeadPoint {
                elapsed_seconds: final_elapsed,
                period: max_period,
                clock: "0:00".to_owned(),
                home_score: home.score,
                away_score: away.score,
                diff: home.score - away.score,
            });
        }
    }

    let officials = parsed
        .game_info
        .map(|gi| {
            gi.officials
                .into_iter()
                .filter_map(|o| {
                    let name = o
                        .display_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            o.full_name
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                        });
                    name.map(ToOwned::to_owned)
                })
                .collect()
        })
        .unwrap_or_default();

    let status_type = comp.status.as_ref().and_then(|s| s.status_type.as_ref());
    let status_state = status_type
        .and_then(|t| t.state)
        .unwrap_or(EspnStatusState::Pre);
    let completed = status_type.and_then(|t| t.completed) == Some(true)
        || status_state == EspnStatusState::Post;
    let scheduled_start_utc = comp
        .date
        .as_deref()
        .map(|d| normalize_iso_timestamp(Some(d)))
        .unwrap_or_else(|| Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));

    Ok(NbaGameSummary {
        event_id: comp
            .id
            .clone()
            .or_else(|| header.id.clone())
            .unwrap_or_else(|| fallback_event_id.to_owned()),
        scheduled_start_utc,
        status_name: status_type
            .and_then(|t| t.name.clone())
            .unwrap_or_else(|| "STATUS_SCHEDULED".to_owned()),
        status_state,
        short_detail: status_type
            .and_then(|t| t.short_detail.clone())
            .unwrap_or_default(),
        period: comp.status.as_ref().and_then(|s| s.period).unwrap_or(0),
        display_clock: comp
            .status
            .as_ref()
            .and_then(|s| s.display_clock.clone())
            .unwrap_or_else(|| "0:00".to_owned()),
        completed,
        home,
        away,
        officials,
        shots,
        lead_timeline,
        total_periods: max_period,
    })
}

pub async fn fetch_nba_game_summary(
    event_id: &str,
    http: &dyn HttpClient,
    for_living_card: bool,
) -> Result<NbaGameSummary, BoxError> {
    let url = format!("{ESPN_NBA_SUMMARY_URL}{}", encode_uri_component(event_id));
    if std::ptr::addr_eq(http, default_http_client() as &dyn HttpClient) {
        let raw_text = http
            .fetch_text(
                &url,
                FetchOptions::default().with_header("Accept", "application/json"),
            )
            .await?;
        parse_nba_game_summary_str(&raw_text, event_id, for_living_card)
    } else {
        let raw = http.fetch_json(&url, FetchOptions::default()).await?;
        parse_nba_game_summary(&raw, event_id, for_living_card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parse_nba_game_summary_str_matches_value_parser() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/espn-nba-lakers-pelicans-20261215.json");
        let raw_json = std::fs::read_to_string(path).expect("NBA fixture readable");
        let raw_value: Value = serde_json::from_str(&raw_json).expect("NBA fixture valid JSON");

        for for_living_card in [false, true] {
            let from_value = parse_nba_game_summary(&raw_value, "401910114", for_living_card)
                .expect("value parse succeeds");
            let from_str = parse_nba_game_summary_str(&raw_json, "401910114", for_living_card)
                .expect("str parse succeeds");
            assert_eq!(
                from_str, from_value,
                "mismatch for for_living_card={for_living_card}"
            );
        }
    }
}
