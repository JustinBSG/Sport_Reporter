//! Direct in-process SVG-to-PNG rendering backed by `resvg` 0.51 with reusable buffers,
//! bit-exact parallel path/gradient band rasterization, exact zero-crossing foreground band runs,
//! and fast RGB24 `fdeflate` PNG encoding.

use std::sync::{Arc, Mutex, OnceLock};

use resvg::tiny_skia;
use resvg::usvg::{self, fontdb};

use crate::band_pool::BandPool;
use crate::error::RenderError;
use crate::exact_grad;
use crate::font::{global_font_config, global_font_database, CachingFontResolver};
use crate::png_enc::{encode_pixmap_fast, RowFilter};

const MAX_RENDER_LANES: usize = 8;

#[derive(Debug, Default)]
struct RenderScratch {
    pixmap: Option<tiny_skia::Pixmap>,
    mask: Option<tiny_skia::Mask>,
    row_buf: Vec<u8>,
}

/// Stateful renderer holding a loaded `fontdb::Database`, caching `FontResolver`, persistent
/// band-rendering thread pool, and reusable pixel/mask/row scratch buffers.
#[derive(Debug)]
pub struct RenderEngine {
    font_db: Arc<fontdb::Database>,
    font_resolver: CachingFontResolver,
    default_font_family: String,
    options: usvg::Options,
    band_pool: BandPool,
    scratch: Mutex<RenderScratch>,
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
        let default_font_family = default_font_family.into();
        let options = usvg::Options {
            font_family: default_font_family.clone(),
            ..usvg::Options::default()
        };
        let font_resolver = CachingFontResolver::new(Arc::clone(&font_db));
        Self {
            font_db,
            font_resolver,
            default_font_family,
            options,
            band_pool: BandPool::new(MAX_RENDER_LANES),
            scratch: Mutex::new(RenderScratch::default()),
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
        let mut out = Vec::new();
        self.svg_to_png_into(svg, &mut out)?;
        Ok(out)
    }

    /// Renders `svg` into a caller-owned reusable `out` buffer using persistent scratch buffers
    /// and bit-exact parallel band rendering.
    pub fn svg_to_png_into(&self, svg: &str, out: &mut Vec<u8>) -> Result<(), RenderError> {
        let mut scratch = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
        self.render_with_scratch(svg, &mut scratch, true, out)
    }

    /// Renders a batch of SVGs concurrently across the engine's persistent thread pool (without
    /// nested band parallelism), producing bit-identical PNG bytes to `svg_to_png`.
    pub fn render_batch(&self, svgs: &[&str]) -> Vec<Result<Vec<u8>, RenderError>> {
        if svgs.len() <= 1 || self.band_pool.lanes() <= 1 {
            return svgs.iter().map(|svg| self.svg_to_png(svg)).collect();
        }

        type RenderSlot = Mutex<Option<Result<Vec<u8>, RenderError>>>;
        let slots: Vec<RenderSlot> = (0..svgs.len()).map(|_| Mutex::new(None)).collect();

        let chunk_size = self.band_pool.lanes().clamp(1, 8);
        for chunk_start in (0..svgs.len()).step_by(chunk_size) {
            let chunk_end = (chunk_start + chunk_size).min(svgs.len());
            let count = chunk_end - chunk_start;
            self.band_pool.for_each_sync(count, |offset| {
                let idx = chunk_start + offset;
                let mut local_scratch = RenderScratch::default();
                let mut png = Vec::new();
                let res = self
                    .render_with_scratch(svgs[idx], &mut local_scratch, false, &mut png)
                    .map(|()| png);
                *slots[idx].lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
            });
        }

        slots
            .into_iter()
            .map(|slot| {
                slot.into_inner()
                    .unwrap_or_else(|e| e.into_inner())
                    .unwrap_or_else(|| {
                        Err(RenderError::WorkerIo("missing batch result".to_owned()))
                    })
            })
            .collect()
    }

