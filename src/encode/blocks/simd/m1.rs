//! AVX2 kernels for BC7 mode 1, with the scalar code in `blocks/m1.rs` as the
//! oracle. All integer arithmetic here is exact, so results are identical.
#![cfg(target_arch = "x86_64")]

use super::super::m1::{member_table, Members};
use super::has_avx2;
use std::arch::x86_64::*;

/// `0xFF` in every byte of a member pixel of subset 1, pixels 0..8 and 8..16.
const SUBSET1: [[i64; 2]; 8] = {
    const M: [Members; 8] = member_table();
    let mut out = [[0i64; 2]; 8];
    let mut k = 0;
    while k < 8 {
        let mut j = 0;
        while j < M[k].n[1] {
            let i = M[k].idx[1][j];
            out[k][i / 8] |= 0xFF << (8 * (i % 8));
            j += 1;
        }
        k += 1;
    }
    // `shape_bounds_avx2_impl` leans on these: two all-zero halves, two full
    // ones, and the member counts it divides by.
    assert!(out[2][0] == 0 && out[2][1] == -1 && out[6][0] == 0 && out[7][1] == -1);
    assert!(M[0].n[1] == 12 && M[7].n[1] == 12 && M[6].n[1] == 4);
    assert!(M[1].n[1] == 8 && M[2].n[1] == 8 && M[3].n[1] == 8);
    assert!(M[4].n[1] == 8 && M[5].n[1] == 8);
    out
};

/// Twin of `shape_bounds_scalar`: all eight shapes scored from one transpose.
pub(in super::super) fn shape_bounds_avx2(pixels: &[[u8; 4]; 16], limit: i32) -> ([i32; 8], u32) {
    debug_assert!(has_avx2());
    // SAFETY: AVX2 guaranteed by dispatch (debug-asserted above).
    unsafe { shape_bounds_avx2_impl(pixels, limit) }
}

#[target_feature(enable = "avx2")]
unsafe fn shape_bounds_avx2_impl(pixels: &[[u8; 4]; 16], limit: i32) -> ([i32; 8], u32) {
    let src = pixels.as_ptr() as *const __m256i;
    let zero = _mm256_setzero_si256();
    // Each half block becomes four quadwords, [R; 8] [G; 8] [B; 8] [A; 8].
    let sh = _mm256_broadcastsi128_si256(_mm_setr_epi8(
        0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15,
    ));
    let perm = _mm256_setr_epi32(0, 4, 1, 5, 2, 6, 3, 7);
    let l = _mm256_permutevar8x32_epi32(_mm256_shuffle_epi8(_mm256_loadu_si256(src), sh), perm);
    let h = _mm256_permutevar8x32_epi32(
        _mm256_shuffle_epi8(_mm256_loadu_si256(src.add(1)), sh),
        perm,
    );

    // Subset 1's channel sums, one quadword per channel. `SUBSET1`'s empty and
    // full halves need no masked sum of their own.
    let sad =
        |v: __m256i, m: i64| _mm256_sad_epu8(_mm256_and_si256(v, _mm256_set1_epi64x(m)), zero);
    let both = |m: [i64; 2]| _mm256_add_epi32(sad(l, m[0]), sad(h, m[1]));
    let h_all = _mm256_sad_epu8(h, zero);
    let tot = _mm256_add_epi32(_mm256_sad_epu8(l, zero), h_all);
    let s0 = both(SUBSET1[0]);
    let s1 = both(SUBSET1[1]);
    let s2 = h_all;
    let s3 = both(SUBSET1[3]);
    let s4 = both(SUBSET1[4]);
    let s5 = both(SUBSET1[5]);
    let s6 = sad(h, SUBSET1[6][1]);
    let s7 = _mm256_add_epi32(sad(l, SUBSET1[7][0]), h_all);

    // Two shapes share a vector from here, one per dword of each channel.
    // Sums are at most 4080, so `madd` with a zero upper word squares them.
    let pair = |a: __m256i, b: __m256i| _mm256_or_si256(a, _mm256_slli_epi64::<32>(b));
    let tot = pair(tot, tot);
    let squares = |a1: __m256i| {
        let a0 = _mm256_sub_epi32(tot, a1);
        (_mm256_madd_epi16(a0, a0), _mm256_madd_epi16(a1, a1))
    };
    // Truncating division by a count of at most 12. The dividend is under 2^24
    // and the quotient under 2^20, where f32 steps by at most 1/16: rounding
    // cannot carry a fraction of at most 11/12 up to the next integer.
    let div =
        |v: __m256i, by: __m256| _mm256_cvttps_epi32(_mm256_div_ps(_mm256_cvtepi32_ps(v), by));
    // Counts 8/8 in both shapes.
    let even = |a1: __m256i| {
        let (q0, q1) = squares(a1);
        _mm256_add_epi32(_mm256_srli_epi32::<3>(q0), _mm256_srli_epi32::<3>(q1))
    };
    let t12 = even(pair(s1, s2));
    let t34 = even(pair(s3, s4));
    // Counts 8/8 and 12/4.
    let (q0, q1) = squares(pair(s5, s6));
    let t56 = _mm256_add_epi32(
        div(
            q0,
            _mm256_setr_ps(8.0, 12.0, 8.0, 12.0, 8.0, 12.0, 8.0, 12.0),
        ),
        _mm256_srlv_epi32(q1, _mm256_setr_epi32(3, 2, 3, 2, 3, 2, 3, 2)),
    );
    // Counts 4/12 in both shapes.
    let (q0, q1) = squares(pair(s7, s0));
    let t70 = _mm256_add_epi32(_mm256_srli_epi32::<2>(q0), div(q1, _mm256_set1_ps(12.0)));

    // R + G + B of four shapes; the alpha quarter is dropped here.
    let fold = |a: __m256i, b: __m256i| {
        let rb = _mm256_unpacklo_epi64(a, b);
        let ga = _mm256_unpackhi_epi64(a, b);
        _mm_add_epi32(
            _mm_add_epi32(
                _mm256_castsi256_si128(rb),
                _mm256_extracti128_si256::<1>(rb),
            ),
            _mm256_castsi256_si128(ga),
        )
    };
    let term = _mm256_inserti128_si256::<1>(_mm256_castsi128_si256(fold(t12, t34)), fold(t56, t70));
    let term = _mm256_permutevar8x32_epi32(term, _mm256_setr_epi32(7, 0, 1, 2, 3, 4, 5, 6));

    // Sum of squares over R, G and B.
    let sqr = |v: __m128i| {
        let w = _mm256_cvtepu8_epi16(v);
        _mm256_madd_epi16(w, w)
    };
    let blue = _mm_unpacklo_epi64(
        _mm256_extracti128_si256::<1>(l),
        _mm256_extracti128_si256::<1>(h),
    );
    let sq = _mm256_add_epi32(
        _mm256_add_epi32(
            sqr(_mm256_castsi256_si128(l)),
            sqr(_mm256_castsi256_si128(h)),
        ),
        sqr(blue),
    );
    let sq = _mm256_hadd_epi32(sq, sq);
    let sq = _mm256_hadd_epi32(sq, sq);
    let sq = _mm256_add_epi32(sq, _mm256_permute2x128_si256::<1>(sq, sq));

    let bounds = _mm256_sub_epi32(sq, term);
    let open = _mm256_cmpgt_epi32(_mm256_set1_epi32(limit), _mm256_add_epi32(bounds, bounds));
    let mut out = [0i32; 8];
    _mm256_storeu_si256(out.as_mut_ptr() as *mut __m256i, bounds);
    (out, _mm256_movemask_ps(_mm256_castsi256_ps(open)) as u32)
}

