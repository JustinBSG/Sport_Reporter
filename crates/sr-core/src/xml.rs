//! RSS/Atom parsing, entity decoding, timestamp normalization, and SHA-256 short hashing
//! matching `src/providers/xml.ts`.

use std::sync::LazyLock;

use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone, Utc};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::Regex;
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

static ATOM_LINK_HREF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<link\b[^>]*href=["']([^"']+)["'][^>]*\/?>"#).expect("valid regex")
});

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
    let trimmed = trim_fast(raw);
    if trimmed.is_empty() {
        return None;
    }

    let bytes = trimmed.as_bytes();
    if bytes.len() >= 25 && bytes[3] == b',' && bytes[4] == b' ' {
        if let Some(result) = parse_rfc2822_fast(bytes) {
            return result;
        }
    } else if bytes.len() >= 10 && bytes[4] == b'-' && bytes[7] == b'-' {
        if let Some(result) = parse_iso_fast(bytes) {
            return result;
        }
    }

    parse_date_ms_chrono_fallback(trimmed)
}

#[inline]
fn parse_2digits(b0: u8, b1: u8) -> Option<u32> {
    let d0 = b0.wrapping_sub(b'0');
    let d1 = b1.wrapping_sub(b'0');
    if d0 < 10 && d1 < 10 {
        Some(u32::from(d0) * 10 + u32::from(d1))
    } else {
        None
    }
}

#[inline]
fn parse_4digits(b: &[u8]) -> Option<i64> {
    let hi = parse_2digits(b[0], b[1])?;
    let lo = parse_2digits(b[2], b[3])?;
    Some(i64::from(hi * 100 + lo))
}

#[inline]
fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

#[inline]
fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
#[inline]
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

#[inline]
fn civil_to_epoch_ms(
    days: i64,
    hour: u32,
    min: u32,
    sec: u32,
    millis: i64,
    offset_secs: i64,
) -> Option<i64> {
    let total_secs = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3600 + i64::from(min) * 60 + i64::from(sec))?
        .checked_sub(offset_secs)?;
    total_secs.checked_mul(1000)?.checked_add(millis)
}

#[inline]
fn parse_weekday_ci(b: &[u8]) -> Option<u8> {
    match [b[0] | 0x20, b[1] | 0x20, b[2] | 0x20] {
        [b'm', b'o', b'n'] => Some(0),
        [b't', b'u', b'e'] => Some(1),
        [b'w', b'e', b'd'] => Some(2),
        [b't', b'h', b'u'] => Some(3),
        [b'f', b'r', b'i'] => Some(4),
        [b's', b'a', b't'] => Some(5),
        [b's', b'u', b'n'] => Some(6),
        _ => None,
    }
}

#[inline]
fn parse_month_ci(b: &[u8]) -> Option<u32> {
    match [b[0] | 0x20, b[1] | 0x20, b[2] | 0x20] {
        [b'j', b'a', b'n'] => Some(1),
        [b'f', b'e', b'b'] => Some(2),
        [b'm', b'a', b'r'] => Some(3),
        [b'a', b'p', b'r'] => Some(4),
        [b'm', b'a', b'y'] => Some(5),
        [b'j', b'u', b'n'] => Some(6),
        [b'j', b'u', b'l'] => Some(7),
        [b'a', b'u', b'g'] => Some(8),
        [b's', b'e', b'p'] => Some(9),
        [b'o', b'c', b't'] => Some(10),
        [b'n', b'o', b'v'] => Some(11),
        [b'd', b'e', b'c'] => Some(12),
        _ => None,
    }
}

/// Returns `Some(parsed)` when the input matches the fixed RFC 2822 layout
/// (`Ddd, DD Mon YYYY HH:MM:SS (GMT|UTC|±HHMM)`), or `None` to fall back to `chrono`.
fn parse_rfc2822_fast(bytes: &[u8]) -> Option<Option<i64>> {
    // Fixed layout indices:
    // 0..3: Ddd, 3..5: ", ", 5..7: DD, 7: ' ', 8..11: Mon, 11: ' ',
    // 12..16: YYYY, 16: ' ', 17..19: HH, 19: ':', 20..22: MM, 22: ':', 23..25: SS, 25: ' ', 26..: TZ
    if bytes.len() < 29
        || bytes[7] != b' '
        || bytes[11] != b' '
        || bytes[16] != b' '
        || bytes[19] != b':'
        || bytes[22] != b':'
        || bytes[25] != b' '
    {
        return None;
    }

    let weekday = parse_weekday_ci(&bytes[0..3])?;
    let day = parse_2digits(bytes[5], bytes[6])?;
    let month = parse_month_ci(&bytes[8..11])?;
    let year = parse_4digits(&bytes[12..16])?;
    let hour = parse_2digits(bytes[17], bytes[18])?;
    let min = parse_2digits(bytes[20], bytes[21])?;
    let sec = parse_2digits(bytes[23], bytes[24])?;
    if sec >= 60 {
        return None;
    }

    let tz = &bytes[26..];
    let offset_secs: i64 = match tz.len() {
        3 if [tz[0] | 0x20, tz[1] | 0x20, tz[2] | 0x20] == *b"gmt" || tz == b"UTC" => 0,
        5 if tz[0] == b'+' || tz[0] == b'-' => {
            let off_h = parse_2digits(tz[1], tz[2])?;
            let off_m = parse_2digits(tz[3], tz[4])?;
            if off_h >= 24 || off_m >= 60 {
                return None;
            }
            let mag = i64::from(off_h) * 3600 + i64::from(off_m) * 60;
            if tz[0] == b'-' {
                -mag
            } else {
                mag
            }
        }
        _ => return None,
    };

    if hour >= 24 || min >= 60 || day == 0 || day > days_in_month(year, month) {
        return Some(None);
    }

    let days = days_from_civil(year, month, day);
    // 1970-01-01 was Thursday (index 3 in Mon=0..Sun=6).
    let actual_weekday = (days + 3).rem_euclid(7) as u8;
    if actual_weekday != weekday {
        return Some(None);
    }

    Some(civil_to_epoch_ms(days, hour, min, sec, 0, offset_secs))
}

#[inline]
fn parse_colon_offset(bytes: &[u8]) -> Option<i64> {
    if bytes.len() != 6 || (bytes[0] != b'+' && bytes[0] != b'-') || bytes[3] != b':' {
        return None;
    }
    let off_h = parse_2digits(bytes[1], bytes[2])?;
    let off_m = parse_2digits(bytes[4], bytes[5])?;
    if off_h >= 24 || off_m >= 60 {
        return None;
    }
    let mag = i64::from(off_h) * 3600 + i64::from(off_m) * 60;
    Some(if bytes[0] == b'-' { -mag } else { mag })
}

#[inline]
fn parse_compact_offset(bytes: &[u8]) -> Option<i64> {
    if bytes.len() != 5 || (bytes[0] != b'+' && bytes[0] != b'-') {
        return None;
    }
    let off_h = parse_2digits(bytes[1], bytes[2])?;
    let off_m = parse_2digits(bytes[3], bytes[4])?;
    if off_h >= 24 || off_m >= 60 {
        return None;
    }
    let mag = i64::from(off_h) * 3600 + i64::from(off_m) * 60;
    Some(if bytes[0] == b'-' { -mag } else { mag })
}

