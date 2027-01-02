//! KTX 2.0 (<https://registry.khronos.org/KTX/specs/2.0/ktxspec.v2.html>) for
//! block-compressed (BC1 to BC7) textures, read into and written from a [`Dds`].
//!
//! The two files hold the same blocks in a different order: DDS stores layer
//! after layer, each with all its mip levels; KTX2 stores level after level,
//! the smallest first, each with all its layers and faces.
//!
//! ASTC in KTX2 is in the `astc` module.

use crate::header::Caps2;
use crate::surface::SubresourceId;
use crate::{
    AlphaMode, D3D10ResourceDimension, D3DFormat, Dds, DdsBase, DxgiFormat, Error, Header, Header10,
};
use std::io::Write;

pub(crate) const KTX2_ID: [u8; 12] = [
    0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];
/// Header plus index, before the level index.
const HEADER_LEN: usize = 80;
/// One entry of the level index: offset, length, uncompressed length.
const LEVEL_LEN: usize = 24;

const SCHEME_NONE: u32 = 0;
const SCHEME_ZSTD: u32 = 2;
#[cfg(feature = "ktx2-zlib")]
const SCHEME_ZLIB: u32 = 3;

const FLAG_ALPHA_PREMULTIPLIED: u32 = 1;

/// How [`Dds::write_ktx2`](DdsBase::write_ktx2) stores a texture.
///
/// ```
/// use rusty_dds::Ktx2Options;
///
/// let colour = Ktx2Options::new().with_srgb(true);
/// # let _ = colour;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Ktx2Options {
    /// Whether the file says its colours are sRGB. `None`, the default, keeps
    /// what the texture's own format says.
    pub srgb: Option<bool>,
    /// Compression on top of the blocks. Default: none.
    pub compression: Ktx2Compression,
}

impl Ktx2Options {
    /// The texture's own colour space, and no extra compression.
    pub fn new() -> Self {
        Self::default()
    }

    /// Mark the colours as sRGB (`true`: colour maps) or linear (`false`:
    /// normals, roughness and other data), whatever the texture's format says.
    ///
    /// [`Dds::encode_from_rgba8`](crate::Dds::encode_from_rgba8) makes linear
    /// textures, so a colour map needs this. The pixels do not change, only how
    /// a GPU reads them. BC4, BC5 and BC6H have no sRGB version: writing one
    /// with `true` is an error.
    pub fn with_srgb(mut self, srgb: bool) -> Self {
        self.srgb = Some(srgb);
        self
    }

    /// Set the compression on top of the blocks.
    pub fn with_compression(mut self, compression: Ktx2Compression) -> Self {
        self.compression = compression;
        self
    }
}

/// Compression of each mip level in a KTX2 file ("supercompression"), undone
/// when the file is loaded, before the blocks go to the GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Ktx2Compression {
    /// The blocks as they are.
    #[default]
    None,
    /// Zstandard, at a level from 1 (fast) to 22 (small).
    ///
    /// The compressed bytes may differ between releases of `rusty_dds`; what
    /// they decompress to does not.
    #[cfg(feature = "ktx2-zstd")]
    #[cfg_attr(docsrs, doc(cfg(feature = "ktx2-zstd")))]
    Zstd(i32),
}

/// What KTX2 says about one BC format.
struct Bc {
    linear: DxgiFormat,
    /// The sRGB twin, if the format has one.
    srgb: Option<DxgiFormat>,
    /// `VkFormat` of `linear`; the sRGB twin is the next number.
    vk: u32,
    /// `KHR_DF_MODEL_*`.
    model: u32,
    block_bytes: u32,
    /// Channel and qualifiers, lower and upper bound of each sample in order.
    /// Two samples share a 16-byte block half and half.
    samples: &'static [(u32, u32, u32)],
}

const CH_ALPHA: u32 = 15;
const Q_LINEAR: u32 = 0x10;
const Q_SIGNED: u32 = 0x40;
const Q_FLOAT: u32 = 0x80;
const SNORM: (u32, u32) = (0x8000_0000, 0x7FFF_FFFF);
const ONE: u32 = 0x3F80_0000; // 1.0f32
const MINUS_ONE: u32 = 0xBF80_0000; // -1.0f32

/// BC1 without the alpha bit, which only KTX2 tells apart from BC1 with it.
const VK_BC1_RGB: u32 = 131;
const VK_BC1_RGBA: u32 = 133;

