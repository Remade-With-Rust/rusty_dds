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
    _mm256_broadcastsi128_si256, _mm256_castpd_si256, _mm256_castsi256_pd, _mm256_castsi256_si128,
    _mm256_extracti128_si256, _mm256_loadu_si256, _mm256_maddubs_epi16, _mm256_mulhi_epu16,
    _mm256_mulhrs_epi16, _mm256_mullo_epi16, _mm256_or_si256, _mm256_packus_epi16,
    _mm256_permute4x64_epi64, _mm256_permutevar8x32_epi32, _mm256_permutevar_pd, _mm256_set1_epi16,
    _mm256_set1_epi32, _mm256_set1_epi64x, _mm256_setr_epi32, _mm256_setr_epi64x, _mm256_setr_epi8,
    _mm256_shuffle_epi8, _mm256_slli_epi16, _mm256_srli_epi32, _mm256_srli_epi64,
    _mm256_srlv_epi32, _mm256_srlv_epi64, _mm256_unpackhi_epi16, _mm256_unpacklo_epi16,
    _mm_and_si128, _mm_cvtsi32_si128, _mm_cvtsi64_si128, _mm_loadu_si128, _mm_mulhi_epu16,
    _mm_mullo_epi16, _mm_or_si128, _mm_packus_epi16, _mm_shuffle_epi8, _mm_srli_epi16,
    _mm_storeu_si128,
};

use super::super::bcn::{BC7_P2_FIXUP, BC7_P2_SUBSET, BC7_P3_ANCHOR, BC7_P3_SUBSET};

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

// ------------------------------------------------- partitioned modes, shared

/// Weight pairs from indices at the top of their lane, pixels in
/// [`PIXEL_PAIRS`] order.
///
/// `scale` turns the lane into the weight with one high multiply: the format's
/// 3-bit weights are `(i << 13) * 74 >> 16` and its 2-bit ones
/// `(i << 14) * 86 >> 16`. `255 * w + 64` is then the byte pair `(64 - w, w)`.
///
/// # Safety
///
/// AVX2.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn weight_pairs(top: __m256i, scale: i16) -> __m256i {
    let w = _mm256_mulhi_epu16(top, _mm256_set1_epi16(scale));
    _mm256_add_epi16(
        _mm256_mullo_epi16(w, _mm256_set1_epi16(255)),
        _mm256_set1_epi16(64),
    )
}

const SCALE3: i16 = 74;
const SCALE2: i16 = 86;

/// Multiplier that widens a `bits`-wide value at the top of a word to eight
/// bits, its high bits repeated below: `v << (8 - bits) | v >> (2 * bits - 8)`.
const fn widen(bits: u32) -> u16 {
    256 + (256 >> bits)
}

/// Multiplier that turns a lone set bit at `lsb` into 255. Opaque modes feed it
/// their mode bit, which is always set, so the alpha pair needs no constant.
const fn opaque(lsb: u32) -> u16 {
    255 << (16 - lsb)
}

/// Bits of an index stream at or above the gap left by a short index at pixel
/// `anchor`, counted with pixel 0 already short. `x + (x & mask)` doubles those
/// bits, which opens the gap with a zero.
const fn gap(anchor: u8, bits: u32) -> u64 {
    !0 << (bits * anchor as u32 + bits - 2)
}

// ------------------------------------------------------------- modes 1, 3, 7

/// What tells the two-subset modes apart.
struct TwoSubset {
    /// Lanes: subset 0 `r0 r1 g0 g1 b0 b1 a0 a1`, then subset 1.
    endpoints: Fields,
    /// The p-bit right below each endpoint, or the mode bit for opaque alpha.
    pbits: Fields,
    widen: [u16; 16],
    partition_at: u32,
    /// First index bit, counted from bit 64.
    indices_at: u32,
    indices: Fields,
    gaps: [u64; 64],
    scale: i16,
}

