//! AVX2 twins of the `f32` decode loops in [`super::float`] (x86_64).
//!
//! Every kernel takes a whole run of pixels, so a surface pays one feature
//! check and one call. The scalar loops stay as the fallback and as the oracle
//! the tests compare against. Nothing here uses FMA: a fused multiply-add
//! rounds once where the scalar code rounds twice.

use super::simd::has_avx2;
use core::arch::x86_64::*;

/// `(0, 1)` per 64-bit lane: what blue and alpha read as when a format stores
/// neither.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn blue_alpha() -> __m256 {
    _mm256_setr_ps(0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0)
}

/// Write `(r, g, 0, 1)` for eight pixels: four at `d0`, four at `d1`.
///
/// The inputs hold pixels 0, 2, 4, 6 in the low lane and 1, 3, 5, 7 in the high
/// one, so the in-lane unpacks leave neighbours side by side and no cross-lane
/// fix-up follows.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn store_rg(r: __m256, g: __m256, d0: *mut f32, d1: *mut f32) {
    let ba = _mm256_castps_pd(blue_alpha());
    let lo = _mm256_castps_pd(_mm256_unpacklo_ps(r, g));
    let hi = _mm256_castps_pd(_mm256_unpackhi_ps(r, g));
    _mm256_storeu_ps(d0, _mm256_castpd_ps(_mm256_unpacklo_pd(lo, ba)));
    _mm256_storeu_ps(d0.add(8), _mm256_castpd_ps(_mm256_unpackhi_pd(lo, ba)));
    _mm256_storeu_ps(d1, _mm256_castpd_ps(_mm256_unpacklo_pd(hi, ba)));
    _mm256_storeu_ps(d1.add(8), _mm256_castpd_ps(_mm256_unpackhi_pd(hi, ba)));
}

/// [`store_rg`] for `(v, v, v, 1)`, same pixel order.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn store_grey(v: __m256, d0: *mut f32, d1: *mut f32) {
    let one = _mm256_set1_ps(1.0);
    _mm256_storeu_ps(
        d0,
        _mm256_blend_ps::<0x88>(_mm256_permute_ps::<0x00>(v), one),
    );
    _mm256_storeu_ps(
        d0.add(8),
        _mm256_blend_ps::<0x88>(_mm256_permute_ps::<0x55>(v), one),
    );
    _mm256_storeu_ps(
        d1,
        _mm256_blend_ps::<0x88>(_mm256_permute_ps::<0xaa>(v), one),
    );
    _mm256_storeu_ps(
        d1.add(8),
        _mm256_blend_ps::<0x88>(_mm256_permute_ps::<0xff>(v), one),
    );
}

// ---- BC4 / BC5 -----------------------------------------------------------

/// One BC4 palette mode: entry `k` is `(w[2k]*e0 + w[2k+1]*e1 + add[k]) / div`.
///
/// `add` is zero except for the two fixed levels of the six-entry mode, whose
/// weights are zero: there it is the numerator that makes the quotient exactly
/// 0 or -1, and 1.
#[repr(C, align(32))]
struct PalMode {
    div: [f32; 8],
    w: [i8; 16],
    add: [i16; 8],
}

const W7: [i8; 16] = [7, 0, 0, 7, 6, 1, 5, 2, 4, 3, 3, 4, 2, 5, 1, 6];
const W5: [i8; 16] = [5, 0, 0, 5, 4, 1, 3, 2, 2, 3, 1, 4, 0, 0, 0, 0];

/// `[signed][e0 <= e1]`.
static PAL_MODES: [[PalMode; 2]; 2] = [
    [
        PalMode {
            div: [1785.0; 8],
            w: W7,
            add: [0; 8],
        },
        PalMode {
            div: [1275.0; 8],
            w: W5,
            add: [0, 0, 0, 0, 0, 0, 0, 1275],
        },
    ],
    [
        PalMode {
            div: [889.0; 8],
            w: W7,
            add: [0; 8],
        },
        PalMode {
            div: [635.0; 8],
            w: W5,
            add: [0, 0, 0, 0, 0, 0, -635, 635],
        },
    ],
];

