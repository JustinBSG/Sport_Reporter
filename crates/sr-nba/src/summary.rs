//! Rich ESPN NBA game summary parser matching `src/providers/espn/nbaSummary.ts`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};

use chrono::Utc;
use serde::de::{IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use sr_core::domain::BoxError;
use sr_core::http::{default_http_client, FetchOptions, HttpClient};
use sr_core::xml::normalize_iso_timestamp;

use crate::espn_schemas::{
    encode_uri_component, js_round, parse_float_js, parse_int_js, BorrowedStr, BorrowedStrOrNum,
    EspnHomeAway, EspnStatusState,
};

const ESPN_NBA_SUMMARY_URL: &str =
    "https://site.api.espn.com/apis/site/v2/sports/basketball/nba/summary?event=";

pub const ESPN_RIM_X: f64 = 25.0;
pub const ESPN_RIM_Y: f64 = 1.0;
pub const ESPN_BASELINE_Y: f64 = -4.25;
pub const ESPN_HALF_COURT_Y: f64 = 42.75;
pub const ESPN_PAINT_TOP_Y: f64 = 14.75;
pub const ESPN_CORNER_BREAK_Y: f64 = 9.95;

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

/// Deserializes only the first element of a JSON array and skips the rest without allocating a `Vec`.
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
        struct FirstItemVisitor<T>(std::marker::PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for FirstItemVisitor<T> {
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

        deserializer.deserialize_seq(FirstItemVisitor(std::marker::PhantomData))
    }
}

/// Deserializes only `participants[0].athlete.id` without allocating a `Vec<RawParticipant>`.
#[derive(Default)]
struct FirstParticipantId<'a>(Option<BorrowedStrOrNum<'a>>);

impl<'de: 'a, 'a> Deserialize<'de> for FirstParticipantId<'a> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct FirstParticipantVisitor<'a>(std::marker::PhantomData<&'a ()>);

        impl<'de: 'a, 'a> Visitor<'de> for FirstParticipantVisitor<'a> {
            type Value = FirstParticipantId<'a>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a participants sequence")
            }

            #[inline]
            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let id = seq
                    .next_element::<RawParticipant<'de>>()?
                    .and_then(|p| p.athlete.map(|a| a.id));
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(FirstParticipantId(id))
            }
        }

        deserializer.deserialize_seq(FirstParticipantVisitor(std::marker::PhantomData))
    }
}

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

// --- Raw ESPN summary deserialization types (zero-copy borrowed) ---

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLinescore<'a> {
    #[serde(default, borrow)]
    display_value: Option<BorrowedStrOrNum<'a>>,
    #[serde(default)]
    value: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderTeam<'a> {
    #[serde(borrow)]
    id: BorrowedStrOrNum<'a>,
    #[serde(borrow)]
    display_name: BorrowedStr<'a>,
    #[serde(default, borrow)]
    abbreviation: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    color: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderCompetitor<'a> {
    home_away: EspnHomeAway,
    #[serde(default)]
    winner: Option<bool>,
    #[serde(default, borrow)]
    score: Option<BorrowedStrOrNum<'a>>,
    #[serde(default, borrow)]
    linescores: Vec<RawLinescore<'a>>,
    #[serde(borrow)]
    team: RawHeaderTeam<'a>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderStatusType<'a> {
    #[serde(default, borrow)]
    name: Option<BorrowedStr<'a>>,
    #[serde(default)]
    state: Option<EspnStatusState>,
    #[serde(default)]
    completed: Option<bool>,
    #[serde(default, borrow)]
    short_detail: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHeaderStatus<'a> {
    #[serde(default)]
    period: Option<u32>,
    #[serde(default, borrow)]
    display_clock: Option<BorrowedStr<'a>>,
    #[serde(default, borrow, rename = "type")]
    status_type: Option<RawHeaderStatusType<'a>>,
}

#[derive(Deserialize)]
struct RawHeaderCompetition<'a> {
    #[serde(default, borrow)]
    id: Option<BorrowedStrOrNum<'a>>,
    #[serde(default, borrow)]
    date: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    status: Option<RawHeaderStatus<'a>>,
    #[serde(borrow)]
    competitors: Vec<RawHeaderCompetitor<'a>>,
}

#[derive(Deserialize)]
struct RawHeader<'a> {
    #[serde(default, borrow)]
    id: Option<BorrowedStrOrNum<'a>>,
    #[serde(borrow)]
    competitions: FirstItem<RawHeaderCompetition<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOfficial<'a> {
    #[serde(default, borrow)]
    display_name: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    full_name: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
struct RawGameInfo<'a> {
    #[serde(default, borrow)]
    officials: Vec<RawOfficial<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTeamStatItem<'a> {
    #[serde(borrow)]
    name: BorrowedStr<'a>,
    #[serde(default, borrow)]
    display_value: Option<BorrowedStrOrNum<'a>>,
}

#[derive(Deserialize)]
struct RawTeamRef<'a> {
    #[serde(borrow)]
    id: BorrowedStrOrNum<'a>,
}

#[derive(Deserialize)]
struct RawBoxscoreTeam<'a> {
    #[serde(borrow)]
    team: RawTeamRef<'a>,
    #[serde(default, borrow)]
    statistics: Vec<RawTeamStatItem<'a>>,
}

#[derive(Deserialize)]
struct RawPos<'a> {
    #[serde(default, borrow)]
    abbreviation: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAthleteInfo<'a> {
    #[serde(borrow)]
    id: BorrowedStrOrNum<'a>,
    #[serde(borrow)]
    display_name: BorrowedStr<'a>,
    #[serde(default, borrow)]
    short_name: Option<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    position: Option<RawPos<'a>>,
}

#[derive(Default)]
struct BorrowedStrOrNumVec<'a>(Vec<BorrowedStrOrNum<'a>>);

impl<'de: 'a, 'a> Deserialize<'de> for BorrowedStrOrNumVec<'a> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct VecVisitor<'a>(std::marker::PhantomData<&'a ()>);

        impl<'de: 'a, 'a> Visitor<'de> for VecVisitor<'a> {
            type Value = BorrowedStrOrNumVec<'a>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an optional array of strings or numbers")
            }

            #[inline]
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(BorrowedStrOrNumVec(Vec::new()))
            }

            #[inline]
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(BorrowedStrOrNumVec(Vec::new()))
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
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(14));
                while let Some(v) = seq.next_element::<BorrowedStrOrNum<'de>>()? {
                    out.push(v);
                }
                Ok(BorrowedStrOrNumVec(out))
            }
        }

        deserializer.deserialize_option(VecVisitor(std::marker::PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBoxscorePlayerAthlete<'a> {
    #[serde(default)]
    starter: bool,
    #[serde(default)]
    did_not_play: bool,
    #[serde(default, borrow)]
    reason: Option<BorrowedStr<'a>>,
    #[serde(borrow)]
    athlete: RawAthleteInfo<'a>,
    #[serde(default, borrow)]
    stats: BorrowedStrOrNumVec<'a>,
}

#[derive(Deserialize)]
struct RawPlayerStatGroup<'a> {
    #[serde(default, borrow)]
    labels: Vec<BorrowedStr<'a>>,
    #[serde(default, borrow)]
    athletes: Vec<RawBoxscorePlayerAthlete<'a>>,
}

#[derive(Deserialize)]
struct RawBoxscoreTeamPlayers<'a> {
    #[serde(borrow)]
    team: RawTeamRef<'a>,
    #[serde(default, borrow)]
    statistics: FirstItem<RawPlayerStatGroup<'a>>,
}

#[derive(Deserialize)]
struct RawRichBoxscore<'a> {
    #[serde(default, borrow)]
    teams: Vec<RawBoxscoreTeam<'a>>,
    #[serde(default, borrow)]
    players: Vec<RawBoxscoreTeamPlayers<'a>>,
}

#[derive(Deserialize)]
struct RawPlayType<'a> {
    #[serde(default, borrow)]
    text: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPlayPeriod {
    number: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPlayClock<'a> {
    #[serde(default, borrow)]
    display_value: Option<BorrowedStr<'a>>,
}