#[rustfmt::skip]
const BC: [Bc; 10] = {
    use DxgiFormat::*;
    [
        Bc { linear: BC1_UNorm, srgb: Some(BC1_UNorm_sRGB), vk: VK_BC1_RGBA, model: 128, block_bytes: 8,
             samples: &[(1, 0, u32::MAX)] },
        Bc { linear: BC2_UNorm, srgb: Some(BC2_UNorm_sRGB), vk: 135, model: 129, block_bytes: 16,
             samples: &[(CH_ALPHA, 0, u32::MAX), (0, 0, u32::MAX)] },
        Bc { linear: BC3_UNorm, srgb: Some(BC3_UNorm_sRGB), vk: 137, model: 130, block_bytes: 16,
             samples: &[(CH_ALPHA, 0, u32::MAX), (0, 0, u32::MAX)] },
        Bc { linear: BC4_UNorm, srgb: None, vk: 139, model: 131, block_bytes: 8,
             samples: &[(0, 0, u32::MAX)] },
        Bc { linear: BC4_SNorm, srgb: None, vk: 140, model: 131, block_bytes: 8,
             samples: &[(Q_SIGNED, SNORM.0, SNORM.1)] },
        Bc { linear: BC5_UNorm, srgb: None, vk: 141, model: 132, block_bytes: 16,
             samples: &[(0, 0, u32::MAX), (1, 0, u32::MAX)] },
        Bc { linear: BC5_SNorm, srgb: None, vk: 142, model: 132, block_bytes: 16,
             samples: &[(Q_SIGNED, SNORM.0, SNORM.1), (Q_SIGNED | 1, SNORM.0, SNORM.1)] },
        Bc { linear: BC6H_UF16, srgb: None, vk: 143, model: 133, block_bytes: 16,
             samples: &[(Q_FLOAT, 0, ONE)] },
        Bc { linear: BC6H_SF16, srgb: None, vk: 144, model: 133, block_bytes: 16,
             samples: &[(Q_FLOAT | Q_SIGNED, MINUS_ONE, ONE)] },
        Bc { linear: BC7_UNorm, srgb: Some(BC7_UNorm_sRGB), vk: 145, model: 134, block_bytes: 16,
             samples: &[(0, 0, u32::MAX)] },
    ]
};

impl Bc {
    /// The entry for a DXGI format, and whether that format is sRGB. Typeless
    /// formats count as linear and unsigned.
    fn from_dxgi(f: DxgiFormat) -> Option<(&'static Bc, bool)> {
        use DxgiFormat::*;
        let f = match f {
            BC1_Typeless => BC1_UNorm,
            BC2_Typeless => BC2_UNorm,
            BC3_Typeless => BC3_UNorm,
            BC4_Typeless => BC4_UNorm,
            BC5_Typeless => BC5_UNorm,
            BC6H_Typeless => BC6H_UF16,
            BC7_Typeless => BC7_UNorm,
            f => f,
        };
        BC.iter().find_map(|b| {
            if b.linear == f {
                Some((b, false))
            } else if b.srgb == Some(f) {
                Some((b, true))
            } else {
                None
            }
        })
    }

    /// The DXGI format of a `VkFormat`.
    fn from_vk(vk: u32) -> Option<(&'static Bc, DxgiFormat)> {
        let vk = if vk == VK_BC1_RGB || vk == VK_BC1_RGB + 1 {
            vk + (VK_BC1_RGBA - VK_BC1_RGB)
        } else {
            vk
        };
        BC.iter().find_map(|b| {
            if b.vk == vk {
                Some((b, b.linear))
            } else if b.vk + 1 == vk {
                b.srgb.map(|s| (b, s))
            } else {
                None
            }
        })
    }

