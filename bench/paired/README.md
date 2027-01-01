# Paired release benchmark

Times this checkout against a published `rusty_dds` (0.11.6, set in `Cargo.toml`) in one process.

```sh
cargo run --release --manifest-path bench/paired/Cargo.toml          # one core
cargo run --release --manifest-path bench/paired/Cargo.toml -- all   # all cores
```

- Each row is 31 rounds. Every round runs the old version, the new version and the old version again, in a
  rotating order. The ratio is the median of the per-round ratios; the brackets hold the middle half of them.
- `old vs old` is the control: it should read 1.00. If it does not, the PC was busy and the row is worthless.
- Both versions must produce the same bytes, otherwise the program stops.
- One core: the process is pinned (on Windows) and encodes a surface one block row high, because the encoders
  start one worker per core on anything taller. Encodes are 4,096 blocks (BC6H 1,024), decodes 448x448, below
  the size where BC7 decoding starts threads.

## Inputs

`in/*.bin` are 64x64 raw RGBA crops, repeated to the size needed.

| File | Source |
|---|---|
| `brick`, `metal`, `normal` | ambientCG Bricks097, Metal063, Wood095 (CC0) |
| `hdr` (RGBA f32) | Poly Haven golden_bay (CC0) |
| `alpha`, `mix` | generated |
