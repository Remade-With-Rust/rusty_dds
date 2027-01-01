# Decode (corpus) vs Microsoft DirectXTex

- Primary decode baseline: ambientCG proxy corpus (~1024^2), not synthetic X-grid.
- Same DDS bytes for both peers (encoded by rusty_dds from corpus PNGs).
- Roles: albedo / normal / mask. ratio < 1 => rusty_dds faster.
- DirectXTex decode included
- Default settings of both: rusty_dds may use every core (BC7), DirectXTex uses one.
- rusty_dds 1.0.0.

## Summary

```json
{
  "cases": 24,
  "vs_directxtex": {
    "ahead": 24,
    "behind": 0,
    "peer_ok_cases": 24
  }
}
```

| Case | Content | Role | rusty_dds (ns) | DirectXTex (ns) | Ratio (rusty/dx) |
|------|---------|------|----------------|-----------------|------------------|
| Bricks097_Color__bc1 | bc1 | albedo | 429200 | 4939540 | 0.087 |
| Bricks097_Color__bc7 | bc7 | albedo | 1120255 | 8077480 | 0.139 |
| Bricks097_NormalGL__bc5u | bc5u | normal | 472605 | 6893270 | 0.069 |
| Bricks097_NormalGL__bc5s | bc5s | normal | 492055 | 7849190 | 0.063 |
| Bricks097_Roughness__bc4u | bc4u | mask | 457515 | 5256820 | 0.087 |
| Bricks097_Roughness__bc4s | bc4s | mask | 564375 | 5804100 | 0.097 |
| Metal063_Color__bc1 | bc1 | albedo | 739650 | 9558230 | 0.077 |
| Metal063_Color__bc7 | bc7 | albedo | 1949330 | 16072000 | 0.121 |
| Metal063_NormalGL__bc5u | bc5u | normal | 1212095 | 14832600 | 0.082 |
| Metal063_NormalGL__bc5s | bc5s | normal | 1159110 | 9156280 | 0.127 |
| Metal063_Roughness__bc4u | bc4u | mask | 736530 | 10451600 | 0.070 |
| Metal063_Roughness__bc4s | bc4s | mask | 783875 | 11418400 | 0.069 |
| Rock064_Color__bc1 | bc1 | albedo | 741975 | 10173200 | 0.073 |
| Rock064_Color__bc7 | bc7 | albedo | 1701095 | 16478200 | 0.103 |
| Rock064_NormalGL__bc5u | bc5u | normal | 1220445 | 13945100 | 0.088 |
| Rock064_NormalGL__bc5s | bc5s | normal | 1512350 | 15720200 | 0.096 |
| Rock064_Roughness__bc4u | bc4u | mask | 920070 | 10954000 | 0.084 |
| Rock064_Roughness__bc4s | bc4s | mask | 790395 | 11644900 | 0.068 |
| Wood095_Color__bc1 | bc1 | albedo | 369095 | 4753430 | 0.078 |
| Wood095_Color__bc7 | bc7 | albedo | 1172610 | 7928560 | 0.148 |
| Wood095_NormalGL__bc5u | bc5u | normal | 636575 | 7744040 | 0.082 |
| Wood095_NormalGL__bc5s | bc5s | normal | 635190 | 7686000 | 0.083 |
| Wood095_Roughness__bc4u | bc4u | mask | 439300 | 6168940 | 0.071 |
| Wood095_Roughness__bc4s | bc4s | mask | 437775 | 6031070 | 0.073 |
