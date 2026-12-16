# Release 3 Testing Guide — LoL Esports (`v3.0.0` on `uat`)

This runbook walks through verifying all **6 Release 3 LoL Esports features** using the **2026 Worlds Semifinals — Bilibili Gaming (BLG) vs T1** match (`matchId: 115660540726095121`, final score **BLG 3–1 T1**, Official MVP: **Bin**) both via automated offline/fixture tests and live Discord previews.

---

## Automated Verification Baseline

Run the full quality gate from the repository root (`uat` branch):

```powershell
npm run typecheck; if ($LASTEXITCODE -eq 0) { npm run lint }; if ($LASTEXITCODE -eq 0) { npm run build }; if ($LASTEXITCODE -eq 0) { npm test }
```

Expected: **`30` test files passed, `85` tests passed**.

---

## Feature-by-Feature Testing Using 2026 Worlds Semifinal (`BLG vs T1`)

### 1. Feature: Match Data Parser & LCK-Style PNG Graphics (`features/lol/match-data-and-graphs`)

* **Automated test (uses `tests/fixtures/lol-worlds-2026-blg-t1.json`):**
  ```powershell
  npx vitest run tests/lolSummaryAndCharts.test.ts
  ```
  *Verifies:*
  * Parses all **4 maps**, **40 player rows**, bans, Void Grubs, Heralds, Elemental Drakes, Elders, Barons, and LiveStats gold curves (`BLG 3–1 T1`, official MVP `Bin`).
  * Confirms **mid-series incomplete state returns `mvp === null` and `renderLolSeriesMvpCardPng === null`** (only Per-Game Data Graphics generate mid-series).
  * Renders valid PNGs for Games 1–4 plus the post-series `PLAYER OF THE MATCH` card.

* **Live API & Data Dragon preview (JSON dry-run or live Discord post):**
  ```powershell
  npm run preview:lol-worlds dry-run
  # Post real Games 1–4 PNGs + Bin MVP PNG into your Discord #general channel:
  npm run preview:lol-worlds
  ```
  *Visual checks in Discord:*
  * Each of the 4 game images (`lol-game-1.png` … `lol-game-4.png`) matches the LCK scoreboard, `GAME STATS`, `TOTAL DAMAGE DEALT` bars, champion/ban icons, and `GOLD DIFFERENCE` curve with zero MVP card attached mid-game.
  * The 5th image (`lol-series-mvp.png`) renders `PLAYER OF THE MATCH`, Bin's pro portrait cutout, `13/9/26 KDA`, `KP 57%`, and all 4 champion splash banners (`K'Sante`, `Camille`, `Gnar`, `Renekton`).

---

### 2. Feature: BO3 / BO5 Living Match Card & Ephemeral Reveal (`features/lol/series-living-card`)

* **Automated test (simulates Game 1 -> Game 2 -> Final edits on BLG vs T1):**
  ```powershell
  npx vitest run tests/lolLivingCard.test.ts
  ```
  *Verifies:*
  * Initial Game 1 card and Game 2 / Final updates edit the **same** Discord message ID (`msg-living-lol-1`).
  * Card height stays uniform across 5 map lines (`Game 1` .. `Game 5`) with all winners and scores strictly inside `||...||` (`assertNoSpoilerLeak`).
  * Clicking **`Reveal Match Stats & Graphs`** mid-series returns `['lol-game-1.png', 'lol-game-2.png']` **without** an MVP PNG; clicking it after `Final` returns `lol-game-1.png`…`lol-game-4.png` + `lol-series-mvp.png` ephemerally.

* **Live Discord card & button check:**
  ```powershell
  npm run preview:lol-living dry-run
  # Post clickable Living Match Card with Reveal button into Discord (requires `npm run dev` / `npm start` running to handle button click):
  npm run preview:lol-living
  ```
  Click **`Reveal Match Stats & Graphs`** in Discord and verify an **ephemeral** reply appears only to you containing the series stats embed + all 4 game graphics + Bin's `PLAYER OF THE MATCH` card.

---

### 3. Feature: Adaptive 25s Fast Live LoL Polling (`features/lol/fast-live-poll`)

* **Automated test:**
  ```powershell
  npx vitest run tests/lolFastLivePoll.test.ts
  ```
  *Verifies:*
  * Scheduler switches to `fast-closing` (`25s`) when BLG vs T1 enters `IN_PROGRESS` or `FINAL_PENDING` and returns to `normal` (`2.5m`) after `FINAL_SENT`.
  * Hybrid provider polls Riot on every 25s cycle while throttling Leaguepedia active polls to the `120s` cooldown.
* **In Discord (`/bot-status`):** While any followed LoL match is live, `/bot-status` displays `Polling Mode: ⚡ Fast-Closing / Live (25s — NBA Q4/OT or Live LoL)`.

---

### 4. Feature: Scheduled LoL News Digest (`features/lol/news-digest`)

* **Automated test:**
  ```powershell
  npx vitest run tests/lolNewsDigest.test.ts
  ```
  *Verifies:* Disambiguated Google News RSS + Reddit `r/leagueoflegends` search queries, `seen_news_items` deduplication, `#news` routing (`🎮 LOL ESPORTS NEWS • Esports`), and 24-hour + explicit score spoiler shielding (`||BLG defeats T1 3-1 post match thread||`).

* **Live RSS preview:**
  ```powershell
  npm run preview:lol-news dry-run
  # Post live T1 news digest into Discord #news:
  npm run preview:lol-news
  ```

---

### 5. Feature: Interactive `/lol` Slash Commands (`features/lol/commands`)

* **Automated test:**
  ```powershell
  npx vitest run tests/lolCommand.test.ts tests/smoke.test.ts
  ```
  *Verifies:* `/lol standings`, `/lol schedule`, `/lol last team:t1` (returns 5 PNGs including MVP), and `/lol last team:t1 game:1` (returns only `lol-game-1.png` with **no** MVP card).

* **In Discord (with bot running locally via `npm run dev` or `npm start`):**
  1. `/lol standings league:LCK` (or `LPL` / `LEC` / `LCS`) — confirm ephemeral standings table with `WIN%`.
  2. `/lol schedule team:T1` — confirm upcoming spoiler-free schedule with local timestamps.
  3. `/lol last team:T1` (or `team:Bilibili Gaming`) — confirm ephemeral full series breakdown + per-game PNGs + Series MVP PNG.
  4. `/lol last team:Bilibili Gaming game:1` — confirm ephemeral reply shows **only** Game 1 data graphic (no MVP card).

---

### 6. Feature: Multi-Region LoL Expansion (`features/lol/multi-region-leagues`)

* **Automated test:**
  ```powershell
  npx vitest run tests/subscriptions.test.ts tests/lolMultiRegion.test.ts
  ```
  *Verifies:* **88** total seeded catalog teams (**38** LoL teams across LCK, LPL, LEC, LCS/LTA), bidirectional alias resolution (`BLG`, `TES`, `G2`, `FNC`, `TL`, `T1`), and Riot schedule discovery across `lck`, `lpl`, `lec`, `lcs`, `lta_n`, `first_stand`, `msi`, `worlds`.

* **In Discord (`/team add`):**
  * Run `/team add league:LoL Esports team:BLG` (LPL), `/team add league:LoL Esports team:T1` (LCK), `/team add league:LoL Esports team:G2` (LEC), and `/team add league:LoL Esports team:TL` (LCS), then `/team list` to confirm all 4 regions resolve and persist cleanly.
