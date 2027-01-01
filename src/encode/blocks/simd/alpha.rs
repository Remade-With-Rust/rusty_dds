//! AVX2 kernels for the BC4 / BC5 / BC3-alpha endpoint search in
//! [`super::super::alpha`].

use std::arch::x86_64::*;

/// One palette mode: entry `k` is `(w[k][0] * a0 + w[k][1] * a1 + r[k]) >> 14`.
#[repr(C)]
struct PalRow {
    w: [[i16; 2]; 8],
    r: [i32; 8],
}

const HALF: i32 = 1 << 13;

/// Rows for a six-interpolant pair (`a0 > a1`) and a four-interpolant pair,
/// whose last two entries are the constants `LO` and `HI`.
///
/// The palettes in `alpha.rs` round `k/7` or `k/5` of the way from one endpoint
/// to the other. An odd divisor leaves no exact half, so any weights this close
/// round alike; the tests compare every endpoint pair.
const fn pal_rows(lo: i32, hi: i32) -> [PalRow; 2] {
    [
        PalRow {
            w: [
                [16384, 0],
                [0, 16384],
                [14043, 2341],
                [11703, 4681],
                [9362, 7022],
                [7022, 9362],
                [4681, 11703],
                [2341, 14043],
            ],
            r: [HALF; 8],
        },
        PalRow {
            w: [
                [16384, 0],
                [0, 16384],
                [13107, 3277],
                [9830, 6554],
                [6554, 9830],
                [3277, 13107],
                [0, 0],
                [0, 0],
            ],
            r: [
                HALF,
                HALF,
                HALF,
                HALF,
                HALF,
                HALF,
                lo * 16384 + HALF,
                hi * 16384 + HALF,
            ],
        },
    ]
}
static PAL_U: [PalRow; 2] = pal_rows(0, 255);
static PAL_S: [PalRow; 2] = pal_rows(-127, 127);

/// Try endpoint pairs in order, leaving in `best` / `best_err` what accepting
/// each strict improvement would. Vector twin of a loop over `consider_alpha_u`
/// (or, with `SIGNED`, `consider_alpha_s`) for pairs with `a0 != a1`.
///
/// # Why it is exact
///
/// - A candidate's error depends only on each sample's minimum distance, never
///   on which entry attained it, so scoring is a `min` over the eight entries.
///   Only the winner needs indices, and they use the scalar's strict `<`.
/// - Every squared distance is non-negative, so testing the total rejects what
///   the scalar's running test rejects.
/// - Two candidates share a register but are compared one after the other, in
///   order. An odd list scores its last pair twice, and a repeat cannot be
///   strictly better.
pub(in crate::encode::blocks) fn alpha_search_avx2<const SIGNED: bool>(
    samples: &[u8; 16],
    cands: &[[i16; 2]],
    best: &mut [u8; 8],
    best_err: &mut i32,
) {
    debug_assert!(super::has_avx2());
    // SAFETY: AVX2 guaranteed by dispatch (debug-asserted above); every load is
    // unaligned and inside its fixed-size array or the slice.
    unsafe { alpha_search_avx2_impl::<SIGNED>(samples, cands, best, best_err) }
}

