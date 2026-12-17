# Sport Reporter — Release 3 Design: LoL Esports Deep Dive (`v3.0.0`)

* **Author:** Justin_Lau
* **Status:** Implemented & Verified on `uat` (`features/lol/*` merged)
* **Date:** 2026-12-16
* **Target Release:** `v3.0.0` (LoL Esports Stage 2 expansion)

---

## Overview

Building on Stage 1 (`v1.0.0`/`v1.1.0`) and Release 2 NBA Deep Dive (`v2.0.0`), **Release 3** brings full **LCK broadcast-style LoL Esports** analytics, live BO3/BO5 series tracking, fast live polling, RSS news digests, `/lol` slash commands, and multi-region league support to `uat`:

1. **Per-Game Data Graphic (1 per completed map):** `1200×675` LCK broadcast-style PNG rendered in memory via `@resvg/resvg-js` + Riot Data Dragon icons/team logos (`GAME STATS`: KDA, Gold, Towers, Void Grubs, Heralds, Elemental Drakes, Elders, Barons, Bans; `TOTAL DAMAGE DEALT` opposing bars; `GOLD DIFFERENCE` timeline curve with objective markers and 3rd-party fallback).
2. **Series MVP (`PLAYER OF THE MATCH`) Graphic (end of BO3/BO5 ONLY):** `1200×675` LCK-style PNG rendered **strictly after the full series finishes** (never mid-series), featuring pro player portrait cutout, team logo, IGN, role, series KDA/KP/Avg Damage, and per-game champion splash banners (`GAME 1 - W` … `GAME N`). Uses official broadcast MVP from Leaguepedia when published (`Bin (Chen Ze-Bin)` in BLG vs T1), falling back to a winning-team weighted stats MVP immediately upon series completion.
3. **BO3/BO5 Living Match Card & Ephemeral Reveal:** Posts **one** spoiler-safe card per series in `#general` (or custom LoL channel) and edits it in place after each completed map (`Game 1 Complete` → … → `Final`) using fixed `bestOf`-slot `||...||` padding so 3–0, 3–1, and 3–2 sweeps have identical visual height. Attaches **`Reveal Match Stats & Graphs`** (`lol_reveal:<matchId>`) replying privately (*ephemeral*).
4. **Adaptive 25s Fast Live LoL Polling:** Tightens polling automatically to **25 seconds** whenever a tracked LoL match is `IN_PROGRESS` or `FINAL_PENDING`, polling Riot on every cycle while throttling Leaguepedia active-match polls to a `120s` cooldown to prevent `HTTP 429`.
5. **Scheduled LoL Esports News Digest:** Extends the twice-daily (`09:00` & `21:00` HKT) `#news` digest with `🎮 LOL ESPORTS NEWS • Esports` embeds pulled from free disambiguated Google News RSS and Reddit (`r/leagueoflegends`) RSS, deduplicated in `seen_news_items` with a 24-hour post-match `||spoiler||` shield.
6. **Interactive `/lol` Slash Commands:** `/lol standings [league]`, `/lol schedule [team]`, and `/lol last <team> [game]`.
7. **Multi-Region LoL Expansion:** Expands team catalog (`10 LCK + 10 LPL + 10 LEC + 8 LCS/LTA = 38 LoL teams`; **88** total teams across NBA/EPL/LoL) and official Riot league discovery (`lck`, `lpl`, `lec`, `lcs`, `lta_n`, `first_stand`, `msi`, `worlds`).

---

## Verified Data Sources (2026 Worlds Semifinal BLG vs T1 Reference)

All upstream data fields were verified against live free endpoints using **2026 Worlds Semifinals — Bilibili Gaming vs T1 (`matchId: 115660540726095121`, 2026-11-08, BLG 3–1 T1)**:

| Data Need | Upstream Source | Verified Details |
|---|---|---|
| **Schedule, Games & Player Portraits** | Riot LoL Esports API (`getLeagues`, `getSchedule`, `getEventDetails`, `getTeams`, `getTournamentsForLeague`, `getStandings`) | Live & free. Provides team logos, player portraits (`binary/octet-stream` PNG handled via magic-byte MIME detection in [`lolAssets.ts`](../../src/providers/lol/lolAssets.ts)), game IDs, and regional standings. |
| **Minute-by-Minute Gold & Objectives Timeline** | Riot LiveStats (`feed.lolesports.com/livestats/v1/window/{gameId}?startingTime=...`) | Live & free (timestamps quantized to `10s` boundaries). Sampled across Game 1–4 (`17` / `12` / `14` / `14` frames) with Blue/Red gold, dragons, and barons. |
| **Per-Game Box Scores, Bans & Official MVP** | Leaguepedia Cargo (`MatchSchedule`, `ScoreboardGames`, `ScoreboardPlayers`) | Enforced `>=1.55s` serial pacing. Returns exact durations (`30:25`), `Team1Kills`/`Gold`/`Towers`/`VoidGrubs`/`RiftHeralds`/`Dragons`/`Barons`/`Bans`, per-player `Champion`/`Role`/`Kills`/`Deaths`/`Assists`/`CS`/`Gold`/`DamageToChampions`, and official `MVP: "Bin (Chen Ze-Bin)"`. |
| **Champion Icons & Splash Art** | Riot Data Dragon (`ddragon.leagueoflegends.com`) | Cached in bounded 160-entry LRU map for champion squares (`/img/champion/{Key}.png`) and MVP banners (`/img/champion/splash/{Key}_0.jpg`). |

---

## Implementation Record (`uat`)

All 6 feature branches were implemented, verified (`typecheck`, `lint`, `build`, `npm test` — `30` test files, `85` tests passed), and merged cleanly into `uat`:

| Feature Branch | Key Commits | Merge Commit | Highlights |
|---|---|---|---|
| `features/lol/match-data-and-graphs` | `505c221`, `f221d01` | `b8234a3` | `svgRenderer.ts`, `lolAssets.ts`, `lolSeriesSummary.ts`, `lolCharts.ts`, `lolSeriesFormatter.ts`, `tests/fixtures/lol-worlds-2026-blg-t1.json`, `tests/lolSummaryAndCharts.test.ts` |
| `features/lol/series-living-card` | `347b3c2`, `02b51da` | `c8cbc46` | `formatLolLivingCardEmbed()`, `lolReveal.ts`, `MatchEvaluator` LoL map edits & `FINAL` card update, `getByExternalMatchId()`, `tests/lolLivingCard.test.ts` |
| `features/lol/fast-live-poll` | `b007d19`, `47d1054` | `da3ced6` | `hasLiveLolMatch()` / `hasFastPollMatch()`, `120s` Leaguepedia cooldown in `lolHybridProvider.ts`, `/bot-status` fast indicator update, `tests/lolFastLivePoll.test.ts` |
| `features/lol/news-digest` | `a3f03b7`, `31cf701` | `426c9ef` | `providers/lol/newsProvider.ts`, `lolNewsDigest.ts`, wired into `onNewsDigest` in `src/index.ts`, `preview:lol-news`, `tests/lolNewsDigest.test.ts` |
| `features/lol/commands` | `bb924ff`, `c9a7426` | `17c50b3` | `lolStandings.ts`, `commands/lol.ts` (`/lol standings`, `schedule`, `last`), registered in `client.ts`, `tests/lolCommand.test.ts` |
| `features/lol/multi-region-leagues` | `254d759`, `d84c23b` | `dc26e3e` | `seedCatalog.ts` (`88` teams / `38` LoL across LCK/LPL/LEC/LCS), `teamMapper.ts`, `riotProvider.ts`, `leaguepediaProvider.ts`, `tests/lolMultiRegion.test.ts` |
