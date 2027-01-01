//! BC6H_UF16 encoder, mode 11 only (single subset, 10-bit endpoints, 4-bit
//! indices) — the BC7-mode-6 analog for HDR.
//!
//! Everything runs in the HALF-BITS integer domain: for non-negative
//! half-floats the bit pattern is monotone in value, decode's output IS half
//! bits (`(interp*31)>>6`), and so palette entries and targets compare with
//! plain integer SSE. No float math inside the kernel.
//!
//! Decode math mirrored from `bcdec_rs` (the round-trip oracle):
//!   unquantize10(q) = 0 | 0xFFFF | ((q<<16)+0x8000)>>10   (0 / 1023 pinned)
//!   palette[w]      = (uq_a*(64-w) + uq_b*w + 32) >> 6,  w in W4
//!   half_bits       = (palette*31) >> 6

use crate::error::Error;

pub(super) const W4: [i32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

/// f32 -> half bits, clamped for UF16: negatives/NaN -> 0, +inf/overflow ->
/// 65504 (max finite half).
// `!(v > 0.0)` below is deliberate: it is true for NaN as well as v <= 0.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub(crate) fn f32_to_half_uf16(v: f32) -> u16 {
    if !(v > 0.0) {
        return 0; // negatives and NaN clamp to zero in an unsigned format
    }
    let v = v.min(65504.0);
    let bits = v.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127;
    if exp < -24 {
        return 0;
    }
    if exp < -14 {
        // subnormal half
        let mant = (bits & 0x7F_FFFF) | 0x80_0000;
        let shift = (-14 - exp) as u32;
        let half_mant = mant >> (13 + shift);
        let round = (mant >> (12 + shift)) & 1;
        return (half_mant + round) as u16;
    }
    let half = (((exp + 15) as u32) << 10) | ((bits >> 13) & 0x3FF);
    let round = (bits >> 12) & 1;
    (half as u16).saturating_add(round as u16).min(0x7BFF)
}

#[inline]
fn unquantize10(q: i32) -> i32 {
    if q == 0 {
        0
    } else if q == 1023 {
        0xFFFF
    } else {
        ((q << 16) + 0x8000) >> 10
    }
}

#[inline]
fn half_from_interp(v: i32) -> i32 {
    (v * 31) >> 6
}

/// Best 10-bit quantized endpoint whose DECODED half value approximates the
/// target half bits, lowest `q` on ties.
///
/// `decode(q)` is `q * 31 + 15` for 1..=1022 and pinned to 0 and 31743 at the
/// ends, so the nearest is `target / 31` away from the pins; the two
/// thresholds are where a pin becomes nearer than its neighbour. Targets above
/// 31805 (reachable from the least-squares refit only) give 0: that is this
/// encoder's established output for them, and it is frozen.
#[inline]
fn quantize10_for_half(target_half: i32) -> i32 {
    if target_half <= 23 || target_half > 31805 {
        0
    } else if target_half > 31720 {
        1023
    } else {
        (target_half / 31).clamp(1, 1022)
    }
}

/// Unquantized endpoints as `[qw r, g, b, 0, qx r, g, b, 0]`.
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
#[inline]
pub(super) fn unquantize_pair(qw: [i32; 3], qx: [i32; 3]) -> [u16; 8] {
    let u = |q: i32| unquantize10(q) as u16;
    let (w, x) = (qw.map(u), qx.map(u));
    [w[0], w[1], w[2], 0, x[0], x[1], x[2], 0]
}

/// 16-entry palette in half-bits for a quantized endpoint pair, planar like
/// [`Halves`].
fn palette(qw: [i32; 3], qx: [i32; 3]) -> Halves {
    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
    if crate::encode::blocks::simd_avx2() {
        let mut pal: Halves = [[0; 16]; 3];
        // SAFETY: guarded by the runtime check above.
        unsafe { super::bc6h_simd::palette_avx2(&unquantize_pair(qw, qx), &mut pal) };
        return pal;
    }
    palette_scalar(qw, qx)
}