/// `first` is the first endpoint bit, `width` the stored bits per channel,
/// `pbit_at` the p-bit of each of the four endpoints.
#[allow(clippy::too_many_arguments)]
const fn two_subset(
    mode: u32,
    first: u32,
    width: u32,
    channels: u32,
    pbit_at: [u32; 4],
    partition_at: u32,
    indices_at: u32,
    bits: u32,
) -> TwoSubset {
    let mut e = [(0, 0, 0); 16];
    let mut p = [(0, 0, 0); 16];
    let mut w = [widen(width + 1); 16];
    let mut i = 0;
    while i < 16 {
        let (endpoint, channel) = (i / 8 * 2 + i % 2, i % 8 / 2);
        let lane = i as usize;
        if channel < channels {
            e[lane] = (first + width * (4 * channel + endpoint), width, 16 - width);
            p[lane] = (pbit_at[endpoint as usize], 1, 15 - width);
        } else {
            p[lane] = (mode, 1, 15 - width);
            w[lane] = opaque(15 - width);
        }
        i += 1;
    }
    let mut gaps = [0; 64];
    let mut k = 0;
    while k < 64 {
        gaps[k] = gap(BC7_P2_FIXUP[k], bits);
        k += 1;
    }
    TwoSubset {
        endpoints: fields(e),
        pbits: fields(p),
        widen: w,
        partition_at,
        indices_at,
        indices: index_fields(0, bits, 16 - bits),
        gaps,
        scale: if bits == 3 { SCALE3 } else { SCALE2 },
    }
}

static M1: TwoSubset = two_subset(1, 8, 6, 3, [80, 80, 81, 81], 2, 18, 3);
static M3: TwoSubset = two_subset(3, 10, 7, 3, [94, 95, 96, 97], 4, 34, 2);
static M7: TwoSubset = two_subset(7, 14, 5, 4, [94, 95, 96, 97], 8, 34, 2);

/// Decode one mode 1 block; the contract is [`mode6`]'s.
#[inline]
pub(in crate::decode) fn mode1(blk: &[u8], out: &mut [u8], pitch: usize) -> bool {
    if !fits(blk, out, pitch) {
        return false;
    }
    // SAFETY: as `mode6`.
    unsafe { mode1_avx2(blk.as_ptr(), out.as_mut_ptr(), pitch) };
    true
}

/// Decode one mode 3 block; the contract is [`mode6`]'s.
#[inline]
pub(in crate::decode) fn mode3(blk: &[u8], out: &mut [u8], pitch: usize) -> bool {
    if !fits(blk, out, pitch) {
        return false;
    }
    // SAFETY: as `mode6`.
    unsafe { mode3_avx2(blk.as_ptr(), out.as_mut_ptr(), pitch) };
    true
}

/// Decode one mode 7 block; the contract is [`mode6`]'s.
#[inline]
pub(in crate::decode) fn mode7(blk: &[u8], out: &mut [u8], pitch: usize) -> bool {
    if !fits(blk, out, pitch) {
        return false;
    }
    // SAFETY: as `mode6`.
    unsafe { mode7_avx2(blk.as_ptr(), out.as_mut_ptr(), pitch) };
    true
}

/// # Safety
///
/// As [`mode6_avx2`].
#[target_feature(enable = "avx2")]
unsafe fn mode1_avx2(blk: *const u8, dst: *mut u8, pitch: usize) {
    two_subset_avx2(blk, dst, pitch, &M1);
}

/// # Safety
///
/// As [`mode6_avx2`].
#[target_feature(enable = "avx2")]
unsafe fn mode3_avx2(blk: *const u8, dst: *mut u8, pitch: usize) {
    two_subset_avx2(blk, dst, pitch, &M3);
}

/// # Safety
///
/// As [`mode6_avx2`].
#[target_feature(enable = "avx2")]
unsafe fn mode7_avx2(blk: *const u8, dst: *mut u8, pitch: usize) {
    two_subset_avx2(blk, dst, pitch, &M7);
}

