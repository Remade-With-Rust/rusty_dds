//! AVX2 twins of the `f32` decode loops in [`super::float`] (x86_64).
//!
//! Every kernel takes a whole run of pixels, so a surface pays one feature
//! check and one call. The scalar loops stay as the fallback and as the oracle
//! the tests compare against. Nothing here uses FMA: a fused multiply-add
//! rounds once where the scalar code rounds twice.

use super::bc6h::half_to_f32;
use super::float::{PlainFormat, N16_C0, N16_C1};
use super::simd::{has_avx2, has_f16c};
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

// ---- uncompressed rows ----------------------------------------------------

/// How the stored values of a [`dense`] run become `f32`.
const HALF: u8 = 0;
const FLOAT: u8 = 1;
const UN8: u8 = 2;
const SN8: u8 = 3;
const UN16: u8 = 4;
const SN16: u8 = 5;

const fn value_bytes(kind: u8) -> usize {
    match kind {
        UN8 | SN8 => 1,
        HALF | UN16 | SN16 => 2,
        _ => 4,
    }
}

/// Eight consecutive stored values, by the same operations as the scalar
/// `n8`, `n16`, `sn8` and `sn16`. SNORM clamps after the divide instead of
/// before it: only the most negative code is below -1, and both give -1.0.
///
/// # Safety
///
/// AVX2 and F16C, and `p` readable for eight values.
#[inline]
#[target_feature(enable = "avx2,f16c")]
unsafe fn load8<const KIND: u8>(p: *const u8) -> __m256 {
    match KIND {
        HALF => _mm256_cvtph_ps(_mm_loadu_si128(p.cast())),
        UN8 => {
            let v = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(_mm_loadl_epi64(p.cast())));
            _mm256_mul_ps(_mm256_mul_ps(v, _mm256_set1_ps(3.0)), _mm256_set1_ps(K8))
        }
        SN8 => {
            let v = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(p.cast())));
            let v = _mm256_div_ps(v, _mm256_set1_ps(127.0));
            _mm256_max_ps(v, _mm256_set1_ps(-1.0))
        }
        UN16 => {
            let v = _mm256_cvtepi32_ps(_mm256_cvtepu16_epi32(_mm_loadu_si128(p.cast())));
            _mm256_add_ps(
                _mm256_mul_ps(v, _mm256_set1_ps(N16_C0)),
                _mm256_mul_ps(v, _mm256_set1_ps(N16_C1)),
            )
        }
        SN16 => {
            let v = _mm256_cvtepi32_ps(_mm256_cvtepi16_epi32(_mm_loadu_si128(p.cast())));
            let v = _mm256_div_ps(v, _mm256_set1_ps(32767.0));
            _mm256_max_ps(v, _mm256_set1_ps(-1.0))
        }
        _ => _mm256_loadu_ps(p.cast()),
    }
}

/// `vcvtph2ps` sets the quiet bit of a signalling NaN and
/// [`half_to_f32`] keeps the stored bits; on every other input they agree. So
/// a group that holds any NaN is redone here.
#[cold]
#[inline(never)]
fn halves_exact(h: &[u16; 16]) -> [f32; 16] {
    h.map(half_to_f32)
}

/// Is any of the sixteen lanes a NaN?
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn any_nan(a: __m256, b: __m256) -> bool {
    let u = _mm256_cmp_ps::<_CMP_UNORD_Q>(a, b);
    _mm256_testz_ps(u, u) == 0
}

