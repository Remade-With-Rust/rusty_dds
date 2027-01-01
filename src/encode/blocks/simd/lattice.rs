//! AVX2 kernels for the BC1 endpoint search in [`super::super::bc1`].

use crate::encode::tuning::BC1_LATTICE_ROUNDS;
use std::arch::x86_64::*;

/// 565 steps by candidate: entries 0..3 lower a field of the larger word,
/// entries 3..6 raise a field of the smaller one.
static STEP: [u16; 8] = [1 << 11, 1 << 5, 1, 1 << 11, 1 << 5, 1, 0, 0];

/// The whole BC1 lattice climb: every round's six candidates, then one index
/// fit for the final pair. Vector twin of `lattice_refine_bc1_scalar`.
///
/// `c0 > c1`, and `best_err` must be the nearest-entry error of that pair.
/// Returns the block and its error, or `None` when no candidate won.
///
/// # Why it is exact
///
/// - The endpoints are frozen for a round, so the scalar's chain of strict `<`
///   ends on the FIRST minimum of the six. The key `8 * err + candidate` finds
///   it with plain minima.
/// - A candidate moves one channel of one endpoint. The other endpoint's
///   distances stand, and the remaining three entries change by
///   `(p - q')^2 - (p - q)^2 = 2p(q - q') - (q^2 - q'^2)` in that channel.
/// - The palette is a set as far as the error goes: swapping the endpoints only
///   swaps entries, so word order matters to the indices alone, and those come
///   from the ordinary fit of the final, ordered pair.
/// - A move out of the field's range is clamped back onto the incumbent, and a
///   move onto the other endpoint leaves a subset of the incumbent's palette.
///   Neither can be strictly better, which is what skipping them means.
#[inline]
pub(in crate::encode::blocks) fn bc1_lattice_avx2(
    pixels: &[[u8; 4]; 16],
    c0: u16,
    c1: u16,
    psq: i32,
    best_err: i32,
    rounds: u32,
) -> Option<([u8; 8], i32)> {
    debug_assert!(super::has_avx2());
    debug_assert!(c0 > c1);
    // SAFETY: AVX2 guaranteed by dispatch (debug-asserted above); the pixel
    // array is fixed-size and read with unaligned loads.
    unsafe {
        if rounds == BC1_LATTICE_ROUNDS {
            bc1_lattice_avx2_impl::<BC1_LATTICE_ROUNDS>(pixels, c0, c1, psq, best_err, rounds)
        } else {
            bc1_lattice_avx2_impl::<0>(pixels, c0, c1, psq, best_err, rounds)
        }
    }
}

