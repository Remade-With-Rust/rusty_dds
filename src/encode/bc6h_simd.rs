//! AVX2 kernels for the BC6H encoder, each byte-identical to its scalar twin in
//! [`super::bc6h`] and reachable only behind the runtime AVX2 check.
//!
//! Pixel order inside a 16-lane register: the low half holds the even pixels
//! 0, 2, .. 14 and the high half the odd ones. That is what the row loads
//! produce without a cross-lane permute, and only the block's output cares.

#![allow(unsafe_code)]

use std::arch::x86_64::*;

#[cfg(test)]
use super::bc6h::Halves;
use super::bc6h::{gather_clamped, W4};

/// `(64 - w, w)` for the sixteen palette weights, as `madd` operand pairs.
static W4_PAIRS: [i16; 32] = {
    let mut t = [0i16; 32];
    let mut k = 0;
    while k < 16 {
        t[2 * k] = (64 - W4[k]) as i16;
        t[2 * k + 1] = W4[k] as i16;
        k += 1;
    }
    t
};

/// The whole slice, one block after another. One feature check per surface, and
/// each large kernel has a single call site below this loop, so that it can
/// inline here and leave the pixels in registers between the steps.
///
/// # Safety
///
/// AVX2; `rgba` holds `w * h` RGBA pixels, `w` and `h` are non-zero, and `out`
/// holds 16 bytes per block.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn encode_slice_avx2(rgba: &[f32], w: usize, h: usize, out: &mut [u8]) {
    debug_assert!(rgba.len() >= w * h * 4);
    let blocks_x = w.div_ceil(4);
    for (by, row) in out
        .chunks_exact_mut(blocks_x * 16)
        .take(h.div_ceil(4))
        .enumerate()
    {
        for (bx, dst) in row.chunks_exact_mut(16).enumerate() {
            let edge;
            let (p, stride) = if bx * 4 + 4 <= w && by * 4 + 4 <= h {
                // All four rows of sixteen floats lie inside the surface.
                (rgba.as_ptr().add((by * 4 * w + bx * 4) * 4), w * 4)
            } else {
                edge = gather_clamped(rgba, w, h, bx, by);
                (edge.as_ptr() as *const f32, 16)
            };
            encode_block(p, stride, dst);
        }
    }
}

/// `super::bc6h::encode_block_uf16` in registers, same steps in the same order.
///
/// # Safety
///
/// As for [`halves_lanes`].
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn encode_block(p: *const f32, stride: usize, out: &mut [u8]) {
    let (r, g, b, ends) = halves_lanes(p, stride);
    let px = [r, g, b];
    let (mut q, mut uq) = quantize_lanes(ends);
    // Equal extremes in r, g and b: one colour, all indices 0.
    let same = _mm_cmpeq_epi16(ends, _mm_unpackhi_epi64(ends, ends));
    if _mm_movemask_epi8(same) & 0x3F == 0x3F {
        pack_lanes(q, _mm256_setzero_si256(), out);
        return;
    }

    // The seed pair, then its refit if that is a strict improvement. Any error
    // beats the initial one, so the seed is always taken.
    let swap = |q: __m128i| _mm_shuffle_epi32(q, 0x4E);
    let mut cand = q;
    let (mut idx, mut err) = (_mm256_setzero_si256(), i64::MAX);
    loop {
        let (mut ci, e) = fit_lanes(px, palette_lanes(uq));
        if e >= err {
            break;
        }
        // Pixel 0's index has no top bit: swap the endpoints and invert
        // (`15 - v` is `v ^ 15`) when it is set.
        if _mm_cvtsi128_si32(_mm256_castsi256_si128(ci)) & 8 != 0 {
            cand = swap(cand);
            ci = _mm256_xor_si256(ci, _mm256_set1_epi16(15));
        }
        let refit = err != i64::MAX;
        (q, idx, err) = (cand, ci, e);
        if refit || e == 0 {
            break;
        }
        // The refit sees the indices after the swap, as in the scalar.
        let Some(t) = solve_lanes(px, idx) else {
            break;
        };
        (cand, uq) = quantize_lanes(t);
        // The pair just fitted again: its error is `err`, which is no strict
        // improvement. Swapped ends would tie too, but a refit rarely turns
        // the indices around, so those are left to the fit to reject.
        let rgb = _mm_set1_epi64x(0x0000_FFFF_FFFF_FFFF);
        if _mm_testz_si128(_mm_xor_si128(cand, q), rgb) != 0 {
            break;
        }
    }

    pack_lanes(q, idx, out);
}

