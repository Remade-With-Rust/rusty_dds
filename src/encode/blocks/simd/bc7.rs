//! AVX2 kernels of the BC7 mode 4, 5 and 6 endpoint searches.
//!
//! Same contract as the parent module: runtime detection by the caller, and a
//! test at the end of this file that holds every kernel to its scalar twin.

use std::arch::x86_64::*;

use super::has_avx2;
use crate::encode::blocks::bc7::{pair_key, quantize_rgb, unquantize_rgb, ColorFit, ColorSeeds};

/// Pixel held by each 32-bit lane after `hadd(madd(a), madd(b))`, for pixels
/// 0..8 (first row) and 8..16 (second row).
const HADD_PX: [[usize; 8]; 2] = [[0, 1, 4, 5, 2, 3, 6, 7], [8, 9, 12, 13, 10, 11, 14, 15]];

/// Tie-break tags of the farthest-pair scan: `TAGS[r - 1][g][lane]` belongs to
/// the pair of that lane's pixel `i` and pixel `(i + r) % 16`. The tag falls as
/// `(low, high)` rises in scan order, so `max` keeps the pair seen first.
static PAIR_TAGS: [[[i32; 8]; 2]; 8] = {
    let mut t = [[[0i32; 8]; 2]; 8];
    let mut r = 1;
    while r <= 8 {
        let mut n = 0;
        while n < 16 {
            let i = HADD_PX[n / 8][n % 8];
            let j = (i + r) % 16;
            let (lo, hi) = if i < j { (i, j) } else { (j, i) };
            t[r - 1][n / 8][n % 8] = 255 - (lo * 16 + hi) as i32;
            n += 1;
        }
        r += 1;
    }
    t
};

/// The block's mean colour and, when `far` is set, its farthest pixel pair.
///
/// The 120 pairs are covered by comparing the block with itself rotated by 1 to
/// 8 pixels (the last rotation meets each of its pairs twice, so only half of
/// it is scored).
#[allow(clippy::type_complexity)]
pub(in crate::encode::blocks) fn seeds_extra_avx2(
    pixels: &[[u8; 4]; 16],
    far: bool,
) -> ([u8; 4], Option<([u8; 4], [u8; 4])>) {
    debug_assert!(has_avx2());
    // SAFETY: AVX2 guaranteed by dispatch (debug-asserted above); every load and
    // store below is unaligned and inside its fixed-size array.
    unsafe { seeds_extra_impl(pixels, far) }
}

#[target_feature(enable = "avx2")]
#[allow(clippy::type_complexity)]
unsafe fn seeds_extra_impl(
    pixels: &[[u8; 4]; 16],
    far: bool,
) -> ([u8; 4], Option<([u8; 4], [u8; 4])>) {
    let src = pixels.as_ptr() as *const u8;
    // Channels scaled by 16: a squared difference then carries a factor 256,
    // which leaves the low byte of every distance free for the tag. The largest
    // distance is 4 * (16 * 255)^2 < 2^27.
    let ld = |off: usize| {
        _mm256_slli_epi16::<4>(_mm256_cvtepu8_epi16(_mm_loadu_si128(
            src.add(off) as *const __m128i
        )))
    };
    let (q0, q1, q2, q3) = (ld(0), ld(16), ld(32), ld(48));

    // Sum of sixteen values scaled by 16 is at most 65_280, so u16 holds it, and
    // its high byte is the floor of the mean.
    let s = _mm256_add_epi16(_mm256_add_epi16(q0, q1), _mm256_add_epi16(q2, q3));
    let s = _mm_add_epi16(_mm256_castsi256_si128(s), _mm256_extracti128_si256::<1>(s));
    let s = _mm_srli_epi16::<8>(_mm_add_epi16(s, _mm_unpackhi_epi64(s, s)));
    let mean = (_mm_cvtsi128_si32(_mm_packus_epi16(s, s)) as u32).to_le_bytes();
    if !far {
        return (mean, None);
    }

    // The block followed by its own first half, so that a rotation is a load.
    let mut buf = [0i16; 96];
    let bp = buf.as_mut_ptr();
    _mm256_storeu_si256(bp as *mut __m256i, q0);
    _mm256_storeu_si256(bp.add(16) as *mut __m256i, q1);
    _mm256_storeu_si256(bp.add(32) as *mut __m256i, q2);
    _mm256_storeu_si256(bp.add(48) as *mut __m256i, q3);
    _mm256_storeu_si256(bp.add(64) as *mut __m256i, q0);
    _mm256_storeu_si256(bp.add(80) as *mut __m256i, q1);
    let bp = buf.as_ptr();

    let mut best = _mm256_setzero_si256();
    for r in 1..=8usize {
        // Eight tagged distances: pixels `8g..8g+8` against those `r` later.
        let eight = |a: __m256i, b: __m256i, g: usize| {
            let at = bp.add((g * 8 + r) * 4);
            let da = _mm256_sub_epi16(a, _mm256_loadu_si256(at as *const __m256i));
            let db = _mm256_sub_epi16(b, _mm256_loadu_si256(at.add(16) as *const __m256i));
            _mm256_or_si256(
                _mm256_hadd_epi32(_mm256_madd_epi16(da, da), _mm256_madd_epi16(db, db)),
                _mm256_loadu_si256(PAIR_TAGS[r - 1][g].as_ptr() as *const __m256i),
            )
        };
        best = _mm256_max_epi32(best, eight(q0, q1, 0));
        if r < 8 {
            best = _mm256_max_epi32(best, eight(q2, q3, 1));
        }
    }
    let m = _mm_max_epi32(
        _mm256_castsi256_si128(best),
        _mm256_extracti128_si256::<1>(best),
    );
    let m = _mm_max_epi32(m, _mm_shuffle_epi32::<0b01_00_11_10>(m));
    let m = _mm_max_epi32(m, _mm_shuffle_epi32::<0b10_11_00_01>(m));
    let pair = 255 - (_mm_cvtsi128_si32(m) & 255) as usize;
    (mean, Some((pixels[pair >> 4], pixels[pair & 15])))
}