/// Scalar twin and oracle for the AVX2 palette. Out of line for the same
/// reason as [`fit_scalar`].
#[cold]
#[inline(never)]
pub(super) fn palette_scalar(qw: [i32; 3], qx: [i32; 3]) -> Halves {
    let uw = qw.map(unquantize10);
    let ux = qx.map(unquantize10);
    let mut pal: Halves = [[0; 16]; 3];
    for c in 0..3 {
        for (k, &w) in W4.iter().enumerate() {
            pal[c][k] = half_from_interp((uw[c] * (64 - w) + ux[c] * w + 32) >> 6) as i16;
        }
    }
    pal
}

/// A block's pixels as half bits, one array per channel. Values are at most
/// 0x7BFF, so they are non-negative as `i16`.
pub(super) type Halves = [[i16; 16]; 3];

/// Fit indices for one palette; returns (indices, SSE in half-bits domain).
fn fit(halves: &Halves, pal: &Halves) -> ([u8; 16], i64) {
    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
    if crate::encode::blocks::simd_avx2() {
        // SAFETY: guarded by the runtime check above.
        return unsafe { fit_avx2(halves, pal) };
    }
    fit_scalar(halves, pal)
}

/// Scalar twin and oracle for [`fit_avx2`].
/// Kept OUT of line: this is the fallback arm of an AVX2 dispatch, so on
/// any machine that has AVX2 it is never executed — but inlined at the
/// dispatch it lands in the hot body and interleaves with the code that
/// does run.
#[cold]
#[inline(never)]
fn fit_scalar(halves: &Halves, pal: &Halves) -> ([u8; 16], i64) {
    let mut idx = [0u8; 16];
    let mut err = 0i64;
    for (i, best) in idx.iter_mut().enumerate() {
        let mut bi = 0u8;
        let mut be = i64::MAX;
        for k in 0..16 {
            let mut e = 0i64;
            for c in 0..3 {
                let d = (pal[c][k] as i32 - halves[c][i] as i32) as i64;
                e += d * d;
            }
            if e < be {
                be = e;
                bi = k as u8;
            }
        }
        *best = bi;
        err += be;
    }
    (idx, err)
}

