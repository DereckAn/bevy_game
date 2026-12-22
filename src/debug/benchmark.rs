//! Scripted rendering benchmark. This is a camera/streaming test, not a physics test.
use crate::{
    core::{GameState, WorldKind, WorldSeed},
    player::Player,
    voxel::{BaseChunk, ChunkGenerationTask, ChunkLoadQueue, ChunkMeshTask, LodChunk},
};
use bevy::{
    app::AppExit,
    camera::RenderTarget,
    prelude::*,
    render::{Render, RenderApp, RenderSystems, render_resource::{PollType, TextureFormat}, renderer::RenderDevice},
    window::Monitor,
};
use bevy_rapier3d::prelude::{RigidBody, Velocity};
use std::{
    fs::OpenOptions,
    hash::{DefaultHasher, Hasher},
    io::{BufWriter, Write},
};

#[derive(Resource)]
struct Benchmark {
    writer: BufWriter<std::fs::File>,
    started: Option<f64>,
    quiet_since: Option<f64>,
    last_phase: &'static str,
    finished: bool,
    require_focus: bool,
}

pub(super) fn install(app: &mut App) {
    if !crate::core::benchmark_active() {
        return;
    }
    let path = std::env::var_os("BEVY_BENCHMARK_CSV").expect("BEVY_BENCHMARK_CSV is required");
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .expect("benchmark CSV must be a new writable file");
    let mut writer = BufWriter::new(file);
    writeln!(writer, "elapsed_s,frame_ms,phase,x,y,z,queued,chunks").expect("benchmark CSV header");
    app.insert_resource(Benchmark {
        writer,
        started: None,
        quiet_since: None,
        last_phase: "",
        finished: false,
        require_focus: std::env::var("BEVY_BENCHMARK_REQUIRE_FOCUS").is_ok_and(|v| v == "1"),
    })
    .add_systems(Startup, start)
    .add_systems(PreUpdate, drive.after(bevy::input::InputSystems))
    .add_systems(Last, record);
    if crate::core::benchmark_offscreen() {
        app.init_resource::<OffscreenTarget>()
            .add_systems(PostUpdate, render_to_texture.before(bevy::camera::CameraUpdateSystems));
        app.sub_app_mut(RenderApp)
            .add_systems(Render, wait_for_gpu.in_set(RenderSystems::Cleanup));
    }
    info!(
        "BENCHMARK version=1 seed=1337 warmup=10s-settled timeout=300s route=idle20-walk40-turn10-return40 csv={:?}",
        path
    );
}

/// Texture that replaces the window, with the size of the usual one on this Mac.
#[derive(Resource)]
struct OffscreenTarget(Handle<Image>);

impl FromWorld for OffscreenTarget {
    fn from_world(world: &mut World) -> Self {
        let image = Image::new_target_texture(2560, 1440, TextureFormat::Bgra8UnormSrgb);
        Self(world.resource_mut::<Assets<Image>>().add(image))
    }
}

fn render_to_texture(target: Res<OffscreenTarget>, mut cameras: Query<&mut Camera, Added<Camera>>) {
    for mut camera in &mut cameras {
        camera.target = RenderTarget::Image(target.0.clone().into());
    }
}

/// Nothing is presented, so nothing else holds the CPU back: without this wait
/// frames pile up and their time leaves out the GPU.
fn wait_for_gpu(device: Res<RenderDevice>) {
    device.poll(PollType::Wait).expect("GPU wait");
}

fn start(
    mut kind: ResMut<WorldKind>,
    mut seed: ResMut<WorldSeed>,
    mut state: ResMut<NextState<GameState>>,
) {
    *kind = WorldKind::Benchmark;
    *seed = WorldSeed::TEST;
    state.set(GameState::InGame);
    info!("BENCHMARK scene={:016x}", scene_fingerprint());
}

