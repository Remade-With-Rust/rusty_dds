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

use super::pixel_format::{FourCC, PixelFormat};
use super::DataFormat;

crate::c_enum::c_enum! {
/// `DXGI_FORMAT`: the format in a DX10 header, as its number there.
///
/// The `ASTC_*` values are not Microsoft's. They are the numbers other tools
/// use for ASTC in DDS files.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
#[non_exhaustive]
pub enum DxgiFormat {
    /// `DXGI_FORMAT_UNKNOWN`
    Unknown                     = 0,
    /// `DXGI_FORMAT_R32G32B32A32_TYPELESS`
    R32G32B32A32_Typeless       = 1,
    /// `DXGI_FORMAT_R32G32B32A32_FLOAT`
    R32G32B32A32_Float          = 2,
    /// `DXGI_FORMAT_R32G32B32A32_UINT`
    R32G32B32A32_UInt           = 3,
    /// `DXGI_FORMAT_R32G32B32A32_SINT`
    R32G32B32A32_SInt           = 4,
    /// `DXGI_FORMAT_R32G32B32_TYPELESS`
    R32G32B32_Typeless          = 5,
    /// `DXGI_FORMAT_R32G32B32_FLOAT`
    R32G32B32_Float             = 6,
    /// `DXGI_FORMAT_R32G32B32_UINT`
    R32G32B32_UInt              = 7,
    /// `DXGI_FORMAT_R32G32B32_SINT`
    R32G32B32_SInt              = 8,
    /// `DXGI_FORMAT_R16G16B16A16_TYPELESS`
    R16G16B16A16_Typeless       = 9,
    /// `DXGI_FORMAT_R16G16B16A16_FLOAT`
    R16G16B16A16_Float          = 10,
    /// `DXGI_FORMAT_R16G16B16A16_UNORM`
    R16G16B16A16_UNorm          = 11,
    /// `DXGI_FORMAT_R16G16B16A16_UINT`
    R16G16B16A16_UInt           = 12,
    /// `DXGI_FORMAT_R16G16B16A16_SNORM`
    R16G16B16A16_SNorm          = 13,
    /// `DXGI_FORMAT_R16G16B16A16_SINT`
    R16G16B16A16_SInt           = 14,
    /// `DXGI_FORMAT_R32G32_TYPELESS`
    R32G32_Typeless             = 15,
    /// `DXGI_FORMAT_R32G32_FLOAT`
    R32G32_Float                = 16,
    /// `DXGI_FORMAT_R32G32_UINT`
    R32G32_UInt                 = 17,
    /// `DXGI_FORMAT_R32G32_SINT`
    R32G32_SInt                 = 18,
    /// `DXGI_FORMAT_R32G8X24_TYPELESS`
    R32G8X24_Typeless           = 19,
    /// `DXGI_FORMAT_D32_FLOAT_S8X24_UINT`
    D32_Float_S8X24_UInt        = 20,
    /// `DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS`
    R32_Float_X8X24_Typeless    = 21,
    /// `DXGI_FORMAT_X32_TYPELESS_G8X24_UINT`
    X32_Typeless_G8X24_UInt     = 22,
    /// `DXGI_FORMAT_R10G10B10A2_TYPELESS`
    R10G10B10A2_Typeless        = 23,
    /// `DXGI_FORMAT_R10G10B10A2_UNORM`
    R10G10B10A2_UNorm           = 24,
    /// `DXGI_FORMAT_R10G10B10A2_UINT`
    R10G10B10A2_UInt            = 25,
    /// `DXGI_FORMAT_R11G11B10_FLOAT`
    R11G11B10_Float             = 26,
    /// `DXGI_FORMAT_R8G8B8A8_TYPELESS`
    R8G8B8A8_Typeless           = 27,
    /// `DXGI_FORMAT_R8G8B8A8_UNORM`
    R8G8B8A8_UNorm              = 28,
    /// `DXGI_FORMAT_R8G8B8A8_UNORM_SRGB`
    R8G8B8A8_UNorm_sRGB         = 29,
    /// `DXGI_FORMAT_R8G8B8A8_UINT`
    R8G8B8A8_UInt               = 30,
    /// `DXGI_FORMAT_R8G8B8A8_SNORM`
    R8G8B8A8_SNorm              = 31,
    /// `DXGI_FORMAT_R8G8B8A8_SINT`
    R8G8B8A8_SInt               = 32,
    /// `DXGI_FORMAT_R16G16_TYPELESS`
    R16G16_Typeless             = 33,
    /// `DXGI_FORMAT_R16G16_FLOAT`
    R16G16_Float                = 34,
    /// `DXGI_FORMAT_R16G16_UNORM`
    R16G16_UNorm                = 35,
    /// `DXGI_FORMAT_R16G16_UINT`
    R16G16_UInt                 = 36,
    /// `DXGI_FORMAT_R16G16_SNORM`
    R16G16_SNorm                = 37,
    /// `DXGI_FORMAT_R16G16_SINT`
    R16G16_SInt                 = 38,
    /// `DXGI_FORMAT_R32_TYPELESS`
    R32_Typeless                = 39,
    /// `DXGI_FORMAT_D32_FLOAT`
    D32_Float                   = 40,
    /// `DXGI_FORMAT_R32_FLOAT`
    R32_Float                   = 41,
    /// `DXGI_FORMAT_R32_UINT`
    R32_UInt                    = 42,
    /// `DXGI_FORMAT_R32_SINT`
    R32_SInt                    = 43,
    /// `DXGI_FORMAT_R24G8_TYPELESS`
    R24G8_Typeless              = 44,
    /// `DXGI_FORMAT_D24_UNORM_S8_UINT`
    D24_UNorm_S8_UInt           = 45,
    /// `DXGI_FORMAT_R24_UNORM_X8_TYPELESS`
    R24_UNorm_X8_Typeless       = 46,
    /// `DXGI_FORMAT_X24_TYPELESS_G8_UINT`
    X24_Typeless_G8_UInt        = 47,
    /// `DXGI_FORMAT_R8G8_TYPELESS`
    R8G8_Typeless               = 48,
    /// `DXGI_FORMAT_R8G8_UNORM`
    R8G8_UNorm                  = 49,
    /// `DXGI_FORMAT_R8G8_UINT`
    R8G8_UInt                   = 50,
    /// `DXGI_FORMAT_R8G8_SNORM`
    R8G8_SNorm                  = 51,
    /// `DXGI_FORMAT_R8G8_SINT`
    R8G8_SInt                   = 52,
    /// `DXGI_FORMAT_R16_TYPELESS`
    R16_Typeless                = 53,
    /// `DXGI_FORMAT_R16_FLOAT`
    R16_Float                   = 54,
    /// `DXGI_FORMAT_D16_UNORM`
    D16_UNorm                   = 55,
    /// `DXGI_FORMAT_R16_UNORM`
    R16_UNorm                   = 56,
    /// `DXGI_FORMAT_R16_UINT`
    R16_UInt                    = 57,
    /// `DXGI_FORMAT_R16_SNORM`
    R16_SNorm                   = 58,
    /// `DXGI_FORMAT_R16_SINT`
    R16_SInt                    = 59,
    /// `DXGI_FORMAT_R8_TYPELESS`
    R8_Typeless                 = 60,
    /// `DXGI_FORMAT_R8_UNORM`
    R8_UNorm                    = 61,
    /// `DXGI_FORMAT_R8_UINT`
    R8_UInt                     = 62,
    /// `DXGI_FORMAT_R8_SNORM`
    R8_SNorm                    = 63,
    /// `DXGI_FORMAT_R8_SINT`
    R8_SInt                     = 64,
    /// `DXGI_FORMAT_A8_UNORM`
    A8_UNorm                    = 65,
    /// `DXGI_FORMAT_R1_UNORM`
    R1_UNorm                    = 66,
    /// `DXGI_FORMAT_R9G9B9E5_SHAREDEXP`
    R9G9B9E5_SharedExp          = 67,
    /// `DXGI_FORMAT_R8G8_B8G8_UNORM`
    R8G8_B8G8_UNorm             = 68,
    /// `DXGI_FORMAT_G8R8_G8B8_UNORM`
    G8R8_G8B8_UNorm             = 69,
    /// `DXGI_FORMAT_BC1_TYPELESS`
    BC1_Typeless                = 70,
    /// `DXGI_FORMAT_BC1_UNORM`
    BC1_UNorm                   = 71,
    /// `DXGI_FORMAT_BC1_UNORM_SRGB`
    BC1_UNorm_sRGB              = 72,
    /// `DXGI_FORMAT_BC2_TYPELESS`
    BC2_Typeless                = 73,
    /// `DXGI_FORMAT_BC2_UNORM`
    BC2_UNorm                   = 74,
    /// `DXGI_FORMAT_BC2_UNORM_SRGB`
    BC2_UNorm_sRGB              = 75,
    /// `DXGI_FORMAT_BC3_TYPELESS`
    BC3_Typeless                = 76,
    /// `DXGI_FORMAT_BC3_UNORM`
    BC3_UNorm                   = 77,
    /// `DXGI_FORMAT_BC3_UNORM_SRGB`
    BC3_UNorm_sRGB              = 78,
    /// `DXGI_FORMAT_BC4_TYPELESS`
    BC4_Typeless                = 79,
    /// `DXGI_FORMAT_BC4_UNORM`
    BC4_UNorm                   = 80,
    /// `DXGI_FORMAT_BC4_SNORM`
    BC4_SNorm                   = 81,
    /// `DXGI_FORMAT_BC5_TYPELESS`
    BC5_Typeless                = 82,
    /// `DXGI_FORMAT_BC5_UNORM`
    BC5_UNorm                   = 83,
    /// `DXGI_FORMAT_BC5_SNORM`
    BC5_SNorm                   = 84,
    /// `DXGI_FORMAT_B5G6R5_UNORM`
    B5G6R5_UNorm                = 85,
    /// `DXGI_FORMAT_B5G5R5A1_UNORM`
    B5G5R5A1_UNorm              = 86,
    /// `DXGI_FORMAT_B8G8R8A8_UNORM`
    B8G8R8A8_UNorm              = 87,
    /// `DXGI_FORMAT_B8G8R8X8_UNORM`
    B8G8R8X8_UNorm              = 88,
    /// `DXGI_FORMAT_R10G10B10_XR_BIAS_A2_UNORM`
    R10G10B10_XR_Bias_A2_UNorm  = 89,
    /// `DXGI_FORMAT_B8G8R8A8_TYPELESS`
    B8G8R8A8_Typeless           = 90,
    /// `DXGI_FORMAT_B8G8R8A8_UNORM_SRGB`
    B8G8R8A8_UNorm_sRGB         = 91,
    /// `DXGI_FORMAT_B8G8R8X8_TYPELESS`
    B8G8R8X8_Typeless           = 92,
    /// `DXGI_FORMAT_B8G8R8X8_UNORM_SRGB`
    B8G8R8X8_UNorm_sRGB         = 93,
    /// `DXGI_FORMAT_BC6H_TYPELESS`
    BC6H_Typeless               = 94,
    /// `DXGI_FORMAT_BC6H_UF16`
    BC6H_UF16                   = 95,
    /// `DXGI_FORMAT_BC6H_SF16`
    BC6H_SF16                   = 96,
    /// `DXGI_FORMAT_BC7_TYPELESS`
    BC7_Typeless                = 97,
    /// `DXGI_FORMAT_BC7_UNORM`
    BC7_UNorm                   = 98,
    /// `DXGI_FORMAT_BC7_UNORM_SRGB`
    BC7_UNorm_sRGB              = 99,
    /// `DXGI_FORMAT_AYUV`
    AYUV                        = 100,
    /// `DXGI_FORMAT_Y410`
    Y410                        = 101,
    /// `DXGI_FORMAT_Y416`
    Y416                        = 102,
    /// `DXGI_FORMAT_NV12`
    NV12                        = 103,
    /// `DXGI_FORMAT_P010`
    P010                        = 104,
    /// `DXGI_FORMAT_P016`
    P016                        = 105,
    /// `DXGI_FORMAT_420_OPAQUE`
    Format_420_Opaque           = 106,
    /// `DXGI_FORMAT_YUY2`
    YUY2                        = 107,
    /// `DXGI_FORMAT_Y210`
    Y210                        = 108,
    /// `DXGI_FORMAT_Y216`
    Y216                        = 109,
    /// `DXGI_FORMAT_NV11`
    NV11                        = 110,
    /// `DXGI_FORMAT_AI44`
    AI44                        = 111,
    /// `DXGI_FORMAT_IA44`
    IA44                        = 112,
    /// `DXGI_FORMAT_P8`
    P8                          = 113,
    /// `DXGI_FORMAT_A8P8`
    A8P8                        = 114,
    /// `DXGI_FORMAT_B4G4R4A4_UNORM`
    B4G4R4A4_UNorm              = 115,
    /// `DXGI_FORMAT_P208`
    P208                        = 130,
    /// `DXGI_FORMAT_V208`
    V208                        = 131,
    /// `DXGI_FORMAT_V408`
    V408                        = 132,
    // ASTC: not a Microsoft-defined DXGI format. These are the de facto
    // values (image-rs/image-dds, and the tools it interoperates with): three
    // per footprint, four apart. See docs/formats.md.
    /// ASTC 4x4 blocks, typeless.
    ASTC_4X4_Typeless           = 133,
    /// ASTC 4x4 blocks, linear.
    ASTC_4X4_UNorm              = 134,
    /// ASTC 4x4 blocks, sRGB.
    ASTC_4X4_UNorm_sRGB         = 135,
    /// ASTC 5x4 blocks, typeless.
    ASTC_5X4_Typeless           = 137,
    /// ASTC 5x4 blocks, linear.
    ASTC_5X4_UNorm              = 138,
    /// ASTC 5x4 blocks, sRGB.
    ASTC_5X4_UNorm_sRGB         = 139,
    /// ASTC 5x5 blocks, typeless.
    ASTC_5X5_Typeless           = 141,
    /// ASTC 5x5 blocks, linear.
    ASTC_5X5_UNorm              = 142,
    /// ASTC 5x5 blocks, sRGB.
    ASTC_5X5_UNorm_sRGB         = 143,
    /// ASTC 6x5 blocks, typeless.
    ASTC_6X5_Typeless           = 145,
    /// ASTC 6x5 blocks, linear.
    ASTC_6X5_UNorm              = 146,
    /// ASTC 6x5 blocks, sRGB.
    ASTC_6X5_UNorm_sRGB         = 147,
    /// ASTC 6x6 blocks, typeless.
    ASTC_6X6_Typeless           = 149,
    /// ASTC 6x6 blocks, linear.
    ASTC_6X6_UNorm              = 150,
    /// ASTC 6x6 blocks, sRGB.
    ASTC_6X6_UNorm_sRGB         = 151,
    /// ASTC 8x5 blocks, typeless.
    ASTC_8X5_Typeless           = 153,
    /// ASTC 8x5 blocks, linear.
    ASTC_8X5_UNorm              = 154,
    /// ASTC 8x5 blocks, sRGB.
    ASTC_8X5_UNorm_sRGB         = 155,
    /// ASTC 8x6 blocks, typeless.
    ASTC_8X6_Typeless           = 157,
    /// ASTC 8x6 blocks, linear.
    ASTC_8X6_UNorm              = 158,
    /// ASTC 8x6 blocks, sRGB.
    ASTC_8X6_UNorm_sRGB         = 159,
    /// ASTC 8x8 blocks, typeless.
    ASTC_8X8_Typeless           = 161,
    /// ASTC 8x8 blocks, linear.
    ASTC_8X8_UNorm              = 162,
    /// ASTC 8x8 blocks, sRGB.
    ASTC_8X8_UNorm_sRGB         = 163,
    /// ASTC 10x5 blocks, typeless.
    ASTC_10X5_Typeless          = 165,
    /// ASTC 10x5 blocks, linear.
    ASTC_10X5_UNorm             = 166,
    /// ASTC 10x5 blocks, sRGB.
    ASTC_10X5_UNorm_sRGB        = 167,
    /// ASTC 10x6 blocks, typeless.
    ASTC_10X6_Typeless          = 169,
    /// ASTC 10x6 blocks, linear.
    ASTC_10X6_UNorm             = 170,
    /// ASTC 10x6 blocks, sRGB.
    ASTC_10X6_UNorm_sRGB        = 171,
    /// ASTC 10x8 blocks, typeless.
    ASTC_10X8_Typeless          = 173,
    /// ASTC 10x8 blocks, linear.
    ASTC_10X8_UNorm             = 174,
    /// ASTC 10x8 blocks, sRGB.
    ASTC_10X8_UNorm_sRGB        = 175,
    /// ASTC 10x10 blocks, typeless.
    ASTC_10X10_Typeless         = 177,
    /// ASTC 10x10 blocks, linear.
    ASTC_10X10_UNorm            = 178,
    /// ASTC 10x10 blocks, sRGB.
    ASTC_10X10_UNorm_sRGB       = 179,
    /// ASTC 12x10 blocks, typeless.
    ASTC_12X10_Typeless         = 181,
    /// ASTC 12x10 blocks, linear.
    ASTC_12X10_UNorm            = 182,
    /// ASTC 12x10 blocks, sRGB.
    ASTC_12X10_UNorm_sRGB       = 183,
    /// ASTC 12x12 blocks, typeless.
    ASTC_12X12_Typeless         = 185,
    /// ASTC 12x12 blocks, linear.
    ASTC_12X12_UNorm            = 186,
    /// ASTC 12x12 blocks, sRGB.
    ASTC_12X12_UNorm_sRGB       = 187,
    /// `DXGI_FORMAT_FORCE_UINT`
    Force_UInt                  = 0xffffffff_u32,
}
}

