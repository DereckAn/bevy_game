# Automatic rendering benchmark

The BENCHMARK map is separate from TEST. It has a six-metre-wide flat lane along
X=0, dense mixed trees outside a canopy clearance margin, and a water channel on
the right. Near and far terrain use the same height function. The menu also
allows manual exploration, with normal player physics.

## Run

From the repository:

```sh
python3 scripts/run_benchmark.py              # in a window, like the real game
python3 scripts/run_benchmark.py --offscreen  # no display limit
python3 scripts/compare_versions.py main      # main against what you have now
```

The script builds the release binary with the `benchmark` feature, opens the game,
selects BENCHMARK with seed 1337 automatically, freezes daylight, waits for near
and far loading to settle for ten consecutive seconds, and executes:

- 20 seconds standing still at the origin.
- 40 seconds moving 200 metres forward at 5 m/s.
- 10 seconds turning 180 degrees at the endpoint.
- 40 seconds returning to the origin.

It writes CSV/log files and `summary.json` to a new folder in
`benchmark_results/` (ignored by git), then exits. No clicks, F8 presses, Tracy
connection, or native Metal recording are required. Avoid other heavy work during
a run. A 300-second in-game deadline and a 360-second runner timeout prevent
indefinite waits.

Other options: `--suite` runs baseline, far-terrain bypass, tree-proxy bypass,
voxel-pixel bypass and a repeated baseline to expose drift, each in a fresh
process. `--tracy` builds with Tracy, to record a trace. `--output <new folder>`
chooses the folder. `--skip-build` uses the existing release binary: only use it
when you know it is current.

Tests: `python3 -m unittest discover scripts` for the runner, and
`cargo test --features benchmark benchmark` for the game side. Plain `cargo test`
does not compile the benchmark.

## Compare two versions

```sh
python3 scripts/compare_versions.py <old> [<new>]
```

Each version is a commit, branch or tag; without `<new>` it uses your working tree,
uncommitted changes included. The command builds both, runs them offscreen in
old/new/new/old order and prints the change of the median per phase next to the
**noise**: the difference between two runs of the same version. It says *faster* or
*slower* only when the change is larger than the noise and larger than 5%.

It takes about 13 minutes plus two builds. Leave the Mac alone meanwhile: another
game stops the comparison, and a run with a Rust build in it is repeated once.

- Both versions need the offscreen benchmark, added on 2026-12-22. For an older
  branch, merge `main` into it first.
- A warning says when the two scenes differ, for example after a flora change. The
  result is then the cost of the new scene, not of the same scene drawn faster.
- It covers Rust, shaders and assets, because each version runs with its own files.
- The first comparison takes longer and uses about 3 GB in `target/compare`, because
  each version keeps its own Cargo build. Deleting that folder is safe.

Check on 2026-12-22, two versions that differ only in a log message (medians, ms):

| Phase | Old | New | Change | Noise | Verdict |
| --- | ---: | ---: | ---: | ---: | --- |
| Idle | 13.87 | 14.45 | +4.1% | 8.5% | no clear change |
| Walk | 15.92 | 17.05 | +7.1% | 11.6% | no clear change |
| Turn | 14.87 | 15.67 | +5.4% | 10.7% | no clear change |
| Return | 19.11 | 20.77 | +8.7% | 9.7% | no clear change |

One of the four runs was slower all along the route, with no warning. So the change
alone can mislead: read it with the noise, and repeat the comparison when the noise
is near 10%.

## When a run counts

The runner **rejects** a run when the game logs an error or a panic (for example a
broken shader), when the route does not finish, or when another `bevy_game` is
running or starts during the run. It prints a **warning**, also saved in `summary.json`, when the Mac is on
battery, a Rust build was running, the window lost focus, the resolution changed,
or a phase is limited by the display.

Only compare two results when all of this matches:

- `conditions.scene`: a hash of the voxels around the start of the lane. The map is
  built by the live terrain, tree and grass code, so changing the flora changes the
  scene. It does not cover shaders, colours or the rest of the route.
- `offscreen` and `tracy`.
- Resolution, power source, and no warnings.

`summary.json` also holds the commit and whether there were uncommitted changes.
With `--skip-build` that describes the working tree, not necessarily the binary.

## Reading the summary

- `mean_ms`, `p50_ms`, `p95_ms`, `p99_ms`, `max_ms`: frame times of each phase.
- `over_16_7_ms_share`, `over_33_3_ms_share`: share of slow frames.
- `queued_max`, `queued_end`, `chunks_end`: chunks waiting to load, and loaded.
  Loading advances once **per frame** (up to 64 chunks in flight), so a faster build
  may also load more of the world. If the queue or chunk count differs between two runs, part of the
  frame-time difference comes from loading.
- `load_s`: time until the map finished loading. `peak_memory_gb`: peak memory.

## The display limit and offscreen runs

