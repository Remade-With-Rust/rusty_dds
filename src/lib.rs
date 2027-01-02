// The MIT License (MIT)
//
// Copyright (c) 2018 Michael Dilger
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.

//! Read, write, decode and encode DirectDraw Surface (`.dds`) textures, the same
//! BC1 to BC7 textures in KTX2 files, and ASTC textures in DDS, `.astc` and KTX
//! files.
//!
//! - [`Dds`] owns a texture; [`DdsView`] borrows one from bytes you already have.
//! - [`SubresourceId`] names one mip level, layer and face of it.
//! - [`Dds::decode_rgba8`] and [`Dds::decode_rgba_f32`] give pixels.
//! - [`Dds::encode_from_rgba8`] with an [`EncodeLayout`] makes a texture.
//! - [`Dds::upload_plan_compressed`] says how to copy one to a GPU.
//! - [`Dds::from_ktx2`] and [`Dds::write_ktx2`] read and write KTX2 files.
//! - The [`astc`] module decodes and encodes ASTC and reads its containers.
//!
//! ```
//! use rusty_dds::{Dds, DecodeContent, EncodeLayout, SubresourceId};
//!
//! let pixels = vec![200u8; 64 * 64 * 4]; // R, G, B, A
//! let dds = Dds::encode_from_rgba8(&pixels, EncodeLayout::flat_2d(DecodeContent::Bc7, 64, 64))?;
//! let mut file = Vec::new();
//! dds.write(&mut file)?;
//!
//! let image = Dds::read(&file[..])?.decode_rgba8(SubresourceId::mip_layer(0, 0))?;
//! assert_eq!((image.width, image.height), (64, 64));
//! # Ok::<(), rusty_dds::Error>(())
//! ```
//!
//! For files from people you do not know, use [`Dds::read_limited`]: it stops at
//! a size you choose.
//!
//! # Features
//!
//! | Feature | Default | Provides |
//! |---------|---------|----------|
//! | `decode` | yes | Decoding to 8-bit and float pixels |
//! | `encode` | yes | Encoding BC1 to BC7, with optional rate-distortion optimization |
//! | `astc` | yes | The [`astc`] module; needs `decode`, and `encode` to encode |
//! | `simd` | yes | AVX2 and NEON code, chosen at run time; same output. Off: no `unsafe` in the crate |
//! | `ktx2-zstd` | no | Reading Zstandard-compressed KTX2 files, and writing them with BC textures; needs Rust 1.85 |
//! | `ktx2-zlib` | no | Reading zlib-compressed KTX2 files; needs Rust 1.75 |
//!
//! Reading and writing files, surfaces and GPU upload plans are always there.
//! Features whose name starts with `__` are not part of the API.
//!
//! # Stability
//!
//! What stays the same within 1.x, for the API and for the encoded bytes, is in
//! [docs/stability.md](https://github.com/Remade-With-Rust/rusty_dds/blob/master/docs/stability.md).

#![cfg_attr(not(feature = "__astc_internals"), warn(missing_docs))]
// Parts shared by several features have fewer users when one of them is off, or
// on a CPU with fewer vector kernels.
// The default build still reports anything nobody uses.
#![cfg_attr(
    not(all(
        feature = "decode",
        feature = "encode",
        feature = "simd",
        feature = "astc",
        target_arch = "x86_64"
    )),
    allow(dead_code)
)]
#![cfg_attr(docsrs, feature(doc_cfg))]
// The memory-safety claim is compiler-enforced, not asserted: without the
// `simd` feature the crate cannot contain a single `unsafe` block. With it,
// `unsafe` is confined to the `#[target_feature]` AVX2 and NEON kernels, each
// proven bit-exact against its scalar twin and reachable only behind a runtime
// CPU check.
#![cfg_attr(not(feature = "simd"), forbid(unsafe_code))]

#[macro_use]
extern crate bitflags;

// The ASTC core uses `alloc` paths only (no `std`), so it can move into a
// `no_std` crate later.
extern crate alloc;

/// Compiles the examples in the README.
#[cfg(all(doctest, feature = "decode", feature = "encode", feature = "astc"))]
#[doc = include_str!("../README.md")]
struct Readme;

mod c_enum;

mod error;
pub use error::*;

mod format;
pub use format::{D3DFormat, DataFormat, DxgiFormat, FourCC, PixelFormat, PixelFormatFlags};

mod header;
pub use header::{Caps, Caps2, Header, HeaderFlags};

mod header10;
pub use header10::{AlphaMode, D3D10ResourceDimension, Header10, MiscFlag};

