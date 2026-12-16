# Release 2 NBA — UAT Testing Guide

* **Branch:** `uat` (`features/nba/*` merged)
* **Concrete Example Game:** Tuesday, 15 December 2026 — **New Orleans Pelicans @ Los Angeles Lakers** (ESPN `eventId`: `401910114`, Final Score: `LAL 111 - 103 NOP`, Q1–Q4: `28/29/22/32` vs `30/25/26/22`, Officials: `Brett Nansel, Ray Acosta, John Butler`)

This runbook walks through testing Features 9–13 one by one in your local **Server A UAT** environment while keeping production (`Server B`) untouched.

---

## Prerequisites

1. Point your local `.env` to your **Server A UAT** Discord application (`DISCORD_BOT_TOKEN`, `DISCORD_CLIENT_ID`, `DISCORD_GUILD_ID`) and keep `DATA_DIR=./data`.
2. Build and start the local UAT bot in **Terminal 1**:
   ```powershell
   npm run build
   npm start
   ```
   Wait for `"Connected to Discord"` and `"Synced guild slash commands"` in the logs. Run all `npm run preview:*` commands in **Terminal 2** so your Terminal 1 bot stays online to handle the interactive button clicks and slash commands.
3. Run the automated verification gate anytime:
   ```powershell
   npm run typecheck; if ($LASTEXITCODE -eq 0) { npm run lint }; if ($LASTEXITCODE -eq 0) { npm run build }; if ($LASTEXITCODE -eq 0) { npm test }
   ```
   Expected result on `uat`: `24` test files passed, `68` tests passed (`0` failures).

---

## Feature 9 — Rich NBA Box Score & 3 PNG Graphs

* **Modules:** [`src/providers/espn/nbaSummary.ts`](../src/providers/espn/nbaSummary.ts), [`src/core/nbaCharts.ts`](../src/core/nbaCharts.ts), [`src/core/nbaBoxScoreFormatter.ts`](../src/core/nbaBoxScoreFormatter.ts)
* **Automated Test:** `npx vitest run tests/nbaSummaryAndCharts.test.ts`
* **Live Dry-Run Check:**
  ```powershell
  npm run preview:nba-lakers dry-run
  ```
  Verify JSON prints `eventId: "401910114"` and 3 non-empty PNG chart buffers (`nba-shot-chart.png`, `nba-lead-chart.png`, `nba-comparison-chart.png`).
* **Post to Discord (Server A):**
  ```powershell
  npm run preview:nba-lakers
  ```
* **Checklist in Discord (Desktop & Mobile):**
  - [ ] Title shows `[NBA Box Score — Final] New Orleans Pelicans 103 - 111 Los Angeles Lakers`.
  - [ ] Monospace linescore renders `NO: 30 25 26 22 103` and `LAL: 28 29 22 32 111`.
  - [ ] Top Performers list **A. Reaves** (`31` pts) and **Z. Williamson** (`24` pts); Officials list `Brett Nansel, Ray Acosta, John Butler`.
  - [ ] All 3 PNG graphs display crisply on dark background: side-by-side NOP (left, `39/87 44.8%`) / LAL (right, `43/84 51.2%`) top-basket half-court shot chart with 5-zone FG%, lead-change differential timeline, and quarter/shooting comparison bar chart.

---

## Feature 10 — Quarter Living Match Card & Ephemeral Reveal Button

* **Modules:** [`src/core/matchEvaluator.ts`](../src/core/matchEvaluator.ts), [`src/core/spoilerFormatter.ts`](../src/core/spoilerFormatter.ts), [`src/discord/interactions/nbaReveal.ts`](../src/discord/interactions/nbaReveal.ts)
* **Automated Test:** `npx vitest run tests/nbaLivingCard.test.ts`
* **Live Dry-Run & Discord Preview:**
  ```powershell
  npm run preview:nba-living dry-run
  npm run preview:nba-living
  ```
* **Checklist in Discord:**
  - [ ] Public card has a neutral title `[NBA] Los Angeles Lakers vs New Orleans Pelicans — Final Result` and neutral sidebar color (`#4F545C`).
  - [ ] Score, Quarter Linescore, Team Stats, and Top Performers are all hidden behind `||...||` spoiler bars.
  - [ ] Clicking **`Reveal Box Score & Graphs`** (`nba_reveal:401910114`) while Terminal 1 (`npm start`) is running replies **ephemerally** (*"Only you can see this"*) with the Box Score embed and all 3 PNG charts—nothing leaks into the shared channel.
  - [ ] During live games, the bot edits the single Living Card in place at `End of Q1`, `Halftime`, `End of Q3`, `End of OT`, and `Final` using persisted `discord_message_id` in `dispatched_events`.

