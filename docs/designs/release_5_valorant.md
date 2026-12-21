# Sport Reporter — Release 5 Design: Valorant Esports (VCT) Deep Dive

* **Author:** Justin_Lau
* **Status:** Implemented & Verified on `uat` (`features/valorant/*` merged)
* **Date:** 2026-12-21
* **Target Release:** Next minor release (`v2.3.0`)

---

## Overview

Building on NBA (`v2.0.0`), LoL Esports (`v2.1.0`), and English Premier League (`v2.2.0`), **Release 5** adds full **Valorant Esports (VCT)** coverage across 6 feature branches off `uat` (`d4dbf56`):

1. **Match Data & Broadcast-Style PNG Graphics (`features/valorant/match-data-and-graphs`):**
   * [`src/providers/valorant/valorantSeriesSummary.ts`](../../src/providers/valorant/valorantSeriesSummary.ts) parses VLR.gg match pages (veto, per-map scores, Attack/Defense half splits, round-by-round win timeline with `elim`/`defuse`/`boom`/`time`, and both `<div class="ovw-table">` 5-player tables with Rating 2.0, ACS, K/D/A, KAST%, ADR, HS%, FK/FD, and Agents), plus official Riot `getEventDetails` with graceful Riot-only fallback.
   * [`src/core/valorantCharts.ts`](../../src/core/valorantCharts.ts) renders `1200×675` dark-slate/crimson PNGs in memory via `@resvg/resvg-js` + [`valorantAssets.ts`](../../src/providers/valorant/valorantAssets.ts) (`valorant-api.com` agent icons & map splashes cached in an 8 MiB / 160-entry LRU): 1 **Per-Map Data Graphic** per completed map and 1 post-series-only **`PLAYER OF THE MATCH` MVP Card** (strictly `null` mid-series).
2. **Riot + VLR Hybrid Provider, BO3/BO5 Living Match Card & Ephemeral Reveal (`features/valorant/series-living-card`):**
   * [`src/providers/valorant/valorantHybridProvider.ts`](../../src/providers/valorant/valorantHybridProvider.ts) merges official Riot VCT schedules (`valorant-riot`) with VLR.gg (`valorant-vlr`) for third-party/offseason events, active 5-player rosters, and automatic 3-failure failover.
   * [`formatValorantLivingCardEmbed`](../../src/core/spoilerFormatter.ts) edits **one** spoiler-safe card per series in place as maps finish (`Map 1 Complete` → … → `Final`) with uniform-length `bestOf`-slot `||...||` padding and an ephemeral **`Reveal Match Stats & Graphs`** button ([`valorantReveal.ts`](../../src/discord/interactions/valorantReveal.ts)) backed by the shared 60s / 8 MiB / 10-entry Reveal cache.
3. **Adaptive 25s Fast Live Polling (`features/valorant/fast-live-poll`):**
   * `hasLiveValorantMatch()` in [`matchEvaluator.ts`](../../src/core/matchEvaluator.ts) switches `AdaptiveScheduler` to **`25s`** polling while a tracked Valorant match is `IN_PROGRESS` or `FINAL_PENDING`. Riot polls every 25s while VLR.gg active-match polls respect a **`120s` cooldown** (bypassed immediately during Riot failover).
4. **Valorant News Digest & Hourly Confirmed Roster Watch (`features/valorant/news-and-roster-moves`):**
   * Uses disambiguated **Google News RSS** only ([`providers/valorant/newsProvider.ts`](../../src/providers/valorant/newsProvider.ts), zero discontinued Reddit RSS) with `HealthWatchdog` tracking for `valorant-google-news-rss`.
   * Twice-daily digest (`09:00` & `21:00` HKT) with chunked `(cont.)` fields (`MAX_ITEMS_PER_TEAM = 5`), 24h post-match spoiler shield, and 7-day freshness / 30-day multi-key dedup; hourly confirmed roster move watch posts nothing when `0` unseen moves exist.
5. **Interactive `/valorant` Slash Commands (`features/valorant/commands`):**
   * `/valorant standings [region]` (`VCT Pacific`, `VCT Americas`, `VCT EMEA`, `VCT CN`, `Masters`, `Champions`) — walks `getLeaguesForStandings` newest-first and skips upcoming `TBD`-only Kickoff tournaments (`< 4` real rows).
   * `/valorant schedule [team]` — spoiler-free upcoming matches via shared [`sport.ts`](../../src/discord/commands/sport.ts) helper.
   * `/valorant last <team> [map]` — ephemeral per-map graphics + post-series MVP (or single-map filter when `map` is provided).
