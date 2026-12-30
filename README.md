# Sport Reporter

A private Discord bot for a small server (~10 friends) that tracks **NBA**, **English Premier League** (plus UCL, FA Cup, and Carabao Cup fixtures for seeded EPL clubs), **LoL Esports**, **Valorant Esports**, and **CS2 Esports**. Receive pre-game roster alerts, spoiler-safe live match cards, broadcast-style PNG graphics, scheduled news digests, and hourly confirmed trade/transfer/roster watches in one shared server using free public/unofficial feeds.

Sport Reporter runs as a single static-style Rust binary (`sport-reporter`) with an embedded SQLite database on a mounted Railway volume (`$5/mo` Hobby plan).

## Architecture

The Rust workspace (`10` crates under [`crates/`](crates/)) is engineered for minimal idle RAM and Railway compute credits:

- **Isolated idle-exit render worker (`--render-worker`):** The binary checks for `--render-worker` before initializing Tokio, SQLite, Discord, or logging, running `resvg`/`fontdb` inside a bare single-threaded subprocess. The worker exits automatically after `20s` idle (`SVG_WORKER_IDLE_MS`) so chart-rendering RSS never enters the main process.
- **Zero-cache Twilight Gateway:** Uses `twilight-gateway` + `twilight-http` with `rustls` (no member/message cache overhead) and a bounded reveal cache (`8 MiB`, `10` entries, `60s` TTL, in-flight dedup).
- **Memory & runtime tuning:**
  - `tikv-jemallocator` global allocator on Linux with `MALLOC_CONF="dirty_decay_ms:1000,muzzy_decay_ms:1000,background_thread:false"`.
  - Explicit **2-thread Tokio runtime** for main bot execution.
  - **SQLite WAL** with `PRAGMA cache_size = -2000` (`2 MB` page cache cap), daily online backups (7-day retention), and versioned SQL migrations in [`migrations/`](migrations/).
  - **HTTP conditional GET caching:** `ETag` / `If-Modified-Since` with `304 Not Modified` short-circuiting (`30 min` cache TTL, zero body buffering on `304`).
  - **Shared image data-URI cache:** `20 min` sliding TTL (`IMAGE_CACHE_TTL_MS`) with negative caching and in-flight coalescing.
  - **Quiet idle polls:** Adaptive `2.5m` / `25s` scheduler suppresses redundant work and noisy logs when nothing changed.

## Workspace layout

| Crate | Purpose |
|---|---|
| [`crates/sr-core`](crates/sr-core/) | Env config, domain types, conditional HTTP client, `20 min` image cache, XML/RSS scanner, news dedup, embed chunker, league branding, tracing logger |
| [`crates/sr-db`](crates/sr-db/) | SQLite WAL init (`2 MB` cache cap), migrations runner, 176-team seed catalog, repositories, daily backups, JSON config export/import |
| [`crates/sr-render`](crates/sr-render/) | `resvg`/`fontdb` renderer, framed IPC protocol, idle-exit `--render-worker` pool |
| [`crates/sr-nba`](crates/sr-nba/) | ESPN NBA scoreboard, typed summary parser, standings, shot/lead/comparison SVGs, box score formatter, news digest & trade watch |
| [`crates/sr-epl`](crates/sr-epl/) | ESPN EPL + UCL/FA/Carabao Cup provider, typed summary parser, standings, dark-plum Overview/Stats SVGs, news digest & transfer watch |
| [`crates/sr-lol`](crates/sr-lol/) | Riot + Leaguepedia hybrid LoL provider, series summary, standings, LCK-style game/MVP SVGs, news digest & trade watch |
| [`crates/sr-valorant`](crates/sr-valorant/) | Riot + VLR hybrid Valorant provider, series summary, standings, map/MVP SVGs, news digest & roster watch |
| [`crates/sr-cs2`](crates/sr-cs2/) | Dust2 + Liquipedia hybrid CS2 provider, Valve VRS rosters, series summary, standings, map/MVP SVGs, news digest & roster watch |
| [`crates/sr-engine`](crates/sr-engine/) | Adaptive scheduler, match evaluator, spoiler guard (`assert_no_spoiler_leak`), Living Match Cards, health watchdog |
| [`crates/sr-bot`](crates/sr-bot/) | `sport-reporter` binary, Twilight Discord client, onboarding, slash commands (`/team`, `/channel`, `/news`, `/nba`, `/epl`, `/lol`, `/valorant`, `/cs2`, `/bot-status`, `/config`, `/help`), reveal handlers, `--preview`, `--bench` |

Non-code directories kept at repo root: [`migrations/`](migrations/) (SQLite schema), [`fixtures/`](fixtures/) (recorded API & golden parity test fixtures), and [`docs/`](docs/) (design specs, testing guides, and release notes).

## Commands

Requires a Rust toolchain (edition 2021) and CMake / C compiler for native build dependencies (`libsqlite3` is bundled via `rusqlite`).

