//! Team catalog seeding, ranked autocomplete search, and guild subscriptions repository
//! matching `src/db/subscriptions.ts`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use rusqlite::{params, Connection, OptionalExtension, Row};
use sr_core::domain::{LeagueCode, TeamCatalogEntry, TeamSubscription};

use crate::database::Database;
use crate::error::{now_iso, parse_row_enum, DbError, DbResult};

const UPSERT_CATALOG_SQL: &str =
    "INSERT INTO team_catalog (league_code, external_team_id, display_name, aliases_json, updated_at)
     VALUES (?1, ?2, ?3, ?4, ?5)
     ON CONFLICT(league_code, external_team_id) DO UPDATE SET
       display_name = excluded.display_name,
       aliases_json = excluded.aliases_json,
       updated_at = excluded.updated_at";

const GET_CATALOG_TEAM_SQL: &str =
    "SELECT league_code, external_team_id, display_name, aliases_json, updated_at
     FROM team_catalog
     WHERE league_code = ?1 AND external_team_id = ?2";

const LIST_CATALOG_BY_LEAGUE_SQL: &str =
    "SELECT league_code, external_team_id, display_name, aliases_json, updated_at
     FROM team_catalog
     WHERE league_code = ?1
     ORDER BY display_name ASC";

const INSERT_SUBSCRIPTION_SQL: &str =
    "INSERT OR IGNORE INTO subscriptions (
       guild_id, league_code, external_team_id, canonical_name, added_by_id, added_by_name, created_at
     )
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";

const GET_SUBSCRIPTION_SQL: &str =
    "SELECT id, guild_id, league_code, external_team_id, canonical_name, added_by_id, added_by_name, created_at
     FROM subscriptions
     WHERE guild_id = ?1 AND league_code = ?2 AND external_team_id = ?3";

const DELETE_SUBSCRIPTION_SQL: &str =
    "DELETE FROM subscriptions
     WHERE guild_id = ?1 AND league_code = ?2 AND external_team_id = ?3
     RETURNING id, guild_id, league_code, external_team_id, canonical_name, added_by_id, added_by_name, created_at";

const LIST_SUBSCRIPTIONS_BY_LEAGUE_SQL: &str =
    "SELECT id, guild_id, league_code, external_team_id, canonical_name, added_by_id, added_by_name, created_at
     FROM subscriptions
     WHERE guild_id = ?1 AND league_code = ?2
     ORDER BY league_code ASC, canonical_name ASC";

const LIST_ALL_SUBSCRIPTIONS_SQL: &str =
    "SELECT id, guild_id, league_code, external_team_id, canonical_name, added_by_id, added_by_name, created_at
     FROM subscriptions
     WHERE guild_id = ?1
     ORDER BY league_code ASC, canonical_name ASC";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddSubscriptionInput {
    pub guild_id: String,
    pub league_code: LeagueCode,
    pub external_team_id: String,
    pub canonical_name: String,
    pub added_by_id: String,
    pub added_by_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddSubscriptionResult {
    pub created: bool,
    pub subscription: TeamSubscription,
}

struct SearchEntry {
    team: TeamCatalogEntry,
    id: String,
    names: Vec<String>,
}

#[derive(Default)]
struct SubscriptionCache {
    search_index: HashMap<LeagueCode, Vec<SearchEntry>>,
    catalog_aliases_by_league: HashMap<LeagueCode, HashMap<String, Vec<String>>>,
}

