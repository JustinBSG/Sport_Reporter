//! Fast PNG encoder with fused opaque-alpha check + RGB24 SWAR `Sub` filter and `fdeflate`.

use std::io::Write;

use crc32fast::Hasher as Crc32;
use fdeflate::Compressor;
use resvg::tiny_skia::{PixmapRef, PremultipliedColorU8};

use crate::error::RenderError;

const PNG_MAGIC: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
const IEND_CHUNK: [u8; 12] = [
    0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
];

/// PNG scanline filter strategy used by the fast encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowFilter {
    None = 0,
    Sub = 1,
    Up = 2,
    Paeth = 4,
}

/// Returns `true` when every pixel in `rgba` (premultiplied RGBA8) has `alpha == 255`.
#[inline]
pub fn is_pixmap_opaque(rgba: &[u8]) -> bool {
    const ALPHA_MASK: u64 = 0xFF00_0000_FF00_0000;
    let (chunks, rem) = rgba.as_chunks::<8>();
    for chunk in chunks {
        let word = u64::from_ne_bytes(*chunk);
        #[cfg(target_endian = "little")]
        if (word & ALPHA_MASK) != ALPHA_MASK {
            return false;
        }
        #[cfg(target_endian = "big")]
        if (word & 0x0000_00FF_0000_00FF) != 0x0000_00FF_0000_00FF {
            return false;
        }
    }
    let mut i = 3;
    while i < rem.len() {
        if rem[i] != 255 {
            return false;
        }
        i += 4;
    }
    true
}

/// Wrapping per-byte subtraction `(a_i - b_i) mod 256` on 4 packed bytes with zero cross-lane carry.
#[inline(always)]
fn sub_u8x4(a: u32, b: u32) -> u32 {
    let lo = (a | 0x8080_8080).wrapping_sub(b & 0x7F7F_7F7F);
    lo ^ ((a ^ !b) & 0x8080_8080)
}

/// Packs one RGBA8 row into `[filter=Sub, RGB deltas...]`, returning `false` if any pixel has
/// `alpha != 255`.
#[inline]
fn pack_rgb_sub_checked(src: &[u8], dst: &mut [u8]) -> bool {
    let pixels = src.len() / 4;
    if pixels == 0 {
        return true;
    }
    debug_assert!(dst.len() >= pixels * 3);

    #[cfg(target_endian = "little")]
    {
        let mut alpha_acc = 0xFFFF_FFFFu32;
        let (px_chunks, _) = src.as_chunks::<4>();
        let mut prev = 0u32;
        let mut di = 0usize;

        for (i, &chunk) in px_chunks[..pixels - 1].iter().enumerate() {
            let cur = u32::from_le_bytes(chunk);
            alpha_acc &= cur;
            let diff = if i == 0 { cur } else { sub_u8x4(cur, prev) };
            prev = cur;
            // Write 4 bytes at stride 3; the next iteration overwrites the extra alpha slot.
            dst[di..di + 4].copy_from_slice(&diff.to_le_bytes());
            di += 3;
        }

        let last_chunk = px_chunks[pixels - 1];
        let last = u32::from_le_bytes(last_chunk);
        alpha_acc &= last;
        let diff = if pixels == 1 {
            last
        } else {
            sub_u8x4(last, prev)
        };
        let bytes = diff.to_le_bytes();
        dst[di] = bytes[0];
        dst[di + 1] = bytes[1];
        dst[di + 2] = bytes[2];

        (alpha_acc & 0xFF00_0000) == 0xFF00_0000
    }

    #[cfg(not(target_endian = "little"))]
    {
        let mut all_opaque = true;
        dst[0] = src[0];
        dst[1] = src[1];
        dst[2] = src[2];
        all_opaque &= src[3] == 255;
        let mut si = 4;
        let mut di = 3;
        while si + 4 <= src.len() {
            all_opaque &= src[si + 3] == 255;
            dst[di] = src[si].wrapping_sub(src[si - 4]);
            dst[di + 1] = src[si + 1].wrapping_sub(src[si - 3]);
            dst[di + 2] = src[si + 2].wrapping_sub(src[si - 2]);
            si += 4;
            di += 3;
        }
        all_opaque
    }
}

