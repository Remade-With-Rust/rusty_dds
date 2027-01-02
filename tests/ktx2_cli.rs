//! `rusty-dds encode -o x.ktx2`, `convert`, `info` and `decode` with KTX2 files.

#![cfg(all(feature = "decode", feature = "encode"))]

use rusty_dds::{Dds, DecodeContent, DxgiFormat, EncodeLayout, SubresourceId};
use std::process::Command;

#[test]
fn encode_convert_decode() {
    let dir = std::env::temp_dir().join(format!("rusty_dds_ktx2_cli_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rusty-dds"))
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap()
    };
    let read = |name: &str| std::fs::read(dir.join(name)).unwrap();
    let px: Vec<u8> = (0..24 * 20 * 4).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(dir.join("in.rgba"), &px).unwrap();
    let size = ["encode", "--width", "24", "--height", "20", "--mips", "5"];
    let encode = |extra: &[&str]| {
        let mut a = size.to_vec();
        a.extend_from_slice(extra);
        run(&a)
    };
    let layout = EncodeLayout::flat_2d(DecodeContent::Bc7, 24, 20).with_mips(5);
    let want = Dds::encode_from_rgba8(&px, layout).unwrap();

    let r = encode(&["-f", "bc7", "in.rgba", "--srgb", "-o", "a.ktx2"]);
    assert!(r.status.success(), "{r:?}");
    let a = Dds::from_ktx2(&read("a.ktx2")).unwrap();
    assert_eq!(a.data, want.data);
    assert_eq!(a.get_dxgi_format(), Some(DxgiFormat::BC7_UNorm_sRGB));

    for args in [
        &["convert", "a.ktx2", "b.dds"][..],
        &["convert", "b.dds", "c.ktx2", "--linear"],
        &["info", "c.ktx2"],
        &["decode", "c.ktx2", "--mip", "1", "-o", "c.rgba"],
    ] {
        let r = run(args);
        assert!(r.status.success(), "{args:?}: {r:?}");
    }
    assert_eq!(Dds::read(&read("b.dds")[..]).unwrap().data, want.data);
    let c = Dds::from_ktx2(&read("c.ktx2")).unwrap();
    assert_eq!(c.get_dxgi_format(), Some(DxgiFormat::BC7_UNorm));
    let mip = want.decode_rgba8(SubresourceId::mip_layer(1, 0)).unwrap();
    assert_eq!(read("c.rgba"), mip.pixels);

    // Options that would do nothing are refused, and so is a bad file.
    assert!(!run(&["convert", "a.ktx2", "d.dds", "--srgb"])
        .status
        .success());
    assert!(!encode(&["-f", "bc7", "in.rgba", "--srgb", "-o", "d.dds"])
        .status
        .success());
    assert!(!encode(&["-f", "rgba8", "in.rgba", "-o", "d.ktx2"])
        .status
        .success());
    assert!(
        !encode(&["-f", "bc7", "in.rgba", "--profile", "srgb", "-o", "d.ktx2"])
            .status
            .success()
    );
    assert!(
        !encode(&["-f", "astc", "in.rgba", "--srgb", "-o", "d.ktx2"])
            .status
            .success()
    );
    assert!(!run(&["convert", "a.ktx2", "d.ktx"]).status.success());
    assert!(!dir.join("d.ktx").exists() && !dir.join("d.ktx2").exists());
    std::fs::write(dir.join("bad.ktx2"), &read("a.ktx2")[..200]).unwrap();
    assert!(!run(&["info", "bad.ktx2"]).status.success());
    std::fs::remove_dir_all(&dir).unwrap();
}
