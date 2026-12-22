# Measurement baseline — 2026-10-30

Capture: `/Users/laruina/Desktop/test.tracy`, exported using Tracy 0.14.1.
Hardware reported in capture: Apple M3 Max, Metal, 64 GiB memory.
The TEST world starts at 3.525 s; menu reentry is at 264.715 s.

| CPU zone | Calls | Mean | p95 | Maximum |
| --- | ---: | ---: | ---: | ---: |
| update_near_coverage | 16,614 | 5.875 ms | 9.382 ms | 13.100 ms |
| mark_ready_near_entities | 21,298 | 3.701 ms | 9.087 ms | 13.325 ms |

These are inclusive CPU zone durations, including possible mutex waits. The two
systems run on different threads: their durations must not be added as a frame
cost. Additional spans now separate lock acquisition, ownership construction,
mask/visibility work, and render readiness computation.

Worker chunk generation averages 1.231 ms over 61,070 calls; meshing averages
0.116 ms over 61,067 calls. Worker totals are not main-thread frame cost.
Coverage/readiness is the first CPU investigation priority based on this capture.
No optimization has been applied as part of this measurement update.

The capture contains no GPU timing events. Render schedule or `prepare_windows`
time is not a GPU duration: surface acquisition and synchronization can contribute.
GPU bottlenecks, including raycast tree shader cost, remain unmeasured. Use a Metal
GPU capture/System Trace if GPU timestamps are unavailable in the Bevy/Tracy setup.
The new instrumentation does not enable GPU timestamp queries.

Across the entire mixed capture, consecutive render-finished messages have a
median interval of 11.951 ms, p95 31.872 ms, and p99 39.643 ms. This includes menus,
loading, motion, digging, and graphics toggles, so it is not a steady gameplay
baseline. Several toggle experiments lasted less than one second. F4 changes
coverage ownership as well as LOD visibility: it does not isolate tree rendering.

## Repeatable next capture

Run from the repository root, using a fresh CSV filename each time:

```sh
BEVY_PROFILE_CSV=/tmp/bevy-profile-01.csv cargo run --release --features tracy
```

Connect Tracy and record as before. Use TEST (seed 1337), the same window pixel
size and camera route, and keep F3/F4/F5 unchanged for the baseline. Record the
commit and local diff, power mode, and whether the machine is thermally warm.
The Tracy build uses continuous updates and disables vsync; compare like builds.

1. Start in `warmup`; wait for near and far task/queue counters to settle.
2. Press F8 for `idle`; stand still facing the same forest for at least 30 seconds.
3. Press F8 for `walk`; follow a repeatable route for at least 60 seconds.
4. Press F8 for `dig`; dig in one location for at least 30 seconds.
5. Press F8 to return to `warmup`. Save the Tracy capture and CSV.

F8 labels observations only; it does not move the camera or control gameplay.
State changes generate markers and reset the reporting window but preserve the
selected label. Transition frames are omitted from CSV because their delta
belongs to the preceding state. Return the label to warmup before a new run.
The day/night simulation still advances; match time of day for graphics A/B runs.

CSV rows contain raw app-frame intervals from `Time<Real>`, not GPU durations.
Use all rows within a state/phase to calculate whole-segment percentiles; do not
average the once-per-second percentiles. Tracy messages report nearest-rank
p50/p95/p99, maximum, frames exceeding 16.67/33.33 ms, chunk/task/queue counts,
far tile counts, graphics toggles, camera position/direction, time of day, and window settings.
Per-second summaries can cover less than a full second after segment transitions.
CSV output is optional, buffered, and flushed once per report; existing files are
never overwritten. A forced kill can lose the final buffered rows. Reporting and
I/O have overhead, with a dedicated report span for inspecting it. All new hooks
are compiled only with `benchmark` (included in `tracy`); the frame-time display unit fix applies always.

Additional CPU zones cover far tile generation, column LOD construction, tree
proxy construction, and collider construction. No gameplay scheduling, caching,
LOD distances, shader behavior, or old-code removal is changed.

Review the new idle/walk/dig measurements before selecting and authorizing an
optimization. In particular compare lock-wait versus work spans, whether spikes
coincide with queue growth, and whether frame tails persist when queues are empty.