/// [`super::float::bc4_palette_f32`] in a register. The numerators are the same
/// integers (at most 1785 in magnitude, so 16-bit lanes never saturate) and
/// `vdivps` is the correctly rounded divide the scalar table was filled with.
///
/// # Safety
///
/// AVX2, and `blk` readable for two bytes.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn bc4_palette<const SIGNED: bool>(blk: *const u8) -> __m256 {
    let (a0, a1) = (*blk, *blk.add(1));
    let e = _mm_set1_epi16(blk.cast::<i16>().read_unaligned());
    let (m, n) = if SIGNED {
        let six = (a0 as i8).max(-127) <= (a1 as i8).max(-127);
        let m = &PAL_MODES[1][six as usize];
        // `maddubs` wants the unsigned operand first: here that is the weights.
        let e = _mm_max_epi8(e, _mm_set1_epi8(-127));
        let w = _mm_loadu_si128(m.w.as_ptr().cast());
        (m, _mm_maddubs_epi16(w, e))
    } else {
        let m = &PAL_MODES[0][(a0 <= a1) as usize];
        let w = _mm_loadu_si128(m.w.as_ptr().cast());
        (m, _mm_maddubs_epi16(e, w))
    };
    let n = _mm_add_epi16(n, _mm_loadu_si128(m.add.as_ptr().cast()));
    _mm256_div_ps(
        _mm256_cvtepi32_ps(_mm256_cvtepi16_epi32(n)),
        _mm256_loadu_ps(m.div.as_ptr()),
    )
}

/// Palette values of rows 0-1 (`LOWER == false`) or 2-3, in [`store_rg`] order.
///
/// Index `p` sits at bit `16 + 3p` of the block. `vpermps` reads only the low
/// three bits of each lane, so the shifted word needs no mask. The lower rows
/// are read from byte 4, not 5, to stay inside the block.
///
/// # Safety
///
/// AVX2, and `blk` readable for eight bytes.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn bc4_rows<const LOWER: bool>(blk: *const u8, pal: __m256) -> __m256 {
    let (at, shifts) = if LOWER {
        (4, _mm256_setr_epi32(8, 14, 20, 26, 11, 17, 23, 29))
    } else {
        (2, _mm256_setr_epi32(0, 6, 12, 18, 3, 9, 15, 21))
    };
    let bits = _mm256_set1_epi32(blk.add(at).cast::<i32>().read_unaligned());
    _mm256_permutevar8x32_ps(pal, _mm256_srlv_epi32(bits, shifts))
}

/// One whole block to four rows `pitch` floats apart.
///
/// # Safety
///
/// AVX2, `blk` readable for a block, `d` writable for `3 * pitch + 16` floats.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn bc45_block<const SIGNED: bool, const TWO: bool, const GREY: bool>(
    blk: *const u8,
    d: *mut f32,
    pitch: usize,
) {
    let pr = bc4_palette::<SIGNED>(blk);
    let (r0, r1) = (bc4_rows::<false>(blk, pr), bc4_rows::<true>(blk, pr));
    let (d1, d2, d3) = (d.add(pitch), d.add(2 * pitch), d.add(3 * pitch));
    if TWO {
        let g = blk.add(8);
        let pg = bc4_palette::<SIGNED>(g);
        store_rg(r0, bc4_rows::<false>(g, pg), d, d1);
        store_rg(r1, bc4_rows::<true>(g, pg), d2, d3);
    } else if GREY {
        store_grey(r0, d, d1);
        store_grey(r1, d2, d3);
    } else {
        store_rg(r0, _mm256_setzero_ps(), d, d1);
        store_rg(r1, _mm256_setzero_ps(), d2, d3);
    }
}

