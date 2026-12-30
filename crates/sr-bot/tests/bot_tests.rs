use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{TimeZone, Utc};
use sr_bot::discord::commands::channel::handle_channel_command;
use sr_bot::discord::commands::config::{handle_config_command, ConfigCommandDeps};
use sr_bot::discord::commands::cs2::{handle_cs2_command, Cs2CommandDeps};
use sr_bot::discord::commands::epl::{handle_epl_command, EplCommandDeps};
use sr_bot::discord::commands::help::{build_help_embed, handle_help_command};
use sr_bot::discord::commands::lol::{handle_lol_command, LolCommandDeps};
use sr_bot::discord::commands::nba::{handle_nba_command, NbaCommandDeps};
use sr_bot::discord::commands::news::{
    handle_news_command, NewsCheckKind, NewsCheckLeagueOutcome, NewsCommandDeps,
};
use sr_bot::discord::commands::status::{format_uptime, handle_status_command, StatusCommandDeps};
use sr_bot::discord::commands::team::{
    build_remove_cancel_id, build_remove_confirm_id, handle_team_button, handle_team_command,
};
use sr_bot::discord::commands::valorant::{handle_valorant_command, ValorantCommandDeps};
use sr_bot::discord::commands::{
    all_commands, dispatch_autocomplete, AutocompleteInteraction, ButtonInteraction,
    CommandAttachment, CommandChannel, CommandReply, SlashInteraction,
};
use sr_bot::discord::convert::{
    to_twilight_action_row, to_twilight_attachments, to_twilight_button, to_twilight_embed,
};
use sr_bot::discord::interactions::cs2_reveal::{
    build_cs2_reveal_payload, handle_cs2_reveal_button, Cs2RevealDeps,
};
use sr_bot::discord::interactions::epl_reveal::{
    build_epl_reveal_action_row, handle_epl_reveal_button, parse_epl_reveal_target, EplRevealDeps,
};
use sr_bot::discord::interactions::lol_reveal::{
    build_lol_reveal_payload, handle_lol_reveal_button, LolRevealDeps,
};
use sr_bot::discord::interactions::nba_reveal::{
    build_nba_reveal_action_row, handle_nba_reveal_button, NbaRevealDeps,
};
use sr_bot::discord::interactions::reveal::{
    RevealCache, RevealInteraction, RevealPayload, MAX_REVEAL_CACHE_BYTES,
};
use sr_bot::discord::interactions::valorant_reveal::{
    build_valorant_reveal_payload, handle_valorant_reveal_button, ValorantRevealDeps,
};
use sr_bot::discord::onboarding::{
    ensure_all_onboarding_channels, CreateChannelRequest, OnboardingChannelInfo, OnboardingGuild,
    OnboardingResult, DEFAULT_CATEGORY_NAME, DEFAULT_CHANNEL_NAME, DEFAULT_HEALTH_CHANNEL_NAME,
    DEFAULT_NEWS_CHANNEL_NAME, DISCORD_GUILD_CATEGORY_CHANNEL_TYPE,
    DISCORD_GUILD_TEXT_CHANNEL_TYPE,
};
use sr_bot::preview::parse_preview_args;
use sr_core::domain::{BoxError, BoxFuture, CanonicalMatch, LeagueCode, MatchStatus};
use sr_core::embed::{ActionRow, Attachment, Button, Embed, EmbedBuilder, EmbedField};
use sr_cs2::{
    parse_dust2_match_html, Cs2MatchOverrides, Cs2StandingsRegion, Cs2StandingsResult,
    Cs2StandingsRow,
};
use sr_db::{
    default_team_catalog, init_database, AddSubscriptionInput, Database, HealthRepository,
    MatchRepository, SettingsRepository, SubscriptionRepository,
};
use sr_engine::PollingMode;
use sr_epl::{parse_epl_match_summary, EplStandingRow, EplStandingsResult};
use sr_lol::{
    parse_lol_series_from_sources, LolSeriesFixtureInput, LolStandingRow, LolStandingsResult,
};
use sr_nba::{parse_nba_game_summary, NbaStandingRow, NbaStandingsResult};
use sr_render::{RenderError, RenderFuture, RenderWorkerPool, SvgRenderer, WorkerPoolConfig};
use sr_valorant::{
    parse_vlr_match_html, ParseVlrMatchOptions, ValorantStandingRow, ValorantStandingsResult,
};
use twilight_model::channel::message::component::{
    ButtonStyle as TwButtonStyle, Component as TwComponent,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn setup_test_db() -> (
    Database,
    SettingsRepository,
    SubscriptionRepository,
    HealthRepository,
    MatchRepository,
) {
    let migrations = repo_root().join("migrations");
    let db = init_database(":memory:", &migrations, None).expect("init in-memory db");
    let settings = SettingsRepository::new(db.clone());
    let subs = SubscriptionRepository::new(db.clone());
    let health = HealthRepository::new(db.clone());
    let matches = MatchRepository::new(db.clone());
    let catalog = default_team_catalog();
    subs.seed_team_catalog(&catalog).expect("seed catalog");
    (db, settings, subs, health, matches)
}

#[derive(Default)]
struct MockSvgRenderer {
    calls: AtomicUsize,
    svgs: Mutex<Vec<String>>,
}

impl SvgRenderer for MockSvgRenderer {
    fn render_svg(&self, svg: &str) -> RenderFuture<'_> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.svgs.lock().unwrap().push(svg.to_owned());
        let out = format!("PNG:len={}", svg.len()).into_bytes();
        Box::pin(async move { Ok::<Vec<u8>, RenderError>(out) })
    }
}

struct MockSlash {
    command: String,
    guild_id: Option<String>,
    user_id: String,
    username: String,
    display_name: Option<String>,
    subcommand: Option<String>,
    strings: HashMap<String, String>,
    integers: HashMap<String, i64>,
    channels: HashMap<String, CommandChannel>,
    attachments: HashMap<String, CommandAttachment>,
    deferred: AtomicBool,
    replies: Mutex<Vec<CommandReply>>,
    edits: Mutex<Vec<CommandReply>>,
    follow_ups: Mutex<Vec<CommandReply>>,
}

impl MockSlash {
    fn new(command: &str, subcommand: Option<&str>) -> Self {
        Self {
            command: command.to_owned(),
            guild_id: Some("guild-1".to_owned()),
            user_id: "user-1".to_owned(),
            username: "justin".to_owned(),
            display_name: Some("Justin".to_owned()),
            subcommand: subcommand.map(ToOwned::to_owned),
            strings: HashMap::new(),
            integers: HashMap::new(),
            channels: HashMap::new(),
            attachments: HashMap::new(),
            deferred: AtomicBool::new(false),
            replies: Mutex::new(Vec::new()),
            edits: Mutex::new(Vec::new()),
            follow_ups: Mutex::new(Vec::new()),
        }
    }

