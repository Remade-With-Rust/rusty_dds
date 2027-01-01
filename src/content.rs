//! LDR content classification shared by decode, encode, and upload plans.

use crate::error::Error;
use crate::format::{D3DFormat, DxgiFormat};
use crate::DdsBase;

/// Tightly packed RGBA8 image (row-major).
///
/// For volumes (`depth > 1`), slices are stacked in order `z = 0 .. depth-1`,
/// each `width * height * 4` bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImageRgba8 {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Always ≥ 1. `1` for 2D / cubemap faces / array layers.
    pub depth: u32,
    /// `width * height * depth * 4` bytes: R, G, B, A.
    pub pixels: Vec<u8>,
}

/// Tightly packed RGBA f32 pixels (HDR decode output).
///
/// For volumes (`depth > 1`), slices are stacked in order `z = 0 .. depth-1`,
/// each `width * height * 4` floats. BC6H carries no alpha; A is `1.0`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ImageRgbaF32 {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Always ≥ 1. `1` for 2D / cubemap faces / array layers.
    pub depth: u32,
    /// `width * height * depth * 4` floats: R, G, B, A.
    pub pixels: Vec<f32>,
}

/// HDR (float-output) content set — separate from [`DecodeContent`] so the
/// LDR matrix (`ALL_LDR`, `decode_rgba8`, encode) is untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum HdrDecodeContent {
    /// BC6H unsigned half-float (`DXGI_FORMAT_BC6H_UF16` / `_Typeless`).
    Bc6hUf16,
    /// BC6H signed half-float (`DXGI_FORMAT_BC6H_SF16`).
    Bc6hSf16,
}

impl HdrDecodeContent {
    /// Short lower-case name, such as `bc6h_uf16`.
    pub fn name(self) -> &'static str {
        match self {
            HdrDecodeContent::Bc6hUf16 => "bc6h_uf16",
            HdrDecodeContent::Bc6hSf16 => "bc6h_sf16",
        }
    }
}

impl ImageRgbaF32 {
    /// An image from its dimensions and tightly packed pixels.
    ///
    /// `pixels` should hold `width * height * depth * 4` floats. Nothing is
    /// checked here.
    pub fn new(width: u32, height: u32, depth: u32, pixels: Vec<f32>) -> Self {
        Self {
            width,
            height,
            depth,
            pixels,
        }
    }
}

impl ImageRgba8 {
    /// An image from its dimensions and tightly packed pixels.
    ///
    /// `pixels` should hold `width * height * depth * 4` bytes. Nothing is
    /// checked here: the encoder checks the length when it gets the image.
    pub fn new(width: u32, height: u32, depth: u32, pixels: Vec<u8>) -> Self {
        Self {
            width,
            height,
            depth,
            pixels,
        }
    }

    /// R, G, B, A at `(x, y)` in the first slice; `None` outside the image.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        self.pixel3(x, y, 0)
    }

    /// R, G, B, A at `(x, y, z)`; `None` outside the image.
    pub fn pixel3(&self, x: u32, y: u32, z: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height || z >= self.depth {
            return None;
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let i = ((z as usize * h + y as usize) * w + x as usize) * 4;
        self.pixels.get(i..i + 4)?.try_into().ok()
    }
}

/// Public LDR format classification (decode + encode matrix).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DecodeContent {
    /// BC1 (DXT1): RGB with optional 1-bit alpha, 4 bits per pixel.
    Bc1,
    /// BC2 (DXT3): RGB with 4-bit alpha, 8 bits per pixel.
    Bc2,
    /// BC3 (DXT5): RGB with smooth alpha, 8 bits per pixel.
    Bc3,
    /// BC4, one unsigned channel, 4 bits per pixel.
    Bc4UNorm,
    /// BC4, one signed channel, 4 bits per pixel.
    Bc4SNorm,
    /// BC5 (ATI2), two unsigned channels, 8 bits per pixel.
    Bc5UNorm,
    /// BC5, two signed channels, 8 bits per pixel.
    Bc5SNorm,
    /// BC7: high-quality RGB or RGBA, 8 bits per pixel.
    Bc7,
    /// Uncompressed bytes R, G, B, A.
    Rgba8,
    /// Uncompressed bytes B, G, R, A.
    Bgra8,
}