/// Hash of the voxels around the start of the lane. The map is built by the live
/// terrain, tree and grass code: results with different values are not comparable.
fn scene_fingerprint() -> u64 {
    let mut hasher = DefaultHasher::new();
    for x in -4..=4 {
        for y in 0..=3 {
            for z in -3..=0 {
                let chunk = BaseChunk::new(IVec3::new(x, y, z), WorldSeed::TEST.0, WorldKind::Benchmark);
                for voxel in chunk.voxel_types.as_flattened().as_flattened() {
                    hasher.write_u8(*voxel as u8);
                }
            }
        }
    }
    hasher.finish()
}

// Position is an absolute function of elapsed time: frame rate cannot alter the route.
fn route(t: f64) -> (&'static str, f32, f32) {
    if t < 20.0 {
        ("idle", 0.0, 0.0)
    } else if t < 60.0 {
        ("walk", -5.0 * (t - 20.0) as f32, 0.0)
    } else if t < 70.0 {
        (
            "turn",
            -200.0,
            std::f32::consts::PI * ((t - 60.0) / 10.0) as f32,
        )
    } else if t < 110.0 {
        (
            "return",
            -200.0 + 5.0 * (t - 70.0) as f32,
            std::f32::consts::PI,
        )
    } else {
        ("complete", 0.0, std::f32::consts::PI)
    }
}

fn drive(world: &mut World) {
    if world.resource::<Benchmark>().finished {
        return;
    }
    // Ignore user input during automation; closing the window still aborts normally.
    world.resource_mut::<ButtonInput<KeyCode>>().reset_all();
    world.resource_mut::<ButtonInput<MouseButton>>().reset_all();
    let now = world.resource::<Time<Real>>().elapsed_secs_f64();
    if let Some(mut sky) = world.get_resource_mut::<crate::sky::TimeOfDay>() {
        sky.fraction = 0.32;
        sky.running = false;
    }
    if world.resource::<State<GameState>>().get() != &GameState::InGame {
        return;
    }
    let Some(entity) = world
        .query_filtered::<Entity, With<Player>>()
        .iter(world)
        .next()
    else {
        return;
    };
    let started = world.resource::<Benchmark>().started;
    if started.is_none() {
        let queue = world.resource::<ChunkLoadQueue>();
        let queued = !queue.to_load.is_empty() || !queue.to_unload.is_empty();
        let unfocused = world.resource::<Benchmark>().require_focus
            && !world
                .query_filtered::<&Window, With<bevy::window::PrimaryWindow>>()
                .iter(world)
                .any(|window| window.focused);
        let busy = unfocused
            || queued
            || world
                .query_filtered::<Entity, With<ChunkGenerationTask>>()
                .iter(world)
                .next()
                .is_some()
            || world
                .query_filtered::<Entity, With<ChunkMeshTask>>()
                .iter(world)
                .next()
                .is_some()
            || !crate::voxel::far_terrain::benchmark_far_ready(world);
        let mut benchmark = world.resource_mut::<Benchmark>();
        if busy {
            benchmark.quiet_since = None;
        } else {
            let quiet = *benchmark.quiet_since.get_or_insert(now);
            if now - quiet >= 10.0 {
                benchmark.started = Some(now);
                info!("BENCHMARK loaded_s={quiet:.1}");
            }
        }
    }
    let elapsed = world
        .resource::<Benchmark>()
        .started
        .map(|start| now - start);
    if elapsed == Some(0.0) {
        for monitor in world.query::<&Monitor>().iter(world) {
            if let Some(rate) = monitor.refresh_rate_millihertz {
                info!("BENCHMARK display_hz={:.3}", f64::from(rate) / 1000.0);
            }
        }
    }
    let (_, z, yaw) = elapsed.map(route).unwrap_or(("warmup", 0.0, 0.0));
    // Fixed body avoids gravity and collision integration perturbing the camera path.
    world
        .entity_mut(entity)
        .insert((RigidBody::Fixed, Velocity::zero()));
    let mut transform = world.get_mut::<Transform>(entity).unwrap();
    transform.translation = Vec3::new(0.0, 5.2, z);
    transform.rotation = Quat::from_rotation_y(yaw);
    for mut camera in world
        .query_filtered::<&mut Transform, (With<Camera3d>, Without<Player>)>()
        .iter_mut(world)
    {
        camera.rotation = Quat::from_rotation_x(-0.08);
    }
}

