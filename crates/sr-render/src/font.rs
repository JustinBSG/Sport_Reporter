//! Font discovery and one-time `fontdb::Database` loading matching `src/core/svgRenderer.ts`.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use resvg::usvg::fontdb;

const FONT_FILE_CANDIDATES: &[(&str, &[&str])] = &[
    (
        "DejaVu Sans",
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        ],
    ),
    (
        "Liberation Sans",
        &[
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ],
    ),
    (
        "Arial",
        &["C:/Windows/Fonts/arial.ttf", "C:/Windows/Fonts/arialbd.ttf"],
    ),
    (
        "Arial",
        &[
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        ],
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontConfig {
    pub load_system_fonts: bool,
    pub font_files: Vec<PathBuf>,
    pub default_font_family: &'static str,
}

/// Detects the first available font family matching `FONT_FILE_CANDIDATES` in TS.
pub fn detect_font_config() -> FontConfig {
    for (family, files) in FONT_FILE_CANDIDATES {
        let existing: Vec<PathBuf> = files
            .iter()
            .map(PathBuf::from)
            .filter(|path| path.is_file())
            .collect();
        if !existing.is_empty() {
            return FontConfig {
                load_system_fonts: false,
                font_files: existing,
                default_font_family: family,
            };
        }
    }

    FontConfig {
        load_system_fonts: true,
        font_files: Vec::new(),
        default_font_family: "DejaVu Sans",
    }
}

/// Loads fonts described by `config` into a shared `fontdb::Database`.
///
/// If configured font files are empty or none can be loaded, falls back to loading system fonts.
pub fn load_font_database(config: &FontConfig) -> Arc<fontdb::Database> {
    let mut db = fontdb::Database::new();

    if config.load_system_fonts {
        db.load_system_fonts();
    } else {
        for path in &config.font_files {
            if let Err(err) = db.load_font_file(path) {
                tracing::warn!(path = %path.display(), error = %err, "failed to load font file");
            }
        }
        if db.is_empty() {
            tracing::warn!("no configured font files loaded; falling back to system fonts");
            db.load_system_fonts();
        }
    }

    db.set_sans_serif_family(config.default_font_family);
    Arc::new(db)
}

/// Returns the process-wide cached font configuration.
pub fn global_font_config() -> &'static FontConfig {
    static CONFIG: OnceLock<FontConfig> = OnceLock::new();
    CONFIG.get_or_init(detect_font_config)
}

/// Returns the process-wide cached `fontdb::Database`, initialized at most once.
pub fn global_font_database() -> Arc<fontdb::Database> {
    static DB: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
    Arc::clone(DB.get_or_init(|| load_font_database(global_font_config())))
}