    /// The Data Format Descriptor, its total size included.
    fn descriptor(&self, srgb: bool, premultiplied: bool, bc1_opaque: bool) -> Vec<u8> {
        let n = self.samples.len() as u32;
        let block_size = 24 + 16 * n;
        let flags = if premultiplied {
            FLAG_ALPHA_PREMULTIPLIED
        } else {
            0
        };
        let transfer = if srgb { 2 } else { 1 };
        let mut w: Vec<u32> = Vec::with_capacity(15);
        w.push(4 + block_size);
        w.push(0); // Khronos, basic format
        w.push(2 | (block_size << 16)); // version 1.3
        w.push(self.model | (1 << 8) | (transfer << 16) | (flags << 24)); // BT.709 primaries
        w.push(3 | (3 << 8)); // 4x4 texels
        w.push(self.block_bytes);
        w.push(0);
        let bits = self.block_bytes * 8 / n;
        for (i, &(channel, lower, upper)) in self.samples.iter().enumerate() {
            let mut channel = if bc1_opaque { 0 } else { channel };
            // In an sRGB texture alpha is still linear, and says so.
            if srgb && channel == CH_ALPHA {
                channel |= Q_LINEAR;
            }
            w.push((i as u32 * bits) | ((bits - 1) << 16) | (channel << 24));
            w.push(0); // position
            w.push(lower);
            w.push(upper);
        }
        w.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
}

pub(crate) fn le32(b: &[u8], off: usize) -> Result<u32, Error> {
    let s = piece(b, off, 4)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub(crate) fn le64(b: &[u8], off: usize) -> Result<u64, Error> {
    Ok(u64::from(le32(b, off)?) | (u64::from(le32(b, off + 4)?) << 32))
}

fn piece(b: &[u8], off: usize, len: usize) -> Result<&[u8], Error> {
    let end = off.checked_add(len).ok_or(Error::TruncatedData)?;
    b.get(off..end).ok_or(Error::TruncatedData)
}

/// Mip levels from `width x height x depth` down to one pixel.
fn full_chain(width: u32, height: u32, depth: u32) -> u32 {
    32 - width.max(height).max(depth).leading_zeros()
}

/// Append one decompressed level of exactly `need` bytes to `out`.
///
/// Both decompressors stop at `need` bytes and grow with what the stream really
/// holds: a header that claims a huge texture allocates nothing by itself.
#[cfg_attr(
    not(any(feature = "ktx2-zstd", feature = "ktx2-zlib")),
    allow(unused_variables)
)]
fn inflate(scheme: u32, src: &[u8], need: usize, out: &mut Vec<u8>) -> Result<(), Error> {
    match scheme {
        #[cfg(feature = "ktx2-zstd")]
        SCHEME_ZSTD => {
            let options = rusty_zstd::DecompressOptions::default();
            let got = rusty_zstd::decompress_into_with_limit(out, src, options, need)
                .map_err(|e| Error::InvalidField(format!("KTX2 zstd: {e:?}")))?;
            check_inflated(got, need)
        }
        #[cfg(feature = "ktx2-zlib")]
        SCHEME_ZLIB => {
            let level = rusty_zlib::decompress_to_vec_zlib_with_limit(src, need)
                .map_err(|e| Error::InvalidField(format!("KTX2 zlib: {e}")))?;
            check_inflated(level.len(), need)?;
            out.extend_from_slice(&level);
            Ok(())
        }
        _ => Err(Error::UnsupportedFormat),
    }
}

#[cfg(any(feature = "ktx2-zstd", feature = "ktx2-zlib"))]
fn check_inflated(got: usize, need: usize) -> Result<(), Error> {
    if got == need {
        return Ok(());
    }
    Err(Error::InvalidField(format!(
        "KTX2 level inflates to {got} bytes, its size needs {need}"
    )))
}

impl Dds {
    /// Read a KTX2 file holding a BC1 to BC7 texture, with its mip levels,
    /// layers, cubemap faces or depth.
    ///
    /// The result is an ordinary [`Dds`]: decode it, upload it, or write it as
    /// either kind of file. Files compressed with Zstandard need the feature
    /// `ktx2-zstd`, and zlib needs `ktx2-zlib`. Other formats give
    /// [`Error::UnsupportedFormat`]; for ASTC use the `astc` module.
    ///
    /// `VK_FORMAT_BC1_RGB_*`, BC1 whose transparent pixels are black instead,
    /// is read as BC1 with [`AlphaMode::Opaque`]. The decoder here ignores the
    /// alpha mode and gives those pixels alpha 0.
    ///
    /// For files from people you do not know, use [`Dds::from_ktx2_limited`].
    ///
    /// ```
    /// use rusty_dds::{DecodeContent, Dds, EncodeLayout, Ktx2Options};
    ///
    /// let pixels = vec![200u8; 64 * 64 * 4];
    /// let layout = EncodeLayout::flat_2d(DecodeContent::Bc7, 64, 64).with_mips(7);
    /// let texture = Dds::encode_from_rgba8(&pixels, layout)?;
    ///
    /// let mut file = Vec::new();
    /// texture.write_ktx2(&mut file, &Ktx2Options::new().with_srgb(true))?;
    ///
    /// let back = Dds::from_ktx2(&file)?;
    /// assert_eq!(back.data, texture.data);
    /// # Ok::<(), rusty_dds::Error>(())
    /// ```
    pub fn from_ktx2(bytes: &[u8]) -> Result<Dds, Error> {
        Self::from_ktx2_limited(bytes, usize::MAX)
    }

