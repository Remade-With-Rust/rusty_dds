//! Whole-block AVX2 decode kernels for BC7.
//!
//! Each kernel turns one 16-byte block into four stored pixel rows inside a
//! single `#[target_feature]` function, so there is one call per block and the
//! endpoints, weights and palette never leave registers. The scalar decoders in
//! `decode::bcn` stay as the fallback and as the oracle of the tests below.
//!
//! # Interpolation
//!
//! Endpoint bytes sit in `(e0, e1)` pairs and weight bytes in `(64 - w, w)`
//! pairs, so `maddubs` is `e0 * (64 - w) + e1 * w`, the spec form. It is at most
//! `255 * 64 = 16_320`, and `mulhrs(v, 512) == (v + 32) >> 6` for every such
//! `v`. An opaque channel is the pair `(255, 255)`, which gives 255 for every
//! weight.
//!
//! # Pixel order
//!
//! The sixteen weight pairs fill one register, pixels 0-7 in the low lane and
//! 8-15 in the high one. Each interpolation takes the same two pixels from both
//! lanes (`0 1 | 8 9`, then `2 3 | 10 11`, ...), so the in-lane `packus` of two
//! results is rows 0 and 2, or rows 1 and 3, with no lane crossing.

use core::arch::x86_64::{
    __m128i, __m256i, _mm256_add_epi16, _mm256_and_si256, _mm256_broadcastq_epi64,
    _mm256_broadcastsi128_si256, _mm256_castsi256_si128, _mm256_extracti128_si256,
    _mm256_loadu_si256, _mm256_maddubs_epi16, _mm256_mulhi_epu16, _mm256_mulhrs_epi16,
    _mm256_mullo_epi16, _mm256_packus_epi16, _mm256_set1_epi16, _mm256_setr_epi8,
    _mm256_shuffle_epi8, _mm_and_si128, _mm_loadu_si128, _mm_mullo_epi16, _mm_or_si128,
    _mm_packus_epi16, _mm_shuffle_epi8, _mm_srli_epi16, _mm_storeu_si128,
};

/// Constants that move sixteen bit fields of a block into sixteen word lanes.
///
/// `sel` picks the one or two source bytes a field spans, `mul` shifts it left
/// by a power of two so its lowest bit lands where the lane wants it, and `mask`
/// clears the neighbours that came along.
struct Fields {
    sel: [u8; 32],
    mul: [u16; 16],
    mask: [u16; 16],
}

/// Build [`Fields`] from `(offset, width, lsb)` per lane: the field's bit offset
/// in the source, its width, and the lane bit its lowest bit moves to. Width 0
/// leaves the lane zero. `lsb` must be at least `offset % 8`, which `lsb >= 8`
/// always is.
const fn fields(f: [(u32, u32, u32); 16]) -> Fields {
    let mut t = Fields {
        sel: [0x80; 32],
        mul: [0; 16],
        mask: [0; 16],
    };
    let mut i = 0;
    while i < 16 {
        let (off, width, lsb) = f[i];
        if width != 0 {
            t.sel[2 * i] = (off / 8) as u8;
            if off % 8 + width > 8 {
                t.sel[2 * i + 1] = (off / 8 + 1) as u8;
            }
            t.mul[i] = 1 << (lsb - off % 8);
            t.mask[i] = ((1 << width) - 1) << lsb;
        }
        i += 1;
    }
    t
}

/// The sixteen `bits`-wide indices of a stream starting at `start` whose only
/// short entry is pixel 0. Pixel 0 stores one bit less, so every later index
/// sits one bit early.
const fn index_fields(start: u32, bits: u32, lsb: u32) -> Fields {
    let mut f = [(start, bits - 1, lsb); 16];
    let mut p = 1;
    while p < 16 {
        f[p as usize] = (start + bits * p - 1, bits, lsb);
        p += 1;
    }
    fields(f)
}

/// `vpshufb` controls copying each weight pair of two pixels over the pixel's
/// four channels, one entry per pixel pair of a lane.
const fn pixel_pairs() -> [[u8; 32]; 4] {
    let mut t = [[0u8; 32]; 4];
    let mut i = 0;
    while i < 128 {
        let (reg, byte) = (i / 32, i % 32);
        let pixel = 2 * reg + (byte % 16) / 8;
        t[reg][byte] = (2 * pixel + byte % 2) as u8;
        i += 1;
    }
    t
}

static PIXEL_PAIRS: [[u8; 32]; 4] = pixel_pairs();

/// Can a kernel run here: AVX2, a whole block, and four rows of room?
///
/// `pitch <= out.len()` keeps `3 * pitch` from wrapping, as no slice reaches a
/// third of the address space.
#[inline(always)]
fn fits(blk: &[u8], out: &[u8], pitch: usize) -> bool {
    super::has_avx2() && blk.len() >= 16 && pitch <= out.len() && out.len() >= 3 * pitch + 16
}