```powershell
# Run full workspace tests
cargo test --workspace

# Build optimized stripped release binary
cargo build --release --locked --bin sport-reporter

# Start the bot (copy .env.example to .env first)
Copy-Item .env.example .env
.\target\release\sport-reporter.exe

# Preview live API formatting & spoiler safety (append --dry-run to print JSON without posting)
.\target\release\sport-reporter.exe --preview nba-graphs 401910114 --dry-run
.\target\release\sport-reporter.exe --preview epl-graphs 401878746 --dry-run
.\target\release\sport-reporter.exe --preview lol-graphs 115660540726095121 --dry-run
.\target\release\sport-reporter.exe --preview valorant --dry-run
.\target\release\sport-reporter.exe --preview cs2 --dry-run

# Run offline benchmark harness (8-chart worker burst, 20s idle exit, 100x parse)
.\target\release\sport-reporter.exe --bench fixtures
```

## Docker & Railway deployment

[`railway.json`](railway.json) builds from [`Dockerfile`](Dockerfile) (`builder: "DOCKERFILE"`, `dockerfilePath: "Dockerfile"`) with `ON_FAILURE` restarts (up to 10 retries).

- **Multi-stage Docker build:** Compiles `sport-reporter` with `rust:1-slim-bookworm` (`cmake`, `build-essential`, `pkg-config`) and copies only the release binary and `migrations/` into `debian:bookworm-slim` with `ca-certificates` and `fonts-dejavu-core`.
- **Required runtime env in container:** `NODE_ENV=production` is set in [`Dockerfile`](Dockerfile) because `sr-core` defaults `DATA_DIR` to `/data` when `NODE_ENV=production` (and `RAILWAY_VOLUME_MOUNT_PATH` / `DATA_DIR` are unset).
- **Persistent volume:** Mount a `1 GB` Railway volume at `/data` (Railway injects `RAILWAY_VOLUME_MOUNT_PATH`, which automatically takes precedence) so SQLite data and daily backups survive redeploys.
- **Required secrets:** Configure `DISCORD_BOT_TOKEN`, `DISCORD_CLIENT_ID`, `DISCORD_GUILD_ID`, and optional `OWNER_DISCORD_ID`, `LOL_ESPORTS_API_KEY`, `LEAGUEPEDIA_BOT_USER`, `LEAGUEPEDIA_BOT_PASS`, `LOG_LEVEL`, and `SVG_WORKER_IDLE_MS` (see [`.env.example`](.env.example) and [deployment guide](docs/deployment.md)).

## Benchmarks & Railway cost estimate

Measured against the compiled Tier 1 Node.js (`v22.23.2`, `win32-x64`) build using the same offline fixture corpus and `20s` worker idle timeout (`sport-reporter.exe --bench fixtures`, stripped `x86_64-pc-windows-gnu` release binary):

| Metric | Tier 1 Node.js | Rust Release (`v3.0.0`) | Change |
|---|---:|---:|---|
| Startup init | `398.31 ms` | `0.01 ms` | Near-instant |
| Idle RSS | `84.98 MiB` | `7.30 MiB` | **11.6× lower** |
| 8-chart burst cold render | `80.25 ms` | `15.27 ms` | **5.3× faster** |
| 8-chart burst warm mean | `72.45 ms` | `6.77 ms` | **10.7× faster** |
| 8-chart burst sequential total | `587.38 ms` | `62.69 ms` | **9.4× faster** |
| 8-chart burst concurrent batch | N/A | `27.28 ms` | Parallel batch IPC |
| Combined burst peak RSS (main + worker) | `160.52 MiB` | `39.16 MiB` | **4.1× lower** |
| Post-20s idle exit main RSS | `71.48 MiB` | `22.72 MiB` | **3.1× lower** |
| 100× parse — RSS/XML (`2,000` items) | `9.14 ms` | `0.50 ms` | **18.3× faster** |
| 100× parse — NBA typed parse + summarize | `255.69 ms` | `17.84 ms` | **14.3× faster** |
| 100× parse — EPL typed parse + summarize | `246.35 ms` | `21.15 ms` | **11.6× faster** |
| Release binary size (stripped) | N/A | `22.29 MiB` | Windows GNU (`fat` LTO) |

### Projected Railway Hobby monthly credits

| Runtime | Estimated usage / month | Notes |
|---|---:|---|
| v2.6.1 Node.js baseline | `~$1.79–$3.63/mo` | Unisolated in-process resvg, no HTTP `304` or idle worker exit |
| Tier 1 Node.js | `~$0.73–$1.29/mo` | Idle-exit worker, `jemalloc`, `20 min` image TTL, HTTP `304` |
| **Rust (`sport-reporter`)** | **`~$0.24–$0.48/mo`** | Includes `$0.16/mo` `1 GB` volume + `~$0.01–$0.02/mo` egress floor |

> Railway Hobby carries a `$5/mo` minimum bill that includes `$5` of monthly usage credits, so Sport Reporter leaves substantial headroom inside the base plan.

## Documentation

Historical release notes (`v1.1.0`–`v3.0.0`), design specs, and testing checklists live under [`docs/`](docs/):

- [Deployment and setup guide](docs/deployment.md)
- [Codebase reference](docs/codebase.md)
- [NBA testing guide](docs/testing_release_2_nba.md) · [LoL testing guide](docs/testing_release_3_lol.md) · [EPL testing guide](docs/testing_release_4_epl.md) · [Valorant testing guide](docs/testing_release_5_valorant.md) · [CS2 testing guide](docs/testing_release_6_cs2.md)
- [Design specs](docs/designs/) · [Release notes](docs/releases/)
