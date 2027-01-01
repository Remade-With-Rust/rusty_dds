# Performance

Each section gives the method and the command.
Measured on an Intel Core i7-14650HX. Speed gains from release to release are in the
[changelog](../CHANGELOG.md).

## BC1 to BC7 against DirectXTex

How many times as fast as DirectXTex, and the difference in quality (higher is better for `rusty_dds`):

| | Encoding, one core | Encoding, default settings | Decoding, one core | Decoding, default settings | Quality |
|---|---:|---:|---:|---:|---:|
| BC1 | 1.8 to 2.0× | 11 to 17× | 13 to 14× | 12 to 14× | +0.62 to +1.30 dB |
| BC4 | 1.7 to 3.6× | 10 to 17× | 11 to 16× | 10 to 15× | +0.40 to +1.89 dB |
| BC5 | 2.2 to 13× | 12 to 30× | 8.6 to 16× | 7.9 to 16× | −0.51 to +1.59 dB |
| BC7 | 280 to 320× | 2,100 to 2,700× | 4.2 to 7.4× | 6.8 to 9.7× | +0.42 to +1.20 dB |

`rusty_dds` 1.0.0 is faster on all 24 textures, in both comparisons. Its quality is higher on 22, equal on one and lower
on one: a wood normal map as signed BC5, by 0.51 dB.

**Method.** Four [ambientCG](https://ambientcg.com) materials (CC0), 1024 x 1024 or 1024 x 512: the colour map as BC1
and BC7, the normal map as BC5, the roughness map as BC4, signed and unsigned. Quality is PSNR after decoding; a
difference of 0.25 dB or less counts as equal. Encode times are the best of three runs. DirectXTex runs with
`TEX_COMPRESS_DEFAULT`, and for BC7 with `TEX_COMPRESS_BC7_QUICK`, its fastest setting. It can also encode BC7 on the
GPU, which was not compared. By default DirectXTex works on one core and `rusty_dds` on all of them, so both
comparisons are shown.

**Where DirectXTex is better.** On small synthetic images its quality is higher in 17 of 54 cases, mostly BC1,
BC2 and BC3 in volumes and small mip levels; ours is higher in 19
([all 54](artifacts/encode-quality-vs-directxtex.md), measured with version 0.8).

Results per texture: [encoding](artifacts/corpus-vs-directxtex.md),
[encoding on one core](artifacts/corpus-vs-directxtex-one-core.md),
[decoding](artifacts/decode-vs-baselines.md),
[decoding on one core](artifacts/decode-vs-baselines-one-core.md).

```sh
python corpus/fetch_ambientcg.py                                          # once
cargo run --release --example harvest_corpus_vs_dxtex                     # add `-- --one-core` for one core
cargo run --release --example harvest_corpus_decode_vs_dxtex
```

To repeat this you need DirectXTex and two small C++ programs that call it. Those are not in this repository, so that
it stays pure Rust: see [corpus/README.md](../corpus/README.md).

## ASTC against astcenc

| | Result |
|---|---|
| Decoding, correctness | The same bytes as ARM `astcenc` 5.7.1 on 506,671,729 blocks, in every block size and colour mode |
| Decoding, speed | 1.45 to 2.1 times `astcenc-avx2`; 1.9 to 2.8 times `astc-decode` 0.3.1 and `texture2ddecoder` 0.1.2 |
| Encoding, quality at the same preset | `Fastest` -0.16 to +0.10 dB, `Fast` -0.03 to +0.19 dB, `Medium` -0.31 to -0.46 dB, `Thorough` -0.29 to -0.46 dB |
| Encoding, speed at equal quality | 0.99 to 1.49 times `astcenc-none` (no vector code), 0.35 to 0.45 times `astcenc-avx2` |

One thread, photographs from the Kodak set, block sizes 4x4 to 12x12, measured in November 2026 with versions 0.11.0
to 0.11.3. Quality is the average over eight images; a negative number means `astcenc` is better.

Details: [conformance](artifacts/astc-conformance.md), [decode speed](artifacts/astc-decode-vs-baselines.md),
[encode quality](artifacts/astc-encode-quality.md), [encode speed](artifacts/astc-encode-speed.md).

## Rate-distortion optimization

| Format | Strength (λ) | Compressed size | Quality |
|---|---:|---:|---:|
| BC1 | 25 | −6.8% | +0.18 dB |
| BC1 | 50 | −10.0% | +0.11 dB |
| BC1 | 100 | −15.2% | −0.05 dB |
| BC7 | 4 | −2.2% | +0.03 dB |
| BC7 | 10 | −3.8% | +0.02 dB |
| BC7 | 50 | −14.9% | −0.31 dB |

30 textures: four ambientCG colour maps, 16 from the CryEngine GameSDK and 10 from the USC-SIPI database. Size is the
total after deflate at level 8, compared with the same encode without RDO. Quality is the change in PSNR over all
30 together.

```sh
cargo run --release --example harvest_rdo                       # BC1
RUSTY_DDS_RDO_FMT=bc7 cargo run --release --example harvest_rdo  # BC7
```

## BC6H

Polyhaven HDR images (CC0) come back from a BC6H round trip at 48.0 to 56.6 dB, measured on the logarithm of the
values. Encoding runs at about 120 million pixels a second on one core.

## Version 1.0 against 0.11.7

| | Speed |
|---|---:|
| Encoding BC1 to BC7, all cores, 1024 x 1024 | 1.16 to 1.31× |
| Encoding BC1 and BC7 with RDO, all cores | 1.11× |
| Encoding on one core | the same (0.99 to 1.03×) |
| Decoding | the same (0.96 to 1.06×) |

Both versions take turns in one process for 31 rounds, and the number is the middle ratio. The program stops if the
two give different bytes, except with RDO, where 1.0 changed them on purpose.

```sh
cargo run --release --manifest-path bench/paired/Cargo.toml          # one core
cargo run --release --manifest-path bench/paired/Cargo.toml -- all   # all cores
```

The fastest code needs AVX2. None of these numbers apply to processors without it, or to a build without the
`simd` feature.
