//! AVX2 kernels for BC7 mode 1, with the scalar code in `blocks/m1.rs` as the
//! oracle. All integer arithmetic here is exact, so results are identical.
#![cfg(target_arch = "x86_64")]

use super::super::m1::{member_table, Fit, Members, MEMBERS};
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

/// `0xFF` where pixel `i < 8` is in subset 1, for shapes 1, 3 and 5. These are
/// point-symmetric: pixel `15 - i` is always in the other subset.
const MIRROR: [i64; 3] = {
    const M: [Members; 8] = member_table();
    const fn half(m: &Members) -> i64 {
        let mut sub = [0usize; 16];
        let mut j = 0;
        while j < m.n[1] {
            sub[m.idx[1][j]] = 1;
            j += 1;
        }
        let (mut out, mut i) = (0i64, 0);
        while i < 8 {
            assert!(sub[i] != sub[15 - i]);
            out |= (0xFF * sub[i] as i64) << (8 * i);
            i += 1;
        }
        out
    }
    [half(&M[1]), half(&M[3]), half(&M[5])]
};

/// Whether no shape can pass the gate of `shape_bounds_scalar`. `true` is
/// certain; `false` leaves the question to the exact bounds.
pub(in super::super) fn shapes_closed_avx2(pixels: &[[u8; 4]; 16], err_limit: i64) -> bool {
    debug_assert!(has_avx2() && err_limit >= 0);
    // Above every doubled bound, and small enough for the sums below.
    let limit = err_limit.min(1 << 24) as i32;
    // SAFETY: AVX2 guaranteed by dispatch (debug-asserted above).
    unsafe { shapes_closed_avx2_impl(pixels, limit) }
}

/// With `t` the block's channel sums and `a` those of a subset of 8 or 4 pixels,
/// 16 times the exact SSE to the subset means is `z - |2a - t|^2` for 8/8 shapes
/// and `z - |4a - t|^2 / 3` for 4/12, where `z = 16 * sum(x^2) - |t|^2`. The
/// scalar bound truncates what it subtracts, so it is never below the exact SSE:
/// a shape whose doubled exact SSE reaches the limit is closed there as well.
#[target_feature(enable = "avx2")]
unsafe fn shapes_closed_avx2_impl(pixels: &[[u8; 4]; 16], limit: i32) -> bool {
    let src = pixels.as_ptr() as *const __m256i;
    let zero = _mm256_setzero_si256();
    let perm = _mm256_setr_epi32(0, 4, 1, 5, 2, 6, 3, 7);
    // Quadwords [R; 8] [G; 8] [B; 8] [0; 8]: `l` holds pixels 0..8 in order and
    // `h` pixels 15 down to 8, so byte `i` of `h` mirrors byte `i` of `l`.
    let l = _mm256_permutevar8x32_epi32(
        _mm256_shuffle_epi8(
            _mm256_loadu_si256(src),
            _mm256_broadcastsi128_si256(_mm_setr_epi8(
                0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, -1, -1, -1, -1,
            )),
        ),
        perm,
    );
    let h = _mm256_permutevar8x32_epi32(
        _mm256_shuffle_epi8(
            _mm256_permute4x64_epi64::<0b01_00_11_10>(_mm256_loadu_si256(src.add(1))),
            _mm256_broadcastsi128_si256(_mm_setr_epi8(
                12, 8, 4, 0, 13, 9, 5, 1, 14, 10, 6, 2, -1, -1, -1, -1,
            )),
        ),
        perm,
    );

    let sad = |v: __m256i| _mm256_sad_epu8(v, zero);
    // Subset 1 of a mirrored shape: one of each pixel pair.
    let mirror = |m: i64| sad(_mm256_blendv_epi8(h, l, _mm256_set1_epi64x(m)));
    let half = sad(h);
    let tot = _mm256_add_epi32(sad(l), half);
    // Two right columns, left column, bottom row, top row.
    let right = sad(_mm256_blend_epi16::<0b1010_1010>(h, l));
    let left = sad(_mm256_and_si256(
        _mm256_blend_epi16::<0b1010_1010>(l, h),
        _mm256_set1_epi32(0xFF00_00FFu32 as i32),
    ));
    let bottom = sad(_mm256_slli_epi64::<32>(h));
    let top = sad(_mm256_slli_epi64::<32>(l));

    // Words [R G] of four shapes in the low half, [B 0] of each in the high one.
    let four = |a: __m256i, b: __m256i, c: __m256i, d: __m256i| {
        _mm256_packus_epi32(_mm256_packus_epi32(a, b), _mm256_packus_epi32(c, d))
    };
    let t = _mm256_shuffle_epi8(tot, _mm256_set1_epi32(0x0908_0100));
    // Squared distance per shape, summed over the channels.
    let norm = |v: __m256i| {
        let d = _mm256_sub_epi16(v, t);
        let m = _mm256_madd_epi16(d, d);
        _mm_add_epi32(_mm256_castsi256_si128(m), _mm256_extracti128_si256::<1>(m))
    };
    let a = four(
        half,
        mirror(MIRROR[0]),
        mirror(MIRROR[1]),
        mirror(MIRROR[2]),
    );
    let even = norm(_mm256_add_epi16(a, a));
    let b = four(right, left, bottom, top);
    let uneven = norm(_mm256_mullo_epi16(
        b,
        _mm256_setr_epi16(2, 2, 4, 4, 4, 4, 4, 4, 2, 2, 4, 4, 4, 4, 4, 4),
    ));

    let sqr = |v: __m256i| _mm256_madd_epi16(v, v);
    let sq = _mm256_add_epi32(
        _mm256_add_epi32(
            sqr(_mm256_unpacklo_epi8(l, zero)),
            sqr(_mm256_unpacklo_epi8(h, zero)),
        ),
        sqr(_mm256_cvtepu8_epi16(_mm_unpackhi_epi64(
            _mm256_castsi256_si128(l),
            _mm256_castsi256_si128(h),
        ))),
    );
    let z = _mm256_sub_epi32(_mm256_slli_epi32::<4>(sq), _mm256_madd_epi16(tot, tot));
    let z = _mm_add_epi32(_mm256_castsi256_si128(z), _mm256_extracti128_si256::<1>(z));
    let z = _mm_hadd_epi32(z, z);
    let z = _mm_sub_epi32(_mm_hadd_epi32(z, z), _mm_set1_epi32(8 * limit));
    // All terms stay below 2^29, three times `z` included.
    let open = _mm_or_si128(
        _mm_cmpgt_epi32(even, z),
        _mm_cmpgt_epi32(uneven, _mm_mullo_epi32(z, _mm_setr_epi32(1, 3, 3, 3))),
    );
    _mm_movemask_epi8(open) == 0
}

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