fn record(world: &mut World) {
    if world.resource::<Benchmark>().finished {
        return;
    }
    if world.resource::<Benchmark>().require_focus
        && world.resource::<Benchmark>().started.is_some()
        && !world
            .query_filtered::<&Window, With<bevy::window::PrimaryWindow>>()
            .iter(world)
            .any(|window| window.focused)
    {
        let mut benchmark = world.resource_mut::<Benchmark>();
        benchmark.writer.flush().expect("benchmark CSV flush");
        benchmark.finished = true;
        error!("BENCHMARK invalid: window lost focus during measurement");
        world.write_message(AppExit::error());
        return;
    }
    let time = world.resource::<Time<Real>>();
    let now = time.elapsed_secs_f64();
    let ms = time.delta_secs_f64() * 1000.0;
    let start = world.resource::<Benchmark>().started;
    let elapsed = start.map_or(0.0, |s| now - s);
    let phase = start.map_or("warmup", |_| route(elapsed).0);
    let timeout = now > 300.0;
    let pos = world
        .query_filtered::<&Transform, With<Player>>()
        .iter(world)
        .next()
        .map(|t| t.translation)
        .unwrap_or_default();
    // Loading depends on frame rate: without these, a change in load looks like
    // a change in rendering cost.
    let queued = world.resource::<ChunkLoadQueue>().to_load.len();
    let chunks = world
        .query_filtered::<(), Or<(With<BaseChunk>, With<LodChunk>)>>()
        .iter(world)
        .count();
    let mut benchmark = world.resource_mut::<Benchmark>();
    if phase != benchmark.last_phase {
        info!(
            "BENCHMARK phase={} elapsed_s={:.3} position={:?}",
            phase, elapsed, pos
        );
        benchmark.last_phase = phase;
    } else if ms > 0.0 {
        writeln!(
            benchmark.writer,
            "{elapsed:.6},{ms:.6},{phase},{:.4},{:.4},{:.4},{queued},{chunks}",
            pos.x, pos.y, pos.z
        )
        .expect("benchmark CSV write");
    }
    if timeout || phase == "complete" {
        benchmark.writer.flush().expect("benchmark CSV flush");
        benchmark.finished = true;
        if timeout {
            error!("BENCHMARK failed: loading/route timeout");
        } else {
            info!("BENCHMARK complete");
        }
        world.write_message(if timeout {
            AppExit::error()
        } else {
            AppExit::Success
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_measurement_rejects_lost_window_focus() {
        let path = std::env::temp_dir().join(format!("bevy-focus-test-{}.csv", std::process::id()));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        let mut app = App::new();
        app.add_message::<AppExit>();
        app.insert_resource(Benchmark {
            writer: BufWriter::new(file),
            started: Some(0.0),
            quiet_since: None,
            last_phase: "idle",
            finished: false,
            require_focus: true,
        });
        app.world_mut().spawn((
            Window {
                focused: false,
                ..default()
            },
            bevy::window::PrimaryWindow,
        ));
        record(app.world_mut());
        assert!(app.world().resource::<Benchmark>().finished);
        let exits: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<AppExit>>()
            .drain()
            .collect();
        assert_eq!(exits, vec![AppExit::error()]);
        drop(app);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn scene_fingerprint_is_the_same_on_every_call() {
        assert_eq!(scene_fingerprint(), scene_fingerprint());
    }

    #[test]
    fn route_is_continuous_and_returns_to_origin() {
        assert_eq!(route(20.0), ("walk", 0.0, 0.0));
        assert_eq!(route(60.0), ("turn", -200.0, 0.0));
        assert_eq!(route(70.0), ("return", -200.0, std::f32::consts::PI));
        assert_eq!(route(110.0).1, 0.0);
        for t in [20.0, 60.0, 70.0, 110.0] {
            assert!((route(t - 0.0001).1 - route(t).1).abs() < 0.001);
        }
    }
}