fn parse_aliases(raw: &str) -> Vec<String> {
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(serde_json::Value::Array(items)) => items
            .into_iter()
            .filter_map(|item| match item {
                serde_json::Value::String(s) => Some(s),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn map_catalog_row(row: &Row<'_>) -> rusqlite::Result<TeamCatalogEntry> {
    let league_raw: String = row.get(0)?;
    let aliases_raw: String = row.get(3)?;
    Ok(TeamCatalogEntry {
        league_code: parse_row_enum(0, league_raw)?,
        external_team_id: row.get(1)?,
        display_name: row.get(2)?,
        aliases: parse_aliases(&aliases_raw),
        updated_at: Some(row.get(4)?),
    })
}

fn map_subscription_row(row: &Row<'_>) -> rusqlite::Result<TeamSubscription> {
    let league_raw: String = row.get(2)?;
    Ok(TeamSubscription {
        id: row.get(0)?,
        guild_id: row.get(1)?,
        league_code: parse_row_enum(2, league_raw)?,
        external_team_id: row.get(3)?,
        canonical_name: row.get(4)?,
        added_by_id: row.get(5)?,
        added_by_name: row.get(6)?,
        created_at: row.get(7)?,
    })
}

fn score_match(entry: &SearchEntry, query: &str) -> Option<usize> {
    if query.is_empty() || entry.id == query || entry.names.iter().any(|name| name == query) {
        return Some(0);
    }
    if entry.names.iter().any(|name| name.starts_with(query)) {
        return Some(1);
    }
    if entry.id.contains(query) || entry.names.iter().any(|name| name.contains(query)) {
        Some(2)
    } else {
        None
    }
}

fn build_search_entries(mut teams: Vec<TeamCatalogEntry>) -> Vec<SearchEntry> {
    teams.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
            .then_with(|| a.display_name.cmp(&b.display_name))
    });
    teams
        .into_iter()
        .map(|team| {
            let id = team.external_team_id.to_lowercase();
            let mut names = Vec::with_capacity(1 + team.aliases.len());
            names.push(team.display_name.to_lowercase());
            for alias in &team.aliases {
                names.push(alias.to_lowercase());
            }
            SearchEntry { team, id, names }
        })
        .collect()
}

#[derive(Clone)]
pub struct SubscriptionRepository {
    db: Database,
    cache: Arc<Mutex<SubscriptionCache>>,
}

impl SubscriptionRepository {
    pub fn new(db: Database) -> Self {
        Self {
            db,
            cache: Arc::new(Mutex::new(SubscriptionCache::default())),
        }
    }

    fn lock_cache(&self) -> DbResult<std::sync::MutexGuard<'_, SubscriptionCache>> {
        self.cache
            .lock()
            .map_err(|_| DbError::LockPoisoned("subscription cache"))
    }

    /// Upserts all catalog entries inside a single transaction and invalidates search caches.
    pub fn seed_team_catalog(&self, entries: &[TeamCatalogEntry]) -> DbResult<usize> {
        let now = now_iso();
        let mut conn = self.db.lock()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(UPSERT_CATALOG_SQL)?;
            for item in entries {
                let aliases_json = serde_json::to_string(&item.aliases)?;
                stmt.execute(params![
                    item.league_code.as_str(),
                    item.external_team_id,
                    item.display_name,
                    aliases_json,
                    now
                ])?;
            }
        }
        tx.commit()?;

        // Clear caches while holding the DB lock so concurrent misses cannot repopulate stale rows.
        let mut cache = self.lock_cache()?;
        cache.search_index.clear();
        cache.catalog_aliases_by_league.clear();
        Ok(entries.len())
    }

    pub fn get_catalog_team(
        &self,
        league_code: LeagueCode,
        external_team_id: &str,
    ) -> DbResult<Option<TeamCatalogEntry>> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(GET_CATALOG_TEAM_SQL)?;
        Ok(stmt
            .query_row(
                params![league_code.as_str(), external_team_id],
                map_catalog_row,
            )
            .optional()?)
    }

    pub fn list_catalog_by_league(
        &self,
        league_code: LeagueCode,
    ) -> DbResult<Vec<TeamCatalogEntry>> {
        let conn = self.db.lock()?;
        Self::list_catalog_by_league_with_conn(&conn, league_code)
    }

    fn list_catalog_by_league_with_conn(
        conn: &Connection,
        league_code: LeagueCode,
    ) -> DbResult<Vec<TeamCatalogEntry>> {
        let mut stmt = conn.prepare_cached(LIST_CATALOG_BY_LEAGUE_SQL)?;
        let rows = stmt.query_map(params![league_code.as_str()], map_catalog_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Ranked autocomplete search capped to Discord's 25-choice limit (`[1, 25]`).
    pub fn search_catalog(
        &self,
        league_code: LeagueCode,
        query: &str,
        limit: usize,
    ) -> DbResult<Vec<TeamCatalogEntry>> {
        let capped_limit = limit.clamp(1, 25);
        let normalized = query.trim().to_lowercase();

        if let Some(results) = {
            let cache = self.lock_cache()?;
            cache
                .search_index
                .get(&league_code)
                .map(|entries| rank_entries(entries, &normalized, capped_limit))
        } {
            return Ok(results);
        }

        let conn = self.db.lock()?;
        let mut cache = self.lock_cache()?;
        let entries = match cache.search_index.get(&league_code) {
            Some(existing) => existing,
            None => {
                let teams = Self::list_catalog_by_league_with_conn(&conn, league_code)?;
                cache
                    .search_index
                    .entry(league_code)
                    .or_insert_with(|| build_search_entries(teams))
            }
        };
        Ok(rank_entries(entries, &normalized, capped_limit))
    }

    pub fn find_catalog_team_by_query(
        &self,
        league_code: LeagueCode,
        raw_input: &str,
    ) -> DbResult<Option<TeamCatalogEntry>> {
        let trimmed = raw_input.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }

        if let Some(by_id) = self.get_catalog_team(league_code, trimmed)? {
            return Ok(Some(by_id));
        }

        let matches = self.search_catalog(league_code, trimmed, 2)?;
        match matches.as_slice() {
            [] => Ok(None),
            [only] => Ok(Some(only.clone())),
            [first, ..] => {
                // Exact matches precede ambiguous prefixes and substrings.
                let normalized = trimmed.to_lowercase();
                let is_exact = first.external_team_id.to_lowercase() == normalized
                    || first.display_name.to_lowercase() == normalized
                    || first
                        .aliases
                        .iter()
                        .any(|alias| alias.to_lowercase() == normalized);
                Ok(is_exact.then(|| first.clone()))
            }
        }
    }

    pub fn add_subscription(
        &self,
        input: &AddSubscriptionInput,
    ) -> DbResult<AddSubscriptionResult> {
        let conn = self.db.lock()?;
        Self::add_subscription_with_conn(&conn, input)
    }

    pub(crate) fn add_subscription_with_conn(
        conn: &Connection,
        input: &AddSubscriptionInput,
    ) -> DbResult<AddSubscriptionResult> {
        let now = now_iso();
        let changes = {
            let mut stmt = conn.prepare_cached(INSERT_SUBSCRIPTION_SQL)?;
            stmt.execute(params![
                input.guild_id,
                input.league_code.as_str(),
                input.external_team_id,
                input.canonical_name,
                input.added_by_id,
                input.added_by_name,
                now
            ])?
        };
        let subscription = Self::get_subscription_with_conn(
            conn,
            &input.guild_id,
            input.league_code,
            &input.external_team_id,
        )?
        .ok_or_else(|| {
            DbError::MissingRow("Failed to read subscription immediately after insert".to_owned())
        })?;
        Ok(AddSubscriptionResult {
            created: changes > 0,
            subscription,
        })
    }

    pub fn get_subscription(
        &self,
        guild_id: &str,
        league_code: LeagueCode,
        external_team_id: &str,
    ) -> DbResult<Option<TeamSubscription>> {
        let conn = self.db.lock()?;
        Self::get_subscription_with_conn(&conn, guild_id, league_code, external_team_id)
    }

    fn get_subscription_with_conn(
        conn: &Connection,
        guild_id: &str,
        league_code: LeagueCode,
        external_team_id: &str,
    ) -> DbResult<Option<TeamSubscription>> {
        let mut stmt = conn.prepare_cached(GET_SUBSCRIPTION_SQL)?;
        Ok(stmt
            .query_row(
                params![guild_id, league_code.as_str(), external_team_id],
                map_subscription_row,
            )
            .optional()?)
    }

    pub fn find_subscription_by_query(
        &self,
        guild_id: &str,
        league_code: LeagueCode,
        raw_input: &str,
    ) -> DbResult<Option<TeamSubscription>> {
        let trimmed = raw_input.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }

        if let Some(by_id) = self.get_subscription(guild_id, league_code, trimmed)? {
            return Ok(Some(by_id));
        }

        let normalized = trimmed.to_lowercase();
        let subs = self.list_subscriptions(guild_id, Some(league_code))?;
        if let Some(exact) = subs.iter().find(|sub| {
            sub.external_team_id.to_lowercase() == normalized
                || sub.canonical_name.to_lowercase() == normalized
        }) {
            return Ok(Some(exact.clone()));
        }

        let matches = self.search_subscriptions(guild_id, league_code, trimmed, 2)?;
        if matches.len() == 1 {
            Ok(matches.into_iter().next())
        } else {
            Ok(None)
        }
    }

    pub fn remove_subscription(
        &self,
        guild_id: &str,
        league_code: LeagueCode,
        external_team_id: &str,
    ) -> DbResult<Option<TeamSubscription>> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(DELETE_SUBSCRIPTION_SQL)?;
        Ok(stmt
            .query_row(
                params![guild_id, league_code.as_str(), external_team_id],
                map_subscription_row,
            )
            .optional()?)
    }

    pub fn list_subscriptions(
        &self,
        guild_id: &str,
        league_code: Option<LeagueCode>,
    ) -> DbResult<Vec<TeamSubscription>> {
        let conn = self.db.lock()?;
        let mut out = Vec::new();
        if let Some(code) = league_code {
            let mut stmt = conn.prepare_cached(LIST_SUBSCRIPTIONS_BY_LEAGUE_SQL)?;
            let rows = stmt.query_map(params![guild_id, code.as_str()], map_subscription_row)?;
            for row in rows {
                out.push(row?);
            }
        } else {
            let mut stmt = conn.prepare_cached(LIST_ALL_SUBSCRIPTIONS_SQL)?;
            let rows = stmt.query_map(params![guild_id], map_subscription_row)?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(out)
    }

    pub fn search_subscriptions(
        &self,
        guild_id: &str,
        league_code: LeagueCode,
        query: &str,
        limit: usize,
    ) -> DbResult<Vec<TeamSubscription>> {
        let capped_limit = limit.clamp(1, 25);
        let normalized = query.trim().to_lowercase();
        let subs = self.list_subscriptions(guild_id, Some(league_code))?;

        if normalized.is_empty() {
            return Ok(subs.into_iter().take(capped_limit).collect());
        }

        let filter_with_aliases = |aliases_map: &HashMap<String, Vec<String>>| {
            subs.iter()
                .filter(|sub| {
                    if sub.canonical_name.to_lowercase().contains(&normalized)
                        || sub.external_team_id.to_lowercase().contains(&normalized)
                    {
                        return true;
                    }
                    aliases_map
                        .get(&sub.external_team_id)
                        .is_some_and(|aliases| {
                            aliases.iter().any(|alias| alias.contains(&normalized))
                        })
                })
                .take(capped_limit)
                .cloned()
                .collect::<Vec<_>>()
        };

        if let Some(results) = {
            let cache = self.lock_cache()?;
            cache
                .catalog_aliases_by_league
                .get(&league_code)
                .map(filter_with_aliases)
        } {
            return Ok(results);
        }

        let conn = self.db.lock()?;
        let mut cache = self.lock_cache()?;
        let aliases_map = match cache.catalog_aliases_by_league.get(&league_code) {
            Some(existing) => existing,
            None => {
                let teams = Self::list_catalog_by_league_with_conn(&conn, league_code)?;
                let mut built = HashMap::with_capacity(teams.len());
                for team in teams {
                    built.insert(
                        team.external_team_id,
                        team.aliases.into_iter().map(|a| a.to_lowercase()).collect(),
                    );
                }
                cache
                    .catalog_aliases_by_league
                    .entry(league_code)
                    .or_insert(built)
            }
        };
        Ok(filter_with_aliases(aliases_map))
    }
}

fn rank_entries(
    entries: &[SearchEntry],
    query: &str,
    capped_limit: usize,
) -> Vec<TeamCatalogEntry> {
    let mut ranks: [Vec<&TeamCatalogEntry>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for entry in entries {
        if let Some(rank) = score_match(entry, query) {
            if ranks[rank].len() < capped_limit {
                ranks[rank].push(&entry.team);
            }
            if ranks[0].len() == capped_limit {
                break;
            }
        }
    }
    ranks
        .into_iter()
        .flatten()
        .take(capped_limit)
        .cloned()
        .collect()
}