/// # Safety
///
/// AVX2.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn load(bytes: &[u8; 32]) -> __m256i {
    _mm256_loadu_si256(bytes.as_ptr() as *const __m256i)
}

/// # Safety
///
/// AVX2.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn load_words(words: &[u16; 16]) -> __m256i {
    _mm256_loadu_si256(words.as_ptr() as *const __m256i)
}

/// Sixteen fields; both lanes of `src` must hold the same sixteen bytes.
///
/// # Safety
///
/// AVX2.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn spread16(src: __m256i, f: &Fields) -> __m256i {
    let v = _mm256_mullo_epi16(_mm256_shuffle_epi8(src, load(&f.sel)), load_words(&f.mul));
    _mm256_and_si256(v, load_words(&f.mask))
}

/// The first eight fields only.
///
/// # Safety
///
/// AVX2.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn spread8(src: __m128i, f: &Fields) -> __m128i {
    // Each table is 32 bytes, so its first sixteen are always readable.
    let sel = _mm_loadu_si128(f.sel.as_ptr() as *const __m128i);
    let mul = _mm_loadu_si128(f.mul.as_ptr() as *const __m128i);
    let mask = _mm_loadu_si128(f.mask.as_ptr() as *const __m128i);
    _mm_and_si128(_mm_mullo_epi16(_mm_shuffle_epi8(src, sel), mul), mask)
}

/// Four pixels from their endpoint pairs and weight pairs, as words.
///
/// # Safety
///
/// AVX2.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn lerp(e: __m256i, w: __m256i) -> __m256i {
    _mm256_mulhrs_epi16(_mm256_maddubs_epi16(e, w), _mm256_set1_epi16(512))
}

/// Store rows 0 and 2 from `even` and rows 1 and 3 from `odd`, top to bottom.
///
/// # Safety
///
/// AVX2, and `dst` must be valid for `3 * pitch + 16` bytes.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn store_rows(even: __m256i, odd: __m256i, dst: *mut u8, pitch: usize) {
    _mm_storeu_si128(dst as *mut __m128i, _mm256_castsi256_si128(even));
    _mm_storeu_si128(dst.add(pitch) as *mut __m128i, _mm256_castsi256_si128(odd));
    _mm_storeu_si128(
        dst.add(2 * pitch) as *mut __m128i,
        _mm256_extracti128_si256::<1>(even),
    );
    _mm_storeu_si128(
        dst.add(3 * pitch) as *mut __m128i,
        _mm256_extracti128_si256::<1>(odd),
    );
}

// ------------------------------------------------------------------- mode 6

/// Seven-bit endpoints from bit 7, already in `r0 r1 g0 g1 b0 b1 a0 a1` order.
/// They land in the top seven bits of their lane.
const fn mode6_endpoints() -> Fields {
    let mut f = [(0, 0, 0); 16];
    let mut i = 0;
    while i < 8 {
        f[i as usize] = (7 + 7 * i, 7, 9);
        i += 1;
    }
    fields(f)
}

/// The p-bits at 63 and 64, one per endpoint, right below the endpoint bits.
const fn mode6_pbits() -> Fields {
    let mut f = [(0, 0, 0); 16];
    let mut i = 0;
    while i < 8 {
        f[i as usize] = (63 + i % 2, 1, 8);
        i += 1;
    }
    fields(f)
}

static M6_ENDPOINTS: Fields = mode6_endpoints();
static M6_PBITS: Fields = mode6_pbits();
/// The index goes to the high byte of its lane and the low byte stays zero.
static M6_INDICES: Fields = index_fields(65, 4, 8);

/// Decode one mode 6 block. Returns `false`, writing nothing, if the kernel
/// cannot run; the caller has checked the mode.
#[inline]
pub(in crate::decode) fn mode6(blk: &[u8], out: &mut [u8], pitch: usize) -> bool {
    if !fits(blk, out, pitch) {
        return false;
    }
    // SAFETY: `fits` checked AVX2, the sixteen bytes read and the
    // `3 * pitch + 16` bytes written.
    unsafe { mode6_avx2(blk.as_ptr(), out.as_mut_ptr(), pitch) };
    true
}