#[derive(Deserialize)]
struct RawParticipantAthlete<'a> {
    #[serde(borrow)]
    id: BorrowedStrOrNum<'a>,
}

#[derive(Deserialize)]
struct RawParticipant<'a> {
    #[serde(default, borrow)]
    athlete: Option<RawParticipantAthlete<'a>>,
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
struct RawPlay<'a> {
    #[serde(default, borrow, rename = "type")]
    play_type: Option<RawPlayType<'a>>,
    #[serde(default, borrow)]
    text: Option<BorrowedStr<'a>>,
    #[serde(default)]
    away_score: Option<f64>,
    #[serde(default)]
    home_score: Option<f64>,
    #[serde(default)]
    period: Option<RawPlayPeriod>,
    #[serde(default, borrow)]
    clock: Option<RawPlayClock<'a>>,
    #[serde(default)]
    scoring_play: bool,
    #[serde(default)]
    score_value: f64,
    #[serde(default)]
    points_attempted: Option<f64>,
    #[serde(default)]
    shooting_play: bool,
    #[serde(default, borrow)]
    team: Option<RawTeamRef<'a>>,
    #[serde(default, borrow)]
    participants: FirstParticipantId<'a>,
    #[serde(default)]
    coordinate: Option<RawCoordinate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRichSummary<'a> {
    #[serde(default, borrow)]
    header: Option<RawHeader<'a>>,
    #[serde(default, borrow)]
    game_info: Option<RawGameInfo<'a>>,
    #[serde(default, borrow)]
    boxscore: Option<RawRichBoxscore<'a>>,
    #[serde(default, borrow)]
    plays: Vec<RawPlay<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCardSummary<'a> {
    #[serde(default, borrow)]
    header: Option<RawHeader<'a>>,
    #[serde(default, borrow)]
    game_info: Option<RawGameInfo<'a>>,
    #[serde(default, borrow)]
    boxscore: Option<RawRichBoxscore<'a>>,
}

