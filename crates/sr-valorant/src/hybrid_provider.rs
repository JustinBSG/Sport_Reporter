//! Dual-source Riot + VLR hybrid Valorant provider with failover and VLR
//! cooldown matching `src/providers/valorant/valorantHybridProvider.ts`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalRoster, LeagueCode, LeagueProvider,
    RosterQuality, TeamLineup, TrackedMatchRecord,
};
use sr_core::xml::{current_time_ms, parse_date_ms};

use crate::riot_provider::NowMsFn;

pub fn merge_valorant_matches(
    vlr_matches: &[CanonicalMatch],
    riot_matches: &[CanonicalMatch],
) -> Vec<CanonicalMatch> {
    let mut by_dedup: HashMap<&str, CanonicalMatch> = HashMap::new();
    for m in vlr_matches {
        by_dedup.insert(m.dedup_key.as_str(), m.clone());
    }
    for m in riot_matches {
        by_dedup.insert(m.dedup_key.as_str(), m.clone());
    }
    let mut merged: Vec<CanonicalMatch> = by_dedup.into_values().collect();
    merged.sort_by_key(|m| parse_date_ms(&m.scheduled_start_utc).unwrap_or(0));
    merged
}

struct HybridState {
    riot_consecutive_failures: usize,
    failover_warned: bool,
    last_vlr_active_poll_ms: Option<i64>,
    cached_vlr_active_matches: Vec<CanonicalMatch>,
}

pub struct ValorantHybridProviderOptions {
    pub riot_provider: Arc<dyn LeagueProvider>,
    pub vlr_provider: Arc<dyn LeagueProvider>,
    pub failover_threshold: usize,
    pub vlr_active_poll_cooldown_ms: i64,
    pub now_ms: NowMsFn,
}

impl ValorantHybridProviderOptions {
    pub fn new(
        riot_provider: Arc<dyn LeagueProvider>,
        vlr_provider: Arc<dyn LeagueProvider>,
    ) -> Self {
        Self {
            riot_provider,
            vlr_provider,
            failover_threshold: 3,
            vlr_active_poll_cooldown_ms: 120_000,
            now_ms: Arc::new(current_time_ms),
        }
    }
}

pub struct ValorantHybridProvider {
    riot_provider: Arc<dyn LeagueProvider>,
    vlr_provider: Arc<dyn LeagueProvider>,
    failover_threshold: usize,
    vlr_active_poll_cooldown_ms: i64,
    now_ms: NowMsFn,
    state: Mutex<HybridState>,
}

impl ValorantHybridProvider {
    pub fn new(options: ValorantHybridProviderOptions) -> Self {
        Self {
            riot_provider: options.riot_provider,
            vlr_provider: options.vlr_provider,
            failover_threshold: options.failover_threshold.max(1),
            vlr_active_poll_cooldown_ms: options.vlr_active_poll_cooldown_ms.max(0),
            now_ms: options.now_ms,
            state: Mutex::new(HybridState {
                riot_consecutive_failures: 0,
                failover_warned: false,
                last_vlr_active_poll_ms: None,
                cached_vlr_active_matches: Vec::new(),
            }),
        }
    }

    pub fn is_riot_degraded(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        state.riot_consecutive_failures >= self.failover_threshold
    }

    pub fn get_consecutive_riot_failures(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .riot_consecutive_failures
    }

    fn record_riot_success(&self) {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if state.riot_consecutive_failures > 0 || state.failover_warned {
            tracing::info!(
                previousFailures = state.riot_consecutive_failures,
                "Riot Valorant Esports API recovered; resuming primary official coverage"
            );
        }
        state.riot_consecutive_failures = 0;
        state.failover_warned = false;
    }

    fn record_riot_failure(&self, err: &str) {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        state.riot_consecutive_failures += 1;
        if state.riot_consecutive_failures >= self.failover_threshold && !state.failover_warned {
            state.failover_warned = true;
            tracing::warn!(
                consecutiveFailures = state.riot_consecutive_failures,
                failoverThreshold = self.failover_threshold,
                err,
                "Riot Valorant Esports API hit failure threshold; failing over Valorant coverage to VLR.gg"
            );
            return;
        }
        tracing::warn!(
            consecutiveFailures = state.riot_consecutive_failures,
            failoverThreshold = self.failover_threshold,
            err,
            "Riot Valorant Esports API request failed; using VLR.gg fallback data"
        );
    }