/// Sixteen stored values to `16 / CH` RGBA pixels.
///
/// # Safety
///
/// AVX2 and F16C, `p` readable for sixteen values, `d` writable for `16 / CH`
/// pixels.
#[inline]
#[target_feature(enable = "avx2,f16c")]
unsafe fn dense_group<const KIND: u8, const CH: usize, const GREY: bool>(
    p: *const u8,
    d: *mut f32,
) {
    let mut a = load8::<KIND>(p);
    let mut b = load8::<KIND>(p.add(8 * value_bytes(KIND)));
    if KIND == HALF && any_nan(a, b) {
        let v = halves_exact(&p.cast::<[u16; 16]>().read_unaligned());
        a = _mm256_loadu_ps(v.as_ptr());
        b = _mm256_loadu_ps(v.as_ptr().add(8));
    }
    match CH {
        1 => {
            let order = _mm256_setr_epi32(0, 2, 4, 6, 1, 3, 5, 7);
            let a = _mm256_permutevar8x32_ps(a, order);
            let b = _mm256_permutevar8x32_ps(b, order);
            if GREY {
                store_grey(a, d, d.add(16));
                store_grey(b, d.add(32), d.add(48));
            } else {
                store_rg(a, _mm256_setzero_ps(), d, d.add(16));
                store_rg(b, _mm256_setzero_ps(), d.add(32), d.add(48));
            }
        }
        2 => {
            let ba = _mm256_castps_pd(blue_alpha());
            // Pairs 0, 2 | 1, 3, so the in-lane unpacks emit neighbours.
            let a = _mm256_permute4x64_pd::<0b11_01_10_00>(_mm256_castps_pd(a));
            let b = _mm256_permute4x64_pd::<0b11_01_10_00>(_mm256_castps_pd(b));
            _mm256_storeu_ps(d, _mm256_castpd_ps(_mm256_unpacklo_pd(a, ba)));
            _mm256_storeu_ps(d.add(8), _mm256_castpd_ps(_mm256_unpackhi_pd(a, ba)));
            _mm256_storeu_ps(d.add(16), _mm256_castpd_ps(_mm256_unpacklo_pd(b, ba)));
            _mm256_storeu_ps(d.add(24), _mm256_castpd_ps(_mm256_unpackhi_pd(b, ba)));
        }
        _ => {
            _mm256_storeu_ps(d, a);
            _mm256_storeu_ps(d.add(8), b);
        }
    }
}

/// `n` pixels of `CH` stored values each. The last group may overlap the one
/// before it: a pixel depends only on its own source bytes, so writing it twice
/// writes the same value.
///
/// # Safety
///
/// AVX2 and F16C, `n >= 16 / CH`, `src` and `dst` valid for `n` pixels.
#[target_feature(enable = "avx2,f16c")]
unsafe fn dense<const KIND: u8, const CH: usize, const GREY: bool>(
    src: *const u8,
    n: usize,
    dst: *mut f32,
) {
    let step = 16 / CH;
    let bpp = CH * value_bytes(KIND);
    let mut i = 0;
    while i < n {
        i = i.min(n - step);
        dense_group::<KIND, CH, GREY>(src.add(i * bpp), dst.add(i * 4));
        i += step;
    }
}

/// R32G32B32 to RGBA, two pixels at a time; returns how many were written. The
/// second load reads four bytes past its pixel, so the run stops one short.
///
/// # Safety
///
/// AVX2, `src` and `dst` valid for `n` pixels.
#[target_feature(enable = "avx2")]
unsafe fn rgb32f(src: *const u8, n: usize, dst: *mut f32) -> usize {
    let one = _mm256_set1_ps(1.0);
    let mut i = 0;
    while i + 3 <= n {
        let p = src.add(i * 12).cast::<f32>();
        let v = _mm256_castps128_ps256(_mm_loadu_ps(p));
        let v = _mm256_insertf128_ps::<1>(v, _mm_loadu_ps(p.add(3)));
        _mm256_storeu_ps(dst.add(i * 4), _mm256_blend_ps::<0x88>(v, one));
        i += 2;
    }
    i
}