/// Encodes `pixmap` as a valid PNG into `out`, clearing `out` first and reusing `row_buf`.
///
/// Uses a single-pass opaque RGB24 + `Sub` filter + `fdeflate` fast path (no full-image clone or
/// demultiplication, 3.6 KiB L1 row buffer). If any pixel has `alpha != 255`, restarts cleanly on
/// the demultiplied RGBA32 `Sub` fallback path.
pub fn encode_pixmap_fast(
    pixmap: PixmapRef<'_>,
    filter: RowFilter,
    row_buf: &mut Vec<u8>,
    out: &mut Vec<u8>,
) -> Result<(), RenderError> {
    let width = pixmap.width();
    let height = pixmap.height();
    let rgba = pixmap.data();
    let src_stride = width as usize * 4;

    if filter == RowFilter::Sub {
        if try_encode_opaque_rgb_sub(width, height, rgba, src_stride, row_buf, out)? {
            return Ok(());
        }
        return encode_rgba_sub(width, height, rgba, src_stride, row_buf, out);
    }

    let opaque = is_pixmap_opaque(rgba);
    if opaque {
        encode_opaque_rgb_other(width, height, rgba, src_stride, filter, row_buf, out)
    } else {
        encode_rgba_other(width, height, rgba, src_stride, filter, row_buf, out)
    }
}

fn write_png_prefix(
    out: &mut Vec<u8>,
    width: u32,
    height: u32,
    color_type: u8,
) -> (usize, usize, usize) {
    out.clear();
    let est = ((width as usize * height as usize) / 3).max(4096);
    if out.capacity() < est {
        out.reserve(est - out.capacity());
    }
    out.extend_from_slice(&PNG_MAGIC);

    let mut ihdr = [0u8; 17];
    ihdr[0..4].copy_from_slice(b"IHDR");
    ihdr[4..8].copy_from_slice(&width.to_be_bytes());
    ihdr[8..12].copy_from_slice(&height.to_be_bytes());
    ihdr[12] = 8; // bit depth
    ihdr[13] = color_type;
    ihdr[14] = 0; // compression method: deflate
    ihdr[15] = 0; // filter method: adaptive
    ihdr[16] = 0; // interlace: none
    out.extend_from_slice(&13u32.to_be_bytes());
    out.extend_from_slice(&ihdr);
    out.extend_from_slice(&crc32fast::hash(&ihdr).to_be_bytes());

    let idat_len_pos = out.len();
    out.extend_from_slice(&0u32.to_be_bytes());
    let idat_type_pos = out.len();
    out.extend_from_slice(b"IDAT");
    let idat_data_pos = out.len();
    (idat_len_pos, idat_type_pos, idat_data_pos)
}

fn finalize_png(
    out: &mut Vec<u8>,
    idat_len_pos: usize,
    idat_type_pos: usize,
    idat_data_pos: usize,
) -> Result<(), RenderError> {
    let idat_len = out.len() - idat_data_pos;
    let idat_len_u32 = u32::try_from(idat_len)
        .map_err(|_| RenderError::Encode("PNG IDAT exceeds u32 max length".to_owned()))?;
    out[idat_len_pos..idat_len_pos + 4].copy_from_slice(&idat_len_u32.to_be_bytes());

    let mut crc = Crc32::new();
    crc.update(&out[idat_type_pos..]);
    let _ = out.write_all(&crc.finalize().to_be_bytes());
    out.extend_from_slice(&IEND_CHUNK);
    Ok(())
}

fn try_encode_opaque_rgb_sub(
    width: u32,
    height: u32,
    rgba: &[u8],
    src_stride: usize,
    row_buf: &mut Vec<u8>,
    out: &mut Vec<u8>,
) -> Result<bool, RenderError> {
    let row_bytes = width as usize * 3;
    let needed_row = 1 + row_bytes;
    if row_buf.len() < needed_row {
        row_buf.resize(needed_row, 0);
    }
    let row = &mut row_buf[..needed_row];
    row[0] = RowFilter::Sub as u8;

    let (idat_len_pos, idat_type_pos, idat_data_pos) = write_png_prefix(out, width, height, 2);
    let mut compressor =
        Compressor::new(&mut *out).map_err(|err| RenderError::Encode(err.to_string()))?;

    for y in 0..height as usize {
        let src = &rgba[y * src_stride..(y + 1) * src_stride];
        if !pack_rgb_sub_checked(src, &mut row[1..]) {
            out.clear();
            return Ok(false);
        }
        compressor
            .write_data(row)
            .map_err(|err| RenderError::Encode(err.to_string()))?;
    }

    compressor
        .finish()
        .map_err(|err| RenderError::Encode(err.to_string()))?;
    finalize_png(out, idat_len_pos, idat_type_pos, idat_data_pos)?;
    Ok(true)
}

