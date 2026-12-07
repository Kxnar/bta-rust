//! Vulkan-first BTA rendering for an offscreen texture or a native window.
pub(crate) mod arena;
mod atlas_gpu;
pub(crate) mod cull;
mod dynamic_tex;
mod entities_gpu;
pub(crate) mod extra;
mod fallback_font;
pub(crate) mod gpu;
pub(crate) mod mesh;
pub mod mesher;
mod overlay;
mod particles_gpu;
mod pipelines;
mod renderer;
mod scene;
mod sky;
pub(crate) mod ui;
mod weather_gpu;
pub use entities_gpu::Spider;
pub use extra::{
    ArmorMaterial, ColorblindMode, Dimension, ExtraEntity, LightningBolt, OrthoCamera, Particle,
    ParticleKind, PlayerModel, RenderExtraState, ScreenEffects, TileEntityKind, TileEntityRender,
    WeatherState,
};
pub(crate) use mesh::CustomVertex;
pub use mesher::MeshOptions;
pub use renderer::{BtaRenderer, FrameDetails, FrameStats, RenderFrameInput, RendererConfig};
pub use ui::{UiDrawList, UiSprite, UiTexture};

macro_rules! shader {
    ($device:expr,$name:literal) => {
        $device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some($name),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/common.wgsl"),
                    "\n",
                    include_str!(concat!("shaders/", $name, ".wgsl"))
                )
                .into(),
            ),
        })
    };
}
pub(crate) use shader;
