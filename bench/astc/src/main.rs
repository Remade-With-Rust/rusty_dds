//! rusty_dds ASTC decode against the two pure-Rust ASTC decoders on crates.io.
//!
//!   astc_bench <file.astc>... [--rounds N] [--profile ldr|srgb]
//!
//! Method (printed with every run):
//! * One binary links all arms, so they share compiler, flags and the global
//!   allocator: rusty_alloc (`rusty_alloc-api`), the house shipping allocator.
//! * Correctness first: each baseline's 8-bit output is compared with ours
//!   (ours is bit-exact with astcenc 5.7.1 `decode_unorm8`, gated in
//!   tools/astc-harness); the differing-pixel count is printed.
//! * Every arm decodes the same payload to 8-bit RGBA into a buffer allocated
//!   once (astc-decode writes through its per-texel callback; texture2ddecoder
//!   writes packed u32). No file I/O in the timed region.
//! * Arms interleave in-process and the order reverses every round (ABBA).
//!   Each sample runs K decodes, K calibrated so a sample is >= 50 ms.
//! * Null arm: ours twice under two names; its spread is the noise floor.
//! * Pin the process yourself (`taskset -c 2` on Linux, affinity on Windows).
//! * Clock: thread CPU time on Unix (`CLOCK_THREAD_CPUTIME_ID`), wall time
//!   elsewhere.

#[global_allocator]
static GLOBAL_ALLOC: rusty_alloc_api::RustyAlloc = rusty_alloc_api::RustyAlloc;

use rusty_dds::astc::{self, AstcFootprint, AstcProfile};
use std::hint::black_box;

/// Seconds of this thread's CPU time on Unix (immune to preemption by other
/// processes on a shared host); wall time elsewhere.
#[cfg(unix)]
fn clock_now() -> f64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes one timespec through a valid pointer.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
}
#[cfg(not(unix))]
fn clock_now() -> f64 {
    use std::sync::OnceLock;
    static T0: OnceLock<std::time::Instant> = OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

struct Input {
    name: String,
    fp: AstcFootprint,
    w: u32,
    h: u32,
    payload: Vec<u8>,
}

fn load(path: &str) -> Input {
    let d = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert_eq!(&d[..4], &[0x13, 0xAB, 0xA1, 0x5C], "{path}: not an .astc file");
    let fp = AstcFootprint::new_3d(d[4] as u32, d[5] as u32, d[6] as u32).expect("footprint");
    let dim = |o: usize| d[o] as u32 | (d[o + 1] as u32) << 8 | (d[o + 2] as u32) << 16;
    let (w, h, z) = (dim(7), dim(10), dim(13));
    assert!(z == 1 && !fp.is_3d(), "2D only");
    let n = astc::payload_len(w, h, 1, fp).unwrap();
    Input {
        name: std::path::Path::new(path).file_name().unwrap().to_string_lossy().into_owned(),
        fp,
        w,
        h,
        payload: d[16..16 + n].to_vec(),
    }
}

type Arm<'a> = (&'static str, Box<dyn FnMut() + 'a>);

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

fn load_png(path: &str) -> (u32, u32, Vec<u8>) {
    let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap_or_else(|e| panic!("{path}: {e}"))));
    let mut r = dec.read_info().unwrap();
    let mut buf = vec![0; r.output_buffer_size().expect("png too large")];
    let info = r.next_frame(&mut buf).unwrap();
    let px = (info.width * info.height) as usize;
    let rgba: Vec<u8> = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgba, png::BitDepth::Eight) => buf[..px * 4].to_vec(),
        (png::ColorType::Rgb, png::BitDepth::Eight) => buf[..px * 3].chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        other => panic!("{path}: png {other:?}"),
    };
    (info.width, info.height, rgba)
}

