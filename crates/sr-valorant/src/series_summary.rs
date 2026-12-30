//! Valorant series summary types, VLR.gg HTML parsers, advanced stats, and
//! Riot/VLR hybrid fetcher matching `src/providers/valorant/valorantSeriesSummary.ts`.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex};

use regex::Regex;
use serde::{Deserialize, Serialize};
use sr_core::domain::BoxError;
use sr_core::http::{default_http_client, FetchOptions, HttpClient};
use sr_core::xml::{decode_xml_entities, format_iso_ms};

use crate::riot_provider::RIOT_VAL_API_BASE;
use crate::team_mapper::{canonicalize_valorant_team_id, get_vlr_team_id, resolve_valorant_team};
use crate::vlr_provider::{VLR_BASE_URL, VLR_USER_AGENT};

const DEFAULT_RIOT_VAL_API_KEY: &str = "0TvQnueqKa5mxJntVWt0w4LpLfEkrV1Ta8rQBb9Z";
const MAX_PORTRAIT_CACHE_ENTRIES: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ValorantTeamSide {
    A,
    B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ValorantPickedBy {
    A,
    B,
    Decider,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ValorantRoundTeamSide {
    Attack,
    Defense,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ValorantRoundMethod {
    Elim,
    Defuse,
    Boom,
    Time,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ValorantSeriesSource {
    Vlr,
    Riot,
    Hybrid,
}

impl ValorantSeriesSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vlr => "vlr",
            Self::Riot => "riot",
            Self::Hybrid => "hybrid",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantRoundOutcome {
    pub round_number: u32,
    pub winner_side: ValorantTeamSide,
    pub team_side: ValorantRoundTeamSide,
    pub method: ValorantRoundMethod,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantPlayerMapStat {
    pub ign: String,
    pub team_tag: String,
    pub team_side: ValorantTeamSide,
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vlr_profile_path: Option<String>,
    pub rating: Option<f64>,
    pub acs: i64,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub kd_diff: i64,
    pub kast_pct: Option<f64>,
    pub adr: i64,
    pub hs_pct: Option<f64>,
    pub first_kills: i64,
    pub first_deaths: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantMapTeamStats {
    pub team_a_first_kills: i64,
    pub team_b_first_kills: i64,
    pub team_a_thrifties: Option<i64>,
    pub team_b_thrifties: Option<i64>,
    pub team_a_post_plant_wins: Option<i64>,
    pub team_a_plants: Option<i64>,
    pub team_b_post_plant_wins: Option<i64>,
    pub team_b_plants: Option<i64>,
    pub team_a_clutches: Option<i64>,
    pub team_b_clutches: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantTeamSummaryInfo {
    pub id: String,
    pub name: String,
    pub code: String,
    pub logo_url: Option<String>,
    pub map_wins: i64,
    pub winner: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantMapSummary {
    pub map_number: u32,
    pub game_id: String,
    pub map_name: String,
    pub picked_by: Option<ValorantPickedBy>,
    pub duration: Option<String>,
    pub team_a_score: i64,
    pub team_b_score: i64,
    pub team_a_attack: Option<i64>,
    pub team_a_defense: Option<i64>,
    pub team_b_attack: Option<i64>,
    pub team_b_defense: Option<i64>,
    pub winner_side: Option<ValorantTeamSide>,
    pub rounds: Vec<ValorantRoundOutcome>,
    pub team_a_players: Vec<ValorantPlayerMapStat>,
    pub team_b_players: Vec<ValorantPlayerMapStat>,
    pub team_stats: ValorantMapTeamStats,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantSeriesMvpMapRow {
    pub map_number: u32,
    pub map_name: String,
    pub agent: String,
    pub won: bool,
    pub score: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantSeriesMvp {
    pub ign: String,
    pub team_id: String,
    pub team_name: String,
    pub team_code: String,
    pub primary_agent: String,
    pub vlr_profile_path: Option<String>,
    pub portrait_url: Option<String>,
    pub avg_rating: Option<f64>,
    pub avg_acs: i64,
    pub avg_adr: i64,
    pub avg_hs_pct: Option<f64>,
    pub avg_kast_pct: Option<f64>,
    pub total_kills: i64,
    pub total_deaths: i64,
    pub total_assists: i64,
    pub maps: Vec<ValorantSeriesMvpMapRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantMapMvp {
    pub ign: String,
    pub team_id: String,
    pub team_name: String,
    pub team_code: String,
    pub agent: String,
    pub map_number: u32,
    pub map_name: String,
    pub vlr_profile_path: Option<String>,
    pub portrait_url: Option<String>,
    pub acs: i64,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub hs_pct: Option<f64>,
    pub adr: i64,
    pub kast_pct: Option<f64>,
    pub rating: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantSeriesSummary {
    pub match_id: String,
    pub source: ValorantSeriesSource,
    pub tournament_name: String,
    pub scheduled_start_utc: String,
    pub best_of: u32,
    pub completed: bool,
    pub veto: Option<String>,
    pub team_a: ValorantTeamSummaryInfo,
    pub team_b: ValorantTeamSummaryInfo,
    pub maps: Vec<ValorantMapSummary>,
    pub mvp: Option<ValorantSeriesMvp>,
}

#[derive(Debug, Clone, Default)]
pub struct ParseVlrMatchOptions {
    pub match_id: String,
    pub tournament_name: Option<String>,
    pub scheduled_start_utc: Option<String>,
}

#[derive(Clone, Default)]
pub struct FetchValorantSeriesOptions {
    pub match_id: String,
    pub vlr_match_id: Option<String>,
    pub team_a_id: Option<String>,
    pub team_b_id: Option<String>,
    pub team_a_name: Option<String>,
    pub team_b_name: Option<String>,
    pub tournament_name: Option<String>,
    pub scheduled_start_utc: Option<String>,
    pub for_living_card: bool,
    pub riot_api_key: Option<String>,
    pub riot_client: Option<Arc<dyn HttpClient>>,
    pub vlr_client: Option<Arc<dyn HttpClient>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VlrEconomyCounts {
    pub team_a_thrifties: i64,
    pub team_b_thrifties: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VlrPlayerPerfCounts {
    pub clutches: i64,
    pub plants: i64,
    pub defuses: i64,
}

#[derive(Debug, Deserialize)]
struct RiotEventDetailsResponse {
    data: RiotEventDetailsData,
}

#[derive(Debug, Deserialize)]
struct RiotEventDetailsData {
    event: RiotEventDetail,
}

#[derive(Debug, Deserialize)]
struct RiotEventDetail {
    #[allow(dead_code)]
    id: String,
    #[serde(default)]
    league: Option<RiotEventDetailLeague>,
    #[serde(default, rename = "match")]
    match_info: Option<RiotEventDetailMatch>,
}

#[derive(Debug, Deserialize)]
struct RiotEventDetailLeague {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RiotEventDetailMatch {
    #[serde(default)]
    strategy: Option<RiotEventDetailStrategy>,
    #[serde(default)]
    teams: Vec<RiotEventDetailTeam>,
    #[serde(default)]
    games: Vec<RiotEventDetailGame>,
}

#[derive(Debug, Deserialize)]
struct RiotEventDetailStrategy {
    #[serde(default)]
    count: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct RiotEventDetailTeam {
    id: String,
    name: String,
    code: String,
    #[serde(default)]
    image: Option<String>,
    #[serde(default)]
    result: Option<RiotEventDetailTeamResult>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RiotEventDetailTeamResult {
    #[serde(default)]
    game_wins: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct RiotEventDetailGame {
    #[allow(dead_code)]
    number: u32,
    #[allow(dead_code)]
    id: String,
    state: String,
}

static HTML_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<[^>]+>").expect("valid regex"));
static WHITESPACE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("valid regex"));
static NON_INT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^0-9-]").expect("valid regex"));
static NON_FLOAT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^0-9.-]").expect("valid regex"));
static SIDE_BOTH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<span class="side mod-both[^"]*"[^>]*>(.*?)</span>"#).expect("valid regex")
});
static MOD_T_HALF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<span class="mod-t"[^>]*>(\d+)</span>"#).expect("valid regex")
});
static MOD_CT_HALF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<span class="mod-ct"[^>]*>(\d+)</span>"#).expect("valid regex")
});
static OVW_TABLE_SPLIT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)<div class="ovw-table">"#).expect("valid regex"));
static OVW_ROW_SPLIT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)<div class="ovw-row">"#).expect("valid regex"));
static OVW_NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="ovw-player-name[^"]*"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static OVW_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="ovw-player-tag[^"]*"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static AGENT_IMG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<img[^>]+src="[^"]*/agents/([^."/]+)\.[^"]*"[^>]*>"#).expect("valid regex")
});
static AGENT_ALT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<span class="stats-sq mod-agent[^"]*"[^>]*>.*?(?:title|alt)="([^"]+)""#)
        .expect("valid regex")
});
static PLAYER_PROFILE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)href="(/player/\d+/[^"?#]+)""#).expect("valid regex"));
static RND_NUM_SPLIT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)<div class="rnd-num">"#).expect("valid regex"));
static RND_END_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)</div>\s*</div>\s*(?:<div class="vlr-rounds-row-col|</div>)"#)
        .expect("valid regex")
});
static RND_NUM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)^\s*(\d+)\s*</div>"#).expect("valid regex"));
static RND_SQ_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="rnd-sq\s*([^"]*)"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static MOD_WIN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bmod-win\b").expect("valid regex"));
static MOD_CT_CLASS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bmod-ct\b").expect("valid regex"));
static IMG_SRC_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)<img[^>]+src="([^"]+)""#).expect("valid regex"));
static GAME_DIV_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<div class="vm-stats-game\b[^>]*data-game-id="(\d+)"[^>]*>"#)
        .expect("valid regex")
});
static ECC_SQ_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)<div class="ecc-c mod-(t1|t2)"[^>]*title="([0-9.]+)k"[^>]*>\s*<div class="ecc-sq([^"]*)""#,
    )
    .expect("valid regex")
});
static MOD_BP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bmod-bp\b").expect("valid regex"));
static ADV_TABLE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<table[^>]*class="[^"]*mod-adv-stats[^"]*"[^>]*>(.*?)</table>"#)
        .expect("valid regex")
});
static TR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<tr[^>]*>(.*?)</tr>").expect("valid regex"));
static TH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<th[^>]*>(.*?)</th>").expect("valid regex"));
static TD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<td[^>]*>(.*?)</td>").expect("valid regex"));
static CLUTCH_HDR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^1v[1-5]$").expect("valid regex"));
static PL_HDR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^PL$").expect("valid regex"));
static DE_HDR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^DE$").expect("valid regex"));
static TEAM_TAG_DIV_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="team-tag[^"]*"[^>]*>.*?</div>"#).expect("valid regex")
});
static STATS_SQ_INT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="stats-sq[^"]*"[^>]*>\s*(\d+)"#).expect("valid regex")
});
static LEAD_INT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)").expect("valid regex"));
static PORTRAIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="wf-avatar[^"]*"[^>]*>.*?<img[^>]+src="([^"]+)""#)
        .expect("valid regex")
});
static WF_TITLE_MED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="wf-title-med[^"]*"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static OWCDN_LOGO_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<img[^>]+src="([^"]*owcdn\.net[^"]*)""#).expect("valid regex")
});
static TITLE_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<title>(.*?)</title>").expect("valid regex"));
static TITLE_SUFFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s*—\s*Valorant match$").expect("valid regex"));
static DATA_UTC_TS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)data-utc-ts="(\d{4}-\d{2}-\d{2})\s+(\d{2}:\d{2}:\d{2})""#)
        .expect("valid regex")
});
static BO_NOTE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<div class="match-header-vs-note"[^>]*>\s*Bo(\d)\s*</div>"#)
        .expect("valid regex")
});
static FINAL_NOTE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<div class="match-header-vs-note"[^>]*>\s*final\s*</div>"#)
        .expect("valid regex")
});
static SCORE_SPAN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<span class="match-header-vs-score-(?:winner|loser)"[^>]*>(.*?)</span>"#)
        .expect("valid regex")
});
static VETO_NOTE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="match-header-note"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static NAV_GAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)data-game-id="(\d+)"[^>]*data-disabled="0"[^>]*>(.*?)</a>"#)
        .expect("valid regex")
});
static NAV_LEADING_NUM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d+\s+").expect("valid regex"));
static MAP_SCORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="score\b([^"]*)"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static TEAM_HDR_SPLIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<div class="team(?:\s+mod-right)?\s*""#).expect("valid regex")
});
static MAP_NAME_DIV_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="map-name"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static PICKED_SPAN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<span class="picked\s*(mod-1|mod-2)?[^"]*"[^>]*>"#).expect("valid regex")
});
static PICK_WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bPICK\b").expect("valid regex"));
static MAP_DURATION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="map-duration[^"]*"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static DIGITS_ONLY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d+$").expect("valid regex"));
static MATCH_LINK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)href="(/\d+/[^"?#]+)""#).expect("valid regex"));

