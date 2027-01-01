# Decode (corpus) vs Microsoft DirectXTex

- Primary decode baseline: ambientCG proxy corpus (~1024^2), not synthetic X-grid.
- Same DDS bytes for both peers (encoded by rusty_dds from corpus PNGs).
- Roles: albedo / normal / mask. ratio < 1 => rusty_dds faster.
- DirectXTex decode included
- Both programs pinned to the same single core.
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
| Bricks097_Color__bc1 | bc1 | albedo | 370715 | 4899200 | 0.076 |
| Bricks097_Color__bc7 | bc7 | albedo | 2096655 | 8775040 | 0.239 |
| Bricks097_NormalGL__bc5u | bc5u | normal | 489880 | 7104430 | 0.069 |
| Bricks097_NormalGL__bc5s | bc5s | normal | 494080 | 7809940 | 0.063 |
| Bricks097_Roughness__bc4u | bc4u | mask | 397775 | 5336630 | 0.075 |
| Bricks097_Roughness__bc4s | bc4s | mask | 405385 | 6065660 | 0.067 |
| Metal063_Color__bc1 | bc1 | albedo | 763330 | 10291800 | 0.074 |
| Metal063_Color__bc7 | bc7 | albedo | 2443560 | 17981900 | 0.136 |
| Metal063_NormalGL__bc5u | bc5u | normal | 1142500 | 15228200 | 0.075 |
| Metal063_NormalGL__bc5s | bc5s | normal | 1139960 | 9816440 | 0.116 |
| Metal063_Roughness__bc4u | bc4u | mask | 794895 | 11032600 | 0.072 |
| Metal063_Roughness__bc4s | bc4s | mask | 766830 | 12179900 | 0.063 |
| Rock064_Color__bc1 | bc1 | albedo | 731625 | 10059400 | 0.073 |
| Rock064_Color__bc7 | bc7 | albedo | 2493735 | 17002200 | 0.147 |
| Rock064_NormalGL__bc5u | bc5u | normal | 1144320 | 14865000 | 0.077 |
| Rock064_NormalGL__bc5s | bc5s | normal | 1266005 | 16097500 | 0.079 |
| Rock064_Roughness__bc4u | bc4u | mask | 790125 | 11266700 | 0.070 |
| Rock064_Roughness__bc4s | bc4s | mask | 796320 | 12096300 | 0.066 |
| Wood095_Color__bc1 | bc1 | albedo | 368320 | 4879600 | 0.075 |
| Wood095_Color__bc7 | bc7 | albedo | 1955245 | 8496070 | 0.230 |
| Wood095_NormalGL__bc5u | bc5u | normal | 508035 | 7335680 | 0.069 |
| Wood095_NormalGL__bc5s | bc5s | normal | 516235 | 8199720 | 0.063 |
| Wood095_Roughness__bc4u | bc4u | mask | 516555 | 5767100 | 0.090 |
| Wood095_Roughness__bc4s | bc4s | mask | 488245 | 6357720 | 0.077 |
