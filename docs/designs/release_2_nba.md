# Sport Reporter — Release 2 Design: NBA Deep Dive (`v2.0.0`)

* **Author:** Justin_Lau
* **Status:** Implemented & Verified on `uat` (`features/nba/*` merged)
* **Date:** 2026-12-16
* **Target Release:** `v2.0.0` (NBA-focused Stage 2 expansion)

---

## Overview

Release 1 (`v1.0.0` / `v1.1.0`) established unified pre-game roster alerts, spoiler-safe final results, guild slash commands, feed health monitoring, and rolling SQLite backups on Railway Hobby ($5/month).

**Release 2** deepens the **NBA** experience while preserving every Stage 1 invariant (single outbound-only Node.js process, embedded SQLite on `/data`, zero paid APIs, zero LLM tokens, and strict spoiler protection):

1. **Quarter-Break Mid-Game Alerts** on a **Single Living Match Card** (`Q1` → `Halftime` → `Q3` → `OT` → `Final`), edited in place with team & player quarter stats hidden behind `||...||`.
2. **Rich NBA Box-Score Data** (quarter linescores, full team shooting splits & hustle metrics, starters/key bench stats, and assigned game referees).
3. **Lightweight In-Memory Visual Graphs** rendered via `@resvg/resvg-js` (SVG-to-PNG, no Chromium):
   * **Side-by-Side Team Half-Court Shot Chart** (Made `●` / Missed `×` + 5-zone FG% badges, plus optional single-player filter)
   * **Scoring-Run / Lead-Change Graph** (point differential timeline across Q1–Q4 + OT)
   * **Quarter & Shooting Comparison Bar Chart**
4. **Near-Instant Closing-Minutes Polling** (automatically tightens from 2.5m to **25-second polling** strictly during **Q4 / OT**).
5. **Twice-Daily NBA News, Trades, Signings & Referee Report Digest** (`09:00` & `21:00` HKT) with a **24-hour post-match spoiler shield** and optional `/channel news` route.
6. **Interactive `/nba` Slash Commands** (`/nba standings`, `/nba schedule`, `/nba last <team> [player]`).

---

## Locked UX & Architectural Decisions

| Decision | Locked Choice | Rationale |
| :--- | :--- | :--- |
| **Quarter-Break Delivery** | **Single Living Match Card** (1 message per game edited in place at `Q1`, `Half`, `Q3`, `OT`, `Final`) | Prevents channel spam and repeat mobile push spoilers while showing uniform-length `||...||` spoiler blocks. Persists `discord_message_id` in `dispatched_events` so restarts keep editing the same card. |
| **Box Scores & Graphs Visibility** | Interactive **`Reveal Box Score & Graphs`** button (`nba_reveal:<eventId>`) replying **privately (*ephemeral*)** | Keeps the public channel uncluttered and guarantees zero accidental visual spoilers from chart curves or box-score numbers. |
| **Shot Chart Layout** | **Side-by-Side Team Half-Courts** (Away left, Home right, top-basket NBA.com orientation) with Made/Missed markers + 5-zone FG% overlays, plus optional single-player filter via `/nba last` | Matches official NBA.com orientation (`Away vs Home`), avoids overlapping 150–200 dots from both teams, and scales cleanly to Discord Desktop & Mobile embeds. |
| **News Digest Cadence & Scope** | **Twice daily** (`09:00` & `21:00` HKT) for followed NBA teams (transactions, team news, L2M/referee RSS), with optional `/channel news` override | Balances morning post-game coverage and evening trade/injury updates without flooding the alerts channel. |
| **Chart Rendering Engine** | **`@resvg/resvg-js`** (Rust-backed SVG → PNG in memory) | ~5–15 ms/chart, ~15–25 MB RAM overhead, zero headless browser/Chromium bloat, and PNG buffers are uploaded transiently to Discord (never stored on `/data`). |

---

## Verified Free Upstream Data Sources & Boundaries

All endpoints below were live-verified against free public feeds on 2026-12-15:

| Data Need | Endpoint | Verified Availability & Boundaries |
| :--- | :--- | :--- |
| **Live Scoreboard & Quarter State** | `site.api.espn.com/apis/site/v2/sports/basketball/nba/scoreboard?dates=YYYYMMDD` | Live & free. Single-day `?dates=YYYYMMDD` only (range queries return HTTP 400). Provides `period`, `displayClock`, `status.type.name` (`STATUS_END_PERIOD`, `STATUS_HALFTIME`, `STATUS_FINAL`). |
| **Box Score, Officials, Shot `(x, y)` & Lead Timeline** | `site.api.espn.com/apis/site/v2/sports/basketball/nba/summary?event={id}` | Live & free. Verified **100% of field goals** (`205/205` in sample game) include half-court `coordinate: { x, y }`, `scoringPlay`, `scoreValue`, `period`, `clock`, `homeScore`, `awayScore`; also includes `boxscore.teams`, `boxscore.players` (`MIN, PTS, FG, 3PT, FT, REB, AST, TO, STL, BLK, OREB, DREB, PF, +/-`), `header.competitions[0].competitors[].linescores`, `winprobability`, and `gameInfo.officials`. |
| **Conference Standings** | `site.api.espn.com/apis/v2/sports/basketball/nba/standings` | Live & free. Returns Eastern Conference (15 teams) and Western Conference (15 teams). |
| **NBA Trades, Signings & Waivers** | `site.api.espn.com/apis/site/v2/sports/basketball/nba/transactions` | Live & free. Structured trade/signing/waiver items by team and date with zero game-score spoilers. |
| **Team News** | `site.api.espn.com/apis/site/v2/sports/basketball/nba/news?team={id}` | Live & free. **Warning:** Headlines routinely include final scores (e.g., *"Lakers hold off Pelicans 111-103"*), making the 24-hour post-match `||spoiler||` shield mandatory. |
| **Last Two Minute (L2M) / Referee Reports** | Google News RSS (`news.google.com/rss/search?q=...`) | **Boundary:** `official.nba.com/l2m/json/L2M.json` returns `HTTP 403 Forbidden` (anti-bot blocked). Assigned referees come from ESPN `gameInfo.officials`; L2M & referee report stories are collected safely via Google News RSS. |

---

## Feature Roadmap (5 Branches off `uat`)

### Feature 9 — `features/nba/boxscore-and-graphs`
* **Rich Summary Parser (`src/providers/espn/nbaSummary.ts` & `schemas.ts`):**
  * Extend `zod` schemas to parse `linescores`, `boxscore.teams[].statistics` (`FG%`, `3P%`, `FT%`, `REB`, `AST`, `STL`, `BLK`, `TO`, `pointsInPaint`, `fastBreakPoints`, `turnoverPoints`, `largestLead`, `leadChanges`), full per-player stats, `gameInfo.officials`, and `plays[]` (filtering shooting plays with valid `(x, y)` coordinates and extracting `(elapsedSeconds, homeDiff)` timeline points).
  * Classify shots into 5 zones: **Paint / Restricted Area**, **Mid-Range**, **Left Corner 3**, **Right Corner 3**, and **Above-the-Break 3**, computing per-zone `made/attempted (FG%)`.
* **In-Memory SVG-to-PNG Chart Engine (`src/core/nbaCharts.ts`):**
  * Add `@resvg/resvg-js` runtime dependency (verify `Dockerfile` compatibility on `node:22-slim`).
  * `renderNbaShotChartPng(summary, options?: { playerName?: string })` — dark Discord-themed side-by-side half-courts with regulation lines, made `●` / missed `×` markers, and 5-zone FG% badges.
  * `renderNbaLeadChartPng(summary)` — scoring-run / lead-change differential curve across `Q1–Q4` (+ `OT`) with team color shading and largest-lead annotation.
  * `renderNbaComparisonChartPng(summary)` — quarter-by-quarter scoring bars + team shooting split comparison (`FG%`, `3P%`, `FT%`).
* **Box Score Formatter & Live Preview (`src/core/nbaBoxScoreFormatter.ts`, `src/scripts/previewAlerts.ts`):**
  * Format concise Discord Embeds for full box score + top performers + officials.
  * Add `npm run preview:nba-graphs` (and `dry-run` saving local scratch PNGs or verifying non-empty PNG headers) for visual inspection.

### Feature 10 — `features/nba/quarter-living-card`
* **Quarter-Break Detection & Living Match Card (`src/core/matchEvaluator.ts`, `src/core/spoilerFormatter.ts`, `src/discord/client.ts`):**
  * Track NBA period milestones (`Q1_END`, `HALFTIME`, `Q3_END`, `OT_END`, `FINAL`) using `dispatched_events` (`event_type = 'living_card'` stores `discord_message_id`; milestone keys prevent duplicate edits).
  * Implement `editEmbed(channelId, messageId, embed, components)` on `DiscordBotHandle` (with graceful fallback to sending a fresh message if the original was deleted).
  * Render Living Match Card with neutral title/color, quarter linescore + running score + per-quarter top team & player stat leaders strictly inside `||...||`, verified by `assertNoSpoilerLeak`.