## Second capture — test2.tracy

Reviewed `/Users/laruina/Desktop/test2.tracy` with the matching
`/tmp/bevy-profile-01.csv`. TEST seed 1337, Apple M3 Max/Metal, 2560×1440
physical pixels, scale 2, AutoNoVsync. Shadows, LOD tiles, and sky remained enabled
through all three labeled phases. GPU export still contains no timing events.

Frame percentiles below use individual CSV rows grouped by InGame phase, not an
average of window percentiles. Durations are between Tracy segment markers.

| Phase | Duration | Frames | Mean | p50 | p95 | p99 | Maximum |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| idle | 29.22 s | 1,667 | 17.52 ms | 14.33 ms | 30.87 ms | 32.93 ms | 53.29 ms |
| walk | 71.36 s | 4,620 | 15.44 ms | 13.71 ms | 31.06 ms | 35.05 ms | 59.10 ms |
| dig | 133.58 s | 9,365 | 14.26 ms | 13.85 ms | 16.67 ms | 19.85 ms | 57.27 ms |

The idle position is effectively fixed but camera direction changes during the
segment. Walking and digging use different views/locations; digging also includes
streaming recovery and pauses (49 crater-operation messages). A faster mean in
one phase does not prove that activity is cheaper. The first mixed capture is not
a controlled before/after baseline for this recording.

### The important CPU finding

Mean per-call durations, grouped by Tracy segment start times:

| CPU span | Idle | Walk | Dig |
| --- | ---: | ---: | ---: |
| Coverage ownership construction | 7.297 ms | 7.016 ms | 8.316 ms |
| Coverage mask + visibility | 0.191 ms | 0.136 ms | 0.208 ms |
| Coverage lock acquisition | 0.0004 ms | 0.021 ms | 0.003 ms |
| Render readiness lock acquisition | 1.955 ms | 3.064 ms | 6.205 ms |
| Render readiness computation | 4.196 ms | 3.547 ms | 3.982 ms |

The renderer waits while the main world builds ownership under their shared
mutex. Lock acquisition spans measure elapsed acquisition time (including any
thread scheduling delay), not CPU instructions consumed spinning. These are
nested spans across overlapping threads; do not add them into a frame duration.
Ownership construction accounts for about 97% of the idle coverage system's
7.492 ms average. Mask texture work is not the main cost.

Every idle workload sample reports zero near/far queued or generating work, zero
meshing tasks, and zero pending unloads. Counts remain 22,502 BaseChunk entities,
9,448 LOD entities, and 2,500 live far tiles. Entity counts are not visible draw
calls. Expensive coverage/readiness work therefore persists after loading settles.

During walking, sampled load backlog reaches 23,715 and pending unloads 16,727.
These are outstanding queue entries, not completed jobs or proof of a memory
leak. Existing unload code processes at most 16 entries per frame. Investigate
streaming throughput and retained entities after the coverage change; do not
simply raise budgets and risk new frame spikes.

Across the entire capture, CPU construction means are small compared with
coverage: column LOD 0.0205 ms/call; tree proxy 0.00104 ms/call; far tile generation
0.4606 ms/job; chunk generation 1.1954 ms/job; chunk meshing 0.1104 ms/job; collider
construction 0.3156 ms/call. Jobs can overlap, collider spans can be nested, and
means alone do not rule out burst costs. These data do not justify making tree
proxy generation the first optimization. Shader cost is still unknown.
The profiling report/flush span averages 0.146 ms once per reporting interval,
with a 0.297 ms maximum; this does not include all instrumentation overhead.

### Recommended implementation order, awaiting authorization

1. Change coverage/readiness bookkeeping: update affected columns on chunk,
   mesh, visibility, and readiness changes; move expensive work outside the
   shared mutex and exchange coherent snapshots/results with short lock holds.
   Preserve mesh-version checks, pending GPU asset/pipeline retries, removal
   handling, and no-hole near/far transitions. Do not just skip stationary-camera
   frames: streaming, remeshing, and GPU readiness still change at rest.
2. Repeat this protocol and compare the same scene, counts, and camera direction.
   Verify reduced ownership work and render waiting, then inspect frame p95/p99.
   Do not promise an FPS increase equal to summed CPU-zone savings.
