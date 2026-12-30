//! Match lifecycle state machine, dual-confirmation finalization, living match card dispatch,
//! and fast-poll detection matching `src/core/matchEvaluator.ts`.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::json;
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalResult, LeagueCode, LeagueProvider, MatchStatus,
    RosterQuality, TrackedMatchRecord, TrackedMatchState,
};
use sr_core::embed::{ActionRow, Embed};
use sr_core::xml::{format_iso_ms, parse_date_ms};
use sr_cs2::series_summary::Cs2SeriesSummary;
use sr_db::{MatchRepository, SettingsRepository};
use sr_epl::provider::infer_epl_competition_slug;
use sr_epl::summary::EplMatchSummary;
use sr_lol::lol_series_summary::LolSeriesSummary;
use sr_nba::summary::NbaGameSummary;
use sr_valorant::series_summary::ValorantSeriesSummary;

use crate::spoiler_formatter::{
    assert_no_spoiler_leak, build_cs2_reveal_action_row, build_epl_reveal_action_row,
    build_lol_reveal_action_row, build_nba_reveal_action_row, build_valorant_reveal_action_row,
    format_cs2_living_card_embed, format_epl_living_card_embed, format_final_result_embed,
    format_lol_living_card_embed, format_nba_living_card_embed, format_pre_game_embed,
    format_valorant_living_card_embed, MatchMeta,
};

pub const PRE_GAME_WINDOW_MS: i64 = 75 * 60 * 1000;
pub const LOL_EXPECTED_ROSTER_WINDOW_MS: i64 = 30 * 60 * 1000;
pub const FALLBACK_ROSTER_WINDOW_MS: i64 = 15 * 60 * 1000;
pub const STARTUP_SKIP_CUTOFF_MS: i64 = 2 * 60 * 60 * 1000;
pub const OVERRUN_TIMEOUT_MS: i64 = 6 * 60 * 60 * 1000;

static EPL_MINUTE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+)").expect("valid EPL minute regex"));

pub const fn expected_duration_ms(league: LeagueCode) -> i64 {
    match league {
        LeagueCode::Nba => 4 * 60 * 60 * 1000,
        LeagueCode::Epl => 3 * 60 * 60 * 1000,
        LeagueCode::Lol => 5 * 60 * 60 * 1000,
        LeagueCode::Valorant => 4 * 60 * 60 * 1000,
        LeagueCode::Cs2 => 4 * 60 * 60 * 1000,
    }
}

/// Async Discord embed delivery interface decoupled from `twilight-http`.
pub trait EmbedSender: Send + Sync {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: &'a Embed,
        silent: bool,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>>;

    fn send_embed_with_components<'a>(
        &'a self,
        channel_id: &'a str,
        embed: &'a Embed,
        _components: &'a [ActionRow],
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        self.send_embed(channel_id, embed, false)
    }

    fn edit_embed<'a>(
        &'a self,
        channel_id: &'a str,
        _message_id: &'a str,
        embed: &'a Embed,
        components: Option<&'a [ActionRow]>,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        match components {
            Some(rows) => self.send_embed_with_components(channel_id, embed, rows),
            None => self.send_embed(channel_id, embed, false),
        }
    }
}

pub type NbaSummaryFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<NbaGameSummary, BoxError>> + Send + Sync>;

pub type EplSummaryFetcher = Arc<
    dyn Fn(String, Option<String>) -> BoxFuture<'static, Result<EplMatchSummary, BoxError>>
        + Send
        + Sync,
>;

pub type LolNewGamePredicate = Arc<dyn Fn(i64) -> bool + Send + Sync>;

pub type LolSeriesSummaryFetcher = Arc<
    dyn Fn(
            CanonicalMatch,
            Option<LolNewGamePredicate>,
        ) -> BoxFuture<'static, Result<Option<LolSeriesSummary>, BoxError>>
        + Send
        + Sync,
>;

