use anyhow::{Context, Result, bail, ensure};
use std::{path::Path, sync::Arc};
use wgpu::*;
use winit::window::Window;

pub(crate) enum RenderTarget {
    Surface(Surface<'static>, SurfaceConfiguration),
    Offscreen {
        texture: Texture,
        view: TextureView,
        width: u32,
        height: u32,
        format: TextureFormat,
    },
}

pub struct GpuContext {
    pub(crate) device: Device,
    pub(crate) queue: Queue,
    pub(crate) target: RenderTarget,
    pub supports_mdi: bool,
    pub supports_mdi_count: bool,
    info: AdapterInfo,
    unlocked_present_mode: PresentMode,
    window: Option<(Instance, Arc<Window>)>,
}
impl GpuContext {
    pub(crate) fn new_headless(force_software: bool) -> Result<Self> {
        Self::new(None, force_software)
    }
    pub(crate) fn new_for_window(window: Arc<Window>, force_software: bool) -> Result<Self> {
        Self::new(Some(window), force_software)
    }
    fn new(window: Option<Arc<Window>>, software: bool) -> Result<Self> {
        for backends in [Backends::VULKAN, Backends::PRIMARY] {
            if !Instance::enabled_backend_features().intersects(backends) {
                continue;
            }
            let instance = Instance::new(InstanceDescriptor {
                backends,
                ..InstanceDescriptor::new_without_display_handle()
            });
            let adapters = pollster::block_on(instance.enumerate_adapters(backends));
            if adapters.is_empty() {
                continue;
            }
            let surface = match window
                .as_ref()
                .map(|w| instance.create_surface(w.clone()))
                .transpose()
            {
                Ok(surface) => surface,
                Err(_) if backends == Backends::VULKAN => continue,
                Err(e) => return Err(e.into()),
            };
            let adapter = adapters
                .into_iter()
                .filter(|a| surface.as_ref().is_none_or(|s| a.is_surface_supported(s)))
                .filter(|a| !software || a.get_info().device_type == DeviceType::Cpu)
                .min_by_key(|a| match a.get_info().device_type {
                    DeviceType::DiscreteGpu => 0,
                    DeviceType::IntegratedGpu => 1,
                    DeviceType::Cpu => 3,
                    _ => 2,
                });
            let Some(adapter) = adapter else { continue };
            let info = adapter.get_info();
            let features = adapter.features()
                & (Features::MULTI_DRAW_INDIRECT_COUNT
                    | Features::INDIRECT_FIRST_INSTANCE
                    | Features::TEXTURE_BINDING_ARRAY);
            let supports_mdi = adapter
                .get_downlevel_capabilities()
                .flags
                .contains(DownlevelFlags::INDIRECT_EXECUTION)
                && features.contains(Features::INDIRECT_FIRST_INSTANCE);
            let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
                label: Some("BTA renderer"),
                required_features: features,
                required_limits: adapter.limits(),
                ..Default::default()
            }))?;
            let mut unlocked_present_mode = PresentMode::Fifo;
            let target = if let (Some(surface), Some(w)) = (surface, &window) {
                let s = w.inner_size();
                let mut config = surface
                    .get_default_config(&adapter, s.width.max(1), s.height.max(1))
                    .context("incompatible window surface")?;
                // Terrain, lightmap and UI are authored in display color space.
                let capabilities = surface.get_capabilities(&adapter);
                unlocked_present_mode = [PresentMode::Immediate, PresentMode::Mailbox]
                    .into_iter()
                    .find(|m| capabilities.present_modes.contains(m))
                    .unwrap_or(PresentMode::Fifo);
                // Prefer an SDR 8-bit surface. A float surface can be interpreted as
                // linear by the compositor and encode our display-space colors again.
                if let Some(f) = [
                    TextureFormat::Bgra8Unorm,
                    TextureFormat::Rgba8Unorm,
                    TextureFormat::Bgra8UnormSrgb,
                    TextureFormat::Rgba8UnormSrgb,
                ]
                .into_iter()
                .find(|f| capabilities.formats.contains(f))
                {
                    config.format = f;
                }
                surface.configure(&device, &config);
                RenderTarget::Surface(surface, config)
            } else {
                offscreen(&device, 1, 1)
            };
            return Ok(Self {
                device,
                queue,
                target,
                info,
                unlocked_present_mode,
                window: window.map(|w| (instance, w)),
                supports_mdi,
                supports_mdi_count: supports_mdi
                    && features.contains(Features::MULTI_DRAW_INDIRECT_COUNT),
            });
        }
        bail!("no compatible graphics adapter (force_software={software})")
    }
    pub(crate) fn set_vsync(&mut self, vsync: bool) {
        if let RenderTarget::Surface(surface, config) = &mut self.target {
            let mode = if vsync {
                PresentMode::Fifo
            } else {
                self.unlocked_present_mode
            };
            if mode != config.present_mode {
                config.present_mode = mode;
                surface.configure(&self.device, config);
            }
        }
    }
    pub(crate) fn adapter_info(&self) -> &AdapterInfo {
        &self.info
    }
    pub fn dimensions(&self) -> (u32, u32) {
        match &self.target {
            RenderTarget::Surface(_, c) => (c.width, c.height),
            RenderTarget::Offscreen { width, height, .. } => (*width, *height),
        }
    }
    pub(crate) fn format(&self) -> TextureFormat {
        match &self.target {
            RenderTarget::Surface(_, c) => c.format,
            RenderTarget::Offscreen { format, .. } => *format,
        }
    }
    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        match &mut self.target {
            RenderTarget::Surface(s, c) => {
                c.width = width;
                c.height = height;
                s.configure(&self.device, c);
            }
            RenderTarget::Offscreen { .. } => self.target = offscreen(&self.device, width, height),
        }
    }
    pub(crate) fn acquire(&mut self) -> Result<(TextureView, Option<SurfaceTexture>)> {
        match &mut self.target {
            RenderTarget::Offscreen { view, .. } => Ok((view.clone(), None)),
            RenderTarget::Surface(s, c) => {
                let mut image = s.get_current_texture();
                if matches!(image, CurrentSurfaceTexture::Lost) {
                    let (instance, window) = self
                        .window
                        .as_ref()
                        .context("missing window for lost surface")?;
                    *s = instance.create_surface(window.clone())?;
                }
                if matches!(
                    image,
                    CurrentSurfaceTexture::Outdated | CurrentSurfaceTexture::Lost
                ) {
                    s.configure(&self.device, c);
                    image = s.get_current_texture();
                }
                match image {
                    CurrentSurfaceTexture::Success(t) | CurrentSurfaceTexture::Suboptimal(t) => {
                        Ok((t.texture.create_view(&Default::default()), Some(t)))
                    }
                    other => bail!("window frame acquisition: {other:?}"),
                }
            }
        }
    }
    pub(crate) fn capture_offscreen_rgba(&self) -> Result<(u32, u32, Vec<u8>)> {
        let RenderTarget::Offscreen {
            texture,
            width,
            height,
            ..
        } = &self.target
        else {
            bail!("capture requires an offscreen render target")
        };
        let row = width * 4;
        let pitch = row.next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let staging = buffer(
            &self.device,
            "screenshot",
            u64::from(pitch) * u64::from(*height),
            BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &staging,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        staging.slice(..).map_async(MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(PollType::wait_indefinitely())?;
        rx.recv()??;
        let data = staging.slice(..).get_mapped_range()?;
        let mut rgba = Vec::with_capacity(row as usize * *height as usize);
        for line in data.chunks_exact(pitch as usize) {
            rgba.extend_from_slice(&line[..row as usize]);
        }
        drop(data);
        staging.unmap();
        ensure!(
            rgba.len() == row as usize * *height as usize,
            "incomplete screenshot"
        );
        Ok((*width, *height, rgba))
    }
    pub(crate) fn save_offscreen_png(&self, path: &Path) -> Result<()> {
        let (w, h, rgba) = self.capture_offscreen_rgba()?;
        image::save_buffer_with_format(
            path,
            &rgba,
            w,
            h,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )?;
        Ok(())
    }
}
pub(crate) fn texture(
    d: &Device,
    label: &str,
    size: Extent3d,
    format: TextureFormat,
    usage: TextureUsages,
    mips: u32,
) -> Texture {
    d.create_texture(&TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: mips,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}
pub(crate) fn extent(w: u32, h: u32, layers: u32) -> Extent3d {
    Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: layers,
    }
}
fn offscreen(d: &Device, width: u32, height: u32) -> RenderTarget {
    let format = TextureFormat::Rgba8Unorm;
    let texture = texture(
        d,
        "offscreen",
        extent(width, height, 1),
        format,
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        1,
    );
    let view = texture.create_view(&Default::default());
    RenderTarget::Offscreen {
        texture,
        view,
        width,
        height,
        format,
    }
}
pub(crate) fn buffer(d: &Device, label: &str, size: u64, usage: BufferUsages) -> Buffer {
    d.create_buffer(&BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    })
}
