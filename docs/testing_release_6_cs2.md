# Sport Reporter — Release 6 Testing Guide: CS2 Esports

* **Author:** Justin_Lau
* **Reference Match:** PGL Major Singapore 2026 Grand Final — **Natus Vincere vs. FURIA** (Dust2.us / HLTV Match ID `2400796`, BO5, `1–3`)
* **Target Branch:** `uat`

Run all automated checks first:

```powershell
npm run typecheck
npm run lint
npm run build
npm test
```

Expected: `typecheck`, `lint`, `build` exit `0`, and all Vitest suites pass (including `tests/cs2SummaryAndCharts.test.ts`, `tests/cs2Provider.test.ts`, `tests/cs2LivingCard.test.ts`, `tests/cs2FastLivePoll.test.ts`, `tests/cs2NewsDigest.test.ts`, `tests/cs2Command.test.ts`, and `tests/cs2MultiCircuit.test.ts`).

---

## Feature 1 — Match Data & Broadcast-Style PNG Graphics (`cs2-graphs`)

1. Run the live dry-run preview against reference match `2400796` (Natus Vincere vs FURIA, PGL Major Singapore 2026 Grand Final):
   ```powershell
   npm run preview:cs2-sample dry-run
   ```
2. Verify JSON output lists:
   * `league: "cs2"`, `author.name: "💥 CS2 Esports • Esports"`, accent color `0xde9b35` (`14588725`).
   * `veto` includes bans/picks/decider (`Anubis`, `Nuke`, `Dust2`, `Ancient`, `Inferno`, `Cache`, `Mirage`).
   * `Maps` shows all 4 played maps with exact CT/T half splits (`Dust2 5–13`, `Ancient 7–13`, `Inferno 13–8`, `Cache 4–13`).
   * `Player of the Match (Series MVP)` shows `molodoy (FUR)`.
   * `charts`: `cs2-map-1.png` through `cs2-map-4.png` plus `cs2-series-mvp.png` (each `> 10 KB`).
3. Optionally run `npm run preview:cs2-sample` (without `dry-run`) to post to your UAT Discord channel and visually inspect:
   * Round timeline (`CT` blue / `T` gold, halftime divider before R13, `E`/`D`/`B`/`T` markers).
   * Side-by-side 5v5 player table with Rating 3.0 coloring, ADR bar, K-D, +/-, and KAST%.
   * Post-series MVP card shows `PLAYER OF THE MATCH`, series stats, and per-map cards.

---

## Feature 2 — Dust2 + Liquipedia Hybrid Provider, Living Match Card & Reveal Button (`cs2-living`)

1. Run pre-game/final preview and Living Match Card preview:
   ```powershell
   npm run preview:cs2 dry-run
   npm run preview:cs2-living dry-run
   ```
2. Verify **zero spoiler leaks**:
   * `title` and `author` contain **no** scores, map winners, or outcome words (`won`, `sweep`, `draw`).
   * Series score, map slots (`Map 1`–`Map 5`), `Latest Map Summary`, and `MVP` are all wrapped inside `||...||`.
   * All 5 `Map N` slots exist with uniform-length spoiler padding (including `Map 5: ||Not played (series concluded)...||`).
3. Post `npm run preview:cs2-living` (without `dry-run`) to your UAT server and click **`Reveal Match Stats & Graphs`**:
   * Verify the reply is **ephemeral** ("Only you can see this").
   * Verify all 4 map PNGs and `cs2-series-mvp.png` attach cleanly (and that mid-series live series omit `cs2-series-mvp.png`).

---

## Feature 3 — Adaptive 25s Fast Live Polling

1. Automated check: `npx vitest run tests/cs2FastLivePoll.test.ts` confirms:
   * `AdaptiveScheduler.getPollingMode()` switches `normal` → `fast-closing` (`25s`) when a tracked CS2 match is `IN_PROGRESS` or `FINAL_PENDING`, and returns to `normal` after `FINAL_SENT`.
   * `cs2HybridProvider` enforces a `120s` cooldown on Liquipedia active-match polls while Dust2.us polls every `25s`, and bypasses the cooldown immediately if Dust2.us fails.
2. Live bot check: During a live tracked CS2 match, run `/bot-status` and verify `Polling Mode` shows:
   `⚡ Fast-Closing / Live (25s — NBA Q4/OT, EPL 75'+, Live LoL/Valorant/CS2)`.

---

## Feature 4 — News Digest & Hourly Confirmed Roster Watch (`cs2-news`, `cs2-roster`)

1. Run live dry-run previews:
   ```powershell
   npm run preview:cs2-news dry-run
   npm run preview:cs2-roster dry-run
   ```
2. Verify:
   * `cs2-news` uses `💥 CS2 ESPORTS NEWS • Esports`, combines HLTV RSS (`[HLTV]`) + Google News RSS (`[News]`), and wraps headlines inside `||...||` when `spoilerShieldActive` is true (24h post-match window) or when scores/result verbs appear.
   * `cs2-roster` includes **only confirmed moves** (speculative headlines like `"Future of FaZe Lineup Uncertain..."` or rumors/questions are suppressed).
   * In live bot operation, when `0` unseen moves exist, the hourly watch posts **nothing** to `#news`.
   * After `3` consecutive upstream failures, `HealthWatchdog` alerts `#health` silently for `cs2-hltv-rss` / `cs2-google-news-rss`.

---

## Feature 5 — Interactive `/cs2` Slash Commands

With the bot running (`npm run build; npm start`) in your UAT Discord server:

1. `/cs2 standings` (try `Global (VRS)`, `Europe (VRS)`, `Americas (VRS)`, `Asia (VRS)`):
   * Verify ephemeral standings table renders top 20 ranked teams with VRS points and as-of date in the footer.
2. `/cs2 schedule` and `/cs2 schedule team:Natus Vincere`:
   * Verify autocomplete returns CS2 teams and upcoming times render as spoiler-free Discord `<t:UNIX:F>` timestamps.
3. `/cs2 last team:Natus Vincere`:
   * Verify ephemeral reply returns all played map PNGs + `cs2-series-mvp.png`.
4. `/cs2 last team:Natus Vincere map:3`:
   * Verify ephemeral reply returns **only** `cs2-map-3.png` with **no** MVP card.

---

## Feature 6 — Multi-Circuit Expansion (40 Global Teams & 8 Circuits)

1. Test `/team add league:CS2 Esports` with autocomplete queries across all 3 regions:
   * **Europe (24):** `NAVI`, `MOUZ`, `VIT`, `TS`/`Spirit`, `FLC`, `G2`, `FaZe`, `VP`, `NiP`, `AST`, `100T`, `BIG`, `FNC`, `B8`, `HERO`, `EF`, `GL`, `SAW`
   * **Americas (10):** `FURIA`, `LGC`, `TL`/`Liquid`, `MIBR`, `M80`, `IMP`, `WC`, `9z`, `COL`, `paiN`
   * **Asia/Oceania (6):** `MongolZ`, `FQ`/`FlyQuest`, `LVG`/`Lynn Vision`, `BC.Game`, `TYLOO`, `CW`
2. Run `/team list` and `/bot-status` to confirm `CS2 Esports` count updates and `cs2-hybrid` appears under **Upstream Feeds**.
3. Run `/team remove` on a test team and verify the audit notice posts cleanly.