pub type ValorantSeriesSummaryFetcher = Arc<
    dyn Fn(CanonicalMatch) -> BoxFuture<'static, Result<Option<ValorantSeriesSummary>, BoxError>>
        + Send
        + Sync,
>;

pub type Cs2SeriesSummaryFetcher = Arc<
    dyn Fn(CanonicalMatch) -> BoxFuture<'static, Result<Option<Cs2SeriesSummary>, BoxError>>
        + Send
        + Sync,
>;

#[derive(Clone, Default)]
pub struct MatchEvaluatorOptions {
    pub nba_summary_fetcher: Option<NbaSummaryFetcher>,
    pub epl_summary_fetcher: Option<EplSummaryFetcher>,
    pub lol_series_summary_fetcher: Option<LolSeriesSummaryFetcher>,
    pub valorant_series_summary_fetcher: Option<ValorantSeriesSummaryFetcher>,
    pub cs2_series_summary_fetcher: Option<Cs2SeriesSummaryFetcher>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EvaluateResult {
    pub pre_game_sent: usize,
    pub final_sent: usize,
}

/// Abstract evaluator surface consumed by `AdaptiveScheduler` so scheduler tests can use stubs.
pub trait MatchEvaluatorOps: Send + Sync {
    fn has_fast_poll_match(&self, guild_id: &str, now: Option<DateTime<Utc>>) -> bool;
    fn has_closing_nba_match(&self, guild_id: &str, now: Option<DateTime<Utc>>) -> bool {
        self.has_fast_poll_match(guild_id, now)
    }
    fn sync_schedule<'a>(
        &'a self,
        provider: &'a dyn LeagueProvider,
        days_ahead: u32,
        now: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<usize, BoxError>>;
    fn evaluate_active_matches<'a>(
        &'a self,
        guild_id: &'a str,
        provider: &'a dyn LeagueProvider,
        now: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<EvaluateResult, BoxError>>;
}

#[derive(Debug, Default)]
struct StoredPayload {
    period: Option<i64>,
    display_clock: Option<String>,
    pending_score_sig: Option<String>,
}

struct Milestone {
    milestone_key: String,
    label: &'static str,
}

struct LivingCard {
    embed: Embed,
    button: ActionRow,
    events: Vec<String>,
}

fn compute_score_signature(result: &CanonicalResult) -> String {
    format!(
        "{}-{}-{}",
        result.home_score,
        result.away_score,
        result.winner_team_id.as_deref().unwrap_or("draw")
    )
}

fn read_payload(json_str: &str) -> StoredPayload {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json_str) else {
        return StoredPayload::default();
    };
    let period = value.get("period").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_f64().filter(|n| n.is_finite()).map(|n| n as i64))
    });
    let display_clock = value
        .get("displayClock")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let pending_score_sig = value
        .get("pendingScoreSig")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    StoredPayload {
        period,
        display_clock,
        pending_score_sig,
    }
}

pub fn parse_epl_match_minute(display_clock: Option<&str>) -> Option<i64> {
    let raw = display_clock?.trim();
    let caps = EPL_MINUTE_RE.captures(raw)?;
    caps.get(1)?.as_str().parse::<i64>().ok()
}

fn build_quarter_stage(period: i64) -> Milestone {
    match period {
        1 => Milestone {
            milestone_key: "nba_q_1_end".to_owned(),
            label: "End of Q1",
        },
        2 => Milestone {
            milestone_key: "nba_q_2_half".to_owned(),
            label: "Halftime",
        },
        3 => Milestone {
            milestone_key: "nba_q_3_end".to_owned(),
            label: "End of Q3",
        },
        4 => Milestone {
            milestone_key: "nba_q_4_end".to_owned(),
            label: "End of Q4 (OT)",
        },
        _ => Milestone {
            milestone_key: format!("nba_q_{period}_end"),
            label: match period {
                5 => "End of OT1",
                6 => "End of OT2",
                7 => "End of OT3",
                8 => "End of OT4",
                _ => "End of OT",
            },
        },
    }
}