/// `FIXED` is the round count when it is known, 0 to take `rounds` instead. A
/// known count unrolls the climb; a plain argument leaves that to whether the
/// compiler sees the caller and this function together.
#[target_feature(enable = "avx2")]
unsafe fn bc1_lattice_avx2_impl<const FIXED: u32>(
    pixels: &[[u8; 4]; 16],
    mut c0: u16,
    mut c1: u16,
    psq: i32,
    mut best_err: i32,
    rounds: u32,
) -> Option<([u8; 8], i32)> {
    let rounds = if FIXED == 0 { rounds } else { FIXED };
    let base = pixels.as_ptr() as *const u8;
    let bytes = _mm256_set1_epi32(0x00FF_00FF);
    let minus = _mm256_set1_epi32(0xFFFF_0000u32 as i32);
    // Eight pixels as i16 pairs per 32-bit lane: [r, b], then [channel, -1] for
    // red, green and blue.
    let split = |off: usize| {
        let p = _mm256_loadu_si256(base.add(off) as *const __m256i);
        let rb = _mm256_and_si256(p, bytes);
        (
            rb,
            _mm256_blend_epi16::<0xAA>(rb, minus),
            _mm256_blend_epi16::<0xAA>(_mm256_srli_epi16::<8>(p), minus),
            _mm256_or_si256(_mm256_srli_epi32::<16>(rb), minus),
        )
    };
    let (rb_lo, r_lo, g_lo, b_lo) = split(0);
    let (rb_hi, r_hi, g_hi, b_hi) = split(32);

    let zero = _mm_setzero_si128();
    let third = _mm_set1_epi16(21846);
    let psq4 = _mm_set1_epi32(psq);
    let mut moved = false;

    for _ in 0..rounds {
        // Fields as [r0 g0 b0 0 r1 g1 b1 0]: left-align each, then shift down.
        let words = _mm_cvtsi32_si128((c0 as u32 | (c1 as u32) << 16) as i32);
        let words = _mm_shuffle_epi8(
            words,
            _mm_setr_epi8(0, 1, 0, 1, 0, 1, -1, -1, 2, 3, 2, 3, 2, 3, -1, -1),
        );
        let fields = _mm_mulhi_epu16(
            _mm_mullo_epi16(words, _mm_setr_epi16(1, 32, 2048, 0, 1, 32, 2048, 0)),
            _mm_setr_epi16(32, 64, 32, 0, 32, 64, 32, 0),
        );
        let stepped = _mm_add_epi16(fields, _mm_setr_epi16(-1, -1, -1, 0, 1, 1, 1, 0));
        let stepped = _mm_max_epi16(
            _mm_min_epi16(stepped, _mm_setr_epi16(31, 63, 31, 0, 31, 63, 31, 0)),
            zero,
        );
        // `v << 3 | v >> 2` is `132 * v >> 4` over five bits, and
        // `v << 2 | v >> 4` is `65 * v >> 4` over six.
        let expand = |v: __m128i| {
            _mm_srli_epi16::<4>(_mm_mullo_epi16(
                v,
                _mm_setr_epi16(132, 65, 132, 0, 132, 65, 132, 0),
            ))
        };
        // Low half: seen from endpoint 0. High half: seen from endpoint 1.
        // `near` is (2 * own + other) / 3, so its halves are entries 2 and 3.
        let own = expand(fields);
        let own_m = expand(stepped);
        let other = _mm_shuffle_epi32::<0x4E>(own);
        let own2 = _mm_add_epi16(own, own);
        let near = _mm_mulhi_epu16(_mm_add_epi16(own2, other), third);
        let far = _mm_shuffle_epi32::<0x4E>(near);
        let near_m = _mm_mulhi_epu16(_mm_add_epi16(_mm_add_epi16(own_m, own_m), other), third);
        let far_m = _mm_mulhi_epu16(_mm_add_epi16(_mm_add_epi16(other, other), own_m), third);

        // Distances of the four current entries, short of the pixel squares:
        // `sum q^2 - 2 * dot`.
        let pair = _mm_setr_epi8(0, 1, 4, 5, 2, 3, 6, 7, 8, 9, 12, 13, 10, 11, 14, 15);
        let q_ends = _mm256_broadcastsi128_si256(_mm_shuffle_epi8(own2, pair));
        let q_mids = _mm256_broadcastsi128_si256(_mm_shuffle_epi8(_mm_add_epi16(near, near), pair));
        let q_sq = _mm256_broadcastsi128_si256(_mm_hadd_epi32(
            _mm_madd_epi16(own, own),
            _mm_madd_epi16(near, near),
        ));
        macro_rules! dist {
            ($q:expr, $rb:literal, $g:literal, $sq:literal) => {{
                let qrb = _mm256_shuffle_epi32::<$rb>($q);
                let qg = _mm256_shuffle_epi32::<$g>($q);
                let sq = _mm256_shuffle_epi32::<$sq>(q_sq);
                // The green pair's second coefficient is zero, so the -1 that
                // rides with the pixel contributes nothing.
                (
                    _mm256_sub_epi32(
                        _mm256_sub_epi32(sq, _mm256_madd_epi16(rb_lo, qrb)),
                        _mm256_madd_epi16(g_lo, qg),
                    ),
                    _mm256_sub_epi32(
                        _mm256_sub_epi32(sq, _mm256_madd_epi16(rb_hi, qrb)),
                        _mm256_madd_epi16(g_hi, qg),
                    ),
                )
            }};
        }
        let d0 = dist!(q_ends, 0x00, 0x55, 0x00);
        let d1 = dist!(q_ends, 0xAA, 0xFF, 0x55);
        let d2 = dist!(q_mids, 0x00, 0x55, 0xAA);
        let d3 = dist!(q_mids, 0xAA, 0xFF, 0xFF);

        // Per channel [2(q - q'), q^2 - q'^2], split by the side that moves.
        let coef = |q: __m128i, m: __m128i| {
            let d = _mm_sub_epi16(q, m);
            let lin = _mm_add_epi16(d, d);
            let sq = _mm_mullo_epi16(d, _mm_add_epi16(q, m));
            (
                _mm256_broadcastsi128_si256(_mm_unpacklo_epi16(lin, sq)),
                _mm256_broadcastsi128_si256(_mm_unpackhi_epi16(lin, sq)),
            )
        };
        let (own_0, own_1) = coef(own, own_m);
        let (near_0, near_1) = coef(near, near_m);
        let (far_0, far_1) = coef(far, far_m);

        macro_rules! cand {
            ($ch:literal, $lo:expr, $hi:expr, $keep:expr,
             $a:expr, $ka:expr, $b:expr, $kb:expr, $c:expr, $kc:expr) => {{
                let ka = _mm256_shuffle_epi32::<$ch>($ka);
                let kb = _mm256_shuffle_epi32::<$ch>($kb);
                let kc = _mm256_shuffle_epi32::<$ch>($kc);
                let lo = _mm256_min_epi32(
                    _mm256_min_epi32($keep.0, _mm256_add_epi32($a.0, _mm256_madd_epi16(ka, $lo))),
                    _mm256_min_epi32(
                        _mm256_add_epi32($b.0, _mm256_madd_epi16(kb, $lo)),
                        _mm256_add_epi32($c.0, _mm256_madd_epi16(kc, $lo)),
                    ),
                );
                let hi = _mm256_min_epi32(
                    _mm256_min_epi32($keep.1, _mm256_add_epi32($a.1, _mm256_madd_epi16(ka, $hi))),
                    _mm256_min_epi32(
                        _mm256_add_epi32($b.1, _mm256_madd_epi16(kb, $hi)),
                        _mm256_add_epi32($c.1, _mm256_madd_epi16(kc, $hi)),
                    ),
                );
                _mm256_add_epi32(lo, hi)
            }};
        }
        let s0 = cand!(0x00, r_lo, r_hi, d1, d0, own_0, d2, near_0, d3, far_0);
        let s1 = cand!(0x55, g_lo, g_hi, d1, d0, own_0, d2, near_0, d3, far_0);
        let s2 = cand!(0xAA, b_lo, b_hi, d1, d0, own_0, d2, near_0, d3, far_0);
        let s3 = cand!(0x00, r_lo, r_hi, d0, d1, own_1, d3, near_1, d2, far_1);
        let s4 = cand!(0x55, g_lo, g_hi, d0, d1, own_1, d3, near_1, d2, far_1);
        let s5 = cand!(0xAA, b_lo, b_hi, d0, d1, own_1, d3, near_1, d2, far_1);

        let fold =
            |v: __m256i| _mm_add_epi32(_mm256_castsi256_si128(v), _mm256_extracti128_si256::<1>(v));
        let a = fold(_mm256_hadd_epi32(
            _mm256_hadd_epi32(s0, s1),
            _mm256_hadd_epi32(s2, s3),
        ));
        let t = _mm256_hadd_epi32(s4, s5);
        let b = fold(_mm256_hadd_epi32(t, t));
        // An error is at most 16 * 3 * 255^2, so eight times it fits i32.
        let key = |v: __m128i, tag: __m128i| {
            _mm_or_si128(_mm_slli_epi32::<3>(_mm_add_epi32(v, psq4)), tag)
        };
        let k = _mm_min_epi32(
            key(a, _mm_setr_epi32(0, 1, 2, 3)),
            key(b, _mm_setr_epi32(4, 5, 4, 5)),
        );
        let k = _mm_min_epi32(k, _mm_shuffle_epi32::<0x4E>(k));
        let k = _mm_cvtsi128_si32(_mm_min_epi32(k, _mm_shuffle_epi32::<0xB1>(k)));
        let err = k >> 3;
        if err >= best_err {
            break;
        }
        best_err = err;
        moved = true;
        let c = (k & 7) as usize;
        // The field had room, so the step neither borrows nor carries.
        let (x, y) = if c < 3 {
            (c0.wrapping_sub(STEP[c]), c1)
        } else {
            (c0, c1.wrapping_add(STEP[c]))
        };
        c0 = x.max(y);
        c1 = x.min(y);
        if err == 0 {
            break;
        }
    }
    if !moved {
        return None;
    }
    let (table, err) = super::bc1_fit_565_avx2_impl(pixels, c0, c1, psq, i32::MAX)?;
    debug_assert_eq!(err, best_err);
    let v = (c0 as u64) | ((c1 as u64) << 16) | ((table as u64) << 32);
    Some((v.to_le_bytes(), err))
}