static DATA_COL_REGEX_CACHE: LazyLock<Mutex<HashMap<String, Regex>>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    for col in [
        "rating2", "acs", "kd-diff", "kast", "adr", "hsp", "fb", "fd",
    ] {
        let re = Regex::new(&format!(
            r#"(?is)<div class="ovw-cell[^"]*"[^>]*data-col="{}"[^>]*>(.*?)</div>"#,
            regex::escape(col)
        ))
        .expect("valid data-col regex");
        map.insert(col.to_owned(), re);
    }
    Mutex::new(map)
});

static KDA_STAT_REGEX_CACHE: LazyLock<Mutex<HashMap<String, Regex>>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    for col in ["kills", "deaths", "assists"] {
        let re = Regex::new(&format!(
            r#"(?is)<span class="ovw-kda-stat"[^>]*data-col="{}"[^>]*>(.*?)</span>"#,
            regex::escape(col)
        ))
        .expect("valid kda-stat regex");
        map.insert(col.to_owned(), re);
    }
    Mutex::new(map)
});

struct PortraitCache {
    map: HashMap<String, Option<String>>,
    order: VecDeque<String>,
}

static VLR_PORTRAIT_CACHE: LazyLock<Mutex<PortraitCache>> = LazyLock::new(|| {
    Mutex::new(PortraitCache {
        map: HashMap::new(),
        order: VecDeque::new(),
    })
});

fn slice_bytes_safe(s: &str, start: usize, end: usize) -> &str {
    let mut safe_start = start.min(s.len());
    while safe_start > 0 && !s.is_char_boundary(safe_start) {
        safe_start -= 1;
    }
    let mut safe_end = end.min(s.len());
    while safe_end < s.len() && !s.is_char_boundary(safe_end) {
        safe_end += 1;
    }
    if safe_end < safe_start {
        safe_end = safe_start;
    }
    &s[safe_start..safe_end]
}

fn strip_tags(html: &str) -> String {
    let without_tags = if html.contains('<') {
        HTML_TAG_RE.replace_all(html, " ")
    } else {
        std::borrow::Cow::Borrowed(html)
    };
    let collapsed = WHITESPACE_RE.replace_all(&without_tags, " ");
    decode_xml_entities(collapsed.trim())
}