#[cfg(test)]
mod tests {
    use super::super::super::m1::*;
    use super::*;

    fn rng(seed: u64) -> impl FnMut() -> u64 {
        let mut state = seed;
        move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        }
    }

    /// Flat, two-tone, smooth, two-gradient, extreme-valued and noise blocks.
    /// Alpha is random: nothing here may depend on it.
    fn block(case: u32, next: &mut impl FnMut() -> u64) -> [[u8; 4]; 16] {
        let (a, b, c) = (
            next().to_le_bytes(),
            next().to_le_bytes(),
            next().to_le_bytes(),
        );
        let amp = [1, 3, 8, 40][(next() >> 20) as usize % 4];
        let part = &MEMBERS[(next() >> 20) as usize % 8];
        let mut px = [[0u8; 4]; 16];
        for (i, p) in px.iter_mut().enumerate() {
            let r = next().to_le_bytes();
            let s = part.idx[1][..part.n[1]].contains(&i);
            for ch in 0..3 {
                let noise = (r[ch] % amp) as i32;
                let t = (i % 4 + i / 4) as i32;
                let ramp = |x: u8, y: u8| x as i32 + (y as i32 - x as i32) * t / 6;
                let v = match case % 9 {
                    0 => a[ch] as i32,
                    1 if s => a[ch] as i32,
                    1 => b[ch] as i32,
                    2 => a[ch] as i32 + noise,
                    3 => ramp(a[ch], b[ch]) + noise,
                    4 | 5 if s => ramp(a[ch], b[ch]) + noise,
                    4 | 5 => ramp(c[ch], a[ch + 3]) + noise,
                    6 => [0, 255, 1, 254, 127, 128][r[ch] as usize % 6],
                    7 => {
                        if r[4] & 1 == 0 {
                            0
                        } else {
                            255
                        }
                    }
                    _ => r[ch] as i32,
                };
                p[ch] = v.clamp(0, 255) as u8;
            }
            p[3] = r[5];
        }
        px
    }

    #[test]
    fn shape_bounds_match_scalar() {
        if !has_avx2() {
            return;
        }
        let mut next = rng(0x8c3f_19d2_77e0_4ab5);
        let mut check = |px: &[[u8; 4]; 16], limit: i64| {
            let slow = shape_bounds_scalar(px, limit);
            let fast = shape_bounds_avx2(px, limit.clamp(0, i32::MAX as i64) as i32);
            assert_eq!(fast, slow, "{px:?} limit {limit}");
            slow.0
        };
        check(&[[0; 4]; 16], 0);
        check(&[[255; 4]; 16], 1024);
        for case in 0..200_000u32 {
            let px = block(case, &mut next);
            let limit = [5, 64, 1024, 300_000, i64::MAX][case as usize % 5];
            let b = check(&px, limit);
            // Straddle the strict gate of one shape.
            let b = b[case as usize % 8] as i64 * 2;
            check(&px, b);
            check(&px, b + 1);
        }
    }
}
