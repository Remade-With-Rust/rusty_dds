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

use super::{D3DFormat, DataFormat, DxgiFormat};
use crate::error::*;
use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use std::fmt;
use std::io::{Read, Write};

/// The `DDS_PIXELFORMAT` structure: the pre-DX10 way to say what the pixels are.
#[derive(Clone, PartialEq, Eq)]
pub struct PixelFormat {
    /// Size of this structure in bytes; set to 32
    pub size: u32,

    /// Values which indicate what type of data is in the surface
    pub flags: PixelFormatFlags,

    /// Codes for specifying compressed or custom formats.
    pub fourcc: Option<FourCC>,

    /// Number of bits in an RGB (possibly including alpha) format. Valid when
    /// flags includes RGB or LUMINANCE.
    pub rgb_bit_count: Option<u32>,

    /// Red (or Y) mask for reading color data. For instance, given the A8R8G8B8 format,
    /// the red mask would be 0x00ff0000.
    pub r_bit_mask: Option<u32>,

    /// Green (or U) mask for reading color data. For instance, given the A8R8G8B8 format,
    /// the green mask would be 0x0000ff00.
    pub g_bit_mask: Option<u32>,

    /// Blue (or V) mask for reading color data. For instance, given the A8R8G8B8 format,
    /// the blue mask would be 0x000000ff
    pub b_bit_mask: Option<u32>,

    /// Alpha mask for reading alpha data. Valid of flags includes ALPHA_PIXELS or ALPHA.
    /// For instance, given the A8R8G8B8 format, the alpha mask would be 0xff000000
    pub a_bit_mask: Option<u32>,
}

impl PixelFormat {
    /// Reads the 32-byte structure.
    pub fn read<R: Read>(mut r: R) -> Result<PixelFormat, Error> {
        let size = r.read_u32::<LittleEndian>()?;
        if size != 32 {
            return Err(Error::InvalidField("Pixel format struct size".to_owned()));
        }
        let flags = PixelFormatFlags::from_bits_truncate(r.read_u32::<LittleEndian>()?);
        let fourcc = r.read_u32::<LittleEndian>()?;
        let rgb_bit_count = r.read_u32::<LittleEndian>()?;
        let r_bit_mask = r.read_u32::<LittleEndian>()?;
        let g_bit_mask = r.read_u32::<LittleEndian>()?;
        let b_bit_mask = r.read_u32::<LittleEndian>()?;
        let a_bit_mask = r.read_u32::<LittleEndian>()?;
        // An absent channel is stored as a zero mask. The classifier matches
        // absent masks as `None`, so a zero read back as `Some(0)` made every
        // format with a missing channel (`G16R16`, `X8R8G8B8` writers that
        // zero alpha, ...) unclassifiable.
        let nz = |m: u32| if m == 0 { None } else { Some(m) };
        Ok(PixelFormat {
            size,
            flags,
            fourcc: if flags.contains(PixelFormatFlags::FOURCC) {
                Some(FourCC(fourcc))
            } else {
                None
            },
            rgb_bit_count: if flags.contains(PixelFormatFlags::RGB)
                || flags.contains(PixelFormatFlags::LUMINANCE)
            {
                Some(rgb_bit_count)
            } else {
                None
            },
            // Luminance formats store their one mask in the red field. Dropping
            // it left every L8/L16/A8L8/A4L4 file unclassifiable.
            r_bit_mask: if flags.contains(PixelFormatFlags::RGB)
                || flags.contains(PixelFormatFlags::LUMINANCE)
            {
                nz(r_bit_mask)
            } else {
                None
            },
            g_bit_mask: if flags.contains(PixelFormatFlags::RGB) {
                nz(g_bit_mask)
            } else {
                None
            },
            b_bit_mask: if flags.contains(PixelFormatFlags::RGB) {
                nz(b_bit_mask)
            } else {
                None
            },
            a_bit_mask: if flags.contains(PixelFormatFlags::ALPHA_PIXELS)
                || flags.contains(PixelFormatFlags::ALPHA)
            {
                nz(a_bit_mask)
            } else {
                None
            },
        })
    }

    /// Writes the 32-byte structure.
    pub fn write<W: Write>(&self, w: &mut W) -> Result<(), Error> {
        w.write_u32::<LittleEndian>(self.size)?;
        w.write_u32::<LittleEndian>(self.flags.bits())?;
        w.write_u32::<LittleEndian>(self.fourcc.as_ref().unwrap_or(&FourCC(0)).0)?;
        w.write_u32::<LittleEndian>(self.rgb_bit_count.unwrap_or(0))?;
        w.write_u32::<LittleEndian>(self.r_bit_mask.unwrap_or(0))?;
        w.write_u32::<LittleEndian>(self.g_bit_mask.unwrap_or(0))?;
        w.write_u32::<LittleEndian>(self.b_bit_mask.unwrap_or(0))?;
        w.write_u32::<LittleEndian>(self.a_bit_mask.unwrap_or(0))?;
        Ok(())
    }
}