3. Review streaming backlog/retirement and obtain GPU timings separately before
   choosing further terrain/tree shader or LOD-quality changes.

There is enough CPU evidence to start the first scoped optimization when approved.
No optimization or old-code deletion was made during this review.


## Implementation of optimizations 1 and 2

Implemented after authorization, in `src/voxel/far_terrain/near_coverage.rs`.

- Column membership and ownership are cached. Component changes, membership
  changes, asset edits, and readiness results mark affected columns for update.
  The mask is rebuilt/uploaded only when ownership actually changes.
- Map membership reconciliation still scans the authoritative maps when they
  change during streaming. This is not a complete streaming optimization.
- Main/render worlds exchange batches through a short-held mailbox; ownership
  construction and render-readiness computation run outside the mutex.
- Requests are gated by an extracted frame epoch. Revision-tagged replies reject
  old mesh/material results, including in-place asset edits and world resets.
- The renderer compares exact per-view specialization snapshots, watches unique
  pipeline states and material availability, and observes mesh-resource changes.
  It skips full drawable validation when those inputs are stable. This retains
  a lightweight view-cache scan, rather than assuming readiness is permanent.
- Pending uploads, shader recompilation, view changes/removal, hidden LODs,
  remeshing, and world teardown remain covered by the readiness logic.

Tracy names used for the baseline are preserved. New
`near_coverage_membership_sync` and `near_render_revalidate` spans show when the
more expensive reconciliation/validation paths run. Expect those paths to be
infrequent in a settled idle scene; verify this in the next recording.

Validation: all 83 library tests pass with Tracy enabled, including eight new
coverage/readiness regression tests. Normal and Tracy builds are checked. A
live GPU gameplay check and measured before/after frame-time comparison remain
outstanding; no FPS improvement is claimed from unit tests.

Repeat the same TEST-world idle/walk/dig recording with a new CSV filename, e.g.
`BEVY_PROFILE_CSV=/tmp/bevy-profile-02.csv cargo run --release --features tracy`.
Compare ownership construction, render waiting, render readiness work, and
frame p95/p99 with test2. Also inspect loading/remeshing and near/far transitions
for holes. Streaming budgets, tree shaders, and unrelated old code are unchanged.

## Third capture — test3.tracy

Reviewed `/Users/laruina/Desktop/test3.tracy`. This capture explicitly logs:
`Cannot create frame CSV "/tmp/bevy-profile-02.csv": File exists (os error 17)`.
The existing CSV is from an earlier launch and was excluded. Tracy recording
and profiling messages remain usable. Use a fresh CSV filename for each launch,
including retries made before connecting Tracy.

Both recordings use TEST/1337, Metal, 2560×1440, scale 2, AutoNoVsync, with
shadows/LOD/sky enabled. Idle entity counts match exactly: 22,502 real, 9,448 LOD,
2,500 live far tiles, and all sampled queues empty. Camera directions, walking
routes, durations, and digging workloads differ, so this is not a controlled
end-to-end before/after benchmark. No GPU timing events are present.

Mean CPU durations (ms per recorded call):

| Span | test2 idle | test3 idle | test2 walk | test3 walk |
| --- | ---: | ---: | ---: | ---: |
| Ownership construction | 7.297 | 0.065 | 7.016 | 8.049 |
| Render readiness computation | 4.196 | 0.270 | 3.547 | 6.937 |
| Render lock acquisition | 1.955 | 0.0004 | 3.064 | 0.0007 |

Idle caching and lock separation work. However, the current implementation's
streaming path remains expensive: membership reconciliation runs on 5,274 of
5,330 walking coverage calls (about 99%), averaging 7.112 ms per reconciliation.
Full render validation runs 5,293 times versus 5,331 readiness calls (about 99%),
averaging 5.788 ms per validation. The cache mostly misses while streaming, and
new bookkeeping overhead makes these CPU paths more expensive in this recording.
Lock-wait savings must not be added directly to compute-time changes across
threads. It would be incorrect to declare the whole optimization a frame-time
success based on the idle CPU improvement.