/// Returns `Some(parsed)` for common ISO-8601 / RFC 3339 layouts, or `None` to fall back.
fn parse_iso_fast(bytes: &[u8]) -> Option<Option<i64>> {
    let year = parse_4digits(&bytes[0..4])?;
    let month = parse_2digits(bytes[5], bytes[6])?;
    let day = parse_2digits(bytes[8], bytes[9])?;
    if month == 0 || month > 12 || day == 0 || day > days_in_month(year, month) {
        return Some(None);
    }

    if bytes.len() == 10 {
        let days = days_from_civil(year, month, day);
        return Some(civil_to_epoch_ms(days, 0, 0, 0, 0, 0));
    }

    if bytes.len() < 17 || (bytes[10] != b'T' && bytes[10] != b't') || bytes[13] != b':' {
        return None;
    }
    let hour = parse_2digits(bytes[11], bytes[12])?;
    let min = parse_2digits(bytes[14], bytes[15])?;
    if hour >= 24 || min >= 60 {
        return Some(None);
    }

    if bytes.len() == 17 && bytes[10] == b'T' && bytes[16] == b'Z' {
        let days = days_from_civil(year, month, day);
        return Some(civil_to_epoch_ms(days, hour, min, 0, 0, 0));
    }

    if bytes[16] == b':' {
        if bytes.len() < 20 {
            return None;
        }
        let sec = parse_2digits(bytes[17], bytes[18])?;
        if sec >= 60 {
            return None;
        }
        let mut pos = 19;
        let mut millis = 0i64;
        if bytes.get(pos) == Some(&b'.') {
            pos += 1;
            let frac_start = pos;
            let mut scale = 100i64;
            while pos < bytes.len() {
                let d = bytes[pos].wrapping_sub(b'0');
                if d >= 10 {
                    break;
                }
                if scale > 0 {
                    millis += i64::from(d) * scale;
                    scale /= 10;
                }
                pos += 1;
            }
            let frac_len = pos - frac_start;
            if frac_len == 0 || frac_len > 9 {
                return None;
            }
        }
        let tz = &bytes[pos..];
        let offset_secs = match tz {
            [b'Z'] | [b'z'] => 0,
            _ => parse_colon_offset(tz)?,
        };
        let days = days_from_civil(year, month, day);
        return Some(civil_to_epoch_ms(days, hour, min, sec, millis, offset_secs));
    }

    if bytes[10] != b'T' {
        return None;
    }
    let tz = &bytes[16..];
    let offset_secs = if tz.len() == 6 {
        parse_colon_offset(tz)?
    } else if tz.len() == 5 {
        parse_compact_offset(tz)?
    } else {
        return None;
    };
    let days = days_from_civil(year, month, day);
    Some(civil_to_epoch_ms(days, hour, min, 0, 0, offset_secs))
}

