//! Vulkan-first BTA rendering for an offscreen texture or a native window.
pub mod arena;
mod atlas_gpu;
pub mod cull;
pub mod gpu;
pub mod mesh;
pub mod mesher;
mod overlay;
mod pipelines;
mod renderer;
mod scene;
mod sky;
pub mod ui;
pub use gpu::{GpuContext, RenderTarget};
pub use mesh::{CustomVertex, PackedQuad};
pub use mesher::MeshOptions;
pub use renderer::{BtaRenderer, FrameStats, RenderFrameInput, RendererConfig};
pub use ui::{UiDrawList, UiTexture};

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
