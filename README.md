### In The Wild with 8,200 Active Installs

FREE RAG Converter Online -- <a href="https://RAGconverter.com">RAGconverter.com</a>

# rusty_dds

[![Remade With Rust](https://img.shields.io/badge/Remade%20With-Rust-000?logo=rust&logoColor=fff)](https://github.com/Remade-With-Rust)
[![By Mata Network](https://img.shields.io/badge/by-Mata%20Network-5b2be0)](https://www.mata.network)
[![Crates.io](https://img.shields.io/crates/v/rusty_dds.svg)](https://crates.io/crates/rusty_dds)
[![Docs.rs](https://img.shields.io/docsrs/rusty_dds)](https://docs.rs/rusty_dds)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](https://github.com/Remade-With-Rust/rusty_dds/blob/master/LICENSE-MIT)
![Platforms: Windows · macOS · Linux · Web](https://img.shields.io/badge/platforms-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux%20%C2%B7%20Web-informational)
![MSRV: 1.73](https://img.shields.io/badge/MSRV-1.73-informational)

> **rusty_dds** is a memory-safe DirectDraw Surface (`.dds`) texture toolkit —
> **container + decode + encode + GPU upload plans** — pure Rust for game and
> asset pipelines that need DDS without a C/C++ DirectXTex stack. Container
> lineage: MIT [ddsfile](https://github.com/PistonDevelopers/ddsfile).

> **Status: 1.0 release candidate.** The API and the encoded bytes are now a promise:
> [what 1.x guarantees](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/stability.md). Coming from 0.9 to 0.11, most programs only
> change the version number: [moving to 1.0](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/migration-1.0.md).
>
> Decodes and encodes BC1 to BC7 and ASTC, with mip levels, arrays, cubemaps and volumes.
> Two limits: BC6H encodes unsigned values only, and the HDR encoder for ASTC is a first
> version. Every format: [docs/formats.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/formats.md).

---

## The headline

> **Measured honestly vs Microsoft DirectXTex** on an ambientCG CC0 proxy corpus
> (~1024² albedo / normal / mask → BC1 / BC4 / BC5 / BC7). Where we win, we show
> it; where DirectXTex wins, we name it. Reproduce with `harvest_corpus_*`.

| Board (24 cases) | rusty_dds vs DirectXTex | Artifact |
|---|---|---|
| **Encode quality (PSNR)** | **22 higher / 1 tie / 1 lower** (±0.25 dB) | [corpus-vs-directxtex](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/artifacts/corpus-vs-directxtex.md) |
| **Encode speed (per core)** | **24 ahead / 0 behind** — was 20/4 at 0.7.0 | [corpus-vs-directxtex](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/artifacts/corpus-vs-directxtex.md) |
| **Decode speed** | **24 ahead / 0 behind** | [decode-vs-baselines](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/artifacts/decode-vs-baselines.md) |
| Synthetic C×X quality grid (54 cases) | **19 higher / 18 tie / 17 DirectXTex-higher** | [encode-quality-vs-directxtex](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/artifacts/encode-quality-vs-directxtex.md) |

**0.8.0 closed the last four losses.** At 0.7.0 the per-core encode board read
*20 ahead / 4 behind*, and the four behind were all BC1 albedo — cases where
rusty_dds was **already higher quality** and simply slower:

| case | 0.7.0 | 0.8.0 | quality |
|---|---:|---:|---:|
| `Bricks097_Color` BC1 | 1.501 | **0.880** | +0.62 dB |
| `Metal063_Color` BC1 | 1.656 | **0.762** | +1.30 dB |
| `Rock064_Color` BC1 | 1.590 | **0.718** | +1.28 dB |
| `Wood095_Color` BC1 | 1.438 | **0.780** | +1.29 dB |

Ratio below 1 means rusty_dds is faster. Byte-identical throughout — the payload
hashes are frozen and the build fails if one moves.

The one quality loss on that board, named: **`Wood095_NormalGL` BC5S at
−0.51 dB.** It is the price of defaulting the BC4/BC5 signed window sweep off,
which cost 3–5× the encode time for 0.05–0.61 dB on maps we already led. That
trade is recorded in `BC45_SIGNED_WINDOW`, and `RUSTY_DDS_BC45S_WINDOW=1` buys
it back under the `__tuning` feature.

The synthetic grid row is stated plainly rather than aggregated away: it is 54
synthetic content×context cases, and **DirectXTex is genuinely higher on 17 of
them** — mostly BC2 and volume-texture BC1/BC2/BC3, where it holds a few tenths
of a dB. rusty_dds improved on that grid over the encoder campaign (12 → 19
higher, absorbing ties), but it does not sweep it.

Notes on those numbers (2026-08 encoder campaign):

- Peer encode flag for BC7: `TEX_COMPRESS_BC7_QUICK` (mode-6 class, matches our encoder).
- rusty encode uses strip parallelism at ≥4096 blocks; DirectXTex peer is
  `TEX_COMPRESS_DEFAULT` (no `TEX_COMPRESS_PARALLEL`).
- Every 0.1 quality loss (Bricks/Rock **BC1**, Wood **BC5S**) is erased: BC1
  gained +0.5..+1.6 dB from a PCA seed + iterated least-squares refine, and the
  signed BC4/BC5 window search took Wood BC5S to the ±0.25 dB tie band.
- The trade we name in return: BC4S/BC5S spend most of their former ~3× speed
  headroom on that quality — 3 signed cases now run ~1.10× behind DirectXTex
  (each +0.5..+0.7 dB higher PSNR there, or a tie). BC7 encode is 2× faster
  than 0.1 (~300× vs DirectXTex-QUICK on this box).
- Additional real-content gate in-tree: 16 CryTIF `.tif` (CRYTEK GameSDK) +
  10 USC-SIPI TIFFs via `bench_encode_corpus` — BC3 alpha search alone was
  worth +1.8..+3.2 dB on the CryTIF set. 89 of 102 cases improved vs 0.1.2,
  zero regressed, while whole-corpus encode CPU dropped ~1.17×.
- Proxy corpus is **not** a studio asset pack — drop in your maps for the real gate.

## Performance snapshot

### 0.11.7 against 0.11.6

Same bytes out, less work. BC7 encodes 1.8–2.0× as fast and decodes 5.2× as fast; BC6H encodes 3.7× as fast.

| Encode | One core | All cores, 1024² |
|---|---:|---:|
| BC1 | **1.8–1.9×** | 1.5–1.6× |
| BC3 | **1.8×** | 1.8× |
| BC4 | **1.6×** | 1.4× |
| BC5 | **1.6×** | 1.5× |
| BC7 | **1.8–2.0×** | 1.7–1.9× |
| BC6H | **3.7×** | 3.7× |
| BC1 with RDO (λ = 25) | 1.1× | 1.1× |
| BC7 with RDO (λ = 25) | 1.2× | 1.2× |

| Decode (one core) | To RGBA8 | To float (`decode_rgba_f32`) |
|---|---:|---:|
| BC1 | **2.7×** | 1.4× |
| BC2 | **2.3×** | 1.4× |
| BC3 | **1.8×** | 1.4× |
| BC4 | 1.0× (unchanged) | **3.1×** |
| BC5 | 1.0× (unchanged) | **3.7×** |
| BC7 | **5.2×** | **3.2×** |

On a whole 2048² BC7 texture, where 0.11.6 already used every core, decoding to RGBA8 is 1.6× as fast.

Measured on an Intel i7-14650HX under Windows 11 against the 0.11.6 published on crates.io: both versions
take turns in one process for 31 rounds, and the figure is the median ratio. 0.11.6 against itself stayed
within 1.2% on one core and 5.1% on all cores. The benchmark stops if the two versions produce different
bytes. The gains come from AVX2 kernels, chosen at run time; a CPU without AVX2 or a build without the
`simd` feature runs the scalar code, which was not timed.

```sh
cargo run --release --manifest-path bench/paired/Cargo.toml          # one core
cargo run --release --manifest-path bench/paired/Cargo.toml -- all   # all cores
```

Zstandard-compressed KTX2 files (feature `ktx2-zstd`) open 1.2–1.5× as fast, thanks to `rusty_zstd` 0.5.11.

### Earlier releases

The tables below were measured when each release came out. "Now" in them means that release, not 0.11.7.

Full per-case ledger (102 cases × PSNR + pinned wall) reproduces from the repo:

```sh
cargo run --release --example bench_encode_corpus   # quality + speed, per case
cargo run --release --example harvest_rdo           # rate/quality ladder (deflate)
powershell -File bench/ab_encode.ps1                # pinned ABBA A/B harness
```

**Encoder vs the 0.1.2 release** — real-content corpus, 102 cases (ambientCG PNG +
16 CryTIF from CRYTEK GameSDK + 10 USC-SIPI TIFF). Both arms run the *same*
harness; only the library differs, with 0.1.2 built from commit `286d070`.
Speed is that harness's best-of-N per case, summed.

| | 0.1.2 | now |
|---|---|---|
| Cases with higher PSNR | — | **85 / 102**, **0 regressed** |
| Whole-corpus encode | 0.851 s | **0.644 s** (1.32× less) |
| BC7 (25 cases) | 575 ms | **211 ms** (2.73×) |
| Largest single-case gain | — | **+13.53 dB** (BC7, `crytif_startscreen`) |

Four of the 102 cases are lossless (infinite PSNR) and cannot move, so the quality
row compares the 98 lossy ones: 85 higher, 13 unchanged, none worse. The absolute
seconds differ from earlier revisions of this table because they now come from the
`bench_encode_corpus` command below rather than an unrecorded protocol — the
ratios are what carry over.

**BC7 encode** — 512², forced serial, process-pinned, **process CPU time**, 14
paired samples with the leading arm alternated, against 0.3.30. Byte-identical
throughout. **Three** fixtures, because BC7's mode gates partition on alpha and a
fixture that never enters a mode cannot measure a change to it. The default one
never enters mode 4 at all — its alpha varies by under one code across a 4-pixel
span, so `a_hi - a_lo > 2` never fires — and only fully-opaque alpha reaches mode
1, whose gate is `a_lo == 255`:

| fixture | 0.3.30 | now | verdict |
|---|---|---|---|
| alpha-structured (modes 4 + 5 both run) | 112.7387 ms | **41.1241 ms** | 12/12, z = +3.46, **+63.5%** (2.74×) |
| opaque (mode 1 runs; 4 and 5 do not) | 47.9601 ms | **32.7691 ms** | 12/12, z = +3.46, **+31.7%** (1.46×) |
| default | 45.5729 ms | **30.5989 ms** | 12/12, z = +3.46, **+32.9%** (1.49×) |

```sh
# PROBE_ALPHA=1 for the alpha-structured fixture, PROBE_OPAQUE=1 for the opaque one
PROBE_FMT=bc7 PROBE_ALPHA=1 cargo run --release --example probe_encode_serial --manifest-path sim/Cargo.toml
```

**Block decode** — every BCn decoder is now vectorised. 512², process-pinned,
**process CPU time**, 12 paired samples per format with the leading arm alternated,
against 0.3.27. All byte-identical; each kernel is oracle-tested against the scalar
twin it replaces.

| Format | 0.3.27 | now | verdict |
|---|---|---|---|
| BC1 | 0.2031 ms | **0.1309 ms** | 12/12, z = +3.46, **+35.6%** |
| BC2 | 0.3278 ms | **0.1390 ms** | 12/12, z = +3.46, **+57.6%** |
| BC3 | 0.4193 ms | **0.2259 ms** | 12/12, z = +3.46, **+46.1%** |
| BC4 | 0.1813 ms | **0.0912 ms** | 12/12, z = +3.46, **+49.7%** |
| BC5 | 0.2077 ms | **0.1651 ms** | 12/12, z = +3.46, **+20.5%** |
| BC6H | 0.9635 ms | **0.5078 ms** | 12/12, z = +3.46, **+47.3%** |

```sh
DEC_FMT=bc1 cargo run --release --example probe_dec --manifest-path sim/Cargo.toml
```

**Non-power-of-two surfaces — the 0.9.0 headline.** The surface-kernel dispatch
required `width % 4 == 0 && height % 4 == 0`, but the kernels only ever needed
*whole blocks*; a partial last column or row is the sole unsafe part. Every NPOT
surface therefore ran fully scalar, and `1020×1023` — width perfectly aligned,
one odd row — paid the same penalty as the fully unaligned case. The dispatch
now peels: the kernel runs the interior, the edge blocks go scalar. **NPOT is at
parity with aligned.** Ratios are the penalty the old gate imposed, same pixel
count (1024² vs 1023² / 1020×1023), interleaved ABBA, byte-identical:

| Format | penalty removed |
|---|---|
| BC1 | **3.3–3.5×** |
| BC2 | **3.8–4.0×** |
| BC3 | **2.9–3.1×** |
| BC4 | **6.3–6.5×** |
| BC5 | **3.1–3.6×** |
| BC7 | **2.4–3.1×** (it lost the direct write *and* thread parallelism) |

**Block-decode kernels, further.** The BC4/BC5 and BC3 palettes are now built in
registers inside the gather kernel rather than scalar beside it, and the BC4/BC5
index unpack no longer uses `pdep`:

| Change | Result |
|---|---|
| BC4/BC5 palette in-register | BC5 **1.65×** (0.84 → 0.51 ns/px), BC4 1.35–1.5× |
| BC3 alpha palette in-register (`pmulhi` reciprocals) | BC3 **1.4×** (1.21 → 0.82 ns/px) |
| `pdep` → `pshufb` index unpack | BC4 1.17×, and **AMD Zen 1/Zen 2 stop being excluded** from the BC4/BC5 kernels entirely (their microcoded `pdep` had forced those parts to the scalar path) |

**Encode-side plumbing.** Byte-identical throughout; the mip chain was the seam:

| Change | Result |
|---|---|
| Mip chain: encode from source + recycled ping-pong buffers | **3.05×** on a 1024²×11-level chain |
| Mip box filter, vectorised (SSSE3, AVX2 twin) | **12.4×**; the even-dimension gate it shipped behind was over-strict, worth a further **29×** on NPOT levels |
| Volume (2×2×2) and 1×N chain-tail filters | **36×** / **10.7×** — neither had a kernel before |
| BGRA8 ↔ RGBA8 swizzle (`pshufb`, shared by decode and encode) | **3.14×** |
| BC4/BC5 surface span pre-pass (one pass, all four channels) | **2.35×**, ~4.7× on BC5 flat content |
| BC7 PCA colour seed, vectorised | **1.52×** |

**Rate-distortion optimization** (opt-in, `λ=0` is byte-identical — verified by payload
hash on all 102 cases). Rate is *measured*: payloads deflated at level 8, the same channel
a zip-based game archive uses.

| Format | λ | Compressed size | Quality |
|---|---|---|---|
| BC1 | 25 | **−7.1%** | **+0.17 dB** |
| BC1 | 50 | **−10.4%** | **+0.11 dB** |
| BC1 | 100 | −15.6% | −0.07 dB |
| BC7 | 4 | −2.2% | **+0.03 dB** (all 30 maps smaller) |
| BC7 | 10 | **−3.8%** | **+0.02 dB** |
| BC7 | 50 | −14.9% | −0.31 dB |

Candidates are always legal BCn blocks, so conformance is free — RDO changes only the
rate/quality point, never decodability. Cost is ~3.5× encode on affected formats, cook-time
only. Distribution matters more than the mean here: at BC7 λ=4 every map shrinks, 26 of 30
improve and 4 land within 0.003 dB; per-block damage is scaled by the error a block already
carries, and exact blocks are never touched.

**BC6H** (`decode_rgba_f32` + `encode_bc6h_uf16`, mode 11): Polyhaven CC0 HDRIs round-trip at
**48.0–56.6 dB** log-PSNR. Encoding runs at about 120 Mpx/s on one core (i7-14650HX, a 64×64 crop of
`golden_bay` repeated over 1,024 blocks; `bench/paired`).

| Dimension | Conventional DDS stacks | **rusty_dds (Rust)** |
|---|:---:|:---:|
| Memory-safety (core path) | C/C++ tools historically CVE-prone | **safe Rust** — `forbid(unsafe_code)` without `simd`; with it, `unsafe` is confined to oracle-gated AVX2 kernels |
| Role | container + decode + GPU glue | **container + decode + encode + upload plan** |
| Pure Rust default | often C DirectXTex / vendor SDK | **yes** (`bcdec_rs` decode; in-house encode; no `*-sys`) |
| GPU | API-tied helpers | **API-agnostic** `UploadPlan` + DXGI / wgpu / Vulkan names |
| License + embedding | mixed | **MIT** |

---

## Streaming: zero copy, and your threads

A game does not decode textures; it *streams* them. 0.3 rebuilds that path around
one rule: **rusty_dds allocates nothing you did not ask for, and owns no threads.**

```rust
use rusty_dds::{DdsView, SubresourceId};

// You already hold the bytes — mmap, archive, fs::read. Nothing is copied.
let dds = DdsView::parse(&file_bytes)?;
let plan = dds.upload_plan_compressed(SubresourceId::mip_layer(0, 0))?;

// Or read from anywhere into a buffer you recycle.
let mut buf = Vec::new();
let dds = DdsView::read_into(reader, &mut buf)?;

// Decode into your buffer, split across your job system.
let mut pixels = Vec::new();
dds.decode_rgba8_into(id, &mut pixels)?;
dds.decode_block_rows_into(id, 0..dds.block_rows(id)?, &mut pixels)?;

// HDR has the same two seams — and needs them most. BC6H is the priciest
// format we ship: 26.4 ms serial at 1024^2, 2.7 ms across 24 of your threads.
let mut hdr = Vec::new();
dds.decode_rgba_f32_into(id, &mut hdr)?;
dds.decode_block_rows_f32_into(id, 0..dds.block_rows_f32(id)?, &mut hdr)?;
```

`Dds` still owns its payload and every existing call is unchanged — it is now an
alias for `DdsBase<Vec<u8>>`, with `DdsView<'a> = DdsBase<&'a [u8]>` sharing one
implementation.

**Measured against Microsoft DirectXTex** in [`sim/`](https://github.com/Remade-With-Rust/rusty_dds/blob/master/sim/) — a deterministic
texture-streaming replay on D3D11 and Vulkan, pinned, ABBA-interleaved, N=7,
1024² BC7/BC1/BC5/BC4, 192 textures, 10 500 frames. Both stacks are gated on
handing the GPU byte-identical data:

| | DirectXTex (`DDSTextureLoader` path) | rusty_dds |
|---|---:|---:|
| Container parse, total | 2.121 ms | **1.699 ms** |
| Allocations per run | 45 162 | **45 162** |
| Streaming CPU | 497.9 ms | 508.0 ms (inside the noise) |
| Frame cost p99 | 0.580 ms | 0.592 ms (inside the noise) |
| Uploaded bytes | 822.2 MiB | 822.2 MiB (identical) |

Where each number came from, including the ones that went against us:
[docs/plans/optimization-plan.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/plans/optimization-plan.md).

## ASTC

Every number here comes from a committed artifact that records its command, machine and date.

- **Conformance.** The decoder matches ARM astcenc 5.7.1 byte for byte in all six decode cells
  (sRGB/linear LDR × 8-bit/half-float, HDR RGB + LDR alpha, HDR). That covers 506,671,729
  random, mutated and natural blocks across all 24 footprints with 0 differing bytes, plus a
  census of 2,888 (footprint, class) cells.
  [docs/artifacts/astc-conformance.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/artifacts/astc-conformance.md)
- **Decode speed.** Single thread, 8-bit output, four 2048² textures at 4x4, 6x6, 8x8 and
  12x12, ABBA with a null arm, under rusty_alloc. Measured: **1.9× to 2.8×** `astc-decode`
  0.3.1 and `texture2ddecoder` 0.1.2 (neither is bit-exact with astcenc), and **1.45× to
  2.1×** `astcenc-avx2 -dl -j 1`.
  [docs/artifacts/astc-decode-vs-baselines.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/artifacts/astc-decode-vs-baselines.md)
- **Encode quality.** Mean PSNR gap against astcenc 5.7.1 at the same preset name, 8 Kodak
  images, six footprints: `Fastest` −0.16 to +0.10 dB, `Fast` −0.03 to +0.19 dB, `Medium`
  −0.31 to −0.46 dB. Every emitted block decodes identically in astcenc.
  [docs/artifacts/astc-encode-quality.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/artifacts/astc-encode-quality.md)
- **Encode speed.** Scalar code, at equal quality against `astcenc-none` (its `-quality`
  bisected to our PSNR). `Fast` runs at 0.65× to 0.86× of astcenc's speed, and `Medium` at
  0.50× to 0.64× (12x12 is the slowest point). Against `astcenc-avx2`: 0.17× to 0.31×. [docs/artifacts/astc-encode-speed.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/artifacts/astc-encode-speed.md)

The encoder is written from the ASTC specification. astcenc is used only as a black-box
oracle (`tools/astc-oracle`, outside the dependency graph), and no astcenc source is
translated. Other pure-Rust ASTC encoders exist on crates.io (for example `ktx-rs`, which
ports astcenc, and `oxideav-dds`).

## Install

```toml
rusty_dds = "1.0.0-rc.1"
# decode-only, zero unsafe (e.g. WASM loaders):
# rusty_dds = { version = "1.0.0-rc.1", default-features = false, features = ["decode"] }
```

| Feature | Default | Provides |
|---------|---------|----------|
| `decode` | yes | `decode_rgba8`, `decode_rgba_f32` (every format: BC6H, BCn, float / 16-bit / packed uncompressed), `bcdec_rs` |
| `encode` | yes | `encode_from_rgba8`, `encode_bc6h_uf16`, `EncodeLayout`, `EncodeQuality`, opt-in RDO |
| `simd` | yes | AVX2 encode and decode kernels — runtime-detected, scalar fallback, **byte-identical output**. Turn it off for a build the compiler proves contains no `unsafe`. |
| `astc` | yes | The `astc` module: ASTC decode and encode, `.astc`, KTX and KTX2 files, and ASTC inside DDS. |
| `ktx2-zstd` | **no** | Opens Zstandard-compressed KTX2 files (`astc::ktx::ktx2_inflate`) through `rusty_zstd`. Needs Rust 1.85. |
| `ktx2-zlib` | **no** | Opens zlib-compressed KTX2 files, same function, through `rusty_zlib`. Needs Rust 1.75. |
| `__tuning` | **no** | Development only. Re-opens the frozen encoder constants to `RUSTY_DDS_*` environment overrides for campaign sweeps. Never ship with it on — output would stop being a pure function of its inputs. |

Always on: container R/W, zero-copy `DdsView`, `SubresourceId` / `surface()`,
`decode_content()`, `UploadPlan` / `GpuFormat`.

**The same input gives the same bytes on every machine.** An encoded payload depends only on
the source pixels, the `EncodeLayout` and the version of `rusty_dds`: not on the CPU, the number
of cores, the operating system or environment variables. `tests/encode_determinism.rs` checks
this with fixed hashes on x86-64, ARM64 and WebAssembly. Patch releases never change these bytes;
see [docs/stability.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/stability.md). (With RDO, versions up to 0.11 did depend on the
number of cores.)

Oldest Rust: **1.73**, built in CI on every change. Moving to 1.0: [docs/migration-1.0.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/migration-1.0.md). Changes: [CHANGELOG.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/CHANGELOG.md). Migrating from `ddsfile`: [docs/migration-ddsfile.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/migration-ddsfile.md).

## Untrusted input

To report a security problem, see [SECURITY.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/SECURITY.md).

`Dds::read` reads to end-of-stream with no cap — correct for a file on disk,
wrong for bytes off a network or out of a mod archive. For those:

```rust
use rusty_dds::{Dds, Error};

match Dds::read_limited(reader, 64 * 1024 * 1024) {
    Err(Error::SizeLimitExceeded { limit, .. }) => { /* refuse, nothing buffered past the budget */ }
    other => { let _ = other?; }
}
# Ok::<(), Error>(())
```

Every size computation downstream of the header uses checked arithmetic, so a
header whose declared geometry cannot exist fails closed instead of wrapping
into a size that would then slice the payload. Two harnesses hold that line:
`tests/parser_robustness.rs` (pure Rust, stable, deterministic, runs on every
`cargo test`) and [`fuzz/`](https://github.com/Remade-With-Rust/rusty_dds/blob/master/fuzz/README.md) (cargo-fuzz, opt-in, excluded from
the published package so no C toolchain enters the shipped graph). Both drive
the same `tests/common/driver.rs`. Anything either one finds is pinned in
`tests/fixtures/regressions/` and replayed forever. CI fuzzes every target once a week.

## Quick start

```rust
use rusty_dds::{Dds, EncodeLayout, DecodeContent, SubresourceId, UploadPath};
use std::fs::File;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = File::open("texture.dds")?;
    let dds = Dds::read(&mut file)?;
    let id = SubresourceId::mip_layer(0, 0);

    let plan = dds.upload_plan_compressed(id)?;
    assert_eq!(plan.path, UploadPath::Compressed);
    let _blocks = &dds.data[plan.data_offset..plan.data_offset + plan.data_len];

    let img = dds.decode_rgba8(id)?;
    let roundtrip = Dds::encode_from_rgba8(
        &img.pixels,
        EncodeLayout::flat_2d(DecodeContent::Bc7, img.width, img.height),
    )?;
    let _ = roundtrip;
    Ok(())
}
```

```sh
# Unified CLI
cargo run --bin rusty-dds -- info path/to/file.dds
cargo run --bin rusty-dds -- decode path/to/file.dds -o out.rgba
cargo run --bin rusty-dds -- encode --width 64 --height 64 --format bc7 pixels.rgba -o out.dds

# Corpus bake-off vs DirectXTex (optional local harness; not in this repo)
python corpus/fetch_ambientcg.py   # once
cargo run --release --example harvest_corpus_vs_dxtex
cargo run --release --example harvest_corpus_decode_vs_dxtex

# Matrices + fixtures
cargo test --tests
cargo run --example gen_fixtures
cargo bench --bench parse_ab
cargo bench --bench decode_ab
```

## Features

- **Container** — Magic, `Header` / `Header10`, D3D + DXGI formats, mips/array/cube/volume.
- **Surfaces** — Typed `SubresourceId`, fail-closed ranges, cubemap helpers.
- **Decode** — LDR matrix → `ImageRgba8` (sRGB = stored bytes). Oracle: `bcdec_rs`.
- **Encode** — Same matrix in; mips via box filter; BC7 modes 1/4/5/6; `EncodeQuality::{Quality,Fast}`.
- **RDO** — Opt-in rate-distortion optimization for BC1/BC7, set per encode call
  via `EncodeLayout::with_rdo(Rdo::lambda(λ))`: smaller *compressed* payloads at
  parity-or-better quality. `Rdo::Off` (the default) is byte-identical to the
  plain encoder, gated by payload hash in `tests/encode_determinism.rs`.
- **HDR and wide formats** — `decode_rgba_f32` decodes BC6H, BC4/BC5 at full precision, and
  float / 16-bit / packed uncompressed layouts (`R16G16B16A16_FLOAT`, `R16_UNORM`, `R10G10B10A2`, …;
  full list in [docs/formats.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/formats.md)). UF16 mode-11 encode (`encode_bc6h_uf16`).
  Notes: [docs/artifacts/encode-quality.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/artifacts/encode-quality.md).
- **ASTC** — `rusty_dds::astc` (feature `astc`, on by default): decode of every 2D and 3D
  footprint and all six decode cells, bit-exact with ARM astcenc 5.7.1; an encoder for LDR
  (presets `Fastest` to `Exhaustive`), 3D, and a first HDR version; `.astc`, KTX 1.0 and
  KTX 2.0 containers, and ASTC inside DDS. Measured numbers are in [ASTC](#astc) below.
- **GPU plans** — `upload_plan_compressed` / `upload_plan_decoded_rgba8` (Vulkan / wgpu / DXGI
  names; no graphics API dependency).
- **CLI** — `rusty-dds info|decode|encode|retag`.
- **Measured** — ambientCG corpus boards + Criterion parse/decode A/B.

### Capability table

| Capability | Status |
|---|---|
| D3D9 FourCC + DX10 DXGI container | ✅ |
| `SubresourceId` / `surface()` | ✅ |
| LDR decode (BC1–5 U/S, BC7, RGBA/BGRA) × contexts | ✅ |
| GPU upload plan (API-agnostic) | ✅ |
| LDR encode (same matrix) | ✅ |
| Feature-gated `decode` / `encode` | ✅ Phase 5 |
| BC6H / float HDR | ✅ decode (`decode_rgba_f32`) · ✅ encode UF16 mode-11 (`encode_bc6h_uf16`) |
| Float / 16-bit / packed uncompressed | ✅ decode (`decode_rgba_f32`) |
| ASTC (2D + 3D, LDR + HDR; `.astc`, KTX, KTX2, DDS) | ✅ decode (bit-exact with astcenc 5.7.1) · ✅ encode LDR / 3D · HDR encode first version |

## Architecture

```text
┌─────────────────────────────────────────────────────────┐
│  rusty_dds                                              │
│                                                         │
│  container   — Header / Header10 / Dds read-write  ✅   │
│  content     — DecodeContent classification        ✅   │
│  surface     — SubresourceId / SurfaceView         ✅   │
│  decode      — → ImageRgba8          [feature]     ✅   │
│  encode      — ImageRgba8 → DDS      [feature]     ✅   │
│  upload      — UploadPlan / GpuFormat              ✅   │
└─────────────────────────────────────────────────────────┘
```

Plan: [docs/plans/texture-pipeline.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/plans/texture-pipeline.md) ·
Formats: [docs/formats.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/formats.md).

## Platform support

| Platform | Status |
|---|---|
| Windows / macOS / Linux (x86-64) | ✅ SSE2 / SSSE3 / AVX2, runtime-detected |
| aarch64 (Apple silicon, ARM servers) | ✅ builds and passes; NEON block-decode kernels — see the caveat below |
| Web (WASM) | ✅ decode and encode, on one thread; the encoder hashes are checked under `wasmtime` |

**aarch64 in 0.9.0, stated precisely.** Before this release the crate did **not
compile** for aarch64 with default features — five `cfg` attributes were missing,
so the scalar fallback everything depended on had never once been built. That is
fixed, and `cargo check --tests --lib --target aarch64-unknown-linux-gnu` is now
part of the release gate across all six feature combinations. NEON kernels for
the BC7 interpolation path have landed and their scalar-oracle tests **execute**
— 26/26 decode tests pass under `qemu-aarch64`, including all eight BC7 mode
oracles. **Emulation proves correctness, not speed: no timing has been taken on
real ARM silicon, and this release claims none.**

## Remade With Rust

**Remade With Rust** ([Mata Network](https://www.mata.network)) rebuilds essential
C/C++ tools in Rust — memory safety, predictable performance, permissive license.

Part of the same family as **[remade_ffmpeg_rs](https://github.com/Remade-With-Rust/remade_ffmpeg_rs)** —
FFmpeg remade in Rust for memory-safe encode/decode and the broader Remade media stack
(H.264, AV1, Opus, PNG/JPEG, and more).

→ **[github.com/Remade-With-Rust/rusty_dds](https://github.com/Remade-With-Rust/rusty_dds)** ·
**[github.com/Remade-With-Rust/remade_ffmpeg_rs](https://github.com/Remade-With-Rust/remade_ffmpeg_rs)**

## License

MIT — [LICENSE-MIT](https://github.com/Remade-With-Rust/rusty_dds/blob/master/LICENSE-MIT). Upstream copyright (c) 2018 Michael Dilger and
`ddsfile` contributors retained. Attribution for included third-party work
(notably the `bcdec_rs` BC7 partition table) and corpus provenance:
[THIRD-PARTY-NOTICES.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/THIRD-PARTY-NOTICES.md).

**MIT, permanently.** 100% of the shipping code path is MIT — every format,
every optimization, every RDO mode. (Other Remade With Rust crates are MIT OR Apache-2.0; this
one keeps the license of `ddsfile`, which it grew from.) No paid tier, no feature held back, no
future relicense, no CLA assigning us your copyright. Fork it, vendor it, ship
it commercially, owe us nothing. Studios that want a λ calibrated on *their*
corpus, an SLA, or integration work can buy that as a service — the model, and
the things we commit to never selling, are written down in
[docs/commercial-model.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/commercial-model.md).

## Trademark

"Remade With Rust", "Mata", and "Mata Network" are marks of Mata Network. DDS /
DirectDraw / DirectX are marks of their respective owners; this project is not
affiliated with Microsoft.