In a window the average frame rate can stop at the display's, even with
`AutoNoVsync`: one idle phase on 2026-12-22 ran at 119.7 frames per second on the
120 Hz screen (mean 8.35 ms). A faster scene would give the same mean. Single
frames can still be shorter or longer, because the window system also spaces them
unevenly: in another run idle frames went from 5 to 35 ms with nothing moving.

`--offscreen` renders to a 2560×1440 texture without a window and waits for the
GPU to finish every frame. There is no display limit and no window focus to lose.
The game still shows an icon in the Dock: closing it aborts the run.
The wait checks once per millisecond, and nothing is presented, so these times are
for comparing versions, not for quoting the FPS of the game.

### Noise and the cost of Tracy

2026-12-22, M3 Max **on battery**, offscreen, same code and scene. Median / mean
frame time in ms; the two runs without Tracy are the same binary:

| Phase | Run 1 | Run 2 | With Tracy |
| --- | ---: | ---: | ---: |
| Idle | 13.68 / 13.90 | 14.35 / 17.37 | 14.29 / 15.56 |
| Walk | 15.65 / 15.78 | 15.89 / 17.05 | 16.41 / 20.22 |
| Turn | 14.51 / 14.85 | 14.73 / 14.91 | 15.41 / 16.16 |
| Return | 18.85 / 18.78 | 19.67 / 19.67 | 20.67 / 21.06 |
| Peak memory | 9.7 GB | 9.7 GB | 15.8 GB |

- **Compare medians.** Between equal runs the median changed 1.5 to 4.9%, but the
  mean up to 25% and p95 up to 143%, because of short bursts of slow frames that
  do not come from the game. A later pair of
  equal runs differed by 12% on the median, so do not decide with one run per
  version: use `compare_versions.py`.
- **Tracy adds about 6 GB of memory.** Its median frame time was 4 to 7% higher while
  moving and within the noise when idle. That is one Tracy run, so the time cost is
  an estimate.
- A Rust build during a run raised mean idle from 13.9 to 21.1 ms: discard runs with
  that warning.
- The load queue grew to about 50,000 chunks while moving in every run and did not
  drain before the end. Fixed in #69, see below.

### Loading backlog (#69)

About two thirds of the queued positions were only air or deep stone, but each one
used up one of the 16 loads per frame. The unload budget had the same problem. Empty
positions are now marked once per column and never queued.

2026-12-22, M3 Max on AC power, offscreen, order before / after / after / before:

| | Before 1 | After 1 | After 2 | Before 2 |
| --- | ---: | ---: | ---: | ---: |
| Load time | 75 s | 29 s | 30 s | 79 s |
| Queue, end of walk | 44,238 | 2,129 | 5,110 | 52,716 |
| Queue, end of return | 50,422 | 2,374 | 12,870 | 67,265 |
| Waiting to unload, end of walk | 36,957 | 37 | 32 | 45,096 |
| Walk, median ms | 15.61 | 15.71 | 16.73 | 16.33 |
| Return, median ms | 18.72 | 16.73 | 37.47 | 51.95 |

The last two runs were disturbed by something outside the game (more than half of
their return frames took over 33 ms), so trust the first pair for frame times.
In that pair walk p99 rose from 22.4 to 28.6 ms and frames over 33 ms from 0.1 to
0.5%: more real chunks are built per second. Nearest missing chunk while walking,
median: 73 m before, 105 m after, which is the edge of the Real radius.

The measured build still generated about 200 sky chunks above the spawn that the final
code skips; the final code itself was not benchmarked.

### Sequential chunk fill (#76)

Each chunk used to fill its voxels with Rayon inside a task that was already in the
background, through a temporary list. It now fills them directly, in order. All
44,880 chunks compared (every map kind, two seeds) have the same voxels.

Outside the game, 2,000 chunks on 4 threads (what Bevy uses here) went from about
200–230 ms to 52–82 ms, depending on the map.

2026-12-24, M3 Max on AC power, offscreen, order before / after / after / before:

| | Before 1 | After 1 | After 2 | Before 2 |
| --- | ---: | ---: | ---: | ---: |
| Load time | 76 s | 67 s | 71 s | 64 s |
| Queue, end of walk | 17,367 | 16,856 | 17,208 | 20,548 |
| Idle, median ms | 28.94 | 26.52 | 26.13 | 24.93 |
| Walk, median ms | 32.41 | 31.42 | 30.57 | 33.26 |
| Return, median ms | 32.87 | 32.76 | 32.75 | 35.45 |

**No clear gain in the game.** The command calls walking faster (−5.6%, noise 2.8%), but
that is just over its 5% limit and Before 2 had long slow stretches. Load time did not
change: it follows the 16 loads per frame (36,470 pieces / 16 × 27 ms ≈ 62 s), see #77.