/// One row per 2-bit index: `1 - w` four times, `w` four times, then the three
/// products the normal equations sum. The same f32 operations the scalar runs
/// per pixel, evaluated at compile time. Padded so one offset serves both loads.
macro_rules! ls_row {
    ($u:expr, $w:expr) => {{
        const U: f32 = $u;
        const W: f32 = $w;
        [
            U,
            U,
            U,
            U,
            W,
            W,
            W,
            W,
            U * U,
            U * W,
            W * W,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ]
    }};
}
const THIRD: f32 = 1.0 / 3.0;
const THIRDS: f32 = 2.0 / 3.0;
static LS: [[f32; 16]; 4] = [
    ls_row!(1.0, 0.0),
    ls_row!(0.0, 1.0),
    ls_row!(1.0 - THIRD, THIRD),
    ls_row!(1.0 - THIRDS, THIRDS),
];

/// Least-squares endpoints for a fixed BC1 index table, rounded and quantised
/// to 565. Vector twin of `ls_endpoints_bc1_scalar`.
///
/// # Bit-identity
///
/// Every sum is a lane that adds the scalar's products in pixel order, with the
/// multiply and the add kept separate. The weights and their products come from
/// [`LS`]. `u8 -> f32` is exact, the solve is the scalar's expression per lane,
/// and the rounding is the one [`super::round_lanes`] documents. The pixel's
/// alpha rides along in an unused lane and is masked out before packing.
pub(in crate::encode::blocks) fn bc1_ls_565_avx2(
    pixels: &[[u8; 4]; 16],
    table: u32,
) -> Option<(u16, u16)> {
    debug_assert!(super::has_avx2());
    // SAFETY: AVX2 guaranteed by dispatch (debug-asserted above); the pixel
    // array is fixed-size and read with unaligned loads.
    unsafe { bc1_ls_565_avx2_impl(pixels, table) }
}

