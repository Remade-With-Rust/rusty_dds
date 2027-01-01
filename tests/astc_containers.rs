//! ASTC containers: round trips, and the deterministic half of the
//! `astc_container` fuzz target (truncations, bit flips and arbitrary bytes
//! around valid `.astc`, KTX 1.0 and KTX 2.0 files never panic).

#![cfg(all(feature = "astc", feature = "decode"))]

#[path = "common/astc_container_driver.rs"]
mod driver;

use rusty_dds::astc::{self, AstcFile, AstcFootprint, AstcProfile, KtxView};

fn payload(n: usize, seed: u8) -> Vec<u8> {
    // Void-extent blocks with varying colours: legal for every footprint.
    let mut v = Vec::with_capacity(n);
    for i in 0..n / 16 {
        let c = (i as u8).wrapping_mul(seed);
        v.extend_from_slice(&[
            0xFC,
            0xFD,
            0xFF,
            0xFF,
            0xFF,
            0xFF,
            0xFF,
            0xFF,
            0,
            c,
            0,
            c ^ 0x55,
            0,
            0x80,
            0xFF,
            0xFF,
        ]);
    }
    v
}

fn samples() -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for &(fp, w, h, d) in &[
        (AstcFootprint::B6X5, 13, 7, 1),
        (AstcFootprint::B4X4, 1, 1, 1),
        (AstcFootprint::B4X4X4, 5, 6, 7),
    ] {
        let p = payload(astc::payload_len(w, h, d, fp).unwrap(), 3);
        let mut f = Vec::new();
        AstcFile::write(&mut f, fp, w, h, d, &p).unwrap();
        out.push(f);
        let levels: Vec<Vec<u8>> = (0..3)
            .map(|l| {
                let m = |v: u32| (v >> l).max(1);
                payload(
                    astc::payload_len(m(w), m(h), m(d), fp).unwrap(),
                    7 + l as u8,
                )
            })
            .collect();
        let refs: Vec<&[u8]> = levels.iter().map(|v| &v[..]).collect();
        let mut k = Vec::new();
        KtxView::write(&mut k, fp, w, h, d, false, &refs).unwrap();
        out.push(k);
    }
    out
}

#[test]
fn round_trips() {
    let fp = AstcFootprint::B10X8;
    let p = payload(astc::payload_len(33, 17, 1, fp).unwrap(), 5);
    let mut f = Vec::new();
    AstcFile::write(&mut f, fp, 33, 17, 1, &p).unwrap();
    let a = AstcFile::parse(&f).unwrap();
    assert_eq!(
        (a.footprint, a.width, a.height, a.depth, a.data),
        (fp, 33, 17, 1, &p[..])
    );
    assert_eq!(a.surface().default_profile(), AstcProfile::LdrSrgb);

    let mut k = Vec::new();
    KtxView::write(&mut k, fp, 33, 17, 1, true, &[&p]).unwrap();
    let v = KtxView::parse(&k).unwrap();
    assert!(v.srgb);
    assert_eq!(v.astc_surface(0, 0, 0).unwrap().data, &p[..]);
    assert_eq!(
        v.astc_surface(0, 0, 0).unwrap().default_profile(),
        AstcProfile::LdrSrgb
    );
    assert!(AstcFile::parse(&f[..f.len() - 1]).is_err());
    assert!(KtxView::parse(&k[..k.len() - 1]).is_err());
}

/// Every truncation, every single-bit flip in the first 128 bytes, and
/// seeded arbitrary bytes behind each container's magic.
#[test]
fn malformed_containers_never_panic() {
    for s in samples() {
        for n in 0..s.len() {
            driver::exercise(&s[..n]);
        }
        for bit in 0..(s.len().min(128) * 8) {
            let mut m = s.clone();
            m[bit / 8] ^= 1 << (bit % 8);
            driver::exercise(&m);
        }
    }
    let mut x: u64 = 0x5EED;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let magics: [&[u8]; 3] = [
        &[0x13, 0xAB, 0xA1, 0x5C],
        &[
            0xAB, 0x4B, 0x54, 0x58, 0x20, 0x31, 0x31, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4,
        ],
        &[
            0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
        ],
    ];
    for i in 0..3000 {
        let len = (next() % 400) as usize;
        let mut v: Vec<u8> = (0..len).map(|_| next() as u8).collect();
        let m = magics[i % 3];
        if v.len() >= m.len() {
            v[..m.len()].copy_from_slice(m);
        }
        driver::exercise(&v);
    }
}