/// `super::bc6h::pack_block` from the endpoint register `[qw r, g, b, _, qx r,
/// g, b, _]` and the 16-bit index lanes in the module's pixel order.
///
/// # Layout
///
/// Five mode bits, six 10-bit endpoints from bit 5, then the indices. The last
/// endpoint ends at bit 65, pixel 0 takes three bits there, and pixel `i` takes
/// four at `64 + 4 * i`: the nibble string of the indices with its lowest
/// nibble doubled, plus the endpoint's top bit.
///
/// # Safety
///
/// AVX2; `out` holds 16 bytes, endpoints are below 1024, indices below 16 and
/// pixel 0's below 8.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn pack_lanes(q: __m128i, idx: __m256i, out: &mut [u8]) {
    debug_assert!(out.len() >= 16);
    // Per endpoint [r + g * 1024, b] in 32-bit lanes, closed up to
    // `(r | g << 10 | b << 20) << 5`.
    let e = _mm_madd_epi16(q, _mm_setr_epi16(1, 1024, 1, 0, 1, 1024, 1, 0));
    let e = _mm_srli_epi64(_mm_sllv_epi32(e, _mm_setr_epi32(12, 0, 12, 0)), 7);
    let (e0, e1) = (_mm_cvtsi128_si64(e) as u64, _mm_extract_epi64(e, 1) as u64);
    let (even, odd) = (
        _mm256_castsi256_si128(idx),
        _mm256_extracti128_si256(idx, 1),
    );
    let pairs = _mm_or_si128(even, _mm_slli_epi16(odd, 4));
    let n = _mm_cvtsi128_si64(_mm_packus_epi16(pairs, pairs)) as u64;
    let low = e0 | (e1 << 30) | 0b00011;
    let high = (n + (n & 7)) | (e1 >> 34);
    let d = out.as_mut_ptr() as *mut u64;
    d.write_unaligned(low.to_le());
    d.add(1).write_unaligned(high.to_le());
}

/// `super::bc6h::quantize10_for_half` on eight `u16` targets; returns the
/// quantized endpoints and their unquantized values.
///
/// # Exactness
///
/// `(t * 33826) >> 20` is `t / 31` up to 34966, and the quotient is discarded
/// above 31805. The range tests are signed: a target of 32768 or more reads as
/// negative, fails `> 23` and becomes 0, which is the scalar's result for
/// everything above 31805.
///
/// `unquantize10` is `q * 64 + 32` away from the pins, and the masks that set
/// the pins are at hand here: the top one saturates the lane to 0xFFFF, the
/// bottom one clears it.
///
/// # Safety
///
/// AVX2.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn quantize_lanes(t: __m128i) -> (__m128i, __m128i) {
    let q = _mm_srli_epi16(_mm_mulhi_epu16(t, _mm_set1_epi16(33826u16 as i16)), 4);
    let q = _mm_max_epi16(q, _mm_set1_epi16(1));
    let q = _mm_min_epi16(q, _mm_set1_epi16(1022));
    let top = _mm_cmpgt_epi16(t, _mm_set1_epi16(31720));
    let live = _mm_andnot_si128(
        _mm_cmpgt_epi16(t, _mm_set1_epi16(31805)),
        _mm_cmpgt_epi16(t, _mm_set1_epi16(23)),
    );
    let uq = _mm_or_si128(_mm_slli_epi16(q, 6), _mm_set1_epi16(32));
    let uq = _mm_or_si128(uq, top);
    // 1022 - (-1): the top pin.
    let q = _mm_sub_epi16(q, top);
    (_mm_and_si128(q, live), _mm_and_si128(uq, live))
}