impl DataFormat for DxgiFormat {
    fn get_pitch(&self, width: u32) -> Option<u32> {
        // see https://msdn.microsoft.com/en-us/library/bb943991.aspx
        //
        // `width` is a header field, so every step is checked: a width that
        // overflows the pitch computation cannot describe a real surface, and
        // `None` (-> `Error::UnsupportedFormat`) is the honest answer. A
        // wrapped pitch would go on to size a payload slice.
        match *self {
            // Two pixels share four bytes (4:2:2), or a row holds chroma pairs
            // at 16 bits a sample (P010, P016).
            DxgiFormat::R8G8_B8G8_UNorm
            | DxgiFormat::G8R8_G8B8_UNorm
            | DxgiFormat::YUY2
            | DxgiFormat::P010
            | DxgiFormat::P016 => {
                return width.checked_add(1).map(|w| w >> 1)?.checked_mul(4);
            }
            DxgiFormat::Y210 | DxgiFormat::Y216 => {
                return width.checked_add(1).map(|w| w >> 1)?.checked_mul(8);
            }
            // Planar: one row of the luma plane, padded to the chroma pairs.
            // `surface_rows` counts the rows of the other planes.
            DxgiFormat::NV12 | DxgiFormat::Format_420_Opaque | DxgiFormat::P208 => {
                return width.checked_add(1).map(|w| w >> 1)?.checked_mul(2);
            }
            DxgiFormat::NV11 => {
                return width.checked_add(3).map(|w| w >> 2)?.checked_mul(4);
            }
            DxgiFormat::V208 | DxgiFormat::V408 => return Some(width),
            _ => {}
        };

        if let Some(bpp) = self.get_bits_per_pixel() {
            width
                .checked_mul(bpp as u32)
                .and_then(|n| n.checked_add(7))
                .map(|n| n / 8)
        } else {
            let bs = self.get_block_size()?;
            let (bw, _) = self.get_block_dimensions()?;
            let blocks = 1.max(width.checked_add(bw - 1)? / bw);
            blocks.checked_mul(bs)
        }
    }

