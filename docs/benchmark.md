# Automatic rendering benchmark

The BENCHMARK map is separate from TEST. It has a six-metre-wide flat lane along
X=0, dense mixed trees outside a canopy clearance margin, and a water channel on
the right. Near and far terrain use the same height function. The menu also
allows manual exploration, with normal player physics.

## Run

From the repository:

```sh
python3 scripts/run_benchmark.py
```

The script builds the release binary with Tracy instrumentation, opens the game,
selects BENCHMARK with seed 1337 automatically, freezes daylight, waits for near
and far loading to settle for ten consecutive seconds, and executes:

- 20 seconds standing still at the origin.
- 40 seconds moving 200 metres forward at 5 m/s.
- 10 seconds turning 180 degrees at the endpoint.
- 40 seconds returning to the origin.

It writes CSV/log files and a `summary.json` with sample counts, mean, median,
p95, p99 and maximum frame times, then exits automatically. No clicks, F8 presses,
Tracy connection, or native Metal recording are required. Keep the game visible;
avoid other heavy work during a measured run. Closing the window aborts the run;
the runner rejects incomplete results. A 300-second in-game deadline and a
360-second runner timeout prevent indefinite waits.

For all isolated pixel-shading comparisons:

```sh
python3 scripts/run_benchmark.py --suite
```

This runs baseline, far-terrain bypass, tree-proxy bypass, voxel-pixel bypass,
and a repeated baseline to expose drift. Each run uses a fresh process and the
same absolute-time route. The runner explicitly sets every isolation flag and
removes any inherited `BEVY_PROFILE_CSV`. Flags are recorded in logs and summary.
Use `--output /tmp/my-new-benchmark` for a new directory, or `--skip-build` only
when the release binary is known to be current. Existing directories/files are
never overwritten. Send the output directory path for analysis.

## Scope and interpretation

This first version tests rendering and chunk streaming. Automation positions the
player on a fixed trajectory with a fixed rigid body; it does **not** simulate
WASD input or validate collision handling. The clear lane also works when playing
manually, where trees would otherwise obstruct travel. Normal input is suppressed
only during automatic runs; normal gameplay remains interactive.

The route is a function of real elapsed time, not number of frames. Equal elapsed
times give equal poses; a slow frame still creates a larger movement step and may
change streaming work per frame. Warmup and phase-transition samples are excluded
from measured summaries. The CSV stores camera-body position for auditing.

Pixel bypass runs retain geometry submission and streaming but remove selected
fragment color/depth contributions. Occlusion changes, so their timing differences
are diagnostic and must not be added as guaranteed savings. See gpu_profiling.md.
The CSV measures CPU-observed frame intervals, not per-pass GPU execution.

No digging, edit-persistence assertion, screenshot validation, or long-distance
unload guarantee is included in version 1. Those need separate checkpoints and
assertions rather than treating a successful render route as a gameplay test.

## Validation

Validated on 2026-10-30 with a full windowed release run:
`/tmp/bevy-benchmark-validation-02/summary.json`. The game selected the map,
settled loading, ran all four phases, returned to (0, 5.2, 0), flushed output,
and exited with code 0. CSV audit covered 1,197 idle, 2,261 walk, 584 turn and
2,008 return samples, with maximum route Z discrepancy 0.00006 m (CSV rounding).
No shader errors or panics appeared. This was a functional validation run with
focus changes, not an uninstrumented or controlled optimization baseline.

Normal compilation, release Tracy build, and all 91 Tracy library tests passed.
The first launcher attempt exposed executable-relative asset lookup; the runner
now explicitly sets `BEVY_ASSET_ROOT` to the repository. The five-run isolation
suite has not yet been executed. Daylight is frozen; cloud animation still uses
engine elapsed time, so this is not a frame-identical visual regression harness.


## First five-run suite — 2026-10-30