    fn with_str(mut self, k: &str, v: &str) -> Self {
        self.strings.insert(k.to_owned(), v.to_owned());
        self
    }

    fn with_channel(mut self, k: &str, ch: CommandChannel) -> Self {
        self.channels.insert(k.to_owned(), ch);
        self
    }

    fn with_attachment(mut self, k: &str, att: CommandAttachment) -> Self {
        self.attachments.insert(k.to_owned(), att);
        self
    }

    fn with_user(mut self, id: &str, username: &str) -> Self {
        self.user_id = id.to_owned();
        self.username = username.to_owned();
        self.display_name = None;
        self
    }

    fn last_reply(&self) -> CommandReply {
        self.replies
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("expected reply")
    }

    fn last_edit(&self) -> CommandReply {
        self.edits
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("expected edit_reply")
    }
}

impl SlashInteraction for MockSlash {
    fn command_name(&self) -> &str {
        &self.command
    }
    fn guild_id(&self) -> Option<&str> {
        self.guild_id.as_deref()
    }
    fn user_id(&self) -> &str {
        &self.user_id
    }
    fn username(&self) -> &str {
        &self.username
    }
    fn member_display_name(&self) -> Option<&str> {
        self.display_name.as_deref()
    }
    fn subcommand(&self) -> Option<&str> {
        self.subcommand.as_deref()
    }
    fn get_string(&self, name: &str) -> Option<&str> {
        self.strings.get(name).map(String::as_str)
    }
    fn get_integer(&self, name: &str) -> Option<i64> {
        self.integers.get(name).copied()
    }
    fn get_channel(&self, name: &str) -> Option<CommandChannel> {
        self.channels.get(name).cloned()
    }
    fn get_attachment(&self, name: &str) -> Option<CommandAttachment> {
        self.attachments.get(name).cloned()
    }
    fn reply(&self, reply: CommandReply) -> BoxFuture<'_, Result<(), BoxError>> {
        self.replies.lock().unwrap().push(reply);
        Box::pin(async { Ok(()) })
    }
    fn defer_ephemeral(&self) -> BoxFuture<'_, Result<(), BoxError>> {
        self.deferred.store(true, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }
    fn edit_reply(&self, reply: CommandReply) -> BoxFuture<'_, Result<(), BoxError>> {
        self.edits.lock().unwrap().push(reply);
        Box::pin(async { Ok(()) })
    }
    fn follow_up(&self, reply: CommandReply) -> BoxFuture<'_, Result<(), BoxError>> {
        self.follow_ups.lock().unwrap().push(reply);
        Box::pin(async { Ok(()) })
    }
}

struct MockAutocomplete {
    command: String,
    guild_id: Option<String>,
    subcommand: Option<String>,
    strings: HashMap<String, String>,
    focused_name: String,
    focused_val: String,
    choices: Mutex<Vec<(String, String)>>,
}

impl AutocompleteInteraction for MockAutocomplete {
    fn command_name(&self) -> &str {
        &self.command
    }
    fn guild_id(&self) -> Option<&str> {
        self.guild_id.as_deref()
    }
    fn subcommand(&self) -> Option<&str> {
        self.subcommand.as_deref()
    }
    fn get_string(&self, name: &str) -> Option<&str> {
        self.strings.get(name).map(String::as_str)
    }
    fn focused(&self) -> Option<(&str, &str)> {
        Some((&self.focused_name, &self.focused_val))
    }
    fn respond(&self, choices: Vec<(String, String)>) -> BoxFuture<'_, Result<(), BoxError>> {
        *self.choices.lock().unwrap() = choices;
        Box::pin(async { Ok(()) })
    }
}

struct MockButton {
    guild_id: Option<String>,
    custom_id: String,
    user_id: String,
    username: String,
    updates: Mutex<Vec<(String, Vec<ActionRow>)>>,
    ephemerals: Mutex<Vec<String>>,
    follow_ups: Mutex<Vec<String>>,
}

impl ButtonInteraction for MockButton {
    fn guild_id(&self) -> Option<&str> {
        self.guild_id.as_deref()
    }
    fn custom_id(&self) -> &str {
        &self.custom_id
    }
    fn user_id(&self) -> &str {
        &self.user_id
    }
    fn username(&self) -> &str {
        &self.username
    }
    fn update(
        &self,
        content: String,
        components: Vec<ActionRow>,
    ) -> BoxFuture<'_, Result<(), BoxError>> {
        self.updates.lock().unwrap().push((content, components));
        Box::pin(async { Ok(()) })
    }
    fn reply_ephemeral(&self, content: String) -> BoxFuture<'_, Result<(), BoxError>> {
        self.ephemerals.lock().unwrap().push(content);
        Box::pin(async { Ok(()) })
    }
    fn follow_up(&self, content: String) -> BoxFuture<'_, Result<(), BoxError>> {
        self.follow_ups.lock().unwrap().push(content);
        Box::pin(async { Ok(()) })
    }
}

struct MockReveal {
    custom_id: String,
    deferred: AtomicBool,
    replies: Mutex<Vec<RevealPayload>>,
}

impl MockReveal {
    fn new(custom_id: &str) -> Self {
        Self {
            custom_id: custom_id.to_owned(),
            deferred: AtomicBool::new(false),
            replies: Mutex::new(Vec::new()),
        }
    }
}

impl RevealInteraction for MockReveal {
    fn custom_id(&self) -> &str {
        &self.custom_id
    }
    fn user_id(&self) -> &str {
        "u-1"
    }
    fn username(&self) -> &str {
        "tester"
    }
    fn defer_ephemeral(&self) -> BoxFuture<'_, Result<(), BoxError>> {
        self.deferred.store(true, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }
    fn edit_reply(&self, payload: RevealPayload) -> BoxFuture<'_, Result<(), BoxError>> {
        self.replies.lock().unwrap().push(payload);
        Box::pin(async { Ok(()) })
    }
}

struct MockOnboardingGuild {
    id: String,
    name: String,
    can_manage: bool,
    channels: Mutex<Vec<OnboardingChannelInfo>>,
    created: Mutex<Vec<CreateChannelRequest>>,
    moved: Mutex<Vec<(String, String)>>,
    sent: Mutex<Vec<(String, Embed, bool)>>,
    next_id: AtomicUsize,
}

