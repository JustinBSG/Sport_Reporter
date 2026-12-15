# Sport Reporter Discord Bot

* **Author:** Justin_Lau
* **Date:** 2026-12-14

## Overview

Following favorite teams across different sports and esports currently forces friends to juggle separate apps (NBA app, football trackers, Instagram, esports sites). **Sport Reporter** is a private Discord bot built for a **single server of ~10 friends** so everyone can track their teams in one shared place without spoiling match outcomes for people watching replays.

* **Stage 1 (Launch):** Covers **NBA** (basketball), **LCK** (League of Legends esports), and **English Premier League** (football/soccer). Any friend in the server can add or remove unlimited teams within those leagues and pick where alerts go. The bot posts a **pre-game roster/match alert** before kickoff and a **spoiler-hidden final result** within **5–10 minutes** after the match ends.
* **Stage 2 (Later Expansion):** Adds tighter **near-instant end-of-match reporting** (optimizing down from the 5–10 minute Stage 1 buffer as close to match end as free feeds allow), sport-specific mid-game alerts (each game of a LoL Best-of-3/Best-of-5, football halftime, basketball quarters), richer sport-specific competition data and visual graphs (box-score splits, match timelines, gold/lead charts), additional leagues (other LoL regions plus Valorant and CS2), and scheduled team news via free RSS feeds.
* **Budget & Maintenance Target:** **$0–$5/month target** (**$10/month hard cap**) across hosting and data, running on free public/unofficial sports feeds with clear step-by-step hosting instructions and minimal routine upkeep.

---

## Analysis

This analysis synthesizes findings from 7 independent review lenses (Architecture & Cost Economics, Technical/API & Observability, Simplicity/YAGNI, Comprehension/UX, Implementation Readiness & Migration, Structural Boundaries, and Inventive Contradiction Analysis).

### 1. Suggested Infrastructure (Plain-English Architecture)

For ~10 friends and a 5–10 minute delay allowance, the project does **not** need a separate backend server, a paid online database, or a complex cloud setup. The cleanest design is a **"One Box + One File"** architecture:

```mermaid
flowchart LR
    Feeds["Free Sports Feeds (ESPN & LoL Esports)"] --> Adapters["Isolated League Translators (NBA / EPL / LCK)"]
    Adapters --> Scheduler["Adaptive Match Scheduler (Idle Between Games)"]
    Scheduler --> DB["Single SQLite File (Settings + Sent History)"]
    Scheduler --> Spoiler["Spoiler-Safe Message Formatter"]
    Spoiler --> Discord["Private Discord Server (~10 Friends)"]
    Discord -->|"Slash Commands"| DB
    Adapters -->|"3+ Errors"| Health["Owner Health Alert (#bot-health)"]
```

* **One always-on program (strictly outbound-only in Stage 1):** A single lightweight **TypeScript (Node.js 22 LTS)** program (`discord.js` + `better-sqlite3` + `zod`) using ~80–150 MB of memory. Because it only *pulls* data out from sports websites and connects to Discord, you do **not** need a public web address, domain name, security certificates, or open firewall ports in Stage 1.
* **One SQLite database file living on Railway's cloud Persistent Volume (`/data/sport_reporter.db`):** This file stays **in the cloud on Railway's server** (not on your home PC), and avoids renting a separate database server. It is called a "local" database only because it sits on the same cloud machine's hard drive right next to the bot code (configured in `WAL` mode so simultaneous reads/writes do not lock up).
  * **What it stores (small text records only—no images, videos, or chat logs):**
    1. **Server & channel settings** (~1 KB): Default channel and optional per-league channels.
    2. **Subscribed teams** (<20 KB even for 100 teams): League, team ID, display name, who added it.
    3. **Upcoming & recent match calendar** (~1–2 MB/year): Scheduled games and status tracking.
    4. **Dispatched alert ledger** (~1–2 MB/year): Checklist of every alert already posted so restarts never duplicate alerts.
    5. **Provider health, config audit history, and Stage 2 RSS seen-links** (~5–15 MB/year, pruned periodically).
  * **Volume capacity math:** A **1 GB (1,024 MB) Persistent Volume** on Railway ($0.15/month) easily fits **10–20 MB/year** of data (<2% per year—50+ years of headroom), provided raw log files are capped/rotated (e.g., max 20 MB) so runaway error logs cannot fill the disk.
