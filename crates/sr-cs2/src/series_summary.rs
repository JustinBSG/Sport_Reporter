//! Dust2.us match HTML parser and CS2 series summary models
//! matching `src/providers/cs2/cs2SeriesSummary.ts`.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use sr_core::domain::BoxError;
use sr_core::http::{default_http_client, FetchOptions, HttpClient};
use sr_core::xml::{decode_html_entities, format_iso_ms};

use crate::team_mapper::{canonicalize_cs2_team_id, get_cs2_team_code, normalize_alnum_key};

pub const DUST2_USER_AGENT: &str =
    "SportReporterBot/2.4 (+https://github.com/JustinBSG/Sport_Reporter)";

const EPOCH_ISO: &str = "1970-01-01T00:00:00.000Z";

static HEADER_TEAM_NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="team-name-container[^"]*">([^<]+)<"#).expect("regex"));
static HEADER_TEAM_LOGO_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)class="team-logo-container".*?<img[^>]+src="([^"]+)""#).expect("regex")
});
static HEADER_EVENT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"class="matchpage-header-event-name[^"]*">([^<]+)<"#).expect("regex")
});
static HEADER_DATE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"data-date="(\d{10,13})""#).expect("regex"));
static HEADER_SCORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"class="match-page-header-time">(\d+)\s*[-–:]\s*(\d+)<"#).expect("regex")
});
static MAP_NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="map-container-map-name">([^<]+)<"#).expect("regex"));
static MAP_TYPE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="map-container-type">([^<]+)<"#).expect("regex"));
static MAP_ACTOR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)class="map-container-team-logo-container">.*?<img[^>]+alt="([^"]+)""#)
        .expect("regex")
});
static MAP_SCORE_LEFT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="map-container-score-left">(\d+)<"#).expect("regex"));
static MAP_SCORE_RIGHT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="map-container-score-right">(\d+)<"#).expect("regex"));
static TR_MATCH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<tr.*?</tr>").expect("regex"));
static IGN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<b>([^<]+)</b>").expect("regex"));
static KD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"class="match-stat-kd">\s*(\d+)\s*[-–]\s*(\d+)\s*<"#).expect("regex")
});
static DIFF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)class="match-stat-kd-ratio">.*?([+-]?\d+)\s*<"#).expect("regex")
});
static ADR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="match-stat-adr">\s*([\d.]+)\s*<"#).expect("regex"));
static KAST_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="match-stat-kast">\s*([\d.]+)%?\s*<"#).expect("regex"));
static RATING_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="match-stat-rating">\s*([\d.]+)\s*<"#).expect("regex"));
static IMG_ALT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"<img[^>]+alt="([^"]+)""#).expect("regex"));
static RB_CELL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<div class="round-breakdown-cell">(.*?)</div>"#).expect("regex")
});
static RB_ICON_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"scoreboard/([^".]+)\.svg"#).expect("regex"));
static TAB_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"data-tab-id="(\d+)"[^>]*>([^<]+)<"#).expect("regex"));
static RESULT_TABLE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<div class="standard-box match-result-table.*?</table>"#).expect("regex")
});
static TABLE_HDR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="match-stat-team-name[^"]*">([^<]+)<"#).expect("regex"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TeamSide {
    A,
    B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cs2Side {
    Ct,
    T,
}