/// # Safety
///
/// AVX2, `blk` valid for 16 bytes, `dst` for `3 * pitch + 16`.
#[target_feature(enable = "avx2")]
unsafe fn mode6_avx2(blk: *const u8, dst: *mut u8, pitch: usize) {
    let b = _mm_loadu_si128(blk as *const __m128i);
    let bb = _mm256_broadcastsi128_si256(b);

    let e = _mm_or_si128(spread8(b, &M6_ENDPOINTS), spread8(b, &M6_PBITS));
    let e = _mm_srli_epi16::<8>(e);
    let e = _mm256_broadcastq_epi64(_mm_packus_epi16(e, e));

    // The low byte of every lane indexes weight 0, which is 0, so the lookup
    // leaves `w << 8`. `(w << 8) * 0xff00 >> 16` is `255 * w`, and
    // `255 * w + 64` is the byte pair `(64 - w, w)`.
    let table = _mm256_setr_epi8(
        0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64, 0, 4, 9, 13, 17, 21, 26, 30,
        34, 38, 43, 47, 51, 55, 60, 64,
    );
    let w = _mm256_shuffle_epi8(table, spread16(bb, &M6_INDICES));
    let w = _mm256_mulhi_epu16(w, _mm256_set1_epi16(0xff00u16 as i16));
    let w = _mm256_add_epi16(w, _mm256_set1_epi16(64));

    let p0 = lerp(e, _mm256_shuffle_epi8(w, load(&PIXEL_PAIRS[0])));
    let p1 = lerp(e, _mm256_shuffle_epi8(w, load(&PIXEL_PAIRS[1])));
    let p2 = lerp(e, _mm256_shuffle_epi8(w, load(&PIXEL_PAIRS[2])));
    let p3 = lerp(e, _mm256_shuffle_epi8(w, load(&PIXEL_PAIRS[3])));
    store_rows(
        _mm256_packus_epi16(p0, p1),
        _mm256_packus_epi16(p2, p3),
        dst,
        pitch,
    );
}

#[cfg(test)]
mod tests {
    use super::super::super::bcn;
    use super::*;

    type Decode = fn(&[u8], &mut [u8], usize) -> bool;

    /// `(mode, kernel, scalar decoder)`.
    const MODES: &[(u32, Decode, Decode)] = &[(6, mode6, bcn::bc7_mode6_block)];

    /// `mulhrs` by 512 is the rounding shift over every sum `lerp` can see.
    #[test]
    fn rounding_shift_is_exact() {
        for v in 0..=255 * 64i32 {
            assert_eq!((((v * 512) >> 14) + 1) >> 1, (v + 32) >> 6);
        }
    }

    /// Every kernel against the scalar decoder and the reference, including the
    /// bytes between rows, which must stay untouched.
    #[test]
    fn kernels_match_scalar() {
        if !super::super::has_avx2() {
            eprintln!("AVX2 not available; skipping");
            return;
        }
        for &(mode, kernel, scalar) in MODES {
            let mut state = 0x9e37_79b9_7f4a_7c15u64 ^ u64::from(mode);
            let mut next = move || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state
            };
            for case in 0..60_000u32 {
                let mut v = (u128::from(next()) << 64) | u128::from(next());
                match case {
                    0 => v = 0,
                    1 => v = !0,
                    // One bit alone, then one bit missing: every field edge.
                    2..=129 => v = 1 << (case - 2),
                    130..=257 => v = !(1 << (case - 130)),
                    // Saturated and zero bytes mixed in with random ones.
                    _ if case % 3 == 0 => {
                        let (m, k) = (next(), next());
                        for i in 0..16 {
                            if (m >> i) & 1 == 1 {
                                let byte = if (k >> i) & 1 == 1 { 0xffu128 } else { 0 };
                                v = (v & !(0xff << (8 * i))) | (byte << (8 * i));
                            }
                        }
                    }
                    _ => {}
                }
                // Walk the seven bits above the mode field as well, which hold
                // the partition, rotation or index selector.
                if case >= 258 {
                    v = (v & !(0x7f << (mode + 1))) | (u128::from(case % 128) << (mode + 1));
                }
                let v = ((v >> (mode + 1)) << (mode + 1)) | (1 << mode);
                let blk = v.to_le_bytes();

                const PITCH: usize = 20;
                let mut got = [0xa5u8; 3 * PITCH + 16];
                let mut want = got;
                assert!(kernel(&blk, &mut got, PITCH), "mode {mode}");
                assert!(scalar(&blk, &mut want, PITCH), "mode {mode}");
                assert_eq!(got, want, "mode {mode} case {case} block {blk:02x?}");
                let mut reference = [0u8; 64];
                bcdec_rs::bc7(&blk, &mut reference, 16);
                for row in 0..4 {
                    assert_eq!(
                        got[row * PITCH..row * PITCH + 16],
                        reference[row * 16..row * 16 + 16],
                        "mode {mode} case {case} row {row}"
                    );
                }
            }
        }
    }

    /// Too little room is declined without a write.
    #[test]
    fn short_slices_are_declined() {
        for &(mode, kernel, _) in MODES {
            let mut blk = [0u8; 16];
            blk[0] = 1 << mode;
            let mut out = [0xa5u8; 64];
            assert!(!kernel(&blk, &mut out[..63], 16));
            assert!(!kernel(&blk[..15], &mut out, 16));
            assert!(!kernel(&blk, &mut out, 17));
            assert!(!kernel(&blk, &mut out, usize::MAX));
            assert_eq!(out, [0xa5u8; 64]);
        }
    }
}
