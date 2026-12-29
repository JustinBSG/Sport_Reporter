//! ESPN NBA transactions, team news, Shams breaking deals, and Google News L2M RSS provider
//! matching `src/providers/nba/newsProvider.ts`.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};
use sr_core::domain::BoxError;
use sr_core::http::{FetchOptions, HttpClient};
use sr_core::news_batch::{sort_by_published_at_desc, HasPublishedAt};
use sr_core::news_dedup::{deduplicate_nba_transactions, TransactionLike, MAX_NEWS_AGE_DAYS};
use sr_core::xml::{extract_xml_tag, hash_short, normalize_iso_timestamp};

use crate::espn_schemas::encode_uri_component;

pub const NBA_TRANSACTIONS_URL: &str =
    "https://site.api.espn.com/apis/site/v2/sports/basketball/nba/transactions";
pub const NBA_NEWS_URL: &str = "https://site.api.espn.com/apis/site/v2/sports/basketball/nba/news";
pub const NBA_L2M_RSS_URL: &str =
    "https://news.google.com/rss/search?q=NBA+%22Last+Two+Minute%22+OR+%22L2M%22&hl=en-US&gl=US&ceid=US:en";

static NBA_RUMOR_OR_NON_FACT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\?|(\b(rumors?|rumours?|linked\s+to|interested\s+in|exploring|targeting|eyeing|considering|could|might|may|mock\s+trade|trade\s+ideas?|trade\s+proposals?|trade\s+grades?|trade\s+tracker|trade\s+guide|wishlist|buzz|power\s+rankings|expansion|award(?:s|ed|ing)?\b[^.?!]*\bfranchises?)\b)",
    )
    .expect("valid regex")
});

// Rust's `regex` crate intentionally omits lookaheads, so the three lookahead clauses
// (`lands?`/`landed`, `deals? ... to`, `sends?`/`sent ... to`) are checked explicitly below.
static NBA_CONFIRMED_BASE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(trading|traded|trade|acquires?|acquired|signs?|signed|signing|re-signs?|re-signed|agrees?\s+(?:to|on)|agreed\s+(?:to|on)|waives?|waived|extension|extends?|contract|finalizes?|finalized|claimed\s+off\s+waivers|two-way|buyout|ships?|shipped|dealt|releases?|released)\b",
    )
    .expect("valid regex")
});
static LAND_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:lands?|landed)").expect("valid regex"));
static LAND_NEG_FOLLOW_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s+(?:hard|awkwardly|on)\b").expect("valid regex"));
static DEAL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bdeals?\s+").expect("valid regex"));
static DEAL_WITH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^with\b").expect("valid regex"));
static DEAL_TO_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:[a-z0-9'.-]+\s+){1,4}to\b").expect("valid regex"));
static SEND_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:sends?|sent)\b").expect("valid regex"));
static SEND_EXCLUDED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:message|warning|locker\s+room|overtime|ot|home|shockwaves|game)\b")
        .expect("valid regex")
});
static WORD_TO_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bto\b").expect("valid regex"));
static NBA_L2M_ITEM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<item>(.*?)</item>").expect("valid regex"));

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbaShamsBreakingItem {
    pub item_key: String,
    pub headline: String,
    pub byline: String,
    pub url: Option<String>,
    pub published_at: String,
}