mod surface;
pub use surface::{CubemapFace, SubresourceId, SurfaceView, SurfaceViewMut};

mod ktx2;
pub use ktx2::{Ktx2Compression, Ktx2Options};

mod content;
pub use content::{DecodeContent, HdrDecodeContent, ImageRgba8, ImageRgbaF32};

#[cfg(all(
    feature = "simd",
    any(target_arch = "x86_64", target_arch = "aarch64"),
    any(feature = "decode", feature = "encode")
))]
mod simd_tables;

#[cfg(all(
    feature = "simd",
    target_arch = "x86_64",
    any(feature = "decode", feature = "encode")
))]
mod swizzle;

#[cfg(feature = "decode")]
mod decode;

#[cfg(all(feature = "astc", feature = "decode"))]
#[cfg_attr(docsrs, doc(cfg(all(feature = "astc", feature = "decode"))))]
pub mod astc;
#[cfg(all(feature = "astc", feature = "decode"))]
mod astc_dds;
#[cfg(all(feature = "astc", feature = "decode"))]
pub use astc_dds::AstcContent;
#[cfg(feature = "decode")]
pub use decode::{DecodeOptions, SingleChannel};

#[cfg(feature = "encode")]
mod encode;
#[cfg(feature = "encode")]
pub use encode::{max_abs_diff, psnr_rgba8, EncodeLayout, EncodeQuality, Rdo};

#[cfg(any(feature = "decode", feature = "encode"))]
mod workers;

mod upload;
pub use upload::{GpuFormat, UploadPath, UploadPlan};

use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use std::fmt;
use std::io::{Read, Write};
use std::ops::Range;

/// This is the main DirectDraw Surface file structure, generic over how the
/// payload is stored.
///
/// Use the aliases, not this type directly: [`Dds`] owns its payload and
/// [`DdsView`] borrows one. Every query, surface, decode and upload-plan method
/// is implemented once, here, for both.
#[derive(Clone)]
pub struct DdsBase<D = Vec<u8>> {
    // magic is implicit
    /// The `DDS_HEADER`.
    pub header: Header,
    /// The DX10 extension header, present when the FourCC is `DX10`.
    pub header10: Option<Header10>,
    /// The pixels: every subresource, in file order.
    pub data: D,
}

/// A DDS that owns its payload. This is what [`Dds::read`] produces, and it is
/// what `Dds` has always meant.
pub type Dds = DdsBase<Vec<u8>>;

/// A DDS that **borrows** its payload — no copy, no allocation.
///
/// A streaming engine already holds the file bytes: from `fs::read`, a memory
/// map, or an archive decompressor. [`Dds::read`] would copy them a second time,
/// and the copy is dominated by the operating system faulting in and zeroing
/// pages that are about to be overwritten — measured at ~87% of the call.
/// [`DdsView::parse`] reads the header and points at the bytes you already have.
///
/// ```
/// use rusty_dds::{DdsView, SubresourceId};
///
/// # let mut bytes = Vec::new();
/// # rusty_dds::Dds::new_dxgi(rusty_dds::NewDxgiParams {
/// #     height: 64, width: 64, depth: None,
/// #     format: rusty_dds::DxgiFormat::BC1_UNorm,
/// #     mipmap_levels: None, array_layers: None, caps2: None, is_cubemap: false,
/// #     resource_dimension: rusty_dds::D3D10ResourceDimension::Texture2D,
/// #     alpha_mode: rusty_dds::AlphaMode::Straight,
/// # })?.write(&mut bytes)?;
/// let dds = DdsView::parse(&bytes)?;
/// let plan = dds.upload_plan_compressed(SubresourceId::mip_layer(0, 0))?;
/// assert_eq!(plan.width, 64);
/// # Ok::<(), rusty_dds::Error>(())
/// ```
pub type DdsView<'a> = DdsBase<&'a [u8]>;

/// Parameters for Dds::new_d3d()
#[derive(Debug, Clone)]
pub struct NewD3dParams {
    /// Height in pixels.
    pub height: u32,
    /// Width in pixels.
    pub width: u32,
    /// Depth of a volume texture; `None` for everything else.
    pub depth: Option<u32>,
    /// Pixel format.
    pub format: D3DFormat,
    /// Number of mip levels; `None` means one.
    pub mipmap_levels: Option<u32>,
    /// Cubemap and volume flags to write; `None` writes none.
    pub caps2: Option<Caps2>,
}