/// Sixteen RGBA f32 pixels, rows `stride` floats apart, to UF16 half bits:
/// (r, g, b) in the module's pixel order, and the channel extremes as eight
/// `u16` lanes `[max r, g, b, a, min r, g, b, a]`.
///
/// # Exactness (against `f32_to_half_uf16`)
///
/// * `max_ps(v, 0)` returns its second operand for NaN, so NaN, negatives and
///   -0 all become +0.
/// * Normal halves: adding half of the last kept bit and subtracting
///   `112 << 23` rebiases the exponent and rounds half up in one addition; the
///   65504 clamp comes first, so nothing carries past 0x7BFF. An input below
///   the normal range goes negative and the unsigned pack makes it 0.
/// * Subnormal halves (2^-24 up to 2^-14) are `floor(v * 2^24 + 0.5)`: scaling
///   by 2^25 is exact, and `(t + 1) >> 1` rounds half up. Inputs below 2^-24
///   are 0 in the scalar too.
///
/// # Safety
///
/// AVX2, and `p` valid for 16 reads at each of the four rows.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn halves_lanes(p: *const f32, stride: usize) -> (__m256i, __m256i, __m256i, __m128i) {
    let zero = _mm256_setzero_ps();
    let max = _mm256_set1_ps(65504.0);
    let rebias = _mm256_set1_epi32(0x1000 - (112 << 23));
    let sub_lo = _mm256_set1_epi32(0x3380_0000); // 2^-24
    let mut f = [zero; 8];
    let mut h = [_mm256_setzero_si256(); 8];
    // Smallest distance above 2^-24, as u32: below-range inputs wrap to the top.
    let mut near = _mm256_set1_epi32(-1);
    for i in 0..8 {
        let v = _mm256_loadu_ps(p.add((i / 2) * stride + (i % 2) * 8));
        f[i] = _mm256_min_ps(_mm256_max_ps(v, zero), max);
        let bits = _mm256_castps_si256(f[i]);
        h[i] = _mm256_srai_epi32(_mm256_add_epi32(bits, rebias), 13);
        near = _mm256_min_epu32(near, _mm256_sub_epi32(bits, sub_lo));
    }
    // 2^-14 - 2^-24 in bit patterns, less one.
    let last = _mm256_set1_epi32(0x0500_0000 - 1);
    let hit = _mm256_cmpeq_epi32(_mm256_min_epu32(near, last), near);
    if _mm256_movemask_epi8(hit) != 0 {
        let scale = _mm256_set1_ps(33_554_432.0); // 2^25
        let one = _mm256_set1_epi32(1);
        for i in 0..8 {
            let d = _mm256_sub_epi32(_mm256_castps_si256(f[i]), sub_lo);
            let m = _mm256_cmpeq_epi32(_mm256_min_epu32(d, last), d);
            let t = _mm256_cvttps_epi32(_mm256_mul_ps(f[i], scale));
            let s = _mm256_srli_epi32(_mm256_add_epi32(t, one), 1);
            h[i] = _mm256_blendv_epi8(h[i], s, m);
        }
    }

    // One register per row: [p0 p2 | p1 p3], RGBA each.
    let x0 = _mm256_packus_epi32(h[0], h[1]);
    let x1 = _mm256_packus_epi32(h[2], h[3]);
    let x2 = _mm256_packus_epi32(h[4], h[5]);
    let x3 = _mm256_packus_epi32(h[6], h[7]);

    let fold = |v: __m256i| (_mm256_castsi256_si128(v), _mm256_extracti128_si256(v, 1));
    let (a, b) = fold(_mm256_max_epi16(
        _mm256_max_epi16(x0, x1),
        _mm256_max_epi16(x2, x3),
    ));
    let hi = _mm_max_epi16(a, b);
    let hi = _mm_max_epi16(hi, _mm_unpackhi_epi64(hi, hi));
    let (a, b) = fold(_mm256_min_epi16(
        _mm256_min_epi16(x0, x1),
        _mm256_min_epi16(x2, x3),
    ));
    let lo = _mm_min_epi16(a, b);
    let lo = _mm_min_epi16(lo, _mm_unpackhi_epi64(lo, lo));
    let ends = _mm_unpacklo_epi64(hi, lo);

    // Pair up equal channels, then gather them across the rows.
    let sel = _mm256_setr_epi8(
        0, 1, 8, 9, 2, 3, 10, 11, 4, 5, 12, 13, 6, 7, 14, 15, //
        0, 1, 8, 9, 2, 3, 10, 11, 4, 5, 12, 13, 6, 7, 14, 15,
    );
    let x0 = _mm256_shuffle_epi8(x0, sel);
    let x1 = _mm256_shuffle_epi8(x1, sel);
    let x2 = _mm256_shuffle_epi8(x2, sel);
    let x3 = _mm256_shuffle_epi8(x3, sel);
    let rg0 = _mm256_unpacklo_epi32(x0, x1);
    let rg1 = _mm256_unpacklo_epi32(x2, x3);
    let ba0 = _mm256_unpackhi_epi32(x0, x1);
    let ba1 = _mm256_unpackhi_epi32(x2, x3);
    (
        _mm256_unpacklo_epi64(rg0, rg1),
        _mm256_unpackhi_epi64(rg0, rg1),
        _mm256_unpacklo_epi64(ba0, ba1),
        ends,
    )
}