/// # Safety
///
/// As [`mode6_avx2`].
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn two_subset_avx2(blk: *const u8, dst: *mut u8, pitch: usize, t: &TwoSubset) {
    let bb = _mm256_broadcastsi128_si256(_mm_loadu_si128(blk as *const __m128i));
    let lo = (blk as *const u32).read_unaligned();
    let hi = (blk.add(8) as *const u64).read_unaligned();
    let partition = ((lo >> t.partition_at) & 63) as usize;

    // Both lanes end up as subset 0's four pairs, then subset 1's.
    let e = _mm256_or_si256(spread16(bb, &t.endpoints), spread16(bb, &t.pbits));
    let e = _mm256_mulhi_epu16(e, load_words(&t.widen));
    let e = _mm256_permute4x64_epi64::<0b10_00_10_00>(_mm256_packus_epi16(e, e));
    let e = _mm256_castsi256_pd(e);

    let x = hi >> t.indices_at;
    let x = x + (x & t.gaps[partition]);
    let x = _mm256_broadcastq_epi64(_mm_cvtsi64_si128(x as i64));
    let w = weight_pairs(spread16(x, &t.indices), t.scale);

    // `permutevar_pd` picks the lane's low or high half by bit 1 of each
    // control. The four controls hold pixels 0, 1, 8 and 9 there, and two bits
    // up are pixels 2, 3, 10 and 11.
    let s = _mm_cvtsi32_si128(i32::from(BC7_P2_SUBSET[partition]) << 1);
    let s0 = _mm256_srlv_epi64(_mm256_broadcastq_epi64(s), _mm256_setr_epi64x(0, 1, 8, 9));
    let s1 = _mm256_srli_epi64::<2>(s0);
    let s2 = _mm256_srli_epi64::<4>(s0);
    let s3 = _mm256_srli_epi64::<6>(s0);

    let e0 = _mm256_castpd_si256(_mm256_permutevar_pd(e, s0));
    let e1 = _mm256_castpd_si256(_mm256_permutevar_pd(e, s1));
    let e2 = _mm256_castpd_si256(_mm256_permutevar_pd(e, s2));
    let e3 = _mm256_castpd_si256(_mm256_permutevar_pd(e, s3));
    let p0 = lerp(e0, _mm256_shuffle_epi8(w, load(&PIXEL_PAIRS[0])));
    let p1 = lerp(e1, _mm256_shuffle_epi8(w, load(&PIXEL_PAIRS[1])));
    let p2 = lerp(e2, _mm256_shuffle_epi8(w, load(&PIXEL_PAIRS[2])));
    let p3 = lerp(e3, _mm256_shuffle_epi8(w, load(&PIXEL_PAIRS[3])));
    store_rows(
        _mm256_packus_epi16(p0, p1),
        _mm256_packus_epi16(p2, p3),
        dst,
        pitch,
    );
}

// ---------------------------------------------------------------- modes 0, 2

/// One endpoint of each pair (`half` 0 or 1) in the word lanes of the
/// three-subset layout: dwords 0-2 are each subset's `r g`, dwords 4-6 its
/// `b a`. `pbit_at` is the first of the six p-bits, or 0 for none.
const fn three_subset_lanes(
    half: u32,
    mode: u32,
    first: u32,
    width: u32,
    pbit_at: u32,
) -> (Fields, Fields, [u16; 16]) {
    let bits = if pbit_at == 0 { width } else { width + 1 };
    let mut e = [(0, 0, 0); 16];
    let mut p = [(0, 0, 0); 16];
    let mut w = [widen(bits); 16];
    let mut i = 0;
    while i < 16 {
        let (subset, channel) = (i / 2 % 4, i % 2 + i / 8 * 2);
        let lane = i as usize;
        if subset < 3 && channel < 3 {
            let endpoint = 2 * subset + half;
            e[lane] = (first + width * (6 * channel + endpoint), width, 16 - width);
            if pbit_at != 0 {
                p[lane] = (pbit_at + endpoint, 1, 15 - width);
            }
        } else if subset < 3 {
            e[lane] = (mode, 1, 16 - width);
            w[lane] = opaque(16 - width);
        }
        i += 1;
    }
    (fields(e), fields(p), w)
}