/// Mode-6 weights as bytes, addressed by a 4-bit index.
const W6_BYTES: [i8; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

#[target_feature(enable = "avx2")]
unsafe fn ls_mode6_impl(pixels: &[[u8; 4]; 16], indices: &[u8; 16]) -> Option<(u32, u32)> {
    let w = _mm_shuffle_epi8(
        _mm_loadu_si128(W6_BYTES.as_ptr() as *const __m128i),
        _mm_loadu_si128(indices.as_ptr() as *const __m128i),
    );
    ls_solve_weights(pixels, w)
}

/// Least-squares endpoints of a mode-6 index assignment; `None` when the
/// normal equations are singular. Twin of `ls_endpoints_mode6_scalar`.
#[allow(clippy::type_complexity)]
pub(in crate::encode::blocks) fn ls_mode6_avx2(
    pixels: &[[u8; 4]; 16],
    indices: &[u8; 16],
) -> Option<([u8; 4], [u8; 4])> {
    debug_assert!(has_avx2());
    // SAFETY: AVX2 guaranteed by dispatch (debug-asserted above); both arrays
    // are fixed-size and read with unaligned loads.
    let (e0, e1) = unsafe { ls_mode6_impl(pixels, indices)? };
    Some((e0.to_le_bytes(), e1.to_le_bytes()))
}

/// `W2`, one weight per palette entry, repeated for its four channels.
static W2_REP: [i16; 16] = [0, 0, 0, 0, 21, 21, 21, 21, 43, 43, 43, 43, 64, 64, 64, 64];

/// The mode-4 (`SH` = 3) or mode-5 (`SH` = 1) colour search. Twin of
/// `color_search_scalar`: same candidates, same order, same strict `<`.
pub(in crate::encode::blocks) fn color_search_avx2<const SH: u32>(
    pixels: &[[u8; 4]; 16],
    seeds: &ColorSeeds,
) -> ColorFit {
    debug_assert!(has_avx2());
    // SAFETY: AVX2 guaranteed by dispatch (debug-asserted above); every load is
    // unaligned and inside its fixed-size array.
    unsafe { color_search_impl::<SH>(pixels, seeds) }
}

/// # The fit
///
/// `sum (p - q)^2` is expanded to `p^2 - 2pq + q^2`. The first term is the same
/// for all four entries, so the nearest entry minimises `4(q^2 - 2pq) + k`; the
/// entry number `k` in the low bits keeps the lowest index on a tie. The `p^2`
/// of the block is added once to the total. Alpha never contributes: the
/// palette's fourth channel is zero.
#[target_feature(enable = "avx2")]
unsafe fn color_search_impl<const SH: u32>(pixels: &[[u8; 4]; 16], seeds: &ColorSeeds) -> ColorFit {
    let src = pixels.as_ptr() as *const u8;
    let ld = |off: usize| _mm256_cvtepu8_epi16(_mm_loadu_si128(src.add(off) as *const __m128i));
    let (p0, p1, p2, p3) = (ld(0), ld(16), ld(32), ld(48));
    let rgb = _mm256_set1_epi64x(0x0000_FFFF_FFFF_FFFF);
    let sq = |p: __m256i| {
        let m = _mm256_and_si256(p, rgb);
        _mm256_madd_epi16(m, m)
    };
    let psq = _mm256_add_epi32(
        _mm256_add_epi32(sq(p0), sq(p1)),
        _mm256_add_epi32(sq(p2), sq(p3)),
    );
    let w = _mm256_loadu_si256(W2_REP.as_ptr() as *const __m256i);

    let mut best = ColorFit {
        q0: 0,
        q1: 0,
        table: 0,
        err: i32::MAX,
    };
    // No key reaches `u64::MAX`: endpoint words stay below 2^24.
    let mut tried = [u64::MAX; 3];
    let mut step = 0usize;
    loop {
        let (e0, e1) = match step {
            0 => seeds.extrema,
            1 => seeds.cminmax,
            2 => match seeds.pca(pixels) {
                Some(s) => s,
                None => {
                    step = 3;
                    continue;
                }
            },
            _ => {
                // The refit reads the table, and ties make a flipped table a
                // different problem: settle the anchor first, as the scalar does.
                best = best.anchored();
                match ls_color_impl(pixels, best.table) {
                    Some((a, b)) => {
                        let ([a0, a1, a2, _], [b0, b1, b2, _]) = (a.to_le_bytes(), b.to_le_bytes());
                        ([a0, a1, a2], [b0, b1, b2])
                    }
                    None => break,
                }
            }
        };
        let (q0, q1) = (quantize_rgb::<SH>(e0), quantize_rgb::<SH>(e1));
        let key = pair_key(q0, q1);
        if key != tried[0] && key != tried[1] && key != tried[2] {
            if step < 3 {
                tried[step] = key;
            }

            // Palette, `(64 * c0 + 32 + w * (c1 - c0)) >> 6`: the sum is a
            // convex combination plus 32, so i16 holds it and it is never
            // negative.
            let c0 = _mm_cvtepu8_epi16(_mm_cvtsi32_si128(unquantize_rgb::<SH>(q0) as i32));
            let c1 = _mm_cvtepu8_epi16(_mm_cvtsi32_si128(unquantize_rgb::<SH>(q1) as i32));
            let base =
                _mm256_broadcastq_epi64(_mm_add_epi16(_mm_slli_epi16::<6>(c0), _mm_set1_epi16(32)));
            let delta = _mm256_broadcastq_epi64(_mm_sub_epi16(c1, c0));
            let q = _mm256_srli_epi16::<6>(_mm256_add_epi16(base, _mm256_mullo_epi16(delta, w)));
            // `4 * q^2 + k`, twice in quadword `k`; `8 * q` of entry `k` is
            // quadword `k` of its own register.
            let qq = _mm256_madd_epi16(q, q);
            let qq = _mm256_add_epi32(
                _mm256_slli_epi32::<2>(_mm256_hadd_epi32(qq, qq)),
                _mm256_setr_epi32(0, 1, 0, 1, 2, 3, 2, 3),
            );
            let qq = _mm256_unpacklo_epi32(qq, qq);
            let q8 = _mm256_slli_epi16::<3>(q);

            // Lanes come out of `hadd` in the order 0 1 4 5 2 3 6 7.
            macro_rules! entry {
                ($imm:literal) => {{
                    let pv = _mm256_permute4x64_epi64::<$imm>(q8);
                    let cv = _mm256_permute4x64_epi64::<$imm>(qq);
                    (
                        _mm256_sub_epi32(
                            cv,
                            _mm256_hadd_epi32(_mm256_madd_epi16(p0, pv), _mm256_madd_epi16(p1, pv)),
                        ),
                        _mm256_sub_epi32(
                            cv,
                            _mm256_hadd_epi32(_mm256_madd_epi16(p2, pv), _mm256_madd_epi16(p3, pv)),
                        ),
                    )
                }};
            }
            let (a0, b0) = entry!(0b00_00_00_00);
            let (a1, b1) = entry!(0b01_01_01_01);
            let (a2, b2) = entry!(0b10_10_10_10);
            let (a3, b3) = entry!(0b11_11_11_11);
            let lo = _mm256_min_epi32(_mm256_min_epi32(a0, a1), _mm256_min_epi32(a2, a3));
            let hi = _mm256_min_epi32(_mm256_min_epi32(b0, b1), _mm256_min_epi32(b2, b3));

            // The arithmetic shift drops the tag, for negative values too.
            let s = _mm256_add_epi32(
                _mm256_add_epi32(_mm256_srai_epi32::<2>(lo), _mm256_srai_epi32::<2>(hi)),
                psq,
            );
            let s = _mm_add_epi32(_mm256_castsi256_si128(s), _mm256_extracti128_si256::<1>(s));
            let s = _mm_hadd_epi32(s, s);
            let err = _mm_cvtsi128_si32(_mm_hadd_epi32(s, s));

            if err < best.err {
                // Sixteen indices to two bits each: adjacent pixels pair up in
                // `madd`, then each pair shifts to its own four bits.
                let three = _mm256_set1_epi32(3);
                let ix =
                    _mm256_packs_epi32(_mm256_and_si256(lo, three), _mm256_and_si256(hi, three));
                let n = _mm256_sllv_epi32(
                    _mm256_madd_epi16(ix, _mm256_set1_epi32(0x0004_0001)),
                    _mm256_setr_epi32(0, 8, 16, 24, 4, 12, 20, 28),
                );
                let n = _mm_or_si128(_mm256_castsi256_si128(n), _mm256_extracti128_si256::<1>(n));
                let n = _mm_or_si128(n, _mm_unpackhi_epi64(n, n));
                let n = _mm_or_si128(n, _mm_shuffle_epi32::<0b01_01_01_01>(n));
                best = ColorFit {
                    q0,
                    q1,
                    table: _mm_cvtsi128_si32(n) as u32,
                    err,
                };
            }
        }
        // A zero error cannot be improved on.
        if best.err == 0 || step == 3 {
            break;
        }
        step += 1;
    }
    best.anchored()
}

/// Least-squares endpoints of a mode-4/5 colour index table (two bits per
/// pixel); `None` when the normal equations are singular. Twin of
/// `ls_endpoints_mode5_scalar`.
#[target_feature(enable = "avx2")]
unsafe fn ls_color_impl(pixels: &[[u8; 4]; 16], table: u32) -> Option<(u32, u32)> {
    #[cfg(test)]
    crate::encode::blocks::bc7::probe_counters::LS_MODE5
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // Spread the table to one nibble (two indices) per byte, then look up the
    // `W2` weight of each half of the nibble.
    let t = _mm_cvtsi32_si128(table as i32);
    let n = _mm_and_si128(
        _mm_unpacklo_epi8(t, _mm_srli_epi32::<4>(t)),
        _mm_set1_epi8(15),
    );
    let low = _mm_setr_epi8(0, 21, 43, 64, 0, 21, 43, 64, 0, 21, 43, 64, 0, 21, 43, 64);
    let high = _mm_setr_epi8(0, 0, 0, 0, 21, 21, 21, 21, 43, 43, 43, 43, 64, 64, 64, 64);
    let w = _mm_unpacklo_epi8(_mm_shuffle_epi8(low, n), _mm_shuffle_epi8(high, n));
    ls_solve_weights(pixels, w)
}

/// Solve for the two endpoints, given each pixel's weight `w` in 64ths.
///
/// # Why integer sums give the scalar's bits
///
/// The scalar accumulates in f32, but its weights are `k / 64`, so its sums are
/// multiples of 1/4096 up to 16 and multiples of 1/64 up to 4080. Both fit 24
/// bits: no addition there ever rounds, in any order. The integers below are
/// those sums times 4096 (`a*`) and 64 (`b*`). A power-of-two factor passes
/// through multiply, subtract and divide without changing a mantissa, so once
/// `det` is rescaled the quotients are the scalar's, bit for bit.
///
/// The rounding is `round_clamp_u8`: after the clamp, `x - trunc(x)` is exact
/// in f32, so comparing it with a half decides exactly as `floor(x + 0.5)` does
/// in f64.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn ls_solve_weights(pixels: &[[u8; 4]; 16], w: __m128i) -> Option<(u32, u32)> {
    let src = pixels.as_ptr() as *const u8;
    let ones = _mm256_set1_epi16(1);

    // sum w and sum w^2.
    let sad = _mm_sad_epu8(w, _mm_setzero_si128());
    let ww = _mm_madd_epi16(_mm_maddubs_epi16(w, w), _mm256_castsi256_si128(ones));
    let h = _mm_hadd_epi32(sad, ww);
    let h = _mm_hadd_epi32(h, h);
    let (sw, a11) = (_mm_cvtsi128_si32(h), _mm_extract_epi32::<1>(h));
    let a01 = 64 * sw - a11;
    let a00 = 65_536 - 128 * sw + a11;
    let (a00, a01, a11) = (a00 as f32, a01 as f32, a11 as f32);
    let det = a00 * a11 - a01 * a01;
    // The scalar's `1e-4`, times 4096^2.
    if det.abs() < 1e-4 * 16_777_216.0 {
        return None;
    }

    // Four pixels per 128-bit lane, as [RRRR GGGG BBBB AAAA].
    let planar = _mm256_broadcastsi128_si256(_mm_setr_epi8(
        0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15,
    ));
    let ld = |off: usize| {
        _mm256_shuffle_epi8(_mm256_loadu_si256(src.add(off) as *const __m256i), planar)
    };
    let (x0, x1) = (ld(0), ld(32));
    // Each lane's four weights, repeated for its four channels.
    let wy = _mm256_castsi128_si256(w);
    let w0 = _mm256_permutevar8x32_epi32(wy, _mm256_setr_epi32(0, 0, 0, 0, 1, 1, 1, 1));
    let w1 = _mm256_permutevar8x32_epi32(wy, _mm256_setr_epi32(2, 2, 2, 2, 3, 3, 3, 3));
    // `maddubs` peaks at 2 * 255 * 64 = 32_640 and cannot saturate.
    let s1 = _mm256_add_epi32(
        _mm256_madd_epi16(_mm256_maddubs_epi16(x0, w0), ones),
        _mm256_madd_epi16(_mm256_maddubs_epi16(x1, w1), ones),
    );
    let s1 = _mm_add_epi32(
        _mm256_castsi256_si128(s1),
        _mm256_extracti128_si256::<1>(s1),
    );
    let ones8 = _mm256_set1_epi8(1);
    let sx = _mm256_madd_epi16(
        _mm256_add_epi16(
            _mm256_maddubs_epi16(x0, ones8),
            _mm256_maddubs_epi16(x1, ones8),
        ),
        ones,
    );
    let sx = _mm_add_epi32(
        _mm256_castsi256_si128(sx),
        _mm256_extracti128_si256::<1>(sx),
    );
    // sum (64 - w) * x
    let s0 = _mm_sub_epi32(_mm_slli_epi32::<6>(sx), s1);

    // Endpoint 0 in the low lane, endpoint 1 in the high one.
    let b = _mm256_cvtepi32_ps(_mm256_inserti128_si256::<1>(_mm256_castsi128_si256(s0), s1));
    let b_swapped = _mm256_permute2f128_ps::<1>(b, b);
    let diag = _mm256_insertf128_ps::<1>(_mm256_set1_ps(a11), _mm_set1_ps(a00));
    let num = _mm256_sub_ps(
        _mm256_mul_ps(diag, b),
        _mm256_mul_ps(_mm256_set1_ps(a01), b_swapped),
    );
    let x = _mm256_div_ps(num, _mm256_set1_ps(det * (1.0 / 64.0)));

    let c = _mm256_min_ps(_mm256_max_ps(x, _mm256_setzero_ps()), _mm256_set1_ps(255.0));
    let t = _mm256_cvttps_epi32(c);
    let up =
        _mm256_cmp_ps::<_CMP_GE_OQ>(_mm256_sub_ps(c, _mm256_cvtepi32_ps(t)), _mm256_set1_ps(0.5));
    let t = _mm256_sub_epi32(t, _mm256_castps_si256(up));
    let p = _mm_packus_epi32(_mm256_castsi256_si128(t), _mm256_extracti128_si256::<1>(t));
    let e = _mm_cvtsi128_si64(_mm_packus_epi16(p, p)) as u64;
    Some((e as u32, (e >> 32) as u32))
}