* **Interactive `Reveal Box Score & Graphs` Button (`src/discord/interactions/nbaReveal.ts`):**
  * Attach button with `customId = nba_reveal:<externalMatchId>`.
  * On click, `deferReply({ flags: MessageFlags.Ephemeral })`, fetch ESPN `summary?event={id}`, render box-score embed + 3 PNG attachments in memory, and reply privately. Works cleanly across bot restarts.
* **Onboarding Fix (`src/discord/client.ts`):**
  * Invoke `registerGuildCommands()` inside `Events.GuildCreate` as well as `Events.ClientReady` so inviting the bot after startup registers slash commands immediately without requiring a restart.

### Feature 11 — `features/nba/fast-closing-poll`
* **Adaptive Q4 / OT Fast Polling (`src/core/scheduler.ts`, `src/providers/espn/espnProvider.ts`):**
  * Expose current period/clock metadata on live `CanonicalMatch` snapshots.
  * Keep standard 2.5-minute active polling for Q1–Q3, EPL, and LoL; switch NBA active polling dynamically to **25-second intervals** whenever any tracked NBA game is in `period >= 4` (Q4 or OT) or `FINAL_PENDING`.
  * Automatically drop back to 2.5m / idle once all closing NBA games reach terminal state.
  * Surface active fast-poll mode indicator in `/bot-status`.

### Feature 12 — `features/nba/news-digest`
* **Database Migration (`migrations/002_release2_nba.sql`):**
  * Add nullable `news_channel_id TEXT` column to `server_settings`.
  * Create `seen_news_items` table (`item_key TEXT PRIMARY KEY`, `category TEXT NOT NULL`, `published_at TEXT NOT NULL`, `seen_at TEXT NOT NULL`) with `idx_seen_news_seen_at` and pruning for entries older than 14 days via `NewsRepository.pruneOlderThanDays(14)`.
* **Category, Default Channels (`#general`, `#news`, `#health` & `/channel`) & Sport Branding (`src/core/leagueBranding.ts`):**
  * Auto-link or create the **`Sport Reporter`** category (`ensureSportReporterCategory()`) and organize `#general` (`ensureOnboardingChannel()`), `#news` (`ensureNewsChannel()`), and `#health` (`ensureHealthChannel()`) inside it on startup / `GuildCreate` (scoped strictly inside `categoryId` so any existing server `#general` is never hijacked). Health channel messages (welcome card + all `HealthWatchdog` alerts) are sent with `MessageFlags.SuppressNotifications` so notifications stay muted by default for everyone.
  * Distinct sport/league visual indicators on every match & news embed (`🏀 NBA • Basketball` `#E85D04`, `⚽ English Premier League • Football` `#7C3AED`, `🎮 LoL Esports • Esports` `#0EA5E9`) so multi-sport feeds are immediately distinguishable inside shared `#general` and `#news` while staying 100% spoiler-safe.
  * Add `/channel news channel:<#channel>` (validates `ViewChannel`, `SendMessages`, `EmbedLinks`, updates `server_settings.news_channel_id`, logs audit entry, displays in `/channel show`, and falls back via `resolveNewsChannel(guildId, fallbackLeague?)` if unset).
  * Preserve `news_channel_id` in `/config export` and `/config import` (backward-compatible optional `newsChannelId` field in `configSnapshotSchema`).
* **News & Transactions Aggregator (`src/providers/nba/newsProvider.ts`, `src/core/nbaNewsDigest.ts`):**
  * Fetch ESPN `transactions` (filtered to followed NBA teams), ESPN `news?team={id}`, and Google News RSS for L2M/referee reports.
  * Deduplicate against `seen_news_items` and cap at 3 unseen items per team (plus up to 3 L2M items) per digest.
  * **24-Hour Post-Match Spoiler Shield:** Check `tracked_matches` (`hasRecentMatchWithinHours`) for any followed team with an active/completed match within the last 24 hours (or any explicit `XX-XX` score pattern in headlines); automatically wrap non-transaction headlines in `||...||`.
  * Schedule twice daily at **09:00 HKT (`01:00 UTC`)** and **21:00 HKT (`13:00 UTC`)** inside `AdaptiveScheduler`.

