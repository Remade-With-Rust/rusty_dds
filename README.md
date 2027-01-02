# rusty_dds

[![Crates.io](https://img.shields.io/crates/v/rusty_dds.svg)](https://crates.io/crates/rusty_dds)
[![Docs.rs](https://img.shields.io/docsrs/rusty_dds)](https://docs.rs/rusty_dds)
[![CI](https://github.com/Remade-With-Rust/rusty_dds/actions/workflows/build-gates.yml/badge.svg?branch=master)](https://github.com/Remade-With-Rust/rusty_dds/actions/workflows/build-gates.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](https://github.com/Remade-With-Rust/rusty_dds/blob/master/LICENSE-MIT)
![Rust 1.73+](https://img.shields.io/badge/rust-1.73%2B-informational)

**Read, write, decode and encode DDS and ASTC textures in pure Rust.**

`rusty_dds` is a complete texture library for games, engines and asset pipelines. It opens DDS, KTX,
KTX2 and `.astc` files, decodes them to pixels, encodes BC1 to BC7 and ASTC, and tells you how to copy
a texture to the GPU. No C or C++ compiler, no system libraries.

### In The Wild with 8,200 Active Installs

## Why rusty_dds

- **Complete.** BC1 to BC7, ASTC and uncompressed formats, with mip levels, arrays, cubemaps and volumes.
- **Fast.** Encodes and decodes faster than Microsoft's DirectXTex on every texture we compared, at equal or better
  quality on all but one. [See the numbers](#performance).
- **Reproducible.** The same pixels and settings give the same bytes on every machine, whatever its
  processor or number of cores.
- **Safe with untrusted files.** Damaged input gives an error, never a crash. Turn off the `simd` feature and
  the crate contains no `unsafe` code at all.
- **Built for streaming.** Open a texture without copying it, decode into your own buffers, and split the
  work over your own threads.
- **Stable.** [What 1.x guarantees](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/stability.md), for the API and for the encoded bytes.

## Install

```toml
[dependencies]
rusty_dds = "1"
```

Coming from 0.x? Most programs only change the version number:
[moving to 1.0](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/migration-1.0.md). Coming from `ddsfile`?
[Here is the guide](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/migration-ddsfile.md).

## Quick start

**Decode a texture**

```rust,no_run
use rusty_dds::{Dds, SubresourceId};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dds = Dds::read(std::fs::File::open("texture.dds")?)?;

    // Mip level 0 of layer 0, as 8-bit RGBA
    let image = dds.decode_rgba8(SubresourceId::mip_layer(0, 0))?;
    println!("{} x {}, {} bytes", image.width, image.height, image.pixels.len());
    Ok(())
}
```

For HDR and high-precision formats, `decode_rgba_f32` gives floating-point pixels.

**Encode a texture**

```rust,no_run
use rusty_dds::{Dds, DecodeContent, EncodeLayout};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pixels = vec![200u8; 1024 * 1024 * 4]; // R, G, B, A

    let layout = EncodeLayout::flat_2d(DecodeContent::Bc7, 1024, 1024).with_mips(11);
    let dds = Dds::encode_from_rgba8(&pixels, layout)?;
    dds.write(&mut std::fs::File::create("texture.dds")?)?;
    Ok(())
}
```

**Copy a texture to the GPU without decoding it**

```rust,no_run
use rusty_dds::{DdsView, SubresourceId};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::fs::read("texture.dds")?;
    let dds = DdsView::parse(&file)?; // borrows `file`, copies nothing

    let plan = dds.upload_plan_compressed(SubresourceId::mip_layer(0, 0))?;
    let blocks = &dds.data[plan.data_offset..plan.data_offset + plan.data_len];
    println!("{}: {} bytes, {} per row", plan.format.wgpu_name, blocks.len(), plan.bytes_per_row);
    Ok(())
}
```

A plan names the format for wgpu, Vulkan and DXGI, and works with any graphics API.

**Encode ASTC**

```rust,no_run
use rusty_dds::astc::{AstcEncodeOptions, AstcFootprint, AstcPreset, AstcProfile};
use rusty_dds::Dds;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pixels = vec![200u8; 512 * 512 * 4];

    let options = AstcEncodeOptions::new(AstcFootprint::B6X6, AstcProfile::LdrSrgb)
        .with_preset(AstcPreset::Medium);
    let dds = Dds::encode_astc_from_rgba8(&pixels, 512, 512, &options)?;
    dds.write(&mut std::fs::File::create("texture.dds")?)?;
    Ok(())
}
```

Full API documentation is on [docs.rs](https://docs.rs/rusty_dds).

## Formats

| Format | Decode | Encode |
|---|:---:|:---:|
| BC1, BC2, BC3 | ✅ | ✅ |
| BC4, BC5, signed and unsigned | ✅ | ✅ |
| BC6H (HDR) | ✅ | ✅ unsigned values |
| BC7 | ✅ | ✅ |
| ASTC, all 14 flat and 10 volume block sizes | ✅ | ✅ |
| ASTC HDR | ✅ | ✅ basic |
| RGBA8, BGRA8 | ✅ | ✅ |
| Floating-point, 16-bit and packed uncompressed formats | ✅ | — |

| File | Read | Write |
|---|:---:|:---:|
| DDS, with and without the DX10 header | ✅ | ✅ |
| `.astc` | ✅ | ✅ |
| KTX2, with BC1 to BC7 or ASTC content | ✅ | ✅ |
| KTX, with ASTC content | ✅ | ✅ |

The full list, with the exact DXGI and Direct3D names, is in [docs/formats.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/formats.md).

## Performance

**BC1 to BC7.** How many times as fast as Microsoft's [DirectXTex](https://github.com/microsoft/DirectXTex), and the
difference in quality (PSNR, higher is better):

| | Encoding, one core | Encoding, all cores | Decoding, one core | Quality |
|---|---:|---:|---:|---:|
| BC1 | 1.8 to 2.0× | 11 to 17× | 13 to 14× | +0.62 to +1.30 dB |
| BC4 | 1.7 to 3.6× | 10 to 17× | 11 to 16× | +0.40 to +1.89 dB |
| BC5 | 2.2 to 13× | 12 to 30× | 8.6 to 16× | −0.51 to +1.59 dB |
| BC7 | 280 to 320× | 2,100 to 2,700× | 4.2 to 7.4× | +0.42 to +1.20 dB |

Measured with version 1.0.0 on an Intel i7-14650HX with 24 cases from real materials. `rusty_dds` is faster on all 24, and
its quality is higher on 22, equal on one and lower on one. With "all cores", DirectXTex runs as it does by default, on one.

**ASTC.** The decoder gives the same bytes as ARM's `astcenc` 5.7.1 and is 1.45 to 2.1 times as fast as its AVX2
build on one core. The encoder comes within 0.5 dB of `astcenc` on average at the same preset; at equal quality
it runs at 0.35 to 0.45 times the speed of the AVX2 build.

Method, machine, every result and the commands to repeat them:
[docs/performance.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/performance.md).

## Smaller downloads

BC1 and BC7 textures can be encoded so that they compress better in a zip file or game archive. This is called
rate-distortion optimization (RDO), and it is off unless you ask for it:

```rust
use rusty_dds::{DecodeContent, EncodeLayout, Rdo};

let layout = EncodeLayout::flat_2d(DecodeContent::Bc1, 1024, 1024).with_rdo(Rdo::lambda(25.0));
```

| Format | Strength (λ) | Compressed size | Quality |
|---|---:|---:|---:|
| BC1 | 25 | −6.8% | +0.18 dB |
| BC1 | 50 | −10.0% | +0.11 dB |
| BC1 | 100 | −15.2% | −0.05 dB |
| BC7 | 4 | −2.2% | +0.03 dB |
| BC7 | 10 | −3.8% | +0.02 dB |
| BC7 | 50 | −14.9% | −0.31 dB |

Average over 30 textures, compressed with deflate at level 8. The result is an ordinary BC1 or BC7 texture that any
GPU or decoder can read. Encoding takes longer, so use it when you build a release.

## KTX2

BC textures read from and write to KTX2, the file format of glTF and many engines. The blocks are copied as they
are, so nothing is encoded again:

```rust
use rusty_dds::{DecodeContent, Dds, EncodeLayout, Ktx2Options};

let pixels = vec![200u8; 256 * 256 * 4];
let texture = Dds::encode_from_rgba8(&pixels, EncodeLayout::flat_2d(DecodeContent::Bc7, 256, 256).with_mips(9))?;

let mut file = Vec::new();
texture.write_ktx2(&mut file, &Ktx2Options::new().with_srgb(true))?; // sRGB for colours, not for normals

let same = Dds::from_ktx2(&file)?;
# assert_eq!(same.data, texture.data);
# Ok::<(), rusty_dds::Error>(())
```

With the feature `ktx2-zstd`, `.with_compression(Ktx2Compression::Zstd(19))` also compresses each mip level.

## Files you do not trust

`Dds::read` reads to the end of the stream. For downloads, mods and other files from people you do not know, set
a limit:

```rust,no_run
use rusty_dds::{Dds, Error};

fn open(download: impl std::io::Read) -> Result<Dds, Error> {
    Dds::read_limited(download, 64 * 1024 * 1024) // at most 64 MiB
}
```

Sizes from a file's header are always checked before use. Damaged files are part of every test run, and CI fuzzes
the library every week. To report a security problem, see [SECURITY.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/SECURITY.md).

## Cargo features

| Feature | Default | What it adds |
|---|:---:|---|
| `decode` | ✅ | Decoding to 8-bit and floating-point pixels |
| `encode` | ✅ | Encoding, mip levels and RDO |
| `astc` | ✅ | ASTC, and `.astc`, KTX and KTX2 files with it |
| `simd` | ✅ | AVX2 and NEON code, chosen at run time. The output is the same with and without it |
| `ktx2-zstd` | — | KTX2 files compressed with Zstandard: reading, and writing with BC textures. Needs Rust 1.85 |
| `ktx2-zlib` | — | Reading KTX2 files compressed with zlib. Needs Rust 1.75 |

For a small loader with no `unsafe` code:

```toml
rusty_dds = { version = "1", default-features = false, features = ["decode"] }
```

## Platforms

Windows, Linux, macOS and WebAssembly. The fastest code needs a processor with AVX2; everything else, including
processors without it, gives the same results with slower code. ARM64 has NEON code for decoding, tested for
correct output but not yet timed on real hardware. On WebAssembly everything runs on one thread.

The oldest supported Rust version is 1.73.

## Command line

```sh
cargo install rusty_dds

rusty-dds info texture.dds
rusty-dds decode texture.dds -o pixels.rgba
rusty-dds encode --width 1024 --height 1024 --format bc7 pixels.rgba -o texture.dds
rusty-dds retag texture.dds BC7_UNorm_sRGB
```

`pixels.rgba` is raw 8-bit RGBA. Run `rusty-dds --help` for mip levels, cubemaps and ASTC.

## Documentation

- [API documentation](https://docs.rs/rusty_dds)
- [Supported formats](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/formats.md)
- [Performance and how it was measured](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/performance.md)
- [What 1.x guarantees](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/stability.md)
- [Moving to 1.0](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/migration-1.0.md) and [from `ddsfile`](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/migration-ddsfile.md)
- [Changelog](https://github.com/Remade-With-Rust/rusty_dds/blob/master/CHANGELOG.md)

## Remade With Rust

`rusty_dds` is part of [Remade With Rust](https://github.com/Remade-With-Rust) by
[Mata Network](https://www.mata.network): essential C and C++ tools, rebuilt in Rust. Its sister project
[remade_ffmpeg_rs](https://github.com/Remade-With-Rust/remade_ffmpeg_rs) does the same for video and audio. Also from
us: [RAGconverter.com](https://RAGconverter.com), a free online RAG converter.

Questions and bug reports are welcome in the [issues](https://github.com/Remade-With-Rust/rusty_dds/issues). Studios that
need support or integration work: [commercial services](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/commercial-model.md).

## License

[MIT](https://github.com/Remade-With-Rust/rusty_dds/blob/master/LICENSE-MIT), and it stays MIT: no paid edition, no features held back. `rusty_dds` grew
out of [ddsfile](https://github.com/PistonDevelopers/ddsfile), copyright (c) 2018 Michael Dilger and contributors. Other included work
is credited in [THIRD-PARTY-NOTICES.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/THIRD-PARTY-NOTICES.md).

DDS, DirectDraw and DirectX are trademarks of Microsoft. This project is not affiliated with Microsoft.
