# Migrating from `ddsfile`

`rusty_dds` started as a fork of [`ddsfile`](https://crates.io/crates/ddsfile)
and keeps its container API, so most code only needs a new import. It adds
decoding, encoding and GPU upload plans.

```toml
# before
ddsfile = "0.6"

# after
rusty_dds = "1"
# reading and writing files only, like ddsfile:
# rusty_dds = { version = "1", default-features = false }
```

```rust
// before: use ddsfile::{Dds, DxgiFormat, NewDxgiParams};
use rusty_dds::{Dds, DxgiFormat, NewDxgiParams};
```

## What is the same

`Dds::read`, `write`, `new_d3d`, `new_dxgi`, the `get_*` methods, `Header`,
`Header10`, `PixelFormat`, `FourCC`, the flag types, and the parameter structs
with their fields.

## What is different

| `ddsfile` | `rusty_dds` |
|---|---|
| Sizes are `u32` | `get_main_texture_size` and `get_array_stride` are `u64` |
| `DxgiFormat::from_u32` through `num_traits::FromPrimitive` | `DxgiFormat::from_u32`, no import needed |
| `Error::General`, `Error::Fmt` | not there; `Error` is `#[non_exhaustive]`, so match it with a `_` arm |
| Planar video formats (`NV12`, `P010`, ...) have no array stride, and `YUY2`, `Y210` and `Y216` rows of odd width end in half a pixel pair | sizes as DirectXTex computes them |

## What you gain

- `DdsView` reads a file without copying it.
- `Dds::read_limited` stops at a size you choose, for files you do not trust.
- `surface()` and `SubresourceId` find a mip level, layer or cube face.
- `decode_rgba8`, `decode_rgba_f32` and `encode_from_rgba8`.
- `upload_plan_compressed` gives offsets and pitches for Vulkan, wgpu and D3D.

`tests/vs_ddsfile.rs` compares the two for every format. `cargo bench --bench parse_ab` compares their reading speed.

## Coming from `image_dds`

`image_dds` converts between DDS and the `image` crate's types. `rusty_dds` does
not use the `image` crate: it takes and gives plain RGBA bytes or floats, which
`image::RgbaImage::from_raw` accepts.