Artifacts: `/tmp/bevy-benchmark-20261030-211003-22771/` (`summary.json`,
`audit.json`, and each run's CSV/log). All five runs completed successfully,
with no logged ERROR/panic. All measured route positions agree with the scripted
trajectory within 0.000065 m, consistent with CSV rounding. Isolation flags match
the requested cases. Resolution is 2560×1440, requested AutoNoVsync throughout.

| Run | Idle mean ms | Walk mean ms | Walk p95 ms | Turn mean ms | Return mean ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Baseline | 23.75 | 23.25 | 35.58 | 23.15 | 23.77 |
| Far pixel bypass | 20.11 | 17.20 | 25.77 | 17.18 | 20.70 |
| Tree proxy pixel bypass | 21.96 | 19.86 | 34.40 | 19.48 | 22.40 |
| Voxel pixel bypass | 15.43 | 19.06 | 26.41 | 19.24 | 21.59 |
| Baseline repeated | 22.37 | 20.29 | 34.08 | 20.24 | 23.39 |

Important limits:

- Repeated baseline is 12.75% faster in walking mean and 12.55% in turning;
  idle differs by 5.81%, return by 1.61%. Cause is not established. Do not
  attribute all baseline-to-bypass differences to the shader switch.
- All measured window samples are unfocused for baseline, far, voxels, and
  repeated baseline. Tree run samples are all focused. The tree result is not
  a controlled comparison with these baselines and is excluded from ranking.
- Window focus is sampled approximately once a second; transient changes between
  samples cannot be excluded. No native trace was recorded in this suite.
- These are instrumented frame intervals, not GPU execution times. Bypass removes
  depth/color occlusion as well as shader work; savings are not additive or an
  estimate of guaranteed optimization gains.

Recommendation: investigate far-terrain fragment work first for movement.
Far bypass walking mean is 15.2–26.0% below the two baselines, and walking p95
is 25.77 ms versus 34.08–35.58 ms. Return mean also improves 11.5–12.9%.
Voxel shading is a second candidate, especially idle (31.0–35.1% lower mean),
although its walking improvement over the faster baseline is only 6.1%.
These observations suggest priorities, not statistically established speedups.

One concrete correctness-preserving candidate from shader inspection is skipping
fully near-owned hierarchy nodes before descending to individual heightfield
cells. Currently far_terrain.wgsl checks near ownership only at level 0. Any
implementation must prove the whole skipped node is covered and preserve
ray/coverage boundary behavior; do not simply lower MAX_STEPS. No rendering
optimization was implemented by this measurement task. Before accepting changes,
repeat paired baselines with consistent foreground focus and compare visuals.


## Near-coverage hierarchy skip implementation — 2026-10-30

`assets/shaders/far_terrain.wgsl` now skips a node if its first and last leaf
centres map to the same owned near chunk. Monotonic cell coordinates imply all
intermediate leaf centres share that owner. Nodes wider than one chunk or crossing
chunk boundaries descend as before. The toroidal owner identity check is retained.
At 0.4 m cell size a 3.2 m chunk can skip an 8×8 node; progressively coarser terrain
supports smaller nodes. Rays already above the maximum height avoid the coverage
lookup. MAX_STEPS, coverage data, lighting and hit-depth calculation are unchanged.

The Rust reference includes the matching ownership predicate and tests against an
independent column-box oracle for over 15,000 non-ambiguous rays, plus negative,
misaligned, chunk-edge and exact-corner compatibility cases. Closed column boxes
count some zero-width diagonal corner touches that the old traversal does not;
those corner cases explicitly compare with the old traversal instead of changing
its convention. The 94-test suite passed, and the expanded boundary test passed.
Two representative covered horizontal rays reduced node checks 119→21 and 133→18
while retaining the same result. These counts are not an FPS speedup estimate.

Runtime validation: `/tmp/bevy-near-node-skip-validation-01/summary.json`.
The existing release executable loaded the new WGSL from runtime assets, completed
all four phases, and exited successfully with no shader errors or panics. The
changed Rust is the CPU reference/tests, verified separately by cargo tests/check.
Walking mean was 21.12 ms and p95 33.76 ms; idle 20.85 ms, turn 21.35 ms, return
22.77 ms. These are within the broad range of the previous baselines (walking
20.29–23.25 ms), so **a frame-time improvement is not established**. No screenshot
equivalence comparison was performed. A controlled paired before/after run is the
next validation step, not another unrelated optimization.


## Old/new/new/old comparison — 2026-10-30

Artifacts: `/tmp/bevy-raymarch-abba-01/comparison.json`. Two immutable asset
snapshots used one executable; shader and binary SHA-256 hashes are recorded.
The workspace shader was unchanged by this experiment. All four runs completed
without logged errors. This comparison disabled no fragment categories.

| Run | Walk mean ms | Walk p95 ms | Return mean ms | Focus during measurement |
| --- | ---: | ---: | ---: | --- |
| Old 1 | 23.09 | 36.87 | 23.15 | Focused throughout sampled windows |
| New 1 | 21.71 | 34.13 | 24.24 | Mixed: mostly unfocused after idle |
| New 2 | 23.17 | 35.51 | 24.89 | Focused idle, unfocused movement |
| Old 2 | 22.94 | 36.98 | 23.19 | Focused throughout sampled windows |

The old walking means differ by about 0.6%. The new runs do not demonstrate a
reliable average-time improvement, and the focus mismatch invalidates a controlled
moving-phase conclusion. Do not claim the p95 differences as an optimization gain.
The sampled focused idle of New 2 averages 23.10 ms versus old 23.36/23.68 ms;
that small difference from one compatible new phase is insufficient to establish
a repeatable gain. No further shader optimization or automatic rollback followed.

The reusable `scripts/compare_raymarch.py` builds a current release binary and
runs isolated snapshots in ABBA order. It takes `--reference <old.wgsl>` and
`--output <new-directory>`. `run_benchmark.py --asset-root <directory>` allows
selecting a snapshot containing its own `assets/` directory.

Following this experiment, comparison runs enable
`BEVY_BENCHMARK_REQUIRE_FOCUS=1`: warmup must settle while focused, and any observed
focus loss during measurement causes a failure exit. This is checked every frame,
not inferred from the once-per-second metadata log. Ordinary benchmark runs retain
their previous behavior unless this flag is set. The focus-loss failure path has
a passing unit test; the new guard has not yet been exercised in another full
windowed comparison. Do not rerun a long comparison without preserving foreground
focus; the runner intentionally rejects interruption rather than accepting it.
