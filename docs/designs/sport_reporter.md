# Sport Reporter Discord Bot

*   **Author:** Justin_Lau
*   **Status:** Proposed
*   **Date:** 2026-12-14

--------------------------------------------------------------------------------

## Overview

**Sport Reporter** is a private Discord bot built for a single server of ~10 friends who follow teams across multiple sports and esports leagues. Rather than checking separate mobile apps, social feeds, and esports sites, everyone tracks subscribed teams from one shared Discord server.

Stage 1 covers three tracks—**NBA** (basketball, including NBA Cup and Playoffs), **League of Legends esports for subscribed LCK teams across all year-round pro tournaments** (official Riot events like LCK, LCK Cup, First Stand, MSI, and Worlds, plus major third-party tournaments like EWC and KeSPA Cup), and **English Premier League** (football/soccer)—using free public/unofficial sports feeds. Any member in the server can add or remove unlimited teams within those tracks and choose which channel receives updates. For every tracked match, the bot posts a **pre-game roster alert** on each sport's natural announcement schedule and a **spoiler-hidden final result** within **5–10 minutes** after the match ends. The entire bot runs as one lightweight TypeScript program with an embedded SQLite file on a **Railway Hobby ($5/month)** server, keeping total operating costs inside a **$5–$10/month** ceiling while staying cleanly extensible for Stage 2 features (mid-game alerts, tighter end-of-match polling, sport-specific match statistics and spoiler-safe visual graphs, more leagues/esports, and free RSS team news).

## The Problem

Following favorite teams across different leagues (for example, T1 in LCK, the Los Angeles Lakers in the NBA, and Arsenal in the English Premier League) currently requires installing and monitoring multiple disconnected apps—such as the NBA app, football trackers, Instagram, and esports websites. Even when one person uses a personal AI tool to look up scores, that setup does not give a group of ~10 friends a single shared place to follow matches together.

Existing off-the-shelf Discord bots do not solve this cleanly either:
1. **Fragmented coverage:** No single free Discord bot covers NBA, English Premier League, and LCK under one command set without juggling 3–4 separate bots and different paywalls.
2. **Spoiler exposure:** Most existing score bots post final scores openly, ruining matches for friends in different time zones or watching replays later.
3. **High commercial data costs:** Paid multi-sport and esports APIs cost $30–$400+/month, which is unrealistic for a 10-person private server.

