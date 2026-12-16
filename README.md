# Sport Reporter

A private Discord bot for a small server (~10 friends) that tracks **NBA**, **English Premier League**, and **LoL Esports (LCK and year-round pro tournaments)**. Receive pre-game roster alerts and spoiler-hidden final results in one shared server without juggling multiple apps or spoiling matches.

Sport Reporter runs as a single outbound-only Node.js process with an embedded SQLite database on a mounted Railway volume (`$5/month` Hobby plan). All sports data comes from free public or unofficial JSON feeds with no paid data subscriptions.

## Current release

**Release 2 (`v2.0.0`)** is live on `main`, bringing the full **NBA Deep Dive**, **`Sport Reporter` category onboarding** (`#general`, `#news`, silent `#health`), **startup channel self-healing**, and **distinct sport/league visual branding**.

| Item | Value |
|---|---|
| Stable Release (`main`) | [`v2.0.0`](https://github.com/JustinBSG/Sport_Reporter/tree/v2.0.0) |
| Release Notes | [v2.0.0 Release Notes](docs/releases/v2.0.0.md) |
| Runtime | Node.js 22 LTS (TypeScript) |
| Target host | Railway Hobby ($5/month) |

See the [codebase reference](docs/codebase.md), [deployment guide](docs/deployment.md), and [Release 2 NBA testing guide](docs/testing_release_2_nba.md) for architecture and setup details.

## Features

- **Multi-league coverage:** Tracks NBA (regular season, NBA Cup, Playoffs), English Premier League, and all year-round pro LoL tournaments for subscribed LCK teams (LCK, First Stand, MSI, Worlds via Riot API; EWC, KeSPA Cup, Red Bull via Leaguepedia Cargo).
- **Pre-game roster alerts:** Posts Confirmed Starting Lineups for EPL (~60–75 min early) and NBA (~15–30 min early with T-15m fallback), plus Expected Active Squads / tournament rosters for LoL.
- **Spoiler-safe final results & distinct sport indicators:** Every match and news card displays a league-specific accent color, `author` sport/league header, and emoji prefix (`🏀 NBA • Basketball` orange `#E85D04`, `⚽ English Premier League • Football` purple `#7C3AED`, `🎮 LoL Esports • Esports` sky blue `#0EA5E9`) so every sport stands out clearly inside shared channels. All scores and winners remain wrapped strictly inside `||...||`, verified pre-send by `assertNoSpoilerLeak`, and confirmed across 2 consecutive `FINAL` polls. For NBA, quarter breaks (`Q1`, `Halftime`, `Q3`, `OT`, `Final`) edit a single Living Match Card in place with an interactive **Reveal Box Score & Graphs** button replying privately (*ephemeral*).
- **NBA box-score visual charts & fast Q4 polling:** Renders side-by-side team half-court shot charts (Made/Missed + 5-zone FG% + optional player filter), lead-change timeline curves, and quarter/shooting comparison bar charts in memory via `@resvg/resvg-js`, while tightening polling automatically to 25 seconds during Q4/OT.
- **Scheduled news & referee digest:** Posts twice-daily digests (`09:00` & `21:00` HKT) into `#news` (auto-created inside `Sport Reporter` on join or configurable via `/channel news`) tagged clearly by sport and league (`🏀 NBA NEWS • Basketball`), covering NBA transactions, team news (with a 24h post-match `||spoiler||` shield), and L2M/referee RSS reports.
- **Interactive commands (`/team`, `/nba`, `/help`):** Manage unlimited teams via `/team add`, `/team remove`, and `/team list` across 60 seeded teams with alias autocomplete; inspect live NBA conference standings, schedules, and ephemeral last-game graphs via `/nba standings`, `/nba schedule`, and `/nba last`; or run `/help` anytime.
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
npm run preview:nba-lakers dry-run
npm run preview:nba-living dry-run
npm run preview:nba-news dry-run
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
| [`src/core/`](src/core/) | Adaptive 2.5m/25s Q4 scheduler, match evaluator, NBA living card & PNG charts, news digest, spoiler guard, health watchdog, logger |
| [`src/db/`](src/db/) | SQLite migrations (`001_init.sql`, `002_release2_nba.sql`), repositories, news dedup, online backups, config import/export |
| [`src/discord/`](src/discord/) | Discord Gateway client, `Sport Reporter` category + `#general`/`#news`/`#health` onboarding, slash commands (`/channel`, `/team`, `/nba`, `/bot-status`, `/config`, `/help`), and Reveal button handler |
| [`src/domain/`](src/domain/) | Sport-agnostic canonical match, roster, result, and provider contracts |
| [`src/providers/`](src/providers/) | Retry HTTP client (`fetchJson`/`fetchText`), ESPN NBA/EPL/standings/summary adapters, NBA news/transactions/L2M RSS, Riot + Leaguepedia hybrid LoL adapters |
| [`src/scripts/`](src/scripts/) | Live API Discord preview CLI (`npm run preview:*`) |
| [`migrations/`](migrations/) | Versioned SQLite DDL (`001_init.sql`, `002_release2_nba.sql`) |
| [`tests/`](tests/) | Automated Vitest suites and recorded API fixtures |

## Documentation

| Document | Contents |
|---|---|
| [v2.0.0 Release Notes](docs/releases/v2.0.0.md) | Release 2 changelog, before/after optimization metrics, and verification summary |
| [Deployment and setup guide](docs/deployment.md) | Discord bot setup, local testing, preview scripts, 24/7 Railway Hobby hosting, and rollback runbook |
| [Codebase reference](docs/codebase.md) | Architecture diagram, module inventory, slash commands, and SQLite schema |
| [Release 2 NBA testing guide](docs/testing_release_2_nba.md) | Step-by-step UAT runbook for Features 9–13 using Dec 15, 2026 LAL vs NOP |
| [Release 2 NBA design spec](docs/designs/release_2_nba.md) | Release 2 NBA living cards, box scores, shot charts/graphs, fast Q4 polling, news digest, and `/nba` commands |
| [Stage 1 design spec](docs/designs/sport_reporter.md) | Technical specification, adapter contracts, and architectural decisions |
| [Concepts brief](docs/concepts_brief.md) | Brainstorm analysis, hosting trade-offs, and Stage 2 roadmap |

Release 1 covers NBA, English Premier League, and LoL Esports. Release 2 (`v2.0.0`) delivers deep NBA analytics, live quarter-break Living Match Cards, fast 25s Q4/OT polling, twice-daily spoiler-shielded news digests, `/nba` commands, `Sport Reporter` category onboarding, and sport-distinct visual indicators.