impl DecodeContent {
    /// Every variant.
    pub const ALL_LDR: &'static [DecodeContent] = &[
        DecodeContent::Bc1,
        DecodeContent::Bc2,
        DecodeContent::Bc3,
        DecodeContent::Bc4UNorm,
        DecodeContent::Bc4SNorm,
        DecodeContent::Bc5UNorm,
        DecodeContent::Bc5SNorm,
        DecodeContent::Bc7,
        DecodeContent::Rgba8,
        DecodeContent::Bgra8,
    ];

    /// Short lower-case name, such as `bc7`. [`Self::from_name`] is the inverse.
    pub fn name(self) -> &'static str {
        match self {
            DecodeContent::Bc1 => "bc1",
            DecodeContent::Bc2 => "bc2",
            DecodeContent::Bc3 => "bc3",
            DecodeContent::Bc4UNorm => "bc4u",
            DecodeContent::Bc4SNorm => "bc4s",
            DecodeContent::Bc5UNorm => "bc5u",
            DecodeContent::Bc5SNorm => "bc5s",
            DecodeContent::Bc7 => "bc7",
            DecodeContent::Rgba8 => "rgba8",
            DecodeContent::Bgra8 => "bgra8",
        }
    }

    /// Parse CLI / docs names (`bc1`, `bc7`, `rgba8`, …).
    pub fn from_name(s: &str) -> Option<DecodeContent> {
        DecodeContent::ALL_LDR
            .iter()
            .copied()
            .find(|c| c.name().eq_ignore_ascii_case(s))
    }

    /// Bytes of one 4x4 block: 8 or 16. `None` for the uncompressed formats.
    pub fn block_bytes(self) -> Option<usize> {
        match self {
            DecodeContent::Bc1 | DecodeContent::Bc4UNorm | DecodeContent::Bc4SNorm => Some(8),
            DecodeContent::Bc2
            | DecodeContent::Bc3
            | DecodeContent::Bc5UNorm
            | DecodeContent::Bc5SNorm
            | DecodeContent::Bc7 => Some(16),
            DecodeContent::Rgba8 | DecodeContent::Bgra8 => None,
        }
    }
}

impl<D: AsRef<[u8]>> DdsBase<D> {
    /// Classify this DDS for LDR RGBA8 decode/encode, if supported.
    pub fn decode_content(&self) -> Result<DecodeContent, Error> {
        if let Some(dxgi) = self.get_dxgi_format() {
            return dxgi_decode_content(dxgi);
        }
        if let Some(d3d) = self.get_d3d_format() {
            return d3d_decode_content(d3d);
        }
        Err(Error::UnsupportedFormat)
    }

    /// Classify for the RGBA8 decode path: [`Self::decode_content`], plus the
    /// 32-bit layouts whose fourth byte is padding rather than alpha
    /// (`X8R8G8B8`, `X8B8G8R8`, `B8G8R8X8_UNORM`). Those return `opaque = true`
    /// and decode with alpha forced to 255, whatever the padding byte holds —
    /// the value DirectXTex, FFmpeg and a GPU sampler give an X channel. They
    /// are not in the encode matrix, so `decode_content` keeps refusing them.
    pub(crate) fn rgba8_content(&self) -> Result<(DecodeContent, bool), Error> {
        use crate::format::FormatOf;
        let err = match self.decode_content() {
            Ok(c) => return Ok((c, false)),
            Err(e) => e,
        };
        match self.format_of() {
            Some(FormatOf::Dxgi(
                DxgiFormat::B8G8R8X8_UNorm
                | DxgiFormat::B8G8R8X8_Typeless
                | DxgiFormat::B8G8R8X8_UNorm_sRGB,
            ))
            | Some(FormatOf::D3d(D3DFormat::X8R8G8B8)) => Ok((DecodeContent::Bgra8, true)),
            Some(FormatOf::D3d(D3DFormat::X8B8G8R8)) => Ok((DecodeContent::Rgba8, true)),
            _ => Err(err),
        }
    }