/// One shape's pixel order inside [`fit_shape_avx2_impl`]. Subset sizes are all
/// multiples of four, so the block splits into four registers of four pixels
/// (`r0..r3`) that each belong to one subset: subset 0 fills the first ones.
struct Order {
    /// Lane sources: `r0 r1` takes pixel `lo[x]`, or `8 + hi[x]` where `swap[x]`
    /// is set, and `r2 r3` takes the other of the two.
    lo: [i32; 8],
    hi: [i32; 8],
    swap: [i32; 8],
    /// The pixel in each dword of the two `hadd`-ordered vectors.
    pixel: [[i32; 8]; 2],
    /// Pixel -> byte of the packed index vector built by `index_bytes`.
    place: [u8; 16],
}

impl Order {
    const fn new(m: &Members) -> Self {
        let n0 = m.n[0];
        assert!(n0 % 4 == 0 && n0 >= 4 && n0 <= 12);
        let mut sub = [0usize; 16];
        let mut j = 0;
        while j < m.n[1] {
            sub[m.idx[1][j]] = 1;
            j += 1;
        }
        // Next pixel of `sub == want` in `from..from + 8`, or 8 when used up.
        const fn take(sub: &[usize; 16], used: &[bool; 16], from: usize, want: usize) -> usize {
            let mut i = 0;
            while i < 8 {
                if !used[from + i] && sub[from + i] == want {
                    return i;
                }
                i += 1;
            }
            8
        }
        let mut o = Order {
            lo: [0; 8],
            hi: [0; 8],
            swap: [0; 8],
            pixel: [[0; 8]; 2],
            place: [0; 16],
        };
        let mut used = [false; 16];
        let mut x = 0;
        while x < 8 {
            // Subsets wanted by lane `x` of `r0 r1` and of `r2 r3`.
            let a = (x / 4 >= n0 / 4) as usize;
            let b = (2 + x / 4 >= n0 / 4) as usize;
            let (mut l, mut h) = (take(&sub, &used, 0, a), take(&sub, &used, 8, b));
            let mut out = [l, 8 + h];
            if l == 8 || h == 8 {
                l = take(&sub, &used, 0, b);
                h = take(&sub, &used, 8, a);
                out = [8 + h, l];
                o.swap[x] = -1;
            }
            assert!(l < 8 && h < 8);
            used[l] = true;
            used[8 + h] = true;
            o.lo[x] = l as i32;
            o.hi[x] = h as i32;
            let mut half = 0;
            while half < 2 {
                // `hadd` and the packs put pixels 0, 1 of every register in the
                // low eight bytes and pixels 2, 3 in the high ones.
                let (r, p) = (2 * half + x / 4, x % 4);
                assert!(sub[out[half]] == (r >= n0 / 4) as usize);
                o.pixel[half][p / 2 * 4 + 2 * (x / 4) + p % 2] = out[half] as i32;
                o.place[out[half]] = (p / 2 * 8 + 2 * r + p % 2) as u8;
                half += 1;
            }
            x += 1;
        }
        o
    }
}

