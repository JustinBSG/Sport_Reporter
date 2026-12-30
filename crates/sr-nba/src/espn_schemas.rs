//! Shared ESPN scoreboard and summary response structs matching `src/providers/espn/schemas.ts`.

use std::borrow::Cow;
use std::fmt;

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde::de::{self, SeqAccess, Visitor};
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

/// Zero-copy borrowed JSON string (falls back to owned `String` only when unescaping is needed).
#[derive(Debug, Clone, Default)]
pub(crate) struct BorrowedStr<'a>(pub(crate) Cow<'a, str>);

impl<'a> BorrowedStr<'a> {
    #[inline]
    pub(crate) fn as_str(&self) -> &str {
        self.0.as_ref()
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for BorrowedStr<'a> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct StrVisitor;

        impl<'de> Visitor<'de> for StrVisitor {
            type Value = Cow<'de, str>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string")
            }

            #[inline]
            fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
                Ok(Cow::Borrowed(v))
            }

            #[inline]
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(Cow::Owned(v.to_owned()))
            }

            #[inline]
            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                Ok(Cow::Owned(v))
            }
        }

        deserializer.deserialize_str(StrVisitor).map(BorrowedStr)
    }
}

/// Zero-copy borrowed JSON string or formatted number.
#[derive(Debug, Clone, Default)]
pub(crate) struct BorrowedStrOrNum<'a>(pub(crate) Cow<'a, str>);

impl<'a> BorrowedStrOrNum<'a> {
    #[inline]
    pub(crate) fn as_str(&self) -> &str {
        self.0.as_ref()
    }

    #[inline]
    pub(crate) fn into_owned(self) -> String {
        self.0.into_owned()
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for BorrowedStrOrNum<'a> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct StrOrNumVisitor;

        impl<'de> Visitor<'de> for StrOrNumVisitor {
            type Value = Cow<'de, str>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string or number")
            }

            #[inline]
            fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
                Ok(Cow::Borrowed(v))
            }

            #[inline]
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(Cow::Owned(v.to_owned()))
            }

            #[inline]
            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                Ok(Cow::Owned(v))
            }

            #[inline]
            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(Cow::Owned(v.to_string()))
            }

            #[inline]
            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
                Ok(Cow::Owned(v.to_string()))
            }

            #[inline]
            fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
                Ok(Cow::Owned(format_js_number(v)))
            }
        }

        deserializer
            .deserialize_any(StrOrNumVisitor)
            .map(BorrowedStrOrNum)
    }
}

/// Matches JS `Number.parseInt(raw, 10)` for leading base-10 integer tokens.
#[inline]
pub(crate) fn parse_int_js(raw: Option<&str>, fallback: i64) -> i64 {
    let Some(raw) = raw else {
        return fallback;
    };
    let bytes = raw.as_bytes();
    if bytes.is_empty() {
        return fallback;
    }
    let trimmed = if bytes[0] <= 0x7f && !bytes[0].is_ascii_whitespace() {
        raw
    } else {
        let t = raw.trim_start();
        if t.is_empty() {
            return fallback;
        }
        t
    };
    let tb = trimmed.as_bytes();
    let mut idx = 0usize;
    let neg = match tb[0] {
        b'-' => {
            idx = 1;
            true
        }
        b'+' => {
            idx = 1;
            false
        }
        _ => false,
    };
    let digits_start = idx;
    let mut acc: i64 = 0;
    while idx < tb.len() && tb[idx].is_ascii_digit() {
        acc = acc.wrapping_mul(10).wrapping_add((tb[idx] - b'0') as i64);
        idx += 1;
    }
    let digits_len = idx - digits_start;
    if digits_len == 0 {
        return fallback;
    }
    if digits_len <= 18 {
        return if neg { -acc } else { acc };
    }
    trimmed[..idx].parse::<i64>().unwrap_or(fallback)
}

/// Matches JS `Number.parseFloat(raw)` for leading floating-point tokens.
#[inline]
pub(crate) fn parse_float_js(raw: Option<&str>, fallback: f64) -> f64 {
    let Some(raw) = raw else {
        return fallback;
    };
    let bytes = raw.as_bytes();
    if bytes.is_empty() {
        return fallback;
    }
    let trimmed = if bytes[0] <= 0x7f && !bytes[0].is_ascii_whitespace() {
        raw
    } else {
        let t = raw.trim_start();
        if t.is_empty() {
            return fallback;
        }
        t
    };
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

#[allow(dead_code)]
pub(crate) fn deserialize_optional_string_value<'de, D>(
    deserializer: D,
) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    struct OptStrOrNumVisitor;

    impl<'de> Visitor<'de> for OptStrOrNumVisitor {
        type Value = Option<String>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an optional string or number")
        }

        #[inline]
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        #[inline]
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        #[inline]
        fn visit_some<D2>(self, deserializer: D2) -> Result<Self::Value, D2::Error>
        where
            D2: Deserializer<'de>,
        {
            deserialize_string_value(deserializer).map(Some)
        }
    }

    deserializer.deserialize_option(OptStrOrNumVisitor)
}

#[allow(dead_code)]
pub(crate) fn deserialize_string_value_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    struct StringValueVecVisitor;

    impl<'de> Visitor<'de> for StringValueVecVisitor {
        type Value = Vec<String>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an optional array of strings or numbers")
        }

        #[inline]
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        #[inline]
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        #[inline]
        fn visit_some<D2>(self, deserializer: D2) -> Result<Self::Value, D2::Error>
        where
            D2: Deserializer<'de>,
        {
            deserializer.deserialize_seq(self)
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: SeqAccess<'de>,
        {
            let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
            while let Some(v) = seq.next_element::<BorrowedStrOrNum<'de>>()? {
                out.push(v.into_owned());
            }
            Ok(out)
        }
    }

    deserializer.deserialize_option(StringValueVecVisitor)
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
