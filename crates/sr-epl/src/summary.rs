//! Rich ESPN EPL match summary parser matching `src/providers/espn/eplSummary.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sr_core::domain::BoxError;

use sr_core::http::{fetch_text, FetchOptions};

use crate::provider::{encode_uri_component, JsonFetcher};
use crate::schemas::{
    deserialize_optional_string_value, js_parse_float, js_round, round_to_decimals, EspnHomeAway,
    StringOrNumber,
};

const ESPN_SOCCER_BASE_URL: &str = "https://site.api.espn.com/apis/site/v2/sports/soccer";
const EPOCH_ISO: &str = "1970-01-01T00:00:00.000Z";

static STOPPAGE_CLOCK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+)'\s*\+\s*(\d+)'?").expect("valid regex"));
static BASE_CLOCK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+)'?").expect("valid regex"));
static HEX6_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9a-fA-F]{6}$").expect("valid regex"));
static PENALTY_TYPE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)penalty").expect("valid regex"));
static PENALTY_TEXT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\(pen\)").expect("valid regex"));
static OWN_GOAL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)own\s+goal").expect("valid regex"));

fn competition_name_for_slug(slug: &str) -> Option<&'static str> {
    match slug {
        "eng.1" => Some("English Premier League"),
        "uefa.champions" => Some("UEFA Champions League"),
        "eng.fa" => Some("FA Cup"),
        "eng.league_cup" => Some("Carabao Cup"),
        _ => None,
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStat {
    name: String,
    value: Option<f64>,
    display_value: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawLogo {
    href: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTeamRef {
    #[serde(default, deserialize_with = "deserialize_optional_string_value")]
    id: Option<String>,
    display_name: Option<String>,
    name: Option<String>,
    abbreviation: Option<String>,
    color: Option<String>,
    logos: Option<Vec<RawLogo>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderLeague {
    name: Option<String>,
    #[allow(dead_code)]
    abbreviation: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCompStatusType {
    name: String,
    state: Option<String>,
    completed: Option<bool>,
    detail: Option<String>,
    short_detail: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCompStatus {
    period: Option<f64>,
    display_clock: Option<String>,
    #[serde(rename = "type")]
    status_type: Option<RawCompStatusType>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLinescore {
    display_value: Option<String>,
    value: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderCompetitor {
    #[serde(default, deserialize_with = "deserialize_optional_string_value")]
    id: Option<String>,
    home_away: EspnHomeAway,
    score: Option<StringOrNumber>,
    winner: Option<bool>,
    linescores: Option<Vec<RawLinescore>>,
    team: Option<RawTeamRef>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderCompetition {
    date: Option<String>,
    status: Option<RawCompStatus>,
    #[serde(default)]
    competitors: Vec<RawHeaderCompetitor>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeader {
    league: Option<RawHeaderLeague>,
    #[serde(default)]
    competitions: Vec<RawHeaderCompetition>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBoxTeam {
    team: Option<RawTeamRef>,
    home_away: Option<EspnHomeAway>,
    #[serde(default)]
    statistics: Vec<RawStat>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBoxscore {
    #[serde(default)]
    teams: Vec<RawBoxTeam>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRosterPosition {
    abbreviation: Option<String>,
    display_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAthleteRef {
    display_name: Option<String>,
    short_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRosterEntry {
    starter: Option<bool>,
    subbed_in: Option<bool>,
    subbed_out: Option<bool>,
    jersey: Option<String>,
    position: Option<RawRosterPosition>,
    athlete: Option<RawAthleteRef>,
    stats: Option<Vec<RawStat>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRoster {
    home_away: Option<EspnHomeAway>,
    team: Option<RawTeamRef>,
    formation: Option<String>,
    #[serde(default)]
    roster: Vec<RawRosterEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawVenue {
    full_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOfficial {
    display_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawGameInfo {
    venue: Option<RawVenue>,
    attendance: Option<f64>,
    officials: Option<Vec<RawOfficial>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawClock {
    value: Option<f64>,
    display_value: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawPeriod {
    number: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawEventType {
    text: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEventTeam {
    #[serde(default, deserialize_with = "deserialize_optional_string_value")]
    id: Option<String>,
    display_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawParticipant {
    #[allow(dead_code)]
    #[serde(rename = "type")]
    kind: Option<String>,
    athlete: Option<RawAthleteRef>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawKeyEvent {
    clock: Option<RawClock>,
    period: Option<RawPeriod>,
    #[serde(rename = "type")]
    event_type: Option<RawEventType>,
    team: Option<RawEventTeam>,
    scoring_play: Option<bool>,
    own_goal: Option<bool>,
    text: Option<String>,
    participants: Option<Vec<RawParticipant>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCommentaryPlay {
    #[serde(default, deserialize_with = "deserialize_optional_string_value")]
    id: Option<String>,
    #[serde(rename = "type")]
    event_type: Option<RawEventType>,
    clock: Option<RawClock>,
    #[allow(dead_code)]
    period: Option<RawPeriod>,
    team: Option<RawEventTeam>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCommentaryItem {
    #[allow(dead_code)]
    sequence: Option<f64>,
    time: Option<RawClock>,
    #[allow(dead_code)]
    text: Option<String>,
    play: Option<RawCommentaryPlay>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEplCardSummary {
    header: Option<RawHeader>,
    boxscore: Option<RawBoxscore>,
    #[serde(default)]
    rosters: Vec<RawRoster>,
    game_info: Option<RawGameInfo>,
    #[serde(default)]
    key_events: Vec<RawKeyEvent>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEplFullSummary {
    header: Option<RawHeader>,
    boxscore: Option<RawBoxscore>,
    #[serde(default)]
    rosters: Vec<RawRoster>,
    game_info: Option<RawGameInfo>,
    #[serde(default)]
    key_events: Vec<RawKeyEvent>,
    #[serde(default)]
    commentary: Vec<RawCommentaryItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EplTeamStats {
    pub possession_pct: f64,
    pub total_shots: i64,
    pub shots_on_target: i64,
    pub blocked_shots: i64,
    pub won_corners: i64,
    pub saves: i64,
    pub total_passes: i64,
    pub accurate_passes: i64,
    pub pass_pct: i64,
    pub total_crosses: i64,
    pub accurate_crosses: i64,
    pub cross_pct: i64,
    pub total_long_balls: i64,
    pub accurate_long_balls: i64,
    pub longball_pct: i64,
    pub total_tackles: i64,
    pub effective_tackles: i64,
    pub tackle_pct: i64,
    pub interceptions: i64,
    pub clearances: i64,
    pub fouls_committed: i64,
    pub yellow_cards: i64,
    pub red_cards: i64,
    pub offsides: i64,
    pub xg: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EplRosterPlayer {
    pub name: String,
    pub jersey: String,
    pub position: String,
    pub starter: bool,
    pub subbed_in: bool,
    pub subbed_out: bool,
    pub goals: i64,
    pub assists: i64,
    pub yellow_cards: i64,
    pub red_cards: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EplTeamSummary {
    pub team_id: String,
    pub team_name: String,
    pub abbreviation: String,
    pub color: String,
    pub logo_url: Option<String>,
    pub score: i64,
    pub half_time_score: Option<i64>,
    pub winner: bool,
    pub formation: Option<String>,
    pub stats: EplTeamStats,
    pub starters: Vec<EplRosterPlayer>,
    pub bench: Vec<EplRosterPlayer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EplEventKind {
    Goal,
    YellowCard,
    RedCard,
    Substitution,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EplKeyEvent {
    pub minute: i64,
    pub clock_display: String,
    pub period: i64,
    #[serde(rename = "type")]
    pub event_type: String,
    pub kind: EplEventKind,
    pub is_penalty: bool,
    pub is_own_goal: bool,
    pub scoring_play: bool,
    pub team_id: Option<String>,
    pub team_name: Option<String>,
    pub player_name: Option<String>,
    pub assist_name: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EplMomentumPoint {
    pub minute: i64,
    pub value: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EplMatchSummary {
    pub event_id: String,
    pub competition_slug: String,
    pub competition_name: String,
    pub scheduled_start_utc: String,
    pub completed: bool,
    pub status_name: String,
    pub status_detail: String,
    pub period: i64,
    pub display_clock: String,
    pub venue: Option<String>,
    pub attendance: Option<i64>,
    pub referee: Option<String>,
    pub home: EplTeamSummary,
    pub away: EplTeamSummary,
    pub key_events: Vec<EplKeyEvent>,
    pub momentum: Vec<EplMomentumPoint>,
}

fn parse_optional_display_number(raw: Option<&str>, fallback: f64) -> f64 {
    raw.and_then(js_parse_float).unwrap_or(fallback)
}

fn compute_pct(part: f64, total: f64, raw_pct: Option<f64>) -> i64 {
    if total > 0.0 {
        return js_round((part / total) * 100.0) as i64;
    }
    if let Some(pct) = raw_pct.filter(|v| v.is_finite()) {
        return if pct <= 1.0 {
            js_round(pct * 100.0) as i64
        } else {
            js_round(pct) as i64
        };
    }
    0
}

pub fn parse_soccer_clock_minute(clock_display: Option<&str>, clock_seconds: Option<f64>) -> i64 {
    if let Some(display) = clock_display {
        if let Some(caps) = STOPPAGE_CLOCK_RE.captures(display) {
            if let (Some(base), Some(stop)) = (caps.get(1), caps.get(2)) {
                if let (Ok(b), Ok(s)) = (base.as_str().parse::<i64>(), stop.as_str().parse::<i64>())
                {
                    return b + s;
                }
            }
        }
        if let Some(caps) = BASE_CLOCK_RE.captures(display) {
            if let Some(base) = caps.get(1) {
                if let Ok(b) = base.as_str().parse::<i64>() {
                    return b;
                }
            }
        }
    }
    if let Some(secs) = clock_seconds.filter(|v| v.is_finite() && *v > 0.0) {
        return 1.max(js_round(secs / 60.0) as i64);
    }
    0
}

fn extract_team_stats(stats_list: &[RawStat]) -> EplTeamStats {
    let mut map: HashMap<&str, f64> = HashMap::with_capacity(stats_list.len());
    for s in stats_list {
        let num = match s.value {
            Some(v) if v.is_finite() => v,
            _ => parse_optional_display_number(s.display_value.as_deref(), f64::NAN),
        };
        if num.is_finite() {
            map.insert(s.name.as_str(), num);
        }
    }

    let get_f = |key: &str, fallback: f64| map.get(key).copied().unwrap_or(fallback);
    let get_i = |key: &str| get_f(key, 0.0) as i64;

    let total_passes = get_f("totalPasses", 0.0);
    let accurate_passes = get_f("accuratePasses", 0.0);
    let total_crosses = get_f("totalCrosses", 0.0);
    let accurate_crosses = get_f("accurateCrosses", 0.0);
    let total_long_balls = get_f("totalLongBalls", 0.0);
    let accurate_long_balls = get_f("accurateLongBalls", 0.0);
    let total_tackles = get_f("totalTackles", 0.0);
    let effective_tackles = get_f("effectiveTackles", 0.0);
    let xg_raw = map.get("expectedGoals").or_else(|| map.get("xg")).copied();

    EplTeamStats {
        possession_pct: round_to_decimals(get_f("possessionPct", 50.0), 1),
        total_shots: get_i("totalShots"),
        shots_on_target: get_i("shotsOnTarget"),
        blocked_shots: get_i("blockedShots"),
        won_corners: get_i("wonCorners"),
        saves: get_i("saves"),
        total_passes: total_passes as i64,
        accurate_passes: accurate_passes as i64,
        pass_pct: compute_pct(accurate_passes, total_passes, map.get("passPct").copied()),
        total_crosses: total_crosses as i64,
        accurate_crosses: accurate_crosses as i64,
        cross_pct: compute_pct(
            accurate_crosses,
            total_crosses,
            map.get("crossPct").copied(),
        ),
        total_long_balls: total_long_balls as i64,
        accurate_long_balls: accurate_long_balls as i64,
        longball_pct: compute_pct(
            accurate_long_balls,
            total_long_balls,
            map.get("longballPct").copied(),
        ),
        total_tackles: total_tackles as i64,
        effective_tackles: effective_tackles as i64,
        tackle_pct: compute_pct(
            effective_tackles,
            total_tackles,
            map.get("tacklePct").copied(),
        ),
        interceptions: get_i("interceptions"),
        clearances: map
            .get("effectiveClearance")
            .or_else(|| map.get("totalClearance"))
            .copied()
            .unwrap_or(0.0) as i64,
        fouls_committed: get_i("foulsCommitted"),
        yellow_cards: get_i("yellowCards"),
        red_cards: get_i("redCards"),
        offsides: get_i("offsides"),
        xg: xg_raw
            .filter(|v| v.is_finite())
            .map(|v| round_to_decimals(v, 2)),
    }
}

fn extract_roster_players(rows: &[RawRosterEntry]) -> (Vec<EplRosterPlayer>, Vec<EplRosterPlayer>) {
    let mut starters = Vec::new();
    let mut bench = Vec::new();

    for row in rows {
        let name = row.athlete.as_ref().and_then(|a| {
            a.display_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    a.short_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
        });
        let Some(name) = name else {
            continue;
        };

        let mut goals = 0i64;
        let mut assists = 0i64;
        let mut yellow_cards = 0i64;
        let mut red_cards = 0i64;

        for s in row.stats.as_deref().unwrap_or(&[]) {
            let val = s
                .value
                .unwrap_or_else(|| parse_optional_display_number(s.display_value.as_deref(), 0.0))
                as i64;
            match s.name.as_str() {
                "totalGoals" => goals = val,
                "goalAssists" => assists = val,
                "yellowCards" => yellow_cards = val,
                "redCards" => red_cards = val,
                _ => {}
            }
        }

        let player = EplRosterPlayer {
            name: name.to_owned(),
            jersey: row.jersey.clone().unwrap_or_default(),
            position: row
                .position
                .as_ref()
                .and_then(|p| p.abbreviation.as_deref().or(p.display_name.as_deref()))
                .unwrap_or_default()
                .to_owned(),
            starter: row.starter.unwrap_or(false),
            subbed_in: row.subbed_in.unwrap_or(false),
            subbed_out: row.subbed_out.unwrap_or(false),
            goals,
            assists,
            yellow_cards,
            red_cards,
        };
        if player.starter {
            starters.push(player);
        } else {
            bench.push(player);
        }
    }

    (starters, bench)
}

fn classify_event_kind(type_text: &str, scoring_play: bool) -> EplEventKind {
    let lower = type_text.to_lowercase();
    if scoring_play || lower.contains("goal") || lower.contains("penalty - scored") {
        return EplEventKind::Goal;
    }
    if lower.contains("red card") {
        return EplEventKind::RedCard;
    }
    if lower.contains("yellow card") {
        return EplEventKind::YellowCard;
    }
    if lower.contains("substitution") {
        return EplEventKind::Substitution;
    }
    EplEventKind::Other
}

fn play_momentum_weight(type_text: &str) -> f64 {
    let lower = type_text.to_lowercase();
    if lower.contains("goal") || lower.contains("penalty - scored") {
        36.0
    } else if lower.contains("woodwork") {
        20.0
    } else if lower.contains("shot on target") || lower.contains("penalty") {
        18.0
    } else if lower.contains("shot blocked") || lower.contains("shot off target") {
        10.0
    } else if lower.contains("corner") {
        8.0
    } else if lower.contains("foul") || lower.contains("yellow card") {
        -5.0
    } else if lower.contains("red card") {
        -18.0
    } else {
        0.0
    }
}

fn build_momentum_timeline(
    commentary: &[RawCommentaryItem],
    key_events: &[EplKeyEvent],
    home_team_id: &str,
    away_team_id: &str,
    home_name: &str,
    away_name: &str,
) -> Vec<EplMomentumPoint> {
    const BIN_COUNT: usize = 46; // 0', 2', ..., 90'
    let mut raw_bins = vec![0.0_f64; BIN_COUNT];
    let mut seen_play_ids: HashSet<&str> = HashSet::new();

    let home_lower = home_name.to_lowercase();
    let away_lower = away_name.to_lowercase();
    let resolve_side = |team_id: Option<&str>, team_name: Option<&str>| -> f64 {
        if let Some(tid) = team_id {
            if tid == home_team_id {
                return 1.0;
            }
            if tid == away_team_id {
                return -1.0;
            }
        }
        let lower_name = team_name.unwrap_or_default().to_lowercase();
        if !lower_name.is_empty()
            && (home_lower.contains(&lower_name) || lower_name.contains(&home_lower))
        {
            return 1.0;
        }
        if !lower_name.is_empty()
            && (away_lower.contains(&lower_name) || lower_name.contains(&away_lower))
        {
            return -1.0;
        }
        0.0
    };

    let mut had_commentary_plays = false;
    for item in commentary {
        let Some(ref play) = item.play else {
            continue;
        };
        if let Some(ref play_id) = play.id {
            if !seen_play_ids.insert(play_id.as_str()) {
                continue;
            }
        }

        let type_text = play
            .event_type
            .as_ref()
            .and_then(|t| t.text.as_deref().or(t.kind.as_deref()))
            .unwrap_or_default();
        let weight = play_momentum_weight(type_text);
        if weight == 0.0 {
            continue;
        }

        let side = resolve_side(
            play.team.as_ref().and_then(|t| t.id.as_deref()),
            play.team.as_ref().and_then(|t| t.display_name.as_deref()),
        );
        if side == 0.0 {
            continue;
        }

        had_commentary_plays = true;
        let clock_display = play
            .clock
            .as_ref()
            .and_then(|c| c.display_value.as_deref())
            .or_else(|| item.time.as_ref().and_then(|c| c.display_value.as_deref()));
        let clock_seconds = play
            .clock
            .as_ref()
            .and_then(|c| c.value)
            .or_else(|| item.time.as_ref().and_then(|c| c.value));
        let minute = parse_soccer_clock_minute(clock_display, clock_seconds);
        let bin_idx =
            (js_round(minute as f64 / 2.0) as isize).clamp(0, (BIN_COUNT - 1) as isize) as usize;
        raw_bins[bin_idx] += side * weight;
    }

    if !had_commentary_plays {
        for ev in key_events {
            let side = resolve_side(ev.team_id.as_deref(), ev.team_name.as_deref());
            if side == 0.0 {
                continue;
            }
            let weight = match ev.kind {
                EplEventKind::Goal => 35.0,
                EplEventKind::YellowCard => -6.0,
                EplEventKind::RedCard => -20.0,
                _ => 0.0,
            };
            if weight == 0.0 {
                continue;
            }
            let bin_idx = (js_round(ev.minute as f64 / 2.0) as isize)
                .clamp(0, (BIN_COUNT - 1) as isize) as usize;
            raw_bins[bin_idx] += side * weight;
        }
    }

    let mut points = Vec::with_capacity(BIN_COUNT);
    for i in 0..BIN_COUNT {
        let prev = if i > 0 { raw_bins[i - 1] } else { 0.0 };
        let curr = raw_bins[i];
        let next = if i + 1 < BIN_COUNT {
            raw_bins[i + 1]
        } else {
            0.0
        };
        let smoothed = prev * 0.25 + curr * 0.65 + next * 0.25;
        let clamped = (js_round(smoothed * 2.1) as i64).clamp(-100, 100);
        points.push(EplMomentumPoint {
            minute: (i * 2) as i64,
            value: clamped,
        });
    }
    points
}

fn build_epl_match_summary(
    parsed: RawEplFullSummary,
    event_id: &str,
    competition_slug: &str,
    for_living_card: bool,
) -> EplMatchSummary {
    let comp = parsed.header.as_ref().and_then(|h| h.competitions.first());
    let competitors = comp.map_or(&[][..], |c| c.competitors.as_slice());
    let home_comp = competitors
        .iter()
        .find(|c| c.home_away == EspnHomeAway::Home)
        .or_else(|| competitors.first());
    let away_comp = competitors
        .iter()
        .find(|c| c.home_away == EspnHomeAway::Away)
        .or_else(|| competitors.get(1));

    let box_teams = parsed
        .boxscore
        .as_ref()
        .map_or(&[][..], |b| b.teams.as_slice());

    let match_box_team = |comp_side: Option<&RawHeaderCompetitor>, side: EspnHomeAway| {
        let comp_id = comp_side.and_then(|c| c.id.as_deref());
        box_teams
            .iter()
            .find(|bt| {
                bt.home_away == Some(side)
                    || (comp_id.is_some()
                        && bt.team.as_ref().and_then(|t| t.id.as_deref()) == comp_id)
            })
            .or_else(|| match side {
                EspnHomeAway::Home => box_teams.first(),
                EspnHomeAway::Away => box_teams.get(1),
            })
    };

    let match_roster = |comp_side: Option<&RawHeaderCompetitor>, side: EspnHomeAway| {
        let comp_id = comp_side.and_then(|c| c.id.as_deref());
        parsed
            .rosters
            .iter()
            .find(|r| {
                r.home_away == Some(side)
                    || (comp_id.is_some()
                        && r.team.as_ref().and_then(|t| t.id.as_deref()) == comp_id)
            })
            .or_else(|| match side {
                EspnHomeAway::Home => parsed.rosters.first(),
                EspnHomeAway::Away => parsed.rosters.get(1),
            })
    };

    let build_team_summary = |comp_side: Option<&RawHeaderCompetitor>,
                              side: EspnHomeAway,
                              fallback_color: &str|
     -> EplTeamSummary {
        let box_team = match_box_team(comp_side, side);
        let roster = match_roster(comp_side, side);
        let team_ref = comp_side
            .and_then(|c| c.team.as_ref())
            .or_else(|| box_team.and_then(|b| b.team.as_ref()))
            .or_else(|| roster.and_then(|r| r.team.as_ref()));

        let side_label = match side {
            EspnHomeAway::Home => "home",
            EspnHomeAway::Away => "away",
        };
        let team_id = comp_side
            .and_then(|c| c.id.as_deref())
            .or_else(|| team_ref.and_then(|t| t.id.as_deref()))
            .unwrap_or(side_label)
            .to_owned();
        let team_name = team_ref
            .and_then(|t| t.display_name.as_deref().or(t.name.as_deref()))
            .unwrap_or(match side {
                EspnHomeAway::Home => "Home",
                EspnHomeAway::Away => "Away",
            })
            .to_owned();
        let abbreviation = team_ref
            .and_then(|t| t.abbreviation.clone())
            .unwrap_or_else(|| team_name.chars().take(3).collect::<String>().to_uppercase());
        let raw_color = team_ref
            .and_then(|t| t.color.as_deref())
            .map(|c| c.trim_start_matches('#').trim());
        let color = match raw_color {
            Some(c) if HEX6_RE.is_match(c) => format!("#{c}"),
            _ => fallback_color.to_owned(),
        };
        let logo_url = team_ref
            .and_then(|t| t.logos.as_deref())
            .and_then(|logos| logos.first())
            .map(|logo| logo.href.clone());
        let score = comp_side
            .and_then(|c| c.score.as_ref())
            .map_or(0, |s| s.parse_f64(0.0) as i64);
        let half_time_score = comp_side
            .and_then(|c| c.linescores.as_deref())
            .and_then(|ls| ls.first())
            .map(|ht| {
                ht.value.unwrap_or_else(|| {
                    parse_optional_display_number(ht.display_value.as_deref(), 0.0)
                }) as i64
            });
        let (starters, bench) = if for_living_card {
            (Vec::new(), Vec::new())
        } else {
            extract_roster_players(roster.map_or(&[][..], |r| r.roster.as_slice()))
        };
        let formation = roster
            .and_then(|r| r.formation.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        EplTeamSummary {
            team_id,
            team_name,
            abbreviation,
            color,
            logo_url,
            score,
            half_time_score,
            winner: comp_side.and_then(|c| c.winner).unwrap_or(false),
            formation,
            stats: extract_team_stats(box_team.map_or(&[][..], |b| b.statistics.as_slice())),
            starters,
            bench,
        }
    };

    let home = build_team_summary(home_comp, EspnHomeAway::Home, "#e20520");
    let away = build_team_summary(away_comp, EspnHomeAway::Away, "#38bdf8");

    let status_type = comp
        .and_then(|c| c.status.as_ref())
        .and_then(|s| s.status_type.as_ref());
    let status_name = status_type
        .map_or("STATUS_SCHEDULED", |t| t.name.as_str())
        .to_owned();
    let status_detail = status_type
        .and_then(|t| t.short_detail.as_deref().or(t.detail.as_deref()))
        .unwrap_or_default()
        .to_owned();
    let status_upper = status_name.to_uppercase();
    let completed = status_type.and_then(|t| t.completed).unwrap_or(false)
        || status_type.and_then(|t| t.state.as_deref()) == Some("post")
        || status_upper == "STATUS_FINAL"
        || status_upper == "STATUS_FULL_TIME";

    let key_events: Vec<EplKeyEvent> = parsed
        .key_events
        .iter()
        .map(|ev| {
            let type_text = ev
                .event_type
                .as_ref()
                .and_then(|t| t.text.as_deref())
                .unwrap_or_default();
            let scoring_play = ev.scoring_play.unwrap_or(false);
            let raw_clock = ev
                .clock
                .as_ref()
                .and_then(|c| c.display_value.as_deref())
                .map(str::trim)
                .unwrap_or_default();
            let minute =
                parse_soccer_clock_minute(Some(raw_clock), ev.clock.as_ref().and_then(|c| c.value));
            let kind = classify_event_kind(type_text, scoring_play);
            let player_name = ev
                .participants
                .as_deref()
                .and_then(|ps| ps.first())
                .and_then(|p| p.athlete.as_ref())
                .and_then(|a| a.display_name.as_deref())
                .map(str::trim)
                .map(ToOwned::to_owned);
            let assist_name = ev
                .participants
                .as_deref()
                .and_then(|ps| ps.get(1))
                .and_then(|p| p.athlete.as_ref())
                .and_then(|a| a.display_name.as_deref())
                .map(str::trim)
                .map(ToOwned::to_owned);
            let text = ev
                .text
                .as_deref()
                .map(str::trim)
                .unwrap_or(type_text)
                .to_owned();
            let clock_display = if !raw_clock.is_empty() {
                raw_clock.to_owned()
            } else if minute > 0 {
                format!("{minute}'")
            } else {
                String::new()
            };

            EplKeyEvent {
                minute,
                clock_display,
                period: ev.period.as_ref().and_then(|p| p.number).unwrap_or(1.0) as i64,
                event_type: type_text.to_owned(),
                kind,
                is_penalty: PENALTY_TYPE_RE.is_match(type_text) || PENALTY_TEXT_RE.is_match(&text),
                is_own_goal: ev.own_goal.unwrap_or(false) || OWN_GOAL_RE.is_match(type_text),
                scoring_play,
                team_id: ev.team.as_ref().and_then(|t| t.id.clone()),
                team_name: ev
                    .team
                    .as_ref()
                    .and_then(|t| t.display_name.as_deref())
                    .map(str::trim)
                    .map(ToOwned::to_owned),
                player_name,
                assist_name,
                text,
            }
        })
        .collect();

    let momentum = if for_living_card {
        Vec::new()
    } else {
        build_momentum_timeline(
            &parsed.commentary,
            &key_events,
            &home.team_id,
            &away.team_id,
            &home.team_name,
            &away.team_name,
        )
    };

    let competition_name = competition_name_for_slug(competition_slug)
        .or_else(|| {
            parsed
                .header
                .as_ref()
                .and_then(|h| h.league.as_ref())
                .and_then(|l| l.name.as_deref())
        })
        .unwrap_or("English Premier League")
        .to_owned();

    EplMatchSummary {
        event_id: event_id.to_owned(),
        competition_slug: competition_slug.to_owned(),
        competition_name,
        scheduled_start_utc: comp
            .and_then(|c| c.date.clone())
            .unwrap_or_else(|| EPOCH_ISO.to_owned()),
        completed,
        status_name,
        status_detail,
        period: comp
            .and_then(|c| c.status.as_ref())
            .and_then(|s| s.period)
            .unwrap_or(1.0) as i64,
        display_clock: comp
            .and_then(|c| c.status.as_ref())
            .and_then(|s| s.display_clock.clone())
            .unwrap_or_default(),
        venue: parsed
            .game_info
            .as_ref()
            .and_then(|g| g.venue.as_ref())
            .and_then(|v| v.full_name.as_deref())
            .map(str::trim)
            .map(ToOwned::to_owned),
        attendance: parsed
            .game_info
            .as_ref()
            .and_then(|g| g.attendance)
            .map(|a| a as i64),
        referee: parsed
            .game_info
            .as_ref()
            .and_then(|g| g.officials.as_deref())
            .and_then(|o| o.first())
            .and_then(|o| o.display_name.as_deref())
            .map(str::trim)
            .map(ToOwned::to_owned),
        home,
        away,
        key_events,
        momentum,
    }
}

pub fn parse_epl_match_summary(
    raw: Value,
    event_id: &str,
    competition_slug: &str,
    for_living_card: bool,
) -> Result<EplMatchSummary, BoxError> {
    if for_living_card {
        let card: RawEplCardSummary = serde_json::from_value(raw)?;
        let full = RawEplFullSummary {
            header: card.header,
            boxscore: card.boxscore,
            rosters: card.rosters,
            game_info: card.game_info,
            key_events: card.key_events,
            commentary: Vec::new(),
        };
        Ok(build_epl_match_summary(
            full,
            event_id,
            competition_slug,
            true,
        ))
    } else {
        let full: RawEplFullSummary = serde_json::from_value(raw)?;
        Ok(build_epl_match_summary(
            full,
            event_id,
            competition_slug,
            false,
        ))
    }
}

pub fn parse_epl_match_summary_str(
    raw_json: &str,
    event_id: &str,
    competition_slug: &str,
    for_living_card: bool,
) -> Result<EplMatchSummary, BoxError> {
    if for_living_card {
        let card: RawEplCardSummary = serde_json::from_str(raw_json)?;
        let full = RawEplFullSummary {
            header: card.header,
            boxscore: card.boxscore,
            rosters: card.rosters,
            game_info: card.game_info,
            key_events: card.key_events,
            commentary: Vec::new(),
        };
        Ok(build_epl_match_summary(
            full,
            event_id,
            competition_slug,
            true,
        ))
    } else {
        let full: RawEplFullSummary = serde_json::from_str(raw_json)?;
        Ok(build_epl_match_summary(
            full,
            event_id,
            competition_slug,
            false,
        ))
    }
}

pub async fn fetch_epl_match_summary(
    event_id: &str,
    competition_slug: Option<&str>,
    fetcher: Option<JsonFetcher>,
    for_living_card: bool,
) -> Result<EplMatchSummary, BoxError> {
    let slug = competition_slug
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("eng.1");
    let url = format!(
        "{ESPN_SOCCER_BASE_URL}/{}/summary?event={}",
        encode_uri_component(slug),
        encode_uri_component(event_id)
    );
    if let Some(f) = fetcher {
        let raw = f(url).await?;
        parse_epl_match_summary(raw, event_id, slug, for_living_card)
    } else {
        let raw_text = fetch_text(
            &url,
            FetchOptions::default().with_header("Accept", "application/json"),
        )
        .await
        .map_err(|err| Box::new(err) as BoxError)?;
        parse_epl_match_summary_str(&raw_text, event_id, slug, for_living_card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parse_epl_match_summary_str_matches_value_parser() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/espn-epl-arsenal-bournemouth-20261213.json");
        let raw_json = std::fs::read_to_string(path).expect("EPL fixture readable");
        let raw_value: Value = serde_json::from_str(&raw_json).expect("EPL fixture valid JSON");

        for for_living_card in [false, true] {
            let from_value =
                parse_epl_match_summary(raw_value.clone(), "401878746", "eng.1", for_living_card)
                    .expect("value parse succeeds");
            let from_str =
                parse_epl_match_summary_str(&raw_json, "401878746", "eng.1", for_living_card)
                    .expect("str parse succeeds");
            assert_eq!(
                from_str, from_value,
                "mismatch for for_living_card={for_living_card}"
            );
        }
    }
}