/// `--encode <preset> <fp> <png>...`: single-threaded encode rate and PSNR.
fn encode_mode(args: &[String]) {
    let preset = match args[0].as_str() {
        "fastest" => astc::AstcPreset::Fastest,
        "fast" => astc::AstcPreset::Fast,
        "medium" => astc::AstcPreset::Medium,
        "thorough" => astc::AstcPreset::Thorough,
        _ => astc::AstcPreset::Exhaustive,
    };
    let v: Vec<u32> = args[1].split('x').map(|t| t.parse().unwrap()).collect();
    let fp = AstcFootprint::new_2d(v[0], v[1]).unwrap();
    println!("allocator: rusty_alloc; encode {preset:?} {fp}; best of 3");
    let mut tot_px = 0f64;
    let mut tot_s = 0f64;
    for f in &args[2..] {
        let (w, h, img) = load_png(f);
        let opts = astc::AstcEncodeOptions::new(fp, AstcProfile::Ldr).with_preset(preset);
        let mut best = f64::MAX;
        let mut data = Vec::new();
        for _ in 0..3 {
            let t = clock_now();
            data = astc::encode_rgba8(&img, w, h, &opts).unwrap();
            best = best.min((clock_now() - t));
        }
        let mut dec = vec![0u8; img.len()];
        astc::decode_rgba8_into(&data, w, h, 1, fp, AstcProfile::Ldr, &mut dec).unwrap();
        let se: f64 = img.chunks_exact(4).zip(dec.chunks_exact(4)).map(|(a, b)| (0..3).map(|c| (a[c] as f64 - b[c] as f64).powi(2)).sum::<f64>()).sum();
        let psnr = 10.0 * (255.0f64 * 255.0 * 3.0 * (w * h) as f64 / se).log10();
        let mut hsh: u64 = 0xCBF2_9CE4_8422_2325;
        for &b in &data {
            hsh ^= b as u64;
            hsh = hsh.wrapping_mul(0x100_0000_01B3);
        }
        println!("{f}: {:.3} MT/s  PSNR {psnr:.3} dB  hash {hsh:016x}", (w * h) as f64 / best / 1e6);
        tot_px += (w * h) as f64;
        tot_s += best;
    }
    println!("total: {:.3} MT/s", tot_px / tot_s / 1e6);
}

/// FNV-1a over 8-byte words (cheap enough not to dominate an Ir run).
fn fnv_words(h: &mut u64, bytes: &[u8]) {
    let mut it = bytes.chunks_exact(8);
    for c in &mut it {
        *h ^= u64::from_le_bytes(c.try_into().unwrap());
        *h = h.wrapping_mul(0x100_0000_01B3);
    }
    for &b in it.remainder() {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x100_0000_01B3);
    }
}

/// FNV-1a over u16 values packed four to a word (no byte buffer).
fn fnv_u16(h: &mut u64, v: &[u16]) {
    let mut it = v.chunks_exact(4);
    for c in &mut it {
        *h ^= c[0] as u64 | (c[1] as u64) << 16 | (c[2] as u64) << 32 | (c[3] as u64) << 48;
        *h = h.wrapping_mul(0x100_0000_01B3);
    }
    for &x in it.remainder() {
        *h ^= x as u64;
        *h = h.wrapping_mul(0x100_0000_01B3);
    }
}

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(v.len() * 4);
    for x in v {
        b.extend_from_slice(&x.to_bits().to_le_bytes());
    }
    b
}

/// `path[@rows]`: an .astc file, optionally cropped to its first `rows` texel
/// rows (block rows are contiguous in the payload, so the crop is a prefix).
fn load_cropped(spec: &str) -> Input {
    let (path, rows) = match spec.split_once('@') {
        Some((p, r)) => (p, Some(r.parse::<u32>().unwrap())),
        None => (spec, None),
    };
    let mut inp = load(path);
    if let Some(r) = rows {
        let r = r.min(inp.h);
        inp.h = r;
        let n = astc::payload_len(inp.w, r, 1, inp.fp).unwrap();
        inp.payload.truncate(n);
    }
    inp
}