static M0_LANES: [(Fields, Fields, [u16; 16]); 2] = [
    three_subset_lanes(0, 0, 5, 4, 77),
    three_subset_lanes(1, 0, 5, 4, 77),
];
static M2_LANES: [(Fields, Fields, [u16; 16]); 2] = [
    three_subset_lanes(0, 2, 9, 5, 0),
    three_subset_lanes(1, 2, 9, 5, 0),
];
static M0_INDICES: Fields = index_fields(0, 3, 13);
static M2_INDICES: Fields = index_fields(0, 2, 14);

/// Both gaps of each partition, the lower anchor first so the second mask
/// counts from a stream that already has the first one.
const fn three_subset_gaps(bits: u32) -> [[u64; 2]; 64] {
    let mut t = [[0; 2]; 64];
    let mut k = 0;
    while k < 64 {
        let [a, b] = BC7_P3_ANCHOR[k];
        let (low, high) = if a < b { (a, b) } else { (b, a) };
        t[k] = [gap(low, bits), gap(high, bits)];
        k += 1;
    }
    t
}

static GAPS3: [[u64; 2]; 64] = three_subset_gaps(3);
static GAPS2: [[u64; 2]; 64] = three_subset_gaps(2);

/// Decode one mode 0 block; the contract is [`mode6`]'s.
#[inline]
pub(in crate::decode) fn mode0(blk: &[u8], out: &mut [u8], pitch: usize) -> bool {
    if !fits(blk, out, pitch) {
        return false;
    }
    // SAFETY: as `mode6`.
    unsafe { mode0_avx2(blk.as_ptr(), out.as_mut_ptr(), pitch) };
    true
}

/// Decode one mode 2 block; the contract is [`mode6`]'s.
#[inline]
pub(in crate::decode) fn mode2(blk: &[u8], out: &mut [u8], pitch: usize) -> bool {
    if !fits(blk, out, pitch) {
        return false;
    }
    // SAFETY: as `mode6`.
    unsafe { mode2_avx2(blk.as_ptr(), out.as_mut_ptr(), pitch) };
    true
}

/// # Safety
///
/// As [`mode6_avx2`].
#[target_feature(enable = "avx2")]
unsafe fn mode0_avx2(blk: *const u8, dst: *mut u8, pitch: usize) {
    let bb = _mm256_broadcastsi128_si256(_mm_loadu_si128(blk as *const __m128i));
    let hi = (blk.add(8) as *const u64).read_unaligned();
    let partition = ((*blk >> 1) & 15) as usize;
    let [(f0, p0, w0), (f1, p1, w1)] = &M0_LANES;
    let e0 = _mm256_or_si256(spread16(bb, f0), spread16(bb, p0));
    let e1 = _mm256_or_si256(spread16(bb, f1), spread16(bb, p1));
    let e0 = _mm256_mulhi_epu16(e0, load_words(w0));
    let e1 = _mm256_mulhi_epu16(e1, load_words(w1));
    let x = hi >> 19;
    let x = x + (x & GAPS3[partition][0]);
    let x = x + (x & GAPS3[partition][1]);
    let x = _mm256_broadcastq_epi64(_mm_cvtsi64_si128(x as i64));
    let w = weight_pairs(spread16(x, &M0_INDICES), SCALE3);
    three_subset_avx2(e0, e1, w, partition, dst, pitch);
}

/// # Safety
///
/// As [`mode6_avx2`].
#[target_feature(enable = "avx2")]
unsafe fn mode2_avx2(blk: *const u8, dst: *mut u8, pitch: usize) {
    let bb = _mm256_broadcastsi128_si256(_mm_loadu_si128(blk as *const __m128i));
    let hi = (blk.add(8) as *const u64).read_unaligned();
    let partition = (((blk as *const u16).read_unaligned() >> 3) & 63) as usize;
    let [(f0, _, w0), (f1, _, w1)] = &M2_LANES;
    let e0 = _mm256_mulhi_epu16(spread16(bb, f0), load_words(w0));
    let e1 = _mm256_mulhi_epu16(spread16(bb, f1), load_words(w1));
    let x = hi >> 35;
    let x = x + (x & GAPS2[partition][0]);
    let x = x + (x & GAPS2[partition][1]);
    let x = _mm256_broadcastq_epi64(_mm_cvtsi64_si128(x as i64));
    let w = weight_pairs(spread16(x, &M2_INDICES), SCALE2);
    three_subset_avx2(e0, e1, w, partition, dst, pitch);
}