6. **Multi-Region VCT Expansion (`features/valorant/multi-region-vct`):**
   * Expands [`seedCatalog.ts`](../../src/data/seedCatalog.ts) and [`teamMapper.ts`](../../src/providers/valorant/teamMapper.ts) to all **48 partnered VCT teams** (12 Americas, 12 EMEA, 12 Pacific, 12 CN; **136** total catalog teams) across 6 official Riot leagues (`vct_americas`, `vct_emea`, `vct_pacific`, `vct_china`, `vct_masters`, `champions`).

---

## Verified Free Upstream Data Sources ($0 Data Budget)

| Data Need | Endpoint | Verified Notes |
| :--- | :--- | :--- |
| **VCT Leagues, Schedule, Event Details & Standings** | `https://esports-api.service.valorantesports.com/persisted/val/` (`x-api-key`) | Live & free. Reuses `LOL_ESPORTS_API_KEY` (optional `VALORANT_ESPORTS_API_KEY` override). `getStandings` skips upcoming `TBD`-only (`team.id === "0"`) Kickoff stages. |
| **Per-Map Stats, Round Timeline, Rosters & 3rd-Party Events** | `https://www.vlr.gg/` (polite `User-Agent`, `>=1.5s` serial pacing, `120s` live cooldown) | Live HTTP 200 HTML. Player tables use `<div class="ovw-table">` / `<div class="ovw-row">` with `<span class="side mod-both">`. |
| **Agent Icons & Map Splashes** | `https://valorant-api.com/v1/agents?isPlayableCharacter=true` & `/v1/maps` | Live & free static assets cached in bounded 8 MiB / 160-entry LRU map (`limitConcurrency(8)`). |
| **Team News & Confirmed Roster Moves** | Google News RSS (`news.google.com/rss/search`) | Disambiguated `"<Team>" ("VALORANT" OR VCT OR "Masters" OR "Champions")` query; no discontinued Reddit `.rss`. |

---

## Implementation Record (`uat`)

| Feature Branch | Commits | Merge Commit (`uat`) | Highlights |
| :--- | :--- | :--- | :--- |
| `features/valorant/match-data-and-graphs` | `264fa05`, `d7a5918`, `c857967` | `3a0e928` | `valorant` domain/branding, `teamMapper.ts`, `valorantAssets.ts`, `valorantSeriesSummary.ts`, `valorantCharts.ts`, `valorantSeriesFormatter.ts`, offline VLR/Riot fixtures, `preview:valorant-graphs` & `preview:valorant-sample` |
| `features/valorant/series-living-card` | `21f31fd`, `c56c181`, `16a1055` | `c7b8a03` | `riotSchemas.ts`, `riotProvider.ts`, `vlrProvider.ts`, `valorantHybridProvider.ts`, `formatValorantLivingCardEmbed`, `valorantReveal.ts`, `MatchEvaluator`/`client.ts`/`index.ts` wiring |
| `features/valorant/fast-live-poll` | `3ace47b`, `eeda302` | `e50cb42` | `hasLiveValorantMatch()`, `hasFastPollMatch()` update, `/bot-status` fast label update, `tests/valorantFastLivePoll.test.ts` |
| `features/valorant/news-and-roster-moves` | `7415a97`, `4180e72` | `f93993a` | `providers/valorant/newsProvider.ts`, `valorantNewsDigest.ts`, `NewsCategory` update, `index.ts` hooks, `preview:valorant-news` & `preview:valorant-roster` |
| `features/valorant/commands` | `42544a4`, `485399f` | `dcbdd5c` | `valorantStandings.ts`, `discord/commands/valorant.ts`, `client.ts` registration, `onboarding.ts` update, `tests/valorantCommand.test.ts` |
| `features/valorant/multi-region-vct` | `5194389` (+ tests/docs) | *(merged after verification)* | 48 partnered VCT teams (136 total), `tests/valorantMultiRegion.test.ts`, Release 5 design spec & testing guide |