/// `--ir-decode u8|f16|all <file[@rows]>...`: one decode per (file, cell),
/// output into buffers allocated once. Deterministic: run it under callgrind.
/// Prints work-parity anchors (blocks, bytes out, output hash).
fn ir_decode(args: &[String]) {
    let cells: &[(bool, AstcProfile)] = match args[0].as_str() {
        "u8" => &[(true, AstcProfile::Ldr), (true, AstcProfile::LdrSrgb)],
        "f16" => &[(false, AstcProfile::Ldr), (false, AstcProfile::LdrSrgb), (false, AstcProfile::Hdr), (false, AstcProfile::HdrRgbLdrA)],
        _ => &[
            (true, AstcProfile::Ldr),
            (true, AstcProfile::LdrSrgb),
            (false, AstcProfile::Ldr),
            (false, AstcProfile::LdrSrgb),
            (false, AstcProfile::Hdr),
            (false, AstcProfile::HdrRgbLdrA),
        ],
    };
    let inputs: Vec<Input> = args[1..].iter().map(|s| load_cropped(s)).collect();
    let max_px = inputs.iter().map(|i| (i.w * i.h) as usize).max().unwrap_or(0);
    let mut o8 = vec![0u8; max_px * 4];
    let mut o16 = vec![0u16; max_px * 4];
    let (mut blocks, mut bytes, mut illegal, mut hdr) = (0u64, 0u64, 0u64, 0u64);
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    for inp in &inputs {
        let n = (inp.w * inp.h) as usize * 4;
        for &(u8out, prof) in cells {
            let r = if u8out {
                let r = astc::decode_rgba8_into(&inp.payload, inp.w, inp.h, 1, inp.fp, prof, &mut o8[..n]).unwrap();
                fnv_words(&mut h, &o8[..n]);
                bytes += n as u64;
                r
            } else {
                let r = astc::decode_rgba_f16_into(&inp.payload, inp.w, inp.h, 1, inp.fp, prof, &mut o16[..n]).unwrap();
                fnv_u16(&mut h, &o16[..n]);
                bytes += 2 * n as u64;
                r
            };
            blocks += r.blocks;
            illegal += r.illegal_blocks;
            hdr += r.hdr_in_ldr_blocks;
        }
    }
    println!("ir-decode {}: files {} blocks {blocks} illegal {illegal} hdr_in_ldr {hdr} bytes {bytes} hash {h:016x}", args[0], inputs.len());
}

/// `--ir-rows <file[@rows]>...`: 8-bit (`Ldr`) decode through the job-system
/// seam, `decode_block_rows_into`, one block row per call (what a caller
/// splitting a surface across workers does). Same anchors as `--ir-decode`.
fn ir_rows(args: &[String]) {
    let inputs: Vec<Input> = args.iter().map(|s| load_cropped(s)).collect();
    let (mut blocks, mut bytes, mut calls) = (0u64, 0u64, 0u64);
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    let mut row = Vec::new();
    for inp in &inputs {
        let rows = astc::block_rows(inp.h, inp.fp);
        for r in 0..rows {
            let y0 = r * inp.fp.height();
            let y1 = (y0 + inp.fp.height()).min(inp.h);
            row.resize((inp.w * (y1 - y0) * 4) as usize, 0);
            let rep = astc::decode_block_rows_into(&inp.payload, inp.w, inp.h, inp.fp, AstcProfile::Ldr, r..r + 1, &mut row).unwrap();
            fnv_words(&mut h, &row);
            blocks += rep.blocks;
            bytes += row.len() as u64;
            calls += 1;
        }
    }
    println!("ir-rows: files {} calls {calls} blocks {blocks} bytes {bytes} hash {h:016x}", inputs.len());
}

/// `png[@x,y,w,h]` to RGBA8.
fn load_png_cropped(spec: &str) -> (u32, u32, Vec<u8>) {
    let (path, crop) = match spec.split_once('@') {
        Some((p, c)) => (p, Some(c.split(',').map(|t| t.parse::<u32>().unwrap()).collect::<Vec<_>>())),
        None => (spec, None),
    };
    let (w, h, img) = load_png(path);
    let Some(c) = crop else { return (w, h, img) };
    let (x0, y0, cw, ch) = (c[0], c[1], c[2].min(w - c[0]), c[3].min(h - c[1]));
    let mut out = Vec::with_capacity((cw * ch * 4) as usize);
    for y in y0..y0 + ch {
        let s = ((y * w + x0) * 4) as usize;
        out.extend_from_slice(&img[s..s + (cw * 4) as usize]);
    }
    (cw, ch, out)
}