For consistent frame pacing comparison, the following uses intervals between
consecutive Tracy `finished frame` messages for BOTH recordings. These are render
completion intervals, not GPU durations or raw app-frame CSV measurements.
Only intervals wholly within a labeled segment are included. The dig segment in
test3 runs to the capture's end (there is no final warmup marker).

| Segment | test2 mean | test3 mean | test2 p95 | test3 p95 | test2 p99 | test3 p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Idle | 17.53 ms | 17.43 ms | 30.87 ms | 33.74 ms | 32.93 ms | 36.99 ms |
| Walk | 15.44 ms | 17.28 ms | 31.06 ms | 35.79 ms | 35.05 ms | 41.65 ms |
| Dig | 14.26 ms | 14.57 ms | 16.67 ms | 29.13 ms | 19.86 ms | 33.18 ms |

There is no demonstrated overall smoothness improvement. Different scene views
and workloads prevent attributing every frame-time difference to the code.
The CPU traces do identify concrete remaining work within optimizations 1/2:
replace full membership reconciliation during streaming with actual membership
deltas, and limit render invalidation to affected candidates/materials/views.
Preserve the short-held mailbox and idle fast path. Profile GPU/presentation
separately to explain why removing idle CPU work did not improve idle pacing.
No code was changed during this measurement review.

## Streaming refinement and staged digging updates

Implemented after the test3 review:

- `ChunkMap` and `ColumnLods` now use a membership map with a mutation journal.
  Coverage consumes insert/remove/replace records; full membership scanning is
  reserved for initialization and world-kind changes. Read-only dereferencing
  prevents ordinary map writes from bypassing the journal.
- Reverse mesh/material indexes invalidate only their users. Render asset
  changes are captured before Bevy consumes them during GPU preparation.
- Per-view pipeline entries and compiled-material witness counts are maintained
  incrementally. A new upload dirties its own candidate; losing a material's
  last compiled witness or changing a view can invalidate the affected group.
  Pending candidates retry, and unique pipeline states are still watched for
  recompilation. A lightweight view-cache scan remains.
- Tracy messages `PROFILE near_work` now report processed totals, mean/max per
  frame, and population for `membership_records`, `ownership_columns`, and
  `render_entities`. A validation span can still run on every streaming frame:
  compare the entity counts, not just the number of span calls.

Digging previously replaced the live mesh immediately. Coverage then stopped
recognizing that mesh until render confirmation, allowing the unedited far
terrain to reappear temporarily. This is a code path that can cause the reported
flash; the particular visual symptom still needs an in-game check.

Remeshing now stages the replacement while retaining the old live mesh and water
children. The renderer checks mesh metadata, vertex/index buffer availability,
and compatibility with the current pipeline layout/key. Once approved, the main
world switches handles while retaining coverage; stale acknowledgements from
rapid repeated digs are rejected. Terrain edits and collider updates retain their
existing behavior; the visual change waits for preparation. The last-voxel case
is supported through an empty replacement mesh.

Validation: 88 library tests pass with Tracy enabled. Both normal and Tracy
compilation pass, with only the existing unused `ChunkMaterials.lod` warning.
Tests cover delta bookkeeping, targeted render invalidation, stale swap replies,
coverage continuity, and an empty replacement after removing the last voxel.
Live rendering, the reported flash, and measured performance remain to validate.

For the next capture, use a unique CSV on every launch, including retries:

```sh
BEVY_PROFILE_CSV="/tmp/bevy-profile-$(date +%Y%m%d-%H%M%S).csv" cargo run --release --features tracy
```

Repeat the F8 warmup/idle/walk/dig sequence and save `test4.tracy`. Check digging
near chunk boundaries and water, as well as rapid repeated digging. Compare
walking ownership/readiness time and the new processed-entity counters against
test3 before selecting additional optimizations.

## Fourth capture — test4.tracy

Reviewed `/Users/laruina/Desktop/test4.tracy` and its confirmed CSV,
`/tmp/bevy-profile-20261030-025437.csv`. The trace logs successful creation of that
CSV. The user pressed F8 once for each of idle, walk, and dig; these are valid
segments. TEST/1337, Metal, 2560×1440 physical pixels, scale 2, AutoNoVsync, and
shadows/LOD/sky enabled throughout. GPU timing events are still absent.

