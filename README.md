# Sport Reporter

A private Discord bot for a small server (~10 friends) that tracks **NBA**, **English Premier League**, **LoL Esports (LCK, LPL, LEC, LCS, and international pro tournaments)**, **Valorant Esports (VCT Americas, EMEA, Pacific, CN, Masters, and Champions)**, and **CS2 Esports (Majors, IEM, ESL Pro League, BLAST, PGL, EWC, StarLadder, and FISSURE)**. Receive pre-game roster alerts, live mid-game cards, scheduled news digests, and spoiler-hidden final results in one shared server without juggling multiple apps or spoiling matches.

Sport Reporter runs as a single outbound-only Node.js process with an embedded SQLite database on a mounted Railway volume (`$5/month` Hobby plan). All sports data comes from free public or unofficial JSON/RSS feeds with no paid data subscriptions.

## Current release

**Release 2.6.1 (`v2.6.1`)** is a backwards-compatible patch release broadening the NBA hourly ESPN trade and signing watch from Shams-only articles to all confirmed ESPN `HeadlineNews` reports across every reporter byline (catching beat-writer stories such as Anthony Slater's Anthony Davis trade and DeMar DeRozan release reports), narrowing the `franchises?` rumor filter, expanding confirmed-move verbs, switching the embed header dynamically between `Shams Charania (ESPN)` and `Breaking News (ESPN)`, and optimizing ESPN news parsing and NBA digest helpers.

| Item | Value |
|---|---|
| Stable Release (`main`) | [`v2.6.1`](https://github.com/JustinBSG/Sport_Reporter/tree/v2.6.1) |
| Release Notes (`v2.6.1`) | [v2.6.1 Release Notes](docs/releases/v2.6.1.md) |
| Runtime | Node.js 22 LTS (TypeScript) |
| Target host | Railway Hobby ($5/month) |

See the [codebase reference](docs/codebase.md), [deployment guide](docs/deployment.md), [Release 2 NBA testing guide](docs/testing_release_2_nba.md), [Release 3 LoL testing guide](docs/testing_release_3_lol.md), [Release 4 EPL testing guide](docs/testing_release_4_epl.md), [Release 5 Valorant testing guide](docs/testing_release_5_valorant.md), and [Release 6 CS2 testing guide](docs/testing_release_6_cs2.md) for architecture and setup details.

## Features

- **Multi-league coverage:** Tracks NBA (regular season, NBA Cup, Playoffs), English Premier League (**plus UCL, FA Cup, and Carabao Cup** fixtures for seeded EPL clubs), LoL Esports across **LCK, LPL, LEC, LCS/LTA, First Stand, MSI, and Worlds** (Riot API) plus third-party tournaments (EWC, KeSPA Cup, Red Bull via Leaguepedia Cargo), **Valorant Esports (VCT Americas, EMEA, Pacific, CN, Masters, Champions + 3rd-party events via Riot + VLR.gg)**, and **CS2 Esports (Majors, IEM, ESL Pro League, BLAST, PGL, EWC, StarLadder, and FISSURE via Dust2.us/HLTV mirror + Liquipedia + Valve VRS)**.
- **Pre-game roster alerts:** Posts Confirmed Starting Lineups for EPL (~60–75 min early) and NBA (~15–30 min early with T-15m fallback), plus Expected Active Squads / tournament rosters for LoL, Valorant, and CS2 (with Valve VRS 5-player fallback).
- **Spoiler-safe Living Match Cards & distinct sport indicators:** Every match and news card displays a league-specific accent color, `author` sport/league header, and emoji prefix (`🏀 NBA • Basketball` orange `#E85D04`, `⚽ English Premier League • Football` purple `#7C3AED`, `🎮 LoL Esports • Esports` sky blue `#0EA5E9`, `🎯 Valorant Esports • Esports` crimson `#FF4655`, `💥 CS2 Esports • Esports` gold `#DE9B35`) so every sport stands out clearly inside shared channels. Scores and winners stay strictly inside `||...||`, verified pre-send by `assertNoSpoilerLeak` and 2 consecutive `FINAL` polls. NBA quarter breaks, EPL Halftime/Full-Time, and LoL/Valorant/CS2 BO3/BO5 maps edit a single Living Match Card in place (with uniform-length `||...||` padding) plus an interactive ephemeral **Reveal** button backed by a shared 60s / 8 MiB / 10-entry cache.
- **NBA, EPL, LoL, Valorant & CS2 broadcast-style PNG graphics + fast 25s polling:** Renders in-memory SVG-to-PNG charts via `@resvg/resvg-js` — NBA half-court shot charts, lead-change curves, and quarter splits; **Premier League dark-plum Overview & Match Stats PNGs** (proportional possession bar, 46-bin momentum curve, automatic red-vs-red contrast); **LCK broadcast-style LoL Per-Game Data Graphics** + post-series MVP card; **Valorant Per-Map Data Graphics** + post-series MVP card; plus **CS2 Per-Map Data Graphics** (CT/T half splits, round-by-round timeline, 5v5 Rating 3.0/ADR/K-D/+/-/KAST%) and a post-series-only **`PLAYER OF THE MATCH` MVP Graphic**. Polling tightens automatically to 25 seconds during NBA Q4/OT, EPL `75'+`/extra time, and live LoL/Valorant/CS2 series.
- **Hourly confirmed trade/transfer/roster watch & twice-daily chunked news digests:** Polls hourly for league-wide confirmed-facts-only deals for every league with at least one tracked team — keeping untracked leagues silent (ESPN NBA `HeadlineNews` breaking trades/signings across all reporters + official ESPN NBA transactions, ESPN EPL confirmed transfers + league-wide & per-club Google News RSS, LoL/Valorant league-wide & per-team Google News RSS, and CS2 full HLTV RSS + league-wide & per-team Google News RSS — with `HealthWatchdog` failure reporting on `#health` and `/bot-status`; posts nothing when 0 unseen items exist), while twice-daily digests (`09:00` & `21:00` HKT) deliver auto-chunked per-team news (up to 5 per team with `(cont.)` continuation fields & pagination), unsplit L2M referee reports, 24h spoiler shielding, multi-key dedup with 30-day retention, and strict per-stream `(last_reported_at, now]` report windows (`12h` digests, `2h` hourly watches, `24h` day-rounded NBA transactions) that skip empty reports.
- **Interactive commands (`/team`, `/news`, `/nba`, `/epl`, `/lol`, `/valorant`, `/cs2`, `/help`):** Follow unlimited teams across **176 seeded teams** (30 NBA, 20 EPL, 38 LoL, 48 Valorant VCT, 40 CS2) with alias autocomplete; manually trigger confirmed trade/signing watches or team news digests per league (or all 5) via `/news trades [league]` and `/news digest [league]`; inspect live standings, spoiler-free schedules, and ephemeral last-game/series graphs via `/nba`, `/epl`, `/lol`, `/valorant`, and `/cs2`; or run `/help` anytime.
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
npm run preview:epl-arsenal dry-run
npm run preview:epl-living dry-run
npm run preview:epl-news dry-run
npm run preview:epl-transfers dry-run
npm run preview:valorant dry-run
npm run preview:valorant-sample dry-run
npm run preview:valorant-living dry-run
npm run preview:valorant-news dry-run
npm run preview:valorant-roster dry-run
npm run preview:cs2 dry-run
npm run preview:cs2-sample dry-run
npm run preview:cs2-living dry-run
npm run preview:cs2-news dry-run
npm run preview:cs2-roster dry-run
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
| [`src/core/`](src/core/) | Adaptive 2.5m/25s scheduler, match evaluator, NBA / EPL / LCK-style LoL Living Cards + PNG charts, NBA/EPL/LoL news digests, spoiler guard, health watchdog, logger |
| [`src/db/`](src/db/) | SQLite migration runner, repositories, news dedup, online backups, config import/export |
| [`src/discord/`](src/discord/) | Discord Gateway client, `Sport Reporter` category + `#general`/`#news`/`#health` onboarding, slash commands (`/channel`, `/team`, `/nba`, `/epl`, `/lol`, `/bot-status`, `/config`, `/help`), and Reveal button handlers |
| [`src/domain/`](src/domain/) | Sport-agnostic canonical match, roster, result, and provider contracts |
| [`src/providers/`](src/providers/) | Retry HTTP client (`fetchJson`/`fetchText`), shared RSS/Atom XML parser, ESPN NBA/EPL/cups/standings/summary/news, Google News EPL & LoL RSS, Data Dragon assets, Riot (`lck`/`lpl`/`lec`/`lcs`/international) + Leaguepedia hybrid LoL adapters |
| [`src/scripts/`](src/scripts/) | Live API Discord preview CLI (`npm run preview:*`) |
| [`migrations/`](migrations/) | Versioned SQLite schema and polling indexes |
| [`tests/`](tests/) | Automated Vitest suites and recorded API fixtures |

## Documentation

| Document | Contents |
|---|---|
| [v2.6.1 Release Notes](docs/releases/v2.6.1.md) | Release 2.6.1 changelog (NBA ESPN `HeadlineNews` trade watch fix across all bylines, rumor/move regex fixes, ESPN news parser & NBA digest optimizations) |
| [v2.6.0 Release Notes](docs/releases/v2.6.0.md) | Release 2.6 changelog (`/news` manual trigger command, scheduler news serialization, single-pass embed builder optimizations) |
| [v2.5.0 Release Notes](docs/releases/v2.5.0.md) | Release 2.5 changelog (expanded `info`-level operation result logging for Railway, logging/slot-check/filter optimizations) |
| [v2.4.1 Release Notes](docs/releases/v2.4.1.md) | Release 2.4.1 changelog (Railway volume persistence fix, SQLite `RETURNING` & alias cache optimizations) |
| [v2.4.0 Release Notes](docs/releases/v2.4.0.md) | Release 2.4 changelog (league-wide confirmed trade/roster watch gated by tracked league, news/XML/dedup/pagination optimizations) |
| [v2.3.1 Release Notes](docs/releases/v2.3.1.md) | Release 2.3.1 changelog (`sp-*` default onboarding channel names, onboarding/permission-check optimizations) |
| [v2.3.0 Release Notes](docs/releases/v2.3.0.md) | Release 2.3 changelog (Valorant & CS2 esports deep dives, news time-window filtering) and verification summary |
| [v2.2.0 Release Notes](docs/releases/v2.2.0.md) | Release 2.2 changelog (EPL deep dive, cup tracking, polling/memory refactor), optimization metrics, and verification summary |
| [v2.1.0 Release Notes](docs/releases/v2.1.0.md) | Release 2.1 changelog (LoL Esports deep dive, hourly trade watch, news dedup) and optimization metrics |
| [v2.0.0 Release Notes](docs/releases/v2.0.0.md) | Release 2 changelog, before/after optimization metrics, and verification summary |
| [Deployment and setup guide](docs/deployment.md) | Discord bot setup, local testing, preview scripts, 24/7 Railway Hobby hosting, and rollback runbook |
| [Codebase reference](docs/codebase.md) | Architecture diagram, module inventory, slash commands, and SQLite schema |
| [Release 6 CS2 testing guide](docs/testing_release_6_cs2.md) | Step-by-step UAT runbook for all 6 CS2 Esports features |
| [Release 6 CS2 design spec](docs/designs/release_6_cs2.md) | Release 6 Dust2 + Liquipedia hybrid provider, per-map/MVP PNG charts, Living Card, 25s live poll, HLTV/Google News watch, `/cs2`, and 40-team catalog |
| [Release 5 Valorant testing guide](docs/testing_release_5_valorant.md) | Step-by-step UAT runbook for all 6 Valorant VCT features |
| [Release 5 Valorant design spec](docs/designs/release_5_valorant.md) | Release 5 Riot + VLR hybrid provider, per-map/MVP PNG charts, Living Card, 25s live poll, news/roster watch, `/valorant`, and 48-team VCT catalog |
| [Release 4 EPL testing guide](docs/testing_release_4_epl.md) | Step-by-step UAT runbook for Release 4 EPL features using Arsenal vs Bournemouth |
| [Release 4 EPL design spec](docs/designs/release_4_epl.md) | Release 4 Premier League PNG charts, HT/FT Living Card, 25s fast-closing poll, EPL news/transfer watch, `/epl`, and cup tracking |
| [Release 3 LoL testing guide](docs/testing_release_3_lol.md) | Step-by-step UAT runbook for Release 3 LoL features using 2026 Worlds Semifinals BLG vs T1 |
| [Release 3 LoL design spec](docs/designs/release_3_lol.md) | Release 3 LCK-style per-game & MVP charts, BO3/BO5 Living Card, 25s live poll, LoL RSS digest, `/lol`, and multi-region expansion |
| [Release 2 NBA testing guide](docs/testing_release_2_nba.md) | Step-by-step UAT runbook for Features 9–13 using Dec 15, 2026 LAL vs NOP |
| [Release 2 NBA design spec](docs/designs/release_2_nba.md) | Release 2 NBA living cards, box scores, shot charts/graphs, fast Q4 polling, news digest, and `/nba` commands |
| [Stage 1 design spec](docs/designs/sport_reporter.md) | Technical specification, adapter contracts, and architectural decisions |
| [Concepts brief](docs/concepts_brief.md) | Brainstorm analysis, hosting trade-offs, and Stage 2 roadmap |

Release 1 covers NBA, English Premier League, and LoL Esports. Release 2 (`v2.0.0`) added deep NBA analytics and category onboarding. Release 2.1 (`v2.1.0`) added LCK-style LoL charts, BO3/BO5 Living Match Cards, hourly trade watch, multi-key news dedup, and multi-region support. Release 2.2 (`v2.2.0`) delivers Premier League dark-plum Overview & Stats PNGs, EPL HT/FT Living Match Cards, 25s fast-closing polling, UCL/FA Cup/Carabao Cup club tracking, `/epl` commands, chunked EPL news & hourly transfer watch, and SQLite/polling optimizations. Release 2.3 (`v2.3.0`) adds Valorant VCT and CS2 multi-circuit esports coverage (broadcast-style PNG charts, Living Match Cards, 25s live polling, `/valorant` & `/cs2` commands, and RSS news/roster watch) plus strict per-stream news report time-window filtering. Release 2.3.1 (`v2.3.1`) updates default onboarding channel names to `sp-general`, `sp-news`, and `sp-health` and trims minor onboarding/permission-check allocations. Release 2.4 (`v2.4.0`) expands hourly confirmed trade, signing, transfer, and roster watches across all 5 leagues whenever at least one team in that league is tracked (keeping untracked leagues silent) and streamlines news parsing, deduplication, sorting, and embed pagination. Release 2.4.1 (`v2.4.1`) fixes Railway persistent volume `DATA_DIR` resolution so tracked teams survive redeploys, adds startup storage diagnostics and shutdown WAL checkpointing, and optimizes SQLite repository round trips and alias caching. Release 2.5 (`v2.5.0`) expands `info`-level operation result logging across all news/watch streams, scheduler tasks, and Discord interactions for full Railway visibility and optimizes news logging, digest slot checks, and filtering. Release 2.6 (`v2.6.0`) adds `/news trades [league]` and `/news digest [league]` to trigger manual confirmed trade/signing and team news checks safely alongside scheduled runs, plus single-pass embed builder optimizations.
