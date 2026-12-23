//! Vulkan-first BTA rendering for an offscreen texture or a native window.
pub(crate) mod arena;
mod atlas_gpu;
mod aurora;
pub(crate) mod cull;
mod dynamic_tex;
pub(crate) mod effects;
mod entities_gpu;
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
pub use effects::{
    ArmorMaterial, ColorblindMode, Dimension, EntityAppearance, FrameEffects, LightningBolt,
    OrthoCamera, Particle, ParticleKind, PlayerModel, PlayerSkin, PostProcessing, ScreenEffects,
    TileEntityKind, TileEntityRender, WeatherState,
};
pub(crate) use mesh::CustomVertex;
pub use mesher::MeshOptions;
pub(crate) use renderer::FrameCtx;
pub use renderer::{
    BtaRenderer, DrawnCounts, Frame, FrameCamera, FrameStats, FrameWorld, RendererConfig,
};
pub use ui::{SlotRect, UiDrawList, UiSprite, UiTexture};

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
