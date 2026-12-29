//! NBA scheduled news digest and hourly trade watch matching `src/core/nbaNewsDigest.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use regex::Regex;
use sr_core::domain::{
    BoxError, BoxFuture, LeagueCode, NewsCategory, NewsStreamKey, TeamSubscription,
};
use sr_core::embed::{Embed, EmbedBuilder, EmbedField};
use sr_core::embed_chunker::{
    chunk_field_lines, fit_lines_within_single_field, paginate_embed_fields,
    DISCORD_FIELD_VALUE_MAX,
};
use sr_core::http::default_http_client;
use sr_core::league_branding::NBA_BRANDING;
use sr_core::news_batch::{
    fetch_team_batch, get_stream_report_window, sort_by_published_at_desc, NewsFilter,
    NewsReportMode, NewsStore, NewsStreamLogger, SkipReason,
};
use sr_core::news_dedup::{
    build_transaction_clause_keys, deduplicate_nba_transactions, is_within_report_window,
    NewsReportWindow, MAX_NEWS_AGE_DAYS, NBA_TRANSACTION_WINDOW_HOURS, SEEN_NEWS_RETENTION_DAYS,
};
use sr_db::{
    MatchRepository, NewsRepository, SeenNewsEntry, SettingsRepository, SubscriptionRepository,
};

use crate::news_provider::{
    fetch_nba_referee_rss, fetch_nba_shams_breaking_news, fetch_nba_team_news,
    fetch_nba_transactions, NbaRefereeRssItem, NbaShamsBreakingItem, NbaTeamNewsItem,
    NbaTransactionItem,
};

const MAX_ITEMS_PER_TEAM: usize = 5;
const MAX_L2M_ITEMS: usize = 3;

static EXPLICIT_SCORE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b\d{2,3}\s*[-–:]\s*\d{2,3}\b").expect("valid regex"));
static SHAMS_BYLINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)shams\s+charania").expect("valid regex"));

/// Generic embed dispatcher implemented by `sr-bot` (or test fakes).
pub trait NewsDispatcher: Send + Sync {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>>;
}

pub type TeamNewsFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<Vec<NbaTeamNewsItem>, BoxError>> + Send + Sync>;
pub type RefereeRssFetcher =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<NbaRefereeRssItem>, BoxError>> + Send + Sync>;
pub type ShamsBreakingFetcher =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<NbaShamsBreakingItem>, BoxError>> + Send + Sync>;
pub type TransactionsFetcher =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<NbaTransactionItem>, BoxError>> + Send + Sync>;
pub type NowProvider = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

struct RepoNewsStore<'a>(&'a NewsRepository);