* **Isolated league translators ("Adapter Pattern"):** NBA, Premier League, and LCK each live in their own small, separate code module that converts messy website data into one shared internal format (`upcoming`, `pregame`, `milestone`, `final`). If Riot changes its LCK website format, NBA and Premier League alerts keep working uninterrupted, and fixing LCK only touches one small file.
* **Two-speed adaptive polling (protects "unlimited teams"):**
  * *Slow check (2–4 times per day):* Downloads each league's upcoming schedule and saves start times.
  * *Fast check (every 2–5 minutes, only during active game windows):* Wakes up ~75 minutes before a tracked match starts and goes back to sleep once the match finishes.
  * *League-first fetching:* Fetches **one scoreboard per league**, then checks locally which subscribed teams are playing. Tracking 30 NBA teams makes the exact same number of web requests (<1,500 calls/day total) as tracking 1 team.

### 1.5 Chosen 24/7 Host: Railway (Hobby Plan — $5/month)

**Selected by author:** **Railway Hobby ($5/month)**, which includes $5/month in usage credit.

* **How it works:** Connect your GitHub repository in Railway's web dashboard; Railway automatically builds and runs the bot 24/7 and redeploys whenever you push updates—no manual Linux server administration required.
* **Why it stays inside $5/month:** A lightweight TypeScript bot (~80–150 MB RAM, idle most of the day) plus a 1 GB Persistent Volume ($0.15/mo) typically consumes only ~$1.50–$3/month of your included $5 credit.
* **Two mandatory Railway settings:**
  1. **Attach a Persistent Volume** (mounted at `/data`) and store the SQLite file at `/data/sport_reporter.db` so redeploys never wipe saved teams or alert history.
  2. **Keep "Sleep on Idle" (Serverless) disabled** so the Discord bot stays online 24/7, and set a **hard monthly billing limit** in Railway settings to prevent surprise overages.

#### Other 24/7 Cloud Hosts Compared (Alternatives)

| Host | Monthly Price | What You Get | Ease of Setup | Watch-Outs |
| :--- | :--- | :--- | :--- | :--- |
| **Railway (Hobby) — Selected** | **$5/mo** (includes $5 usage credit) | GitHub auto-deploy + 1 GB Persistent Volume ($0.15/mo) + browser logs | **Easiest** (web dashboard) | Must attach Persistent Volume and keep sleep-on-idle off. |
| **Fly.io** | **~$2.35–$4/mo** | 256–512 MB RAM always-on machine + 1 GB Persistent Volume ($0.15/mo) | Medium (small CLI command) | Pay-as-you-go billing; no dedicated IP needed for an outbound bot. |
| **DigitalOcean (Basic Droplet)** | **$4/mo** (512 MB) or **$6/mo** (1 GB) | Full Linux VPS with 10–25 GB persistent SSD | Medium (guided Linux setup) | Flat monthly price cap—no surprise usage spikes. |
| **Hetzner Cloud (CX23)** | **~€5–€5.50/mo (~$5.50–$6/mo)** | 2 vCPU, 4 GB RAM, 40 GB persistent SSD | Medium (guided Linux setup) | More headroom than needed; occasional entry-tier regional stock limits. |
| **Oracle Cloud Always Free** | **$0/mo** | Free ARM Linux VM + persistent disk | Hardest | Strict credit-card verification and frequent "Out of Capacity" signup blocks. |

#### Plain-English Glossary

| Term | Plain-English Meaning |
| :--- | :--- |
| **Single-process bot** | One small program that handles both Discord commands and checking sports scores—no second "backend server" required. |
| **SQLite file** | A lightweight database saved as one regular file inside the bot's folder, rather than a separate paid database service. |
| **Persistent disk / volume** | Cloud hard-drive space that keeps your files safe when the server restarts or updates (unlike temporary "ephemeral" disks that wipe clean). |
| **Unofficial public JSON feed** | The hidden data links that websites like ESPN and `lolesports.com` use to load scores in your browser—free to read, but they can change format without warning. |
| **RSS feed** | A standard, free news list published by sites like Google News, ESPN, and Reddit that programs can read reliably without an AI or paid key. |
| **Webhook** | A special private URL that lets one service push a message directly into another service (like posting into a Discord channel). |

