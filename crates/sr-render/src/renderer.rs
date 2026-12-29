//! Direct in-process SVG-to-PNG rendering backed by `resvg` 0.51.

use std::sync::{Arc, OnceLock};

use resvg::tiny_skia;
use resvg::usvg::{self, fontdb};

use crate::error::RenderError;
use crate::font::{global_font_config, global_font_database};

/// Stateful renderer holding a loaded `fontdb::Database` and `FontdbResolver` reused across charts.
#[derive(Debug)]
pub struct RenderEngine {
    font_db: Arc<fontdb::Database>,
    font_resolver: usvg::FontdbResolver,
    default_font_family: String,
}

impl Default for RenderEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderEngine {
    /// Creates a renderer using the process-wide cached font database and detected default family.
    pub fn new() -> Self {
        let cfg = global_font_config();
        let db = global_font_database();
        Self::from_font_database(db, cfg.default_font_family)
    }

    /// Creates a renderer from an existing shared `fontdb::Database` and default font family.
    pub fn from_font_database(
        font_db: Arc<fontdb::Database>,
        default_font_family: impl Into<String>,
    ) -> Self {
        let resolver_db = Arc::clone(&font_db);
        let font_resolver = usvg::FontdbResolver::new(move || resolver_db);
        Self {
            font_db,
            font_resolver,
            default_font_family: default_font_family.into(),
        }
    }

    pub fn font_db(&self) -> &Arc<fontdb::Database> {
        &self.font_db
    }

    pub fn default_font_family(&self) -> &str {
        &self.default_font_family
    }

    /// Renders an SVG document at its original size (`fitTo: original`) to PNG bytes.
    pub fn svg_to_png(&self, svg: &str) -> Result<Vec<u8>, RenderError> {
        let opt = usvg::Options {
            font_family: self.default_font_family.clone(),
            ..usvg::Options::default()
        };
        let resolvers = usvg::Resolvers {
            font: &self.font_resolver,
            ..usvg::Resolvers::default()
        };
        let tree = usvg::Tree::from_str(svg, &opt, &resolvers)
            .map_err(|err| RenderError::InvalidSvg(err.to_string()))?;

        let size = tree.size();
        let width = dimension_to_u32(size.width())?;
        let height = dimension_to_u32(size.height())?;

        let mut pixmap = tiny_skia::Pixmap::new(width, height)
            .ok_or(RenderError::InvalidDimensions { width, height })?;
        resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());

        pixmap
            .encode_png()
            .map_err(|err| RenderError::Encode(err.to_string()))
    }
}

fn dimension_to_u32(val: f32) -> Result<u32, RenderError> {
    let rounded = f64::from(val).round();
    if !rounded.is_finite() || rounded < 1.0 || rounded > f64::from(u32::MAX) {
        return Err(RenderError::InvalidDimensions {
            width: 0,
            height: 0,
        });
    }
    Ok(rounded as u32)
}

/// Returns the lazy global `RenderEngine` instance.
///
/// Only initialized when direct rendering is called; the worker pool does not touch this.
pub fn global_render_engine() -> &'static RenderEngine {
    static ENGINE: OnceLock<RenderEngine> = OnceLock::new();
    ENGINE.get_or_init(RenderEngine::new)
}

/// Convenience helper for direct in-process rendering.
///
/// Production bot code should prefer [`crate::RenderWorkerPool`] so `fontdb`/`resvg` stay isolated
/// in the idle-exiting worker subprocess.
pub fn svg_to_png_direct(svg: &str) -> Result<Vec<u8>, RenderError> {
    global_render_engine().svg_to_png(svg)
}
