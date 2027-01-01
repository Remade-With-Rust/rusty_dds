# Moving to 1.0

Most programs only change the version number:

```toml
rusty_dds = "1"
```

Everything that can stop a program from compiling, or change what it gets, is on
this page. What stays the same from here on is in [stability.md](stability.md).

## Changes to the API since 0.11

| 0.11 | 1.0 | What to do |
|---|---|---|
| `get_main_texture_size() -> Option<u32>` | `Option<u64>` | Textures past 4 GiB now work. Drop the cast, or use `usize::try_from` |
| `get_array_stride() -> Result<u32, _>` | `Result<u64, _>` | The same |
| `get_num_array_layers()` of a cubemap with a DX10 header gives the number of cubes | the number of faces, six per cube, as for other cubemaps and in `ddsfile` | For the number of cubes, call `cube_count()` |
| `ImageRgba8 { width, height, depth, pixels }` | `ImageRgba8::new(width, height, depth, pixels)` | Reading the fields is unchanged |
| `ImageRgbaF32 { .. }` | `ImageRgbaF32::new(..)` | The same |
| `match` on `VkAstcKind` | needs a `_` arm | Add one |
| `DxgiFormat`, `AlphaMode` and `D3D10ResourceDimension` implement `num_traits::FromPrimitive` and `ToPrimitive` | `DxgiFormat::from_u32(n)` and `format as u32` | Remove `use num_traits::FromPrimitive`; the call itself is the same |
| `Error::General`, `Error::Fmt`, and `Error` from `String`, `&str` and `fmt::Error` | removed | The library never returned them. Use an error type of your own |
| `rusty_dds::reference::reference_rgba8` | removed | It was a test helper. Use `bcdec_rs` directly. `astc::reference` stays |
| Programs `ddsinfo` and `retag` | `rusty-dds info` and `rusty-dds retag` | They were deprecated |
| Feature `tuning` | `__tuning` | For development of this crate only |

`num-traits` and `enum-primitive-derive` are no longer dependencies.

## Changes to encoded bytes since 0.11

Plain BC1 to BC5, BC7 and ASTC encodes give the same bytes as 0.11.7. These do
not:

| Encode | What changed |
|---|---|
| BC1 and BC7 with `Rdo` | 0.11 gave different bytes on machines with different numbers of cores. Now every machine gives the same. BC1 also weighs size against quality the same way for every candidate |
| BC6H with values above 31743 (half-float bits), near the largest the format holds | The second fit of the endpoints now uses the largest endpoint instead of 0 |

If you cache encoded textures, encode these again.

## Fixed since 0.11

- Encoding an image of 512 blocks or more (about 96 x 96 pixels) no longer
  panics on WebAssembly and other targets that cannot start threads.
- `get_data` reaches every face of a cubemap with a DX10 header. Before, it refused
  all but the first.
- `Rdo` on BC7 without the `decode` feature is now `Error::UnsupportedFormat`.
  Before, it was ignored without a word.
- `ImageRgba8::pixel` works on images with more than 2^30 pixels.
- `Header::new_d3d` and `Header::new_dxgi` return an error when the size does not
  fit the header. Before, they panicked in debug builds.

## Coming from 0.9

Version 0.9 had two bugs in its BC7 encoder that many projects work around.
Both are fixed, so you can remove the workarounds:

- `debug-assertions = false` for `rusty_dds` in `[profile.dev]`: the assertion
  that ordinary images failed is gone since 0.10.
- turning off `simd`: the misaligned reads in the AVX2 code are fixed since 0.11.5.