    fn get_bits_per_pixel(&self) -> Option<u8> {
        match *self {
            DxgiFormat::Unknown => None,

            DxgiFormat::R32G32B32A32_Typeless
            | DxgiFormat::R32G32B32A32_Float
            | DxgiFormat::R32G32B32A32_UInt
            | DxgiFormat::R32G32B32A32_SInt => Some(128),

            DxgiFormat::R32G32B32_Typeless
            | DxgiFormat::R32G32B32_Float
            | DxgiFormat::R32G32B32_UInt
            | DxgiFormat::R32G32B32_SInt => Some(96),

            DxgiFormat::R16G16B16A16_Typeless
            | DxgiFormat::R16G16B16A16_Float
            | DxgiFormat::R16G16B16A16_UNorm
            | DxgiFormat::R16G16B16A16_UInt
            | DxgiFormat::R16G16B16A16_SNorm
            | DxgiFormat::R16G16B16A16_SInt
            | DxgiFormat::R32G32_Typeless
            | DxgiFormat::R32G32_Float
            | DxgiFormat::R32G32_UInt
            | DxgiFormat::R32G32_SInt
            | DxgiFormat::R32G8X24_Typeless
            | DxgiFormat::D32_Float_S8X24_UInt
            | DxgiFormat::R32_Float_X8X24_Typeless
            | DxgiFormat::X32_Typeless_G8X24_UInt => Some(64),

            DxgiFormat::R10G10B10A2_Typeless
            | DxgiFormat::R10G10B10A2_UNorm
            | DxgiFormat::R10G10B10A2_UInt
            | DxgiFormat::R11G11B10_Float
            | DxgiFormat::R8G8B8A8_Typeless
            | DxgiFormat::R8G8B8A8_UNorm
            | DxgiFormat::R8G8B8A8_UNorm_sRGB
            | DxgiFormat::R8G8B8A8_UInt
            | DxgiFormat::R8G8B8A8_SNorm
            | DxgiFormat::R8G8B8A8_SInt
            | DxgiFormat::R16G16_Typeless
            | DxgiFormat::R16G16_Float
            | DxgiFormat::R16G16_UNorm
            | DxgiFormat::R16G16_UInt
            | DxgiFormat::R16G16_SNorm
            | DxgiFormat::R16G16_SInt
            | DxgiFormat::R32_Typeless
            | DxgiFormat::D32_Float
            | DxgiFormat::R32_Float
            | DxgiFormat::R32_UInt
            | DxgiFormat::R32_SInt
            | DxgiFormat::R24G8_Typeless
            | DxgiFormat::D24_UNorm_S8_UInt
            | DxgiFormat::R24_UNorm_X8_Typeless
            | DxgiFormat::X24_Typeless_G8_UInt => Some(32),

            DxgiFormat::R8G8_Typeless
            | DxgiFormat::R8G8_UNorm
            | DxgiFormat::R8G8_UInt
            | DxgiFormat::R8G8_SNorm
            | DxgiFormat::R8G8_SInt
            | DxgiFormat::R16_Typeless
            | DxgiFormat::R16_Float
            | DxgiFormat::D16_UNorm
            | DxgiFormat::R16_UNorm
            | DxgiFormat::R16_UInt
            | DxgiFormat::R16_SNorm
            | DxgiFormat::R16_SInt => Some(16),

            DxgiFormat::R8_Typeless
            | DxgiFormat::R8_UNorm
            | DxgiFormat::R8_UInt
            | DxgiFormat::R8_SNorm
            | DxgiFormat::R8_SInt
            | DxgiFormat::A8_UNorm => Some(8),

            DxgiFormat::R1_UNorm => Some(1),

            DxgiFormat::R9G9B9E5_SharedExp => Some(32),

            DxgiFormat::R8G8_B8G8_UNorm | DxgiFormat::G8R8_G8B8_UNorm => Some(16),

            DxgiFormat::B5G6R5_UNorm | DxgiFormat::B5G5R5A1_UNorm => Some(16),

            DxgiFormat::B8G8R8A8_UNorm
            | DxgiFormat::B8G8R8X8_UNorm
            | DxgiFormat::R10G10B10_XR_Bias_A2_UNorm
            | DxgiFormat::B8G8R8A8_Typeless
            | DxgiFormat::B8G8R8A8_UNorm_sRGB
            | DxgiFormat::B8G8R8X8_Typeless
            | DxgiFormat::B8G8R8X8_UNorm_sRGB => Some(32),

            DxgiFormat::AYUV => Some(32),
            DxgiFormat::Y410 => Some(32),
            DxgiFormat::Y416 => Some(64),
            DxgiFormat::NV12 => Some(12),
            DxgiFormat::P010 => Some(24),
            DxgiFormat::P016 => Some(24),
            DxgiFormat::Format_420_Opaque => Some(12),
            DxgiFormat::YUY2 => Some(16),
            DxgiFormat::Y210 => Some(32),
            DxgiFormat::Y216 => Some(32),
            DxgiFormat::NV11 => Some(12),
            DxgiFormat::AI44 => Some(8),
            DxgiFormat::IA44 => Some(8),
            DxgiFormat::P8 => Some(8),
            DxgiFormat::A8P8 => Some(16),
            DxgiFormat::B4G4R4A4_UNorm => Some(16),
            DxgiFormat::P208 => Some(16),
            DxgiFormat::V208 => Some(16),
            DxgiFormat::V408 => Some(24),

            _ => None,
        }
    }

