//! AVX2 kernels for the BC6H encoder, each byte-identical to its scalar twin in
//! [`super::bc6h`] and reachable only behind the runtime AVX2 check.
//!
//! Pixel order inside a 16-lane register: the low half holds the even pixels
//! 0, 2, .. 14 and the high half the odd ones. That is what the row loads
//! produce without a cross-lane permute, and only the block's output cares.

#![allow(unsafe_code)]

use std::arch::x86_64::*;

use super::bc6h::Halves;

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
#[target_feature(enable = "avx2")]
pub(super) unsafe fn halves_avx2(px: &[[f32; 4]; 16], halves: &mut Halves) -> ([i32; 3], [i32; 3]) {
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
}
