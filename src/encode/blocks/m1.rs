//! BC7 mode 1: 2 subsets, 6-bit endpoints + one shared p-bit per subset,
//! 3-bit indices, opaque (decodes A=255 — the caller gates on opaque
//! blocks). Search: rank all 64 partitions by SSE-to-subset-mean (the
//! 1-color bound), full-fit the top `RANK_K`.

use super::*;

/// BC7 2-subset partition table (64 shapes); the MSB marks each subset's
/// anchor (fix-up) index. Copied verbatim from bcdec_rs (MIT) — the same
/// table our decode oracle uses.
#[rustfmt::skip]
const P2: [[[u8; 4]; 4]; 64] = [
    [[128, 0, 1, 1], [0, 0, 1, 1], [0, 0, 1, 1], [0, 0, 1, 129]],
    [[128, 0, 0, 1], [0, 0, 0, 1], [0, 0, 0, 1], [0, 0, 0, 129]],
    [[128, 1, 1, 1], [0, 1, 1, 1], [0, 1, 1, 1], [0, 1, 1, 129]],
    [[128, 0, 0, 1], [0, 0, 1, 1], [0, 0, 1, 1], [0, 1, 1, 129]],
    [[128, 0, 0, 0], [0, 0, 0, 1], [0, 0, 0, 1], [0, 0, 1, 129]],
    [[128, 0, 1, 1], [0, 1, 1, 1], [0, 1, 1, 1], [1, 1, 1, 129]],
    [[128, 0, 0, 1], [0, 0, 1, 1], [0, 1, 1, 1], [1, 1, 1, 129]],
    [[128, 0, 0, 0], [0, 0, 0, 1], [0, 0, 1, 1], [0, 1, 1, 129]],
    [[128, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 1], [0, 0, 1, 129]],
    [[128, 0, 1, 1], [0, 1, 1, 1], [1, 1, 1, 1], [1, 1, 1, 129]],
    [[128, 0, 0, 0], [0, 0, 0, 1], [0, 1, 1, 1], [1, 1, 1, 129]],
    [[128, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 1], [0, 1, 1, 129]],
    [[128, 0, 0, 1], [0, 1, 1, 1], [1, 1, 1, 1], [1, 1, 1, 129]],
    [[128, 0, 0, 0], [0, 0, 0, 0], [1, 1, 1, 1], [1, 1, 1, 129]],
    [[128, 0, 0, 0], [1, 1, 1, 1], [1, 1, 1, 1], [1, 1, 1, 129]],
    [[128, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [1, 1, 1, 129]],
    [[128, 0, 0, 0], [1, 0, 0, 0], [1, 1, 1, 0], [1, 1, 1, 129]],
    [[128, 1, 129, 1], [0, 0, 0, 1], [0, 0, 0, 0], [0, 0, 0, 0]],
    [[128, 0, 0, 0], [0, 0, 0, 0], [129, 0, 0, 0], [1, 1, 1, 0]],
    [[128, 1, 129, 1], [0, 0, 1, 1], [0, 0, 0, 1], [0, 0, 0, 0]],
    [[128, 0, 129, 1], [0, 0, 0, 1], [0, 0, 0, 0], [0, 0, 0, 0]],
    [[128, 0, 0, 0], [1, 0, 0, 0], [129, 1, 0, 0], [1, 1, 1, 0]],
    [[128, 0, 0, 0], [0, 0, 0, 0], [129, 0, 0, 0], [1, 1, 0, 0]],
    [[128, 1, 1, 1], [0, 0, 1, 1], [0, 0, 1, 1], [0, 0, 0, 129]],
    [[128, 0, 129, 1], [0, 0, 0, 1], [0, 0, 0, 1], [0, 0, 0, 0]],
    [[128, 0, 0, 0], [1, 0, 0, 0], [129, 0, 0, 0], [1, 1, 0, 0]],
    [[128, 1, 129, 0], [0, 1, 1, 0], [0, 1, 1, 0], [0, 1, 1, 0]],
    [[128, 0, 129, 1], [0, 1, 1, 0], [0, 1, 1, 0], [1, 1, 0, 0]],
    [[128, 0, 0, 1], [0, 1, 1, 1], [129, 1, 1, 0], [1, 0, 0, 0]],
    [[128, 0, 0, 0], [1, 1, 1, 1], [129, 1, 1, 1], [0, 0, 0, 0]],
    [[128, 1, 129, 1], [0, 0, 0, 1], [1, 0, 0, 0], [1, 1, 1, 0]],
    [[128, 0, 129, 1], [1, 0, 0, 1], [1, 0, 0, 1], [1, 1, 0, 0]],
    [[128, 1, 0, 1], [0, 1, 0, 1], [0, 1, 0, 1], [0, 1, 0, 129]],
    [[128, 0, 0, 0], [1, 1, 1, 1], [0, 0, 0, 0], [1, 1, 1, 129]],
    [[128, 1, 0, 1], [1, 0, 129, 0], [0, 1, 0, 1], [1, 0, 1, 0]],
    [[128, 0, 1, 1], [0, 0, 1, 1], [129, 1, 0, 0], [1, 1, 0, 0]],
    [[128, 0, 129, 1], [1, 1, 0, 0], [0, 0, 1, 1], [1, 1, 0, 0]],
    [[128, 1, 0, 1], [0, 1, 0, 1], [129, 0, 1, 0], [1, 0, 1, 0]],
    [[128, 1, 1, 0], [1, 0, 0, 1], [0, 1, 1, 0], [1, 0, 0, 129]],
    [[128, 1, 0, 1], [1, 0, 1, 0], [1, 0, 1, 0], [0, 1, 0, 129]],
    [[128, 1, 129, 1], [0, 0, 1, 1], [1, 1, 0, 0], [1, 1, 1, 0]],
    [[128, 0, 0, 1], [0, 0, 1, 1], [129, 1, 0, 0], [1, 0, 0, 0]],
    [[128, 0, 129, 1], [0, 0, 1, 0], [0, 1, 0, 0], [1, 1, 0, 0]],
    [[128, 0, 129, 1], [1, 0, 1, 1], [1, 1, 0, 1], [1, 1, 0, 0]],
    [[128, 1, 129, 0], [1, 0, 0, 1], [1, 0, 0, 1], [0, 1, 1, 0]],
    [[128, 0, 1, 1], [1, 1, 0, 0], [1, 1, 0, 0], [0, 0, 1, 129]],
    [[128, 1, 1, 0], [0, 1, 1, 0], [1, 0, 0, 1], [1, 0, 0, 129]],
    [[128, 0, 0, 0], [0, 1, 129, 0], [0, 1, 1, 0], [0, 0, 0, 0]],
    [[128, 1, 0, 0], [1, 1, 129, 0], [0, 1, 0, 0], [0, 0, 0, 0]],
    [[128, 0, 129, 0], [0, 1, 1, 1], [0, 0, 1, 0], [0, 0, 0, 0]],
    [[128, 0, 0, 0], [0, 0, 129, 0], [0, 1, 1, 1], [0, 0, 1, 0]],
    [[128, 0, 0, 0], [0, 1, 0, 0], [129, 1, 1, 0], [0, 1, 0, 0]],
    [[128, 1, 1, 0], [1, 1, 0, 0], [1, 0, 0, 1], [0, 0, 1, 129]],
    [[128, 0, 1, 1], [0, 1, 1, 0], [1, 1, 0, 0], [1, 0, 0, 129]],
    [[128, 1, 129, 0], [0, 0, 1, 1], [1, 0, 0, 1], [1, 1, 0, 0]],
    [[128, 0, 129, 1], [1, 0, 0, 1], [1, 1, 0, 0], [0, 1, 1, 0]],
    [[128, 1, 1, 0], [1, 1, 0, 0], [1, 1, 0, 0], [1, 0, 0, 129]],
    [[128, 1, 1, 0], [0, 0, 1, 1], [0, 0, 1, 1], [1, 0, 0, 129]],
    [[128, 1, 1, 1], [1, 1, 1, 0], [1, 0, 0, 0], [0, 0, 0, 129]],
    [[128, 0, 0, 1], [1, 0, 0, 0], [1, 1, 1, 0], [0, 1, 1, 129]],
    [[128, 0, 0, 0], [1, 1, 1, 1], [0, 0, 1, 1], [0, 0, 1, 129]],
    [[128, 0, 129, 1], [0, 0, 1, 1], [1, 1, 1, 1], [0, 0, 0, 0]],
    [[128, 0, 129, 0], [0, 0, 1, 0], [1, 1, 1, 0], [1, 1, 1, 0]],
    [[128, 1, 0, 0], [0, 1, 0, 0], [0, 1, 1, 1], [0, 1, 1, 129]],
];

/// Harvest-chosen shape shortlist (357k wins over the bc7 corpus): shape 2
/// alone carries 83.2% of the total mode-1 gain and these eight carry 95%.
/// Trying a fixed shortlist replaces the 64-shape ranking entirely.
pub(super) const SHORTLIST: [u8; 8] = [2, 10, 13, 16, 0, 23, 15, 14];

/// Every shortlisted shape puts subset 1's anchor on the last pixel (checked at
/// compile time in [`Members::new`]).
const ANCHOR1: usize = 15;

/// One shape's member pixels per subset, ascending, with the member counts.
/// Entries past the count are 0 and never read.
pub(super) struct Members {
    pub(super) idx: [[usize; 16]; 2],
    pub(super) n: [usize; 2],
    /// Three set bits per member at bit `3 * pixel`: XOR with it inverts the
    /// subset's indices (`7 - i`) in a packed 48-bit index word.
    flip: [u64; 2],
}

impl Members {
    const fn new(part: u8) -> Self {
        let tbl = &P2[part as usize];
        let mut m = Members {
            idx: [[0; 16]; 2],
            n: [0; 2],
            flip: [0; 2],
        };
        let mut i = 0;
        while i < 16 {
            let v = tbl[i / 4][i % 4];
            let s = (v & 0x7F) as usize;
            m.idx[s][m.n[s]] = i;
            m.n[s] += 1;
            m.flip[s] |= 7 << (3 * i);
            assert!((v & 0x80 != 0) == (i == 0 || i == ANCHOR1));
            i += 1;
        }
        m
    }
}

/// [`Members`] of each [`SHORTLIST`] shape, in shortlist order.
pub(super) static MEMBERS: [Members; 8] = member_table();

pub(super) const fn member_table() -> [Members; 8] {
    const fn m(k: usize) -> Members {
        Members::new(SHORTLIST[k])
    }
    [m(0), m(1), m(2), m(3), m(4), m(5), m(6), m(7)]
}

/// A fitted shape before its anchor fix-up and packing.
#[derive(Debug, PartialEq)]
pub(super) struct Fit {
    /// [`SHORTLIST`] position.
    pub(super) k: usize,
    /// Dequantised endpoints `[s0e0, s0e1, s1e0, s1e1]`. Dequantising gives
    /// `q << 2 | p << 1 | q >> 5`, so these carry the codes and the p-bits.
    /// Byte 3 is unused and 0.
    pub(super) ends: [[u8; 4]; 4],
    /// Three-bit index per pixel, in pixel order.
    pub(super) idx: [u8; 16],
    pub(super) err: i64,
}

#[inline]
pub(super) fn try_bc7_mode1(pixels: &[[u8; 4]; 16], err_limit: i64) -> Option<([u8; 16], i64)> {
    // NOTE: a color-space 2-cluster pre-gate was tried and REVERTED — the
    // biggest winners (startscreen +13.5 dB) are GRADIENT blocks where a
    // spatial split lets two shorter LINES fit; point-cluster bounds are
    // blind to that structure and killed 100% of those gains.
    //
    // Promise gate: the 2-cluster bound must project a >=2x reduction —
    // a marginal promise never survives quantization + 3-bit indices.
    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
    if super::simd::has_avx2() && super::simd::m1::shapes_closed_avx2(pixels, err_limit) {
        return None;
    }
    best_open_shape(pixels, err_limit)
}

/// [`try_bc7_mode1`] past its first gate; out of line, as that stops most blocks.
#[inline(never)]
fn best_open_shape(pixels: &[[u8; 4]; 16], err_limit: i64) -> Option<([u8; 16], i64)> {
    let (bounds, open) = shape_bounds(pixels, err_limit);
    if open == 0 {
        return None;
    }
    fit_open_shapes(pixels, &bounds, open, err_limit)
}

/// Fit the shapes in `open` and pack the best. Kept out of line: few blocks get
/// here, and the fits need a large frame and every saved vector register.
#[inline(never)]
fn fit_open_shapes(
    pixels: &[[u8; 4]; 16],
    bounds: &[i32; 8],
    mut open: u32,
    err_limit: i64,
) -> Option<([u8; 16], i64)> {
    let mut best: Option<Fit> = None;
    let mut best_err = err_limit;
    while open != 0 {
        let k = open.trailing_zeros() as usize & 7;
        open &= open - 1;
        // `open` was taken against the entry limit; a hit since may be tighter.
        if bounds[k] as i64 * 2 >= best_err {
            continue;
        }
        // The bound is zero exactly when both subsets have one colour each.
        let fit = if bounds[k] == 0 {
            fit_flat(pixels, k, best_err)
        } else {
            fit_shape(pixels, k, best_err)
        };
        if let Some(fit) = fit {
            if fit.err < best_err {
                best_err = fit.err;
                best = Some(fit);
            }
        }
    }
    // Only the last improving shape is ever emitted, so only it is packed.
    best.map(|fit| (pack(&fit), fit.err))
}

/// The 2-cluster bound (SSE to the subset means) of every shortlisted shape,
/// and a mask of the shapes whose doubled bound is under `err_limit`.
#[inline]
fn shape_bounds(pixels: &[[u8; 4]; 16], err_limit: i64) -> ([i32; 8], u32) {
    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
    if super::simd::has_avx2() {
        // A bound is at most 16 * 3 * 255^2, so a clamped limit decides alike.
        let limit = err_limit.clamp(0, i32::MAX as i64) as i32;
        return super::simd::m1::shape_bounds_avx2(pixels, limit);
    }
    shape_bounds_scalar(pixels, err_limit)
}

// Out of line so the AVX2 path does not carry its frame.
#[inline(never)]
pub(super) fn shape_bounds_scalar(pixels: &[[u8; 4]; 16], err_limit: i64) -> ([i32; 8], u32) {
    // Channel totals alongside `sq`, in the same pass. They make the per-
    // partition accumulation half the work: subset 0's sum is the total minus
    // subset 1's, so only one subset is walked.
    let mut sq = 0i32;
    let mut tot = [0u32; 3];
    for p in pixels {
        for c in 0..3 {
            let v = p[c] as u32;
            sq += (v * v) as i32;
            tot[c] += v;
        }
    }
    let mut bounds = [0i32; 8];
    let mut open = 0u32;
    for (k, &part) in SHORTLIST.iter().enumerate() {
        let tbl = &P2[part as usize];
        // Subset 1 only, branchlessly: the table entry is already 0 or 1, so it
        // doubles as the mask. Subset 0 is derived, not accumulated.
        let mut s1 = [0u32; 3];
        for (i, p) in pixels.iter().enumerate() {
            let m = (tbl[i / 4][i % 4] & 0x7F) as u32;
            for c in 0..3 {
                s1[c] += p[c] as u32 * m;
            }
        }
        let [c0, c1] = MEMBERS[k].n.map(|n| n as u32);
        // A channel sum is at most 16 * 255 = 4080 and its square at most
        // 16 646 400, and both counts are non-zero because every BC7 partition
        // uses both subsets.
        let mut term = 0u32;
        for c in 0..3 {
            let a1 = s1[c];
            let a0 = tot[c] - a1;
            term += a0 * a0 / c0 + a1 * a1 / c1;
        }
        bounds[k] = sq - term as i32;
        open |= ((bounds[k] as i64 * 2 < err_limit) as u32) << k;
    }
    (bounds, open)
}

/// Squared error of a channel value after `quantize6p` and `unquant6p`, with
/// p-bit 0 in the low half and p-bit 1 in the high half.
static FLAT_ERR: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut v = 0;
    while v < 256 {
        let mut p = 0;
        while p < 2 {
            let r = unquant6p_chan(quantize6p_chan(v as u8, p), p);
            let d = r.abs_diff(v as u8) as u32;
            t[v] |= (d * d) << (16 * p as u32);
            p += 1;
        }
        v += 1;
    }
    t
};

