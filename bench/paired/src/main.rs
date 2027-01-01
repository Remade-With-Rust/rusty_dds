//! This checkout against a published release, alternating in one process.
//! Protocol and inputs: see README.md beside this crate.

use std::hint::black_box;
use std::time::Instant;

const ROUNDS: usize = 31;
const SAMPLE_SECS: f64 = 0.012;

/// The same calls against either version of the crate.
macro_rules! side {
    ($m:ident, $c:ident) => {
        mod $m {
            use $c::*;

            pub fn encode(format: &str, px: &[u8], w: u32, h: u32, lambda: f32) -> Dds {
                let rdo = if lambda > 0.0 {
                    Rdo::lambda(lambda)
                } else {
                    Rdo::Off
                };
                let content = DecodeContent::from_name(format).unwrap();
                Dds::encode_from_rgba8(px, EncodeLayout::flat_2d(content, w, h).with_rdo(rdo))
                    .unwrap()
            }
            pub fn encode_hdr(px: &[f32], w: u32, h: u32) -> Dds {
                Dds::encode_bc6h_uf16(px, w, h).unwrap()
            }
            pub fn decode(dds: &Dds, out: &mut Vec<u8>) {
                dds.decode_rgba8_into(SubresourceId::mip_layer(0, 0), out)
                    .unwrap();
            }
            pub fn decode_f32(dds: &Dds, out: &mut Vec<f32>) {
                dds.decode_rgba_f32_into(SubresourceId::mip_layer(0, 0), out)
                    .unwrap();
            }
        }
    };
}
side!(old, rusty_dds_ref);
side!(new, rusty_dds);

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn race(name: &str, mut old: impl FnMut(), mut new: impl FnMut()) {
    old();
    new();
    let t = Instant::now();
    old();
    let reps = ((SAMPLE_SECS / t.elapsed().as_secs_f64()).ceil() as usize).max(1);
    let (mut ratio, mut control, mut before, mut after) = (vec![], vec![], vec![], vec![]);
    for round in 0..ROUNDS {
        let mut s = [0.0; 3];
        for slot in 0..3 {
            let who = (round + slot) % 3;
            let t = Instant::now();
            for _ in 0..reps {
                if who == 1 {
                    new()
                } else {
                    old()
                }
            }
            s[who] = t.elapsed().as_secs_f64() / reps as f64;
        }
        ratio.push(s[0] / s[1]);
        control.push(s[0] / s[2]);
        before.push(s[0]);
        after.push(s[1]);
    }
    let mid = median(&mut ratio);
    println!(
        "{name:20} {mid:5.2}x  [{:.2}-{:.2}]  old vs old {:.3}  {:9.4} ms -> {:9.4} ms",
        ratio[ROUNDS / 4],
        ratio[ROUNDS * 3 / 4],
        median(&mut control),
        median(&mut before) * 1e3,
        median(&mut after) * 1e3,
    );
}

/// The 64x64 crop repeated over a `side` x `side` surface.
fn tile(px: &[u8], bpp: usize, side: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(side * side * bpp);
    for y in 0..side {
        for x in 0..side {
            let s = ((y % 64) * 64 + x % 64) * bpp;
            out.extend_from_slice(&px[s..s + bpp]);
        }
    }
    out
}

/// The crop's 256 blocks side by side in one block row: exactly one encode worker.
fn strip(px: &[u8], bpp: usize, blocks: usize) -> Vec<u8> {
    let w = blocks * 4;
    let mut out = vec![0; w * 4 * bpp];
    for b in 0..blocks {
        let (bx, by) = (b % 16 * 4, b % 256 / 16 * 4);
        for y in 0..4 {
            let s = ((by + y) * 64 + bx) * bpp;
            let d = (y * w + b * 4) * bpp;
            out[d..d + 4 * bpp].copy_from_slice(&px[s..s + 4 * bpp]);
        }
    }
    out
}