    /// [`Dds::from_ktx2`], refusing a texture larger than `max_data_len` bytes
    /// once decompressed, with [`Error::SizeLimitExceeded`].
    ///
    /// A small compressed file can hold a very large texture, so give a limit
    /// for files you did not make. Reading a compressed file can briefly need a
    /// little over twice that much memory.
    pub fn from_ktx2_limited(bytes: &[u8], max_data_len: usize) -> Result<Dds, Error> {
        if bytes.len() >= 12 && bytes[..12] != KTX2_ID {
            return Err(Error::BadMagicNumber);
        }
        if bytes.len() < HEADER_LEN {
            return Err(Error::ShortFile);
        }
        let (bc, format) = Bc::from_vk(le32(bytes, 12)?).ok_or(Error::UnsupportedFormat)?;
        let (width, height) = (le32(bytes, 20)?, le32(bytes, 24)?);
        let depth = le32(bytes, 28)?;
        let layers = le32(bytes, 32)?.max(1);
        let faces = le32(bytes, 36)?;
        // 0 asks the loader to make the smaller levels; only the first is there.
        let levels = le32(bytes, 40)?.max(1);
        let scheme = le32(bytes, 44)?;
        let is_cubemap = faces == 6;
        if width == 0
            || height == 0
            || (faces != 1 && !is_cubemap)
            || levels > full_chain(width, height, depth)
            || (is_cubemap && (width != height || depth > 1))
            || (depth > 1 && layers > 1)
        {
            return Err(Error::InvalidField("KTX2 header geometry".into()));
        }
        let images = layers.checked_mul(faces).ok_or(Error::OutOfBounds)?;
        let premultiplied = {
            let dfd = piece(bytes, le32(bytes, 48)? as usize, le32(bytes, 52)? as usize)?;
            if dfd.len() < 4 + 24 {
                return Err(Error::InvalidField("KTX2 data format descriptor".into()));
            }
            dfd[4 + 8 + 3] as u32 & FLAG_ALPHA_PREMULTIPLIED != 0
        };
        let bc1_opaque = bc.vk == VK_BC1_RGBA && le32(bytes, 12)? < VK_BC1_RGBA;

        let caps2 = is_cubemap.then_some(Caps2::CUBEMAP | Caps2::CUBEMAP_ALLFACES);
        let mut dds = Dds {
            header: Header::new_dxgi(
                height,
                width,
                (depth > 1).then_some(depth),
                format,
                Some(levels),
                Some(images),
                caps2,
            )?,
            header10: Some(Header10::new(
                format,
                is_cubemap,
                if depth > 1 {
                    D3D10ResourceDimension::Texture3D
                } else {
                    D3D10ResourceDimension::Texture2D
                },
                layers,
                if bc1_opaque {
                    AlphaMode::Opaque
                } else if premultiplied {
                    AlphaMode::PreMultiplied
                } else {
                    AlphaMode::Straight
                },
            )),
            data: Vec::new(),
        };
        let total = dds
            .get_array_stride()?
            .checked_mul(u64::from(images))
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(Error::OutOfBounds)?;
        if total > max_data_len {
            return Err(Error::SizeLimitExceeded {
                limit: max_data_len,
                at_least: total,
            });
        }

        // Check every level before allocating: the size each one needs, and
        // where it is.
        let images = images as usize;
        let mut index = Vec::with_capacity(levels as usize);
        for l in 0..levels {
            let base = HEADER_LEN + LEVEL_LEN * l as usize;
            let at = |o| {
                le64(bytes, base + o)
                    .and_then(|v| usize::try_from(v).map_err(|_| Error::TruncatedData))
            };
            let src = piece(bytes, at(0)?, at(8)?)?;
            let one = dds
                .exact_mip_size(l)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or(Error::OutOfBounds)?;
            let need = one.checked_mul(images).ok_or(Error::OutOfBounds)?;
            if scheme == SCHEME_NONE && src.len() != need {
                return Err(Error::InvalidField(format!(
                    "KTX2 level {l} has {} bytes, its size needs {need}",
                    src.len()
                )));
            }
            index.push((src, one, need));
        }

        if images == 1 {
            // Level after level is already the order DDS has.
            let mut data = Vec::new();
            for &(src, _, need) in &index {
                if scheme == SCHEME_NONE {
                    reserve(&mut data, total)?;
                    data.extend_from_slice(src);
                } else {
                    inflate(scheme, src, need, &mut data)?;
                    // The first level is most of the texture, so now the file
                    // has shown that its size is real.
                    reserve(&mut data, total)?;
                }
            }
            dds.data = data;
            return Ok(dds);
        }
        let stride = total / images;
        let mut data = Vec::new();
        let mut inflated = Vec::new();
        let mut at = 0;
        for &(src, one, need) in &index {
            let level = if scheme == SCHEME_NONE {
                src
            } else {
                inflated.clear();
                inflate(scheme, src, need, &mut inflated)?;
                &inflated[..]
            };
            if data.is_empty() {
                reserve(&mut data, total)?;
                data.resize(total, 0);
            }
            for (i, image) in level.chunks_exact(one).enumerate() {
                let to = i * stride + at;
                data[to..to + one].copy_from_slice(image);
            }
            at += one;
        }
        dds.data = data;
        Ok(dds)
    }
}

