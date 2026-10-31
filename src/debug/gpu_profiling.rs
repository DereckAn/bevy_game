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
    fn build(&self, _app: &mut App) {}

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