/// Sixteen pixels against a sixteen-entry palette, in registers.
///
/// This search is **~73% of BC6H encode** by ceiling probe (4.0 ms against 1.1
/// with it stubbed) and was entirely scalar: 16 x 16 x 3 operations per fit.
///
/// # Why 32-bit lanes are enough
///
/// The values are half bits, so a channel difference reaches +/-31 775 and its
/// square 1.01e9 — which fits `i32`. The sum of three reaches **3.03e9**, which
/// does not fit `i32` but does fit **`u32`** (4.29e9). The sums are therefore
/// kept as `u32` bit patterns and compared with a sign-bias, which is exact.
/// Only the final accumulation across sixteen pixels needs `i64`, and that is
/// done once after extraction.
///
/// Selection matches the scalar twin: strict `<` keeps the lowest index on ties,
/// and `cmpgt(best, cur)` on biased values is exactly `cur < best` unsigned.
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
unsafe fn fit_avx2(halves: &Halves, pal: &Halves) -> ([u8; 16], i64) {
    use std::arch::x86_64::*;

    let ld = |c: usize, h: usize| {
        _mm256_cvtepi16_epi32(_mm_loadu_si128(
            halves[c].as_ptr().add(h * 8) as *const __m128i
        ))
    };
    let (r0, r1) = (ld(0, 0), ld(0, 1));
    let (g0, g1) = (ld(1, 0), ld(1, 1));
    let (b0, b1) = (ld(2, 0), ld(2, 1));

    let bias = _mm256_set1_epi32(i32::MIN);
    // Biased u32::MAX, i.e. "no candidate yet".
    let mut best0 = _mm256_set1_epi32(i32::MAX);
    let mut best1 = _mm256_set1_epi32(i32::MAX);
    let mut idx0 = _mm256_setzero_si256();
    let mut idx1 = _mm256_setzero_si256();

    for k in 0..16 {
        let pr = _mm256_set1_epi32(pal[0][k] as i32);
        let pg = _mm256_set1_epi32(pal[1][k] as i32);
        let pb = _mm256_set1_epi32(pal[2][k] as i32);
        let kv = _mm256_set1_epi32(k as i32);

        let sq = |r: __m256i, g: __m256i, b: __m256i| {
            let dr = _mm256_sub_epi32(pr, r);
            let dg = _mm256_sub_epi32(pg, g);
            let db = _mm256_sub_epi32(pb, b);
            // Each square fits i32; the sum is read as u32 below.
            _mm256_add_epi32(
                _mm256_add_epi32(_mm256_mullo_epi32(dr, dr), _mm256_mullo_epi32(dg, dg)),
                _mm256_mullo_epi32(db, db),
            )
        };
        let c0 = _mm256_xor_si256(sq(r0, g0, b0), bias);
        let c1 = _mm256_xor_si256(sq(r1, g1, b1), bias);

        let m0 = _mm256_cmpgt_epi32(best0, c0);
        let m1 = _mm256_cmpgt_epi32(best1, c1);
        best0 = _mm256_blendv_epi8(best0, c0, m0);
        best1 = _mm256_blendv_epi8(best1, c1, m1);
        idx0 = _mm256_blendv_epi8(idx0, kv, m0);
        idx1 = _mm256_blendv_epi8(idx1, kv, m1);
    }

    let mut e = [0i32; 16];
    let mut ix = [0i32; 16];
    _mm256_storeu_si256(
        e.as_mut_ptr() as *mut __m256i,
        _mm256_xor_si256(best0, bias),
    );
    _mm256_storeu_si256(
        e.as_mut_ptr().add(8) as *mut __m256i,
        _mm256_xor_si256(best1, bias),
    );
    _mm256_storeu_si256(ix.as_mut_ptr() as *mut __m256i, idx0);
    _mm256_storeu_si256(ix.as_mut_ptr().add(8) as *mut __m256i, idx1);

    let mut idx = [0u8; 16];
    let mut err = 0i64;
    for i in 0..16 {
        idx[i] = ix[i] as u8;
        err += e[i] as u32 as i64;
    }
    (idx, err)
}

#[cfg(test)]
mod fit_oracle {
    use super::{fit, fit_scalar, Halves};

    fn planar(px: &[[i32; 3]; 16]) -> Halves {
        std::array::from_fn(|c| std::array::from_fn(|i| px[i][c] as i16))
    }

    /// The vector fit must match the scalar one exactly, including the tie-break
    /// (lowest index wins) and the wide half-bit range where a 32-bit signed sum
    /// would overflow but the unsigned one does not.
    #[test]
    fn fit_matches_scalar() {
        let mut state = 0x6bc6_7777_3333_9999u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for case in 0..60_000u32 {
            let mut halves = [[0i32; 3]; 16];
            let mut pal = [[0i32; 3]; 16];
            match case {
                // Widest possible separation: exercises the u32 sum.
                0 => {
                    for h in halves.iter_mut() {
                        *h = [0, 0, 0];
                    }
                    for p in pal.iter_mut() {
                        *p = [31775, 31775, 31775];
                    }
                }
                // Duplicate palette entries: the tie-break is the whole question.
                1 => {
                    for (i, h) in halves.iter_mut().enumerate() {
                        *h = [i as i32 * 2000, 100, 7];
                    }
                    for p in pal.iter_mut() {
                        *p = [500, 100, 7];
                    }
                }
                _ => {
                    for h in halves.iter_mut() {
                        *h = [
                            (next() % 31776) as i32,
                            (next() % 31776) as i32,
                            (next() % 31776) as i32,
                        ];
                    }
                    for p in pal.iter_mut() {
                        *p = [
                            (next() % 31776) as i32,
                            (next() % 31776) as i32,
                            (next() % 31776) as i32,
                        ];
                    }
                }
            }
            let (halves, pal) = (planar(&halves), planar(&pal));
            assert_eq!(fit(&halves, &pal), fit_scalar(&halves, &pal), "case {case}");
        }
    }
}

