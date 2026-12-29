//! Hybrid LoL provider combining official Riot LoL Esports API with Leaguepedia Cargo fallback
//! matching `src/providers/lol/lolHybridProvider.ts`.

use std::collections::HashMap;
use std::sync::Arc;

use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalRoster, LeagueCode, LeagueProvider,
    RosterQuality, TeamLineup, TrackedMatchRecord,
};
use sr_core::xml::{current_time_ms, parse_date_ms};
use tokio::sync::Mutex;

use crate::riot_provider::ClockFn;

pub const DEFAULT_FAILOVER_THRESHOLD: usize = 3;
pub const DEFAULT_LEAGUEPEDIA_ACTIVE_POLL_COOLDOWN_MS: i64 = 120_000;

pub fn merge_lol_matches(
    leaguepedia_matches: &[CanonicalMatch],
    riot_matches: &[CanonicalMatch],
) -> Vec<CanonicalMatch> {
    let mut by_dedup_key = HashMap::with_capacity(leaguepedia_matches.len() + riot_matches.len());

    for m in leaguepedia_matches {
        by_dedup_key.insert(m.dedup_key.clone(), m.clone());
    }
    for m in riot_matches {
        by_dedup_key.insert(m.dedup_key.clone(), m.clone());
    }

    let mut out: Vec<CanonicalMatch> = by_dedup_key.into_values().collect();
    out.sort_by_key(|m| parse_date_ms(&m.scheduled_start_utc).unwrap_or(0));
    out
}

pub struct LolHybridProviderOptions {
    pub riot_provider: Arc<dyn LeagueProvider>,
    pub leaguepedia_provider: Arc<dyn LeagueProvider>,
    pub failover_threshold: usize,
    pub leaguepedia_active_poll_cooldown_ms: i64,
    pub now_provider: Option<ClockFn>,
}

impl LolHybridProviderOptions {
    pub fn new(
        riot_provider: Arc<dyn LeagueProvider>,
        leaguepedia_provider: Arc<dyn LeagueProvider>,
    ) -> Self {
        Self {
            riot_provider,
            leaguepedia_provider,
            failover_threshold: DEFAULT_FAILOVER_THRESHOLD,
            leaguepedia_active_poll_cooldown_ms: DEFAULT_LEAGUEPEDIA_ACTIVE_POLL_COOLDOWN_MS,
            now_provider: None,
        }
    }
}

struct HybridState {
    riot_consecutive_failures: usize,
    failover_warned: bool,
    last_lp_active_poll_ms: i64,
    cached_lp_active_matches: Vec<CanonicalMatch>,
}

pub struct LolHybridProvider {
    riot_provider: Arc<dyn LeagueProvider>,
    leaguepedia_provider: Arc<dyn LeagueProvider>,
    failover_threshold: usize,
    lp_active_cooldown_ms: i64,
    now_provider: ClockFn,
    state: Mutex<HybridState>,
}

impl LolHybridProvider {
    pub fn new(options: LolHybridProviderOptions) -> Self {
        Self {
            riot_provider: options.riot_provider,
            leaguepedia_provider: options.leaguepedia_provider,
            failover_threshold: options.failover_threshold.max(1),
            lp_active_cooldown_ms: options.leaguepedia_active_poll_cooldown_ms.max(0),
            now_provider: options
                .now_provider
                .unwrap_or_else(|| Arc::new(current_time_ms)),
            state: Mutex::new(HybridState {
                riot_consecutive_failures: 0,
                failover_warned: false,
                last_lp_active_poll_ms: i64::MIN,
                cached_lp_active_matches: Vec::new(),
            }),
        }
    }

    pub fn is_riot_degraded(&self) -> bool {
        self.state
            .try_lock()
            .map(|s| s.riot_consecutive_failures >= self.failover_threshold)
            .unwrap_or(false)
    }

    pub fn get_consecutive_riot_failures(&self) -> usize {
        self.state
            .try_lock()
            .map(|s| s.riot_consecutive_failures)
            .unwrap_or(0)
    }

    async fn record_riot_success(&self) {
        let mut state = self.state.lock().await;
        if state.riot_consecutive_failures > 0 || state.failover_warned {
            tracing::info!(
                previousFailures = state.riot_consecutive_failures,
                "Riot LoL Esports API recovered; resuming primary official coverage"
            );
        }
        state.riot_consecutive_failures = 0;
        state.failover_warned = false;
    }

    async fn record_riot_failure(&self, err: &str) {
        let mut state = self.state.lock().await;
        state.riot_consecutive_failures += 1;
        if state.riot_consecutive_failures >= self.failover_threshold && !state.failover_warned {
            state.failover_warned = true;
            tracing::warn!(
                consecutiveFailures = state.riot_consecutive_failures,
                failoverThreshold = self.failover_threshold,
                err,
                "Riot LoL Esports API hit failure threshold; failing over LoL coverage to Leaguepedia"
            );
            return;
        }
        tracing::warn!(
            consecutiveFailures = state.riot_consecutive_failures,
            failoverThreshold = self.failover_threshold,
            err,
            "Riot LoL Esports API request failed; using Leaguepedia fallback data"
        );
    }