/// `--ir-encode <preset> <fp,fp,...> <png[@x,y,w,h]>...`: one encode per
/// (image, footprint). Prints blocks, bytes and the hash of the encoded bytes.
fn ir_encode(args: &[String]) {
    let preset = match args[0].as_str() {
        "fastest" => astc::AstcPreset::Fastest,
        "fast" => astc::AstcPreset::Fast,
        "medium" => astc::AstcPreset::Medium,
        "thorough" => astc::AstcPreset::Thorough,
        _ => astc::AstcPreset::Exhaustive,
    };
    let fps: Vec<AstcFootprint> = args[1]
        .split(',')
        .map(|f| {
            let v: Vec<u32> = f.split('x').map(|t| t.parse().unwrap()).collect();
            AstcFootprint::new_2d(v[0], v[1]).unwrap()
        })
        .collect();
    let imgs: Vec<(u32, u32, Vec<u8>)> = args[2..].iter().map(|s| load_png_cropped(s)).collect();
    // ASTC_SRGB=1: the sRGB profile (the decode_unorm8 error rule).
    let profile = if std::env::var("ASTC_SRGB").map_or(false, |v| v == "1") {
        AstcProfile::LdrSrgb
    } else {
        AstcProfile::Ldr
    };
    let (mut blocks, mut bytes) = (0u64, 0u64);
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    let mut out = Vec::new();
    for (w, ht, img) in &imgs {
        for &fp in &fps {
            let n = astc::payload_len(*w, *ht, 1, fp).unwrap();
            out.resize(n, 0);
            let opts = astc::AstcEncodeOptions::new(fp, profile).with_preset(preset);
            astc::encode_rgba8_into(img, *w, *ht, &opts, &mut out).unwrap();
            fnv_words(&mut h, &out);
            blocks += (n / 16) as u64;
            bytes += n as u64;
        }
    }
    println!("ir-encode {}: images {} fps {} blocks {blocks} bytes {bytes} hash {h:016x}", args[0], imgs.len(), fps.len());
}

/// Radiance .hdr (RGBE, new-style RLE or flat) to RGBA f32, alpha 1
/// (the same loader as tools/astc-harness `hdrq`).
fn load_hdr(path: &str) -> (u32, u32, Vec<f32>) {
    let d = std::fs::read(path).unwrap();
    let mut pos = 0;
    let mut line = || {
        let s = pos;
        while d[pos] != b'\n' {
            pos += 1;
        }
        pos += 1;
        String::from_utf8_lossy(&d[s..pos - 1]).into_owned()
    };
    while !line().is_empty() {}
    let res = line();
    let parts: Vec<&str> = res.split_whitespace().collect();
    let (h, w): (u32, u32) = (parts[1].parse().unwrap(), parts[3].parse().unwrap());
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    let mut scan = vec![[0u8; 4]; w as usize];
    for _ in 0..h {
        if d[pos] == 2 && d[pos + 1] == 2 && w >= 8 && w < 32768 {
            pos += 4;
            for c in 0..4 {
                let mut x = 0usize;
                while x < w as usize {
                    let n = d[pos] as usize;
                    pos += 1;
                    if n > 128 {
                        let v = d[pos];
                        pos += 1;
                        for _ in 0..n - 128 {
                            scan[x][c] = v;
                            x += 1;
                        }
                    } else {
                        for _ in 0..n {
                            scan[x][c] = d[pos];
                            pos += 1;
                            x += 1;
                        }
                    }
                }
            }
        } else {
            for px in scan.iter_mut() {
                px.copy_from_slice(&d[pos..pos + 4]);
                pos += 4;
            }
        }
        for px in &scan {
            let f = if px[3] == 0 { 0.0 } else { 2f32.powi(px[3] as i32 - 136) };
            out.extend_from_slice(&[px[0] as f32 * f, px[1] as f32 * f, px[2] as f32 * f, 1.0]);
        }
    }
    (w, h, out)
}

