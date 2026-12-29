//! CS2 news digest & hourly confirmed roster watch runner
//! matching `src/core/cs2NewsDigest.ts`.

use std::sync::{Arc, LazyLock};

use chrono::{DateTime, Datelike, Duration as ChronoDuration, Timelike, Utc};
use regex::Regex;

use sr_core::domain::{
    BoxError, BoxFuture, LeagueCode, NewsCategory, NewsStreamKey, TeamSubscription,
};
use sr_core::embed::{Embed, EmbedBuilder, EmbedField};
use sr_core::embed_chunker::{chunk_field_lines, paginate_embed_fields, DISCORD_FIELD_VALUE_MAX};
use sr_core::http::HttpFetchError;
use sr_core::league_branding::CS2_BRANDING;
use sr_core::news_batch::{
    fetch_team_batch, get_stream_report_window, sort_by_published_at_desc, NewsFilter,
    NewsReportMode, NewsStore, NewsStreamLogger, SkipReason,
};
use sr_core::news_dedup::{NewsReportWindow, SEEN_NEWS_RETENTION_DAYS};
use sr_core::xml::format_iso_ms;
use sr_db::{
    MatchRepository, NewsRepository, SeenNewsEntry, SettingsRepository, SubscriptionRepository,
};

use crate::news_provider::{
    fetch_cs2_google_news_rss, fetch_cs2_hltv_rss, fetch_cs2_league_roster_news_rss,
    filter_cs2_news_for_team, is_confirmed_cs2_roster_move, Cs2NewsItem, Cs2NewsSource,
};

const MAX_ITEMS_PER_TEAM: usize = 5;

static SERIES_SCORE_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b\d+\s*[-–:]\s*\d+\b").expect("regex"));
static MATCH_RESULT_VERB_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(beats?|defeats?|sweeps?|wins?\s+over|eliminates?|advances?\s+past)\b")
        .expect("regex")
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cs2NewsDigestTeamSection {
    pub team_id: String,
    pub team_name: String,
    pub spoiler_shield_active: bool,
    pub items: Vec<Cs2NewsItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cs2NewsDigestPayload {
    pub generated_at: DateTime<Utc>,
    pub window_start: Option<DateTime<Utc>>,
    pub sections: Vec<Cs2NewsDigestTeamSection>,
    pub league_items: Vec<Cs2NewsItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cs2NewsDigestRunResult {
    pub sent: bool,
    pub channel_id: Option<String>,
    pub item_count: usize,
}

pub trait EmbedDispatcher: Send + Sync {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<String, BoxError>>;
}

pub trait Cs2HealthWatchdog: Send + Sync {
    fn record_success(&self, provider_name: &str);
    fn record_failure<'a>(
        &'a self,
        provider_name: &'a str,
        err: &'a HttpFetchError,
    ) -> BoxFuture<'a, ()>;
}

pub type FetchHltvFn =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<Cs2NewsItem>, HttpFetchError>> + Send + Sync>;
pub type FetchGoogleNewsFn = Arc<
    dyn Fn(String) -> BoxFuture<'static, Result<Vec<Cs2NewsItem>, HttpFetchError>> + Send + Sync,
>;
pub type FetchLeagueRosterNewsFn =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<Cs2NewsItem>, HttpFetchError>> + Send + Sync>;
pub type NowProviderFn = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

pub struct Cs2NewsDigestDeps {
    pub guild_id: String,
    pub sub_repo: SubscriptionRepository,
    pub match_repo: MatchRepository,
    pub settings_repo: SettingsRepository,
    pub news_repo: NewsRepository,
    pub dispatcher: Arc<dyn EmbedDispatcher>,
    pub watchdog: Option<Arc<dyn Cs2HealthWatchdog>>,
    pub fetch_hltv_rss: Option<FetchHltvFn>,
    pub fetch_google_news: Option<FetchGoogleNewsFn>,
    pub fetch_league_roster_news: Option<FetchLeagueRosterNewsFn>,
    pub now_provider: Option<NowProviderFn>,
}

struct NewsRepoStore<'a>(&'a NewsRepository);

impl NewsStore for NewsRepoStore<'_> {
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
    let hkt = now + ChronoDuration::hours(8);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02} HKT",
        hkt.year(),
        hkt.month(),
        hkt.day(),
        hkt.hour(),
        hkt.minute()
    )
}