#[cfg(test)]
mod tests {
    use super::super::super::bc7 as scalar;
    use super::*;

    /// xorshift64*, as the other oracles use.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        fn below(&mut self, n: u64) -> u64 {
            (self.next() >> 32) % n
        }
    }

    /// Blocks that reach every branch: flat, two-colour, tie-heavy, narrow,
    /// gradient, channel extremes and noise.
    fn block(r: &mut Rng, case: u32) -> [[u8; 4]; 16] {
        let mut px = [[0u8; 4]; 16];
        let base: [i32; 4] = core::array::from_fn(|_| r.below(256) as i32);
        let step: [i32; 4] = core::array::from_fn(|_| r.below(41) as i32 - 20);
        let two: [i32; 4] = core::array::from_fn(|_| r.below(256) as i32);
        let span = [1, 2, 3, 6, 20, 90][r.below(6) as usize];
        for (i, p) in px.iter_mut().enumerate() {
            let pick = r.below(2) == 0;
            for c in 0..4 {
                let v = match case % 8 {
                    0 => base[c],
                    1 => [base[c], two[c]][pick as usize],
                    2 => 255 * r.below(2) as i32,
                    3 | 4 => base[c] + r.below(span) as i32,
                    5 => base[c] + step[c] * i as i32 / 2 + r.below(4) as i32,
                    6 => [0, 1, 2, 127, 128, 253, 254, 255][r.below(8) as usize],
                    _ => r.below(256) as i32,
                };
                p[c] = v.clamp(0, 255) as u8;
            }
        }
        px
    }

    const CASES: u32 = if cfg!(miri) { 16 } else { 100_000 };

    /// Sixteen indices below `n`: constant, two-valued, ramp or random, so that
    /// singular and barely solvable systems both occur.
    fn index_set(r: &mut Rng, n: u64) -> [u8; 16] {
        let kind = r.below(5);
        let (a, b) = (r.below(n) as u8, r.below(n) as u8);
        let odd = r.below(16) as usize;
        core::array::from_fn(|i| match kind {
            0 => a,
            1 => [a, b][i & 1],
            2 => [a, b][usize::from(i == odd)],
            3 => (i as u64 * n / 16) as u8,
            _ => r.below(n) as u8,
        })
    }

    #[test]
    fn color_search_matches_scalar() {
        if !has_avx2() {
            return;
        }
        let mut r = Rng(0xC010_45EA_2C40_0001);
        for case in 0..CASES {
            let mut px = block(&mut r, case);
            if case % 3 == 0 {
                // Grey and single-channel blocks: seeds collapse or swap.
                let c = r.below(3) as usize;
                for p in px.iter_mut() {
                    *p = [p[c], if c == 0 { p[c] } else { 9 }, p[c], p[3]];
                }
            }
            // Separate seed sets, so that each arm builds its own.
            let (a, b) = (ColorSeeds::new(&px), ColorSeeds::new(&px));
            assert_eq!(
                color_search_avx2::<3>(&px, &a),
                scalar::color_search_scalar::<3>(&px, &b),
                "mode 4 case {case} {px:?}"
            );
            assert_eq!(
                color_search_avx2::<1>(&px, &a),
                scalar::color_search_scalar::<1>(&px, &b),
                "mode 5 case {case} {px:?}"
            );
        }
    }

    #[test]
    fn ls_color_matches_scalar() {
        if !has_avx2() {
            return;
        }
        let mut r = Rng(0x7E57_AB1E_0246_8ACE);
        for case in 0..CASES {
            let px = block(&mut r, case);
            let idx = index_set(&mut r, 4);
            let table = (0..16).fold(0u32, |t, i| t | (idx[i] as u32) << (2 * i));
            // SAFETY: AVX2 checked above.
            let got = unsafe { ls_color_impl(&px, table) }.map(|(a, b)| {
                let ([a0, a1, a2, _], [b0, b1, b2, _]) = (a.to_le_bytes(), b.to_le_bytes());
                ([a0, a1, a2], [b0, b1, b2])
            });
            assert_eq!(
                got,
                scalar::ls_endpoints_mode5_scalar(&px, table),
                "case {case} {px:?} {table:08x}"
            );
        }
    }

    #[test]
    fn ls_mode6_matches_scalar() {
        if !has_avx2() {
            return;
        }
        let mut r = Rng(0x0DD5_EED5_1357_2468);
        for case in 0..CASES {
            let px = block(&mut r, case);
            let idx = index_set(&mut r, 16);
            assert_eq!(
                ls_mode6_avx2(&px, &idx),
                scalar::ls_endpoints_mode6_scalar(&px, &idx),
                "case {case} {px:?} {idx:?}"
            );
        }
    }

    #[test]
    fn seeds_extra_matches_scalar() {
        if !has_avx2() {
            return;
        }
        let mut r = Rng(0x5EED_0042_1234_9876);
        for case in 0..CASES {
            let px = block(&mut r, case);
            for far in [false, true] {
                assert_eq!(
                    seeds_extra_avx2(&px, far),
                    scalar::seeds_extra_scalar(&px, far),
                    "case {case} far {far} {px:?}"
                );
            }
        }
    }
}