fn normalize_url(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("//") {
        return Some(format!("https:{trimmed}"));
    }
    if let Some(rest) = trimmed.strip_prefix("http://") {
        return Some(format!("https://{rest}"));
    }
    trimmed.starts_with("https://").then(|| trimmed.to_owned())
}

fn parse_int_safe(raw: Option<&str>, fallback: i64) -> i64 {
    let Some(raw) = raw else {
        return fallback;
    };
    let cleaned = NON_INT_RE.replace_all(raw, "");
    cleaned.parse::<i64>().unwrap_or(fallback)
}

fn parse_float_safe(raw: Option<&str>) -> Option<f64> {
    let raw = raw?;
    let cleaned = NON_FLOAT_RE.replace_all(raw, "");
    let parsed = cleaned.parse::<f64>().ok()?;
    parsed.is_finite().then_some(parsed)
}

fn js_math_round(value: f64) -> i64 {
    (value + 0.5).floor() as i64
}

fn round_fixed(value: f64, decimals: usize) -> f64 {
    let formatted = format!("{value:.decimals$}");
    formatted.parse::<f64>().unwrap_or(value)
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(s.len());
    for upper in first.to_uppercase() {
        out.push(upper);
    }
    out.push_str(chars.as_str());
    out
}

fn parse_method(src: Option<&str>) -> ValorantRoundMethod {
    let Some(src) = src else {
        return ValorantRoundMethod::Unknown;
    };
    let lower = src.to_ascii_lowercase();
    if lower.contains("defuse") {
        ValorantRoundMethod::Defuse
    } else if lower.contains("boom") {
        ValorantRoundMethod::Boom
    } else if lower.contains("time") {
        ValorantRoundMethod::Time
    } else if lower.contains("elim") {
        ValorantRoundMethod::Elim
    } else {
        ValorantRoundMethod::Unknown
    }
}

fn extract_side_both(cell_html: &str) -> Option<String> {
    let caps = SIDE_BOTH_RE.captures(cell_html)?;
    Some(strip_tags(caps.get(1)?.as_str()))
}

fn parse_data_col_value(row_html: &str, col_name: &str) -> Option<String> {
    let re = {
        let mut cache = DATA_COL_REGEX_CACHE
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        cache
            .entry(col_name.to_owned())
            .or_insert_with(|| {
                Regex::new(&format!(
                    r#"(?is)<div class="ovw-cell[^"]*"[^>]*data-col="{}"[^>]*>(.*?)</div>"#,
                    regex::escape(col_name)
                ))
                .expect("valid data-col regex")
            })
            .clone()
    };
    let cell = re.captures(row_html)?.get(1)?.as_str();
    extract_side_both(cell).or_else(|| Some(strip_tags(cell)))
}

fn parse_ovw_kda_stat(row_html: &str, col_name: &str) -> i64 {
    let re = {
        let mut cache = KDA_STAT_REGEX_CACHE
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        cache
            .entry(col_name.to_owned())
            .or_insert_with(|| {
                Regex::new(&format!(
                    r#"(?is)<span class="ovw-kda-stat"[^>]*data-col="{}"[^>]*>(.*?)</span>"#,
                    regex::escape(col_name)
                ))
                .expect("valid kda-stat regex")
            })
            .clone()
    };
    let Some(inner) = re
        .captures(row_html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
    else {
        return 0;
    };
    let val = extract_side_both(inner).unwrap_or_else(|| strip_tags(inner));
    parse_int_safe(Some(&val), 0)
}

fn parse_player_rows_from_table(
    table_html: &str,
    team_side: ValorantTeamSide,
) -> Vec<ValorantPlayerMapStat> {
    let mut players = Vec::new();
    for row_html in OVW_ROW_SPLIT_RE.split(table_html).skip(1) {
        let ign = OVW_NAME_RE
            .captures(row_html)
            .and_then(|c| c.get(1))
            .map(|m| strip_tags(m.as_str()))
            .unwrap_or_default();
        if ign.is_empty() {
            continue;
        }
        let team_tag = OVW_TAG_RE
            .captures(row_html)
            .and_then(|c| c.get(1))
            .map(|m| strip_tags(m.as_str()))
            .unwrap_or_default();

        let agent_alt = AGENT_ALT_RE
            .captures(row_html)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str());
        let agent_img = AGENT_IMG_RE
            .captures(row_html)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str());
        let raw_agent = agent_alt.or(agent_img).unwrap_or("Unknown");
        let agent = capitalize_first(raw_agent);

        let vlr_profile_path = PLAYER_PROFILE_RE
            .captures(row_html)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_owned());

        let kills = parse_ovw_kda_stat(row_html, "kills");
        let deaths = parse_ovw_kda_stat(row_html, "deaths");
        let assists = parse_ovw_kda_stat(row_html, "assists");

        players.push(ValorantPlayerMapStat {
            ign,
            team_tag,
            team_side,
            agent,
            vlr_profile_path,
            rating: parse_float_safe(parse_data_col_value(row_html, "rating2").as_deref()),
            acs: parse_int_safe(parse_data_col_value(row_html, "acs").as_deref(), 0),
            kills,
            deaths,
            assists,
            kd_diff: parse_int_safe(
                parse_data_col_value(row_html, "kd-diff").as_deref(),
                kills - deaths,
            ),
            kast_pct: parse_float_safe(parse_data_col_value(row_html, "kast").as_deref()),
            adr: parse_int_safe(parse_data_col_value(row_html, "adr").as_deref(), 0),
            hs_pct: parse_float_safe(parse_data_col_value(row_html, "hsp").as_deref()),
            first_kills: parse_int_safe(parse_data_col_value(row_html, "fb").as_deref(), 0),
            first_deaths: parse_int_safe(parse_data_col_value(row_html, "fd").as_deref(), 0),
        });
    }
    players
}

fn parse_rounds_from_chunk(chunk: &str) -> Vec<ValorantRoundOutcome> {
    let mut rounds = Vec::new();
    for part in RND_NUM_SPLIT_RE.split(chunk).skip(1) {
        let segment = match RND_END_RE.find(part) {
            Some(m) => slice_bytes_safe(part, 0, m.start() + 12),
            None => slice_bytes_safe(part, 0, 500),
        };
        let round_number = RND_NUM_RE
            .captures(part)
            .and_then(|c| c.get(1))
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(0);
        if round_number == 0 {
            continue;
        }

        let mut iter = RND_SQ_RE.captures_iter(segment);
        let (Some(sq_a), Some(sq_b)) = (iter.next(), iter.next()) else {
            continue;
        };
        let a_classes = sq_a.get(1).map_or("", |m| m.as_str());
        let b_classes = sq_b.get(1).map_or("", |m| m.as_str());
        let a_won = MOD_WIN_RE.is_match(a_classes);
        let b_won = MOD_WIN_RE.is_match(b_classes);
        if !a_won && !b_won {
            continue;
        }

        let winner_side = if a_won {
            ValorantTeamSide::A
        } else {
            ValorantTeamSide::B
        };
        let win_classes = if a_won { a_classes } else { b_classes };
        let win_inner = if a_won {
            sq_a.get(2).map_or("", |m| m.as_str())
        } else {
            sq_b.get(2).map_or("", |m| m.as_str())
        };
        let team_side = if MOD_CT_CLASS_RE.is_match(win_classes) {
            ValorantRoundTeamSide::Defense
        } else {
            ValorantRoundTeamSide::Attack
        };
        let img_src = IMG_SRC_RE
            .captures(win_inner)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str());

        rounds.push(ValorantRoundOutcome {
            round_number,
            winner_side,
            team_side,
            method: parse_method(img_src),
        });
    }
    rounds.sort_by_key(|r| r.round_number);
    rounds
}