/// Pick, interpolate and store sixteen pixels. `e0` and `e1` hold bytes in
/// words, in [`three_subset_lanes`] order.
///
/// # Safety
///
/// AVX2, and `dst` must be valid for `3 * pitch + 16` bytes.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn three_subset_avx2(
    e0: __m256i,
    e1: __m256i,
    w: __m256i,
    partition: usize,
    dst: *mut u8,
    pitch: usize,
) {
    let e = _mm256_or_si256(e0, _mm256_slli_epi16::<8>(e1));

    // `permutevar8x32` reads three bits per dword: the pixel's subset, then
    // which half of its pairs. The eight controls are pixels 0, 1, 8 and 9
    // twice over, and four bits up are pixels 2, 3, 10 and 11.
    let s = _mm256_set1_epi32(BC7_P3_SUBSET[partition] as i32);
    let s = _mm256_srlv_epi32(s, _mm256_setr_epi32(0, 0, 2, 2, 16, 16, 18, 18));
    let s = _mm256_and_si256(s, _mm256_set1_epi32(0x3333_3333));
    let s0 = _mm256_or_si256(s, _mm256_set1_epi64x(0x4444_4444_0000_0000));
    let s1 = _mm256_srli_epi32::<4>(s0);
    let s2 = _mm256_srli_epi32::<8>(s0);
    let s3 = _mm256_srli_epi32::<12>(s0);

    let e0 = _mm256_permutevar8x32_epi32(e, s0);
    let e1 = _mm256_permutevar8x32_epi32(e, s1);
    let e2 = _mm256_permutevar8x32_epi32(e, s2);
    let e3 = _mm256_permutevar8x32_epi32(e, s3);
    let p0 = lerp(e0, _mm256_shuffle_epi8(w, load(&PIXEL_PAIRS[0])));
    let p1 = lerp(e1, _mm256_shuffle_epi8(w, load(&PIXEL_PAIRS[1])));
    let p2 = lerp(e2, _mm256_shuffle_epi8(w, load(&PIXEL_PAIRS[2])));
    let p3 = lerp(e3, _mm256_shuffle_epi8(w, load(&PIXEL_PAIRS[3])));
    store_rows(
        _mm256_packus_epi16(p0, p1),
        _mm256_packus_epi16(p2, p3),
        dst,
        pitch,
    );
}

// ---------------------------------------------------------------- modes 4, 5

/// Colour pairs then the alpha pair, `r0 r1 g0 g1 b0 b1 a0 a1`, each at the top
/// of its lane, with the multipliers that widen them to eight bits.
const fn dual_endpoints(
    colour_at: u32,
    colour_bits: u32,
    alpha_at: u32,
    alpha_bits: u32,
) -> (Fields, [u16; 8]) {
    let mut f = [(0, 0, 0); 16];
    let mut w = [widen(colour_bits); 8];
    let mut i = 0;
    while i < 6 {
        f[i as usize] = (colour_at + colour_bits * i, colour_bits, 16 - colour_bits);
        i += 1;
    }
    f[6] = (alpha_at, alpha_bits, 16 - alpha_bits);
    f[7] = (alpha_at + alpha_bits, alpha_bits, 16 - alpha_bits);
    w[6] = widen(alpha_bits);
    w[7] = widen(alpha_bits);
    (fields(f), w)
}