/// Room for `total` bytes in all, or an error if this machine has none.
fn reserve(data: &mut Vec<u8>, total: usize) -> Result<(), Error> {
    // `rusty_zstd` asks for some spare bytes at the end; without them the last
    // level would double the buffer.
    data.try_reserve_exact(total.saturating_add(64) - data.len())
        .map_err(|_| Error::OutOfBounds)
}

impl<D: AsRef<[u8]>> DdsBase<D> {
    /// Write a BC1 to BC7 texture as a KTX2 file, with all its mip levels,
    /// layers, cubemap faces or depth. Other formats give
    /// [`Error::UnsupportedFormat`].
    ///
    /// The blocks are copied as they are. [`Ktx2Options`] sets whether the
    /// colours are sRGB and whether the levels are compressed with Zstandard.
    /// A file without a DX10 header does not say whether its colours are sRGB;
    /// DXT1 to DXT5 count as sRGB, so give `with_srgb(false)` for old files with
    /// normals or other data.
    ///
    /// Of the alpha mode, KTX2 keeps [`AlphaMode::PreMultiplied`], and
    /// [`AlphaMode::Opaque`] for BC1.
    ///
    /// See [`Dds::from_ktx2`](crate::Dds::from_ktx2) for an example.
    pub fn write_ktx2<W: Write>(&self, w: &mut W, options: &Ktx2Options) -> Result<(), Error> {
        // DXT2 and DXT4 are DXT3 and DXT5 with premultiplied alpha, which DXGI
        // has no format for.
        let (format, premultiplied) = match (self.get_dxgi_format(), self.get_d3d_format()) {
            (Some(f), _) => (f, false),
            (None, Some(D3DFormat::DXT2)) => (DxgiFormat::BC2_UNorm_sRGB, true),
            (None, Some(D3DFormat::DXT4)) => (DxgiFormat::BC3_UNorm_sRGB, true),
            _ => return Err(Error::UnsupportedFormat),
        };
        let (bc, tagged_srgb) = Bc::from_dxgi(format).ok_or(Error::UnsupportedFormat)?;
        let srgb = options.srgb.unwrap_or(tagged_srgb);
        if srgb && bc.srgb.is_none() {
            return Err(Error::InvalidField(format!("{format:?} has no sRGB form")));
        }
        let (width, height) = (self.get_width(), self.get_height());
        let depth = self.get_depth();
        let levels = self.get_num_mipmap_levels();
        let (layers, faces) = (
            self.subresource_layer_count(),
            self.subresource_face_count(),
        );
        if width == 0
            || height == 0
            || levels == 0
            || levels > full_chain(width, height, depth)
            || (faces == 6 && (width != height || depth > 1))
            || (depth > 1 && layers > 1)
        {
            return Err(Error::InvalidField(
                "texture size, levels or layers KTX2 cannot hold".into(),
            ));
        }
        let alpha = self.header10.as_ref().map(|h| h.alpha_mode);
        let premultiplied = premultiplied || alpha == Some(AlphaMode::PreMultiplied);
        let bc1_opaque = bc.vk == VK_BC1_RGBA && alpha == Some(AlphaMode::Opaque);
        let vk = bc.vk + u32::from(srgb)
            - if bc1_opaque {
                VK_BC1_RGBA - VK_BC1_RGB
            } else {
                0
            };

        // Every surface is looked up once before anything is written, so a
        // truncated texture leaves no half a file behind.
        let mut sizes = Vec::with_capacity(levels as usize);
        for mip in 0..levels {
            let mut size = 0usize;
            for layer in 0..layers {
                for face in 0..faces {
                    let r = self.subresource_range(SubresourceId::new(mip, layer, face))?;
                    size = size.checked_add(r.len()).ok_or(Error::OutOfBounds)?;
                }
            }
            sizes.push(size);
        }
        let packed = self.compress_levels(options.compression, &sizes)?;

        let dfd = bc.descriptor(srgb, premultiplied, bc1_opaque);
        let entry = b"KTXwriter\0rusty_dds\0";
        let mut kvd = (entry.len() as u32).to_le_bytes().to_vec();
        kvd.extend_from_slice(entry);
        kvd.resize(kvd.len().div_ceil(4) * 4, 0);

        let dfd_off = HEADER_LEN + LEVEL_LEN * levels as usize;
        let kvd_off = dfd_off + dfd.len();
        // Compressed levels need no alignment; blocks start on a whole block.
        let align = if packed.is_some() {
            1
        } else {
            u64::from(bc.block_bytes)
        };
        let mut end = (kvd_off + kvd.len()) as u64;
        let mut index = vec![(0u64, 0u64, 0u64); levels as usize];
        for l in (0..levels as usize).rev() {
            let stored = packed.as_ref().map_or(sizes[l], |p| p[l].len()) as u64;
            let off = end.div_ceil(align) * align;
            index[l] = (off, stored, sizes[l] as u64);
            end = off + stored;
        }

        let mut head = Vec::with_capacity(kvd_off + kvd.len());
        head.extend_from_slice(&KTX2_ID);
        for v in [
            vk,
            1, // typeSize
            width,
            height,
            if depth > 1 { depth } else { 0 },
            if layers > 1 { layers } else { 0 },
            faces,
            levels,
            if packed.is_some() {
                SCHEME_ZSTD
            } else {
                SCHEME_NONE
            },
            dfd_off as u32,
            dfd.len() as u32,
            kvd_off as u32,
            kvd.len() as u32,
            0, // no supercompression global data: offset and length, 64 bits each
            0,
            0,
            0,
        ] {
            head.extend_from_slice(&v.to_le_bytes());
        }
        for (off, stored, size) in &index {
            for v in [off, stored, size] {
                head.extend_from_slice(&v.to_le_bytes());
            }
        }
        head.extend_from_slice(&dfd);
        head.extend_from_slice(&kvd);
        w.write_all(&head)?;

        let mut pos = head.len() as u64;
        for l in (0..levels).rev() {
            let (off, stored, _) = index[l as usize];
            w.write_all(&[0u8; 16][..(off - pos) as usize])?;
            match &packed {
                Some(p) => w.write_all(&p[l as usize])?,
                None => self.for_each_image(l, |data| Ok(w.write_all(data)?))?,
            }
            pos = off + stored;
        }
        Ok(())
    }