    fn finalize_dual_source(
        &self,
        operation: &str,
        riot_res: Result<Vec<CanonicalMatch>, BoxError>,
        vlr_res: Result<Vec<CanonicalMatch>, BoxError>,
    ) -> Result<Vec<CanonicalMatch>, BoxError> {
        let riot_err = match &riot_res {
            Ok(_) => {
                self.record_riot_success();
                None
            }
            Err(err) => {
                let msg = err.to_string();
                self.record_riot_failure(&msg);
                Some(msg)
            }
        };
        let vlr_err = match &vlr_res {
            Ok(_) => None,
            Err(err) => {
                let msg = err.to_string();
                tracing::warn!(operation, err = %msg, "VLR.gg request failed");
                Some(msg)
            }
        };

        if let (Some(r_err), Some(v_err)) = (riot_err, vlr_err) {
            return Err(format!(
                "Both Valorant sources failed during {operation}: Riot ({r_err}); VLR ({v_err})"
            )
            .into());
        }

        let riot_matches = riot_res.unwrap_or_default();
        let vlr_matches = vlr_res.unwrap_or_default();
        Ok(merge_valorant_matches(&vlr_matches, &riot_matches))
    }

    fn should_skip_vlr_active_poll(&self, now_ms: i64) -> Option<Vec<CanonicalMatch>> {
        let state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let within_cooldown = state
            .last_vlr_active_poll_ms
            .is_some_and(|last| now_ms.saturating_sub(last) < self.vlr_active_poll_cooldown_ms);
        if state.riot_consecutive_failures < self.failover_threshold
            && self.vlr_active_poll_cooldown_ms > 0
            && within_cooldown
        {
            Some(state.cached_vlr_active_matches.clone())
        } else {
            None
        }
    }

    async fn poll_vlr_active(
        &self,
        matches: &[TrackedMatchRecord],
    ) -> Result<Vec<CanonicalMatch>, BoxError> {
        let res = self.vlr_provider.fetch_active_matches(matches).await?;
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        state.last_vlr_active_poll_ms = Some((self.now_ms)());
        state.cached_vlr_active_matches = res.clone();
        Ok(res)
    }
}

impl LeagueProvider for ValorantHybridProvider {
    fn name(&self) -> &str {
        "valorant-hybrid"
    }

    fn league_code(&self) -> LeagueCode {
        LeagueCode::Valorant
    }

    fn expected_rosters_only(&self) -> bool {
        true
    }

    fn fetch_schedule(
        &self,
        days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async move {
            let (riot_res, vlr_res) = tokio::join!(
                self.riot_provider.fetch_schedule(days_ahead),
                self.vlr_provider.fetch_schedule(days_ahead)
            );
            self.finalize_dual_source("fetchSchedule", riot_res, vlr_res)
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
            let now_ms = (self.now_ms)();
            if let Some(cached_vlr) = self.should_skip_vlr_active_poll(now_ms) {
                match self.riot_provider.fetch_active_matches(matches).await {
                    Ok(riot_matches) => {
                        self.record_riot_success();
                        return Ok(merge_valorant_matches(&cached_vlr, &riot_matches));
                    }
                    Err(riot_err) => {
                        // Reuse the failed Riot attempt so one tick counts once toward failover.
                        let vlr_res = self.poll_vlr_active(matches).await;
                        return self.finalize_dual_source(
                            "fetchActiveMatches",
                            Err(riot_err),
                            vlr_res,
                        );
                    }
                }
            }

            let (riot_res, vlr_res) = tokio::join!(
                self.riot_provider.fetch_active_matches(matches),
                self.poll_vlr_active(matches)
            );
            self.finalize_dual_source("fetchActiveMatches", riot_res, vlr_res)
        })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        Box::pin(async move {
            match self.vlr_provider.fetch_pre_game_roster(match_record).await {
                Ok(roster) if roster.quality != RosterQuality::Unavailable => return Ok(roster),
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(
                        provider = self.vlr_provider.name(),
                        matchId = %match_record.dedup_key,
                        err = %err,
                        "VLR pre-game roster fetch failed"
                    );
                }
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
                note: Some("Pre-game roster unavailable from VLR.gg.".to_owned()),
            })
        })
    }
}