impl MockOnboardingGuild {
    fn new(can_manage: bool, initial: Vec<OnboardingChannelInfo>) -> Self {
        Self {
            id: "guild-1".to_owned(),
            name: "Test Server".to_owned(),
            can_manage,
            channels: Mutex::new(initial),
            created: Mutex::new(Vec::new()),
            moved: Mutex::new(Vec::new()),
            sent: Mutex::new(Vec::new()),
            next_id: AtomicUsize::new(100),
        }
    }
}

impl OnboardingGuild for MockOnboardingGuild {
    fn guild_id(&self) -> &str {
        &self.id
    }
    fn guild_name(&self) -> &str {
        &self.name
    }
    fn list_channels(&self) -> BoxFuture<'_, Result<Vec<OnboardingChannelInfo>, BoxError>> {
        let out = self.channels.lock().unwrap().clone();
        Box::pin(async move { Ok(out) })
    }
    fn has_manage_channels_permission(&self) -> BoxFuture<'_, bool> {
        let allowed = self.can_manage;
        Box::pin(async move { allowed })
    }
    fn create_channel(
        &self,
        req: CreateChannelRequest,
    ) -> BoxFuture<'_, Result<OnboardingChannelInfo, BoxError>> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst).to_string();
        let info = OnboardingChannelInfo {
            id,
            name: req.name.clone(),
            kind: req.kind,
            parent_id: req.parent_id.clone(),
        };
        self.created.lock().unwrap().push(req);
        self.channels.lock().unwrap().push(info.clone());
        Box::pin(async move { Ok(info) })
    }
    fn move_channel_to_category<'a>(
        &'a self,
        channel_id: &'a str,
        category_id: &'a str,
        _reason: &'a str,
    ) -> BoxFuture<'a, Result<(), BoxError>> {
        self.moved
            .lock()
            .unwrap()
            .push((channel_id.to_owned(), category_id.to_owned()));
        Box::pin(async { Ok(()) })
    }
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: &'a Embed,
        silent: bool,
    ) -> BoxFuture<'a, Result<(), BoxError>> {
        self.sent
            .lock()
            .unwrap()
            .push((channel_id.to_owned(), embed.clone(), silent));
        Box::pin(async { Ok(()) })
    }
}

fn fixture_text(name: &str) -> String {
    std::fs::read_to_string(repo_root().join("tests").join("fixtures").join(name))
        .unwrap_or_else(|e| panic!("failed reading fixture {name}: {e}"))
}

fn build_lol_fixture(completed: bool) -> sr_lol::LolSeriesSummary {
    let input: LolSeriesFixtureInput =
        serde_json::from_str(&fixture_text("lol-worlds-2026-blg-t1.json"))
            .expect("parse lol fixture");
    let mut series = parse_lol_series_from_sources(&input);
    series.completed = completed;
    series
}

#[test]
fn convert_embeds_components_attachments_and_commands() {
    let embed = EmbedBuilder::new()
        .color(0xe85d04)
        .author_full("NBA", Some("https://example.com".to_owned()), None)
        .title("Test Title")
        .description("Body")
        .url("https://example.com/game")
        .timestamp("2026-12-30T00:00:00Z")
        .footer("Footer text")
        .field("Field 1", "Value 1", true)
        .build();
    let tw = to_twilight_embed(&embed);
    assert_eq!(tw.color, Some(0xe85d04));
    assert_eq!(tw.kind, "rich");
    assert_eq!(tw.title.as_deref(), Some("Test Title"));
    assert!(tw.timestamp.is_some());
    assert_eq!(tw.fields.len(), 1);
    assert!(tw.fields[0].inline);

    let btn = Button::link("https://example.com", "Open")
        .with_emoji("🏀")
        .with_disabled(true);
    let tw_btn = to_twilight_button(&btn);
    assert_eq!(tw_btn.style, TwButtonStyle::Link);
    assert!(tw_btn.disabled);
    assert!(tw_btn.emoji.is_some());

    let row = ActionRow::new(vec![
        Button::primary("p", "Primary"),
        Button::danger("d", "Danger"),
    ]);
    let TwComponent::ActionRow(tw_row) = to_twilight_action_row(&row) else {
        panic!("expected ActionRow");
    };
    assert_eq!(tw_row.components.len(), 2);

    let atts = to_twilight_attachments(&[
        Attachment::new("chart.png", vec![1, 2, 3]).with_description("desc")
    ]);
    assert_eq!(atts.len(), 1);
    assert_eq!(atts[0].filename, "chart.png");
    assert_eq!(atts[0].id, 1);
    assert_eq!(atts[0].description.as_deref(), Some("desc"));

    let cmds = all_commands();
    let names: Vec<&str> = cmds.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "channel",
            "team",
            "bot-status",
            "config",
            "nba",
            "epl",
            "lol",
            "valorant",
            "cs2",
            "news",
            "help",
        ]
    );
    let help = build_help_embed(&cmds);
    assert_eq!(
        help.title.as_deref(),
        Some("Sport Reporter — Available Commands")
    );
    assert!(help.fields.iter().any(|f| f.name == "/nba"));
    assert!(help.fields.iter().any(|f| f.name == "General"));
}