static ORDER: [Order; 8] = {
    const M: [Members; 8] = member_table();
    const fn o(k: usize) -> Order {
        Order::new(&M[k])
    }
    [o(0), o(1), o(2), o(3), o(4), o(5), o(6), o(7)]
};

/// Twin of `fit_partition`: both subsets of shape `k` fitted together.
pub(in super::super) fn fit_shape_avx2(
    pixels: &[[u8; 4]; 16],
    k: usize,
    err_limit: i32,
) -> Option<Fit> {
    debug_assert!(has_avx2());
    // SAFETY: AVX2 guaranteed by dispatch (debug-asserted above).
    unsafe {
        match MEMBERS[k & 7].n[0] {
            4 => fit_shape_avx2_impl::<1>(pixels, k & 7, err_limit),
            8 => fit_shape_avx2_impl::<2>(pixels, k & 7, err_limit),
            _ => fit_shape_avx2_impl::<3>(pixels, k & 7, err_limit),
        }
    }
}

/// Per-register totals `[r0, r1, r2, r3]` from per-pixel dwords in `hadd` order.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn reg_sums(lo: __m256i, hi: __m256i) -> __m128i {
    let h = _mm256_hadd_epi32(lo, hi);
    _mm_add_epi32(_mm256_castsi256_si128(h), _mm256_extracti128_si256::<1>(h))
}

/// Replace each register's total by its subset's. The first `R0` registers are
/// subset 0, so lane 0 always ends up as subset 0 and lane 3 as subset 1.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn subset_sums<const R0: usize>(v: __m128i) -> __m128i {
    if R0 == 2 {
        _mm_shuffle_epi32::<0b01_01_00_00>(_mm_hadd_epi32(v, v))
    } else {
        let zero = _mm_setzero_si128();
        // The single register stays as it is; the other three are added up.
        let three = if R0 == 1 {
            _mm_blend_epi32::<0b0001>(v, zero)
        } else {
            _mm_blend_epi32::<0b1000>(v, zero)
        };
        let t = _mm_hadd_epi32(three, three);
        let t = _mm_hadd_epi32(t, t);
        if R0 == 1 {
            _mm_blend_epi32::<0b0001>(t, v)
        } else {
            _mm_blend_epi32::<0b1000>(t, v)
        }
    }
}

/// Totals of two subsets, `[subset 0 | subset 1]`, from four dwords per register.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn subset_quads<const R0: usize>(r01: __m256i, r23: __m256i) -> __m256i {
    if R0 == 2 {
        return _mm256_add_epi32(
            _mm256_permute2x128_si256::<0x20>(r01, r23),
            _mm256_permute2x128_si256::<0x31>(r01, r23),
        );
    }
    // One register is a subset of its own; add the other pair to its neighbour.
    let (pair, rest) = if R0 == 1 { (r23, r01) } else { (r01, r23) };
    let pair = _mm256_add_epi32(pair, _mm256_permute2x128_si256::<0x01>(pair, pair));
    let zero = _mm256_setzero_si256();
    let pair = if R0 == 1 {
        _mm256_blend_epi32::<0xF0>(zero, pair)
    } else {
        _mm256_blend_epi32::<0x0F>(zero, pair)
    };
    _mm256_add_epi32(rest, pair)
}