fn normalize_color_hex(raw: Option<&str>, fallback: &str) -> String {
    if let Some(raw) = raw {
        let clean = raw.strip_prefix('#').unwrap_or(raw).trim();
        if clean.len() == 6 && clean.bytes().all(|b| b.is_ascii_hexdigit()) {
            let mut out = String::with_capacity(7);
            out.push('#');
            for b in clean.bytes() {
                out.push(b.to_ascii_lowercase() as char);
            }
            return out;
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

#[inline]
fn parse_clock_remaining_seconds(clock: Option<&str>) -> f64 {
    let Some(clock) = clock else {
        return 0.0;
    };
    let trimmed = clock.trim();
    if let Some((m_str, s_str)) = trimmed.split_once(':') {
        let mins = parse_int_js(Some(m_str), 0) as f64;
        let sb = s_str.as_bytes();
        // Fast path for standard MM:SS or MM:SS.d basketball clocks.
        if !sb.is_empty() && sb.len() <= 5 && sb[0].is_ascii_digit() {
            let mut idx = 0usize;
            let mut secs = 0i64;
            while idx < sb.len() && sb[idx].is_ascii_digit() {
                secs = secs * 10 + (sb[idx] - b'0') as i64;
                idx += 1;
            }
            if idx == sb.len() {
                return mins * 60.0 + secs as f64;
            }
            if sb[idx] == b'.' && idx + 1 < sb.len() && sb[idx + 1].is_ascii_digit() {
                let mut frac = 0i64;
                let mut scale = 1.0_f64;
                let mut j = idx + 1;
                while j < sb.len() && sb[j].is_ascii_digit() {
                    frac = frac * 10 + (sb[j] - b'0') as i64;
                    scale *= 10.0;
                    j += 1;
                }
                if j == sb.len() {
                    return mins * 60.0 + secs as f64 + (frac as f64 / scale);
                }
            }
        }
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

fn parse_team_stats(stats_list: &[RawTeamStatItem<'_>]) -> NbaTeamBoxStats {
    let mut fg: Option<&str> = None;
    let mut fg_pct: Option<&str> = None;
    let mut three_pt: Option<&str> = None;
    let mut three_pt_pct: Option<&str> = None;
    let mut ft: Option<&str> = None;
    let mut ft_pct: Option<&str> = None;
    let mut total_rebounds: Option<&str> = None;
    let mut offensive_rebounds: Option<&str> = None;
    let mut defensive_rebounds: Option<&str> = None;
    let mut assists: Option<&str> = None;
    let mut steals: Option<&str> = None;
    let mut blocks: Option<&str> = None;
    let mut total_turnovers: Option<&str> = None;
    let mut turnovers: Option<&str> = None;
    let mut points_in_paint: Option<&str> = None;
    let mut fast_break_points: Option<&str> = None;
    let mut turnover_points: Option<&str> = None;
    let mut largest_lead: Option<&str> = None;
    let mut lead_changes: Option<&str> = None;

    for s in stats_list {
        let val = s
            .display_value
            .as_ref()
            .map_or("", BorrowedStrOrNum::as_str);
        match s.name.as_str() {
            "fieldGoalsMade-fieldGoalsAttempted" => fg = Some(val),
            "fieldGoalPct" => fg_pct = Some(val),
            "threePointFieldGoalsMade-threePointFieldGoalsAttempted" => three_pt = Some(val),
            "threePointFieldGoalPct" => three_pt_pct = Some(val),
            "freeThrowsMade-freeThrowsAttempted" => ft = Some(val),
            "freeThrowPct" => ft_pct = Some(val),
            "totalRebounds" => total_rebounds = Some(val),
            "offensiveRebounds" => offensive_rebounds = Some(val),
            "defensiveRebounds" => defensive_rebounds = Some(val),
            "assists" => assists = Some(val),
            "steals" => steals = Some(val),
            "blocks" => blocks = Some(val),
            "totalTurnovers" => total_turnovers = Some(val),
            "turnovers" => turnovers = Some(val),
            "pointsInPaint" => points_in_paint = Some(val),
            "fastBreakPoints" => fast_break_points = Some(val),
            "turnoverPoints" => turnover_points = Some(val),
            "largestLead" => largest_lead = Some(val),
            "leadChanges" => lead_changes = Some(val),
            _ => {}
        }
    }

    NbaTeamBoxStats {
        fg: fg.unwrap_or("0-0").to_owned(),
        fg_pct: parse_float_js(fg_pct, 0.0),
        three_pt: three_pt.unwrap_or("0-0").to_owned(),
        three_pt_pct: parse_float_js(three_pt_pct, 0.0),
        ft: ft.unwrap_or("0-0").to_owned(),
        ft_pct: parse_float_js(ft_pct, 0.0),
        rebounds: parse_int_js(total_rebounds, 0),
        offensive_rebounds: parse_int_js(offensive_rebounds, 0),
        defensive_rebounds: parse_int_js(defensive_rebounds, 0),
        assists: parse_int_js(assists, 0),
        steals: parse_int_js(steals, 0),
        blocks: parse_int_js(blocks, 0),
        turnovers: parse_int_js(total_turnovers.or(turnovers), 0),
        points_in_paint: parse_int_js(points_in_paint, 0),
        fast_break_points: parse_int_js(fast_break_points, 0),
        turnover_points: parse_int_js(turnover_points, 0),
        largest_lead: parse_int_js(largest_lead, 0),
        lead_changes: parse_int_js(lead_changes, 0),
    }
}

#[derive(Default)]
struct StatCols {
    min: Option<usize>,
    pts: Option<usize>,
    reb: Option<usize>,
    ast: Option<usize>,
    stl: Option<usize>,
    blk: Option<usize>,
    to: Option<usize>,
    fg: Option<usize>,
    three_pt: Option<usize>,
    ft: Option<usize>,
    plus_minus: Option<usize>,
}

fn parse_players(block: Option<&RawBoxscoreTeamPlayers<'_>>) -> Vec<NbaPlayerBoxLine> {
    let Some(stat_group) = block.and_then(|b| b.statistics.0.as_ref()) else {
        return Vec::new();
    };

    let mut cols = StatCols::default();
    for (idx, label) in stat_group.labels.iter().enumerate() {
        let s = label.as_str();
        if s.eq_ignore_ascii_case("MIN") {
            cols.min = Some(idx);
        } else if s.eq_ignore_ascii_case("PTS") {
            cols.pts = Some(idx);
        } else if s.eq_ignore_ascii_case("REB") {
            cols.reb = Some(idx);
        } else if s.eq_ignore_ascii_case("AST") {
            cols.ast = Some(idx);
        } else if s.eq_ignore_ascii_case("STL") {
            cols.stl = Some(idx);
        } else if s.eq_ignore_ascii_case("BLK") {
            cols.blk = Some(idx);
        } else if s.eq_ignore_ascii_case("TO") {
            cols.to = Some(idx);
        } else if s.eq_ignore_ascii_case("FG") {
            cols.fg = Some(idx);
        } else if s.eq_ignore_ascii_case("3PT") {
            cols.three_pt = Some(idx);
        } else if s.eq_ignore_ascii_case("FT") {
            cols.ft = Some(idx);
        } else if s == "+/-" {
            cols.plus_minus = Some(idx);
        }
    }

    #[inline]
    fn read_opt<'a>(stats: &'a [BorrowedStrOrNum<'_>], col: Option<usize>) -> Option<&'a str> {
        col.and_then(|idx| stats.get(idx))
            .map(BorrowedStrOrNum::as_str)
    }

    let mut players = Vec::with_capacity(stat_group.athletes.len());
    for entry in &stat_group.athletes {
        let stats = entry.stats.0.as_slice();
        let did_not_play = entry.did_not_play || stats.is_empty();
        let dnp_reason = if did_not_play {
            entry
                .reason
                .as_ref()
                .map(|s| s.as_str().trim())
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
        } else {
            None
        };
        let display_name = entry.athlete.display_name.as_str();
        players.push(NbaPlayerBoxLine {
            player_id: entry.athlete.id.as_str().to_owned(),
            name: display_name.to_owned(),
            short_name: entry
                .athlete
                .short_name
                .as_ref()
                .map_or(display_name, BorrowedStr::as_str)
                .to_owned(),
            position: entry
                .athlete
                .position
                .as_ref()
                .and_then(|p| p.abbreviation.as_ref())
                .map_or("", BorrowedStr::as_str)
                .to_owned(),
            starter: entry.starter,
            did_not_play,
            dnp_reason,
            minutes: read_opt(stats, cols.min).unwrap_or("0").to_owned(),
            points: parse_int_js(read_opt(stats, cols.pts), 0),
            rebounds: parse_int_js(read_opt(stats, cols.reb), 0),
            assists: parse_int_js(read_opt(stats, cols.ast), 0),
            steals: parse_int_js(read_opt(stats, cols.stl), 0),
            blocks: parse_int_js(read_opt(stats, cols.blk), 0),
            turnovers: parse_int_js(read_opt(stats, cols.to), 0),
            fg: read_opt(stats, cols.fg).unwrap_or("0-0").to_owned(),
            three_pt: read_opt(stats, cols.three_pt).unwrap_or("0-0").to_owned(),
            ft: read_opt(stats, cols.ft).unwrap_or("0-0").to_owned(),
            plus_minus: read_opt(stats, cols.plus_minus).unwrap_or("0").to_owned(),
        });
    }
    players
}

pub fn parse_nba_game_summary(
    raw: &Value,
    fallback_event_id: &str,
    for_living_card: bool,
) -> Result<NbaGameSummary, BoxError> {
    let parsed = if for_living_card {
        let card = RawCardSummary::deserialize(raw)?;
        RawRichSummary {
            header: card.header,
            game_info: card.game_info,
            boxscore: card.boxscore,
            plays: Vec::new(),
        }
    } else {
        RawRichSummary::deserialize(raw)?
    };

    build_nba_game_summary(parsed, fallback_event_id, for_living_card)
}

pub fn parse_nba_game_summary_str(
    raw_json: &str,
    fallback_event_id: &str,
    for_living_card: bool,
) -> Result<NbaGameSummary, BoxError> {
    fast_nba::parse_nba_summary_fast(raw_json, fallback_event_id, for_living_card)
}

mod fast_nba {
    use super::*;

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
                    // SAFETY: `self.input` is valid UTF-8 and both bounds are ASCII `"` bytes.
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
            // SAFETY: `start..first_bs` lies between valid ASCII boundaries in `self.input`.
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
        fn read_u32(&mut self) -> Result<u32, &'static str> {
            let start = self.pos;
            let (end, neg, is_int, acc, int_len) = self.scan_number_end(start)?;
            self.pos = end;
            if is_int && !neg && int_len <= 9 {
                return Ok(acc as u32);
            }
            self.input[start..end]
                .parse::<u32>()
                .map_err(|_| "invalid JSON u32")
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
            if v == 0.0 {
                Ok(Cow::Borrowed("0"))
            } else if v.is_finite() && v.fract() == 0.0 && v.abs() < (i64::MAX as f64) {
                Ok(Cow::Owned((v as i64).to_string()))
            } else {
                Ok(Cow::Owned(v.to_string()))
            }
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
        /// Returns `Some(borrowed)` when unescaped, or `None` when unescaped into `self.key_buf`.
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

    struct FastComp<'a> {
        home_away: Option<EspnHomeAway>,
        winner: Option<bool>,
        score: Option<Cow<'a, str>>,
        linescores: Vec<i64>,
        team_id: Option<Cow<'a, str>>,
        team_name: Option<Cow<'a, str>>,
        team_abbr: Option<Cow<'a, str>>,
        team_color: Option<Cow<'a, str>>,
    }

    struct FastHeader<'a> {
        header_id: Option<Cow<'a, str>>,
        comp_id: Option<Cow<'a, str>>,
        date: Option<Cow<'a, str>>,
        period: Option<u32>,
        display_clock: Option<Cow<'a, str>>,
        status_name: Option<Cow<'a, str>>,
        status_state: Option<EspnStatusState>,
        status_completed: Option<bool>,
        short_detail: Option<Cow<'a, str>>,
        competitors: Vec<FastComp<'a>>,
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
    fn parse_header<'a>(r: &mut JsonReader<'a>) -> Result<Option<FastHeader<'a>>, &'static str> {
        if r.try_consume_null()? {
            return Ok(None);
        }
        let mut header_id = None;
        let mut comp_id = None;
        let mut date = None;
        let mut period = None;
        let mut display_clock = None;
        let mut status_name = None;
        let mut status_state = None;
        let mut status_completed = None;
        let mut short_detail = None;
        let mut competitors = Vec::with_capacity(2);
        let mut has_comp = false;

        for_obj!(
            r,
            key,
            match key {
                "id" => {
                    if !r.try_consume_null()? {
                        header_id = Some(r.read_str_or_num_cow()?);
                    }
                }
                "competitions" => for_arr!(r, idx, {
                    if idx != 0 {
                        r.skip_value()?;
                    } else {
                        has_comp = true;
                        for_obj!(
                            r,
                            ckey,
                            match ckey {
                                "id" => {
                                    if !r.try_consume_null()? {
                                        comp_id = Some(r.read_str_or_num_cow()?);
                                    }
                                }
                                "date" => {
                                    if !r.try_consume_null()? {
                                        date = Some(r.read_str_cow()?);
                                    }
                                }
                                "status" => {
                                    if !r.try_consume_null()? {
                                        for_obj!(
                                            r,
                                            skey,
                                            match skey {
                                                "period" => {
                                                    if !r.try_consume_null()? {
                                                        period = Some(r.read_u32()?);
                                                    }
                                                }
                                                "displayClock" => {
                                                    if !r.try_consume_null()? {
                                                        display_clock = Some(r.read_str_cow()?);
                                                    }
                                                }
                                                "type" => {
                                                    if !r.try_consume_null()? {
                                                        for_obj!(
                                                            r,
                                                            tkey,
                                                            match tkey {
                                                                "name" => {
                                                                    if !r.try_consume_null()? {
                                                                        status_name =
                                                                            Some(r.read_str_cow()?);
                                                                    }
                                                                }
                                                                "state" => {
                                                                    if !r.try_consume_null()? {
                                                                        let s = r.read_str_cow()?;
                                                                        status_state = Some(match s.as_ref() {
                                                            "pre" => EspnStatusState::Pre,
                                                            "in" => EspnStatusState::In,
                                                            "post" => EspnStatusState::Post,
                                                            _ => return Err("invalid status state"),
                                                        });
                                                                    }
                                                                }
                                                                "completed" => {
                                                                    if !r.try_consume_null()? {
                                                                        status_completed =
                                                                            Some(r.read_bool()?);
                                                                    }
                                                                }
                                                                "shortDetail" => {
                                                                    if !r.try_consume_null()? {
                                                                        short_detail =
                                                                            Some(r.read_str_cow()?);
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
                                "competitors" => for_arr!(r, _ci, {
                                    let mut home_away = None;
                                    let mut winner = None;
                                    let mut score = None;
                                    let mut linescores = Vec::with_capacity(4);
                                    let mut team_id = None;
                                    let mut team_name = None;
                                    let mut team_abbr = None;
                                    let mut team_color = None;

                                    for_obj!(
                                        r,
                                        k,
                                        match k {
                                            "homeAway" => {
                                                let s = r.read_str_cow()?;
                                                home_away = Some(match s.as_ref() {
                                                    "home" => EspnHomeAway::Home,
                                                    "away" => EspnHomeAway::Away,
                                                    _ => return Err("invalid homeAway"),
                                                });
                                            }
                                            "winner" => {
                                                if !r.try_consume_null()? {
                                                    winner = Some(r.read_bool()?);
                                                }
                                            }
                                            "score" => {
                                                if !r.try_consume_null()? {
                                                    score = Some(r.read_str_or_num_cow()?);
                                                }
                                            }
                                            "linescores" => for_arr!(r, _li, {
                                                let mut dv: Option<Cow<'a, str>> = None;
                                                let mut val: Option<f64> = None;
                                                for_obj!(
                                                    r,
                                                    lk,
                                                    match lk {
                                                        "displayValue" => {
                                                            if !r.try_consume_null()? {
                                                                dv = Some(r.read_str_or_num_cow()?);
                                                            }
                                                        }
                                                        "value" => {
                                                            if !r.try_consume_null()? {
                                                                val = Some(r.read_f64()?);
                                                            }
                                                        }
                                                        _ => r.skip_value()?,
                                                    }
                                                );
                                                let ls = match val {
                                                    Some(v) if v.is_finite() => v.trunc() as i64,
                                                    _ => parse_int_js(dv.as_deref(), 0),
                                                };
                                                linescores.push(ls);
                                            }),
                                            "team" => for_obj!(
                                                r,
                                                tk,
                                                match tk {
                                                    "id" =>
                                                        team_id = Some(r.read_str_or_num_cow()?),
                                                    "displayName" =>
                                                        team_name = Some(r.read_str_cow()?),
                                                    "abbreviation" => {
                                                        if !r.try_consume_null()? {
                                                            team_abbr = Some(r.read_str_cow()?);
                                                        }
                                                    }
                                                    "color" => {
                                                        if !r.try_consume_null()? {
                                                            team_color = Some(r.read_str_cow()?);
                                                        }
                                                    }
                                                    _ => r.skip_value()?,
                                                }
                                            ),
                                            _ => r.skip_value()?,
                                        }
                                    );

                                    if home_away.is_none()
                                        || team_id.is_none()
                                        || team_name.is_none()
                                    {
                                        return Err("competitor missing required fields");
                                    }
                                    competitors.push(FastComp {
                                        home_away,
                                        winner,
                                        score,
                                        linescores,
                                        team_id,
                                        team_name,
                                        team_abbr,
                                        team_color,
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

        if !has_comp {
            return Ok(None);
        }
        Ok(Some(FastHeader {
            header_id,
            comp_id,
            date,
            period,
            display_clock,
            status_name,
            status_state,
            status_completed,
            short_detail,
            competitors,
        }))
    }

    #[inline]
    fn parse_team_stats_fast<'a>(r: &mut JsonReader<'a>) -> Result<NbaTeamBoxStats, &'static str> {
        let mut fg: Option<Cow<'a, str>> = None;
        let mut fg_pct: Option<Cow<'a, str>> = None;
        let mut three_pt: Option<Cow<'a, str>> = None;
        let mut three_pt_pct: Option<Cow<'a, str>> = None;
        let mut ft: Option<Cow<'a, str>> = None;
        let mut ft_pct: Option<Cow<'a, str>> = None;
        let mut total_rebounds: Option<Cow<'a, str>> = None;
        let mut offensive_rebounds: Option<Cow<'a, str>> = None;
        let mut defensive_rebounds: Option<Cow<'a, str>> = None;
        let mut assists: Option<Cow<'a, str>> = None;
        let mut steals: Option<Cow<'a, str>> = None;
        let mut blocks: Option<Cow<'a, str>> = None;
        let mut total_turnovers: Option<Cow<'a, str>> = None;
        let mut turnovers: Option<Cow<'a, str>> = None;
        let mut points_in_paint: Option<Cow<'a, str>> = None;
        let mut fast_break_points: Option<Cow<'a, str>> = None;
        let mut turnover_points: Option<Cow<'a, str>> = None;
        let mut largest_lead: Option<Cow<'a, str>> = None;
        let mut lead_changes: Option<Cow<'a, str>> = None;

        for_arr!(r, _si, {
            let mut name: Option<Cow<'a, str>> = None;
            let mut dv: Option<Cow<'a, str>> = None;
            for_obj!(
                r,
                sk,
                match sk {
                    "name" => name = Some(r.read_str_cow()?),
                    "displayValue" => {
                        if !r.try_consume_null()? {
                            dv = Some(r.read_str_or_num_cow()?);
                        }
                    }
                    _ => r.skip_value()?,
                }
            );
            let Some(name) = name else {
                return Err("team stat missing name");
            };
            let v = dv.unwrap_or(Cow::Borrowed(""));
            match name.as_ref() {
                "fieldGoalsMade-fieldGoalsAttempted" => fg = Some(v),
                "fieldGoalPct" => fg_pct = Some(v),
                "threePointFieldGoalsMade-threePointFieldGoalsAttempted" => three_pt = Some(v),
                "threePointFieldGoalPct" => three_pt_pct = Some(v),
                "freeThrowsMade-freeThrowsAttempted" => ft = Some(v),
                "freeThrowPct" => ft_pct = Some(v),
                "totalRebounds" => total_rebounds = Some(v),
                "offensiveRebounds" => offensive_rebounds = Some(v),
                "defensiveRebounds" => defensive_rebounds = Some(v),
                "assists" => assists = Some(v),
                "steals" => steals = Some(v),
                "blocks" => blocks = Some(v),
                "totalTurnovers" => total_turnovers = Some(v),
                "turnovers" => turnovers = Some(v),
                "pointsInPaint" => points_in_paint = Some(v),
                "fastBreakPoints" => fast_break_points = Some(v),
                "turnoverPoints" => turnover_points = Some(v),
                "largestLead" => largest_lead = Some(v),
                "leadChanges" => lead_changes = Some(v),
                _ => {}
            }
        });

        Ok(NbaTeamBoxStats {
            fg: fg.as_deref().unwrap_or("0-0").to_owned(),
            fg_pct: parse_float_js(fg_pct.as_deref(), 0.0),
            three_pt: three_pt.as_deref().unwrap_or("0-0").to_owned(),
            three_pt_pct: parse_float_js(three_pt_pct.as_deref(), 0.0),
            ft: ft.as_deref().unwrap_or("0-0").to_owned(),
            ft_pct: parse_float_js(ft_pct.as_deref(), 0.0),
            rebounds: parse_int_js(total_rebounds.as_deref(), 0),
            offensive_rebounds: parse_int_js(offensive_rebounds.as_deref(), 0),
            defensive_rebounds: parse_int_js(defensive_rebounds.as_deref(), 0),
            assists: parse_int_js(assists.as_deref(), 0),
            steals: parse_int_js(steals.as_deref(), 0),
            blocks: parse_int_js(blocks.as_deref(), 0),
            turnovers: parse_int_js(total_turnovers.as_deref().or(turnovers.as_deref()), 0),
            points_in_paint: parse_int_js(points_in_paint.as_deref(), 0),
            fast_break_points: parse_int_js(fast_break_points.as_deref(), 0),
            turnover_points: parse_int_js(turnover_points.as_deref(), 0),
            largest_lead: parse_int_js(largest_lead.as_deref(), 0),
            lead_changes: parse_int_js(lead_changes.as_deref(), 0),
        })
    }

    type NameRefPair<'a> = (Cow<'a, str>, Cow<'a, str>);
    type BoxPlayersParsed<'a> = (Vec<NbaPlayerBoxLine>, Vec<NameRefPair<'a>>);
    type BoxNameRefsEntry<'a> = (Cow<'a, str>, Vec<NameRefPair<'a>>);

    #[inline]
    fn parse_boxscore_players_fast<'a>(
        r: &mut JsonReader<'a>,
        tmp_stats: &mut Vec<Cow<'a, str>>,
    ) -> Result<BoxPlayersParsed<'a>, &'static str> {
        let mut cols = StatCols::default();
        let mut players = Vec::with_capacity(16);
        let mut name_refs = Vec::with_capacity(16);

        for_arr!(r, idx, {
            if idx != 0 {
                r.skip_value()?;
            } else {
                for_obj!(
                    r,
                    gk,
                    match gk {
                        "labels" => for_arr!(r, lidx, {
                            let s = r.read_str_cow()?;
                            let ls = s.as_ref();
                            if ls.eq_ignore_ascii_case("MIN") {
                                cols.min = Some(lidx);
                            } else if ls.eq_ignore_ascii_case("PTS") {
                                cols.pts = Some(lidx);
                            } else if ls.eq_ignore_ascii_case("REB") {
                                cols.reb = Some(lidx);
                            } else if ls.eq_ignore_ascii_case("AST") {
                                cols.ast = Some(lidx);
                            } else if ls.eq_ignore_ascii_case("STL") {
                                cols.stl = Some(lidx);
                            } else if ls.eq_ignore_ascii_case("BLK") {
                                cols.blk = Some(lidx);
                            } else if ls.eq_ignore_ascii_case("TO") {
                                cols.to = Some(lidx);
                            } else if ls.eq_ignore_ascii_case("FG") {
                                cols.fg = Some(lidx);
                            } else if ls.eq_ignore_ascii_case("3PT") {
                                cols.three_pt = Some(lidx);
                            } else if ls.eq_ignore_ascii_case("FT") {
                                cols.ft = Some(lidx);
                            } else if ls == "+/-" {
                                cols.plus_minus = Some(lidx);
                            }
                        }),
                        "athletes" => for_arr!(r, _ai, {
                            let mut starter = false;
                            let mut dnp = false;
                            let mut reason: Option<Cow<'a, str>> = None;
                            let mut aid: Option<Cow<'a, str>> = None;
                            let mut name: Option<Cow<'a, str>> = None;
                            let mut short_name: Option<Cow<'a, str>> = None;
                            let mut pos_abbr: Option<Cow<'a, str>> = None;
                            tmp_stats.clear();

                            for_obj!(
                                r,
                                ak,
                                match ak {
                                    "starter" => starter = r.read_bool()?,
                                    "didNotPlay" => dnp = r.read_bool()?,
                                    "reason" => {
                                        if !r.try_consume_null()? {
                                            reason = Some(r.read_str_cow()?);
                                        }
                                    }
                                    "athlete" => for_obj!(
                                        r,
                                        ik,
                                        match ik {
                                            "id" => aid = Some(r.read_str_or_num_cow()?),
                                            "displayName" => name = Some(r.read_str_cow()?),
                                            "shortName" => {
                                                if !r.try_consume_null()? {
                                                    short_name = Some(r.read_str_cow()?);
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
                                                            _ => r.skip_value()?,
                                                        }
                                                    );
                                                }
                                            }
                                            _ => r.skip_value()?,
                                        }
                                    ),
                                    "stats" => {
                                        if !r.try_consume_null()? {
                                            for_arr!(r, _si, {
                                                tmp_stats.push(r.read_str_or_num_cow()?);
                                            });
                                        }
                                    }
                                    _ => r.skip_value()?,
                                }
                            );

                            let aid = aid.ok_or("athlete missing id")?;
                            let name = name.ok_or("athlete missing displayName")?;
                            let did_not_play = dnp || tmp_stats.is_empty();
                            let dnp_reason = if did_not_play {
                                reason
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(ToOwned::to_owned)
                            } else {
                                None
                            };
                            let read_s = |c: Option<usize>| -> Option<&str> {
                                c.and_then(|i| tmp_stats.get(i)).map(Cow::as_ref)
                            };
                            let name_str = name.as_ref();
                            name_refs.push((aid.clone(), name.clone()));
                            players.push(NbaPlayerBoxLine {
                                player_id: aid.as_ref().to_owned(),
                                name: name_str.to_owned(),
                                short_name: short_name.as_deref().unwrap_or(name_str).to_owned(),
                                position: pos_abbr.as_deref().unwrap_or("").to_owned(),
                                starter,
                                did_not_play,
                                dnp_reason,
                                minutes: read_s(cols.min).unwrap_or("0").to_owned(),
                                points: parse_int_js(read_s(cols.pts), 0),
                                rebounds: parse_int_js(read_s(cols.reb), 0),
                                assists: parse_int_js(read_s(cols.ast), 0),
                                steals: parse_int_js(read_s(cols.stl), 0),
                                blocks: parse_int_js(read_s(cols.blk), 0),
                                turnovers: parse_int_js(read_s(cols.to), 0),
                                fg: read_s(cols.fg).unwrap_or("0-0").to_owned(),
                                three_pt: read_s(cols.three_pt).unwrap_or("0-0").to_owned(),
                                ft: read_s(cols.ft).unwrap_or("0-0").to_owned(),
                                plus_minus: read_s(cols.plus_minus).unwrap_or("0").to_owned(),
                            });
                        }),
                        _ => r.skip_value()?,
                    }
                );
            }
        });
        Ok((players, name_refs))
    }

    pub(super) fn parse_nba_summary_fast(
        raw_json: &str,
        fallback_event_id: &str,
        for_living_card: bool,
    ) -> Result<NbaGameSummary, BoxError> {
        let mut r = JsonReader::new(raw_json);
        r.skip_ws();

        let mut header: Option<FastHeader<'_>> = None;
        let mut officials: Vec<String> = Vec::new();
        let mut box_teams: Vec<(Cow<'_, str>, NbaTeamBoxStats)> = Vec::with_capacity(2);
        let mut box_players: Vec<(Cow<'_, str>, Vec<NbaPlayerBoxLine>)> = Vec::with_capacity(2);
        let mut box_name_refs: Vec<BoxNameRefsEntry<'_>> = Vec::with_capacity(2);
        let mut tmp_stats: Vec<Cow<'_, str>> = Vec::with_capacity(16);

        let mut player_name_by_id: HashMap<
            Cow<'_, str>,
            (usize, usize),
            BuildHasherDefault<FxHasher>,
        > = HashMap::default();
        let mut player_map_built = false;

        let mut shots: Vec<NbaShotEvent> =
            Vec::with_capacity(if for_living_card { 0 } else { 200 });
        let mut pending_shot_players: Vec<usize> = Vec::new();
        let mut lead_timeline: Vec<NbaLeadPoint> =
            Vec::with_capacity(if for_living_card { 1 } else { 200 });
        lead_timeline.push(NbaLeadPoint {
            elapsed_seconds: 0.0,
            period: 1,
            clock: "12:00".to_owned(),
            home_score: 0,
            away_score: 0,
            diff: 0,
        });
        let mut max_play_period: u32 = 0;

        for_obj!(
            r,
            key,
            match key {
                "header" => header = parse_header(&mut r)?,
                "gameInfo" => {
                    if !r.try_consume_null()? {
                        for_obj!(
                            r,
                            gk,
                            match gk {
                                "officials" => for_arr!(r, _oi, {
                                    let mut display_name: Option<Cow<'_, str>> = None;
                                    let mut full_name: Option<Cow<'_, str>> = None;
                                    for_obj!(
                                        r,
                                        ok,
                                        match ok {
                                            "displayName" => {
                                                if !r.try_consume_null()? {
                                                    display_name = Some(r.read_str_cow()?);
                                                }
                                            }
                                            "fullName" => {
                                                if !r.try_consume_null()? {
                                                    full_name = Some(r.read_str_cow()?);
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
                                            full_name
                                                .as_deref()
                                                .map(str::trim)
                                                .filter(|s| !s.is_empty())
                                        });
                                    if let Some(n) = name {
                                        officials.push(n.to_owned());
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
                                    let mut tid: Option<Cow<'_, str>> = None;
                                    let mut stats: Option<NbaTeamBoxStats> = None;
                                    for_obj!(
                                        r,
                                        tk,
                                        match tk {
                                            "team" => for_obj!(
                                                r,
                                                ik,
                                                match ik {
                                                    "id" => tid = Some(r.read_str_or_num_cow()?),
                                                    _ => r.skip_value()?,
                                                }
                                            ),
                                            "statistics" =>
                                                stats = Some(parse_team_stats_fast(&mut r)?),
                                            _ => r.skip_value()?,
                                        }
                                    );
                                    let tid = tid.ok_or("boxscore team missing id")?;
                                    box_teams.push((
                                        tid,
                                        stats.unwrap_or_else(|| parse_team_stats(&[])),
                                    ));
                                }),
                                "players" => for_arr!(r, _pi, {
                                    let mut tid: Option<Cow<'_, str>> = None;
                                    let mut players = Vec::new();
                                    let mut refs = Vec::new();
                                    for_obj!(
                                        r,
                                        pk,
                                        match pk {
                                            "team" => for_obj!(
                                                r,
                                                ik,
                                                match ik {
                                                    "id" => tid = Some(r.read_str_or_num_cow()?),
                                                    _ => r.skip_value()?,
                                                }
                                            ),
                                            "statistics" => {
                                                let pair = parse_boxscore_players_fast(
                                                    &mut r,
                                                    &mut tmp_stats,
                                                )?;
                                                players = pair.0;
                                                refs = pair.1;
                                            }
                                            _ => r.skip_value()?,
                                        }
                                    );
                                    let tid = tid.ok_or("boxscore players missing team id")?;
                                    box_name_refs.push((tid.clone(), refs));
                                    box_players.push((tid, players));
                                }),
                                _ => r.skip_value()?,
                            }
                        );
                    }
                }
                "plays" => {
                    if for_living_card {
                        r.skip_value()?;
                    } else {
                        if !player_map_built && !box_name_refs.is_empty() {
                            if let Some(ref hdr) = header {
                                let home_id = hdr
                                    .competitors
                                    .iter()
                                    .find(|c| c.home_away == Some(EspnHomeAway::Home))
                                    .and_then(|c| c.team_id.as_deref());
                                let away_id = hdr
                                    .competitors
                                    .iter()
                                    .find(|c| c.home_away == Some(EspnHomeAway::Away))
                                    .and_then(|c| c.team_id.as_deref());
                                if let (Some(hid), Some(aid)) = (home_id, away_id) {
                                    let mut cap = 0usize;
                                    for (_, ps) in &box_name_refs {
                                        cap += ps.len();
                                    }
                                    player_name_by_id = HashMap::with_capacity_and_hasher(
                                        cap,
                                        BuildHasherDefault::default(),
                                    );
                                    if let Some((ti, (_, hps))) = box_name_refs
                                        .iter()
                                        .enumerate()
                                        .rfind(|(_, (id, _))| id.as_ref() == hid)
                                    {
                                        for (pi, (pid, _)) in hps.iter().enumerate() {
                                            player_name_by_id.insert(pid.clone(), (ti, pi));
                                        }
                                    }
                                    if let Some((ti, (_, aps))) = box_name_refs
                                        .iter()
                                        .enumerate()
                                        .rfind(|(_, (id, _))| id.as_ref() == aid)
                                    {
                                        for (pi, (pid, _)) in aps.iter().enumerate() {
                                            player_name_by_id.insert(pid.clone(), (ti, pi));
                                        }
                                    }
                                    player_map_built = true;
                                }
                            }
                        }
                        for_arr!(r, _pli, {
                            let mut type_text: Option<Cow<'_, str>> = None;
                            let mut desc: Option<Cow<'_, str>> = None;
                            let mut away_score_f: Option<f64> = None;
                            let mut home_score_f: Option<f64> = None;
                            let mut period_num: Option<u32> = None;
                            let mut clock_dv: Option<Cow<'_, str>> = None;
                            let mut scoring_play = false;
                            let mut score_value = 0.0_f64;
                            let mut points_attempted: Option<f64> = None;
                            let mut shooting_play = false;
                            let mut team_id: Option<Cow<'_, str>> = None;
                            let mut participant0_id: Option<Cow<'_, str>> = None;
                            let mut coord_x: Option<f64> = None;
                            let mut coord_y: Option<f64> = None;

                            for_obj!(
                                r,
                                pk,
                                match pk {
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
                                    "text" => {
                                        if !r.try_consume_null()? {
                                            desc = Some(r.read_str_cow()?);
                                        }
                                    }
                                    "awayScore" => {
                                        if !r.try_consume_null()? {
                                            away_score_f = Some(r.read_f64()?);
                                        }
                                    }
                                    "homeScore" => {
                                        if !r.try_consume_null()? {
                                            home_score_f = Some(r.read_f64()?);
                                        }
                                    }
                                    "period" => {
                                        if !r.try_consume_null()? {
                                            for_obj!(
                                                r,
                                                perk,
                                                match perk {
                                                    "number" => period_num = Some(r.read_u32()?),
                                                    _ => r.skip_value()?,
                                                }
                                            );
                                        }
                                    }
                                    "clock" => {
                                        if !r.try_consume_null()? {
                                            for_obj!(
                                                r,
                                                ck,
                                                match ck {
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
                                    "scoringPlay" => scoring_play = r.read_bool()?,
                                    "scoreValue" => score_value = r.read_f64()?,
                                    "pointsAttempted" => {
                                        if !r.try_consume_null()? {
                                            points_attempted = Some(r.read_f64()?);
                                        }
                                    }
                                    "shootingPlay" => shooting_play = r.read_bool()?,
                                    "team" => {
                                        if !r.try_consume_null()? {
                                            for_obj!(
                                                r,
                                                tk,
                                                match tk {
                                                    "id" =>
                                                        team_id = Some(r.read_str_or_num_cow()?),
                                                    _ => r.skip_value()?,
                                                }
                                            );
                                        }
                                    }
                                    "participants" =>
                                        for_arr!(r, pidx, {
                                            if pidx != 0 {
                                                r.skip_value()?;
                                            } else {
                                                for_obj!(
                                                    r,
                                                    ik,
                                                    match ik {
                                                        "athlete" => {
                                                            if !r.try_consume_null()? {
                                                                for_obj!(r, ak, match ak {
                                                    "id" => participant0_id = Some(r.read_str_or_num_cow()?),
                                                    _ => r.skip_value()?,
                                                });
                                                            }
                                                        }
                                                        _ => r.skip_value()?,
                                                    }
                                                );
                                            }
                                        }),
                                    "coordinate" => {
                                        if !r.try_consume_null()? {
                                            for_obj!(
                                                r,
                                                ck,
                                                match ck {
                                                    "x" => {
                                                        if !r.try_consume_null()? {
                                                            coord_x = Some(r.read_f64()?);
                                                        }
                                                    }
                                                    "y" => {
                                                        if !r.try_consume_null()? {
                                                            coord_y = Some(r.read_f64()?);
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

                            let period = period_num.unwrap_or(1).max(1);
                            if period > max_play_period {
                                max_play_period = period;
                            }
                            let clock = clock_dv.as_deref().unwrap_or("0:00");
                            if let (Some(hs_f), Some(as_f)) = (home_score_f, away_score_f) {
                                let elapsed_seconds = compute_elapsed_seconds(period, Some(clock));
                                let home_score = hs_f as i64;
                                let away_score = as_f as i64;
                                let diff = home_score - away_score;
                                let should_push = match lead_timeline.last() {
                                    None => true,
                                    Some(last) => {
                                        last.diff != diff
                                            || elapsed_seconds - last.elapsed_seconds >= 20.0
                                    }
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

                            if shooting_play {
                                let ttext = type_text.as_deref().unwrap_or("");
                                let dtext = desc.as_deref().unwrap_or("");
                                if points_attempted != Some(1.0)
                                    && score_value != 1.0
                                    && !contains_ascii_ci(ttext, b"free throw")
                                    && !contains_ascii_ci(dtext, b"free throw")
                                {
                                    if let (Some(x), Some(y)) = (coord_x, coord_y) {
                                        if (0.0..=50.0).contains(&x) && (-4.5..=43.0).contains(&y) {
                                            if let Some(tid) = team_id.as_deref() {
                                                let dx = x - ESPN_RIM_X;
                                                let dy = y - ESPN_RIM_Y;
                                                let is_three = if points_attempted == Some(3.0) {
                                                    true
                                                } else if points_attempted == Some(2.0) {
                                                    false
                                                } else {
                                                    score_value == 3.0
                                                        || contains_ascii_ci(dtext, b"three point")
                                                        || contains_ascii_ci(dtext, b"3-pt")
                                                        || dx * dx + dy * dy >= 23.75 * 23.75
                                                };
                                                let pid = participant0_id.as_deref();
                                                let player_name = if player_map_built {
                                                    pid.and_then(|id| {
                                                        player_name_by_id.get(id).copied()
                                                    })
                                                    .map(|(ti, pi)| {
                                                        box_name_refs[ti].1[pi]
                                                            .1
                                                            .as_ref()
                                                            .to_owned()
                                                    })
                                                } else {
                                                    if pid.is_some() {
                                                        pending_shot_players.push(shots.len());
                                                    }
                                                    None
                                                };
                                                shots.push(NbaShotEvent {
                                                    team_id: tid.to_owned(),
                                                    player_id: pid.map(ToOwned::to_owned),
                                                    player_name,
                                                    period,
                                                    clock: clock.to_owned(),
                                                    x,
                                                    y,
                                                    made: scoring_play,
                                                    points_attempted: if is_three { 3 } else { 2 },
                                                    zone: classify_nba_shot_zone(x, y, is_three),
                                                    description: dtext.to_owned(),
                                                });
                                            }
                                        }
                                    }
                                }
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

        let mut header = header.ok_or("ESPN NBA summary missing header competition data.")?;
        if header.competitors.len() < 2 {
            return Err("ESPN NBA summary missing home or away competitor.".into());
        }

        let home_idx = header
            .competitors
            .iter()
            .position(|c| c.home_away == Some(EspnHomeAway::Home))
            .ok_or("ESPN NBA summary missing home or away competitor.")?;
        let away_idx = header
            .competitors
            .iter()
            .position(|c| c.home_away == Some(EspnHomeAway::Away))
            .ok_or("ESPN NBA summary missing home or away competitor.")?;

        let take_team = |comp: &mut FastComp<'_>,
                         default_color: &str,
                         box_teams: &mut Vec<(Cow<'_, str>, NbaTeamBoxStats)>,
                         box_players: &mut Vec<(Cow<'_, str>, Vec<NbaPlayerBoxLine>)>|
         -> NbaTeamSummary {
            let tid = comp.team_id.as_deref().unwrap_or("");
            let tname = comp.team_name.as_deref().unwrap_or("");
            let abbreviation = comp
                .team_abbr
                .as_deref()
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| tname.chars().take(3).collect::<String>().to_uppercase());
            let stats = box_teams
                .iter()
                .rposition(|(id, _)| id.as_ref() == tid)
                .map(|i| box_teams.swap_remove(i).1)
                .unwrap_or_else(|| parse_team_stats(&[]));
            let players = box_players
                .iter()
                .rposition(|(id, _)| id.as_ref() == tid)
                .map(|i| box_players.swap_remove(i).1)
                .unwrap_or_default();
            NbaTeamSummary {
                team_id: tid.to_owned(),
                team_name: tname.to_owned(),
                abbreviation,
                color_hex: normalize_color_hex(comp.team_color.as_deref(), default_color),
                score: parse_int_js(comp.score.as_deref(), 0),
                winner: comp.winner == Some(true),
                linescores: std::mem::take(&mut comp.linescores),
                stats,
                players,
            }
        };

        let home = take_team(
            &mut header.competitors[home_idx],
            "#5865f2",
            &mut box_teams,
            &mut box_players,
        );
        let away = take_team(
            &mut header.competitors[away_idx],
            "#f59e0b",
            &mut box_teams,
            &mut box_players,
        );

        if !pending_shot_players.is_empty() {
            let mut map: HashMap<&str, &str, BuildHasherDefault<FxHasher>> =
                HashMap::with_capacity_and_hasher(
                    home.players.len() + away.players.len(),
                    BuildHasherDefault::default(),
                );
            for p in home.players.iter().chain(away.players.iter()) {
                map.insert(p.player_id.as_str(), p.name.as_str());
            }
            for sidx in pending_shot_players {
                if let Some(pid) = shots[sidx].player_id.as_deref() {
                    shots[sidx].player_name = map.get(pid).copied().map(ToOwned::to_owned);
                }
            }
        }

        let max_period = header
            .period
            .unwrap_or(4)
            .max(home.linescores.len() as u32)
            .max(away.linescores.len() as u32)
            .max(4)
            .max(max_play_period);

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

        let status_state = header.status_state.unwrap_or(EspnStatusState::Pre);
        let completed =
            header.status_completed == Some(true) || status_state == EspnStatusState::Post;
        let scheduled_start_utc = header
            .date
            .as_deref()
            .map(|d| normalize_iso_timestamp(Some(d)))
            .unwrap_or_else(|| Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));

        Ok(NbaGameSummary {
            event_id: header
                .comp_id
                .as_deref()
                .or(header.header_id.as_deref())
                .unwrap_or(fallback_event_id)
                .to_owned(),
            scheduled_start_utc,
            status_name: header
                .status_name
                .as_deref()
                .unwrap_or("STATUS_SCHEDULED")
                .to_owned(),
            status_state,
            short_detail: header.short_detail.as_deref().unwrap_or("").to_owned(),
            period: header.period.unwrap_or(0),
            display_clock: header.display_clock.as_deref().unwrap_or("0:00").to_owned(),
            completed,
            home,
            away,
            officials,
            shots,
            lead_timeline,
            total_periods: max_period,
        })
    }
}

fn build_nba_game_summary(
    parsed: RawRichSummary<'_>,
    fallback_event_id: &str,
    _for_living_card: bool,
) -> Result<NbaGameSummary, BoxError> {
    let header = parsed
        .header
        .as_ref()
        .ok_or("ESPN NBA summary missing header competition data.")?;
    let comp = header
        .competitions
        .0
        .as_ref()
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

    let boxscore = parsed.boxscore.as_ref();

    let build_team = |c: &RawHeaderCompetitor<'_>, default_color: &str| -> NbaTeamSummary {
        let team_id_str = c.team.id.as_str();
        let mut linescores = Vec::with_capacity(c.linescores.len());
        for ls in &c.linescores {
            linescores.push(match ls.value {
                Some(v) if v.is_finite() => v.trunc() as i64,
                _ => parse_int_js(ls.display_value.as_ref().map(BorrowedStrOrNum::as_str), 0),
            });
        }
        let abbreviation = c
            .team
            .abbreviation
            .as_ref()
            .map(|s| s.as_str().to_owned())
            .unwrap_or_else(|| {
                c.team
                    .display_name
                    .as_str()
                    .chars()
                    .take(3)
                    .collect::<String>()
                    .to_uppercase()
            });
        let stats = boxscore
            .and_then(|b| b.teams.iter().rfind(|t| t.team.id.as_str() == team_id_str))
            .map(|t| parse_team_stats(&t.statistics))
            .unwrap_or_else(|| parse_team_stats(&[]));
        let players = boxscore
            .and_then(|b| {
                b.players
                    .iter()
                    .rfind(|p| p.team.id.as_str() == team_id_str)
            })
            .map(|p| parse_players(Some(p)))
            .unwrap_or_default();

        NbaTeamSummary {
            team_id: team_id_str.to_owned(),
            team_name: c.team.display_name.as_str().to_owned(),
            abbreviation,
            color_hex: normalize_color_hex(
                c.team.color.as_ref().map(BorrowedStr::as_str),
                default_color,
            ),
            score: parse_int_js(c.score.as_ref().map(BorrowedStrOrNum::as_str), 0),
            winner: c.winner == Some(true),
            linescores,
            stats,
            players,
        }
    };

    let home = build_team(home_comp, "#5865f2");
    let away = build_team(away_comp, "#f59e0b");

    let mut player_name_by_id: HashMap<&str, &str, BuildHasherDefault<FxHasher>> =
        HashMap::with_capacity_and_hasher(
            home.players.len() + away.players.len(),
            BuildHasherDefault::default(),
        );
    for player in home.players.iter().chain(away.players.iter()) {
        player_name_by_id.insert(player.player_id.as_str(), player.name.as_str());
    }

    let mut shots = Vec::with_capacity(parsed.plays.len() / 2);
    let mut lead_timeline = Vec::with_capacity((parsed.plays.len() / 2).max(16));
    lead_timeline.push(NbaLeadPoint {
        elapsed_seconds: 0.0,
        period: 1,
        clock: "12:00".to_owned(),
        home_score: 0,
        away_score: 0,
        diff: 0,
    });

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
            .and_then(|c| c.display_value.as_ref())
            .map_or("0:00", BorrowedStr::as_str);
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
            .and_then(|t| t.text.as_ref())
            .map_or("", BorrowedStr::as_str);
        let desc = play.text.as_ref().map_or("", BorrowedStr::as_str);
        let is_free_throw = play.points_attempted == Some(1.0)
            || play.score_value == 1.0
            || contains_ascii_ci(type_text, b"free throw")
            || contains_ascii_ci(desc, b"free throw");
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
            play.score_value == 3.0
                || contains_ascii_ci(desc, b"three point")
                || contains_ascii_ci(desc, b"3-pt")
                || dist >= 23.75
        };

        let player_id_ref = play.participants.0.as_ref().map(BorrowedStrOrNum::as_str);
        let player_name = player_id_ref
            .and_then(|id| player_name_by_id.get(id).copied())
            .map(ToOwned::to_owned);

        shots.push(NbaShotEvent {
            team_id: team_id.to_owned(),
            player_id: player_id_ref.map(ToOwned::to_owned),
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
            let mut out = Vec::with_capacity(gi.officials.len());
            for o in gi.officials {
                let name = o
                    .display_name
                    .as_ref()
                    .map(|s| s.as_str().trim())
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        o.full_name
                            .as_ref()
                            .map(|s| s.as_str().trim())
                            .filter(|s| !s.is_empty())
                    });
                if let Some(n) = name {
                    out.push(n.to_owned());
                }
            }
            out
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
        .as_ref()
        .map(|d| normalize_iso_timestamp(Some(d.as_str())))
        .unwrap_or_else(|| Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));

    Ok(NbaGameSummary {
        event_id: comp
            .id
            .as_ref()
            .or(header.id.as_ref())
            .map_or_else(|| fallback_event_id.to_owned(), |s| s.as_str().to_owned()),
        scheduled_start_utc,
        status_name: status_type
            .and_then(|t| t.name.as_ref())
            .map_or_else(|| "STATUS_SCHEDULED".to_owned(), |s| s.as_str().to_owned()),
        status_state,
        short_detail: status_type
            .and_then(|t| t.short_detail.as_ref())
            .map_or_else(String::new, |s| s.as_str().to_owned()),
        period: comp.status.as_ref().and_then(|s| s.period).unwrap_or(0),
        display_clock: comp
            .status
            .as_ref()
            .and_then(|s| s.display_clock.as_ref())
            .map_or_else(|| "0:00".to_owned(), |s| s.as_str().to_owned()),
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
            .join("../../fixtures/espn-nba-lakers-pelicans-20261215.json");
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

    #[test]
    fn fast_nba_handles_escapes_deep_nesting_order_and_rejects_invalid_json() {
        // Escaped key + surrogate pair emoji + deep nested skipped field (>64) + plays before boxscore/header.
        let deep_open = "[".repeat(80);
        let deep_close = "]".repeat(80);
        let long_pad = "x".repeat(700);
        let json = format!(
            r##"{{
              "unusedLong": "{long_pad}",
              "unusedDeep": {deep_open}1{deep_close},
              "plays": [{{
                "shootingPlay": true,
                "scoringPlay": true,
                "scoreValue": 3,
                "pointsAttempted": 3,
                "period": {{"number": 1}},
                "clock": {{"displayValue": "11:00"}},
                "homeScore": 3,
                "awayScore": 0,
                "team": {{"id": 13}},
                "coordinate": {{"x": 25.0, "y": 26.0}},
                "participants": [{{"athlete": {{"id": 42}}}}],
                "\u0074ext": "Splash \uD83C\uDFC0!"
              }}],
              "boxscore": {{
                "teams": [{{"team": {{"id": "13"}}, "statistics": []}}, {{"team": {{"id": "3"}}, "statistics": []}}],
                "players": [{{"team": {{"id": "13"}}, "statistics": [{{"labels": ["MIN","PTS"], "athletes": [{{"starter": true, "athlete": {{"id": 42, "displayName": "A\u0020B"}}, "stats": ["10","3"]}}]}}]}}]
              }},
              "header": {{
                "id": 999,
                "competitions": [{{
                  "date": "2026-12-15T00:00:00Z",
                  "status": {{"period": 4, "displayClock": "0:00", "type": {{"name": "STATUS_FINAL", "state": "post", "completed": true, "shortDetail": "Final"}}}},
                  "competitors": [
                    {{"homeAway": "home", "winner": true, "score": 3, "team": {{"id": 13, "displayName": "Home", "color": "#AABBCC"}}}},
                    {{"homeAway": "away", "winner": false, "score": 0, "team": {{"id": "3", "displayName": "Away"}}}}
                  ]
                }}]
              }}
            }}"##
        );
        let val: Value = serde_json::from_str(&json).expect("valid JSON");
        let from_val = parse_nba_game_summary(&val, "fallback", false).expect("value parse");
        let from_str = parse_nba_game_summary_str(&json, "fallback", false).expect("fast parse");
        assert_eq!(from_str, from_val);
        assert_eq!(from_str.shots.len(), 1);
        assert_eq!(from_str.shots[0].description, "Splash \u{1F3C0}!");
        assert_eq!(from_str.shots[0].player_name.as_deref(), Some("A B"));

        for bad in [
            r#"{"header":null} trailing"#,
            r#"{"x":[1,2}}"#,
            "{\"x\":\"line1\nline2\"}",
            r#"{"x":"\uD83C"}"#,
            r#"{"x":"\q"}"#,
            r#"{"x":1,}"#,
            r#"{"x":truX}"#,
        ] {
            assert!(
                parse_nba_game_summary_str(bad, "1", false).is_err(),
                "expected error for malformed JSON: {bad}"
            );
        }
    }
}