    /// Classify this DDS for HDR float decode ([`crate::Dds::decode_rgba_f32`]).
    pub fn hdr_decode_content(&self) -> Result<HdrDecodeContent, Error> {
        match self.get_dxgi_format() {
            Some(DxgiFormat::BC6H_Typeless) | Some(DxgiFormat::BC6H_UF16) => {
                Ok(HdrDecodeContent::Bc6hUf16)
            }
            Some(DxgiFormat::BC6H_SF16) => Ok(HdrDecodeContent::Bc6hSf16),
            _ => Err(Error::UnsupportedFormat),
        }
    }
}

#[cfg_attr(not(any(feature = "decode", feature = "encode")), allow(dead_code))]
pub(crate) fn slice_payload_bytes(
    kind: DecodeContent,
    width: u32,
    height: u32,
) -> Result<usize, Error> {
    if width == 0 || height == 0 {
        return Err(Error::InvalidField("zero image dimension".into()));
    }
    match kind.block_bytes() {
        Some(block_bytes) => {
            let bx = (width as usize).div_ceil(4);
            let by = (height as usize).div_ceil(4);
            bx.checked_mul(by)
                .and_then(|n| n.checked_mul(block_bytes))
                .ok_or(Error::OutOfBounds)
        }
        None => (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or(Error::OutOfBounds),
    }
}

pub(crate) fn dxgi_decode_content(format: DxgiFormat) -> Result<DecodeContent, Error> {
    use DxgiFormat::*;
    Ok(match format {
        BC1_Typeless | BC1_UNorm | BC1_UNorm_sRGB => DecodeContent::Bc1,
        BC2_Typeless | BC2_UNorm | BC2_UNorm_sRGB => DecodeContent::Bc2,
        BC3_Typeless | BC3_UNorm | BC3_UNorm_sRGB => DecodeContent::Bc3,
        BC4_Typeless | BC4_UNorm => DecodeContent::Bc4UNorm,
        BC4_SNorm => DecodeContent::Bc4SNorm,
        BC5_Typeless | BC5_UNorm => DecodeContent::Bc5UNorm,
        BC5_SNorm => DecodeContent::Bc5SNorm,
        BC7_Typeless | BC7_UNorm | BC7_UNorm_sRGB => DecodeContent::Bc7,
        R8G8B8A8_Typeless | R8G8B8A8_UNorm | R8G8B8A8_UNorm_sRGB | R8G8B8A8_UInt => {
            DecodeContent::Rgba8
        }
        B8G8R8A8_Typeless | B8G8R8A8_UNorm | B8G8R8A8_UNorm_sRGB => DecodeContent::Bgra8,
        _ => return Err(Error::UnsupportedFormat),
    })
}

fn d3d_decode_content(format: D3DFormat) -> Result<DecodeContent, Error> {
    use D3DFormat::*;
    Ok(match format {
        DXT1 => DecodeContent::Bc1,
        DXT2 | DXT3 => DecodeContent::Bc2,
        DXT4 | DXT5 => DecodeContent::Bc3,
        // The legacy masks for exactly the DXGI byte layouts above: A8R8G8B8
        // is B8G8R8A8_UNORM in memory and A8B8G8R8 is R8G8B8A8_UNORM, the same
        // mapping DirectXTex's legacy table makes.
        A8R8G8B8 => DecodeContent::Bgra8,
        A8B8G8R8 => DecodeContent::Rgba8,
        _ => return Err(Error::UnsupportedFormat),
    })
}
