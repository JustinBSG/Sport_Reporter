# Sport Reporter — Codebase Reference (`v2.3.1`)

* **Author:** Justin_Lau
* **Runtime:** TypeScript (ESM, Node `>=22.0.0`)
* **Release:** `v2.3.1` (`main` / `uat`)

This document summarizes the implemented codebase structure, module responsibilities, Discord commands, database schema, provider architecture, and verification commands.

---

## Architecture Overview

```mermaid
flowchart LR
    ESPN["ESPN Public JSON (NBA / EPL / Standings / News / Summary)"] --> Providers["League Providers & Feeds (espn-nba, espn-epl, lol-hybrid, nba-news)"]
    Riot["Riot LoL Esports API (LCK, First Stand, MSI, Worlds)"] --> Providers
    LP["Leaguepedia Cargo API (3rd-Party LoL & Fallback)"] --> Providers
    RSS["Google News RSS (NBA L2M / Referee Reports)"] --> Providers
    Providers --> Scheduler["AdaptiveScheduler (6h Sync / 2.5m or 25s Q4 Poll / 09:00 & 21:00 HKT Digest / 24h Backup)"]
    Scheduler --> Evaluator["MatchEvaluator (T-75m..T+6h Windows, Living Card & 2-Poll Final Check)"]
    Scheduler --> NewsDigest["NBA News Digest & 24h Spoiler Shield"]
    Scheduler --> Watchdog["HealthWatchdog (3-Failure / Burst Alerts)"]
    Evaluator --> Formatter["SpoilerSafeFormatter, Leak Guard & NBA Charts (@resvg/resvg-js)"]
    Evaluator --> SQLite[("SQLite WAL DB + Daily Backups")]
    NewsDigest --> SQLite
    Watchdog --> SQLite
    Watchdog --> Discord["Discord Bot (Gateway, Guild Slash Commands, Reveal Button & /nba)"]
    Formatter --> Discord
    NewsDigest --> Discord
    Discord --> SQLite
```

* **Single-process & outbound-only:** One Node 22 process (`dist/index.js`) connects outbound to Discord's Gateway and polls public HTTP sports/esports feeds. No public HTTP server, open ports, or external database server are required.
* **Persistence:** Embedded SQLite (`better-sqlite3`, `WAL` mode, foreign keys enabled) stored at `$DATA_DIR/sport_reporter.db` (defaults to `/data/sport_reporter.db` when `NODE_ENV=production`, or `./data/sport_reporter.db` locally) with daily rolling `.backup()` snapshots and pre-migration backups in `$DATA_DIR/backups/`.

---

## Repository Layout

| Path | Purpose |
| :--- | :--- |
| `src/` | Application TypeScript source (`strict: true`, `noUncheckedIndexedAccess: true`, `NodeNext`) |
| `migrations/` | Versioned SQLite schema and polling indexes |
| `tests/` | Offline Vitest test suites (`*.test.ts`) and recorded JSON fixtures (`tests/fixtures/`) |
| `docs/` | Deployment guide ([deployment.md](deployment.md)), codebase reference ([codebase.md](codebase.md)), Release 2–6 testing guides ([testing_release_2_nba.md](testing_release_2_nba.md), [testing_release_3_lol.md](testing_release_3_lol.md), [testing_release_4_epl.md](testing_release_4_epl.md), [testing_release_5_valorant.md](testing_release_5_valorant.md), [testing_release_6_cs2.md](testing_release_6_cs2.md)), design specs ([sport_reporter.md](designs/sport_reporter.md), [release_2_nba.md](designs/release_2_nba.md), [release_3_lol.md](designs/release_3_lol.md), [release_4_epl.md](designs/release_4_epl.md), [release_5_valorant.md](designs/release_5_valorant.md), [release_6_cs2.md](designs/release_6_cs2.md)), release notes ([releases/](releases/)), and brainstorm brief ([concepts_brief.md](concepts_brief.md)) |
| `Dockerfile` | Multi-stage `node:22-slim` image compiling native `better-sqlite3`, pruning dev dependencies, and installing `fonts-dejavu-core` for `@resvg/resvg-js` PNG text rendering |
| `railway.json` | Railway deployment config (`DOCKERFILE` builder, `ON_FAILURE` restart policy up to 10 retries) |

---

## Module Guide (`src/`)