/// A three-level KTX 2.0 file and the same file with each level zlib-compressed
/// (supercompression scheme 3), as a KTX tool would write it.
#[cfg(feature = "ktx2-zlib")]
fn zlib_ktx2() -> (Vec<u8>, Vec<u8>) {
    use rusty_dds::astc::ktx::VkAstcKind;
    let fp = AstcFootprint::B6X6;
    let levels: Vec<Vec<u8>> = (0..3)
        .map(|l| payload(astc::payload_len(100 >> l, 60 >> l, 1, fp).unwrap(), 3 + l))
        .collect();
    let refs: Vec<&[u8]> = levels.iter().map(|v| &v[..]).collect();
    let mut plain = Vec::new();
    astc::Ktx2View::write(&mut plain, fp, 100, 60, 1, VkAstcKind::Unorm, &refs).unwrap();
    let le = |o: usize| u64::from_le_bytes(plain[o..o + 8].try_into().unwrap()) as usize;
    let start = (0..3).map(|l| le(80 + 24 * l)).min().unwrap();
    let mut z = plain[..start].to_vec();
    z[44] = 3;
    for l in (0..3).rev() {
        let data = rusty_zlib::compress_to_vec_zlib(&levels[l], 6);
        let (off, base) = (z.len() as u64, 80 + 24 * l);
        z[base..base + 8].copy_from_slice(&off.to_le_bytes());
        z[base + 8..base + 16].copy_from_slice(&(data.len() as u64).to_le_bytes());
        z.extend_from_slice(&data);
    }
    (plain, z)
}

#[cfg(feature = "ktx2-zlib")]
#[test]
fn zlib_ktx2_inflates_to_the_plain_file() {
    let (plain, z) = zlib_ktx2();
    assert!(z.len() < plain.len());
    assert!(astc::Ktx2View::parse(&z).is_err());
    let out = astc::ktx::ktx2_inflate(&z).unwrap();
    let (a, b) = (
        astc::Ktx2View::parse(&out).unwrap(),
        astc::Ktx2View::parse(&plain).unwrap(),
    );
    for l in 0..3 {
        assert_eq!(
            a.astc_surface(l, 0, 0).unwrap().data,
            b.astc_surface(l, 0, 0).unwrap().data
        );
    }
    assert_eq!(astc::ktx::ktx2_inflate(&plain).unwrap(), plain);
}

/// Damaged, truncated, short and oversized zlib levels are errors, and a header
/// claiming a huge surface does not reserve it.
#[cfg(feature = "ktx2-zlib")]
#[test]
fn bad_zlib_ktx2_is_refused() {
    let (_, z) = zlib_ktx2();
    for n in 0..z.len() {
        assert!(astc::ktx::ktx2_inflate(&z[..n]).is_err(), "cut at {n}");
    }
    for bit in 0..z.len() * 8 {
        let mut m = z.clone();
        m[bit / 8] ^= 1 << (bit % 8);
        driver::exercise(&m);
    }
    let dims = |w: u32, h: u32| {
        let mut m = z.clone();
        m[20..24].copy_from_slice(&w.to_le_bytes());
        m[24..28].copy_from_slice(&h.to_le_bytes());
        astc::ktx::ktx2_inflate(&m)
    };
    assert!(
        dims(64, 60).is_err(),
        "levels hold more than the header says"
    );
    assert!(
        dims(200, 60).is_err(),
        "levels hold less than the header says"
    );
    assert!(dims(1 << 20, 1 << 20).is_err());
}

/// Zstandard needs its own feature.
#[cfg(all(feature = "ktx2-zlib", not(feature = "ktx2-zstd")))]
#[test]
fn zstd_ktx2_needs_its_feature() {
    let (_, mut z) = zlib_ktx2();
    z[44] = 2;
    assert!(matches!(
        astc::ktx::ktx2_inflate(&z),
        Err(rusty_dds::Error::UnsupportedFormat)
    ));
}