#[target_feature(enable = "avx2")]
unsafe fn alpha_search_avx2_impl<const SIGNED: bool>(
    samples: &[u8; 16],
    cands: &[[i16; 2]],
    best: &mut [u8; 8],
    best_err: &mut i32,
) {
    let s = _mm256_broadcastsi128_si256(_mm_loadu_si128(samples.as_ptr() as *const __m128i));
    let palette = |i: usize| pair_palette::<SIGNED>(cands.as_ptr().add(i));
    let dist = |p: __m256i| _mm256_or_si256(_mm256_subs_epu8(p, s), _mm256_subs_epu8(s, p));

    let n = cands.len();
    let mut err = *best_err;
    let mut win = usize::MAX;
    let mut i = 0usize;
    while i < n {
        let j = if i + 1 < n { i + 1 } else { i };
        // First candidate in the low half, second in the high half, as i16.
        let mut p = _mm256_packs_epi32(palette(i), palette(j));
        if SIGNED {
            // SNORM_TO_UNORM in closed form: `v + 127 + (v >= 0)`.
            p = _mm256_sub_epi16(
                _mm256_add_epi16(p, _mm256_set1_epi16(127)),
                _mm256_cmpgt_epi16(p, _mm256_set1_epi16(-1)),
            );
        }
        let p = _mm256_permute4x64_epi64::<0b11_01_10_00>(p);
        macro_rules! entry {
            ($k:literal) => {
                dist(_mm256_shuffle_epi8(p, _mm256_set1_epi8(2 * $k)))
            };
        }
        let mut m = _mm256_min_epu8(entry!(0), entry!(1));
        m = _mm256_min_epu8(m, entry!(2));
        m = _mm256_min_epu8(m, entry!(3));
        m = _mm256_min_epu8(m, entry!(4));
        m = _mm256_min_epu8(m, entry!(5));
        m = _mm256_min_epu8(m, entry!(6));
        m = _mm256_min_epu8(m, entry!(7));
        let z = _mm256_setzero_si256();
        let (lo, hi) = (_mm256_unpacklo_epi8(m, z), _mm256_unpackhi_epi8(m, z));
        let t = _mm256_add_epi32(_mm256_madd_epi16(lo, lo), _mm256_madd_epi16(hi, hi));
        let t = _mm256_hadd_epi32(t, t);
        let t = _mm256_hadd_epi32(t, t);
        let e = _mm_cvtsi128_si32(_mm256_castsi256_si128(t));
        if e < err {
            err = e;
            win = i;
        }
        let e = _mm_cvtsi128_si32(_mm256_extracti128_si256::<1>(t));
        if e < err {
            err = e;
            win = j;
        }
        i += 2;
    }
    if win == usize::MAX {
        return;
    }

    let c = *cands.get_unchecked(win);
    *best = pack_pair::<SIGNED>(s, palette(win), c).0;
    *best_err = err;
}

/// The eight entries of a pair in i32 lanes, in the endpoints' own domain.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn pair_palette<const SIGNED: bool>(pair: *const [i16; 2]) -> __m256i {
    let rows = if SIGNED { &PAL_S } else { &PAL_U };
    let row = &rows[((*pair)[0] <= (*pair)[1]) as usize];
    let ends = _mm256_set1_epi32((pair as *const i32).read_unaligned());
    _mm256_srai_epi32::<14>(_mm256_add_epi32(
        _mm256_madd_epi16(ends, _mm256_loadu_si256(row.w.as_ptr() as *const __m256i)),
        _mm256_loadu_si256(row.r.as_ptr() as *const __m256i),
    ))
}

/// The packed block of one pair, and each sample's distance. `s` holds the
/// samples in both halves and `p` comes from [`pair_palette`].
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn pack_pair<const SIGNED: bool>(
    s: __m256i,
    mut p: __m256i,
    ends: [i16; 2],
) -> ([u8; 8], __m128i) {
    if SIGNED {
        p = _mm256_sub_epi32(
            _mm256_add_epi32(p, _mm256_set1_epi32(127)),
            _mm256_cmpgt_epi32(p, _mm256_set1_epi32(-1)),
        );
    }
    let dist = |p: __m256i| _mm256_or_si256(_mm256_subs_epu8(p, s), _mm256_subs_epu8(s, p));
    // Entries 0..4 in the low half, 4..8 in the high one.
    let tag = |k: i8| _mm256_set_m128i(_mm_set1_epi8(k + 4), _mm_set1_epi8(k));
    let mut m = dist(_mm256_shuffle_epi8(p, _mm256_setzero_si256()));
    let mut idx = tag(0);
    macro_rules! entry {
        ($k:literal) => {
            let d = dist(_mm256_shuffle_epi8(p, _mm256_set1_epi8(4 * $k)));
            let nm = _mm256_min_epu8(m, d);
            // Unchanged minimum: the earlier entry keeps the tie.
            idx = _mm256_blendv_epi8(tag($k), idx, _mm256_cmpeq_epi8(nm, m));
            m = nm;
        };
    }
    entry!(1);
    entry!(2);
    entry!(3);
    let m0 = _mm256_castsi256_si128(m);
    let dist = _mm_min_epu8(m0, _mm256_extracti128_si256::<1>(m));
    let idx = _mm_blendv_epi8(
        _mm256_extracti128_si256::<1>(idx),
        _mm256_castsi256_si128(idx),
        _mm_cmpeq_epi8(dist, m0),
    );
    // 3-bit indices to 6, 12 and 24 bits, then two 3-byte groups above the
    // endpoint bytes. No step reaches its lane's limit.
    let g = _mm_maddubs_epi16(
        idx,
        _mm_setr_epi8(1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8),
    );
    let g = _mm_madd_epi16(g, _mm_setr_epi16(1, 64, 1, 64, 1, 64, 1, 64));
    let g = _mm_madd_epi16(
        _mm_packus_epi32(g, g),
        _mm_setr_epi16(1, 4096, 1, 4096, 1, 4096, 1, 4096),
    );
    let g = _mm_shuffle_epi8(
        g,
        _mm_setr_epi8(-1, -1, 0, 1, 2, 4, 5, 6, -1, -1, -1, -1, -1, -1, -1, -1),
    );
    let v = _mm_cvtsi128_si64(g) as u64 | ends[0] as u8 as u64 | (ends[1] as u8 as u64) << 8;
    (v.to_le_bytes(), dist)
}