    fn get_block_size(&self) -> Option<u32> {
        match *self {
            DxgiFormat::BC1_Typeless | DxgiFormat::BC1_UNorm | DxgiFormat::BC1_UNorm_sRGB => {
                Some(8)
            }

            DxgiFormat::BC2_Typeless
            | DxgiFormat::BC2_UNorm
            | DxgiFormat::BC2_UNorm_sRGB
            | DxgiFormat::BC3_Typeless
            | DxgiFormat::BC3_UNorm
            | DxgiFormat::BC3_UNorm_sRGB => Some(16),

            DxgiFormat::BC4_Typeless | DxgiFormat::BC4_UNorm | DxgiFormat::BC4_SNorm => Some(8),

            DxgiFormat::BC5_Typeless
            | DxgiFormat::BC5_UNorm
            | DxgiFormat::BC5_SNorm
            | DxgiFormat::BC6H_Typeless
            | DxgiFormat::BC6H_UF16
            | DxgiFormat::BC6H_SF16
            | DxgiFormat::BC7_Typeless
            | DxgiFormat::BC7_UNorm
            | DxgiFormat::BC7_UNorm_sRGB => Some(16),

            f if f.astc_info().is_some() => Some(16),

            _ => None,
        }
    }

    fn get_block_dimensions(&self) -> Option<(u32, u32)> {
        if let Some((w, h, _)) = self.astc_info() {
            return Some((w, h));
        }
        self.get_block_size().map(|_| (4, 4))
    }

