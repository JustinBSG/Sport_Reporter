//! Bit-exact parallel band rasterizer for unstroked filled paths (solid colors, sRGB
//! `LinearGradient`, and concentric `RadialGradient`), mirroring `tiny-skia` 0.12's `lowp`
//! pipeline using exact full-canvas `(x + 0.5, y + 0.5)` coordinates.

use std::sync::Mutex;

use resvg::tiny_skia::{self, Transform};
use resvg::usvg;

use crate::band_pool::BandPool;

// Matches `tiny_skia::shaders::gradient::DEGENERATE_THRESHOLD`.
const DEGENERATE_THRESHOLD: f32 = 1.0 / (1 << 15) as f32;
// Only dispatch to `BandPool` for fills large enough to outweigh wake latency.
pub(crate) const MIN_PARALLEL_AREA: usize = 40_000;

#[derive(Clone, Copy)]
struct ColorF {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

impl ColorF {
    const ZERO: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    #[inline]
    fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: a as f32 / 255.0,
        }
    }
}

#[derive(Clone)]
struct Stop {
    pos: f32,
    color: ColorF,
}

#[derive(Clone)]
enum GradientEval {
    TwoStop {
        factor: ColorF,
        bias: ColorF,
    },
    MultiStop {
        len: usize,
        t_values: Vec<f32>,
        factors: Vec<ColorF>,
        biases: Vec<ColorF>,
    },
}

#[derive(Clone)]
enum FillPaint {
    Solid {
        r: u16,
        g: u16,
        b: u16,
        a: u16,
        opaque: bool,
    },
    Linear {
        ts: Transform,
        clamp_pad: bool,
        opaque: bool,
        eval: GradientEval,
    },
    Radial {
        ts: Transform,
        clamp_pad: bool,
        opaque: bool,
        eval: GradientEval,
    },
}

/// Prepared unstroked filled path ready for bit-exact parallel band rasterization.
pub(crate) struct ExactPathFill<'a> {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
    /// `true` when every pixel inside `[x0..x1, y0..y1]` has exact coverage 255 (no mask needed).
    is_exact_int_rect: bool,
    path: &'a usvg::Path,
    fill_rule: tiny_skia::FillRule,
    anti_alias: bool,
    paint: FillPaint,
}

impl<'a> ExactPathFill<'a> {
    #[inline]
    pub fn area(&self) -> usize {
        (self.x1 - self.x0) * (self.y1 - self.y0)
    }

    #[inline]
    pub fn is_opaque_full_bleed(&self, width: u32, height: u32) -> bool {
        if !self.is_exact_int_rect
            || self.x0 != 0
            || self.y0 != 0
            || self.x1 != width as usize
            || self.y1 != height as usize
        {
            return false;
        }
        match self.paint {
            FillPaint::Solid { opaque, .. }
            | FillPaint::Linear { opaque, .. }
            | FillPaint::Radial { opaque, .. } => opaque,
        }
    }

    /// Renders this fill onto `pixmap` across horizontal bands in `pool`, using exact full-canvas
    /// pixel centers `(x + 0.5, y + 0.5)`. Non-rectangular shapes rasterize their exact coverage
    /// into the reusable `mask_slot` via `tiny_skia::Mask::fill_path` (no shader cost).
    pub fn render(
        &self,
        pool: &BandPool,
        mask_slot: &mut Option<tiny_skia::Mask>,
        pixmap: &mut tiny_skia::Pixmap,
    ) {
        let width = pixmap.width();
        let height = pixmap.height();
        let mask_slice: Option<&[u8]> = if self.is_exact_int_rect {
            None
        } else {
            let needs_new = mask_slot
                .as_ref()
                .is_none_or(|m| m.width() != width || m.height() != height);
            if needs_new {
                *mask_slot = tiny_skia::Mask::new(width, height);
            }
            let Some(mask) = mask_slot.as_mut() else {
                return;
            };
            mask.clear();
            mask.fill_path(
                self.path.data(),
                self.fill_rule,
                self.anti_alias,
                self.path.abs_transform(),
            );
            Some(mask.data())
        };

        let stride = width as usize * 4;
        let mask_stride = width as usize;
        let h = self.y1 - self.y0;
        let area = self.area();
        let data = pixmap.data_mut();
        let region = &mut data[self.y0 * stride..self.y1 * stride];

        let bands = if area >= MIN_PARALLEL_AREA && pool.lanes() > 1 {
            pool.lanes().min((h / 16).max(1)).max(1)
        } else {
            1
        };

        if bands <= 1 {
            self.render_rows(region, stride, mask_slice, mask_stride, self.y0, self.y1);
            return;
        }

        let base_h = h / bands;
        let rem = h % bands;
        let mut strips: Vec<(usize, usize, Mutex<&mut [u8]>)> = Vec::with_capacity(bands);
        let mut rest = region;
        let mut cur_y = self.y0;
        for i in 0..bands {
            let bh = base_h + usize::from(i < rem);
            let (head, tail) = rest.split_at_mut(bh * stride);
            rest = tail;
            strips.push((cur_y, cur_y + bh, Mutex::new(head)));
            cur_y += bh;
        }

        pool.for_each_sync(bands, |idx| {
            let (ry0, ry1, ref lock) = strips[idx];
            let mut slice = lock.lock().unwrap_or_else(|e| e.into_inner());
            self.render_rows(&mut slice, stride, mask_slice, mask_stride, ry0, ry1);
        });
    }