pub fn compute_valorant_series_mvp(
    completed: bool,
    team_a: &ValorantTeamSummaryInfo,
    team_b: &ValorantTeamSummaryInfo,
    maps: &[ValorantMapSummary],
) -> Option<ValorantSeriesMvp> {
    if !completed || maps.is_empty() {
        return None;
    }
    let winning_side = if team_a.winner {
        ValorantTeamSide::A
    } else if team_b.winner {
        ValorantTeamSide::B
    } else if team_a.map_wins > team_b.map_wins {
        ValorantTeamSide::A
    } else if team_b.map_wins > team_a.map_wins {
        ValorantTeamSide::B
    } else {
        return None;
    };

    let winning_team = match winning_side {
        ValorantTeamSide::A => team_a,
        ValorantTeamSide::B => team_b,
    };

    struct PlayerBucket {
        ign: String,
        vlr_profile_path: Option<String>,
        agent_stats: Vec<(String, usize, i64)>,
        total_acs: i64,
        total_adr: i64,
        rating_sum: f64,
        rating_count: usize,
        hs_sum: f64,
        hs_count: usize,
        kast_sum: f64,
        kast_count: usize,
        kills: i64,
        deaths: i64,
        assists: i64,
        maps: Vec<ValorantSeriesMvpMapRow>,
    }

    let mut order: Vec<String> = Vec::new();
    let mut buckets: HashMap<String, PlayerBucket> = HashMap::new();

    for map in maps {
        let players = match winning_side {
            ValorantTeamSide::A => &map.team_a_players,
            ValorantTeamSide::B => &map.team_b_players,
        };
        for p in players {
            let key = p.ign.to_lowercase();
            let bucket = buckets.entry(key.clone()).or_insert_with(|| {
                order.push(key);
                PlayerBucket {
                    ign: p.ign.clone(),
                    vlr_profile_path: None,
                    agent_stats: Vec::new(),
                    total_acs: 0,
                    total_adr: 0,
                    rating_sum: 0.0,
                    rating_count: 0,
                    hs_sum: 0.0,
                    hs_count: 0,
                    kast_sum: 0.0,
                    kast_count: 0,
                    kills: 0,
                    deaths: 0,
                    assists: 0,
                    maps: Vec::new(),
                }
            });
            if bucket.vlr_profile_path.is_none() && p.vlr_profile_path.is_some() {
                bucket.vlr_profile_path = p.vlr_profile_path.clone();
            }
            if let Some(existing) = bucket
                .agent_stats
                .iter_mut()
                .find(|(a, _, _)| a == &p.agent)
            {
                existing.1 += 1;
                existing.2 = existing.2.max(p.acs);
            } else {
                bucket.agent_stats.push((p.agent.clone(), 1, p.acs));
            }
            bucket.total_acs += p.acs;
            bucket.total_adr += p.adr;
            if let Some(rating) = p.rating {
                bucket.rating_sum += rating;
                bucket.rating_count += 1;
            }
            if let Some(hs) = p.hs_pct {
                bucket.hs_sum += hs;
                bucket.hs_count += 1;
            }
            if let Some(kast) = p.kast_pct {
                bucket.kast_sum += kast;
                bucket.kast_count += 1;
            }
            bucket.kills += p.kills;
            bucket.deaths += p.deaths;
            bucket.assists += p.assists;
            let (my_score, opp_score) = match winning_side {
                ValorantTeamSide::A => (map.team_a_score, map.team_b_score),
                ValorantTeamSide::B => (map.team_b_score, map.team_a_score),
            };
            bucket.maps.push(ValorantSeriesMvpMapRow {
                map_number: map.map_number,
                map_name: map.map_name.clone(),
                agent: p.agent.clone(),
                won: map.winner_side == Some(winning_side),
                score: format!("{my_score}-{opp_score}"),
            });
        }
    }

    let mut best: Option<ValorantSeriesMvp> = None;
    let mut best_impact = f64::NEG_INFINITY;

    for key in order {
        let Some(b) = buckets.remove(&key) else {
            continue;
        };
        let count = b.maps.len().max(1) as f64;
        let avg_acs = js_math_round(b.total_acs as f64 / count);
        let avg_adr = js_math_round(b.total_adr as f64 / count);
        let avg_rating =
            (b.rating_count > 0).then(|| round_fixed(b.rating_sum / b.rating_count as f64, 2));
        let avg_hs_pct = (b.hs_count > 0).then(|| round_fixed(b.hs_sum / b.hs_count as f64, 1));
        let avg_kast_pct =
            (b.kast_count > 0).then(|| round_fixed(b.kast_sum / b.kast_count as f64, 1));

        let mut primary_agent = "Unknown".to_owned();
        let mut best_count: isize = -1;
        let mut best_acs: i64 = -1;
        for (agent, agent_count, max_acs) in b.agent_stats {
            let count_isize = agent_count as isize;
            if count_isize > best_count || (count_isize == best_count && max_acs > best_acs) {
                primary_agent = agent;
                best_count = count_isize;
                best_acs = max_acs;
            }
        }

        let impact =
            avg_rating.unwrap_or(1.0) * 100.0 + avg_acs as f64 * 0.4 + avg_adr as f64 * 0.2;
        if impact > best_impact {
            best_impact = impact;
            best = Some(ValorantSeriesMvp {
                ign: b.ign,
                team_id: winning_team.id.clone(),
                team_name: winning_team.name.clone(),
                team_code: winning_team.code.clone(),
                primary_agent,
                vlr_profile_path: b.vlr_profile_path,
                portrait_url: None,
                avg_rating,
                avg_acs,
                avg_adr,
                avg_hs_pct,
                avg_kast_pct,
                total_kills: b.kills,
                total_deaths: b.deaths,
                total_assists: b.assists,
                maps: b.maps,
            });
        }
    }

    best
}

pub fn compute_valorant_map_mvp(
    map: &ValorantMapSummary,
    team_a: &ValorantTeamSummaryInfo,
    team_b: &ValorantTeamSummaryInfo,
    portrait_url: Option<String>,
) -> Option<ValorantMapMvp> {
    let iter_a = map.team_a_players.iter();
    let iter_b = map.team_b_players.iter();
    let candidates: Vec<&ValorantPlayerMapStat> = match map.winner_side {
        Some(ValorantTeamSide::A) => iter_a.collect(),
        Some(ValorantTeamSide::B) => iter_b.collect(),
        None => iter_a.chain(iter_b).collect(),
    };

    let mut top: Option<&ValorantPlayerMapStat> = None;
    for p in candidates {
        let replace = match top {
            None => true,
            Some(best) => {
                p.acs > best.acs
                    || (p.acs == best.acs && p.rating.unwrap_or(0.0) > best.rating.unwrap_or(0.0))
                    || (p.acs == best.acs
                        && p.rating.unwrap_or(0.0) == best.rating.unwrap_or(0.0)
                        && p.kills > best.kills)
            }
        };
        if replace {
            top = Some(p);
        }
    }

    let top = top?;
    let team = match top.team_side {
        ValorantTeamSide::A => team_a,
        ValorantTeamSide::B => team_b,
    };
    Some(ValorantMapMvp {
        ign: top.ign.clone(),
        team_id: team.id.clone(),
        team_name: team.name.clone(),
        team_code: team.code.clone(),
        agent: top.agent.clone(),
        map_number: map.map_number,
        map_name: map.map_name.clone(),
        vlr_profile_path: top.vlr_profile_path.clone(),
        portrait_url,
        acs: top.acs,
        kills: top.kills,
        deaths: top.deaths,
        assists: top.assists,
        hs_pct: top.hs_pct,
        adr: top.adr,
        kast_pct: top.kast_pct,
        rating: top.rating,
    })
}