/// Twin of `ls_endpoints` for both subsets: the refit endpoints as words, in the
/// layout of [`Cand::ends`], with `seeds` kept where the system is degenerate;
/// `None` if both are. `r01`/`r23` are the block's bytes in [`Order`].
///
/// The scalar sums are exact: every term is an integer over 64 or 4096 and the
/// totals stay below 2^24 such units. So they are summed as integers here. The
/// solve then runs on the unscaled totals; a power-of-two factor changes no f32
/// rounding, and the factors left over come to the 64 applied to `det`.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn refit_ends<const R0: usize>(
    r01: __m256i,
    r23: __m256i,
    idx: __m128i,
    seeds: __m256i,
) -> Option<__m256i> {
    // Channels side by side, [R; 4] [G; 4] [B; 4] [1; 4] for each register.
    let planar = |v: __m256i| {
        let sh = _mm256_broadcastsi128_si256(_mm_setr_epi8(
            0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15,
        ));
        _mm256_blend_epi32::<0b1000_1000>(_mm256_shuffle_epi8(v, sh), _mm256_set1_epi8(1))
    };
    let (c01, c23) = (planar(r01), planar(r23));
    // Products are at most 2 * 255 * 64 per word, so `maddubs` cannot saturate.
    let quads = |c: __m256i, w: __m256i| {
        _mm256_madd_epi16(_mm256_maddubs_epi16(c, w), _mm256_set1_epi16(1))
    };
    let one = _mm256_set1_epi8(1);
    let sum_x = subset_quads::<R0>(quads(c01, one), quads(c23, one));

    // `W3` by index, then each register's four weights under every channel.
    let w3 = _mm_setr_epi8(0, 9, 18, 27, 37, 46, 55, 64, 0, 0, 0, 0, 0, 0, 0, 0);
    let w = _mm_shuffle_epi8(w3, idx);
    let w2 = _mm256_broadcastsi128_si256(w);
    let w01 = _mm256_shuffle_epi8(
        w2,
        _mm256_setr_epi8(
            0, 1, 8, 9, 0, 1, 8, 9, 0, 1, 8, 9, 0, 1, 8, 9, 2, 3, 10, 11, 2, 3, 10, 11, 2, 3, 10,
            11, 2, 3, 10, 11,
        ),
    );
    let w23 = _mm256_shuffle_epi8(
        w2,
        _mm256_setr_epi8(
            4, 5, 12, 13, 4, 5, 12, 13, 4, 5, 12, 13, 4, 5, 12, 13, 6, 7, 14, 15, 6, 7, 14, 15, 6,
            7, 14, 15, 6, 7, 14, 15,
        ),
    );
    // Fourth lanes: the sum of `w` in `b1`, of `u = 64 - w` in `b0`.
    let b1 = subset_quads::<R0>(quads(c01, w01), quads(c23, w23));
    let b0 = _mm256_sub_epi32(_mm256_slli_epi32::<6>(sum_x), b1);
    let sq = _mm_maddubs_epi16(w, w);
    let sq = _mm_cvtepu16_epi32(_mm_add_epi16(sq, _mm_srli_si128::<8>(sq)));
    let a11 = _mm256_permutevar8x32_epi32(
        _mm256_castsi128_si256(subset_sums::<R0>(sq)),
        _mm256_setr_epi32(0, 0, 0, 0, 3, 3, 3, 3),
    );
    // sum(uw) = 64 sum(w) - sum(ww), sum(uu) = 64 sum(u) - sum(uw).
    let sum64 = |b: __m256i| _mm256_slli_epi32::<6>(_mm256_shuffle_epi32::<0xFF>(b));
    let a01 = _mm256_sub_epi32(sum64(b1), a11);
    let a00 = _mm256_sub_epi32(sum64(b0), a01);

    let (a00, a01) = (_mm256_cvtepi32_ps(a00), _mm256_cvtepi32_ps(a01));
    let (a11, b0) = (_mm256_cvtepi32_ps(a11), _mm256_cvtepi32_ps(b0));
    let b1 = _mm256_cvtepi32_ps(b1);
    let det = _mm256_sub_ps(_mm256_mul_ps(a00, a11), _mm256_mul_ps(a01, a01));
    // `det` is zero when all weights agree and far above the limit otherwise,
    // never negative, so the scalar's `abs` has nothing to do.
    let flat = _mm256_cmp_ps::<_CMP_LT_OQ>(det, _mm256_set1_ps(1e-4 * 16_777_216.0));
    if _mm256_movemask_ps(flat) == 0xFF {
        return None;
    }
    let det = _mm256_mul_ps(det, _mm256_set1_ps(1.0 / 64.0));
    // `round_clamp_u8`: the fraction left by truncation is exact, so comparing
    // it with a half rounds halves up as the f64 form does.
    let solve = |p: __m256, x: __m256, q: __m256, y: __m256| {
        let v = _mm256_div_ps(_mm256_sub_ps(_mm256_mul_ps(p, x), _mm256_mul_ps(q, y)), det);
        let v = _mm256_min_ps(_mm256_max_ps(v, _mm256_setzero_ps()), _mm256_set1_ps(255.0));
        let i = _mm256_cvttps_epi32(v);
        let frac = _mm256_sub_ps(v, _mm256_cvtepi32_ps(i));
        let up = _mm256_cmp_ps::<_CMP_GE_OQ>(frac, _mm256_set1_ps(0.5));
        _mm256_sub_epi32(i, _mm256_castps_si256(up))
    };
    let e0 = solve(a11, b0, a01, b1);
    let e1 = solve(a00, b1, a01, b0);
    // The fourth word solves for the constant 1 and quantizes to 0.
    let ends = _mm256_packs_epi32(e0, e1);
    Some(_mm256_blendv_epi8(ends, seeds, _mm256_castps_si256(flat)))
}

/// A candidate for both subsets, or the best of several per subset.
#[derive(Clone, Copy)]
struct Cand {
    /// Dequantised endpoints as words: `[e0, e1]` of subset 0, then subset 1.
    ends: __m256i,
    /// Per-pixel `8 * (relative error) + index`, `hadd` order, `r0 r1`/`r2 r3`.
    lo: __m256i,
    hi: __m256i,
    /// Subset totals per register, see [`subset_sums`].
    err: __m128i,
}

