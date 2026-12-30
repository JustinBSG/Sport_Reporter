//! Scheduled LoL Esports news digest and hourly confirmed roster watch matching
//! `src/core/lolNewsDigest.ts`.

use std::sync::Arc;

use chrono::{DateTime, Datelike, Duration, Timelike, Utc};
use regex::Regex;
use sr_core::domain::{
    BoxError, BoxFuture, LeagueCode, NewsCategory, NewsStreamKey, TeamSubscription,
};
use sr_core::embed::{Embed, EmbedBuilder, EmbedField};
use sr_core::embed_chunker::{chunk_field_lines, paginate_embed_fields, DISCORD_FIELD_VALUE_MAX};
use sr_core::league_branding::LOL_BRANDING;
use sr_core::news_batch::{
    fetch_team_batch, get_stream_report_window, sort_by_published_at_desc, NewsFilter,
    NewsReportMode, NewsStore, NewsStreamLogger, SkipReason,
};
use sr_core::news_dedup::{NewsReportWindow, SEEN_NEWS_RETENTION_DAYS};
use sr_core::xml::format_iso_ms;
use sr_db::{
    MatchRepository, NewsRepository, SeenNewsEntry, SettingsRepository, SubscriptionRepository,
};
use std::sync::LazyLock;

use crate::news_provider::{
    fetch_lol_google_news_rss, fetch_lol_league_roster_news_rss, is_confirmed_lol_roster_move,
    LolNewsItem,
};

const MAX_ITEMS_PER_TEAM: usize = 5;

static SERIES_SCORE_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[0-3]\s*[-–:]\s*[0-3]\b").expect("valid regex"));
static MATCH_RESULT_VERB_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(beats?|defeats?|sweeps?|wins?\s+over|eliminates?|advances?\s+past)\b")
        .expect("valid regex")
});

/// Minimal async embed dispatch interface (implemented by Discord sender / engine in Wave 2C).
pub trait EmbedSender: Send + Sync {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>>;
}

/// Optional health watchdog hook for recording upstream RSS success/failure.
pub trait HealthRecorder: Send + Sync {
    fn record_success(&self, provider_name: &str);
    fn record_failure<'a>(&'a self, provider_name: &'a str, error: &'a str) -> BoxFuture<'a, ()>;
}

pub type FetchTeamNewsFn =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<Vec<LolNewsItem>, BoxError>> + Send + Sync>;
pub type FetchLeagueNewsFn =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<LolNewsItem>, BoxError>> + Send + Sync>;
pub type UtcNowFn = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LolNewsDigestTeamSection {
    pub team_id: String,
    pub team_name: String,
    pub spoiler_shield_active: bool,
    pub items: Vec<LolNewsItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LolNewsDigestPayload {
    pub generated_at: DateTime<Utc>,
    pub window_start: Option<DateTime<Utc>>,
    pub sections: Vec<LolNewsDigestTeamSection>,
    pub league_items: Vec<LolNewsItem>,
}

pub struct LolNewsDigestDeps<'a> {
    pub guild_id: String,
    pub sub_repo: &'a SubscriptionRepository,
    pub match_repo: &'a MatchRepository,
    pub settings_repo: &'a SettingsRepository,
    pub news_repo: &'a NewsRepository,
    pub dispatcher: &'a dyn EmbedSender,
    pub watchdog: Option<&'a dyn HealthRecorder>,
    pub fetch_google_news: Option<FetchTeamNewsFn>,
    pub fetch_league_roster_news: Option<FetchLeagueNewsFn>,
    pub now_provider: Option<UtcNowFn>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LolNewsDigestRunResult {
    pub sent: bool,
    pub channel_id: Option<String>,
    pub item_count: usize,
}

struct NewsRepoStoreAdapter<'a>(&'a NewsRepository);

impl NewsStore for NewsRepoStoreAdapter<'_> {
    fn get_last_reported_at(&self, guild_id: &str, stream_key: NewsStreamKey) -> Option<String> {
        self.0
            .get_report_state(guild_id, stream_key)
            .ok()
            .flatten()
            .and_then(|s| s.last_reported_at)
    }

    fn has_seen(&self, item_key: &str) -> bool {
        self.0.has_seen(item_key).unwrap_or(false)
    }

    fn has_seen_any(&self, item_keys: &[String], start: usize) -> bool {
        self.0.has_seen_any(item_keys, start).unwrap_or(false)
    }
}

pub fn format_hkt_timestamp_label(now: DateTime<Utc>) -> String {
    let hkt = now + Duration::hours(8);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02} HKT",
        hkt.year(),
        hkt.month(),
        hkt.day(),
        hkt.hour(),
        hkt.minute()
    )
}