fn build_quarter_stage_label(period: i64) -> (String, String) {
    if period <= 4 {
        let m = build_quarter_stage(period);
        (m.milestone_key, m.label.to_owned())
    } else {
        (
            format!("nba_q_{period}_end"),
            format!("End of OT{}", period - 4),
        )
    }
}

fn detect_nba_quarter_milestone(
    tracked: &TrackedMatchRecord,
    snapshot: &CanonicalMatch,
) -> Option<(String, String)> {
    if snapshot.league_code != LeagueCode::Nba || snapshot.status != MatchStatus::InProgress {
        return None;
    }

    let detail = snapshot
        .status_detail_name
        .as_deref()
        .unwrap_or("")
        .to_ascii_uppercase();
    let curr_period = snapshot.period.unwrap_or(0);

    if detail == "STATUS_HALFTIME" {
        return Some(("nba_q_2_half".to_owned(), "Halftime".to_owned()));
    }
    if detail == "STATUS_END_PERIOD" && curr_period >= 1 {
        return Some(build_quarter_stage_label(curr_period));
    }

    let prev_period = read_payload(&tracked.last_payload_json).period;
    if let Some(prev) = prev_period {
        if prev >= 1 && curr_period > prev {
            return Some(build_quarter_stage_label(prev));
        }
    }

    None
}

fn detect_epl_halftime_milestone(
    tracked: &TrackedMatchRecord,
    snapshot: &CanonicalMatch,
) -> Option<(String, String)> {
    if snapshot.league_code != LeagueCode::Epl || snapshot.status != MatchStatus::InProgress {
        return None;
    }

    let detail = snapshot
        .status_detail_name
        .as_deref()
        .unwrap_or("")
        .to_ascii_uppercase();
    let curr_period = snapshot.period.unwrap_or(0);
    if detail == "STATUS_HALFTIME" {
        return Some(("epl_halftime".to_owned(), "Halftime".to_owned()));
    }

    let prev_period = read_payload(&tracked.last_payload_json).period;
    if prev_period == Some(1) && curr_period >= 2 {
        return Some(("epl_halftime".to_owned(), "Halftime".to_owned()));
    }

    None
}

fn is_old_finished_match(
    match_item: &CanonicalMatch,
    now_ms: i64,
    is_initial_db_seed: bool,
) -> bool {
    if match_item.status != MatchStatus::Final {
        return false;
    }
    if is_initial_db_seed {
        return true;
    }
    let Some(start_ms) = parse_date_ms(&match_item.scheduled_start_utc) else {
        return true;
    };
    let estimated_end_ms = start_ms + expected_duration_ms(match_item.league_code);
    now_ms - estimated_end_ms > STARTUP_SKIP_CUTOFF_MS
}

pub struct MatchEvaluator {
    match_repo: MatchRepository,
    settings_repo: SettingsRepository,
    sender: Arc<dyn EmbedSender>,
    options: MatchEvaluatorOptions,
}

impl MatchEvaluator {
    pub fn new(
        match_repo: MatchRepository,
        settings_repo: SettingsRepository,
        sender: Arc<dyn EmbedSender>,
        options: MatchEvaluatorOptions,
    ) -> Self {
        Self {
            match_repo,
            settings_repo,
            sender,
            options,
        }
    }

    pub fn has_closing_nba_match(&self, guild_id: &str, now: Option<DateTime<Utc>>) -> bool {
        self.has_fast_poll_match_for_league(guild_id, now, Some(LeagueCode::Nba))
    }

    pub fn has_live_lol_match(&self, guild_id: &str, now: Option<DateTime<Utc>>) -> bool {
        self.has_fast_poll_match_for_league(guild_id, now, Some(LeagueCode::Lol))
    }

    pub fn has_live_valorant_match(&self, guild_id: &str, now: Option<DateTime<Utc>>) -> bool {
        self.has_fast_poll_match_for_league(guild_id, now, Some(LeagueCode::Valorant))
    }