### Entrypoint, Config & Domain
| File | Responsibilities |
| :--- | :--- |
| [`src/index.ts`](../src/index.ts) | Entrypoint `main()`: loads env config, initializes logger and SQLite migrations, seeds default team catalog, wires `HealthWatchdog`, `MatchEvaluator` (`nbaSummaryFetcher`), `NewsRepository` + `onNewsDigest`, `AdaptiveScheduler` (`getPollingMode`), `createDiscordBot`, and `SIGINT`/`SIGTERM` graceful shutdown. |
| [`src/config/env.ts`](../src/config/env.ts) | `loadEnv()` validates environment variables with `zod` (`DISCORD_BOT_TOKEN`, `DISCORD_CLIENT_ID`, `DISCORD_GUILD_ID`, optional `OWNER_DISCORD_ID`, `DATA_DIR`, `LOL_ESPORTS_API_KEY` with built-in fallback, optional `LEAGUEPEDIA_BOT_USER`/`PASS`, `LOG_LEVEL`). |
| [`src/core/logger.ts`](../src/core/logger.ts) | `createLogger()` creates the structured `pino` logger (`service: 'sport-reporter'`). ESLint forbids `console.*` in `src/`. |
| [`src/domain/types.ts`](../src/domain/types.ts) | Canonical domain contracts (`LEAGUE_CODES`, `LeagueCode`, `CanonicalMatch`, `CanonicalRoster`, `CanonicalResult`, `TrackedMatchRecord`, `LeagueProvider`, `ProviderHealthRecord`, settings/audit/subscription interfaces). |
| [`src/data/seedCatalog.ts`](../src/data/seedCatalog.ts) | `DEFAULT_TEAM_CATALOG` seeding **176** teams: 30 NBA clubs, 20 English Premier League clubs, 38 LoL Esports teams (LCK/LPL/LEC/LCS), 48 Valorant VCT teams (12 Americas, 12 EMEA, 12 Pacific, 12 CN), and 40 CS2 Esports teams (24 Europe, 10 Americas, 6 Asia/Oceania) with abbreviations and aliases. |

### Database & Backup Layer (`src/db/`)
| File | Responsibilities |
| :--- | :--- |
| [`src/db/database.ts`](../src/db/database.ts) | `initDatabase()` opens SQLite in `WAL` mode (`busy_timeout = 5000`, `foreign_keys = ON`), creates automatic `pre_migration_<version>_*.db` backups before pending migrations, and applies `migrations/*.sql` atomically. |
| [`src/db/repositories.ts`](../src/db/repositories.ts) | `SettingsRepository` manages `server_settings` (`setDefaultChannel`, `setHealthChannel`, `setNewsChannel`), per-league routes (`league_channel_routes`), channel resolution (`resolveChannelForLeague`, `resolveNewsChannel`), and `config_audit_log`. |
| [`src/db/news.ts`](../src/db/news.ts) | `NewsRepository` persists `seen_news_items` multi-key deduplication keys (`hasSeen`, `hasSeenAny`, transactional `markSeenMany`) and retains entries for 30 days (`SEEN_NEWS_RETENTION_DAYS`) beyond the 7-day freshness window. |
| [`src/db/subscriptions.ts`](../src/db/subscriptions.ts) | `SubscriptionRepository` seeds and queries `team_catalog` with autocomplete ranking and manages guild `subscriptions` (`addSubscription`, `removeSubscription`, `listSubscriptions`). |
| [`src/db/matches.ts`](../src/db/matches.ts) | `MatchRepository` persists `tracked_matches` lifecycle (`SCHEDULED` → `IN_PROGRESS` → `FINAL_PENDING` → `FINAL_SENT`/`FINAL_SKIPPED`), writes schedules in batches and uses [partial indexes](../migrations/003_poll_indexes.sql) for active windows and live matches, lists upcoming guild matches (`listUpcomingTrackedMatchesForGuild`), manages idempotent alert & Living Card message keys (`getDispatchedMessageId`, `upsertDispatchedEvent`), and checks 24h post-match activity (`hasRecentMatchWithinHours`). |
| [`src/db/health.ts`](../src/db/health.ts) | `HealthRepository` persists per-provider status in `provider_health` (`recordSuccess`, `recordFailure` with 300-char sanitized snippets, `markAlertSent`, `listProviderHealth`). |
| [`src/db/backup.ts`](../src/db/backup.ts) | `runDailyBackup()` creates online `sport_reporter_YYYY-MM-DD.db` snapshots and prunes backups older than 7 days; `exportConfigJson()` & `importConfigJson()` perform strict `configSnapshotSchema` (`zod`) JSON export/atomic restore. |