fn encode_rgba_sub(
    width: u32,
    height: u32,
    rgba: &[u8],
    src_stride: usize,
    row_buf: &mut Vec<u8>,
    out: &mut Vec<u8>,
) -> Result<(), RenderError> {
    let row_bytes = width as usize * 4;
    let needed_row = 1 + row_bytes;
    if row_buf.len() < needed_row {
        row_buf.resize(needed_row, 0);
    }
    let row = &mut row_buf[..needed_row];
    row[0] = RowFilter::Sub as u8;

    let mut curr_demul = vec![0u8; row_bytes];
    let (idat_len_pos, idat_type_pos, idat_data_pos) = write_png_prefix(out, width, height, 6);
    let mut compressor =
        Compressor::new(&mut *out).map_err(|err| RenderError::Encode(err.to_string()))?;

    for y in 0..height as usize {
        let src = &rgba[y * src_stride..(y + 1) * src_stride];
        demultiply_row(src, &mut curr_demul);
        apply_sub_4(&curr_demul, &mut row[1..]);
        compressor
            .write_data(row)
            .map_err(|err| RenderError::Encode(err.to_string()))?;
    }

    compressor
        .finish()
        .map_err(|err| RenderError::Encode(err.to_string()))?;
    finalize_png(out, idat_len_pos, idat_type_pos, idat_data_pos)
}

fn encode_opaque_rgb_other(
    width: u32,
    height: u32,
    rgba: &[u8],
    src_stride: usize,
    filter: RowFilter,
    row_buf: &mut Vec<u8>,
    out: &mut Vec<u8>,
) -> Result<(), RenderError> {
    let row_bytes = width as usize * 3;
    let needed_row = 1 + row_bytes;
    if row_buf.len() < needed_row {
        row_buf.resize(needed_row, 0);
    }
    let row = &mut row_buf[..needed_row];
    row[0] = filter as u8;

    let (idat_len_pos, idat_type_pos, idat_data_pos) = write_png_prefix(out, width, height, 2);
    let mut compressor =
        Compressor::new(&mut *out).map_err(|err| RenderError::Encode(err.to_string()))?;

    for y in 0..height as usize {
        let src = &rgba[y * src_stride..(y + 1) * src_stride];
        match filter {
            RowFilter::None => pack_rgb_none(src, &mut row[1..]),
            RowFilter::Up if y == 0 => pack_rgb_none(src, &mut row[1..]),
            RowFilter::Up => pack_rgb_up(
                src,
                &rgba[(y - 1) * src_stride..y * src_stride],
                &mut row[1..],
            ),
            RowFilter::Paeth if y == 0 => pack_rgb_sub(src, &mut row[1..]),
            RowFilter::Paeth => pack_rgb_paeth(
                src,
                &rgba[(y - 1) * src_stride..y * src_stride],
                &mut row[1..],
            ),
            RowFilter::Sub => unreachable!(),
        }
        compressor
            .write_data(row)
            .map_err(|err| RenderError::Encode(err.to_string()))?;
    }

    compressor
        .finish()
        .map_err(|err| RenderError::Encode(err.to_string()))?;
    finalize_png(out, idat_len_pos, idat_type_pos, idat_data_pos)
}

fn encode_rgba_other(
    width: u32,
    height: u32,
    rgba: &[u8],
    src_stride: usize,
    filter: RowFilter,
    row_buf: &mut Vec<u8>,
    out: &mut Vec<u8>,
) -> Result<(), RenderError> {
    let row_bytes = width as usize * 4;
    let needed_row = 1 + row_bytes;
    if row_buf.len() < needed_row {
        row_buf.resize(needed_row, 0);
    }
    let row = &mut row_buf[..needed_row];
    row[0] = filter as u8;

    let mut prev_demul = vec![0u8; row_bytes];
    let mut curr_demul = vec![0u8; row_bytes];
    let (idat_len_pos, idat_type_pos, idat_data_pos) = write_png_prefix(out, width, height, 6);
    let mut compressor =
        Compressor::new(&mut *out).map_err(|err| RenderError::Encode(err.to_string()))?;

    for y in 0..height as usize {
        let src = &rgba[y * src_stride..(y + 1) * src_stride];
        match filter {
            RowFilter::None => demultiply_row(src, &mut row[1..]),
            RowFilter::Up => {
                demultiply_row(src, &mut curr_demul);
                for i in 0..row_bytes {
                    row[1 + i] = curr_demul[i].wrapping_sub(prev_demul[i]);
                }
                std::mem::swap(&mut prev_demul, &mut curr_demul);
            }
            RowFilter::Paeth => {
                demultiply_row(src, &mut curr_demul);
                apply_paeth_4(&curr_demul, &prev_demul, &mut row[1..]);
                std::mem::swap(&mut prev_demul, &mut curr_demul);
            }
            RowFilter::Sub => unreachable!(),
        }
        compressor
            .write_data(row)
            .map_err(|err| RenderError::Encode(err.to_string()))?;
    }

    compressor
        .finish()
        .map_err(|err| RenderError::Encode(err.to_string()))?;
    finalize_png(out, idat_len_pos, idat_type_pos, idat_data_pos)
}