    fn render_with_scratch(
        &self,
        svg: &str,
        scratch: &mut RenderScratch,
        allow_parallel_bands: bool,
        out: &mut Vec<u8>,
    ) -> Result<(), RenderError> {
        let resolvers = usvg::Resolvers {
            font: &self.font_resolver,
            ..usvg::Resolvers::default()
        };
        let tree = usvg::Tree::from_str(svg, &self.options, &resolvers)
            .map_err(|err| RenderError::InvalidSvg(err.to_string()))?;

        let size = tree.size();
        let width = dimension_to_u32(size.width())?;
        let height = dimension_to_u32(size.height())?;

        let needs_new = scratch
            .pixmap
            .as_ref()
            .is_none_or(|pm| pm.width() != width || pm.height() != height);
        if needs_new {
            scratch.pixmap = Some(
                tiny_skia::Pixmap::new(width, height)
                    .ok_or(RenderError::InvalidDimensions { width, height })?,
            );
        }
        let RenderScratch {
            pixmap,
            mask,
            row_buf,
        } = scratch;
        let pixmap = pixmap.as_mut().expect("pixmap initialized");

        if allow_parallel_bands && self.band_pool.lanes() > 1 {
            self.render_tree_exact(&tree, mask, pixmap);
        } else {
            pixmap.data_mut().fill(0);
            resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
        }

        encode_pixmap_fast(pixmap.as_ref(), RowFilter::Sub, row_buf, out)
    }