/// Fit one quantized pair; returns (qw, qx, indices, SSE), swapped if the
/// anchor pixel needs it.
#[allow(clippy::type_complexity)]
fn try_pair(
    halves: &Halves,
    mut qw: [i32; 3],
    mut qx: [i32; 3],
) -> ([i32; 3], [i32; 3], [u8; 16], i64) {
    let pal = palette(qw, qx);
    let (mut idx, err) = fit(halves, &pal);
    // Anchor: pixel 0's index has 3 bits (MSB implicitly 0). W4 symmetry:
    // W4[15-i] == 64 - W4[i], so swap + invert reconstructs identically.
    if idx[0] > 7 {
        std::mem::swap(&mut qw, &mut qx);
        for v in idx.iter_mut() {
            *v = 15 - *v;
        }
    }
    (qw, qx, idx, err)
}

/// Half bits of a block, and the (max, min) of each channel.
fn to_halves(pixels: &[[f32; 4]; 16]) -> (Halves, [i32; 3], [i32; 3]) {
    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
    if crate::encode::blocks::simd_avx2() {
        let mut halves: Halves = [[0; 16]; 3];
        // SAFETY: guarded by the runtime check above.
        let (hi, lo) = unsafe { super::bc6h_simd::halves_avx2(pixels, &mut halves) };
        return (halves, hi, lo);
    }
    to_halves_scalar(pixels)
}

/// Scalar twin and oracle for the AVX2 conversion. Out of line for the same
/// reason as [`fit_scalar`].
#[cold]
#[inline(never)]
pub(super) fn to_halves_scalar(pixels: &[[f32; 4]; 16]) -> (Halves, [i32; 3], [i32; 3]) {
    let mut halves: Halves = [[0; 16]; 3];
    let mut lo = [i32::MAX; 3];
    let mut hi = [0i32; 3];
    for (i, p) in pixels.iter().enumerate() {
        for c in 0..3 {
            let h = f32_to_half_uf16(p[c]) as i32;
            halves[c][i] = h as i16;
            lo[c] = lo[c].min(h);
            hi[c] = hi[c].max(h);
        }
    }
    (halves, hi, lo)
}

/// Encode one 4x4 block of RGBA f32 (alpha ignored) to a mode-11 BC6H_UF16
/// block.
pub(crate) fn encode_block_uf16(pixels: &[[f32; 4]; 16], out: &mut [u8]) {
    let (halves, hi, lo) = to_halves(pixels);

    // One colour: both endpoints quantize alike, so all sixteen palette entries
    // are equal, every index is 0, and the refit's determinant is 0.
    if lo == hi {
        let q = hi.map(quantize10_for_half);
        pack_block(q, q, &[0; 16], out);
        return;
    }

    // Seed: per-channel min/max, then one LS refit round in the half domain.
    let (mut qw, mut qx, mut idx, err) = try_pair(
        &halves,
        hi.map(quantize10_for_half),
        lo.map(quantize10_for_half),
    );
    if err > 0 {
        if let Some((r0, r1)) = ls_endpoints(&halves, &idx) {
            let r0 = r0.map(quantize10_for_half);
            let r1 = r1.map(quantize10_for_half);
            // The same pair, in either order, spans the same sixteen colours
            // (W4[15-i] == 64 - W4[i]), so its error equals `err` and the
            // strict test below would reject it: no need to fit it.
            if (r0, r1) != (qw, qx) && (r0, r1) != (qx, qw) {
                let cand = try_pair(&halves, r0, r1);
                if cand.3 < err {
                    (qw, qx, idx, _) = cand;
                }
            }
        }
    }
    pack_block(qw, qx, &idx, out);
}

