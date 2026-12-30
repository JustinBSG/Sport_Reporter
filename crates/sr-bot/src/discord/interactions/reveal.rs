//! Shared reveal button builder and bounded, TTL-expiring, in-flight-deduplicating cache
//! matching `src/discord/interactions/reveal.ts`.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sr_core::domain::{BoxError, BoxFuture};
use sr_core::embed::{ActionRow, Attachment, Button, Embed};
use tokio::sync::broadcast;

pub const MAX_REVEAL_CACHE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_REVEAL_CACHE_ENTRIES: usize = 10;
pub const DEFAULT_REVEAL_CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RevealPayload {
    pub content: Option<String>,
    pub embeds: Vec<Embed>,
    pub files: Vec<Attachment>,
}

impl RevealPayload {
    pub fn total_file_bytes(&self) -> usize {
        self.files.iter().map(|f| f.data.len()).sum()
    }
}

/// Abstract ephemeral reveal interaction surface so handlers work with Twilight and test mocks.
pub trait RevealInteraction: Send + Sync {
    fn custom_id(&self) -> &str;
    fn user_id(&self) -> &str;
    fn username(&self) -> &str;
    fn defer_ephemeral(&self) -> BoxFuture<'_, Result<(), BoxError>>;
    fn edit_reply(&self, payload: RevealPayload) -> BoxFuture<'_, Result<(), BoxError>>;
}

/// Builds a single-button secondary action row for spoiler-safe reveal interactions.
pub fn reveal_button(custom_id: &str, label: &str) -> ActionRow {
    ActionRow::new(vec![Button::secondary(custom_id, label)])
}

pub fn default_reveal_button(custom_id: &str) -> ActionRow {
    reveal_button(custom_id, "Reveal Match Stats & Graphs")
}

struct CacheEntry {
    payload: RevealPayload,
    bytes: usize,
    expires_at: Instant,
}

type SharedLoadResult = Result<RevealPayload, String>;

struct CacheState {
    entries: HashMap<String, CacheEntry>,
    order: VecDeque<String>,
    cached_bytes: usize,
    pending: HashMap<String, broadcast::Sender<SharedLoadResult>>,
}

/// Bounded in-memory cache (`8 MB`, `10` entries, `60s` TTL) with concurrent in-flight dedup.
#[derive(Clone)]
pub struct RevealCache {
    state: Arc<Mutex<CacheState>>,
    max_bytes: usize,
    max_entries: usize,
    ttl: Duration,
}

impl Default for RevealCache {
    fn default() -> Self {
        Self::new(
            MAX_REVEAL_CACHE_BYTES,
            MAX_REVEAL_CACHE_ENTRIES,
            DEFAULT_REVEAL_CACHE_TTL,
        )
    }
}

impl RevealCache {
    pub fn new(max_bytes: usize, max_entries: usize, ttl: Duration) -> Self {
        Self {
            state: Arc::new(Mutex::new(CacheState {
                entries: HashMap::new(),
                order: VecDeque::new(),
                cached_bytes: 0,
                pending: HashMap::new(),
            })),
            max_bytes,
            max_entries,
            ttl,
        }
    }

    pub fn entry_count(&self) -> usize {
        let mut state = self.state.lock().expect("reveal cache mutex poisoned");
        Self::purge_expired(&mut state, Instant::now());
        state.entries.len()
    }

    pub fn cached_bytes(&self) -> usize {
        let mut state = self.state.lock().expect("reveal cache mutex poisoned");
        Self::purge_expired(&mut state, Instant::now());
        state.cached_bytes
    }

    pub fn clear(&self) {
        let mut state = self.state.lock().expect("reveal cache mutex poisoned");
        state.entries.clear();
        state.order.clear();
        state.cached_bytes = 0;
        state.pending.clear();
    }

    fn purge_expired(state: &mut CacheState, now: Instant) {
        let expired: Vec<String> = state
            .entries
            .iter()
            .filter(|(_, entry)| entry.expires_at <= now)
            .map(|(key, _)| key.clone())
            .collect();
        for key in expired {
            Self::evict_key(state, &key);
        }
    }

    fn evict_key(state: &mut CacheState, key: &str) {
        if let Some(entry) = state.entries.remove(key) {
            state.cached_bytes = state.cached_bytes.saturating_sub(entry.bytes);
            if let Some(pos) = state.order.iter().position(|k| k == key) {
                state.order.remove(pos);
            }
        }
    }

    fn remember_locked(
        state: &mut CacheState,
        key: &str,
        payload: &RevealPayload,
        max_bytes: usize,
        max_entries: usize,
        ttl: Duration,
    ) {
        let bytes = payload.total_file_bytes();
        if max_entries == 0 || bytes > max_bytes {
            return;
        }
        let now = Instant::now();
        Self::purge_expired(state, now);
        Self::evict_key(state, key);

        while state.entries.len() >= max_entries || state.cached_bytes + bytes > max_bytes {
            let Some(oldest) = state.order.pop_front() else {
                break;
            };
            if let Some(entry) = state.entries.remove(&oldest) {
                state.cached_bytes = state.cached_bytes.saturating_sub(entry.bytes);
            }
        }

        state.order.push_back(key.to_owned());
        state.entries.insert(
            key.to_owned(),
            CacheEntry {
                payload: payload.clone(),
                bytes,
                expires_at: now + ttl,
            },
        );
        state.cached_bytes += bytes;
    }

    /// Loads a reveal payload, reusing completed cached entries or joining an in-flight load.
    ///
    /// Only results with `completed == true` are stored in the cache.
    pub async fn load_reveal<F, Fut>(
        &self,
        key: Option<&str>,
        loader: F,
    ) -> Result<RevealPayload, BoxError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<(RevealPayload, bool), BoxError>>,
    {
        let Some(cache_key) = key else {
            let (payload, _completed) = loader().await?;
            return Ok(payload);
        };

        let existing_rx = {
            let mut state = self.state.lock().expect("reveal cache mutex poisoned");
            Self::purge_expired(&mut state, Instant::now());
            if let Some(entry) = state.entries.get(cache_key) {
                return Ok(entry.payload.clone());
            }
            if let Some(tx) = state.pending.get(cache_key) {
                Some(tx.subscribe())
            } else {
                let (tx, _rx) = broadcast::channel(1);
                state.pending.insert(cache_key.to_owned(), tx);
                None
            }
        };

        if let Some(mut rx) = existing_rx {
            return match rx.recv().await {
                Ok(Ok(payload)) => Ok(payload),
                Ok(Err(msg)) => Err(msg.into()),
                Err(_) => Err("In-flight reveal load was cancelled".into()),
            };
        }

        let result = loader().await;
        let tx = {
            let mut state = self.state.lock().expect("reveal cache mutex poisoned");
            if let Ok((ref payload, true)) = result {
                Self::remember_locked(
                    &mut state,
                    cache_key,
                    payload,
                    self.max_bytes,
                    self.max_entries,
                    self.ttl,
                );
            }
            state.pending.remove(cache_key)
        };

        match result {
            Ok((payload, _completed)) => {
                if let Some(sender) = tx {
                    let _ = sender.send(Ok(payload.clone()));
                }
                Ok(payload)
            }
            Err(err) => {
                let msg = err.to_string();
                if let Some(sender) = tx {
                    let _ = sender.send(Err(msg));
                }
                Err(err)
            }
        }
    }
}