pub fn apply_cs2_news_spoiler_shield(headline: &str, has_recent_match: bool) -> String {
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

fn format_news_line(item: &Cs2NewsItem, spoiler_shield_active: bool) -> String {
    let tag = match item.source {
        Cs2NewsSource::HltvRss => "[HLTV]",
        Cs2NewsSource::GoogleNews => "[News]",
    };
    let safe_headline = apply_cs2_news_spoiler_shield(&item.headline, spoiler_shield_active);
    match item.url.as_deref() {
        Some(url) if !url.is_empty() => format!("• **{tag}** {safe_headline} ([link]({url}))"),
        _ => format!("• **{tag}** {safe_headline}"),
    }
}

fn build_section_fields(sections: &[Cs2NewsDigestTeamSection]) -> Vec<EmbedField> {
    let mut fields = Vec::new();
    for section in sections {
        let lines: Vec<String> = section
            .items
            .iter()
            .map(|item| format_news_line(item, section.spoiler_shield_active))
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

pub fn build_cs2_news_digest_embeds(payload: &Cs2NewsDigestPayload) -> Vec<Embed> {
    let branding = &CS2_BRANDING;
    let fields = build_section_fields(&payload.sections);
    let ts_label = format_hkt_timestamp_label(payload.generated_at);
    let window_label = match payload.window_start {
        Some(start) => format!("{} → {ts_label}", format_hkt_timestamp_label(start)),
        None => ts_label,
    };
    let generated_iso = format_iso_ms(payload.generated_at.timestamp_millis());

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
                    "{} [CS2] Scheduled Digest — Team News & RSS{page_suffix}",
                    branding.emoji
                ))
                .description(format!(
                    "Scheduled update ({window_label}). Headlines within 24h of a match are spoiler-shielded."
                ))
                .footer("CS2 Esports • Digest • 09:00 & 21:00 HKT")
                .timestamp(generated_iso.clone())
        },
        &fields,
    )
    .into_iter()
    .map(EmbedBuilder::build)
    .collect()
}

pub fn build_cs2_roster_watch_embeds(payload: &Cs2NewsDigestPayload) -> Vec<Embed> {
    let branding = &CS2_BRANDING;
    let mut fields = build_section_fields(&payload.sections);
    if !payload.league_items.is_empty() {
        let lines: Vec<String> = payload
            .league_items
            .iter()
            .map(|item| format_news_line(item, false))
            .collect();
        for (idx, value) in chunk_field_lines(&lines, DISCORD_FIELD_VALUE_MAX)
            .into_iter()
            .enumerate()
        {
            let name = if idx == 0 {
                "CS2 — Confirmed Moves".to_owned()
            } else {
                "CS2 — Confirmed Moves (cont.)".to_owned()
            };
            fields.push(EmbedField::new(name, value));
        }
    }

    let ts_label = format_hkt_timestamp_label(payload.generated_at);
    let window_label = match payload.window_start {
        Some(start) => format!("{} → {ts_label}", format_hkt_timestamp_label(start)),
        None => ts_label,
    };
    let generated_iso = format_iso_ms(payload.generated_at.timestamp_millis());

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
                    "{} [CS2] Confirmed Roster Moves & Signings{page_suffix}",
                    branding.emoji
                ))
                .description(format!("Hourly confirmed-facts update ({window_label})."))
                .footer("CS2 Esports • Hourly Roster Watch")
                .timestamp(generated_iso.clone())
        },
        &fields,
    )
    .into_iter()
    .map(EmbedBuilder::build)
    .collect()
}

struct PendingSeenItem {
    item_keys: Vec<String>,
    published_at: String,
}

struct CollectedSections {
    sections: Vec<Cs2NewsDigestTeamSection>,
    league_items: Vec<Cs2NewsItem>,
    items_to_mark: Vec<PendingSeenItem>,
    fetch_succeeded: bool,
}

