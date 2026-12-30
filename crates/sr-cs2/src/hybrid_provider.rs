//! CS2 hybrid provider combining Dust2.us (primary) and Liquipedia (fallback + failover)
//! matching `src/providers/cs2/cs2HybridProvider.ts`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};

use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalRoster, LeagueCode, LeagueProvider,
    RosterQuality, TeamLineup, TrackedMatchRecord,
};
use sr_core::xml::parse_date_ms;

pub type NowProviderFn = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

pub struct Cs2HybridProviderOptions {
    pub dust2_provider: Arc<dyn LeagueProvider>,
    pub liquipedia_provider: Arc<dyn LeagueProvider>,
    pub failover_threshold: usize,
    pub liquipedia_active_poll_cooldown_ms: i64,
    pub now_provider: Option<NowProviderFn>,
}

impl Cs2HybridProviderOptions {
    pub fn new(
        dust2_provider: Arc<dyn LeagueProvider>,
        liquipedia_provider: Arc<dyn LeagueProvider>,
    ) -> Self {
        Self {
            dust2_provider,
            liquipedia_provider,
            failover_threshold: 3,
            liquipedia_active_poll_cooldown_ms: 120_000,
            now_provider: None,
        }
    }
}

struct HybridState {
    dust2_consecutive_failures: usize,
    failover_warned: bool,
    last_lp_active_poll_ms: Option<i64>,
    cached_lp_active_matches: Vec<CanonicalMatch>,
}

pub fn merge_cs2_matches(
    liquipedia_matches: &[CanonicalMatch],
    dust2_matches: &[CanonicalMatch],
) -> Vec<CanonicalMatch> {
    let mut by_dedup_key: HashMap<String, CanonicalMatch> = HashMap::new();
    for m in liquipedia_matches {
        by_dedup_key.insert(m.dedup_key.clone(), m.clone());
    }
    for m in dust2_matches {
        by_dedup_key.insert(m.dedup_key.clone(), m.clone());
    }
    let mut out: Vec<CanonicalMatch> = by_dedup_key.into_values().collect();
    out.sort_by_key(|m| parse_date_ms(&m.scheduled_start_utc).unwrap_or(0));
    out
}

pub struct Cs2HybridProvider {
    dust2_provider: Arc<dyn LeagueProvider>,
    liquipedia_provider: Arc<dyn LeagueProvider>,
    failover_threshold: usize,
    lp_cooldown_ms: i64,
    now_provider: NowProviderFn,
    state: Mutex<HybridState>,
}

impl Cs2HybridProvider {
    pub fn new(options: Cs2HybridProviderOptions) -> Self {
        Self {
            dust2_provider: options.dust2_provider,
            liquipedia_provider: options.liquipedia_provider,
            failover_threshold: options.failover_threshold.max(1),
            lp_cooldown_ms: options.liquipedia_active_poll_cooldown_ms.max(0),
            now_provider: options.now_provider.unwrap_or_else(|| Arc::new(Utc::now)),
            state: Mutex::new(HybridState {
                dust2_consecutive_failures: 0,
                failover_warned: false,
                last_lp_active_poll_ms: None,
                cached_lp_active_matches: Vec::new(),
            }),
        }
    }

    pub fn is_dust2_degraded(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        state.dust2_consecutive_failures >= self.failover_threshold
    }

    pub fn get_consecutive_dust2_failures(&self) -> usize {
        let state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        state.dust2_consecutive_failures
    }

    fn record_dust2_success(&self) {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if state.dust2_consecutive_failures > 0 || state.failover_warned {
            tracing::info!(
                previousFailures = state.dust2_consecutive_failures,
                "Dust2.us CS2 feed recovered; resuming primary coverage"
            );
        }
        state.dust2_consecutive_failures = 0;
        state.failover_warned = false;
    }

    fn record_dust2_failure(&self, err_msg: &str) {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        state.dust2_consecutive_failures += 1;
        if state.dust2_consecutive_failures >= self.failover_threshold && !state.failover_warned {
            state.failover_warned = true;
            tracing::warn!(
                consecutiveFailures = state.dust2_consecutive_failures,
                failoverThreshold = self.failover_threshold,
                err = err_msg,
                "Dust2.us CS2 feed hit failure threshold; failing over CS2 coverage to Liquipedia"
            );
            return;
        }
        tracing::warn!(
            consecutiveFailures = state.dust2_consecutive_failures,
            failoverThreshold = self.failover_threshold,
            err = err_msg,
            "Dust2.us CS2 request failed; using Liquipedia fallback data"
        );
    }

