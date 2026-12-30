//! Rich ESPN EPL match summary parser matching `src/providers/espn/eplSummary.ts`.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};

use serde::de::{IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use sr_core::domain::BoxError;

use sr_core::http::{fetch_text, FetchOptions};

use crate::provider::{encode_uri_component, JsonFetcher};
use crate::schemas::{
    js_parse_float, js_round, round_to_decimals, BorrowedNumOrStr, BorrowedStr, BorrowedStrOrNum,
    EspnHomeAway,
};

const ESPN_SOCCER_BASE_URL: &str = "https://site.api.espn.com/apis/site/v2/sports/soccer";
const EPOCH_ISO: &str = "1970-01-01T00:00:00.000Z";

#[derive(Default)]
struct FxHasher(u64);

impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        const K: u64 = 0x517c_c1b7_2722_0a95;
        let mut h = self.0;
        while bytes.len() >= 8 {
            let chunk = u64::from_ne_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]);
            h = (h.rotate_left(5) ^ chunk).wrapping_mul(K);
            bytes = &bytes[8..];
        }
        if bytes.len() >= 4 {
            let chunk = u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as u64;
            h = (h.rotate_left(5) ^ chunk).wrapping_mul(K);
            bytes = &bytes[4..];
        }
        for &b in bytes {
            h = (h.rotate_left(5) ^ b as u64).wrapping_mul(K);
        }
        self.0 = h;
    }
}

#[inline]
fn contains_ascii_ci(haystack: &str, needle_lower: &[u8]) -> bool {
    let hb = haystack.as_bytes();
    let nlen = needle_lower.len();
    if hb.len() < nlen {
        return false;
    }
    let first = needle_lower[0];
    let first_upper = first.to_ascii_uppercase();
    let limit = hb.len() - nlen;
    let mut i = 0usize;
    while i <= limit {
        let b = hb[i];
        if b == first || b == first_upper {
            let mut matched = true;
            let mut j = 1usize;
            while j < nlen {
                if hb[i + j].to_ascii_lowercase() != needle_lower[j] {
                    matched = false;
                    break;
                }
                j += 1;
            }
            if matched {
                return true;
            }
        }
        i += 1;
    }
    false
}