async fn collect_cs2_team_sections(
    deps: &Cs2NewsDigestDeps,
    subs: &[TeamSubscription],
    facts_only: bool,
    window: &NewsReportWindow,
) -> CollectedSections {
    let should_fetch_league =
        facts_only && (deps.fetch_league_roster_news.is_some() || deps.fetch_google_news.is_none());

    let hltv_fut = async {
        let res = match &deps.fetch_hltv_rss {
            Some(f) => f().await,
            None => fetch_cs2_hltv_rss(30).await,
        };
        match res {
            Ok(items) => {
                if let Some(ref wd) = deps.watchdog {
                    wd.record_success("cs2-hltv-rss");
                }
                (items, true)
            }
            Err(err) => {
                tracing::warn!(err = %err, "Failed fetching HLTV RSS feed");
                if let Some(ref wd) = deps.watchdog {
                    wd.record_failure("cs2-hltv-rss", &err).await;
                }
                (Vec::new(), false)
            }
        }
    };

    let fetch_google_override = deps.fetch_google_news.clone();
    let gnews_batch_fut = fetch_team_batch(subs, move |sub, _| {
        let override_fn = fetch_google_override.clone();
        async move {
            let team_name = sub.canonical_name;
            let team_id = sub.external_team_id;
            let res = match override_fn {
                Some(f) => f(team_name).await,
                None => fetch_cs2_google_news_rss(&team_name, 20).await,
            };
            match res {
                Ok(items) => Ok(items),
                Err(err) => {
                    tracing::warn!(err = %err, teamId = %team_id, "Failed fetching CS2 Google News RSS");
                    Err(err)
                }
            }
        }
    });

    let league_override = deps.fetch_league_roster_news.clone();
    let league_fut = async {
        if !should_fetch_league {
            return None;
        }
        let res = match league_override {
            Some(f) => f().await,
            None => fetch_cs2_league_roster_news_rss(30).await,
        };
        match res {
            Ok(items) => Some(Ok(items)),
            Err(err) => {
                tracing::warn!(err = %err, "Failed fetching league-wide CS2 roster Google News RSS");
                Some(Err(err))
            }
        }
    };

    let ((hltv_items, hltv_success), per_sub_google, league_res) =
        tokio::join!(hltv_fut, gnews_batch_fut, league_fut);

    let mut gnews_success_count = 0usize;
    let mut gnews_last_err: Option<HttpFetchError> = None;
    let mut per_sub_items: Vec<Vec<Cs2NewsItem>> = Vec::with_capacity(per_sub_google.len());
    for res in per_sub_google {
        match res {
            Ok(items) => {
                gnews_success_count += 1;
                per_sub_items.push(items);
            }
            Err(err) => {
                gnews_last_err = Some(err);
                per_sub_items.push(Vec::new());
            }
        }
    }

    let league_google_raw = match league_res {
        Some(Ok(items)) => {
            gnews_success_count += 1;
            items
        }
        Some(Err(err)) => {
            gnews_last_err = Some(err);
            Vec::new()
        }
        None => Vec::new(),
    };

    if gnews_success_count > 0 {
        if let Some(ref wd) = deps.watchdog {
            wd.record_success("cs2-google-news-rss");
        }
    } else if let Some(ref err) = gnews_last_err {
        if let Some(ref wd) = deps.watchdog {
            wd.record_failure("cs2-google-news-rss", err).await;
        }
    }

    let store = NewsRepoStore(&deps.news_repo);
    let mut filter = NewsFilter::new(LeagueCode::Cs2, &store, *window);
    let now = DateTime::<Utc>::from_timestamp_millis(window.end_ms).unwrap_or_else(Utc::now);

    let mut sections = Vec::new();
    let mut items_to_mark = Vec::new();

    for (i, sub) in subs.iter().enumerate() {
        let spoiler_shield_active = if facts_only {
            false
        } else {
            deps.match_repo
                .has_recent_match_within_hours(LeagueCode::Cs2, &sub.external_team_id, 24.0, now)
                .unwrap_or(false)
        };

        let mut combined_raw = filter_cs2_news_for_team(&hltv_items, &sub.canonical_name, &[]);
        if let Some(g_items) = per_sub_items.get(i) {
            combined_raw.extend(g_items.iter().cloned());
        }
        let sorted = sort_by_published_at_desc(&combined_raw);
        let filtered: Vec<Cs2NewsItem> = if facts_only {
            sorted
                .into_iter()
                .filter(|item| is_confirmed_cs2_roster_move(&item.headline))
                .collect()
        } else {
            sorted
        };

        let mut unseen = Vec::new();
        for item in filtered {
            if unseen.len() >= MAX_ITEMS_PER_TEAM {
                break;
            }
            if let Some(keys) = filter.filter_item(
                &item.item_key,
                item.url.as_deref(),
                &item.published_at,
                &item.headline,
            ) {
                items_to_mark.push(PendingSeenItem {
                    item_keys: keys,
                    published_at: item.published_at.clone(),
                });
                unseen.push(item);
            }
        }

        if !unseen.is_empty() {
            sections.push(Cs2NewsDigestTeamSection {
                team_id: sub.external_team_id.clone(),
                team_name: sub.canonical_name.clone(),
                spoiler_shield_active,
                items: unseen,
            });
        }
    }

    let mut league_items = Vec::new();
    if facts_only {
        let league_raw: Vec<Cs2NewsItem> = hltv_items
            .into_iter()
            .chain(league_google_raw)
            .filter(|item| is_confirmed_cs2_roster_move(&item.headline))
            .collect();
        for item in sort_by_published_at_desc(&league_raw) {
            if let Some(keys) = filter.filter_item(
                &item.item_key,
                item.url.as_deref(),
                &item.published_at,
                &item.headline,
            ) {
                items_to_mark.push(PendingSeenItem {
                    item_keys: keys,
                    published_at: item.published_at.clone(),
                });
                league_items.push(item);
            }
        }
    }

    CollectedSections {
        sections,
        league_items,
        items_to_mark,
        fetch_succeeded: hltv_success || gnews_success_count > 0,
    }
}