impl Cs2Side {
    pub const fn opposite(self) -> Self {
        match self {
            Self::Ct => Self::T,
            Self::T => Self::Ct,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cs2RoundMethod {
    Elim,
    Defuse,
    Bomb,
    Time,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cs2SeriesSource {
    Dust2,
    Liquipedia,
}

impl Cs2SeriesSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dust2 => "dust2",
            Self::Liquipedia => "liquipedia",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2RoundOutcome {
    pub round_number: u32,
    pub winner_side: TeamSide,
    pub team_side: Cs2Side,
    pub method: Cs2RoundMethod,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2PlayerMapStat {
    pub ign: String,
    pub team_side: TeamSide,
    pub team_tag: String,
    pub kills: i32,
    pub deaths: i32,
    pub kd_diff: i32,
    pub adr: f64,
    pub kast_pct: Option<f64>,
    pub rating: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2SeriesMapSlot {
    pub map_number: u32,
    pub map_name: String,
    pub picked_by_side: Option<TeamSide>,
    pub picked_by_name: Option<String>,
    pub team_a_score: Option<i32>,
    pub team_b_score: Option<i32>,
    pub winner_side: Option<TeamSide>,
    pub played: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2MapSummary {
    pub map_number: u32,
    pub map_name: String,
    pub picked_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked_by_side: Option<TeamSide>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_half_team_a_side: Option<Cs2Side>,
    pub team_a_score: i32,
    pub team_b_score: i32,
    pub team_a_ct: Option<i32>,
    pub team_a_t: Option<i32>,
    pub team_b_ct: Option<i32>,
    pub team_b_t: Option<i32>,
    pub winner_side: Option<TeamSide>,
    pub rounds: Vec<Cs2RoundOutcome>,
    pub team_a_players: Vec<Cs2PlayerMapStat>,
    pub team_b_players: Vec<Cs2PlayerMapStat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2TeamSeriesInfo {
    pub id: String,
    pub code: String,
    pub name: String,
    pub map_wins: i32,
    pub winner: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2MvpMapEntry {
    pub map_number: u32,
    pub map_name: String,
    pub score: String,
    pub won: bool,
    pub rating: Option<f64>,
    pub kills: i32,
    pub deaths: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adr: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kast_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2SeriesMvp {
    pub ign: String,
    pub team_id: String,
    pub team_code: String,
    pub team_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_side: Option<TeamSide>,
    pub avg_rating: Option<f64>,
    pub avg_adr: f64,
    pub avg_kast_pct: Option<f64>,
    pub total_kills: i32,
    pub total_deaths: i32,
    pub kd_diff: i32,
    pub maps_played: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portrait_url: Option<String>,
    pub maps: Vec<Cs2MvpMapEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2SeriesSummary {
    pub match_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dust2_match_id: Option<String>,
    pub source: Cs2SeriesSource,
    pub tournament_name: String,
    pub best_of: u32,
    pub scheduled_start_utc: String,
    pub completed: bool,
    pub veto: Option<String>,
    pub team_a: Cs2TeamSeriesInfo,
    pub team_b: Cs2TeamSeriesInfo,
    pub maps: Vec<Cs2MapSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_maps: Option<Vec<Cs2SeriesMapSlot>>,
    pub mvp: Option<Cs2SeriesMvp>,
}

#[derive(Debug, Clone, Default)]
pub struct Cs2MatchOverrides {
    pub team_a_id: Option<String>,
    pub team_b_id: Option<String>,
    pub team_a_name: Option<String>,
    pub team_b_name: Option<String>,
    pub tournament_name: Option<String>,
    pub scheduled_start_utc: Option<String>,
}

#[derive(Clone)]
pub struct FetchCs2SeriesOptions<'a> {
    pub match_id: String,
    pub dust2_match_id: Option<String>,
    pub overrides: Cs2MatchOverrides,
    pub client: Option<&'a dyn HttpClient>,
}

struct NormalizedTeamTarget {
    norm: String,
    canon: String,
}

fn make_team_target(name: &str) -> NormalizedTeamTarget {
    NormalizedTeamTarget {
        norm: normalize_alnum_key(name),
        canon: canonicalize_cs2_team_id(name),
    }
}

fn matches_target_team(candidate: &str, target: &NormalizedTeamTarget) -> bool {
    let norm_cand = normalize_alnum_key(candidate);
    if norm_cand.is_empty() || target.norm.is_empty() {
        return false;
    }
    if norm_cand == target.norm {
        return true;
    }
    if canonicalize_cs2_team_id(candidate) == target.canon {
        return true;
    }
    norm_cand.contains(&target.norm) || target.norm.contains(&norm_cand)
}

fn parse_icon_outcome(icon_name: &str) -> (Cs2Side, Cs2RoundMethod) {
    match icon_name.to_ascii_lowercase().as_str() {
        "ct_win" => (Cs2Side::Ct, Cs2RoundMethod::Elim),
        "bomb_defused" => (Cs2Side::Ct, Cs2RoundMethod::Defuse),
        "stopwatch" => (Cs2Side::Ct, Cs2RoundMethod::Time),
        "t_win" => (Cs2Side::T, Cs2RoundMethod::Elim),
        "bomb_exploded" => (Cs2Side::T, Cs2RoundMethod::Bomb),
        _ => (Cs2Side::Ct, Cs2RoundMethod::Unknown),
    }
}

/// UTF-8 safe prefix slice by byte index (mirrors JS `html.slice(start, end)` on ASCII HTML).
pub(crate) fn safe_slice(s: &str, start: usize, end: usize) -> &str {
    let mut lo = start.min(s.len());
    while lo > 0 && !s.is_char_boundary(lo) {
        lo -= 1;
    }
    let mut hi = end.min(s.len()).max(lo);
    while hi < s.len() && !s.is_char_boundary(hi) {
        hi += 1;
    }
    &s[lo..hi]
}

fn parse_unix_timestamp_iso(digits: &str) -> Option<String> {
    let raw = digits.parse::<i64>().ok()?;
    let ms = if digits.len() <= 10 {
        raw.checked_mul(1000)?
    } else {
        raw
    };
    if ms > 0 {
        Some(format_iso_ms(ms))
    } else {
        None
    }
}

struct ParsedHeader {
    team_a_name: String,
    team_b_name: String,
    team_a_logo: Option<String>,
    team_b_logo: Option<String>,
    event_name: String,
    scheduled_start_utc: String,
    score_a: Option<i32>,
    score_b: Option<i32>,
}

fn parse_header(html: &str) -> ParsedHeader {
    let chunk = match html.find("match-page-header-teams") {
        Some(start) => safe_slice(html, start, start.saturating_add(3500)),
        None => safe_slice(html, 0, 6000),
    };

    let team_names: Vec<String> = HEADER_TEAM_NAME_RE
        .captures_iter(chunk)
        .filter_map(|c| c.get(1).map(|m| decode_html_entities(m.as_str())))
        .collect();
    let team_logos: Vec<String> = HEADER_TEAM_LOGO_RE
        .captures_iter(chunk)
        .filter_map(|c| c.get(1).map(|m| decode_html_entities(m.as_str())))
        .collect();

    let event_name = HEADER_EVENT_RE
        .captures(chunk)
        .and_then(|c| c.get(1))
        .map(|m| decode_html_entities(m.as_str()))
        .unwrap_or_else(|| "CS2 Esports".to_owned());

    let scheduled_start_utc = HEADER_DATE_RE
        .captures(chunk)
        .and_then(|c| c.get(1))
        .and_then(|m| parse_unix_timestamp_iso(m.as_str()))
        .unwrap_or_else(|| EPOCH_ISO.to_owned());

    let (score_a, score_b) = match HEADER_SCORE_RE.captures(chunk) {
        Some(caps) => (
            caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok()),
            caps.get(2).and_then(|m| m.as_str().parse::<i32>().ok()),
        ),
        None => (None, None),
    };

    ParsedHeader {
        team_a_name: team_names
            .first()
            .cloned()
            .unwrap_or_else(|| "Team A".to_owned()),
        team_b_name: team_names
            .get(1)
            .cloned()
            .unwrap_or_else(|| "Team B".to_owned()),
        team_a_logo: team_logos.first().filter(|s| !s.is_empty()).cloned(),
        team_b_logo: team_logos.get(1).filter(|s| !s.is_empty()).cloned(),
        event_name,
        scheduled_start_utc,
        score_a,
        score_b,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MapBoxAction {
    Banned,
    Picked,
    Leftover,
    Other,
}

struct ParsedMapBox {
    map_name: String,
    action: MapBoxAction,
    team_name: Option<String>,
    score_left: Option<i32>,
    score_right: Option<i32>,
}

fn parse_maps_container(html: &str) -> Vec<ParsedMapBox> {
    let Some(start) = html.find(r#"class="maps-container""#) else {
        return Vec::new();
    };
    let rest = &html[start..];
    let end_offset = [
        rest.find("lineup-lineups-container"),
        rest.find("match-result-wrapper-tabs"),
    ]
    .into_iter()
    .flatten()
    .filter(|&idx| idx > 0)
    .min()
    .unwrap_or(14_000);
    let section = safe_slice(html, start, start.saturating_add(end_offset));

    section
        .split(r#"<div class="standard-box map-container"#)
        .skip(1)
        .map(|block| {
            let map_name = MAP_NAME_RE
                .captures(block)
                .and_then(|c| c.get(1))
                .map(|m| decode_html_entities(m.as_str()))
                .unwrap_or_else(|| "Unknown".to_owned());
            let raw_type = MAP_TYPE_RE
                .captures(block)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().trim().to_ascii_uppercase())
                .unwrap_or_default();
            let action = match raw_type.as_str() {
                "BANNED" => MapBoxAction::Banned,
                "PICKED" => MapBoxAction::Picked,
                "LEFTOVER" => MapBoxAction::Leftover,
                _ => MapBoxAction::Other,
            };
            let team_name = MAP_ACTOR_RE
                .captures(block)
                .and_then(|c| c.get(1))
                .map(|m| decode_html_entities(m.as_str()));
            let score_left = MAP_SCORE_LEFT_RE
                .captures(block)
                .and_then(|c| c.get(1))
                .and_then(|m| m.as_str().parse::<i32>().ok());
            let score_right = MAP_SCORE_RIGHT_RE
                .captures(block)
                .and_then(|c| c.get(1))
                .and_then(|m| m.as_str().parse::<i32>().ok());

            ParsedMapBox {
                map_name,
                action,
                team_name,
                score_left,
                score_right,
            }
        })
        .collect()
}

fn parse_result_table_rows(
    table_html: &str,
    team_side: TeamSide,
    team_tag: &str,
) -> Vec<Cs2PlayerMapStat> {
    let tbody = match table_html.find("<tbody") {
        Some(idx) => &table_html[idx..],
        None => table_html,
    };

    let mut players = Vec::new();
    for m in TR_MATCH_RE.find_iter(tbody) {
        let row = m.as_str();
        let Some(ign) = IGN_RE
            .captures(row)
            .and_then(|c| c.get(1))
            .map(|x| decode_html_entities(x.as_str()))
        else {
            continue;
        };
        let Some(kd_caps) = KD_RE.captures(row) else {
            continue;
        };
        let (Some(kills_s), Some(deaths_s)) = (kd_caps.get(1), kd_caps.get(2)) else {
            continue;
        };
        let Ok(kills) = kills_s.as_str().parse::<i32>() else {
            continue;
        };
        let Ok(deaths) = deaths_s.as_str().parse::<i32>() else {
            continue;
        };

        let kd_diff = DIFF_RE
            .captures(row)
            .and_then(|c| c.get(1))
            .and_then(|x| x.as_str().parse::<i32>().ok())
            .unwrap_or(kills - deaths);
        let adr = ADR_RE
            .captures(row)
            .and_then(|c| c.get(1))
            .and_then(|x| x.as_str().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(0.0);
        let kast_pct = KAST_RE
            .captures(row)
            .and_then(|c| c.get(1))
            .and_then(|x| x.as_str().parse::<f64>().ok())
            .filter(|v| v.is_finite());
        let rating = RATING_RE
            .captures(row)
            .and_then(|c| c.get(1))
            .and_then(|x| x.as_str().parse::<f64>().ok())
            .filter(|v| v.is_finite());

        players.push(Cs2PlayerMapStat {
            ign,
            team_side,
            team_tag: team_tag.to_owned(),
            kills,
            deaths,
            kd_diff,
            adr,
            kast_pct,
            rating,
        });
    }
    players
}

struct RoundBreakdownParsed {
    rounds: Vec<Cs2RoundOutcome>,
    team_a_ct: Option<i32>,
    team_a_t: Option<i32>,
    team_b_ct: Option<i32>,
    team_b_t: Option<i32>,
}

fn parse_round_breakdown(
    tab_html: &str,
    target_a: &NormalizedTeamTarget,
    target_b: &NormalizedTeamTarget,
) -> RoundBreakdownParsed {
    let empty = RoundBreakdownParsed {
        rounds: Vec::new(),
        team_a_ct: None,
        team_a_t: None,
        team_b_ct: None,
        team_b_t: None,
    };

    let Some(rb_start) = tab_html.find("round-breakdown-container") else {
        return empty;
    };
    let rb_chunk = &tab_html[rb_start..];

    struct TeamWrapper {
        team_label: String,
        halves: Vec<Vec<Option<String>>>,
    }
    let parsed_wrappers: Vec<TeamWrapper> = rb_chunk
        .split(r#"<div class="round-breakdown-team-wrapper">"#)
        .skip(1)
        .take(2)
        .map(|w| {
            let team_label = IMG_ALT_RE
                .captures(w)
                .and_then(|c| c.get(1))
                .map(|m| decode_html_entities(m.as_str()))
                .unwrap_or_default();
            let halves = w
                .split(r#"<div class="round-breakdown-half"#)
                .skip(1)
                .map(|part| {
                    RB_CELL_RE
                        .captures_iter(part)
                        .map(|c| {
                            let inner = c.get(1).map_or("", |m| m.as_str());
                            RB_ICON_RE
                                .captures(inner)
                                .and_then(|ic| ic.get(1))
                                .map(|m| m.as_str().to_owned())
                        })
                        .collect()
                })
                .collect();
            TeamWrapper { team_label, halves }
        })
        .collect();

    if parsed_wrappers.len() < 2 {
        return empty;
    }

    let w0 = &parsed_wrappers[0];
    let w1 = &parsed_wrappers[1];
    let w0_is_a = matches_target_team(&w0.team_label, target_a)
        || (!matches_target_team(&w0.team_label, target_b)
            && !matches_target_team(&w1.team_label, target_a));
    let (side_a, side_b) = if w0_is_a { (w0, w1) } else { (w1, w0) };

    let mut rounds = Vec::new();
    let mut team_a_ct = 0i32;
    let mut team_a_t = 0i32;
    let mut team_b_ct = 0i32;
    let mut team_b_t = 0i32;
    let mut round_number = 0u32;

    let half_count = side_a.halves.len().max(side_b.halves.len());
    for h in 0..half_count {
        let cells_a = side_a.halves.get(h).map(Vec::as_slice).unwrap_or(&[]);
        let cells_b = side_b.halves.get(h).map(Vec::as_slice).unwrap_or(&[]);
        let cell_count = cells_a.len().max(cells_b.len());
        for c in 0..cell_count {
            let icon_a = cells_a.get(c).and_then(Option::as_deref);
            let icon_b = cells_b.get(c).and_then(Option::as_deref);
            if icon_a.is_none() && icon_b.is_none() {
                continue;
            }
            round_number += 1;
            if let Some(icon) = icon_a {
                let (team_side, method) = parse_icon_outcome(icon);
                rounds.push(Cs2RoundOutcome {
                    round_number,
                    winner_side: TeamSide::A,
                    team_side,
                    method,
                });
                match team_side {
                    Cs2Side::Ct => team_a_ct += 1,
                    Cs2Side::T => team_a_t += 1,
                }
            } else if let Some(icon) = icon_b {
                let (team_side, method) = parse_icon_outcome(icon);
                rounds.push(Cs2RoundOutcome {
                    round_number,
                    winner_side: TeamSide::B,
                    team_side,
                    method,
                });
                match team_side {
                    Cs2Side::Ct => team_b_ct += 1,
                    Cs2Side::T => team_b_t += 1,
                }
            }
        }
    }

    if rounds.is_empty() {
        return empty;
    }

    RoundBreakdownParsed {
        rounds,
        team_a_ct: Some(team_a_ct),
        team_a_t: Some(team_a_t),
        team_b_ct: Some(team_b_ct),
        team_b_t: Some(team_b_t),
    }
}

fn round_dp(val: f64, decimals: i32) -> f64 {
    let factor = 10f64.powi(decimals);
    let rounded = (val * factor).round() / factor;
    if rounded == 0.0 {
        0.0
    } else {
        rounded
    }
}

fn compute_series_mvp(
    completed: bool,
    team_a: &Cs2TeamSeriesInfo,
    team_b: &Cs2TeamSeriesInfo,
    maps: &[Cs2MapSummary],
) -> Option<Cs2SeriesMvp> {
    // Strict rule: Series MVP is ONLY computed after the entire BO1/BO3/BO5 completes.
    if !completed || maps.is_empty() {
        return None;
    }

    let winning_side = if team_a.winner {
        Some(TeamSide::A)
    } else if team_b.winner {
        Some(TeamSide::B)
    } else {
        None
    };

    struct Accum {
        ign: String,
        team_side: TeamSide,
        total_kills: i32,
        total_deaths: i32,
        total_adr: f64,
        rating_sum: f64,
        rating_count: usize,
        kast_sum: f64,
        kast_count: usize,
        maps: Vec<Cs2MvpMapEntry>,
    }

    let mut by_player: HashMap<String, Accum> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for map in maps {
        for p in map.team_a_players.iter().chain(map.team_b_players.iter()) {
            let side_str = match p.team_side {
                TeamSide::A => "a",
                TeamSide::B => "b",
            };
            let key = format!("{side_str}:{}", p.ign.to_lowercase());
            let acc = by_player.entry(key.clone()).or_insert_with(|| {
                order.push(key);
                Accum {
                    ign: p.ign.clone(),
                    team_side: p.team_side,
                    total_kills: 0,
                    total_deaths: 0,
                    total_adr: 0.0,
                    rating_sum: 0.0,
                    rating_count: 0,
                    kast_sum: 0.0,
                    kast_count: 0,
                    maps: Vec::new(),
                }
            });
            acc.total_kills += p.kills;
            acc.total_deaths += p.deaths;
            acc.total_adr += p.adr;
            if let Some(r) = p.rating {
                acc.rating_sum += r;
                acc.rating_count += 1;
            }
            if let Some(k) = p.kast_pct {
                acc.kast_sum += k;
                acc.kast_count += 1;
            }
            let won = map.winner_side == Some(p.team_side);
            let score = match p.team_side {
                TeamSide::A => format!("{}-{}", map.team_a_score, map.team_b_score),
                TeamSide::B => format!("{}-{}", map.team_b_score, map.team_a_score),
            };
            acc.maps.push(Cs2MvpMapEntry {
                map_number: map.map_number,
                map_name: map.map_name.clone(),
                score,
                won,
                rating: p.rating,
                kills: p.kills,
                deaths: p.deaths,
                adr: Some(p.adr),
                kast_pct: p.kast_pct,
            });
        }
    }

    if order.is_empty() {
        return None;
    }

    let candidates: Vec<Accum> = order
        .into_iter()
        .filter_map(|k| by_player.remove(&k))
        .collect();
    let mut pool: Vec<Accum> = if let Some(ws) = winning_side {
        let (win_vec, all_vec): (Vec<Accum>, Vec<Accum>) =
            candidates.into_iter().partition(|c| c.team_side == ws);
        if win_vec.is_empty() {
            all_vec
        } else {
            win_vec
        }
    } else {
        candidates
    };

    pool.sort_by(|x, y| {
        let rx = if x.rating_count > 0 {
            x.rating_sum / x.rating_count as f64
        } else {
            -1.0
        };
        let ry = if y.rating_count > 0 {
            y.rating_sum / y.rating_count as f64
        } else {
            -1.0
        };
        ry.total_cmp(&rx)
            .then_with(|| {
                let ax = x.total_adr / x.maps.len().max(1) as f64;
                let ay = y.total_adr / y.maps.len().max(1) as f64;
                ay.total_cmp(&ax)
            })
            .then_with(|| (y.total_kills - y.total_deaths).cmp(&(x.total_kills - x.total_deaths)))
    });

    let best = pool.into_iter().next()?;
    let team = match best.team_side {
        TeamSide::A => team_a,
        TeamSide::B => team_b,
    };
    let maps_played = best.maps.len();
    let divisor = maps_played.max(1) as f64;

    Some(Cs2SeriesMvp {
        ign: best.ign,
        team_id: team.id.clone(),
        team_code: team.code.clone(),
        team_name: team.name.clone(),
        team_side: Some(best.team_side),
        avg_rating: (best.rating_count > 0)
            .then(|| round_dp(best.rating_sum / best.rating_count as f64, 2)),
        avg_adr: round_dp(best.total_adr / divisor, 1),
        avg_kast_pct: (best.kast_count > 0)
            .then(|| round_dp(best.kast_sum / best.kast_count as f64, 1)),
        total_kills: best.total_kills,
        total_deaths: best.total_deaths,
        kd_diff: best.total_kills - best.total_deaths,
        maps_played,
        portrait_url: None,
        maps: best.maps,
    })
}

fn format_veto(map_boxes: &[ParsedMapBox]) -> Option<String> {
    let parts: Vec<String> = map_boxes
        .iter()
        .filter(|m| m.action != MapBoxAction::Other)
        .map(|m| match m.action {
            MapBoxAction::Banned => {
                let who = m
                    .team_name
                    .as_deref()
                    .map(|n| format!(" {}", get_cs2_team_code(n)))
                    .unwrap_or_default();
                format!("{} (Ban{who})", m.map_name)
            }
            MapBoxAction::Picked => {
                let who = m
                    .team_name
                    .as_deref()
                    .map(|n| format!(" {}", get_cs2_team_code(n)))
                    .unwrap_or_default();
                format!("{} (Pick{who})", m.map_name)
            }
            MapBoxAction::Leftover => format!("{} (Decider)", m.map_name),
            MapBoxAction::Other => unreachable!(),
        })
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

fn resolve_picked_by_side(
    action: MapBoxAction,
    actor_name: Option<&str>,
    target_a: &NormalizedTeamTarget,
    target_b: &NormalizedTeamTarget,
) -> Option<TeamSide> {
    if action != MapBoxAction::Picked {
        return None;
    }
    let actor = actor_name?;
    let is_a = matches_target_team(actor, target_a);
    let is_b = matches_target_team(actor, target_b);
    match (is_a, is_b) {
        (true, false) => Some(TeamSide::A),
        (false, true) => Some(TeamSide::B),
        _ => None,
    }
}

fn derive_first_half_team_a_side(rounds: &[Cs2RoundOutcome]) -> Option<Cs2Side> {
    let first = rounds.first()?;
    if first.winner_side == TeamSide::A {
        Some(first.team_side)
    } else {
        Some(first.team_side.opposite())
    }
}

pub fn parse_dust2_match_html(
    html: &str,
    match_id: &str,
    overrides: &Cs2MatchOverrides,
) -> Cs2SeriesSummary {
    let header = parse_header(html);
    let team_a_name = if header.team_a_name != "Team A" {
        header.team_a_name
    } else {
        overrides.team_a_name.clone().unwrap_or(header.team_a_name)
    };
    let team_b_name = if header.team_b_name != "Team B" {
        header.team_b_name
    } else {
        overrides.team_b_name.clone().unwrap_or(header.team_b_name)
    };

    let target_a = make_team_target(&team_a_name);
    let target_b = make_team_target(&team_b_name);
    let team_a_id = overrides
        .team_a_id
        .clone()
        .unwrap_or_else(|| target_a.canon.clone());
    let team_b_id = overrides
        .team_b_id
        .clone()
        .unwrap_or_else(|| target_b.canon.clone());
    let team_a_code = get_cs2_team_code(&team_a_name);
    let team_b_code = get_cs2_team_code(&team_b_name);

    let map_boxes = parse_maps_container(html);
    let playable_boxes: Vec<&ParsedMapBox> = map_boxes
        .iter()
        .filter(|m| matches!(m.action, MapBoxAction::Picked | MapBoxAction::Leftover))
        .collect();

    let tabs_header_start = html.find("match-result-wrapper-tabs");
    let tabs_region = match tabs_header_start {
        Some(start) => match html[start..].find(r#"data-tab-content-id=""#) {
            Some(rel_end) if rel_end > 0 => &html[start..start + rel_end],
            _ => html,
        },
        None => html,
    };
    let mut tab_id_by_norm_label: HashMap<String, u32> = HashMap::new();
    for caps in TAB_ID_RE.captures_iter(tabs_region) {
        if let (Some(id_m), Some(label_m)) = (caps.get(1), caps.get(2)) {
            if let Ok(tab_id) = id_m.as_str().parse::<u32>() {
                if tab_id >= 1 {
                    let norm_label = normalize_alnum_key(&decode_html_entities(label_m.as_str()));
                    tab_id_by_norm_label.entry(norm_label).or_insert(tab_id);
                }
            }
        }
    }

    let series_maps: Vec<Cs2SeriesMapSlot> = playable_boxes
        .iter()
        .enumerate()
        .map(|(idx, b)| {
            let played = b.score_left.is_some() && b.score_right.is_some();
            let team_a_score = if played { b.score_left } else { None };
            let team_b_score = if played { b.score_right } else { None };
            let winner_side = match (team_a_score, team_b_score) {
                (Some(a), Some(br)) if a > br => Some(TeamSide::A),
                (Some(a), Some(br)) if br > a => Some(TeamSide::B),
                _ => None,
            };
            Cs2SeriesMapSlot {
                map_number: (idx + 1) as u32,
                map_name: b.map_name.clone(),
                picked_by_side: resolve_picked_by_side(
                    b.action,
                    b.team_name.as_deref(),
                    &target_a,
                    &target_b,
                ),
                picked_by_name: (b.action == MapBoxAction::Picked)
                    .then(|| b.team_name.clone())
                    .flatten(),
                team_a_score,
                team_b_score,
                winner_side,
                played,
            }
        })
        .collect();

    let mut maps = Vec::new();
    let played_boxes: Vec<&&ParsedMapBox> = playable_boxes
        .iter()
        .filter(|b| b.score_left.is_some() && b.score_right.is_some())
        .collect();

    for (i, box_ref) in played_boxes.iter().enumerate() {
        let map_number = (i + 1) as u32;
        let score_a = box_ref.score_left.unwrap_or(0);
        let score_b = box_ref.score_right.unwrap_or(0);
        let winner_side = if score_a > score_b {
            Some(TeamSide::A)
        } else if score_b > score_a {
            Some(TeamSide::B)
        } else {
            None
        };
        let picked_by_side = resolve_picked_by_side(
            box_ref.action,
            box_ref.team_name.as_deref(),
            &target_a,
            &target_b,
        );

        let tab_content_id = tab_id_by_norm_label
            .get(&normalize_alnum_key(&box_ref.map_name))
            .copied()
            .unwrap_or(map_number);

        let start_marker = format!(r#"data-tab-content-id="{tab_content_id}""#);
        let mut team_a_players = Vec::new();
        let mut team_b_players = Vec::new();
        let mut rounds = Vec::new();
        let mut team_a_ct = None;
        let mut team_a_t = None;
        let mut team_b_ct = None;
        let mut team_b_t = None;

        if let Some(tab_start) = html.find(&start_marker) {
            let search_from = tab_start + start_marker.len();
            let next_marker = format!(r#"data-tab-content-id="{}""#, tab_content_id + 1);
            let tab_end = html[search_from..]
                .find(&next_marker)
                .map(|rel| search_from + rel)
                .or_else(|| html[tab_start..].find("</main>").map(|rel| tab_start + rel))
                .unwrap_or_else(|| tab_start.saturating_add(25_000));
            let tab_html = safe_slice(html, tab_start, tab_end);

            for table_match in RESULT_TABLE_RE.find_iter(tab_html).take(2) {
                let table_html = table_match.as_str();
                let hdr_name = TABLE_HDR_RE
                    .captures(table_html)
                    .and_then(|c| c.get(1))
                    .map(|m| decode_html_entities(m.as_str()))
                    .unwrap_or_default();
                let is_a = matches_target_team(&hdr_name, &target_a)
                    && !matches_target_team(&hdr_name, &target_b);
                let is_b = matches_target_team(&hdr_name, &target_b)
                    && !matches_target_team(&hdr_name, &target_a);
                let assigned_side = if is_a {
                    TeamSide::A
                } else if is_b {
                    TeamSide::B
                } else if team_a_players.is_empty() {
                    TeamSide::A
                } else {
                    TeamSide::B
                };
                let tag = match assigned_side {
                    TeamSide::A => team_a_code.as_str(),
                    TeamSide::B => team_b_code.as_str(),
                };
                let rows = parse_result_table_rows(table_html, assigned_side, tag);
                match assigned_side {
                    TeamSide::A => team_a_players = rows,
                    TeamSide::B => team_b_players = rows,
                }
            }

            let rb = parse_round_breakdown(tab_html, &target_a, &target_b);
            rounds = rb.rounds;
            team_a_ct = rb.team_a_ct;
            team_a_t = rb.team_a_t;
            team_b_ct = rb.team_b_ct;
            team_b_t = rb.team_b_t;
        }

        let first_half_team_a_side = derive_first_half_team_a_side(&rounds);
        maps.push(Cs2MapSummary {
            map_number,
            map_name: box_ref.map_name.clone(),
            picked_by: (box_ref.action == MapBoxAction::Picked)
                .then(|| box_ref.team_name.clone())
                .flatten(),
            picked_by_side,
            first_half_team_a_side,
            team_a_score: score_a,
            team_b_score: score_b,
            team_a_ct,
            team_a_t,
            team_b_ct,
            team_b_t,
            winner_side,
            rounds,
            team_a_players,
            team_b_players,
        });
    }

    let counted_wins_a = maps
        .iter()
        .filter(|m| m.winner_side == Some(TeamSide::A))
        .count() as i32;
    let counted_wins_b = maps
        .iter()
        .filter(|m| m.winner_side == Some(TeamSide::B))
        .count() as i32;
    let map_wins_a = header.score_a.unwrap_or(counted_wins_a);
    let map_wins_b = header.score_b.unwrap_or(counted_wins_b);

    let max_map_wins = map_wins_a.max(map_wins_b);
    let best_of: u32 = if playable_boxes.len() >= 4 || max_map_wins >= 3 {
        5
    } else if playable_boxes.len() == 1 {
        1
    } else {
        3
    };

    let needed_to_win = best_of.div_ceil(2) as i32;
    let bo1_finished = best_of == 1
        && maps.len() == 1
        && maps[0].team_a_score.max(maps[0].team_b_score) >= 13
        && (maps[0].team_a_score - maps[0].team_b_score).abs() >= 2;
    let completed = map_wins_a >= needed_to_win || map_wins_b >= needed_to_win || bo1_finished;

    let team_a = Cs2TeamSeriesInfo {
        id: team_a_id,
        code: team_a_code,
        name: team_a_name,
        map_wins: map_wins_a,
        winner: completed && map_wins_a > map_wins_b,
        logo_url: header.team_a_logo,
    };
    let team_b = Cs2TeamSeriesInfo {
        id: team_b_id,
        code: team_b_code,
        name: team_b_name,
        map_wins: map_wins_b,
        winner: completed && map_wins_b > map_wins_a,
        logo_url: header.team_b_logo,
    };

    let numeric_id = match_id.strip_prefix("dust2:").unwrap_or(match_id);
    let dust2_match_id = (!numeric_id.is_empty() && numeric_id.bytes().all(|b| b.is_ascii_digit()))
        .then(|| numeric_id.to_owned());

    let tournament_name = if header.event_name != "CS2 Esports" {
        header.event_name
    } else {
        overrides
            .tournament_name
            .clone()
            .unwrap_or(header.event_name)
    };
    let scheduled_start_utc = if header.scheduled_start_utc != EPOCH_ISO {
        header.scheduled_start_utc
    } else {
        overrides
            .scheduled_start_utc
            .clone()
            .unwrap_or(header.scheduled_start_utc)
    };

    let mvp = compute_series_mvp(completed, &team_a, &team_b, &maps);

    Cs2SeriesSummary {
        match_id: match_id.to_owned(),
        dust2_match_id,
        source: Cs2SeriesSource::Dust2,
        tournament_name,
        best_of,
        scheduled_start_utc,
        completed,
        veto: format_veto(&map_boxes),
        team_a,
        team_b,
        maps,
        series_maps: Some(series_maps),
        mvp,
    }
}

pub async fn fetch_cs2_series_summary(
    options: FetchCs2SeriesOptions<'_>,
) -> Result<Cs2SeriesSummary, BoxError> {
    let raw_id = options
        .dust2_match_id
        .as_deref()
        .unwrap_or(&options.match_id);
    let numeric_id = raw_id.strip_prefix("dust2:").unwrap_or(raw_id).trim();
    if numeric_id.is_empty() || !numeric_id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "Cannot fetch Dust2.us match details for non-numeric CS2 match ID: \"{}\"",
            options.match_id
        )
        .into());
    }
    let client = options
        .client
        .unwrap_or_else(|| default_http_client() as &dyn HttpClient);
    let url = format!("https://www.dust2.us/matches/{numeric_id}/match");
    let html = client
        .fetch_text(
            &url,
            FetchOptions::default()
                .with_header("User-Agent", DUST2_USER_AGENT)
                .with_header("Accept", "text/html,application/xhtml+xml"),
        )
        .await?;
    Ok(parse_dust2_match_html(
        &html,
        &options.match_id,
        &options.overrides,
    ))
}
