//! Shared ESPN JSON schemas and JS-compatible numeric/string helpers matching
//! `src/providers/espn/schemas.ts`.

use serde::{de, Deserialize, Deserializer};

/// Equivalent to JavaScript `Math.round(x)` (half toward `+∞`).
#[inline]
pub(crate) fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// Equivalent to JavaScript `Number.parseInt(raw, 10)` returning `None` on NaN.
pub(crate) fn js_parse_int(raw: &str) -> Option<i64> {
    let s = raw.trim_start();
    if s.is_empty() {
        return None;
    }
    let (neg, rest) = if let Some(r) = s.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = s.strip_prefix('+') {
        (false, r)
    } else {
        (false, s)
    };
    let digits_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_len == 0 {
        return None;
    }
    let digits = &rest[..digits_len];
    let parsed = if neg {
        format!("-{digits}").parse::<i64>().ok()?
    } else {
        digits.parse::<i64>().ok()?
    };
    Some(parsed)
}

/// Equivalent to JavaScript `Number.parseFloat(raw)` returning `None` on NaN.
pub(crate) fn js_parse_float(raw: &str) -> Option<f64> {
    let s = raw.trim_start();
    if s.is_empty() {
        return None;
    }
    let bytes = s.as_bytes();
    let mut i = 0;
    if bytes[i] == b'+' || bytes[i] == b'-' {
        i += 1;
    }
    let mut saw_digit = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        saw_digit = true;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            saw_digit = true;
            i += 1;
        }
    }
    if !saw_digit {
        return None;
    }
    let mut end = i;
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            end = j;
        }
    }
    let num = s[..end].parse::<f64>().ok()?;
    num.is_finite().then_some(num)
}

/// Formats a finite `f64` like JS `String(n)` (drops `.0` for exact integers).
pub(crate) fn format_js_number(val: f64) -> String {
    if val.is_finite() && val.fract() == 0.0 && val >= i64::MIN as f64 && val <= i64::MAX as f64 {
        format!("{}", val as i64)
    } else {
        val.to_string()
    }
}

/// Rounds to `decimals` places using JS `Number(val.toFixed(decimals))` semantics.
pub(crate) fn round_to_decimals(val: f64, decimals: usize) -> f64 {
    format!("{val:.decimals$}").parse::<f64>().unwrap_or(val)
}

/// Formats an integer with US thousands separators (matching `toLocaleString('en-US')`).
pub(crate) fn format_with_commas(n: i64) -> String {
    let neg = n < 0;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + usize::from(neg));
    if neg {
        out.push('-');
    }
    let len = digits.len();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Slices a UTF-8 string to at most `max_units` UTF-16 code units without splitting characters.
pub(crate) fn slice_utf16(s: &str, max_units: usize) -> &str {
    let mut units = 0usize;
    let mut end = 0usize;
    for (idx, ch) in s.char_indices() {
        let ch_units = ch.len_utf16();
        if units + ch_units > max_units {
            return &s[..idx];
        }
        units += ch_units;
        end = idx + ch.len_utf8();
    }
    &s[..end]
}

#[derive(Debug, Clone, PartialEq)]
pub enum StringOrNumber {
    String(String),
    Number(f64),
}

impl StringOrNumber {
    pub fn as_id_string(&self) -> String {
        match self {
            Self::String(s) => s.clone(),
            Self::Number(n) => format_js_number(*n),
        }
    }

    pub fn parse_score(&self) -> i64 {
        match self {
            Self::Number(n) => {
                if n.is_finite() {
                    *n as i64
                } else {
                    0
                }
            }
            Self::String(s) => js_parse_int(s).unwrap_or(0),
        }
    }

    pub fn parse_f64(&self, fallback: f64) -> f64 {
        match self {
            Self::Number(n) => {
                if n.is_finite() {
                    *n
                } else {
                    fallback
                }
            }
            Self::String(s) => js_parse_float(s).unwrap_or(fallback),
        }
    }
}

impl<'de> Deserialize<'de> for StringOrNumber {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Visitor;
        impl de::Visitor<'_> for Visitor {
            type Value = StringOrNumber;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a string or finite number")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(StringOrNumber::String(v.to_owned()))
            }

            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                Ok(StringOrNumber::String(v))
            }

            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(StringOrNumber::Number(v as f64))
            }

            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
                Ok(StringOrNumber::Number(v as f64))
            }

            fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
                Ok(StringOrNumber::Number(v))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

pub(crate) fn deserialize_string_value<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(StringOrNumber::deserialize(deserializer)?.as_id_string())
}

pub(crate) fn deserialize_optional_string_value<'de, D>(
    deserializer: D,
) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<StringOrNumber>::deserialize(deserializer)?;
    Ok(opt.map(|v| v.as_id_string()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EspnHomeAway {
    Home,
    Away,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EspnStatusState {
    Pre,
    In,
    Post,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnCompetitorTeam {
    #[serde(deserialize_with = "deserialize_string_value")]
    pub id: String,
    pub display_name: String,
    pub abbreviation: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnCompetitor {
    pub home_away: EspnHomeAway,
    pub winner: Option<bool>,
    pub score: Option<StringOrNumber>,
    pub team: EspnCompetitorTeam,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnStatusType {
    pub name: String,
    pub state: EspnStatusState,
    pub completed: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnNote {
    pub headline: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnEventStatus {
    pub period: Option<u64>,
    pub display_clock: Option<String>,
    #[serde(rename = "type")]
    pub status_type: EspnStatusType,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnCompetition {
    pub competitors: Vec<EspnCompetitor>,
    pub notes: Option<Vec<EspnNote>>,
    pub status: Option<EspnEventStatus>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnEvent {
    #[serde(deserialize_with = "deserialize_string_value")]
    pub id: String,
    pub date: String,
    pub name: Option<String>,
    pub status: EspnEventStatus,
    pub competitions: Vec<EspnCompetition>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnLeagueMeta {
    pub name: Option<String>,
    pub abbreviation: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnScoreboard {
    pub leagues: Option<Vec<EspnLeagueMeta>>,
    #[serde(default)]
    pub events: Vec<EspnEvent>,
}

impl EspnScoreboard {
    /// Validates Zod minimum-length invariants (`competitions.min(1)`, `competitors.min(2)`).
    pub fn validate(&self) -> Result<(), String> {
        for (i, event) in self.events.iter().enumerate() {
            if event.competitions.is_empty() {
                return Err(format!(
                    "Invalid ESPN scoreboard event[{i}]: expected at least 1 competition"
                ));
            }
            for (j, comp) in event.competitions.iter().enumerate() {
                if comp.competitors.len() < 2 {
                    return Err(format!(
                        "Invalid ESPN scoreboard event[{i}].competitions[{j}]: expected at least 2 competitors"
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnPositionRef {
    pub abbreviation: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnAthleteName {
    pub display_name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnSoccerRosterEntry {
    pub starter: Option<bool>,
    pub athlete: EspnAthleteName,
    pub position: Option<EspnPositionRef>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnRosterTeamRef {
    #[serde(deserialize_with = "deserialize_string_value")]
    pub id: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnSoccerTeamRoster {
    pub home_away: Option<EspnHomeAway>,
    pub team: EspnRosterTeamRef,
    pub formation: Option<String>,
    pub roster: Option<Vec<EspnSoccerRosterEntry>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EspnSummary {
    pub rosters: Option<Vec<EspnSoccerTeamRoster>>,
}