Segment boundaries in Tracy time: idle 99.049–152.445 s (53.40 s), walking
152.445–213.820 s (61.38 s), digging 213.820–326.340 s (112.52 s), then Paused.
Only InGame frames are included. Idle queues are empty in every workload sample.
Idle has 22,403 real and 9,448 LOD entities, versus 22,502 real in test3; camera
views/routes and activity durations differ. Treat end-to-end comparisons as
observations, not a strictly controlled benchmark.

### CPU results

| Mean CPU span | test3 | test4 |
| --- | ---: | ---: |
| Walking ownership construction | 8.049 ms | 0.212 ms |
| Walking render readiness work | 6.937 ms | 1.542 ms |
| Walking revalidation, per invocation | 5.788 ms | 0.026 ms |
| Idle ownership construction | 0.065 ms | 0.068 ms |
| Idle render readiness work | 0.270 ms | 1.001 ms |

The streaming changes reduced ownership work by about 97% and render readiness
work by about 78% in these captures. Walking coverage including mask/visibility
now averages 0.363 ms, with p95 0.484 ms. No full membership-sync spans occur in
idle, walking, or digging. Lock waits remain negligible.

Work-counter windows wholly contained in each segment show:

| Work per frame, weighted mean | Idle | Walk | Dig |
| --- | ---: | ---: | ---: |
| Membership records | 0 | 34.23 | 1.19 |
| Ownership columns recomputed | 0 | 50.26 | 2.33 |
| Render entities validated | 0 | 29.63 | 1.09 |

Walking tracks roughly 26,655–32,483 render candidates, but validates about 30
per frame on average (maximum 1,505 in the retained counter windows). Counter
windows crossing a segment boundary were excluded. Revalidation still runs in
most walking frames; its small workload, rather than call count, demonstrates
that targeted invalidation is working.

There is a remaining CPU tradeoff: the more detailed per-view cache monitoring
costs about 1.00 ms during idle, up from 0.27 ms in test3, despite zero full entity
validations. This is worth refining later; it is not evidence that steady-state
work has become free. Dig readiness work averages 1.787 ms with a larger tracked
population and different view.

### Frame pacing

The table uses consecutive Tracy render-finished message intervals for both
captures, since test3 lacks a matching CSV. These are frame completion intervals,
not GPU durations.

| Segment | test3 mean | test4 mean | test3 p95 | test4 p95 | test3 p99 | test4 p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Idle | 17.43 ms | 15.12 ms | 33.74 ms | 25.43 ms | 36.99 ms | 26.46 ms |
| Walk | 17.28 ms | 14.36 ms | 35.79 ms | 35.06 ms | 41.65 ms | 42.71 ms |
| Dig | 14.57 ms | 11.89 ms | 29.13 ms | 20.88 ms | 33.18 ms | 24.81 ms |

The matching raw app-frame CSV gives very similar distributions: idle
15.117/25.423/26.461 ms, walking 14.365/35.062/42.716 ms, digging
11.888/20.868/24.809 ms (mean/p95/p99). Better averages do not imply that walking
stutter is solved. Walking's maximum app-frame interval is 78.356 ms.

Digging initially overlaps streaming: the first sample reports 6,502 queued
loads; the sampled queues settle by 218.853 s, about five seconds after the dig
marker. Another short streaming burst occurs around 253–254 s, settling again
by 255.004 s. There are 34 crater-operation messages, with a long quiet period
between roughly 270 and 321 s. Thus the full dig segment mixes active digging,
streaming, and standing still; it must not be labeled continuous digging cost.

### Next measurement priority and visual result

Walking `prepare_windows` averages 7.374 ms with p95 27.146 ms and maximum
71.238 ms, while the Update schedule averages 1.789 ms with p95 2.008 ms. Idle
`prepare_windows` averages 8.785 ms. Window/surface acquisition and synchronization
are therefore the next investigation target. These timings alone cannot separate
GPU execution from presentation/backpressure or other system scheduling. Obtain
GPU/presentation measurements before choosing tree, terrain, shadow, or sky
shader changes.

The user confirmed that the digging flash is gone. Keep the staged mesh swap
and the streaming delta changes. Further optimization should target measured
remaining costs; no implementation changes were made during this capture review.