/// [`fit_partition`] for a shape whose subsets have one colour each. Both seeds
/// are that colour, so the palette is its quantized value in all eight places:
/// every index is 0, the refit is degenerate, and only the p-bit is open.
fn fit_flat(pixels: &[[u8; 4]; 16], k: usize, err_limit: i64) -> Option<Fit> {
    let n = MEMBERS[k & 7].n;
    // Pixel 0 is always in subset 0 and the last one in subset 1.
    let colors = [0, ANCHOR1].map(|i| [pixels[i][0], pixels[i][1], pixels[i][2]]);
    let mut err = 0i64;
    let mut pbits = [0u8; 2];
    for s in 0..2 {
        let [r, g, b] = colors[s].map(|v| FLAT_ERR[v as usize]);
        let e = r + g + b;
        let (e0, e1) = (e & 0xFFFF, e >> 16);
        pbits[s] = (e1 < e0) as u8;
        err += e0.min(e1) as i64 * n[s] as i64;
    }
    if err >= err_limit {
        return None;
    }
    let end = |s: usize| {
        let [r, g, b] = unquant6p(quantize6p(colors[s], pbits[s]), pbits[s]);
        [r, g, b, 0]
    };
    let (e0, e1) = (end(0), end(1));
    Some(Fit {
        k,
        ends: [e0, e0, e1, e1],
        idx: [0; 16],
        err,
    })
}

