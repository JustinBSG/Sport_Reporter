# Release 5 Testing Guide — Valorant Esports (VCT)

Step-by-step verification checklist for all 6 Valorant features merged into `uat`.

---

## Automated Verification (All Features)

```powershell
npm run typecheck
npm run lint
npm run build
npm test
```

Expected: zero TypeScript, ESLint, or build errors, and all Vitest suites passing (including `tests/valorantSummaryAndCharts.test.ts`, `tests/valorantProvider.test.ts`, `tests/valorantLivingCard.test.ts`, `tests/valorantFastLivePoll.test.ts`, `tests/valorantNewsDigest.test.ts`, `tests/valorantCommand.test.ts`, and `tests/valorantMultiRegion.test.ts`).

---

## Feature 1 — Match Data & Broadcast-Style PNG Graphics (`valorant-graphs`)

1. Run the live dry-run preview against reference VLR match `803557` (100 Thieves vs FNATIC, SEN City Classic 2026 GF):
   ```powershell
   npm run preview:valorant-sample dry-run
   ```
2. Verify JSON output lists:
   * `league: "valorant"`, `author.name: "🎯 Valorant Esports • Esports"`, accent color `0xff4655`.
   * `charts`: `valorant-map-1.png`, `valorant-map-2.png`, and `valorant-series-mvp.png` (each `> 10 KB`).
   * Embed includes `Maps`, `Top Performers`, and `Player of the Match (Series MVP)`.
3. Optionally post to your UAT Discord channel (without `dry-run`) to visually inspect:
   * Round timeline (`ATK` red / `DEF` teal, halftime divider after R12, `E`/`D`/`B`/`T` markers).
   * 5v5 player table with Agent icons, Rating 2.0, ACS bar, K/D/A, KAST%, ADR, HS%, FK/FD.
   * Post-series MVP card shows `PLAYER OF THE MATCH`, series stats, and per-map Agent cards.

---

## Feature 2 — Riot + VLR Hybrid Provider, Living Match Card & Reveal Button (`valorant-living`)

1. Run pre-game + final result preview and Living Match Card preview:
   ```powershell
   npm run preview:valorant dry-run
   npm run preview:valorant-living dry-run
   ```
2. Verify **zero spoiler leaks**:
   * `title` and `author` contain **no** scores, map winners, or outcome words (`won`, `sweep`, `draw`).
   * Series score, map slots (`Map 1`–`Map 3`), `Latest Map Summary`, and `MVP` are all wrapped inside `||...||`.
   * All `Map N` slots exist with uniform-length spoiler padding.
3. Post `npm run preview:valorant-living` (without `dry-run`) to your UAT server and click **`Reveal Match Stats & Graphs`**:
   * Verify the reply is **ephemeral** ("Only you can see this").
   * Verify all map PNGs and `valorant-series-mvp.png` attach cleanly (MVP card is omitted for live/incomplete series).

---

## Feature 3 — Adaptive 25s Fast Live Polling

1. Automated check: `npx vitest run tests/valorantFastLivePoll.test.ts` confirms:
   * `AdaptiveScheduler.getPollingMode()` switches `normal` → `fast-closing` (`25s`) when a tracked Valorant match is `IN_PROGRESS` or `FINAL_PENDING`, and returns to `normal` after `FINAL_SENT`.
   * `valorantHybridProvider` enforces a `120s` cooldown on VLR active-match polls while Riot polls every `25s`, and bypasses the cooldown immediately if Riot fails over.
2. Live bot check: During a live tracked Valorant match, run `/bot-status` and verify `Polling Mode` shows:
   `⚡ Fast-Closing / Live (25s — NBA Q4/OT, EPL 75'+, Live LoL/Valorant)`.

---

## Feature 4 — News Digest & Hourly Confirmed Roster Watch (`valorant-news`, `valorant-roster`)

1. Run live dry-run previews:
   ```powershell
   npm run preview:valorant-news dry-run
   npm run preview:valorant-roster dry-run
   ```
2. Verify:
   * `valorant-news` uses `🎯 VALORANT ESPORTS NEWS • Esports`, Google News RSS (`[News]`), and wraps headlines inside `||...||` when `spoilerShieldActive` is true (24h post-match window) or when scores/result verbs appear.
   * `valorant-roster` includes **only confirmed moves** (no rumors/questions/leaks).
   * In live bot operation, when `0` unseen moves exist, the hourly watch posts **nothing** to `#news`.
   * After `3` consecutive `HTTP 404`/upstream failures, `HealthWatchdog` alerts `#health` silently for `valorant-google-news-rss`.

---

## Feature 5 — Interactive `/valorant` Slash Commands

With the bot running (`npm run build; npm start`) in your UAT Discord server:

1. `/valorant standings` (try `VCT Pacific`, `VCT Americas`, `VCT EMEA`, `VCT CN`, `Masters`, `Champions`):
   * Verify ephemeral standings table renders **real team rows** (not `TBD`-only upcoming 2027 Kickoff rows).
2. `/valorant schedule` and `/valorant schedule team:Paper Rex`:
   * Verify autocomplete returns Valorant orgs and upcoming times render as spoiler-free Discord `<t:UNIX:F>` timestamps.
3. `/valorant last team:100 Thieves`:
   * Verify ephemeral reply returns all played map PNGs + `valorant-series-mvp.png`.
4. `/valorant last team:100 Thieves map:1`:
   * Verify ephemeral reply returns **only** `valorant-map-1.png` with **no** MVP card.

---

## Feature 6 — Multi-Region VCT Expansion (48 Partnered Teams)

1. Test `/team add league:Valorant Esports` with autocomplete queries across all 4 regions:
   * **Americas:** `100T`, `SEN`, `LOUD`, `LEV`, `KRÜ`, `2G`
   * **EMEA:** `FNC`, `TH`, `TL`, `KC`, `NAVI`, `M8`
   * **Pacific:** `PRX`, `T1`, `GEN`, `DRX`/`KRX`, `ZETA`, `RRQ`
   * **CN:** `EDG`, `BLG`, `FPX`, `TE`, `WOL`, `XLG`
2. Run `/team list` and `/bot-status` to confirm `Valorant Esports` count updates and `valorant-hybrid` appears under **Upstream Feeds**.
3. Run `/team remove` on a test team and verify the audit notice posts cleanly.