### Core Scheduling, Evaluation, Spoilers & Watchdog (`src/core/`)
| File | Responsibilities |
| :--- | :--- |
| [`src/core/scheduler.ts`](../src/core/scheduler.ts) | `AdaptiveScheduler` orchestrates serialized news loops & non-overlapping polling: 6-hour schedule sync, adaptive active match polling (`2.5m` normal / `25s` fast-closing in NBA Q4/OT, EPL `75'+`/extra time, or live LoL series), hourly confirmed Trade/Transfer Watch (`onHourlyTradeWatch`), twice-daily HKT NBA/EPL/LoL news digests (`09:00` & `21:00` HKT), and 24-hour online SQLite backup (`runDailyBackupTask`). |
| [`src/core/matchEvaluator.ts`](../src/core/matchEvaluator.ts) | `MatchEvaluator` skips empty active windows cleanly, deduplicates head-to-head matchups via `dedup_key` + `dispatched_events`, enforces pre-game roster windows, tracks NBA quarter-break, EPL Halftime/Full-Time, and LoL BO3/BO5 map Living Match Cards, detects fast-poll matches (`hasFastPollMatch`), and requires **2 consecutive matching `FINAL` polls**. |
| [`src/core/leagueBranding.ts`](../src/core/leagueBranding.ts) | Defines distinct spoiler-safe sport/league indicators (`🏀 NBA • Basketball` `#E85D04`, `⚽ English Premier League • Football` `#7C3AED`, `🎮 LoL Esports • Esports` `#0EA5E9`, `🎯 Valorant Esports • Esports` `#FF4655`, `💥 CS2 Esports • Esports` `#DE9B35`) so multi-sport embeds stand out clearly inside shared `#general` and `#news`. |
| [`src/core/svgRenderer.ts`](../src/core/svgRenderer.ts) | Shared in-memory `@resvg/resvg-js` PNG renderer using cached direct `.ttf` font files (`DejaVu Sans` / `Arial`), pre-allocated render options, zero-copy PNG buffer output, and single-pass fast-path `escapeXml`. |
| [`src/core/nbaBoxScoreFormatter.ts`](../src/core/nbaBoxScoreFormatter.ts) & [`src/core/nbaCharts.ts`](../src/core/nbaCharts.ts) | Renders rich NBA box score embeds and 3 in-memory PNG charts (side-by-side half-court shot chart with 5-zone FG%, scoring-run/lead-change timeline, and quarter/shooting splits bar chart). |
| [`src/core/eplMatchFormatter.ts`](../src/core/eplMatchFormatter.ts) & [`src/core/eplCharts.ts`](../src/core/eplCharts.ts) | Renders EPL match stats embeds and 2 Premier League dark-plum PNG graphics (`epl-match-overview.png` with proportional possession bar & 46-bin momentum curve, plus `epl-match-stats.png`). |
| [`src/core/lolSeriesFormatter.ts`](../src/core/lolSeriesFormatter.ts) & [`src/core/lolCharts.ts`](../src/core/lolCharts.ts) | Renders LoL series breakdown embeds, LCK-style Per-Game Data Graphics (1 per completed map), and post-series-only `PLAYER OF THE MATCH` MVP cards. |
| [`src/core/valorantSeriesFormatter.ts`](../src/core/valorantSeriesFormatter.ts), [`src/core/valorantCharts.ts`](../src/core/valorantCharts.ts), & [`src/core/valorantNewsDigest.ts`](../src/core/valorantNewsDigest.ts) | Renders Valorant series breakdown embeds, per-map PNG graphics (round timeline, ATK/DEF half splits, 5v5 Agent/ACS/ADR/KDA/KAST/HS%), post-series-only MVP cards, chunked Google News RSS digests, and hourly confirmed roster move watches. |
| [`src/core/cs2SeriesFormatter.ts`](../src/core/cs2SeriesFormatter.ts), [`src/core/cs2Charts.ts`](../src/core/cs2Charts.ts), & [`src/core/cs2NewsDigest.ts`](../src/core/cs2NewsDigest.ts) | Renders CS2 series breakdown embeds, per-map tactical PNG graphics (CT/T half splits, round timeline, 5v5 Rating 3.0/ADR/K-D/+/-/KAST%), post-series-only MVP cards, chunked HLTV + Google News RSS digests, and hourly confirmed roster move watches. |
| [`src/core/newsBatch.ts`](../src/core/newsBatch.ts) | Processes up to eight team feeds concurrently across leagues and skips known article IDs before computing fingerprints. |
| [`src/core/embedChunker.ts`](../src/core/embedChunker.ts) & [`src/core/newsDedup.ts`](../src/core/newsDedup.ts) | Field chunking & multi-embed pagination (`(cont.)` fields + `fitLinesWithinSingleField`), 7-day freshness cutoff, ESPN transaction clause dedup, and canonical URL/ID/headline fingerprinting. |
| [`src/core/nbaNewsDigest.ts`](../src/core/nbaNewsDigest.ts), [`src/core/eplNewsDigest.ts`](../src/core/eplNewsDigest.ts), & [`src/core/lolNewsDigest.ts`](../src/core/lolNewsDigest.ts) | Build hourly confirmed Trade/Transfer Watch (`runNbaTradeWatch` / `runEplTransferWatch` / `runLolTradeWatch`) and twice-daily chunked team digests (`runNbaNewsDigest` / `runEplNewsDigest` / `runLolNewsDigest`) with sport/league branding, multi-key dedup, and automatic 24-hour post-match `\|\|spoiler\|\|` headline shielding. |
| [`src/core/spoilerFormatter.ts`](../src/core/spoilerFormatter.ts) | `formatPreGameEmbed()`, `formatFinalResultEmbed()`, `formatNbaLivingCardEmbed()`, `formatEplLivingCardEmbed()`, and `formatLolLivingCardEmbed()` apply distinct league styling, uniform spoiler blocks, Discord `<t:UNIX:F>` local timestamps, and `assertNoSpoilerLeak()`. |
| [`src/core/healthWatchdog.ts`](../src/core/healthWatchdog.ts) | `HealthWatchdog` raises diagnostic alerts after `3` consecutive failures (or `2` consecutive `HTTP 401`/`403`/`429` errors) with a 12-hour per-provider cooldown, sending silently (`MessageFlags.SuppressNotifications`) to `#health` or falling back to DMing `OWNER_DISCORD_ID`. |