#[tokio::test]
async fn reveal_cache_bounds_ttl_incomplete_and_inflight_dedup() {
    // 1) Incomplete results are not cached.
    let cache = RevealCache::new(1024, 3, Duration::from_secs(60));
    let calls = Arc::new(AtomicUsize::new(0));
    for _ in 0..2 {
        let c = calls.clone();
        let _ = cache
            .load_reveal(Some("live:1"), || async move {
                c.fetch_add(1, Ordering::SeqCst);
                Ok((
                    RevealPayload {
                        files: vec![Attachment::new("a.png", vec![1; 10])],
                        ..RevealPayload::default()
                    },
                    false,
                ))
            })
            .await
            .unwrap();
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(cache.entry_count(), 0);

    // 2) Entry count cap evicts oldest entries.
    for i in 0..4 {
        let key = format!("k:{i}");
        let _ = cache
            .load_reveal(Some(&key), || async move {
                Ok((
                    RevealPayload {
                        content: Some(format!("v:{i}")),
                        files: vec![Attachment::new("a.png", vec![i as u8; 10])],
                        ..RevealPayload::default()
                    },
                    true,
                ))
            })
            .await
            .unwrap();
    }
    assert_eq!(cache.entry_count(), 3);
    assert_eq!(cache.cached_bytes(), 30);

    // 3) Oversized payload is skipped.
    let big_cache = RevealCache::new(MAX_REVEAL_CACHE_BYTES, 10, Duration::from_secs(60));
    let _ = big_cache
        .load_reveal(Some("huge"), || async {
            Ok((
                RevealPayload {
                    files: vec![Attachment::new(
                        "huge.png",
                        vec![0u8; MAX_REVEAL_CACHE_BYTES + 1],
                    )],
                    ..RevealPayload::default()
                },
                true,
            ))
        })
        .await
        .unwrap();
    assert_eq!(big_cache.entry_count(), 0);

    // 4) TTL expiry removes entries.
    let short_cache = RevealCache::new(1024, 10, Duration::from_millis(50));
    let _ = short_cache
        .load_reveal(Some("ttl"), || async {
            Ok((
                RevealPayload {
                    files: vec![Attachment::new("a.png", vec![1; 8])],
                    ..RevealPayload::default()
                },
                true,
            ))
        })
        .await
        .unwrap();
    assert_eq!(short_cache.entry_count(), 1);
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(short_cache.entry_count(), 0);

    // 5) In-flight deduplication executes loader once for concurrent callers.
    let dedup_cache = RevealCache::new(1024, 10, Duration::from_secs(60));
    let load_count = Arc::new(AtomicUsize::new(0));
    let c1 = dedup_cache.clone();
    let c2 = dedup_cache.clone();
    let l1 = load_count.clone();
    let l2 = load_count.clone();
    let (r1, r2) = tokio::join!(
        c1.load_reveal(Some("shared"), || async move {
            l1.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(40)).await;
            Ok((
                RevealPayload {
                    content: Some("shared-ok".to_owned()),
                    ..RevealPayload::default()
                },
                true,
            ))
        }),
        c2.load_reveal(Some("shared"), || async move {
            l2.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(40)).await;
            Ok((
                RevealPayload {
                    content: Some("shared-ok".to_owned()),
                    ..RevealPayload::default()
                },
                true,
            ))
        }),
    );
    assert_eq!(load_count.load(Ordering::SeqCst), 1);
    assert_eq!(r1.unwrap().content.as_deref(), Some("shared-ok"));
    assert_eq!(r2.unwrap().content.as_deref(), Some("shared-ok"));
}

#[tokio::test]
async fn onboarding_creates_links_prunes_and_respects_permissions() {
    let (_db, settings, _subs, _health, _matches) = setup_test_db();
    // Seed a stale league override to verify pruning.
    settings
        .set_league_channel_route("guild-1", LeagueCode::Nba, "999999", "admin")
        .unwrap();

    // Missing Manage Channels -> skips creation cleanly.
    let no_perm = MockOnboardingGuild::new(false, Vec::new());
    let summary = ensure_all_onboarding_channels(&no_perm, &settings)
        .await
        .unwrap();
    assert_eq!(summary.category_id, None);
    assert_eq!(summary.updates, OnboardingResult::MissingPermission);
    assert_eq!(summary.news, OnboardingResult::MissingPermission);
    assert_eq!(summary.health, OnboardingResult::MissingPermission);
    assert!(no_perm.created.lock().unwrap().is_empty());
    // Stale override was pruned.
    assert!(settings
        .get_league_channel_routes("guild-1")
        .unwrap()
        .is_empty());

    // With Manage Channels -> creates category + 3 channels; only sp-health welcome is silent.
    let guild = MockOnboardingGuild::new(
        true,
        vec![OnboardingChannelInfo {
            id: "1".to_owned(),
            name: DEFAULT_CHANNEL_NAME.to_owned(),
            kind: DISCORD_GUILD_TEXT_CHANNEL_TYPE,
            parent_id: None, // Top-level channel must NOT be hijacked.
        }],
    );
    let summary = ensure_all_onboarding_channels(&guild, &settings)
        .await
        .unwrap();
    assert!(summary.category_id.is_some());
    assert!(matches!(summary.updates, OnboardingResult::Created { .. }));
    assert!(matches!(summary.news, OnboardingResult::Created { .. }));
    assert!(matches!(summary.health, OnboardingResult::Created { .. }));
    {
        let created = guild.created.lock().unwrap();
        assert_eq!(created.len(), 4);
        assert_eq!(created[0].name, DEFAULT_CATEGORY_NAME);
        assert_eq!(created[0].kind, DISCORD_GUILD_CATEGORY_CHANNEL_TYPE);
        assert_eq!(created[1].name, DEFAULT_CHANNEL_NAME);
        assert_eq!(created[2].name, DEFAULT_NEWS_CHANNEL_NAME);
        assert_eq!(created[3].name, DEFAULT_HEALTH_CHANNEL_NAME);
    }

    {
        let sent = guild.sent.lock().unwrap();
        assert_eq!(sent.len(), 3);
        assert!(!sent[0].2);
        assert!(!sent[1].2);
        assert!(sent[2].2);
    }

    // Re-running is idempotent (`AlreadyConfigured`).
    let second = ensure_all_onboarding_channels(&guild, &settings)
        .await
        .unwrap();
    assert!(matches!(
        second.updates,
        OnboardingResult::AlreadyConfigured { .. }
    ));
    assert!(matches!(
        second.news,
        OnboardingResult::AlreadyConfigured { .. }
    ));
    assert!(matches!(
        second.health,
        OnboardingResult::AlreadyConfigured { .. }
    ));
}