impl fmt::Debug for PixelFormat {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        writeln!(f, "    Pixel Format:")?;
        writeln!(f, "      flags: {:?}", self.flags)?;
        writeln!(f, "      fourcc: {:?}", self.fourcc)?;
        writeln!(f, "      bits_per_pixel: {:?}", self.rgb_bit_count)?;
        writeln!(
            f,
            "      RGBA bitmasks: {:?}, {:?}, {:?}, {:?}",
            self.r_bit_mask, self.g_bit_mask, self.b_bit_mask, self.a_bit_mask
        )?;
        Ok(())
    }
}

impl Default for PixelFormat {
    fn default() -> PixelFormat {
        PixelFormat {
            size: 32, // must be 32
            flags: PixelFormatFlags::empty(),
            fourcc: None,
            rgb_bit_count: None,
            r_bit_mask: None,
            g_bit_mask: None,
            b_bit_mask: None,
            a_bit_mask: None,
        }
    }
}

impl From<D3DFormat> for PixelFormat {
    fn from(format: D3DFormat) -> PixelFormat {
        let mut pf: PixelFormat = Default::default();
        // A FourCC wins over a bit count. The float and 16-bit formats
        // (`A16B16G16R16F`, `R32F`, ...) have BOTH, and they are identified on
        // read by their FourCC alone: writing them as masked RGB produced a
        // header with no masks that nothing could classify back.
        if let Some(fourcc) = format.get_fourcc() {
            pf.flags.insert(PixelFormatFlags::FOURCC);
            pf.fourcc = Some(fourcc);
        } else if let Some(bpp) = format.get_bits_per_pixel() {
            // Luminance and alpha-only layouts carry their own flag; the reader
            // keys on it, and `RGB` would make them unreadable.
            match format {
                D3DFormat::L8 | D3DFormat::L16 | D3DFormat::A8L8 | D3DFormat::A4L4 => {
                    pf.flags.insert(PixelFormatFlags::LUMINANCE)
                }
                D3DFormat::A8 => pf.flags.insert(PixelFormatFlags::ALPHA),
                _ => pf.flags.insert(PixelFormatFlags::RGB),
            }
            pf.rgb_bit_count = Some(bpp as u32)
        }
        if let Some(abitmask) = format.a_bit_mask() {
            pf.flags.insert(PixelFormatFlags::ALPHA_PIXELS);
            pf.a_bit_mask = Some(abitmask);
        }
        pf.r_bit_mask = format.r_bit_mask();
        pf.g_bit_mask = format.g_bit_mask();
        pf.b_bit_mask = format.b_bit_mask();
        pf
    }
}

impl From<DxgiFormat> for PixelFormat {
    fn from(format: DxgiFormat) -> PixelFormat {
        let mut pf: PixelFormat = Default::default();
        if let Some(bpp) = format.get_bits_per_pixel() {
            pf.flags.insert(PixelFormatFlags::RGB); // means uncompressed
            pf.rgb_bit_count = Some(bpp as u32)
        }
        pf.fourcc = Some(FourCC(FourCC::DX10)); // we always use extention for Dxgi
        pf.flags.insert(PixelFormatFlags::FOURCC);

        // flags::ALPHA_PIXELS is not set, use DX10 extension.
        // r_bit_mask, g_bit_mask, b_bit_mask and a_bit_mask are not set.
        // FIXME - we may need to set these in some circumstances.
        pf
    }
}

bitflags! {
    /// Which fields of a [`PixelFormat`] are valid.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct PixelFormatFlags: u32 {
        /// Texture contains alpha data.
        const ALPHA_PIXELS = 0x1;
        /// Alpha channel only uncomressed data (used in older DDS files)
        const ALPHA = 0x2;
        /// Texture contains compressed RGB data.
        const FOURCC = 0x4;
        /// Texture contains uncompressed RGB data.
        const RGB = 0x40;
        /// YUV uncompressed data (used in older DDS files)
        const YUV = 0x200;
        /// Single channel color uncompressed data (used in older DDS files)
        const LUMINANCE = 0x20000;
    }
}

/// A four-character code, or for some float and 16-bit formats a D3D format
/// number, as the `u32` in the file.
///
/// ```
/// use rusty_dds::FourCC;
/// assert_eq!(FourCC::DXT1, u32::from_le_bytes(*b"DXT1"));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FourCC(pub u32);