#[cold]
fn parse_date_ms_chrono_fallback(trimmed: &str) -> Option<i64> {
    if trimmed.as_bytes().get(3) == Some(&b',') {
        if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
            return Some(dt.timestamp_millis());
        }
        if let Some(prefix) = trimmed.strip_suffix(" UTC") {
            let normalized = format!("{prefix} +0000");
            if let Ok(dt) = DateTime::parse_from_rfc2822(&normalized) {
                return Some(dt.timestamp_millis());
            }
        }
        if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
            return Some(dt.timestamp_millis());
        }
    } else {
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

const SWAR_LO: u64 = 0x0101_0101_0101_0101;
const SWAR_HI: u64 = 0x8080_8080_8080_8080;

/// Zero-unsafe, endianness-safe SWAR byte search for a single byte.
#[inline]
fn find_byte(haystack: &[u8], needle: u8) -> Option<usize> {
    let len = haystack.len();
    let mut i = 0;
    if len >= 8 {
        let splat = u64::from(needle).wrapping_mul(SWAR_LO);
        while i + 8 <= len {
            let chunk = u64::from_le_bytes(haystack[i..i + 8].try_into().unwrap());
            let x = chunk ^ splat;
            let mask = x.wrapping_sub(SWAR_LO) & !x & SWAR_HI;
            if mask != 0 {
                return Some(i + (mask.trailing_zeros() as usize >> 3));
            }
            i += 8;
        }
    }
    while i < len {
        if haystack[i] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Zero-unsafe, endianness-safe SWAR search for the first occurrence of either `a` or `b`.
#[inline]
fn find_byte2(haystack: &[u8], a: u8, b: u8) -> Option<usize> {
    let len = haystack.len();
    let mut i = 0;
    if len >= 8 {
        let splat_a = u64::from(a).wrapping_mul(SWAR_LO);
        let splat_b = u64::from(b).wrapping_mul(SWAR_LO);
        while i + 8 <= len {
            let chunk = u64::from_le_bytes(haystack[i..i + 8].try_into().unwrap());
            let xa = chunk ^ splat_a;
            let xb = chunk ^ splat_b;
            let mask = (xa.wrapping_sub(SWAR_LO) & !xa & SWAR_HI)
                | (xb.wrapping_sub(SWAR_LO) & !xb & SWAR_HI);
            if mask != 0 {
                return Some(i + (mask.trailing_zeros() as usize >> 3));
            }
            i += 8;
        }
    }
    while i < len {
        let c = haystack[i];
        if c == a || c == b {
            return Some(i);
        }
        i += 1;
    }
    None
}

#[inline]
fn is_ascii_ws(b: u8) -> bool {
    b == b' ' || b.wrapping_sub(9) < 5
}

/// Fast ASCII trim that falls back to `str::trim()` when a boundary byte is non-ASCII.
#[inline]
fn trim_fast(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && is_ascii_ws(bytes[start]) {
        start += 1;
    }
    while end > start && is_ascii_ws(bytes[end - 1]) {
        end -= 1;
    }
    if start == end {
        return "";
    }
    if bytes[start] >= 0x80 || bytes[end - 1] >= 0x80 {
        return s[start..end].trim();
    }
    &s[start..end]
}

/// Returns `true` if `bytes` is pure ASCII containing no control whitespace (`\t`..=`\r`)
/// and no consecutive spaces (`"  "`).
#[inline]
fn is_clean_single_spaced_ascii(bytes: &[u8]) -> bool {
    let mut prev_space = false;
    for &b in bytes {
        if b >= 0x80 || b.wrapping_sub(9) < 5 {
            return false;
        }
        if b == b' ' {
            if prev_space {
                return false;
            }
            prev_space = true;
        } else {
            prev_space = false;
        }
    }
    true
}

/// Appends `s` to `out`, collapsing all Unicode whitespace into single ASCII spaces and
/// deferring trailing whitespace in `pending_space`.
fn push_collapsed_str(out: &mut String, pending_space: &mut bool, s: &str) {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return;
    }
    let mut start = 0;
    let mut end = bytes.len();
    let mut has_leading_ws = false;
    let mut has_trailing_ws = false;
    while start < end && is_ascii_ws(bytes[start]) {
        has_leading_ws = true;
        start += 1;
    }
    if has_leading_ws && !out.is_empty() {
        *pending_space = true;
    }
    while end > start && is_ascii_ws(bytes[end - 1]) {
        has_trailing_ws = true;
        end -= 1;
    }
    if start == end {
        if has_trailing_ws && !out.is_empty() {
            *pending_space = true;
        }
        return;
    }

    let middle = &bytes[start..end];
    if is_clean_single_spaced_ascii(middle) {
        if *pending_space {
            out.push(' ');
            *pending_space = false;
        }
        out.push_str(&s[start..end]);
        if has_trailing_ws {
            *pending_space = true;
        }
        return;
    }

    // Slow path for ASCII control whitespace, repeated spaces, or non-ASCII UTF-8.
    let mut run_start = start;
    let mut i = start;
    while i < end {
        let b = bytes[i];
        if b >= 0x80 {
            if i > run_start {
                if *pending_space {
                    out.push(' ');
                    *pending_space = false;
                }
                out.push_str(&s[run_start..i]);
            }
            for ch in s[i..end].chars() {
                if ch.is_whitespace() {
                    if !out.is_empty() {
                        *pending_space = true;
                    }
                } else {
                    if *pending_space {
                        out.push(' ');
                        *pending_space = false;
                    }
                    out.push(ch);
                }
            }
            if has_trailing_ws && !out.is_empty() {
                *pending_space = true;
            }
            return;
        }
        if is_ascii_ws(b) {
            if i > run_start {
                if *pending_space {
                    out.push(' ');
                    *pending_space = false;
                }
                out.push_str(&s[run_start..i]);
            }
            if !out.is_empty() {
                *pending_space = true;
            }
            i += 1;
            while i < end && is_ascii_ws(bytes[i]) {
                i += 1;
            }
            run_start = i;
        } else {
            i += 1;
        }
    }
    if end > run_start {
        if *pending_space {
            out.push(' ');
            *pending_space = false;
        }
        out.push_str(&s[run_start..end]);
    }
    if has_trailing_ws && !out.is_empty() {
        *pending_space = true;
    }
}

pub(crate) fn collapse_whitespace_trim(input: &str) -> String {
    let trimmed = trim_fast(input);
    if trimmed.is_empty() {
        return String::new();
    }
    if is_clean_single_spaced_ascii(trimmed.as_bytes()) {
        return trimmed.to_owned();
    }
    let mut out = String::with_capacity(trimmed.len());
    let mut pending_space = false;
    push_collapsed_str(&mut out, &mut pending_space, trimmed);
    out
}

#[inline]
fn push_collapsed_char(out: &mut String, pending_space: &mut bool, ch: char) {
    if ch.is_whitespace() {
        if !out.is_empty() {
            *pending_space = true;
        }
    } else {
        if *pending_space {
            out.push(' ');
            *pending_space = false;
        }
        out.push(ch);
    }
}

#[inline]
fn parse_hex_char(bytes: &[u8]) -> Option<char> {
    if bytes.is_empty() {
        return None;
    }
    let mut val = 0u32;
    for &b in bytes {
        let digit = match b {
            b'0'..=b'9' => u32::from(b - b'0'),
            b'a'..=b'f' => u32::from(b - b'a' + 10),
            b'A'..=b'F' => u32::from(b - b'A' + 10),
            _ => return None,
        };
        val = val.checked_mul(16)?.checked_add(digit)?;
    }
    char::from_u32(val)
}

#[inline]
fn parse_dec_char(bytes: &[u8]) -> Option<char> {
    if bytes.is_empty() {
        return None;
    }
    let mut val = 0u32;
    for &b in bytes {
        let d = b.wrapping_sub(b'0');
        if d >= 10 {
            return None;
        }
        val = val.checked_mul(10)?.checked_add(u32::from(d))?;
    }
    char::from_u32(val)
}

const SWAR_AMP: u64 = (b'&' as u64).wrapping_mul(SWAR_LO);
const SWAR_SPACE: u64 = (b' ' as u64).wrapping_mul(SWAR_LO);
const SWAR_0X20: u64 = 0x2020_2020_2020_2020;

/// Advances `i` over 8-byte chunks of clean, single-spaced printable ASCII (`0x20..=0x7f`)
/// containing no `'&'` and no consecutive spaces.
#[inline]
fn skip_clean_ascii_no_amp(bytes: &[u8], mut i: usize, mut prev_space: bool) -> (usize, bool) {
    let len = bytes.len();
    let mut prev_sp_bit = if prev_space { 0x80u64 } else { 0u64 };
    while i + 8 <= len {
        let w = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
        let non_ascii = w & SWAR_HI;
        let ctrl = w.wrapping_sub(SWAR_0X20) & SWAR_HI;
        let xa = w ^ SWAR_AMP;
        let amp = xa.wrapping_sub(SWAR_LO) & !xa & SWAR_HI;
        let xs = w ^ SWAR_SPACE;
        let sp = xs.wrapping_sub(SWAR_LO) & !xs & SWAR_HI;
        let dup_sp = sp & ((sp << 8) | prev_sp_bit);
        if (non_ascii | ctrl | amp | dup_sp) != 0 {
            break;
        }
        prev_sp_bit = sp >> 56;
        i += 8;
    }
    prev_space = prev_sp_bit != 0;
    (i, prev_space)
}

/// Single-pass entity decoder + whitespace trimmer/collapser (avoids intermediate `String`).
#[inline]
fn decode_and_collapse_xml(input: &str) -> String {
    let trimmed = trim_fast(input);
    if trimmed.is_empty() {
        return String::new();
    }
    let bytes = trimmed.as_bytes();
    let len = bytes.len();
    let (mut i, mut prev_space) = skip_clean_ascii_no_amp(bytes, 0, false);
    while i < len {
        let b = bytes[i];
        if b == b'&' {
            return decode_xml_from_amp(trimmed, i);
        }
        if b <= b' ' || b >= 0x80 {
            if b == b' ' && !prev_space {
                prev_space = true;
                i += 1;
                continue;
            }
            if b == b' ' || b >= 0x80 || b.wrapping_sub(9) < 5 {
                return decode_and_collapse_general(trimmed, resolve_xml_entity);
            }
        }
        prev_space = false;
        i += 1;
    }
    trimmed.to_owned()
}

#[inline]
fn resolve_xml_entity(body: &[u8]) -> Option<char> {
    match body {
        b"amp" => Some('&'),
        b"lt" => Some('<'),
        b"gt" => Some('>'),
        b"quot" => Some('"'),
        b"apos" | b"#39" => Some('\''),
        [b'#', b'x', rest @ ..] => parse_hex_char(rest),
        [b'#', rest @ ..] => parse_dec_char(rest),
        _ => None,
    }
}

/// Fast single-pass XML entity decode starting at the first `'&'` when `trimmed[..first_amp]`
/// is already known to be clean single-spaced ASCII.
fn decode_xml_from_amp(trimmed: &str, first_amp: usize) -> String {
    let bytes = trimmed.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    out.push_str(&trimmed[..first_amp]);

    let mut i = first_amp;
    let mut run_start = first_amp;
    let mut prev_space = false;

    while i < len {
        let b = bytes[i];
        if b == b'&' {
            if i > run_start {
                out.push_str(&trimmed[run_start..i]);
            }
            let rest = &bytes[i + 1..];
            if rest.starts_with(b"amp;") {
                out.push('&');
                i += 5;
            } else if rest.starts_with(b"apos;") {
                out.push('\'');
                i += 6;
            } else if rest.starts_with(b"quot;") {
                out.push('"');
                i += 6;
            } else if rest.starts_with(b"lt;") {
                out.push('<');
                i += 4;
            } else if rest.starts_with(b"gt;") {
                out.push('>');
                i += 4;
            } else if rest.starts_with(b"#39;") {
                out.push('\'');
                i += 5;
            } else {
                // Numeric, unknown, or malformed entity: finish via general decoder.
                return decode_and_collapse_general(trimmed, resolve_xml_entity);
            }
            run_start = i;
            let (next_i, next_sp) = skip_clean_ascii_no_amp(bytes, i, false);
            i = next_i;
            prev_space = next_sp;
            continue;
        }
        if b <= b' ' || b >= 0x80 {
            if b == b' ' && !prev_space {
                prev_space = true;
                i += 1;
                continue;
            }
            if b == b' ' || b >= 0x80 || b.wrapping_sub(9) < 5 {
                return decode_and_collapse_general(trimmed, resolve_xml_entity);
            }
        }
        prev_space = false;
        i += 1;
    }

    if len > run_start {
        out.push_str(&trimmed[run_start..len]);
    }
    out
}

fn decode_and_collapse_general<F>(trimmed: &str, mut resolve: F) -> String
where
    F: FnMut(&[u8]) -> Option<char>,
{
    let bytes = trimmed.as_bytes();
    let Some(first_amp) = find_byte(bytes, b'&') else {
        let mut out = String::with_capacity(trimmed.len());
        let mut pending_space = false;
        push_collapsed_str(&mut out, &mut pending_space, trimmed);
        return out;
    };

    let mut out = String::with_capacity(trimmed.len());
    let mut pending_space = false;
    if first_amp > 0 {
        push_collapsed_str(&mut out, &mut pending_space, &trimmed[..first_amp]);
    }

    let mut cursor = first_amp;
    while cursor < bytes.len() {
        let amp_pos = if bytes[cursor] == b'&' {
            cursor
        } else if let Some(rel_amp) = find_byte(&bytes[cursor..], b'&') {
            let pos = cursor + rel_amp;
            push_collapsed_str(&mut out, &mut pending_space, &trimmed[cursor..pos]);
            pos
        } else {
            push_collapsed_str(&mut out, &mut pending_space, &trimmed[cursor..]);
            break;
        };
        let body_start = amp_pos + 1;
        let rest = &bytes[body_start..];
        let Some(rel_delim) = find_byte2(rest, b';', b'&') else {
            push_collapsed_str(&mut out, &mut pending_space, &trimmed[amp_pos..]);
            break;
        };
        if rest[rel_delim] == b'&' {
            push_collapsed_str(
                &mut out,
                &mut pending_space,
                &trimmed[amp_pos..body_start + rel_delim],
            );
            cursor = body_start + rel_delim;
            continue;
        }
        let body_end = body_start + rel_delim;
        if let Some(ch) = resolve(&bytes[body_start..body_end]) {
            push_collapsed_char(&mut out, &mut pending_space, ch);
        } else {
            push_collapsed_str(&mut out, &mut pending_space, &trimmed[amp_pos..=body_end]);
        }
        cursor = body_end + 1;
    }
    out
}

pub fn decode_html_entities(raw: &str) -> String {
    let trimmed = trim_fast(raw);
    if trimmed.is_empty() {
        return String::new();
    }
    decode_and_collapse_general(trimmed, |body| match body {
        b"amp" => Some('&'),
        b"quot" => Some('"'),
        b"#39" | b"apos" => Some('\''),
        b"lt" => Some('<'),
        b"gt" => Some('>'),
        b"nbsp" => Some(' '),
        _ => None,
    })
}

pub fn decode_xml_entities(raw: &str) -> String {
    let without_cdata = if raw.as_bytes().first() == Some(&b'<') {
        raw.strip_prefix("<![CDATA[")
            .and_then(|s| s.strip_suffix("]]>"))
            .unwrap_or(raw)
    } else {
        raw
    };

    decode_and_collapse_xml(without_cdata)
}

#[inline]
fn decode_xml_non_empty(raw: &str) -> Option<String> {
    let decoded = decode_xml_entities(raw);
    if decoded.is_empty() {
        None
    } else {
        Some(decoded)
    }
}

#[inline]
fn eq_ci_2(bytes: &[u8], lower: &[u8; 2]) -> bool {
    (u16::from_le_bytes([bytes[0], bytes[1]]) | 0x2020) == u16::from_le_bytes(*lower)
}

#[inline]
fn eq_ci_4(bytes: &[u8], lower: &[u8; 4]) -> bool {
    (u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) | 0x2020_2020)
        == u32::from_le_bytes(*lower)
}

#[inline]
fn eq_ci_5(bytes: &[u8], lower: &[u8; 5]) -> bool {
    eq_ci_4(&bytes[..4], &[lower[0], lower[1], lower[2], lower[3]]) && (bytes[4] | 0x20) == lower[4]
}

#[inline]
fn eq_ci_7(bytes: &[u8], lower: &[u8; 7]) -> bool {
    eq_ci_4(&bytes[..4], &[lower[0], lower[1], lower[2], lower[3]])
        && (bytes[4] | 0x20) == lower[4]
        && (bytes[5] | 0x20) == lower[5]
        && (bytes[6] | 0x20) == lower[6]
}

#[inline]
fn eq_ci_9(bytes: &[u8], lower: &[u8; 9]) -> bool {
    (u64::from_le_bytes(bytes[..8].try_into().unwrap()) | 0x2020_2020_2020_2020)
        == u64::from_le_bytes(lower[..8].try_into().unwrap())
        && (bytes[8] | 0x20) == lower[8]
}

#[inline]
fn find_open_tag_end(bytes: &[u8], tag_bytes: &[u8], from: usize) -> Option<usize> {
    let tag_len = tag_bytes.len();
    let mut pos = from;
    while pos < bytes.len() {
        let rel_lt = find_byte(&bytes[pos..], b'<')?;
        let lt_pos = pos + rel_lt;
        let name_start = lt_pos + 1;
        let name_end = name_start + tag_len;
        if name_end >= bytes.len() {
            return None;
        }
        if bytes[name_start..name_end].eq_ignore_ascii_case(tag_bytes) {
            let after = bytes[name_end];
            if after == b'>' {
                return Some(name_end + 1);
            }
            if after.is_ascii_whitespace() {
                let rel_gt = find_byte(&bytes[name_end + 1..], b'>')?;
                return Some(name_end + 1 + rel_gt + 1);
            }
        }
        pos = name_start;
    }
    None
}

#[inline]
fn find_close_tag(bytes: &[u8], tag_bytes: &[u8], from: usize) -> Option<(usize, usize)> {
    let tag_len = tag_bytes.len();
    let mut pos = from;
    while pos < bytes.len() {
        let rel_lt = find_byte(&bytes[pos..], b'<')?;
        let lt_pos = pos + rel_lt;
        let name_start = lt_pos + 2;
        let name_end = name_start + tag_len;
        if name_end >= bytes.len() {
            return None;
        }
        if bytes[lt_pos + 1] == b'/'
            && bytes[name_start..name_end].eq_ignore_ascii_case(tag_bytes)
            && bytes[name_end] == b'>'
        {
            return Some((lt_pos, name_end + 1));
        }
        pos = lt_pos + 1;
    }
    None
}

fn find_next_xml_tag<'a>(xml: &'a str, tag_name: &str, from: usize) -> Option<(&'a str, usize)> {
    let tag_bytes = tag_name.as_bytes();
    if tag_bytes.is_empty() {
        return None;
    }
    let bytes = xml.as_bytes();
    let content_start = find_open_tag_end(bytes, tag_bytes, from)?;
    let (close_start, next_pos) = find_close_tag(bytes, tag_bytes, content_start)?;
    Some((&xml[content_start..close_start], next_pos))
}