/// Fit one pair: the block and its error. Vector twin of `pack_alpha_indices`
/// (or, with `SIGNED`, `pack_alpha_indices_s`) on the pair's own palette.
pub(in crate::encode::blocks) fn alpha_pair_avx2<const SIGNED: bool>(
    samples: &[u8; 16],
    ends: [i16; 2],
) -> ([u8; 8], i32) {
    debug_assert!(super::has_avx2());
    // SAFETY: AVX2 guaranteed by dispatch (debug-asserted above); every load is
    // unaligned and inside its fixed-size array.
    unsafe { alpha_pair_avx2_impl::<SIGNED>(samples, ends) }
}

#[target_feature(enable = "avx2")]
unsafe fn alpha_pair_avx2_impl<const SIGNED: bool>(
    samples: &[u8; 16],
    ends: [i16; 2],
) -> ([u8; 8], i32) {
    let s = _mm256_broadcastsi128_si256(_mm_loadu_si128(samples.as_ptr() as *const __m128i));
    let (block, d) = pack_pair::<SIGNED>(s, pair_palette::<SIGNED>(&ends), ends);
    let d = _mm256_cvtepu8_epi16(d);
    let t = _mm256_madd_epi16(d, d);
    let t = _mm_add_epi32(_mm256_castsi256_si128(t), _mm256_extracti128_si256::<1>(t));
    let t = _mm_add_epi32(t, _mm_shuffle_epi32::<0x4E>(t));
    let t = _mm_add_epi32(t, _mm_shuffle_epi32::<0xB1>(t));
    (block, _mm_cvtsi128_si32(t))
}

/// Least-squares endpoints for the indices of a six-interpolant block: the
/// 48-bit index word `bits` and the samples in, rounded and clamped endpoints
/// out. Vector twin of `ls_alpha_endpoints_u_scalar` (or, with `SIGNED`,
/// `ls_alpha_endpoints_s_scalar`, whose samples are the snorm values).
///
/// # Bit-identity
///
/// The weights, their squares and the products `x * w` are the scalar's f32
/// operations, formed eight at a time. The three sums that round stay
/// sequential: one lane each, added in sample order. The sum of the samples is
/// an integer below 2^24 and so exact in any order, as is the count, 16.
pub(in crate::encode::blocks) fn alpha_ls_avx2<const SIGNED: bool>(
    samples: &[u8; 16],
    bits: u64,
) -> Option<(i32, i32)> {
    debug_assert!(super::has_avx2());
    // SAFETY: AVX2 guaranteed by dispatch (debug-asserted above); the samples
    // are read with one unaligned load of their sixteen bytes.
    unsafe { alpha_ls_avx2_impl::<SIGNED>(samples, bits) }
}