### Upstream Feed Providers (`src/providers/`)
| File | Responsibilities |
| :--- | :--- |
| [`src/providers/http.ts`](../src/providers/http.ts) & [`src/providers/xml.ts`](../src/providers/xml.ts) | Shared `fetchJson()` / `fetchText()` retry wrappers (`10s` timeout, custom `User-Agent`, `HTTP 429`/`5xx` backoff), `HttpFetchError`, and shared stateless cached-RegExp RSS/Atom XML parser (`parseRssOrAtomEntries`) with entity decoding fast-path. |
| [`src/providers/espn/nbaSummary.ts`](../src/providers/espn/nbaSummary.ts) & [`src/providers/espn/nbaStandings.ts`](../src/providers/espn/nbaStandings.ts) | Parse full NBA box scores, shooting plays `(x, y)`, 5-zone splits, win-probability/lead timeline, officials, and sorted conference standings. |
| [`src/providers/espn/eplSummary.ts`](../src/providers/espn/eplSummary.ts) & [`src/providers/espn/eplStandings.ts`](../src/providers/espn/eplStandings.ts) | Parse EPL & cup rich match summaries (28 team stats, formations, Starting XI, key events, 46-bin commentary momentum curve) with living-card-only schema mode, plus single-pass 20-club table standings. |
| [`src/providers/nba/newsProvider.ts`](../src/providers/nba/newsProvider.ts) & [`src/providers/epl/newsProvider.ts`](../src/providers/epl/newsProvider.ts) | Fetch clause-deduplicated ESPN NBA transactions, Shams Charania breaking news, team news, L2M RSS, plus ESPN EPL team news, confirmed transfers, and Google News RSS (with `HealthWatchdog` failure reporting). |
| [`src/providers/espn/schemas.ts`](../src/providers/espn/schemas.ts) & [`src/providers/espn/espnProvider.ts`](../src/providers/espn/espnProvider.ts) | `createEspnNbaProvider()`, `createEspnEplProvider()` (EPL + `uefa.champions`, `eng.fa`, `eng.league_cup` for seeded EPL clubs), and `fetchEspnScoreboardByDate()` validate live ESPN JSON, map `FINAL`/`STATUS_FULL_TIME`, and extract confirmed NBA Starting 5 or EPL Starting XI + formations. |
| [`src/providers/lol/teamMapper.ts`](../src/providers/lol/teamMapper.ts) & [`src/providers/lol/championNamesZhTw.ts`](../src/providers/lol/championNamesZhTw.ts) | Maps 2026 LCK team codes/rebrands (`DNS` -> `dnf`, `KRX` -> `drx`, `BRO` -> `bro`) and international teams (`BLG`, `G2`), Riot slugs, Leaguepedia wiki names, symmetric 6h-bucket `buildLolDedupKey()`, and Taiwan `zh_TW` champion name translations. |
| [`src/providers/lol/riotSchemas.ts`](../src/providers/lol/riotSchemas.ts) & [`src/providers/lol/riotProvider.ts`](../src/providers/lol/riotProvider.ts) | `getRiotLeagues()` (with shared 6h TTL cache), `createLolRiotProvider()`, and `fetchRiotLeagueMatches()` poll official Riot leagues (`lck`, `first_stand`, `msi`, `worlds`), filter `TBD`, build round-aware tournament labels, and parse 5-role active squads. |
| [`src/providers/lol/leaguepediaSchemas.ts`](../src/providers/lol/leaguepediaSchemas.ts) & [`src/providers/lol/leaguepediaProvider.ts`](../src/providers/lol/leaguepediaProvider.ts) | `createLolLeaguepediaProvider()` and `fetchLeaguepediaTournamentMatches()` query Leaguepedia Cargo (`MatchSchedule` + `TournamentRosters`) through a strict serial pacing queue (`>=1.5s`), optional 2-step MediaWiki bot cookie session, disambiguator/coach stripping, and tournament-year main-event roster scoring. |
| [`src/providers/lol/lolAssets.ts`](../src/providers/lol/lolAssets.ts), [`src/providers/lol/lolSeriesSummary.ts`](../src/providers/lol/lolSeriesSummary.ts), [`src/providers/lol/lolStandings.ts`](../src/providers/lol/lolStandings.ts), & [`src/providers/lol/newsProvider.ts`](../src/providers/lol/newsProvider.ts) | Fetch/cache Riot Data Dragon champion icons & splashes (8 MiB / 160-entry LRU, up to eight concurrent downloads), parse Riot + Leaguepedia + LiveStats per-game/series stats and official/stats MVP, fetch Riot regional standings (`LCK`/`LPL`/`LEC`/`LCS`), and fetch disambiguated LoL Google News RSS feeds (with `HealthWatchdog` failure reporting). |
| [`src/providers/lol/lolHybridProvider.ts`](../src/providers/lol/lolHybridProvider.ts) | `createLolHybridProvider()` runs Riot (`lck`, `lpl`, `lec`, `lcs`, `lta_n`, `first_stand`, `msi`, `worlds`) + Leaguepedia in parallel with Riot priority, `120s` Leaguepedia active-poll cooldown during 25s fast polling, automatic 3-failure failover, and bidirectional roster failover. |
| [`src/providers/valorant/`](../src/providers/valorant/) | Riot Valorant Esports API (`riotProvider.ts`, `riotSchemas.ts`, `valorantStandings.ts` skipping TBD-only Kickoff rows), VLR.gg HTML adapter (`vlrProvider.ts`, `valorantSeriesSummary.ts`, `>=1.5s` pacing), `valorant-api.com` asset LRU cache (`valorantAssets.ts`), 48-team mapper (`teamMapper.ts`), Google News RSS (`newsProvider.ts`), and `valorantHybridProvider.ts` (3-failure failover + `120s` VLR active-poll cooldown). |
| [`src/providers/cs2/`](../src/providers/cs2/) | Dust2.us HLTV-backed mirror (`dust2Provider.ts`, `cs2SeriesSummary.ts`), Liquipedia Counter-Strike API (`liquipediaProvider.ts`, `>=2s` serial pacing), Valve VRS GitHub standings & 5-player roster fallback (`cs2Standings.ts`, 6h cache), SVG/PNG asset LRU cache (`cs2Assets.ts`), 40-team & 8-circuit mapper (`teamMapper.ts`), HLTV RSS + Google News RSS (`newsProvider.ts`), and `cs2HybridProvider.ts` (3-failure failover + `120s` Liquipedia active-poll cooldown). |

