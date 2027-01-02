//! KTX2 files with BC textures: against Khronos' own files, round trips of every
//! format and shape, and damaged files.

#[path = "common/ktx2_driver.rs"]
mod driver;

use rusty_dds::{
    AlphaMode, Caps2, D3D10ResourceDimension, D3DFormat, Dds, DxgiFormat, Error, Ktx2Compression,
    Ktx2Options, NewD3dParams, NewDxgiParams, SubresourceId,
};

fn fixture(name: &str) -> Vec<u8> {
    let p = format!(
        "{}/tests/fixtures/ktx2/{name}.ktx2",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn le64(b: &[u8], o: usize) -> usize {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) as usize
}

fn dfd(b: &[u8]) -> &[u8] {
    &b[le32(b, 48) as usize..][..le32(b, 52) as usize]
}

const KHRONOS: [(&str, DxgiFormat, AlphaMode); 16] = {
    use DxgiFormat::*;
    const S: AlphaMode = AlphaMode::Straight;
    [
        ("BC1_RGB_UNORM", BC1_UNorm, AlphaMode::Opaque),
        ("BC1_RGB_SRGB", BC1_UNorm_sRGB, AlphaMode::Opaque),
        ("BC1_RGBA_UNORM", BC1_UNorm, S),
        ("BC1_RGBA_SRGB", BC1_UNorm_sRGB, S),
        ("BC2_UNORM", BC2_UNorm, S),
        ("BC2_SRGB", BC2_UNorm_sRGB, S),
        ("BC3_UNORM", BC3_UNorm, S),
        ("BC3_SRGB", BC3_UNorm_sRGB, S),
        ("BC4_UNORM", BC4_UNorm, S),
        ("BC4_SNORM", BC4_SNorm, S),
        ("BC5_UNORM", BC5_UNorm, S),
        ("BC5_SNORM", BC5_SNorm, S),
        ("BC6H_UFLOAT", BC6H_UF16, S),
        ("BC6H_SFLOAT", BC6H_SF16, S),
        ("BC7_UNORM", BC7_UNorm, S),
        ("BC7_SRGB", BC7_UNorm_sRGB, S),
    ]
};

/// Reading Khronos' files gives the right texture, and writing it again gives
/// the same header fields, level sizes, descriptor and blocks.
#[test]
fn matches_khronos_files() {
    for (name, format, alpha) in KHRONOS {
        let theirs = fixture(name);
        let dds = Dds::from_ktx2(&theirs).unwrap();
        let h10 = dds.header10.as_ref().unwrap();
        assert_eq!((h10.dxgi_format, h10.alpha_mode), (format, alpha), "{name}");
        assert_eq!((dds.get_width(), dds.get_height()), (12, 8), "{name}");
        assert_eq!(dds.get_num_mipmap_levels(), 4, "{name}");
        assert!(dds.data.iter().all(|&b| b == b'a'), "{name}");

        let mut ours = Vec::new();
        dds.write_ktx2(&mut ours, &Ktx2Options::new()).unwrap();
        // Everything but the two offsets and lengths of the key/value data.
        assert_eq!(ours[..56], theirs[..56], "{name}: header");
        assert_eq!(dfd(&ours), dfd(&theirs), "{name}: descriptor");
        for l in 0..4 {
            let at = 80 + 24 * l;
            assert_eq!(ours[at + 8..at + 24], theirs[at + 8..at + 24], "{name}");
            let size = le64(&ours, at + 8);
            assert_eq!(
                ours[le64(&ours, at)..][..size],
                theirs[le64(&theirs, at)..][..size],
                "{name}: level {l}"
            );
        }
    }
}

/// Layers, faces and levels land where they belong: image n of the file is
/// filled with n.
#[test]
fn khronos_layers_and_faces() {
    let check = |dds: &Dds, layers: u32, faces: u32, levels: u32| {
        assert_eq!(dds.subresource_layer_count(), layers);
        assert_eq!(dds.subresource_face_count(), faces);
        assert_eq!(dds.get_num_mipmap_levels(), levels);
        let mut n = 0;
        for mip in 0..levels {
            for layer in 0..layers {
                for face in 0..faces {
                    n += 1;
                    let s = dds.surface(SubresourceId::new(mip, layer, face)).unwrap();
                    assert!(s.data.iter().all(|&b| b == n), "{mip} {layer} {face}");
                }
            }
        }
    };
    for (name, layers, faces, levels) in [
        ("cube", 1, 6, 1),
        ("array", 3, 1, 2),
        ("cube_array", 2, 6, 2),
        #[cfg(feature = "ktx2-zstd")]
        ("cube_array.zst", 2, 6, 2),
        #[cfg(feature = "ktx2-zlib")]
        ("cube_array.zlib", 2, 6, 2),
    ] {
        let theirs = fixture(name);
        let dds = Dds::from_ktx2(&theirs).unwrap();
        check(&dds, layers, faces, levels);
        let mut ours = Vec::new();
        dds.write_ktx2(&mut ours, &Ktx2Options::new()).unwrap();
        assert_eq!(ours[..44], theirs[..44], "{name}: header");
        assert_eq!(dfd(&ours), dfd(&theirs), "{name}: descriptor");
        check(&Dds::from_ktx2(&ours).unwrap(), layers, faces, levels);
    }
}

fn texture(format: DxgiFormat, w: u32, h: u32, d: u32, mips: u32, layers: u32, cube: bool) -> Dds {
    let mut dds = Dds::new_dxgi(NewDxgiParams {
        height: h,
        width: w,
        depth: (d > 1).then_some(d),
        format,
        mipmap_levels: Some(mips),
        array_layers: Some(layers),
        caps2: cube.then_some(Caps2::CUBEMAP | Caps2::CUBEMAP_ALLFACES),
        is_cubemap: cube,
        resource_dimension: if d > 1 {
            D3D10ResourceDimension::Texture3D
        } else {
            D3D10ResourceDimension::Texture2D
        },
        alpha_mode: AlphaMode::Straight,
    })
    .unwrap();
    let mut x = 0x9E37_79B9u32;
    for (i, b) in dds.data.iter_mut().enumerate() {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        // Runs, so that there is something to compress.
        *b = if i % 64 < 40 { (i / 64) as u8 } else { x as u8 };
    }
    dds
}

fn compressions() -> Vec<Ktx2Compression> {
    vec![
        Ktx2Compression::None,
        #[cfg(feature = "ktx2-zstd")]
        Ktx2Compression::Zstd(1),
        #[cfg(feature = "ktx2-zstd")]
        Ktx2Compression::Zstd(19),
    ]
}

#[test]
fn every_format_and_shape_round_trips() {
    // Width, height, depth, mips, layers, cube.
    let shapes = [
        (1, 1, 1, 1, 1, false),
        (64, 64, 1, 7, 1, false),
        (37, 21, 1, 6, 1, false),
        (1, 300, 1, 9, 1, false),
        (20, 12, 1, 3, 5, false),
        (16, 16, 1, 5, 6, true),
        (13, 13, 1, 4, 18, true),
        (16, 12, 7, 5, 1, false),
    ];
    for (_, format, _) in KHRONOS {
        for (w, h, d, mips, layers, cube) in shapes {
            let dds = texture(format, w, h, d, mips, layers, cube);
            for c in compressions() {
                let mut file = Vec::new();
                dds.write_ktx2(&mut file, &Ktx2Options::new().with_compression(c))
                    .unwrap();
                let back = Dds::from_ktx2(&file).unwrap();
                driver::same(&back, &dds);
                // No spare memory kept with the texture.
                assert!(back.data.capacity() <= back.data.len() + 64);
                driver::exercise(&file);
                // Levels do not overlap, go up to the last byte, and are aligned.
                let plain = c == Ktx2Compression::None;
                let align = if plain {
                    format.get_block_size().unwrap() as usize
                } else {
                    1
                };
                let mut end = 0;
                for l in (0..mips as usize).rev() {
                    let (off, len) = (le64(&file, 80 + 24 * l), le64(&file, 88 + 24 * l));
                    assert!(off >= end && off % align == 0);
                    end = off + len;
                }
                assert_eq!(end, file.len());
            }
        }
    }
}

use rusty_dds::DataFormat;

#[test]
fn colour_space_and_alpha_mode() {
    let vk = |dds: &Dds, o: &Ktx2Options| {
        let mut f = Vec::new();
        dds.write_ktx2(&mut f, o).map(|_| (le32(&f, 12), f))
    };
    let (keep, srgb, linear) = (
        Ktx2Options::new(),
        Ktx2Options::new().with_srgb(true),
        Ktx2Options::new().with_srgb(false),
    );
    let bc7 = texture(DxgiFormat::BC7_UNorm, 8, 8, 1, 1, 1, false);
    assert_eq!(vk(&bc7, &keep).unwrap().0, 145);
    assert_eq!(vk(&bc7, &srgb).unwrap().0, 146);
    let bc7s = texture(DxgiFormat::BC7_UNorm_sRGB, 8, 8, 1, 1, 1, false);
    assert_eq!(vk(&bc7s, &keep).unwrap().0, 146);
    assert_eq!(vk(&bc7s, &linear).unwrap().0, 145);
    for f in [
        DxgiFormat::BC4_UNorm,
        DxgiFormat::BC5_SNorm,
        DxgiFormat::BC6H_UF16,
    ] {
        let t = texture(f, 8, 8, 1, 1, 1, false);
        assert!(matches!(vk(&t, &srgb), Err(Error::InvalidField(_))));
        assert!(vk(&t, &linear).is_ok());
    }

    let mut pre = texture(DxgiFormat::BC3_UNorm_sRGB, 8, 8, 1, 1, 1, false);
    pre.header10.as_mut().unwrap().alpha_mode = AlphaMode::PreMultiplied;
    let (_, file) = vk(&pre, &keep).unwrap();
    assert_eq!(dfd(&file)[15], 1);
    driver::same(&Dds::from_ktx2(&file).unwrap(), &pre);

    // BC1 without alpha stays that, whatever the flag says.
    let mut file = fixture("BC1_RGB_UNORM");
    let flags = le32(&file, 48) as usize + 15;
    file[flags] = 1;
    let rgb = Dds::from_ktx2(&file).unwrap();
    assert_eq!(rgb.header10.as_ref().unwrap().alpha_mode, AlphaMode::Opaque);
    assert_eq!(vk(&rgb, &keep).unwrap().0, 131);

    // No DX10 header: DXT5 counts as sRGB, and the option decides otherwise.
    let old = Dds::new_d3d(NewD3dParams {
        height: 8,
        width: 8,
        depth: None,
        format: D3DFormat::DXT5,
        mipmap_levels: None,
        caps2: None,
    })
    .unwrap();
    assert_eq!(vk(&old, &keep).unwrap().0, 138);
    assert_eq!(vk(&old, &linear).unwrap().0, 137);
    // DXT2 and DXT4 are premultiplied.
    for (format, number) in [(D3DFormat::DXT2, 136), (D3DFormat::DXT4, 138)] {
        let old = Dds::new_d3d(NewD3dParams {
            height: 8,
            width: 8,
            depth: None,
            format,
            mipmap_levels: None,
            caps2: None,
        })
        .unwrap();
        let (got, file) = vk(&old, &keep).unwrap();
        assert_eq!((got, dfd(&file)[15]), (number, 1));
    }
}

#[test]
fn refuses_what_it_cannot_hold() {
    let mut out = Vec::new();
    let o = Ktx2Options::new();
    let rgba = texture(DxgiFormat::R8G8B8A8_UNorm, 8, 8, 1, 1, 1, false);
    assert!(matches!(
        rgba.write_ktx2(&mut out, &o),
        Err(Error::UnsupportedFormat)
    ));
    // More levels than the size has.
    let deep = texture(DxgiFormat::BC7_UNorm, 8, 8, 1, 6, 1, false);
    assert!(deep.write_ktx2(&mut out, &o).is_err());
    let mut short = texture(DxgiFormat::BC7_UNorm, 64, 64, 1, 7, 1, false);
    short.data.pop();
    assert!(short.write_ktx2(&mut out, &o).is_err());
    assert!(out.is_empty(), "an error writes nothing");
    #[cfg(feature = "ktx2-zstd")]
    for level in [i32::MIN, 0, 23] {
        let o = o.with_compression(Ktx2Compression::Zstd(level));
        let t = texture(DxgiFormat::BC7_UNorm, 8, 8, 1, 1, 1, false);
        assert!(t.write_ktx2(&mut out, &o).is_err());
    }
}

/// Cut short anywhere, or with any one bit changed, a file gives an error or a
/// valid texture.
#[test]
fn damaged_files() {
    for name in [
        "BC3_SRGB",
        "cube_array",
        "cube_array.zst",
        "cube_array.zlib",
    ] {
        let good = fixture(name);
        for n in 0..good.len() {
            assert!(Dds::from_ktx2(&good[..n]).is_err(), "{name} cut at {n}");
        }
        for bit in 0..good.len() * 8 {
            let mut bad = good.clone();
            bad[bit / 8] ^= 1 << (bit % 8);
            driver::exercise(&bad);
        }
    }
    let good = fixture("BC7_UNORM");
    let patch = |at: usize, v: u32| {
        let mut b = good.clone();
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        Dds::from_ktx2(&b)
    };
    for v in [0, 2, 7, u32::MAX] {
        assert!(patch(36, v).is_err(), "{v} faces");
    }
    assert!(patch(12, 157).is_err(), "ASTC");
    assert!(patch(44, 1).is_err(), "BasisLZ");
    assert!(patch(20, u32::MAX).is_err(), "width");
    assert!(patch(32, u32::MAX).is_err(), "layers");
    assert!(patch(40, 5).is_err(), "levels");
}

#[test]
fn size_limit() {
    let dds = texture(DxgiFormat::BC7_UNorm, 64, 64, 1, 7, 1, false);
    for c in compressions() {
        let mut file = Vec::new();
        dds.write_ktx2(&mut file, &Ktx2Options::new().with_compression(c))
            .unwrap();
        let n = dds.data.len();
        assert!(Dds::from_ktx2_limited(&file, n).is_ok());
        assert!(matches!(
            Dds::from_ktx2_limited(&file, n - 1),
            Err(Error::SizeLimitExceeded { limit, at_least }) if limit == n - 1 && at_least == n
        ));
    }
}

/// A compressed level that holds more or less than its size says.
#[cfg(feature = "ktx2-zstd")]
#[test]
fn compressed_length_is_checked() {
    let dds = texture(DxgiFormat::BC7_UNorm, 64, 64, 1, 1, 1, false);
    let o = Ktx2Options::new().with_compression(Ktx2Compression::Zstd(3));
    let mut file = Vec::new();
    dds.write_ktx2(&mut file, &o).unwrap();
    for w in [60u32, 68, 1 << 15] {
        let mut b = file.clone();
        b[20..24].copy_from_slice(&w.to_le_bytes());
        assert!(Dds::from_ktx2(&b).is_err(), "width {w}");
    }
}

/// Writes one file of every format, shape and compression for an external
/// validator: `KTX2_OUT=dir cargo test --test ktx2_bc -- --ignored`, then
/// `ktx validate` on each.
#[test]
#[ignore = "writes files for an external validator"]
fn write_files_for_validator() {
    let dir = std::env::var("KTX2_OUT").expect("KTX2_OUT");
    for (name, format, alpha) in KHRONOS {
        for (shape, w, h, mips, layers, cube) in [
            ("flat", 37, 21, 6, 1, false),
            ("array", 20, 12, 3, 5, false),
            ("cube", 16, 16, 5, 12, true),
        ] {
            let mut dds = texture(format, w, h, 1, mips, layers, cube);
            dds.header10.as_mut().unwrap().alpha_mode = alpha;
            for (i, c) in compressions().into_iter().enumerate() {
                let mut file = Vec::new();
                dds.write_ktx2(&mut file, &Ktx2Options::new().with_compression(c))
                    .unwrap();
                std::fs::write(format!("{dir}/{name}-{shape}-{i}.ktx2"), &file).unwrap();
            }
        }
    }
}
