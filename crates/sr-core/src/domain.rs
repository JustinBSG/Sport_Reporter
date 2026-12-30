//! Core domain models and provider trait matching `src/domain/types.ts` and news enums.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub const LEAGUE_CODES: [LeagueCode; 5] = [
    LeagueCode::Nba,
    LeagueCode::Epl,
    LeagueCode::Lol,
    LeagueCode::Valorant,
    LeagueCode::Cs2,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LeagueCode {
    Nba,
    Epl,
    Lol,
    Valorant,
    Cs2,
}

impl LeagueCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Nba => "nba",
            Self::Epl => "epl",
            Self::Lol => "lol",
            Self::Valorant => "valorant",
            Self::Cs2 => "cs2",
        }
    }

    pub const fn label(self) -> &'static str {
        league_label(self)
    }
}

pub const fn league_label(code: LeagueCode) -> &'static str {
    match code {
        LeagueCode::Nba => "NBA",
        LeagueCode::Epl => "English Premier League",
        LeagueCode::Lol => "LoL Esports",
        LeagueCode::Valorant => "Valorant Esports",
        LeagueCode::Cs2 => "CS2 Esports",
    }
}

impl fmt::Display for LeagueCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LeagueCode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "nba" => Ok(Self::Nba),
            "epl" => Ok(Self::Epl),
            "lol" => Ok(Self::Lol),
            "valorant" => Ok(Self::Valorant),
            "cs2" => Ok(Self::Cs2),
            other => Err(format!("Unknown league code: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSettings {
    pub guild_id: String,
    pub default_channel_id: Option<String>,
    pub health_channel_id: Option<String>,
    pub news_channel_id: Option<String>,
    pub updated_by: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeagueChannelRoute {
    pub guild_id: String,
    pub league_code: LeagueCode,
    pub channel_id: String,
    pub updated_by: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigAuditEntry {
    pub id: i64,
    pub guild_id: String,
    pub actor_id: String,
    pub actor_name: String,
    pub action: String,
    pub details: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamCatalogEntry {
    pub league_code: LeagueCode,
    pub external_team_id: String,
    pub display_name: String,
    pub aliases: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamSubscription {
    pub id: i64,
    pub guild_id: String,
    pub league_code: LeagueCode,
    pub external_team_id: String,
    pub canonical_name: String,
    pub added_by_id: String,
    pub added_by_name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MatchStatus {
    Scheduled,
    InProgress,
    Final,
    Postponed,
    Cancelled,
}

impl MatchStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Scheduled => "SCHEDULED",
            Self::InProgress => "IN_PROGRESS",
            Self::Final => "FINAL",
            Self::Postponed => "POSTPONED",
            Self::Cancelled => "CANCELLED",
        }
    }
}

impl fmt::Display for MatchStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MatchStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "SCHEDULED" => Ok(Self::Scheduled),
            "IN_PROGRESS" => Ok(Self::InProgress),
            "FINAL" => Ok(Self::Final),
            "POSTPONED" => Ok(Self::Postponed),
            "CANCELLED" => Ok(Self::Cancelled),
            other => Err(format!("Unknown match status: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TrackedMatchState {
    Scheduled,
    InProgress,
    FinalPending,
    FinalSent,
    FinalSkipped,
    Postponed,
    Cancelled,
    TimedOut,
}

impl TrackedMatchState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Scheduled => "SCHEDULED",
            Self::InProgress => "IN_PROGRESS",
            Self::FinalPending => "FINAL_PENDING",
            Self::FinalSent => "FINAL_SENT",
            Self::FinalSkipped => "FINAL_SKIPPED",
            Self::Postponed => "POSTPONED",
            Self::Cancelled => "CANCELLED",
            Self::TimedOut => "TIMED_OUT",
        }
    }
}

impl fmt::Display for TrackedMatchState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TrackedMatchState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "SCHEDULED" => Ok(Self::Scheduled),
            "IN_PROGRESS" => Ok(Self::InProgress),
            "FINAL_PENDING" => Ok(Self::FinalPending),
            "FINAL_SENT" => Ok(Self::FinalSent),
            "FINAL_SKIPPED" => Ok(Self::FinalSkipped),
            "POSTPONED" => Ok(Self::Postponed),
            "CANCELLED" => Ok(Self::Cancelled),
            "TIMED_OUT" => Ok(Self::TimedOut),
            other => Err(format!("Unknown tracked match state: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RosterQuality {
    Confirmed,
    Expected,
    Unavailable,
}

impl RosterQuality {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::Expected => "expected",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineupPlayer {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamLineup {
    pub team_id: String,
    pub team_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formation: Option<String>,
    pub players: Vec<LineupPlayer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanonicalRoster {
    pub quality: RosterQuality,
    pub home: TeamLineup,
    pub away: TeamLineup,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanonicalResult {
    pub home_score: i64,
    pub away_score: i64,
    pub winner_team_id: Option<String>,
    pub winner_name: Option<String>,
    pub is_draw: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanonicalMatch {
    pub league_code: LeagueCode,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub competition_slug: Option<String>,
    pub external_match_id: String,
    pub dedup_key: String,
    pub tournament_name: String,
    pub home_team_id: String,
    pub away_team_id: String,
    pub home_name: String,
    pub away_name: String,
    pub scheduled_start_utc: String,
    pub status: MatchStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_clock: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_detail_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<CanonicalResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackedMatchRecord {
    pub id: i64,
    pub league_code: LeagueCode,
    pub source: String,
    pub external_match_id: String,
    pub dedup_key: String,
    pub tournament_name: String,
    pub home_team_id: String,
    pub away_team_id: String,
    pub home_name: String,
    pub away_name: String,
    pub scheduled_start_utc: String,
    pub status: TrackedMatchState,
    pub final_confirm_count: i64,
    pub last_payload_json: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderHealthRecord {
    pub provider_name: String,
    pub last_success_at: Option<String>,
    pub last_error_at: Option<String>,
    pub consecutive_failures: i64,
    pub last_http_status: Option<i64>,
    pub last_error_snippet: Option<String>,
    pub last_alert_sent_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewsCategory {
    Transaction,
    ShamsTrade,
    TeamNews,
    RefereeL2m,
    LolNews,
    LolTrade,
    EplNews,
    EplTransfer,
    ValorantNews,
    ValorantRoster,
    Cs2News,
    Cs2Roster,
}

impl NewsCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Transaction => "transaction",
            Self::ShamsTrade => "shams_trade",
            Self::TeamNews => "team_news",
            Self::RefereeL2m => "referee_l2m",
            Self::LolNews => "lol_news",
            Self::LolTrade => "lol_trade",
            Self::EplNews => "epl_news",
            Self::EplTransfer => "epl_transfer",
            Self::ValorantNews => "valorant_news",
            Self::ValorantRoster => "valorant_roster",
            Self::Cs2News => "cs2_news",
            Self::Cs2Roster => "cs2_roster",
        }
    }
}

impl fmt::Display for NewsCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for NewsCategory {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "transaction" => Ok(Self::Transaction),
            "shams_trade" => Ok(Self::ShamsTrade),
            "team_news" => Ok(Self::TeamNews),
            "referee_l2m" => Ok(Self::RefereeL2m),
            "lol_news" => Ok(Self::LolNews),
            "lol_trade" => Ok(Self::LolTrade),
            "epl_news" => Ok(Self::EplNews),
            "epl_transfer" => Ok(Self::EplTransfer),
            "valorant_news" => Ok(Self::ValorantNews),
            "valorant_roster" => Ok(Self::ValorantRoster),
            "cs2_news" => Ok(Self::Cs2News),
            "cs2_roster" => Ok(Self::Cs2Roster),
            other => Err(format!("Unknown news category: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NewsStreamKey {
    #[serde(rename = "nba:digest")]
    NbaDigest,
    #[serde(rename = "lol:digest")]
    LolDigest,
    #[serde(rename = "epl:digest")]
    EplDigest,
    #[serde(rename = "valorant:digest")]
    ValorantDigest,
    #[serde(rename = "cs2:digest")]
    Cs2Digest,
    #[serde(rename = "nba:trade_watch")]
    NbaTradeWatch,
    #[serde(rename = "lol:trade_watch")]
    LolTradeWatch,
    #[serde(rename = "epl:transfer_watch")]
    EplTransferWatch,
    #[serde(rename = "valorant:roster_watch")]
    ValorantRosterWatch,
    #[serde(rename = "cs2:roster_watch")]
    Cs2RosterWatch,
}

impl NewsStreamKey {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NbaDigest => "nba:digest",
            Self::LolDigest => "lol:digest",
            Self::EplDigest => "epl:digest",
            Self::ValorantDigest => "valorant:digest",
            Self::Cs2Digest => "cs2:digest",
            Self::NbaTradeWatch => "nba:trade_watch",
            Self::LolTradeWatch => "lol:trade_watch",
            Self::EplTransferWatch => "epl:transfer_watch",
            Self::ValorantRosterWatch => "valorant:roster_watch",
            Self::Cs2RosterWatch => "cs2:roster_watch",
        }
    }
}

impl fmt::Display for NewsStreamKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for NewsStreamKey {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "nba:digest" => Ok(Self::NbaDigest),
            "lol:digest" => Ok(Self::LolDigest),
            "epl:digest" => Ok(Self::EplDigest),
            "valorant:digest" => Ok(Self::ValorantDigest),
            "cs2:digest" => Ok(Self::Cs2Digest),
            "nba:trade_watch" => Ok(Self::NbaTradeWatch),
            "lol:trade_watch" => Ok(Self::LolTradeWatch),
            "epl:transfer_watch" => Ok(Self::EplTransferWatch),
            "valorant:roster_watch" => Ok(Self::ValorantRosterWatch),
            "cs2:roster_watch" => Ok(Self::Cs2RosterWatch),
            other => Err(format!("Unknown news stream key: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewsReportState {
    pub guild_id: String,
    pub stream_key: NewsStreamKey,
    pub last_checked_at: String,
    pub last_reported_at: Option<String>,
}

/// Async league data provider interface implemented by `sr-nba`..`sr-cs2`.
pub trait LeagueProvider: Send + Sync {
    fn name(&self) -> &str;
    fn league_code(&self) -> LeagueCode;
    fn expected_rosters_only(&self) -> bool {
        false
    }
    fn fetch_schedule(
        &self,
        days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>>;
    fn fetch_active_matches<'a>(
        &'a self,
        matches: &'a [TrackedMatchRecord],
    ) -> BoxFuture<'a, Result<Vec<CanonicalMatch>, BoxError>>;
    fn fetch_pre_game_roster<'a>(
        &'a self,
        match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>>;
}
