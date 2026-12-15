# Sport Reporter

A private Discord bot for a small server (~10 friends) that tracks **NBA**, **English Premier League**, and **LoL Esports (LCK and year-round pro tournaments)**. Receive pre-game roster alerts and spoiler-hidden final results in one shared server without juggling multiple apps or spoiling matches.

Sport Reporter runs as a single outbound-only Node.js process with an embedded SQLite database on a mounted Railway volume (`$5/month` Hobby plan). All sports data comes from free public or unofficial JSON feeds with no paid data subscriptions.

## Current release

**Release 1** is verified on `main` and tagged for deployment.

| Item | Value |
|---|---|
| Version | `1.1.0` |
| Git tag | [`v1.1.0`](https://github.com/JustinBSG/Sport_Reporter/tree/v1.1.0) |
| Runtime | Node.js 22 LTS (TypeScript) |
| Target host | Railway Hobby ($5/month) |

See the [codebase reference](docs/codebase.md) and [deployment guide](docs/deployment.md) for architecture and setup details.

## Features

- **Multi-league coverage:** Tracks NBA (regular season, NBA Cup, Playoffs), English Premier League, and all year-round pro LoL tournaments for subscribed LCK teams (LCK, First Stand, MSI, Worlds via Riot API; EWC, KeSPA Cup, Red Bull via Leaguepedia Cargo).
- **Pre-game roster alerts:** Posts Confirmed Starting Lineups for EPL (~60–75 min early) and NBA (~15–30 min early with T-15m fallback), plus Expected Active Squads / tournament rosters for LoL.
- **Spoiler-safe final results:** Neutral card titles and colors (`#4F545C`), winner logos suppressed, all scores and winners wrapped strictly inside `||...||`, verified pre-send by `assertNoSpoilerLeak`, and confirmed across 2 consecutive `FINAL` polls.
- **10-friend self-service commands:** Manage unlimited teams via `/team add`, `/team remove` (with confirmation prompt when removing someone else's team), and `/team list` across 60 seeded teams with alias autocomplete, or run `/help` anytime to see every command and option.
- **Auto-onboarding & channel routing:** Links or creates `#sport-reporter` on server join and routes global, per-league, and `#bot-health` channels via `/channel set`, `/channel reset`, `/channel show`, and `/channel health`.
- **Feed watchdog & LoL failover:** Deduplicates overlapping official LoL matches with Riot priority, fails over automatically to Leaguepedia after 3 consecutive Riot errors, and alerts `#bot-health` (or `OWNER_DISCORD_ID` DM) via `HealthWatchdog` and `/bot-status`.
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
npm run preview:nba
```

Follow the [deployment and setup guide](docs/deployment.md) for full Discord Developer Portal permissions, `.env` variables, all preview scripts, and 24/7 **Railway Hobby** hosting instructions.

## Development

The project uses **TypeScript** (`strict`, `NodeNext`), **discord.js v14**, **better-sqlite3** (`WAL` mode), **pino**, **zod v4**, **vitest v5**, and **eslint**. Dependency versions are pinned in [`package-lock.json`](package-lock.json).

Run verification checks from the repository root:

```powershell
npm run typecheck
npm run lint
npm run build
npm test
```

Release `1.1.0` passed TypeScript strict compilation, ESLint, production `tsc` build, and all 57 automated tests across 19 test suites.

| Location | Purpose |
|---|---|
| [`src/config/`](src/config/) | Environment schema loading and defaults |
| [`src/core/`](src/core/) | Adaptive scheduler, match evaluator, spoiler guard, health watchdog, logger |
| [`src/db/`](src/db/) | SQLite migrations, repositories, online backups, config import/export |
| [`src/discord/`](src/discord/) | Discord Gateway client, `#sport-reporter` onboarding, and slash commands |
| [`src/domain/`](src/domain/) | Sport-agnostic canonical match, roster, result, and provider contracts |
| [`src/providers/`](src/providers/) | Retry HTTP client, ESPN NBA/EPL adapters, Riot + Leaguepedia hybrid LoL adapters |
| [`src/scripts/`](src/scripts/) | Live API Discord preview CLI (`npm run preview:*`) |
| [`migrations/`](migrations/) | Versioned SQLite DDL (`001_init.sql`) |
| [`tests/`](tests/) | Automated Vitest suites and recorded API fixtures |

## Documentation

| Document | Contents |
|---|---|
| [Deployment and setup guide](docs/deployment.md) | Discord bot setup, local testing, preview scripts, 24/7 Railway Hobby hosting, and rollback runbook |
| [Codebase reference](docs/codebase.md) | Architecture diagram, module inventory, slash commands, and SQLite schema |
| [Release 2 NBA design spec](docs/designs/release_2_nba.md) | Planned `v2.0.0` NBA living cards, box scores, shot charts/graphs, fast Q4 polling, news digest, and `/nba` commands |
| [Stage 1 design spec](docs/designs/sport_reporter.md) | Technical specification, adapter contracts, and architectural decisions |
| [Concepts brief](docs/concepts_brief.md) | Brainstorm analysis, hosting trade-offs, and Stage 2 roadmap |

Release 1 covers NBA, English Premier League, and LoL Esports. Stage 2 plans mid-game alerts, tighter end-of-match polling, sport-specific stats and spoiler-safe graphs, free RSS team news, and additional leagues.