### Discord Bot & Preview CLI (`src/discord/`, `src/scripts/`)
| File | Responsibilities |
| :--- | :--- |
| [`src/discord/client.ts`](../src/discord/client.ts) | `createDiscordBot()` uses minimal `GatewayIntentBits.Guilds`, syncs guild slash commands on `ClientReady` and `GuildCreate`, triggers onboarding, routes commands/autocomplete/buttons, and implements `sendEmbed`, `sendEmbedWithComponents`, `editEmbed`, and `sendOwnerDm`. |
| [`src/discord/onboarding.ts`](../src/discord/onboarding.ts) | `ensureAllOnboardingChannels()` & `ensureSportReporterCategory()` verify the live existence of the **`Sport Reporter`** category, `#general`, `#news`, silent `#health`, and custom league routes on every startup/redeploy (recreating missing channels/categories, moving orphaned channels back in, and pruning deleted league overrides) without hijacking unrelated top-level server channels. |
| [`src/discord/commands/channel.ts`](../src/discord/commands/channel.ts) | `/channel set`, `/channel reset`, `/channel show`, `/channel health`, `/channel news` — validates `ViewChannel`, `SendMessages`, and `EmbedLinks` before persisting and logs audit entries. |
| [`sport.ts`](../src/discord/commands/sport.ts) & [`reveal.ts`](../src/discord/interactions/reveal.ts) | NBA, EPL and LoL share schedule and autocomplete handling. Concurrent Reveal requests share one render per match. Completed replies expire after 60 seconds, with a shared limit of 10 replies and 8 MiB of PNGs. |
| [`src/discord/commands/nba.ts`](../src/discord/commands/nba.ts) & [`src/discord/interactions/nbaReveal.ts`](../src/discord/interactions/nbaReveal.ts) | `/nba standings`, `/nba schedule`, `/nba last` and the persistent `Reveal Box Score & Graphs` (`nba_reveal:<eventId>`) button handler replying ephemerally with box score + 3 PNG graphs. |
| [`src/discord/commands/epl.ts`](../src/discord/commands/epl.ts) & [`src/discord/interactions/eplReveal.ts`](../src/discord/interactions/eplReveal.ts) | `/epl standings`, `/epl schedule`, `/epl last` and the persistent `Reveal Match Stats & Graphs` (`epl_reveal:[slug:]<eventId>`) button handler replying ephemerally with match stats + 2 Premier League dark-plum PNGs. |
| [`src/discord/commands/lol.ts`](../src/discord/commands/lol.ts) & [`src/discord/interactions/lolReveal.ts`](../src/discord/interactions/lolReveal.ts) | `/lol standings`, `/lol schedule`, `/lol last` and the persistent `Reveal Match Stats & Graphs` (`lol_reveal:<matchId>`) button handler replying ephemerally with per-game LCK-style PNG graphics (plus post-series-only MVP card). |
| [`src/discord/commands/valorant.ts`](../src/discord/commands/valorant.ts) & [`src/discord/interactions/valorantReveal.ts`](../src/discord/interactions/valorantReveal.ts) | `/valorant standings`, `/valorant schedule`, `/valorant last` (with optional `map` filter) and the persistent `Reveal Match Stats & Graphs` (`valorant_reveal:<matchId>`) button handler replying ephemerally with per-map PNGs + post-series-only MVP card. |
| [`src/discord/commands/cs2.ts`](../src/discord/commands/cs2.ts) & [`src/discord/interactions/cs2Reveal.ts`](../src/discord/interactions/cs2Reveal.ts) | `/cs2 standings`, `/cs2 schedule`, `/cs2 last` (with optional `map` filter) and the persistent `Reveal Match Stats & Graphs` (`cs2_reveal:<matchId>`) button handler replying ephemerally with per-map PNGs + post-series-only MVP card. |
| [`src/discord/commands/team.ts`](../src/discord/commands/team.ts) | `/team add`, `/team remove`, `/team list` — catalog/subscription autocomplete, confirmation buttons (`TEAM_REMOVE_CONFIRM_PREFIX` / `CANCEL`) when removing another user's team, and visible in-channel audit notices. |
| [`src/discord/commands/status.ts`](../src/discord/commands/status.ts) | `/bot-status` — renders uptime, tracked team counts, channel routes, active polling mode (`Normal (2.5m)` vs `Fast-Closing (25s)`), per-provider health states, and up to 5 upcoming/active tracked match windows. |
| [`src/discord/commands/config.ts`](../src/discord/commands/config.ts) | `/config export` and `/config import` — exports ephemeral JSON snapshots (`AttachmentBuilder`) and restores validated JSON configs with `<=1 MB` size limits. |
| [`src/discord/commands/help.ts`](../src/discord/commands/help.ts) | `/help` — dynamically builds an ephemeral command reference from registered slash command definitions (`commandPayload`), grouping subcommands and standalone commands with `<required>` / `[optional]` arguments. |
| [`src/scripts/previewAlerts.ts`](../src/scripts/previewAlerts.ts) | CLI script powering `npm run preview:{nba,nba-graphs,nba-lakers,nba-living,nba-news,nba-trades,epl,epl-graphs,epl-arsenal,epl-living,epl-news,epl-transfers,lol,lol-worlds,lol-living,lol-news,worlds,ewc}` (`dry-run` supported): connects to live ESPN, Google News RSS, Riot, and Leaguepedia feeds and prints or posts via Discord REST. |