/// Parameters for Dds::new_dxgi()
#[derive(Debug, Clone)]
pub struct NewDxgiParams {
    /// Height in pixels.
    pub height: u32,
    /// Width in pixels.
    pub width: u32,
    /// Depth of a volume texture; `None` for everything else.
    pub depth: Option<u32>,
    /// Pixel format.
    pub format: DxgiFormat,
    /// Number of mip levels; `None` means one.
    pub mipmap_levels: Option<u32>,
    /// Number of array layers; `None` means one. For a cubemap: six times the
    /// number of cubes.
    pub array_layers: Option<u32>,
    /// Cubemap and volume flags to write; `None` writes none.
    pub caps2: Option<Caps2>,
    /// Whether the layers are cubemap faces.
    pub is_cubemap: bool,
    /// 1D, 2D or 3D. 2D for cubemaps.
    pub resource_dimension: D3D10ResourceDimension,
    /// What the alpha channel means.
    pub alpha_mode: AlphaMode,
}

impl Dds {
    const MAGIC: u32 = 0x20534444; // b"DDS " in little endian

    /// Create a new DirectDraw Surface with a D3DFormat
    pub fn new_d3d(params: NewD3dParams) -> Result<Dds, Error> {
        let size = match get_texture_size(
            params.format.get_pitch(params.width),
            None,
            params.format.get_pitch_height(),
            params.height,
            params.depth,
        ) {
            Some(s) => s,
            None => return Err(Error::UnsupportedFormat),
        };

        let mml = params.mipmap_levels.unwrap_or(1);
        let min_mipmap_size = match params.format.get_minimum_mipmap_size_in_bytes() {
            Some(mms) => mms,
            None => return Err(Error::UnsupportedFormat),
        };
        let array_stride = get_array_stride(size, min_mipmap_size, mml);

        let mut dds = Dds {
            header: Header::new_d3d(
                params.height,
                params.width,
                params.depth,
                params.format,
                params.mipmap_levels,
                params.caps2,
            )?,
            header10: None,
            data: Vec::new(),
        };
        // Same exact per-level sizing the reader applies (`has_exact_mip_chain`).
        let data_size = if dds.has_exact_mip_chain() {
            dds.get_array_stride()?
        } else {
            array_stride
        };
        dds.data = zeroed_payload(data_size)?;
        Ok(dds)
    }

    /// Create a new DirectDraw Surface with a DxgiFormat
    pub fn new_dxgi(params: NewDxgiParams) -> Result<Dds, Error> {
        let arraysize = params.array_layers.unwrap_or(1);

        let size = match get_texture_size(
            params.format.get_pitch(params.width),
            None,
            params.format.get_pitch_height(),
            params.height,
            params.depth,
        ) {
            Some(s) => s,
            None => return Err(Error::UnsupportedFormat),
        };

        let mml = params.mipmap_levels.unwrap_or(1);
        let min_mipmap_size = match params.format.get_minimum_mipmap_size_in_bytes() {
            Some(mms) => mms,
            None => return Err(Error::UnsupportedFormat),
        };
        let array_stride = get_array_stride(size, min_mipmap_size, mml);

        let data_size = u64::from(arraysize)
            .checked_mul(array_stride)
            .ok_or(Error::OutOfBounds)?;

        let arraysize = if params.is_cubemap {
            arraysize / 6
        } else {
            arraysize
        };
        let header10 = Header10::new(
            params.format,
            params.is_cubemap,
            params.resource_dimension,
            arraysize,
            params.alpha_mode,
        );

        let mut dds = Dds {
            header: Header::new_dxgi(
                params.height,
                params.width,
                params.depth,
                params.format,
                params.mipmap_levels,
                params.array_layers,
                params.caps2,
            )?,
            header10: Some(header10),
            data: Vec::new(),
        };
        // Most formats size each mip level exactly (see `has_exact_mip_chain`);
        // the quarter chain above is the fallback.
        let data_size = if dds.has_exact_mip_chain() {
            dds.get_array_stride()?
                .checked_mul(u64::from(params.array_layers.unwrap_or(1)))
                .ok_or(Error::OutOfBounds)?
        } else {
            data_size
        };
        dds.data = zeroed_payload(data_size)?;
        Ok(dds)
    }

    /// Read a DDS file, accepting a payload of any length.
    ///
    /// The payload is read to end-of-stream with no cap, so the peak allocation
    /// is whatever the reader yields. That is the right behaviour for a trusted
    /// file on disk and the wrong one for bytes arriving from a network, a
    /// user upload, or a mod archive — for those, use [`Dds::read_limited`],
    /// which fails closed at a byte budget you choose.
    pub fn read<R: Read>(r: R) -> Result<Dds, Error> {
        Self::read_inner(r, None)
    }

