//! RSS/Atom parsing, entity decoding, timestamp normalization, and SHA-256 short hashing
//! matching `src/providers/xml.ts`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone, Utc};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};

const EPOCH_ISO: &str = "1970-01-01T00:00:00.000Z";

/// Matches JavaScript's `encodeURIComponent` unreserved set: `A-Z a-z 0-9 - _ . ! ~ * ' ( )`.
const JS_ENCODE_URI_COMPONENT_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

static RSS_ITEM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<item\b[^>]*>(.*?)</item>").expect("valid regex"));
static ATOM_ENTRY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<entry\b[^>]*>(.*?)</entry>").expect("valid regex"));
static ATOM_LINK_HREF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<link\b[^>]*href=["']([^"']+)["'][^>]*\/?>"#).expect("valid regex")
});
static WHITESPACE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("valid regex"));
static HTML_ENTITY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"&(?:amp|quot|#39|apos|lt|gt|nbsp);").expect("valid regex"));
static XML_CDATA_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)^<!\[CDATA\[(.*?)\]\]>$").expect("valid regex"));
static XML_ENTITY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"&(?:amp|lt|gt|quot|apos|#39|#(\d+)|#x([0-9a-fA-F]+));").expect("valid regex")
});
static XML_TAG_REGEX_CACHE: LazyLock<Mutex<HashMap<String, Regex>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedFeedEntry {
    pub title: String,
    pub url: Option<String>,
    pub published_raw: Option<String>,
    pub id: String,
}

/// Computes a pure-Rust FIPS 180-4 SHA-256 digest and returns the first 16 lowercase hex chars.
pub fn hash_short(input: &str) -> String {
    let digest = sha256(input.as_bytes());
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        out.push(HEX_LOWER[(byte >> 4) as usize] as char);
        out.push(HEX_LOWER[(byte & 0x0f) as usize] as char);
    }
    out
}

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in padded.as_chunks::<64>().0 {
        for (slot, bytes) in w[..16].iter_mut().zip(chunk.as_chunks::<4>().0) {
            *slot = u32::from_be_bytes(*bytes);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Parses ISO-8601 / RFC 3339 (including without seconds), RFC 2822 (including `GMT`/`UTC`),
/// or `YYYY-MM-DD` timestamps into Unix epoch milliseconds.
pub fn parse_date_ms(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.timestamp_millis());
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
        return Some(dt.timestamp_millis());
    }
    if let Some(prefix) = trimmed.strip_suffix(" UTC") {
        let normalized = format!("{prefix} +0000");
        if let Ok(dt) = DateTime::parse_from_rfc2822(&normalized) {
            return Some(dt.timestamp_millis());
        }
    }
    if let Some(prefix) = trimmed.strip_suffix('Z') {
        if let Ok(naive) = NaiveDateTime::parse_from_str(prefix, "%Y-%m-%dT%H:%M") {
            return Some(Utc.from_utc_datetime(&naive).timestamp_millis());
        }
    }
    if let Ok(dt) = DateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M%:z") {
        return Some(dt.timestamp_millis());
    }
    if let Ok(dt) = DateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M%z") {
        return Some(dt.timestamp_millis());
    }
    if let Ok(date) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        let naive = date.and_hms_opt(0, 0, 0)?;
        return Some(Utc.from_utc_datetime(&naive).timestamp_millis());
    }
    None
}

/// Formats an optional raw timestamp string as ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SS.sssZ`),
/// defaulting to the Unix epoch on missing or unparseable input.
pub fn normalize_iso_timestamp(raw: Option<&str>) -> String {
    let Some(raw) = raw else {
        return EPOCH_ISO.to_owned();
    };
    let Some(ms) = parse_date_ms(raw) else {
        return EPOCH_ISO.to_owned();
    };
    match Utc.timestamp_millis_opt(ms).single() {
        Some(dt) => dt.to_rfc3339_opts(SecondsFormat::Millis, true),
        None => EPOCH_ISO.to_owned(),
    }
}

pub fn format_iso_ms(ms: i64) -> String {
    match Utc.timestamp_millis_opt(ms).single() {
        Some(dt) => dt.to_rfc3339_opts(SecondsFormat::Millis, true),
        None => EPOCH_ISO.to_owned(),
    }
}

pub fn current_time_ms() -> i64 {
    Utc::now().timestamp_millis()
}

pub fn build_google_news_rss_url(query: &str) -> String {
    let encoded = utf8_percent_encode(query, JS_ENCODE_URI_COMPONENT_SET);
    format!("https://news.google.com/rss/search?q={encoded}&hl=en-US&gl=US&ceid=US:en")
}

pub(crate) fn collapse_whitespace_trim(input: &str) -> String {
    WHITESPACE_RE.replace_all(input, " ").trim().to_owned()
}

