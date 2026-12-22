//! Record device capabilities without assuming advertised timestamps are valid.
use bevy::{
    prelude::*,
    render::{
        RenderApp,
        renderer::{RenderAdapter, RenderAdapterInfo, RenderDevice},
        settings::WgpuFeatures,
    },
};

pub struct GpuCapabilitiesPlugin;

impl Plugin for GpuCapabilitiesPlugin {
    fn build(&self, _app: &mut App) {
        let omitted = omissions();
        info!(
            "PROFILE GPU isolation: far_terrain={} raycast_trees={} voxel_pixels={} (true=fragment bypass; restart to change)",
            omitted[0], omitted[1], omitted[2]
        );
    }

    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app(RenderApp) else {
            return;
        };
        let adapter = render_app.world().resource::<RenderAdapter>();
        let info = render_app.world().resource::<RenderAdapterInfo>();
        let device = render_app.world().resource::<RenderDevice>();
        let supported = adapter.features();
        let enabled = device.features();
        info!(
            "PROFILE GPU capabilities: adapter={} backend={:?} timestamp_supported={} encoder_supported={} pass_supported={} timestamp_enabled={} encoder_enabled={} pass_enabled={}",
            info.name,
            info.backend,
            supported.contains(WgpuFeatures::TIMESTAMP_QUERY),
            supported.contains(WgpuFeatures::TIMESTAMP_QUERY_INSIDE_ENCODERS),
            supported.contains(WgpuFeatures::TIMESTAMP_QUERY_INSIDE_PASSES),
            enabled.contains(WgpuFeatures::TIMESTAMP_QUERY),
            enabled.contains(WgpuFeatures::TIMESTAMP_QUERY_INSIDE_ENCODERS),
            enabled.contains(WgpuFeatures::TIMESTAMP_QUERY_INSIDE_PASSES)
        );
    }
}

// Immutable for the process lifetime: pipeline specialization keys stay valid.
fn omissions() -> &'static [bool; 3] {
    static FLAGS: std::sync::OnceLock<[bool; 3]> = std::sync::OnceLock::new();
    FLAGS.get_or_init(|| {
        [
            "BEVY_PROFILE_SKIP_FAR",
            "BEVY_PROFILE_SKIP_TREES",
            "BEVY_PROFILE_SKIP_VOXELS",
        ]
        .map(|name| match std::env::var(name) {
            Err(std::env::VarError::NotPresent) => false,
            Ok(value) if value == "0" => false,
            Ok(value) if value == "1" => true,
            _ => panic!("{name} must be 0 or 1"),
        })
    })
}

pub(crate) enum FragmentCategory {
    FarTerrain,
    RaycastTrees,
    Voxels,
}

pub(crate) fn isolate_fragment(
    descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
    category: FragmentCategory,
) {
    if omissions()[category as usize] {
        if let Some(fragment) = descriptor.fragment.as_mut() {
            fragment.shader_defs.push("PROFILE_SKIP_FRAGMENT".into());
        }
    }
}