/// Fit both subsets of shape `k`; `None` unless the error is under `err_limit`.
#[inline]
fn fit_shape(pixels: &[[u8; 4]; 16], k: usize, err_limit: i64) -> Option<Fit> {
    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
    if super::simd::has_avx2() {
        // Block errors stay far below `i32::MAX`.
        let limit = err_limit.clamp(0, i32::MAX as i64) as i32;
        return super::simd::m1::fit_shape_avx2(pixels, k, limit);
    }
    fit_partition(pixels, k, err_limit)
}

/// Luminance extrema `(max, min)` over the listed pixels, first one on ties.
fn luma_extrema(pixels: &[[u8; 4]; 16], idxs: &[usize]) -> ([u8; 3], [u8; 3]) {
    let mut min_l = i32::MAX;
    let mut max_l = i32::MIN;
    let mut e0 = [0u8; 3];
    let mut e1 = [0u8; 3];
    for &i in idxs {
        // Member lists hold pixel indices, so `& 15` is a no-op that makes
        // the range provable. Same everywhere `i` indexes a block array.
        debug_assert!(i < 16);
        let p = pixels[i & 15];
        let l = p[0] as i32 * 2 + p[1] as i32 * 3 + p[2] as i32;
        if l > max_l {
            max_l = l;
            e0 = [p[0], p[1], p[2]];
        }
        if l < min_l {
            min_l = l;
            e1 = [p[0], p[1], p[2]];
        }
    }
    (e0, e1)
}

