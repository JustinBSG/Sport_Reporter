# Sport Reporter — Release 6 Design: CS2 Esports Deep Dive

* **Author:** Justin_Lau
* **Status:** Implemented & Verified on `uat` (`features/cs2/*` merged)
* **Date:** 2026-12-21
* **Target Release:** Next minor release (`v2.4.0`)

---

## Overview

Building on NBA (`v2.0.0`), LoL Esports (`v2.1.0`), English Premier League (`v2.2.0`), and Valorant VCT (`v2.3.0`), **Release 6** adds full **CS2 Esports** coverage across 6 feature branches off `uat` (`78c2a9f`):

1. **Match Data & Broadcast-Style PNG Graphics (`features/cs2/match-data-and-graphs`):**
   * [`src/providers/cs2/cs2SeriesSummary.ts`](../../src/providers/cs2/cs2SeriesSummary.ts) parses Dust2.us (HLTV-backed mirror) match pages: map veto, per-map scores, CT/T half splits, round-by-round win timeline (`ct_win`/`t_win`/`bomb_defused`/`bomb_exploded`/`stopwatch`), and both `.match-result-table` 5-player tables with Rating 3.0, ADR, K-D, +/-, and KAST%.
   * [`src/core/cs2Charts.ts`](../../src/core/cs2Charts.ts) renders `1200×675` dark tactical slate PNGs in memory via `@resvg/resvg-js` with CT Steel Blue (`#38BDF8`) vs T Amber Gold (`#F59E0B`), subtle per-map color tints, and SVG/PNG team logo caching via [`cs2Assets.ts`](../../src/providers/cs2/cs2Assets.ts) (8 MiB / 160-entry LRU with clean monogram fallback): 1 **Per-Map Data Graphic** per completed map and 1 post-series-only **`PLAYER OF THE MATCH` MVP Card** (strictly `null` mid-series).
2. **Dust2.us + Liquipedia Hybrid Provider, Living Match Card & Ephemeral Reveal (`features/cs2/series-living-card`):**
   * [`src/providers/cs2/cs2HybridProvider.ts`](../../src/providers/cs2/cs2HybridProvider.ts) merges Dust2.us (`cs2-dust2`, priority) with Liquipedia Counter-Strike (`cs2-liquipedia`, `>=2s` serial pacing), Valve VRS 5-player roster fallback, and automatic 3-failure failover.
   * [`formatCs2LivingCardEmbed`](../../src/core/spoilerFormatter.ts) edits **one** spoiler-safe card per series in place as maps finish (`Map 1 Complete` → … → `Final`) with uniform-length `bestOf`-slot `||...||` padding and an ephemeral **`Reveal Match Stats & Graphs`** button ([`cs2Reveal.ts`](../../src/discord/interactions/cs2Reveal.ts)) backed by the shared 60s / 8 MiB / 10-entry Reveal cache.
3. **Adaptive 25s Fast Live Polling (`features/cs2/fast-live-poll`):**
   * `hasLiveCs2Match()` in [`matchEvaluator.ts`](../../src/core/matchEvaluator.ts) switches `AdaptiveScheduler` to **`25s`** polling while a tracked CS2 match is `IN_PROGRESS` or `FINAL_PENDING`. Dust2.us polls every 25s while Liquipedia active-match polls respect a **`120s` cooldown** (bypassed immediately if Dust2.us fails).
4. **CS2 News Digest & Hourly Confirmed Roster Watch (`features/cs2/news-and-roster-moves`):**
   * Uses official **HLTV RSS** (fetched once per batch with boundary/case-safe team matching) + disambiguated **Google News RSS** ([`providers/cs2/newsProvider.ts`](../../src/providers/cs2/newsProvider.ts), zero discontinued Reddit RSS) with `HealthWatchdog` tracking for `cs2-hltv-rss` and `cs2-google-news-rss`.
   * Twice-daily digest (`09:00` & `21:00` HKT) with chunked `(cont.)` fields (`MAX_ITEMS_PER_TEAM = 5`), 24h post-match spoiler shield, and 7-day freshness / 30-day multi-key dedup; hourly confirmed roster watch strictly rejects speculation/rumors (`uncertain`, `future of`, `reportedly`, `eyeing`, `?`, etc.) and posts nothing when `0` unseen moves exist.
5. **Interactive `/cs2` Slash Commands (`features/cs2/commands`):**
   * `/cs2 standings [region]` (`Global (VRS)`, `Europe (VRS)`, `Americas (VRS)`, `Asia (VRS)`) — fetches official Valve Regional Standings Markdown from GitHub with 6h in-memory caching.
   * `/cs2 schedule [team]` — spoiler-free upcoming matches via shared [`sport.ts`](../../src/discord/commands/sport.ts) helper.
   * `/cs2 last <team> [map]` — ephemeral per-map graphics + post-series MVP (or single-map filter when `map` is provided).
6. **Multi-Circuit Expansion (`features/cs2/multi-circuit`):**
   * Expands [`seedCatalog.ts`](../../src/data/seedCatalog.ts) and [`teamMapper.ts`](../../src/providers/cs2/teamMapper.ts) to **40 global CS2 teams** (24 Europe, 10 Americas, 6 Asia/Oceania; **176** total catalog teams) and tags matches with canonical circuit slugs across all 8 circuits (`major`, `iem`, `esl_pro_league`, `blast`, `pgl`, `ewc`, `starladder`, `fissure`).

---

## Verified Free Upstream Data Sources ($0 Data Budget)

| Data Need | Endpoint | Verified Notes |
| :--- | :--- | :--- |
| **Global Schedule, Results, Match Pages, Veto, Stats & Round Timeline** | `https://www.dust2.us/{matches,results}?filter=all`, `/matches/<id>/match` | Live & free HLTV-backed mirror (zero Cloudflare block). Supports Rating 3.0, ADR, KAST%, K-D, CT/T halves, and SVG team logos. |
| **Cross-Circuit Schedule Fallback** | `https://liquipedia.net/counterstrike/api.php?action=parse&page=Liquipedia:Matches` | Polite `User-Agent`, `Accept-Encoding: gzip`, `>=2s` serial pacing, and `120s` active-poll cooldown. |
| **Official Standings & 5-Player Roster Fallback** | `https://api.github.com/repos/ValveSoftware/counter-strike_regional_standings/contents/live/<year>` | Official Valve VRS Markdown (`global`, `europe`, `americas`, `asia`). Cached 6h in memory to stay well within GitHub's 60 req/hr limit. |
| **News & Confirmed Roster Watch** | `https://www.hltv.org/rss/news` + Google News RSS | Official HLTV RSS fetched once per batch + disambiguated Google News RSS. Zero discontinued Reddit RSS. |

---

## Branding

| Field | Value |
| :--- | :--- |
| Emoji & Sport | `💥 CS2 Esports • Esports` |
| News Author | `💥 CS2 ESPORTS NEWS • Esports` |
| Accent Color | `#DE9B35` (`0xde9b35`) |
| Chart Palette | Dark tactical slate `#0D131A`, CT Steel Blue `#38BDF8`, T Amber Gold `#F59E0B`, CS2 Gold `#DE9B35` |