pub fn decode_html_entities(raw: &str) -> String {
    let decoded: Cow<'_, str> = if !raw.contains('&') {
        Cow::Borrowed(raw)
    } else {
        HTML_ENTITY_RE.replace_all(raw, |caps: &Captures<'_>| {
            let entity = &caps[0];
            match entity {
                "&amp;" => "&",
                "&quot;" => "\"",
                "&#39;" | "&apos;" => "'",
                "&lt;" => "<",
                "&gt;" => ">",
                "&nbsp;" => " ",
                other => return other.to_owned(),
            }
            .to_owned()
        })
    };
    collapse_whitespace_trim(&decoded)
}

pub fn decode_xml_entities(raw: &str) -> String {
    let without_cdata = if raw.starts_with("<![CDATA[") {
        XML_CDATA_RE.replace(raw, "$1").trim().to_owned()
    } else {
        raw.trim().to_owned()
    };

    let decoded: Cow<'_, str> = if !without_cdata.contains('&') {
        Cow::Borrowed(&without_cdata)
    } else {
        XML_ENTITY_RE.replace_all(&without_cdata, |caps: &Captures<'_>| {
            if let Some(dec) = caps.get(1) {
                if let Ok(code) = dec.as_str().parse::<u32>() {
                    if let Some(ch) = char::from_u32(code) {
                        return ch.to_string();
                    }
                }
                return caps[0].to_owned();
            }
            if let Some(hex) = caps.get(2) {
                if let Ok(code) = u32::from_str_radix(hex.as_str(), 16) {
                    if let Some(ch) = char::from_u32(code) {
                        return ch.to_string();
                    }
                }
                return caps[0].to_owned();
            }
            match &caps[0] {
                "&amp;" => "&".to_owned(),
                "&lt;" => "<".to_owned(),
                "&gt;" => ">".to_owned(),
                "&quot;" => "\"".to_owned(),
                "&apos;" | "&#39;" => "'".to_owned(),
                other => other.to_owned(),
            }
        })
    };

    collapse_whitespace_trim(&decoded)
}

pub fn extract_xml_tag(block: &str, tag_name: &str) -> Option<String> {
    let regex = {
        let mut cache = XML_TAG_REGEX_CACHE
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        cache
            .entry(tag_name.to_owned())
            .or_insert_with(|| {
                let escaped = regex::escape(tag_name);
                Regex::new(&format!(r"(?is)<{escaped}(?:\s+[^>]*)?>(.*?)</{escaped}>"))
                    .expect("valid xml tag regex")
            })
            .clone()
    };
    let caps = regex.captures(block)?;
    let decoded = decode_xml_entities(caps.get(1)?.as_str());
    if decoded.is_empty() {
        None
    } else {
        Some(decoded)
    }
}

pub fn extract_atom_link_href(block: &str) -> Option<String> {
    let caps = ATOM_LINK_HREF_RE.captures(block)?;
    let href = caps.get(1)?.as_str();
    Some(decode_xml_entities(href))
}

fn finalize_feed_entries(
    mut collected: Vec<(ParsedFeedEntry, i64)>,
    limit: usize,
) -> Vec<ParsedFeedEntry> {
    if collected.len() > 1 {
        collected.sort_by_key(|a| std::cmp::Reverse(a.1));
    }
    collected.truncate(limit);
    collected.into_iter().map(|(entry, _)| entry).collect()
}

pub fn parse_rss_or_atom_entries(xml: &str, limit: usize) -> Vec<ParsedFeedEntry> {
    if limit == 0 {
        return Vec::new();
    }

    let mut collected = Vec::new();

    for caps in RSS_ITEM_RE.captures_iter(xml) {
        let block = caps.get(1).map_or("", |m| m.as_str());
        let Some(title) = extract_xml_tag(block, "title") else {
            continue;
        };
        let url = extract_xml_tag(block, "link");
        let published_raw = extract_xml_tag(block, "pubDate");
        let id = extract_xml_tag(block, "guid")
            .or_else(|| url.clone())
            .unwrap_or_else(|| title.clone());
        let ts_ms = published_raw
            .as_deref()
            .and_then(parse_date_ms)
            .unwrap_or(i64::MIN);
        collected.push((
            ParsedFeedEntry {
                title,
                url,
                published_raw,
                id,
            },
            ts_ms,
        ));
    }

    if !collected.is_empty() {
        return finalize_feed_entries(collected, limit);
    }

    for caps in ATOM_ENTRY_RE.captures_iter(xml) {
        let block = caps.get(1).map_or("", |m| m.as_str());
        let Some(title) = extract_xml_tag(block, "title") else {
            continue;
        };
        let url = extract_atom_link_href(block).or_else(|| extract_xml_tag(block, "link"));
        let published_raw =
            extract_xml_tag(block, "updated").or_else(|| extract_xml_tag(block, "published"));
        let id = extract_xml_tag(block, "id")
            .or_else(|| url.clone())
            .unwrap_or_else(|| title.clone());
        let ts_ms = published_raw
            .as_deref()
            .and_then(parse_date_ms)
            .unwrap_or(i64::MIN);
        collected.push((
            ParsedFeedEntry {
                title,
                url,
                published_raw,
                id,
            },
            ts_ms,
        ));
    }

    finalize_feed_entries(collected, limit)
}