    pub fn has_live_cs2_match(&self, guild_id: &str, now: Option<DateTime<Utc>>) -> bool {
        self.has_fast_poll_match_for_league(guild_id, now, Some(LeagueCode::Cs2))
    }

    pub fn has_closing_epl_match(&self, guild_id: &str, now: Option<DateTime<Utc>>) -> bool {
        self.has_fast_poll_match_for_league(guild_id, now, Some(LeagueCode::Epl))
    }

    pub fn has_fast_poll_match(&self, guild_id: &str, now: Option<DateTime<Utc>>) -> bool {
        self.has_fast_poll_match_for_league(guild_id, now, None)
    }

    /// Live and pending matches stay active regardless of the scheduled start time.
    pub fn has_fast_poll_match_for_league(
        &self,
        guild_id: &str,
        _now: Option<DateTime<Utc>>,
        league: Option<LeagueCode>,
    ) -> bool {
        let Ok(live_matches) = self.match_repo.list_live_matches(guild_id) else {
            return false;
        };
        live_matches.into_iter().any(|match_item| {
            if let Some(filter) = league {
                if match_item.league_code != filter {
                    return false;
                }
            }
            if match_item.status == TrackedMatchState::FinalPending
                || matches!(
                    match_item.league_code,
                    LeagueCode::Lol | LeagueCode::Valorant | LeagueCode::Cs2
                )
            {
                return true;
            }
            let payload = read_payload(&match_item.last_payload_json);
            let period = payload.period.unwrap_or(0);
            if match_item.league_code == LeagueCode::Nba {
                period >= 4
            } else {
                period >= 3
                    || (period >= 2
                        && parse_epl_match_minute(payload.display_clock.as_deref()).unwrap_or(0)
                            >= 75)
            }
        })
    }

    pub async fn sync_schedule(
        &self,
        provider: &dyn LeagueProvider,
        days_ahead: u32,
        now: DateTime<Utc>,
    ) -> Result<usize, BoxError> {
        let is_initial_db_seed = self.match_repo.count_tracked_matches()? == 0;
        let matches = provider.fetch_schedule(days_ahead).await?;
        let now_ms = now.timestamp_millis();

        self.match_repo.sync_schedule(&matches, |m| {
            if is_old_finished_match(m, now_ms, is_initial_db_seed) {
                TrackedMatchState::FinalSkipped
            } else {
                TrackedMatchState::Scheduled
            }
        })?;
        Ok(matches.len())
    }

