# What 1.x guarantees

`rusty_dds` follows [Semantic Versioning](https://semver.org/). This page says
what that means for a texture library, where the output bytes matter as much as
the function signatures.

## The API

Code that compiles against 1.0 compiles against every later 1.x release. CI runs
`cargo-semver-checks` against the latest published version on every change.

Three kinds of types:

- **Can grow.** Marked `#[non_exhaustive]`: `Error`, `DxgiFormat`, `D3DFormat`,
  `DecodeContent`, `HdrDecodeContent`, `EncodeLayout`, `EncodeQuality`, `Rdo`,
  `DecodeOptions`, `SingleChannel`, `ImageRgba8`, `ImageRgbaF32`, `SurfaceView`,
  `UploadPlan`, `GpuFormat`, `Ktx2Options`, `Ktx2Compression` and the ASTC option, report and container types.
  Match them with a `_` arm and build them with their constructors.
- **Fixed by the file format.** `Header10`, `PixelFormat`, `AlphaMode`,
  `D3D10ResourceDimension`, `CubemapFace`, `Dds` / `DdsView`. They keep exactly
  the fields and variants they have.
- **Written out by callers.** `NewDxgiParams`, `NewD3dParams`, `SubresourceId`.
  They keep exactly the fields they have; anything new gets its own constructor.

Not covered, and free to change in any release:

- features whose name starts with `__`, and anything marked `#[doc(hidden)]`;
- the wording of error messages and `Debug` output;
- which `Error` variant an invalid file gives. That it is an error is covered;
- the text printed by the `rusty-dds` program;
- speed and memory use.

## The bytes

**Decoding.** The pixels decoded from a valid file do not change within 1.x,
except to fix a result that is wrong by the format's specification.

**Encoding.** The encoded bytes depend only on the source pixels, the
`EncodeLayout` and the version of `rusty_dds`. They do not depend on the
machine: not on the processor, the number of cores, the operating system, the
`simd` feature or environment variables. `tests/encode_determinism.rs` and
`tests/astc_determinism.rs` check this with fixed hashes on x86-64, ARM and
WebAssembly.

| Release | Encoded bytes |
|---|---|
| Patch (1.0.x) | identical |
| Minor (1.x.0) | may change, for higher quality or a bug fix, and the changelog says so for each format |

The bytes `write_ktx2` compresses with Zstandard may change in any release, when `rusty_zstd` compresses better.
What they decompress to does not.

If you cache encoded textures by source and settings, put the minor version in
the key. A change to encoded bytes never changes whether a decoder can read
them.

## The oldest supported Rust

| Build | Rust |
|---|---|
| The library with any features except the two below | 1.73 |
| With `ktx2-zlib` | 1.75 |
| With `ktx2-zstd` | 1.85 |

Raising one of these is a minor release, never a patch, and never to a Rust
version younger than twelve months. CI builds all three.

## Platforms

Tested on every change: x86-64 Linux, and ARM64 Linux and WebAssembly for the
encoders. Vector instructions are chosen at run time, so one build runs on every
x86-64 processor.

## Support

Bug fixes go to the latest 1.x release. Security fixes:
[SECURITY.md](../SECURITY.md).