---

## Guild Slash Commands

| Command | Subcommands | Key Behavior |
| :--- | :--- | :--- |
| `/channel` | `set`, `reset`, `show`, `health`, `news` | Routes shared `#general` or per-league overrides, silent `#health` alerts, and shared `#news` digests with upfront Discord permission verification. |
| `/team` | `add`, `remove`, `list` | Unlimited team subscriptions across NBA, EPL, and LCK with autocomplete and cross-user removal confirmation. |
| `/nba` | `standings`, `schedule`, `last` | Ephemeral NBA conference tables, spoiler-free upcoming schedules, and on-demand box score + 3 PNG charts (with optional player filter). |
| `/epl` | `standings`, `schedule`, `last` | Ephemeral 20-club Premier League table (`1–10` / `11–20`), spoiler-free upcoming fixtures, and on-demand match stats + 2 dark-plum PNG charts. |
| `/lol` | `standings`, `schedule`, `last` | Ephemeral regional LoL standings (`LCK`/`LPL`/`LEC`/`LCS`), spoiler-free upcoming schedules, and per-game LCK-style PNGs + post-series MVP card. |
| `/valorant` | `standings`, `schedule`, `last` | Ephemeral VCT standings (Americas/EMEA/Pacific/CN/Masters/Champions), spoiler-free upcoming schedules, and per-map PNGs + post-series MVP card (optional `map` filter). |
| `/cs2` | `standings`, `schedule`, `last` | Ephemeral Valve VRS standings (Global/Europe/Americas/Asia), spoiler-free upcoming schedules, and per-map PNGs + post-series MVP card (optional `map` filter). |
| `/bot-status` | — | Live uptime, active polling mode (`Normal 2.5m` / `Fast-Closing 25s`), feed health (`🟢`/`🟡`/`🔴`), channel configuration, and upcoming match windows. |
| `/config` | `export`, `import` | Portable JSON backup export (ephemeral) and atomic schema-validated restore. |
| `/help` | — | Ephemeral reference listing every registered command, subcommand, and parameter dynamically. |