    pub async fn evaluate_active_matches(
        &self,
        guild_id: &str,
        provider: &dyn LeagueProvider,
        now: DateTime<Utc>,
    ) -> Result<EvaluateResult, BoxError> {
        let active_matches =
            self.match_repo
                .list_active_window_matches(guild_id, provider.league_code(), now)?;
        if active_matches.is_empty() {
            return Ok(EvaluateResult::default());
        }

        let Some(channel_id) = self
            .settings_repo
            .resolve_channel_for_league(guild_id, provider.league_code())?
        else {
            tracing::warn!(
                guildId = %guild_id,
                league = provider.league_code().as_str(),
                "No destination channel configured for league; skipping alert dispatch"
            );
            return Ok(EvaluateResult::default());
        };

        let snapshots = provider.fetch_active_matches(&active_matches).await?;
        let mut snapshot_by_dedup: HashMap<String, CanonicalMatch> =
            HashMap::with_capacity(snapshots.len());
        for item in snapshots {
            snapshot_by_dedup.insert(item.dedup_key.clone(), item);
        }

        let mut pre_game_sent = 0usize;
        let mut final_sent = 0usize;
        let now_ms = now.timestamp_millis();
        let now_iso = format_iso_ms(now_ms);

        for tracked in &active_matches {
            let Some(snapshot) = snapshot_by_dedup.get(&tracked.dedup_key) else {
                if tracked.status == TrackedMatchState::Scheduled {
                    if let Some(start_ms) = parse_date_ms(&tracked.scheduled_start_utc) {
                        if now_ms > start_ms + OVERRUN_TIMEOUT_MS {
                            self.match_repo.update_match_state(
                                &tracked.dedup_key,
                                TrackedMatchState::TimedOut,
                                tracked.final_confirm_count,
                                &tracked.last_payload_json,
                                Some(&now_iso),
                            )?;
                        }
                    }
                }
                continue;
            };

            if snapshot.status == MatchStatus::Scheduled {
                if self
                    .maybe_send_pre_game(guild_id, &channel_id, provider, tracked, snapshot, now_ms)
                    .await?
                {
                    pre_game_sent += 1;
                }
                continue;
            }

            if snapshot.status == MatchStatus::Postponed
                || snapshot.status == MatchStatus::Cancelled
            {
                let next_state = if snapshot.status == MatchStatus::Postponed {
                    TrackedMatchState::Postponed
                } else {
                    TrackedMatchState::Cancelled
                };
                let payload_json = serde_json::to_string(snapshot)?;
                self.match_repo.update_match_state(
                    &tracked.dedup_key,
                    next_state,
                    0,
                    &payload_json,
                    Some(&now_iso),
                )?;
                continue;
            }

            if snapshot.status == MatchStatus::InProgress {
                let live_result: Result<(), BoxError> = async {
                    if let Some(card) = self
                        .build_living_card(guild_id, &channel_id, tracked, snapshot)
                        .await?
                    {
                        assert_no_spoiler_leak(&card.embed)?;
                        self.send_or_edit_living_card(
                            guild_id,
                            &channel_id,
                            &tracked.dedup_key,
                            &[card.button],
                            &card.embed,
                        )
                        .await?;
                        for key in &card.events {
                            self.match_repo.record_dispatched_event(
                                guild_id,
                                &channel_id,
                                &tracked.dedup_key,
                                key,
                                None,
                            )?;
                        }
                        tracing::info!(
                            guildId = %guild_id,
                            channelId = %channel_id,
                            dedupKey = %tracked.dedup_key,
                            events = ?card.events,
                            "Updated living match card"
                        );
                    }
                    Ok(())
                }
                .await;

                if let Err(err) = live_result {
                    tracing::warn!(
                        error = %err,
                        dedupKey = %tracked.dedup_key,
                        "Failed updating living match card"
                    );
                }

                let payload_json = serde_json::to_string(snapshot)?;
                self.match_repo.update_match_state(
                    &tracked.dedup_key,
                    TrackedMatchState::InProgress,
                    0,
                    &payload_json,
                    Some(&now_iso),
                )?;
                continue;
            }

            if snapshot.status == MatchStatus::Final {
                let Some(result) = snapshot.result.as_ref() else {
                    continue;
                };
                let score_sig = compute_score_signature(result);
                let prev_sig = read_payload(&tracked.last_payload_json).pending_score_sig;
                let is_confirmed_second_poll = tracked.status == TrackedMatchState::FinalPending
                    && prev_sig.as_deref() == Some(score_sig.as_str())
                    && tracked.final_confirm_count >= 1;

                let payload_json = json!({
                    "pendingScoreSig": score_sig,
                    "period": snapshot.period,
                })
                .to_string();

                if !is_confirmed_second_poll {
                    self.match_repo.update_match_state(
                        &tracked.dedup_key,
                        TrackedMatchState::FinalPending,
                        1,
                        &payload_json,
                        Some(&now_iso),
                    )?;
                    continue;
                }

                if !self.match_repo.has_dispatched_event(
                    guild_id,
                    &channel_id,
                    &tracked.dedup_key,
                    "final_result",
                )? {
                    let card = match self
                        .build_living_card(guild_id, &channel_id, tracked, snapshot)
                        .await
                    {
                        Ok(card) => card,
                        Err(err) => {
                            tracing::warn!(
                                error = %err,
                                dedupKey = %tracked.dedup_key,
                                "Failed fetching final summary, falling back to standard final embed"
                            );
                            None
                        }
                    };
                    let embed = match &card {
                        Some(c) => c.embed.clone(),
                        None => format_final_result_embed(&MatchMeta::from(snapshot), result),
                    };
                    assert_no_spoiler_leak(&embed)?;
                    let message_id = match card {
                        Some(c) => {
                            self.send_or_edit_living_card(
                                guild_id,
                                &channel_id,
                                &tracked.dedup_key,
                                &[c.button],
                                &embed,
                            )
                            .await?
                        }
                        None => self.sender.send_embed(&channel_id, &embed, false).await?,
                    };

                    self.match_repo.record_dispatched_event(
                        guild_id,
                        &channel_id,
                        &tracked.dedup_key,
                        "final_result",
                        message_id.as_deref(),
                    )?;
                    final_sent += 1;
                    tracing::info!(
                        guildId = %guild_id,
                        channelId = %channel_id,
                        dedupKey = %tracked.dedup_key,
                        league = provider.league_code().as_str(),
                        "Dispatched spoiler-safe final result"
                    );
                }

                self.match_repo.update_match_state(
                    &tracked.dedup_key,
                    TrackedMatchState::FinalSent,
                    2,
                    &payload_json,
                    Some(&now_iso),
                )?;
            }
        }

        Ok(EvaluateResult {
            pre_game_sent,
            final_sent,
        })
    }

