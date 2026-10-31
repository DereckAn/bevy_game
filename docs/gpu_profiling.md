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
   python3 scripts/capture_metal.py --seconds 15 --delay 5
   ```

   It finds a single running `bevy_game`, waits five seconds so you can restore
   focus, then invokes `xcrun xctrace record --template 'Metal System Trace'
   --attach <pid>`. Instruments startup can add a little delay. If multiple game
   processes exist, use `--pid <game-pid>` rather than guessing. macOS may show
   its normal profiling authorization prompt on first use.

4. Return to the game and walk continuously along a simple route for about
   **25 seconds**, keeping camera turns limited. Do not dig or change F3/F4/F5.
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