/// Checks tag boundary after `name_end`, returning `Some(Some(content_start))` if matched,
/// `Some(None)` if an attribute list has no closing `>` in the block, or `None` if tag name
/// continues with a non-boundary character (e.g. `<title2>`).
#[inline]
fn match_open_tag_boundary(bytes: &[u8], name_end: usize) -> Option<Option<usize>> {
    let after = bytes[name_end];
    if after == b'>' {
        Some(Some(name_end + 1))
    } else if after.is_ascii_whitespace() {
        Some(find_byte(&bytes[name_end + 1..], b'>').map(|rel| name_end + 1 + rel + 1))
    } else {
        None
    }
}

/// Single-pass scanner for RSS `<item>` blocks extracting first occurrences of
/// `title`, `link`, `pubDate`, and `guid`.
fn scan_rss_item(block: &str) -> (Option<&str>, Option<&str>, Option<&str>, Option<&str>) {
    const BIT_TITLE: u8 = 1 << 0;
    const BIT_LINK: u8 = 1 << 1;
    const BIT_PUBDATE: u8 = 1 << 2;
    const BIT_GUID: u8 = 1 << 3;
    const ALL_SEEN: u8 = BIT_TITLE | BIT_LINK | BIT_PUBDATE | BIT_GUID;

    let bytes = block.as_bytes();
    let len = bytes.len();
    let mut pos = 0;
    let mut seen = 0u8;
    let mut title = None;
    let mut link = None;
    let mut pub_date = None;
    let mut guid = None;

    while seen != ALL_SEEN && pos < len {
        let Some(rel_lt) = find_byte(&bytes[pos..], b'<') else {
            break;
        };
        let lt_pos = pos + rel_lt;
        let name_start = lt_pos + 1;
        if name_start + 4 >= len {
            break;
        }
        let (bit, name_end, tag_lower): (u8, usize, &[u8]) = match bytes[name_start] | 0x20 {
            b't' if (seen & BIT_TITLE) == 0
                && name_start + 5 < len
                && eq_ci_5(&bytes[name_start..name_start + 5], b"title") =>
            {
                (BIT_TITLE, name_start + 5, b"title")
            }
            b'l' if (seen & BIT_LINK) == 0
                && eq_ci_4(&bytes[name_start..name_start + 4], b"link") =>
            {
                (BIT_LINK, name_start + 4, b"link")
            }
            b'p' if (seen & BIT_PUBDATE) == 0
                && name_start + 7 < len
                && eq_ci_7(&bytes[name_start..name_start + 7], b"pubdate") =>
            {
                (BIT_PUBDATE, name_start + 7, b"pubdate")
            }
            b'g' if (seen & BIT_GUID) == 0
                && eq_ci_4(&bytes[name_start..name_start + 4], b"guid") =>
            {
                (BIT_GUID, name_start + 4, b"guid")
            }
            _ => {
                pos = name_start;
                continue;
            }
        };

        let content_start = match match_open_tag_boundary(bytes, name_end) {
            Some(Some(c)) => c,
            Some(None) => break,
            None => {
                pos = name_start;
                continue;
            }
        };
        seen |= bit;
        let Some((close_start, next_pos)) = find_close_tag(bytes, tag_lower, content_start) else {
            pos = content_start;
            continue;
        };
        let inner = &block[content_start..close_start];
        match bit {
            BIT_TITLE => title = Some(inner),
            BIT_LINK => link = Some(inner),
            BIT_PUBDATE => pub_date = Some(inner),
            BIT_GUID => guid = Some(inner),
            _ => {}
        }
        pos = next_pos;
    }

    (title, link, pub_date, guid)
}