    async fn build_living_card(
        &self,
        guild_id: &str,
        channel_id: &str,
        tracked: &TrackedMatchRecord,
        snapshot: &CanonicalMatch,
    ) -> Result<Option<LivingCard>, BoxError> {
        let is_final = snapshot.status == MatchStatus::Final;
        let unseen = |event: &str| {
            !self
                .match_repo
                .has_dispatched_event(guild_id, channel_id, &tracked.dedup_key, event)
                .unwrap_or(false)
        };
        let meta = MatchMeta::from_canonical(snapshot);

        match snapshot.league_code {
            LeagueCode::Cs2 => {
                let Some(fetcher) = self.options.cs2_series_summary_fetcher.as_ref() else {
                    return Ok(None);
                };
                let Some(series) = fetcher(snapshot.clone()).await? else {
                    return Ok(None);
                };
                let maps: Vec<u32> = if is_final {
                    Vec::new()
                } else {
                    series
                        .maps
                        .iter()
                        .filter(|m| unseen(&format!("cs2_map_{}", m.map_number)))
                        .map(|m| m.map_number)
                        .collect()
                };
                let latest = maps.last().copied();
                if !is_final && latest.is_none() {
                    return Ok(None);
                }
                let label = latest
                    .map(|n| format!("Map {n} Complete"))
                    .unwrap_or_else(|| "Final".to_owned());
                Ok(Some(LivingCard {
                    embed: format_cs2_living_card_embed(&meta, &series, &label),
                    button: build_cs2_reveal_action_row(&snapshot.external_match_id),
                    events: maps.into_iter().map(|n| format!("cs2_map_{n}")).collect(),
                }))
            }
            LeagueCode::Valorant => {
                let Some(fetcher) = self.options.valorant_series_summary_fetcher.as_ref() else {
                    return Ok(None);
                };
                let Some(series) = fetcher(snapshot.clone()).await? else {
                    return Ok(None);
                };
                let maps: Vec<u32> = if is_final {
                    Vec::new()
                } else {
                    series
                        .maps
                        .iter()
                        .filter(|m| unseen(&format!("valorant_map_{}", m.map_number)))
                        .map(|m| m.map_number)
                        .collect()
                };
                let latest = maps.last().copied();
                if !is_final && latest.is_none() {
                    return Ok(None);
                }
                let label = latest
                    .map(|n| format!("Map {n} Complete"))
                    .unwrap_or_else(|| "Final".to_owned());
                Ok(Some(LivingCard {
                    embed: format_valorant_living_card_embed(&meta, &series, &label),
                    button: build_valorant_reveal_action_row(&snapshot.external_match_id),
                    events: maps
                        .into_iter()
                        .map(|n| format!("valorant_map_{n}"))
                        .collect(),
                }))
            }
            LeagueCode::Lol => {
                let Some(fetcher) = self.options.lol_series_summary_fetcher.as_ref() else {
                    return Ok(None);
                };
                let predicate: Option<LolNewGamePredicate> = if is_final {
                    None
                } else {
                    let repo = self.match_repo.clone();
                    let g = guild_id.to_owned();
                    let ch = channel_id.to_owned();
                    let key = tracked.dedup_key.clone();
                    Some(Arc::new(move |number: i64| {
                        !repo
                            .has_dispatched_event(&g, &ch, &key, &format!("lol_game_{number}"))
                            .unwrap_or(false)
                    }))
                };
                let Some(series) = fetcher(snapshot.clone(), predicate).await? else {
                    return Ok(None);
                };
                let games: Vec<i64> = if is_final {
                    Vec::new()
                } else {
                    series
                        .games
                        .iter()
                        .filter(|game| unseen(&format!("lol_game_{}", game.game_number)))
                        .map(|game| game.game_number)
                        .collect()
                };
                let latest = games.last().copied();
                if !is_final && latest.is_none() {
                    return Ok(None);
                }
                let label = latest
                    .map(|n| format!("Game {n} Complete"))
                    .unwrap_or_else(|| "Final".to_owned());
                Ok(Some(LivingCard {
                    embed: format_lol_living_card_embed(&meta, &series, &label),
                    button: build_lol_reveal_action_row(&snapshot.external_match_id),
                    events: games.into_iter().map(|n| format!("lol_game_{n}")).collect(),
                }))
            }
            LeagueCode::Nba => {
                let milestone = if is_final {
                    None
                } else {
                    detect_nba_quarter_milestone(tracked, snapshot)
                };
                if !is_final && !milestone.as_ref().is_some_and(|(k, _)| unseen(k)) {
                    return Ok(None);
                }
                let Some(fetcher) = self.options.nba_summary_fetcher.as_ref() else {
                    return Ok(None);
                };
                let summary = fetcher(snapshot.external_match_id.clone()).await?;
                let (label, events) = match milestone {
                    Some((k, l)) => (l, vec![k]),
                    None => ("Final".to_owned(), Vec::new()),
                };
                Ok(Some(LivingCard {
                    embed: format_nba_living_card_embed(&meta, &summary, &label),
                    button: build_nba_reveal_action_row(&snapshot.external_match_id),
                    events,
                }))
            }
            LeagueCode::Epl => {
                let milestone = if is_final {
                    None
                } else {
                    detect_epl_halftime_milestone(tracked, snapshot)
                };
                if !is_final && !milestone.as_ref().is_some_and(|(k, _)| unseen(k)) {
                    return Ok(None);
                }
                let Some(fetcher) = self.options.epl_summary_fetcher.as_ref() else {
                    return Ok(None);
                };
                let slug = infer_epl_competition_slug(
                    &snapshot.tournament_name,
                    snapshot.competition_slug.as_deref(),
                );
                let summary = fetcher(snapshot.external_match_id.clone(), Some(slug)).await?;
                let (label, events) = match milestone {
                    Some((k, l)) => (l, vec![k]),
                    None => ("Final".to_owned(), Vec::new()),
                };
                Ok(Some(LivingCard {
                    embed: format_epl_living_card_embed(&meta, &summary, &label),
                    button: build_epl_reveal_action_row(
                        &snapshot.external_match_id,
                        Some(&summary.competition_slug),
                    ),
                    events,
                }))
            }
        }
    }