    fn get_fourcc(&self) -> Option<FourCC> {
        // note: we never use this. For Dxgi formats, we set FourCC to DX10 and
        // set the format in the header10 field. But these were the FourCCs that
        // were used prior to the header10 extension to DDS.
        match *self {
            DxgiFormat::BC1_UNorm => Some(FourCC(FourCC::BC1_UNORM)),
            DxgiFormat::BC2_UNorm => Some(FourCC(FourCC::BC2_UNORM)),
            DxgiFormat::BC3_UNorm => Some(FourCC(FourCC::BC3_UNORM)),
            DxgiFormat::BC4_UNorm => Some(FourCC(FourCC::BC4_UNORM)),
            DxgiFormat::BC4_SNorm => Some(FourCC(FourCC::BC4_SNORM)),
            DxgiFormat::BC5_UNorm => Some(FourCC(FourCC::BC5_UNORM)),
            DxgiFormat::BC5_SNorm => Some(FourCC(FourCC::BC5_SNORM)),
            DxgiFormat::R8G8_B8G8_UNorm => Some(FourCC(FourCC::R8G8_B8G8_UNORM)),
            DxgiFormat::G8R8_G8B8_UNorm => Some(FourCC(FourCC::G8R8_G8B8_UNORM)),
            DxgiFormat::R16G16B16A16_UNorm => Some(FourCC(FourCC::R16G16B16A16_UNORM)),
            DxgiFormat::R16G16B16A16_SNorm => Some(FourCC(FourCC::R16G16B16A16_SNORM)),
            DxgiFormat::R16_Float => Some(FourCC(FourCC::R16_FLOAT)),
            DxgiFormat::R16G16_Float => Some(FourCC(FourCC::R16G16_FLOAT)),
            DxgiFormat::R16G16B16A16_Float => Some(FourCC(FourCC::R16G16B16A16_FLOAT)),
            DxgiFormat::R32_Float => Some(FourCC(FourCC::R32_FLOAT)),
            DxgiFormat::R32G32_Float => Some(FourCC(FourCC::R32G32_FLOAT)),
            DxgiFormat::R32G32B32A32_Float => Some(FourCC(FourCC::R32G32B32A32_FLOAT)),
            _ => None,
        }
    }