/// Pack: 5 mode bits (0b00011 LSB-first), 6x10-bit endpoints, 63 index bits
/// (pixel 0 gets 3).
#[inline]
fn pack_block(qw: [i32; 3], qx: [i32; 3], idx: &[u8; 16], out: &mut [u8]) {
    let mut bits = Bits::default();
    bits.push(0b00011, 5);
    bits.push(qw[0] as u64, 10);
    bits.push(qw[1] as u64, 10);
    bits.push(qw[2] as u64, 10);
    bits.push(qx[0] as u64, 10);
    bits.push(qx[1] as u64, 10);
    bits.push(qx[2] as u64, 10);
    bits.push(idx[0] as u64, 3);
    for &v in &idx[1..] {
        bits.push(v as u64, 4);
    }
    out[..16].copy_from_slice(&bits.into_array());
}

/// `x.round().clamp(0.0, 65504.0) as i32`, without the libm call.
///
/// Same shape as `blocks::round_clamp_u8` — clamp first (integer bounds, so
/// clamping before rounding cannot change the result), then exploit that a
/// non-negative value makes round-half-away-from-zero equal `floor(x + 0.5)`.
/// One thing does NOT carry over from the f32 helper: `x` here is a
/// full-precision f64, and the naive `x + 0.5` can itself round — for the
/// largest f64 below a half-integer, `x + 0.5` rounds UP to exactly the tie,
/// and flooring that misrounds by one. So no addition: truncate (exact, and
/// equal to floor since `c` is non-negative), subtract (exact — Sterbenz for
/// `t >= 1`, trivial for `t == 0`), and compare the exact fraction to 0.5.
///
/// NaN cannot reach this (the `det` guard), but it agrees anyway: both
/// spellings saturate NaN to 0. `round_oracle` sweeps the equivalence.
#[inline]
fn round_clamp_bc6h(x: f64) -> i32 {
    let c = x.clamp(0.0, 65504.0);
    let t = c as i32;
    t + ((c - t as f64) >= 0.5) as i32
}

/// LS endpoints from current indices (half-bits domain, W4 weights).
fn ls_endpoints(halves: &Halves, indices: &[u8; 16]) -> Option<([i32; 3], [i32; 3])> {
    let mut a00 = 0f64;
    let mut a01 = 0f64;
    let mut a11 = 0f64;
    let mut b0 = [0f64; 3];
    let mut b1 = [0f64; 3];
    for (i, &ix) in indices.iter().enumerate() {
        let w = W4[ix as usize] as f64 / 64.0;
        let u = 1.0 - w;
        a00 += u * u;
        a01 += u * w;
        a11 += w * w;
        for c in 0..3 {
            let x = halves[c][i] as f64;
            b0[c] += u * x;
            b1[c] += w * x;
        }
    }
    let det = a00 * a11 - a01 * a01;
    if det.abs() < 1e-6 {
        return None;
    }
    let mut e0 = [0i32; 3];
    let mut e1 = [0i32; 3];
    for c in 0..3 {
        e0[c] = round_clamp_bc6h((a11 * b0[c] - a01 * b1[c]) / det);
        e1[c] = round_clamp_bc6h((a00 * b1[c] - a01 * b0[c]) / det);
    }
    Some((e0, e1))
}

#[derive(Default)]
struct Bits {
    low: u64,
    high: u64,
    pos: u32,
}

impl Bits {
    fn push(&mut self, value: u64, n: u32) {
        let mask = if n == 64 { u64::MAX } else { (1u64 << n) - 1 };
        let v = value & mask;
        if self.pos < 64 {
            self.low |= v << self.pos;
            if self.pos + n > 64 {
                self.high |= v >> (64 - self.pos);
            }
        } else {
            self.high |= v << (self.pos - 64);
        }
        self.pos += n;
    }

    fn into_array(self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[0..8].copy_from_slice(&self.low.to_le_bytes());
        out[8..16].copy_from_slice(&self.high.to_le_bytes());
        out
    }
}

/// The 4x4 pixels starting at `rgba[start]`, rows `stride` floats apart. The
/// block lies wholly inside the surface, so no coordinate needs clamping.
#[inline]
fn gather_whole(rgba: &[f32], start: usize, stride: usize) -> [[f32; 4]; 16] {
    let mut px = [[0f32; 4]; 16];
    for (row, dst) in px.chunks_exact_mut(4).enumerate() {
        let src = &rgba[start + row * stride..][..16];
        for (d, s) in dst.iter_mut().zip(src.chunks_exact(4)) {
            d.copy_from_slice(s);
        }
    }
    px
}