pub fn apply_lol_news_spoiler_shield(headline: &str, has_recent_match: bool) -> String {
    let clean = headline.replace("||", "");
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let has_explicit_result =
        SERIES_SCORE_PATTERN.is_match(trimmed) || MATCH_RESULT_VERB_PATTERN.is_match(trimmed);
    if has_recent_match || has_explicit_result {
        format!("||{trimmed}||")
    } else {
        trimmed.to_owned()
    }
}

fn build_section_fields(sections: &[LolNewsDigestTeamSection]) -> Vec<EmbedField> {
    let mut fields = Vec::new();
    for section in sections {
        let lines: Vec<String> = section
            .items
            .iter()
            .map(|item| {
                let safe_headline =
                    apply_lol_news_spoiler_shield(&item.headline, section.spoiler_shield_active);
                match item.url {
                    Some(ref url) => format!("• **[News]** {safe_headline} ([link]({url}))"),
                    None => format!("• **[News]** {safe_headline}"),
                }
            })
            .collect();

        if lines.is_empty() {
            continue;
        }

        let base_name = if section.spoiler_shield_active {
            format!("{} (24h Spoiler Shield)", section.team_name)
        } else {
            section.team_name.clone()
        };

        for (idx, value) in chunk_field_lines(&lines, DISCORD_FIELD_VALUE_MAX)
            .into_iter()
            .enumerate()
        {
            let name = if idx == 0 {
                base_name.clone()
            } else {
                format!("{} (cont.)", section.team_name)
            };
            fields.push(EmbedField::new(name, value));
        }
    }
    fields
}

pub fn build_lol_news_digest_embeds(payload: &LolNewsDigestPayload) -> Vec<Embed> {
    let branding = &LOL_BRANDING;
    let fields = build_section_fields(&payload.sections);
    let ts_label = format_hkt_timestamp_label(payload.generated_at);
    let window_label = match payload.window_start {
        Some(start) => format!("{} → {ts_label}", format_hkt_timestamp_label(start)),
        None => ts_label,
    };
    let timestamp_iso = format_iso_ms(payload.generated_at.timestamp_millis());

    paginate_embed_fields(
        |page_index| {
            let page_suffix = if page_index > 0 {
                format!(" (Page {})", page_index + 1)
            } else {
                String::new()
            };
            EmbedBuilder::new()
                .color(branding.color)
                .author(branding.news_author_text)
                .title(format!(
                    "{} [LoL] Scheduled Digest — Team News & RSS{page_suffix}",
                    branding.emoji
                ))
                .description(format!(
                    "Scheduled update ({window_label}). Headlines within 24h of a match are spoiler-shielded."
                ))
                .footer("LoL Esports • Digest • 09:00 & 21:00 HKT")
                .timestamp(timestamp_iso.clone())
        },
        &fields,
    )
    .into_iter()
    .map(EmbedBuilder::build)
    .collect()
}

pub fn build_lol_news_digest_embed(payload: &LolNewsDigestPayload) -> Embed {
    build_lol_news_digest_embeds(payload)
        .into_iter()
        .next()
        .expect("paginate_embed_fields always yields at least one embed")
}

pub fn build_lol_trade_watch_embeds(payload: &LolNewsDigestPayload) -> Vec<Embed> {
    let branding = &LOL_BRANDING;
    let mut fields = build_section_fields(&payload.sections);
    if !payload.league_items.is_empty() {
        let lines: Vec<String> = payload
            .league_items
            .iter()
            .map(|item| {
                let safe_headline = apply_lol_news_spoiler_shield(&item.headline, false);
                match item.url {
                    Some(ref url) => format!("• **[News]** {safe_headline} ([link]({url}))"),
                    None => format!("• **[News]** {safe_headline}"),
                }
            })
            .collect();
        for (idx, value) in chunk_field_lines(&lines, DISCORD_FIELD_VALUE_MAX)
            .into_iter()
            .enumerate()
        {
            let name = if idx == 0 {
                "LoL Esports — Confirmed Moves".to_owned()
            } else {
                "LoL Esports — Confirmed Moves (cont.)".to_owned()
            };
            fields.push(EmbedField::new(name, value));
        }
    }

    let ts_label = format_hkt_timestamp_label(payload.generated_at);
    let window_label = match payload.window_start {
        Some(start) => format!("{} → {ts_label}", format_hkt_timestamp_label(start)),
        None => ts_label,
    };
    let timestamp_iso = format_iso_ms(payload.generated_at.timestamp_millis());

    paginate_embed_fields(
        |page_index| {
            let page_suffix = if page_index > 0 {
                format!(" (Page {})", page_index + 1)
            } else {
                String::new()
            };
            EmbedBuilder::new()
                .color(branding.color)
                .author(branding.news_author_text)
                .title(format!(
                    "{} [LoL] Confirmed Roster Moves & Signings{page_suffix}",
                    branding.emoji
                ))
                .description(format!("Hourly confirmed-facts update ({window_label})."))
                .footer("LoL Esports • Hourly Roster Watch")
                .timestamp(timestamp_iso.clone())
        },
        &fields,
    )
    .into_iter()
    .map(EmbedBuilder::build)
    .collect()
}