---

## SQLite Schema ([migrations](../migrations/))

| Table | Role |
| :--- | :--- |
| `schema_migrations` | Tracks applied SQL migration filenames |
| `server_settings` | Stores `default_channel_id`, `health_channel_id`, and `news_channel_id` per `guild_id` |
| `seen_news_items` | Deduplicates dispatched NBA/EPL/LoL news, Shams trades, EPL transfers, transactions (plus clause/ID/URL/title fingerprints), and L2M RSS items across runs |
| `league_channel_routes` | Optional per-league channel overrides keyed by `(guild_id, league_code)` |
| `subscriptions` | Guild team subscriptions (`UNIQUE(guild_id, league_code, external_team_id)`) |
| `team_catalog` | Seeded 176-team catalog and searchable aliases (`aliases_json`) |
| `tracked_matches` | Poll state machine (`SCHEDULED`, `IN_PROGRESS`, `FINAL_PENDING`, `FINAL_SENT`, `FINAL_SKIPPED`, `POSTPONED`, `CANCELLED`, `TIMED_OUT`) keyed by `dedup_key` |
| `dispatched_events` | Idempotency ledger preventing duplicate pre-game or final posts (`UNIQUE(guild_id, channel_id, match_dedup_key, event_type)`) |
| `provider_health` | Consecutive error counters, last success/error timestamps, HTTP status, snippet, and 12h alert cooldown timestamp |
| `config_audit_log` | Chronological trail of user channel, subscription, and config import actions |