## GPU/presentation measurement setup

The native Metal profiling workflow is now in [gpu_profiling.md](gpu_profiling.md).
The M3 Max advertises encoder timestamps, but a Bevy diagnostics experiment
returned zero-duration samples and was removed. A native Instruments smoke
capture produced 4,151 nonzero GPU intervals for an offscreen probe. The next
step is a 45-second walking capture of the running game using
`scripts/capture_metal.py`; a Tracy-only recording still lacks trustworthy GPU
timings on this tested setup. No rendering optimization was applied here.


## Fifth capture — test5.tracy / interrupted Metal recording

`test5.tracy` is readable and confirms TEST seed 1337, 2560×1440,
AutoNoVsync, and successful creation of
`/tmp/bevy-profile-20261030-202323.csv`. All phases remain `warmup`, as
expected without F8. The session contains menu and pause intervals, so whole-run
averages are not comparable to the previous labeled walking segment.
Whole-trace CPU zones still show substantial drawable preparation time:
`prepare_windows` averages 6.517 ms across 9,951 calls, versus Update 1.294 ms
across 9,952 calls. These are CPU durations, not GPU execution measurements.

The Metal helper reports exit 130 after interruption during finalization.
`/private/tmp/bevy-metal-20261030-202604-15230.trace` contains 8.4 GB of raw
attachments but lacks the finalized template/metadata. Native xctrace export,
also checked outside the sandbox, fails with `Document Missing Template Error`.
The raw bundle is preserved; no GPU bottleneck conclusion can be drawn from it.

The helper now defaults to 15 seconds and explicitly warns to wait for `Saved`
after the recording time limit. The gameplay instructions use a shorter walking
capture to reduce data volume. Repeat native capture before selecting GPU or
presentation optimizations.


## Sixth capture — completed native Metal recording

Native capture `/private/tmp/bevy-metal-20261030-203308-16559.trace`
completed successfully (exit 0); total recorder time including finalization was
about 390 seconds. TOC and GPU/drawable-wait tables exported successfully.
`test6.tracy` confirms TEST seed 1337, 2560×1440, AutoNoVsync and CSV
`/tmp/bevy-profile-20261030-203247.csv`. No F8 activity segmentation was used.

Analysis filters GPU rows to bevy_game PID 16492, nesting depth 0, and groups
execution slices by channel, pass label, command buffer and encoder. Durations
below are summed execution slices per encoder, not whole-frame wall time;
vertex/fragment channels can overlap and must not be added as FPS predictions.

| Pass/channel | Encoders | Mean ms | p95 ms |
| --- | ---: | ---: | ---: |
| Main opaque / fragment | 3019 | 6.665 | 9.374 |
| Main opaque / vertex | 3023 | 1.781 | 2.099 |
| Directional shadow cascade 1 / vertex | 3021 | 1.333 | 1.488 |
| Directional shadow cascade 1 / fragment | 3021 | 0.601 | 0.677 |
| Sky / fragment | 3007 | 0.445 | 0.511 |
| Transparent / fragment | 3021 | 0.426 | 0.733 |

Game-attributed GPU events span native time 0.304–46.236 seconds. Fragment
channel interval union totals 26.167 seconds; main opaque fragment slices total
20.121 seconds. Drawable waits contain 16,992 game-attributed intervals,
25.612 seconds summed duration, p95 8.020 ms and max 34.788 ms. These are
individual wait events (potentially multiple per frame), not frame durations.
This confirms real drawable blocking but does not by itself distinguish GPU
backpressure from display scheduling for each wait.

Whole-Tracy averages: prepare_windows 6.265 ms, Update 1.468 ms, readiness
1.202 ms. These cover a different, longer window including menu/pause; do not
compare directly with native encoder averages or prior walking phases.

Next priority: isolate opaque terrain, tree and voxel contributions with a
controlled component comparison before choosing a shader change. The far-terrain
shader has a 512-step cap; that is a possible investigation target, not evidence
that all fragments execute 512 steps. Shadow cascade 1 is the next measured
candidate; sky/postprocessing are lower priorities. No GPU optimization or
quality reduction is implemented from this analysis. Native recording overhead
and unlabeled user movement limit performance comparisons.