/// `k` is a [`SHORTLIST`] position.
// Out of line for the same reason as `shape_bounds_scalar`.
#[inline(never)]
pub(super) fn fit_partition(pixels: &[[u8; 4]; 16], k: usize, err_limit: i64) -> Option<Fit> {
    let members = &MEMBERS[k & 7];

    let mut ends = [[0u8; 4]; 4];
    let mut indices = [0u8; 16];
    let mut total_err = 0i64;

    for s in 0..2 {
        // `n` counts members of one subset of a sixteen-pixel block, so the
        // clamp is a no-op — and it is what lets every `idxs[..n]` below drop
        // its slice bounds check.
        let (idxs, n) = (&members.idx[s], members.n[s].min(16));
        let (e0, e1) = luma_extrema(pixels, &idxs[..n]);
        // Abort budget: whatever the other subset hasn't spent yet.
        let budget = (err_limit - total_err).clamp(0, i32::MAX as i64) as i32;
        let (be, bidx, berr) = fit_subset(pixels, &idxs[..n], e0, e1, budget);
        if berr == i32::MAX {
            return None; // no p/seed combination stayed under the budget
        }
        for (e, b) in be.iter().enumerate() {
            ends[2 * s + e] = [b[0], b[1], b[2], 0];
        }
        for (k, &i) in idxs.iter().take(n).enumerate() {
            debug_assert!(i < 16);
            indices[i & 15] = bidx[k];
        }
        total_err += berr as i64;
        if total_err >= err_limit {
            return None;
        }
    }

    Some(Fit {
        k,
        ends,
        idx: indices,
        err: total_err,
    })
}