impl Cand {
    /// Keep the strictly better candidate, subset by subset.
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn min(self, new: Cand) -> Cand {
        let m = _mm256_castsi128_si256(_mm_cmpgt_epi32(self.err, new.err));
        let pick = |a: __m256i, b: __m256i, lanes: __m256i| {
            _mm256_blendv_epi8(a, b, _mm256_permutevar8x32_epi32(m, lanes))
        };
        Cand {
            ends: pick(
                self.ends,
                new.ends,
                _mm256_setr_epi32(0, 0, 0, 0, 3, 3, 3, 3),
            ),
            lo: pick(self.lo, new.lo, _mm256_setr_epi32(0, 0, 1, 1, 0, 0, 1, 1)),
            hi: pick(self.hi, new.hi, _mm256_setr_epi32(2, 2, 3, 3, 2, 2, 3, 3)),
            err: _mm_min_epi32(self.err, new.err),
        }
    }

    /// The sixteen indices, as bytes in `hadd` order.
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn index_bytes(&self) -> __m128i {
        let tag = _mm256_set1_epi32(7);
        let w = _mm256_packs_epi32(
            _mm256_and_si256(self.lo, tag),
            _mm256_and_si256(self.hi, tag),
        );
        _mm_packs_epi16(_mm256_castsi256_si128(w), _mm256_extracti128_si256::<1>(w))
    }
}

/// The block in [`Order`], ready for the index fit.
#[derive(Clone, Copy)]
struct Prepared {
    /// `[-16 * (c - 128) for r, g, b, 8]` per pixel, registers `r0..r3`.
    px: [__m256i; 4],
    /// Per register, what [`fit_ends`] leaves out of its relative errors.
    rest: __m128i,
}

/// Quantize the endpoint words `e` under p-bit `P` in both subsets and find
/// every pixel's nearest palette entry.
///
/// Around 128, with `p' = p - 128` and `q' = q - 128`, the squared distance is
/// `|p'|^2 - 2 p'.q' + |q'|^2`. The first term does not depend on the entry, so
/// it is left out of the comparison and added to the total. The palette's fourth
/// word holds `|q'|^2 - 25536`, which fits i16 as `|q'|^2 <= 49152`, and the
/// pixel's holds 8: one `madd` pair then gives `8 * (error - |p'|^2 - 25536)`,
/// whose three free bits carry the index. The minimum is therefore the lowest
/// index among the nearest entries, as in the scalar scan.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn fit_ends<const P: i16, const R0: usize>(pre: &Prepared, e: __m256i) -> Cand {
    // `quantize6p` then `unquant6p`: with `s = t + 1 - (t >> 7)` the code is
    // `s >> 2`, and dequantising sets bit 0 from its top bit, `s >> 7`.
    let d = 2 * P;
    let pbit = _mm256_setr_epi16(d, d, d, 0, d, d, d, 0, d, d, d, 0, d, d, d, 0);
    let code = _mm256_setr_epi16(
        0xFC, 0xFC, 0xFC, 0, 0xFC, 0xFC, 0xFC, 0, 0xFC, 0xFC, 0xFC, 0, 0xFC, 0xFC, 0xFC, 0,
    );
    let t = if P == 0 {
        e
    } else {
        _mm256_subs_epu16(e, pbit)
    };
    let s = _mm256_sub_epi16(t, _mm256_cmpgt_epi16(_mm256_set1_epi16(128), t));
    let ends = _mm256_or_si256(_mm256_and_si256(s, code), _mm256_srli_epi16::<7>(s));
    let ends = if P == 0 {
        ends
    } else {
        _mm256_or_si256(ends, pbit)
    };

    // `(64 * e0 + w * (e1 - e0) + 32) >> 6`, less 128. The fourth word is 200,
    // whose square is 40000 = 65536 - 25536: the offset `|q'|^2` needs, mod 2^16.
    let e0 = _mm256_unpacklo_epi64(ends, ends);
    let delta = _mm256_sub_epi16(_mm256_unpackhi_epi64(ends, ends), e0);
    let (b, f) = (32 - 128 * 64, 200 * 64);
    let bias = _mm256_setr_epi16(b, b, b, f, b, b, b, f, b, b, b, f, b, b, b, f);
    let base = _mm256_add_epi16(_mm256_slli_epi16::<6>(e0), bias);
    // Entries `j` and `j + 1`, subset 0 in the low half and subset 1 above.
    let entries = |w0: i16, w1: i16| {
        let w = _mm256_setr_epi16(
            w0, w0, w0, w0, w1, w1, w1, w1, w0, w0, w0, w0, w1, w1, w1, w1,
        );
        let q = _mm256_srai_epi16::<6>(_mm256_add_epi16(base, _mm256_mullo_epi16(delta, w)));
        let m = _mm256_madd_epi16(q, q);
        let sum = _mm256_add_epi16(_mm256_slli_epi64::<48>(m), _mm256_slli_epi32::<16>(m));
        _mm256_blend_epi16::<0b1000_1000>(q, sum)
    };
    let max = _mm256_set1_epi32(i32::MAX);
    let (mut lo, mut hi) = (max, max);
    let [p0, p1, p2, p3] = pre.px;
    macro_rules! step {
        ($q:expr, $j:literal, $q0:literal, $q1:literal) => {{
            let s0 = _mm256_permute4x64_epi64::<$q0>($q);
            let s1 = _mm256_permute4x64_epi64::<$q1>($q);
            let tag = _mm256_set1_epi32($j);
            let a = _mm256_hadd_epi32(
                _mm256_madd_epi16(p0, s0),
                _mm256_madd_epi16(p1, if R0 > 1 { s0 } else { s1 }),
            );
            let b = _mm256_hadd_epi32(
                _mm256_madd_epi16(p2, if R0 > 2 { s0 } else { s1 }),
                _mm256_madd_epi16(p3, s1),
            );
            lo = _mm256_min_epi32(lo, _mm256_add_epi32(a, tag));
            hi = _mm256_min_epi32(hi, _mm256_add_epi32(b, tag));
        }};
    }
    macro_rules! two {
        ($j0:literal, $j1:literal, $w0:literal, $w1:literal) => {{
            let q = entries($w0, $w1);
            step!(q, $j0, 0x00, 0xAA);
            step!(q, $j1, 0x55, 0xFF);
        }};
    }
    // The weights are `W3`.
    two!(0, 1, 0, 9);
    two!(2, 3, 18, 27);
    two!(4, 5, 37, 46);
    two!(6, 7, 55, 64);

    // The shift drops the index exactly: the rest is a multiple of 8.
    let err = reg_sums(_mm256_srai_epi32::<3>(lo), _mm256_srai_epi32::<3>(hi));
    Cand {
        ends,
        lo,
        hi,
        err: subset_sums::<R0>(_mm_add_epi32(err, pre.rest)),
    }
}