/// `--ir-encode-hdr <preset> <fp,fp,...> <hdr[@x,y,w,h]>...`: one HDR encode
/// (`encode_rgba_f32`, profile `HdrRgbLdrA`) per (image, footprint). Same
/// anchors as `--ir-encode`.
fn ir_encode_hdr(args: &[String]) {
    let preset = match args[0].as_str() {
        "fastest" => astc::AstcPreset::Fastest,
        "fast" => astc::AstcPreset::Fast,
        "medium" => astc::AstcPreset::Medium,
        "thorough" => astc::AstcPreset::Thorough,
        _ => astc::AstcPreset::Exhaustive,
    };
    let fps: Vec<AstcFootprint> = args[1]
        .split(',')
        .map(|f| {
            let v: Vec<u32> = f.split('x').map(|t| t.parse().unwrap()).collect();
            AstcFootprint::new_2d(v[0], v[1]).unwrap()
        })
        .collect();
    let imgs: Vec<(u32, u32, Vec<f32>)> = args[2..]
        .iter()
        .map(|spec| {
            let (path, crop) = match spec.split_once('@') {
                Some((p, c)) => (p, Some(c.split(',').map(|t| t.parse::<u32>().unwrap()).collect::<Vec<_>>())),
                None => (spec.as_str(), None),
            };
            let (w, h, img) = load_hdr(path);
            let Some(c) = crop else { return (w, h, img) };
            let (x0, y0, cw, ch) = (c[0], c[1], c[2].min(w - c[0]), c[3].min(h - c[1]));
            let mut out = Vec::with_capacity((cw * ch * 4) as usize);
            for y in y0..y0 + ch {
                let s = ((y * w + x0) * 4) as usize;
                out.extend_from_slice(&img[s..s + (cw * 4) as usize]);
            }
            (cw, ch, out)
        })
        .collect();
    let (mut blocks, mut bytes) = (0u64, 0u64);
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    for (w, ht, img) in &imgs {
        for &fp in &fps {
            let opts = astc::AstcEncodeOptions::new(fp, AstcProfile::HdrRgbLdrA).with_preset(preset);
            let out = astc::encode_rgba_f32(img, *w, *ht, &opts).unwrap();
            fnv_words(&mut h, &out);
            blocks += (out.len() / 16) as u64;
            bytes += out.len() as u64;
        }
    }
    println!("ir-encode-hdr {}: images {} fps {} blocks {blocks} bytes {bytes} hash {h:016x}", args[0], imgs.len(), fps.len());
}

/// `--ir-container <files>...`: parse each container (.astc, .ktx, .ktx2 with
/// zstd inflate when the `zstd` feature is on, .dds), then decode every
/// subresource through the container's own surface API. Prints surfaces,
/// texels, inflated bytes and the hash of everything decoded.
fn ir_container(args: &[String]) {
    let (mut surfaces, mut texels) = (0u64, 0u64);
    #[allow(unused_mut)]
    let mut inflated = 0u64;
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    let mut eat = |s: &astc::AstcSurface, h: &mut u64| {
        surfaces += 1;
        texels += s.width as u64 * s.height as u64 * s.depth as u64;
        if s.hdr == Some(true) {
            let img = s.decode_rgba_f32(s.default_profile_f32()).unwrap();
            fnv_words(h, &f32_bytes(&img.pixels));
        } else {
            let img = s.decode_rgba8(s.default_profile()).unwrap();
            fnv_words(h, &img.pixels);
        }
    };
    for f in args {
        let bytes = std::fs::read(f).unwrap_or_else(|e| panic!("{f}: {e}"));
        if f.ends_with(".astc") {
            let a = astc::AstcFile::parse(&bytes).unwrap();
            eat(&a.surface(), &mut h);
        } else if f.ends_with(".ktx2") {
            #[cfg(feature = "zstd")]
            let bytes = {
                let v = astc::ktx::ktx2_inflate(&bytes).unwrap();
                inflated += v.len() as u64;
                fnv_words(&mut h, &v);
                v
            };
            let k = astc::Ktx2View::parse(&bytes).unwrap();
            for l in 0..k.levels {
                for y in 0..k.layers.max(1) {
                    for fc in 0..k.faces {
                        eat(&k.astc_surface(l, y, fc).unwrap(), &mut h);
                    }
                }
            }
        } else if f.ends_with(".ktx") {
            let k = astc::KtxView::parse(&bytes).unwrap();
            for l in 0..k.levels {
                for y in 0..k.layers.max(1) {
                    for fc in 0..k.faces {
                        eat(&k.astc_surface(l, y, fc).unwrap(), &mut h);
                    }
                }
            }
        } else if f.ends_with(".dds") {
            let d = rusty_dds::DdsView::parse(&bytes).unwrap();
            for m in 0..d.get_num_mipmap_levels() {
                let id = rusty_dds::SubresourceId { mip: m, layer: 0, face: 0 };
                eat(&d.astc_surface(id).unwrap(), &mut h);
                let mut f32s = Vec::new();
                d.decode_rgba_f32_into(id, &mut f32s).unwrap();
                fnv_words(&mut h, &f32_bytes(&f32s));
            }
        }
    }
    println!("ir-container: files {} surfaces {surfaces} texels {texels} inflated {inflated} hash {h:016x}", args.len());
}

fn median_of(mut v: Vec<f64>) -> f64 {
    median(&mut v)
}