    /// Read a DDS file, refusing a payload larger than `max_data_len` bytes.
    ///
    /// The limit covers the **payload only** — the 128-byte header (148 with a
    /// DX10 header) is read first and is not counted. Exceeding it returns
    /// [`Error::SizeLimitExceeded`] without buffering the overrun, so a hostile
    /// or corrupt stream cannot force an unbounded allocation.
    ///
    /// ```
    /// use rusty_dds::{Dds, Error};
    ///
    /// let mut bytes = Vec::new();
    /// Dds::new_dxgi(rusty_dds::NewDxgiParams {
    ///     height: 64, width: 64, depth: None,
    ///     format: rusty_dds::DxgiFormat::BC1_UNorm,
    ///     mipmap_levels: None, array_layers: None, caps2: None, is_cubemap: false,
    ///     resource_dimension: rusty_dds::D3D10ResourceDimension::Texture2D,
    ///     alpha_mode: rusty_dds::AlphaMode::Straight,
    /// })?.write(&mut bytes)?;
    ///
    /// assert!(Dds::read_limited(&bytes[..], 8 * 1024).is_ok());
    /// assert!(matches!(
    ///     Dds::read_limited(&bytes[..], 16),
    ///     Err(Error::SizeLimitExceeded { .. })
    /// ));
    /// # Ok::<(), Error>(())
    /// ```
    pub fn read_limited<R: Read>(r: R, max_data_len: usize) -> Result<Dds, Error> {
        Self::read_inner(r, Some(max_data_len))
    }

    fn read_inner<R: Read>(mut r: R, max_data_len: Option<usize>) -> Result<Dds, Error> {
        let (header, header10) = read_headers(&mut r)?;
        let mut data: Vec<u8> = Vec::new();
        read_payload(r, &mut data, max_data_len)?;
        Ok(Dds {
            header,
            header10,
            data,
        })
    }
}

impl<'a> DdsView<'a> {
    /// Parse a DDS **without copying the payload**.
    ///
    /// The returned view borrows `bytes` for its lifetime. Everything a
    /// streaming engine needs — [`DdsBase::surface`],
    /// [`DdsBase::subresource_range`], [`DdsBase::upload_plan_compressed`],
    /// decode — works on it exactly as it does on an owned [`Dds`].
    pub fn parse(bytes: &'a [u8]) -> Result<DdsView<'a>, Error> {
        let mut cursor = bytes;
        let magic = cursor.read_u32::<LittleEndian>()?;
        if magic != Dds::MAGIC {
            return Err(Error::BadMagicNumber);
        }
        let header = Header::read(&mut cursor)?;
        let header10 = if header.spf.fourcc == Some(FourCC(<FourCC>::DX10)) {
            Some(Header10::read(&mut cursor)?)
        } else {
            None
        };
        // `cursor` has been advanced past the headers by the reads above, so
        // what remains is exactly the payload — borrowed, never copied.
        Ok(DdsBase {
            header,
            header10,
            data: cursor,
        })
    }

    /// Read a DDS from any reader **into a buffer you own and recycle**.
    ///
    /// [`DdsView::parse`] is the right call when you already hold the bytes.
    /// This is for the case where you do not — an archive decompressor, a
    /// network stream — and would otherwise be forced back onto [`Dds::read`],
    /// which allocates a fresh payload buffer every time. A fresh buffer is
    /// faulted in and zeroed by the operating system before it is overwritten,
    /// which measured at ~87% of that call; reusing one buffer keeps the pages
    /// resident and the cost is the copy alone.
    ///
    /// `buf` is cleared, so its capacity survives and the second call onwards
    /// touches no new pages. Reuse one buffer per streaming worker.
    ///
    /// ```
    /// use rusty_dds::{DdsView, SubresourceId};
    ///
    /// # let mut bytes = Vec::new();
    /// # rusty_dds::Dds::new_dxgi(rusty_dds::NewDxgiParams {
    /// #     height: 64, width: 64, depth: None,
    /// #     format: rusty_dds::DxgiFormat::BC1_UNorm,
    /// #     mipmap_levels: None, array_layers: None, caps2: None, is_cubemap: false,
    /// #     resource_dimension: rusty_dds::D3D10ResourceDimension::Texture2D,
    /// #     alpha_mode: rusty_dds::AlphaMode::Straight,
    /// # })?.write(&mut bytes)?;
    /// let mut buf = Vec::new();          // hoisted out of the loop
    /// for _ in 0..2 {
    ///     let dds = DdsView::read_into(&bytes[..], &mut buf)?;
    ///     assert_eq!(dds.get_width(), 64);
    /// }
    /// # Ok::<(), rusty_dds::Error>(())
    /// ```
    pub fn read_into<R: Read>(r: R, buf: &'a mut Vec<u8>) -> Result<DdsView<'a>, Error> {
        Self::read_into_inner(r, buf, None)
    }

    /// [`DdsView::read_into`], refusing a payload larger than `max_data_len`.
    ///
    /// Same posture as [`Dds::read_limited`]: the limit covers the payload only,
    /// and an overrun fails closed without buffering the rest. Use this for
    /// bytes you did not produce — a mod archive, a download.
    pub fn read_into_limited<R: Read>(
        r: R,
        buf: &'a mut Vec<u8>,
        max_data_len: usize,
    ) -> Result<DdsView<'a>, Error> {
        Self::read_into_inner(r, buf, Some(max_data_len))
    }

    fn read_into_inner<R: Read>(
        mut r: R,
        buf: &'a mut Vec<u8>,
        max_data_len: Option<usize>,
    ) -> Result<DdsView<'a>, Error> {
        let (header, header10) = read_headers(&mut r)?;
        read_payload(r, buf, max_data_len)?;
        Ok(DdsBase {
            header,
            header10,
            data: &buf[..],
        })
    }
}