/// [`halves_lanes`] into arrays in pixel order; returns (max, min) per channel.
///
/// # Safety
///
/// AVX2.
#[cfg(test)]
#[target_feature(enable = "avx2")]
unsafe fn halves_avx2(px: &[[f32; 4]; 16], halves: &mut Halves) -> ([i32; 3], [i32; 3]) {
    let (r, g, b, ends) = halves_lanes(px.as_ptr() as *const f32, 16);
    for (v, dst) in [r, g, b].into_iter().zip(halves) {
        let (even, odd) = (_mm256_castsi256_si128(v), _mm256_extracti128_si256(v, 1));
        let d = dst.as_mut_ptr() as *mut __m128i;
        _mm_storeu_si128(d, _mm_unpacklo_epi16(even, odd));
        _mm_storeu_si128(d.add(1), _mm_unpackhi_epi16(even, odd));
    }
    let mut e = [0i32; 8];
    _mm256_storeu_si256(e.as_mut_ptr() as *mut __m256i, _mm256_cvtepu16_epi32(ends));
    ([e[0], e[1], e[2]], [e[4], e[5], e[6]])
}

/// The sixteen-entry palette, one register per channel, from unquantized
/// endpoints `[a r, g, b, _, b r, g, b, _]` in `u16` lanes. Entries come out in
/// the order 0..4, 8..12 | 4..8, 12..16, which a 16-to-32-bit unpack turns into
/// 0..8 and 8..16.
///
/// # Exactness
///
/// `a * (64 - w) + b * w + 32` needs 23 bits. Biasing both endpoints by -32768
/// makes them `i16` and moves the sum by exactly `64 * 32768`, which the shift
/// by 6 turns back into 32768, so the bias is undone after the narrowing pack.
/// The final `(v * 31) >> 6` is the high half of `v * (31 << 10)`.
///
/// # Safety
///
/// AVX2.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn palette_lanes(uq: __m128i) -> [__m256i; 3] {
    let bias = _mm256_set1_epi16(i16::MIN);
    let round = _mm256_set1_epi32(32);
    let scale = _mm256_set1_epi16(31 << 10);
    let w0 = _mm256_loadu_si256(W4_PAIRS.as_ptr() as *const __m256i);
    let w1 = _mm256_loadu_si256(W4_PAIRS.as_ptr().add(16) as *const __m256i);
    let ab = _mm_unpacklo_epi16(uq, _mm_unpackhi_epi64(uq, uq));
    let ab = _mm256_xor_si256(_mm256_broadcastsi128_si256(ab), bias);
    let channel = |p: __m256i| {
        let lo = _mm256_srai_epi32(_mm256_add_epi32(_mm256_madd_epi16(p, w0), round), 6);
        let hi = _mm256_srai_epi32(_mm256_add_epi32(_mm256_madd_epi16(p, w1), round), 6);
        _mm256_mulhi_epu16(_mm256_xor_si256(_mm256_packs_epi32(lo, hi), bias), scale)
    };
    [
        channel(_mm256_shuffle_epi32(ab, 0x00)),
        channel(_mm256_shuffle_epi32(ab, 0x55)),
        channel(_mm256_shuffle_epi32(ab, 0xAA)),
    ]
}