/// `--time-decode <samples> <file.astc>...`: rusty_dds 8-bit (`Ldr`) decode
/// only, into a buffer allocated once, for an A/B of two library versions
/// built into two binaries (the process-level ABBA order, pinning and null
/// arm are the driver's job: `.agent-scratch/abba.sh`). Per file: one warm-up,
/// K decodes per sample (K set so a sample is >= 50 ms), `samples` samples on
/// the thread CPU clock. Prints `file fp K min_ms med_ms med_MTs hash`.
fn time_decode(args: &[String]) {
    let samples: usize = args[0].parse().unwrap();
    for f in &args[1..] {
        let inp = load(f);
        let px = (inp.w * inp.h) as usize;
        let mut out = vec![0u8; px * 4];
        let mut dec = || {
            astc::decode_rgba8_into(&inp.payload, inp.w, inp.h, 1, inp.fp, AstcProfile::Ldr, &mut out).unwrap();
        };
        dec();
        let t = clock_now();
        dec();
        let k = ((0.05 / (clock_now() - t)).ceil() as usize).max(1);
        let mut ms = Vec::with_capacity(samples);
        for _ in 0..samples {
            let t = clock_now();
            for _ in 0..k {
                dec();
            }
            ms.push((clock_now() - t) * 1e3 / k as f64);
        }
        let mut h = 0xCBF2_9CE4_8422_2325u64;
        fnv_words(&mut h, &out);
        let min = ms.iter().cloned().fold(f64::MAX, f64::min);
        let med = median_of(ms);
        println!("{} {} {k} {min:.4} {med:.4} {:.2} {h:016x}", inp.name, inp.fp, px as f64 / (med * 1e3));
    }
}

/// `--time-encode <preset> <fp,fp,...> <samples> <png>...`: total encode time
/// of all images per footprint (`encode_rgba8_into`, output allocated once),
/// `samples` samples on the thread CPU clock. Prints
/// `preset fp min_ms med_ms med_MTs hash`.
/// `--time-encode-hdr <preset> <fp,...> <samples> <hdr>...`: HDR encode
/// (`encode_rgba_f32`, HdrRgbLdrA) timed like `--time-encode`; same output
/// columns (preset prefixed `hdr-`).
fn time_encode_hdr(args: &[String]) {
    let preset = match args[0].as_str() {
        "fastest" => astc::AstcPreset::Fastest,
        "fast" => astc::AstcPreset::Fast,
        "medium" => astc::AstcPreset::Medium,
        "thorough" => astc::AstcPreset::Thorough,
        _ => astc::AstcPreset::Exhaustive,
    };
    let samples: usize = args[2].parse().unwrap();
    let imgs: Vec<(u32, u32, Vec<f32>)> = args[3..].iter().map(|s| load_hdr(s)).collect();
    let px: f64 = imgs.iter().map(|(w, h, _)| (*w * *h) as f64).sum();
    for f in args[1].split(',') {
        let v: Vec<u32> = f.split('x').map(|t| t.parse().unwrap()).collect();
        let fp = AstcFootprint::new_2d(v[0], v[1]).unwrap();
        let opts = astc::AstcEncodeOptions::new(fp, AstcProfile::HdrRgbLdrA).with_preset(preset);
        let mut ms = Vec::with_capacity(samples);
        let mut h = 0xCBF2_9CE4_8422_2325u64;
        for s in 0..samples {
            let t = clock_now();
            let outs: Vec<Vec<u8>> = imgs.iter().map(|(w, ht, img)| astc::encode_rgba_f32(img, *w, *ht, &opts).unwrap()).collect();
            ms.push((clock_now() - t) * 1e3);
            if s == 0 {
                for o in &outs {
                    fnv_words(&mut h, o);
                }
            }
        }
        let min = ms.iter().cloned().fold(f64::MAX, f64::min);
        let med = median_of(ms);
        println!("hdr-{} {fp} {min:.3} {med:.3} {:.4} {h:016x}", args[0], px / (med * 1e3));
    }
}