impl<D: AsRef<[u8]>> DdsBase<D> {
    /// Write to a DDS file
    pub fn write<W: Write>(&self, w: &mut W) -> Result<(), Error> {
        w.write_u32::<LittleEndian>(Dds::MAGIC)?;
        self.header.write(w)?;
        if let Some(ref header10) = self.header10 {
            header10.write(w)?;
        }
        w.write_all(self.data.as_ref())?;
        Ok(())
    }

    /// Attempt to get the format of this DDS, presuming it is a D3DFormat.
    pub fn get_d3d_format(&self) -> Option<D3DFormat> {
        // FIXME: some d3d formats are equivalent to some dxgi formats.
        //    but we dont have a try_from() between them yet.
        //    Right now we will yield None if the format is dxgi, but
        //    later on we should try to convert.

        D3DFormat::try_from_pixel_format(&self.header.spf)
    }

    /// Attempt to get the format of this DDS, presuming it is a DxgiFormat.
    pub fn get_dxgi_format(&self) -> Option<DxgiFormat> {
        // FIXME: some d3d formats are equivalent to some dxgi formats.
        //    but we dont have a try_from() between them yet.
        //    Right now we will yield None if the format is d3d, but
        //    later on we should try to convert.
        if let Some(ref h10) = self.header10 {
            Some(h10.dxgi_format)
        } else {
            DxgiFormat::try_from_pixel_format(&self.header.spf)
        }
    }

    /// The format by value, without the `Box` that [`Dds::get_format`] costs.
    ///
    /// Every internal caller uses this. `get_format` allocates, and it is called
    /// underneath every subresource offset computation.
    pub(crate) fn format_of(&self) -> Option<crate::format::FormatOf> {
        use crate::format::FormatOf;
        if let Some(dxgi) = self.get_dxgi_format() {
            return Some(FormatOf::Dxgi(dxgi));
        }
        if let Some(d3d) = self.get_d3d_format() {
            return Some(FormatOf::D3d(d3d));
        }
        None
    }

    /// Get the format of the DDS as a trait (type-erasure)
    pub fn get_format(&self) -> Option<Box<dyn DataFormat>> {
        if let Some(dxgi) = self.get_dxgi_format() {
            Some(Box::new(dxgi))
        } else if let Some(d3d) = self.get_d3d_format() {
            Some(Box::new(d3d))
        } else {
            None
        }
    }

    /// Width of the largest mip level in pixels.
    pub fn get_width(&self) -> u32 {
        self.header.width
    }

    /// Height of the largest mip level in pixels.
    pub fn get_height(&self) -> u32 {
        self.header.height
    }

    /// Depth of a volume texture, or 1.
    pub fn get_depth(&self) -> u32 {
        self.header.depth.unwrap_or(1)
    }

    /// Bits per pixel, for formats stored pixel by pixel. `None` for block
    /// formats. An unknown format gives what the header says.
    pub fn get_bits_per_pixel(&self) -> Option<u32> {
        // Try format first
        if let Some(format) = self.format_of() {
            if let Some(bpp) = format.get_bits_per_pixel() {
                return Some(bpp as u32);
            }
        }
        // Fall back to pixel_format rgb_bit_count field
        if let Some(bpp) = self.header.spf.rgb_bit_count {
            return Some(bpp);
        }
        None
    }

