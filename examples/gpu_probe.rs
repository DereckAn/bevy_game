//! Headless renderer smoke test and short native Metal tracing target.
//! cargo run --example gpu_probe --features tracy
use bevy::{app::PluginsState, prelude::*, window::ExitCondition};
use bevy_game::debug::gpu_profiling::GpuCapabilitiesPlugin;

fn main() {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .disable::<bevy::winit::WinitPlugin>()
            .disable::<bevy::audio::AudioPlugin>(),
    )
    .add_plugins(GpuCapabilitiesPlugin)
    .add_systems(Startup, setup_scene);
    while app.plugins_state() == PluginsState::Adding {
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
    app.finish();
    app.cleanup();
    let start = std::time::Instant::now();
    let mut frames = 0;
    while start.elapsed().as_secs() < 5 {
        app.update();
        frames += 1;
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    info!(
        "GPU probe complete: {} offscreen frames (not a gameplay benchmark)",
        frames
    );
}

fn setup_scene(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    use bevy::{camera::RenderTarget, render::render_resource::TextureFormat};
    let target = images.add(Image::new_target_texture(
        128,
        128,
        TextureFormat::Rgba8UnormSrgb,
    ));
    commands.spawn((
        Camera3d::default(),
        Camera {
            target: RenderTarget::Image(target.into()),
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::default())),
        MeshMaterial3d(materials.add(StandardMaterial::default())),
        Transform::default(),
    ));
    commands.spawn((
        DirectionalLight::default(),
        Transform::from_xyz(2.0, 3.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}