#[target_feature(enable = "avx2")]
unsafe fn bc1_ls_565_avx2_impl(pixels: &[[u8; 4]; 16], table: u32) -> Option<(u16, u16)> {
    let base = pixels.as_ptr() as *const u8;
    let rows = LS.as_ptr() as *const u8;
    // Each 2-bit index sits at bits 6..8 of its shifted word: the byte offset
    // of a 64-byte row, at most 192.
    let bits = (table as u64) << 6;
    let mut b = _mm256_setzero_ps(); // [b0.rgba, b1.rgba]
    let mut a = _mm_setzero_ps(); // [a00, a01, a11, 0]
    for row in 0..4usize {
        let p = _mm256_broadcastsi128_si256(_mm_loadu_si128(base.add(row * 16) as *const __m128i));
        macro_rules! px {
            ($k:literal) => {{
                const B: i32 = 4 * $k;
                const Z: i32 = -256; // three zeroed bytes above the one kept
                let open = _mm256_setr_epi32(
                    Z | B,
                    Z | (B + 1),
                    Z | (B + 2),
                    Z | (B + 3),
                    Z | B,
                    Z | (B + 1),
                    Z | (B + 2),
                    Z | (B + 3),
                );
                let x = _mm256_cvtepi32_ps(_mm256_shuffle_epi8(p, open));
                let r = rows.add(((bits >> (8 * row + 2 * $k)) & 0xC0) as usize);
                b = _mm256_add_ps(b, _mm256_mul_ps(x, _mm256_loadu_ps(r as *const f32)));
                a = _mm_add_ps(a, _mm_loadu_ps(r.add(32) as *const f32));
            }};
        }
        px!(0);
        px!(1);
        px!(2);
        px!(3);
    }
    let a00 = _mm_shuffle_ps::<0x00>(a, a);
    let a01 = _mm_shuffle_ps::<0x55>(a, a);
    let a11 = _mm_shuffle_ps::<0xAA>(a, a);
    let det = _mm_sub_ps(_mm_mul_ps(a00, a11), _mm_mul_ps(a01, a01));
    if _mm_cvtss_f32(det).abs() < 1e-4 {
        return None;
    }
    // Low half: (a11 * b0 - a01 * b1) / det. High: (a00 * b1 - a01 * b0) / det.
    let e = _mm256_div_ps(
        _mm256_sub_ps(
            _mm256_mul_ps(_mm256_set_m128(a00, a11), b),
            _mm256_mul_ps(
                _mm256_set_m128(a01, a01),
                _mm256_permute2f128_ps::<0x01>(b, b),
            ),
        ),
        _mm256_set_m128(det, det),
    );
    let w = _mm_packs_epi32(
        super::round_lanes(_mm256_castps256_ps128(e)),
        super::round_lanes(_mm256_extractf128_ps::<1>(e)),
    );
    // `to_565` scaled by eight, so that all three fields shift the same way.
    let w = _mm_and_si128(w, _mm_setr_epi16(0xF8, 0xFC, 0xF8, 0, 0xF8, 0xFC, 0xF8, 0));
    let w = _mm_madd_epi16(w, _mm_setr_epi16(2048, 64, 1, 0, 2048, 64, 1, 0));
    let w = _mm_cvtsi128_si64(_mm_srli_epi32::<3>(_mm_hadd_epi32(w, w)));
    Some((w as u16, (w >> 32) as u16))
}

