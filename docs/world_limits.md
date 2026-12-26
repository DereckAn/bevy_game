# World Limits and Size

## Current limits

The map is **finite** and generated from a seed. Only the area around the
player is held in memory, so map size itself costs nothing; view distance and
loaded area do.

| What | Value | Where |
|---|---|---|
| Map size | 3 km (X) × 9 km (Z), centred on the origin (`MAP_HALF_EXTENT_M`) | `src/core/constants.rs` |
| Chunk | 32³ voxels × 0.1 m = 3.2 m per side | `src/core/constants.rs` |
| Real chunks (collision, digging) | Within `REAL_RADIUS = 32` chunks (~102 m), unloaded past `REAL_KEEP = 36` | `src/voxel/chunk_loading.rs` |
| Colliders | Only within `PHYSICS_CHUNK_RADIUS = 2` chunks of the player | `src/voxel/chunk_loading.rs` |
| LOD chunks (surface only) | Out to `CHUNK_LOAD_RADIUS = 64` chunks (~205 m) | `src/voxel/chunk_loading.rs` |
| Raymarched far terrain | 5 ring levels from 0.4 m cells, reaching ~4 km (3.7–4.5 km along each axis, further diagonally) | `src/voxel/far_terrain.rs` |
| Vertical range | Chunk Y from -1 to a per-map ceiling: 4 (Mangrove), 8 (Desert), 9 (Normal), 23 (Ice, Test, Benchmark). All-air chunks are skipped. | `real_chunk_y_range` in `src/voxel/chunk_loading.rs` |

A chunk column, or a far-terrain column, belongs to the map when its centre
is inside the rectangle (`is_inside_map`), so both stop at the same edge, within
half a chunk of it. Far-terrain tiles with no column inside the map are not
created. Centred on the origin, the furthest point (a corner) is about 4.7 km out, where 32-bit
positions are still precise to about 0.5 mm.

## Memory

Each loaded chunk stores 32 KB of voxels (1 byte each), plus its mesh, and a
collider when near the player. All-air chunks keep no voxel mesh. The
raymarched far terrain stores only heights and materials per column.

## Planned map (#23)

- Three 3 × 3 km biome zones along the length (#27).
- View distance about 3–4 km from high ground; far terrain capped to that and
  the map edges (#28).
- Voxel size stays 0.1 m.