    async fn send_or_edit_living_card(
        &self,
        guild_id: &str,
        channel_id: &str,
        dedup_key: &str,
        components: &[ActionRow],
        embed: &Embed,
    ) -> Result<Option<String>, BoxError> {
        let existing_message_id = self.match_repo.get_dispatched_message_id(
            guild_id,
            channel_id,
            dedup_key,
            "living_card",
        )?;

        if let Some(existing_id) = existing_message_id {
            let updated_id = self
                .sender
                .edit_embed(channel_id, &existing_id, embed, Some(components))
                .await?;
            let resolved_id = updated_id.unwrap_or(existing_id);
            self.match_repo.upsert_dispatched_event(
                guild_id,
                channel_id,
                dedup_key,
                "living_card",
                Some(&resolved_id),
            )?;
            return Ok(Some(resolved_id));
        }

        let message_id = self
            .sender
            .send_embed_with_components(channel_id, embed, components)
            .await?;
        self.match_repo.upsert_dispatched_event(
            guild_id,
            channel_id,
            dedup_key,
            "living_card",
            message_id.as_deref(),
        )?;
        Ok(message_id)
    }

    async fn maybe_send_pre_game(
        &self,
        guild_id: &str,
        channel_id: &str,
        provider: &dyn LeagueProvider,
        tracked: &TrackedMatchRecord,
        snapshot: &CanonicalMatch,
        now_ms: i64,
    ) -> Result<bool, BoxError> {
        if self.match_repo.has_dispatched_event(
            guild_id,
            channel_id,
            &tracked.dedup_key,
            "pregame_roster",
        )? {
            return Ok(false);
        }

        let Some(start_ms) = parse_date_ms(&tracked.scheduled_start_utc) else {
            return Ok(false);
        };
        let window_ms =
            if provider.expected_rosters_only() && provider.league_code() == LeagueCode::Lol {
                LOL_EXPECTED_ROSTER_WINDOW_MS
            } else {
                PRE_GAME_WINDOW_MS
            };
        if now_ms < start_ms - window_ms {
            return Ok(false);
        }

        let roster = provider.fetch_pre_game_roster(tracked).await?;
        let expected_window_ms = if provider.league_code() == LeagueCode::Lol
            && roster.quality == RosterQuality::Expected
        {
            LOL_EXPECTED_ROSTER_WINDOW_MS
        } else {
            FALLBACK_ROSTER_WINDOW_MS
        };
        let in_fallback_window = now_ms >= start_ms - expected_window_ms;

        if roster.quality != RosterQuality::Confirmed && !in_fallback_window {
            return Ok(false);
        }

        let embed = format_pre_game_embed(&MatchMeta::from_canonical(snapshot), &roster);
        let message_id = self.sender.send_embed(channel_id, &embed, false).await?;
        self.match_repo.record_dispatched_event(
            guild_id,
            channel_id,
            &tracked.dedup_key,
            "pregame_roster",
            message_id.as_deref(),
        )?;
        tracing::info!(
            guildId = %guild_id,
            channelId = %channel_id,
            dedupKey = %tracked.dedup_key,
            league = provider.league_code().as_str(),
            rosterQuality = roster.quality.as_str(),
            "Dispatched pre-game roster alert"
        );
        Ok(true)
    }
}

impl MatchEvaluatorOps for MatchEvaluator {
    fn has_fast_poll_match(&self, guild_id: &str, now: Option<DateTime<Utc>>) -> bool {
        Self::has_fast_poll_match(self, guild_id, now)
    }

    fn has_closing_nba_match(&self, guild_id: &str, now: Option<DateTime<Utc>>) -> bool {
        Self::has_closing_nba_match(self, guild_id, now)
    }

    fn sync_schedule<'a>(
        &'a self,
        provider: &'a dyn LeagueProvider,
        days_ahead: u32,
        now: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<usize, BoxError>> {
        Box::pin(Self::sync_schedule(self, provider, days_ahead, now))
    }

    fn evaluate_active_matches<'a>(
        &'a self,
        guild_id: &'a str,
        provider: &'a dyn LeagueProvider,
        now: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<EvaluateResult, BoxError>> {
        Box::pin(Self::evaluate_active_matches(self, guild_id, provider, now))
    }
}