    /// Bytes in one row of the largest mip level. For block formats: one row of
    /// blocks. `None` if the format is unknown or the width is impossible.
    pub fn get_pitch(&self) -> Option<u32> {
        // Try format first
        if let Some(format) = self.format_of() {
            if let Some(pitch) = format.get_pitch(self.header.width) {
                return Some(pitch);
            }
        }
        // Then try header.pitch
        if let Some(pitch) = self.header.pitch {
            return Some(pitch);
        }

        // Then try to calculate it ourselves
        if let Some(bpp) = self.get_bits_per_pixel() {
            // Both operands come from the file; a header that overflows here is
            // not describing a pitch we can honour.
            return bpp
                .checked_mul(self.get_width())
                .and_then(|n| n.checked_add(7))
                .map(|n| n / 8);
        }
        None
    }

    /// Rows of pixels that one [pitch](Self::get_pitch) covers: 1, or the block
    /// height.
    pub fn get_pitch_height(&self) -> u32 {
        if let Some(format) = self.format_of() {
            format.get_pitch_height()
        } else {
            1
        }
    }

    /// Bytes of the largest mip level of one layer. `None` if the format is
    /// unknown.
    pub fn get_main_texture_size(&self) -> Option<u64> {
        // A planar surface has more rows than its height in pixels.
        if let Some(f) = self.format_of() {
            if f.get_block_size().is_none() && f.surface_rows(2) != Some(2) {
                return self.exact_mip_size(0);
            }
        }
        get_texture_size(
            self.get_pitch(),
            self.header.linear_size,
            self.get_pitch_height(),
            self.header.height,
            self.header.depth,
        )
    }

    /// Bytes of one array layer (or cubemap face) with all its mip levels: the
    /// distance between two layers in [`data`](Self::data).
    pub fn get_array_stride(&self) -> Result<u64, Error> {
        if self.has_exact_mip_chain() {
            return self
                .exact_chain_size(self.get_num_mipmap_levels())
                .ok_or(Error::UnsupportedFormat);
        }
        let size = match self.get_main_texture_size() {
            Some(s) => s,
            None => return Err(Error::UnsupportedFormat),
        };
        let mml = self.get_num_mipmap_levels();
        let min_mipmap_size = self.get_min_mipmap_size_in_bytes();
        Ok(get_array_stride(size, min_mipmap_size, mml))
    }

    /// True when every mip level is sized exactly from its own dimensions,
    /// `pitch(w_l) * rows(h_l) * d_l`, the DXGI / DirectXTex rule. This covers
    /// block-compressed formats (BCn / DXTn, ASTC), in whole blocks per level,
    /// and every uncompressed, packed or planar format with a known pitch.
    ///
    /// Unrecognised formats keep the historical chain: mip 0 from the header,
    /// each later level a quarter of the previous one, clamped to the minimum
    /// mip size. That is exact only while both dimensions halve evenly;
    /// elsewhere it misplaces every later level (#12, #24).
    pub(crate) fn has_exact_mip_chain(&self) -> bool {
        self.format_of()
            .is_some_and(|f| f.get_pitch_height() != 0 && f.get_pitch(1).is_some())
    }

    /// Exact bytes of mip `level` of one slice: block columns x block rows x
    /// depth slices. Only meaningful for [`Self::has_exact_mip_chain`].
    pub(crate) fn exact_mip_size(&self, level: u32) -> Option<u64> {
        let format = self.format_of()?;
        let dim = |v: u32| v.checked_shr(level).unwrap_or(0).max(1);
        let (w, h, d) = (
            dim(self.header.width),
            dim(self.header.height),
            dim(self.header.depth.unwrap_or(1)),
        );
        let pitch = u64::from(format.get_pitch(w)?);
        let rows = u64::from(format.surface_rows(h)?);
        pitch.checked_mul(rows)?.checked_mul(u64::from(d))
    }

    /// Exact bytes of the first `levels` mips of one slice, which is also the
    /// offset of mip `levels`. Past level 32 every dimension is 1, so the tail
    /// is closed-form (a header may claim `mip_map_count = u32::MAX`).
    pub(crate) fn exact_chain_size(&self, levels: u32) -> Option<u64> {
        let mut size: u64 = 0;
        for level in 0..levels.min(33) {
            size = size.checked_add(self.exact_mip_size(level)?)?;
        }
        if levels > 33 {
            let tail = u64::from(levels - 33).checked_mul(self.exact_mip_size(32)?)?;
            size = size.checked_add(tail)?;
        }
        Some(size)
    }