impl FourCC {
    /// No code.
    pub const NONE: u32 = 0;

    // D3D formats
    /// `"DXT1"`: BC1.
    pub const DXT1: u32 = 0x31545844;
    /// `"DXT2"`: BC2 with premultiplied alpha.
    pub const DXT2: u32 = 0x32545844;
    /// `"DXT3"`: BC2.
    pub const DXT3: u32 = 0x33545844;
    /// `"DXT4"`: BC3 with premultiplied alpha.
    pub const DXT4: u32 = 0x34545844;
    /// `"DXT5"`: BC3.
    pub const DXT5: u32 = 0x35545844;
    /// `"RGBG"`: `R8G8_B8G8`.
    pub const R8G8_B8G8: u32 = 0x47424752;
    /// `"GRGB"`: `G8R8_G8B8`.
    pub const G8R8_G8B8: u32 = 0x42475247;
    /// D3D format number 36: `A16B16G16R16`.
    pub const A16B16G16R16: u32 = 36;
    /// D3D format number 110: `Q16W16V16U16`.
    pub const Q16W16V16U16: u32 = 110;
    /// D3D format number 111: `R16F`.
    pub const R16F: u32 = 111;
    /// D3D format number 112: `G16R16F`.
    pub const G16R16F: u32 = 112;
    /// D3D format number 113: `A16B16G16R16F`.
    pub const A16B16G16R16F: u32 = 113;
    /// D3D format number 114: `R32F`.
    pub const R32F: u32 = 114;
    /// D3D format number 115: `G32R32F`.
    pub const G32R32F: u32 = 115;
    /// D3D format number 116: `A32B32G32R32F`.
    pub const A32B32G32R32F: u32 = 116;
    /// `"UYVY"`: packed 4:2:2 YUV.
    pub const UYVY: u32 = 0x59565955;
    /// `"YUY2"`: packed 4:2:2 YUV.
    pub const YUY2: u32 = 0x32595559;
    /// D3D format number 117: `D3DFMT_CxV8U8`.
    pub const CXV8U8: u32 = 117;
    /// `"ATI1"`: BC4 unsigned.
    pub const ATI1: u32 = 0x31495441;
    /// `"ATI2"`: BC5 unsigned.
    pub const ATI2: u32 = 0x32495441;
    /// `"DX10"`: the format is in the DX10 header.
    pub const DX10: u32 = 0x30315844;

    // DXGI formats (different names, often for same things)
    /// `"DXT1"`: BC1.
    pub const BC1_UNORM: u32 = 0x31545844;
    /// `"DXT3"`: BC2.
    pub const BC2_UNORM: u32 = 0x33545844;
    /// `"DXT5"`: BC3.
    pub const BC3_UNORM: u32 = 0x35545844;
    /// `"BC4U"`: BC4 unsigned.
    pub const BC4_UNORM: u32 = 0x55344342;
    /// `"BC4S"`: BC4 signed.
    pub const BC4_SNORM: u32 = 0x53344342;
    /// `"ATI2"`: BC5 unsigned.
    pub const BC5_UNORM: u32 = 0x32495441;
    /// `"BC5S"`: BC5 signed.
    pub const BC5_SNORM: u32 = 0x53354342;
    /// `"RGBG"`: `R8G8_B8G8_UNORM`.
    pub const R8G8_B8G8_UNORM: u32 = 0x47424752;
    /// `"GRGB"`: `G8R8_G8B8_UNORM`.
    pub const G8R8_G8B8_UNORM: u32 = 0x42475247;
    /// D3D format number 36: `R16G16B16A16_UNORM`.
    pub const R16G16B16A16_UNORM: u32 = 36;
    /// D3D format number 110: `R16G16B16A16_SNORM`.
    pub const R16G16B16A16_SNORM: u32 = 110;
    /// D3D format number 111: `R16_FLOAT`.
    pub const R16_FLOAT: u32 = 111;
    /// D3D format number 112: `R16G16_FLOAT`.
    pub const R16G16_FLOAT: u32 = 112;
    /// D3D format number 113: `R16G16B16A16_FLOAT`.
    pub const R16G16B16A16_FLOAT: u32 = 113;
    /// D3D format number 114: `R32_FLOAT`.
    pub const R32_FLOAT: u32 = 114;
    /// D3D format number 115: `R32G32_FLOAT`.
    pub const R32G32_FLOAT: u32 = 115;
    /// D3D format number 116: `R32G32B32A32_FLOAT`.
    pub const R32G32B32A32_FLOAT: u32 = 116;
}