    // sRGB, float, and compressed, and larger than u32, will all yield None.
    fn requires_extension(&self) -> bool {
        if self.astc_info().is_some() {
            return true;
        }
        matches!(
            *self,
            // Too big, and many are also not maskable types
            DxgiFormat::R32G32B32A32_Typeless |
            DxgiFormat::R32G32B32A32_Float |
            DxgiFormat::R32G32B32A32_UInt |
            DxgiFormat::R32G32B32A32_SInt |
            DxgiFormat::R32G32B32_Typeless |
            DxgiFormat::R32G32B32_Float |
            DxgiFormat::R32G32B32_UInt |
            DxgiFormat::R32G32B32_SInt |
            DxgiFormat::R16G16B16A16_Typeless |
            DxgiFormat::R16G16B16A16_Float |
            DxgiFormat::R16G16B16A16_UNorm |
            DxgiFormat::R16G16B16A16_UInt |
            DxgiFormat::R16G16B16A16_SNorm |
            DxgiFormat::R16G16B16A16_SInt |
            DxgiFormat::R32G32_Typeless |
            DxgiFormat::R32G32_Float |
            DxgiFormat::R32G32_UInt |
            DxgiFormat::R32G32_SInt |
            DxgiFormat::R32G8X24_Typeless |
            DxgiFormat::D32_Float_S8X24_UInt |
            DxgiFormat::R32_Float_X8X24_Typeless |
            DxgiFormat::X32_Typeless_G8X24_UInt |
            // Not maskable types
            DxgiFormat::R10G10B10A2_Typeless |
            DxgiFormat::R11G11B10_Float |
            DxgiFormat::R8G8B8A8_Typeless |
            DxgiFormat::R8G8B8A8_UNorm_sRGB |
            DxgiFormat::R16G16_Typeless |
            DxgiFormat::R16G16_Float |
            DxgiFormat::R32_Typeless |
            DxgiFormat::D32_Float |
            DxgiFormat::R32_Float |
            DxgiFormat::R24G8_Typeless |
            DxgiFormat::R24_UNorm_X8_Typeless |
            DxgiFormat::R8G8_Typeless |
            DxgiFormat::R16_Typeless |
            DxgiFormat::R16_Float |
            // Not maskable types
            DxgiFormat::R8_Typeless |
            // Not maskable types
            DxgiFormat::R9G9B9E5_SharedExp |
            // Not maskable types
            DxgiFormat::R10G10B10_XR_Bias_A2_UNorm |
            DxgiFormat::B8G8R8A8_Typeless |
            DxgiFormat::B8G8R8A8_UNorm_sRGB |
            DxgiFormat::B8G8R8X8_Typeless |
            DxgiFormat::B8G8R8X8_UNorm_sRGB |
            // Channels are not actual rgb
            DxgiFormat::AYUV |
            DxgiFormat::Y410 |
            DxgiFormat::Y416 |
            DxgiFormat::NV12 |
            DxgiFormat::P010 |
            DxgiFormat::P016 |
            DxgiFormat::Format_420_Opaque |
            DxgiFormat::YUY2 |
            DxgiFormat::Y210 |
            DxgiFormat::Y216 |
            DxgiFormat::NV11 |
            DxgiFormat::AI44 |
            DxgiFormat::IA44 |
            DxgiFormat::P8 |
            DxgiFormat::A8P8 |
            DxgiFormat::P208 |
            DxgiFormat::V208 |
            DxgiFormat::V408
        )
    }
}