fn time_encode(args: &[String]) {
    let preset = match args[0].as_str() {
        "fastest" => astc::AstcPreset::Fastest,
        "fast" => astc::AstcPreset::Fast,
        "medium" => astc::AstcPreset::Medium,
        "thorough" => astc::AstcPreset::Thorough,
        _ => astc::AstcPreset::Exhaustive,
    };
    let samples: usize = args[2].parse().unwrap();
    let imgs: Vec<(u32, u32, Vec<u8>)> = args[3..].iter().map(|s| load_png_cropped(s)).collect();
    let px: f64 = imgs.iter().map(|(w, h, _)| (*w * *h) as f64).sum();
    for f in args[1].split(',') {
        let v: Vec<u32> = f.split('x').map(|t| t.parse().unwrap()).collect();
        let fp = AstcFootprint::new_2d(v[0], v[1]).unwrap();
        let opts = astc::AstcEncodeOptions::new(fp, AstcProfile::Ldr).with_preset(preset);
        let mut outs: Vec<Vec<u8>> = imgs.iter().map(|(w, h, _)| vec![0u8; astc::payload_len(*w, *h, 1, fp).unwrap()]).collect();
        let mut ms = Vec::with_capacity(samples);
        for _ in 0..samples {
            let t = clock_now();
            for ((w, h, img), out) in imgs.iter().zip(outs.iter_mut()) {
                astc::encode_rgba8_into(img, *w, *h, &opts, out).unwrap();
            }
            ms.push((clock_now() - t) * 1e3);
        }
        let mut h = 0xCBF2_9CE4_8422_2325u64;
        for o in &outs {
            fnv_words(&mut h, o);
        }
        let min = ms.iter().cloned().fold(f64::MAX, f64::min);
        let med = median_of(ms);
        println!("{} {fp} {min:.3} {med:.3} {:.4} {h:016x}", args[0], px / (med * 1e3));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("--encode") => return encode_mode(&args[1..]),
        Some("--time-decode") => return time_decode(&args[1..]),
        Some("--time-encode") => return time_encode(&args[1..]),
        Some("--time-encode-hdr") => return time_encode_hdr(&args[1..]),
        Some("--ir-decode") => return ir_decode(&args[1..]),
        Some("--ir-encode") => return ir_encode(&args[1..]),
        Some("--ir-encode-hdr") => return ir_encode_hdr(&args[1..]),
        Some("--ir-container") => return ir_container(&args[1..]),
        Some("--ir-rows") => return ir_rows(&args[1..]),
        _ => {}
    }
    #[cfg(feature = "internals")]
    if args.first().map(|s| s.as_str()) == Some("--parse") {
        // Parse-only time vs full fast decode, same blocks.
        for f in &args[1..] {
            let inp = load(f);
            let blocks: Vec<[u8; 16]> = inp.payload.chunks_exact(16).map(|c| c.try_into().unwrap()).collect();
            let mut best_p = f64::MAX;
            let mut best_d = f64::MAX;
            let mut out = vec![0u8; (inp.w * inp.h * 4) as usize];
            for _ in 0..5 {
                let t = clock_now();
                let mut acc = 0u32;
                for b in &blocks {
                    acc = acc.wrapping_add(rusty_dds::astc::internals::parse(b, inp.fp).color_count as u32);
                }
                black_box(acc);
                best_p = best_p.min((clock_now() - t));
                let t = clock_now();
                astc::decode_rgba8_into(&inp.payload, inp.w, inp.h, 1, inp.fp, AstcProfile::Ldr, &mut out).unwrap();
                best_d = best_d.min((clock_now() - t));
            }
            println!("{} {}: parse {:.1} ms, full decode {:.1} ms ({:.0}% parse)", inp.name, inp.fp, best_p * 1e3, best_d * 1e3, 100.0 * best_p / best_d);
        }
        return;
    }
    let mut rounds = 15usize;
    let mut profile = AstcProfile::Ldr;
    let mut files = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--rounds" => {
                rounds = args[i + 1].parse().unwrap();
                i += 1;
            }
            "--profile" => {
                profile = if args[i + 1] == "srgb" { AstcProfile::LdrSrgb } else { AstcProfile::Ldr };
                i += 1;
            }
            f => files.push(f.to_string()),
        }
        i += 1;
    }
    println!("allocator: rusty_alloc (rusty_alloc-api 2.5.0); profile {profile:?}; {rounds} ABBA rounds; median MT/s; clock: {}", if cfg!(unix) { "thread CPU time" } else { "wall" });
    println!("| input | footprint | rusty_dds | null arm | astc-decode 0.3.1 | texture2ddecoder 0.1.2 | ratio vs faster baseline | baseline pixels differing (astc-decode / t2d) |");
    println!("|---|---|---|---|---|---|---|---|");
    for f in &files {
        let inp = load(f);
        let (w, h) = (inp.w, inp.h);
        let px = (w * h) as usize;
        let mut ours = vec![0u8; px * 4];
        astc::decode_rgba8_into(&inp.payload, w, h, 1, inp.fp, profile, &mut ours).unwrap();
        // Correctness: baselines against ours.
        let mut ad = vec![0u8; px * 4];
        astc_decode::astc_decode(
            &inp.payload[..],
            w,
            h,
            astc_decode::Footprint::new(inp.fp.width(), inp.fp.height()),
            |x, y, c| {
                let i = ((y * w + x) * 4) as usize;
                ad[i..i + 4].copy_from_slice(&c);
            },
        )
        .unwrap();
        let mut t2 = vec![0u32; px];
        texture2ddecoder::decode_astc(
            &inp.payload,
            w as usize,
            h as usize,
            inp.fp.width() as usize,
            inp.fp.height() as usize,
            &mut t2,
        )
        .unwrap();
        let diff_ad = ours.chunks_exact(4).zip(ad.chunks_exact(4)).filter(|(a, b)| a != b).count();
        let diff_t2 = ours
            .chunks_exact(4)
            .zip(t2.iter())
            .filter(|(a, p)| {
                let b = p.to_le_bytes();
                a[..] != [b[2], b[1], b[0], b[3]]
            })
            .count();

        let payload = &inp.payload;
        let fp = inp.fp;
        let mut buf_a = vec![0u8; px * 4];
        let mut buf_b = vec![0u8; px * 4];
        let mut buf_c = vec![0u8; px * 4];
        let mut buf_d = vec![0u32; px];
        let mut arms: Vec<Arm> = vec![
            (
                "rusty_dds",
                Box::new(|| {
                    astc::decode_rgba8_into(payload, w, h, 1, fp, profile, &mut buf_a).unwrap();
                    black_box(&buf_a);
                }),
            ),
            (
                "null",
                Box::new(|| {
                    astc::decode_rgba8_into(payload, w, h, 1, fp, profile, &mut buf_b).unwrap();
                    black_box(&buf_b);
                }),
            ),
            (
                "astc-decode",
                Box::new(|| {
                    astc_decode::astc_decode(
                        &payload[..],
                        w,
                        h,
                        astc_decode::Footprint::new(fp.width(), fp.height()),
                        |x, y, c| {
                            let i = ((y * w + x) * 4) as usize;
                            buf_c[i..i + 4].copy_from_slice(&c);
                        },
                    )
                    .unwrap();
                    black_box(&buf_c);
                }),
            ),
            (
                "texture2ddecoder",
                Box::new(|| {
                    texture2ddecoder::decode_astc(
                        payload,
                        w as usize,
                        h as usize,
                        fp.width() as usize,
                        fp.height() as usize,
                        &mut buf_d,
                    )
                    .unwrap();
                    black_box(&buf_d);
                }),
            ),
        ];
        // One K for all arms (work parity), set by the fastest arm so every sample is >= 50 ms.
        let mut k = 1usize;
        for (_, arm) in arms.iter_mut() {
            let t = clock_now();
            arm();
            let s = (clock_now() - t);
            k = k.max((0.05 / s).ceil() as usize);
        }
        let mut samples: Vec<Vec<f64>> = vec![Vec::new(); arms.len()];
        for r in 0..rounds {
            let order: Vec<usize> = if r % 2 == 0 {
                (0..arms.len()).collect()
            } else {
                (0..arms.len()).rev().collect()
            };
            for a in order {
                let t = clock_now();
                for _ in 0..k {
                    (arms[a].1)();
                }
                let s = (clock_now() - t);
                samples[a].push(px as f64 * k as f64 / s / 1e6);
            }
        }
        let med: Vec<f64> = samples.iter_mut().map(|s| median(s)).collect();
        let best_base = med[2].max(med[3]);
        println!(
            "| {} {}x{} | {} | {:.1} | {:.1} | {:.1} | {:.1} | {:.2}x | {} / {} of {} |",
            inp.name,
            w,
            h,
            fp,
            med[0],
            med[1],
            med[2],
            med[3],
            med[0] / best_base,
            diff_ad,
            diff_t2,
            px
        );
    }
}
