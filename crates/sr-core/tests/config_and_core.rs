use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use sr_core::config::{
    load_env, load_env_with_cwd, resolve_path_from_cwd, LogLevel, DEFAULT_LOL_ESPORTS_API_KEY,
};
use sr_core::domain::LeagueCode;
use sr_core::embed::{
    ActionRow, Button, EmbedBuilder, EmbedField, OutgoingMessage,
    MESSAGE_FLAG_SUPPRESS_NOTIFICATIONS,
};
use sr_core::embed_chunker::{
    chunk_field_lines, fit_lines_within_single_field, paginate_embed_fields,
    DISCORD_EMBED_SAFE_MAX_FIELDS, DISCORD_EMBED_SAFE_TOTAL_CHARS,
};
use sr_core::league_branding::get_league_branding;
use sr_core::logger::JsonEventFormatter;
use tracing_subscriber::fmt::MakeWriter;

#[test]
fn env_config_loader_matches_ts_validation_and_volume_rules() {
    let base_cwd = Path::new(if cfg!(windows) {
        r"F:\workspace"
    } else {
        "/workspace"
    });

    let config = load_env_with_cwd(
        [
            ("DISCORD_BOT_TOKEN", "  token-123  "),
            ("DISCORD_CLIENT_ID", "111111"),
            ("DISCORD_GUILD_ID", "222222"),
        ],
        base_cwd,
    )
    .expect("valid dev env");
    assert_eq!(config.discord_bot_token, "token-123");
    assert_eq!(config.discord_client_id, "111111");
    assert_eq!(config.discord_guild_id, "222222");
    assert_eq!(config.node_env, "development");
    assert_eq!(config.log_level, LogLevel::Info);
    assert_eq!(config.data_dir, resolve_path_from_cwd("./data", base_cwd));
    assert_eq!(config.db_path, config.data_dir.join("sport_reporter.db"));
    assert_eq!(config.backups_dir, config.data_dir.join("backups"));
    assert_eq!(config.lol_esports_api_key, DEFAULT_LOL_ESPORTS_API_KEY);
    assert_eq!(config.valorant_esports_api_key, DEFAULT_LOL_ESPORTS_API_KEY);

    let err = load_env(Vec::<(&str, &str)>::new()).expect_err("missing vars must fail");
    assert!(err.message.contains("DISCORD_BOT_TOKEN"));
    assert!(err.message.contains("DISCORD_CLIENT_ID"));
    assert!(err.message.contains("DISCORD_GUILD_ID"));

    let prod = load_env_with_cwd(
        [
            ("NODE_ENV", "production"),
            ("DISCORD_BOT_TOKEN", "t"),
            ("DISCORD_CLIENT_ID", "c"),
            ("DISCORD_GUILD_ID", "g"),
            ("LOL_ESPORTS_API_KEY", "custom-lol"),
        ],
        base_cwd,
    )
    .expect("valid prod env");
    assert_eq!(prod.data_dir, resolve_path_from_cwd("/data", base_cwd));
    assert_eq!(prod.lol_esports_api_key, "custom-lol");
    assert_eq!(prod.valorant_esports_api_key, "custom-lol");

    let railway_default = load_env_with_cwd(
        [
            ("DISCORD_BOT_TOKEN", "t"),
            ("DISCORD_CLIENT_ID", "c"),
            ("DISCORD_GUILD_ID", "g"),
            ("RAILWAY_VOLUME_MOUNT_PATH", "/data"),
        ],
        base_cwd,
    )
    .expect("railway default");
    let expected_vol = resolve_path_from_cwd("/data", base_cwd);
    assert_eq!(railway_default.data_dir, expected_vol);
    assert!(railway_default.data_dir_warning.is_none());

    for bad_data_dir in ["./data", "/app/data", "/data2"] {
        let cfg = load_env_with_cwd(
            [
                ("DISCORD_BOT_TOKEN", "t"),
                ("DISCORD_CLIENT_ID", "c"),
                ("DISCORD_GUILD_ID", "g"),
                ("RAILWAY_VOLUME_MOUNT_PATH", "/data"),
                ("DATA_DIR", bad_data_dir),
            ],
            base_cwd,
        )
        .expect("out-of-volume should warn and fallback");
        assert_eq!(cfg.data_dir, expected_vol);
        assert!(cfg
            .data_dir_warning
            .as_deref()
            .is_some_and(|w| w.contains("RAILWAY_VOLUME_MOUNT_PATH")));
    }

    for valid_data_dir in ["/data", "/data/custom"] {
        let cfg = load_env_with_cwd(
            [
                ("DISCORD_BOT_TOKEN", "t"),
                ("DISCORD_CLIENT_ID", "c"),
                ("DISCORD_GUILD_ID", "g"),
                ("RAILWAY_VOLUME_MOUNT_PATH", "/data"),
                ("DATA_DIR", valid_data_dir),
            ],
            base_cwd,
        )
        .expect("inside volume");
        assert_eq!(
            cfg.data_dir,
            resolve_path_from_cwd(valid_data_dir, base_cwd)
        );
        assert!(cfg.data_dir_warning.is_none());
    }

    let invalid_level = load_env_with_cwd(
        [
            ("DISCORD_BOT_TOKEN", "t"),
            ("DISCORD_CLIENT_ID", "c"),
            ("DISCORD_GUILD_ID", "g"),
            ("LOG_LEVEL", "verbose"),
        ],
        base_cwd,
    );
    assert!(invalid_level.unwrap_err().message.contains("LOG_LEVEL"));
}