pub fn parse_vlr_economy_html(html: &str) -> HashMap<String, VlrEconomyCounts> {
    let mut result = HashMap::new();
    let game_matches: Vec<(String, usize)> = GAME_DIV_RE
        .captures_iter(html)
        .filter_map(|c| {
            let full = c.get(0)?;
            let id = c.get(1)?.as_str().to_owned();
            Some((id, full.start()))
        })
        .collect();

    for (i, (game_id, start)) in game_matches.iter().enumerate() {
        let next_start = game_matches.get(i + 1).map_or(html.len(), |(_, s)| *s);
        let chunk = &html[*start..next_start];

        let mut team_a_thrifties = 0i64;
        let mut team_b_thrifties = 0i64;
        let mut valid_rounds = 0usize;

        for col in chunk.split(r#"<div class="vlr-rounds-row-col">"#).skip(1) {
            let mut iter = ECC_SQ_RE.captures_iter(col);
            let (Some(sq_a), Some(sq_b)) = (iter.next(), iter.next()) else {
                continue;
            };
            valid_rounds += 1;

            let a_val = sq_a
                .get(2)
                .and_then(|m| m.as_str().parse::<f64>().ok())
                .unwrap_or(f64::NAN);
            let a_cls = sq_a.get(3).map_or("", |m| m.as_str());
            let b_val = sq_b
                .get(2)
                .and_then(|m| m.as_str().parse::<f64>().ok())
                .unwrap_or(f64::NAN);
            let b_cls = sq_b.get(3).map_or("", |m| m.as_str());
            if !a_val.is_finite() || !b_val.is_finite() {
                continue;
            }
            if MOD_BP_RE.is_match(a_cls) || MOD_BP_RE.is_match(b_cls) {
                continue;
            }

            if MOD_WIN_RE.is_match(a_cls) && b_val - a_val >= 12.5 {
                team_a_thrifties += 1;
            } else if MOD_WIN_RE.is_match(b_cls) && a_val - b_val >= 12.5 {
                team_b_thrifties += 1;
            }
        }

        if valid_rounds > 0 {
            result.insert(
                game_id.clone(),
                VlrEconomyCounts {
                    team_a_thrifties,
                    team_b_thrifties,
                },
            );
        }
    }

    result
}

pub fn parse_vlr_performance_html(
    html: &str,
) -> HashMap<String, HashMap<String, VlrPlayerPerfCounts>> {
    let mut result = HashMap::new();
    let game_matches: Vec<(String, usize)> = GAME_DIV_RE
        .captures_iter(html)
        .filter_map(|c| {
            let full = c.get(0)?;
            let id = c.get(1)?.as_str().to_owned();
            Some((id, full.start()))
        })
        .collect();

    let parse_adv_cell_int = |cell_html: Option<&str>| -> i64 {
        let Some(cell_html) = cell_html else {
            return 0;
        };
        if let Some(val) = STATS_SQ_INT_RE
            .captures(cell_html)
            .and_then(|c| c.get(1))
            .and_then(|m| m.as_str().parse::<i64>().ok())
        {
            return val;
        }
        let plain = strip_tags(cell_html);
        LEAD_INT_RE
            .captures(&plain)
            .and_then(|c| c.get(1))
            .and_then(|m| m.as_str().parse::<i64>().ok())
            .unwrap_or(0)
    };

    for (i, (game_id, start)) in game_matches.iter().enumerate() {
        let next_start = game_matches.get(i + 1).map_or(html.len(), |(_, s)| *s);
        let chunk = &html[*start..next_start];

        let Some(table_inner) = ADV_TABLE_RE
            .captures(chunk)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
        else {
            continue;
        };

        let rows: Vec<&str> = TR_RE
            .captures_iter(table_inner)
            .filter_map(|c| c.get(1).map(|m| m.as_str()))
            .collect();
        if rows.len() < 2 {
            continue;
        }

        let headers: Vec<String> = TH_RE
            .captures_iter(rows[0])
            .filter_map(|c| c.get(1).map(|m| strip_tags(m.as_str())))
            .collect();
        let mut clutch_indices = Vec::new();
        let mut pl_idx: Option<usize> = None;
        let mut de_idx: Option<usize> = None;
        for (idx, h) in headers.iter().enumerate() {
            if CLUTCH_HDR_RE.is_match(h) {
                clutch_indices.push(idx);
            } else if PL_HDR_RE.is_match(h) {
                pl_idx = Some(idx);
            } else if DE_HDR_RE.is_match(h) {
                de_idx = Some(idx);
            }
        }

        let mut players_map = HashMap::new();
        for row in &rows[1..] {
            let tds: Vec<&str> = TD_RE
                .captures_iter(row)
                .filter_map(|c| c.get(1).map(|m| m.as_str()))
                .collect();
            if tds.is_empty() {
                continue;
            }
            let name_html = TEAM_TAG_DIV_RE.replace_all(tds[0], "");
            let ign = strip_tags(&name_html).to_lowercase();
            if ign.is_empty() {
                continue;
            }

            let clutches: i64 = clutch_indices
                .iter()
                .map(|&idx| parse_adv_cell_int(tds.get(idx).copied()))
                .sum();
            let plants = pl_idx.map_or(0, |idx| parse_adv_cell_int(tds.get(idx).copied()));
            let defuses = de_idx.map_or(0, |idx| parse_adv_cell_int(tds.get(idx).copied()));
            players_map.insert(
                ign,
                VlrPlayerPerfCounts {
                    clutches,
                    plants,
                    defuses,
                },
            );
        }

        if !players_map.is_empty() {
            result.insert(game_id.clone(), players_map);
        }
    }

    result
}

pub fn parse_vlr_player_portrait_url(html: &str) -> Option<String> {
    let raw = PORTRAIT_RE.captures(html)?.get(1)?.as_str();
    let url = normalize_url(Some(raw))?;
    let lower = url.to_ascii_lowercase();
    if lower.contains("/img/base/ph/") || lower.contains("sil.png") {
        return None;
    }
    Some(url)
}