type AtomEntrySlices<'a> = (
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
);

/// Single-pass scanner for Atom `<entry>` blocks extracting first occurrences of
/// `title`, `link`, `updated`, `published`, and `id`.
fn scan_atom_entry(block: &str) -> AtomEntrySlices<'_> {
    const BIT_TITLE: u8 = 1 << 0;
    const BIT_LINK: u8 = 1 << 1;
    const BIT_UPDATED: u8 = 1 << 2;
    const BIT_PUBLISHED: u8 = 1 << 3;
    const BIT_ID: u8 = 1 << 4;
    const ALL_SEEN: u8 = BIT_TITLE | BIT_LINK | BIT_UPDATED | BIT_PUBLISHED | BIT_ID;

    let bytes = block.as_bytes();
    let len = bytes.len();
    let mut pos = 0;
    let mut seen = 0u8;
    let mut title = None;
    let mut link = None;
    let mut updated = None;
    let mut published = None;
    let mut id = None;

    while seen != ALL_SEEN && pos < len {
        let Some(rel_lt) = find_byte(&bytes[pos..], b'<') else {
            break;
        };
        let lt_pos = pos + rel_lt;
        let name_start = lt_pos + 1;
        if name_start + 2 >= len {
            break;
        }
        let (bit, name_end, tag_lower): (u8, usize, &[u8]) = match bytes[name_start] | 0x20 {
            b't' if (seen & BIT_TITLE) == 0
                && name_start + 5 < len
                && eq_ci_5(&bytes[name_start..name_start + 5], b"title") =>
            {
                (BIT_TITLE, name_start + 5, b"title")
            }
            b'l' if (seen & BIT_LINK) == 0
                && name_start + 4 < len
                && eq_ci_4(&bytes[name_start..name_start + 4], b"link") =>
            {
                (BIT_LINK, name_start + 4, b"link")
            }
            b'u' if (seen & BIT_UPDATED) == 0
                && name_start + 7 < len
                && eq_ci_7(&bytes[name_start..name_start + 7], b"updated") =>
            {
                (BIT_UPDATED, name_start + 7, b"updated")
            }
            b'p' if (seen & BIT_PUBLISHED) == 0
                && name_start + 9 < len
                && eq_ci_9(&bytes[name_start..name_start + 9], b"published") =>
            {
                (BIT_PUBLISHED, name_start + 9, b"published")
            }
            b'i' if (seen & BIT_ID) == 0 && eq_ci_2(&bytes[name_start..name_start + 2], b"id") => {
                (BIT_ID, name_start + 2, b"id")
            }
            _ => {
                pos = name_start;
                continue;
            }
        };

        let content_start = match match_open_tag_boundary(bytes, name_end) {
            Some(Some(c)) => c,
            Some(None) => break,
            None => {
                pos = name_start;
                continue;
            }
        };
        seen |= bit;
        let Some((close_start, next_pos)) = find_close_tag(bytes, tag_lower, content_start) else {
            pos = content_start;
            continue;
        };
        let inner = &block[content_start..close_start];
        match bit {
            BIT_TITLE => title = Some(inner),
            BIT_LINK => link = Some(inner),
            BIT_UPDATED => updated = Some(inner),
            BIT_PUBLISHED => published = Some(inner),
            BIT_ID => id = Some(inner),
            _ => {}
        }
        pos = next_pos;
    }

    (title, link, updated, published, id)
}