/// R11G11B10F, four pixels at a time, overlapping at the end like [`dense`].
///
/// A small float is a half with its mantissa left-aligned and no sign. Each
/// channel gets a 16-bit lane holding the two bytes it spans; the multiply moves
/// its top bit to bit 15 and the shift to bit 14, and the mask drops what came
/// along from the channel below.
///
/// # Safety
///
/// AVX2 and F16C, `n >= 4`, `src` and `dst` valid for `n` pixels.
#[target_feature(enable = "avx2,f16c")]
unsafe fn rg11b10f(src: *const u8, n: usize, dst: *mut f32) {
    let sel = _mm256_setr_epi8(
        0, 1, 1, 2, 2, 3, -1, -1, 4, 5, 5, 6, 6, 7, -1, -1, //
        8, 9, 9, 10, 10, 11, -1, -1, 12, 13, 13, 14, 14, 15, -1, -1,
    );
    // Per pixel, lowest lane first: red, green, blue, alpha.
    let mul = _mm256_set1_epi64x(0x0000_0001_0004_0020);
    let mask = _mm256_set1_epi64x(0x0000_7fe0_7ff0_7ff0);
    let alpha = _mm256_set1_epi64x(0x3c00_0000_0000_0000);
    let mut i = 0;
    while i < n {
        i = i.min(n - 4);
        let v = _mm256_broadcastsi128_si256(_mm_loadu_si128(src.add(i * 4).cast()));
        let v = _mm256_mullo_epi16(_mm256_shuffle_epi8(v, sel), mul);
        let v = _mm256_and_si256(_mm256_srli_epi16::<1>(v), mask);
        let v = _mm256_or_si256(v, alpha);
        let mut a = _mm256_cvtph_ps(_mm256_castsi256_si128(v));
        let mut b = _mm256_cvtph_ps(_mm256_extracti128_si256::<1>(v));
        if any_nan(a, b) {
            let mut h = [0u16; 16];
            _mm256_storeu_si256(h.as_mut_ptr().cast(), v);
            let v = halves_exact(&h);
            a = _mm256_loadu_ps(v.as_ptr());
            b = _mm256_loadu_ps(v.as_ptr().add(8));
        }
        let d = dst.add(i * 4);
        _mm256_storeu_ps(d, a);
        _mm256_storeu_ps(d.add(8), b);
        i += 4;
    }
}

// ---- packed UNORM rows ----------------------------------------------------

/// A UNORM layout whose channels are bit fields or reordered bytes.
///
/// Each output lane picks the bytes its field lies in, keeps the field where it
/// is (`and`) and multiplies twice. A field left `s` bits up is the value times
/// `2^s` and `k1` carries the `2^-s`; a power of two moves only the exponent, so
/// the one rounding is that of `n8`, `n10`, `n6`, `n5` and `n4`.
struct Packed {
    /// Byte selectors for pixels 0 to 3, sixteen each.
    sel: [i8; 64],
    and: [u32; 4],
    k0: [f32; 4],
    k1: [f32; 4],
}

/// Selector entry for a zero byte.
const Z: i8 = -1;
/// Selector entry for byte 15 of the source register, which the `OPAQUE` runs
/// set to 255: no layout that needs it stores anything there. It widens to
/// exactly 1.0 like any other byte.
const FF: i8 = 64;

/// One pixel's selector, offset for each of four pixels of `bpp` bytes.
const fn sel4(px: [i8; 16], bpp: i8) -> [i8; 64] {
    let mut out = [Z; 64];
    let mut i = 0;
    while i < 64 {
        out[i] = match px[i % 16] {
            Z => Z,
            FF => 15,
            v => v + (i / 16) as i8 * bpp,
        };
        i += 1;
    }
    out
}

/// Four whole-byte channels, by source byte.
const fn sel_bytes(r: i8, g: i8, b: i8, a: i8, bpp: i8) -> [i8; 64] {
    sel4([r, Z, Z, Z, g, Z, Z, Z, b, Z, Z, Z, a, Z, Z, Z], bpp)
}

/// A 16-bit word in the three colour lanes, `a0`/`a1` in the alpha lane.
const fn sel_word(a0: i8, a1: i8) -> [i8; 64] {
    sel4([0, 1, Z, Z, 0, 1, Z, Z, 0, 1, Z, Z, a0, a1, Z, Z], 2)
}

const K8: f32 = 1.0 / 765.0;
const K10: f32 = 1.0 / (1023.0 * 85.0);
const K6: f32 = 1.0 / (63.0 * 5.0);
const K5: f32 = 1.0 / (31.0 * 3.0);
const K4: f32 = 1.0 / (15.0 * 3.0);