---

### 2. Core Critiques, Risks, Failure Modes & Hard Boundaries

> [!WARNING]
> **Six critical failure modes were flagged across multiple independent lenses.** Every item below needs an explicit boundary or guardrail before writing code.

| Risk Area | Severity | Plain-English Problem | Required Boundary / Mitigation |
| :--- | :--- | :--- | :--- |
| **1. "$0 Free Cloud" vs. Persistent Storage** | Blocker | Free cloud web hosts (like Render Free) put apps to sleep after ~15 minutes of inactivity (killing live alerts) and wipe local hard drives on restart (deleting everyone's teams and causing old-match spam). Running on a home Windows PC fails whenever the PC sleeps, reboots for updates, or loses Wi-Fi—especially across Korea (LCK), UK (EPL), and US (NBA) time zones—and costs $5–$15/month in electricity. | Budget **$4–$6/month** for a small always-on server with a real persistent disk (e.g., Hetzner VPS or Railway Hobby with a mounted Persistent Volume). Treat **$0** as viable *only* via Oracle Cloud Always Free VM (harder signup/capacity), an always-on Raspberry Pi/NAS you already own, or switching to a **no-slash-command scheduled webhook script** (see Alternatives). Add a daily backup of subscriptions + a startup rule that never posts matches ended >2 hours ago. |
| **2. "Pre-Game Lineup" Works Differently in Every League** | Resolved | Official match-day starting lineups publish on different schedules: **Premier League** publishes starting 11 ~60–75 min early (inside ESPN's per-match detail endpoint); **NBA** locks starting 5 ~15–30 min before tip-off with late injury scratches; **LCK** exposes a 5–6 player registered season squad until draft starts, and **Leaguepedia** rate-limits aggressively (`HTTP 429`). | **Accepted by author:** Different release timing per sport is expected. Stage 1 sends **"Best-Available Roster"** labeled clearly as *"Confirmed Starting Lineup"* (EPL / late NBA) vs. *"Expected / Registered Roster"* (LCK fallback), using polite cached requests. |
| **3. Discord Spoiler Traps & Metadata Leaks** | Resolved | In regular chat text, `\|\|score\|\|` hides text behind a clickable dark bar. However, inside styled bot **Embed cards**, Discord **does not hide** `\|\|text\|\|` placed in the card's **Title**, **Author**, **Field Name**, or **Footer**—it prints the raw `\|\|` characters openly. Winner colors/logos also leak results, and RSS news headlines can spoil games right after they end. | Enforce one central **`SpoilerSafeFormatter`**: keep card titles and sidebar colors strictly neutral (`[LCK] T1 vs Gen.G — Final Result`), put **all** scores/winners inside `\|\|...\|\|` in the **Description** or **Field Values** (where Discord hides them properly), verify with an automated pre-send check, and auto-spoiler Stage 2 RSS news for 24 hours after a match starts. *(For Stage 2 BO3/BO5, author opted to show the game number and hide the result behind `\|\|...\|\|`.)* |
| **4. Silent Breakage of Unofficial Free Feeds** | Blocker | ESPN's public JSON endpoints, Riot's undocumented LoL Esports `x-api-key`, and Leaguepedia can rename fields, rotate keys, or block IPs with zero notice. To friends in Discord, a broken feed looks identical to "my team didn't play today"—trust dies silently. | Validate all incoming data against strict schemas, keep external API keys/URLs in config variables (not hardcoded), log raw error snippets, add a `/bot-status` command, and **auto-alert a `#bot-health` channel or owner DM** after 3 consecutive failures so breakages are loud and easy to fix. |
| **5. Stage 2 Consumer Grok Bot Webhook Trap** | Resolved | A consumer Grok subscription (X Premium / SuperGrok) does **not** include xAI developer API billing, burns personal weekly quota, risks hallucinations/spoiler leaks, and complicates architecture. | **Resolved by author:** Dropped consumer Grok backend push. Stage 2 team news will use **free RSS feeds** (Google News RSS, ESPN JSON news, Reddit `.rss`) with duplicate filtering and a 24-hour post-match spoiler shield. |
| **6. Open 10-Friend Permissions & Real-World Match Messiness** | Major | Letting all 10 friends freely add unlimited teams and move the target channel can cause accidental deletions, channel hijacks, or NBA schedule noise (3–4 games/week per team) drowning out weekly EPL/LCK games. Head-to-head matches between two followed teams (e.g., Lakers vs. Celtics) cause duplicate alerts if keyed per team. Overtime, stoppage time, LCK pauses, and flickering feeds can trigger premature "Final" alerts. | Deduplicate alerts strictly by **`match_id`** (never per team). Validate Discord channel permissions immediately when `/channel set` runs, post a short visible audit notice whenever someone changes teams or channels (*"Alex removed Arsenal"*), support optional per-league channels, use Discord dynamic timestamps (`<t:UNIX:F>`) for automatic local time zones, and confirm `FINAL` across **2 consecutive polls** (using your 5–10 min buffer as a settle check). |

#### Additional Stage 2 Boundary: Valorant & CS2 Data Wall
Stage 1 (NBA, Premier League, LCK) fits a $0 data budget because ESPN and Riot's web backend expose clean, unblocked JSON. **Stage 2 esports (Valorant and CS2) are substantially harder for free:** CS2's primary site (`HLTV`) aggressively blocks automated scripts with anti-bot protection, and Valorant scrapers (`VLR.gg`) break frequently. Before building custom scrapers in Stage 2, evaluate **PandaScore's free developer tier** (official documented API for basic schedules/results across LoL, Valorant, and CS2) and accept that free live map-by-map granularity may hit a paid wall.

#### How Stage 2 RSS News Works (and Its Boundaries)
RSS ("Really Simple Syndication") is a free, stripped-down news list published by websites so programs can read new headlines, clickable links, and publish times without scraping ads or needing paid API keys. In Stage 2, the bot combines **Google News RSS** (using disambiguated queries like `"T1 LCK"` rather than bare `"T1"`), **ESPN public news feeds**, and **Reddit `.rss` feeds** (useful for fast esports coverage):
* **Pipeline:** Fetch on a schedule (e.g., twice a day) → skip URLs already recorded in SQLite → collapse duplicate headlines and cap at 2–3 items per team → automatically wrap headlines in `||spoiler||` tags for 24 hours after a tracked team's match begins → post one clean digest to Discord.
* **Honest limits:** RSS delivers real headlines and clickable links (not AI-written prose paragraphs), and X/Twitter-only rumors appear only once a news outlet or Reddit picks them up (usually 5–30 minutes later).

#### Stage 2 Low-Latency Optimization Boundary
Stage 1 intentionally keeps a **5–10 minute buffer** (2–5 minute polling + 2-poll `FINAL` confirmation) for simplicity and zero rate-limit risk. Stage 2 can tighten end-of-match polling (for example, polling every 20–30 seconds strictly during the closing minutes of a live game) to report results much closer to the final whistle. **Realistic boundary:** Free unofficial feeds still carry their own upstream publication lag (~15–60 seconds after match end, occasionally longer on Leaguepedia), whereas true sub-5-second push alerts require paid commercial WebSocket feeds well above the $10/month ceiling.

#### Stage 2+ Rich Match Data & Visual Graphs (Sport-Specific)
For later releases after Stage 1 stabilizes, final results and mid-game updates can include deeper sport-specific statistics and generated visual charts pulled from free endpoints:
* **NBA (Basketball):** Quarter-by-quarter linescores, team shooting splits (`FG%`, `3P%`, `FT%`), rebounds/assists/turnovers, top player box-score leaders, and point-differential / lead-change graphs (sourced from free ESPN `summary` data).
* **English Premier League (Football):** Goal, card, and substitution timelines, possession percentage, shots and shots on target, corners/fouls, expected goals (`xG` where available), stat comparison bars, and a 90-minute pitch-formation / event timeline (sourced from free ESPN `summary` data).
* **LoL Esports:** Draft picks and bans, game durations, K/D/A, gold, towers, dragons, and Barons, top damage dealers, per-game BO3/BO5 series breakdowns, plus gold-difference timeline and player damage bar charts (sourced from Riot live/match-details endpoints and Leaguepedia Cargo `ScoreboardGames` & `ScoreboardPlayers`).
* **Future Esports (Valorant / CS2):** Map scores, half splits, ACS/ADR, K/D/A, and round-history timelines when those leagues are evaluated for Stage 2.
* **Spoiler-Safe & Low-RAM Design Guardrails:**
  * *Zero visual spoilers:* Generated chart images can expose winners visually before text is expanded. Every graph must upload with Discord's `SPOILER_*.png` filename prefix (blurring the image until tapped) or stay hidden behind an on-demand **"Reveal Stats & Graphs"** Discord button that responds privately (*ephemeral*).
  * *Cloud budget friendly:* Generate charts strictly **in memory** using a lightweight SVG-to-PNG renderer (no headless Chromium/Puppeteer) and send them directly as Discord attachments—keeping Railway Hobby RAM under budget and avoiding binary bloat on the 1 GB `/data` Persistent Volume.

---

### 3. Inventive Contradictions & Ideal Final Result (IFR)

Instead of accepting common trade-offs as inevitable, the architecture resolves five core contradictions:

1. **Rich Live Updates vs. Zero Spoiler Leaks**
   * *Transform (Single Living Match Card + Post-Match News Shield):* In Stage 2, post **one fixed message per match** and edit it in place using uniform-length spoiler blocks so a 3–0 sweep leaves the exact same visual footprint as a 5-game series. Automatically wrap team news headlines behind spoiler tags for 24 hours after that team's match starts.
   * *Secondary trade-off:* Editing a message does not trigger fresh mobile push notifications for every quarter/map (which also reduces notification fatigue), and auto-spoilering news adds one extra tap for non-score stories on game day.
2. **Unlimited Teams & 5–10 Minute Alerts vs. Free API Rate Limits**
   * *Transform (Schedule-Driven Adaptive League Polling):* Fetch schedules a few times a day, sleep when no tracked team plays, and poll **once per league** (not per team) every 2–5 minutes only during active match windows.
   * *Secondary trade-off:* Slightly more scheduling code to handle delayed starts, overtime, and long esports pauses via a sliding match window (up to ~6 hours after scheduled start).
3. **$0 Unofficial Feeds vs. Silent Decay & Maintenance Headaches**
   * *Transform (Isolated Translators + Loud Self-Diagnostics + Offline Fixtures):* Isolate each league behind a small translator module, turn repeated parse/HTTP failures into an instant `#bot-health` diagnostic alert with the failing snippet, and commit saved JSON test files so future parser repairs can be tested offline in seconds when no games are live.
   * *Secondary trade-off:* Health alerts need a cooldown (e.g., max once per 12 hours) so brief website hiccups do not spam the channel.
4. **Always-On Persistence vs. $0–$5 Budget & Zero Data Loss**
   * *Transform (Single-File SQLite + Automatic Discord Backup Channel):* Keep the simplicity of one local SQLite file, and automatically export a tiny JSON snapshot of subscriptions/settings to a private `#bot-backups` Discord channel whenever settings change—giving free off-server backups without setting up S3 or a cloud database.
   * *Secondary trade-off:* Requires restoring the small JSON snapshot if you ever migrate to a fresh server (a 1-command import).
5. **Readable Stage 2 Team News vs. Free, Reliable Automation**
   * *Transform (Rule-Based RSS Digest Intermediary):* Pull free RSS/JSON feeds, collapse duplicate stories covering the same headline, cap each team at 2–3 top items per scheduled post, apply the post-match spoiler shield, and avoid brittle consumer-chatbot scraping completely.
   * *Secondary trade-off:* Friends receive clean curated headlines and real links rather than AI-written prose summaries.

---

## Goals vs. Non-Goals

### In-Scope Goals

**Stage 1 (Launch MVP):**
* **Single-process, outbound-only Discord bot** in **TypeScript (Node.js 22 LTS)** with embedded SQLite (`WAL` mode) hosted on **Railway Hobby ($5/month + Persistent Volume)**, using versioned schema migrations from Day 1 (forward-compatible event ledger so Stage 2 requires no database rewrite).
* Supported leagues: **NBA**, **LCK (League of Legends)**, and **English Premier League** via free public/unofficial feeds (ESPN public JSON; unofficial LoL Esports API, with optional Leaguepedia fallback).
* **Automatic onboarding & flexible channel routing:** On joining the server, the bot checks for an existing `#sport-reporter` channel and creates one automatically (if granted `Manage Channels` permission, with graceful fallback if not) as the default channel, posting a short setup guide. Any of the ~10 friends can interact with the bot via server-specific Discord slash commands with team-name autocomplete (`/team add`, `/team remove`, `/team list`, `/channel set`, `/bot-status`) and reassign either the default updates channel or optional per-league channels at any time.
* Pre-game alert before kickoff (confirmed lineup where available, or clearly labeled expected roster / match reminder) and spoiler-hidden final result within 5–10 minutes after match completion.
* Centralized `SpoilerSafeFormatter`, match-level head-to-head deduplication, 2-poll `FINAL` settle check, Discord dynamic local timestamps, channel permission checks, visible config audit notices, and `#bot-health` failure alerts.
* Clear step-by-step setup, Discord Developer Portal, hosting, and safe update/rollback instructions.

**Stage 2 (Deferred Until Stage 1 Runs Smoothly for ~1 Month):**
* Tighter **near-instant end-of-match reporting** (faster polling during the closing minutes of live matches, within free-feed upstream update speed).
* Sport-specific mid-game milestone alerts (LoL BO3/BO5 per-game results showing game number with hidden result, football halftime, NBA quarter breaks).
* Richer sport-specific competition statistics and spoiler-safe visual graphs (rendered on demand via a Reveal button or as `SPOILER_*.png` attachments using lightweight in-memory SVG-to-PNG generation).
* Additional leagues: other LoL regions (LEC, LPL, international) first, then evaluating Valorant and CS2 based on available free/low-cost APIs.
* Scheduled team news digest using free RSS/JSON feeds (with deduplication and 24-hour post-match spoiler shield), or an off-the-shelf free RSS bot.

### Out-of-Scope Non-Goals
* **Paid commercial sports/esports data APIs** (e.g., Sportradar, PandaScore Live Pro, API-Sports Pro) costing $20–$500+/month.
* **Separate backend web server, hosted cloud database, or public web dashboard** (overkill for 10 friends in 1 server).
* **Sub-5-second paid live play-by-play WebSocket feeds** (Stage 1 keeps a 5–10 minute polling buffer; Stage 2 optimizes polling speed within free public feed limits).
* **Multi-server public bot hosting / SaaS scaling** (built strictly for 1 private server).
* **Browser-scraping or unauthorized automation of consumer Grok accounts** (brittle, unobservable, and violates consumer terms).
* **Automatic `@everyone` push pings** (silent channel posts by default to prevent notification fatigue).

---

## Alternatives Weighed

1. **Combine 3–4 Existing Free Discord Bots (ReadyCheck + UnifyFootball + SportDataIQ + MonitoRSS) — *Rejected by author (for core score tracking)***
   * *Why weighed:* Zero code, $0/month, installable in 15 minutes.
   * *Why rejected:* No single free bot combines NBA, English Premier League, and LCK cleanly; existing bots rarely enforce uniform inline `||spoiler||` tags across all sports, split commands/paywalls across 4 tools, and clutter channels with inconsistent formatting. *(Note: Using a free RSS bot like MonitoRSS remains a strong zero-code candidate specifically for Stage 2 news.)*
2. **Separate Backend Server + Hosted Online Database (e.g., FastAPI/Node API + Supabase/Postgres) — *Rejected***
   * *Why weighed:* Initially proposed by the author for storing Grok-collected news and serving the Discord bot.
   * *Why rejected:* Adds extra hosting complexity, network failure points, and free-tier database sleep/pause limits (e.g., Supabase pausing inactive projects) for zero benefit at 10 users. A single-process bot with an embedded SQLite file handles the full workload in <20 MB/year.
3. **Consumer Grok Bot Pushing News to a Custom Backend — *Rejected as Stage 2 baseline (deferred to optional webhook spike only)***
   * *Why weighed:* Author already pays for a consumer Grok subscription.
   * *Why rejected:* Consumer Grok does not include developer xAI API billing, draws from a shared personal weekly quota, struggles to stay synced with dynamic Discord team lists, risks AI hallucinations and spoiler leaks, and forces an outbound-only bot to expose a public HTTPS endpoint unless Grok can POST directly to a Discord Incoming Webhook.
4. **Local Self-Hosting on a Home Windows PC — *Rejected for production (kept for local testing only)***
   * *Why weighed:* $0 platform hosting fee and persistent local disk by default.
   * *Why rejected:* Korea (LCK), UK (EPL), and US (NBA) matches span all 24 hours. A home PC misses alerts whenever it sleeps, reboots for Windows updates, or loses Wi-Fi, and running a desktop 24/7 costs $5–$15/month in electricity—more than a $4–$5/month cloud server. *(Still viable if the author already runs a 24/7 Raspberry Pi or home NAS.)*
5. **Paid Commercial Sports APIs (`balldontlie` All-Star, `API-Football` Pro, `PandaScore` Live) — *Rejected***
   * *Why weighed:* Stable, documented schemas with official lineup and live score guarantees.
   * *Why rejected:* Costs $30–$400+/month combined across NBA, Premier League, and LCK—far above the $0–$10/month budget ceiling.
6. **Zero-Server Scheduled Script + Discord Webhook (GitHub Actions / Cloudflare Cron, $0/month) — *Rejected by author***
   * *Why weighed:* Surfaced by the Contrarian/YAGNI Goldfish lens. Runs for $0/month with no server maintenance or persistent disk setup, posting via a Discord Webhook from a plain-text team list edited in GitHub.
   * *Why rejected:* Gives up live in-Discord slash commands (`/team add`, `/channel set`) and automatic channel onboarding. Author opted for Railway Hobby ($5/month) to preserve full 24/7 Discord interactivity for all ~10 friends.
7. **Go (`discordgo`) vs. TypeScript on Node.js 22 LTS (`discord.js`) — *TypeScript Selected***
   * *Why weighed:* Go compiles to a single binary using ~15–30 MB RAM vs. TypeScript/Node's ~80–150 MB RAM.
   * *Why TypeScript won:* On Railway Hobby's $5/month minimum credit floor, both TypeScript (~100 MB RAM) and Go (~25 MB RAM) stay well under the included $5/month credit—so Go saves $0 in real monthly cost while adding more boilerplate for Discord slash commands/autocomplete and slower parser edits when unofficial sports feeds change.

---

## Key Decisions & Staging for Next Steps

### Decisions Locked During Ideation
* **Architecture & Hosting:** Single-process, outbound-only Discord bot in **TypeScript (Node.js 22 LTS)** (`discord.js` + `better-sqlite3` + `zod`) with embedded SQLite (`WAL` mode), hosted 24/7 on **Railway Hobby ($5/month)** with a **1 GB Persistent Volume** mounted at `/data`, sleep-on-idle disabled, and a hard monthly spend limit.
* **Channel Onboarding & Routing:** Automatically creates `#sport-reporter` on server join (if `Manage Channels` permission is granted and no matching channel exists; otherwise prompts users to run `/channel set`). Users can run slash commands in any accessible channel (or restrict via Discord channel permissions) and configure both the default updates channel and optional per-league channel overrides.
* **Stage 1 Scope:** NBA, LCK, English Premier League; unlimited teams within those 3 leagues; 5–10 minute result buffer. Pre-game alerts post **best-available rosters** on each sport's natural timeline (confirmed starting XI for EPL ~60–75 min early, confirmed starting 5 for NBA ~15–30 min early, expected registered squad for LCK, clearly labeled).
* **Spoiler Policy:** Central `SpoilerSafeFormatter` keeps Embed titles and colors neutral and places all scores/winners strictly inside `||...||` in Discord's supported body/field areas. For Stage 2 BO3/BO5 series, show the game number and hide the game result inside `||...||`.
* **Stage 2 News:** Confirmed **free RSS feeds** (Google News RSS, ESPN JSON news, Reddit `.rss`) with duplicate filtering and a 24-hour post-match spoiler shield. Consumer Grok Bot backend push is dropped.
* **Governance & Observability:** All ~10 friends can add/remove teams and change channels via guild-scoped slash commands with autocomplete, immediate permission checks, visible in-channel audit notices, `/bot-status`, and `#bot-health` failure alerts after 3 consecutive upstream errors.

### Ready for Formal Design (`/egm-draft`)
All major architectural, hosting, scope, spoiler, and language decisions are locked. Next step is initializing the formal design document via `/egm-draft`.