pub fn extract_xml_tag(block: &str, tag_name: &str) -> Option<String> {
    let (inner, _) = find_next_xml_tag(block, tag_name, 0)?;
    decode_xml_non_empty(inner)
}

pub fn extract_atom_link_href(block: &str) -> Option<String> {
    let caps = ATOM_LINK_HREF_RE.captures(block)?;
    let href = caps.get(1)?.as_str();
    Some(decode_xml_entities(href))
}

fn finalize_feed_entries(
    mut collected: Vec<(ParsedFeedEntry, i64, usize)>,
    limit: usize,
) -> Vec<ParsedFeedEntry> {
    if collected.len() > 1 {
        collected.sort_unstable_by_key(|a| (std::cmp::Reverse(a.1), a.2));
    }
    collected.truncate(limit);
    collected.into_iter().map(|(entry, _, _)| entry).collect()
}

#[inline]
fn is_close_tag_4(bytes: &[u8], lt_pos: usize, lower: &[u8; 4]) -> bool {
    let name_start = lt_pos + 2;
    let name_end = name_start + 4;
    name_end < bytes.len()
        && bytes[lt_pos + 1] == b'/'
        && eq_ci_4(&bytes[name_start..name_end], lower)
        && bytes[name_end] == b'>'
}

#[inline]
fn is_close_tag_5(bytes: &[u8], lt_pos: usize, lower: &[u8; 5]) -> bool {
    let name_start = lt_pos + 2;
    let name_end = name_start + 5;
    name_end < bytes.len()
        && bytes[lt_pos + 1] == b'/'
        && eq_ci_5(&bytes[name_start..name_end], lower)
        && bytes[name_end] == b'>'
}

#[inline]
fn is_close_tag_7(bytes: &[u8], lt_pos: usize, lower: &[u8; 7]) -> bool {
    let name_start = lt_pos + 2;
    let name_end = name_start + 7;
    name_end < bytes.len()
        && bytes[lt_pos + 1] == b'/'
        && eq_ci_7(&bytes[name_start..name_end], lower)
        && bytes[name_end] == b'>'
}

/// Finds `</tag>` or `</item>` starting at `from`.
/// Returns `Ok((close_start, next_pos))` if `</tag>` comes first,
/// or `Err(Some(item_next_pos))` if `</item>` closes the enclosing item first,
/// or `Err(None)` if neither is found before EOF.
#[inline]
fn find_close_rss_field(
    bytes: &[u8],
    bit: u8,
    from: usize,
) -> Result<(usize, usize), Option<usize>> {
    const BIT_TITLE: u8 = 1 << 0;
    const BIT_LINK: u8 = 1 << 1;
    const BIT_PUBDATE: u8 = 1 << 2;
    const BIT_GUID: u8 = 1 << 3;

    let mut pos = from;
    while pos < bytes.len() {
        let Some(rel_lt) = find_byte(&bytes[pos..], b'<') else {
            return Err(None);
        };
        let lt_pos = pos + rel_lt;
        if lt_pos + 1 < bytes.len() && bytes[lt_pos + 1] == b'/' {
            let matched = match bit {
                BIT_TITLE => is_close_tag_5(bytes, lt_pos, b"title"),
                BIT_LINK => is_close_tag_4(bytes, lt_pos, b"link"),
                BIT_PUBDATE => is_close_tag_7(bytes, lt_pos, b"pubdate"),
                BIT_GUID => is_close_tag_4(bytes, lt_pos, b"guid"),
                _ => false,
            };
            if matched {
                let tag_len = match bit {
                    BIT_TITLE => 5,
                    BIT_PUBDATE => 7,
                    _ => 4,
                };
                return Ok((lt_pos, lt_pos + 2 + tag_len + 1));
            }
            if is_close_tag_4(bytes, lt_pos, b"item") {
                return Err(Some(lt_pos + 7));
            }
        }
        pos = lt_pos + 1;
    }
    Err(None)
}