#[target_feature(enable = "avx2")]
unsafe fn alpha_ls_avx2_impl<const SIGNED: bool>(
    samples: &[u8; 16],
    bits: u64,
) -> Option<(i32, i32)> {
    let px = _mm_loadu_si128(samples.as_ptr() as *const __m128i);
    let weights = _mm256_setr_ps(
        0.0,
        1.0,
        1.0 / 7.0,
        2.0 / 7.0,
        3.0 / 7.0,
        4.0 / 7.0,
        5.0 / 7.0,
        6.0 / 7.0,
    );
    let shifts = _mm256_setr_epi32(0, 3, 6, 9, 12, 15, 18, 21);
    let mut acc = _mm_setzero_ps(); // [sw, sw2, sxw, unused]
    macro_rules! half {
        ($bits:expr, $px:expr) => {
            // `permutevar8x32` reads the low three bits of each lane only.
            let idx = _mm256_srlv_epi32(_mm256_set1_epi32($bits as u32 as i32), shifts);
            let w = _mm256_permutevar8x32_ps(weights, idx);
            let ww = _mm256_mul_ps(w, w);
            let mut x = _mm256_cvtepu8_epi32($px);
            if SIGNED {
                // `unorm_u8_to_snorm_i32` in closed form: `u - 127 - (u > 127)`.
                let c = _mm256_set1_epi32(127);
                x = _mm256_add_epi32(_mm256_sub_epi32(x, c), _mm256_cmpgt_epi32(x, c));
            }
            let xw = _mm256_mul_ps(_mm256_cvtepi32_ps(x), w);
            // [w, w^2, xw, _] of samples 0..4 in the low halves, 4..8 above.
            let (a, b) = (_mm256_unpacklo_ps(w, ww), _mm256_unpackhi_ps(w, ww));
            let r0 = _mm256_shuffle_ps::<0b00_00_01_00>(a, xw);
            let r1 = _mm256_shuffle_ps::<0b01_01_11_10>(a, xw);
            let r2 = _mm256_shuffle_ps::<0b10_10_01_00>(b, xw);
            let r3 = _mm256_shuffle_ps::<0b11_11_11_10>(b, xw);
            acc = _mm_add_ps(acc, _mm256_castps256_ps128(r0));
            acc = _mm_add_ps(acc, _mm256_castps256_ps128(r1));
            acc = _mm_add_ps(acc, _mm256_castps256_ps128(r2));
            acc = _mm_add_ps(acc, _mm256_castps256_ps128(r3));
            acc = _mm_add_ps(acc, _mm256_extractf128_ps::<1>(r0));
            acc = _mm_add_ps(acc, _mm256_extractf128_ps::<1>(r1));
            acc = _mm_add_ps(acc, _mm256_extractf128_ps::<1>(r2));
            acc = _mm_add_ps(acc, _mm256_extractf128_ps::<1>(r3));
        };
    }
    half!(bits, px);
    half!(bits >> 24, _mm_srli_si128::<8>(px));

    let zero = _mm_setzero_si128();
    // Signed: `u - (u > 127)` here, and the common 127 off the total.
    let (v, bias) = if SIGNED {
        (_mm_add_epi8(px, _mm_cmpgt_epi8(zero, px)), 16 * 127)
    } else {
        (px, 0)
    };
    let sad = _mm_sad_epu8(v, zero);
    let sum = _mm_cvtsi128_si32(sad) + _mm_extract_epi16::<4>(sad) - bias;
    let sx = sum as f32;
    let sw = _mm_cvtss_f32(acc);
    let sw2 = _mm_cvtss_f32(_mm_movehdup_ps(acc));
    let sxw = _mm_cvtss_f32(_mm_movehl_ps(acc, acc));
    let det = 16.0 * sw2 - sw * sw;
    if det.abs() < 1e-3 {
        return None;
    }
    let e0 = (sx * sw2 - sxw * sw) / det;
    let e1 = (16.0 * sxw - sw * sx) / det;
    Some(if SIGNED {
        (
            super::super::round_clamp_snorm(e0),
            super::super::round_clamp_snorm(e1),
        )
    } else {
        (
            super::super::round_clamp_u8(e0) as i32,
            super::super::round_clamp_u8(e1) as i32,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::*;

    fn rng(seed: u64) -> impl FnMut() -> u64 {
        let mut s = seed;
        move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        }
    }

    fn samples(next: &mut impl FnMut() -> u64, kind: u32) -> [u8; 16] {
        let (a, span) = (next() as u8, next() as u8);
        std::array::from_fn(|i| {
            let r = next();
            match kind % 5 {
                0 => r as u8,
                1 => a.wrapping_add(r as u8 % (span % 40 + 1)),
                2 => (a as i32 + (span as i32 - 128) * i as i32 / 15).clamp(0, 255) as u8,
                3 => [0, 255, a, 127, 128][r as usize % 5],
                _ => a.saturating_add(r as u8 % 9),
            }
        })
    }

    /// One pair by the scalar palettes and the scalar scan.
    fn scalar<const SIGNED: bool>(px: &[u8; 16], c: [i16; 2]) -> ([u8; 8], i32) {
        let (a, b) = (c[0] as i32, c[1] as i32);
        let pal = match (SIGNED, a > b) {
            (true, true) => alpha_palette6_s(a, b).map(snorm_i32_to_unorm_u8),
            (true, false) => alpha_palette4_s(a, b).map(snorm_i32_to_unorm_u8),
            (false, true) => alpha_palette6_u(a as u8, b as u8),
            (false, false) => alpha_palette4_u(a as u8, b as u8),
        };
        let (idx, err) = alpha_select_scalar(&pal, px);
        let mut v = a as u8 as u64 | (b as u8 as u64) << 8;
        for (i, &k) in idx.iter().enumerate() {
            v |= (k as u64) << (16 + 3 * i);
        }
        (v.to_le_bytes(), err)
    }

    fn check<const SIGNED: bool>(px: &[u8; 16], cands: &[[i16; 2]], limit: i32) {
        let (mut want, mut want_err) = ([0xA5; 8], limit);
        for &c in cands {
            let (b, e) = scalar::<SIGNED>(px, c);
            if e < want_err {
                (want, want_err) = (b, e);
            }
        }
        let (mut got, mut got_err) = ([0xA5; 8], limit);
        super::alpha_search_avx2::<SIGNED>(px, cands, &mut got, &mut got_err);
        assert_eq!(
            (got, got_err),
            (want, want_err),
            "{SIGNED} {px:?} {cands:?} {limit}"
        );
        if let [c] = *cands {
            let got = super::alpha_pair_avx2::<SIGNED>(px, c);
            assert_eq!(got, scalar::<SIGNED>(px, c), "{SIGNED} {px:?} {c:?}");
        }
    }

    /// Every endpoint pair of both domains, against samples on and beside its
    /// own palette entries.
    #[test]
    fn alpha_search_matches_scalar_on_every_pair() {
        if !simd::has_avx2() {
            return;
        }
        for a in 0..=255i16 {
            for b in 0..=255i16 {
                if a == b {
                    continue;
                }
                let on = |p: [u8; 8]| {
                    std::array::from_fn(|i| p[i % 8].wrapping_add((i / 8 * (1 + i % 3)) as u8))
                };
                let (x, y) = (a as u8, b as u8);
                let pal = if a > b {
                    alpha_palette6_u(x, y)
                } else {
                    alpha_palette4_u(x, y)
                };
                check::<false>(&on(pal), &[[a, b]], i32::MAX);
                let (x, y) = (a - 127, b - 127);
                if x > 127 || y > 127 {
                    continue;
                }
                let pal = if x > y {
                    alpha_palette6_s(x as i32, y as i32)
                } else {
                    alpha_palette4_s(x as i32, y as i32)
                };
                check::<true>(&on(pal.map(snorm_i32_to_unorm_u8)), &[[x, y]], i32::MAX);
            }
        }
    }

    #[test]
    fn alpha_search_matches_scalar_on_lists() {
        if !simd::has_avx2() {
            return;
        }
        let mut next = rng(0xa1fa_5ea7_c45e_ed03);
        for case in 0..40_000u32 {
            let px = samples(&mut next, case);
            let n = next() as usize % 25;
            let wide = case % 2 == 0;
            let base = (px[0] as i16, px[1] as i16);
            let list: Vec<[i16; 2]> = (0..n)
                .map(|_| {
                    let r = next();
                    let c = if wide {
                        [r as u8 as i16, (r >> 8) as u8 as i16]
                    } else {
                        [base.0 + (r % 7) as i16 - 3, base.1 + (r >> 8) as i16 % 4]
                    };
                    [c[0].clamp(0, 255), c[1].clamp(0, 255)]
                })
                .filter(|c| c[0] != c[1])
                .collect();
            let limit = match case % 3 {
                0 => i32::MAX,
                1 => (next() % 4_000) as i32,
                _ => (next() % 200) as i32,
            };
            check::<false>(&px, &list, limit);
            let list: Vec<[i16; 2]> = list
                .iter()
                .map(|c| [(c[0] - 127).min(127), (c[1] - 127).min(127)])
                .filter(|c| c[0] != c[1])
                .collect();
            check::<true>(&px, &list, limit);
        }
    }

    #[test]
    fn alpha_ls_matches_scalar() {
        if !simd::has_avx2() {
            return;
        }
        let mut next = rng(0x1ea5_750a_11ed_0005);
        let mut none = 0;
        for case in 0..150_000u32 {
            let px = samples(&mut next, case);
            let r = next();
            // One index everywhere, one exception, a fit's own indices, noise.
            let flat = (r & 7) * 0o1111_1111_1111_1111;
            let bits = match case % 4 {
                0 => flat,
                1 => flat ^ 1 << ((r >> 8) % 48),
                2 => {
                    let (lo, hi) = sample_minmax(&px);
                    let b = scalar::<false>(&px, [hi as i16, lo as i16]).0;
                    u64::from_le_bytes(b) >> 16
                }
                _ => r >> 16,
            };
            let got = super::alpha_ls_avx2::<false>(&px, bits);
            none += got.is_none() as u32;
            let want = ls_alpha_endpoints_u_scalar(&px, bits);
            assert_eq!(got, want, "{px:?} {bits:#x}");
            let got = super::alpha_ls_avx2::<true>(&px, bits);
            let want = ls_alpha_endpoints_s_scalar(&px, bits);
            assert_eq!(got, want, "signed {px:?} {bits:#x}");
        }
        assert!(none > 1_000);
    }
}