/// The pixels of block (`bx`, `by`), repeating the last column and row where
/// the block hangs over the surface.
fn gather_clamped(rgba: &[f32], w: usize, h: usize, bx: usize, by: usize) -> [[f32; 4]; 16] {
    let mut px = [[0f32; 4]; 16];
    for row in 0..4 {
        for col in 0..4 {
            let x = (bx * 4 + col).min(w - 1);
            let y = (by * 4 + row).min(h - 1);
            let i = (y * w + x) * 4;
            px[row * 4 + col] = [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]];
        }
    }
    px
}

/// Encode a full RGBA f32 slice to BC6H_UF16 mode-11 blocks.
pub(crate) fn encode_slice_uf16(
    rgba: &[f32],
    width: u32,
    height: u32,
    out: &mut [u8],
) -> Result<(), Error> {
    if width == 0 || height == 0 {
        return Err(Error::InvalidField("zero image dimension".into()));
    }
    let w = width as usize;
    let h = height as usize;
    if rgba.len() < w * h * 4 {
        return Err(Error::TruncatedData);
    }
    let blocks_x = w.div_ceil(4);
    let blocks_y = h.div_ceil(4);
    let need = blocks_x
        .checked_mul(blocks_y)
        .and_then(|n| n.checked_mul(16))
        .ok_or(Error::OutOfBounds)?;
    if out.len() < need {
        return Err(Error::TruncatedData);
    }
    for by in 0..blocks_y {
        for bx in 0..blocks_x {
            let px = if bx * 4 + 4 <= w && by * 4 + 4 <= h {
                gather_whole(rgba, (by * 4 * w + bx * 4) * 4, w * 4)
            } else {
                gather_clamped(rgba, w, h, bx, by)
            };
            let oi = (by * blocks_x + bx) * 16;
            encode_block_uf16(&px, &mut out[oi..oi + 16]);
        }
    }
    Ok(())
}

#[cfg(test)]
mod round_oracle {
    use super::round_clamp_bc6h;

    fn want(x: f64) -> i32 {
        x.round().clamp(0.0, 65504.0) as i32
    }

    /// `round_clamp_bc6h` must equal `x.round().clamp(0.0, 65504.0) as i32`.
    /// The adversarial set is every half-integer tie in range plus its two
    /// f64 neighbours — the neighbour below the tie is exactly the input the
    /// naive `floor(x + 0.5)` misrounds — then boundaries, specials, and a
    /// dense pseudo-random sweep over (and beyond) the clamp range.
    #[test]
    fn round_clamp_bc6h_matches_round_then_clamp() {
        for k in 0..=65504i64 {
            let tie = k as f64 + 0.5;
            for x in [
                tie,
                f64::from_bits(tie.to_bits() - 1),
                f64::from_bits(tie.to_bits() + 1),
                k as f64,
            ] {
                assert_eq!(
                    round_clamp_bc6h(x),
                    want(x),
                    "x = {x:?} ({:#x})",
                    x.to_bits()
                );
            }
        }
        for x in [
            0.0,
            -0.0,
            -0.25,
            -0.5,
            -1.5,
            -1e300,
            65504.0,
            65504.4999,
            65504.5,
            65505.7,
            1e300,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            f64::MIN_POSITIVE,
            -f64::MIN_POSITIVE,
        ] {
            assert_eq!(
                round_clamp_bc6h(x),
                want(x),
                "x = {x:?} ({:#x})",
                x.to_bits()
            );
        }
        let mut state = 0x6bc6_5150_c0de_2026u64;
        for _ in 0..400_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            // [-4096, +69600): covers below-zero, in-range, and above-clamp.
            let x = (state >> 11) as f64 / (1u64 << 53) as f64 * 73696.0 - 4096.0;
            assert_eq!(
                round_clamp_bc6h(x),
                want(x),
                "x = {x:?} ({:#x})",
                x.to_bits()
            );
        }
    }
}