struct CollectedSections {
    sections: Vec<LolNewsDigestTeamSection>,
    league_items: Vec<LolNewsItem>,
    items_to_mark: Vec<SeenNewsEntry>,
    fetch_succeeded: bool,
}

async fn collect_lol_team_sections(
    deps: &LolNewsDigestDeps<'_>,
    subs: &[TeamSubscription],
    facts_only: bool,
    window: NewsReportWindow,
) -> CollectedSections {
    let fetch_google: FetchTeamNewsFn = deps.fetch_google_news.clone().unwrap_or_else(|| {
        Arc::new(|team_name| {
            Box::pin(async move {
                fetch_lol_google_news_rss(&team_name, 20)
                    .await
                    .map_err(|e| Box::new(e) as BoxError)
            })
        })
    });
    let should_fetch_league =
        facts_only && (deps.fetch_league_roster_news.is_some() || deps.fetch_google_news.is_none());
    let fetch_league: FetchLeagueNewsFn =
        deps.fetch_league_roster_news.clone().unwrap_or_else(|| {
            Arc::new(|| {
                Box::pin(async move {
                    fetch_lol_league_roster_news_rss(30)
                        .await
                        .map_err(|e| Box::new(e) as BoxError)
                })
            })
        });

    let (per_sub_results, league_result) = tokio::join!(
        fetch_team_batch(subs, |sub, _idx| {
            let fetch_google = Arc::clone(&fetch_google);
            async move {
                match fetch_google(sub.canonical_name).await {
                    Ok(raw) => {
                        let filtered = if facts_only {
                            raw.into_iter()
                                .filter(|item| is_confirmed_lol_roster_move(&item.headline))
                                .collect()
                        } else {
                            raw
                        };
                        Ok(filtered)
                    }
                    Err(err) => Err((sub.external_team_id, err.to_string())),
                }
            }
        }),
        async {
            if should_fetch_league {
                match fetch_league().await {
                    Ok(items) => Some(Ok(items
                        .into_iter()
                        .filter(|item| is_confirmed_lol_roster_move(&item.headline))
                        .collect::<Vec<_>>())),
                    Err(err) => Some(Err(err.to_string())),
                }
            } else {
                None
            }
        }
    );

    let mut success_count = 0usize;
    let mut last_err: Option<String> = None;
    let mut per_sub_candidates = Vec::with_capacity(per_sub_results.len());
    for res in per_sub_results {
        match res {
            Ok(items) => {
                success_count += 1;
                per_sub_candidates.push(items);
            }
            Err((team_id, err)) => {
                tracing::warn!(teamId = %team_id, err = %err, "Failed fetching LoL Google News RSS");
                last_err = Some(err);
                per_sub_candidates.push(Vec::new());
            }
        }
    }

    let league_raw = match league_result {
        Some(Ok(items)) => {
            success_count += 1;
            items
        }
        Some(Err(err)) => {
            tracing::warn!(err = %err, "Failed fetching league-wide LoL roster Google News RSS");
            last_err = Some(err);
            Vec::new()
        }
        None => Vec::new(),
    };

    if let Some(watchdog) = deps.watchdog {
        if success_count > 0 {
            watchdog.record_success("lol-google-news-rss");
        } else if let Some(ref err) = last_err {
            watchdog.record_failure("lol-google-news-rss", err).await;
        }
    }

    let store = NewsRepoStoreAdapter(deps.news_repo);
    let mut filter = NewsFilter::new(LeagueCode::Lol, &store, window);
    let now = DateTime::from_timestamp_millis(window.end_ms).unwrap_or_else(Utc::now);
    let category = if facts_only {
        NewsCategory::LolTrade
    } else {
        NewsCategory::LolNews
    };

    let mut sections = Vec::new();
    let mut items_to_mark = Vec::new();

    for (i, sub) in subs.iter().enumerate() {
        let spoiler_shield_active = if facts_only {
            false
        } else {
            deps.match_repo
                .has_recent_match_within_hours(LeagueCode::Lol, &sub.external_team_id, 24.0, now)
                .unwrap_or(false)
        };

        let combined = sort_by_published_at_desc(&per_sub_candidates[i]);
        let mut unseen = Vec::new();
        for item in combined {
            if unseen.len() >= MAX_ITEMS_PER_TEAM {
                break;
            }
            let Some(keys) = filter.filter_item(
                &item.item_key,
                item.url.as_deref(),
                &item.published_at,
                &item.headline,
            ) else {
                continue;
            };
            items_to_mark.push(SeenNewsEntry {
                item_keys: keys,
                category,
                published_at: item.published_at.clone(),
            });
            unseen.push(item);
        }

        if !unseen.is_empty() {
            sections.push(LolNewsDigestTeamSection {
                team_id: sub.external_team_id.clone(),
                team_name: sub.canonical_name.clone(),
                spoiler_shield_active,
                items: unseen,
            });
        }
    }

    let mut league_items = Vec::new();
    if facts_only {
        for item in sort_by_published_at_desc(&league_raw) {
            let Some(keys) = filter.filter_item(
                &item.item_key,
                item.url.as_deref(),
                &item.published_at,
                &item.headline,
            ) else {
                continue;
            };
            items_to_mark.push(SeenNewsEntry {
                item_keys: keys,
                category,
                published_at: item.published_at.clone(),
            });
            league_items.push(item);
        }
    }

    CollectedSections {
        sections,
        league_items,
        items_to_mark,
        fetch_succeeded: success_count > 0,
    }
}