#[test]
fn league_branding_matches_explicit_and_inferred_rules() {
    assert_eq!(
        get_league_branding(None, "UEFA Champions League").league_code,
        Some(LeagueCode::Epl)
    );
    assert_eq!(
        get_league_branding(None, "Carabao Cup").league_code,
        Some(LeagueCode::Epl)
    );
    assert_eq!(
        get_league_branding(None, "PGL Major Copenhagen").league_code,
        Some(LeagueCode::Cs2)
    );
    assert_eq!(
        get_league_branding(None, "VCT Masters Tokyo").league_code,
        Some(LeagueCode::Valorant)
    );
    assert_eq!(
        get_league_branding(None, "LCK Spring 2026").league_code,
        Some(LeagueCode::Lol)
    );
    assert_eq!(
        get_league_branding(None, "NBA Finals").league_code,
        Some(LeagueCode::Nba)
    );
    assert_eq!(
        get_league_branding(None, "Unknown Invitational").league_code,
        None
    );
    assert_eq!(
        get_league_branding(Some(LeagueCode::Cs2), "NBA").color,
        0xde9b35
    );
}

#[test]
fn embed_builder_and_chunker_respect_discord_limits() {
    let embed = EmbedBuilder::new()
        .color(0xe85d04)
        .title("Test")
        .description("Desc")
        .author("Author")
        .footer("Footer")
        .field("F1", "V1", true)
        .build();
    let json = serde_json::to_value(&embed).expect("serializable");
    assert_eq!(json["color"], 0xe85d04);
    assert_eq!(json["fields"][0]["inline"], true);

    let msg = OutgoingMessage::from_embed(embed)
        .with_components(vec![ActionRow::new(vec![Button::primary("id", "Reveal")])])
        .silent();
    assert_eq!(msg.flags, Some(MESSAGE_FLAG_SUPPRESS_NOTIFICATIONS));

    let chunks = chunk_field_lines(&["12345", "67890", "abcdefghi"], 8);
    assert_eq!(chunks, vec!["12345", "67890", "abcde..."]);

    let fitted = fit_lines_within_single_field(&["line1", "line2", "line3"], 11);
    assert_eq!(fitted, "line1\nline2");

    let emoji_chunk = chunk_field_lines(&["🏀🏀🏀🏀🏀🏀"], 10);
    assert_eq!(emoji_chunk[0], "🏀🏀🏀...");

    let many_fields: Vec<EmbedField> = (0..25)
        .map(|i| EmbedField::new(format!("F{i}"), "ok"))
        .collect();
    let pages = paginate_embed_fields(|_| EmbedBuilder::new().title("Page"), &many_fields);
    assert_eq!(pages.len(), 2);
    assert_eq!(
        pages[0].as_embed().fields.len(),
        DISCORD_EMBED_SAFE_MAX_FIELDS
    );
    assert_eq!(pages[1].as_embed().fields.len(), 5);

    let large_fields: Vec<EmbedField> = (0..7)
        .map(|i| EmbedField::new(format!("F{i}"), "x".repeat(950)))
        .collect();
    let char_pages = paginate_embed_fields(
        |_| EmbedBuilder::new().description("d".repeat(200)),
        &large_fields,
    );
    assert_eq!(char_pages.len(), 2);
    let page0_chars: usize = char_pages[0]
        .as_embed()
        .fields
        .iter()
        .map(|f| f.name.len() + f.value.len())
        .sum::<usize>()
        + 200;
    assert!(page0_chars <= DISCORD_EMBED_SAFE_TOTAL_CHARS);
}

#[derive(Clone, Default)]
struct BufferWriter(Arc<Mutex<Vec<u8>>>);

struct BufferGuard(Arc<Mutex<Vec<u8>>>);

impl io::Write for BufferGuard {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for BufferWriter {
    type Writer = BufferGuard;

    fn make_writer(&'a self) -> Self::Writer {
        BufferGuard(Arc::clone(&self.0))
    }
}

#[test]
fn json_event_formatter_emits_structured_json() {
    let writer = BufferWriter::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(writer.clone())
        .event_format(JsonEventFormatter)
        .finish();

    tracing::subscriber::with_default(subscriber, || {
        tracing::info!(guildId = "guild-1", count = 3u64, "Dispatched digest");
    });

    let bytes = writer.0.lock().unwrap().clone();
    let line = String::from_utf8(bytes).expect("utf8 log");
    let parsed: Value = serde_json::from_str(line.trim()).expect("valid json log line");
    assert_eq!(parsed["service"], "sport-reporter");
    assert_eq!(parsed["level"], "info");
    assert_eq!(parsed["guildId"], "guild-1");
    assert_eq!(parsed["count"], 3);
    assert_eq!(parsed["msg"], "Dispatched digest");
}
