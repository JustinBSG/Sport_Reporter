# Sport Reporter

A private Discord bot for a small server (~10 friends) that tracks **NBA**, **English Premier League**, and **LoL Esports (LCK, LPL, LEC, LCS, and international pro tournaments)**. Receive pre-game roster alerts, live mid-game cards, scheduled news digests, and spoiler-hidden final results in one shared server without juggling multiple apps or spoiling matches.

Sport Reporter runs as a single outbound-only Node.js process with an embedded SQLite database on a mounted Railway volume (`$5/month` Hobby plan). All sports data comes from free public or unofficial JSON/RSS feeds with no paid data subscriptions.

## Current release

**Release 2.1 (`v2.1.0`)** promotes **LoL Esports Deep Dive** (`features/lol/*`, with Taiwan `zh_TW` champion translations), **Hourly Confirmed Trade & Signing Watch**, **Chunked Multi-Team Digests**, **Multi-Key News Deduplication**, and behavior-preserving release optimizations to `main`.

| Item | Value |
|---|---|
| Stable Release (`main`) | [`v2.1.0`](https://github.com/JustinBSG/Sport_Reporter/tree/v2.1.0) |
| Release Notes (`v2.1.0`) | [v2.1.0 Release Notes](docs/releases/v2.1.0.md) |
| Runtime | Node.js 22 LTS (TypeScript) |
| Target host | Railway Hobby ($5/month) |

See the [codebase reference](docs/codebase.md), [deployment guide](docs/deployment.md), [Release 2 NBA testing guide](docs/testing_release_2_nba.md), and [Release 3 LoL testing guide](docs/testing_release_3_lol.md) for architecture and setup details.

## Features

- **Multi-league coverage:** Tracks NBA (regular season, NBA Cup, Playoffs), English Premier League, and LoL Esports across **LCK, LPL, LEC, LCS/LTA, First Stand, MSI, and Worlds** (Riot API) plus third-party tournaments (EWC, KeSPA Cup, Red Bull via Leaguepedia Cargo).
- **Pre-game roster alerts:** Posts Confirmed Starting Lineups for EPL (~60–75 min early) and NBA (~15–30 min early with T-15m fallback), plus Expected Active Squads / tournament rosters for LoL.
- **Spoiler-safe Living Match Cards & distinct sport indicators:** Every match and news card displays a league-specific accent color, `author` sport/league header, and emoji prefix (`🏀 NBA • Basketball` orange `#E85D04`, `⚽ English Premier League • Football` purple `#7C3AED`, `🎮 LoL Esports • Esports` sky blue `#0EA5E9`) so every sport stands out clearly inside shared channels. Scores and winners stay strictly inside `||...||`, verified pre-send by `assertNoSpoilerLeak` and 2 consecutive `FINAL` polls. NBA quarter breaks and LoL BO3/BO5 maps edit a single Living Match Card in place (with uniform-length `||...||` padding) plus an interactive ephemeral **Reveal** button.
- **NBA & LoL broadcast-style PNG graphics + fast 25s polling:** Renders in-memory SVG-to-PNG charts via `@resvg/resvg-js` — NBA half-court shot charts, lead-change curves, and quarter splits, plus **LCK broadcast-style LoL Per-Game Data Graphics** (1 per map: team KDA/Gold/Objectives/Bans with English + Taiwan `zh_TW` champion names, player damage bars, and Riot LiveStats gold difference timeline) and a post-series **LoL `PLAYER OF THE MATCH` MVP Graphic** (generated strictly after the whole BO3/BO5 ends). Polling tightens automatically to 25 seconds during NBA Q4/OT and live LoL series.
- **Hourly confirmed trade watch & twice-daily chunked news digests:** Polls hourly for confirmed-facts-only deals (ESPN Shams Charania breaking trades + official ESPN NBA transactions, and single-call LoL `r/leagueoflegends/new.rss` with immediate silent `#health` alerting + 2h cooldown on `HTTP 429` + Google News fallback; posts nothing when 0 unseen items exist), while twice-daily digests (`09:00` & `21:00` HKT) deliver auto-chunked general team news (up to 5 per team with `(cont.)` continuation fields & pagination), unsplit L2M referee reports, 24h spoiler shielding, and multi-key + 7-day freshness / 30-day retention deduplication.
- **Interactive commands (`/team`, `/nba`, `/lol`, `/help`):** Follow unlimited teams across **88 seeded teams** (30 NBA, 20 EPL, 38 LoL) with alias autocomplete; inspect live NBA/LoL standings, spoiler-free schedules, and ephemeral last-game graphs via `/nba` and `/lol`; or run `/help` anytime.
- **Auto-onboarding & channel routing:** Links or creates the **`Sport Reporter`** category and places 3 shared channels inside it — `#general` (default match updates), `#news` (shared sports news digests), and silent `#health` (notifications suppressed via `MessageFlags.SuppressNotifications`) — without touching any pre-existing top-level `#general` server channel. Every startup/redeploy verifies all saved category and channel IDs against Discord, automatically recreating missing ones and pruning deleted overrides. Override routes anytime via `/channel set`, `/channel reset`, `/channel show`, `/channel health`, and `/channel news`.
- **Feed watchdog & LoL failover:** Deduplicates overlapping official LoL matches with Riot priority, fails over automatically to Leaguepedia after 3 consecutive Riot errors, and alerts `#health` silently (or `OWNER_DISCORD_ID` DM if missing) via `HealthWatchdog` and `/bot-status`.
- **Rolling backups & portable config:** Writes daily online SQLite `.backup()` snapshots with 7-day retention and supports instant JSON export/restore via `/config export` and `/config import`.

## Quick start

You need **Node.js >= 22.0.0**, npm, and a Discord bot token from the [Discord Developer Portal](https://discord.com/developers/applications).

From the repository root:

```powershell
npm ci
Copy-Item .env.example .env
npm run build
npm start
```

Test live API formatting and spoiler safety anytime before or alongside running the bot (append `dry-run` to print JSON without posting to Discord):

```powershell
npm run preview:worlds dry-run
npm run preview:lol-worlds dry-run
npm run preview:lol-living dry-run
npm run preview:lol-news dry-run
npm run preview:nba-lakers dry-run
npm run preview:nba-living dry-run
npm run preview:nba-news dry-run
npm run preview:nba-trades dry-run
```

Follow the [deployment and setup guide](docs/deployment.md) for full Discord Developer Portal permissions, `.env` variables, all preview scripts, and 24/7 **Railway Hobby** hosting instructions, and see the [Release 2 NBA testing guide](docs/testing_release_2_nba.md) for a step-by-step Feature 9–13 test checklist.

## Development

The project uses **TypeScript** (`strict`, `NodeNext`), **discord.js v14**, **better-sqlite3** (`WAL` mode), **@resvg/resvg-js** (in-memory SVG-to-PNG charts), **pino**, **zod v4**, **vitest v5**, and **eslint**. Dependency versions are pinned in [`package-lock.json`](package-lock.json).

Run verification checks from the repository root:

```powershell
npm run typecheck
npm run lint
npm run build
npm test
```

| Location | Purpose |
|---|---|
| [`src/config/`](src/config/) | Environment schema loading and defaults |
| [`src/core/`](src/core/) | Adaptive 2.5m/25s scheduler, match evaluator, NBA & LCK-style LoL Living Cards + PNG charts, NBA/LoL news digests, spoiler guard, health watchdog, logger |
| [`src/db/`](src/db/) | SQLite migrations (`001_init.sql`, `002_release2_nba.sql`), repositories, news dedup, online backups, config import/export |
| [`src/discord/`](src/discord/) | Discord Gateway client, `Sport Reporter` category + `#general`/`#news`/`#health` onboarding, slash commands (`/channel`, `/team`, `/nba`, `/lol`, `/bot-status`, `/config`, `/help`), and Reveal button handlers |
| [`src/domain/`](src/domain/) | Sport-agnostic canonical match, roster, result, and provider contracts |
| [`src/providers/`](src/providers/) | Retry HTTP client (`fetchJson`/`fetchText`), ESPN NBA/EPL/standings/summary/news, Google/Reddit LoL RSS, Data Dragon assets, Riot (`lck`/`lpl`/`lec`/`lcs`/international) + Leaguepedia hybrid LoL adapters |
| [`src/scripts/`](src/scripts/) | Live API Discord preview CLI (`npm run preview:*`) |
| [`migrations/`](migrations/) | Versioned SQLite DDL (`001_init.sql`, `002_release2_nba.sql`) |
| [`tests/`](tests/) | Automated Vitest suites and recorded API fixtures |

## Documentation

| Document | Contents |
|---|---|
| [v2.0.0 Release Notes](docs/releases/v2.0.0.md) | Release 2 changelog, before/after optimization metrics, and verification summary |
| [Deployment and setup guide](docs/deployment.md) | Discord bot setup, local testing, preview scripts, 24/7 Railway Hobby hosting, and rollback runbook |
| [Codebase reference](docs/codebase.md) | Architecture diagram, module inventory, slash commands, and SQLite schema |
| [Release 3 LoL testing guide](docs/testing_release_3_lol.md) | Step-by-step UAT runbook for Release 3 LoL features using 2026 Worlds Semifinals BLG vs T1 |
| [Release 3 LoL design spec](docs/designs/release_3_lol.md) | Release 3 LCK-style per-game & MVP charts, BO3/BO5 Living Card, 25s live poll, LoL RSS digest, `/lol`, and multi-region expansion |
| [Release 2 NBA testing guide](docs/testing_release_2_nba.md) | Step-by-step UAT runbook for Features 9–13 using Dec 15, 2026 LAL vs NOP |
| [Release 2 NBA design spec](docs/designs/release_2_nba.md) | Release 2 NBA living cards, box scores, shot charts/graphs, fast Q4 polling, news digest, and `/nba` commands |
| [Stage 1 design spec](docs/designs/sport_reporter.md) | Technical specification, adapter contracts, and architectural decisions |
| [Concepts brief](docs/concepts_brief.md) | Brainstorm analysis, hosting trade-offs, and Stage 2 roadmap |

Release 1 covers NBA, English Premier League, and LoL Esports. Release 2 (`v2.0.0`) added deep NBA analytics and category onboarding. Release 3 (`uat`) delivers LCK-style LoL per-game & post-series MVP charts, BO3/BO5 Living Match Cards, 25s live LoL polling, LoL RSS news digests, `/lol` commands, and LCK/LPL/LEC/LCS multi-region support.