pub fn apply_vlr_advanced_stats(
    series: &mut ValorantSeriesSummary,
    perf_map: &HashMap<String, HashMap<String, VlrPlayerPerfCounts>>,
    econ_map: &HashMap<String, VlrEconomyCounts>,
) {
    for map in &mut series.maps {
        if let Some(econ) = econ_map.get(&map.game_id) {
            map.team_stats.team_a_thrifties = Some(econ.team_a_thrifties);
            map.team_stats.team_b_thrifties = Some(econ.team_b_thrifties);
        }

        if let Some(perf) = perf_map.get(&map.game_id) {
            let mut team_a_clutches = 0i64;
            let mut team_a_plants = 0i64;
            let mut team_a_defuses = 0i64;
            for p in &map.team_a_players {
                if let Some(adv) = perf.get(&p.ign.to_lowercase()) {
                    team_a_clutches += adv.clutches;
                    team_a_plants += adv.plants;
                    team_a_defuses += adv.defuses;
                }
            }

            let mut team_b_clutches = 0i64;
            let mut team_b_plants = 0i64;
            let mut team_b_defuses = 0i64;
            for p in &map.team_b_players {
                if let Some(adv) = perf.get(&p.ign.to_lowercase()) {
                    team_b_clutches += adv.clutches;
                    team_b_plants += adv.plants;
                    team_b_defuses += adv.defuses;
                }
            }

            let defused_by_b = if !map.rounds.is_empty() {
                map.rounds
                    .iter()
                    .filter(|r| {
                        r.winner_side == ValorantTeamSide::B
                            && r.method == ValorantRoundMethod::Defuse
                    })
                    .count() as i64
            } else {
                team_b_defuses
            };
            let defused_by_a = if !map.rounds.is_empty() {
                map.rounds
                    .iter()
                    .filter(|r| {
                        r.winner_side == ValorantTeamSide::A
                            && r.method == ValorantRoundMethod::Defuse
                    })
                    .count() as i64
            } else {
                team_a_defuses
            };

            map.team_stats.team_a_clutches = Some(team_a_clutches);
            map.team_stats.team_b_clutches = Some(team_b_clutches);
            map.team_stats.team_a_plants = Some(team_a_plants);
            map.team_stats.team_b_plants = Some(team_b_plants);
            map.team_stats.team_a_post_plant_wins = Some(
                (team_a_plants - defused_by_b)
                    .min(map.team_a_attack.unwrap_or(team_a_plants))
                    .max(0),
            );
            map.team_stats.team_b_post_plant_wins = Some(
                (team_b_plants - defused_by_a)
                    .min(map.team_b_attack.unwrap_or(team_b_plants))
                    .max(0),
            );
        }
    }
}

pub async fn fetch_vlr_player_portrait_url(
    vlr_profile_path: Option<&str>,
    vlr_client: Option<&dyn HttpClient>,
) -> Option<String> {
    let path = vlr_profile_path?;
    if !path.starts_with("/player/") {
        return None;
    }

    let use_cache = vlr_client.is_none();
    if use_cache {
        let mut cache = VLR_PORTRAIT_CACHE.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(cached) = cache.map.get(path).cloned() {
            cache.order.retain(|k| k != path);
            cache.order.push_back(path.to_owned());
            return cached;
        }
    }

    let url = format!("{VLR_BASE_URL}{path}");
    let opts = FetchOptions::default().with_header("User-Agent", VLR_USER_AGENT);
    let html = match vlr_client {
        Some(client) => client.fetch_text(&url, opts).await.ok(),
        None => default_http_client().fetch_text(&url, opts).await.ok(),
    };
    let portrait_url = html.as_deref().and_then(parse_vlr_player_portrait_url);

    if use_cache {
        let mut cache = VLR_PORTRAIT_CACHE.lock().unwrap_or_else(|p| p.into_inner());
        if !cache.map.contains_key(path) && cache.map.len() >= MAX_PORTRAIT_CACHE_ENTRIES {
            if let Some(oldest) = cache.order.pop_front() {
                cache.map.remove(&oldest);
            }
        }
        cache.order.retain(|k| k != path);
        cache.order.push_back(path.to_owned());
        cache.map.insert(path.to_owned(), portrait_url.clone());
    }

    portrait_url
}

fn parse_half(block: Option<&str>, re: &Regex) -> Option<i64> {
    let block = block?;
    re.captures(block)?.get(1)?.as_str().parse::<i64>().ok()
}