impl DxgiFormat {
    /// Rows of `get_pitch` bytes in one surface `height` pixels tall, counting
    /// every plane of a planar format (DirectXTex `ComputePitch`). DirectXTex
    /// rejects odd heights for NV12, 420_OPAQUE, P010, P016 and V208; here the
    /// chroma rows round up.
    pub(crate) fn surface_rows(&self, height: u32) -> Option<u32> {
        use DxgiFormat::*;
        let half_up = height / 2 + height % 2;
        match self {
            NV12 | P010 | P016 | Format_420_Opaque => height.checked_add(half_up),
            NV11 | P208 => height.checked_mul(2),
            V208 => height.checked_add(half_up.checked_mul(2)?),
            V408 => height.checked_add((height / 2).checked_mul(4)?),
            _ => {
                let ph = self.get_pitch_height();
                if ph == 0 {
                    return None;
                }
                Some(height.checked_add(ph - 1)? / ph)
            }
        }
    }

    /// The format of a file without a DX10 header, if its pixel format names one.
    pub fn try_from_pixel_format(pixel_format: &PixelFormat) -> Option<DxgiFormat> {
        if let Some(ref fourcc) = pixel_format.fourcc {
            match fourcc.0 {
                FourCC::DXT1 => Some(DxgiFormat::BC1_UNorm_sRGB),
                FourCC::DXT3 => Some(DxgiFormat::BC2_UNorm_sRGB),
                FourCC::DXT5 => Some(DxgiFormat::BC3_UNorm_sRGB),
                FourCC::ATI1 => Some(DxgiFormat::BC4_UNorm),
                FourCC::ATI2 => Some(DxgiFormat::BC5_UNorm),
                _ => None,
            }
        } else {
            None
        }
    }
}