/// Fit one subset: both shared p-bits, nearest 6-bit codes, W3 index fit, one
/// LS refit round. Returns the dequantised endpoints, the indices in member
/// order and the error.
fn fit_subset(
    pixels: &[[u8; 4]; 16],
    idxs: &[usize],
    e0: [u8; 3],
    e1: [u8; 3],
    budget: i32,
) -> ([[u8; 3]; 2], [u8; 16], i32) {
    let mut best_ends = [[0u8; 3]; 2];
    let mut best_idx = [0u8; 16];
    let mut best_err = i32::MAX;
    let mut seeds = [(e0, e1); 2];
    for pass in 0..2 {
        let (s0, s1) = seeds[pass];
        for p in 0..2u8 {
            let c0 = unquant6p(quantize6p(s0, p), p);
            let c1 = unquant6p(quantize6p(s1, p), p);
            let mut pal = [[0u8; 3]; 8];
            for (k, &w) in W3.iter().enumerate() {
                for c in 0..3 {
                    pal[k][c] = (((64 - w) * c0[c] as u32 + w * c1[c] as u32 + 32) / 64) as u8;
                }
            }
            let limit = best_err.min(budget.saturating_add(1));
            let mut idx = [0u8; 16];
            let mut err = 0i32;
            for (k, &i) in idxs.iter().enumerate() {
                debug_assert!(i < 16 && k < 16);
                let px = pixels[i & 15];
                let mut bi = 0u8;
                let mut be = i32::MAX;
                for (j, pc) in pal.iter().enumerate() {
                    let e = sqr_rgb([px[0], px[1], px[2]], *pc);
                    if e < be {
                        be = e;
                        bi = j as u8;
                    }
                }
                idx[k & 15] = bi;
                err += be;
                if err >= limit {
                    err = i32::MAX;
                    break;
                }
            }
            if err < best_err {
                best_err = err;
                best_ends = [c0, c1];
                best_idx = idx;
            }
        }
        if pass == 0 {
            if best_err == i32::MAX {
                break; // both p-bits blew the budget; LS has nothing to refine
            }
            if let Some((r0, r1)) = ls_endpoints(pixels, idxs, &best_idx) {
                seeds[1] = (r0, r1);
            } else {
                break;
            }
        }
    }
    (best_ends, best_idx, best_err)
}