    /// Renders `tree` in exact painter's order with zero pixel drift vs single-threaded
    /// `resvg::render`:
    /// 1. Heavy unstroked filled paths (rects, rounded rects, polygons, linear/radial gradients)
    ///    use `exact_grad` across `BandPool` with exact full-canvas `(x + 0.5, y + 0.5)` coords.
    /// 2. Runs of remaining foreground nodes are split only along strictly zero-crossing Y cuts
    ///    where every node inside a band satisfies exact `f32` `((bb.y() - band_top) - bb.y()) == -band_top`.
    /// 3. Everything else renders unclipped on the full canvas.
    fn render_tree_exact(
        &self,
        tree: &usvg::Tree,
        mask: &mut Option<tiny_skia::Mask>,
        pixmap: &mut tiny_skia::Pixmap,
    ) {
        let children = tree.root().children();
        let width = pixmap.width();
        let height = pixmap.height();

        if children.is_empty() || children.iter().any(needs_full_canvas_fallback) {
            pixmap.data_mut().fill(0);
            resvg::render(tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
            return;
        }

        let mut prepared: Vec<Option<exact_grad::ExactPathFill<'_>>> =
            Vec::with_capacity(children.len());
        let mut has_accel = false;
        for node in children {
            let fill = exact_grad::try_prepare_path_fill(node, width, height);
            if fill.is_some() {
                has_accel = true;
            }
            prepared.push(fill);
        }

        if !has_accel && children.len() < 48 {
            pixmap.data_mut().fill(0);
            resvg::render(tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
            return;
        }

        let skip_clear = prepared[0]
            .as_ref()
            .is_some_and(|r| r.is_opaque_full_bleed(width, height));
        if !skip_clear {
            pixmap.data_mut().fill(0);
        }

        let mut i = 0usize;
        while i < children.len() {
            if let Some(ref fill) = prepared[i] {
                fill.render(&self.band_pool, mask, pixmap);
                i += 1;
                continue;
            }
            if has_non_solid_paint(&children[i]) {
                render_node_full_canvas(&children[i], &mut pixmap.as_mut());
                i += 1;
                continue;
            }
            let start = i;
            while i < children.len() && prepared[i].is_none() && !has_non_solid_paint(&children[i])
            {
                i += 1;
            }
            let run = &children[start..i];
            if run.len() >= 16 && self.band_pool.lanes() > 1 {
                render_zero_crossing_run(&self.band_pool, run, width, height, pixmap);
            } else {
                let mut pm = pixmap.as_mut();
                for node in run {
                    render_node_full_canvas(node, &mut pm);
                }
            }
        }
    }
}

fn needs_full_canvas_fallback(node: &usvg::Node) -> bool {
    match node {
        usvg::Node::Group(g) => !g.filters().is_empty(),
        usvg::Node::Path(p) => {
            node.abs_layer_bounding_box().is_none()
                && p.stroke()
                    .is_some_and(|s| !matches!(s.paint(), usvg::Paint::Color(_)))
        }
        _ => false,
    }
}

/// Splits `run` along strictly empty horizontal rows (`0` overlapping nodes) and verifies exact
/// `f32` shift identity for every node in each band, guaranteeing zero seam clipping and zero
/// rounding drift vs full-canvas rendering.
fn render_zero_crossing_run(
    pool: &BandPool,
    run: &[usvg::Node],
    width: u32,
    height: u32,
    pixmap: &mut tiny_skia::Pixmap,
) {
    let h = height as usize;
    let mut covered = vec![false; h];
    let mut node_spans: Vec<(usize, usize)> = Vec::with_capacity(run.len());
    let mut has_gradient_or_unknown = false;

    for node in run {
        let Some((y0, y1)) = conservative_node_y_span(node, h) else {
            has_gradient_or_unknown = true;
            break;
        };
        if has_non_solid_paint(node) {
            has_gradient_or_unknown = true;
            break;
        }
        node_spans.push((y0, y1));
        for flag in &mut covered[y0..y1] {
            *flag = true;
        }
    }

    if has_gradient_or_unknown {
        let mut pm = pixmap.as_mut();
        for node in run {
            render_node_full_canvas(node, &mut pm);
        }
        return;
    }

    // Collect contiguous occupied Y intervals `[iy0..iy1]` (strictly separated by uncovered rows).
    let mut intervals: Vec<(usize, usize)> = Vec::new();
    let mut y = 0usize;
    while y < h {
        if !covered[y] {
            y += 1;
            continue;
        }
        let iy0 = y;
        while y < h && covered[y] {
            y += 1;
        }
        intervals.push((iy0, y));
    }

    if intervals.len() < 2 {
        let mut pm = pixmap.as_mut();
        for node in run {
            render_node_full_canvas(node, &mut pm);
        }
        return;
    }

    // Assign each node to its single unique interval and verify exact f32 translation identity.
    let mut buckets: Vec<Vec<usize>> = (0..intervals.len()).map(|_| Vec::new()).collect();
    for (ni, &(y0, y1)) in node_spans.iter().enumerate() {
        let Some(bi) = intervals.iter().position(|&(a, b)| y0 >= a && y1 <= b) else {
            let mut pm = pixmap.as_mut();
            for node in run {
                render_node_full_canvas(node, &mut pm);
            }
            return;
        };
        let band_top = intervals[bi].0 as f32;
        if band_top != 0.0 {
            if let Some(bb) = run[ni].abs_layer_bounding_box() {
                if (bb.y() - band_top) - bb.y() != -band_top {
                    let mut pm = pixmap.as_mut();
                    for node in run {
                        render_node_full_canvas(node, &mut pm);
                    }
                    return;
                }
            } else if let usvg::Node::Path(p) = &run[ni] {
                let ty = p.abs_transform().ty;
                if (ty - band_top) - ty != -band_top {
                    let mut pm = pixmap.as_mut();
                    for node in run {
                        render_node_full_canvas(node, &mut pm);
                    }
                    return;
                }
            }
        }
        buckets[bi].push(ni);
    }

    // Render disjoint occupied intervals concurrently across `pool`.
    let stride = width as usize * 4;
    let data = pixmap.data_mut();
    let mut slices: Vec<(usize, usize, Mutex<&mut [u8]>)> = Vec::with_capacity(intervals.len());
    let mut rest = data;
    let mut cursor_y = 0usize;
    for &(iy0, iy1) in &intervals {
        let (_, tail) = rest.split_at_mut((iy0 - cursor_y) * stride);
        let (mid, after) = tail.split_at_mut((iy1 - iy0) * stride);
        rest = after;
        cursor_y = iy1;
        slices.push((iy0, iy1 - iy0, Mutex::new(mid)));
    }

    pool.for_each_sync(intervals.len(), |bi| {
        let (band_y, band_h, ref lock) = slices[bi];
        let mut slice = lock.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut sub_pm) = tiny_skia::PixmapMut::from_bytes(&mut slice, width, band_h as u32)
        else {
            return;
        };
        let band_top = band_y as f32;
        for &ni in &buckets[bi] {
            render_node_shifted_exact(&run[ni], band_top, &mut sub_pm);
        }
    });
}

fn conservative_node_y_span(node: &usvg::Node, h: usize) -> Option<(usize, usize)> {
    let (top, bottom, pad) = if let Some(bb) = node.abs_layer_bounding_box() {
        let pad = match node {
            usvg::Node::Path(p) => p.stroke().map_or(2.0, |s| s.width().get() * 0.5 + 3.0),
            usvg::Node::Group(_) => 4.0,
            _ => 3.0,
        };
        (bb.top(), bb.bottom(), pad)
    } else if let usvg::Node::Path(p) = node {
        let bb = p.data().bounds().transform(p.abs_transform())?;
        let pad = p.stroke().map_or(2.0, |s| s.width().get() * 0.5 + 3.0);
        (bb.top(), bb.bottom(), pad)
    } else {
        return None;
    };
    let y0 = (top - pad).floor().clamp(0.0, h as f32) as usize;
    let y1 = (bottom + pad).ceil().clamp(0.0, h as f32) as usize;
    if y1 <= y0 {
        return Some((0, 0));
    }
    Some((y0, y1))
}

fn has_non_solid_paint(node: &usvg::Node) -> bool {
    match node {
        usvg::Node::Path(p) => {
            p.fill()
                .is_some_and(|f| !matches!(f.paint(), usvg::Paint::Color(_)))
                || p.stroke()
                    .is_some_and(|s| !matches!(s.paint(), usvg::Paint::Color(_)))
        }
        usvg::Node::Group(g) => {
            !g.filters().is_empty()
                || g.mask().is_some()
                || g.children().iter().any(has_non_solid_paint)
        }
        usvg::Node::Text(_) => false,
        usvg::Node::Image(_) => true,
    }
}

fn render_node_shifted_exact(
    node: &usvg::Node,
    band_top: f32,
    pixmap: &mut tiny_skia::PixmapMut<'_>,
) {
    if let Some(bb) = node.abs_layer_bounding_box() {
        let ts = tiny_skia::Transform::from_translate(bb.x(), bb.y() - band_top);
        resvg::render_node(node, ts, pixmap);
        return;
    }
    if let usvg::Node::Path(path) = node {
        stroke_degenerate_path(path, band_top, pixmap);
    }
}

fn render_node_full_canvas(node: &usvg::Node, pixmap: &mut tiny_skia::PixmapMut<'_>) {
    if let Some(bb) = node.abs_layer_bounding_box() {
        let ts = tiny_skia::Transform::from_translate(bb.x(), bb.y());
        resvg::render_node(node, ts, pixmap);
        return;
    }
    if let usvg::Node::Path(path) = node {
        stroke_degenerate_path(path, 0.0, pixmap);
    }
}

fn stroke_degenerate_path(path: &usvg::Path, band_top: f32, pixmap: &mut tiny_skia::PixmapMut<'_>) {
    if !path.is_visible() {
        return;
    }
    let Some(stroke) = path.stroke() else {
        return;
    };
    let mut paint = tiny_skia::Paint::default();
    match stroke.paint() {
        usvg::Paint::Color(c) => {
            paint.set_color_rgba8(c.red, c.green, c.blue, stroke.opacity().to_u8());
        }
        _ => return,
    }
    paint.anti_alias = true;
    let sk_stroke = tiny_skia::Stroke {
        width: stroke.width().get(),
        miter_limit: stroke.miterlimit().get(),
        line_cap: match stroke.linecap() {
            usvg::LineCap::Butt => tiny_skia::LineCap::Butt,
            usvg::LineCap::Round => tiny_skia::LineCap::Round,
            usvg::LineCap::Square => tiny_skia::LineCap::Square,
        },
        line_join: match stroke.linejoin() {
            usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => tiny_skia::LineJoin::Miter,
            usvg::LineJoin::Round => tiny_skia::LineJoin::Round,
            usvg::LineJoin::Bevel => tiny_skia::LineJoin::Bevel,
        },
        dash: stroke
            .dasharray()
            .and_then(|arr| tiny_skia::StrokeDash::new(arr.to_vec(), stroke.dashoffset())),
    };
    if sk_stroke.width <= 0.0 {
        return;
    }
    let ts = path.abs_transform().post_translate(0.0, -band_top);
    pixmap.stroke_path(path.data(), &paint, &sk_stroke, ts, None);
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