/// # Safety
///
/// AVX2, `data` readable for every block of a `w * h` surface, `dst` writable
/// for `w * h * 4` floats.
#[target_feature(enable = "avx2")]
unsafe fn bc45_avx2<const SIGNED: bool, const TWO: bool, const GREY: bool>(
    data: *const u8,
    w: usize,
    h: usize,
    dst: *mut f32,
) {
    let block = if TWO { 16 } else { 8 };
    let pitch = w * 4;
    let mut blk = data;
    let mut edge = [0f32; 64];
    let mut y = 0;
    while y < h {
        let rows = (h - y).min(4);
        let row = dst.add(y * pitch);
        let mut x = 0;
        if rows == 4 {
            while x + 4 <= w {
                bc45_block::<SIGNED, TWO, GREY>(blk, row.add(x * 4), pitch);
                blk = blk.add(block);
                x += 4;
            }
        }
        // Blocks that hang over the surface: decode whole, copy what shows.
        while x < w {
            let cols = (w - x).min(4);
            bc45_block::<SIGNED, TWO, GREY>(blk, edge.as_mut_ptr(), 16);
            for r in 0..rows {
                core::ptr::copy_nonoverlapping(
                    edge.as_ptr().add(r * 16),
                    row.add(r * pitch + x * 4),
                    cols * 4,
                );
            }
            blk = blk.add(block);
            x += 4;
        }
        y += 4;
    }
}

/// Decode a whole BC4 or BC5 surface. Returns `false`, with `dst` untouched,
/// when the CPU has no AVX2.
pub(super) fn bc45(
    data: &[u8],
    w: usize,
    h: usize,
    signed: bool,
    two: bool,
    grey: bool,
    dst: &mut [f32],
) -> bool {
    if !has_avx2() {
        return false;
    }
    let block = if two { 16 } else { 8 };
    assert!(data.len() >= w.div_ceil(4) * h.div_ceil(4) * block && dst.len() >= w * h * 4);
    let (s, d) = (data.as_ptr(), dst.as_mut_ptr());
    // SAFETY: AVX2 was just checked and both lengths were just asserted.
    unsafe {
        match (signed, two, grey) {
            (false, true, _) => bc45_avx2::<false, true, false>(s, w, h, d),
            (true, true, _) => bc45_avx2::<true, true, false>(s, w, h, d),
            (false, false, false) => bc45_avx2::<false, false, false>(s, w, h, d),
            (true, false, false) => bc45_avx2::<true, false, false>(s, w, h, d),
            (false, false, true) => bc45_avx2::<false, false, true>(s, w, h, d),
            (true, false, true) => bc45_avx2::<true, false, true>(s, w, h, d),
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::super::float;
    use super::*;

    /// xorshift64*: deterministic bytes for the differential tests.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn bytes(&mut self, n: usize) -> Vec<u8> {
            (0..n).map(|_| (self.next() >> 56) as u8).collect()
        }
    }

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }

    /// Both palettes agree for every endpoint pair, and every index reaches
    /// every pixel position.
    #[test]
    fn bc4_blocks_match_scalar_for_every_endpoint_pair() {
        if !has_avx2() {
            return;
        }
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        // One block per (a0, a1): a 1024 x 1024 surface.
        let (w, h) = (1024usize, 1024usize);
        let mut data = rng.bytes(65536 * 8);
        for (i, b) in data.chunks_exact_mut(8).enumerate() {
            b[0] = i as u8;
            b[1] = (i >> 8) as u8;
        }
        for (signed, grey) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut want = vec![-9f32; w * h * 4];
            let mut got = want.clone();
            float::bc45_scalar(&data, w, h, signed, false, grey, &mut want);
            assert!(bc45(&data, w, h, signed, false, grey, &mut got));
            assert!(bits(&want) == bits(&got), "signed={signed} grey={grey}");
        }
    }

    #[test]
    fn bc45_matches_scalar_on_every_small_size() {
        if !has_avx2() {
            return;
        }
        let mut rng = Rng(7);
        for h in 1..=13usize {
            for w in 1..=13usize {
                for two in [false, true] {
                    let block = if two { 16 } else { 8 };
                    let data = rng.bytes(w.div_ceil(4) * h.div_ceil(4) * block);
                    for (signed, grey) in
                        [(false, false), (false, true), (true, false), (true, true)]
                    {
                        let mut want = vec![-9f32; w * h * 4];
                        let mut got = want.clone();
                        float::bc45_scalar(&data, w, h, signed, two, grey, &mut want);
                        assert!(bc45(&data, w, h, signed, two, grey, &mut got));
                        assert_eq!(
                            bits(&want),
                            bits(&got),
                            "{w}x{h} two={two} signed={signed} grey={grey}"
                        );
                    }
                }
            }
        }
    }
}