    /// The bytes of level `mip` of every layer and face, in KTX2 order.
    fn for_each_image(
        &self,
        mip: u32,
        mut f: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        for layer in 0..self.subresource_layer_count() {
            for face in 0..self.subresource_face_count() {
                f(self.surface(SubresourceId::new(mip, layer, face))?.data)?;
            }
        }
        Ok(())
    }

    /// Each level compressed by itself, or `None` for no compression.
    fn compress_levels(
        &self,
        compression: Ktx2Compression,
        sizes: &[usize],
    ) -> Result<Option<Vec<Vec<u8>>>, Error> {
        let _ = sizes;
        match compression {
            Ktx2Compression::None => Ok(None),
            #[cfg(feature = "ktx2-zstd")]
            Ktx2Compression::Zstd(level) => {
                if !(1..=22).contains(&level) {
                    return Err(Error::InvalidField(format!(
                        "zstd level {level}, not 1 to 22"
                    )));
                }
                let options = rusty_zstd::CompressOptions {
                    level,
                    // As libktx writes them: the loader checks the length.
                    checksum: false,
                };
                let mut buf = Vec::new();
                let mut out = Vec::with_capacity(sizes.len());
                for (mip, &size) in sizes.iter().enumerate() {
                    buf.clear();
                    buf.reserve(size);
                    self.for_each_image(mip as u32, |data| {
                        buf.extend_from_slice(data);
                        Ok(())
                    })?;
                    out.push(
                        rusty_zstd::compress_with(&buf, options)
                            .map_err(|e| Error::InvalidField(format!("zstd: {e:?}")))?,
                    );
                }
                Ok(Some(out))
            }
        }
    }
}