const fn bytes8(sel: [i8; 64]) -> Packed {
    Packed {
        sel,
        and: [0xff; 4],
        k0: [3.0; 4],
        k1: [K8; 4],
    }
}

static BGRA8: Packed = bytes8(sel_bytes(2, 1, 0, 3, 4));
static BGRX8: Packed = bytes8(sel_bytes(2, 1, 0, FF, 4));
static RGBX8: Packed = bytes8(sel_bytes(0, 1, 2, FF, 4));
static BGR8: Packed = bytes8(sel_bytes(2, 1, 0, FF, 3));
static A8: Packed = bytes8(sel_bytes(Z, Z, Z, 0, 1));
static A8L8: Packed = bytes8(sel_bytes(0, 0, 0, 1, 2));

// The ten-bit fields end at bit 29, so the signed conversion sees no sign bit;
// the two alpha bits would, hence their byte on its own.
static RGB10A2: Packed = Packed {
    sel: sel4([0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3, 3, Z, Z, Z], 4),
    and: [0x3ff, 0x3ff << 10, 0x3ff << 20, 0xc0],
    k0: [85.0, 85.0, 85.0, 1.0],
    k1: [K10, K10 / 1024.0, K10 / 1048576.0, 1.0 / 3.0 / 64.0],
};
static BGR10A2: Packed = Packed {
    sel: sel4([0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3, 3, Z, Z, Z], 4),
    and: [0x3ff << 20, 0x3ff << 10, 0x3ff, 0xc0],
    k0: [85.0, 85.0, 85.0, 1.0],
    k1: [K10 / 1048576.0, K10 / 1024.0, K10, 1.0 / 3.0 / 64.0],
};
static B5G6R5: Packed = Packed {
    sel: sel_word(FF, Z),
    and: [0xf800, 0x07e0, 0x001f, 0xff],
    k0: [3.0, 5.0, 3.0, 3.0],
    k1: [K5 / 2048.0, K6 / 32.0, K5, K8],
};
static B5G5R5A1: Packed = Packed {
    sel: sel_word(0, 1),
    and: [0x7c00, 0x03e0, 0x001f, 0x8000],
    k0: [3.0, 3.0, 3.0, 1.0],
    k1: [K5 / 1024.0, K5 / 32.0, K5, 1.0 / 32768.0],
};
static B5G5R5X1: Packed = Packed {
    sel: sel_word(FF, Z),
    and: [0x7c00, 0x03e0, 0x001f, 0xff],
    k0: [3.0; 4],
    k1: [K5 / 1024.0, K5 / 32.0, K5, K8],
};
static B4G4R4A4: Packed = Packed {
    sel: sel_word(0, 1),
    and: [0x0f00, 0x00f0, 0x000f, 0xf000],
    k0: [3.0; 4],
    k1: [K4 / 256.0, K4 / 16.0, K4, K4 / 4096.0],
};
static B4G4R4X4: Packed = Packed {
    sel: sel_word(FF, Z),
    and: [0x0f00, 0x00f0, 0x000f, 0xff],
    k0: [3.0; 4],
    k1: [K4 / 256.0, K4 / 16.0, K4, K8],
};
static A4L4: Packed = Packed {
    sel: sel_bytes(0, 0, 0, 0, 1),
    and: [0x0f, 0x0f, 0x0f, 0xf0],
    k0: [3.0; 4],
    k1: [K4, K4, K4, K4 / 16.0],
};