impl NewsStore for RepoNewsStore<'_> {
    fn get_last_reported_at(&self, guild_id: &str, stream_key: NewsStreamKey) -> Option<String> {
        match self.0.get_report_state(guild_id, stream_key) {
            Ok(Some(state)) => state.last_reported_at,
            Ok(None) => None,
            Err(err) => {
                tracing::warn!(%err, guild_id, stream_key = stream_key.as_str(), "Failed loading news report state");
                None
            }
        }
    }

    fn has_seen(&self, item_key: &str) -> bool {
        match self.0.has_seen(item_key) {
            Ok(seen) => seen,
            Err(err) => {
                tracing::warn!(%err, item_key, "Failed checking seen_news_items");
                false
            }
        }
    }

    fn has_seen_any(&self, item_keys: &[String], start: usize) -> bool {
        match self.0.has_seen_any(item_keys, start) {
            Ok(seen) => seen,
            Err(err) => {
                tracing::warn!(%err, "Failed checking seen_news_items batch");
                false
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbaNewsDigestTeamSection {
    pub team_id: String,
    pub team_name: String,
    pub spoiler_shield_active: bool,
    pub transactions: Vec<NbaTransactionItem>,
    pub news: Vec<NbaTeamNewsItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbaRefereeReportEntry {
    pub item: NbaRefereeRssItem,
    pub spoiler_shield_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbaNewsDigestPayload {
    pub generated_at: DateTime<Utc>,
    pub window_start: Option<DateTime<Utc>>,
    pub sections: Vec<NbaNewsDigestTeamSection>,
    pub referee_reports: Vec<NbaRefereeReportEntry>,
}

pub struct NbaNewsDigestDeps<'a> {
    pub guild_id: &'a str,
    pub sub_repo: &'a SubscriptionRepository,
    pub match_repo: &'a MatchRepository,
    pub settings_repo: &'a SettingsRepository,
    pub news_repo: &'a NewsRepository,
    pub dispatcher: &'a dyn NewsDispatcher,
    pub fetch_transactions: Option<TransactionsFetcher>,
    pub fetch_team_news: Option<TeamNewsFetcher>,
    pub fetch_referee_rss: Option<RefereeRssFetcher>,
    pub now_provider: Option<NowProvider>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbaNewsDigestRunResult {
    pub sent: bool,
    pub channel_id: Option<String>,
    pub item_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbaTradeWatchTeamGroup {
    pub team_name: String,
    pub transactions: Vec<NbaTransactionItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbaTradeWatchPayload {
    pub generated_at: DateTime<Utc>,
    pub window_start: Option<DateTime<Utc>>,
    pub shams_deals: Vec<NbaShamsBreakingItem>,
    pub team_transactions: Vec<NbaTradeWatchTeamGroup>,
    pub league_transactions: Vec<NbaTransactionItem>,
}

pub struct NbaTradeWatchDeps<'a> {
    pub guild_id: &'a str,
    pub sub_repo: &'a SubscriptionRepository,
    pub settings_repo: &'a SettingsRepository,
    pub news_repo: &'a NewsRepository,
    pub dispatcher: &'a dyn NewsDispatcher,
    pub fetch_shams_breaking: Option<ShamsBreakingFetcher>,
    pub fetch_transactions: Option<TransactionsFetcher>,
    pub now_provider: Option<NowProvider>,
}

pub fn apply_news_spoiler_shield(headline: &str, has_recent_match: bool) -> String {
    let clean = if headline.contains("||") {
        headline.replace("||", "").trim().to_owned()
    } else {
        headline.trim().to_owned()
    };
    if clean.is_empty() {
        return clean;
    }
    let has_explicit_score = EXPLICIT_SCORE_RE.is_match(&clean);
    if has_recent_match || has_explicit_score {
        format!("||{clean}||")
    } else {
        clean
    }
}

pub fn format_hkt_timestamp_label(now: DateTime<Utc>) -> String {
    let hkt = now + Duration::hours(8);
    format!("{} HKT", hkt.format("%Y-%m-%d %H:%M"))
}

pub fn build_nba_news_digest_embeds(payload: &NbaNewsDigestPayload) -> Vec<EmbedBuilder> {
    let mut fields: Vec<EmbedField> = Vec::new();

    for section in &payload.sections {
        let mut lines: Vec<String> =
            Vec::with_capacity(section.transactions.len() + section.news.len());
        for tx in &section.transactions {
            let safe_desc = apply_news_spoiler_shield(&tx.description, false);
            lines.push(format!("• **[Trade/Roster]** {safe_desc}"));
        }
        for article in &section.news {
            let safe_headline =
                apply_news_spoiler_shield(&article.headline, section.spoiler_shield_active);
            match &article.url {
                Some(url) => lines.push(format!("• {safe_headline} ([link]({url}))")),
                None => lines.push(format!("• {safe_headline}")),
            }
        }
        if lines.is_empty() {
            continue;
        }

        let base_name = if section.spoiler_shield_active {
            format!("{} (24h Spoiler Shield)", section.team_name)
        } else {
            section.team_name.clone()
        };
        let chunks = chunk_field_lines(&lines, DISCORD_FIELD_VALUE_MAX);
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let name = if idx == 0 {
                base_name.clone()
            } else {
                format!("{} (cont.)", section.team_name)
            };
            fields.push(EmbedField::new(name, chunk));
        }
    }

    if !payload.referee_reports.is_empty() {
        let ref_lines: Vec<String> = payload
            .referee_reports
            .iter()
            .map(|entry| {
                let safe_title =
                    apply_news_spoiler_shield(&entry.item.title, entry.spoiler_shield_active);
                match &entry.item.url {
                    Some(url) => format!("• {safe_title} ([link]({url}))"),
                    None => format!("• {safe_title}"),
                }
            })
            .collect();
        let fitted = fit_lines_within_single_field(&ref_lines, DISCORD_FIELD_VALUE_MAX);
        if !fitted.is_empty() {
            fields.push(EmbedField::new(
                "Referee & Last Two Minute (L2M) Reports",
                fitted,
            ));
        }
    }

    let ts_label = format_hkt_timestamp_label(payload.generated_at);
    let window_label = match payload.window_start {
        Some(start) => format!("{} → {ts_label}", format_hkt_timestamp_label(start)),
        None => ts_label,
    };
    let timestamp_iso = payload
        .generated_at
        .to_rfc3339_opts(SecondsFormat::Millis, true);

    paginate_embed_fields(
        |page_index| {
            let page_suffix = if page_index > 0 {
                format!(" (Page {})", page_index + 1)
            } else {
                String::new()
            };
            EmbedBuilder::new()
                .color(NBA_BRANDING.color)
                .author(NBA_BRANDING.news_author_text)
                .title(format!(
                    "{} [NBA] Scheduled Digest — Team News & L2M Reports{page_suffix}",
                    NBA_BRANDING.emoji
                ))
                .description(format!(
                    "Scheduled update ({window_label}). Articles within 24h of tipoff are spoiler-shielded."
                ))
                .footer("NBA • Basketball Digest • 09:00 & 21:00 HKT")
                .timestamp(timestamp_iso.clone())
        },
        &fields,
    )
}

pub fn build_nba_news_digest_embed(payload: &NbaNewsDigestPayload) -> EmbedBuilder {
    build_nba_news_digest_embeds(payload)
        .into_iter()
        .next()
        .expect("paginate_embed_fields always returns at least one embed")
}

pub fn build_nba_trade_watch_embeds(payload: &NbaTradeWatchPayload) -> Vec<EmbedBuilder> {
    let mut fields: Vec<EmbedField> = Vec::new();

    if !payload.shams_deals.is_empty() {
        let only_shams = payload
            .shams_deals
            .iter()
            .all(|deal| SHAMS_BYLINE_RE.is_match(&deal.byline));
        let base_name = if only_shams {
            "Shams Charania (ESPN)"
        } else {
            "Breaking News (ESPN)"
        };
        let lines: Vec<String> = payload
            .shams_deals
            .iter()
            .map(|deal| {
                let safe_headline = apply_news_spoiler_shield(&deal.headline, false);
                match &deal.url {
                    Some(url) => format!("• {safe_headline} ([link]({url}))"),
                    None => format!("• {safe_headline}"),
                }
            })
            .collect();
        let chunks = chunk_field_lines(&lines, DISCORD_FIELD_VALUE_MAX);
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let name = if idx == 0 {
                base_name.to_owned()
            } else {
                format!("{base_name} (cont.)")
            };
            fields.push(EmbedField::new(name, chunk));
        }
    }

    for group in &payload.team_transactions {
        if group.transactions.is_empty() {
            continue;
        }
        let lines: Vec<String> = group
            .transactions
            .iter()
            .map(|tx| format!("• {}", apply_news_spoiler_shield(&tx.description, false)))
            .collect();
        let chunks = chunk_field_lines(&lines, DISCORD_FIELD_VALUE_MAX);
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let name = if idx == 0 {
                format!("{} — Official Transactions", group.team_name)
            } else {
                format!("{} (cont.)", group.team_name)
            };
            fields.push(EmbedField::new(name, chunk));
        }
    }

    if !payload.league_transactions.is_empty() {
        let lines: Vec<String> = payload
            .league_transactions
            .iter()
            .map(|tx| {
                let safe_desc = apply_news_spoiler_shield(&tx.description, false);
                let label = if !tx.team_abbrev.is_empty() && tx.team_abbrev != "NBA" {
                    Some(tx.team_abbrev.as_str())
                } else if !tx.team_name.is_empty() && tx.team_name != "NBA" {
                    Some(tx.team_name.as_str())
                } else {
                    None
                };
                match label {
                    Some(lbl) => format!("• **{lbl}** — {safe_desc}"),
                    None => format!("• {safe_desc}"),
                }
            })
            .collect();
        let chunks = chunk_field_lines(&lines, DISCORD_FIELD_VALUE_MAX);
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let name = if idx == 0 {
                "League — Official Transactions".to_owned()
            } else {
                "League — Official Transactions (cont.)".to_owned()
            };
            fields.push(EmbedField::new(name, chunk));
        }
    }

    let ts_label = format_hkt_timestamp_label(payload.generated_at);
    let window_label = match payload.window_start {
        Some(start) => format!("{} → {ts_label}", format_hkt_timestamp_label(start)),
        None => ts_label,
    };
    let timestamp_iso = payload
        .generated_at
        .to_rfc3339_opts(SecondsFormat::Millis, true);

    paginate_embed_fields(
        |page_index| {
            let page_suffix = if page_index > 0 {
                format!(" (Page {})", page_index + 1)
            } else {
                String::new()
            };
            EmbedBuilder::new()
                .color(NBA_BRANDING.color)
                .author(NBA_BRANDING.news_author_text)
                .title(format!(
                    "{} [NBA] Confirmed Trades & Signings{page_suffix}",
                    NBA_BRANDING.emoji
                ))
                .description(format!("Hourly confirmed-facts update ({window_label})."))
                .footer("NBA • Hourly Trade & Signing Watch (ESPN)")
                .timestamp(timestamp_iso.clone())
        },
        &fields,
    )
}

struct SubscribedTeamTerms {
    full_name: String,
    short_name: String,
}

fn build_subscribed_team_terms(subs: &[TeamSubscription]) -> Vec<SubscribedTeamTerms> {
    subs.iter()
        .map(|sub| {
            let full_name = sub.canonical_name.to_lowercase();
            let short_name = full_name
                .split_whitespace()
                .last()
                .unwrap_or(&full_name)
                .to_owned();
            SubscribedTeamTerms {
                full_name,
                short_name,
            }
        })
        .collect()
}

fn matches_any_subscribed_team(title: &str, team_terms: &[SubscribedTeamTerms]) -> bool {
    let lower_title = title.to_lowercase();
    team_terms
        .iter()
        .any(|t| lower_title.contains(&t.full_name) || lower_title.contains(&t.short_name))
}

pub async fn run_nba_news_digest(
    deps: NbaNewsDigestDeps<'_>,
) -> Result<NbaNewsDigestRunResult, BoxError> {
    let now = deps.now_provider.as_ref().map_or_else(Utc::now, |f| f());
    let log_result = NewsStreamLogger::new(
        deps.guild_id,
        LeagueCode::Nba,
        NewsStreamKey::NbaDigest,
        "scheduled NBA news digest",
    );

    let subs = deps
        .sub_repo
        .list_subscriptions(deps.guild_id, Some(LeagueCode::Nba))?;
    if subs.is_empty() {
        log_result.skipped(SkipReason::NoTrackedTeams, 0);
        return Ok(NbaNewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    }

    let Some(channel_id) = deps
        .settings_repo
        .resolve_news_channel(deps.guild_id, Some(LeagueCode::Nba))?
    else {
        log_result.skipped(SkipReason::NoTargetChannel, subs.len());
        return Ok(NbaNewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    };

    let store = RepoNewsStore(deps.news_repo);
    let window = get_stream_report_window(
        &store,
        deps.guild_id,
        NewsStreamKey::NbaDigest,
        NewsReportMode::Digest,
        now.timestamp_millis(),
    );

    let fetch_news: TeamNewsFetcher = deps.fetch_team_news.unwrap_or_else(|| {
        Arc::new(|team_id: String| {
            Box::pin(async move { fetch_nba_team_news(&team_id, 10, default_http_client()).await })
        })
    });
    let fetch_rss: RefereeRssFetcher = deps.fetch_referee_rss.unwrap_or_else(|| {
        Arc::new(|| Box::pin(async move { fetch_nba_referee_rss(default_http_client()).await }))
    });

    let (team_news_results, rss_result) = tokio::join!(
        fetch_team_batch(&subs, |sub, _idx| {
            let fetch_news = Arc::clone(&fetch_news);
            let team_id = sub.external_team_id;
            async move {
                match fetch_news(team_id.clone()).await {
                    Ok(items) => (true, items),
                    Err(err) => {
                        tracing::warn!(%err, team_id = %team_id, "Failed fetching NBA team news");
                        (false, Vec::new())
                    }
                }
            }
        }),
        async move {
            match fetch_rss().await {
                Ok(items) => (true, items),
                Err(err) => {
                    tracing::warn!(%err, "Failed fetching NBA L2M Google News RSS");
                    (false, Vec::new())
                }
            }
        }
    );

    let mut fetch_succeeded = rss_result.0;
    let rss_items = rss_result.1;
    for (ok, _) in &team_news_results {
        fetch_succeeded |= *ok;
    }

    let mut recent_match_by_team_id: HashMap<&str, bool> = HashMap::with_capacity(subs.len());
    let mut recent_any_subscribed = false;
    for sub in &subs {
        let has_recent = deps.match_repo.has_recent_match_within_hours(
            LeagueCode::Nba,
            &sub.external_team_id,
            24.0,
            now,
        )?;
        recent_any_subscribed |= has_recent;
        recent_match_by_team_id.insert(sub.external_team_id.as_str(), has_recent);
    }

    let mut sections = Vec::new();
    let mut filter = NewsFilter::new(LeagueCode::Nba, &store, window);
    let mut items_to_mark: Vec<SeenNewsEntry> = Vec::new();

    for (sub, (_, raw_team_news)) in subs.iter().zip(team_news_results) {
        let recent_match = recent_match_by_team_id
            .get(sub.external_team_id.as_str())
            .copied()
            .unwrap_or(false);
        let team_news = sort_by_published_at_desc(&raw_team_news);
        let mut unseen_news = Vec::new();

        for article in team_news {
            if unseen_news.len() >= MAX_ITEMS_PER_TEAM {
                break;
            }
            let Some(keys) = filter.filter_item(
                &article.item_key,
                article.url.as_deref(),
                &article.published_at,
                &article.headline,
            ) else {
                continue;
            };
            items_to_mark.push(SeenNewsEntry {
                item_keys: keys,
                category: NewsCategory::TeamNews,
                published_at: article.published_at.clone(),
            });
            unseen_news.push(article);
        }

        if unseen_news.is_empty() {
            continue;
        }

        sections.push(NbaNewsDigestTeamSection {
            team_id: sub.external_team_id.clone(),
            team_name: sub.canonical_name.clone(),
            spoiler_shield_active: recent_match,
            transactions: Vec::new(),
            news: unseen_news,
        });
    }

    let subscribed_terms = build_subscribed_team_terms(&subs);
    let mut referee_reports = Vec::new();

    for item in rss_items {
        if referee_reports.len() >= MAX_L2M_ITEMS {
            break;
        }
        let Some(keys) = filter.filter_item(
            &item.item_key,
            item.url.as_deref(),
            &item.published_at,
            &item.title,
        ) else {
            continue;
        };
        let spoiler_shield_active =
            recent_any_subscribed || matches_any_subscribed_team(&item.title, &subscribed_terms);
        items_to_mark.push(SeenNewsEntry {
            item_keys: keys,
            category: NewsCategory::RefereeL2m,
            published_at: item.published_at.clone(),
        });
        referee_reports.push(NbaRefereeReportEntry {
            item,
            spoiler_shield_active,
        });
    }

    if items_to_mark.is_empty() {
        if fetch_succeeded {
            deps.news_repo.record_report_run(
                deps.guild_id,
                NewsStreamKey::NbaDigest,
                now,
                false,
            )?;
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
            fetch_succeeded,
        );
        return Ok(NbaNewsDigestRunResult {
            sent: false,
            channel_id: Some(channel_id),
            item_count: 0,
        });
    }

    let embeds = build_nba_news_digest_embeds(&NbaNewsDigestPayload {
        generated_at: now,
        window_start: DateTime::from_timestamp_millis(window.start_ms),
        sections,
        referee_reports,
    });
    let embed_count = embeds.len();
    for embed in embeds {
        deps.dispatcher
            .send_embed(&channel_id, embed.build())
            .await?;
    }

    let item_count = items_to_mark.len();
    deps.news_repo.mark_seen_many(&items_to_mark, now)?;
    deps.news_repo
        .record_report_run(deps.guild_id, NewsStreamKey::NbaDigest, now, true)?;
    deps.news_repo
        .prune_older_than_days(SEEN_NEWS_RETENTION_DAYS, now)?;

    log_result.completed(
        subs.len(),
        &channel_id,
        window,
        true,
        item_count,
        embed_count,
        fetch_succeeded,
    );

    Ok(NbaNewsDigestRunResult {
        sent: true,
        channel_id: Some(channel_id),
        item_count,
    })
}

pub async fn run_nba_trade_watch(
    deps: NbaTradeWatchDeps<'_>,
) -> Result<NbaNewsDigestRunResult, BoxError> {
    let now = deps.now_provider.as_ref().map_or_else(Utc::now, |f| f());
    let log_result = NewsStreamLogger::new(
        deps.guild_id,
        LeagueCode::Nba,
        NewsStreamKey::NbaTradeWatch,
        "hourly NBA confirmed trade & signing watch",
    );

    let subs = deps
        .sub_repo
        .list_subscriptions(deps.guild_id, Some(LeagueCode::Nba))?;
    if subs.is_empty() {
        log_result.skipped(SkipReason::NoTrackedTeams, 0);
        return Ok(NbaNewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    }

    let Some(channel_id) = deps
        .settings_repo
        .resolve_news_channel(deps.guild_id, Some(LeagueCode::Nba))?
    else {
        log_result.skipped(SkipReason::NoTargetChannel, subs.len());
        return Ok(NbaNewsDigestRunResult {
            sent: false,
            channel_id: None,
            item_count: 0,
        });
    };

    let store = RepoNewsStore(deps.news_repo);
    let window = get_stream_report_window(
        &store,
        deps.guild_id,
        NewsStreamKey::NbaTradeWatch,
        NewsReportMode::HourlyWatch,
        now.timestamp_millis(),
    );

    let fetch_shams: ShamsBreakingFetcher = deps.fetch_shams_breaking.unwrap_or_else(|| {
        Arc::new(|| {
            Box::pin(async move { fetch_nba_shams_breaking_news(50, default_http_client()).await })
        })
    });
    let fetch_tx: TransactionsFetcher = deps.fetch_transactions.unwrap_or_else(|| {
        Arc::new(|| {
            Box::pin(async move { fetch_nba_transactions(50, default_http_client()).await })
        })
    });

    let (shams_result, tx_result) = tokio::join!(
        async move {
            match fetch_shams().await {
                Ok(items) => (true, items),
                Err(err) => {
                    tracing::warn!(%err, "Failed fetching ESPN Shams breaking trade news");
                    (false, Vec::new())
                }
            }
        },
        async move {
            match fetch_tx().await {
                Ok(items) => (true, items),
                Err(err) => {
                    tracing::warn!(%err, "Failed fetching ESPN NBA transactions");
                    (false, Vec::new())
                }
            }
        }
    );

    let fetch_succeeded = shams_result.0 || tx_result.0;
    let shams_items = shams_result.1;
    let raw_transactions = tx_result.1;

    let mut filter = NewsFilter::with_seen(LeagueCode::Nba, &store, window, HashSet::new());
    let mut items_to_mark: Vec<SeenNewsEntry> = Vec::new();

    let sorted_shams = sort_by_published_at_desc(&shams_items);
    let mut unseen_shams = Vec::new();
    for deal in sorted_shams {
        let Some(keys) = filter.filter_item(
            &deal.item_key,
            deal.url.as_deref(),
            &deal.published_at,
            &deal.headline,
        ) else {
            continue;
        };
        items_to_mark.push(SeenNewsEntry {
            item_keys: keys,
            category: NewsCategory::ShamsTrade,
            published_at: deal.published_at.clone(),
        });
        unseen_shams.push(deal);
    }

    let mut seen_in_run = filter.into_seen();
    let tx_window = NewsReportWindow {
        start_ms: now.timestamp_millis() - NBA_TRANSACTION_WINDOW_HOURS * 60 * 60 * 1000,
        end_ms: now.timestamp_millis(),
        used_last_report: false,
    };
    let transactions = deduplicate_nba_transactions(&raw_transactions, MAX_NEWS_AGE_DAYS);

    let mut tracked_buckets: Vec<NbaTradeWatchTeamGroup> = subs
        .iter()
        .map(|sub| NbaTradeWatchTeamGroup {
            team_name: sub.canonical_name.clone(),
            transactions: Vec::new(),
        })
        .collect();
    let bucket_index_by_team_id: HashMap<&str, usize> = subs
        .iter()
        .enumerate()
        .map(|(idx, sub)| (sub.external_team_id.as_str(), idx))
        .collect();
    let mut league_transactions = Vec::new();

    for tx in transactions {
        if !is_within_report_window(&tx.published_at, &tx_window) {
            continue;
        }
        if seen_in_run.contains(&tx.item_key) || store.has_seen(&tx.item_key) {
            continue;
        }
        let clause_keys = build_transaction_clause_keys(tx.team_id.as_deref(), &tx.description);
        let all_clauses_seen = !clause_keys.is_empty()
            && clause_keys
                .iter()
                .all(|k| seen_in_run.contains(k) || store.has_seen(k));
        if all_clauses_seen {
            continue;
        }

        let mut all_keys = Vec::with_capacity(1 + clause_keys.len());
        all_keys.push(tx.item_key.clone());
        all_keys.extend(clause_keys);
        for key in &all_keys {
            seen_in_run.insert(key.clone());
        }
        items_to_mark.push(SeenNewsEntry {
            item_keys: all_keys,
            category: NewsCategory::Transaction,
            published_at: tx.published_at.clone(),
        });

        if let Some(&bucket_idx) = tx
            .team_id
            .as_deref()
            .and_then(|id| bucket_index_by_team_id.get(id))
        {
            tracked_buckets[bucket_idx].transactions.push(tx);
        } else {
            league_transactions.push(tx);
        }
    }

    let team_transactions: Vec<NbaTradeWatchTeamGroup> = tracked_buckets
        .into_iter()
        .filter(|group| !group.transactions.is_empty())
        .collect();

    if items_to_mark.is_empty() {
        if fetch_succeeded {
            deps.news_repo.record_report_run(
                deps.guild_id,
                NewsStreamKey::NbaTradeWatch,
                now,
                false,
            )?;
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
            fetch_succeeded,
        );
        return Ok(NbaNewsDigestRunResult {
            sent: false,
            channel_id: Some(channel_id),
            item_count: 0,
        });
    }

    let embeds = build_nba_trade_watch_embeds(&NbaTradeWatchPayload {
        generated_at: now,
        window_start: DateTime::from_timestamp_millis(window.start_ms),
        shams_deals: unseen_shams,
        team_transactions,
        league_transactions,
    });
    let embed_count = embeds.len();
    for embed in embeds {
        deps.dispatcher
            .send_embed(&channel_id, embed.build())
            .await?;
    }

    let item_count = items_to_mark.len();
    deps.news_repo.mark_seen_many(&items_to_mark, now)?;
    deps.news_repo
        .record_report_run(deps.guild_id, NewsStreamKey::NbaTradeWatch, now, true)?;
    deps.news_repo
        .prune_older_than_days(SEEN_NEWS_RETENTION_DAYS, now)?;

    log_result.completed(
        subs.len(),
        &channel_id,
        window,
        true,
        item_count,
        embed_count,
        fetch_succeeded,
    );

    Ok(NbaNewsDigestRunResult {
        sent: true,
        channel_id: Some(channel_id),
        item_count,
    })
}