These runs are about twice as slow as the ones of 2026-12-22, before and after the
change alike, because they were made before the palette array was fixed (#82).
One run with both changes, the same day: idle 13.49, walk 15.02, return 16.62 ms, load
32 s. With only the palette fix it was 13.46, 15.19, 16.56 ms and 33 s, so there is still
no clear gain from this change.

### Loading limit: chunks in flight (#77)

Loading started at most 16 pieces per frame. Changing only that number to 32 cut the load
from 34.3 to 17.0 s, so the cap was the limit; but up to 6,436 generated chunks were
waiting for their mesh, because only 24 could be completed per frame.

Now at most 64 Real chunks are in flight (generating, waiting or meshing). LOD columns,
built on the main thread, get 1 ms per frame, and completions are limited only by their
4 ms budget.

Choosing the limit, 2026-12-25, M3 Max **on battery**, offscreen, one run per row:

| | Load | Walk p50 | Walk p95 | Walk p99 |
| --- | ---: | ---: | ---: | ---: |
| 16 per frame | 32.1 s | 15.1 | 17.5 | 32.0 |
| 64 in flight | 19.7 s | 14.9 | 17.2 | 18.4 |
| 128 in flight | 11.9 s | 14.5 | 20.1 | 32.2 |
| 256 in flight | 8.5 s | 14.6 | 24.0 | 32.7 |
| 16 per frame, repeated | 32.0 s | 15.6 | 36.3 | 51.1 |

Final code against `main`, same day, also on battery, order before / after / after / before:

| | Before 1 | After 1 | After 2 | Before 2 |
| --- | ---: | ---: | ---: | ---: |
| Load time | 34.2 s | 20.6 s | 19.8 s | 32.4 s |
| Queue, end of walk | 3,648 | 137 | 204 | 4,562 |
| Queue, end of return | 4,962 | 0 | 0 | 5,015 |
| Walk, median ms | 15.00 | 15.01 | 14.90 | 15.13 |
| Walk, p95 ms | 16.42 | 17.54 | 17.43 | 17.21 |
| Walk, p99 ms | 27.14 | 29.77 | 28.39 | 34.48 |
| Return, p99 ms | 43.78 | 32.56 | 39.50 | 20.02 |
| Peak memory | 9.0 GB | 8.8 GB | 8.8 GB | 8.9 GB |

**Loading is about 40% faster** and the queue drains while walking. No phase has a clear
change of the median. Walk p99 is within the spread of the two runs before; p95 may be
slightly higher, with more chunks loaded along the way. p99 is noisy: idle and turn, with
almost nothing loading, reached 41 and 50 ms in single runs.

### Far terrain capped at about 4 km (#28)

The rings went from 8 levels (~33 km) to 5 (~4 km). Tiles outside the map were already
skipped, so this removes few tiles: 8 of 1,308 at the centre of the map, 18 of 796 near
its ends.

2026-12-25, M3 Max **on battery**, offscreen, order before / after / after / before.
Medians in ms:

| | Before 1 | After 1 | After 2 | Before 2 |
| --- | ---: | ---: | ---: | ---: |
| Idle | 13.69 | 13.67 | 13.84 | 13.74 |
| Walk | 14.97 | 14.91 | 15.19 | 15.31 |
| Turn | 14.34 | 15.13 | 14.64 | 14.98 |
| Return | 16.14 | 16.34 | 16.42 | 16.34 |
| Long view from the map end | 10.45 | 9.37 | 9.30 | 10.03 |

**No clear change on the route**, which stays near the centre. The long view, standing at
(0, 120, 4400) and looking along the map, is about 9% faster. It was measured with
temporary code that held the camera there, about 14 s per run, and is not part of the
benchmark.

Not verified: that offscreen can measure an average below 8.3 ms. The cheapest scene
tried (all three pixel bypasses) took 10.1 ms, against about 14 ms for the full one.

### Palette array in the shader (#82)

The tone range of each material was a `var<private>` array in `voxel_palette.wgsl`,
shared by near voxels, far terrain and tree proxies. The new plants grew it from 24 to
48 entries, and the frame time almost doubled. It is now a `switch` with the same
values. Add new materials as a `case`; do not go back to a `var<private>` array.

2026-12-24, M3 Max on AC power, offscreen, medians in ms, one run per row:

| | Idle | Walk | Load |
| --- | ---: | ---: | ---: |
| Before the plants (`ebaeac9`) | 13.8 | 15.7 | 80 s |
| Same, only the array padded to 48 entries | 26.0 | | |
| `main` with the array | 25.0 | 37.1 | 62 s |
| `main` with the array, far terrain pixels skipped | 15.3 | 17.2 | 32 s |
| `main` with the `switch`, first run | 13.7 | 15.6 | 36 s |
| `main` with the `switch`, final code | 13.5 | 15.2 | 33 s |

- The padded run was stopped during the idle phase (614 frames).
- `ebaeac9` is older than #69, so its load time cannot be compared with `main`.
- Raycast's indexer used about one CPU core during these runs.
- Why the array is slow was not measured. The likely reason is that it is built again
  for every pixel, including the far-terrain pixels that hit nothing.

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

## History

The sections below are records from October 2026. They used Tracy builds and an
older scene, so their numbers cannot be compared with new ones, and their `/tmp`
files are gone.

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

The reusable `scripts/compare_raymarch.py` (since replaced by
`compare_versions.py`) builds a current release binary and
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