/// Run a [`Packed`] layout of `BPP` bytes per pixel, four pixels at a time,
/// overlapping at the end like [`dense`]. `FIELDS` is false when every channel
/// is a whole byte, which the selector alone isolates. Returns how many pixels
/// were written.
///
/// # Safety
///
/// AVX2, `src` and `dst` valid for `n` pixels.
#[target_feature(enable = "avx2")]
unsafe fn packed<const BPP: usize, const FIELDS: bool, const OPAQUE: bool>(
    t: &Packed,
    src: *const u8,
    n: usize,
    dst: *mut f32,
) -> usize {
    // A three-byte layout loads sixteen bytes for twelve: stop two pixels short.
    let n = if BPP == 3 { n.saturating_sub(2) } else { n };
    if n < 4 {
        return 0;
    }
    let s0 = _mm256_loadu_si256(t.sel.as_ptr().cast());
    let s1 = _mm256_loadu_si256(t.sel.as_ptr().add(32).cast());
    let and = _mm256_broadcastsi128_si256(_mm_loadu_si128(t.and.as_ptr().cast()));
    let k0 = _mm256_broadcast_ps(&_mm_loadu_ps(t.k0.as_ptr()));
    let k1 = _mm256_broadcast_ps(&_mm_loadu_ps(t.k1.as_ptr()));
    let last = _mm256_setr_epi32(
        0,
        0,
        0,
        0xff00_0000u32 as i32,
        0,
        0,
        0,
        0xff00_0000u32 as i32,
    );
    let mut i = 0;
    while i < n {
        i = i.min(n - 4);
        let p = src.add(i * BPP);
        let mut v = match BPP {
            1 => _mm256_set1_epi32(p.cast::<i32>().read_unaligned()),
            2 => _mm256_set1_epi64x(p.cast::<i64>().read_unaligned()),
            _ => _mm256_broadcastsi128_si256(_mm_loadu_si128(p.cast())),
        };
        if OPAQUE {
            v = _mm256_or_si256(v, last);
        }
        let d = dst.add(i * 4);
        for (k, s) in [s0, s1].into_iter().enumerate() {
            let mut x = _mm256_shuffle_epi8(v, s);
            if FIELDS {
                x = _mm256_and_si256(x, and);
            }
            let x = _mm256_mul_ps(_mm256_mul_ps(_mm256_cvtepi32_ps(x), k0), k1);
            _mm256_storeu_ps(d.add(k * 8), x);
        }
        i += 4;
    }
    n
}

/// R9G9B9E5, eight pixels at a time, overlapping at the end like [`dense`].
///
/// The scale is a power of two in every channel, so each product is exact. Green
/// stays nine bits up and its scale's exponent is nine lower (at least 94, still
/// a normal float).
///
/// # Safety
///
/// AVX2, `n >= 8`, `src` and `dst` valid for `n` pixels.
#[target_feature(enable = "avx2")]
unsafe fn rgb9e5(src: *const u8, n: usize, dst: *mut f32) {
    let order = _mm256_setr_epi32(0, 2, 4, 6, 1, 3, 5, 7);
    let m = _mm256_set1_epi32(0x1ff);
    let one = _mm256_set1_ps(1.0);
    let mut i = 0;
    while i < n {
        i = i.min(n - 8);
        let v = _mm256_loadu_si256(src.add(i * 4).cast());
        let v = _mm256_permutevar8x32_epi32(v, order);
        let e = _mm256_add_epi32(_mm256_srli_epi32::<27>(v), _mm256_set1_epi32(103));
        let e = _mm256_slli_epi32::<23>(e);
        let eg = _mm256_sub_epi32(e, _mm256_set1_epi32(9 << 23));
        let scale = _mm256_castsi256_ps(e);
        let r = _mm256_cvtepi32_ps(_mm256_and_si256(v, m));
        let g = _mm256_cvtepi32_ps(_mm256_and_si256(v, _mm256_set1_epi32(0x1ff << 9)));
        let b = _mm256_cvtepi32_ps(_mm256_and_si256(_mm256_srli_epi32::<18>(v), m));
        let r = _mm256_mul_ps(r, scale);
        let g = _mm256_mul_ps(g, _mm256_castsi256_ps(eg));
        let b = _mm256_mul_ps(b, scale);
        let rg0 = _mm256_castps_pd(_mm256_unpacklo_ps(r, g));
        let rg1 = _mm256_castps_pd(_mm256_unpackhi_ps(r, g));
        let ba0 = _mm256_castps_pd(_mm256_unpacklo_ps(b, one));
        let ba1 = _mm256_castps_pd(_mm256_unpackhi_ps(b, one));
        let d = dst.add(i * 4);
        _mm256_storeu_ps(d, _mm256_castpd_ps(_mm256_unpacklo_pd(rg0, ba0)));
        _mm256_storeu_ps(d.add(8), _mm256_castpd_ps(_mm256_unpackhi_pd(rg0, ba0)));
        _mm256_storeu_ps(d.add(16), _mm256_castpd_ps(_mm256_unpacklo_pd(rg1, ba1)));
        _mm256_storeu_ps(d.add(24), _mm256_castpd_ps(_mm256_unpackhi_pd(rg1, ba1)));
        i += 8;
    }
}