/// Twin of `luma_extrema` for both subsets: the brightest and the darkest pixel
/// of each, as the endpoint words [`fit_ends`] takes.
///
/// `px` holds colours scaled by -16, so `2r + 3g + b` comes out as a multiple of
/// 16 that falls as the luminance rises, with room for the pixel number below.
/// The least key is the brightest pixel; with the bits above the number inverted
/// it is the darkest. Either way the lower pixel wins a tie.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn seed_ends<const R0: usize>(
    pixels: &[[u8; 4]; 16],
    px: &[__m256i; 4],
    pixel: &[[i32; 8]; 2],
) -> __m256i {
    let luma = _mm256_setr_epi16(2, 3, 1, 0, 2, 3, 1, 0, 2, 3, 1, 0, 2, 3, 1, 0);
    let key = |a: __m256i, b: __m256i, pixel: &[i32; 8]| {
        let l = _mm256_hadd_epi32(_mm256_madd_epi16(a, luma), _mm256_madd_epi16(b, luma));
        _mm256_or_si256(l, _mm256_loadu_si256(pixel.as_ptr() as *const __m256i))
    };
    let invert = _mm256_set1_epi32(!15);
    // Two candidates per register: [a0 b0 a1 b1].
    let fold =
        |v: __m256i| _mm_min_epi32(_mm256_castsi256_si128(v), _mm256_extracti128_si256::<1>(v));
    let k01 = key(px[0], px[1], &pixel[0]);
    let k23 = key(px[2], px[3], &pixel[1]);
    let (hi01, lo01) = (fold(k01), fold(_mm256_xor_si256(k01, invert)));
    let (hi23, lo23) = (fold(k23), fold(_mm256_xor_si256(k23, invert)));
    // Per register: [brightest a, b, darkest a, b].
    let r0 = _mm_unpacklo_epi64(hi01, lo01);
    let r1 = _mm_unpackhi_epi64(hi01, lo01);
    let r2 = _mm_unpacklo_epi64(hi23, lo23);
    let r3 = _mm_unpackhi_epi64(hi23, lo23);
    let (s0, s1) = match R0 {
        1 => (r0, _mm_min_epi32(_mm_min_epi32(r1, r2), r3)),
        2 => (_mm_min_epi32(r0, r1), _mm_min_epi32(r2, r3)),
        _ => (_mm_min_epi32(_mm_min_epi32(r0, r1), r2), r3),
    };
    let (s0, s1) = (_mm_castsi128_ps(s0), _mm_castsi128_ps(s1));
    let best = _mm_min_epi32(
        _mm_castps_si128(_mm_shuffle_ps::<0b10_00_10_00>(s0, s1)),
        _mm_castps_si128(_mm_shuffle_ps::<0b11_01_11_01>(s0, s1)),
    );
    let mut at = [0u32; 4];
    _mm_storeu_si128(at.as_mut_ptr() as *mut __m128i, best);
    let p = at.map(|i| i32::from_le_bytes(pixels[i as usize & 15]));
    let e = _mm_and_si128(
        _mm_setr_epi32(p[0], p[1], p[2], p[3]),
        _mm_set1_epi32(0x00FF_FFFF),
    );
    _mm256_cvtepu8_epi16(e)
}