#[inline]
fn contains_ascii_ci_both(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    let nlen = nb.len();
    if nlen == 0 {
        return true;
    }
    if hb.len() < nlen {
        return false;
    }
    let first_lower = nb[0].to_ascii_lowercase();
    let first_upper = first_lower.to_ascii_uppercase();
    let limit = hb.len() - nlen;
    let mut i = 0usize;
    while i <= limit {
        let b = hb[i];
        if b == first_lower || b == first_upper {
            let mut matched = true;
            let mut j = 1usize;
            while j < nlen {
                if !hb[i + j].eq_ignore_ascii_case(&nb[j]) {
                    matched = false;
                    break;
                }
                j += 1;
            }
            if matched {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// Zero-alloc equivalent of `(?i)own\s+goal`.
#[inline]
fn contains_own_goal(haystack: &str) -> bool {
    let hb = haystack.as_bytes();
    if hb.len() < 8 {
        return false;
    }
    let mut i = 0usize;
    while i + 8 <= hb.len() {
        if (hb[i] == b'o' || hb[i] == b'O')
            && (hb[i + 1] == b'w' || hb[i + 1] == b'W')
            && (hb[i + 2] == b'n' || hb[i + 2] == b'N')
        {
            let rest = &haystack[i + 3..];
            let mut chars = rest.char_indices();
            if let Some((_, ch)) = chars.next() {
                if ch.is_whitespace() {
                    let mut after_ws = ch.len_utf8();
                    for (off, c2) in chars {
                        if !c2.is_whitespace() {
                            after_ws = off;
                            break;
                        }
                        after_ws = off + c2.len_utf8();
                    }
                    let tail = &rest.as_bytes()[after_ws..];
                    if tail.len() >= 4
                        && (tail[0] == b'g' || tail[0] == b'G')
                        && (tail[1] == b'o' || tail[1] == b'O')
                        && (tail[2] == b'a' || tail[2] == b'A')
                        && (tail[3] == b'l' || tail[3] == b'L')
                    {
                        return true;
                    }
                }
            }
        }
        i += 1;
    }
    false
}

/// Zero-alloc equivalent of `^[0-9a-fA-F]{6}$`.
#[inline]
fn is_hex6(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 6 && b.iter().all(u8::is_ascii_hexdigit)
}

/// Zero-alloc equivalent of `(\d+)'\s*\+\s*(\d+)'?`.
#[inline]
fn parse_stoppage_clock(display: &str) -> Option<i64> {
    let bytes = display.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let base_start = i;
        while i < len && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let base_end = i;
        if i >= len || bytes[i] != b'\'' {
            continue;
        }
        let mut j = i + 1;
        while j < len {
            let b = bytes[j];
            if b.is_ascii_whitespace() {
                j += 1;
            } else if b >= 0x80 {
                let ch = display[j..].chars().next()?;
                if ch.is_whitespace() {
                    j += ch.len_utf8();
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        if j >= len || bytes[j] != b'+' {
            continue;
        }
        j += 1;
        while j < len {
            let b = bytes[j];
            if b.is_ascii_whitespace() {
                j += 1;
            } else if b >= 0x80 {
                let ch = display[j..].chars().next()?;
                if ch.is_whitespace() {
                    j += ch.len_utf8();
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        let stop_start = j;
        while j < len && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > stop_start {
            let b = parse_ascii_i64(&bytes[base_start..base_end])?;
            let s = parse_ascii_i64(&bytes[stop_start..j])?;
            return Some(b + s);
        }
    }
    None
}

/// Zero-alloc equivalent of `(\d+)'?`.
#[inline]
fn parse_base_clock(display: &str) -> Option<i64> {
    let bytes = display.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len && !bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i >= len {
        return None;
    }
    let start = i;
    while i < len && bytes[i].is_ascii_digit() {
        i += 1;
    }
    parse_ascii_i64(&bytes[start..i])
}

#[inline]
fn parse_ascii_i64(digits: &[u8]) -> Option<i64> {
    if digits.len() <= 18 {
        let mut acc: i64 = 0;
        for &d in digits {
            acc = acc * 10 + (d - b'0') as i64;
        }
        return Some(acc);
    }
    std::str::from_utf8(digits).ok()?.parse::<i64>().ok()
}

/// Deserializes only the first element of a JSON array and skips the rest.
struct FirstItem<T>(Option<T>);

impl<T> Default for FirstItem<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for FirstItem<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct FirstVisitor<T>(std::marker::PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for FirstVisitor<T> {
            type Value = FirstItem<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a sequence")
            }

            #[inline]
            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let first = seq.next_element::<T>()?;
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(FirstItem(first))
            }
        }

        deserializer.deserialize_seq(FirstVisitor(std::marker::PhantomData))
    }
}

/// Deserializes only the first two elements of a JSON array and skips the rest.
struct FirstTwoItems<T>(Option<T>, Option<T>);

impl<T> Default for FirstTwoItems<T> {
    fn default() -> Self {
        Self(None, None)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for FirstTwoItems<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct FirstTwoVisitor<T>(std::marker::PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for FirstTwoVisitor<T> {
            type Value = FirstTwoItems<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a sequence")
            }

            #[inline]
            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let first = seq.next_element::<T>()?;
                let second = if first.is_some() {
                    seq.next_element::<T>()?
                } else {
                    None
                };
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(FirstTwoItems(first, second))
            }
        }

        deserializer.deserialize_seq(FirstTwoVisitor(std::marker::PhantomData))
    }
}

fn competition_name_for_slug(slug: &str) -> Option<&'static str> {
    match slug {
        "eng.1" => Some("English Premier League"),
        "uefa.champions" => Some("UEFA Champions League"),
        "eng.fa" => Some("FA Cup"),
        "eng.league_cup" => Some("Carabao Cup"),
        _ => None,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStat<'a> {
    #[serde(borrow)]
    name: BorrowedStr<'a>,
    value: Option<f64>,
    #[serde(default, borrow)]
    display_value: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
struct RawLogo<'a> {
    #[serde(borrow)]
    href: BorrowedStr<'a>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTeamRef<'a> {
    #[serde(default, borrow)]
    id: Option<BorrowedStrOrNum<'a>>,
    #[serde(default, borrow)]
    display_name: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    name: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    abbreviation: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    color: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    logos: Option<FirstItem<RawLogo<'a>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderLeague<'a> {
    #[serde(default, borrow)]
    name: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCompStatusType<'a> {
    #[serde(borrow)]
    name: BorrowedStr<'a>,
    #[serde(default, borrow)]
    state: Option<BorrowedStr<'a>>,
    completed: Option<bool>,
    #[serde(default, borrow)]
    detail: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    short_detail: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCompStatus<'a> {
    period: Option<f64>,
    #[serde(default, borrow)]
    display_clock: Option<BorrowedStr<'a>>,
    #[serde(default, borrow, rename = "type")]
    status_type: Option<RawCompStatusType<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLinescore<'a> {
    #[serde(default, borrow)]
    display_value: Option<BorrowedStr<'a>>,
    value: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderCompetitor<'a> {
    #[serde(default, borrow)]
    id: Option<BorrowedStrOrNum<'a>>,
    home_away: EspnHomeAway,
    #[serde(default, borrow)]
    score: Option<BorrowedNumOrStr<'a>>,
    winner: Option<bool>,
    #[serde(default, borrow)]
    linescores: Option<FirstItem<RawLinescore<'a>>>,
    #[serde(default, borrow)]
    team: Option<RawTeamRef<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderCompetition<'a> {
    #[serde(default, borrow)]
    date: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    status: Option<RawCompStatus<'a>>,
    #[serde(default, borrow)]
    competitors: Vec<RawHeaderCompetitor<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeader<'a> {
    #[serde(default, borrow)]
    league: Option<RawHeaderLeague<'a>>,
    #[serde(default, borrow)]
    competitions: FirstItem<RawHeaderCompetition<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBoxTeam<'a> {
    #[serde(default, borrow)]
    team: Option<RawTeamRef<'a>>,
    home_away: Option<EspnHomeAway>,
    #[serde(default, borrow)]
    statistics: Vec<RawStat<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBoxscore<'a> {
    #[serde(default, borrow)]
    teams: Vec<RawBoxTeam<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRosterPosition<'a> {
    #[serde(default, borrow)]
    abbreviation: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    display_name: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAthleteRef<'a> {
    #[serde(default, borrow)]
    display_name: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    short_name: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRosterEntry<'a> {
    starter: Option<bool>,
    subbed_in: Option<bool>,
    subbed_out: Option<bool>,
    #[serde(default, borrow)]
    jersey: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    position: Option<RawRosterPosition<'a>>,
    #[serde(default, borrow)]
    athlete: Option<RawAthleteRef<'a>>,
    #[serde(default, borrow)]
    stats: Option<Vec<RawStat<'a>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRoster<'a> {
    home_away: Option<EspnHomeAway>,
    #[serde(default, borrow)]
    team: Option<RawTeamRef<'a>>,
    #[serde(default, borrow)]
    formation: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    roster: Vec<RawRosterEntry<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawVenue<'a> {
    #[serde(default, borrow)]
    full_name: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOfficial<'a> {
    #[serde(default, borrow)]
    display_name: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawGameInfo<'a> {
    #[serde(default, borrow)]
    venue: Option<RawVenue<'a>>,
    attendance: Option<f64>,
    #[serde(default, borrow)]
    officials: Option<FirstItem<RawOfficial<'a>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawClock<'a> {
    value: Option<f64>,
    #[serde(default, borrow)]
    display_value: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
struct RawPeriod {
    number: Option<f64>,
}

#[derive(Deserialize)]
struct RawEventType<'a> {
    #[serde(default, borrow)]
    text: Option<BorrowedStr<'a>>,
    #[serde(default, borrow, rename = "type")]
    kind: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEventTeam<'a> {
    #[serde(default, borrow)]
    id: Option<BorrowedStrOrNum<'a>>,
    #[serde(default, borrow)]
    display_name: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawParticipant<'a> {
    #[serde(default, borrow)]
    athlete: Option<RawAthleteRef<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawKeyEvent<'a> {
    #[serde(default, borrow)]
    clock: Option<RawClock<'a>>,
    period: Option<RawPeriod>,
    #[serde(default, borrow, rename = "type")]
    event_type: Option<RawEventType<'a>>,
    #[serde(default, borrow)]
    team: Option<RawEventTeam<'a>>,
    scoring_play: Option<bool>,
    own_goal: Option<bool>,
    #[serde(default, borrow)]
    text: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    participants: Option<FirstTwoItems<RawParticipant<'a>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCommentaryPlay<'a> {
    #[serde(default, borrow)]
    id: Option<BorrowedStrOrNum<'a>>,
    #[serde(default, borrow, rename = "type")]
    event_type: Option<RawEventType<'a>>,
    #[serde(default, borrow)]
    clock: Option<RawClock<'a>>,
    #[serde(default, borrow)]
    team: Option<RawEventTeam<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCommentaryItem<'a> {
    #[serde(default, borrow)]
    time: Option<RawClock<'a>>,
    #[serde(default, borrow)]
    play: Option<RawCommentaryPlay<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEplCardSummary<'a> {
    #[serde(default, borrow)]
    header: Option<RawHeader<'a>>,
    #[serde(default, borrow)]
    boxscore: Option<RawBoxscore<'a>>,
    #[serde(default, borrow)]
    rosters: Vec<RawRoster<'a>>,
    #[serde(default, borrow)]
    game_info: Option<RawGameInfo<'a>>,
    #[serde(default, borrow)]
    key_events: Vec<RawKeyEvent<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEplFullSummary<'a> {
    #[serde(default, borrow)]
    header: Option<RawHeader<'a>>,
    #[serde(default, borrow)]
    boxscore: Option<RawBoxscore<'a>>,
    #[serde(default, borrow)]
    rosters: Vec<RawRoster<'a>>,
    #[serde(default, borrow)]
    game_info: Option<RawGameInfo<'a>>,
    #[serde(default, borrow)]
    key_events: Vec<RawKeyEvent<'a>>,
    #[serde(default, borrow)]
    commentary: Vec<RawCommentaryItem<'a>>,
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
        if let Some(total) = parse_stoppage_clock(display) {
            return total;
        }
        if let Some(base) = parse_base_clock(display) {
            return base;
        }
    }
    if let Some(secs) = clock_seconds.filter(|v| v.is_finite() && *v > 0.0) {
        return 1.max(js_round(secs / 60.0) as i64);
    }
    0
}

fn extract_team_stats(stats_list: &[RawStat<'_>]) -> EplTeamStats {
    let mut possession_pct: Option<f64> = None;
    let mut total_shots: f64 = 0.0;
    let mut shots_on_target: f64 = 0.0;
    let mut blocked_shots: f64 = 0.0;
    let mut won_corners: f64 = 0.0;
    let mut saves: f64 = 0.0;
    let mut total_passes: f64 = 0.0;
    let mut accurate_passes: f64 = 0.0;
    let mut pass_pct: Option<f64> = None;
    let mut total_crosses: f64 = 0.0;
    let mut accurate_crosses: f64 = 0.0;
    let mut cross_pct: Option<f64> = None;
    let mut total_long_balls: f64 = 0.0;
    let mut accurate_long_balls: f64 = 0.0;
    let mut longball_pct: Option<f64> = None;
    let mut total_tackles: f64 = 0.0;
    let mut effective_tackles: f64 = 0.0;
    let mut tackle_pct: Option<f64> = None;
    let mut interceptions: f64 = 0.0;
    let mut effective_clearance: Option<f64> = None;
    let mut total_clearance: Option<f64> = None;
    let mut fouls_committed: f64 = 0.0;
    let mut yellow_cards: f64 = 0.0;
    let mut red_cards: f64 = 0.0;
    let mut offsides: f64 = 0.0;
    let mut expected_goals: Option<f64> = None;
    let mut xg: Option<f64> = None;

    for s in stats_list {
        let num = match s.value {
            Some(v) if v.is_finite() => v,
            _ => parse_optional_display_number(
                s.display_value.as_ref().map(BorrowedStr::as_str),
                f64::NAN,
            ),
        };
        if !num.is_finite() {
            continue;
        }
        match s.name.as_str() {
            "possessionPct" => possession_pct = Some(num),
            "totalShots" => total_shots = num,
            "shotsOnTarget" => shots_on_target = num,
            "blockedShots" => blocked_shots = num,
            "wonCorners" => won_corners = num,
            "saves" => saves = num,
            "totalPasses" => total_passes = num,
            "accuratePasses" => accurate_passes = num,
            "passPct" => pass_pct = Some(num),
            "totalCrosses" => total_crosses = num,
            "accurateCrosses" => accurate_crosses = num,
            "crossPct" => cross_pct = Some(num),
            "totalLongBalls" => total_long_balls = num,
            "accurateLongBalls" => accurate_long_balls = num,
            "longballPct" => longball_pct = Some(num),
            "totalTackles" => total_tackles = num,
            "effectiveTackles" => effective_tackles = num,
            "tacklePct" => tackle_pct = Some(num),
            "interceptions" => interceptions = num,
            "effectiveClearance" => effective_clearance = Some(num),
            "totalClearance" => total_clearance = Some(num),
            "foulsCommitted" => fouls_committed = num,
            "yellowCards" => yellow_cards = num,
            "redCards" => red_cards = num,
            "offsides" => offsides = num,
            "expectedGoals" => expected_goals = Some(num),
            "xg" => xg = Some(num),
            _ => {}
        }
    }

    let xg_raw = expected_goals.or(xg);

    EplTeamStats {
        possession_pct: round_to_decimals(possession_pct.unwrap_or(50.0), 1),
        total_shots: total_shots as i64,
        shots_on_target: shots_on_target as i64,
        blocked_shots: blocked_shots as i64,
        won_corners: won_corners as i64,
        saves: saves as i64,
        total_passes: total_passes as i64,
        accurate_passes: accurate_passes as i64,
        pass_pct: compute_pct(accurate_passes, total_passes, pass_pct),
        total_crosses: total_crosses as i64,
        accurate_crosses: accurate_crosses as i64,
        cross_pct: compute_pct(accurate_crosses, total_crosses, cross_pct),
        total_long_balls: total_long_balls as i64,
        accurate_long_balls: accurate_long_balls as i64,
        longball_pct: compute_pct(accurate_long_balls, total_long_balls, longball_pct),
        total_tackles: total_tackles as i64,
        effective_tackles: effective_tackles as i64,
        tackle_pct: compute_pct(effective_tackles, total_tackles, tackle_pct),
        interceptions: interceptions as i64,
        clearances: effective_clearance.or(total_clearance).unwrap_or(0.0) as i64,
        fouls_committed: fouls_committed as i64,
        yellow_cards: yellow_cards as i64,
        red_cards: red_cards as i64,
        offsides: offsides as i64,
        xg: xg_raw
            .filter(|v| v.is_finite())
            .map(|v| round_to_decimals(v, 2)),
    }
}

fn extract_roster_players(
    rows: &[RawRosterEntry<'_>],
) -> (Vec<EplRosterPlayer>, Vec<EplRosterPlayer>) {
    let mut starters = Vec::with_capacity(11);
    let mut bench = Vec::with_capacity(rows.len().saturating_sub(11));

    for row in rows {
        let name = row.athlete.as_ref().and_then(|a| {
            a.display_name
                .as_ref()
                .map(|s| s.as_str().trim())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    a.short_name
                        .as_ref()
                        .map(|s| s.as_str().trim())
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

        if let Some(stats) = row.stats.as_deref() {
            for s in stats {
                let stat_name = s.name.as_str();
                match stat_name {
                    "totalGoals" => {
                        goals = s.value.unwrap_or_else(|| {
                            parse_optional_display_number(
                                s.display_value.as_ref().map(BorrowedStr::as_str),
                                0.0,
                            )
                        }) as i64;
                    }
                    "goalAssists" => {
                        assists = s.value.unwrap_or_else(|| {
                            parse_optional_display_number(
                                s.display_value.as_ref().map(BorrowedStr::as_str),
                                0.0,
                            )
                        }) as i64;
                    }
                    "yellowCards" => {
                        yellow_cards = s.value.unwrap_or_else(|| {
                            parse_optional_display_number(
                                s.display_value.as_ref().map(BorrowedStr::as_str),
                                0.0,
                            )
                        }) as i64;
                    }
                    "redCards" => {
                        red_cards = s.value.unwrap_or_else(|| {
                            parse_optional_display_number(
                                s.display_value.as_ref().map(BorrowedStr::as_str),
                                0.0,
                            )
                        }) as i64;
                    }
                    _ => {}
                }
            }
        }

        let player = EplRosterPlayer {
            name: name.to_owned(),
            jersey: row
                .jersey
                .as_ref()
                .map_or_else(String::new, |s| s.as_str().to_owned()),
            position: row
                .position
                .as_ref()
                .and_then(|p| p.abbreviation.as_ref().or(p.display_name.as_ref()))
                .map_or_else(String::new, |s| s.as_str().to_owned()),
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

#[inline]
fn classify_event_kind(type_text: &str, scoring_play: bool) -> EplEventKind {
    if scoring_play
        || contains_ascii_ci(type_text, b"goal")
        || contains_ascii_ci(type_text, b"penalty - scored")
    {
        return EplEventKind::Goal;
    }
    if contains_ascii_ci(type_text, b"red card") {
        return EplEventKind::RedCard;
    }
    if contains_ascii_ci(type_text, b"yellow card") {
        return EplEventKind::YellowCard;
    }
    if contains_ascii_ci(type_text, b"substitution") {
        return EplEventKind::Substitution;
    }
    EplEventKind::Other
}

#[inline]
fn play_momentum_weight(type_text: &str) -> f64 {
    if contains_ascii_ci(type_text, b"goal") || contains_ascii_ci(type_text, b"penalty - scored") {
        36.0
    } else if contains_ascii_ci(type_text, b"woodwork") {
        20.0
    } else if contains_ascii_ci(type_text, b"shot on target")
        || contains_ascii_ci(type_text, b"penalty")
    {
        18.0
    } else if contains_ascii_ci(type_text, b"shot blocked")
        || contains_ascii_ci(type_text, b"shot off target")
    {
        10.0
    } else if contains_ascii_ci(type_text, b"corner") {
        8.0
    } else if contains_ascii_ci(type_text, b"foul") || contains_ascii_ci(type_text, b"yellow card")
    {
        -5.0
    } else if contains_ascii_ci(type_text, b"red card") {
        -18.0
    } else {
        0.0
    }
}

fn build_momentum_timeline(
    commentary: &[RawCommentaryItem<'_>],
    key_events: &[EplKeyEvent],
    home_team_id: &str,
    away_team_id: &str,
    home_name: &str,
    away_name: &str,
) -> Vec<EplMomentumPoint> {
    const BIN_COUNT: usize = 46; // 0', 2', ..., 90'
    let mut raw_bins = [0.0_f64; BIN_COUNT];
    let mut seen_play_ids: HashSet<&str, BuildHasherDefault<FxHasher>> =
        HashSet::with_capacity_and_hasher(commentary.len(), BuildHasherDefault::default());

    let resolve_side = |team_id: Option<&str>, team_name: Option<&str>| -> f64 {
        if let Some(tid) = team_id {
            if tid == home_team_id {
                return 1.0;
            }
            if tid == away_team_id {
                return -1.0;
            }
        }
        let name = team_name.unwrap_or_default();
        if !name.is_empty()
            && (contains_ascii_ci_both(home_name, name) || contains_ascii_ci_both(name, home_name))
        {
            return 1.0;
        }
        if !name.is_empty()
            && (contains_ascii_ci_both(away_name, name) || contains_ascii_ci_both(name, away_name))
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
            .and_then(|t| t.text.as_ref().or(t.kind.as_ref()))
            .map_or("", BorrowedStr::as_str);
        let weight = play_momentum_weight(type_text);
        if weight == 0.0 {
            continue;
        }

        let side = resolve_side(
            play.team
                .as_ref()
                .and_then(|t| t.id.as_ref().map(BorrowedStrOrNum::as_str)),
            play.team
                .as_ref()
                .and_then(|t| t.display_name.as_ref().map(BorrowedStr::as_str)),
        );
        if side == 0.0 {
            continue;
        }

        had_commentary_plays = true;
        let clock_display = play
            .clock
            .as_ref()
            .and_then(|c| c.display_value.as_ref().map(BorrowedStr::as_str))
            .or_else(|| {
                item.time
                    .as_ref()
                    .and_then(|c| c.display_value.as_ref().map(BorrowedStr::as_str))
            });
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
    parsed: RawEplFullSummary<'_>,
    event_id: &str,
    competition_slug: &str,
    for_living_card: bool,
) -> EplMatchSummary {
    let comp = parsed
        .header
        .as_ref()
        .and_then(|h| h.competitions.0.as_ref());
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

    let match_box_team = |comp_side: Option<&RawHeaderCompetitor<'_>>, side: EspnHomeAway| {
        let comp_id = comp_side.and_then(|c| c.id.as_ref().map(BorrowedStrOrNum::as_str));
        box_teams
            .iter()
            .find(|bt| {
                bt.home_away == Some(side)
                    || (comp_id.is_some()
                        && bt
                            .team
                            .as_ref()
                            .and_then(|t| t.id.as_ref().map(BorrowedStrOrNum::as_str))
                            == comp_id)
            })
            .or_else(|| match side {
                EspnHomeAway::Home => box_teams.first(),
                EspnHomeAway::Away => box_teams.get(1),
            })
    };

    let match_roster = |comp_side: Option<&RawHeaderCompetitor<'_>>, side: EspnHomeAway| {
        let comp_id = comp_side.and_then(|c| c.id.as_ref().map(BorrowedStrOrNum::as_str));
        parsed
            .rosters
            .iter()
            .find(|r| {
                r.home_away == Some(side)
                    || (comp_id.is_some()
                        && r.team
                            .as_ref()
                            .and_then(|t| t.id.as_ref().map(BorrowedStrOrNum::as_str))
                            == comp_id)
            })
            .or_else(|| match side {
                EspnHomeAway::Home => parsed.rosters.first(),
                EspnHomeAway::Away => parsed.rosters.get(1),
            })
    };

    let build_team_summary = |comp_side: Option<&RawHeaderCompetitor<'_>>,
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
            .and_then(|c| c.id.as_ref().map(BorrowedStrOrNum::as_str))
            .or_else(|| team_ref.and_then(|t| t.id.as_ref().map(BorrowedStrOrNum::as_str)))
            .unwrap_or(side_label)
            .to_owned();
        let team_name = team_ref
            .and_then(|t| {
                t.display_name
                    .as_ref()
                    .or(t.name.as_ref())
                    .map(BorrowedStr::as_str)
            })
            .unwrap_or(match side {
                EspnHomeAway::Home => "Home",
                EspnHomeAway::Away => "Away",
            })
            .to_owned();
        let abbreviation = team_ref
            .and_then(|t| t.abbreviation.as_ref().map(|s| s.as_str().to_owned()))
            .unwrap_or_else(|| team_name.chars().take(3).collect::<String>().to_uppercase());
        let raw_color = team_ref
            .and_then(|t| t.color.as_ref().map(BorrowedStr::as_str))
            .map(|c| c.trim_start_matches('#').trim());
        let color = match raw_color {
            Some(c) if is_hex6(c) => {
                let mut s = String::with_capacity(7);
                s.push('#');
                s.push_str(c);
                s
            }
            _ => fallback_color.to_owned(),
        };
        let logo_url = team_ref
            .and_then(|t| t.logos.as_ref())
            .and_then(|logos| logos.0.as_ref())
            .map(|logo| logo.href.as_str().to_owned());
        let score = comp_side
            .and_then(|c| c.score.as_ref())
            .map_or(0, |s| s.parse_f64(0.0) as i64);
        let half_time_score = comp_side
            .and_then(|c| c.linescores.as_ref())
            .and_then(|ls| ls.0.as_ref())
            .map(|ht| {
                ht.value.unwrap_or_else(|| {
                    parse_optional_display_number(
                        ht.display_value.as_ref().map(BorrowedStr::as_str),
                        0.0,
                    )
                }) as i64
            });
        let (starters, bench) = if for_living_card {
            (Vec::new(), Vec::new())
        } else {
            extract_roster_players(roster.map_or(&[][..], |r| r.roster.as_slice()))
        };
        let formation = roster
            .and_then(|r| r.formation.as_ref().map(|s| s.as_str().trim()))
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
    let status_name_str = status_type.map_or("STATUS_SCHEDULED", |t| t.name.as_str());
    let status_detail = status_type
        .and_then(|t| {
            t.short_detail
                .as_ref()
                .or(t.detail.as_ref())
                .map(BorrowedStr::as_str)
        })
        .unwrap_or_default()
        .to_owned();
    let completed = status_type.and_then(|t| t.completed).unwrap_or(false)
        || status_type.and_then(|t| t.state.as_ref().map(BorrowedStr::as_str)) == Some("post")
        || status_name_str.eq_ignore_ascii_case("STATUS_FINAL")
        || status_name_str.eq_ignore_ascii_case("STATUS_FULL_TIME");
    let status_name = status_name_str.to_owned();

    let mut key_events = Vec::with_capacity(parsed.key_events.len());
    for ev in &parsed.key_events {
        let type_text = ev
            .event_type
            .as_ref()
            .and_then(|t| t.text.as_ref())
            .map_or("", BorrowedStr::as_str);
        let scoring_play = ev.scoring_play.unwrap_or(false);
        let raw_clock = ev
            .clock
            .as_ref()
            .and_then(|c| c.display_value.as_ref())
            .map_or("", |s| s.as_str().trim());
        let minute =
            parse_soccer_clock_minute(Some(raw_clock), ev.clock.as_ref().and_then(|c| c.value));
        let kind = classify_event_kind(type_text, scoring_play);
        let player_name = ev
            .participants
            .as_ref()
            .and_then(|ps| ps.0.as_ref())
            .and_then(|p| p.athlete.as_ref())
            .and_then(|a| a.display_name.as_ref())
            .map(|s| s.as_str().trim().to_owned());
        let assist_name = ev
            .participants
            .as_ref()
            .and_then(|ps| ps.1.as_ref())
            .and_then(|p| p.athlete.as_ref())
            .and_then(|a| a.display_name.as_ref())
            .map(|s| s.as_str().trim().to_owned());
        let text = ev.text.as_ref().map_or(type_text, |s| s.as_str().trim());
        let clock_display = if !raw_clock.is_empty() {
            raw_clock.to_owned()
        } else if minute > 0 {
            format!("{minute}'")
        } else {
            String::new()
        };

        key_events.push(EplKeyEvent {
            minute,
            clock_display,
            period: ev.period.as_ref().and_then(|p| p.number).unwrap_or(1.0) as i64,
            event_type: type_text.to_owned(),
            kind,
            is_penalty: contains_ascii_ci(type_text, b"penalty")
                || contains_ascii_ci(text, b"(pen)"),
            is_own_goal: ev.own_goal.unwrap_or(false) || contains_own_goal(type_text),
            scoring_play,
            team_id: ev
                .team
                .as_ref()
                .and_then(|t| t.id.as_ref().map(|s| s.as_str().to_owned())),
            team_name: ev
                .team
                .as_ref()
                .and_then(|t| t.display_name.as_ref())
                .map(|s| s.as_str().trim().to_owned()),
            player_name,
            assist_name,
            text: text.to_owned(),
        });
    }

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
                .and_then(|l| l.name.as_ref().map(BorrowedStr::as_str))
        })
        .unwrap_or("English Premier League")
        .to_owned();

    EplMatchSummary {
        event_id: event_id.to_owned(),
        competition_slug: competition_slug.to_owned(),
        competition_name,
        scheduled_start_utc: comp
            .and_then(|c| c.date.as_ref().map(|s| s.as_str().to_owned()))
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
            .and_then(|s| s.display_clock.as_ref().map(|s| s.as_str().to_owned()))
            .unwrap_or_default(),
        venue: parsed
            .game_info
            .as_ref()
            .and_then(|g| g.venue.as_ref())
            .and_then(|v| v.full_name.as_ref())
            .map(|s| s.as_str().trim().to_owned()),
        attendance: parsed
            .game_info
            .as_ref()
            .and_then(|g| g.attendance)
            .map(|a| a as i64),
        referee: parsed
            .game_info
            .as_ref()
            .and_then(|g| g.officials.as_ref())
            .and_then(|o| o.0.as_ref())
            .and_then(|o| o.display_name.as_ref())
            .map(|s| s.as_str().trim().to_owned()),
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
        let card = RawEplCardSummary::deserialize(&raw)?;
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
        let full = RawEplFullSummary::deserialize(&raw)?;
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
    fast_epl::parse_epl_summary_fast(raw_json, event_id, competition_slug, for_living_card)
}

mod fast_epl {
    use super::*;
    use crate::schemas::{format_js_number, js_parse_float};

    struct JsonReader<'a> {
        input: &'a str,
        bytes: &'a [u8],
        pos: usize,
        use_avx2: bool,
        mask_base: usize,
        mask_len: usize,
        masks: [u64; 8],
        key_buf: String,
    }

    impl<'a> JsonReader<'a> {
        #[inline(always)]
        fn new(input: &'a str) -> Self {
            #[cfg(target_arch = "x86_64")]
            let use_avx2 = is_x86_feature_detected!("avx2");
            #[cfg(not(target_arch = "x86_64"))]
            let use_avx2 = false;
            Self {
                input,
                bytes: input.as_bytes(),
                pos: 0,
                use_avx2,
                mask_base: 0,
                mask_len: 0,
                masks: [0u64; 8],
                key_buf: String::new(),
            }
        }

        #[cfg(target_arch = "x86_64")]
        #[target_feature(enable = "avx2")]
        #[inline(never)]
        unsafe fn refill_masks_avx2(&mut self, base: usize) {
            use std::arch::x86_64::*;
            let q = _mm256_set1_epi8(b'"' as i8);
            let bs = _mm256_set1_epi8(b'\\' as i8);
            let hi_mask = _mm256_set1_epi8(0xE0u8 as i8);
            let zero = _mm256_setzero_si256();
            let ptr = self.bytes.as_ptr().add(base);
            let mut w = 0usize;
            while w < 8 {
                let off = w << 6;
                let v0 = _mm256_loadu_si256(ptr.add(off) as *const __m256i);
                let m0 = (_mm256_movemask_epi8(_mm256_cmpeq_epi8(v0, q))
                    | _mm256_movemask_epi8(_mm256_cmpeq_epi8(v0, bs))
                    | _mm256_movemask_epi8(_mm256_cmpeq_epi8(_mm256_and_si256(v0, hi_mask), zero)))
                    as u32 as u64;
                let v1 = _mm256_loadu_si256(ptr.add(off + 32) as *const __m256i);
                let m1 = (_mm256_movemask_epi8(_mm256_cmpeq_epi8(v1, q))
                    | _mm256_movemask_epi8(_mm256_cmpeq_epi8(v1, bs))
                    | _mm256_movemask_epi8(_mm256_cmpeq_epi8(_mm256_and_si256(v1, hi_mask), zero)))
                    as u32 as u64;
                self.masks[w] = m0 | (m1 << 32);
                w += 1;
            }
            self.mask_base = base;
            self.mask_len = 512;
        }

        /// Finds the first byte at or after `start` that is `"`, `\`, or `< 0x20` using the 512B AVX2 mask cache.
        #[inline(always)]
        fn find_str_special(&mut self, start: usize) -> Option<usize> {
            #[cfg(target_arch = "x86_64")]
            if self.use_avx2 {
                let mut cur = start;
                let len = self.bytes.len();
                loop {
                    let rel = cur.wrapping_sub(self.mask_base);
                    if rel < self.mask_len {
                        let mut w = rel >> 6;
                        let m = self.masks[w] >> (rel & 63);
                        if m != 0 {
                            return Some(cur + m.trailing_zeros() as usize);
                        }
                        w += 1;
                        while w < 8 {
                            let mw = self.masks[w];
                            if mw != 0 {
                                return Some(
                                    self.mask_base + (w << 6) + mw.trailing_zeros() as usize,
                                );
                            }
                            w += 1;
                        }
                        cur = self.mask_base + 512;
                        continue;
                    }
                    if cur + 512 <= len {
                        unsafe { self.refill_masks_avx2(cur) };
                        continue;
                    }
                    break;
                }
            }
            None
        }

        #[inline(always)]
        fn skip_ws(&mut self) {
            let b = self.bytes;
            let len = b.len();
            let mut p = self.pos;
            while p < len {
                let c = b[p];
                if c > b' ' {
                    break;
                }
                if matches!(c, b' ' | b'\t' | b'\n' | b'\r') {
                    p += 1;
                } else {
                    break;
                }
            }
            self.pos = p;
        }

        #[inline(always)]
        fn peek(&self) -> Option<u8> {
            self.bytes.get(self.pos).copied()
        }

        #[inline(always)]
        fn expect_byte(&mut self, expected: u8) -> Result<(), &'static str> {
            if self.bytes.get(self.pos) == Some(&expected) {
                self.pos += 1;
                Ok(())
            } else {
                Err("unexpected token in JSON")
            }
        }

        #[inline(always)]
        fn try_consume_null(&mut self) -> Result<bool, &'static str> {
            if self.bytes.get(self.pos) == Some(&b'n') {
                if self.bytes.get(self.pos..self.pos + 4) == Some(b"null") {
                    self.pos += 4;
                    Ok(true)
                } else {
                    Err("invalid JSON literal")
                }
            } else {
                Ok(false)
            }
        }

        #[inline(always)]
        fn read_bool(&mut self) -> Result<bool, &'static str> {
            match self.peek() {
                Some(b't') if self.bytes.get(self.pos..self.pos + 4) == Some(b"true") => {
                    self.pos += 4;
                    Ok(true)
                }
                Some(b'f') if self.bytes.get(self.pos..self.pos + 5) == Some(b"false") => {
                    self.pos += 5;
                    Ok(false)
                }
                _ => Err("expected JSON boolean"),
            }
        }

        #[inline(always)]
        fn read_str_cow(&mut self) -> Result<Cow<'a, str>, &'static str> {
            self.expect_byte(b'"')?;
            let start = self.pos;
            if let Some(hit) = self.find_str_special(start) {
                let bytes = self.bytes;
                let c = unsafe { *bytes.get_unchecked(hit) };
                if c == b'"' {
                    self.pos = hit + 1;
                    return Ok(Cow::Borrowed(unsafe {
                        std::str::from_utf8_unchecked(std::slice::from_raw_parts(
                            bytes.as_ptr().add(start),
                            hit - start,
                        ))
                    }));
                }
                if c == b'\\' {
                    return self.read_str_escaped(start, hit);
                }
                return Err("unescaped control character in JSON string");
            }
            self.read_str_tail(start, start.max(self.mask_base + self.mask_len))
        }

        #[inline]
        fn read_str_tail(
            &mut self,
            start: usize,
            mut p: usize,
        ) -> Result<Cow<'a, str>, &'static str> {
            let bytes = self.bytes;
            let len = bytes.len();
            while p < len {
                let c = bytes[p];
                if c == b'"' {
                    self.pos = p + 1;
                    let s = unsafe { std::str::from_utf8_unchecked(&bytes[start..p]) };
                    return Ok(Cow::Borrowed(s));
                }
                if c == b'\\' {
                    return self.read_str_escaped(start, p);
                }
                if c < 0x20 {
                    return Err("unescaped control character in JSON string");
                }
                p += 1;
            }
            Err("unterminated JSON string")
        }

        #[cold]
        fn read_str_escaped(
            &mut self,
            start: usize,
            first_bs: usize,
        ) -> Result<Cow<'a, str>, &'static str> {
            let bytes = self.bytes;
            let len = bytes.len();
            let mut out = String::with_capacity((first_bs - start) + 32);
            out.push_str(unsafe { std::str::from_utf8_unchecked(&bytes[start..first_bs]) });
            let mut p = first_bs;
            let mut seg_start = first_bs;
            while p < len {
                let c = bytes[p];
                if c == b'"' {
                    if seg_start < p {
                        out.push_str(unsafe {
                            std::str::from_utf8_unchecked(&bytes[seg_start..p])
                        });
                    }
                    self.pos = p + 1;
                    return Ok(Cow::Owned(out));
                }
                if c == b'\\' {
                    if seg_start < p {
                        out.push_str(unsafe {
                            std::str::from_utf8_unchecked(&bytes[seg_start..p])
                        });
                    }
                    p += 1;
                    let esc = *bytes.get(p).ok_or("unterminated JSON escape")?;
                    p += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\x08'),
                        b'f' => out.push('\x0c'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = parse_hex4(bytes, p)?;
                            p += 4;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if bytes.get(p..p + 2) != Some(b"\\u") {
                                    return Err("missing low surrogate in JSON string");
                                }
                                p += 2;
                                let low = parse_hex4(bytes, p)?;
                                p += 4;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err("invalid low surrogate in JSON string");
                                }
                                let cp = 0x10000
                                    + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                let ch =
                                    char::from_u32(cp).ok_or("invalid surrogate code point")?;
                                out.push(ch);
                            } else if (0xDC00..=0xDFFF).contains(&code) {
                                return Err("unexpected low surrogate in JSON string");
                            } else {
                                let ch = char::from_u32(code as u32)
                                    .ok_or("invalid unicode escape in JSON string")?;
                                out.push(ch);
                            }
                        }
                        _ => return Err("invalid JSON escape sequence"),
                    }
                    seg_start = p;
                    continue;
                }
                if c < 0x20 {
                    return Err("unescaped control character in JSON string");
                }
                p += 1;
            }
            Err("unterminated JSON string")
        }

        #[inline(always)]
        fn skip_str(&mut self) -> Result<(), &'static str> {
            self.expect_byte(b'"')?;
            let start = self.pos;
            if let Some(hit) = self.find_str_special(start) {
                let bytes = self.bytes;
                let c = unsafe { *bytes.get_unchecked(hit) };
                if c == b'"' {
                    self.pos = hit + 1;
                    return Ok(());
                }
                if c == b'\\' {
                    self.pos = skip_str_scalar(bytes, hit)?;
                    return Ok(());
                }
                return Err("unescaped control character in JSON string");
            }
            self.pos = skip_str_scalar(self.bytes, start.max(self.mask_base + self.mask_len))?;
            Ok(())
        }

        #[inline]
        fn scan_number_end(
            &self,
            start: usize,
        ) -> Result<(usize, bool, bool, i64, usize), &'static str> {
            let bytes = self.bytes;
            let len = bytes.len();
            let mut p = start;
            let neg = if bytes.get(p) == Some(&b'-') {
                p += 1;
                true
            } else {
                false
            };
            let int_start = p;
            let first = *bytes.get(p).ok_or("expected JSON number")?;
            let mut acc: i64 = 0;
            if first == b'0' {
                p += 1;
            } else if first.is_ascii_digit() {
                while p < len && bytes[p].is_ascii_digit() {
                    if p - int_start < 18 {
                        acc = acc * 10 + (bytes[p] - b'0') as i64;
                    }
                    p += 1;
                }
            } else {
                return Err("expected JSON number");
            }
            let int_len = p - int_start;
            let mut is_int = true;
            if p < len && bytes[p] == b'.' {
                is_int = false;
                p += 1;
                let frac_start = p;
                while p < len && bytes[p].is_ascii_digit() {
                    p += 1;
                }
                if p == frac_start {
                    return Err("invalid JSON number fraction");
                }
            }
            if p < len && matches!(bytes[p], b'e' | b'E') {
                is_int = false;
                p += 1;
                if p < len && matches!(bytes[p], b'+' | b'-') {
                    p += 1;
                }
                let exp_start = p;
                while p < len && bytes[p].is_ascii_digit() {
                    p += 1;
                }
                if p == exp_start {
                    return Err("invalid JSON number exponent");
                }
            }
            Ok((p, neg, is_int, acc, int_len))
        }

        #[inline(always)]
        fn read_f64(&mut self) -> Result<f64, &'static str> {
            let start = self.pos;
            let (end, neg, is_int, acc, int_len) = self.scan_number_end(start)?;
            self.pos = end;
            if is_int && int_len <= 15 {
                let v = acc as f64;
                return Ok(if neg { -v } else { v });
            }
            self.input[start..end]
                .parse::<f64>()
                .map_err(|_| "invalid JSON float")
        }

        #[inline(always)]
        fn read_str_or_num_cow(&mut self) -> Result<Cow<'a, str>, &'static str> {
            if self.peek() == Some(b'"') {
                return self.read_str_cow();
            }
            let start = self.pos;
            let (end, neg, is_int, acc, int_len) = self.scan_number_end(start)?;
            self.pos = end;
            if is_int && int_len <= 18 {
                if neg && acc == 0 {
                    return Ok(Cow::Borrowed("0"));
                }
                return Ok(Cow::Borrowed(&self.input[start..end]));
            }
            let v = self.input[start..end]
                .parse::<f64>()
                .map_err(|_| "invalid JSON number")?;
            Ok(Cow::Owned(format_js_number(v)))
        }

        #[inline(always)]
        fn read_num_or_str_f64(&mut self, fallback: f64) -> Result<f64, &'static str> {
            if self.peek() == Some(b'"') {
                let s = self.read_str_cow()?;
                return Ok(js_parse_float(s.as_ref()).unwrap_or(fallback));
            }
            let v = self.read_f64()?;
            Ok(if v.is_finite() { v } else { fallback })
        }

        #[inline]
        fn skip_value(&mut self) -> Result<(), &'static str> {
            match self.peek().ok_or("unexpected EOF in JSON")? {
                b'"' => self.skip_str(),
                b'{' | b'[' => {
                    let bytes = self.bytes;
                    let start = self.pos;
                    #[cfg(target_arch = "x86_64")]
                    if self.use_avx2 && bytes.len() - start >= 32 {
                        self.pos = unsafe { skip_container_avx2(bytes, start)? };
                        return Ok(());
                    }
                    self.pos = skip_container_scalar(bytes, start)?;
                    Ok(())
                }
                b't' => {
                    if self.bytes.get(self.pos..self.pos + 4) == Some(b"true") {
                        self.pos += 4;
                        Ok(())
                    } else {
                        Err("invalid JSON literal")
                    }
                }
                b'f' => {
                    if self.bytes.get(self.pos..self.pos + 5) == Some(b"false") {
                        self.pos += 5;
                        Ok(())
                    } else {
                        Err("invalid JSON literal")
                    }
                }
                b'n' => {
                    if self.bytes.get(self.pos..self.pos + 4) == Some(b"null") {
                        self.pos += 4;
                        Ok(())
                    } else {
                        Err("invalid JSON literal")
                    }
                }
                b'-' | b'0'..=b'9' => {
                    let (end, _, _, _, _) = self.scan_number_end(self.pos)?;
                    self.pos = end;
                    Ok(())
                }
                _ => Err("unexpected token in JSON"),
            }
        }

        /// Reads a JSON object key with zero `Cow` wrapper or drop glue on the unescaped fast path.
        #[inline(always)]
        fn read_key(&mut self) -> Result<Option<&'a str>, &'static str> {
            self.expect_byte(b'"')?;
            let start = self.pos;
            if let Some(hit) = self.find_str_special(start) {
                let bytes = self.bytes;
                let c = unsafe { *bytes.get_unchecked(hit) };
                if c == b'"' {
                    self.pos = hit + 1;
                    return Ok(Some(unsafe {
                        std::str::from_utf8_unchecked(std::slice::from_raw_parts(
                            bytes.as_ptr().add(start),
                            hit - start,
                        ))
                    }));
                }
                if c == b'\\' {
                    self.read_key_escaped(start, hit)?;
                    return Ok(None);
                }
                return Err("unescaped control character in JSON string");
            }
            self.read_key_tail(start, start.max(self.mask_base + self.mask_len))
        }

        #[inline]
        fn read_key_tail(
            &mut self,
            start: usize,
            mut p: usize,
        ) -> Result<Option<&'a str>, &'static str> {
            let bytes = self.bytes;
            let len = bytes.len();
            while p < len {
                let c = bytes[p];
                if c == b'"' {
                    self.pos = p + 1;
                    return Ok(Some(unsafe {
                        std::str::from_utf8_unchecked(&bytes[start..p])
                    }));
                }
                if c == b'\\' {
                    self.read_key_escaped(start, p)?;
                    return Ok(None);
                }
                if c < 0x20 {
                    return Err("unescaped control character in JSON string");
                }
                p += 1;
            }
            Err("unterminated JSON string")
        }

        #[cold]
        fn read_key_escaped(&mut self, start: usize, first_bs: usize) -> Result<(), &'static str> {
            let cow = self.read_str_escaped(start, first_bs)?;
            self.key_buf.clear();
            self.key_buf.push_str(cow.as_ref());
            Ok(())
        }
    }

    #[inline]
    fn parse_hex4(bytes: &[u8], pos: usize) -> Result<u16, &'static str> {
        let s = bytes.get(pos..pos + 4).ok_or("unterminated \\u escape")?;
        let mut val = 0u16;
        for &b in s {
            let d = match b {
                b'0'..=b'9' => (b - b'0') as u16,
                b'a'..=b'f' => (b - b'a' + 10) as u16,
                b'A'..=b'F' => (b - b'A' + 10) as u16,
                _ => return Err("invalid hex digit in \\u escape"),
            };
            val = (val << 4) | d;
        }
        Ok(val)
    }

    #[inline]
    fn skip_u_escape(bytes: &[u8], mut p: usize) -> Result<usize, &'static str> {
        let code = parse_hex4(bytes, p)?;
        p += 4;
        if (0xD800..=0xDBFF).contains(&code) {
            if bytes.get(p..p + 2) != Some(b"\\u") {
                return Err("missing low surrogate in JSON string");
            }
            p += 2;
            let low = parse_hex4(bytes, p)?;
            p += 4;
            if !(0xDC00..=0xDFFF).contains(&low) {
                return Err("invalid low surrogate in JSON string");
            }
        } else if (0xDC00..=0xDFFF).contains(&code) {
            return Err("unexpected low surrogate in JSON string");
        }
        Ok(p)
    }

    #[inline]
    fn skip_str_scalar(bytes: &[u8], mut p: usize) -> Result<usize, &'static str> {
        let len = bytes.len();
        while p < len {
            let c = bytes[p];
            if c == b'"' {
                return Ok(p + 1);
            }
            if c == b'\\' {
                p += 1;
                let esc = *bytes.get(p).ok_or("unterminated JSON escape")?;
                p += 1;
                match esc {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                    b'u' => p = skip_u_escape(bytes, p)?,
                    _ => return Err("invalid JSON escape sequence"),
                }
                continue;
            }
            if c < 0x20 {
                return Err("unescaped control character in JSON string");
            }
            p += 1;
        }
        Err("unterminated JSON string")
    }

    fn skip_container_scalar(bytes: &[u8], start: usize) -> Result<usize, &'static str> {
        let mut stack = vec![bytes[start]];
        let mut p = start + 1;
        let len = bytes.len();
        let mut after_comma = false;
        while p < len {
            let c = bytes[p];
            match c {
                b' ' | b'\t' | b'\n' | b'\r' => p += 1,
                b',' => {
                    after_comma = true;
                    p += 1;
                }
                b'"' => {
                    after_comma = false;
                    p = skip_str_scalar(bytes, p + 1)?;
                }
                b'{' | b'[' => {
                    after_comma = false;
                    stack.push(c);
                    p += 1;
                }
                b'}' => {
                    if after_comma || stack.pop() != Some(b'{') {
                        return Err("mismatched '}' or trailing comma in JSON");
                    }
                    p += 1;
                    if stack.is_empty() {
                        return Ok(p);
                    }
                }
                b']' => {
                    if after_comma || stack.pop() != Some(b'[') {
                        return Err("mismatched ']' or trailing comma in JSON");
                    }
                    p += 1;
                    if stack.is_empty() {
                        return Ok(p);
                    }
                }
                b't' => {
                    after_comma = false;
                    if bytes.get(p..p + 4) != Some(b"true") {
                        return Err("invalid JSON literal");
                    }
                    p += 4;
                }
                b'f' => {
                    after_comma = false;
                    if bytes.get(p..p + 5) != Some(b"false") {
                        return Err("invalid JSON literal");
                    }
                    p += 5;
                }
                b'n' => {
                    after_comma = false;
                    if bytes.get(p..p + 4) != Some(b"null") {
                        return Err("invalid JSON literal");
                    }
                    p += 4;
                }
                b'\\' => return Err("unexpected backslash outside JSON string"),
                _ => {
                    after_comma = false;
                    p += 1;
                }
            }
        }
        Err("unterminated JSON container")
    }

    fn skip_container_deep(
        bytes: &[u8],
        start: usize,
        depth: usize,
        bit_stack: u64,
        in_str_init: bool,
        esc_init: bool,
    ) -> Result<usize, &'static str> {
        let mut stack = Vec::with_capacity(depth + 16);
        for d in 0..depth {
            stack.push(if ((bit_stack >> d) & 1) != 0 {
                b'['
            } else {
                b'{'
            });
        }
        let mut p = start;
        let len = bytes.len();
        let mut in_str = in_str_init;
        let mut esc = esc_init;
        while p < len {
            let c = bytes[p];
            if in_str {
                if esc {
                    match c {
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => p += 1,
                        b'u' => p = skip_u_escape(bytes, p + 1)?,
                        _ => return Err("invalid JSON escape sequence"),
                    }
                    esc = false;
                } else if c == b'\\' {
                    esc = true;
                    p += 1;
                } else if c == b'"' {
                    in_str = false;
                    p += 1;
                } else if c < 0x20 {
                    return Err("unescaped control character in JSON string");
                } else {
                    p += 1;
                }
                continue;
            }
            match c {
                b'"' => {
                    in_str = true;
                    p += 1;
                }
                b'{' | b'[' => {
                    stack.push(c);
                    p += 1;
                }
                b'}' => {
                    if stack.pop() != Some(b'{') {
                        return Err("mismatched '}' in JSON");
                    }
                    p += 1;
                    if stack.is_empty() {
                        return Ok(p);
                    }
                }
                b']' => {
                    if stack.pop() != Some(b'[') {
                        return Err("mismatched ']' in JSON");
                    }
                    p += 1;
                    if stack.is_empty() {
                        return Ok(p);
                    }
                }
                b'\\' => return Err("unexpected backslash outside JSON string"),
                _ => p += 1,
            }
        }
        Err("unterminated JSON container")
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    #[inline(never)]
    unsafe fn skip_container_avx2(bytes: &[u8], start: usize) -> Result<usize, &'static str> {
        use std::arch::x86_64::*;
        let q = _mm256_set1_epi8(b'"' as i8);
        let bs = _mm256_set1_epi8(b'\\' as i8);
        let lb = _mm256_set1_epi8(b'{' as i8);
        let rb = _mm256_set1_epi8(b'}' as i8);
        let ls = _mm256_set1_epi8(b'[' as i8);
        let rs = _mm256_set1_epi8(b']' as i8);
        let hi_mask = _mm256_set1_epi8(0xE0u8 as i8);
        let zero = _mm256_setzero_si256();

        let mut stack: u64 = if bytes[start] == b'[' { 1 } else { 0 };
        let mut depth: usize = 1;
        let mut pos = start + 1;
        let mut prev_in_str: u32 = 0;
        let mut prev_esc = false;
        let len = bytes.len();

        while pos + 32 <= len {
            let v = _mm256_loadu_si256(bytes.as_ptr().add(pos) as *const __m256i);
            let bs_mask = _mm256_movemask_epi8(_mm256_cmpeq_epi8(v, bs)) as u32;
            if bs_mask == 0 && !prev_esc {
                let q_mask = _mm256_movemask_epi8(_mm256_cmpeq_epi8(v, q)) as u32;
                let ctrl_mask =
                    _mm256_movemask_epi8(_mm256_cmpeq_epi8(_mm256_and_si256(v, hi_mask), zero))
                        as u32;
                let mut str_mask = q_mask;
                str_mask ^= str_mask << 1;
                str_mask ^= str_mask << 2;
                str_mask ^= str_mask << 4;
                str_mask ^= str_mask << 8;
                str_mask ^= str_mask << 16;
                str_mask ^= prev_in_str;
                if (ctrl_mask & str_mask) != 0 {
                    return Err("unescaped control character in JSON string");
                }
                let open_mask = _mm256_movemask_epi8(_mm256_or_si256(
                    _mm256_cmpeq_epi8(v, lb),
                    _mm256_cmpeq_epi8(v, ls),
                )) as u32;
                let close_mask = _mm256_movemask_epi8(_mm256_or_si256(
                    _mm256_cmpeq_epi8(v, rb),
                    _mm256_cmpeq_epi8(v, rs),
                )) as u32;
                let mut sm = (open_mask | close_mask) & !str_mask;
                while sm != 0 {
                    let tz = sm.trailing_zeros() as usize;
                    sm &= sm - 1;
                    let ch = bytes[pos + tz];
                    match ch {
                        b'{' => {
                            if depth >= 64 {
                                return skip_container_deep(
                                    bytes,
                                    pos + tz,
                                    depth,
                                    stack,
                                    false,
                                    false,
                                );
                            }
                            stack &= !(1u64 << depth);
                            depth += 1;
                        }
                        b'[' => {
                            if depth >= 64 {
                                return skip_container_deep(
                                    bytes,
                                    pos + tz,
                                    depth,
                                    stack,
                                    false,
                                    false,
                                );
                            }
                            stack |= 1u64 << depth;
                            depth += 1;
                        }
                        b'}' => {
                            depth -= 1;
                            if ((stack >> depth) & 1) != 0 {
                                return Err("mismatched '}' in JSON");
                            }
                            if depth == 0 {
                                return Ok(pos + tz + 1);
                            }
                        }
                        b']' => {
                            depth -= 1;
                            if ((stack >> depth) & 1) == 0 {
                                return Err("mismatched ']' in JSON");
                            }
                            if depth == 0 {
                                return Ok(pos + tz + 1);
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                prev_in_str = ((str_mask as i32) >> 31) as u32;
                pos += 32;
            } else {
                let chunk_end = pos + 32;
                let mut in_str = prev_in_str != 0;
                let mut esc = prev_esc;
                while pos < chunk_end {
                    let c = bytes[pos];
                    if in_str {
                        if esc {
                            match c {
                                b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => pos += 1,
                                b'u' => pos = skip_u_escape(bytes, pos + 1)?,
                                _ => return Err("invalid JSON escape sequence"),
                            }
                            esc = false;
                        } else if c == b'\\' {
                            esc = true;
                            pos += 1;
                        } else if c == b'"' {
                            in_str = false;
                            pos += 1;
                        } else if c < 0x20 {
                            return Err("unescaped control character in JSON string");
                        } else {
                            pos += 1;
                        }
                        continue;
                    }
                    match c {
                        b'"' => {
                            in_str = true;
                            pos += 1;
                        }
                        b'{' => {
                            if depth >= 64 {
                                return skip_container_deep(bytes, pos, depth, stack, false, false);
                            }
                            stack &= !(1u64 << depth);
                            depth += 1;
                            pos += 1;
                        }
                        b'[' => {
                            if depth >= 64 {
                                return skip_container_deep(bytes, pos, depth, stack, false, false);
                            }
                            stack |= 1u64 << depth;
                            depth += 1;
                            pos += 1;
                        }
                        b'}' => {
                            depth -= 1;
                            if ((stack >> depth) & 1) != 0 {
                                return Err("mismatched '}' in JSON");
                            }
                            pos += 1;
                            if depth == 0 {
                                return Ok(pos);
                            }
                        }
                        b']' => {
                            depth -= 1;
                            if ((stack >> depth) & 1) == 0 {
                                return Err("mismatched ']' in JSON");
                            }
                            pos += 1;
                            if depth == 0 {
                                return Ok(pos);
                            }
                        }
                        b'\\' => return Err("unexpected backslash outside JSON string"),
                        _ => pos += 1,
                    }
                }
                prev_in_str = if in_str { u32::MAX } else { 0 };
                prev_esc = esc;
            }
        }
        skip_container_deep(bytes, pos, depth, stack, prev_in_str != 0, prev_esc)
    }

    #[derive(Default)]
    struct TeamRef<'a> {
        id: Option<Cow<'a, str>>,
        display_name: Option<Cow<'a, str>>,
        name: Option<Cow<'a, str>>,
        abbreviation: Option<Cow<'a, str>>,
        color: Option<Cow<'a, str>>,
        logo_url: Option<Cow<'a, str>>,
    }

    macro_rules! for_obj {
        ($r:expr, $key:ident, $body:expr) => {{
            $r.expect_byte(b'{')?;
            $r.skip_ws();
            if $r.peek() == Some(b'}') {
                $r.pos += 1;
            } else {
                let mut __esc_buf = String::new();
                loop {
                    let __key_opt = $r.read_key()?;
                    let $key: &str = match __key_opt {
                        Some(__s) => __s,
                        None => {
                            std::mem::swap(&mut __esc_buf, &mut $r.key_buf);
                            __esc_buf.as_str()
                        }
                    };
                    $r.skip_ws();
                    $r.expect_byte(b':')?;
                    $r.skip_ws();
                    $body;
                    $r.skip_ws();
                    match $r.peek() {
                        Some(b',') => {
                            $r.pos += 1;
                            $r.skip_ws();
                        }
                        Some(b'}') => {
                            $r.pos += 1;
                            break;
                        }
                        _ => return Err("expected ',' or '}' in JSON object".into()),
                    }
                }
            }
        }};
    }

    macro_rules! for_arr {
        ($r:expr, $idx:ident, $body:expr) => {{
            $r.expect_byte(b'[')?;
            $r.skip_ws();
            if $r.peek() == Some(b']') {
                $r.pos += 1;
            } else {
                let mut $idx: usize = 0;
                loop {
                    $body;
                    $idx += 1;
                    $r.skip_ws();
                    match $r.peek() {
                        Some(b',') => {
                            $r.pos += 1;
                            $r.skip_ws();
                        }
                        Some(b']') => {
                            $r.pos += 1;
                            break;
                        }
                        _ => return Err("expected ',' or ']' in JSON array".into()),
                    }
                }
            }
        }};
    }

    #[inline]
    fn parse_team_ref<'a>(r: &mut JsonReader<'a>) -> Result<Option<TeamRef<'a>>, &'static str> {
        if r.try_consume_null()? {
            return Ok(None);
        }
        let mut t = TeamRef::default();
        for_obj!(
            r,
            k,
            match k {
                "id" => {
                    if !r.try_consume_null()? {
                        t.id = Some(r.read_str_or_num_cow()?);
                    }
                }
                "displayName" => {
                    if !r.try_consume_null()? {
                        t.display_name = Some(r.read_str_cow()?);
                    }
                }
                "name" => {
                    if !r.try_consume_null()? {
                        t.name = Some(r.read_str_cow()?);
                    }
                }
                "abbreviation" => {
                    if !r.try_consume_null()? {
                        t.abbreviation = Some(r.read_str_cow()?);
                    }
                }
                "color" => {
                    if !r.try_consume_null()? {
                        t.color = Some(r.read_str_cow()?);
                    }
                }
                "logos" => {
                    if !r.try_consume_null()? {
                        for_arr!(r, idx, {
                            if idx != 0 {
                                r.skip_value()?;
                            } else {
                                for_obj!(
                                    r,
                                    lk,
                                    match lk {
                                        "href" => t.logo_url = Some(r.read_str_cow()?),
                                        _ => r.skip_value()?,
                                    }
                                );
                            }
                        });
                    }
                }
                _ => r.skip_value()?,
            }
        );
        Ok(Some(t))
    }

    struct FastComp<'a> {
        id: Option<Cow<'a, str>>,
        home_away: EspnHomeAway,
        score: f64,
        winner: bool,
        half_time_score: Option<i64>,
        team: Option<TeamRef<'a>>,
    }

    struct FastBoxTeam<'a> {
        home_away: Option<EspnHomeAway>,
        team: Option<TeamRef<'a>>,
        stats: EplTeamStats,
    }

    struct FastRoster<'a> {
        home_away: Option<EspnHomeAway>,
        team: Option<TeamRef<'a>>,
        formation: Option<Cow<'a, str>>,
        starters: Vec<EplRosterPlayer>,
        bench: Vec<EplRosterPlayer>,
    }

    struct PendingCommentaryPlay<'a> {
        id: Option<Cow<'a, str>>,
        type_text: Option<Cow<'a, str>>,
        type_kind: Option<Cow<'a, str>>,
        team_id: Option<Cow<'a, str>>,
        team_name: Option<Cow<'a, str>>,
        clock_display: Option<Cow<'a, str>>,
        clock_val: Option<f64>,
    }

    #[inline]
    fn parse_epl_team_stats<'a>(r: &mut JsonReader<'a>) -> Result<EplTeamStats, &'static str> {
        let mut possession_pct: Option<f64> = None;
        let mut total_shots: f64 = 0.0;
        let mut shots_on_target: f64 = 0.0;
        let mut blocked_shots: f64 = 0.0;
        let mut won_corners: f64 = 0.0;
        let mut saves: f64 = 0.0;
        let mut total_passes: f64 = 0.0;
        let mut accurate_passes: f64 = 0.0;
        let mut pass_pct: Option<f64> = None;
        let mut total_crosses: f64 = 0.0;
        let mut accurate_crosses: f64 = 0.0;
        let mut cross_pct: Option<f64> = None;
        let mut total_long_balls: f64 = 0.0;
        let mut accurate_long_balls: f64 = 0.0;
        let mut longball_pct: Option<f64> = None;
        let mut total_tackles: f64 = 0.0;
        let mut effective_tackles: f64 = 0.0;
        let mut tackle_pct: Option<f64> = None;
        let mut interceptions: f64 = 0.0;
        let mut effective_clearance: Option<f64> = None;
        let mut total_clearance: Option<f64> = None;
        let mut fouls_committed: f64 = 0.0;
        let mut yellow_cards: f64 = 0.0;
        let mut red_cards: f64 = 0.0;
        let mut offsides: f64 = 0.0;
        let mut expected_goals: Option<f64> = None;
        let mut xg: Option<f64> = None;

        for_arr!(r, _si, {
            let mut name: Option<Cow<'a, str>> = None;
            let mut val: Option<f64> = None;
            let mut dv: Option<Cow<'a, str>> = None;
            for_obj!(
                r,
                sk,
                match sk {
                    "name" => name = Some(r.read_str_cow()?),
                    "value" => {
                        if !r.try_consume_null()? {
                            val = Some(r.read_f64()?);
                        }
                    }
                    "displayValue" => {
                        if !r.try_consume_null()? {
                            dv = Some(r.read_str_cow()?);
                        }
                    }
                    _ => r.skip_value()?,
                }
            );
            let Some(name) = name else {
                return Err("boxscore stat missing name");
            };
            let num = match val {
                Some(v) if v.is_finite() => v,
                _ => parse_optional_display_number(dv.as_deref(), f64::NAN),
            };
            if num.is_finite() {
                match name.as_ref() {
                    "possessionPct" => possession_pct = Some(num),
                    "totalShots" => total_shots = num,
                    "shotsOnTarget" => shots_on_target = num,
                    "blockedShots" => blocked_shots = num,
                    "wonCorners" => won_corners = num,
                    "saves" => saves = num,
                    "totalPasses" => total_passes = num,
                    "accuratePasses" => accurate_passes = num,
                    "passPct" => pass_pct = Some(num),
                    "totalCrosses" => total_crosses = num,
                    "accurateCrosses" => accurate_crosses = num,
                    "crossPct" => cross_pct = Some(num),
                    "totalLongBalls" => total_long_balls = num,
                    "accurateLongBalls" => accurate_long_balls = num,
                    "longballPct" => longball_pct = Some(num),
                    "totalTackles" => total_tackles = num,
                    "effectiveTackles" => effective_tackles = num,
                    "tacklePct" => tackle_pct = Some(num),
                    "interceptions" => interceptions = num,
                    "effectiveClearance" => effective_clearance = Some(num),
                    "totalClearance" => total_clearance = Some(num),
                    "foulsCommitted" => fouls_committed = num,
                    "yellowCards" => yellow_cards = num,
                    "redCards" => red_cards = num,
                    "offsides" => offsides = num,
                    "expectedGoals" => expected_goals = Some(num),
                    "xg" => xg = Some(num),
                    _ => {}
                }
            }
        });

        let xg_raw = expected_goals.or(xg);
        Ok(EplTeamStats {
            possession_pct: round_to_decimals(possession_pct.unwrap_or(50.0), 1),
            total_shots: total_shots as i64,
            shots_on_target: shots_on_target as i64,
            blocked_shots: blocked_shots as i64,
            won_corners: won_corners as i64,
            saves: saves as i64,
            total_passes: total_passes as i64,
            accurate_passes: accurate_passes as i64,
            pass_pct: compute_pct(accurate_passes, total_passes, pass_pct),
            total_crosses: total_crosses as i64,
            accurate_crosses: accurate_crosses as i64,
            cross_pct: compute_pct(accurate_crosses, total_crosses, cross_pct),
            total_long_balls: total_long_balls as i64,
            accurate_long_balls: accurate_long_balls as i64,
            longball_pct: compute_pct(accurate_long_balls, total_long_balls, longball_pct),
            total_tackles: total_tackles as i64,
            effective_tackles: effective_tackles as i64,
            tackle_pct: compute_pct(effective_tackles, total_tackles, tackle_pct),
            interceptions: interceptions as i64,
            clearances: effective_clearance.or(total_clearance).unwrap_or(0.0) as i64,
            fouls_committed: fouls_committed as i64,
            yellow_cards: yellow_cards as i64,
            red_cards: red_cards as i64,
            offsides: offsides as i64,
            xg: xg_raw
                .filter(|v| v.is_finite())
                .map(|v| round_to_decimals(v, 2)),
        })
    }

    fn empty_team_stats() -> EplTeamStats {
        EplTeamStats {
            possession_pct: 50.0,
            total_shots: 0,
            shots_on_target: 0,
            blocked_shots: 0,
            won_corners: 0,
            saves: 0,
            total_passes: 0,
            accurate_passes: 0,
            pass_pct: 0,
            total_crosses: 0,
            accurate_crosses: 0,
            cross_pct: 0,
            total_long_balls: 0,
            accurate_long_balls: 0,
            longball_pct: 0,
            total_tackles: 0,
            effective_tackles: 0,
            tackle_pct: 0,
            interceptions: 0,
            clearances: 0,
            fouls_committed: 0,
            yellow_cards: 0,
            red_cards: 0,
            offsides: 0,
            xg: None,
        }
    }

    #[inline]
    fn parse_home_away(s: &str) -> Result<EspnHomeAway, &'static str> {
        match s {
            "home" => Ok(EspnHomeAway::Home),
            "away" => Ok(EspnHomeAway::Away),
            _ => Err("invalid homeAway value"),
        }
    }

    pub(super) fn parse_epl_summary_fast(
        raw_json: &str,
        event_id: &str,
        competition_slug: &str,
        for_living_card: bool,
    ) -> Result<EplMatchSummary, BoxError> {
        let mut r = JsonReader::new(raw_json);
        r.skip_ws();

        let mut league_name: Option<Cow<'_, str>> = None;
        let mut comp_date: Option<Cow<'_, str>> = None;
        let mut comp_period: Option<f64> = None;
        let mut comp_clock: Option<Cow<'_, str>> = None;
        let mut status_name: Option<Cow<'_, str>> = None;
        let mut status_state: Option<Cow<'_, str>> = None;
        let mut status_completed: Option<bool> = None;
        let mut status_detail: Option<Cow<'_, str>> = None;
        let mut status_short_detail: Option<Cow<'_, str>> = None;
        let mut competitors: Vec<FastComp<'_>> = Vec::with_capacity(2);
        let mut box_teams: Vec<FastBoxTeam<'_>> = Vec::with_capacity(2);
        let mut rosters: Vec<FastRoster<'_>> = Vec::with_capacity(2);
        let mut venue: Option<Cow<'_, str>> = None;
        let mut attendance: Option<f64> = None;
        let mut referee: Option<Cow<'_, str>> = None;
        let mut key_events: Vec<EplKeyEvent> = Vec::with_capacity(32);
        let mut pending_plays: Vec<PendingCommentaryPlay<'_>> =
            Vec::with_capacity(if for_living_card { 0 } else { 128 });

        for_obj!(
            r,
            key,
            match key {
                "header" => {
                    if !r.try_consume_null()? {
                        for_obj!(
                            r,
                            hk,
                            match hk {
                                "league" => {
                                    if !r.try_consume_null()? {
                                        for_obj!(
                                            r,
                                            lk,
                                            match lk {
                                                "name" => {
                                                    if !r.try_consume_null()? {
                                                        league_name = Some(r.read_str_cow()?);
                                                    }
                                                }
                                                _ => r.skip_value()?,
                                            }
                                        );
                                    }
                                }
                                "competitions" => for_arr!(r, idx, {
                                    if idx != 0 {
                                        r.skip_value()?;
                                    } else {
                                        for_obj!(
                                            r,
                                            ck,
                                            match ck {
                                                "date" => {
                                                    if !r.try_consume_null()? {
                                                        comp_date = Some(r.read_str_cow()?);
                                                    }
                                                }
                                                "status" => {
                                                    if !r.try_consume_null()? {
                                                        for_obj!(
                                                            r,
                                                            sk,
                                                            match sk {
                                                                "period" => {
                                                                    if !r.try_consume_null()? {
                                                                        comp_period =
                                                                            Some(r.read_f64()?);
                                                                    }
                                                                }
                                                                "displayClock" => {
                                                                    if !r.try_consume_null()? {
                                                                        comp_clock =
                                                                            Some(r.read_str_cow()?);
                                                                    }
                                                                }
                                                                "type" => {
                                                                    if !r.try_consume_null()? {
                                                                        for_obj!(r, tk, match tk {
                                                            "name" => status_name = Some(r.read_str_cow()?),
                                                            "state" => {
                                                                if !r.try_consume_null()? {
                                                                    status_state = Some(r.read_str_cow()?);
                                                                }
                                                            }
                                                            "completed" => {
                                                                if !r.try_consume_null()? {
                                                                    status_completed = Some(r.read_bool()?);
                                                                }
                                                            }
                                                            "detail" => {
                                                                if !r.try_consume_null()? {
                                                                    status_detail = Some(r.read_str_cow()?);
                                                                }
                                                            }
                                                            "shortDetail" => {
                                                                if !r.try_consume_null()? {
                                                                    status_short_detail = Some(r.read_str_cow()?);
                                                                }
                                                            }
                                                            _ => r.skip_value()?,
                                                        });
                                                                    }
                                                                }
                                                                _ => r.skip_value()?,
                                                            }
                                                        );
                                                    }
                                                }
                                                "competitors" => for_arr!(r, _ci, {
                                                    let mut id = None;
                                                    let mut home_away = None;
                                                    let mut score = 0.0;
                                                    let mut winner = false;
                                                    let mut half_time_score = None;
                                                    let mut team = None;
                                                    for_obj!(
                                                        r,
                                                        k,
                                                        match k {
                                                            "id" => {
                                                                if !r.try_consume_null()? {
                                                                    id = Some(
                                                                        r.read_str_or_num_cow()?,
                                                                    );
                                                                }
                                                            }
                                                            "homeAway" => {
                                                                let s = r.read_str_cow()?;
                                                                home_away = Some(parse_home_away(
                                                                    s.as_ref(),
                                                                )?);
                                                            }
                                                            "score" => {
                                                                if !r.try_consume_null()? {
                                                                    score =
                                                                        r.read_num_or_str_f64(0.0)?;
                                                                }
                                                            }
                                                            "winner" => {
                                                                if !r.try_consume_null()? {
                                                                    winner = r.read_bool()?;
                                                                }
                                                            }
                                                            "linescores" => {
                                                                if !r.try_consume_null()? {
                                                                    for_arr!(r, lidx, {
                                                                        if lidx != 0 {
                                                                            r.skip_value()?;
                                                                        } else {
                                                                            let mut val: Option<
                                                                                f64,
                                                                            > = None;
                                                                            let mut dv: Option<
                                                                                Cow<'_, str>,
                                                                            > = None;
                                                                            for_obj!(r, lk, match lk {
                                                                "value" => {
                                                                    if !r.try_consume_null()? {
                                                                        val = Some(r.read_f64()?);
                                                                    }
                                                                }
                                                                "displayValue" => {
                                                                    if !r.try_consume_null()? {
                                                                        dv = Some(r.read_str_cow()?);
                                                                    }
                                                                }
                                                                _ => r.skip_value()?,
                                                            });
                                                                            half_time_score = Some(
                                                                val.unwrap_or_else(|| {
                                                                    parse_optional_display_number(dv.as_deref(), 0.0)
                                                                }) as i64,
                                                            );
                                                                        }
                                                                    });
                                                                }
                                                            }
                                                            "team" =>
                                                                team = parse_team_ref(&mut r)?,
                                                            _ => r.skip_value()?,
                                                        }
                                                    );
                                                    let home_away = home_away
                                                        .ok_or("competitor missing homeAway")?;
                                                    competitors.push(FastComp {
                                                        id,
                                                        home_away,
                                                        score,
                                                        winner,
                                                        half_time_score,
                                                        team,
                                                    });
                                                }),
                                                _ => r.skip_value()?,
                                            }
                                        );
                                    }
                                }),
                                _ => r.skip_value()?,
                            }
                        );
                    }
                }
                "boxscore" => {
                    if !r.try_consume_null()? {
                        for_obj!(
                            r,
                            bk,
                            match bk {
                                "teams" => for_arr!(r, _ti, {
                                    let mut home_away = None;
                                    let mut team = None;
                                    let mut stats = None;
                                    for_obj!(
                                        r,
                                        tk,
                                        match tk {
                                            "homeAway" => {
                                                if !r.try_consume_null()? {
                                                    let s = r.read_str_cow()?;
                                                    home_away = Some(parse_home_away(s.as_ref())?);
                                                }
                                            }
                                            "team" => team = parse_team_ref(&mut r)?,
                                            "statistics" =>
                                                stats = Some(parse_epl_team_stats(&mut r)?),
                                            _ => r.skip_value()?,
                                        }
                                    );
                                    box_teams.push(FastBoxTeam {
                                        home_away,
                                        team,
                                        stats: stats.unwrap_or_else(empty_team_stats),
                                    });
                                }),
                                _ => r.skip_value()?,
                            }
                        );
                    }
                }
                "rosters" => for_arr!(r, _ri, {
                    let mut home_away = None;
                    let mut team = None;
                    let mut formation: Option<Cow<'_, str>> = None;
                    let mut starters = Vec::with_capacity(if for_living_card { 0 } else { 11 });
                    let mut bench = Vec::with_capacity(if for_living_card { 0 } else { 12 });
                    for_obj!(
                        r,
                        rk,
                        match rk {
                            "homeAway" => {
                                if !r.try_consume_null()? {
                                    let s = r.read_str_cow()?;
                                    home_away = Some(parse_home_away(s.as_ref())?);
                                }
                            }
                            "team" => team = parse_team_ref(&mut r)?,
                            "formation" => {
                                if !r.try_consume_null()? {
                                    formation = Some(r.read_str_cow()?);
                                }
                            }
                            "roster" => {
                                if for_living_card {
                                    r.skip_value()?;
                                } else {
                                    for_arr!(r, _ei, {
                                        let mut starter = false;
                                        let mut subbed_in = false;
                                        let mut subbed_out = false;
                                        let mut jersey: Option<Cow<'_, str>> = None;
                                        let mut pos_abbr: Option<Cow<'_, str>> = None;
                                        let mut pos_name: Option<Cow<'_, str>> = None;
                                        let mut display_name: Option<Cow<'_, str>> = None;
                                        let mut short_name: Option<Cow<'_, str>> = None;
                                        let mut goals = 0i64;
                                        let mut assists = 0i64;
                                        let mut yellow_cards = 0i64;
                                        let mut red_cards = 0i64;

                                        for_obj!(
                                            r,
                                            ek,
                                            match ek {
                                                "starter" => {
                                                    if !r.try_consume_null()? {
                                                        starter = r.read_bool()?;
                                                    }
                                                }
                                                "subbedIn" => {
                                                    if !r.try_consume_null()? {
                                                        subbed_in = r.read_bool()?;
                                                    }
                                                }
                                                "subbedOut" => {
                                                    if !r.try_consume_null()? {
                                                        subbed_out = r.read_bool()?;
                                                    }
                                                }
                                                "jersey" => {
                                                    if !r.try_consume_null()? {
                                                        jersey = Some(r.read_str_cow()?);
                                                    }
                                                }
                                                "position" => {
                                                    if !r.try_consume_null()? {
                                                        for_obj!(
                                                            r,
                                                            pk,
                                                            match pk {
                                                                "abbreviation" => {
                                                                    if !r.try_consume_null()? {
                                                                        pos_abbr =
                                                                            Some(r.read_str_cow()?);
                                                                    }
                                                                }
                                                                "displayName" => {
                                                                    if !r.try_consume_null()? {
                                                                        pos_name =
                                                                            Some(r.read_str_cow()?);
                                                                    }
                                                                }
                                                                _ => r.skip_value()?,
                                                            }
                                                        );
                                                    }
                                                }
                                                "athlete" => {
                                                    if !r.try_consume_null()? {
                                                        for_obj!(
                                                            r,
                                                            ak,
                                                            match ak {
                                                                "displayName" => {
                                                                    if !r.try_consume_null()? {
                                                                        display_name =
                                                                            Some(r.read_str_cow()?);
                                                                    }
                                                                }
                                                                "shortName" => {
                                                                    if !r.try_consume_null()? {
                                                                        short_name =
                                                                            Some(r.read_str_cow()?);
                                                                    }
                                                                }
                                                                _ => r.skip_value()?,
                                                            }
                                                        );
                                                    }
                                                }
                                                "stats" => {
                                                    if !r.try_consume_null()? {
                                                        for_arr!(r, _si, {
                                                            let mut sname: Option<Cow<'_, str>> =
                                                                None;
                                                            let mut skind: u8 = 0;
                                                            let mut sval: Option<f64> = None;
                                                            let mut sdv: Option<Cow<'_, str>> =
                                                                None;
                                                            for_obj!(
                                                                r,
                                                                sk,
                                                                match sk {
                                                                    "name" => {
                                                                        let s = r.read_str_cow()?;
                                                                        skind = match s.as_ref() {
                                                                            "totalGoals" => 1,
                                                                            "goalAssists" => 2,
                                                                            "yellowCards" => 3,
                                                                            "redCards" => 4,
                                                                            _ => 5,
                                                                        };
                                                                        sname = Some(s);
                                                                    }
                                                                    "value" => {
                                                                        if skind == 5 {
                                                                            r.skip_value()?;
                                                                        } else if !r
                                                                            .try_consume_null()?
                                                                        {
                                                                            sval =
                                                                                Some(r.read_f64()?);
                                                                        }
                                                                    }
                                                                    "displayValue" => {
                                                                        if skind == 5 {
                                                                            r.skip_value()?;
                                                                        } else if !r
                                                                            .try_consume_null()?
                                                                        {
                                                                            sdv = Some(
                                                                                r.read_str_cow()?,
                                                                            );
                                                                        }
                                                                    }
                                                                    _ => r.skip_value()?,
                                                                }
                                                            );
                                                            if sname.is_none() {
                                                                return Err(
                                                                    "roster stat missing name"
                                                                        .into(),
                                                                );
                                                            }
                                                            match skind {
                                                                1 => {
                                                                    goals = sval.unwrap_or_else(|| {
                                                            parse_optional_display_number(sdv.as_deref(), 0.0)
                                                        }) as i64;
                                                                }
                                                                2 => {
                                                                    assists = sval.unwrap_or_else(|| {
                                                            parse_optional_display_number(sdv.as_deref(), 0.0)
                                                        }) as i64;
                                                                }
                                                                3 => {
                                                                    yellow_cards = sval.unwrap_or_else(|| {
                                                            parse_optional_display_number(sdv.as_deref(), 0.0)
                                                        }) as i64;
                                                                }
                                                                4 => {
                                                                    red_cards = sval.unwrap_or_else(|| {
                                                            parse_optional_display_number(sdv.as_deref(), 0.0)
                                                        }) as i64;
                                                                }
                                                                _ => {}
                                                            }
                                                        });
                                                    }
                                                }
                                                _ => r.skip_value()?,
                                            }
                                        );

                                        let name = display_name
                                            .as_deref()
                                            .map(str::trim)
                                            .filter(|s| !s.is_empty())
                                            .or_else(|| {
                                                short_name
                                                    .as_deref()
                                                    .map(str::trim)
                                                    .filter(|s| !s.is_empty())
                                            });
                                        if let Some(name) = name {
                                            let player = EplRosterPlayer {
                                                name: name.to_owned(),
                                                jersey: jersey.as_deref().unwrap_or("").to_owned(),
                                                position: pos_abbr
                                                    .as_deref()
                                                    .or(pos_name.as_deref())
                                                    .unwrap_or("")
                                                    .to_owned(),
                                                starter,
                                                subbed_in,
                                                subbed_out,
                                                goals,
                                                assists,
                                                yellow_cards,
                                                red_cards,
                                            };
                                            if starter {
                                                starters.push(player);
                                            } else {
                                                bench.push(player);
                                            }
                                        }
                                    });
                                }
                            }
                            _ => r.skip_value()?,
                        }
                    );
                    rosters.push(FastRoster {
                        home_away,
                        team,
                        formation,
                        starters,
                        bench,
                    });
                }),
                "gameInfo" => {
                    if !r.try_consume_null()? {
                        for_obj!(
                            r,
                            gk,
                            match gk {
                                "venue" => {
                                    if !r.try_consume_null()? {
                                        for_obj!(
                                            r,
                                            vk,
                                            match vk {
                                                "fullName" => {
                                                    if !r.try_consume_null()? {
                                                        venue = Some(r.read_str_cow()?);
                                                    }
                                                }
                                                _ => r.skip_value()?,
                                            }
                                        );
                                    }
                                }
                                "attendance" => {
                                    if !r.try_consume_null()? {
                                        attendance = Some(r.read_f64()?);
                                    }
                                }
                                "officials" => {
                                    if !r.try_consume_null()? {
                                        for_arr!(r, idx, {
                                            if idx != 0 {
                                                r.skip_value()?;
                                            } else {
                                                for_obj!(
                                                    r,
                                                    ok,
                                                    match ok {
                                                        "displayName" => {
                                                            if !r.try_consume_null()? {
                                                                referee = Some(r.read_str_cow()?);
                                                            }
                                                        }
                                                        _ => r.skip_value()?,
                                                    }
                                                );
                                            }
                                        });
                                    }
                                }
                                _ => r.skip_value()?,
                            }
                        );
                    }
                }
                "keyEvents" => for_arr!(r, _ki, {
                    let mut clock_val: Option<f64> = None;
                    let mut clock_dv: Option<Cow<'_, str>> = None;
                    let mut period_num: Option<f64> = None;
                    let mut type_text: Option<Cow<'_, str>> = None;
                    let mut team_id: Option<Cow<'_, str>> = None;
                    let mut team_name: Option<Cow<'_, str>> = None;
                    let mut scoring_play = false;
                    let mut own_goal = false;
                    let mut text: Option<Cow<'_, str>> = None;
                    let mut player_name: Option<Cow<'_, str>> = None;
                    let mut assist_name: Option<Cow<'_, str>> = None;

                    for_obj!(
                        r,
                        ek,
                        match ek {
                            "clock" => {
                                if !r.try_consume_null()? {
                                    for_obj!(
                                        r,
                                        ck,
                                        match ck {
                                            "value" => {
                                                if !r.try_consume_null()? {
                                                    clock_val = Some(r.read_f64()?);
                                                }
                                            }
                                            "displayValue" => {
                                                if !r.try_consume_null()? {
                                                    clock_dv = Some(r.read_str_cow()?);
                                                }
                                            }
                                            _ => r.skip_value()?,
                                        }
                                    );
                                }
                            }
                            "period" => {
                                if !r.try_consume_null()? {
                                    for_obj!(
                                        r,
                                        pk,
                                        match pk {
                                            "number" => {
                                                if !r.try_consume_null()? {
                                                    period_num = Some(r.read_f64()?);
                                                }
                                            }
                                            _ => r.skip_value()?,
                                        }
                                    );
                                }
                            }
                            "type" => {
                                if !r.try_consume_null()? {
                                    for_obj!(
                                        r,
                                        tk,
                                        match tk {
                                            "text" => {
                                                if !r.try_consume_null()? {
                                                    type_text = Some(r.read_str_cow()?);
                                                }
                                            }
                                            _ => r.skip_value()?,
                                        }
                                    );
                                }
                            }
                            "team" => {
                                if !r.try_consume_null()? {
                                    for_obj!(
                                        r,
                                        tk,
                                        match tk {
                                            "id" => {
                                                if !r.try_consume_null()? {
                                                    team_id = Some(r.read_str_or_num_cow()?);
                                                }
                                            }
                                            "displayName" => {
                                                if !r.try_consume_null()? {
                                                    team_name = Some(r.read_str_cow()?);
                                                }
                                            }
                                            _ => r.skip_value()?,
                                        }
                                    );
                                }
                            }
                            "scoringPlay" => {
                                if !r.try_consume_null()? {
                                    scoring_play = r.read_bool()?;
                                }
                            }
                            "ownGoal" => {
                                if !r.try_consume_null()? {
                                    own_goal = r.read_bool()?;
                                }
                            }
                            "text" => {
                                if !r.try_consume_null()? {
                                    text = Some(r.read_str_cow()?);
                                }
                            }
                            "participants" => {
                                if !r.try_consume_null()? {
                                    for_arr!(r, pidx, {
                                        if pidx >= 2 {
                                            r.skip_value()?;
                                        } else {
                                            for_obj!(
                                                r,
                                                pk,
                                                match pk {
                                                    "athlete" => {
                                                        if !r.try_consume_null()? {
                                                            for_obj!(
                                                                r,
                                                                ak,
                                                                match ak {
                                                                    "displayName" => {
                                                                        if !r.try_consume_null()? {
                                                                            let s =
                                                                                r.read_str_cow()?;
                                                                            if pidx == 0 {
                                                                                player_name =
                                                                                    Some(s);
                                                                            } else {
                                                                                assist_name =
                                                                                    Some(s);
                                                                            }
                                                                        }
                                                                    }
                                                                    _ => r.skip_value()?,
                                                                }
                                                            );
                                                        }
                                                    }
                                                    _ => r.skip_value()?,
                                                }
                                            );
                                        }
                                    });
                                }
                            }
                            _ => r.skip_value()?,
                        }
                    );

                    let ttext = type_text.as_deref().unwrap_or("");
                    let raw_clock = clock_dv.as_deref().map(str::trim).unwrap_or("");
                    let minute = parse_soccer_clock_minute(Some(raw_clock), clock_val);
                    let kind = classify_event_kind(ttext, scoring_play);
                    let text_trimmed = text.as_deref().map_or(ttext, str::trim);
                    let clock_display = if !raw_clock.is_empty() {
                        raw_clock.to_owned()
                    } else if minute > 0 {
                        format!("{minute}'")
                    } else {
                        String::new()
                    };
                    key_events.push(EplKeyEvent {
                        minute,
                        clock_display,
                        period: period_num.unwrap_or(1.0) as i64,
                        event_type: ttext.to_owned(),
                        kind,
                        is_penalty: contains_ascii_ci(ttext, b"penalty")
                            || contains_ascii_ci(text_trimmed, b"(pen)"),
                        is_own_goal: own_goal || contains_own_goal(ttext),
                        scoring_play,
                        team_id: team_id.as_deref().map(ToOwned::to_owned),
                        team_name: team_name.as_deref().map(|s| s.trim().to_owned()),
                        player_name: player_name.as_deref().map(|s| s.trim().to_owned()),
                        assist_name: assist_name.as_deref().map(|s| s.trim().to_owned()),
                        text: text_trimmed.to_owned(),
                    });
                }),
                "commentary" => {
                    if for_living_card {
                        r.skip_value()?;
                    } else {
                        for_arr!(r, _ci, {
                            let mut time_val: Option<f64> = None;
                            let mut time_dv: Option<Cow<'_, str>> = None;
                            let mut has_play = false;
                            let mut play_id: Option<Cow<'_, str>> = None;
                            let mut type_text: Option<Cow<'_, str>> = None;
                            let mut type_kind: Option<Cow<'_, str>> = None;
                            let mut clock_val: Option<f64> = None;
                            let mut clock_dv: Option<Cow<'_, str>> = None;
                            let mut team_id: Option<Cow<'_, str>> = None;
                            let mut team_name: Option<Cow<'_, str>> = None;

                            for_obj!(
                                r,
                                ck,
                                match ck {
                                    "time" => {
                                        if !r.try_consume_null()? {
                                            for_obj!(
                                                r,
                                                tk,
                                                match tk {
                                                    "value" => {
                                                        if !r.try_consume_null()? {
                                                            time_val = Some(r.read_f64()?);
                                                        }
                                                    }
                                                    "displayValue" => {
                                                        if !r.try_consume_null()? {
                                                            time_dv = Some(r.read_str_cow()?);
                                                        }
                                                    }
                                                    _ => r.skip_value()?,
                                                }
                                            );
                                        }
                                    }
                                    "play" => {
                                        if !r.try_consume_null()? {
                                            has_play = true;
                                            for_obj!(
                                                r,
                                                pk,
                                                match pk {
                                                    "id" => {
                                                        if !r.try_consume_null()? {
                                                            play_id =
                                                                Some(r.read_str_or_num_cow()?);
                                                        }
                                                    }
                                                    "type" => {
                                                        if !r.try_consume_null()? {
                                                            for_obj!(
                                                                r,
                                                                tk,
                                                                match tk {
                                                                    "text" => {
                                                                        if !r.try_consume_null()? {
                                                                            type_text = Some(
                                                                                r.read_str_cow()?,
                                                                            );
                                                                        }
                                                                    }
                                                                    "type" => {
                                                                        if !r.try_consume_null()? {
                                                                            type_kind = Some(
                                                                                r.read_str_cow()?,
                                                                            );
                                                                        }
                                                                    }
                                                                    _ => r.skip_value()?,
                                                                }
                                                            );
                                                        }
                                                    }
                                                    "clock" => {
                                                        if !r.try_consume_null()? {
                                                            for_obj!(
                                                                r,
                                                                lk,
                                                                match lk {
                                                                    "value" => {
                                                                        if !r.try_consume_null()? {
                                                                            clock_val =
                                                                                Some(r.read_f64()?);
                                                                        }
                                                                    }
                                                                    "displayValue" => {
                                                                        if !r.try_consume_null()? {
                                                                            clock_dv = Some(
                                                                                r.read_str_cow()?,
                                                                            );
                                                                        }
                                                                    }
                                                                    _ => r.skip_value()?,
                                                                }
                                                            );
                                                        }
                                                    }
                                                    "team" => {
                                                        if !r.try_consume_null()? {
                                                            for_obj!(
                                                                r,
                                                                tk,
                                                                match tk {
                                                                    "id" => {
                                                                        if !r.try_consume_null()? {
                                                                            team_id = Some(r.read_str_or_num_cow()?);
                                                                        }
                                                                    }
                                                                    "displayName" => {
                                                                        if !r.try_consume_null()? {
                                                                            team_name = Some(
                                                                                r.read_str_cow()?,
                                                                            );
                                                                        }
                                                                    }
                                                                    _ => r.skip_value()?,
                                                                }
                                                            );
                                                        }
                                                    }
                                                    _ => r.skip_value()?,
                                                }
                                            );
                                        }
                                    }
                                    _ => r.skip_value()?,
                                }
                            );

                            if has_play {
                                pending_plays.push(PendingCommentaryPlay {
                                    id: play_id,
                                    type_text,
                                    type_kind,
                                    team_id,
                                    team_name,
                                    clock_display: clock_dv.or(time_dv),
                                    clock_val: clock_val.or(time_val),
                                });
                            }
                        });
                    }
                }
                _ => r.skip_value()?,
            }
        );

        r.skip_ws();
        if r.pos != r.bytes.len() {
            return Err("trailing characters after JSON document".into());
        }

        let home_comp = competitors
            .iter()
            .find(|c| c.home_away == EspnHomeAway::Home)
            .or_else(|| competitors.first());
        let away_comp = competitors
            .iter()
            .find(|c| c.home_away == EspnHomeAway::Away)
            .or_else(|| competitors.get(1));

        let build_side = |comp_side: Option<&FastComp<'_>>,
                          side: EspnHomeAway,
                          fallback_color: &str,
                          box_teams: &mut Vec<FastBoxTeam<'_>>,
                          rosters: &mut Vec<FastRoster<'_>>|
         -> EplTeamSummary {
            let comp_id = comp_side.and_then(|c| c.id.as_deref());
            let box_idx = box_teams
                .iter()
                .position(|bt| {
                    bt.home_away == Some(side)
                        || (comp_id.is_some()
                            && bt.team.as_ref().and_then(|t| t.id.as_deref()) == comp_id)
                })
                .or(match side {
                    EspnHomeAway::Home if !box_teams.is_empty() => Some(0),
                    EspnHomeAway::Away if box_teams.len() > 1 => Some(1),
                    _ => None,
                });
            let roster_idx = rosters
                .iter()
                .position(|r| {
                    r.home_away == Some(side)
                        || (comp_id.is_some()
                            && r.team.as_ref().and_then(|t| t.id.as_deref()) == comp_id)
                })
                .or(match side {
                    EspnHomeAway::Home if !rosters.is_empty() => Some(0),
                    EspnHomeAway::Away if rosters.len() > 1 => Some(1),
                    _ => None,
                });
            let box_team = box_idx.map(|i| &box_teams[i]);
            let roster = roster_idx.map(|i| &rosters[i]);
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
                .and_then(|t| t.abbreviation.as_deref().map(ToOwned::to_owned))
                .unwrap_or_else(|| team_name.chars().take(3).collect::<String>().to_uppercase());
            let raw_color = team_ref
                .and_then(|t| t.color.as_deref())
                .map(|c| c.trim_start_matches('#').trim());
            let color = match raw_color {
                Some(c) if is_hex6(c) => {
                    let mut s = String::with_capacity(7);
                    s.push('#');
                    s.push_str(c);
                    s
                }
                _ => fallback_color.to_owned(),
            };
            let logo_url = team_ref
                .and_then(|t| t.logo_url.as_deref())
                .map(ToOwned::to_owned);
            let score = comp_side.map_or(0, |c| c.score as i64);
            let half_time_score = comp_side.and_then(|c| c.half_time_score);
            let formation = roster
                .and_then(|r| r.formation.as_deref().map(str::trim))
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            let stats = box_team
                .map(|b| b.stats.clone())
                .unwrap_or_else(empty_team_stats);
            let (starters, bench) = if for_living_card {
                (Vec::new(), Vec::new())
            } else if let Some(ri) = roster_idx {
                (
                    std::mem::take(&mut rosters[ri].starters),
                    std::mem::take(&mut rosters[ri].bench),
                )
            } else {
                (Vec::new(), Vec::new())
            };

            EplTeamSummary {
                team_id,
                team_name,
                abbreviation,
                color,
                logo_url,
                score,
                half_time_score,
                winner: comp_side.is_some_and(|c| c.winner),
                formation,
                stats,
                starters,
                bench,
            }
        };

        let home = build_side(
            home_comp,
            EspnHomeAway::Home,
            "#e20520",
            &mut box_teams,
            &mut rosters,
        );
        let away = build_side(
            away_comp,
            EspnHomeAway::Away,
            "#38bdf8",
            &mut box_teams,
            &mut rosters,
        );

        let status_name_str = status_name.as_deref().unwrap_or("STATUS_SCHEDULED");
        let status_detail_str = status_short_detail
            .as_deref()
            .or(status_detail.as_deref())
            .unwrap_or_default()
            .to_owned();
        let completed = status_completed.unwrap_or(false)
            || status_state.as_deref() == Some("post")
            || status_name_str.eq_ignore_ascii_case("STATUS_FINAL")
            || status_name_str.eq_ignore_ascii_case("STATUS_FULL_TIME");

        let momentum = if for_living_card {
            Vec::new()
        } else {
            const BIN_COUNT: usize = 46;
            let mut raw_bins = [0.0_f64; BIN_COUNT];
            let mut seen_play_ids: HashSet<&str, BuildHasherDefault<FxHasher>> =
                HashSet::with_capacity_and_hasher(
                    pending_plays.len(),
                    BuildHasherDefault::default(),
                );
            let resolve_side = |team_id: Option<&str>, team_name: Option<&str>| -> f64 {
                if let Some(tid) = team_id {
                    if tid == home.team_id {
                        return 1.0;
                    }
                    if tid == away.team_id {
                        return -1.0;
                    }
                }
                let name = team_name.unwrap_or_default();
                if !name.is_empty()
                    && (contains_ascii_ci_both(&home.team_name, name)
                        || contains_ascii_ci_both(name, &home.team_name))
                {
                    return 1.0;
                }
                if !name.is_empty()
                    && (contains_ascii_ci_both(&away.team_name, name)
                        || contains_ascii_ci_both(name, &away.team_name))
                {
                    return -1.0;
                }
                0.0
            };
            let mut had_commentary_plays = false;
            for play in &pending_plays {
                if let Some(ref pid) = play.id {
                    if !seen_play_ids.insert(pid.as_ref()) {
                        continue;
                    }
                }
                let ttext = play
                    .type_text
                    .as_deref()
                    .or(play.type_kind.as_deref())
                    .unwrap_or_default();
                let weight = play_momentum_weight(ttext);
                if weight == 0.0 {
                    continue;
                }
                let side = resolve_side(play.team_id.as_deref(), play.team_name.as_deref());
                if side == 0.0 {
                    continue;
                }
                had_commentary_plays = true;
                let minute =
                    parse_soccer_clock_minute(play.clock_display.as_deref(), play.clock_val);
                let bin_idx = (js_round(minute as f64 / 2.0) as isize)
                    .clamp(0, (BIN_COUNT - 1) as isize) as usize;
                raw_bins[bin_idx] += side * weight;
            }
            if !had_commentary_plays {
                for ev in &key_events {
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
                        .clamp(0, (BIN_COUNT - 1) as isize)
                        as usize;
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
        };

        let competition_name = competition_name_for_slug(competition_slug)
            .or(league_name.as_deref())
            .unwrap_or("English Premier League")
            .to_owned();

        Ok(EplMatchSummary {
            event_id: event_id.to_owned(),
            competition_slug: competition_slug.to_owned(),
            competition_name,
            scheduled_start_utc: comp_date.as_deref().unwrap_or(EPOCH_ISO).to_owned(),
            completed,
            status_name: status_name_str.to_owned(),
            status_detail: status_detail_str,
            period: comp_period.unwrap_or(1.0) as i64,
            display_clock: comp_clock.as_deref().unwrap_or("").to_owned(),
            venue: venue.as_deref().map(|s| s.trim().to_owned()),
            attendance: attendance.map(|a| a as i64),
            referee: referee.as_deref().map(|s| s.trim().to_owned()),
            home,
            away,
            key_events,
            momentum,
        })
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
            .join("../../fixtures/espn-epl-arsenal-bournemouth-20261213.json");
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

    #[test]
    fn fast_epl_handles_escapes_deep_nesting_order_and_rejects_invalid_json() {
        let deep_open = "{".repeat(70).replace('{', "{\"a\":");
        let deep_close = "}".repeat(70);
        let long_pad = "z".repeat(700);
        let json = format!(
            r##"{{
              "unusedLong": "{long_pad}",
              "unusedDeep": {deep_open}1{deep_close},
              "commentary": [{{
                "time": {{"value": 60, "displayValue": "1'"}},
                "text": "long commentary ignored \uD83D\uDC4F",
                "play": {{"id": 100, "type": {{"text": "Goal"}}, "team": {{"id": 1, "displayName": "Home FC"}}}}
              }}],
              "keyEvents": [{{
                "clock": {{"value": 2760, "displayValue": "45'+1'"}},
                "period": {{"number": 1}},
                "type": {{"text": "Own Goal"}},
                "team": {{"id": 1, "displayName": "Home FC"}},
                "scoringPlay": true,
                "\u0074ext": "Goal (pen) \u26BD",
                "participants": [{{"athlete": {{"displayName": "P1"}}}}, {{"athlete": {{"displayName": "P2"}}}}, {{"athlete": {{"displayName": "P3"}}}}]
              }}],
              "header": {{
                "league": {{"name": "PL"}},
                "competitions": [{{
                  "date": "2026-12-13T14:00:00Z",
                  "status": {{"period": 2, "displayClock": "90'", "type": {{"name": "STATUS_FULL_TIME", "state": "post", "completed": true, "shortDetail": "FT"}}}},
                  "competitors": [
                    {{"id": 1, "homeAway": "home", "score": "1", "winner": true, "team": {{"id": 1, "displayName": "Home FC", "color": "#abcdef"}}}},
                    {{"id": 2, "homeAway": "away", "score": 0, "winner": false, "team": {{"id": 2, "displayName": "Away FC"}}}}
                  ]
                }}]
              }}
            }}"##
        );
        let val: Value = serde_json::from_str(&json).expect("valid JSON");
        let from_val = parse_epl_match_summary(val, "99", "eng.1", false).expect("value parse");
        let from_str =
            parse_epl_match_summary_str(&json, "99", "eng.1", false).expect("fast parse");
        assert_eq!(from_str, from_val);
        assert_eq!(from_str.key_events[0].minute, 46);
        assert!(from_str.key_events[0].is_own_goal);
        assert!(from_str.key_events[0].is_penalty);
        assert_eq!(from_str.key_events[0].text, "Goal (pen) \u{26BD}");

        for bad in [
            r#"{"header":null} trailing"#,
            r#"{"x":[1,2}}"#,
            "{\"x\":\"a\nb\"}",
            r#"{"x":"\uDC00"}"#,
            r#"{"x":"\x"}"#,
            r#"{"x":[1,]}"#,
            r#"{"x":falsX}"#,
        ] {
            assert!(
                parse_epl_match_summary_str(bad, "1", "eng.1", false).is_err(),
                "expected error for malformed JSON: {bad}"
            );
        }
    }
}
