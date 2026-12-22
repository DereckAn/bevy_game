# Native GPU and presentation profiling on this Mac

The next measurement uses **Metal System Trace**, not another Tracy-only file.
The existing CPU Tracy hooks remain available; no shaders, quality settings,
frame latency, or presentation mode are changed by this measurement setup.

## Verified on this machine

On 2026-10-30, a headless Bevy/wgpu probe selected Apple M3 Max / Metal. The
adapter and device expose timestamp queries inside encoders, but not inside
render/compute passes. An experimental Bevy diagnostics path initialized but
returned zero-duration samples for all instrumented nodes in an offscreen scene.
That unvalidated timer path was removed; `BEVY_GPU_PROFILE=1` is not a supported
recording switch in the resulting project. Advertised feature flags alone are
not proof of accurate timing.

Instruments 27.0 has the Metal System Trace template installed. A native 8-second
launch recording of the offscreen probe completed successfully. Exporting
`metal-gpu-intervals` found 4,151 nonzero intervals attributed to `gpu_probe`.
This validates native GPU data collection, not gameplay performance or surface
presentation (the probe renders to a texture without a window).

The project now logs GPU capability flags once in Tracy builds. Existing window
metadata also includes focus and requested maximum frame latency. The requested
present mode/latency are not necessarily the platform's resolved display behavior.

## First gameplay capture: walking

1. Open Tracy if you also want the CPU timeline. Start the game from the repo:

   ```sh
   BEVY_PROFILE_CSV="/tmp/bevy-profile-$(date +%Y%m%d-%H%M%S).csv" cargo run --release --features tracy
   ```

2. Choose TEST, keep 2560×1440 and the same graphics settings, and wait for
   near/far queues and generation/meshing counts to stay at zero for 10 seconds.
   Keep the Mac plugged in with the same power mode. Avoid other heavy workloads.

3. In a **second terminal**, from this repository, start the helper:

   ```sh
   python3 scripts/capture_metal.py --seconds 5 --delay 5
   ```

   It finds a single running `bevy_game`, waits five seconds so you can restore
   focus, then invokes `xcrun xctrace record --template 'Metal System Trace'
   --attach <pid>`. Instruments startup can add a little delay. If multiple game
   processes exist, use `--pid <game-pid>` rather than guessing. macOS may show
   its normal profiling authorization prompt on first use.

4. Return to the game and walk continuously along a simple route for about
   **15 seconds**, keeping camera turns limited. Do not dig or change F3/F4/F5.
   **No F8 sequence is required for this single-activity native recording.**
   If Tracy is connected, save its concurrent CPU capture too.

5. After the time limit, wait for finalization: **do not press Ctrl-C**.
   Saving can take several minutes. Wait for the helper to print `Saved`.
   The helper prints the unique `/tmp/bevy-metal-<timestamp>-<pid>.trace` path and
   companion `.json` metadata path when recording completes. Provide those
   paths, plus the frame CSV path printed by the game. Quit normally to flush
   buffered CSV rows. Existing output files are never overwritten.

The helper's attach command was checked against installed xctrace help and its
argument/path handling was dry-run validated. The native smoke recording used
launch mode; the first gameplay capture will validate attachment to this game.

A second, separately named native capture while standing still at a fixed view
can provide an idle comparison if needed. Keep profiling modes identical when
comparing measurements. Native tracing adds overhead; use this run to attribute
GPU work and waits, not to claim an uninstrumented FPS improvement.

## What to inspect

Filter Instruments to the `bevy_game` PID. Compare GPU execution intervals,
command-buffer submission-to-execution latency, drawable acquisition/display
queue events, and CPU waits. Correlate them with Tracy `prepare_windows`,
`present_frames`, and frame-end intervals. Presentation scheduling is not the
same as GPU execution duration.

Inspect existing encoder labels such as `main_opaque_pass_3d` and shadow/compute
passes. Terrain, voxel meshes, and tree proxies can share a pass, so a costly
opaque pass alone does not identify which shader needs optimization. Shader
Timeline/counter collection is not enabled by the default template; enable
additional targeted measurements only if the initial trace justifies them.

## Developer tools

- `python3 scripts/capture_metal.py --help` lists capture options.
- `--dry-run --pid <pid>` prints a safely quoted command without creating files.
- `cargo run --offline --example gpu_probe --features tracy` renders a small
  offscreen scene for five seconds and logs capability flags; it opens no window.
- The probe needs GPU access; a restrictive sandbox may report no GPU even when
  the normal game works. Instruments also needs access to its user cache.

The native smoke artifact is `/tmp/bevy-metal-probe-20261030.trace`. The probe is
not the game world, and its durations are not useful as a performance baseline.


## Independent opaque-fragment comparisons

For automatic map selection, a clear walking lane, scripted movement, and
per-phase CSV summaries, use the [automatic benchmark](benchmark.md). The manual
procedure below remains useful for a specific TEST-world view.

Available only with `--features benchmark` (included in `tracy`), configured once at startup:

| Variable (0 or 1) | Fragment work bypassed when 1 |
| --- | --- |
| `BEVY_PROFILE_SKIP_FAR` | Far raymarched terrain |
| `BEVY_PROFILE_SKIP_TREES` | Analytic raycast tree proxies (not nearby mesh trees) |
| `BEVY_PROFILE_SKIP_VOXELS` | Palette-extension chunk pixels, including nearby vegetation baked into chunks |

Defaults are all 0. Restart to change; invalid values fail explicitly. The
`PROFILE GPU isolation` startup log records all three switches in Tracy/stdout.
Normal builds ignore these variables. Existing F3/F4/F5/F6 behavior is unchanged.

These switches specialize the selected fragment shader to discard immediately.
Draw submission, vertex work, resource residency, streaming and coverage tracking
remain active. They do not estimate the total saving from removing a subsystem.
Discard also removes depth/color occlusion, potentially increasing work behind
the surface. Chunk shadow passes are retained. Differences are diagnostic, not
additive predictions of achievable FPS gains or proof of a particular shader bug.
Do not use these deliberately incomplete images as normal gameplay modes.

First compare four runs **without native Metal recording**. Use TEST seed 1337,
the same resolution, exact camera position and direction (a repeatable spawn view
is simplest), and no movement. Wait for loading to settle before measuring.
Keep Tracy connection state and all other toggles identical. For each row below,
set the three flags explicitly; never accumulate disabled components:

| Run | FAR | TREES | VOXELS |
| --- | ---: | ---: | ---: |
| baseline | 0 | 0 | 0 |
| far | 1 | 0 | 0 |
| trees | 0 | 1 | 0 |
| voxels | 0 | 0 | 1 |

Example baseline command (change the three flag values and CSV label per row):

```sh
BEVY_PROFILE_SKIP_FAR=0 BEVY_PROFILE_SKIP_TREES=0 BEVY_PROFILE_SKIP_VOXELS=0 BEVY_PROFILE_CSV="/tmp/bevy-baseline-$(date +%Y%m%d-%H%M%S).csv" cargo run --release --features tracy
```

After settling, press F8 once to start the `idle` segment, stay still for 20
seconds, then press F8 again to end that segment and quit normally. Here F8 labels
the CSV window; it does not start a native recording. Send the four CSV paths
and matching Tracy files if connected. Repeat the baseline at the end if results
suggest thermal drift. We will request a targeted **5-second** native recording
only if these comparisons justify it; do not repeat a 45-second recording.