fn ls_endpoints(
    pixels: &[[u8; 4]; 16],
    idxs: &[usize],
    indices: &[u8; 16],
) -> Option<([u8; 3], [u8; 3])> {
    let mut a00 = 0f32;
    let mut a01 = 0f32;
    let mut a11 = 0f32;
    let mut b0 = [0f32; 3];
    let mut b1 = [0f32; 3];
    for (k, &i) in idxs.iter().enumerate() {
        // Three-bit index into an eight-entry weight table, and a member index
        // into the block: both masks are no-ops that retire a bounds check.
        debug_assert!(i < 16 && indices[k] < 8);
        let w = W3[(indices[k] & 7) as usize] as f32 / 64.0;
        let u = 1.0 - w;
        a00 += u * u;
        a01 += u * w;
        a11 += w * w;
        for c in 0..3 {
            let x = pixels[i & 15][c] as f32;
            b0[c] += u * x;
            b1[c] += w * x;
        }
    }
    let det = a00 * a11 - a01 * a01;
    if det.abs() < 1e-4 {
        return None;
    }
    let mut e0 = [0u8; 3];
    let mut e1 = [0u8; 3];
    for c in 0..3 {
        e0[c] = super::round_clamp_u8((a11 * b0[c] - a01 * b1[c]) / det);
        e1[c] = super::round_clamp_u8((a00 * b1[c] - a01 * b0[c]) / det);
    }
    Some((e0, e1))
}

/// 6-bit quantizer under a shared p-bit: dequant v7=(q<<1)|p, v8=(v7<<1)|(v7>>6).
///
/// The reconstruction levels are `4q + 2p` for `q < 32` and `4q + 2p + 1` above,
/// so with `t = c - 2p` the nearest one, ties to the lower `q`, is
/// `(t + 1) >> 2` below 128 and `t >> 2` from there on. The result is always in
/// `0..=63`; the 512 cases are checked against the candidate search in tests.
fn quantize6p(c: [u8; 3], p: u8) -> [u8; 3] {
    c.map(|v| quantize6p_chan(v, p))
}

#[inline]
const fn quantize6p_chan(v: u8, p: u8) -> u8 {
    let t = (v as u32).saturating_sub(2 * p as u32);
    ((t + 1 - (t >> 7)) >> 2) as u8
}

