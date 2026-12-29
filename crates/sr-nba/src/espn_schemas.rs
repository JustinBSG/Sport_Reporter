//! Shared ESPN scoreboard and summary response structs matching `src/providers/espn/schemas.ts`.

use std::fmt;

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

/// Matches JavaScript's `encodeURIComponent` unreserved set: `A-Z a-z 0-9 - _ . ! ~ * ' ( )`.
const JS_ENCODE_URI_COMPONENT_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

pub(crate) fn encode_uri_component(raw: &str) -> String {
    utf8_percent_encode(raw, JS_ENCODE_URI_COMPONENT_SET).to_string()
}

/// Matches JS `Math.round(x)` (`Math.floor(x + 0.5)`).
pub(crate) fn js_round(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

/// Matches JS `Number.parseInt(raw, 10)` for leading base-10 integer tokens.
pub(crate) fn parse_int_js(raw: Option<&str>, fallback: i64) -> i64 {
    let Some(raw) = raw else {
        return fallback;
    };
    let trimmed = raw.trim_start();
    if trimmed.is_empty() {
        return fallback;
    }
    let bytes = trimmed.as_bytes();
    let mut idx = 0usize;
    if matches!(bytes[0], b'+' | b'-') {
        idx = 1;
    }
    let digits_start = idx;
    while idx < bytes.len() && bytes[idx].is_ascii_digit() {
        idx += 1;
    }
    if idx == digits_start {
        return fallback;
    }
    trimmed[..idx].parse::<i64>().unwrap_or(fallback)
}

/// Matches JS `Number.parseFloat(raw)` for leading floating-point tokens.
pub(crate) fn parse_float_js(raw: Option<&str>, fallback: f64) -> f64 {
    let Some(raw) = raw else {
        return fallback;
    };
    let trimmed = raw.trim_start();
    if trimmed.is_empty() {
        return fallback;
    }
    let bytes = trimmed.as_bytes();
    let mut idx = 0usize;
    if matches!(bytes[0], b'+' | b'-') {
        idx = 1;
    }
    let mut has_digits = false;
    while idx < bytes.len() && bytes[idx].is_ascii_digit() {
        has_digits = true;
        idx += 1;
    }
    if idx < bytes.len() && bytes[idx] == b'.' {
        idx += 1;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            has_digits = true;
            idx += 1;
        }
    }
    if !has_digits {
        return fallback;
    }
    let mantissa_end = idx;
    if idx < bytes.len() && matches!(bytes[idx], b'e' | b'E') {
        let mut exp_idx = idx + 1;
        if exp_idx < bytes.len() && matches!(bytes[exp_idx], b'+' | b'-') {
            exp_idx += 1;
        }
        let exp_digits_start = exp_idx;
        while exp_idx < bytes.len() && bytes[exp_idx].is_ascii_digit() {
            exp_idx += 1;
        }
        if exp_idx > exp_digits_start {
            idx = exp_idx;
        } else {
            idx = mantissa_end;
        }
    }
    trimmed[..idx]
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| if v == 0.0 { 0.0 } else { v })
        .unwrap_or(fallback)
}

/// Union matching Zod's `z.union([z.string(), z.number()])`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StringOrNumber {
    String(String),
    Number(f64),
}

impl StringOrNumber {
    pub fn as_string_value(&self) -> String {
        match self {
            Self::String(s) => s.clone(),
            Self::Number(n) => format_js_number(*n),
        }
    }
}

fn format_js_number(n: f64) -> String {
    if n == 0.0 {
        "0".to_owned()
    } else if n.is_finite() && n.fract() == 0.0 && n.abs() < (i64::MAX as f64) {
        (n as i64).to_string()
    } else {
        n.to_string()
    }
}

pub(crate) fn deserialize_string_value<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    struct StringOrNumberVisitor;

    impl<'de> Visitor<'de> for StringOrNumberVisitor {
        type Value = String;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a string or number")
        }

        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.to_owned())
        }

        fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
            Ok(v)
        }

        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }

        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }

        fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            Ok(format_js_number(v))
        }
    }

    deserializer.deserialize_any(StringOrNumberVisitor)
}

pub(crate) fn deserialize_optional_string_value<'de, D>(
    deserializer: D,
) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OptStrOrNum {
        Str(String),
        Num(f64),
    }

    let opt = Option::<OptStrOrNum>::deserialize(deserializer)?;
    Ok(opt.map(|v| match v {
        OptStrOrNum::Str(s) => s,
        OptStrOrNum::Num(n) => format_js_number(n),
    }))
}