impl DxgiFormat {
    /// ASTC block footprint and sRGB flag, for the ASTC values (133..=187).
    /// `TYPELESS` reports `srgb = false`.
    pub fn astc_info(&self) -> Option<(u32, u32, bool)> {
        const FP: [(u32, u32); 14] = [
            (4, 4),
            (5, 4),
            (5, 5),
            (6, 5),
            (6, 6),
            (8, 5),
            (8, 6),
            (8, 8),
            (10, 5),
            (10, 6),
            (10, 8),
            (10, 10),
            (12, 10),
            (12, 12),
        ];
        let v = *self as u32;
        if !(133..=187).contains(&v) {
            return None;
        }
        let (i, k) = ((v - 133) / 4, (v - 133) % 4);
        if k == 3 {
            return None;
        }
        let (w, h) = FP[i as usize];
        Some((w, h, k == 2))
    }

    /// The ASTC DXGI value for a footprint (`UNORM` or `UNORM_SRGB`), if the
    /// footprint is 2D.
    pub fn from_astc(width: u32, height: u32, srgb: bool) -> Option<DxgiFormat> {
        (133..=187u32)
            .step_by(4)
            .filter_map(DxgiFormat::from_u32)
            .find(|f| matches!(f.astc_info(), Some((w, h, _)) if w == width && h == height))
            .and_then(|t| DxgiFormat::from_u32(t as u32 + if srgb { 2 } else { 1 }))
    }
}