    fn render_rows(
        &self,
        region: &mut [u8],
        stride: usize,
        mask: Option<&[u8]>,
        mask_stride: usize,
        ry0: usize,
        ry1: usize,
    ) {
        let x0 = self.x0;
        let x1 = self.x1;
        match (&self.paint, mask) {
            (FillPaint::Solid { r, g, b, a, opaque }, None) => {
                render_solid_unmasked(region, stride, ry0, ry1, x0, x1, *r, *g, *b, *a, *opaque);
            }
            (FillPaint::Solid { r, g, b, a, .. }, Some(mask)) => {
                render_solid_masked(
                    region,
                    stride,
                    mask,
                    mask_stride,
                    ry0,
                    ry1,
                    x0,
                    x1,
                    *r,
                    *g,
                    *b,
                    *a,
                );
            }
            (
                FillPaint::Linear {
                    ts,
                    clamp_pad,
                    opaque,
                    eval: GradientEval::TwoStop { factor, bias },
                },
                None,
            ) => {
                render_linear_2_unmasked(
                    region, stride, ry0, ry1, x0, x1, *ts, *clamp_pad, *opaque, *factor, *bias,
                );
            }
            (
                FillPaint::Linear {
                    ts,
                    clamp_pad,
                    opaque,
                    eval: GradientEval::TwoStop { factor, bias },
                },
                Some(mask),
            ) => {
                render_linear_2_masked(
                    region,
                    stride,
                    mask,
                    mask_stride,
                    ry0,
                    ry1,
                    x0,
                    x1,
                    *ts,
                    *clamp_pad,
                    *opaque,
                    *factor,
                    *bias,
                );
            }
            (
                FillPaint::Linear {
                    ts,
                    clamp_pad,
                    opaque,
                    eval:
                        GradientEval::MultiStop {
                            len,
                            t_values,
                            factors,
                            biases,
                        },
                },
                None,
            ) => {
                render_linear_multi_unmasked(
                    region, stride, ry0, ry1, x0, x1, *ts, *clamp_pad, *opaque, *len, t_values,
                    factors, biases,
                );
            }
            (
                FillPaint::Linear {
                    ts,
                    clamp_pad,
                    opaque,
                    eval:
                        GradientEval::MultiStop {
                            len,
                            t_values,
                            factors,
                            biases,
                        },
                },
                Some(mask),
            ) => {
                render_linear_multi_masked(
                    region,
                    stride,
                    mask,
                    mask_stride,
                    ry0,
                    ry1,
                    x0,
                    x1,
                    *ts,
                    *clamp_pad,
                    *opaque,
                    *len,
                    t_values,
                    factors,
                    biases,
                );
            }
            (
                FillPaint::Radial {
                    ts,
                    clamp_pad,
                    opaque,
                    eval: GradientEval::TwoStop { factor, bias },
                },
                mask,
            ) => {
                render_radial_generic(
                    region,
                    stride,
                    mask,
                    mask_stride,
                    ry0,
                    ry1,
                    x0,
                    x1,
                    *ts,
                    *clamp_pad,
                    *opaque,
                    &GradientEval::TwoStop {
                        factor: *factor,
                        bias: *bias,
                    },
                );
            }
            (
                FillPaint::Radial {
                    ts,
                    clamp_pad,
                    opaque,
                    eval:
                        GradientEval::MultiStop {
                            len,
                            t_values,
                            factors,
                            biases,
                        },
                },
                None,
            ) => {
                render_radial_multi_unmasked(
                    region, stride, ry0, ry1, x0, x1, *ts, *clamp_pad, *opaque, *len, t_values,
                    factors, biases,
                );
            }
            (
                FillPaint::Radial {
                    ts,
                    clamp_pad,
                    opaque,
                    eval,
                },
                Some(mask),
            ) => {
                render_radial_generic(
                    region,
                    stride,
                    Some(mask),
                    mask_stride,
                    ry0,
                    ry1,
                    x0,
                    x1,
                    *ts,
                    *clamp_pad,
                    *opaque,
                    eval,
                );
            }
        }
    }
}