/// [`palette_lanes`] into arrays in entry order.
///
/// # Safety
///
/// AVX2.
#[cfg(test)]
#[target_feature(enable = "avx2")]
unsafe fn palette_avx2(uq: &[u16; 8], pal: &mut Halves) {
    let lanes = palette_lanes(_mm_loadu_si128(uq.as_ptr() as *const __m128i));
    for (v, dst) in lanes.into_iter().zip(pal) {
        _mm256_storeu_si256(
            dst.as_mut_ptr() as *mut __m256i,
            _mm256_permute4x64_epi64(v, 0xD8),
        );
    }
}

/// Sixteen pixels against a sixteen-entry palette; returns the index of each
/// pixel as a 16-bit lane, in the pixels' order, and the block's SSE. The
/// palette is in [`palette_lanes`] order.
///
/// # Exactness
///
/// Half bits are at most 31743, so a channel difference fits `i16` and two
/// squares sum below 2^31 in one `madd`. Three reach 3.03e9, which fits `u32`:
/// the sums are compared unsigned and only the total over the block is widened.
/// `min(best, e) == best` is `best <= e`, so an index moves only on a strict
/// improvement and ties keep the lowest entry, as in the scalar scan.
///
/// # Safety
///
/// AVX2.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn fit_lanes(px: [__m256i; 3], pal: [__m256i; 3]) -> (__m256i, i64) {
    let zero = _mm256_setzero_si256();
    let rg0 = _mm256_unpacklo_epi16(px[0], px[1]);
    let rg1 = _mm256_unpackhi_epi16(px[0], px[1]);
    let b0 = _mm256_unpacklo_epi16(px[2], zero);
    let b1 = _mm256_unpackhi_epi16(px[2], zero);

    // Each entry as an (r, g) and a (b, 0) dword, in entry order.
    let mut prg = [0i32; 16];
    let mut pb = [0i32; 16];
    let d = prg.as_mut_ptr() as *mut __m256i;
    _mm256_storeu_si256(d, _mm256_unpacklo_epi16(pal[0], pal[1]));
    _mm256_storeu_si256(d.add(1), _mm256_unpackhi_epi16(pal[0], pal[1]));
    let d = pb.as_mut_ptr() as *mut __m256i;
    _mm256_storeu_si256(d, _mm256_unpacklo_epi16(pal[2], zero));
    _mm256_storeu_si256(d.add(1), _mm256_unpackhi_epi16(pal[2], zero));

    let sse = |crg: __m256i, cb: __m256i, rg: __m256i, b: __m256i| {
        let drg = _mm256_sub_epi16(crg, rg);
        let db = _mm256_sub_epi16(cb, b);
        _mm256_add_epi32(_mm256_madd_epi16(drg, drg), _mm256_madd_epi16(db, db))
    };
    let (crg, cb) = (_mm256_set1_epi32(prg[0]), _mm256_set1_epi32(pb[0]));
    let mut best0 = sse(crg, cb, rg0, b0);
    let mut best1 = sse(crg, cb, rg1, b1);
    let (mut idx0, mut idx1) = (zero, zero);
    for k in 1..16 {
        let (crg, cb) = (_mm256_set1_epi32(prg[k]), _mm256_set1_epi32(pb[k]));
        let kv = _mm256_set1_epi32(k as i32);
        let n0 = _mm256_min_epu32(best0, sse(crg, cb, rg0, b0));
        let n1 = _mm256_min_epu32(best1, sse(crg, cb, rg1, b1));
        idx0 = _mm256_blendv_epi8(kv, idx0, _mm256_cmpeq_epi32(n0, best0));
        idx1 = _mm256_blendv_epi8(kv, idx1, _mm256_cmpeq_epi32(n1, best1));
        best0 = n0;
        best1 = n1;
    }

    let low = _mm256_set1_epi64x(0xFFFF_FFFF);
    let wide = |v: __m256i| _mm256_add_epi64(_mm256_and_si256(v, low), _mm256_srli_epi64(v, 32));
    let s = _mm256_add_epi64(wide(best0), wide(best1));
    let s = _mm_add_epi64(_mm256_castsi256_si128(s), _mm256_extracti128_si256(s, 1));
    let s = _mm_add_epi64(s, _mm_unpackhi_epi64(s, s));
    (_mm256_packs_epi32(idx0, idx1), _mm_cvtsi128_si64(s))
}

