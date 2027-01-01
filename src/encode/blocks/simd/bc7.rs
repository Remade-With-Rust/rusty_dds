//! AVX2 kernels of the BC7 mode 4, 5 and 6 endpoint searches.
//!
//! Same contract as the parent module: runtime detection by the caller, and a
//! test at the end of this file that holds every kernel to its scalar twin.

use std::arch::x86_64::*;

use super::has_avx2;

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