#[inline(always)]
fn div255(v: u16) -> u16 {
    (v + 255) >> 8
}

#[inline(always)]
fn normalize_f32(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

#[inline(always)]
fn round_chan(v: f32) -> u16 {
    (normalize_f32(v) * 255.0 + 0.5) as u16
}

#[inline(always)]
fn write_pixel_premul(dst: &mut [u8], r: u16, g: u16, b: u16, a: u16, opaque: bool, cov: u16) {
    let (mut sr, mut sg, mut sb, mut sa) = if opaque {
        (r, g, b, a)
    } else {
        (div255(r * a), div255(g * a), div255(b * a), a)
    };
    if cov != 255 {
        sr = div255(sr * cov);
        sg = div255(sg * cov);
        sb = div255(sb * cov);
        sa = div255(sa * cov);
    }
    if sa == 255 {
        dst[0] = sr as u8;
        dst[1] = sg as u8;
        dst[2] = sb as u8;
        dst[3] = 255;
    } else {
        let inv_a = 255u16 - sa;
        dst[0] = (sr + div255(dst[0] as u16 * inv_a)) as u8;
        dst[1] = (sg + div255(dst[1] as u16 * inv_a)) as u8;
        dst[2] = (sb + div255(dst[2] as u16 * inv_a)) as u8;
        dst[3] = (sa + div255(dst[3] as u16 * inv_a)) as u8;
    }
}

#[allow(clippy::too_many_arguments)]
fn render_solid_unmasked(
    region: &mut [u8],
    stride: usize,
    ry0: usize,
    ry1: usize,
    x0: usize,
    x1: usize,
    r: u16,
    g: u16,
    b: u16,
    a: u16,
    opaque: bool,
) {
    if opaque {
        let px = [r as u8, g as u8, b as u8, 255u8];
        for y in ry0..ry1 {
            let row = &mut region[(y - ry0) * stride..(y - ry0 + 1) * stride];
            for dst in row[x0 * 4..x1 * 4].as_chunks_mut::<4>().0 {
                dst.copy_from_slice(&px);
            }
        }
    } else {
        let inv_a = 255u16 - a;
        for y in ry0..ry1 {
            let row = &mut region[(y - ry0) * stride..(y - ry0 + 1) * stride];
            for dst in row[x0 * 4..x1 * 4].as_chunks_mut::<4>().0 {
                dst[0] = (r + div255(dst[0] as u16 * inv_a)) as u8;
                dst[1] = (g + div255(dst[1] as u16 * inv_a)) as u8;
                dst[2] = (b + div255(dst[2] as u16 * inv_a)) as u8;
                dst[3] = (a + div255(dst[3] as u16 * inv_a)) as u8;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_solid_masked(
    region: &mut [u8],
    stride: usize,
    mask: &[u8],
    mask_stride: usize,
    ry0: usize,
    ry1: usize,
    x0: usize,
    x1: usize,
    r: u16,
    g: u16,
    b: u16,
    a: u16,
) {
    let inv_a = 255u16 - a;
    for y in ry0..ry1 {
        let mrow = &mask[y * mask_stride + x0..y * mask_stride + x1];
        let row = &mut region[(y - ry0) * stride..(y - ry0 + 1) * stride];
        let slice = &mut row[x0 * 4..x1 * 4];
        for (&cov, dst) in mrow.iter().zip(slice.as_chunks_mut::<4>().0.iter_mut()) {
            if cov == 0 {
                continue;
            }
            if cov == 255 {
                dst[0] = (r + div255(dst[0] as u16 * inv_a)) as u8;
                dst[1] = (g + div255(dst[1] as u16 * inv_a)) as u8;
                dst[2] = (b + div255(dst[2] as u16 * inv_a)) as u8;
                dst[3] = (a + div255(dst[3] as u16 * inv_a)) as u8;
            } else {
                let c = cov as u16;
                let sr = div255(r * c);
                let sg = div255(g * c);
                let sb = div255(b * c);
                let sa = div255(a * c);
                let inv_sa = 255u16 - sa;
                dst[0] = (sr + div255(dst[0] as u16 * inv_sa)) as u8;
                dst[1] = (sg + div255(dst[1] as u16 * inv_sa)) as u8;
                dst[2] = (sb + div255(dst[2] as u16 * inv_sa)) as u8;
                dst[3] = (sa + div255(dst[3] as u16 * inv_sa)) as u8;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_linear_2_unmasked(
    region: &mut [u8],
    stride: usize,
    ry0: usize,
    ry1: usize,
    x0: usize,
    x1: usize,
    ts: Transform,
    clamp_pad: bool,
    opaque: bool,
    factor: ColorF,
    bias: ColorF,
) {
    for y in ry0..ry1 {
        let yf = y as f32 + 0.5;
        let y_kx_tx = yf * ts.kx + ts.tx;
        let row = &mut region[(y - ry0) * stride..(y - ry0 + 1) * stride];
        let slice = &mut row[x0 * 4..x1 * 4];
        for (i, dst) in slice.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let xf = (x0 + i) as f32 + 0.5;
            let mut t = xf * ts.sx + y_kx_tx;
            if clamp_pad {
                t = normalize_f32(t);
            }
            let r = round_chan(t * factor.r + bias.r);
            let g = round_chan(t * factor.g + bias.g);
            let b = round_chan(t * factor.b + bias.b);
            let a = ((t * factor.a + bias.a) * 255.0 + 0.5) as u16;
            write_pixel_premul(dst, r, g, b, a, opaque, 255);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_linear_2_masked(
    region: &mut [u8],
    stride: usize,
    mask: &[u8],
    mask_stride: usize,
    ry0: usize,
    ry1: usize,
    x0: usize,
    x1: usize,
    ts: Transform,
    clamp_pad: bool,
    opaque: bool,
    factor: ColorF,
    bias: ColorF,
) {
    for y in ry0..ry1 {
        let yf = y as f32 + 0.5;
        let y_kx_tx = yf * ts.kx + ts.tx;
        let mrow = &mask[y * mask_stride + x0..y * mask_stride + x1];
        let row = &mut region[(y - ry0) * stride..(y - ry0 + 1) * stride];
        let slice = &mut row[x0 * 4..x1 * 4];
        for (i, (&cov, dst)) in mrow
            .iter()
            .zip(slice.as_chunks_mut::<4>().0.iter_mut())
            .enumerate()
        {
            if cov == 0 {
                continue;
            }
            let xf = (x0 + i) as f32 + 0.5;
            let mut t = xf * ts.sx + y_kx_tx;
            if clamp_pad {
                t = normalize_f32(t);
            }
            let r = round_chan(t * factor.r + bias.r);
            let g = round_chan(t * factor.g + bias.g);
            let b = round_chan(t * factor.b + bias.b);
            let a = ((t * factor.a + bias.a) * 255.0 + 0.5) as u16;
            write_pixel_premul(dst, r, g, b, a, opaque, cov as u16);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_linear_multi_unmasked(
    region: &mut [u8],
    stride: usize,
    ry0: usize,
    ry1: usize,
    x0: usize,
    x1: usize,
    ts: Transform,
    clamp_pad: bool,
    opaque: bool,
    len: usize,
    t_values: &[f32],
    factors: &[ColorF],
    biases: &[ColorF],
) {
    for y in ry0..ry1 {
        let yf = y as f32 + 0.5;
        let y_kx_tx = yf * ts.kx + ts.tx;
        let row = &mut region[(y - ry0) * stride..(y - ry0 + 1) * stride];
        let slice = &mut row[x0 * 4..x1 * 4];
        for (i, dst) in slice.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let xf = (x0 + i) as f32 + 0.5;
            let mut t = xf * ts.sx + y_kx_tx;
            if clamp_pad {
                t = normalize_f32(t);
            }
            let mut idx = 0usize;
            for &tv in t_values.iter().take(len).skip(1) {
                idx += usize::from(t >= tv);
            }
            let f = factors[idx];
            let bi = biases[idx];
            let r = round_chan(t * f.r + bi.r);
            let g = round_chan(t * f.g + bi.g);
            let b = round_chan(t * f.b + bi.b);
            let a = ((t * f.a + bi.a) * 255.0 + 0.5) as u16;
            write_pixel_premul(dst, r, g, b, a, opaque, 255);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_linear_multi_masked(
    region: &mut [u8],
    stride: usize,
    mask: &[u8],
    mask_stride: usize,
    ry0: usize,
    ry1: usize,
    x0: usize,
    x1: usize,
    ts: Transform,
    clamp_pad: bool,
    opaque: bool,
    len: usize,
    t_values: &[f32],
    factors: &[ColorF],
    biases: &[ColorF],
) {
    for y in ry0..ry1 {
        let yf = y as f32 + 0.5;
        let y_kx_tx = yf * ts.kx + ts.tx;
        let mrow = &mask[y * mask_stride + x0..y * mask_stride + x1];
        let row = &mut region[(y - ry0) * stride..(y - ry0 + 1) * stride];
        let slice = &mut row[x0 * 4..x1 * 4];
        for (i, (&cov, dst)) in mrow
            .iter()
            .zip(slice.as_chunks_mut::<4>().0.iter_mut())
            .enumerate()
        {
            if cov == 0 {
                continue;
            }
            let xf = (x0 + i) as f32 + 0.5;
            let mut t = xf * ts.sx + y_kx_tx;
            if clamp_pad {
                t = normalize_f32(t);
            }
            let mut idx = 0usize;
            for &tv in t_values.iter().take(len).skip(1) {
                idx += usize::from(t >= tv);
            }
            let f = factors[idx];
            let bi = biases[idx];
            let r = round_chan(t * f.r + bi.r);
            let g = round_chan(t * f.g + bi.g);
            let b = round_chan(t * f.b + bi.b);
            let a = ((t * f.a + bi.a) * 255.0 + 0.5) as u16;
            write_pixel_premul(dst, r, g, b, a, opaque, cov as u16);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_radial_multi_unmasked(
    region: &mut [u8],
    stride: usize,
    ry0: usize,
    ry1: usize,
    x0: usize,
    x1: usize,
    ts: Transform,
    clamp_pad: bool,
    opaque: bool,
    len: usize,
    t_values: &[f32],
    factors: &[ColorF],
    biases: &[ColorF],
) {
    for y in ry0..ry1 {
        let yf = y as f32 + 0.5;
        let y_kx_tx = yf * ts.kx + ts.tx;
        let y_sy_ty = yf * ts.sy + ts.ty;
        let row = &mut region[(y - ry0) * stride..(y - ry0 + 1) * stride];
        let slice = &mut row[x0 * 4..x1 * 4];
        for (i, dst) in slice.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let xf = (x0 + i) as f32 + 0.5;
            let nx = xf * ts.sx + y_kx_tx;
            let ny = xf * ts.ky + y_sy_ty;
            let mut t = (nx * nx + ny * ny).sqrt();
            if clamp_pad {
                t = normalize_f32(t);
            }
            let mut idx = 0usize;
            for &tv in t_values.iter().take(len).skip(1) {
                idx += usize::from(t >= tv);
            }
            let f = factors[idx];
            let bi = biases[idx];
            let r = round_chan(t * f.r + bi.r);
            let g = round_chan(t * f.g + bi.g);
            let b = round_chan(t * f.b + bi.b);
            let a = ((t * f.a + bi.a) * 255.0 + 0.5) as u16;
            write_pixel_premul(dst, r, g, b, a, opaque, 255);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_radial_generic(
    region: &mut [u8],
    stride: usize,
    mask: Option<&[u8]>,
    mask_stride: usize,
    ry0: usize,
    ry1: usize,
    x0: usize,
    x1: usize,
    ts: Transform,
    clamp_pad: bool,
    opaque: bool,
    eval: &GradientEval,
) {
    for y in ry0..ry1 {
        let yf = y as f32 + 0.5;
        let y_kx_tx = yf * ts.kx + ts.tx;
        let y_sy_ty = yf * ts.sy + ts.ty;
        let row = &mut region[(y - ry0) * stride..(y - ry0 + 1) * stride];
        let slice = &mut row[x0 * 4..x1 * 4];
        for (i, dst) in slice.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let cov = match mask {
                Some(m) => {
                    let c = m[y * mask_stride + x0 + i];
                    if c == 0 {
                        continue;
                    }
                    c as u16
                }
                None => 255,
            };
            let xf = (x0 + i) as f32 + 0.5;
            let nx = xf * ts.sx + y_kx_tx;
            let ny = xf * ts.ky + y_sy_ty;
            let mut t = (nx * nx + ny * ny).sqrt();
            if clamp_pad {
                t = normalize_f32(t);
            }
            let (f, bi) = match eval {
                GradientEval::TwoStop { factor, bias } => (*factor, *bias),
                GradientEval::MultiStop {
                    len,
                    t_values,
                    factors,
                    biases,
                } => {
                    let mut idx = 0usize;
                    for &tv in t_values.iter().take(*len).skip(1) {
                        idx += usize::from(t >= tv);
                    }
                    (factors[idx], biases[idx])
                }
            };
            let r = round_chan(t * f.r + bi.r);
            let g = round_chan(t * f.g + bi.g);
            let b = round_chan(t * f.b + bi.b);
            let a = ((t * f.a + bi.a) * 255.0 + 0.5) as u16;
            write_pixel_premul(dst, r, g, b, a, opaque, cov);
        }
    }
}

/// Returns a bit-exact `ExactPathFill` if `node` is a visible, unstroked filled path with a
/// supported solid/linear/radial paint and area >= `MIN_PARALLEL_AREA`.
pub(crate) fn try_prepare_path_fill<'a>(
    node: &'a usvg::Node,
    canvas_w: u32,
    canvas_h: u32,
) -> Option<ExactPathFill<'a>> {
    let usvg::Node::Path(path) = node else {
        return None;
    };
    if !path.is_visible() || path.stroke().is_some() {
        return None;
    }
    let fill = path.fill()?;
    let bb = path.data().bounds().transform(path.abs_transform())?;
    let x0 = (bb.left().floor() as i64 - 1).clamp(0, canvas_w as i64) as usize;
    let y0 = (bb.top().floor() as i64 - 1).clamp(0, canvas_h as i64) as usize;
    let x1 = (bb.right().ceil() as i64 + 1).clamp(0, canvas_w as i64) as usize;
    let y1 = (bb.bottom().ceil() as i64 + 1).clamp(0, canvas_h as i64) as usize;
    if x1 <= x0 || y1 <= y0 || (x1 - x0) * (y1 - y0) < MIN_PARALLEL_AREA {
        return None;
    }

    let exact_rect = extract_axis_aligned_int_rect(path, canvas_w, canvas_h);
    let (rx0, ry0, rx1, ry1, is_exact_int_rect) = match exact_rect {
        Some((l, t, r, b)) if r > l && b > t => (l, t, r, b, true),
        _ => (x0, y0, x1, y1, false),
    };

    let paint = match fill.paint() {
        usvg::Paint::Color(c) => {
            let a_u8 = fill.opacity().to_u8();
            let a = a_u8 as u16;
            let opaque = a_u8 == 255;
            let (r, g, b) = if opaque {
                (c.red as u16, c.green as u16, c.blue as u16)
            } else {
                (
                    div255(c.red as u16 * a),
                    div255(c.green as u16 * a),
                    div255(c.blue as u16 * a),
                )
            };
            FillPaint::Solid { r, g, b, a, opaque }
        }
        usvg::Paint::LinearGradient(lg) => prepare_linear(lg, fill.opacity())?,
        usvg::Paint::RadialGradient(rg) => prepare_radial(rg, fill.opacity())?,
        usvg::Paint::Pattern(_) => return None,
    };

    let fill_rule = match fill.rule() {
        usvg::FillRule::NonZero => tiny_skia::FillRule::Winding,
        usvg::FillRule::EvenOdd => tiny_skia::FillRule::EvenOdd,
    };
    let anti_alias = path.rendering_mode().use_shape_antialiasing();

    Some(ExactPathFill {
        x0: rx0,
        y0: ry0,
        x1: rx1,
        y1: ry1,
        is_exact_int_rect,
        path,
        fill_rule,
        anti_alias,
        paint,
    })
}

fn extract_axis_aligned_int_rect(
    path: &usvg::Path,
    canvas_w: u32,
    canvas_h: u32,
) -> Option<(usize, usize, usize, usize)> {
    use usvg::tiny_skia_path::PathVerb;
    let ts = path.abs_transform();
    if ts.kx != 0.0 || ts.ky != 0.0 || ts.sx <= 0.0 || ts.sy <= 0.0 {
        return None;
    }
    let verbs = path.data().verbs();
    let is_rect_verbs = matches!(
        verbs,
        [
            PathVerb::Move,
            PathVerb::Line,
            PathVerb::Line,
            PathVerb::Line,
            PathVerb::Close,
        ] | [
            PathVerb::Move,
            PathVerb::Line,
            PathVerb::Line,
            PathVerb::Line,
            PathVerb::Line,
            PathVerb::Close,
        ]
    );
    if !is_rect_verbs {
        return None;
    }
    let pts = path.data().points();
    if pts.len() < 4 {
        return None;
    }
    let raw_b = path.data().bounds();
    for p in pts {
        let on_x = p.x == raw_b.left() || p.x == raw_b.right();
        let on_y = p.y == raw_b.top() || p.y == raw_b.bottom();
        if !on_x || !on_y {
            return None;
        }
    }
    let bounds = raw_b.transform(ts)?;
    let l = bounds.left();
    let t = bounds.top();
    let r = bounds.right();
    let b = bounds.bottom();
    if l.fract() != 0.0 || t.fract() != 0.0 || r.fract() != 0.0 || b.fract() != 0.0 {
        return None;
    }
    let x0 = l.clamp(0.0, canvas_w as f32) as usize;
    let y0 = t.clamp(0.0, canvas_h as f32) as usize;
    let x1 = r.clamp(0.0, canvas_w as f32) as usize;
    let y1 = b.clamp(0.0, canvas_h as f32) as usize;
    Some((x0, y0, x1, y1))
}

fn prepare_linear(lg: &usvg::LinearGradient, opacity: usvg::Opacity) -> Option<FillPaint> {
    if lg.spread_method() != usvg::SpreadMethod::Pad
        || lg.color_interpolation() != usvg::ColorInterpolation::SRGB
        || lg.stops().len() < 2
    {
        return None;
    }
    let dx = lg.x2() - lg.x1();
    let dy = lg.y2() - lg.y1();
    let length = (dx * dx + dy * dy).sqrt();
    if !length.is_finite() || length.abs() <= DEGENERATE_THRESHOLD {
        return None;
    }
    let inv = 1.0 / length;
    let vx = dx * inv;
    let vy = dy * inv;
    let sin = -vy;
    let cos = vx;
    let cos_inv = 1.0 - cos;
    let unit_ts = Transform::from_row(
        cos,
        sin,
        -sin,
        cos,
        sin * lg.y1() + cos_inv * lg.x1(),
        (-sin) * lg.x1() + cos_inv * lg.y1(),
    )
    .post_translate(-lg.x1(), -lg.y1())
    .post_scale(inv, inv);

    let ts = lg.transform().invert()?.post_concat(unit_ts);
    let (eval, opaque, has_uniform_stops) = build_gradient_eval(lg.stops(), opacity)?;
    Some(FillPaint::Linear {
        ts,
        clamp_pad: has_uniform_stops,
        opaque,
        eval,
    })
}

fn prepare_radial(rg: &usvg::RadialGradient, opacity: usvg::Opacity) -> Option<FillPaint> {
    if rg.spread_method() != usvg::SpreadMethod::Pad
        || rg.color_interpolation() != usvg::ColorInterpolation::SRGB
        || rg.stops().len() < 2
    {
        return None;
    }
    let dx = rg.fx() - rg.cx();
    let dy = rg.fy() - rg.cy();
    let dist = (dx * dx + dy * dy).sqrt();
    if !dist.is_finite()
        || dist.abs() > DEGENERATE_THRESHOLD
        || rg.fr().get().abs() > DEGENERATE_THRESHOLD
        || rg.r().get() <= DEGENERATE_THRESHOLD
    {
        return None;
    }
    let inv = 1.0 / rg.r().get();
    let unit_ts = Transform::from_translate(-rg.fx(), -rg.fy()).post_scale(inv, inv);
    let ts = rg.transform().invert()?.post_concat(unit_ts);
    let (eval, opaque, has_uniform_stops) = build_gradient_eval(rg.stops(), opacity)?;
    Some(FillPaint::Radial {
        ts,
        clamp_pad: has_uniform_stops,
        opaque,
        eval,
    })
}

fn build_gradient_eval(
    raw_stops: &[usvg::Stop],
    opacity: usvg::Opacity,
) -> Option<(GradientEval, bool, bool)> {
    let mut stops: Vec<Stop> = Vec::with_capacity(raw_stops.len() + 2);
    for s in raw_stops {
        let alpha_u8 = (s.opacity() * opacity).to_u8();
        stops.push(Stop {
            pos: s.offset().get().clamp(0.0, 1.0),
            color: ColorF::from_rgba8(s.color().red, s.color().green, s.color().blue, alpha_u8),
        });
    }

    let dummy_first = stops[0].pos != 0.0;
    let dummy_last = stops[stops.len() - 1].pos != 1.0;
    if dummy_first {
        stops.insert(
            0,
            Stop {
                pos: 0.0,
                color: stops[0].color,
            },
        );
    }
    if dummy_last {
        let last_color = stops[stops.len() - 1].color;
        stops.push(Stop {
            pos: 1.0,
            color: last_color,
        });
    }

    let opaque = stops.iter().all(|s| s.color.a == 1.0);
    let start_index = usize::from(!dummy_first);
    let mut prev = 0.0f32;
    let mut has_uniform_stops = true;
    let uniform_step = stops[start_index].pos - prev;
    let len = stops.len();
    for (i, stop) in stops.iter_mut().enumerate().skip(start_index) {
        let curr = if i + 1 == len {
            1.0
        } else {
            stop.pos.clamp(prev, 1.0)
        };
        has_uniform_stops &= (uniform_step - (curr - prev)).abs() <= (1.0 / (1 << 12) as f32);
        stop.pos = curr;
        prev = curr;
    }

    if stops.len() == 2 {
        let c0 = stops[0].color;
        let c1 = stops[1].color;
        return Some((
            GradientEval::TwoStop {
                factor: ColorF {
                    r: c1.r - c0.r,
                    g: c1.g - c0.g,
                    b: c1.b - c0.b,
                    a: c1.a - c0.a,
                },
                bias: c0,
            },
            opaque,
            has_uniform_stops,
        ));
    }

    let first = usize::from(same_color(stops[0].color, stops[1].color));
    let last = if !same_color(stops[len - 2].color, stops[len - 1].color) {
        len - 1
    } else {
        len - 2
    };

    let mut factors = Vec::with_capacity(stops.len() + 1);
    let mut biases = Vec::with_capacity(stops.len() + 1);
    let mut t_values = Vec::with_capacity(stops.len() + 1);

    let mut t_l = stops[first].pos;
    let mut c_l = stops[first].color;
    factors.push(ColorF::ZERO);
    biases.push(c_l);
    t_values.push(0.0);

    for i in first..last {
        let t_r = stops[i + 1].pos;
        let c_r = stops[i + 1].color;
        if t_l < t_r {
            let dt = t_r - t_l;
            let f = ColorF {
                r: (c_r.r - c_l.r) / dt,
                g: (c_r.g - c_l.g) / dt,
                b: (c_r.b - c_l.b) / dt,
                a: (c_r.a - c_l.a) / dt,
            };
            factors.push(f);
            biases.push(ColorF {
                r: c_l.r - f.r * t_l,
                g: c_l.g - f.g * t_l,
                b: c_l.b - f.b * t_l,
                a: c_l.a - f.a * t_l,
            });
            t_values.push(t_l);
        }
        t_l = t_r;
        c_l = c_r;
    }

    factors.push(ColorF::ZERO);
    biases.push(c_l);
    t_values.push(t_l);

    let eval_len = factors.len();
    Some((
        GradientEval::MultiStop {
            len: eval_len,
            t_values,
            factors,
            biases,
        },
        opaque,
        has_uniform_stops,
    ))
}

#[inline]
fn same_color(a: ColorF, b: ColorF) -> bool {
    a.r == b.r && a.g == b.g && a.b == b.b && a.a == b.a
}