pub async fn run_lol_news_digest(
    deps: &LolNewsDigestDeps<'_>,
) -> Result<LolNewsDigestRunResult, BoxError> {
    run_lol_batch(deps, false).await
}

pub async fn run_lol_trade_watch(
    deps: &LolNewsDigestDeps<'_>,
) -> Result<LolNewsDigestRunResult, BoxError> {
    run_lol_batch(deps, true).await
}

async fn run_lol_batch(
    deps: &LolNewsDigestDeps<'_>,
    facts_only: bool,
) -> Result<LolNewsDigestRunResult, BoxError> {
    let now = deps.now_provider.as_ref().map_or_else(Utc::now, |f| f());
    let stream_key = if facts_only {
        NewsStreamKey::LolTradeWatch
    } else {
        NewsStreamKey::LolDigest
    };
    let label = if facts_only {
        "hourly LoL confirmed roster watch"
    } else {
        "scheduled LoL news digest"
    };
    let log_result = NewsStreamLogger::new(&deps.guild_id, LeagueCode::Lol, stream_key, label);

    let subs = deps
        .sub_repo
        .list_subscriptions(&deps.guild_id, Some(LeagueCode::Lol))?;
    if subs.is_empty() {
        log_result.skipped(SkipReason::NoTrackedTeams, 0);
        return Ok(LolNewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    }

    let Some(channel_id) = deps
        .settings_repo
        .resolve_news_channel(&deps.guild_id, Some(LeagueCode::Lol))?
    else {
        log_result.skipped(SkipReason::NoTargetChannel, subs.len());
        return Ok(LolNewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    };

    let mode = if facts_only {
        NewsReportMode::HourlyWatch
    } else {
        NewsReportMode::Digest
    };
    let store = NewsRepoStoreAdapter(deps.news_repo);
    let window = get_stream_report_window(
        &store,
        &deps.guild_id,
        stream_key,
        mode,
        now.timestamp_millis(),
    );

    let collected = collect_lol_team_sections(deps, &subs, facts_only, window).await;

    if collected.items_to_mark.is_empty() {
        if collected.fetch_succeeded {
            deps.news_repo
                .record_report_run(&deps.guild_id, stream_key, now, false)?;
        }
        deps.news_repo
            .prune_older_than_days(SEEN_NEWS_RETENTION_DAYS, now)?;
        log_result.completed(
            subs.len(),
            &channel_id,
            window,
            false,
            0,
            0,
            collected.fetch_succeeded,
        );
        return Ok(LolNewsDigestRunResult {
            sent: false,
            channel_id: Some(channel_id),
            item_count: 0,
        });
    }

    let payload = LolNewsDigestPayload {
        generated_at: now,
        window_start: DateTime::from_timestamp_millis(window.start_ms),
        sections: collected.sections,
        league_items: if facts_only {
            collected.league_items
        } else {
            Vec::new()
        },
    };
    let embeds = if facts_only {
        build_lol_trade_watch_embeds(&payload)
    } else {
        build_lol_news_digest_embeds(&payload)
    };
    let embed_count = embeds.len();
    for embed in embeds {
        deps.dispatcher.send_embed(&channel_id, embed).await?;
    }

    let item_count = collected.items_to_mark.len();
    deps.news_repo
        .mark_seen_many(&collected.items_to_mark, now)?;
    deps.news_repo
        .record_report_run(&deps.guild_id, stream_key, now, true)?;
    deps.news_repo
        .prune_older_than_days(SEEN_NEWS_RETENTION_DAYS, now)?;

    log_result.completed(
        subs.len(),
        &channel_id,
        window,
        true,
        item_count,
        embed_count,
        true,
    );

    Ok(LolNewsDigestRunResult {
        sent: true,
        channel_id: Some(channel_id),
        item_count,
    })
}