/// True single-pass RSS `<item>` scanner: traverses `xml` once, extracting first occurrences
/// of `title`, `link`, `pubDate`, and `guid` inside each `<item>...</item>` without re-scanning
/// item bodies.
fn collect_rss_entries(xml: &str, limit: usize) -> Vec<(ParsedFeedEntry, i64, usize)> {
    const BIT_TITLE: u8 = 1 << 0;
    const BIT_LINK: u8 = 1 << 1;
    const BIT_PUBDATE: u8 = 1 << 2;
    const BIT_GUID: u8 = 1 << 3;
    const ALL_SEEN: u8 = BIT_TITLE | BIT_LINK | BIT_PUBDATE | BIT_GUID;

    let est_cap = (xml.len() / 256).clamp(4, 64).min(limit);
    let mut collected = Vec::with_capacity(est_cap);

    let bytes = xml.as_bytes();
    let len = bytes.len();
    let mut cursor = 0;

    while cursor < len {
        let Some(rel_lt) = find_byte(&bytes[cursor..], b'<') else {
            break;
        };
        let lt_pos = cursor + rel_lt;
        let name_start = lt_pos + 1;
        if name_start + 4 >= len {
            break;
        }
        if !eq_ci_4(&bytes[name_start..name_start + 4], b"item") {
            cursor = name_start;
            continue;
        }
        let item_start = match match_open_tag_boundary(bytes, name_start + 4) {
            Some(Some(c)) => c,
            Some(None) => break,
            None => {
                cursor = name_start;
                continue;
            }
        };

        let mut pos = item_start;
        let mut seen = 0u8;
        let mut title_raw: Option<&str> = None;
        let mut link_raw: Option<&str> = None;
        let mut pub_date_raw: Option<&str> = None;
        let mut guid_raw: Option<&str> = None;
        let mut item_closed_at: Option<usize> = None;
        let mut had_unclosed_field = false;

        while pos < len {
            let Some(rel_lt) = find_byte(&bytes[pos..], b'<') else {
                break;
            };
            let lt_pos = pos + rel_lt;
            if lt_pos + 1 < len && bytes[lt_pos + 1] == b'/' {
                if is_close_tag_4(bytes, lt_pos, b"item") {
                    item_closed_at = Some(lt_pos + 7);
                    break;
                }
                pos = lt_pos + 2;
                continue;
            }
            if seen == ALL_SEEN {
                pos = lt_pos + 1;
                continue;
            }
            let inner_name = lt_pos + 1;
            if inner_name + 4 >= len {
                pos = inner_name;
                continue;
            }
            let (bit, inner_end): (u8, usize) = match bytes[inner_name] | 0x20 {
                b't' if (seen & BIT_TITLE) == 0
                    && inner_name + 5 < len
                    && eq_ci_5(&bytes[inner_name..inner_name + 5], b"title") =>
                {
                    (BIT_TITLE, inner_name + 5)
                }
                b'l' if (seen & BIT_LINK) == 0
                    && eq_ci_4(&bytes[inner_name..inner_name + 4], b"link") =>
                {
                    (BIT_LINK, inner_name + 4)
                }
                b'p' if (seen & BIT_PUBDATE) == 0
                    && inner_name + 7 < len
                    && eq_ci_7(&bytes[inner_name..inner_name + 7], b"pubdate") =>
                {
                    (BIT_PUBDATE, inner_name + 7)
                }
                b'g' if (seen & BIT_GUID) == 0
                    && eq_ci_4(&bytes[inner_name..inner_name + 4], b"guid") =>
                {
                    (BIT_GUID, inner_name + 4)
                }
                _ => {
                    pos = inner_name;
                    continue;
                }
            };

            let content_start = match match_open_tag_boundary(bytes, inner_end) {
                Some(Some(c)) => c,
                Some(None) => break,
                None => {
                    pos = inner_name;
                    continue;
                }
            };
            seen |= bit;
            match find_close_rss_field(bytes, bit, content_start) {
                Ok((close_start, next_pos)) => {
                    let inner = &xml[content_start..close_start];
                    match bit {
                        BIT_TITLE => title_raw = Some(inner),
                        BIT_LINK => link_raw = Some(inner),
                        BIT_PUBDATE => pub_date_raw = Some(inner),
                        BIT_GUID => guid_raw = Some(inner),
                        _ => {}
                    }
                    pos = next_pos;
                }
                Err(Some(closed_at)) => {
                    // `</item>` appeared before `</field>`, so preserve exact behavior by
                    // resuming scan inside `[content_start, closed_at - 7)` for other fields.
                    had_unclosed_field = true;
                    item_closed_at = Some(closed_at);
                    break;
                }
                Err(None) => {
                    // Neither `</field>` nor `</item>` exists in the remainder of `xml`.
                    break;
                }
            }
        }

        let Some(next_cursor) = item_closed_at else {
            // No closing `</item>` found; match original `find_next_xml_tag` behavior.
            break;
        };
        cursor = next_cursor;

        if had_unclosed_field {
            // Fallback only for rare unclosed inner tags inside an `<item>`.
            let block = &xml[item_start..next_cursor - 7];
            let (tr, lr, pr, gr) = scan_rss_item(block);
            title_raw = tr;
            link_raw = lr;
            pub_date_raw = pr;
            guid_raw = gr;
        }

        let Some(title) = title_raw.and_then(decode_xml_non_empty) else {
            continue;
        };
        let url = link_raw.and_then(decode_xml_non_empty);
        let published_raw = pub_date_raw.and_then(decode_xml_non_empty);
        let id = guid_raw
            .and_then(decode_xml_non_empty)
            .or_else(|| url.clone())
            .unwrap_or_else(|| title.clone());
        let ts_ms = published_raw
            .as_deref()
            .and_then(parse_date_ms)
            .unwrap_or(i64::MIN);
        let idx = collected.len();
        collected.push((
            ParsedFeedEntry {
                title,
                url,
                published_raw,
                id,
            },
            ts_ms,
            idx,
        ));
    }

    collected
}