/// The straightforward encoder, kept as the oracle for every shortcut and
/// kernel above: candidate search per endpoint, f64 least squares, two full
/// scalar fits, no early outs.
#[cfg(test)]
mod reference {
    use super::{f32_to_half_uf16, half_from_interp, round_clamp_bc6h, unquantize10, Bits, W4};

    pub(super) type Pixels = [[i32; 3]; 16];

    pub(super) fn quantize(target_half: i32) -> i32 {
        let est = target_half / 31;
        let mut best_q = 0;
        let mut best_e = i64::MAX;
        for q in (est - 2).max(0)..=(est + 2).min(1023) {
            let h = half_from_interp(unquantize10(q));
            let e = ((h - target_half) as i64).pow(2);
            if e < best_e {
                best_e = e;
                best_q = q;
            }
        }
        best_q
    }

    pub(super) fn palette(qw: [i32; 3], qx: [i32; 3]) -> Pixels {
        let uw = qw.map(unquantize10);
        let ux = qx.map(unquantize10);
        let mut pal = [[0i32; 3]; 16];
        for (k, &w) in W4.iter().enumerate() {
            for c in 0..3 {
                pal[k][c] = half_from_interp((uw[c] * (64 - w) + ux[c] * w + 32) >> 6);
            }
        }
        pal
    }

    pub(super) fn fit(halves: &Pixels, pal: &Pixels) -> ([u8; 16], i64) {
        let mut idx = [0u8; 16];
        let mut err = 0i64;
        for (i, px) in halves.iter().enumerate() {
            let mut be = i64::MAX;
            for (k, p) in pal.iter().enumerate() {
                let e: i64 = (0..3).map(|c| ((p[c] - px[c]) as i64).pow(2)).sum();
                if e < be {
                    be = e;
                    idx[i] = k as u8;
                }
            }
            err += be;
        }
        (idx, err)
    }

    #[allow(clippy::type_complexity)]
    fn try_pair(
        halves: &Pixels,
        e0: [i32; 3],
        e1: [i32; 3],
    ) -> ([i32; 3], [i32; 3], [u8; 16], i64) {
        let (mut qw, mut qx) = (e0.map(quantize), e1.map(quantize));
        let (mut idx, err) = fit(halves, &palette(qw, qx));
        if idx[0] > 7 {
            std::mem::swap(&mut qw, &mut qx);
            idx = idx.map(|v| 15 - v);
        }
        (qw, qx, idx, err)
    }

    pub(super) fn ls_endpoints(
        halves: &Pixels,
        indices: &[u8; 16],
    ) -> Option<([i32; 3], [i32; 3])> {
        let (mut a00, mut a01, mut a11) = (0f64, 0f64, 0f64);
        let mut b0 = [0f64; 3];
        let mut b1 = [0f64; 3];
        for (i, px) in halves.iter().enumerate() {
            let w = W4[indices[i] as usize] as f64 / 64.0;
            let u = 1.0 - w;
            a00 += u * u;
            a01 += u * w;
            a11 += w * w;
            for c in 0..3 {
                let x = px[c] as f64;
                b0[c] += u * x;
                b1[c] += w * x;
            }
        }
        let det = a00 * a11 - a01 * a01;
        if det.abs() < 1e-6 {
            return None;
        }
        let mut e0 = [0i32; 3];
        let mut e1 = [0i32; 3];
        for c in 0..3 {
            e0[c] = round_clamp_bc6h((a11 * b0[c] - a01 * b1[c]) / det);
            e1[c] = round_clamp_bc6h((a00 * b1[c] - a01 * b0[c]) / det);
        }
        Some((e0, e1))
    }

