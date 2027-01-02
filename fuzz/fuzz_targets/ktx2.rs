//! KTX2 files with BC textures: `Dds::from_ktx2` and `write_ktx2`. The stable
//! half is `tests/ktx2_bc.rs`; both drive `tests/common/ktx2_driver.rs`.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../tests/common/ktx2_driver.rs"]
mod driver;

fuzz_target!(|data: &[u8]| {
    driver::exercise(data);
});