impl HasPublishedAt for NbaShamsBreakingItem {
    fn published_at(&self) -> &str {
        &self.published_at
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbaTransactionItem {
    pub item_key: String,
    pub team_id: Option<String>,
    pub team_name: String,
    pub team_abbrev: String,
    pub description: String,
    pub published_at: String,
}

impl HasPublishedAt for NbaTransactionItem {
    fn published_at(&self) -> &str {
        &self.published_at
    }
}

impl TransactionLike for NbaTransactionItem {
    fn team_id(&self) -> Option<&str> {
        self.team_id.as_deref()
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn published_at(&self) -> &str {
        &self.published_at
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbaTeamNewsItem {
    pub item_key: String,
    pub team_id: String,
    pub headline: String,
    pub description: Option<String>,
    pub url: Option<String>,
    pub published_at: String,
}

impl HasPublishedAt for NbaTeamNewsItem {
    fn published_at(&self) -> &str {
        &self.published_at
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbaRefereeRssItem {
    pub item_key: String,
    pub title: String,
    pub source: Option<String>,
    pub url: Option<String>,
    pub published_at: String,
}

impl HasPublishedAt for NbaRefereeRssItem {
    fn published_at(&self) -> &str {
        &self.published_at
    }
}

fn read_espn_record_array<'a>(raw: &'a Value, key: &str) -> Result<&'a [Value], BoxError> {
    let obj = raw
        .as_object()
        .ok_or_else(|| format!("Invalid ESPN NBA payload: expected object containing \"{key}\""))?;
    match obj.get(key) {
        None => Ok(&[]),
        Some(Value::Array(arr)) => Ok(arr.as_slice()),
        Some(_) => {
            Err(format!("Invalid ESPN NBA payload: expected \"{key}\" to be an array").into())
        }
    }
}

fn read_web_href(article: &Map<String, Value>) -> Option<String> {
    article
        .get("links")
        .and_then(Value::as_object)
        .and_then(|links| links.get("web"))
        .and_then(Value::as_object)
        .and_then(|web| web.get("href"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

fn read_string_or_number_id(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn read_stable_id(article: &Map<String, Value>, fallback_text: &str) -> String {
    if let Some(id) = article.get("id").and_then(read_string_or_number_id) {
        return id;
    }
    if let Some(dsi) = article.get("dataSourceIdentifier").and_then(Value::as_str) {
        return dsi.to_owned();
    }
    hash_short(fallback_text)
}

pub fn parse_nba_transactions(raw: &Value) -> Result<Vec<NbaTransactionItem>, BoxError> {
    let rows = read_espn_record_array(raw, "transactions")?;
    let mut items = Vec::with_capacity(rows.len());

    for row in rows {
        let tx = row
            .as_object()
            .ok_or("Invalid ESPN NBA transaction entry")?;
        let date = tx
            .get("date")
            .and_then(Value::as_str)
            .ok_or("Invalid ESPN NBA transaction entry")?;
        let raw_description = tx
            .get("description")
            .and_then(Value::as_str)
            .ok_or("Invalid ESPN NBA transaction entry")?;

        let team = tx.get("team").and_then(Value::as_object);
        let team_id = team
            .and_then(|t| t.get("id"))
            .and_then(read_string_or_number_id);
        let team_name = team
            .and_then(|t| t.get("displayName"))
            .and_then(Value::as_str)
            .unwrap_or("NBA")
            .to_owned();
        let team_abbrev = team
            .and_then(|t| t.get("abbreviation"))
            .and_then(Value::as_str)
            .unwrap_or("NBA")
            .to_owned();

        let published_at = normalize_iso_timestamp(Some(date));
        let description = raw_description.trim().to_owned();
        let item_key = format!(
            "tx:{}:{published_at}:{}",
            team_id.as_deref().unwrap_or("nba"),
            hash_short(&description)
        );
        items.push(NbaTransactionItem {
            item_key,
            team_id,
            team_name,
            team_abbrev,
            description,
            published_at,
        });
    }

    Ok(deduplicate_nba_transactions(&items, MAX_NEWS_AGE_DAYS))
}

pub async fn fetch_nba_transactions(
    limit: usize,
    http: &dyn HttpClient,
) -> Result<Vec<NbaTransactionItem>, BoxError> {
    let url = format!("{NBA_TRANSACTIONS_URL}?limit={limit}");
    let raw = http.fetch_json(&url, FetchOptions::default()).await?;
    parse_nba_transactions(&raw)
}

pub fn parse_nba_team_news(team_id: &str, raw: &Value) -> Result<Vec<NbaTeamNewsItem>, BoxError> {
    let articles = read_espn_record_array(raw, "articles")?;
    let mut items = Vec::with_capacity(articles.len());

    for row in articles {
        let article = row.as_object().ok_or("Invalid ESPN NBA article entry")?;
        let headline = article
            .get("headline")
            .and_then(Value::as_str)
            .ok_or("Invalid ESPN NBA article entry")?;
        let published = article
            .get("published")
            .and_then(Value::as_str)
            .ok_or("Invalid ESPN NBA article entry")?;
        let published_at = normalize_iso_timestamp(Some(published));
        let stable_id = read_stable_id(article, headline);
        items.push(NbaTeamNewsItem {
            item_key: format!("news:{team_id}:{stable_id}"),
            team_id: team_id.to_owned(),
            headline: headline.trim().to_owned(),
            description: article
                .get("description")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_owned()),
            url: read_web_href(article),
            published_at,
        });
    }

    Ok(items)
}

pub async fn fetch_nba_team_news(
    team_id: &str,
    limit: usize,
    http: &dyn HttpClient,
) -> Result<Vec<NbaTeamNewsItem>, BoxError> {
    let url = format!(
        "{NBA_NEWS_URL}?team={}&limit={limit}",
        encode_uri_component(team_id)
    );
    let raw = http.fetch_json(&url, FetchOptions::default()).await?;
    parse_nba_team_news(team_id, &raw)
}

fn matches_land_move(text: &str) -> bool {
    for m in LAND_RE.find_iter(text) {
        let after = &text[m.end()..];
        if !LAND_NEG_FOLLOW_RE.is_match(after) {
            let next_is_word = after
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
            if !next_is_word {
                return true;
            }
        }
    }
    false
}

fn matches_deal_to_move(text: &str) -> bool {
    for m in DEAL_RE.find_iter(text) {
        let after = &text[m.end()..];
        if !DEAL_WITH_RE.is_match(after) && DEAL_TO_RE.is_match(after) {
            return true;
        }
    }
    false
}

fn matches_send_to_move(text: &str) -> bool {
    for m in SEND_RE.find_iter(text) {
        let after = &text[m.end()..];
        let clause_end = after.find([',', '.', ';']).unwrap_or(after.len());
        let clause = &after[..clause_end];
        if !SEND_EXCLUDED_RE.is_match(clause) && WORD_TO_RE.is_match(clause) {
            return true;
        }
    }
    false
}

pub fn is_confirmed_nba_trade_or_signing_headline(headline: &str) -> bool {
    let clean = headline.trim();
    if clean.is_empty() || NBA_RUMOR_OR_NON_FACT_RE.is_match(clean) {
        return false;
    }
    NBA_CONFIRMED_BASE_RE.is_match(clean)
        || matches_land_move(clean)
        || matches_deal_to_move(clean)
        || matches_send_to_move(clean)
}

pub fn parse_nba_shams_breaking_news(raw: &Value) -> Result<Vec<NbaShamsBreakingItem>, BoxError> {
    let articles = read_espn_record_array(raw, "articles")?;
    let mut items = Vec::new();

    for row in articles {
        let article = row.as_object().ok_or("Invalid ESPN NBA article entry")?;
        let headline_raw = article
            .get("headline")
            .and_then(Value::as_str)
            .ok_or("Invalid ESPN NBA article entry")?;
        let published = article
            .get("published")
            .and_then(Value::as_str)
            .ok_or("Invalid ESPN NBA article entry")?;

        let article_type = article
            .get("type")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if article_type != "headlinenews" {
            continue;
        }

        let headline = headline_raw.trim();
        if !is_confirmed_nba_trade_or_signing_headline(headline) {
            continue;
        }

        let byline = article
            .get("byline")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("ESPN")
            .to_owned();
        let published_at = normalize_iso_timestamp(Some(published));
        let stable_id = read_stable_id(article, headline);
        items.push(NbaShamsBreakingItem {
            item_key: format!("shams:{stable_id}"),
            headline: headline.to_owned(),
            byline,
            url: read_web_href(article),
            published_at,
        });
    }

    Ok(sort_by_published_at_desc(&items))
}

pub async fn fetch_nba_shams_breaking_news(
    limit: usize,
    http: &dyn HttpClient,
) -> Result<Vec<NbaShamsBreakingItem>, BoxError> {
    let url = format!("{NBA_NEWS_URL}?limit={limit}");
    let raw = http.fetch_json(&url, FetchOptions::default()).await?;
    parse_nba_shams_breaking_news(&raw)
}

pub fn parse_rss_items(xml: &str) -> Vec<NbaRefereeRssItem> {
    let mut items = Vec::new();

    for caps in NBA_L2M_ITEM_RE.captures_iter(xml) {
        let block = caps.get(1).map_or("", |m| m.as_str());
        let Some(title) = extract_xml_tag(block, "title") else {
            continue;
        };
        let guid = extract_xml_tag(block, "guid");
        let link = extract_xml_tag(block, "link");
        let pub_date = extract_xml_tag(block, "pubDate");
        let source = extract_xml_tag(block, "source");
        let published_at = normalize_iso_timestamp(pub_date.as_deref());
        let fallback_id = format!("{published_at}:{title}");
        let key_source = guid.as_deref().or(link.as_deref()).unwrap_or(&fallback_id);
        let item_key = format!("l2m:{}", hash_short(key_source));
        items.push(NbaRefereeRssItem {
            item_key,
            title,
            source,
            url: link,
            published_at,
        });
    }

    sort_by_published_at_desc(&items)
}

pub async fn fetch_nba_referee_rss(
    http: &dyn HttpClient,
) -> Result<Vec<NbaRefereeRssItem>, BoxError> {
    let xml = http
        .fetch_text(NBA_L2M_RSS_URL, FetchOptions::default())
        .await?;
    Ok(parse_rss_items(&xml))
}