pub async fn run_cs2_news_digest(
    deps: &Cs2NewsDigestDeps,
) -> Result<Cs2NewsDigestRunResult, BoxError> {
    run_cs2_batch(deps, false).await
}

pub async fn run_cs2_roster_watch(
    deps: &Cs2NewsDigestDeps,
) -> Result<Cs2NewsDigestRunResult, BoxError> {
    run_cs2_batch(deps, true).await
}

async fn run_cs2_batch(
    deps: &Cs2NewsDigestDeps,
    facts_only: bool,
) -> Result<Cs2NewsDigestRunResult, BoxError> {
    let now = deps
        .now_provider
        .as_ref()
        .map(|f| f())
        .unwrap_or_else(Utc::now);
    let stream_key = if facts_only {
        NewsStreamKey::Cs2RosterWatch
    } else {
        NewsStreamKey::Cs2Digest
    };
    let label = if facts_only {
        "hourly CS2 confirmed roster watch"
    } else {
        "scheduled CS2 news digest"
    };
    let logger = NewsStreamLogger::new(&deps.guild_id, LeagueCode::Cs2, stream_key, label);

    let subs = deps
        .sub_repo
        .list_subscriptions(&deps.guild_id, Some(LeagueCode::Cs2))?;
    if subs.is_empty() {
        logger.skipped(SkipReason::NoTrackedTeams, 0);
        return Ok(Cs2NewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    }

    let Some(channel_id) = deps
        .settings_repo
        .resolve_news_channel(&deps.guild_id, Some(LeagueCode::Cs2))?
    else {
        logger.skipped(SkipReason::NoTargetChannel, subs.len());
        return Ok(Cs2NewsDigestRunResult {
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
    let store = NewsRepoStore(&deps.news_repo);
    let window = get_stream_report_window(
        &store,
        &deps.guild_id,
        stream_key,
        mode,
        now.timestamp_millis(),
    );
    let collected = collect_cs2_team_sections(deps, &subs, facts_only, &window).await;

    if collected.items_to_mark.is_empty() {
        if collected.fetch_succeeded {
            deps.news_repo
                .record_report_run(&deps.guild_id, stream_key, now, false)?;
        }
        deps.news_repo
            .prune_older_than_days(SEEN_NEWS_RETENTION_DAYS, now)?;
        logger.completed(
            subs.len(),
            &channel_id,
            window,
            false,
            0,
            0,
            collected.fetch_succeeded,
        );
        return Ok(Cs2NewsDigestRunResult {
            sent: false,
            channel_id: Some(channel_id),
            item_count: 0,
        });
    }

    let payload = Cs2NewsDigestPayload {
        generated_at: now,
        window_start: DateTime::<Utc>::from_timestamp_millis(window.start_ms),
        sections: collected.sections,
        league_items: if facts_only {
            collected.league_items
        } else {
            Vec::new()
        },
    };
    let embeds = if facts_only {
        build_cs2_roster_watch_embeds(&payload)
    } else {
        build_cs2_news_digest_embeds(&payload)
    };
    let embed_count = embeds.len();
    for embed in embeds {
        deps.dispatcher.send_embed(&channel_id, embed).await?;
    }

    let category = if facts_only {
        NewsCategory::Cs2Roster
    } else {
        NewsCategory::Cs2News
    };
    let entries: Vec<SeenNewsEntry> = collected
        .items_to_mark
        .iter()
        .map(|item| SeenNewsEntry {
            item_keys: item.item_keys.clone(),
            category,
            published_at: item.published_at.clone(),
        })
        .collect();
    let item_count = entries.len();
    deps.news_repo.mark_seen_many(&entries, now)?;
    deps.news_repo
        .record_report_run(&deps.guild_id, stream_key, now, true)?;
    deps.news_repo
        .prune_older_than_days(SEEN_NEWS_RETENTION_DAYS, now)?;

    logger.completed(
        subs.len(),
        &channel_id,
        window,
        true,
        item_count,
        embed_count,
        true,
    );

    Ok(Cs2NewsDigestRunResult {
        sent: true,
        channel_id: Some(channel_id),
        item_count,
    })
}