#[tokio::test]
async fn channel_team_status_config_news_and_help_commands() {
    let (db, settings, subs, health, matches) = setup_test_db();
    let now = Utc.with_ymd_and_hms(2026, 12, 30, 12, 0, 0).unwrap();

    // /channel set missing permission rejection
    let bad_ch = MockSlash::new("channel", Some("set")).with_channel(
        "channel",
        CommandChannel {
            id: "55".to_owned(),
            name: Some("locked".to_owned()),
            kind: DISCORD_GUILD_TEXT_CHANNEL_TYPE,
            missing_permissions: vec!["Embed Links".to_owned()],
        },
    );
    handle_channel_command(&bad_ch, &settings).await.unwrap();
    assert!(bad_ch.last_reply().ephemeral);
    assert!(bad_ch.last_reply().content.unwrap().contains("Embed Links"));

    // /channel set default + league + news + health + show + reset
    let ok_ch = |id: &str, name: &str| CommandChannel {
        id: id.to_owned(),
        name: Some(name.to_owned()),
        kind: DISCORD_GUILD_TEXT_CHANNEL_TYPE,
        missing_permissions: Vec::new(),
    };
    handle_channel_command(
        &MockSlash::new("channel", Some("set")).with_channel("channel", ok_ch("10", "sp-general")),
        &settings,
    )
    .await
    .unwrap();
    handle_channel_command(
        &MockSlash::new("channel", Some("set"))
            .with_channel("channel", ok_ch("11", "nba-only"))
            .with_str("league", "nba"),
        &settings,
    )
    .await
    .unwrap();
    handle_channel_command(
        &MockSlash::new("channel", Some("news")).with_channel("channel", ok_ch("12", "sp-news")),
        &settings,
    )
    .await
    .unwrap();
    handle_channel_command(
        &MockSlash::new("channel", Some("health"))
            .with_channel("channel", ok_ch("13", "sp-health")),
        &settings,
    )
    .await
    .unwrap();

    let show = MockSlash::new("channel", Some("show"));
    handle_channel_command(&show, &settings).await.unwrap();
    let show_embed = &show.last_reply().embeds[0];
    assert_eq!(
        show_embed.title.as_deref(),
        Some("Sport Reporter — Channel Routing")
    );
    assert!(show_embed.fields[3].value.contains("<#11>"));

    handle_channel_command(
        &MockSlash::new("channel", Some("reset")).with_str("league", "nba"),
        &settings,
    )
    .await
    .unwrap();
    assert!(settings
        .get_league_channel_routes("guild-1")
        .unwrap()
        .is_empty());

    // /team add + autocomplete + duplicate + cross-user remove button flow
    let add_cmd = MockSlash::new("team", Some("add"))
        .with_str("league", "nba")
        .with_str("team", "Lakers");
    handle_team_command(&add_cmd, &subs, &settings)
        .await
        .unwrap();
    assert!(add_cmd
        .last_reply()
        .content
        .unwrap()
        .contains("Los Angeles Lakers"));

    let dup_cmd = MockSlash::new("team", Some("add"))
        .with_str("league", "nba")
        .with_str("team", "Lakers");
    handle_team_command(&dup_cmd, &subs, &settings)
        .await
        .unwrap();
    assert!(dup_cmd.last_reply().ephemeral);

    let ac = MockAutocomplete {
        command: "team".to_owned(),
        guild_id: Some("guild-1".to_owned()),
        subcommand: Some("remove".to_owned()),
        strings: HashMap::from([("league".to_owned(), "nba".to_owned())]),
        focused_name: "team".to_owned(),
        focused_val: "lak".to_owned(),
        choices: Mutex::new(Vec::new()),
    };
    dispatch_autocomplete(&ac, &subs).await.unwrap();
    assert_eq!(ac.choices.lock().unwrap().len(), 1);

    // Cross-user remove returns ephemeral confirmation buttons.
    let other_remove = MockSlash::new("team", Some("remove"))
        .with_user("user-2", "alice")
        .with_str("league", "nba")
        .with_str("team", "13");
    handle_team_command(&other_remove, &subs, &settings)
        .await
        .unwrap();
    let rm_reply = other_remove.last_reply();
    assert!(rm_reply.ephemeral);
    assert_eq!(rm_reply.components.len(), 1);

    // Wrong user rejected on confirm button.
    let confirm_id = build_remove_confirm_id(LeagueCode::Nba, "13", "user-2");
    let wrong_btn = MockButton {
        guild_id: Some("guild-1".to_owned()),
        custom_id: confirm_id.clone(),
        user_id: "user-3".to_owned(),
        username: "mallory".to_owned(),
        updates: Mutex::new(Vec::new()),
        ephemerals: Mutex::new(Vec::new()),
        follow_ups: Mutex::new(Vec::new()),
    };
    handle_team_button(&wrong_btn, &subs, &settings)
        .await
        .unwrap();
    assert_eq!(wrong_btn.ephemerals.lock().unwrap().len(), 1);
    assert_eq!(subs.list_subscriptions("guild-1", None).unwrap().len(), 1);

    // Cancel button by requester leaves subscription intact.
    let cancel_btn = MockButton {
        guild_id: Some("guild-1".to_owned()),
        custom_id: build_remove_cancel_id("user-2"),
        user_id: "user-2".to_owned(),
        username: "alice".to_owned(),
        updates: Mutex::new(Vec::new()),
        ephemerals: Mutex::new(Vec::new()),
        follow_ups: Mutex::new(Vec::new()),
    };
    handle_team_button(&cancel_btn, &subs, &settings)
        .await
        .unwrap();
    assert_eq!(cancel_btn.updates.lock().unwrap().len(), 1);
    assert_eq!(subs.list_subscriptions("guild-1", None).unwrap().len(), 1);

    // Confirm button by requester removes subscription and posts follow-up.
    let confirm_btn = MockButton {
        guild_id: Some("guild-1".to_owned()),
        custom_id: confirm_id,
        user_id: "user-2".to_owned(),
        username: "alice".to_owned(),
        updates: Mutex::new(Vec::new()),
        ephemerals: Mutex::new(Vec::new()),
        follow_ups: Mutex::new(Vec::new()),
    };
    handle_team_button(&confirm_btn, &subs, &settings)
        .await
        .unwrap();
    assert_eq!(subs.list_subscriptions("guild-1", None).unwrap().len(), 0);
    assert_eq!(confirm_btn.follow_ups.lock().unwrap().len(), 1);

    // /bot-status
    assert_eq!(format_uptime(90_061_000), "1d 1h 1m 1s");
    health.record_success("espn-nba", now).unwrap();
    health
        .record_failure("cs2-hybrid", Some(503), "upstream down", now)
        .unwrap();
    let status_cmd = MockSlash::new("bot-status", None);
    handle_status_command(
        &status_cmd,
        &StatusCommandDeps {
            settings_repo: &settings,
            sub_repo: &subs,
            health_repo: &health,
            match_repo: &matches,
            started_at_ms: now.timestamp_millis() - 5_000,
            provider_names: &["espn-nba", "espn-epl", "cs2-hybrid"],
            polling_mode: PollingMode::FastClosing,
            now: Some(now),
        },
    )
    .await
    .unwrap();
    let st_embed = &status_cmd.last_reply().embeds[0];
    assert!(st_embed.fields[1].value.contains("Fast-Closing"));
    assert!(st_embed.fields[4].value.contains("🟢 **espn-nba**"));
    assert!(st_embed.fields[4].value.contains("🔴 **cs2-hybrid**"));

    // /config export + import round-trip + invalid schema rejection
    subs.add_subscription(&AddSubscriptionInput {
        guild_id: "guild-1".to_owned(),
        league_code: LeagueCode::Lol,
        external_team_id: "t1".to_owned(),
        canonical_name: "T1".to_owned(),
        added_by_id: "user-1".to_owned(),
        added_by_name: "Justin".to_owned(),
    })
    .unwrap();
    let export_cmd = MockSlash::new("config", Some("export"));
    handle_config_command(
        &export_cmd,
        &ConfigCommandDeps {
            db: &db,
            settings_repo: &settings,
            sub_repo: &subs,
            fetch_text: None,
            now: Some(now),
        },
    )
    .await
    .unwrap();
    let exported = String::from_utf8(export_cmd.last_reply().files[0].data.clone()).unwrap();

    let import_bad = MockSlash::new("config", Some("import")).with_attachment(
        "file",
        CommandAttachment {
            name: "bad.json".to_owned(),
            url: "https://example.com/bad.json".to_owned(),
            size: 100,
        },
    );
    handle_config_command(
        &import_bad,
        &ConfigCommandDeps {
            db: &db,
            settings_repo: &settings,
            sub_repo: &subs,
            fetch_text: Some(Arc::new(|_| Box::pin(async { Ok("{}".to_owned()) }))),
            now: Some(now),
        },
    )
    .await
    .unwrap();
    assert!(import_bad.last_reply().ephemeral);

    let import_ok = MockSlash::new("config", Some("import")).with_attachment(
        "file",
        CommandAttachment {
            name: "ok.json".to_owned(),
            url: "https://example.com/ok.json".to_owned(),
            size: exported.len() as u64,
        },
    );
    let exp_clone = exported.clone();
    handle_config_command(
        &import_ok,
        &ConfigCommandDeps {
            db: &db,
            settings_repo: &settings,
            sub_repo: &subs,
            fetch_text: Some(Arc::new(move |_| {
                let s = exp_clone.clone();
                Box::pin(async move { Ok(s) })
            })),
            now: Some(now),
        },
    )
    .await
    .unwrap();
    assert!(!import_ok.last_reply().ephemeral);

    // /news trades
    let news_cmd = MockSlash::new("news", Some("trades")).with_str("league", "nba");
    handle_news_command(
        &news_cmd,
        &NewsCommandDeps {
            execute_news_check: Some(Arc::new(|_g, kind, leagues| {
                Box::pin(async move {
                    assert_eq!(kind, NewsCheckKind::Trades);
                    assert_eq!(leagues, vec![LeagueCode::Nba]);
                    vec![NewsCheckLeagueOutcome {
                        league: LeagueCode::Nba,
                        tracked_teams: 1,
                        sent: true,
                        channel_id: Some("12".to_owned()),
                        item_count: 2,
                        error: None,
                    }]
                })
            })),
        },
    )
    .await
    .unwrap();
    assert!(news_cmd.last_edit().embeds[0].fields[0]
        .value
        .contains("Sent **2** new item(s)"));

    // /help
    let help_cmd = MockSlash::new("help", None);
    let cmds = all_commands();
    handle_help_command(&help_cmd, &cmds).await.unwrap();
    assert!(help_cmd.last_reply().ephemeral);
    assert!(!help_cmd.last_reply().embeds.is_empty());

    let _ = EmbedField::new("a", "b");
}