pub fn parse_rss_or_atom_entries(xml: &str, limit: usize) -> Vec<ParsedFeedEntry> {
    if limit == 0 {
        return Vec::new();
    }

    let collected = collect_rss_entries(xml, limit);
    if !collected.is_empty() {
        return finalize_feed_entries(collected, limit);
    }

    let est_cap = (xml.len() / 256).clamp(4, 64).min(limit);
    let mut collected = Vec::with_capacity(est_cap);
    let mut cursor = 0;
    while let Some((block, next_cursor)) = find_next_xml_tag(xml, "entry", cursor) {
        cursor = next_cursor;
        let (title_raw, link_raw, updated_raw, published_raw, id_raw) = scan_atom_entry(block);
        let Some(title) = title_raw.and_then(decode_xml_non_empty) else {
            continue;
        };
        let url = extract_atom_link_href(block).or_else(|| link_raw.and_then(decode_xml_non_empty));
        let published_raw = updated_raw
            .and_then(decode_xml_non_empty)
            .or_else(|| published_raw.and_then(decode_xml_non_empty));
        let id = id_raw
            .and_then(decode_xml_non_empty)
            .or_else(|| url.clone())
            .unwrap_or_else(|| title.clone());
        let ts_ms = published_raw
            .as_deref()
            .and_then(parse_date_ms)
            .unwrap_or(i64::MIN);
        let idx = collected.len();
        collected.push((
            ParsedFeedEntry {
                title,
                url,
                published_raw,
                id,
            },
            ts_ms,
            idx,
        ));
    }

    finalize_feed_entries(collected, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_scanner_handles_attributes_case_boundaries_and_nested_like_names() {
        let xml = r#"<rss><channel>
            <items><item><title>Skip wrong wrapper?</title></item></items>
            <item/>
            <ITEM id="1" class="lead"><TITLE type="text">A &amp; B</title2></TITLE><link>https://x.test/1</link><pubDate>Tue, 01 Dec 2026 09:00:00 UTC</pubDate></ITEM>
            <item><title><![CDATA[  Trim   me	&amp;  &#x27;ok&#x27;  ]]></title><link>https://x.test/2</link><pubDate>Tue, 01 Dec 2026 10:00:00 GMT</pubDate></item>
        </channel></rss>"#;

        let entries = parse_rss_or_atom_entries(xml, 10);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].title, "Trim me & 'ok'");
        assert_eq!(entries[1].title, "A & B</title2>");
        assert_eq!(entries[2].title, "Skip wrong wrapper?");
        assert_eq!(extract_xml_tag("<title2>no</title2>", "title"), None);
        assert_eq!(extract_xml_tag("<title/>", "title"), None);
        assert_eq!(
            extract_xml_tag("<TITLE lang=\"en\">Hi</title>", "title").as_deref(),
            Some("Hi")
        );
    }

    #[test]
    fn single_pass_rss_and_atom_edge_cases() {
        // Out-of-order tags, empty first title blocks entry (matching original), duplicate tags keep first,
        // unclosed tag does not hide later tags, attribute with no closing '>' terminates cleanly.
        let rss = r#"<rss><channel>
            <item><link>https://x.test/no-title</link><title>   </title><title>Second</title></item>
            <item><guid>g1</guid><link>https://x.test/1</link><title2>bad</title2><title>First</title><title>Dup</title><guid>g2</guid><pubDate>Tue, 01 Dec 2026 09:30:00 GMT</pubDate></item>
            <item><title>Unclosed link<link>https://x.test/unclosed<pubDate>Tue, 01 Dec 2026 08:00:00 GMT</pubDate></title></item>
            <item><title>Valid after unclosed</title><guid>g3</guid></item>
        </channel></rss>"#;
        let entries = parse_rss_or_atom_entries(rss, 10);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].title, "First");
        assert_eq!(entries[0].id, "g1");
        assert_eq!(entries[0].url.as_deref(), Some("https://x.test/1"));
        assert_eq!(entries[1].title, "Unclosed link<link>https://x.test/unclosed<pubDate>Tue, 01 Dec 2026 08:00:00 GMT</pubDate>");
        assert_eq!(entries[2].title, "Valid after unclosed");
        assert_eq!(entries[2].id, "g3");

        let atom = r#"<feed>
            <entry>
                <ID>atom-1</ID>
                <TITLE type="html">Alpha &amp; Beta</TITLE>
                <link rel="alternate" href="https://example.com/a?x=1&amp;y=2" />
                <published>2026-12-01T08:00:00Z</published>
                <updated>2026-12-01T10:00:00.250+01:00</updated>
            </entry>
            <entry>
                <title>Gamma</title>
                <link>https://example.com/g</link>
                <published>2026-12-01T12:00:00Z</published>
            </entry>
        </feed>"#;
        let atom_entries = parse_rss_or_atom_entries(atom, 10);
        assert_eq!(atom_entries.len(), 2);
        assert_eq!(atom_entries[0].title, "Gamma");
        assert_eq!(
            atom_entries[0].url.as_deref(),
            Some("https://example.com/g")
        );
        assert_eq!(atom_entries[0].id, "https://example.com/g");
        assert_eq!(atom_entries[1].title, "Alpha & Beta");
        assert_eq!(
            atom_entries[1].url.as_deref(),
            Some("https://example.com/a?x=1&y=2")
        );
        assert_eq!(atom_entries[1].id, "atom-1");
        assert_eq!(
            atom_entries[1].published_raw.as_deref(),
            Some("2026-12-01T10:00:00.250+01:00")
        );
    }

    #[test]
    fn entity_decoding_and_whitespace_collapse_preserve_unknown_entities() {
        assert_eq!(collapse_whitespace_trim("  \t\n  "), "");
        assert_eq!(
            collapse_whitespace_trim(" \nfoo\t\tbar\u{00a0} baz \r\n"),
            "foo bar baz"
        );
        assert_eq!(collapse_whitespace_trim("\u{00a0}hi\u{00a0}"), "hi");
        assert_eq!(
            decode_html_entities(" &foo&amp; &unknown; &amp;amp; &nbsp; &#39;x&#39; &bare"),
            "&foo& &unknown; &amp; 'x' &bare"
        );
        assert_eq!(
            decode_xml_entities("<![CDATA[  A&#65; &#x42; &#xD800; &#999999999999; &foo&lt; &#+1; &#x+1; &#X41; ]]>"),
            "AA B &#xD800; &#999999999999; &foo< &#+1; &#x+1; &#X41;"
        );
        assert_eq!(
            decode_xml_entities("<![CDATA[unclosed"),
            "<![CDATA[unclosed"
        );
        assert_eq!(
            decode_xml_entities("&#32;  foo &#10; &#xA0; bar &amp; &#32;"),
            "foo bar &"
        );
        assert_eq!(decode_xml_entities("&a\u{00a0} b&amp;c  d"), "&a b&c d");
        assert_eq!(
            decode_xml_entities("12345678 &amp;  90123456\t&apos;x&apos; &"),
            "12345678 & 90123456 'x' &"
        );
        assert_eq!(
            decode_xml_entities("foo &amp;bar\x01baz"),
            "foo &bar\x01baz"
        );
        assert_eq!(decode_xml_entities("foo &amp;bar &amp;"), "foo &bar &");
        assert_eq!(
            decode_xml_entities("  <![CDATA[a &amp; b]]>  "),
            "<![CDATA[a & b]]>"
        );
        assert_eq!(
            parse_date_ms("Tue, 01 Dec 2026 09:30:00 GMT"),
            parse_date_ms("2026-12-01T09:30:00Z")
        );
        assert_eq!(
            parse_date_ms("Tue, 01 Dec 2026 09:30:00 UTC"),
            parse_date_ms("2026-12-01T09:30:00Z")
        );
    }

    #[test]
    fn fast_date_parser_matches_chrono_fallback() {
        let cases = [
            "",
            "   ",
            "Tue, 01 Dec 2026 09:30:00 GMT",
            "Tue, 01 Dec 2026 09:30:00 UTC",
            "tue, 01 dec 2026 09:30:00 gmt",
            "Tue, 01 Dec 2026 09:30:00 utc",
            "Tue, 02 Dec 2026 01:30:00 GMT",
            "Wed, 02 Dec 2026 01:30:00 GMT",
            "Tue, 01 Dec 2026 11:30:00 +0200",
            "Tue, 01 Dec 2026 04:30:00 -0500",
            "Sat, 29 Feb 2020 23:59:59 +0000",
            "Mon, 29 Feb 2021 00:00:00 GMT",
            "Sat, 01 Jan 0000 00:00:00 GMT",
            "Tue, 1 Dec 2026 09:30:00 GMT",
            "2026-12-01T09:30:00Z",
            "2026-12-01t09:30:00z",
            "2026-12-01T09:30:00.5Z",
            "2026-12-01T09:30:00.123456Z",
            "2026-12-01T09:30:00.1234567890Z",
            "2026-12-01T11:30:00+02:00",
            "2026-12-01T04:30:00-05:00",
            "2026-12-01T09:30Z",
            "2026-12-01T09:30z",
            "2026-12-01T11:30+02:00",
            "2026-12-01T11:30+0200",
            "2026-12-01t11:30+02:00",
            "2026-12-01",
            "2026-02-29",
            "2024-02-29",
            "1969-12-31T23:59:59Z",
            "1970-01-01T00:00:00.000Z",
            "2026-12-01T24:00:00Z",
            "2026-12-01T09:30:60Z",
            "Tue, 01 Dec 2026 09:30:00 +2400",
            "Tue, 01 Dec 2026 09:30:00 EST",
            "2026-12-01T09:30:00.Z",
            "  2026-12-01T09:30:00Z  ",
        ];
        for input in cases {
            assert_eq!(
                parse_date_ms(input),
                parse_date_ms_chrono_fallback(input.trim()),
                "mismatch for {input:?}"
            );
        }
    }

    #[test]
    fn sample_rss_20_items_preserves_order_and_decoding() {
        let mut items = String::with_capacity(6400);
        for i in 0..20usize {
            let day = 1 + (i % 28);
            let hour = i % 24;
            let id = 40_000_000 + i;
            items.push_str(&format!(
                "  <item>\n    <title>Breaking: Team {i} trades Star Player #{i} &amp; picks &apos;2027&apos; - ESPN</title>\n    <link>https://www.espn.com/nba/story/_/id/{id}?utm_source=rss&amp;ref=feed</link>\n    <pubDate>Tue, {day:02} Dec 2026 {hour:02}:30:00 GMT</pubDate>\n    <guid>espn-item-{id}</guid>\n  </item>\n"
            ));
        }
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\"><channel><title>Sports News</title>\n{items}</channel></rss>"
        );
        let entries = parse_rss_or_atom_entries(&xml, 20);
        assert_eq!(entries.len(), 20);
        assert_eq!(entries[0].id, "espn-item-40000014");
        assert_eq!(
            entries[0].title,
            "Breaking: Team 14 trades Star Player #14 & picks '2027' - ESPN"
        );
        assert_eq!(
            entries[0].url.as_deref(),
            Some("https://www.espn.com/nba/story/_/id/40000014?utm_source=rss&ref=feed")
        );
        assert_eq!(entries[1].id, "espn-item-40000007");
        assert_eq!(entries[2].id, "espn-item-40000000");
        assert_eq!(entries[19].id, "espn-item-40000019");
    }
}