    fn finish_dual_source(
        &self,
        operation: &str,
        dust2_res: Result<Vec<CanonicalMatch>, BoxError>,
        lp_res: Result<Vec<CanonicalMatch>, BoxError>,
    ) -> Result<Vec<CanonicalMatch>, BoxError> {
        let dust2_err = match &dust2_res {
            Ok(_) => {
                self.record_dust2_success();
                None
            }
            Err(e) => {
                let msg = e.to_string();
                self.record_dust2_failure(&msg);
                Some(msg)
            }
        };

        let lp_err = match &lp_res {
            Ok(_) => None,
            Err(e) => {
                let msg = e.to_string();
                tracing::warn!(operation, err = %msg, "Liquipedia CS2 request failed");
                Some(msg)
            }
        };

        if let (Some(d_err), Some(l_err)) = (dust2_err, lp_err) {
            return Err(format!(
                "Both CS2 sources failed during {operation}: Dust2 ({d_err}); Liquipedia ({l_err})"
            )
            .into());
        }

        let dust2_matches = dust2_res.unwrap_or_default();
        let lp_matches = lp_res.unwrap_or_default();
        Ok(merge_cs2_matches(&lp_matches, &dust2_matches))
    }
}

impl LeagueProvider for Cs2HybridProvider {
    fn name(&self) -> &str {
        "cs2-hybrid"
    }

    fn league_code(&self) -> LeagueCode {
        LeagueCode::Cs2
    }

    fn expected_rosters_only(&self) -> bool {
        true
    }

    fn fetch_schedule(
        &self,
        days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async move {
            let (dust2_res, lp_res) = tokio::join!(
                self.dust2_provider.fetch_schedule(days_ahead),
                self.liquipedia_provider.fetch_schedule(days_ahead)
            );
            self.finish_dual_source("fetchSchedule", dust2_res, lp_res)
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
            let now_ms = (self.now_provider)().timestamp_millis();
            let (should_skip_lp, cached_lp) = {
                let state = self.state.lock().unwrap_or_else(|p| p.into_inner());
                let skip = state.dust2_consecutive_failures < self.failover_threshold
                    && self.lp_cooldown_ms > 0
                    && state
                        .last_lp_active_poll_ms
                        .is_some_and(|last| now_ms.saturating_sub(last) < self.lp_cooldown_ms);
                (skip, skip.then(|| state.cached_lp_active_matches.clone()))
            };

            if should_skip_lp {
                let dust2_res = self.dust2_provider.fetch_active_matches(matches).await;
                if let Ok(dust2_matches) = dust2_res {
                    self.record_dust2_success();
                    let lp_cached = cached_lp.unwrap_or_default();
                    return Ok(merge_cs2_matches(&lp_cached, &dust2_matches));
                }
                // Reuse failed Dust2 attempt below so one tick counts once toward failover.
                let lp_res = self.liquipedia_provider.fetch_active_matches(matches).await;
                if let Ok(ref lp_matches) = lp_res {
                    let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
                    state.last_lp_active_poll_ms = Some((self.now_provider)().timestamp_millis());
                    state.cached_lp_active_matches = lp_matches.clone();
                }
                return self.finish_dual_source("fetchActiveMatches", dust2_res, lp_res);
            }

            let lp_call = async {
                let res = self.liquipedia_provider.fetch_active_matches(matches).await;
                if let Ok(ref lp_matches) = res {
                    let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
                    state.last_lp_active_poll_ms = Some((self.now_provider)().timestamp_millis());
                    state.cached_lp_active_matches = lp_matches.clone();
                }
                res
            };

            let (dust2_res, lp_res) =
                tokio::join!(self.dust2_provider.fetch_active_matches(matches), lp_call);
            self.finish_dual_source("fetchActiveMatches", dust2_res, lp_res)
        })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        Box::pin(async move {
            match self
                .dust2_provider
                .fetch_pre_game_roster(match_record)
                .await
            {
                Ok(roster) if roster.quality != RosterQuality::Unavailable => return Ok(roster),
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(
                        provider = self.dust2_provider.name(),
                        matchId = %match_record.dedup_key,
                        err = %err,
                        "Dust2.us pre-game roster fetch failed"
                    );
                }
            }

            match self
                .liquipedia_provider
                .fetch_pre_game_roster(match_record)
                .await
            {
                Ok(fallback) if fallback.quality != RosterQuality::Unavailable => {
                    return Ok(fallback);
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(
                        provider = self.liquipedia_provider.name(),
                        matchId = %match_record.dedup_key,
                        err = %err,
                        "Liquipedia pre-game roster fetch failed"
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
                note: Some("Pre-game roster unavailable from Dust2.us and Liquipedia.".to_owned()),
            })
        })
    }
}