    pub(super) fn encode_block(pixels: &[[f32; 4]; 16]) -> [u8; 16] {
        let halves: Pixels = pixels.map(|p| [p[0], p[1], p[2]].map(|v| f32_to_half_uf16(v) as i32));
        let mut lo = [i32::MAX; 3];
        let mut hi = [0i32; 3];
        for p in &halves {
            for c in 0..3 {
                lo[c] = lo[c].min(p[c]);
                hi[c] = hi[c].max(p[c]);
            }
        }
        let (mut qw, mut qx, mut idx, err) = try_pair(&halves, hi, lo);
        if err > 0 {
            if let Some((r0, r1)) = ls_endpoints(&halves, &idx) {
                let cand = try_pair(&halves, r0, r1);
                if cand.3 < err {
                    (qw, qx, idx, _) = cand;
                }
            }
        }
        let mut bits = Bits::default();
        bits.push(0b00011, 5);
        for q in qw.iter().chain(&qx) {
            bits.push(*q as u64, 10);
        }
        bits.push(idx[0] as u64, 3);
        for &v in &idx[1..] {
            bits.push(v as u64, 4);
        }
        bits.into_array()
    }

    pub(super) fn encode_slice(rgba: &[f32], w: usize, h: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for by in 0..h.div_ceil(4) {
            for bx in 0..w.div_ceil(4) {
                let px = std::array::from_fn(|i| {
                    let x = (bx * 4 + i % 4).min(w - 1);
                    let y = (by * 4 + i / 4).min(h - 1);
                    std::array::from_fn(|c| rgba[(y * w + x) * 4 + c])
                });
                out.extend_from_slice(&encode_block(&px));
            }
        }
        out
    }
}

#[cfg(test)]
mod slice_oracle {
    use super::{encode_slice_uf16, quantize10_for_half, reference};

    /// The closed form against the candidate search, over every target a half
    /// or a clamped refit can produce, with a margin on both sides.
    #[test]
    fn quantize_closed_form_matches_search() {
        for t in -200..=66_000 {
            assert_eq!(quantize10_for_half(t), reference::quantize(t), "t = {t}");
        }
    }

    /// The shipped encoder against the reference, over block shapes that reach
    /// every shortcut: flat, two-colour, near-flat, smooth, noisy, subnormal,
    /// near-maximum, raw bit patterns (NaN, infinities, negatives), and sizes
    /// that leave partial blocks.
    #[test]
    fn slice_matches_reference() {
        let mut state = 0x6bc6_1234_9999_2026u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state >> 16
        };
        for case in 0..1_500u64 {
            let (w, h) = if case % 3 == 0 {
                (1 + next() as usize % 13, 1 + next() as usize % 13)
            } else {
                (16, 16)
            };
            let mut px = vec![1f32; w * h * 4];
            for by in (0..h).step_by(4) {
                for bx in (0..w).step_by(4) {
                    let kind = next() % 11;
                    let scale = ((next() % 3400) as f32 / 100.0 - 17.0).exp2();
                    let a: [f32; 3] =
                        std::array::from_fn(|_| scale * (1.0 + (next() % 1000) as f32 / 500.0));
                    for y in by..(by + 4).min(h) {
                        for x in bx..(bx + 4).min(w) {
                            let odd = (x + y) & 1;
                            for c in 0..3 {
                                let f = (next() % 65_536) as f32 / 65_536.0;
                                px[(y * w + x) * 4 + c] = match kind {
                                    0 => a[c],
                                    1 => a[(c + odd) % 3],
                                    2 => a[c] * (1.0 + f * 0.004),
                                    3 => a[c] * (1.0 + f * 0.05),
                                    4 => a[c] * (1.0 + f),
                                    5 => a[c] * (1.0 + (x % 4 + y % 4) as f32 * 0.1),
                                    6 => (f * 34.0 - 17.0).exp2(),
                                    7 => f * 2e-7,
                                    8 => 60_000.0 + f * 9_000.0,
                                    9 => a[c] * if f < 0.1 { 30.0 } else { 1.0 },
                                    _ => f32::from_bits(next() as u32),
                                };
                            }
                        }
                    }
                }
            }
            let want = reference::encode_slice(&px, w, h);
            let mut got = vec![0u8; want.len()];
            encode_slice_uf16(&px, w as u32, h as u32, &mut got).unwrap();
            assert_eq!(got, want, "case {case} {w}x{h}");
        }
    }
}
