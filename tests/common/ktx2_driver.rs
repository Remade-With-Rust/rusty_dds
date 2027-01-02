//! Shared by `tests/ktx2_bc.rs` (stable, deterministic) and
//! `fuzz/fuzz_targets/ktx2.rs` (libFuzzer). Property: any bytes give `Ok` or
//! `Err`, never a panic; the size limit holds; and what was read can be written
//! and read again with the same result.

#![allow(dead_code)]

use rusty_dds::{Dds, Error, Ktx2Options, SubresourceId};

const LIMIT: usize = 1 << 20;

pub fn exercise(bytes: &[u8]) {
    let dds = match Dds::from_ktx2_limited(bytes, LIMIT) {
        Ok(d) => d,
        Err(Error::SizeLimitExceeded { limit, at_least }) => {
            assert!(limit == LIMIT && at_least > LIMIT);
            return;
        }
        Err(_) => return,
    };
    assert!(dds.data.len() <= LIMIT);
    // The payload is exactly what the headers describe.
    let stride = dds.get_array_stride().unwrap();
    assert_eq!(
        dds.data.len() as u64,
        stride * u64::from(dds.physical_slice_count())
    );
    for mip in 0..dds.get_num_mipmap_levels() {
        let last = SubresourceId::new(
            mip,
            dds.subresource_layer_count() - 1,
            dds.subresource_face_count() - 1,
        );
        dds.surface(last).unwrap();
        dds.upload_plan_compressed(last).unwrap();
    }

    let mut again = Vec::new();
    dds.write_ktx2(&mut again, &Ktx2Options::new()).unwrap();
    same(&Dds::from_ktx2(&again).unwrap(), &dds);

    // As a DDS file it is the same texture too.
    let mut file = Vec::new();
    dds.write(&mut file).unwrap();
    same(&Dds::read(&file[..]).unwrap(), &dds);
}

pub fn same(a: &Dds, b: &Dds) {
    assert_eq!(a.data, b.data);
    assert_eq!(
        (a.get_width(), a.get_height(), a.get_depth()),
        (b.get_width(), b.get_height(), b.get_depth())
    );
    assert_eq!(a.get_num_mipmap_levels(), b.get_num_mipmap_levels());
    let (x, y) = (a.header10.as_ref().unwrap(), b.header10.as_ref().unwrap());
    assert_eq!(x.dxgi_format, y.dxgi_format);
    assert_eq!(x.array_size, y.array_size);
    assert_eq!(x.misc_flag, y.misc_flag);
    assert_eq!(x.alpha_mode, y.alpha_mode);
    assert_eq!(x.resource_dimension, y.resource_dimension);
}