#[inline]
fn pack_rgb_none(src: &[u8], dst: &mut [u8]) {
    let mut si = 0;
    let mut di = 0;
    while si + 4 <= src.len() {
        dst[di] = src[si];
        dst[di + 1] = src[si + 1];
        dst[di + 2] = src[si + 2];
        si += 4;
        di += 3;
    }
}

#[inline]
fn pack_rgb_sub(src: &[u8], dst: &mut [u8]) {
    if src.len() < 4 {
        return;
    }
    dst[0] = src[0];
    dst[1] = src[1];
    dst[2] = src[2];
    let mut si = 4;
    let mut di = 3;
    while si + 4 <= src.len() {
        dst[di] = src[si].wrapping_sub(src[si - 4]);
        dst[di + 1] = src[si + 1].wrapping_sub(src[si - 3]);
        dst[di + 2] = src[si + 2].wrapping_sub(src[si - 2]);
        si += 4;
        di += 3;
    }
}

#[inline]
fn pack_rgb_up(src: &[u8], prev: &[u8], dst: &mut [u8]) {
    let mut si = 0;
    let mut di = 0;
    while si + 4 <= src.len() {
        dst[di] = src[si].wrapping_sub(prev[si]);
        dst[di + 1] = src[si + 1].wrapping_sub(prev[si + 1]);
        dst[di + 2] = src[si + 2].wrapping_sub(prev[si + 2]);
        si += 4;
        di += 3;
    }
}

#[inline]
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let a = a as i32;
    let b = b as i32;
    let c = c as i32;
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

#[inline]
fn pack_rgb_paeth(src: &[u8], prev: &[u8], dst: &mut [u8]) {
    if src.len() < 4 {
        return;
    }
    dst[0] = src[0].wrapping_sub(prev[0]);
    dst[1] = src[1].wrapping_sub(prev[1]);
    dst[2] = src[2].wrapping_sub(prev[2]);
    let mut si = 4;
    let mut di = 3;
    while si + 4 <= src.len() {
        dst[di] = src[si].wrapping_sub(paeth(src[si - 4], prev[si], prev[si - 4]));
        dst[di + 1] = src[si + 1].wrapping_sub(paeth(src[si - 3], prev[si + 1], prev[si - 3]));
        dst[di + 2] = src[si + 2].wrapping_sub(paeth(src[si - 2], prev[si + 2], prev[si - 2]));
        si += 4;
        di += 3;
    }
}

#[inline]
fn demultiply_row(src: &[u8], dst: &mut [u8]) {
    for (s, d) in src
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0.iter_mut())
    {
        if s[3] == 255 {
            d.copy_from_slice(s);
        } else if s[3] == 0 {
            d.copy_from_slice(&[0, 0, 0, 0]);
        } else if let Some(px) =
            PremultipliedColorU8::from_rgba(s[0], s[1], s[2], s[3]).map(|p| p.demultiply())
        {
            d[0] = px.red();
            d[1] = px.green();
            d[2] = px.blue();
            d[3] = px.alpha();
        } else {
            let a = s[3] as u32;
            d[0] = ((s[0] as u32 * 255 + a / 2) / a).min(255) as u8;
            d[1] = ((s[1] as u32 * 255 + a / 2) / a).min(255) as u8;
            d[2] = ((s[2] as u32 * 255 + a / 2) / a).min(255) as u8;
            d[3] = s[3];
        }
    }
}

#[inline]
fn apply_sub_4(curr: &[u8], dst: &mut [u8]) {
    if curr.len() < 4 {
        return;
    }
    dst[..4].copy_from_slice(&curr[..4]);
    for i in 4..curr.len() {
        dst[i] = curr[i].wrapping_sub(curr[i - 4]);
    }
}

#[inline]
fn apply_paeth_4(curr: &[u8], prev: &[u8], dst: &mut [u8]) {
    if curr.len() < 4 {
        return;
    }
    for i in 0..4 {
        dst[i] = curr[i].wrapping_sub(prev[i]);
    }
    for i in 4..curr.len() {
        dst[i] = curr[i].wrapping_sub(paeth(curr[i - 4], prev[i], prev[i - 4]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sub_u8x4_matches_bytewise_wrapping_sub() {
        for a in 0u8..=255 {
            for b in 0u8..=255 {
                let pa = u32::from_le_bytes([a, a.wrapping_add(37), 255 - a, 128]);
                let pb = u32::from_le_bytes([b, b.wrapping_mul(3), 255 - b, b]);
                let got = sub_u8x4(pa, pb).to_le_bytes();
                let exp = [
                    a.wrapping_sub(b),
                    a.wrapping_add(37).wrapping_sub(b.wrapping_mul(3)),
                    (255 - a).wrapping_sub(255 - b),
                    128u8.wrapping_sub(b),
                ];
                assert_eq!(got, exp);
            }
        }
    }
}