static M4_ENDPOINTS: (Fields, [u16; 8]) = dual_endpoints(8, 5, 38, 6);
static M4_INDICES2: Fields = index_fields(50, 2, 14);
static M4_INDICES3: Fields = index_fields(81, 3, 13);
static M5_ENDPOINTS: (Fields, [u16; 8]) = dual_endpoints(8, 7, 50, 8);
static M5_COLOUR: Fields = index_fields(66, 2, 14);
static M5_ALPHA: Fields = index_fields(97, 2, 14);

/// `vpshufb` controls giving two pixels their colour pair in channels 0-2 and
/// their alpha pair in channel 3, from the two weight sets interleaved. The
/// second half is for the index-selection bit, which swaps the sets' roles.
const fn dual_pairs() -> [[[u8; 32]; 2]; 2] {
    let mut t = [[[0u8; 32]; 2]; 2];
    let mut i = 0;
    while i < 128 {
        let (swap, reg, byte) = (i / 64, i / 32 % 2, i % 32);
        let pixel = 2 * reg + byte % 16 / 8;
        let alpha = (byte % 8 / 2 == 3) as usize;
        t[swap][reg][byte] = (4 * pixel + 2 * (alpha ^ swap) + byte % 2) as u8;
        i += 1;
    }
    t
}

static DUAL_PAIRS: [[[u8; 32]; 2]; 2] = dual_pairs();

/// Byte shuffles for the rotation field: alpha trades places with one colour
/// channel, in every pixel.
const fn rotations() -> [[u8; 32]; 4] {
    let mut t = [[0u8; 32]; 4];
    let mut i = 0;
    while i < 128 {
        let (rotation, byte) = (i / 32, i % 32);
        let channel = byte % 4;
        let from = if rotation == 0 {
            channel
        } else if channel == 3 {
            rotation - 1
        } else if channel == rotation - 1 {
            3
        } else {
            channel
        };
        t[rotation][byte] = (byte % 16 / 4 * 4 + from) as u8;
        i += 1;
    }
    t
}

static ROTATIONS: [[u8; 32]; 4] = rotations();

/// Decode one mode 4 block; the contract is [`mode6`]'s.
#[inline]
pub(in crate::decode) fn mode4(blk: &[u8], out: &mut [u8], pitch: usize) -> bool {
    if !fits(blk, out, pitch) {
        return false;
    }
    // SAFETY: as `mode6`.
    unsafe { mode4_avx2(blk.as_ptr(), out.as_mut_ptr(), pitch) };
    true
}

/// Decode one mode 5 block; the contract is [`mode6`]'s.
#[inline]
pub(in crate::decode) fn mode5(blk: &[u8], out: &mut [u8], pitch: usize) -> bool {
    if !fits(blk, out, pitch) {
        return false;
    }
    // SAFETY: as `mode6`.
    unsafe { mode5_avx2(blk.as_ptr(), out.as_mut_ptr(), pitch) };
    true
}

/// # Safety
///
/// As [`mode6_avx2`].
#[target_feature(enable = "avx2")]
unsafe fn mode4_avx2(blk: *const u8, dst: *mut u8, pitch: usize) {
    let b = _mm_loadu_si128(blk as *const __m128i);
    let bb = _mm256_broadcastsi128_si256(b);
    let head = *blk as usize;
    let w2 = weight_pairs(spread16(bb, &M4_INDICES2), SCALE2);
    let w3 = weight_pairs(spread16(bb, &M4_INDICES3), SCALE3);
    let (pairs, rotation) = (&DUAL_PAIRS[head >> 7], &ROTATIONS[(head >> 5) & 3]);
    dual_avx2(b, &M4_ENDPOINTS, w2, w3, pairs, rotation, dst, pitch);
}

/// # Safety
///
/// As [`mode6_avx2`].
#[target_feature(enable = "avx2")]
unsafe fn mode5_avx2(blk: *const u8, dst: *mut u8, pitch: usize) {
    let b = _mm_loadu_si128(blk as *const __m128i);
    let bb = _mm256_broadcastsi128_si256(b);
    let colour = weight_pairs(spread16(bb, &M5_COLOUR), SCALE2);
    let alpha = weight_pairs(spread16(bb, &M5_ALPHA), SCALE2);
    let (pairs, rotation) = (&DUAL_PAIRS[0], &ROTATIONS[*blk as usize >> 6]);
    dual_avx2(b, &M5_ENDPOINTS, colour, alpha, pairs, rotation, dst, pitch);
}