pub fn parse_vlr_match_html(html: &str, options: &ParseVlrMatchOptions) -> ValorantSeriesSummary {
    let header_chunk = match html.find("match-header-vs") {
        Some(idx) => slice_bytes_safe(html, idx, idx + 3000),
        None => slice_bytes_safe(html, 0, 3000),
    };

    let team_names: Vec<String> = WF_TITLE_MED_RE
        .captures_iter(header_chunk)
        .filter_map(|c| c.get(1).map(|m| strip_tags(m.as_str())))
        .collect();
    let team_a_name = team_names
        .first()
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| "Team A".to_owned());
    let team_b_name = team_names
        .get(1)
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| "Team B".to_owned());

    let logos: Vec<Option<String>> = OWCDN_LOGO_RE
        .captures_iter(header_chunk)
        .filter_map(|c| c.get(1).map(|m| normalize_url(Some(m.as_str()))))
        .collect();
    let team_a_logo = logos.first().cloned().flatten();
    let team_b_logo = logos.get(1).cloned().flatten();

    let tournament_name = match options.tournament_name.clone() {
        Some(name) => name,
        None => {
            let title_parts: Vec<String> = TITLE_TAG_RE
                .captures(html)
                .and_then(|c| c.get(1))
                .map(|m| {
                    strip_tags(m.as_str())
                        .split('|')
                        .map(|s| s.trim().to_owned())
                        .collect()
                })
                .unwrap_or_default();
            if title_parts.len() >= 2 {
                let joined = title_parts[1..title_parts.len() - 1].join(" — ");
                TITLE_SUFFIX_RE.replace(&joined, "").into_owned()
            } else {
                "Valorant Match".to_owned()
            }
        }
    };

    let scheduled_start_utc = options.scheduled_start_utc.clone().unwrap_or_else(|| {
        DATA_UTC_TS_RE
            .captures(html)
            .and_then(|c| Some(format!("{}T{}Z", c.get(1)?.as_str(), c.get(2)?.as_str())))
            .unwrap_or_else(|| format_iso_ms(0))
    });

    let best_of = BO_NOTE_RE
        .captures(header_chunk)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<u32>().ok())
        .unwrap_or(3);

    let is_final = FINAL_NOTE_RE.is_match(header_chunk);
    let score_chunk = match header_chunk.find("sp-hide") {
        Some(idx) => slice_bytes_safe(header_chunk, idx, idx + 400),
        None => "",
    };
    let score_spans: Vec<String> = SCORE_SPAN_RE
        .captures_iter(score_chunk)
        .filter_map(|c| c.get(1).map(|m| strip_tags(m.as_str())))
        .collect();
    let team_a_wins = parse_int_safe(score_spans.first().map(String::as_str), 0);
    let team_b_wins = parse_int_safe(score_spans.get(1).map(String::as_str), 0);

    let veto = VETO_NOTE_RE
        .captures(header_chunk)
        .and_then(|c| c.get(1))
        .map(|m| strip_tags(m.as_str()));

    let mut game_names_by_id = HashMap::new();
    for caps in NAV_GAME_RE.captures_iter(html) {
        let (Some(id), Some(raw_label)) = (caps.get(1), caps.get(2)) else {
            continue;
        };
        let stripped = strip_tags(raw_label.as_str());
        let label = NAV_LEADING_NUM_RE.replace(&stripped, "").into_owned();
        if !label.is_empty() {
            game_names_by_id.insert(id.as_str().to_owned(), label);
        }
    }

    let game_matches: Vec<(String, usize)> = GAME_DIV_RE
        .captures_iter(html)
        .filter_map(|c| {
            let full = c.get(0)?;
            let id = c.get(1)?.as_str().to_owned();
            Some((id, full.start()))
        })
        .collect();

    let mut maps = Vec::new();
    for (i, (game_id, start)) in game_matches.iter().enumerate() {
        let next_start = game_matches.get(i + 1).map_or(html.len(), |(_, s)| *s);
        let chunk = &html[*start..next_start];
        let map_header = match chunk.find("vlr-rounds") {
            Some(idx) if idx > 0 => &chunk[..idx],
            _ => slice_bytes_safe(chunk, 0, 2200),
        };

        let scores: Vec<(String, String)> = MAP_SCORE_RE
            .captures_iter(map_header)
            .map(|c| {
                let cls = c.get(1).map_or("", |m| m.as_str()).to_owned();
                let txt = c.get(2).map_or("", |m| m.as_str());
                (cls, strip_tags(txt))
            })
            .collect();
        let team_a_score = parse_int_safe(scores.first().map(|(_, s)| s.as_str()), 0);
        let team_b_score = parse_int_safe(scores.get(1).map(|(_, s)| s.as_str()), 0);
        let a_win_class = scores
            .first()
            .is_some_and(|(cls, _)| MOD_WIN_RE.is_match(cls));
        let b_win_class = scores
            .get(1)
            .is_some_and(|(cls, _)| MOD_WIN_RE.is_match(cls));

        let team_header_blocks: Vec<&str> = TEAM_HDR_SPLIT_RE.split(map_header).skip(1).collect();

        let map_name_inner = MAP_NAME_DIV_RE
            .captures(map_header)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str());
        let raw_map_text = map_name_inner
            .map(strip_tags)
            .or_else(|| game_names_by_id.get(game_id).cloned())
            .unwrap_or_else(|| format!("Map {}", i + 1));
        let picked_by = map_name_inner.and_then(|inner| {
            let caps = PICKED_SPAN_RE.captures(inner)?;
            match caps.get(1).map(|m| m.as_str()) {
                Some("mod-1") => Some(ValorantPickedBy::A),
                Some("mod-2") => Some(ValorantPickedBy::B),
                _ => Some(ValorantPickedBy::Decider),
            }
        });
        let cleaned_map_name = PICK_WORD_RE.replace(&raw_map_text, "");
        let map_name = {
            let trimmed = cleaned_map_name.trim();
            if trimmed.is_empty() {
                format!("Map {}", i + 1)
            } else {
                trimmed.to_owned()
            }
        };

        let duration = MAP_DURATION_RE
            .captures(map_header)
            .and_then(|c| c.get(1))
            .map(|m| strip_tags(m.as_str()))
            .filter(|s| !s.is_empty());

        let rounds = parse_rounds_from_chunk(chunk);
        let mut ovw_tables = OVW_TABLE_SPLIT_RE.split(chunk).skip(1);
        let team_a_players = ovw_tables
            .next()
            .map(|t| parse_player_rows_from_table(t, ValorantTeamSide::A))
            .unwrap_or_default();
        let team_b_players = ovw_tables
            .next()
            .map(|t| parse_player_rows_from_table(t, ValorantTeamSide::B))
            .unwrap_or_default();

        let winner_side = if a_win_class {
            Some(ValorantTeamSide::A)
        } else if b_win_class {
            Some(ValorantTeamSide::B)
        } else if team_a_score > team_b_score {
            Some(ValorantTeamSide::A)
        } else if team_b_score > team_a_score {
            Some(ValorantTeamSide::B)
        } else {
            None
        };

        let team_a_first_kills = team_a_players.iter().map(|p| p.first_kills).sum();
        let team_b_first_kills = team_b_players.iter().map(|p| p.first_kills).sum();

        maps.push(ValorantMapSummary {
            map_number: (i + 1) as u32,
            game_id: game_id.clone(),
            map_name,
            picked_by,
            duration,
            team_a_score,
            team_b_score,
            team_a_attack: parse_half(team_header_blocks.first().copied(), &MOD_T_HALF_RE),
            team_a_defense: parse_half(team_header_blocks.first().copied(), &MOD_CT_HALF_RE),
            team_b_attack: parse_half(team_header_blocks.get(1).copied(), &MOD_T_HALF_RE),
            team_b_defense: parse_half(team_header_blocks.get(1).copied(), &MOD_CT_HALF_RE),
            winner_side,
            rounds,
            team_a_players,
            team_b_players,
            team_stats: ValorantMapTeamStats {
                team_a_first_kills,
                team_b_first_kills,
                ..ValorantMapTeamStats::default()
            },
        });
    }

    let team_a_meta = resolve_valorant_team(&team_a_name);
    let team_b_meta = resolve_valorant_team(&team_b_name);
    let needed_wins = best_of.div_ceil(2) as i64;
    let completed = is_final || team_a_wins >= needed_wins || team_b_wins >= needed_wins;

    let team_a = ValorantTeamSummaryInfo {
        id: canonicalize_valorant_team_id(&team_a_name),
        name: team_a_name.clone(),
        code: team_a_meta
            .map(|m| m.code.to_owned())
            .unwrap_or_else(|| take_chars(&team_a_name, 4).to_uppercase()),
        logo_url: team_a_logo,
        map_wins: team_a_wins,
        winner: completed && team_a_wins > team_b_wins,
    };
    let team_b = ValorantTeamSummaryInfo {
        id: canonicalize_valorant_team_id(&team_b_name),
        name: team_b_name.clone(),
        code: team_b_meta
            .map(|m| m.code.to_owned())
            .unwrap_or_else(|| take_chars(&team_b_name, 4).to_uppercase()),
        logo_url: team_b_logo,
        map_wins: team_b_wins,
        winner: completed && team_b_wins > team_a_wins,
    };

    let mvp = compute_valorant_series_mvp(completed, &team_a, &team_b, &maps);

    ValorantSeriesSummary {
        match_id: options.match_id.clone(),
        source: ValorantSeriesSource::Vlr,
        tournament_name,
        scheduled_start_utc,
        best_of,
        completed,
        veto,
        team_a,
        team_b,
        maps,
        mvp,
    }
}

