//! What 1.x promises about the types themselves (see `docs/stability.md`).

use rusty_dds::*;

/// A texture is handed between threads; losing `Send` or `Sync` would break
/// callers without any signature changing.
#[test]
fn public_types_are_send_and_sync() {
    fn ok<T: Send + Sync>() {}
    ok::<Dds>();
    ok::<DdsView<'static>>();
    ok::<Error>();
    ok::<Header>();
    ok::<Header10>();
    ok::<PixelFormat>();
    ok::<ImageRgba8>();
    ok::<ImageRgbaF32>();
    ok::<SurfaceView<'static>>();
    ok::<SurfaceViewMut<'static>>();
    ok::<UploadPlan>();
}

/// `from_u32` is the inverse of `as u32`, for every number a file can hold
/// below 65 536 and for the ends of the range.
#[test]
fn format_numbers_round_trip() {
    let mut formats = 0;
    let mut alphas = 0;
    let mut dimensions = 0;
    for v in (0..=0xFFFF).chain([0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFE, 0xFFFF_FFFF]) {
        if let Some(f) = DxgiFormat::from_u32(v) {
            assert_eq!(f as u32, v);
            formats += 1;
        }
        if let Some(a) = AlphaMode::from_u32(v) {
            assert_eq!(a as u32, v);
            alphas += 1;
        }
        if let Some(d) = D3D10ResourceDimension::from_u32(v) {
            assert_eq!(d as u32, v);
            dimensions += 1;
        }
    }
    // 0..=115, 130..=132, three per ASTC footprint (14), FORCE_UINT.
    assert_eq!(formats, 116 + 3 + 42 + 1);
    assert_eq!(alphas, 5);
    assert_eq!(dimensions, 5);
}

/// The structs callers build field by field keep exactly these fields.
#[test]
fn literal_structs_stay_literal() {
    let p = NewDxgiParams {
        height: 4,
        width: 4,
        depth: None,
        format: DxgiFormat::BC1_UNorm,
        mipmap_levels: None,
        array_layers: None,
        caps2: None,
        is_cubemap: false,
        resource_dimension: D3D10ResourceDimension::Texture2D,
        alpha_mode: AlphaMode::Straight,
    };
    let Dds {
        header,
        header10,
        data,
    } = Dds::new_dxgi(p).unwrap();
    assert_eq!((header.width, data.len()), (4, 8));
    let Header10 {
        dxgi_format: _,
        resource_dimension: _,
        misc_flag: _,
        array_size: _,
        alpha_mode: _,
    } = header10.unwrap();
    let p = NewD3dParams {
        height: 4,
        width: 4,
        depth: None,
        format: D3DFormat::DXT1,
        mipmap_levels: None,
        caps2: None,
    };
    assert_eq!(Dds::new_d3d(p).unwrap().data.len(), 8);
    let SubresourceId {
        mip: 0,
        layer: 0,
        face: 0,
    } = SubresourceId::new(0, 0, 0)
    else {
        panic!()
    };
}

/// Sizes past 4 GiB are reported, not wrapped or refused.
#[test]
fn sizes_do_not_stop_at_four_gibibytes() {
    let mut dds = Dds::new_dxgi(NewDxgiParams {
        height: 4,
        width: 4,
        depth: None,
        format: DxgiFormat::R32G32B32A32_Float,
        mipmap_levels: None,
        array_layers: None,
        caps2: None,
        is_cubemap: false,
        resource_dimension: D3D10ResourceDimension::Texture2D,
        alpha_mode: AlphaMode::Straight,
    })
    .unwrap();
    dds.header.width = 32_768;
    dds.header.height = 16_384;
    assert_eq!(dds.get_main_texture_size(), Some(8 << 30));
    assert_eq!(dds.get_array_stride().unwrap(), 8 << 30);
    // The payload is not that long, so asking for it is an error, not a panic.
    assert!(dds.get_data(0).is_err());
    assert!(dds.surface(SubresourceId::mip_layer(0, 0)).is_err());
}

/// A header field cannot hold such a compressed level, and no machine holds
/// this payload: both are errors.
#[test]
fn impossible_sizes_are_errors() {
    assert!(Header::new_d3d(u32::MAX, 1 << 20, None, D3DFormat::DXT5, None, None).is_err());
    let huge = NewDxgiParams {
        height: u32::MAX,
        width: 1 << 24,
        depth: Some(1 << 10),
        format: DxgiFormat::R32G32B32A32_Float,
        mipmap_levels: None,
        array_layers: None,
        caps2: None,
        is_cubemap: false,
        resource_dimension: D3D10ResourceDimension::Texture3D,
        alpha_mode: AlphaMode::Straight,
    };
    assert!(Dds::new_dxgi(huge).is_err());
}