/// `R0` is subset 0's size in registers of four pixels.
///
/// The scalar fit abandons a candidate once its prefix reaches the budget. Errors
/// only grow, so testing the finished totals, in the scalar order, decides alike.
#[target_feature(enable = "avx2")]
unsafe fn fit_shape_avx2_impl<const R0: usize>(
    pixels: &[[u8; 4]; 16],
    k: usize,
    err_limit: i32,
) -> Option<Fit> {
    let src = pixels.as_ptr() as *const __m256i;
    let order = &ORDER[k];
    let load = |v: &[i32; 8]| _mm256_loadu_si256(v.as_ptr() as *const __m256i);
    let l = _mm256_permutevar8x32_epi32(_mm256_loadu_si256(src), load(&order.lo));
    let h = _mm256_permutevar8x32_epi32(_mm256_loadu_si256(src.add(1)), load(&order.hi));
    let swap = load(&order.swap);
    let r01 = _mm256_blendv_epi8(l, h, swap);
    let r23 = _mm256_blendv_epi8(h, l, swap);

    // Colour bytes to signed `c - 128`, alpha to 1 whatever it was.
    let centre = |v: __m256i| {
        let v = _mm256_or_si256(v, _mm256_set1_epi32(0xFF00_0000u32 as i32));
        _mm256_xor_si256(v, _mm256_set1_epi32(0xFE80_8080u32 as i32))
    };
    let (c01, c23) = (centre(r01), centre(r23));
    let w = [
        _mm256_cvtepi8_epi16(_mm256_castsi256_si128(c01)),
        _mm256_cvtepi8_epi16(_mm256_extracti128_si256::<1>(c01)),
        _mm256_cvtepi8_epi16(_mm256_castsi256_si128(c23)),
        _mm256_cvtepi8_epi16(_mm256_extracti128_si256::<1>(c23)),
    ];
    let sq = |v: __m256i| _mm256_madd_epi16(v, v);
    // Four pixels of `|p'|^2 + 25536`; the squares above include alpha's 1.
    let rest = _mm_add_epi32(
        reg_sums(
            _mm256_hadd_epi32(sq(w[0]), sq(w[1])),
            _mm256_hadd_epi32(sq(w[2]), sq(w[3])),
        ),
        _mm_set1_epi32(4 * (25536 - 1)),
    );
    let scale = _mm256_setr_epi16(
        -16, -16, -16, 8, -16, -16, -16, 8, -16, -16, -16, 8, -16, -16, -16, 8,
    );
    let sc = |v: __m256i| _mm256_mullo_epi16(v, scale);
    let pre = Prepared {
        px: [sc(w[0]), sc(w[1]), sc(w[2]), sc(w[3])],
        rest,
    };

    let e = seed_ends::<R0>(pixels, &pre.px, &order.pixel);
    let best = fit_ends::<0, R0>(&pre, e).min(fit_ends::<1, R0>(&pre, e));
    let first0 = _mm_cvtsi128_si32(best.err);
    let first1 = _mm_extract_epi32::<3>(best.err);
    if first0 > err_limit || first1 > err_limit {
        return None;
    }
    // One LS refit. A degenerate subset keeps its seeds: that repeats its own
    // candidates, which are never strictly better.
    let best = match refit_ends::<R0>(r01, r23, best.index_bytes(), e) {
        Some(e) => best
            .min(fit_ends::<0, R0>(&pre, e))
            .min(fit_ends::<1, R0>(&pre, e)),
        None => best,
    };

    // Subset 1's first pass had to fit in what subset 0 finally left over.
    let err0 = _mm_cvtsi128_si32(best.err);
    let err = err0 + _mm_extract_epi32::<3>(best.err);
    if first1 > err_limit - err0 || err >= err_limit {
        return None;
    }
    let mut ends = [[0u8; 4]; 4];
    _mm_storeu_si128(
        ends.as_mut_ptr() as *mut __m128i,
        _mm_packus_epi16(
            _mm256_castsi256_si128(best.ends),
            _mm256_extracti128_si256::<1>(best.ends),
        ),
    );
    let mut idx = [0u8; 16];
    _mm_storeu_si128(
        idx.as_mut_ptr() as *mut __m128i,
        _mm_shuffle_epi8(
            best.index_bytes(),
            _mm_loadu_si128(order.place.as_ptr() as *const __m128i),
        ),
    );
    Some(Fit {
        k,
        ends,
        idx,
        err: err as i64,
    })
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
        let check = |px: &[[u8; 4]; 16], limit: i64| {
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

    /// Sixteen times the exact SSE of every shape, and the gate taken from it.
    #[test]
    #[allow(clippy::needless_range_loop)]
    fn shapes_closed_matches_exact_gate() {
        if !has_avx2() {
            return;
        }
        let mut next = rng(0x2b7e_1516_28ae_d2a6);
        let check = |px: &[[u8; 4]; 16]| {
            let sse = [0, 1, 2, 3, 4, 5, 6, 7].map(|k| {
                let m = &MEMBERS[k];
                let (mut sq, mut sub) = (0i64, 0i64);
                for s in 0..2 {
                    for c in 0..3 {
                        let v = m.idx[s][..m.n[s]].iter().map(|&i| px[i][c] as i64);
                        sq += v.clone().map(|x| x * x).sum::<i64>();
                        sub += v.sum::<i64>().pow(2) * 48 / m.n[s] as i64;
                    }
                }
                48 * sq - sub
            });
            // Closed while `48 * limit <= 2 * sse` for every shape.
            let edge = sse.iter().min().unwrap() * 2 / 48;
            for limit in [0, edge - 1, edge, edge + 1, edge + 9, 1024, i64::MAX] {
                let limit = limit.max(0);
                let closed = shapes_closed_avx2(px, limit);
                assert_eq!(closed, limit <= edge, "{px:?} limit {limit}");
                let open = shape_bounds_scalar(px, limit).1;
                assert!(!closed || open == 0, "{px:?} limit {limit}");
            }
        };
        check(&[[0; 4]; 16]);
        check(&[[255; 4]; 16]);
        for case in 0..200_000u32 {
            check(&block(case, &mut next));
        }
        for bits in 0..=u16::MAX {
            check(
                &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15].map(|i| {
                    let v = if (bits >> i) & 1 == 1 { 255 } else { 0 };
                    [v, v, v, 0]
                }),
            );
        }
    }

    fn fit_fast(px: &[[u8; 4]; 16], k: usize, limit: i64) -> Option<Fit> {
        let limit = limit.clamp(0, i32::MAX as i64) as i32;
        fit_shape_avx2(px, k, limit)
    }

    /// Whole fits against the scalar, with limits on both sides of every
    /// decision the budget takes part in.
    #[test]
    fn fit_shape_matches_scalar() {
        if !has_avx2() {
            return;
        }
        let mut next = rng(0x3d5a_c0f1_6b92_e847);
        let mut hits = 0u32;
        for case in 0..60_000u32 {
            let px = block(case, &mut next);
            let k = (next() >> 20) as usize % 8;
            let full = fit_partition(&px, k, i64::MAX);
            assert_eq!(fit_fast(&px, k, i64::MAX), full, "{px:?} shape {k}");
            let e = full.map_or(0, |f| f.err);
            for limit in [0, 1, e - 1, e, e + 1, e + e / 8, e + e / 2, 1024] {
                let slow = fit_partition(&px, k, limit);
                hits += slow.is_some() as u32;
                assert_eq!(
                    fit_fast(&px, k, limit),
                    slow,
                    "{px:?} shape {k} limit {limit}"
                );
            }
        }
        assert!(hits > 60_000, "only {hits} accepted fits");
    }

    /// Luminance ties between different colours: the lower pixel must win.
    #[test]
    fn seed_ties_match_scalar() {
        if !has_avx2() {
            return;
        }
        let mut next = rng(0x6e1b_24d8_95af_c073);
        // All of luminance 600 but the last two.
        let tied = [
            [100, 100, 100, 255],
            [103, 98, 100, 255],
            [97, 102, 100, 255],
            [100, 99, 103, 255],
            [99, 100, 102, 255],
            [110, 120, 130, 255],
            [90, 80, 70, 255],
        ];
        for case in 0..40_000usize {
            let r = next();
            let kinds = [5, 6, 7][case % 3];
            let mut px = [[0u8; 4]; 16];
            for (i, p) in px.iter_mut().enumerate() {
                *p = tied[(r >> (4 * i)) as usize % 16 % kinds];
            }
            for k in 0..8 {
                let slow = fit_partition(&px, k, i64::MAX);
                assert_eq!(fit_fast(&px, k, i64::MAX), slow, "{px:?} shape {k}");
            }
        }
    }

    /// Every pair of extreme endpoints: the palette and key ranges at their
    /// limits, pixels at the corners of the cube.
    #[test]
    fn fit_shape_matches_scalar_at_extremes() {
        if !has_avx2() {
            return;
        }
        for bits in 0..4096u32 {
            let corner = |b: u32| [0, 1, 2].map(|c| if b >> c & 1 == 1 { 255u8 } else { 0 });
            let c = [0, 3, 6, 9].map(|s| corner(bits >> s & 7));
            for k in 0..8 {
                let mut px = [[255u8; 4]; 16];
                for (i, p) in px.iter_mut().enumerate() {
                    p[..3].copy_from_slice(&c[(i * 7 + i / 4) % 4]);
                }
                let slow = fit_partition(&px, k, i64::MAX);
                assert_eq!(fit_fast(&px, k, i64::MAX), slow, "{px:?} shape {k}");
            }
        }
    }
}