### Feature 13 — `features/nba/commands`
* **Interactive `/nba` Command Group (`src/discord/commands/nba.ts`, `src/providers/espn/nbaStandings.ts`):**
  * `/nba standings [conference]` — Live Eastern & Western Conference tables (`#`, `Team`, `W-L`, `WIN%`, `GB`, `STK`, `L10`), sorted by `playoffSeed`.
  * `/nba schedule [team]` — Upcoming 7-day NBA games (optionally filtered to a single team via NBA catalog autocomplete) with `<t:UNIX:F> (<t:UNIX:R>)` timestamps.
  * `/nba last <team> [player]` — Looks back up to 10 days for the team's most recent completed NBA game and replies ephemerally with the full box score, officials, and all 3 PNG graphs; if `player` is provided, highlights that player's shots and zone FG% on the Shot Chart.
* **Documentation & Release Polish:**
  * Updated `README.md`, `docs/codebase.md`, `docs/deployment.md`, `docs/testing_release_2_nba.md`, and this spec on `uat`.

---

## Implementation Record (`uat`)

All 5 feature branches were implemented, verified (`npm run typecheck`, `npm run lint`, `npm run build`, `npm test` -> `24` test files / `68` tests passed, plus live `preview:nba-{lakers,living,news} dry-run`), and fast-forward merged into `uat`:

| Feature | Branch | Commit | Verification Highlights |
|---|---|---|---|
| **Feature 9** | `features/nba/boxscore-and-graphs` | `17f076f` | `tests/nbaSummaryAndCharts.test.ts`, `npm run preview:nba-lakers dry-run` (`63,964` B / `33,809` B / `30,007` B PNGs) |
| **Feature 10** | `features/nba/quarter-living-card` | `d893a3a` | `tests/nbaLivingCard.test.ts`, `npm run preview:nba-living dry-run` |
| **Feature 11** | `features/nba/fast-closing-poll` | `2678196` | `tests/fastClosingPoll.test.ts` |
| **Feature 12** | `features/nba/news-digest` | `75f0cc8` | `tests/nbaNewsDigest.test.ts`, `npm run preview:nba-news dry-run` |
| **Feature 13** | `features/nba/commands` | `5d4953c` | `tests/nbaCommand.test.ts`, `tests/smoke.test.ts` |

---

## Dual-Bot Local UAT vs. Production Railway Setup

Never run local UAT and Railway production with the same `DISCORD_BOT_TOKEN` (two Gateway sessions for one bot cause `Unknown Interaction` race errors). Use two free Discord Applications:

| Environment | Discord App | Target Server | Credentials Location | Storage | Git Branch |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Production (Railway)** | App #1 (`Sport Reporter`) | **Server B** (friends' live server) | Railway **Variables** tab | `/data` (1 GB Volume) | `main` |
| **Local UAT (PC)** | App #2 (`Sport Reporter UAT`) | **Server A** (private test server) | Local `.env` *(gitignored)* | `./data` (local disk) | `uat` / `features/nba/*` |

---

## Railway Hobby Cost, Memory & API Budget Analysis

* **Estimated Railway Usage (Hobby Plan includes $5.00/month credit):**
  * **RAM (~110–160 MB steady-state):** ~$1.40–$1.60/mo (`@resvg/resvg-js` adds ~15–25 MB once; PNG buffers are transient and never written to disk).
  * **CPU (<0.5% avg vCPU):** ~$0.15–$0.25/mo (25s polling runs only ~15–20 minutes per Q4/OT; PNG renders run ~15–40 ms only on click).
  * **Network Egress (~0.15–0.30 GB/mo):** ~$0.01–$0.02/mo (~200–300 KB per 3-chart reveal).
  * **Persistent Volume (1 GB, ~20–35 MB used):** $0.15/mo.
  * **Total:** **~$1.70–$2.10/month** ($0 overage; well inside the included $5/month credit).
* **AI / LLM Tokens:** **0 tokens ($0/month)** — fully deterministic rendering and aggregation.
* **ESPN HTTP Calls:** ~250–500 requests/day total (peak ~0.04 QPS during Q4; league-wide `scoreboard` covers all live Q4 games in a single call).

---

## Verification Plan

Each feature branch (`features/nba/*`) merges into `uat` only after passing:
1. `npm run typecheck`, `npm run lint`, `npm run build`, and `npm test` (offline Vitest suites using recorded ESPN `summary`, `standings`, `transactions`, `news`, and RSS fixtures).
2. Live preview / Server A UAT visual verification on both Discord Desktop and Discord Mobile (confirming crisp PNG rendering, zero spoiler leaks in titles/bodies/push previews, and button persistence across restarts).
3. Docker build verification confirming `@resvg/resvg-js` loads cleanly inside `node:22-slim`.