pub(crate) fn deserialize_string_value_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let items = Option::<Vec<StringOrNumber>>::deserialize(deserializer)?;
    Ok(items
        .unwrap_or_default()
        .into_iter()
        .map(|v| v.as_string_value())
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EspnHomeAway {
    Home,
    Away,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EspnStatusState {
    Pre,
    In,
    Post,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnCompetitorTeam {
    #[serde(deserialize_with = "deserialize_string_value")]
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub abbreviation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnCompetitor {
    pub home_away: EspnHomeAway,
    #[serde(default)]
    pub winner: Option<bool>,
    #[serde(default)]
    pub score: Option<StringOrNumber>,
    pub team: EspnCompetitorTeam,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EspnStatusType {
    pub name: String,
    pub state: EspnStatusState,
    #[serde(default)]
    pub completed: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EspnNote {
    #[serde(default)]
    pub headline: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnEventStatus {
    #[serde(default)]
    pub period: Option<u64>,
    #[serde(default)]
    pub display_clock: Option<String>,
    #[serde(rename = "type")]
    pub status_type: EspnStatusType,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EspnEventCompetition {
    pub competitors: Vec<EspnCompetitor>,
    #[serde(default)]
    pub notes: Option<Vec<EspnNote>>,
    #[serde(default)]
    pub status: Option<EspnEventStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EspnEvent {
    #[serde(deserialize_with = "deserialize_string_value")]
    pub id: String,
    pub date: String,
    #[serde(default)]
    pub name: Option<String>,
    pub status: EspnEventStatus,
    pub competitions: Vec<EspnEventCompetition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EspnLeagueMeta {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub abbreviation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EspnScoreboard {
    #[serde(default)]
    pub leagues: Option<Vec<EspnLeagueMeta>>,
    #[serde(default)]
    pub events: Vec<EspnEvent>,
}

impl EspnScoreboard {
    /// Validates Zod's `competitions.min(1)` and `competitors.min(2)` constraints.
    pub fn validate(&self) -> Result<(), String> {
        for (idx, event) in self.events.iter().enumerate() {
            if event.competitions.is_empty() {
                return Err(format!(
                    "Invalid ESPN scoreboard event[{idx}]: competitions must contain at least 1 item"
                ));
            }
            for (comp_idx, comp) in event.competitions.iter().enumerate() {
                if comp.competitors.len() < 2 {
                    return Err(format!(
                        "Invalid ESPN scoreboard event[{idx}].competitions[{comp_idx}]: competitors must contain at least 2 items"
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EspnPosition {
    #[serde(default)]
    pub abbreviation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnBoxscoreAthleteInfo {
    pub display_name: String,
    #[serde(default)]
    pub position: Option<EspnPosition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EspnBoxscoreAthlete {
    #[serde(default)]
    pub starter: Option<bool>,
    pub athlete: EspnBoxscoreAthleteInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EspnBoxscoreStatGroup {
    #[serde(default)]
    pub athletes: Vec<EspnBoxscoreAthlete>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnSummaryTeam {
    #[serde(deserialize_with = "deserialize_string_value")]
    pub id: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EspnBoxscoreTeamPlayers {
    pub team: EspnSummaryTeam,
    #[serde(default)]
    pub statistics: Vec<EspnBoxscoreStatGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EspnBoxscore {
    #[serde(default)]
    pub players: Option<Vec<EspnBoxscoreTeamPlayers>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnSoccerAthleteInfo {
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EspnSoccerRosterEntry {
    #[serde(default)]
    pub starter: Option<bool>,
    pub athlete: EspnSoccerAthleteInfo,
    #[serde(default)]
    pub position: Option<EspnPosition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnSoccerTeamRoster {
    #[serde(default)]
    pub home_away: Option<EspnHomeAway>,
    pub team: EspnSummaryTeam,
    #[serde(default)]
    pub formation: Option<String>,
    #[serde(default)]
    pub roster: Option<Vec<EspnSoccerRosterEntry>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EspnSummary {
    #[serde(default)]
    pub boxscore: Option<EspnBoxscore>,
    #[serde(default)]
    pub rosters: Option<Vec<EspnSoccerTeamRoster>>,
}