#[cfg(test)]
mod tests {
    use super::super::super::*;

    /// Deterministic xorshift, as the other kernel oracles use.
    fn rng(seed: u64) -> impl FnMut() -> u64 {
        let mut s = seed;
        move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        }
    }

    /// Noise, gradients, two-tone and near-extreme blocks.
    fn block(next: &mut impl FnMut() -> u64, kind: u32) -> [[u8; 4]; 16] {
        let (a, b) = (next().to_le_bytes(), next().to_le_bytes());
        let mut px = [[0u8; 4]; 16];
        for (i, p) in px.iter_mut().enumerate() {
            let r = next().to_le_bytes();
            for c in 0..4 {
                let lerp = a[c] as i32 + (b[c] as i32 - a[c] as i32) * i as i32 / 15;
                p[c] = match kind % 6 {
                    0 => r[c],
                    1 => lerp as u8,
                    2 => (lerp + (r[c] % 9) as i32 - 4).clamp(0, 255) as u8,
                    3 => [a[c], b[c]][(r[7] & 1) as usize],
                    4 => [0, 255, 7, 248][(r[c] & 3) as usize],
                    _ => a[c].wrapping_add(r[c] % 20),
                };
            }
        }
        px
    }

    #[test]
    fn bc1_lattice_matches_scalar() {
        if !simd::has_avx2() {
            return;
        }
        let mut next = rng(0x1a77_1ce0_5eed_0001);
        let mut wins = 0;
        for case in 0..60_000u32 {
            let px = block(&mut next, case);
            let psq = psq_rgb(&px);
            // Endpoints from the block, from noise, or at the field limits.
            let r = next();
            let (mut a, mut b) = match case % 5 {
                0 | 1 => (to_565(extrema_opaque(&px).0), to_565(extrema_opaque(&px).1)),
                2 => (r as u16, (r >> 16) as u16),
                3 => (!((r & 0x0821) as u16), (r >> 20) as u16 & 0x0821),
                _ => (
                    r as u16,
                    (r as u16).wrapping_add(1 << [0, 5, 11][case as usize % 3]),
                ),
            };
            if a == b {
                a = a.saturating_add(1);
                b = a - 1;
            }
            let Some((seed, seed_err)) = pack_bc1_scored_565(&px, a, b, psq, i32::MAX) else {
                unreachable!()
            };
            for rounds in [1, 3] {
                let (mut want, mut want_err) = (seed, seed_err);
                lattice_refine_bc1_scalar(&px, psq, rounds, &mut want, &mut want_err);
                let c0 = u16::from_le_bytes([seed[0], seed[1]]);
                let c1 = u16::from_le_bytes([seed[2], seed[3]]);
                let got = super::bc1_lattice_avx2(&px, c0, c1, psq, seed_err, rounds);
                wins += got.is_some() as u32;
                assert_eq!(
                    got.unwrap_or((seed, seed_err)),
                    (want, want_err),
                    "case {case}"
                );
            }
        }
        assert!(wins > 10_000, "the climb was barely exercised: {wins}");
    }

    #[test]
    fn bc1_ls_565_matches_scalar() {
        if !simd::has_avx2() {
            return;
        }
        let mut next = rng(0x1e57_59a4_e5ee_d002);
        let mut none = 0;
        for case in 0..120_000u32 {
            let px = block(&mut next, case);
            let r = next();
            let table = match case % 4 {
                // One index everywhere, or everywhere but one pixel: singular
                // and near-singular systems.
                0 => (r & 3) as u32 * 0x5555_5555,
                1 => ((r & 3) as u32 * 0x5555_5555) ^ (1 << ((r >> 8) & 31)),
                _ => (r >> 32) as u32,
            };
            let got = super::bc1_ls_565_avx2(&px, table);
            none += got.is_none() as u32;
            assert_eq!(got, ls_endpoints_bc1_scalar(&px, table), "case {case}");
        }
        assert!(none > 1_000);
    }
}