/// [`fit_lanes`] over arrays in pixel and entry order.
///
/// # Safety
///
/// AVX2.
#[cfg(test)]
#[target_feature(enable = "avx2")]
pub(super) unsafe fn fit_avx2(halves: &Halves, pal: &Halves) -> ([u8; 16], i64) {
    let load = |v: &[i16; 16]| _mm256_loadu_si256(v.as_ptr() as *const __m256i);
    let entries = |v: &[i16; 16]| _mm256_permute4x64_epi64(load(v), 0xD8);
    let (idx, err) = fit_lanes(
        [load(&halves[0]), load(&halves[1]), load(&halves[2])],
        [entries(&pal[0]), entries(&pal[1]), entries(&pal[2])],
    );
    let mut out = [0u8; 16];
    _mm_storeu_si128(
        out.as_mut_ptr() as *mut __m128i,
        _mm_packus_epi16(
            _mm256_castsi256_si128(idx),
            _mm256_extracti128_si256(idx, 1),
        ),
    );
    (out, err)
}

/// Least-squares endpoints for pixels and their 16-bit index lanes, as eight
/// `u16` lanes `[e0 r, g, b, _, e1 r, g, b, _]`; `None` when every pixel has
/// the same weight.
///
/// # Exactness (against `ls_endpoints_scalar`)
///
/// The sums are the same integers, and every numerator stays below 2^43, so
/// the f64 arithmetic up to the division is exact. The scalar rounds `n / d`
/// half up; this truncates `(n + d / 2) / d`. They agree because both
/// quotients are multiples of `1 / (2 * d)` with `d` below 2^20, far coarser
/// than the division's rounding error, and the clamp bounds are integers.
///
/// # Safety
///
/// AVX2.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn solve_lanes(px: [__m256i; 3], idx: __m256i) -> Option<__m128i> {
    let w4 = _mm256_setr_epi8(
        0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64, //
        0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64,
    );
    let one = _mm256_set1_epi16(1);
    // The zero high byte of each lane looks up weight 0.
    let w = _mm256_shuffle_epi8(w4, idx);
    let total = |a: __m256i, b: __m256i, c: __m256i, d: __m256i| {
        let s = _mm256_hadd_epi32(_mm256_hadd_epi32(a, b), _mm256_hadd_epi32(c, d));
        _mm_add_epi32(_mm256_castsi256_si128(s), _mm256_extracti128_si256(s, 1))
    };
    // [sum w*r, w*g, w*b, w] and [sum r, g, b, w*w].
    let wx = total(
        _mm256_madd_epi16(w, px[0]),
        _mm256_madd_epi16(w, px[1]),
        _mm256_madd_epi16(w, px[2]),
        _mm256_madd_epi16(w, one),
    );
    let sx = total(
        _mm256_madd_epi16(px[0], one),
        _mm256_madd_epi16(px[1], one),
        _mm256_madd_epi16(px[2], one),
        _mm256_madd_epi16(w, w),
    );
    let (sw, sww) = (_mm_extract_epi32(wx, 3), _mm_extract_epi32(sx, 3));
    let det = 16 * sww - sw * sw;
    if det == 0 {
        return None;
    }
    let d = _mm256_set1_pd(det as f64);
    let half = _mm256_set1_pd(det as f64 * 0.5);
    let wx = _mm256_cvtepi32_pd(wx);
    let sx = _mm256_cvtepi32_pd(sx);
    let sw = _mm256_permute4x64_pd(wx, 0xFF);
    let sww = _mm256_permute4x64_pd(sx, 0xFF);
    let n0 = _mm256_sub_pd(_mm256_mul_pd(sww, sx), _mm256_mul_pd(sw, wx));
    let n0 = _mm256_add_pd(n0, half);
    let step = _mm256_sub_pd(
        _mm256_mul_pd(_mm256_set1_pd(16.0), wx),
        _mm256_mul_pd(sw, sx),
    );
    let n1 = _mm256_add_pd(n0, _mm256_mul_pd(_mm256_set1_pd(64.0), step));
    let (zero, max) = (_mm256_setzero_pd(), _mm256_set1_pd(65504.0));
    let round = |n: __m256d| {
        let q = _mm256_div_pd(n, d);
        _mm256_cvttpd_epi32(_mm256_min_pd(_mm256_max_pd(q, zero), max))
    };
    Some(_mm_packus_epi32(round(n0), round(n1)))
}

