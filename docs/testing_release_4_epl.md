# Release 4 Testing Guide — English Premier League (`uat`)

This runbook verifies all **6 Release 4 EPL features** using **Arsenal 4–1 AFC Bournemouth (Sun 13 Dec 2026, ESPN event `401878746`)** as the reference match alongside live ESPN / RSS preview commands.

---

## Automated Verification Baseline

Run the full quality gate from the repository root (`uat` branch):

```powershell
npm run typecheck; if ($LASTEXITCODE -eq 0) { npm run lint }; if ($LASTEXITCODE -eq 0) { npm run build }; if ($LASTEXITCODE -eq 0) { npm test }
```

Expected: **`38` test files passed, `106` tests passed**.

---

## Feature-by-Feature Testing Using Arsenal 4–1 Bournemouth (`401878746`)

### 1. Match Data Parser & Premier League Dark-Plum PNG Graphics (`features/epl/match-data-and-graphs`)
* **Offline fixture test:**
  ```powershell
  npx vitest run tests/eplSummaryAndCharts.test.ts
  ```
* **Live API JSON dry-run & Discord PNG post:**
  ```powershell
  npm run preview:epl-arsenal dry-run
  # Post live embed + epl-match-overview.png & epl-match-stats.png to your Discord channel:
  npm run preview:epl-arsenal
  ```
* **What to check in Discord:**
  * Score header shows **Arsenal `4 - 1` AFC Bournemouth** (`HT 1 - 1`), scorers (`Havertz 9' (Pen)`, `Ødegaard 52' (Pen), 75'`, `Guimarães 56'` vs `Hill 32'`), Emirates Stadium, Momentum diverging chart (`KO` — `HT` — `FT`) with 5 goal markers, Possession bar (`53.9%` vs `46.1%`), and `Top Stats` + `2×2` categorized cards (`Attack`, `Possession & Passing`, `Defence`, `Discipline`) with leading-side vertical edge indicators.

---

### 2. Halftime & Full-Time Living Match Card + Ephemeral Reveal (`features/epl/living-match-card`)
* **Offline HT → Final + Reveal test:**
  ```powershell
  npx vitest run tests/eplLivingCard.test.ts
  ```
* **Live Living Card preview (`401878746`):**
  ```powershell
  npm run preview:epl-living dry-run
  # Post Living Match Card + "Reveal Match Stats & Graphs" button to Discord:
  npm run preview:epl-living
  ```
* **Interactive check in Discord:** Ensure the running bot (`npm start` or `npm run dev`) is online, then click **Reveal Match Stats & Graphs** on the posted card to receive the private (*ephemeral*) match breakdown + both dark-plum PNG graphics.

---

### 3. Adaptive 25s Fast-Closing Match Polling (`features/epl/fast-closing-poll`)
* **Offline clock/state transition test:**
  ```powershell
  npx vitest run tests/eplFastClosingPoll.test.ts
  ```
* **Live runtime check:** During minutes `75'+`, `90'+`, cup extra time, or `FINAL_PENDING` of any followed EPL club's match, run `/bot-status` in Discord and verify `Polling Mode` switches from `Normal (2.5m)` to `Fast-Closing (25s)`.

---

### 4. Chunked EPL News Digest & Hourly Confirmed Transfer Watch (`features/epl/news-and-transfers`)
* **Offline filter, 429 health alert, dedup & chunking test:**
  ```powershell
  npx vitest run tests/eplNewsAndTransfers.test.ts
  ```
* **Live feed previews:**
  ```powershell
  npm run preview:epl-news dry-run
  npm run preview:epl-transfers dry-run
  ```
  Append no `dry-run` (`npm run preview:epl-news` / `npm run preview:epl-transfers`) to post live embeds into your configured Discord news channel (`#news`).

---

### 5. Interactive `/epl` Slash Commands (`features/epl/commands`)
* **Offline command & 20-club standings test:**
  ```powershell
  npx vitest run tests/eplCommand.test.ts
  ```
* **Live Discord slash command checks (with `npm start` or `npm run dev` running):**
  1. `/epl standings` — displays all 20 clubs cleanly across `Positions 1–10` and `Positions 11–20`.
  2. `/epl schedule team:Arsenal` — displays upcoming matches with zero spoilers.
  3. `/epl last team:Arsenal` — replies ephemerally with Arsenal's most recent completed match embed + both dark-plum PNG graphics.

---

### 6. UCL, FA Cup & Carabao Cup Tracking (`features/epl/cup-competitions`)
* **Offline multi-competition & error-isolation test:**
  ```powershell
  npx vitest run tests/eplCupCompetitions.test.ts tests/espnEplProvider.test.ts
  ```
* **Live schedule verification:** Follow an EPL club playing midweek UCL/FA Cup/Carabao Cup ties (`/team add league:epl team:Arsenal`) and run `/epl schedule team:Arsenal` to confirm cup fixtures appear labeled `[UEFA Champions League]`, `[FA Cup]`, or `[Carabao Cup]` alongside `[English Premier League]`.