/// Interpolate one endpoint pair per channel with two weight sets, then rotate
/// the finished bytes. Rotating last is the same as permuting the endpoints and
/// weights together first, as each output byte still comes from one channel.
///
/// # Safety
///
/// AVX2, and `dst` must be valid for `3 * pitch + 16` bytes.
#[inline]
#[target_feature(enable = "avx2")]
#[allow(clippy::too_many_arguments)]
unsafe fn dual_avx2(
    b: __m128i,
    (endpoints, widen): &(Fields, [u16; 8]),
    wa: __m256i,
    wb: __m256i,
    pairs: &[[u8; 32]; 2],
    rotation: &[u8; 32],
    dst: *mut u8,
    pitch: usize,
) {
    let widen = _mm_loadu_si128(widen.as_ptr() as *const __m128i);
    let e = _mm_mulhi_epu16(spread8(b, endpoints), widen);
    let e = _mm256_broadcastq_epi64(_mm_packus_epi16(e, e));

    // Pixels 0-3 and 8-11, then 4-7 and 12-15, both sets side by side.
    let top = _mm256_unpacklo_epi16(wa, wb);
    let bottom = _mm256_unpackhi_epi16(wa, wb);
    let (c0, c1) = (load(&pairs[0]), load(&pairs[1]));
    let p0 = lerp(e, _mm256_shuffle_epi8(top, c0));
    let p1 = lerp(e, _mm256_shuffle_epi8(top, c1));
    let p2 = lerp(e, _mm256_shuffle_epi8(bottom, c0));
    let p3 = lerp(e, _mm256_shuffle_epi8(bottom, c1));
    let rotation = load(rotation);
    store_rows(
        _mm256_shuffle_epi8(_mm256_packus_epi16(p0, p1), rotation),
        _mm256_shuffle_epi8(_mm256_packus_epi16(p2, p3), rotation),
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
    const MODES: &[(u32, Decode, Decode)] = &[
        (0, mode0, bcn::bc7_mode0_block),
        (1, mode1, bcn::bc7_mode1_block),
        (2, mode2, bcn::bc7_mode2_block),
        (3, mode3, bcn::bc7_mode3_block),
        (4, mode4, bcn::bc7_mode4_block),
        (5, mode5, bcn::bc7_mode5_block),
        (6, mode6, bcn::bc7_mode6_block),
        (7, mode7, bcn::bc7_mode7_block),
    ];

    /// `mulhrs` by 512 is the rounding shift over every sum `lerp` can see.
    #[test]
    fn rounding_shift_is_exact() {
        for v in 0..=255 * 64i32 {
            assert_eq!((((v * 512) >> 14) + 1) >> 1, (v + 32) >> 6);
        }
    }

    /// The widening multiply replicates the high bits, and the weight scales
    /// reproduce the format's weight tables.
    #[test]
    fn multipliers_are_exact() {
        for bits in 4..=8u32 {
            for v in 0..1u32 << bits {
                let top = v << (16 - bits);
                let want = (v << (8 - bits)) | (v << 4 >> (2 * bits - 4));
                assert_eq!((top * u32::from(widen(bits))) >> 16, want, "{bits} {v}");
            }
        }
        for lsb in 8..16 {
            assert_eq!((u32::from(opaque(lsb)) << lsb) >> 16, 255);
        }
        for (i, w) in [0, 9, 18, 27, 37, 46, 55, 64].into_iter().enumerate() {
            assert_eq!((((i as i32) << 13) * i32::from(SCALE3)) >> 16, w);
        }
        for (i, w) in [0, 21, 43, 64].into_iter().enumerate() {
            assert_eq!((((i as i32) << 14) * i32::from(SCALE2)) >> 16, w);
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