fn take_chars(s: &str, count: usize) -> &str {
    match s.char_indices().nth(count) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

async fn resolve_vlr_match_path(
    team_a_id: Option<&str>,
    team_b_id: Option<&str>,
    vlr_client: &dyn HttpClient,
) -> Option<String> {
    let vlr_a = team_a_id.and_then(get_vlr_team_id)?;
    let vlr_b = team_b_id.and_then(get_vlr_team_id);

    let url = format!("{VLR_BASE_URL}/team/matches/{vlr_a}/?group=completed");
    let html = vlr_client
        .fetch_text(
            &url,
            FetchOptions::default().with_header("User-Agent", VLR_USER_AGENT),
        )
        .await
        .ok()?;

    let opp_alias = team_b_id.and_then(resolve_valorant_team);
    let opp_terms: Vec<String> = match opp_alias {
        Some(alias) => {
            let mut terms = vec![alias.display_name.to_lowercase(), alias.code.to_lowercase()];
            terms.extend(alias.aliases.iter().map(|a| a.to_lowercase()));
            terms
        }
        None => Vec::new(),
    };

    let urls: Vec<String> = MATCH_LINK_RE
        .captures_iter(&html)
        .filter_map(|c| c.get(1).map(|m| m.as_str().to_owned()))
        .take(25)
        .collect();
    if opp_terms.is_empty() && vlr_b.is_none() {
        return urls.into_iter().next();
    }

    for rel in urls {
        let slug = rel.to_lowercase().replace('-', " ");
        if opp_terms
            .iter()
            .any(|term| term.chars().count() >= 2 && slug.contains(term.as_str()))
        {
            return Some(rel);
        }
    }
    None
}

async fn enrich_series_with_advanced_stats(
    series: &mut ValorantSeriesSummary,
    vlr_base: &str,
    vlr_client: &dyn HttpClient,
    portrait_client: Option<&dyn HttpClient>,
) {
    let perf_url = format!("{vlr_base}/?tab=performance");
    let econ_url = format!("{vlr_base}/?tab=economy");
    let perf_opts = FetchOptions::default().with_header("User-Agent", VLR_USER_AGENT);
    let econ_opts = FetchOptions::default().with_header("User-Agent", VLR_USER_AGENT);
    let (perf_res, econ_res) = tokio::join!(
        vlr_client.fetch_text(&perf_url, perf_opts),
        vlr_client.fetch_text(&econ_url, econ_opts)
    );
    let perf_map = perf_res
        .ok()
        .map(|h| parse_vlr_performance_html(&h))
        .unwrap_or_default();
    let econ_map = econ_res
        .ok()
        .map(|h| parse_vlr_economy_html(&h))
        .unwrap_or_default();
    apply_vlr_advanced_stats(series, &perf_map, &econ_map);

    let profile_path = series.mvp.as_ref().and_then(|m| m.vlr_profile_path.clone());
    if let Some(profile_path) = profile_path {
        let portrait = fetch_vlr_player_portrait_url(Some(&profile_path), portrait_client).await;
        if let Some(mvp) = series.mvp.as_mut() {
            mvp.portrait_url = portrait;
        }
    }
}

pub async fn fetch_valorant_series_summary(
    options: &FetchValorantSeriesOptions,
) -> Result<ValorantSeriesSummary, BoxError> {
    let riot_client: &dyn HttpClient = match options.riot_client.as_deref() {
        Some(c) => c,
        None => default_http_client(),
    };
    let vlr_client: &dyn HttpClient = match options.vlr_client.as_deref() {
        Some(c) => c,
        None => default_http_client(),
    };

    let direct_vlr_id = options
        .vlr_match_id
        .as_deref()
        .or_else(|| options.match_id.strip_prefix("vlr:").map(str::trim));
    if let Some(vlr_id) = direct_vlr_id {
        if DIGITS_ONLY_RE.is_match(vlr_id) {
            let vlr_base = format!("{VLR_BASE_URL}/{vlr_id}");
            let html = vlr_client
                .fetch_text(
                    &vlr_base,
                    FetchOptions::default().with_header("User-Agent", VLR_USER_AGENT),
                )
                .await?;
            let mut series = parse_vlr_match_html(
                &html,
                &ParseVlrMatchOptions {
                    match_id: options.match_id.clone(),
                    tournament_name: options.tournament_name.clone(),
                    scheduled_start_utc: options.scheduled_start_utc.clone(),
                },
            );
            if !options.for_living_card && !series.maps.is_empty() {
                enrich_series_with_advanced_stats(
                    &mut series,
                    &vlr_base,
                    vlr_client,
                    options.vlr_client.as_deref(),
                )
                .await;
            }
            return Ok(series);
        }
    }

    let api_key = options
        .riot_api_key
        .as_deref()
        .unwrap_or(DEFAULT_RIOT_VAL_API_KEY);
    let encoded_id = percent_encoding::utf8_percent_encode(
        &options.match_id,
        percent_encoding::NON_ALPHANUMERIC,
    );
    let riot_url =
        format!("{RIOT_VAL_API_BASE}/getEventDetails?hl=en-US&sport=val&id={encoded_id}");
    let raw = riot_client
        .fetch_json(
            &riot_url,
            FetchOptions::default().with_header("x-api-key", api_key),
        )
        .await?;
    let parsed: RiotEventDetailsResponse = serde_json::from_value(raw)?;
    let ev = parsed.data.event;
    let match_info = ev.match_info.as_ref();
    let t_a = match_info.and_then(|m| m.teams.first());
    let t_b = match_info.and_then(|m| m.teams.get(1));
    let best_of = match_info
        .and_then(|m| m.strategy.as_ref())
        .and_then(|s| s.count)
        .unwrap_or(3);
    let wins_a = t_a
        .and_then(|t| t.result.as_ref())
        .and_then(|r| r.game_wins)
        .unwrap_or(0);
    let wins_b = t_b
        .and_then(|t| t.result.as_ref())
        .and_then(|r| r.game_wins)
        .unwrap_or(0);
    let needed = best_of.div_ceil(2) as i64;
    let games = match_info.map(|m| m.games.as_slice()).unwrap_or(&[]);
    let completed = wins_a >= needed
        || wins_b >= needed
        || (!games.is_empty() && games.iter().all(|g| g.state == "completed"));

    let team_a = ValorantTeamSummaryInfo {
        id: canonicalize_valorant_team_id(
            t_a.map(|t| t.id.as_str())
                .or(options.team_a_id.as_deref())
                .unwrap_or("team-a"),
        ),
        name: t_a
            .map(|t| t.name.clone())
            .or_else(|| options.team_a_name.clone())
            .unwrap_or_else(|| "Team A".to_owned()),
        code: t_a.map_or_else(|| "TMA".to_owned(), |t| t.code.clone()),
        logo_url: normalize_url(t_a.and_then(|t| t.image.as_deref())),
        map_wins: wins_a,
        winner: completed && wins_a > wins_b,
    };
    let team_b = ValorantTeamSummaryInfo {
        id: canonicalize_valorant_team_id(
            t_b.map(|t| t.id.as_str())
                .or(options.team_b_id.as_deref())
                .unwrap_or("team-b"),
        ),
        name: t_b
            .map(|t| t.name.clone())
            .or_else(|| options.team_b_name.clone())
            .unwrap_or_else(|| "Team B".to_owned()),
        code: t_b.map_or_else(|| "TMB".to_owned(), |t| t.code.clone()),
        logo_url: normalize_url(t_b.and_then(|t| t.image.as_deref())),
        map_wins: wins_b,
        winner: completed && wins_b > wins_a,
    };

    let league_name = ev.league.as_ref().and_then(|l| l.name.clone());
    if let Some(vlr_rel) =
        resolve_vlr_match_path(Some(&team_a.id), Some(&team_b.id), vlr_client).await
    {
        let html = vlr_client
            .fetch_text(
                &format!("{VLR_BASE_URL}{vlr_rel}"),
                FetchOptions::default().with_header("User-Agent", VLR_USER_AGENT),
            )
            .await
            .ok();
        if let Some(html) = html {
            let enriched = parse_vlr_match_html(
                &html,
                &ParseVlrMatchOptions {
                    match_id: options.match_id.clone(),
                    tournament_name: options
                        .tournament_name
                        .clone()
                        .or_else(|| league_name.clone())
                        .or_else(|| Some("VCT".to_owned())),
                    scheduled_start_utc: options.scheduled_start_utc.clone(),
                },
            );
            let same_order = enriched.team_a.id == team_a.id && enriched.team_b.id == team_b.id;
            let swapped = enriched.team_a.id == team_b.id && enriched.team_b.id == team_a.id;
            if same_order || swapped {
                let mvp = compute_valorant_series_mvp(
                    completed,
                    &enriched.team_a,
                    &enriched.team_b,
                    &enriched.maps,
                );
                let mut series = ValorantSeriesSummary {
                    source: ValorantSeriesSource::Hybrid,
                    best_of,
                    completed,
                    mvp,
                    ..enriched
                };
                if !options.for_living_card && !series.maps.is_empty() {
                    let vlr_base = format!("{VLR_BASE_URL}{}", vlr_rel.trim_end_matches('/'));
                    enrich_series_with_advanced_stats(
                        &mut series,
                        &vlr_base,
                        vlr_client,
                        options.vlr_client.as_deref(),
                    )
                    .await;
                }
                return Ok(series);
            }
        }
    }

    Ok(ValorantSeriesSummary {
        match_id: options.match_id.clone(),
        source: ValorantSeriesSource::Riot,
        tournament_name: options
            .tournament_name
            .clone()
            .or(league_name)
            .unwrap_or_else(|| "VCT".to_owned()),
        scheduled_start_utc: options
            .scheduled_start_utc
            .clone()
            .unwrap_or_else(|| format_iso_ms(0)),
        best_of,
        completed,
        veto: None,
        team_a,
        team_b,
        maps: Vec::new(),
        mvp: None,
    })
}
