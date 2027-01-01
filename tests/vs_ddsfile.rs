//! The container API against `ddsfile`, which this crate grew from.
//!
//! Every DXGI number and every shape is written by one library and read by both.
//! Where the two differ on purpose, the reason is in [`expected_difference`].

use rusty_dds::{
    AlphaMode, D3D10ResourceDimension, D3DFormat, Dds, DxgiFormat, NewD3dParams, NewDxgiParams,
};

#[derive(Debug, PartialEq)]
struct Facts {
    bits_per_pixel: Option<u32>,
    pitch: Option<u32>,
    pitch_height: u32,
    main_size: Option<u64>,
    stride: Option<u64>,
    layers: u32,
    mips: u32,
    min_mip: u32,
    /// Start and length of every layer's data.
    data: Vec<Option<(usize, usize)>>,
}

fn place(all: &[u8], part: &[u8]) -> (usize, usize) {
    (part.as_ptr() as usize - all.as_ptr() as usize, part.len())
}

macro_rules! facts {
    ($dds:expr) => {{
        let d = $dds;
        Facts {
            bits_per_pixel: d.get_bits_per_pixel(),
            pitch: d.get_pitch(),
            pitch_height: d.get_pitch_height(),
            main_size: d.get_main_texture_size().map(Into::into),
            stride: d.get_array_stride().ok().map(Into::into),
            layers: d.get_num_array_layers(),
            mips: d.get_num_mipmap_levels(),
            min_mip: d.get_min_mipmap_size_in_bytes(),
            data: (0..d.get_num_array_layers())
                .map(|l| d.get_data(l).ok().map(|p| place(&d.data, p)))
                .collect(),
        }
    }};
}

/// The video formats. `ddsfile` 0.6 has no stride for planar ones and counts
/// only their first plane, and it cuts a packed 4:2:2 row of odd width in the
/// middle of a pixel pair. Ours follow DirectXTex: see
/// `tests/npot_mips_uncompressed.rs`.
fn expected_difference(f: DxgiFormat) -> bool {
    use DxgiFormat::*;
    matches!(
        f,
        NV12 | NV11 | P010 | P016 | P208 | V208 | V408 | Format_420_Opaque | YUY2 | Y210 | Y216
    )
}

#[test]
fn container_facts_agree_with_ddsfile() {
    let mut compared = 0;
    let mut different = Vec::new();
    for n in 0..200 {
        let Some(format) = DxgiFormat::from_u32(n) else {
            continue;
        };
        for (w, h, d, mips, layers, cube) in [
            (64, 32, None, 1, 1, false),
            (64, 64, None, 7, 1, false),
            (37, 21, None, 4, 3, false),
            (64, 64, None, 3, 6, true),
            (32, 32, None, 1, 12, true),
            (32, 16, Some(8), 4, 1, false),
        ] {
            let Ok(ours) = Dds::new_dxgi(NewDxgiParams {
                height: h,
                width: w,
                depth: d,
                format,
                mipmap_levels: Some(mips),
                array_layers: Some(layers),
                caps2: None,
                is_cubemap: cube,
                resource_dimension: D3D10ResourceDimension::Texture2D,
                alpha_mode: AlphaMode::Straight,
            }) else {
                continue;
            };
            let mut file = Vec::new();
            ours.write(&mut file).unwrap();
            let ours = Dds::read(&file[..]).unwrap();
            let Ok(theirs) = ddsfile::Dds::read(&file[..]) else {
                continue;
            };
            let (a, b) = (facts!(&ours), facts!(&theirs));
            compared += 1;
            if a != b && !expected_difference(format) {
                different.push(format!("{format:?} {w}x{h}x{d:?} mips {mips} layers {layers} cube {cube}\n  ours   {a:?}\n  theirs {b:?}"));
            }
        }
    }
    println!("{compared} compared, {} different", different.len());
    assert!(compared > 800, "{compared}");
    assert!(
        different.is_empty(),
        "{} differ:\n{}",
        different.len(),
        different.join("\n")
    );
}

/// The same for files without a DX10 header.
#[test]
fn d3d_facts_agree_with_ddsfile() {
    use D3DFormat::*;
    let mut compared = 0;
    let mut different = Vec::new();
    for format in [
        A8B8G8R8,
        G16R16,
        A2B10G10R10,
        A1R5G5B5,
        R5G6B5,
        A8,
        A8R8G8B8,
        X8R8G8B8,
        X8B8G8R8,
        A2R10G10B10,
        R8G8B8,
        X1R5G5B5,
        A4R4G4B4,
        X4R4G4B4,
        A8R3G3B2,
        A8L8,
        L16,
        L8,
        A4L4,
        DXT1,
        DXT3,
        DXT5,
        R8G8_B8G8,
        G8R8_G8B8,
        A16B16G16R16,
        Q16W16V16U16,
        R16F,
        G16R16F,
        A16B16G16R16F,
        R32F,
        G32R32F,
        A32B32G32R32F,
        DXT2,
        DXT4,
        UYVY,
        YUY2,
        CXV8U8,
    ] {
        for (w, h, mips) in [(64, 32, 1), (64, 64, 7), (38, 21, 4)] {
            let ours = Dds::new_d3d(NewD3dParams {
                height: h,
                width: w,
                depth: None,
                format,
                mipmap_levels: Some(mips),
                caps2: None,
            })
            .unwrap();
            let mut file = Vec::new();
            ours.write(&mut file).unwrap();
            let ours = Dds::read(&file[..]).unwrap();
            let theirs = ddsfile::Dds::read(&file[..]).unwrap();
            let (a, b) = (facts!(&ours), facts!(&theirs));
            let known = ours.get_dxgi_format().is_some() || ours.get_d3d_format().is_some();
            assert!(known && a.stride.is_some(), "{format:?} is not recognised");
            // `ddsfile` 0.6 does not recognise a format with a missing channel,
            // and cuts 4:2:2 pixel pairs here as well.
            if theirs.get_format().is_some() && !matches!(format, UYVY | YUY2) {
                compared += 1;
            } else {
                continue;
            }
            let names = (
                format!("{:?}", ours.get_d3d_format()),
                format!("{:?}", theirs.get_d3d_format()),
            );
            if a != b || names.0 != names.1 {
                different.push(format!(
                    "{format:?} {w}x{h} mips {mips} {names:?}\n  ours   {a:?}\n  theirs {b:?}"
                ));
            }
        }
    }
    println!("{compared} compared");
    assert!(compared > 60, "{compared}");
    assert!(different.is_empty(), "{}", different.join("\n"));
}
