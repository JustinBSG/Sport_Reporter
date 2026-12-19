# Sport Reporter — Release 4 Design: English Premier League Deep Dive (`v2.2.0` on `uat`)

* **Author:** Justin_Lau
* **Status:** Implemented & Verified on `uat` (`features/epl/*` merged)
* **Date:** 2026-12-18
* **Target Release:** `v2.2.0` (English Premier League Stage 2 expansion)

---

## Overview

Building on Release 2 (`v2.0.0`) and Release 3 (`v2.1.0`), **Release 4** upgrades **English Premier League** support across 6 feature branches off `uat` (`7113e90`):

1. **Match Data & Premier League Dark-Plum PNG Graphics (`features/epl/match-data-and-graphs`):**
   * [`src/providers/espn/eplSummary.ts`](../../src/providers/espn/eplSummary.ts) parses `header`, `boxscore.teams` (28 team stats with exact computed percentages from accurate/total counts), `rosters` (formations + Starting XI + bench), `gameInfo`, `keyEvents` (goals, penalties, own goals, cards, substitutions), and derives a 46-bin (`0'`–`90'`) diverging **Momentum** curve from deduplicated ESPN `commentary` plays.
   * [`src/core/eplCharts.ts`](../../src/core/eplCharts.ts) renders two in-memory PNGs via `@resvg/resvg-js` styled after Premier League's dark-plum `/stats` UI (`#240033` canvas, `#37003c` cards, proportional Possession bar, vertical edge-indicator pills, and automatic red-vs-red contrast separation): `epl-match-overview.png` (`1000×720`) and `epl-match-stats.png` (`1000×640`).
2. **Halftime & Full-Time Living Match Card + Ephemeral Reveal (`features/epl/living-match-card`):**
   * Edits **one** spoiler-safe card per match in place at `Halftime` and `Final` (`formatEplLivingCardEmbed` in [`src/core/spoilerFormatter.ts`](../../src/core/spoilerFormatter.ts), with formations, scorers, and stats kept inside uniform-length `||...||` spoiler blocks) paired with a **`Reveal Match Stats & Graphs`** button (`eplReveal.ts`) backed by a 10-entry / 60s completed-match cache.
3. **Adaptive 25s Fast-Closing Match Polling (`features/epl/fast-closing-poll`):**
   * Tightens `AdaptiveScheduler` polling from `2.5m` to **`25s`** (`hasClosingEplMatch` in [`src/core/matchEvaluator.ts`](../../src/core/matchEvaluator.ts)) starting at minute `75'` (`period >= 2`), stoppage time (`90'+`), cup extra time (`period >= 3`), or `FINAL_PENDING`.
4. **EPL News Digest & Hourly Confirmed Transfer Watch (`features/epl/news-and-transfers`):**
   * **Scheduled Digest (`09:00` & `21:00` HKT):** Adds `⚽ EPL NEWS • Football` to `#news` using ESPN team news, shared single-call Reddit `r/soccer/new.rss?limit=25`, and Google News RSS fallback (`MAX_ITEMS_PER_TEAM = 5`, chunked `(cont.)` fields, 24h spoiler shield, 7-day freshness / 30-day multi-key dedup).
   * **Hourly Confirmed Transfer Watch:** Confirmed-facts-only moves from ESPN + single-call `r/soccer/new.rss` (with immediate silent `#health` alerting for `epl-reddit-rss` + 2h cooldown on `HTTP 429`), posting nothing when `0` unseen moves exist.
5. **Interactive `/epl` Slash Commands (`features/epl/commands`):**
   * `/epl standings` (all 20 clubs split cleanly across `Positions 1–10` and `Positions 11–20`), `/epl schedule [team]`, and `/epl last <team>` (batched 3-day scoreboard lookback + ephemeral stats embed & 2 PNG charts).
6. **Cup Competitions for EPL Clubs (`features/epl/cup-competitions`):**
   * Extends `createEspnEplProvider` in [`src/providers/espn/espnProvider.ts`](../../src/providers/espn/espnProvider.ts) to also track **UEFA Champions League** (`uefa.champions`), **FA Cup** (`eng.fa`), and **Carabao Cup** (`eng.league_cup`) fixtures involving seeded EPL clubs, propagating `competitionSlug` cleanly to pre-game rosters and match summaries.

---

## Implementation Record (`uat`)

| Feature Branch | Commits | Merge Commit (`uat`) | Highlights |
|---|---|---|---|
| `features/epl/match-data-and-graphs` | `ec6a99b`, `9550ddf` | `c21e9e5` | `eplSummary.ts`, `eplCharts.ts`, `eplMatchFormatter.ts`, `espn-epl-arsenal-bournemouth-20261213.json`, `preview:epl-graphs`, `preview:epl-arsenal`, `tests/eplSummaryAndCharts.test.ts` |
| `features/epl/living-match-card` | `9dc8d76`, `b13d569` | `8bb374a` | `formatEplLivingCardEmbed()`, `eplReveal.ts`, `MatchEvaluator` HT/FT card updates, `client.ts` button handler, `index.ts` wiring, `preview:epl-living`, `tests/eplLivingCard.test.ts` |
| `features/epl/fast-closing-poll` | `dcb8d05`, `b760cae` | `4448b9f` | `parseEplMatchMinute()`, `hasClosingEplMatch()` in `MatchEvaluator`, `tests/eplFastClosingPoll.test.ts` |
| `features/epl/news-and-transfers` | `4191aa4`, `071fae2` | `c1817c9` | `providers/epl/newsProvider.ts`, `eplNewsDigest.ts`, `newsDedup.ts` & `db/news.ts` EPL support, `index.ts` hooks, `preview:epl-news`, `preview:epl-transfers`, `tests/eplNewsAndTransfers.test.ts` |
| `features/epl/commands` | `e32c51a`, `3b64880` | `f4a0779` | `eplStandings.ts`, `discord/commands/epl.ts`, `client.ts` registration, `tests/eplCommand.test.ts` |
| `features/epl/cup-competitions` | `0f9c2e2`, `a3ad7f1` | `f8f8d62` | `CanonicalMatch.competitionSlug`, `EPL_CUP_COMPETITIONS` + `inferEplCompetitionSlug()`, `leagueBranding.ts`, `tests/eplCupCompetitions.test.ts` |
