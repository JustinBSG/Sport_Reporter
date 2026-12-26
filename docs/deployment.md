# Deployment, Setup & Verification Guide

Complete step-by-step instructions to create the Discord bot, verify features locally, deploy 24/7 to **Railway Hobby ($5/month)**, and roll back safely.

---

## Part 1: Discord Bot Setup (Discord Developer Portal)

### 1. Create the Bot Application
1. Open the [Discord Developer Portal](https://discord.com/developers/applications) and sign in.
2. Click **New Application**, name it `Sport Reporter`, accept the terms, and click **Create**.
3. On **General Information**, copy **Application ID** — save as `DISCORD_CLIENT_ID`.
4. Open the **Bot** tab:
   * *(Optional)* Upload an avatar and turn **OFF** **Public Bot** so nobody else can invite it.
   * Under **Token**, click **Reset Token**, copy it, and save it privately as `DISCORD_BOT_TOKEN`. *(Never commit tokens to Git.)*
   * Under **Privileged Gateway Intents** (`Presence Intent`, `Server Members Intent`, `Message Content Intent`), leave **all three OFF** — the bot only handles slash commands and never reads chat messages.

### 2. Copy Server & Owner IDs
1. In Discord, open **User Settings → Advanced** and turn **Developer Mode** **ON**.
2. Right-click your private Discord server icon → **Copy Server ID** → save as `DISCORD_GUILD_ID`.
3. *(Optional)* Right-click your own username → **Copy User ID** → save as `OWNER_DISCORD_ID` (used for DM health alerts if no health channel is configured).

### 3. Invite the Bot to Your Private Server
1. Back in the Developer Portal → **OAuth2 → URL Generator**.
2. Under **Scopes**, check both `bot` and `applications.commands`.
3. Under **Bot Permissions**, select:
   * `View Channels`
   * `Send Messages`
   * `Embed Links`
   * `Manage Channels` *(recommended so the bot auto-creates the **`Sport Reporter`** category and places `#general`, `#news`, and `#health` inside it on join without touching existing server `#general` channels; without it, run `/channel set`, `/channel news`, and `/channel health` manually)*
4. Open the generated URL, choose your private Discord server, and click **Authorize**.

---

## Part 2: Local Setup & Verification

### 1. Configure `.env` and Start Locally
```powershell
npm ci
Copy-Item .env.example .env
```
Fill in `.env`:
```dotenv
DISCORD_BOT_TOKEN=paste_your_bot_token_here
DISCORD_CLIENT_ID=paste_your_application_id_here
DISCORD_GUILD_ID=paste_your_server_id_here
OWNER_DISCORD_ID=paste_your_user_id_here
DATA_DIR=./data
LOG_LEVEL=info
```
Build and run:
```powershell
npm run build
npm start
```
You should see structured logs confirming `"Connected to Discord"`, `"Synced guild slash commands"`, and `Sport Reporter` category + channel onboarding (`#general`, `#news`, `#health`).

### 2. Optional Upstream Credentials (`LOL_ESPORTS_API_KEY` & Leaguepedia)
* **Riot LoL Esports (`LOL_ESPORTS_API_KEY`):** **Nothing required.** Riot's public web key is built in cleanly. Leave `LOL_ESPORTS_API_KEY=` blank unless Riot rotates it later.
  * *If you ever see `HTTP 401`/`403` from `lol-riot`:* open `https://lolesports.com/schedule` → DevTools (`F12`) → **Network** → filter `getLeagues` → copy the `x-api-key` request header into `LOL_ESPORTS_API_KEY` and restart.
* **Leaguepedia Cargo (`LEAGUEPEDIA_BOT_USER` / `LEAGUEPEDIA_BOT_PASS`):** **Nothing required.** Public Cargo works unauthenticated with strict `>=1.5s` serial pacing. Leave blank unless you hit `HTTP 429` rate limits, in which case create a free Fandom read-only bot password via `https://lol.fandom.com/wiki/Special:BotPasswords`.

### 3. Live API Alert Previews (Desktop & Mobile)
Verify Discord spoiler rendering anytime (even while `npm start` runs or between match days). Each command queries live upstream APIs, runs `assertNoSpoilerLeak`, prints the embed JSON, and posts cards to your configured channel:
```powershell
npm run preview:nba         # Live ESPN NBA Starting 5 + spoiler-safe final result
npm run preview:nba-lakers  # Dec 15, 2026 LAL vs NOP (401910114) Box Score + 3 PNG charts
npm run preview:nba-living  # Dec 15, 2026 LAL vs NOP Living Match Card + Reveal button
npm run preview:nba-news    # Live NBA transactions, Lakers/Pelicans news & L2M RSS digest
npm run preview:epl         # Live ESPN EPL Starting XI (with formation) + final result
npm run preview:lol         # Live Riot LCK match + Leaguepedia tournament roster
npm run preview:worlds      # Live 2026 Worlds Semifinals card
npm run preview:ewc         # Live Leaguepedia Esports World Cup card
```
Append `dry-run` (e.g., `npm run preview:nba-lakers dry-run`) to inspect the live JSON without posting to Discord. For a full Feature 9–13 test walkthrough, see [testing_release_2_nba.md](testing_release_2_nba.md).

### 4. Slash Command Verification Checklist
* **Channels & onboarding (`/channel`):** `/channel show`, `/channel set`, `/channel reset`, `/channel health channel:#health`, `/channel news channel:#news` (the **`Sport Reporter`** category plus `#general`, `#news`, and silent `#health` inside it are verified on every startup/redeploy and recreated automatically if missing when `Manage Channels` is granted; `/channel health` sends alerts silently with `MessageFlags.SuppressNotifications` by default, and all subcommands refuse missing permissions before saving).
* **Teams (`/team`):** `/team add` (60 seeded NBA/EPL/LCK teams with alias autocomplete), `/team list`, `/team remove` (1-click confirmation prompt when removing another friend's team).
* **NBA Commands (`/nba`):** `/nba standings [conference]`, `/nba schedule [team]`, `/nba last <team> [player]` (ephemeral box score + 3 PNG charts; also triggered by the `Reveal Box Score & Graphs` button on Living Match Cards).
* **Diagnostics (`/bot-status`):** Shows uptime, tracked teams, channels, active polling mode (`Normal 2.5m` vs `Fast-Closing 25s`), per-provider health (`espn-nba`, `espn-epl`, `lol-hybrid`), and up to 5 upcoming/active match windows.
* **Help (`/help`):** Replies privately (*ephemeral*) with a dynamically generated list of every registered slash command, subcommand, and parameter.
* **Backups (`/config`):** `/config export` (ephemeral `.json` download) and `/config import file:<json>` (schema-validated atomic restore). Daily `.backup()` snapshots are also written automatically to `<DATA_DIR>/backups/` with 7-day retention.

### 5. Running Local UAT (Server A) Alongside Production (Server B)
Never run a local UAT instance and a live Railway instance using the **same `DISCORD_BOT_TOKEN`** (two Gateway connections for one bot race on slash-command interactions). Instead, create a second free Discord Application (`Sport Reporter UAT`) in the Developer Portal:
* **Production (Railway → Server B):** App #1 token + Application ID + Server B `DISCORD_GUILD_ID` + `DATA_DIR=/data` (deployed from `main`).
* **Local UAT (Your PC → Server A):** App #2 token + Application ID + Server A `DISCORD_GUILD_ID` + `DATA_DIR=./data` inside your local gitignored `.env` (running on `uat` or `features/*`).

Both bots can run 24/7 simultaneously with zero token collisions or accidental test spam in your friends' server.

---

## Part 3: 24/7 Hosting on Railway Hobby ($5/month)

Sport Reporter runs outbound-only via [Dockerfile](../Dockerfile) and [railway.json](../railway.json). No public domain, open ports, or separate database service are needed.

### Step 1: Set Plan & Hard Spending Cap
1. Sign in to [Railway](https://railway.com) with GitHub and enable the **Hobby Plan ($5/month**, includes $5 monthly credit).
2. Under **Account Settings → Billing / Usage Limits**, set a **Hard Usage Limit** (e.g., **$5–$10/month**). *(Typical usage is ~100 MB RAM and ~$1.50–$3/month.)*

### Step 2: Deploy from GitHub
1. Click **New Project → Deploy from GitHub Repo** and select `JustinBSG/Sport_Reporter`.
2. In **Service → Settings → Source**, set **Branch** to `main` (production) or `uat` (staging).
3. Railway detects `railway.json` (`DOCKERFILE` builder) and compiles `Dockerfile` (`NODE_ENV=production`, including `fonts-dejavu-core` for `@resvg/resvg-js` NBA PNG chart rendering). Keep **No Public Domain**.

### Step 3: Attach the Persistent Volume (Critical)
1. Click **+ New / Create Volume** inside your service.
2. Set the **Mount Path** strictly to:
   ```text
   /data
   ```
3. A **1 GB Volume** ($0.15/month) preserves `sport_reporter.db`, pre-migration backups, and 7 daily backups across all redeploys.

### Step 4: Configure Environment Variables
Add these under your service's **Variables** tab:

| Variable | Required? | Notes |
| :--- | :--- | :--- |
| `DISCORD_BOT_TOKEN` | **Yes** | Bot token from Discord Developer Portal |
| `DISCORD_CLIENT_ID` | **Yes** | Application ID |
| `DISCORD_GUILD_ID` | **Yes** | Target private Discord server ID |
| `OWNER_DISCORD_ID` | Recommended | Your Discord User ID for health alert DM fallback |
| `DATA_DIR` | Recommended | Set to `/data` (or leave unset — auto-uses `RAILWAY_VOLUME_MOUNT_PATH` when a Railway volume is mounted; never set `./data` on Railway) |
| `LOG_LEVEL` | Optional | `info` |
| `LOL_ESPORTS_API_KEY` | Leave blank | Built-in Riot web key works automatically |
| `LEAGUEPEDIA_BOT_USER` | Leave blank | Optional; only if rate-limited on Leaguepedia |
| `LEAGUEPEDIA_BOT_PASS` | Leave blank | Optional; paired with `LEAGUEPEDIA_BOT_USER` |

### Step 5: Disable Sleep on Idle
Open **Service → Settings → Deploy** and confirm **Serverless / App Sleeping** is **OFF** so Discord Gateway connectivity stays alive 24/7. Restart policy (`On Failure`, max `10` retries) comes from `railway.json`.

### Step 6: Verify Live Startup & Volume Persistence
1. Stop any local `npm start` on your PC so two instances do not run concurrently.
2. In **Deployments → View Logs**, verify: `Connected to Discord`, `Synced guild slash commands`, `Synced upcoming league schedule`, and `Completed daily SQLite online backup`.
3. Run `/bot-status` and `/team list` in Discord, click **Redeploy** once in Railway, and confirm your teams persist after restart. When upgrading an existing Stage 1 database, `initDatabase()` automatically saves a `pre_migration_002_*.db` snapshot in `/data/backups/` before applying `migrations/002_release2_nba.sql`.

---

## Safe Rollback Runbook

1. Run `/config export` before upgrades so you always hold an off-server JSON copy.
2. In **Railway → Deployments**, open the last working deploy's menu and click **Rollback** (or revert the commit on GitHub).
3. If a migration altered `/data/sport_reporter.db`, restore the pre-migration snapshot in `/data/backups/pre_migration_*` or upload your exported JSON via `/config import`.