/// [`super::float::widen_u8`] over whole pixels; returns how many bytes were
/// widened, zero when the CPU lacks AVX2 or F16C.
pub(super) fn widen_u8(src: &[u8], dst: &mut [f32]) -> usize {
    let n = src.len().min(dst.len()) / 4;
    convert_row(
        PlainFormat::Rgba8Un,
        &src[..n * 4],
        &mut dst[..n * 4],
        false,
    ) * 4
}

/// Convert the leading pixels of a run and return how many were written; the
/// caller's scalar loop takes the rest. Zero when the CPU lacks AVX2 or F16C
/// or the run is shorter than one group.
pub(super) fn convert_row(fmt: PlainFormat, src: &[u8], dst: &mut [f32], grey: bool) -> usize {
    use PlainFormat as P;
    let n = dst.len() / 4;
    assert!(src.len() >= n * fmt.bytes_per_pixel());
    if !(has_avx2() && has_f16c()) {
        return 0;
    }
    let (s, d) = (src.as_ptr(), dst.as_mut_ptr());
    macro_rules! dense {
        ($kind:ident, 1) => {
            match n {
                0..=15 => return 0,
                _ if grey => dense::<$kind, 1, true>(s, n, d),
                _ => dense::<$kind, 1, false>(s, n, d),
            }
        };
        ($kind:ident, grey) => {
            match n {
                0..=15 => return 0,
                _ => dense::<$kind, 1, true>(s, n, d),
            }
        };
        ($kind:ident, $ch:literal) => {
            match n {
                _ if n < 16 / $ch => return 0,
                _ => dense::<$kind, $ch, false>(s, n, d),
            }
        };
    }
    // SAFETY: AVX2 and F16C were just checked, `s` and `d` are valid for `n`
    // pixels (asserted above), and each arm checks its kernel's least `n`.
    unsafe {
        match fmt {
            P::Rgba16F => dense!(HALF, 4),
            P::Rg16F => dense!(HALF, 2),
            P::R16F => dense!(HALF, 1),
            P::Rg32F => dense!(FLOAT, 2),
            P::R32F => dense!(FLOAT, 1),
            P::Rgb32F => return rgb32f(s, n, d),
            P::Rg11B10F if n >= 4 => rg11b10f(s, n, d),
            P::Rgba8Un => dense!(UN8, 4),
            P::Rg8Un => dense!(UN8, 2),
            P::R8Un => dense!(UN8, 1),
            P::L8 => dense!(UN8, grey),
            P::Rgba8Sn => dense!(SN8, 4),
            P::Rg8Sn => dense!(SN8, 2),
            P::R8Sn => dense!(SN8, 1),
            P::Rgba16Un => dense!(UN16, 4),
            P::Rg16Un => dense!(UN16, 2),
            P::R16Un => dense!(UN16, 1),
            P::L16 => dense!(UN16, grey),
            P::Rgba16Sn => dense!(SN16, 4),
            P::Rg16Sn => dense!(SN16, 2),
            P::R16Sn => dense!(SN16, 1),
            P::Bgra8 => return packed::<4, false, false>(&BGRA8, s, n, d),
            P::Bgrx8 => return packed::<4, false, true>(&BGRX8, s, n, d),
            P::Rgbx8 => return packed::<4, false, true>(&RGBX8, s, n, d),
            P::Bgr8 => return packed::<3, false, true>(&BGR8, s, n, d),
            P::A8Un => return packed::<1, false, false>(&A8, s, n, d),
            P::A8L8 => return packed::<2, false, false>(&A8L8, s, n, d),
            P::Rgb10A2 => return packed::<4, true, false>(&RGB10A2, s, n, d),
            P::Bgr10A2 => return packed::<4, true, false>(&BGR10A2, s, n, d),
            P::B5G6R5 => return packed::<2, true, true>(&B5G6R5, s, n, d),
            P::B5G5R5A1 => return packed::<2, true, false>(&B5G5R5A1, s, n, d),
            P::B5G5R5X1 => return packed::<2, true, true>(&B5G5R5X1, s, n, d),
            P::B4G4R4A4 => return packed::<2, true, false>(&B4G4R4A4, s, n, d),
            P::B4G4R4X4 => return packed::<2, true, true>(&B4G4R4X4, s, n, d),
            P::A4L4 => return packed::<1, true, false>(&A4L4, s, n, d),
            P::Rgb9E5 if n >= 8 => rgb9e5(s, n, d),
            // `Rgba32F` is a memcpy already; the rest are runs too short.
            P::Rgba32F | P::Rgb9E5 | P::Rg11B10F => return 0,
        }
    }
    n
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

    /// Kernel plus scalar tail against the scalar alone, whatever the format.
    fn check_row(fmt: PlainFormat, src: &[u8], n: usize) {
        for grey in [false, true] {
            let mut want = vec![-9f32; n * 4];
            let mut got = want.clone();
            float::convert_row_scalar(fmt, src, &mut want, grey);
            float::convert_row(fmt, src, &mut got, grey);
            assert!(
                bits(&want) == bits(&got),
                "{fmt:?} n={n} grey={grey}: first differing float {:?}",
                bits(&want)
                    .iter()
                    .zip(&bits(&got))
                    .position(|(a, b)| a != b)
            );
        }
    }

    /// Every run length around the group sizes, from an odd source address.
    fn check_lengths(fmt: PlainFormat, rng: &mut Rng) {
        for n in 0..=70usize {
            let b = rng.bytes(n * fmt.bytes_per_pixel() + 1);
            check_row(fmt, &b[1..], n);
        }
    }

    /// Every half, signalling NaNs included, in every channel position.
    #[test]
    fn half_rows_match_scalar_for_every_bit_pattern() {
        let all: Vec<u8> = (0..=u16::MAX).flat_map(|h| h.to_le_bytes()).collect();
        check_row(PlainFormat::R16F, &all, 65536);
        check_row(PlainFormat::Rg16F, &all, 32768);
        check_row(PlainFormat::Rgba16F, &all, 16384);
        // One NaN among ordinary values, at each place of a group.
        for h in [0x7c01u16, 0xfc01, 0x7dff, 0x7e00, 0xffff, 0x7c00] {
            for at in 0..16 {
                let mut v = [0x3c00u16; 16];
                v[at] = h;
                let b: Vec<u8> = v.iter().flat_map(|h| h.to_le_bytes()).collect();
                check_row(PlainFormat::R16F, &b, 16);
                check_row(PlainFormat::Rg16F, &b, 8);
                check_row(PlainFormat::Rgba16F, &b, 4);
            }
        }
    }

    /// Every 11- and 10-bit float against changing neighbours.
    #[test]
    fn rg11b10f_matches_scalar_for_every_channel_value() {
        let mut rng = Rng(11);
        let mut b = Vec::new();
        for x in 0..2048u32 {
            for other in [0u32, 0xffff_ffff, rng.next() as u32] {
                for v in [
                    (other & !0x7ff) | x,
                    (other & !(0x7ff << 11)) | (x << 11),
                    (other & 0x003f_ffff) | (x << 22),
                ] {
                    b.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        check_row(PlainFormat::Rg11B10F, &b, b.len() / 4);
    }

    #[test]
    fn float_rows_match_scalar_at_every_length() {
        use PlainFormat as P;
        let mut rng = Rng(3);
        for fmt in [
            P::Rgba32F,
            P::Rgb32F,
            P::Rg32F,
            P::R32F,
            P::Rgba16F,
            P::Rg16F,
            P::R16F,
            P::Rg11B10F,
        ] {
            check_lengths(fmt, &mut rng);
        }
    }

    /// Every 16-bit source word, in every channel position it can take.
    #[test]
    fn words_match_scalar_exhaustively() {
        use PlainFormat as P;
        let all: Vec<u8> = (0..=u16::MAX).flat_map(|h| h.to_le_bytes()).collect();
        for fmt in [
            P::R16Un,
            P::Rg16Un,
            P::Rgba16Un,
            P::L16,
            P::R16Sn,
            P::Rg16Sn,
            P::Rgba16Sn,
            P::B5G6R5,
            P::B5G5R5A1,
            P::B5G5R5X1,
            P::B4G4R4A4,
            P::B4G4R4X4,
            P::Rg8Un,
            P::Rg8Sn,
            P::A8L8,
            P::R8Un,
            P::R8Sn,
            P::L8,
            P::A8Un,
            P::A4L4,
            P::Rgba8Un,
            P::Rgba8Sn,
            P::Bgra8,
            P::Bgrx8,
            P::Rgbx8,
            P::Bgr8,
        ] {
            check_row(fmt, &all, all.len() / fmt.bytes_per_pixel());
            // Shifted by one value, so each also meets the other lanes.
            check_row(fmt, &all[2..], (all.len() - 2) / fmt.bytes_per_pixel());
        }
    }

    /// Every ten-bit field, and every mantissa with every shared exponent,
    /// against changing neighbours.
    #[test]
    fn packed_dwords_match_scalar_for_every_field_value() {
        use PlainFormat as P;
        let mut rng = Rng(5);
        let mut b = Vec::new();
        for x in 0..1024u32 {
            for other in [0u32, 0xffff_ffff, rng.next() as u32] {
                for at in [0, 10, 20] {
                    let v = (other & !(0x3ff << at)) | (x << at);
                    b.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        check_row(P::Rgb10A2, &b, b.len() / 4);
        check_row(P::Bgr10A2, &b, b.len() / 4);
        b.clear();
        for e in 0..32u32 {
            for x in 0..512u32 {
                let (g, r) = (x ^ 0x155, rng.next() as u32 & 0x1ff);
                for (r, g, c) in [(x, g, r), (g, r, x), (r, x, g)] {
                    b.extend_from_slice(&(r | (g << 9) | (c << 18) | (e << 27)).to_le_bytes());
                }
            }
        }
        check_row(P::Rgb9E5, &b, b.len() / 4);
    }

    #[test]
    fn fixed_point_rows_match_scalar_at_every_length() {
        use PlainFormat as P;
        let mut rng = Rng(9);
        for fmt in [
            P::Rgba16Un,
            P::Rg16Un,
            P::R16Un,
            P::Rgba16Sn,
            P::Rg16Sn,
            P::R16Sn,
            P::Rgba8Un,
            P::Rgba8Sn,
            P::Bgra8,
            P::Bgrx8,
            P::Rgbx8,
            P::Bgr8,
            P::Rg8Un,
            P::Rg8Sn,
            P::R8Un,
            P::R8Sn,
            P::A8Un,
            P::Rgb10A2,
            P::Bgr10A2,
            P::Rgb9E5,
            P::B5G6R5,
            P::B5G5R5A1,
            P::B5G5R5X1,
            P::B4G4R4A4,
            P::B4G4R4X4,
            P::L8,
            P::L16,
            P::A8L8,
            P::A4L4,
        ] {
            check_lengths(fmt, &mut rng);
        }
        // `widen_u8` also takes lengths that are not whole pixels.
        for n in 0..=40usize {
            let src = rng.bytes(n);
            let mut got = vec![-9f32; n];
            float::widen_u8(&src, &mut got);
            let want: Vec<f32> = src.iter().map(|&x| float::n8(x)).collect();
            assert_eq!(bits(&want), bits(&got), "widen_u8 n={n}");
        }
    }
}
