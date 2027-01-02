# KTX2 reference files

Made with Khronos' own `ktx` 4.4.2 (KTX-Software), which also validates them. `tests/ktx2_bc.rs` reads them and
checks that `write_ktx2` produces the same header and Data Format Descriptor.

- `BC*.ktx2`: 12x8 with four mip levels, every byte `a`.
  `ktx create --raw --format <name>_BLOCK --width 12 --height 8 --levels 4 l0 l1 l2 l3 <name>.ktx2`
- `cube.ktx2`, `array.ktx2`, `cube_array.ktx2`: 8x8. The bytes of image number n in file order are all n, from 1.
- `cube_array.zst.ktx2`, `cube_array.zlib.ktx2`: the same after `ktx deflate --zstd 5` and `--zlib 9`.
