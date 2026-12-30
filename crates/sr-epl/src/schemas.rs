//! Shared ESPN JSON schemas and JS-compatible numeric/string helpers matching
//! `src/providers/espn/schemas.ts`.

use std::borrow::Cow;
use std::fmt::{self, Write as _};

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer};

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
                f.write_str("a string or finite number")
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

#[derive(Debug, Clone)]
pub(crate) enum BorrowedNumOrStr<'a> {
    Str(Cow<'a, str>),
    Num(f64),
}

impl<'a> BorrowedNumOrStr<'a> {
    #[inline]
    pub(crate) fn parse_f64(&self, fallback: f64) -> f64 {
        match self {
            Self::Num(n) => {
                if n.is_finite() {
                    *n
                } else {
                    fallback
                }
            }
            Self::Str(s) => js_parse_float(s).unwrap_or(fallback),
        }
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for BorrowedNumOrStr<'a> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct NumOrStrVisitor;

        impl<'de> Visitor<'de> for NumOrStrVisitor {
            type Value = BorrowedNumOrStr<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string or finite number")
            }

            #[inline]
            fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
                Ok(BorrowedNumOrStr::Str(Cow::Borrowed(v)))
            }

            #[inline]
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(BorrowedNumOrStr::Str(Cow::Owned(v.to_owned())))
            }

            #[inline]
            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                Ok(BorrowedNumOrStr::Str(Cow::Owned(v)))
            }

            #[inline]
            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(BorrowedNumOrStr::Num(v as f64))
            }

            #[inline]
            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
                Ok(BorrowedNumOrStr::Num(v as f64))
            }

            #[inline]
            fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
                Ok(BorrowedNumOrStr::Num(v))
            }
        }

        deserializer.deserialize_any(NumOrStrVisitor)
    }
}

struct StackBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    #[inline]
    fn new() -> Self {
        Self {
            buf: [0u8; N],
            len: 0,
        }
    }

    #[inline]
    fn as_str(&self) -> &str {
        // SAFETY: fmt::Write only appends valid UTF-8.
        unsafe { std::str::from_utf8_unchecked(&self.buf[..self.len]) }
    }
}

impl<const N: usize> fmt::Write for StackBuf<N> {
    #[inline]
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let bytes = s.as_bytes();
        let next = self.len + bytes.len();
        if next > N {
            return Err(fmt::Error);
        }
        self.buf[self.len..next].copy_from_slice(bytes);
        self.len = next;
        Ok(())
    }
}

/// Equivalent to JavaScript `Math.round(x)` (half toward `+∞`).
#[inline]
pub(crate) fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// Equivalent to JavaScript `Number.parseInt(raw, 10)` returning `None` on NaN.
#[inline]
pub(crate) fn js_parse_int(raw: &str) -> Option<i64> {
    let bytes = raw.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let s = if bytes[0] <= 0x7f && !bytes[0].is_ascii_whitespace() {
        raw
    } else {
        let trimmed = raw.trim_start();
        if trimmed.is_empty() {
            return None;
        }
        trimmed
    };
    let sb = s.as_bytes();
    let mut idx = 0usize;
    let neg = match sb[0] {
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
    while idx < sb.len() && sb[idx].is_ascii_digit() {
        acc = acc.wrapping_mul(10).wrapping_add((sb[idx] - b'0') as i64);
        idx += 1;
    }
    let digits_len = idx - digits_start;
    if digits_len == 0 {
        return None;
    }
    if digits_len <= 18 {
        return Some(if neg { -acc } else { acc });
    }
    s[..idx].parse::<i64>().ok()
}

/// Equivalent to JavaScript `Number.parseFloat(raw)` returning `None` on NaN.
#[inline]
pub(crate) fn js_parse_float(raw: &str) -> Option<f64> {
    let bytes = raw.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let s = if bytes[0] <= 0x7f && !bytes[0].is_ascii_whitespace() {
        raw
    } else {
        let trimmed = raw.trim_start();
        if trimmed.is_empty() {
            return None;
        }
        trimmed
    };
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
        (val as i64).to_string()
    } else {
        val.to_string()
    }
}

/// Rounds to `decimals` places using JS `Number(val.toFixed(decimals))` semantics.
#[inline]
pub(crate) fn round_to_decimals(val: f64, decimals: usize) -> f64 {
    let mut buf = StackBuf::<64>::new();
    if write!(&mut buf, "{val:.decimals$}").is_ok() {
        return buf.as_str().parse::<f64>().unwrap_or(val);
    }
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
