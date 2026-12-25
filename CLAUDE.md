# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Build & Run Commands 

```bash
cargo build                # Debug build (opt-level 1)
cargo build --release      # Release build
cargo run                  # Run game (debug)
cargo run --release        # Run game (optimized, recommended for testing perf)
cargo test                 # Run all tests
cargo test --lib           # Library tests only
cargo test <test_name>     # Run a single test
```

Dev profile uses opt-level=1 for fast compilation; dependencies compile at opt-level=3.

## Architecture

**Bevy 0.17 ECS voxel game** with Rapier3D physics. Bilingual: English code identifiers, Spanish comments/docs. Plugins registered in `main.rs` (Player, Physics, UI, Debug). `GameState` enum (`src/core/states.rs`): `MainMenu` → `InGame` → `Paused`; systems are gated on these states.

### Voxel System (`src/voxel/` — bulk of the codebase)

**Chunk model**: 32x32x32 voxels of 0.1 m per `BaseChunk` (3.2 m), heap-allocated. VoxelType is `#[repr(u8)]` (terrain, vegetation and water materials). Constants in `src/core/constants.rs`. The map is finite: a 3 km (X) × 9 km (Z) rectangle centred on the origin (`MAP_HALF_EXTENT_M`, `is_inside_map`).

**Terrain generation pipeline** (async, one background task per chunk):
1. `biomes.rs` — `BiomeGenerator::generate_height(x, z)`: one height per column from FastNoiseLite; relief depends on `WorldKind` (Normal, Desert, Ice, Mangrove, Test, Benchmark), chosen in the menu
2. `dynamic_chunks.rs` — fills voxels by depth below that height, then stamps trees and grass deterministically
3. `greedy_meshing.rs` — binary greedy meshing with neighbour borders, so faces between chunks are hidden
4. `chunk_loading.rs` — async loading around the player: Real chunks (collision, digging) to `REAL_RADIUS`, surface-only LOD chunks to `CHUNK_LOAD_RADIUS`, gapless Real ↔ LOD swap per column

**Far terrain** (`far_terrain.rs`, `far_terrain/near_coverage.rs`, `raymarch.rs`, `assets/shaders/far_terrain.wgsl`): heightfield tiles raymarched in rings out to ~33 km. A coverage mask gives each chunk column exactly one owner (near meshes or far raymarch). `raymarch.rs` is the CPU reference of the shader, used only by tests.

**Key resources**: `ChunkMap` (HashMap<IVec3, Entity>), `ColumnLods`, `ChunkLoadQueue`, `VoxelDiffs` (player edits on top of the seed), `ChunkMaterials` (one shared terrain material plus water).

**Destruction**: `destruction.rs` raycasts from camera, breaks voxels based on tool effectiveness, re-meshes dirty chunks.

### Removed Systems

The disk cache, LOD downsampling, `ChunkOctree`, `SpatialHashGrid` and the per-distance `ChunkLOD` material swap were deleted as dead code (see git history). Frustum culling (`frustum_culling.rs`) is active but only covers `BaseChunk`.

Remaining unused items are annotated with `#[allow(dead_code)]` plus a one-line rationale — they are placeholders for planned features (tool durability/types, voxel material properties, game settings, extra menu actions), not accidental dead code.

### Performance Context

Measured with the automatic benchmark (`python3 scripts/run_benchmark.py`, see `docs/benchmark.md`): about 21–23 ms per frame walking at 2560×1440 on an M3 Max. Far-terrain shading costs about 3–6 ms of that. Measure before and after any optimization; one run is not enough (see the ABBA comparison in `docs/benchmark.md`).

## Project Documentation

- `STATUS.md` — Current project state and known issues
- GitHub Project board **bevy_game** (#14) — the plan and priorities (epics #23 map, #29 trees)
- `docs/world_limits.md` — World size, load radii, planned 3×9 km map
- `docs/chunk_lod_system.md` — Real/LOD streaming and transitions
- `docs/raymarch_far_terrain_plan.md` — Far-terrain raymarching design
- `docs/benchmark.md`, `docs/profiling.md`, `docs/gpu_profiling.md` — Measuring performance



## Behavioral guidelines to reduce common LLM coding mistakes. Merge with project-specific instructions as needed.

**Tradeoff:** These guidelines bias toward caution over speed. For trivial tasks, use judgment.

## 1. Think Before Coding

**Don't assume. Don't hide confusion. Surface tradeoffs.**

Before implementing:
- State your assumptions explicitly. If uncertain, ask.
- If multiple interpretations exist, present them - don't pick silently.
- If a simpler approach exists, say so. Push back when warranted.
- If something is unclear, stop. Name what's confusing. Ask.

## 2. Simplicity First

**Minimum code that solves the problem. Nothing speculative.**

- No features beyond what was asked.
- No abstractions for single-use code.
- No "flexibility" or "configurability" that wasn't requested.
- No error handling for impossible scenarios.
- If you write 200 lines and it could be 50, rewrite it.

Ask yourself: "Would a senior engineer say this is overcomplicated?" If yes, simplify.

## 3. Surgical Changes

**Touch only what you must. Clean up only your own mess.**

When editing existing code:
- Don't "improve" adjacent code, comments, or formatting.
- Don't refactor things that aren't broken.
- Match existing style, even if you'd do it differently.
- If you notice unrelated dead code, mention it - don't delete it.

When your changes create orphans:
- Remove imports/variables/functions that YOUR changes made unused.
- Don't remove pre-existing dead code unless asked.

The test: Every changed line should trace directly to the user's request.

## 4. Goal-Driven Execution

**Define success criteria. Loop until verified.**

Transform tasks into verifiable goals:
- "Add validation" → "Write tests for invalid inputs, then make them pass"
- "Fix the bug" → "Write a test that reproduces it, then make it pass"
- "Refactor X" → "Ensure tests pass before and after"

For multi-step tasks, state a brief plan:
```
1. [Step] → verify: [check]
2. [Step] → verify: [check]
3. [Step] → verify: [check]
```

Strong success criteria let you loop independently. Weak criteria ("make it work") require constant clarification.

---

**These guidelines are working if:** fewer unnecessary changes in diffs, fewer rewrites due to overcomplication, and clarifying questions come before implementation rather than after mistakes.