---

## Feature 11 — Adaptive 25s Q4 / OT Fast-Closing Polling

* **Modules:** [`src/core/scheduler.ts`](../src/core/scheduler.ts), [`src/discord/commands/status.ts`](../src/discord/commands/status.ts)
* **Automated Test:** `npx vitest run tests/fastClosingPoll.test.ts`
* **Checklist in Discord:**
  - [ ] Run `/bot-status` in Server A and confirm the **`Polling Mode`** field shows `Normal (2.5m)` when no tracked NBA match is in Q4/OT or `FINAL_PENDING`.
  - [ ] During Q4/OT (`period >= 4`) of a tracked NBA game, `/bot-status` shows `Fast-Closing (25s)` and `AdaptiveScheduler` schedules the next active poll at `25s` instead of `2.5m`.

---

## Feature 12 — Scheduled News, Trades & L2M Digest (`#news`, `#health` & Sport Branding)

* **Modules:** [`migrations/002_release2_nba.sql`](../migrations/002_release2_nba.sql), [`src/discord/onboarding.ts`](../src/discord/onboarding.ts), [`src/core/leagueBranding.ts`](../src/core/leagueBranding.ts), [`src/providers/nba/newsProvider.ts`](../src/providers/nba/newsProvider.ts), [`src/core/nbaNewsDigest.ts`](../src/core/nbaNewsDigest.ts), [`src/core/healthWatchdog.ts`](../src/core/healthWatchdog.ts), [`src/discord/commands/channel.ts`](../src/discord/commands/channel.ts)
* **Automated Test:** `npx vitest run tests/nbaNewsDigest.test.ts tests/onboarding.test.ts tests/healthWatchdog.test.ts tests/spoilerFormatter.test.ts`
* **Setup + Live Preview:**
  1. In Server A, verify the **`Sport Reporter`** category was auto-created (or linked) on startup/join with `#general`, `#news`, and `#health` placed inside it (leaving any pre-existing top-level server `#general` untouched), and check `/channel show`. *(Optionally run `/channel set`, `/channel news`, or `/channel health` to move any channel anytime.)*
  2. Confirm that the welcome message inside `#health` is marked as silent (`@silent`, zero push/ping notification).
  3. Confirm that NBA (`🏀`, `#E85D04`), EPL (`⚽`, `#7C3AED`), and LoL Esports (`🎮`, `#0EA5E9`) posts in `#general` and `#news` each display distinct sport headers, emoji prefixes, and sidebar colors.
  4. Ensure Lakers (`Los Angeles Lakers`) are followed (`/team add`).
  5. Inspect JSON and post live preview:
     ```powershell
     npm run preview:nba-news dry-run
     npm run preview:nba-news
     ```
* **Checklist in Discord:**
  - [ ] Embed arrives in `#news` (or your custom `/channel news` target, falling back to `#general`/default only if no news channel is set).
  - [ ] Includes ESPN NBA transactions for Lakers & Pelicans, team news headlines wrapped behind `||...||` when a match occurred within 24h (e.g., `||Austin Reaves scores 31, Lakers hold off Pelicans 111-103...||`), and Google News L2M RSS headlines.
  - [ ] Re-running `/config export` includes `"newsChannelId"` cleanly in the backup JSON.
  - [ ] Scheduled jobs run automatically at **09:00 HKT (`01:00 UTC`)** and **21:00 HKT (`13:00 UTC`)** without posting duplicates thanks to `seen_news_items`.

---

## Feature 13 — Interactive `/nba` Commands

* **Modules:** [`src/discord/commands/nba.ts`](../src/discord/commands/nba.ts), [`src/providers/espn/nbaStandings.ts`](../src/providers/espn/nbaStandings.ts)
* **Automated Test:** `npx vitest run tests/nbaCommand.test.ts tests/smoke.test.ts`
* **Checklist in Discord (Server A):**
  - [ ] `/help` — Ephemeral command guide lists `/nba standings`, `/nba schedule`, `/nba last`, and `/channel news`.
  - [ ] `/nba standings` and `/nba standings conference:Western Conference` — Ephemeral sorted standings tables (`#`, `Team`, `W-L`, `WIN%`, `GB`, `STK`, `L10`).
  - [ ] `/nba schedule team:Lakers` — Team autocomplete resolves `Los Angeles Lakers` and replies ephemerally with spoiler-free upcoming fixtures.
  - [ ] `/nba last team:Lakers player:Austin Reaves` — Replies ephemerally with the Dec 15, 2026 `LAL 111 - 103 NOP` Box Score (`Shot chart filtered for: Austin Reaves` footer) and all 3 PNG charts (with the Shot Chart focused on Austin Reaves).