    /// Number of images in the file, each with its own mip chain: the array
    /// layers, times six for cubemaps. [`get_data`](Self::get_data) takes an
    /// index below this.
    pub fn get_num_array_layers(&self) -> u32 {
        if let Some(ref h10) = self.header10 {
            if h10.misc_flag.contains(MiscFlag::TEXTURECUBE) {
                h10.array_size.saturating_mul(6)
            } else {
                h10.array_size
            }
        } else if self.header.caps2.contains(Caps2::CUBEMAP) {
            6
        } else {
            1 // just the 1 layer
        }
    }

    /// Number of mip levels, the largest one included.
    pub fn get_num_mipmap_levels(&self) -> u32 {
        self.header.mip_map_count.unwrap_or(1) // 1: just the main image
    }

    /// Bytes of the smallest possible mip level: one pixel or one block.
    pub fn get_min_mipmap_size_in_bytes(&self) -> u32 {
        if let Some(format) = self.format_of() {
            if let Some(min) = format.get_minimum_mipmap_size_in_bytes() {
                return min;
            }
        }
        if let Some(bpp) = self.get_bits_per_pixel() {
            // `bpp` can be the raw `rgb_bit_count` header field, so it is not
            // bounded by any real format; saturate rather than overflow.
            bpp.saturating_add(7) / 8
        } else {
            1
        }
    }

    /// This gets a reference to the data at the given `array_layer` (which should be
    /// 0 for textures with just one image). For cubemaps every face is a layer:
    /// `cube * 6 + face`.
    pub fn get_data(&self, array_layer: u32) -> Result<&[u8], Error> {
        let range = self.get_range(array_layer)?;
        self.data.as_ref().get(range).ok_or(Error::OutOfBounds)
    }

    fn get_range(&self, array_layer: u32) -> Result<Range<usize>, Error> {
        // Verify request bounds
        if array_layer >= self.get_num_array_layers() {
            return Err(Error::OutOfBounds);
        }
        let array_stride = self.get_array_stride()?;
        let offset = u64::from(array_layer)
            .checked_mul(array_stride)
            .ok_or(Error::OutOfBounds)?;
        byte_range(offset, array_stride)
    }
}

impl<D: AsRef<[u8]> + AsMut<[u8]>> DdsBase<D> {
    /// This gets a mutable reference to the data at the given `array_layer`
    /// (which should be 0 for textures with just one image).
    ///
    /// Only available when the payload is owned or mutably borrowed — a
    /// [`DdsView`] over `&[u8]` cannot offer it.
    pub fn get_mut_data(&mut self, array_layer: u32) -> Result<&mut [u8], Error> {
        let range = self.get_range(array_layer)?;
        self.data.as_mut().get_mut(range).ok_or(Error::OutOfBounds)
    }
}

/// Magic, `DDS_HEADER`, and the DX10 extension when the pixel format asks for it.
fn read_headers<R: Read>(r: &mut R) -> Result<(Header, Option<Header10>), Error> {
    let magic = r.read_u32::<LittleEndian>()?;
    if magic != Dds::MAGIC {
        return Err(Error::BadMagicNumber);
    }
    // Reborrow: `Header::read` takes the reader by value, and `&mut R` is not
    // `Copy`, so the second read needs a fresh borrow rather than the moved one.
    let header = Header::read(&mut *r)?;
    let header10 = if header.spf.fourcc == Some(FourCC(<FourCC>::DX10)) {
        Some(Header10::read(&mut *r)?)
    } else {
        None
    };
    Ok((header, header10))
}

/// Fill `data` with the payload, honouring an optional byte budget.
///
/// `data` is cleared, not reallocated: a caller that reuses one buffer across
/// many textures keeps its pages resident, which is the entire point of
/// [`DdsView::read_into`].
fn read_payload<R: Read>(
    r: R,
    data: &mut Vec<u8>,
    max_data_len: Option<usize>,
) -> Result<(), Error> {
    data.clear();
    match max_data_len {
        None => {
            let mut r = r;
            r.read_to_end(data)?;
        }
        Some(limit) => {
            // Read one byte past the budget: if the reader still had bytes to
            // give, the payload is over the limit and we stop there rather than
            // buffering the rest.
            let mut capped = r.take(limit as u64 + 1);
            capped.read_to_end(data)?;
            if data.len() > limit {
                return Err(Error::SizeLimitExceeded {
                    limit,
                    // Only ever `limit + 1` here — the true length is unknown by
                    // construction, and that is the point.
                    at_least: data.len(),
                });
            }
        }
    }
    Ok(())
}