    async fn finalize_dual_source(
        &self,
        operation: &str,
        riot_result: Result<Vec<CanonicalMatch>, BoxError>,
        lp_result: Result<Vec<CanonicalMatch>, BoxError>,
    ) -> Result<Vec<CanonicalMatch>, BoxError> {
        let riot_err = match riot_result {
            Ok(_) => {
                self.record_riot_success().await;
                None
            }
            Err(ref e) => {
                let msg = e.to_string();
                self.record_riot_failure(&msg).await;
                Some(msg)
            }
        };

        let lp_err = match lp_result {
            Ok(_) => None,
            Err(ref e) => {
                let msg = e.to_string();
                tracing::warn!(operation, err = %msg, "Leaguepedia Cargo request failed");
                Some(msg)
            }
        };

        if let (Some(r_msg), Some(l_msg)) = (riot_err, lp_err) {
            return Err(format!(
                "Both LoL sources failed during {operation}: Riot ({r_msg}); Leaguepedia ({l_msg})"
            )
            .into());
        }

        let riot_matches = riot_result.unwrap_or_default();
        let lp_matches = lp_result.unwrap_or_default();
        Ok(merge_lol_matches(&lp_matches, &riot_matches))
    }

    async fn try_roster(
        provider: &dyn LeagueProvider,
        match_record: &TrackedMatchRecord,
    ) -> Option<CanonicalRoster> {
        match provider.fetch_pre_game_roster(match_record).await {
            Ok(roster) if roster.quality != RosterQuality::Unavailable => Some(roster),
            Ok(_) => None,
            Err(err) => {
                tracing::warn!(
                    provider = provider.name(),
                    matchId = %match_record.dedup_key,
                    err = %err,
                    "LoL roster fetch failed"
                );
                None
            }
        }
    }
}

impl LeagueProvider for LolHybridProvider {
    fn name(&self) -> &str {
        "lol-hybrid"
    }

    fn league_code(&self) -> LeagueCode {
        LeagueCode::Lol
    }

    fn expected_rosters_only(&self) -> bool {
        self.riot_provider.expected_rosters_only()
            && self.leaguepedia_provider.expected_rosters_only()
    }

    fn fetch_schedule(
        &self,
        days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async move {
            let (riot_res, lp_res) = tokio::join!(
                self.riot_provider.fetch_schedule(days_ahead),
                self.leaguepedia_provider.fetch_schedule(days_ahead),
            );
            self.finalize_dual_source("fetchSchedule", riot_res, lp_res)
                .await
        })
    }

    fn fetch_active_matches<'a>(
        &'a self,
        matches: &'a [TrackedMatchRecord],
    ) -> BoxFuture<'a, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async move {
            if matches.is_empty() {
                return Ok(Vec::new());
            }

            let now_ms = (self.now_provider)();
            let (should_skip_lp, cached_lp) = {
                let state = self.state.lock().await;
                let skip = state.riot_consecutive_failures < self.failover_threshold
                    && self.lp_active_cooldown_ms > 0
                    && state.last_lp_active_poll_ms != i64::MIN
                    && now_ms.saturating_sub(state.last_lp_active_poll_ms)
                        < self.lp_active_cooldown_ms;
                (skip, state.cached_lp_active_matches.clone())
            };

            if should_skip_lp {
                let riot_res = self.riot_provider.fetch_active_matches(matches).await;
                match riot_res {
                    Ok(riot_matches) => {
                        self.record_riot_success().await;
                        return Ok(merge_lol_matches(&cached_lp, &riot_matches));
                    }
                    Err(riot_err) => {
                        // Reuse the failed Riot attempt so a tick only counts once toward failover.
                        let lp_res = self
                            .leaguepedia_provider
                            .fetch_active_matches(matches)
                            .await;
                        if let Ok(ref lp_matches) = lp_res {
                            let mut state = self.state.lock().await;
                            state.last_lp_active_poll_ms = (self.now_provider)();
                            state.cached_lp_active_matches = lp_matches.clone();
                        }
                        return self
                            .finalize_dual_source("fetchActiveMatches", Err(riot_err), lp_res)
                            .await;
                    }
                }
            }

            let (riot_res, lp_res) = tokio::join!(
                self.riot_provider.fetch_active_matches(matches),
                self.leaguepedia_provider.fetch_active_matches(matches),
            );
            if let Ok(ref lp_matches) = lp_res {
                let mut state = self.state.lock().await;
                state.last_lp_active_poll_ms = (self.now_provider)();
                state.cached_lp_active_matches = lp_matches.clone();
            }
            self.finalize_dual_source("fetchActiveMatches", riot_res, lp_res)
                .await
        })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        Box::pin(async move {
            let riot_degraded = {
                let state = self.state.lock().await;
                state.riot_consecutive_failures >= self.failover_threshold
            };
            let prefer_leaguepedia = match_record.source == "lol-leaguepedia" || riot_degraded;
            let (primary, secondary): (&dyn LeagueProvider, &dyn LeagueProvider) =
                if prefer_leaguepedia {
                    (&*self.leaguepedia_provider, &*self.riot_provider)
                } else {
                    (&*self.riot_provider, &*self.leaguepedia_provider)
                };

            if let Some(roster) = Self::try_roster(primary, match_record).await {
                return Ok(roster);
            }
            if let Some(roster) = Self::try_roster(secondary, match_record).await {
                return Ok(roster);
            }

            Ok(CanonicalRoster {
                quality: RosterQuality::Unavailable,
                home: TeamLineup {
                    team_id: match_record.home_team_id.clone(),
                    team_name: match_record.home_name.clone(),
                    formation: None,
                    players: Vec::new(),
                },
                away: TeamLineup {
                    team_id: match_record.away_team_id.clone(),
                    team_name: match_record.away_name.clone(),
                    formation: None,
                    players: Vec::new(),
                },
                note: Some(
                    "Pre-game roster unavailable from both Riot API and Leaguepedia.".to_owned(),
                ),
            })
        })
    }
}