#[inline]
const fn unquant6p_chan(q: u8, p: u8) -> u8 {
    let v7 = (q << 1) | p;
    (v7 << 1) | (v7 >> 6)
}

fn unquant6p(q: [u8; 3], p: u8) -> [u8; 3] {
    [
        unquant6p_chan(q[0], p),
        unquant6p_chan(q[1], p),
        unquant6p_chan(q[2], p),
    ]
}

/// Eight 3-bit indices, one per byte, gathered into the low 24 bits.
#[inline]
fn gather3(v: [u8; 8]) -> u64 {
    let x = u64::from_le_bytes(v);
    let x = (x | x >> 5) & 0x003F_003F_003F_003F;
    let x = (x | x >> 10) & 0x0000_0FFF_0000_0FFF;
    (x | x >> 20) & 0x00FF_FFFF
}

/// Anchor fix-up and bit packing. Layout from bit 0: mode `10`, 6-bit shape,
/// 24 endpoint bits per channel (`s0e0 s0e1 s1e0 s1e1`), two p-bits, then the
/// indices with the top bit of both anchors left out.
fn pack(fit: &Fit) -> [u8; 16] {
    let k = fit.k & 7;
    let (mut e, flip) = (fit.ends, &MEMBERS[k].flip);
    let [lo, hi] = [0, 8].map(|o| {
        let mut v = [0u8; 8];
        v.copy_from_slice(&fit.idx[o..o + 8]);
        gather3(v)
    });
    let mut ix = lo | hi << 24;
    // Anchor constraints: pixel 0 (subset 0) and pixel 15 (subset 1) need index
    // MSB 0; W3 symmetry keeps recon identical under swap+invert.
    if ix & 4 != 0 {
        ix ^= flip[0];
        e.swap(0, 1);
    }
    if ix >> 47 != 0 {
        ix ^= flip[1];
        e.swap(2, 3);
    }
    // Bits 2 and 47 are now zero: close the first gap, the second is the top.
    let ix = (ix & 3) | (ix >> 3) << 2;
    let chan = |c: usize| {
        let q = |j: usize| (e[j][c] >> 2) as u64;
        q(0) | q(1) << 6 | q(2) << 12 | q(3) << 18
    };
    let b = chan(2);
    let p = |j: usize| (e[j][0] >> 1 & 1) as u64;
    let low = 2 | (SHORTLIST[k] as u64) << 2 | chan(0) << 8 | chan(1) << 32 | b << 56;
    let high = b >> 8 | p(0) << 16 | p(2) << 17 | ix << 18;
    (low as u128 | (high as u128) << 64).to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The candidate search [`quantize6p`] replaces, kept as its oracle.
    fn quantize6p_search(c: [u8; 3], p: u8) -> [u8; 3] {
        let mut q = [0u8; 3];
        for i in 0..3 {
            let base = c[i] >> 2;
            let mut bq = base.min(63);
            let mut be = i32::MAX;
            for cand in base.saturating_sub(1)..=(base + 1).min(63) {
                let r = unquant6p_chan(cand, p);
                let e = (r as i32 - c[i] as i32).pow(2);
                if e < be {
                    be = e;
                    bq = cand;
                }
            }
            q[i] = bq;
        }
        q
    }

    #[test]
    fn quantize6p_matches_search_exhaustively() {
        for p in 0..2u8 {
            for v in 0..=255u8 {
                let c = [v, 255 - v, v ^ 0x55];
                assert_eq!(quantize6p(c, p), quantize6p_search(c, p), "v {v} p {p}");
            }
        }
    }

    /// [`fit_flat`] against the full fit, with every channel value in both
    /// subsets, every shape and limits around the result.
    #[test]
    fn fit_flat_matches_full_fit() {
        let mut next = rng(0x9e37_79b9_7f4a_7c15);
        for case in 0..40_000usize {
            let r = next().to_le_bytes();
            let (k, v) = (case % 8, (case / 8) as u8);
            let (a, b) = match case % 3 {
                0 => ([v, r[0], r[1]], [r[2], v, r[3]]),
                1 => ([r[0], r[1], v], [v, r[2], r[3]]),
                _ => ([v; 3], [r[0], r[1], v]),
            };
            let m = &MEMBERS[k];
            let mut px = [[0u8; 4]; 16];
            for (i, p) in px.iter_mut().enumerate() {
                let c = if m.idx[1][..m.n[1]].contains(&i) {
                    b
                } else {
                    a
                };
                *p = [c[0], c[1], c[2], r[4].wrapping_mul(i as u8)];
            }
            assert_eq!(shape_bounds_scalar(&px, i64::MAX).0[k], 0);
            let full = fit_partition(&px, k, i64::MAX);
            assert_eq!(fit_flat(&px, k, i64::MAX), full, "{px:?} shape {k}");
            let e = full.map_or(0, |f| f.err);
            for limit in [0, e - 1, e, e + 1, 2 * e] {
                let slow = fit_partition(&px, k, limit);
                assert_eq!(fit_flat(&px, k, limit), slow, "{px:?} limit {limit}");
            }
        }
    }

    /// The constant member lists against a walk of the partition table.
    #[test]
    fn members_match_partition_table() {
        for (k, &part) in SHORTLIST.iter().enumerate() {
            let m = &MEMBERS[k];
            assert_eq!(m.n[0] + m.n[1], 16);
            let mut seen = [0usize; 2];
            for i in 0..16 {
                let v = P2[part as usize][i / 4][i % 4];
                let s = (v & 1) as usize;
                assert_eq!(m.idx[s][seen[s]], i, "shape {part}");
                seen[s] += 1;
                assert_eq!(v & 0x80 != 0, i == 0 || i == ANCHOR1, "shape {part}");
            }
            assert_eq!(seen, m.n, "shape {part}");
        }
    }

    /// The field-by-field writer [`pack`] replaces, kept as its oracle.
    #[allow(clippy::needless_range_loop)]
    fn pack_fields(
        part: u8,
        q: &[[[u8; 3]; 2]; 2],
        pbits: &[u8; 2],
        indices: &[u8; 16],
    ) -> [u8; 16] {
        let mut bw = BitWriter::default();
        bw.write_bits(0, 1);
        bw.write_bits(1, 1); // mode 1
        bw.write_bits(part as u32, 6);
        for c in 0..3 {
            for s in 0..2 {
                for e in 0..2 {
                    bw.write_bits(q[s][e][c] as u32, 6);
                }
            }
        }
        bw.write_bits(pbits[0] as u32, 1);
        bw.write_bits(pbits[1] as u32, 1);
        for (i, &v) in indices.iter().enumerate() {
            let bits = if i == 0 || i == ANCHOR1 { 2 } else { 3 };
            bw.write_bits(v as u32, bits);
        }
        bw.into_array()
    }

    fn pack_oracle(fit: &Fit) -> [u8; 16] {
        let m = &MEMBERS[fit.k];
        let mut q = [[[0u8; 3]; 2]; 2];
        for (j, e) in fit.ends.iter().enumerate() {
            q[j / 2][j % 2] = [e[0] >> 2, e[1] >> 2, e[2] >> 2];
        }
        let pbits = [fit.ends[0][0] >> 1 & 1, fit.ends[2][0] >> 1 & 1];
        let mut idx = fit.idx;
        for (s, anchor) in [(0, 0), (1, ANCHOR1)] {
            if idx[anchor] >= 4 {
                q[s].swap(0, 1);
                for &i in &m.idx[s][..m.n[s]] {
                    idx[i] = 7 - idx[i];
                }
            }
        }
        pack_fields(SHORTLIST[fit.k], &q, &pbits, &idx)
    }

    fn rng(seed: u64) -> impl FnMut() -> u64 {
        let mut state = seed;
        move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        }
    }

    #[test]
    fn pack_matches_field_writer() {
        let mut next = rng(0x51ed_270b_9f3a_6c11);
        for case in 0..80_000usize {
            let p = [next() as u8 & 1, next() as u8 & 1];
            let mut ends = [[0u8; 4]; 4];
            for (j, e) in ends.iter_mut().enumerate() {
                let r = next().to_le_bytes();
                for c in 0..3 {
                    e[c] = unquant6p_chan(r[c] & 63, p[j / 2]);
                }
            }
            let mut idx = [0u8; 16];
            let r = next();
            for (i, v) in idx.iter_mut().enumerate() {
                *v = (r >> (3 * i)) as u8 & 7;
            }
            let fit = Fit {
                k: case % 8,
                ends,
                idx,
                err: 0,
            };
            assert_eq!(pack(&fit), pack_oracle(&fit), "case {case}");
        }
    }
}
