# Sport Reporter Discord Bot

A private Discord bot for a small server (~10 friends) that tracks **NBA**, **English Premier League**, and **LoL Esports (LCK and year-round pro tournaments)** with pre-game roster alerts and spoiler-hidden final results.

---

## Step-by-Step: Add the Bot to Your Private Discord Server (Feature 1)

Follow these steps in order to create your bot account in Discord, invite it to your private server, and verify Feature 1 locally.

### 1. Create the Bot in the Discord Developer Portal

1. Open the [Discord Developer Portal](https://discord.com/developers/applications) and sign in.
2. Click **New Application** (top right), name it `Sport Reporter`, accept the terms, and click **Create**.
3. On **General Information**, find **Application ID**, click **Copy**, and save it—this is your `DISCORD_CLIENT_ID`.
4. In the left sidebar, click **Bot**:
   * (Optional) Upload an avatar and uncheck **Public Bot** so nobody outside your account can invite it to other servers.
   * Under **Token**, click **Reset Token** (confirm if asked), click **Copy**, and save it somewhere private—this is your `DISCORD_BOT_TOKEN`. **Never share or commit this token to Git.**
   * Scroll down to **Privileged Gateway Intents** (`Presence Intent`, `Server Members Intent`, `Message Content Intent`). Leave **all three turned OFF**—Sport Reporter only uses slash commands and never reads your private chat messages.
   * Click **Save Changes** if prompted.

### 2. Copy Your Private Server ID (and Your User ID)

1. Open the Discord desktop or web app.
2. Go to **User Settings** (gear icon) → **Advanced** → turn **Developer Mode** **ON**.
3. Close settings. Right-click your private Discord server's icon in the left sidebar → click **Copy Server ID** → save this as `DISCORD_GUILD_ID`.
4. (Optional) Right-click your own username/profile → click **Copy User ID** → save this as `OWNER_DISCORD_ID`.

### 3. Invite the Bot to Your Private Server

1. Back in the [Discord Developer Portal](https://discord.com/developers/applications), open your **Sport Reporter** app.
2. In the left sidebar, click **OAuth2** → **URL Generator**.
3. Under **Scopes**, check both:
   * `bot`
   * `applications.commands` *(required so `/channel` slash commands appear)*
4. Under **Bot Permissions** (appears below once `bot` is checked), select:
   * `View Channels`
   * `Send Messages`
   * `Embed Links`
   * `Manage Channels` *(recommended so the bot can automatically create `#sport-reporter` on join; if you skip this, create or pick a channel yourself and run `/channel set`)*
5. Scroll to the bottom, copy the **Generated URL**, paste it into your browser, select your private Discord server, and click **Authorize**.

### 4. Configure `.env` and Run Feature 1 Locally

In PowerShell inside the project folder (`f:\Program\Sport_Reporter`):

1. Install dependencies (skip if already installed):
   ```powershell
   npm install
   ```
2. Create your local `.env` file from the template:
   ```powershell
   Copy-Item .env.example .env
   ```
3. Open `.env` and fill in the values from Steps 1 and 2:
   ```dotenv
   DISCORD_BOT_TOKEN=paste_your_bot_token_here
   DISCORD_CLIENT_ID=paste_your_application_id_here
   DISCORD_GUILD_ID=paste_your_server_id_here
   OWNER_DISCORD_ID=paste_your_user_id_here
   DATA_DIR=./data
   LOG_LEVEL=info
   ```
4. Build and start the bot:
   ```powershell
   npm run build
   npm start
   ```
   *(Or run `npm run dev` while testing.)*

You should see structured JSON logs confirming `"Connected to Discord"`, `"Synced guild slash commands"`, and `"Created #sport-reporter channel"` (or `"Linked existing #sport-reporter channel"`).

### 5. Verify Feature 1 Inside Your Discord Server

1. **Check auto-onboarding:** Open your server—you should see `#sport-reporter` with a welcome card listing the commands.
2. **Check current routes:** Run `/channel show` in any channel.
3. **Test per-league routing:** Create or pick another channel (for example `#nba`), ensure the bot can view/post there, and run `/channel set channel:#nba league:NBA`. Confirm the bot posts an audit confirmation naming you.
4. **Test permission safety:** Try `/channel set` pointing to a private channel where the bot has no `Send Messages` permission—the bot should refuse cleanly with an error listing the missing permission without changing saved settings.
5. **Test persistence across restarts:** Stop the bot with `Ctrl+C`, start it again (`npm start`), and run `/channel show`. Your saved channel settings should still be there (stored in `./data/sport_reporter.db`).
6. **Test reset:** Run `/channel reset league:NBA` to route NBA back to `#sport-reporter`.

### 6. Verify Feature 2: Team Subscriptions Inside Your Discord Server

Rebuild and start the bot (`npm run build` then `npm start`) so it syncs the 60 seeded teams (30 NBA, 20 English Premier League, 10 LCK) and registers the `/team` slash commands:

1. **Test `/team add` with autocomplete aliases:**
   * Type `/team add league:NBA team:LAL` → pick **Los Angeles Lakers** from the autocomplete list.
   * Type `/team add league:English Premier League team:Man Utd` → pick **Manchester United**.
   * Type `/team add league:LoL Esports team:T1` → pick **T1** (also works with `HLE`, `GEN`, `Arsenal`, etc.).
   * Confirm the bot posts a visible notice in the channel naming you after each addition.
2. **Test duplicate protection:** Run `/team add league:LoL Esports team:T1` again. The bot should reply privately (*ephemeral*) stating T1 is already followed and who originally added it.
3. **Test `/team list`:**
   * Run `/team list` with no filter → confirms all followed teams grouped by league, showing who added each team and which Discord channel receives updates.
   * Run `/team list league:NBA` → filters down to NBA teams only.
4. **Test `/team remove` (self-removal & cross-user safeguard):**
   * Remove a team you added yourself (e.g., `/team remove league:NBA team:Lakers`) → removes immediately with a public notice.
   * *(Optional two-user test)* Have a friend in the server run `/team remove` on a team *you* added → the bot should show private **Confirm Remove** / **Cancel** buttons first before deleting, then post a public notice if confirmed.
5. **Test persistence across restarts:** Press `Ctrl+C`, run `npm start` again, and run `/team list`—your followed teams remain saved in `./data/sport_reporter.db`.

### 7. Verify Feature 3: NBA Match Reporting (Pre-Game Roster & Spoiler-Safe Result)

You can test the exact Discord alert formatting **immediately** against live ESPN API data and also run live polling:

1. **Visual Discord Check (Desktop & Mobile):**
   Make sure the bot (`npm start`) has run at least once so a default channel is saved in `./data/sport_reporter.db`, then run in another terminal (works cleanly even while `npm start` is running):
   ```powershell
   npm run preview:nba
   ```
   This fetches the latest live NBA game data from ESPN, prints the embed JSON, checks `SpoilerSafeFormatter`, and posts both NBA cards (Starting 5 + spoiler-hidden final result) directly to your configured NBA/default channel. Check both **Discord Desktop** and **Discord Mobile** to verify the card title/color stay neutral and the score stays hidden until tapped.
2. **Offline / No-Discord Dry-Run Check (Live API Fetch, No Discord Post):**
   ```powershell
   npm run preview:nba dry-run
   ```
   Fetches live ESPN NBA data and confirms `SpoilerSafeFormatter` + `assertNoSpoilerLeak` without posting to Discord.
3. **Live NBA Match Tracking:**
   * Follow at least one NBA team playing today (`/team add league:NBA team:Lakers`).
   * Start the bot (`npm run build` then `npm start`). Logs show `"Synced upcoming league schedule"` on startup, then poll every 2.5 minutes only inside active game windows (`T-75m` through match end).
   * You receive a Starting 5 pre-game alert (or an *Expected / Active Roster* fallback at `T-15m` if ESPN has not confirmed starters yet) and a spoiler-hidden final result within 5–10 minutes after `STATUS_FINAL` settles across 2 polls.

### 8. Verify Feature 4: English Premier League Reporting (Starting XI & Draw-Safe Results)

1. **Visual Discord Check (Desktop & Mobile):**
   ```powershell
   npm run preview:epl
   ```
   Fetches live English Premier League match/lineup data from ESPN and posts Starting XI (with formations such as `4-3-3` / `4-2-3-1`) and spoiler-hidden final result (`||Draw — ...||` / `||Winner: ...||`) cards directly to your configured EPL/default channel (even while `npm start` is running). Inspect both on Desktop and Mobile.
2. **No-Discord Dry-Run Check (Live API Fetch, No Discord Post):**
   ```powershell
   npm run preview:epl dry-run
   ```
   Confirms `SpoilerSafeFormatter` and `assertNoSpoilerLeak` without posting to Discord.
3. **Live Premier League Matchday Tracking:**
   * Follow one or more Premier League clubs (`/team add league:English Premier League team:Arsenal`).
   * Start the bot (`npm run build` then `npm start`). The bot polls inside active match windows (`T-75m` to full time), posts the Confirmed Starting XI ~60–75 minutes before kickoff (or a `T-15m` fallback reminder if unavailable), ignores halftime/stoppage time, and sends the spoiler-hidden final score within 5–10 minutes after `STATUS_FULL_TIME` settles across 2 polls.

### 9. Verify Feature 5: Official LoL Esports Reporting (LCK, First Stand, MSI, Worlds)

1. **API Key Setup (`LOL_ESPORTS_API_KEY` — Nothing Required to Start):**
   * **No Riot Developer signup or paid API key is needed.** Riot's public `lolesports.com` client web key is already built in as a default fallback, so Feature 5 works immediately out of the box.
   * Leave `LOL_ESPORTS_API_KEY=` blank in `.env` (and Railway Variables) unless Riot rotates the web key later.
   * **If Riot ever rotates the key** (errors like `HTTP 401`/`403` from `lol-riot`):
     1. Open `https://lolesports.com/schedule` in Chrome/Edge → press `F12` → **Network** tab → filter by `getLeagues`.
     2. Click the request → **Headers** → copy the `x-api-key` value.
     3. Paste it into `LOL_ESPORTS_API_KEY=...` in `.env` (local) or Railway's **Variables** tab and restart—no code edit required.
2. **Visual Discord Check (Desktop & Mobile):**
   ```powershell
   npm run preview:lol
   ```
   Fetches live Riot LoL Esports schedule/results (and Leaguepedia tournament rosters) and posts LCK pre-game lineup and BO3/BO5 spoiler-safe final result (`||Winner: ...||`) cards directly to your configured LoL/default channel (even while `npm start` runs). Use `npm run preview:lol dry-run` to inspect JSON output without posting to Discord, or `npm run preview:worlds` (`npm run preview:worlds dry-run`) to preview live 2026 Worlds Semifinals cards (`BILIBILI GAMING 3 - 1 T1`).
3. **Live LoL Match Tracking:**
   * Follow LCK teams (`/team add league:LoL Esports team:T1`, `GEN`, `HLE`, `KRX`, `DNS`, `BRO`, etc.).
   * Start the bot (`npm run build` then `npm start`). The bot automatically discovers **LCK**, **First Stand**, **MSI**, and **Worlds**, posts the Expected Active Squad at `T-30m`, and posts the spoiler-hidden series score after 2 consecutive `completed` polls.

### 10. Verify Feature 6: Third-Party LoL Tournaments & Automatic Failover

1. **API Key Setup (Nothing Required — Optional Bot Login Only):**
   * **No API key or signup is required.** Leaguepedia's public MediaWiki Cargo API (`lol.fandom.com/api.php`) is free and unauthenticated, and the bot paces Cargo calls serially (`>= 1.5s` apart).
   * Leave `LEAGUEPEDIA_BOT_USER=` and `LEAGUEPEDIA_BOT_PASS=` blank in `.env` (and Railway Variables).
   * **Only if you encounter `HTTP 429` rate limits** during heavy tournament days:
     1. Register a free Fandom account and open `https://lol.fandom.com/wiki/Special:BotPasswords`.
     2. Create a read-only bot password (`Username@BotName` + generated password).
     3. Paste them into `LEAGUEPEDIA_BOT_USER=` and `LEAGUEPEDIA_BOT_PASS=` in `.env` (local) or Railway's **Variables** tab.
2. **Visual Discord Check (Desktop & Mobile):**
   ```powershell
   npm run preview:ewc
   ```
   Fetches live **Esports World Cup** match/roster data from Leaguepedia and posts the pre-game roster and spoiler-hidden final result cards to your configured LoL/default Discord channel (use `npm run preview:ewc dry-run` for JSON output without Discord).
3. **Automatic Cross-Source Deduplication & Riot Failover:**
   * The `lol-hybrid` provider polls both official Riot (`lol-riot`) and Leaguepedia (`lol-leaguepedia`), prioritizing Riot on overlapping official LCK/First Stand/MSI/Worlds matches while adding third-party events (EWC, KeSPA Cup, Red Bull, etc.).
   * If Riot fails `3` consecutive polls, LoL coverage automatically fails over to Leaguepedia (schedules, active matches, and `TournamentRosters`), and resumes dual-source priority automatically once Riot recovers.

### 11. Verify Feature 7: Feed Health Watchdog & `/bot-status`

1. **Configure a dedicated health alert channel (recommended):**
   * Run `/channel health channel:#bot-health` in Discord. The bot checks `View Channel`, `Send Messages`, and `Embed Links` permissions before saving and posts a confirmation notice.
   * Run `/channel show` to confirm both your **Default Channel** and **Health Alert Channel** are set.
   * If you skip `/channel health` (or the channel loses permissions later), the bot automatically falls back to DMing `OWNER_DISCORD_ID` when an upstream feed breaks.
2. **Check live bot diagnostics via `/bot-status`:**
   * Run `/bot-status` to see:
     * Process uptime
     * Tracked teams grouped by league
     * Default & health channel routing
     * Per-provider health (`espn-nba`, `espn-epl`, `lol-hybrid`) with last successful poll time or consecutive error details
     * Up to 5 upcoming/active tracked match windows
3. **Failure escalation rules:**
   * Generic upstream errors trigger a diagnostic alert after `3` consecutive failures; `HTTP 401`, `403`, or `429` bursts trigger after `2` consecutive failures, with a 12-hour per-provider cooldown to prevent spam.

---

## Development & Verification Commands

```powershell
npm run typecheck   # Strict TypeScript check
npm run lint        # ESLint check
npm run build       # Compile src/ -> dist/
npm test            # Run automated Vitest tests
```

---

## Preview: 24/7 Hosting on Railway Hobby (Finalized in Feature 8)

When all Release 1 features are ready for 24/7 cloud hosting on **Railway Hobby (\$5/month)**:
* Connect your GitHub repository in Railway (`railway.json` + `Dockerfile` are already included).
* Attach a **1 GB Persistent Volume** mounted at `/data` and set `DATA_DIR=/data` (or `NODE_ENV=production`) so `sport_reporter.db` survives redeploys.
* Keep **Sleep on Idle** disabled and set a hard monthly spending cap in Railway's billing settings.
* Paste `DISCORD_BOT_TOKEN`, `DISCORD_CLIENT_ID`, `DISCORD_GUILD_ID`, and `OWNER_DISCORD_ID` into Railway's **Variables** tab (never commit `.env`).