---

## Scripts & Test Suite

### `package.json` Scripts
* `npm run typecheck` — `tsc --noEmit`
* `npm run lint` — `eslint .`
* `npm run build` — `tsc` (compiles `src/` → `dist/`)
* `npm test` — `vitest run`
* `npm start` — `node dist/index.js` (`npm run dev` runs `tsx watch src/index.ts`)
* Live API preview commands: `npm run preview:nba`, `npm run preview:nba-graphs`, `npm run preview:nba-lakers`, `npm run preview:nba-living`, `npm run preview:nba-news`, `npm run preview:nba-trades`, `npm run preview:epl`, `npm run preview:epl-graphs`, `npm run preview:epl-arsenal`, `npm run preview:epl-living`, `npm run preview:epl-news`, `npm run preview:epl-transfers`, `npm run preview:lol`, `npm run preview:lol-worlds`, `npm run preview:lol-living`, `npm run preview:lol-news`, `npm run preview:worlds`, `npm run preview:ewc`, `npm run preview:valorant`, `npm run preview:valorant-graphs`, `npm run preview:valorant-sample`, `npm run preview:valorant-living`, `npm run preview:valorant-news`, `npm run preview:valorant-roster`, `npm run preview:cs2`, `npm run preview:cs2-graphs`, `npm run preview:cs2-sample`, `npm run preview:cs2-living`, `npm run preview:cs2-news`, `npm run preview:cs2-roster` (append `dry-run` to inspect JSON without posting to Discord)

### Automated Test Suites ([tests](../tests/))
* **Database & Portability:** `tests/database.test.ts`, `tests/subscriptions.test.ts`, `tests/backup.test.ts`
* **Core Logic:** `tests/spoilerFormatter.test.ts`, `tests/matchEvaluator.test.ts`, `tests/fastClosingPoll.test.ts`, `tests/eplFastClosingPoll.test.ts`, `tests/lolFastLivePoll.test.ts`, `tests/nbaSummaryAndCharts.test.ts`, `tests/nbaLivingCard.test.ts`, `tests/nbaNewsDigest.test.ts`, `tests/eplSummaryAndCharts.test.ts`, `tests/eplLivingCard.test.ts`, `tests/eplNewsAndTransfers.test.ts`, `tests/hourlyTradeWatch.test.ts`, `tests/newsDedup.test.ts`, `tests/lolSummaryAndCharts.test.ts`, `tests/lolLivingCard.test.ts`, `tests/lolNewsDigest.test.ts`, `tests/healthWatchdog.test.ts`
* **Providers:** `tests/espnNbaProvider.test.ts`, `tests/espnEplProvider.test.ts`, `tests/eplCupCompetitions.test.ts`, `tests/lolRiotProvider.test.ts`, `tests/lolLeaguepediaProvider.test.ts`, `tests/lolHybridProvider.test.ts`, `tests/lolMultiRegion.test.ts`
* **Discord Onboarding & Commands:** `tests/revealCache.test.ts`, `tests/onboarding.test.ts`, `tests/channelCommand.test.ts`, `tests/teamCommand.test.ts`, `tests/nbaCommand.test.ts`, `tests/eplCommand.test.ts`, `tests/lolCommand.test.ts`, `tests/statusCommand.test.ts`, `tests/configCommand.test.ts`, `tests/helpCommand.test.ts`
* **Valorant VCT:** `tests/valorantSummaryAndCharts.test.ts`, `tests/valorantProvider.test.ts`, `tests/valorantLivingCard.test.ts`, `tests/valorantFastLivePoll.test.ts`, `tests/valorantNewsDigest.test.ts`, `tests/valorantCommand.test.ts`, `tests/valorantMultiRegion.test.ts`
* **CS2 Esports:** `tests/cs2SummaryAndCharts.test.ts`, `tests/cs2Provider.test.ts`, `tests/cs2LivingCard.test.ts`, `tests/cs2FastLivePoll.test.ts`, `tests/cs2NewsDigest.test.ts`, `tests/cs2Command.test.ts`, `tests/cs2MultiCircuit.test.ts`
* **CLI & Smoke:** `tests/previewAlerts.test.ts`, `tests/smoke.test.ts`