/// [`solve_lanes`] over arrays in pixel order.
///
/// # Safety
///
/// AVX2.
#[cfg(test)]
#[target_feature(enable = "avx2")]
unsafe fn solve_avx2(halves: &Halves, indices: &[u8; 16]) -> Option<([i32; 3], [i32; 3])> {
    let load = |v: &[i16; 16]| _mm256_loadu_si256(v.as_ptr() as *const __m256i);
    let idx = _mm256_cvtepu8_epi16(_mm_loadu_si128(indices.as_ptr() as *const __m128i));
    let t = solve_lanes([load(&halves[0]), load(&halves[1]), load(&halves[2])], idx)?;
    let mut e = [0i32; 8];
    _mm256_storeu_si256(e.as_mut_ptr() as *mut __m256i, _mm256_cvtepu16_epi32(t));
    Some(([e[0], e[1], e[2]], [e[4], e[5], e[6]]))
}

#[cfg(test)]
mod oracle {
    use super::super::bc6h;
    use super::*;

    fn avx2() -> bool {
        crate::encode::blocks::simd_avx2()
    }

    /// Every sign, exponent and upper-mantissa pattern with the low byte at its
    /// extremes and its rounding neighbours, so every rounding decision, NaN,
    /// infinity, subnormal and range boundary is covered.
    #[test]
    fn halves_match_scalar() {
        if !avx2() {
            return;
        }
        let check = |px: &[[f32; 4]; 16]| {
            let mut got: Halves = [[0; 16]; 3];
            // SAFETY: AVX2 checked above.
            let (hi, lo) = unsafe { halves_avx2(px, &mut got) };
            assert_eq!((got, hi, lo), bc6h::to_halves_scalar(px), "{px:?}");
        };
        for low in [0u32, 1, 0x80, 0xFF] {
            for base in (0..1u32 << 24).step_by(48) {
                let px = std::array::from_fn(|i| {
                    std::array::from_fn(|c| {
                        let n = (base + (i * 3 + c % 3) as u32) & 0x00FF_FFFF;
                        f32::from_bits(n << 8 | low)
                    })
                });
                check(&px);
            }
        }
        // Mixed magnitudes within one block.
        let mut state = 0x6bc6_ca1f_0000_0001u64;
        for _ in 0..50_000 {
            let px = std::array::from_fn(|_| {
                std::array::from_fn(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    let v = (state >> 24) as u32;
                    match state % 4 {
                        0 => f32::from_bits(v),
                        1 => 0.0,
                        2 => (v % 4096) as f32 * 2f32.powi(-25),
                        _ => (v % 70_000) as f32,
                    }
                })
            });
            check(&px);
        }
    }

    /// Every ordered pair of quantized endpoints, three pairs per call.
    #[test]
    fn palette_matches_scalar() {
        if !avx2() {
            return;
        }
        for n in (0..1i32 << 20).step_by(3) {
            let qw = [n, n + 1, n + 2].map(|v| v & 1023);
            let qx = [n, n + 1, n + 2].map(|v| (v >> 10) & 1023);
            let mut got: Halves = [[0; 16]; 3];
            // SAFETY: AVX2 checked above.
            unsafe { palette_avx2(&bc6h::unquantize_pair(qw, qx), &mut got) };
            assert_eq!(got, bc6h::palette_scalar(qw, qx), "{qw:?} {qx:?}");
        }
    }

    /// Both the kernel and its integer scalar twin against the f64 reference:
    /// degenerate and near-degenerate index sets, extreme and random pixels.
    #[test]
    fn solve_matches_scalar_and_reference() {
        let mut state = 0x6bc6_501e_0000_0003u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state >> 20
        };
        for case in 0..400_000u32 {
            let span = [1, 2, 3, 16][next() as usize % 4];
            let base = next() % (17 - span);
            let mut idx: [u8; 16] = std::array::from_fn(|_| (base + next() % span) as u8);
            if case % 5 == 0 {
                // One pixel apart from the rest: the smallest determinants.
                idx = [idx[0]; 16];
                idx[next() as usize % 16] = (next() % 16) as u8;
            }
            let top = [2, 40, 3000, 31744][next() as usize % 4];
            let floor = next() % (31745 - top);
            let halves: Halves = std::array::from_fn(|_| {
                std::array::from_fn(|_| match case % 3 {
                    0 => [0, 31743][next() as usize % 2],
                    _ => (floor + next() % top) as i16,
                })
            });
            let px = std::array::from_fn(|i| std::array::from_fn(|c| halves[c][i] as i32));
            let want = bc6h::reference::ls_endpoints(&px, &idx);
            assert_eq!(
                bc6h::ls_endpoints_scalar(&halves, &idx),
                want,
                "case {case}"
            );
            if avx2() {
                // SAFETY: AVX2 checked above.
                let got = unsafe { solve_avx2(&halves, &idx) };
                assert_eq!(got, want, "case {case} {halves:?} {idx:?}");
            }
        }
    }

    /// Every endpoint value in every field and every index at every pixel, over
    /// random surroundings.
    #[test]
    fn pack_matches_scalar() {
        if !avx2() {
            return;
        }
        let mut state = 0x6bc6_9ac4_0000_0005u64;
        for case in 0..200_000usize {
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 20) as u16
            };
            // The unused fourth lanes hold noise.
            let mut q: [u16; 8] = std::array::from_fn(|i| match i {
                3 | 7 => next(),
                _ => next() % 1024,
            });
            q[[0, 1, 2, 4, 5, 6][case % 6]] = (case / 6 % 1024) as u16;
            let mut idx: [u8; 16] = std::array::from_fn(|_| (next() % 16) as u8);
            idx[case % 16] = (case / 16 % 16) as u8;
            idx[0] &= 7;
            let lanes: [u16; 16] =
                std::array::from_fn(|i| idx[if i < 8 { 2 * i } else { 2 * i - 15 }] as u16);
            let e = q.map(i32::from);
            let (mut got, mut want) = ([0u8; 16], [0u8; 16]);
            bc6h::pack_block([e[0], e[1], e[2]], [e[4], e[5], e[6]], &idx, &mut want);
            // SAFETY: AVX2 checked above; each array holds one register.
            unsafe {
                pack_lanes(
                    _mm_loadu_si128(q.as_ptr() as *const __m128i),
                    _mm256_loadu_si256(lanes.as_ptr() as *const __m256i),
                    &mut got,
                );
            }
            assert_eq!(got, want, "{q:?} {idx:?}");
        }
    }

    /// Few distinct values, so exact ties between palette entries are common.
    #[test]
    fn fit_keeps_the_lowest_index_on_ties() {
        if !avx2() {
            return;
        }
        let mut state = 0x6bc6_71e5_0000_0007u64;
        for case in 0..60_000u32 {
            let mut value = || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                ((state >> 20) % 5) as i16 * [1, 100, 7935][case as usize % 3]
            };
            let halves: Halves = std::array::from_fn(|_| std::array::from_fn(|_| value()));
            let pal: Halves = std::array::from_fn(|_| std::array::from_fn(|_| value()));
            // SAFETY: AVX2 checked above.
            let got = unsafe { fit_avx2(&halves, &pal) };
            assert_eq!(got, bc6h::fit_scalar(&halves, &pal), "case {case}");
        }
    }

    /// Every `u16` target, in every lane.
    #[test]
    fn quantize_matches_scalar() {
        if !avx2() {
            return;
        }
        for t in 0..=u16::MAX {
            let v: [u16; 8] = std::array::from_fn(|i| t.wrapping_add(i as u16 * 7919));
            let mut got = [[0u16; 8]; 2];
            // SAFETY: AVX2 checked above; each array holds one register.
            unsafe {
                let (q, uq) = quantize_lanes(_mm_loadu_si128(v.as_ptr() as *const __m128i));
                _mm_storeu_si128(got[0].as_mut_ptr() as *mut __m128i, q);
                _mm_storeu_si128(got[1].as_mut_ptr() as *mut __m128i, uq);
            }
            let q = v.map(|t| bc6h::quantize10_for_half(t as i32));
            let want = [q.map(|q| q as u16), q.map(|q| bc6h::unquantize10(q) as u16)];
            assert_eq!(got, want, "{v:?}");
        }
    }
}