/// `offset .. offset + size` as a range of the payload, if the address space
/// can hold it.
pub(crate) fn byte_range(offset: u64, size: u64) -> Result<Range<usize>, Error> {
    let end = offset.checked_add(size).ok_or(Error::OutOfBounds)?;
    match (usize::try_from(offset), usize::try_from(end)) {
        (Ok(start), Ok(end)) => Ok(start..end),
        _ => Err(Error::OutOfBounds),
    }
}

/// A zeroed payload of `size` bytes, or [`Error::OutOfBounds`] if this machine
/// cannot hold it.
fn zeroed_payload(size: u64) -> Result<Vec<u8>, Error> {
    let size = usize::try_from(size).map_err(|_| Error::OutOfBounds)?;
    // `vec![0; n]` gets pages that are zero already, but it aborts when the
    // memory is not there. Ask first when the request is large enough to fail.
    if size > u32::MAX as usize {
        Vec::<u8>::new()
            .try_reserve_exact(size)
            .map_err(|_| Error::OutOfBounds)?;
    }
    Ok(vec![0; size])
}

/// Bytes for one mip-0 surface, or `None` when the header's own fields cannot
/// describe one.
///
/// Every input here is an attacker-controlled `u32` straight out of the file,
/// so the arithmetic is checked throughout: an overflow means the header is
/// describing a texture that cannot exist, and the honest answer is `None`
/// (which callers turn into [`Error::UnsupportedFormat`]), not a wrapped size
/// that would then be used to slice the payload.
fn get_texture_size(
    pitch: Option<u32>,
    linear_size: Option<u32>,
    pitch_height: u32,
    height: u32,
    depth: Option<u32>,
) -> Option<u64> {
    let depth = depth.unwrap_or(1);

    if let Some(ls) = linear_size {
        return Some(u64::from(ls));
    }
    let pitch = u64::from(pitch?);
    // A zero pitch height would divide by zero; a format that reports one is
    // not describing a layout we can compute.
    if pitch_height == 0 {
        return None;
    }
    let row_height = height.checked_add(pitch_height - 1)? / pitch_height;
    pitch
        .checked_mul(u64::from(row_height))?
        .checked_mul(u64::from(depth))
}

/// Total bytes of one mip chain.
///
/// `mipmap_levels` comes from the file, so it can be up to `u32::MAX`. Once the
/// mip size has bottomed out at `min_mipmap_size` every remaining level
/// contributes exactly that much, so the tail is computed in closed form rather
/// than iterated — otherwise a header claiming `mip_map_count = 0xFFFF_FFFF`
/// would spin for billions of iterations on every metadata query. Accumulation
/// saturates for the same reason `get_texture_size` is checked: a wrapped
/// stride would be used to index the payload.
fn get_array_stride(texture_size: u64, min_mipmap_size: u32, mipmap_levels: u32) -> u64 {
    let min_mipmap_size = u64::from(min_mipmap_size);
    let mut stride: u64 = 0;
    let mut current_mipsize: u64 = texture_size;
    let mut level: u32 = 0;
    while level < mipmap_levels {
        stride = stride.saturating_add(current_mipsize);
        level += 1;
        current_mipsize /= 4;
        if current_mipsize <= min_mipmap_size {
            let remaining = u64::from(mipmap_levels - level);
            return stride.saturating_add(remaining.saturating_mul(min_mipmap_size));
        }
    }
    stride
}

impl<D: AsRef<[u8]>> fmt::Debug for DdsBase<D> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        writeln!(f, "Dds:")?;
        if let Some(d3dformat) = self.get_d3d_format() {
            writeln!(f, "  Format: {:?}", d3dformat)?;
        } else if let Some(dxgiformat) = self.get_dxgi_format() {
            writeln!(f, "  Format: {:?}", dxgiformat)?;
        } else if let Some(ref fourcc) = self.header.spf.fourcc {
            writeln!(f, "  Format: FOURCC={:?} (Unknown)", fourcc)?;
        } else {
            writeln!(f, "  Format UNSPECIFIED")?;
        }
        write!(f, "{:?}", self.header)?;
        if let Some(ref h10) = self.header10 {
            write!(f, "{:?}", h10)?;
        }
        writeln!(f, "  (data elided)")?;
        Ok(())
    }
}