#[cfg(windows)]
fn settle(pin: bool) {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut u8;
        fn SetProcessAffinityMask(process: *mut u8, mask: usize) -> i32;
        fn SetPriorityClass(process: *mut u8, class: u32) -> i32;
    }
    // SAFETY: plain Win32 calls on the current process; failure only costs precision.
    unsafe {
        let me = GetCurrentProcess();
        if pin {
            SetProcessAffinityMask(me, 1 << 6);
        }
        SetPriorityClass(me, 0x80);
    }
}
#[cfg(not(windows))]
fn settle(pin: bool) {
    if pin {
        eprintln!("not pinned: start this with `taskset -c 2`");
    }
}

fn main() {
    let all = std::env::args().nth(1).as_deref() == Some("all");
    settle(!all);
    let read = |name: &str| -> Vec<u8> {
        std::fs::read(format!("{}/in/{name}.bin", env!("CARGO_MANIFEST_DIR"))).unwrap()
    };

    println!(
        "{}",
        if all {
            "all cores, encode 1024x1024, decode 2048x2048"
        } else {
            "one core"
        }
    );
    for (format, image, lambda) in [
        ("bc1", "brick", 0.0),
        ("bc1", "metal", 0.0),
        ("bc3", "alpha", 0.0),
        ("bc4u", "mix", 0.0),
        ("bc5u", "normal", 0.0),
        ("bc7", "brick", 0.0),
        ("bc7", "metal", 0.0),
        ("bc7", "normal", 0.0),
        ("bc7", "alpha", 0.0),
        ("bc1", "brick", 25.0),
        ("bc7", "brick", 25.0),
    ] {
        let crop = read(image);
        let (w, h, px) = if all {
            (1024, 1024, tile(&crop, 4, 1024))
        } else {
            (16384, 4, strip(&crop, 4, 4096))
        };
        // 1.0 changed the bytes of RDO encodes on purpose (docs/migration-1.0.md).
        assert!(
            lambda > 0.0
                || old::encode(format, &px, w, h, lambda).data
                    == new::encode(format, &px, w, h, lambda).data,
            "{format} {image}: different bytes"
        );
        let rdo = if lambda > 0.0 { " RDO" } else { "" };
        race(
            &format!("encode {format} {image}{rdo}"),
            || drop(black_box(old::encode(format, &px, w, h, lambda))),
            || drop(black_box(new::encode(format, &px, w, h, lambda))),
        );
    }

    let floats = |b: Vec<u8>| -> Vec<f32> {
        b.chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    };
    let (w, h, hdr) = if all {
        (1024, 1024, floats(tile(&read("hdr"), 16, 1024)))
    } else {
        (4096, 4, floats(strip(&read("hdr"), 16, 1024)))
    };
    assert!(
        old::encode_hdr(&hdr, w, h).data == new::encode_hdr(&hdr, w, h).data,
        "bc6h: different bytes"
    );
    race(
        "encode bc6h",
        || drop(black_box(old::encode_hdr(&hdr, w, h))),
        || drop(black_box(new::encode_hdr(&hdr, w, h))),
    );

    let side = if all { 2048 } else { 448 };
    let px = tile(&read("brick"), 4, side);
    for format in ["bc1", "bc2", "bc3", "bc4u", "bc5u", "bc7"] {
        let a = old::encode(format, &px, side as u32, side as u32, 0.0);
        let b = new::encode(format, &px, side as u32, side as u32, 0.0);
        let (mut x, mut y) = (vec![], vec![]);
        old::decode(&a, &mut x);
        new::decode(&b, &mut y);
        assert!(x == y, "{format}: different pixels");
        race(
            &format!("decode {format}"),
            || old::decode(&a, &mut x),
            || new::decode(&b, &mut y),
        );
        let (mut x, mut y) = (vec![], vec![]);
        old::decode_f32(&a, &mut x);
        new::decode_f32(&b, &mut y);
        assert!(
            x.iter()
                .map(|v| v.to_bits())
                .eq(y.iter().map(|v| v.to_bits())),
            "{format}: different floats"
        );
        race(
            &format!("decode {format} to f32"),
            || old::decode_f32(&a, &mut x),
            || new::decode_f32(&b, &mut y),
        );
    }
}
