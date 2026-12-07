//! Vulkan-first BTA rendering for an offscreen texture or a native window.
pub mod arena;
mod atlas_gpu;
pub mod cull;
mod dynamic_tex;
mod entities_gpu;
pub mod extra;
mod fallback_font;
pub mod gpu;
pub mod mesh;
pub mod mesher;
mod overlay;
mod particles_gpu;
mod pipelines;
mod renderer;
mod scene;
mod sky;
pub mod ui;
mod weather_gpu;
pub use entities_gpu::Spider;
pub use extra::{
    ArmorMaterial, ColorblindMode, Dimension, ExtraEntity, LightningBolt, OrthoCamera, Particle,
    ParticleKind, PlayerModel, RenderExtraState, ScreenEffects, TileEntityKind, TileEntityRender,
    WeatherState,
};
pub use gpu::{GpuContext, RenderTarget};
pub use mesh::{CustomVertex, PackedQuad};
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