**Proposed Solution:** Build one small, outbound-only Discord bot owned by the server that pulls schedules, rosters, and final results from free public/unofficial feeds (ESPN public JSON for NBA and Premier League; a hybrid of Riot's unofficial LoL Esports API for official Riot tournaments plus Leaguepedia Cargo for third-party tournaments like EWC/KeSPA Cup, richer roster details, and fallback), formats every result through a single spoiler-safe template, and lets any friend manage team subscriptions and output channels directly in Discord.

## Goals

*   **Unified 3-Track Coverage (Stage 1):** Track unlimited subscribed teams across **NBA** (regular season, NBA Cup, Playoffs), **subscribed LCK teams across all year-round pro LoL tournaments** (official Riot events via LoL Esports API + third-party events like EWC and KeSPA Cup via Leaguepedia Cargo), and **English Premier League** from a single Discord bot with consistent formatting and local timestamps.
*   **Timely Pre-Game Roster Alerts:** Post a pre-game alert before each tracked match using the best available roster on each sport's natural timeline—clearly labeled as *Confirmed Starting Lineup* (English Premier League ~60–75 min before kickoff; NBA ~15–30 min before tip-off) or *Expected / Registered Roster* (LCK fallback when match-day starters are not published ahead of draft).
*   **Spoiler-Safe Final Results (5–10 Min SLA):** Post the final match outcome within **5–10 minutes** after the match officially ends, with zero score or winner leakage outside Discord spoiler bars (`||...||`)—including neutral titles, neutral embed sidebar colors, and no winner logos.
*   **Zero Duplicate or Premature Alerts:** Deduplicate head-to-head matchups (when two subscribed teams play each other, send one alert per destination channel), persist sent-alert history across server restarts, confirm `FINAL` status across consecutive polls to filter out overtime/remake flickers, and ignore old matches on cold startup.
*   **Frictionless 10-Friend Self-Service & Safe Onboarding:** Automatically create `#sport-reporter` on server join (when `Manage Channels` is granted and no matching channel exists; otherwise guide setup cleanly). Allow any server member to manage teams via guild-scoped slash commands with autocomplete and configure either the default updates channel or optional per-league channels, with immediate permission checks and visible in-channel audit notices.
*   **Loud Failure Visibility on Unofficial Feeds:** Detect repeated upstream HTTP errors or changed JSON structures and alert a `#bot-health` channel (or owner DM) with diagnostic details, plus expose a `/bot-status` command so feed breakage never goes unnoticed.
*   **Strict Cost & Operational Simplicity:** Stay inside **$5/month** on Railway Hobby (hard cap **$10/month**, $0 data cost) using one process and one SQLite database file on a 1 GB Persistent Volume, with clear step-by-step Discord setup, Railway hosting, and safe update/rollback instructions.
*   **Stage 2 Schema Extensibility:** Model alert history and league adapters from Day 1 so Stage 2 (mid-game alerts, tighter end-of-match polling, sport-specific match statistics and spoiler-safe visual graphs, additional leagues, and RSS news) can be added without breaking existing Stage 1 subscriptions or rewriting the SQLite database.

## Non-Goals

*   **Stage 2 Features (Deferred Until Stage 1 Runs Smoothly):** Mid-game milestone alerts (LoL BO3/BO5 per-game scores, football halftime, NBA quarter breaks), near-instant (<1 min) end-of-match polling optimizations, rich post-match/mid-game competition statistics and generated visual graphs, additional regional LoL leagues (LEC, LPL teams), other esports (Valorant, CS2), additional football cup competitions (UEFA Champions League, FA Cup), and scheduled team news via RSS are explicitly out of Stage 1 build scope.
*   **Paid Commercial Sports/Esports APIs:** Integrating paid providers (e.g., Sportradar, API-Sports Pro, `balldontlie` paid tiers, PandaScore Live Pro) is out of scope.
*   **Separate Backend Server or External Cloud Database:** Running a separate web API, public dashboard, or hosted Postgres/Supabase instance is out of scope; Stage 1 stays strictly outbound-only with one embedded SQLite file.
*   **Consumer Grok Automation:** Scraping or wiring consumer Grok subscriptions into a backend pipeline is permanently excluded.
*   **Multi-Server Public Hosting (SaaS):** The bot targets 1 private server (~10 friends), not public multi-tenant scaling across hundreds of servers.
*   **Automatic `@everyone` or Role Pings:** Alerts post silently by default so members are not spammed with push notifications.

### Planned Stage 2+ Expansion: Sport-Specific Match Data & Visual Graphs

Later releases will enrich final-result and milestone cards with sport-tailored statistics and generated visual charts while preserving strict spoiler safety and low resource usage:

*   **Per-Sport Metrics & Charts (Free Upstream Sources):**
    *   **NBA (`espn` summary):** Quarter-by-quarter linescores, shooting splits (`FG%`, `3P%`, `FT%`), rebounds/assists/turnovers, box-score leaders, and point-differential / lead-change charts.
    *   **English Premier League (`espn` summary):** Goal/card/sub event timelines, possession %, shots and shots on target, corners/fouls, `xG` (when provided), stat comparison bars, and 90-minute match event timelines.
    *   **LoL Esports (Riot match details + Leaguepedia Cargo `ScoreboardGames` / `ScoreboardPlayers`):** Draft picks/bans, game durations, K/D/A, gold/towers/dragons/Barons, per-game BO3/BO5 summaries, gold-difference timeline curves, and player damage bar charts.
    *   **Future Esports (Valorant / CS2):** Map scores, half splits, ACS/ADR, K/D/A, and round-history graphs if added in Stage 2.
*   **Lightweight In-Memory Rendering:** Render charts transiently in memory (e.g., SVG-to-PNG without headless Chromium) and discard after Discord upload so Railway Hobby RAM stays low and the 1 GB `/data` volume stores zero image bloat.
*   **Mandatory Spoiler Protection:** Never expose unblurred winners or lead curves inline; attach generated graphs as `SPOILER_*.png` (Discord native image blur) or serve them on demand via an ephemeral **"Reveal Stats & Graphs"** button.

## Open Questions

None—all Stage 1 architectural decisions are resolved.

## Critical User Journeys (CUJs)

### CUJ 1: First-Time Bot Onboarding & Channel Routing

*   **Given**: The server owner invites Sport Reporter to a private Discord server (~10 members) with `View Channel`, `Send Messages`, `Embed Links`, and optionally `Manage Channels` permissions.
*   **When**: The bot joins the server (or a friend later runs `/channel set`).
*   **Then**:
    *   If `Manage Channels` is granted and no `#sport-reporter` channel exists, the bot creates `#sport-reporter`, sets it as the default channel, and posts a welcome message listing the slash commands. If `Manage Channels` is missing, the bot avoids crashing and waits for a user to run `/channel set`.
    *   When any friend runs `/channel set` (globally or for a specific league like `NBA`), the bot verifies it can view, post, and embed links in that channel before saving, updates SQLite, and posts a visible confirmation notice naming who made the change.

### CUJ 2: Adding, Listing, and Removing Subscribed Teams

*   **Given**: The bot is online in the private server and has synced the team catalog for NBA, LCK, and English Premier League.
*   **When**: A friend types `/team add`, selects a league, types a partial name (e.g., `"Lakers"`, `"T1"`, or `"Arsenal"`), picks the autocompleted team, or later runs `/team list` or `/team remove`.
*   **Then**:
    *   The subscription is saved in SQLite along with who added it (`added_by`), and the bot posts a brief in-channel audit notice (e.g., *"Alex added Los Angeles Lakers (NBA)"*).
    *   `/team list` displays all active subscriptions grouped by league with their target channel(s) and who added them.
    *   Removing a team deletes it from active alerts immediately and posts a visible removal notice so no friend silently wonders why alerts stopped.

### CUJ 3: Receiving a Pre-Game Roster Alert Across Different Sports

*   **Given**: The server follows Arsenal (Premier League), Los Angeles Lakers (NBA), and T1 (LCK), and each has a match scheduled today.
*   **When**: The adaptive scheduler enters each match's pre-game window (up to ~75 minutes before scheduled start).
*   **Then**:
    *   **Premier League:** Once ESPN publishes the official Starting XI (~60–75 min before kickoff), the bot posts a neutral pre-game embed labeled *Confirmed Starting Lineup* with the match time rendered in each user's local timezone (`<t:UNIX:F>`).
    *   **NBA:** Once ESPN publishes confirmed starters (~15–30 min before tip-off), the bot posts *Confirmed Starting Lineup* (or a clearly labeled fallback roster reminder if starters remain unconfirmed near tip-off).
    *   **LCK:** Before match start, the bot posts the team's *Expected / Registered Roster* and match start timestamp without pretending it is a locked draft-stage lineup.
    *   Each match receives at most one pre-game alert per destination channel, recorded in SQLite so restarts never duplicate it.

### CUJ 4: Receiving a Spoiler-Safe Final Match Result

*   **Given**: A tracked match has finished and the upstream feed marks the match `FINAL` across two consecutive polling cycles (within the 5–10 minute buffer).
*   **When**: The bot formats and dispatches the final result to the configured Discord channel.
*   **Then**:
    *   The Discord Embed uses a neutral title (e.g., `[LCK] T1 vs Gen.G — Final Result`), a neutral fixed sidebar color, and zero winner logos or outcome-hinting words outside spoiler tags.
    *   The winner and final score appear strictly inside Discord spoiler bars (`||...||`) within the Embed description/field value (never in the Title, Author, Field Name, or Footer).
    *   The alert is logged in SQLite's `dispatched_events` table so restarts or later score polls never send a duplicate message.

### CUJ 5: Head-to-Head Matchup Deduplication & Upstream Feed Breakage

*   **Given**: The server subscribes to both Los Angeles Lakers and Boston Celtics (who are playing each other), and later an unofficial upstream feed changes its JSON structure or returns repeated HTTP errors.
*   **When**: The Lakers vs. Celtics game runs, and separately when a league feed fails 3 consecutive checks.
*   **Then**:
    *   For Lakers vs. Celtics, the bot keys notifications on `match_id` + destination channel, sending **exactly one** pre-game alert and **exactly one** final result alert—not two.
    *   When an upstream feed fails 3 consecutive polls (HTTP error or schema mismatch), the other two leagues continue running unaffected, `/bot-status` marks the broken league red with the last success timestamp, and the bot posts a throttled plain-English diagnostic alert (max once per 12 hours) to `#bot-health` (or owner DM) with the failing feed name, HTTP status, and error snippet.

## Technical Plan (Architecture)

### 1. Runtime Topology ("One Box + One File")

Sport Reporter runs as a **single outbound-only TypeScript (Node.js 22 LTS) worker process** on **Railway Hobby ($5/month)** with sleep-on-idle disabled and a **1 GB Persistent Volume** mounted at `/data`. Because Stage 1 only opens outbound HTTPS requests to sports feeds and maintains Discord's outbound Gateway WebSocket, no public web server, domain name, TLS certificate, or open firewall port is needed.

```mermaid
flowchart LR
    subgraph External["Free Public / Unofficial Feeds"]
        NBA["ESPN NBA JSON"]
        EPL["ESPN EPL JSON"]
        Riot["LoL Esports API (Official Events)"]
        LP["Leaguepedia Cargo (3rd-Party & Fallback)"]
    end

    subgraph Railway["Railway Hobby Container (Node.js 22 LTS + TypeScript)"]
        Adapters["Isolated League Adapters (Zod Validation)"]
        Sched["Two-Speed Adaptive Scheduler"]
        Eval["Match State Machine & Deduplicator"]
        Fmt["SpoilerSafeFormatter (Leak Guard)"]
        Bot["Discord.js Bot (Slash Commands & Onboarding)"]
        Backup["Online SQLite Backup & /config export"]
        Vol[("Persistent Volume /data\nsport_reporter.db + backups + logs")]
    end

    NBA --> Adapters
    EPL --> Adapters
    Riot --> Adapters
    LP --> Adapters

    Adapters --> Sched
    Sched --> Eval
    Eval <--> Vol
    Eval --> Fmt
    Fmt --> Bot
    Bot <--> Vol
    Backup <--> Vol
    Bot <--> Discord["Private Discord Server (~10 Friends)"]
```

*   **Core Stack:** TypeScript on Node.js 22 LTS, `discord.js` (v14) for Discord Gateway & guild slash commands, `better-sqlite3` for fast synchronous SQLite access with native online backups, `zod` for strict runtime validation of unofficial JSON feeds, native Node `fetch` with timeouts/abort signals, and `pino` for structured logs (streaming to Railway's browser log viewer + capped rotating error files).
*   **Estimated Footprint:** ~80–150 MB RAM, <5% vCPU bursts during live windows, <1,500 outbound HTTP calls/day, and ~10–20 MB/year SQLite storage inside the 1,024 MB `/data` volume.

---

### 2. Provider Adapter Boundary & Hybrid LoL Coverage

Each external data source sits behind a strict `LeagueProvider` TypeScript interface so upstream JSON changes stay isolated inside one adapter file and never touch database or Discord code. Every response is validated through a `zod` schema before entering the scheduler.

| Adapter Module | Competitions Covered | Primary Upstream Source | Pre-Game Roster Behavior | Special Guardrails |
| :--- | :--- | :--- | :--- | :--- |
| `espn-nba` | NBA Regular Season, NBA Cup, Play-In, Playoffs | `site.api.espn.com/apis/site/v2/sports/basketball/nba/scoreboard` + `summary?event={id}` | Confirmed Starting 5 (~15–30 min pre-tip-off). If unconfirmed by T-15 min, sends one fallback alert labeled *Expected / Active Roster*. | Fetch full daily scoreboard once per check; call `summary` only for subscribed teams' active matches. |
| `espn-epl` | English Premier League | `site.api.espn.com/apis/site/v2/sports/soccer/eng.1/scoreboard` + `summary?event={id}` | Confirmed Starting XI (~60–75 min pre-kickoff) from `summary` rosters. | Same league-first scoreboard fetch; ignore non-final stoppage/extra-time states until explicit `STATUS_FINAL` / `STATUS_FULL_TIME`. |
| `lol-riot` | Official Riot tournaments for subscribed LCK teams (LCK, LCK Cup, First Stand, MSI, Worlds) | `esports-api.lolesports.com/persisted/gw/...` | Expected / Registered 5–6 player squad from team roster endpoint + match start timestamp. | Store public `x-api-key` in `LOL_ESPORTS_API_KEY` env var (never hardcoded) so rotations require no code edit. |
| `lol-leaguepedia` | Third-party pro LoL tournaments (EWC, KeSPA Cup, invitationals) + richer rosters + automatic fallback if `lol-riot` fails 3× | `lol.fandom.com/api.php?action=cargoquery` (`MatchSchedule`, `TournamentRosters`, `ScoreboardGames`) | Registered tournament roster from `TournamentRosters` clearly labeled *Expected / Registered Roster*. | Optional MediaWiki bot login (`LEAGUEPEDIA_BOT_USER`/`PASS`), strict serial pacing (≥1.5s gap), custom `User-Agent`, exponential backoff on `HTTP 429`. |

*   **Cross-Source LoL Deduplication:** A `lol-hybrid` coordinator merges matches from `lol-riot` and `lol-leaguepedia`. Official Riot matches are tagged with a normalized `dedup_key` (`lol:<sorted_team_pair>:<6h_time_bucket>`) so if both Riot and Leaguepedia report the same LCK/MSI/Worlds match, `lol-riot` takes priority and `lol-leaguepedia` never creates a duplicate alert. Third-party events absent from Riot (such as EWC or KeSPA Cup) flow cleanly from `lol-leaguepedia`.

---

### 3. Two-Speed Adaptive Scheduler & Match State Machine

To support **unlimited team subscriptions** without hitting rate limits on free endpoints, polling is strictly **league-first** and **event-windowed**:

1.  **Slow Schedule & Catalog Sync (every 6 hours):**
    *   Refreshes upcoming fixtures (next 7 days) for NBA, EPL, and subscribed LCK teams across Riot + Leaguepedia, upserting into `tracked_matches`.
    *   Refreshes the team catalog cache used for Discord `/team add` autocomplete.
2.  **Fast Active-Window Poller (every 2–3 minutes, ONLY during live windows):**
    *   Checks SQLite for tracked matches involving at least one subscribed team where `now` falls between `scheduled_start - 75 minutes` and `scheduled_start + 6 hours` (or status is `IN_PROGRESS` / `FINAL_PENDING`).
    *   If no tracked match is in an active window, the poller makes **zero** external HTTP calls.
3.  **Match Lifecycle & Settle Confirmation:**
    *   States: `SCHEDULED` → `IN_PROGRESS` → `FINAL_PENDING` → `FINAL_SENT` (or `POSTPONED` / `CANCELLED` / `TIMED_OUT`).
    *   **2-Poll Settle Check:** When an upstream feed first reports `FINAL`, the match moves to `FINAL_PENDING`. On the next poll (2–3 minutes later), if the feed still reports `FINAL` with the same score/winner, the bot dispatches the alert and marks `FINAL_SENT`—fitting cleanly inside the 5–10 minute buffer while blocking premature overtime, VAR, or remake flickers.
    *   **Cold-Startup Safety Cutoff:** On startup, any already-finished match whose official end time is older than **2 hours** is marked skipped without posting, preventing spam storms on fresh installs or restored backups.

---

### 4. SQLite Database Schema & Backup Strategy (`/data/sport_reporter.db`)

SQLite opens with `PRAGMA journal_mode=WAL;`, `PRAGMA busy_timeout=5000;`, and `PRAGMA foreign_keys=ON;`. Numbered SQL migration files (`migrations/001_init.sql`, etc.) execute automatically at startup inside transactions, **after** creating an automatic pre-migration backup copy.

| Table | Purpose | Key Columns & Constraints |
| :--- | :--- | :--- |
| `schema_migrations` | Tracks applied DB schema versions | `version PK`, `applied_at` |
| `server_settings` | Default & health channel per server | `guild_id PK`, `default_channel_id`, `health_channel_id`, `updated_by`, `updated_at` |
| `league_channel_routes` | Optional per-league channel overrides | `guild_id`, `league_code` (`nba`/`epl`/`lol`), `channel_id`, `updated_by`, `updated_at`, `PK(guild_id, league_code)` |
| `subscriptions` | Active followed teams (unlimited) | `id PK`, `guild_id`, `league_code`, `external_team_id`, `canonical_name`, `added_by_id`, `added_by_name`, `created_at`, `UNIQUE(guild_id, league_code, external_team_id)` |
| `team_catalog` | Cached searchable teams for autocomplete | `league_code`, `external_team_id`, `display_name`, `aliases_json`, `updated_at`, `PK(league_code, external_team_id)` |
| `tracked_matches` | Cached upcoming/live/recent matches | `id PK`, `league_code`, `source`, `external_match_id`, `dedup_key UNIQUE`, `tournament_name`, `home_team_id`, `away_team_id`, `home_name`, `away_name`, `scheduled_start_utc`, `status`, `final_confirm_count`, `last_payload_json`, `updated_at` |
| `dispatched_events` | Append-only idempotent alert ledger (Stage 2 ready) | `id PK`, `guild_id`, `channel_id`, `match_dedup_key`, `event_type` (`pregame_roster`, `final_result`, future `game_1`/`halftime`/`q1`), `discord_message_id`, `sent_at`, `UNIQUE(guild_id, channel_id, match_dedup_key, event_type)` |
| `provider_health` | Per-feed uptime & error diagnostics | `provider_name PK`, `last_success_at`, `last_error_at`, `consecutive_failures`, `last_http_status`, `last_error_snippet`, `last_alert_sent_at` |
| `config_audit_log` | Visible history of team/channel edits | `id PK`, `guild_id`, `actor_id`, `actor_name`, `action`, `details`, `created_at` |

*   **Head-to-Head Deduplication:** Because `dispatched_events` enforces `UNIQUE(guild_id, channel_id, match_dedup_key, event_type)`, if the server subscribes to both Lakers and Celtics in the same channel, the bot evaluates the match once and sends **exactly one** pre-game alert and **exactly one** final result.
*   **Backup & Recovery (Author-Selected Option B):**
    *   **Daily & Pre-Migration On-Disk Backups:** Uses `better-sqlite3`'s native `.backup()` online backup API (safe under `WAL` mode) to write `/data/backups/sport_reporter_YYYY-MM-DD.db` daily (retaining the last 7 daily files) and `/data/backups/pre_migration_v<N>.db` before every schema upgrade.
    *   **Manual Off-Railway Portability (`/config export` & `/config import`):** Any server member can run `/config export` to download a small `.json` snapshot of all subscriptions and channel routes to their own device, and `/config import` restores them cleanly if the Railway volume is ever recreated.

---

### 5. Discord Onboarding, Slash Commands & `SpoilerSafeFormatter`

*   **Guild-Scoped Slash Commands:** Registered directly to `DISCORD_GUILD_ID` on startup so command additions and rollbacks take effect immediately (avoiding Discord's 1-hour global command cache).
    *   `/team add <league> <team>` — Live autocomplete from `team_catalog`; saves subscription and posts an in-channel audit notice (`Alex added T1 (LoL)`).
    *   `/team remove <league> <team>` — Autocomplete from active subscriptions; prompts a 1-click confirmation button if removing a team added by a different user; posts an audit notice.
    *   `/team list` — Lists all followed teams grouped by league, showing who added each team and which channel receives its updates.
    *   `/channel set <channel> [league]` — Immediately verifies `ViewChannel`, `SendMessages`, and `EmbedLinks` permissions before saving; updates either the default channel or a specific league override; posts an audit notice.
    *   `/channel health <channel>` — Sets the `#bot-health` channel for upstream outage alerts (falls back to DMing `OWNER_DISCORD_ID` if unset).
    *   `/bot-status` — Displays bot uptime, per-provider health (green/red + last success timestamp), active subscription counts, and next scheduled active match windows.
    *   `/config export` / `/config import` — Downloads or restores a JSON configuration snapshot.
*   **Automatic Channel Onboarding:** On `guildCreate` (or first startup if `server_settings.default_channel_id` is empty), the bot scans for an existing `#sport-reporter` text channel. If none exists and the bot holds `ManageChannels`, it creates `#sport-reporter`, saves it as the default channel, and posts a welcome guide. If `ManageChannels` is missing, it logs a clear note and waits for `/channel set`.
*   **Central `SpoilerSafeFormatter` (Zero-Leak Enforcement):**
    *   Every final result passes through one formatter with fixed neutral styling:
        *   **Embed Color:** Fixed neutral slate (`#4F545C`)—never team colors or green/red win/loss hues.
        *   **Embed Title (unspoilered context only):** `[<Tournament>] <Home> vs <Away> — Final Result`.
        *   **Embed Description (hidden outcome):** Match start time via `<t:UNIX:F>` + spoiler-wrapped score and winner strictly inside `||...||` (e.g., `Result: ||Winner: T1 — T1 2 - 1 Gen.G||`).
        *   **Forbidden Spoiler Zones:** Titles, Author lines, Field Names, Footers, and Thumbnails never contain scores, winner names, or outcome words (`Overtime`, `Sweep`, `Upset`).
    *   **Automated Pre-Send Guard:** Before calling Discord's `channel.send()`, a validator inspects `title`, `author`, `footer`, and every `field.name` and aborts + logs an error if any score pattern or winning-team result marker appears outside `||...||`.

---

### 6. Observability & Operational Guardrails

*   **Self-Health Watchdog:** Tracks consecutive failures per adapter in `provider_health`. After **3 consecutive failures** (HTTP error, `401/403/429` block, or `zod` schema mismatch), posts one plain-English diagnostic alert (throttled to max once per 12 hours per provider) to `#bot-health` (or `OWNER_DISCORD_ID` DM) naming the failing adapter, HTTP code, and a truncated raw error snippet.
*   **Log Rotation:** `pino` streams structured JSON logs (`poll_cycle_id`, `provider`, `match_id`, `event_type`) to stdout (visible in Railway's live log dashboard) and writes error snapshots to `/data/logs/` capped at **20 MB total** so logs can never fill the 1 GB Persistent Volume.
*   **Offline Recorded Fixtures:** Every adapter ships with saved real JSON fixture samples (pre-game, confirmed lineup, live, final, postponed, and intentionally broken schema) so parser fixes and spoiler-safety assertions run offline in milliseconds via `npm test`.

## Alternatives Considered

### Alternative A: Combine 3–4 Existing Free Discord Bots (ReadyCheck + UnifyFootball + SportDataIQ + MonitoRSS)

*   **Pros**: $0/month hosting cost, zero code to write or maintain, installable in 15 minutes.
*   **Cons**: Splits commands, permissions, and paywalls across 3–4 separate bots; no single free bot cleanly covers NBA, English Premier League, and all year-round pro LoL tournaments together; existing sports bots rarely enforce uniform `||spoiler||` formatting across all leagues.
*   **Reason for Rejection**: Rejected by author: inconsistent multi-bot UX and lack of uniform spoiler protection failed the core goal of one shared, spoiler-safe Discord hub for ~10 friends.

### Alternative B: Separate Backend Server + Hosted Online Database (e.g., REST API + Supabase/Postgres)

*   **Pros**: Familiar multi-tier web architecture; allows scaling to many servers or adding a standalone web dashboard later.
*   **Cons**: Adds extra hosting surfaces, network hops, schema/connection-pool complexity, and free-tier database pause limits (such as Supabase pausing inactive free projects) for zero benefit at 10 users.
*   **Reason for Rejection**: Rejected by author: a single outbound-only process with an embedded SQLite file on Railway's 1 GB Persistent Volume handles the ~10–20 MB/year workload with far fewer failure points.

### Alternative C: Consumer Grok Bot Pushing News to a Custom Backend

*   **Pros**: Author already pays for a consumer Grok subscription, and Grok can browse X/Twitter posts directly.
*   **Cons**: Consumer Grok subscriptions do not include xAI developer API billing, draw from a personal weekly quota, struggle to stay synced with dynamic Discord team lists, risk AI hallucinations or spoiler leaks, and force an outbound-only bot to expose a public HTTPS receiver.
*   **Reason for Rejection**: Rejected by author: high fragility and architectural complexity compared to free, pull-based RSS feeds planned for Stage 2.

### Alternative D: Local Self-Hosting on a Home Windows PC

*   **Pros**: $0 cloud platform fee and persistent local hard drive by default.
*   **Cons**: LCK (Korea), Premier League (UK), and NBA (US) matches span all 24 hours; alerts stop whenever the PC sleeps, restarts for Windows updates, or loses home Wi-Fi; keeping a desktop PC running 24/7 costs ~$5–$15/month in electricity—more than Railway Hobby.
*   **Reason for Rejection**: Rejected by author: unsuitable for 24/7 cross-timezone reliability compared to Railway Hobby ($5/month). Kept for local development and testing only.

### Alternative E: Zero-Server Scheduled Script + Discord Webhook (GitHub Actions / Cloudflare Cron, $0/month)

*   **Pros**: Strictly $0/month with no always-on server or persistent disk management; posts alerts cleanly via Discord Webhooks.
*   **Cons**: Gives up live in-Discord slash commands (`/team add`, `/team remove`, `/channel set`, `/bot-status`) and automatic `#sport-reporter` onboarding; team edits require manually updating a text file in GitHub.
*   **Reason for Rejection**: Rejected by author: live self-service Discord commands for all ~10 friends outweigh saving $5/month on Railway Hobby.

### Alternative F: Paid Commercial Sports/Esports APIs (`balldontlie` All-Star, `API-Football` Pro, `PandaScore` Live)

*   **Pros**: Official SLAs, documented schemas, and reliable real-time lineups and live scores.
*   **Cons**: Combined costs run $30–$400+/month across NBA, English Premier League, and LoL—far beyond the $5–$10/month budget ceiling.
*   **Reason for Rejection**: Rejected by author: violates the project's $10/month hard budget cap.

### Alternative G: Go (`discordgo`) Instead of TypeScript on Node.js 22 LTS (`discord.js`)

*   **Pros**: Compiles to a single binary using ~15–30 MB RAM (versus ~80–150 MB RAM for Node.js).
*   **Cons**: On Railway Hobby's $5/month credit floor, both Go and Node.js stay well inside the included $5 credit—saving $0 in real monthly cost while adding more slash-command/autocomplete boilerplate and slower parser edits when unofficial feeds change.
*   **Reason for Rejection**: Rejected by author: TypeScript/Node.js offers faster readability and maintenance with identical monthly hosting cost on Railway.

### Alternative H: Single-Source LoL Adapter (LoL Esports API Only or Leaguepedia Cargo Only)

*   **Pros**: Only one LoL parser to maintain instead of two.
*   **Cons**: LoL Esports API alone misses third-party tournaments such as Esports World Cup (EWC) and KeSPA Cup; Leaguepedia Cargo alone relies on volunteer edit speed (risking >10 min delays) and strict Fandom rate limits that conflict with Stage 2's near-instant polling goal.
*   **Reason for Rejection**: Rejected by author: hybrid routing (LoL Esports API for official Riot events + Leaguepedia Cargo for third-party events, richer rosters, and fallback) is required to cover all year-round pro LoL competitions cleanly.

### Alternative I: Automated `#bot-backups` Discord Channel or Volume-Only (No Backups)

*   **Pros**: `#bot-backups` gives automatic off-Railway config snapshots; volume-only removes all backup code.
*   **Cons**: `#bot-backups` adds an extra Discord channel to manage and only captures settings (not full match/alert state); volume-only offers no rollback safety before schema upgrades or against accidental volume deletion.
*   **Reason for Rejection**: Rejected by author: daily on-disk `.backup()` snapshots on `/data/backups/` (plus pre-migration backups) combined with manual `/config export` / `/config import` covers both safe upgrades and portable off-Railway recovery without extra channels.

--------------------------------------------------------------------------------

## Non-Functional Requirements

*   **Security & Secrets Management:** All credentials (`DISCORD_BOT_TOKEN`, `DISCORD_GUILD_ID`, `OWNER_DISCORD_ID`, `LOL_ESPORTS_API_KEY`, optional `LEAGUEPEDIA_BOT_USER` / `LEAGUEPEDIA_BOT_PASS`) are injected strictly via Railway environment variables and loaded from `.env` locally (`.env` is gitignored and never committed). Outbound-only design eliminates inbound web-attack surface in Stage 1.
*   **Performance, Latency & Resource Envelope:**
    *   *Final Result SLA (Stage 1):* Delivered within **5–10 minutes** of match completion (2–3 minute active polling + 2-poll settle confirmation).
    *   *API Politeness:* Peak outbound traffic stays below **1,500 HTTP calls/day** (<0.02 QPS) via league-first adaptive polling; Leaguepedia requests enforce ≥1.5s serial pacing, custom `User-Agent`, and exponential backoff on `HTTP 429`.
    *   *Hosting Envelope:* ≤200 MB RAM, ≤100 MB disk used in year 1 (10–20 MB SQLite + 7 daily rolling backups + 20 MB log cap) inside the 1,024 MB Railway Persistent Volume; hard monthly spending cap configured in Railway billing.
*   **Rollout, Upgrades & Rollback Safety:**
    *   *Zero-Lag Command Rollback:* Guild-scoped slash commands sync immediately on startup to `DISCORD_GUILD_ID`.
    *   *Database Rollback:* Every startup migration writes `/data/backups/pre_migration_v<N>.db` first. Rolling back a broken release takes three steps: revert to the previous Git commit (triggering Railway redeploy), restore the pre-migration `.db` copy if schema changed, and verify green status via `/bot-status`.
    *   *Cold-Startup Spam Prevention:* Never post final results for matches that ended more than 2 hours before bot startup.

--------------------------------------------------------------------------------

### Additional Resources

*   [../concepts_brief.md](../concepts_brief.md) — Synthesized multi-lens brainstorm brief and hosting cost analysis.

### Future Improvements

*   **Stage 2 Near-Instant End-of-Match Polling:** Tighten polling intervals (e.g., every 20–30 seconds) strictly during the final minutes of live games to report results as close to match end as free feeds allow (~15–60s upstream lag).
*   **Stage 2 Sport-Specific Mid-Game Alerts:** Add spoiler-hidden alerts for each game of a LoL BO3/BO5 series (showing game number with hidden result), football halftime, and NBA quarter breaks—reusing the existing `dispatched_events` ledger.
*   **Stage 2 Additional Leagues & Cups:** Expand to additional LoL regions (LEC, LPL teams), football cup competitions (UEFA Champions League, FA Cup via separate ESPN codes), and evaluate Valorant and CS2 (assessing PandaScore's free tier against scraper fragility).
*   **Stage 2 Scheduled Team News via Free RSS:** Collect Google News RSS (disambiguated team queries), ESPN news JSON, and Reddit `.rss` on a schedule, deduplicate by URL/headline, cap at 2–3 items per team, and apply a 24-hour post-match spoiler shield.

--------------------------------------------------------------------------------

## Detailed Implementation Plan

All paths below are relative to the repository root (`f:/Program/Sport_Reporter/`). No production code is generated during this design phase; every file below specifies the exact module boundary, public contract, and test coverage required for Stage 1 implementation.

### Target Files to Create/Modify

#### 1. `./package.json` (Create)
*   **Type / Scope**: Project Manifest & Scripts
*   **Proposed Changes**: Define ESM TypeScript project targeting Node `>=22.0.0`. Pin runtime dependencies (`discord.js`, `better-sqlite3`, `zod`, `pino`, `pino-roll`, `dotenv`) and dev dependencies (`typescript`, `tsx`, `vitest`, `@vitest/coverage-v8`, `@types/node`, `@types/better-sqlite3`, `eslint`, `typescript-eslint`). Expose scripts: `build`, `start`, `dev`, `typecheck`, `lint`, and `test`.

#### 2. `./tsconfig.json` (Create)
*   **Type / Scope**: TypeScript Compiler Configuration
*   **Proposed Changes**: Enable `strict: true`, `noUncheckedIndexedAccess: true`, `module: "NodeNext"`, `moduleResolution: "NodeNext"`, `target: "ES2022"`, `rootDir: "src"`, and `outDir: "dist"` so compiled artifacts run cleanly under Node 22 LTS.

#### 3. `./eslint.config.mjs` (Create)
*   **Type / Scope**: Linting Configuration
*   **Proposed Changes**: Configure flat ESLint rules for TypeScript enforcing strict unused-variable checks, explicit error handling, and disallowing raw `console.log` calls in `src/` (requiring structured logging via `pino`).

#### 4. `./.env.example` & `./.gitignore` (Create)
*   **Type / Scope**: Environment Template & Git Safety
*   **Proposed Changes**: `.env.example` documents every required and optional environment variable (`DISCORD_BOT_TOKEN`, `DISCORD_CLIENT_ID`, `DISCORD_GUILD_ID`, `OWNER_DISCORD_ID`, `DATA_DIR`, `LOL_ESPORTS_API_KEY`, optional `LEAGUEPEDIA_BOT_USER`, `LEAGUEPEDIA_BOT_PASS`, `LOG_LEVEL`). `.gitignore` excludes `node_modules/`, `dist/`, `.env`, `data/`, `*.db`, `*.db-wal`, `*.db-shm`, and `*.log` so secrets and local databases are never committed.

#### 5. `./Dockerfile` & `./railway.json` (Create)
*   **Type / Scope**: Container Build & Railway Hosting Configuration
*   **Proposed Changes**: Multi-stage `node:22-slim` `Dockerfile` installs native build tools (`python3`, `make`, `g++`) only in the builder stage to compile `better-sqlite3`, copies compiled `dist/`, production `node_modules/`, and `migrations/` into a slim runtime image running `node dist/index.js` with zero exposed inbound ports. `railway.json` configures the `DOCKERFILE` builder and `ON_FAILURE` restart policy.

#### 6. `./migrations/001_init.sql` (Create)
*   **Type / Scope**: SQLite Schema Migration (Version 1)
*   **Proposed Changes**: Create all 9 tables defined in the Technical Plan (`schema_migrations`, `server_settings`, `league_channel_routes`, `subscriptions`, `team_catalog`, `tracked_matches`, `dispatched_events`, `provider_health`, `config_audit_log`) with `UNIQUE` constraints for match-level deduplication and indexes on `tracked_matches(league_code, scheduled_start_utc)` and `subscriptions(guild_id, league_code)`.

#### 7. `./src/config/env.ts` (Create)
*   **Type / Scope**: TypeScript Module (Configuration)
*   **Proposed Changes**: Validate process environment variables at startup using `zod`, default `DATA_DIR` to `/data` (falling back to `./data` when `NODE_ENV !== 'production'`), and exit immediately with a plain-English error naming any missing secret.

#### 8. `./src/core/logger.ts` (Create)
*   **Type / Scope**: TypeScript Module (Observability)
*   **Proposed Changes**: Configure `pino` to emit structured JSON logs (`poll_cycle_id`, `provider`, `match_id`, `event_type`) to `stdout` for Railway's browser log viewer and write rotating error logs to `${DATA_DIR}/logs/` capped at **20 MB total** via `pino-roll`.

#### 9. `./src/db/database.ts` (Create)
*   **Type / Scope**: TypeScript Module (SQLite Lifecycle & Migrations)
*   **Proposed Changes**: Ensure `${DATA_DIR}` and `${DATA_DIR}/backups` exist; open `${DATA_DIR}/sport_reporter.db` with `PRAGMA journal_mode=WAL;`, `PRAGMA busy_timeout=5000;`, and `PRAGMA foreign_keys=ON;`. Before applying any pending numbered file in `./migrations/`, invoke `db.backup()` to write `${DATA_DIR}/backups/pre_migration_v<N>.db`, then apply migrations atomically inside a transaction. Expose `close()` for clean shutdown.

#### 10. `./src/db/backup.ts` (Create)
*   **Type / Scope**: TypeScript Module (Backup & Portability — Option B)
*   **Proposed Changes**: Implement `runDailyBackup(db, backupDir)` using `better-sqlite3`'s online `.backup()` API to create `sport_reporter_YYYY-MM-DD.db` and prune snapshots older than 7 days. Implement `exportConfigJson(repo, guildId)` and `importConfigJson(repo, guildId, rawJson)` with `zod` schema validation so `/config export` and `/config import` safely transfer subscriptions and channel routes across Railway volumes.

#### 11. `./src/db/repositories.ts` (Create)
*   **Type / Scope**: TypeScript Module (Database Access Layer)
*   **Proposed Changes**: Provide typed CRUD methods for `server_settings`, `league_channel_routes`, `subscriptions`, `team_catalog`, `tracked_matches`, `dispatched_events` (idempotent `INSERT OR IGNORE` returning whether a row was newly inserted), `provider_health`, and `config_audit_log`.

#### 12. `./src/domain/types.ts` (Create)
*   **Type / Scope**: TypeScript Module (Canonical Domain Contracts)
*   **Proposed Changes**: Define sport-agnostic types (`LeagueCode = 'nba' | 'epl' | 'lol'`, `MatchStatus`, `RosterQuality = 'confirmed' | 'expected'`, `CanonicalTeam`, `CanonicalMatch`, `CanonicalRoster`, `CanonicalResult`) and the `LeagueProvider` interface (`fetchTeamCatalog()`, `fetchSchedule(daysAhead)`, `fetchActiveMatches(matches)`, `fetchPreGameRoster(match)`).

#### 13. `./src/providers/http.ts` (Create)
*   **Type / Scope**: TypeScript Module (Shared Outbound HTTP Client)
*   **Proposed Changes**: Wrap native Node `fetch` with a 10-second `AbortSignal.timeout`, descriptive `User-Agent`, automatic exponential backoff on `HTTP 429` / `5xx` (up to 3 attempts), and structured error objects capturing HTTP status and a 300-character truncated response snippet for health alerts.

#### 14. `./src/providers/espn/schemas.ts` & `./src/providers/espn/espnProvider.ts` (Create)
*   **Type / Scope**: TypeScript Modules (NBA & English Premier League Adapters)
*   **Proposed Changes**: `schemas.ts` defines `zod` schemas for ESPN scoreboard, team list, and per-event `summary` payloads. `espnProvider.ts` instantiates isolated `espn-nba` (`basketball/nba`, covering regular season, NBA Cup, and Playoffs) and `espn-epl` (`soccer/eng.1`) providers that fetch league scoreboards once per poll, inspect `summary?event={id}` only for tracked matches inside the pre-game window (extracting confirmed Starting XI for EPL and confirmed Starting 5 for NBA with a T-15 min *Expected / Active Roster* fallback), and map official terminal flags to `FINAL`.

#### 15. `./src/providers/lol/riotClient.ts`, `./src/providers/lol/leaguepediaClient.ts`, & `./src/providers/lol/lolHybridProvider.ts` (Create)
*   **Type / Scope**: TypeScript Modules (Hybrid LoL Esports Adapter)
*   **Proposed Changes**:
    *   `riotClient.ts` queries `esports-api.lolesports.com/persisted/gw/...` using `LOL_ESPORTS_API_KEY` from env, `zod`-validating official Riot schedules (LCK, LCK Cup, First Stand, MSI, Worlds), registered 5–6 player rosters, and series outcomes.
    *   `leaguepediaClient.ts` queries `lol.fandom.com/api.php?action=cargoquery` (`MatchSchedule`, `TournamentRosters`, `ScoreboardGames`) through a strict ≥1.5-second serial request queue with optional MediaWiki bot login (`LEAGUEPEDIA_BOT_USER` / `LEAGUEPEDIA_BOT_PASS`) to track third-party pro events (EWC, KeSPA Cup, major invitationals) for subscribed LCK teams and serve as automatic fallback.
    *   `lolHybridProvider.ts` merges both sources using normalized `dedup_key` (`lol:<sorted_team_pair>:<6h_bucket>`), prioritizing `riotClient` on official Riot tournaments and automatically routing Riot queries to `leaguepediaClient` if `riotClient` reaches 3 consecutive failures.

#### 16. `./src/core/spoilerFormatter.ts` (Create)
*   **Type / Scope**: TypeScript Module (Central Spoiler-Safe Rendering & Leak Guard)
*   **Proposed Changes**: Implement `formatPreGameEmbed(match, roster)` (neutral title, `<t:UNIX:F>` local timestamp, explicit *Confirmed Starting Lineup* vs. *Expected / Registered Roster* label) and `formatFinalResultEmbed(match, result)` (fixed neutral color `#4F545C`, neutral title without winner/score/overtime words, all outcome text strictly inside `||...||` in the Embed description/field values). Include `assertNoSpoilerLeak(embed, result)` invoked before every send, throwing and logging an error if any score pattern or winner string appears outside `||...||` or in forbidden Embed fields (`title`, `author`, `footer`, `field.name`).

#### 17. `./src/core/healthWatchdog.ts` (Create)
*   **Type / Scope**: TypeScript Module (Feed Failure Detection & Alerting)
*   **Proposed Changes**: Update `provider_health` on every poll success/failure. When `consecutive_failures >= 3` (or on `401/403/429` bursts) and `last_alert_sent_at` is null or >12 hours old, dispatch a plain-English diagnostic Embed to `health_channel_id` (falling back to DMing `OWNER_DISCORD_ID`) showing the provider name, HTTP status, and error snippet.

#### 18. `./src/core/matchEvaluator.ts` (Create)
*   **Type / Scope**: TypeScript Module (Match State Machine & Dispatch Orchestrator)
*   **Proposed Changes**: Evaluate incoming match snapshots against `tracked_matches` and `subscriptions`: resolve target channel(s) (`league_channel_routes` override → `server_settings.default_channel_id`), skip finished matches older than 2 hours on cold startup, enforce the 2-poll `FINAL` settle check (`FINAL_PENDING` → `FINAL_SENT`), claim idempotency via `dispatched_events` (`UNIQUE(guild_id, channel_id, match_dedup_key, event_type)`), and send formatted embeds via the Discord client.

#### 19. `./src/core/scheduler.ts` (Create)
*   **Type / Scope**: TypeScript Module (Two-Speed Adaptive Scheduler)
*   **Proposed Changes**: Run three non-overlapping timers with clean `stop()` support: (1) slow schedule + team catalog sync every 6 hours, (2) fast active-window poller every 2–3 minutes that skips external HTTP calls entirely when no tracked match falls inside `[scheduled_start - 75m, scheduled_start + 6h]` or live states, and (3) daily online SQLite backup trigger.

#### 20. `./src/discord/client.ts` (Create)
*   **Type / Scope**: TypeScript Module (Discord Gateway, Command Sync & Onboarding)
*   **Proposed Changes**: Create `discord.js` `Client` with minimal `GatewayIntentBits.Guilds` intent; register guild slash commands directly to `DISCORD_GUILD_ID` on `ready`; run idempotent `#sport-reporter` auto-onboarding on `guildCreate` and initial boot (only creating `#sport-reporter` if no default channel is saved, no `#sport-reporter` exists, and `ManageChannels` is granted; otherwise logging a setup prompt); route slash commands and autocomplete interactions with plain-English error replies.

#### 21. `./src/discord/commands/team.ts`, `./src/discord/commands/channel.ts`, `./src/discord/commands/status.ts`, & `./src/discord/commands/config.ts` (Create)
*   **Type / Scope**: TypeScript Modules (Guild Slash Commands)
*   **Proposed Changes**:
    *   `team.ts`: `/team add` (catalog autocomplete), `/team remove` (subscribed-team autocomplete + 1-click confirmation button if removing another user's team), `/team list` (grouped by league with route & `added_by`); posts visible audit notice and writes `config_audit_log`.
    *   `channel.ts`: `/channel set <channel> [league]` and `/channel health <channel>` verifying `ViewChannel`, `SendMessages`, and `EmbedLinks` before saving; posts visible audit notice.
    *   `status.ts`: `/bot-status` displaying uptime, per-provider health (green/red + last success timestamp), subscription counts, and next active match windows.
    *   `config.ts`: `/config export` returning a downloadable `.json` attachment and `/config import` restoring subscriptions/routes after `zod` validation.

#### 22. `./src/index.ts` (Create)
*   **Type / Scope**: TypeScript Module (Process Entrypoint)
*   **Proposed Changes**: Wire config loading, `pino` logger, SQLite initialization + pre-migration backup, providers, `healthWatchdog`, `matchEvaluator`, Discord client, and `scheduler`; register `SIGINT`/`SIGTERM` handlers to stop timers, disconnect Discord, and close SQLite cleanly.

#### 23. `./tests/fixtures/*.json` & `./tests/*.test.ts` (Create)
*   **Type / Scope**: Offline Recorded Fixtures & Automated Test Suite (`vitest`)
*   **Proposed Changes**:
    *   Fixtures: `espn-nba-scoreboard.json`, `espn-nba-summary.json`, `espn-epl-scoreboard.json`, `espn-epl-summary.json`, `lol-riot-schedule.json`, `lol-leaguepedia-matches.json` (covering pre-game, confirmed lineup, live, final, postponed, and intentionally malformed payloads).
    *   `tests/spoilerFormatter.test.ts`: Asserts neutral titles/colors, valid `||...||` wrapping, and leak-guard rejection on bad inputs.
    *   `tests/providers.test.ts`: Validates ESPN NBA/EPL parsers, Riot + Leaguepedia parsers, cross-source LoL deduplication, serial pacing, and automatic fallback after 3 Riot failures.
    *   `tests/matchEvaluator.test.ts`: Tests in-memory SQLite state transitions, 2-poll `FINAL` confirmation, head-to-head single-alert deduplication (Lakers vs. Celtics), restart idempotency, 2-hour cold-startup skip cutoff, and `/config export` → `/config import` round-trip.
    *   `tests/commands.test.ts`: Tests `/channel set` permission validation, `#sport-reporter` auto-onboarding with and without `ManageChannels`, `/team remove` cross-user confirmation, and audit log notices.

#### 24. `./README.md` (Create)
*   **Type / Scope**: Non-Technical Setup, Hosting & Operations Guide
*   **Proposed Changes**: Step-by-step plain-English guide covering: (1) creating the Discord Bot in Discord Developer Portal and generating the invite URL with exact minimal permissions, (2) optional Leaguepedia bot-password setup, (3) deploying to Railway Hobby (linking GitHub, attaching a 1 GB Persistent Volume at `/data`, turning off Sleep on Idle, setting a monthly spending cap, adding environment variables), (4) running `/config export`, and (5) executing the 3-step rollback procedure.

---

### Verification Plan

*   **Compilation / Build**: `npm run build` (`tsc`) exits 0 with zero errors; `docker build .` compiles `better-sqlite3` and boots the runtime image cleanly.
*   **Type Checking**: `npm run typecheck` (`tsc --noEmit`) passes with strict mode enabled.
*   **Static Analysis & Linting**: `npm run lint` (`eslint .`) passes with zero warnings or errors.
*   **Unit & Integration Tests**: `npm test` (`vitest run --coverage`) passes all 4 test suites offline using recorded fixtures (no live internet required during CI/local test runs).
*   **Test Coverage Requirement**: ≥85% branch coverage across `src/core/` (spoiler guard, match state machine, health watchdog) and `src/db/` (migrations, idempotent ledger, backup/export/import).
*   **E2E / Live Smoke Verification (Manual Pre-Launch Check)**:
    1. Start the bot locally against a private test Discord server (`.env` with local `./data` SQLite file) and verify `#sport-reporter` auto-creation (and graceful fallback without `ManageChannels`).
    2. Run `/team add` for T1 (LoL), Los Angeles Lakers (NBA), and Arsenal (EPL), verify autocomplete + audit notice, run `/team list`, `/bot-status`, and `/config export`.
    3. Trigger a recorded fixture replay into a `#bot-testing` channel and inspect rendered embeds on both Discord Desktop and Discord Mobile to confirm zero score leaks in titles, footers, or push previews.
    4. Deploy to Railway Hobby with `/data` Persistent Volume attached, redeploy once, and verify `/team list` retains all saved subscriptions across restarts.

--------------------------------------------------------------------------------

<!-- Provenance: Indicates initial structural drafting via EGM. -->

*Drafted with EGM*