#[tokio::test]
async fn sport_commands_and_reveal_handlers_with_mvp_gating() {
    let (_db, _settings, subs, _health, _matches) = setup_test_db();
    let now = Utc.with_ymd_and_hms(2026, 12, 30, 12, 0, 0).unwrap();
    let renderer = MockSvgRenderer::default();
    let cache = RevealCache::default();

    // NBA fixtures + command + reveal
    let nba_json: serde_json::Value =
        serde_json::from_str(&fixture_text("espn-nba-lakers-pelicans-20261215.json")).unwrap();
    let nba_summary = parse_nba_game_summary(&nba_json, "401910114", false).unwrap();
    let nba_cmd = MockSlash::new("nba", Some("standings")).with_str("conference", "east");
    handle_nba_command(
        &nba_cmd,
        &NbaCommandDeps {
            sub_repo: &subs,
            renderer: &renderer,
            now: Some(now),
            standings_fetcher: Some(Arc::new(|| {
                Box::pin(async {
                    Ok(NbaStandingsResult {
                        east: vec![NbaStandingRow {
                            seed: 1,
                            team_id: "2".to_owned(),
                            team_name: "Boston Celtics".to_owned(),
                            abbreviation: "BOS".to_owned(),
                            wins: 20,
                            losses: 5,
                            win_pct: ".800".to_owned(),
                            games_behind: "-".to_owned(),
                            streak: "W4".to_owned(),
                            last_ten: "8-2".to_owned(),
                            differential: "+7.5".to_owned(),
                        }],
                        west: Vec::new(),
                    })
                })
            })),
            schedule_fetcher: None,
            scoreboard_date_fetcher: None,
            summary_fetcher: None,
        },
    )
    .await
    .unwrap();
    assert!(nba_cmd.last_edit().embeds[0].fields[0]
        .value
        .contains("BOS"));

    assert!(build_nba_reveal_action_row("401910114").components[0]
        .custom_id
        .as_deref()
        .unwrap()
        .starts_with("nba_reveal:"));
    let nba_rev = MockReveal::new("nba_reveal:401910114");
    let nba_clone = nba_summary.clone();
    handle_nba_reveal_button(
        &nba_rev,
        &NbaRevealDeps {
            renderer: &renderer,
            cache: &cache,
            summary_fetcher: Some(Arc::new(move |_| {
                let s = nba_clone.clone();
                Box::pin(async move { Ok(s) })
            })),
        },
    )
    .await;
    assert_eq!(nba_rev.replies.lock().unwrap()[0].files.len(), 3);

    // EPL target parse + command + reveal
    let parsed_default = parse_epl_reveal_target("epl_reveal:401878746").unwrap();
    assert_eq!(parsed_default.competition_slug, "eng.1");
    assert_eq!(parsed_default.event_id, "401878746");
    let parsed_cup = parse_epl_reveal_target("epl_reveal:eng.fa:999").unwrap();
    assert_eq!(parsed_cup.competition_slug, "eng.fa");
    assert_eq!(parsed_cup.event_id, "999");
    let _ = build_epl_reveal_action_row("999", Some("eng.fa"));

    let epl_json: serde_json::Value =
        serde_json::from_str(&fixture_text("espn-epl-arsenal-bournemouth-20261213.json")).unwrap();
    let epl_summary = parse_epl_match_summary(epl_json, "401878746", "eng.1", false).unwrap();
    let epl_cmd = MockSlash::new("epl", Some("standings"));
    handle_epl_command(
        &epl_cmd,
        &EplCommandDeps {
            sub_repo: &subs,
            renderer: &renderer,
            now: Some(now),
            standings_fetcher: Some(Arc::new(|| {
                Box::pin(async {
                    Ok(EplStandingsResult {
                        league_name: "Premier League".to_owned(),
                        season_label: "2026-27".to_owned(),
                        rows: vec![EplStandingRow {
                            rank: 1,
                            team_abbrev: "ARS".to_owned(),
                            team_name: "Arsenal".to_owned(),
                            played: 15,
                            wins: 11,
                            draws: 3,
                            losses: 1,
                            goal_diff: "+21".to_owned(),
                            points: 36,
                        }],
                    })
                })
            })),
            schedule_fetcher: None,
            scoreboard_date_fetcher: None,
            summary_fetcher: None,
        },
    )
    .await
    .unwrap();
    assert!(epl_cmd.last_edit().embeds[0].fields[0]
        .value
        .contains("Arsenal"));

    let epl_rev = MockReveal::new("epl_reveal:401878746");
    let epl_clone = epl_summary.clone();
    handle_epl_reveal_button(
        &epl_rev,
        &EplRevealDeps {
            renderer: &renderer,
            cache: &cache,
            summary_fetcher: Some(Arc::new(move |_, _| {
                let s = epl_clone.clone();
                Box::pin(async move { Ok(s) })
            })),
        },
    )
    .await;
    assert_eq!(epl_rev.replies.lock().unwrap()[0].files.len(), 2);

    // LoL standings + strict Series MVP gating on `completed`
    let lol_incomplete = build_lol_fixture(false);
    let lol_complete = build_lol_fixture(true);
    let inc_payload = build_lol_reveal_payload(&lol_incomplete, None, None, &renderer)
        .await
        .unwrap();
    assert!(!inc_payload
        .files
        .iter()
        .any(|f| f.filename == "lol-series-mvp.png"));
    let comp_payload = build_lol_reveal_payload(&lol_complete, None, None, &renderer)
        .await
        .unwrap();
    assert!(comp_payload
        .files
        .iter()
        .any(|f| f.filename == "lol-series-mvp.png"));
    let single_payload = build_lol_reveal_payload(&lol_complete, Some(1), None, &renderer)
        .await
        .unwrap();
    assert!(!single_payload
        .files
        .iter()
        .any(|f| f.filename == "lol-series-mvp.png"));

    let lol_cmd = MockSlash::new("lol", Some("standings"));
    handle_lol_command(
        &lol_cmd,
        &LolCommandDeps {
            sub_repo: &subs,
            renderer: &renderer,
            riot_api_key: None,
            now: Some(now),
            standings_fetcher: Some(Arc::new(|_| {
                Box::pin(async {
                    Ok(LolStandingsResult {
                        league_slug: "lck".to_owned(),
                        league_name: "LCK".to_owned(),
                        tournament_slug: "lck_2026".to_owned(),
                        rows: vec![LolStandingRow {
                            rank: 1,
                            team_code: "T1".to_owned(),
                            team_name: "T1".to_owned(),
                            wins: 10,
                            losses: 1,
                            win_pct: ".909".to_owned(),
                        }],
                    })
                })
            })),
            schedule_fetcher: None,
            series_summary_fetcher: None,
            assets_loader: None,
        },
    )
    .await
    .unwrap();
    assert!(lol_cmd.last_edit().embeds[0].fields[0].value.contains("T1"));

    let lol_rev = MockReveal::new("lol_reveal:lol-1");
    let lol_inc_clone = lol_incomplete.clone();
    handle_lol_reveal_button(
        &lol_rev,
        &LolRevealDeps {
            renderer: &renderer,
            cache: &cache,
            riot_api_key: None,
            match_repo: None,
            summary_fetcher: Some(Arc::new(move |_| {
                let s = lol_inc_clone.clone();
                Box::pin(async move { Ok(s) })
            })),
            assets_loader: Some(Arc::new(|_, _| {
                Box::pin(async { sr_lol::create_empty_lol_chart_assets() })
            })),
        },
    )
    .await;
    assert!(!lol_rev.replies.lock().unwrap()[0]
        .files
        .iter()
        .any(|f| f.filename == "lol-series-mvp.png"));

    // Valorant standings + strict Series MVP gating on `completed`
    let mut val_complete = parse_vlr_match_html(
        &fixture_text("valorant-vlr-100t-fnc-2026.html"),
        &ParseVlrMatchOptions {
            match_id: "vlr:803557".to_owned(),
            tournament_name: None,
            scheduled_start_utc: None,
        },
    );
    val_complete.completed = true;
    let mut val_incomplete = val_complete.clone();
    val_incomplete.completed = false;

    let val_inc_payload = build_valorant_reveal_payload(&val_incomplete, None, None, &renderer)
        .await
        .unwrap();
    assert!(!val_inc_payload
        .files
        .iter()
        .any(|f| f.filename == "valorant-series-mvp.png"));
    let val_comp_payload = build_valorant_reveal_payload(&val_complete, None, None, &renderer)
        .await
        .unwrap();
    assert!(val_comp_payload
        .files
        .iter()
        .any(|f| f.filename == "valorant-series-mvp.png"));
    let val_map_payload = build_valorant_reveal_payload(&val_complete, Some(1), None, &renderer)
        .await
        .unwrap();
    assert!(val_map_payload
        .files
        .iter()
        .any(|f| f.filename == "valorant-map-1-mvp.png"));
    assert!(!val_map_payload
        .files
        .iter()
        .any(|f| f.filename == "valorant-series-mvp.png"));

    let val_cmd = MockSlash::new("valorant", Some("standings"));
    handle_valorant_command(
        &val_cmd,
        &ValorantCommandDeps {
            sub_repo: &subs,
            renderer: &renderer,
            riot_api_key: None,
            now: Some(now),
            standings_fetcher: Some(Arc::new(|_| {
                Box::pin(async {
                    Ok(ValorantStandingsResult {
                        league_slug: sr_valorant::ValorantStandingsLeagueSlug::VctPacific,
                        league_name: "VCT Pacific".to_owned(),
                        tournament_name: "Kickoff 2026".to_owned(),
                        rows: vec![ValorantStandingRow {
                            rank: 1,
                            team_id: "prx".to_owned(),
                            team_code: "PRX".to_owned(),
                            team_name: "Paper Rex".to_owned(),
                            points: 12,
                        }],
                    })
                })
            })),
            schedule_fetcher: None,
            series_summary_fetcher: None,
            assets_loader: None,
        },
    )
    .await
    .unwrap();
    assert!(val_cmd.last_edit().embeds[0]
        .description
        .as_deref()
        .unwrap()
        .contains("PRX"));

    let val_rev = MockReveal::new("valorant_reveal:vlr:803557");
    let val_inc_clone = val_incomplete.clone();
    handle_valorant_reveal_button(
        &val_rev,
        &ValorantRevealDeps {
            renderer: &renderer,
            cache: &cache,
            riot_api_key: None,
            match_repo: None,
            summary_fetcher: Some(Arc::new(move |_| {
                let s = val_inc_clone.clone();
                Box::pin(async move { Ok(s) })
            })),
            assets_loader: Some(Arc::new(|_, _| {
                Box::pin(async { sr_valorant::create_empty_valorant_chart_assets() })
            })),
        },
    )
    .await;
    assert!(!val_rev.replies.lock().unwrap()[0]
        .files
        .iter()
        .any(|f| f.filename == "valorant-series-mvp.png"));

    // CS2 standings + strict Series MVP gating on `completed`
    let mut cs2_complete = parse_dust2_match_html(
        &fixture_text("cs2-dust2-navi-furia-2026.html"),
        "dust2:2400796",
        &Cs2MatchOverrides::default(),
    );
    cs2_complete.completed = true;
    let mut cs2_incomplete = cs2_complete.clone();
    cs2_incomplete.completed = false;

    let cs2_inc_payload = build_cs2_reveal_payload(&cs2_incomplete, None, None, &renderer)
        .await
        .unwrap();
    assert!(!cs2_inc_payload
        .files
        .iter()
        .any(|f| f.filename == "cs2-series-mvp.png"));
    let cs2_comp_payload = build_cs2_reveal_payload(&cs2_complete, None, None, &renderer)
        .await
        .unwrap();
    assert!(cs2_comp_payload
        .files
        .iter()
        .any(|f| f.filename == "cs2-series-mvp.png"));

    let cs2_cmd = MockSlash::new("cs2", Some("standings"));
    handle_cs2_command(
        &cs2_cmd,
        &Cs2CommandDeps {
            sub_repo: &subs,
            renderer: &renderer,
            now: Some(now),
            standings_fetcher: Some(Arc::new(|_| {
                Box::pin(async {
                    Ok(Cs2StandingsResult {
                        region: Cs2StandingsRegion::Global,
                        as_of_date: "2026-12-30".to_owned(),
                        rows: vec![Cs2StandingsRow {
                            rank: 1,
                            points: 1950,
                            team_name: "Natus Vincere".to_owned(),
                            team_code: "NAVI".to_owned(),
                            canonical_id: "navi".to_owned(),
                            roster: Vec::new(),
                        }],
                    })
                })
            })),
            schedule_fetcher: None,
            results_fetcher: None,
            series_summary_fetcher: None,
            assets_loader: None,
        },
    )
    .await
    .unwrap();
    assert!(cs2_cmd.last_edit().embeds[0]
        .description
        .as_deref()
        .unwrap()
        .contains("NAVI"));

    let cs2_rev = MockReveal::new("cs2_reveal:dust2:2400796");
    let cs2_inc_clone = cs2_incomplete.clone();
    handle_cs2_reveal_button(
        &cs2_rev,
        &Cs2RevealDeps {
            renderer: &renderer,
            cache: &cache,
            match_repo: None,
            summary_fetcher: Some(Arc::new(move |_, _| {
                let s = cs2_inc_clone.clone();
                Box::pin(async move { Ok(s) })
            })),
            assets_loader: Some(Arc::new(|_, _| {
                Box::pin(async { sr_cs2::create_empty_cs2_chart_assets() })
            })),
        },
    )
    .await;
    assert!(!cs2_rev.replies.lock().unwrap()[0]
        .files
        .iter()
        .any(|f| f.filename == "cs2-series-mvp.png"));

    // Schedule filtering returns spoiler-free embed.
    let sched_cmd = MockSlash::new("nba", Some("schedule")).with_str("team", "Lakers");
    handle_nba_command(
        &sched_cmd,
        &NbaCommandDeps {
            sub_repo: &subs,
            renderer: &renderer,
            now: Some(now),
            standings_fetcher: None,
            schedule_fetcher: Some(Arc::new(|_| {
                Box::pin(async {
                    Ok(vec![CanonicalMatch {
                        league_code: LeagueCode::Nba,
                        source: "espn".to_owned(),
                        competition_slug: None,
                        external_match_id: "m1".to_owned(),
                        dedup_key: "nba:m1".to_owned(),
                        tournament_name: "NBA".to_owned(),
                        home_team_id: "13".to_owned(),
                        away_team_id: "2".to_owned(),
                        home_name: "Los Angeles Lakers".to_owned(),
                        away_name: "Boston Celtics".to_owned(),
                        scheduled_start_utc: "2026-12-31T03:00:00Z".to_owned(),
                        status: MatchStatus::Scheduled,
                        period: None,
                        display_clock: None,
                        status_detail_name: None,
                        result: None,
                    }])
                })
            })),
            scoreboard_date_fetcher: None,
            summary_fetcher: None,
        },
    )
    .await
    .unwrap();
    assert!(sched_cmd.last_edit().embeds[0]
        .description
        .as_deref()
        .unwrap()
        .contains("Boston Celtics @ Los Angeles Lakers"));

    assert!(renderer.calls.load(Ordering::SeqCst) > 10);

    // Preview CLI arg parsing
    let (target, league, dry_run, event_id) = parse_preview_args(&[
        "sport-reporter".to_owned(),
        "--preview".to_owned(),
        "cs2-graphs".to_owned(),
        "2400796".to_owned(),
        "--dry-run".to_owned(),
    ]);
    assert_eq!(target, "cs2-graphs");
    assert_eq!(league, LeagueCode::Cs2);
    assert!(dry_run);
    assert_eq!(event_id.as_deref(), Some("2400796"));
}

#[tokio::test]
async fn sport_reporter_binary_render_worker_smoke_test() {
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_sport-reporter"));
    let cfg = WorkerPoolConfig {
        program: bin,
        args: vec!["--render-worker".to_owned()],
        idle_timeout: Duration::from_secs(10),
        render_timeout: Duration::from_secs(30),
        env: Vec::new(),
    };
    let pool = RenderWorkerPool::with_config(cfg);
    assert!(pool.worker_pid().is_none());

    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32"><rect width="64" height="32" fill="#0ea5e9"/></svg>"##;
    let png = pool
        .render_svg(svg)
        .await
        .expect("render via sport-reporter --render-worker");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(pool.worker_pid().is_some());

    pool.shutdown().await;
    assert!(pool.worker_pid().is_none());
}
