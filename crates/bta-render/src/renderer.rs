use crate::{
    arena::Stream,
    atlas_gpu::AtlasGpu,
    cull::{self, Culler},
    gpu::{self, GpuContext, RenderTarget},
    mesher::MeshOptions,
    overlay,
    pipelines::Pipelines,
    scene::Scene,
    sky,
    ui::UiDrawList,
};
use anyhow::{Result, ensure};
use bta_assets::PreparedAssets;
use bta_world::{SeasonState, SectionPos, World, entities::EntityRenderState, physics::RaycastHit};
use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Mat4, Vec3};
use std::{path::Path, sync::Arc, time::Instant};
use wgpu::*;
use winit::window::Window;

#[derive(Clone, Debug)]
pub struct RendererConfig {
    pub width: u32,
    pub height: u32,
    pub force_software: bool,
    /// Distance from the eye to the closest point on a section, in blocks.
    pub view_distance: f32,
    pub mesh_threads: usize,
    pub mesh_options: MeshOptions,
    pub upload_budget_bytes: usize,
    pub gpu_culling: bool,
}
impl Default for RendererConfig {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            force_software: false,
            view_distance: 192.,
            mesh_threads: std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1)),
            mesh_options: Default::default(),
            upload_budget_bytes: 4 << 20,
            gpu_culling: true,
        }
    }
}
#[derive(Clone, Debug)]
pub struct RenderFrameInput {
    pub camera_pos: DVec3,
    pub forward: Vec3,
    pub vertical_fov_radians: f32,
    pub near: f32,
    pub season: SeasonState,
    pub partial_tick: f32,
    pub gamma: f32,
    pub underwater: bool,
    pub selection: Option<RaycastHit>,
    pub entities: Vec<EntityRenderState>,
    pub held_layer: Option<u16>,
}
impl Default for RenderFrameInput {
    fn default() -> Self {
        Self {
            camera_pos: DVec3::ZERO,
            forward: Vec3::NEG_Z,
            vertical_fov_radians: 70f32.to_radians(),
            near: 0.05,
            season: SeasonState { time: 6000 },
            partial_tick: 0.,
            gamma: 0.,
            underwater: false,
            selection: None,
            entities: vec![],
            held_layer: None,
        }
    }
}
#[derive(Clone, Debug)]
pub struct FrameStats {
    /// Headless mode waits for GPU completion. Window mode measures through presentation submission.
    pub frame_time_ms: f64,
    pub cpu_submit_ms: f64,
    pub resident_sections: usize,
    pub drawn_sections: usize,
    pub drawn_quads: u32,
    pub active_mesh_jobs: usize,
    pub gpu_name: String,
    pub using_gpu_culling: bool,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    vp: Mat4,
    inv_vp: Mat4,
    camera_distance: [f32; 4],
    fog: [f32; 4],
    sky_angle: [f32; 4],
    screen: [f32; 4],
    flags: [u32; 4],
}
struct Visible {
    slot: u32,
    distance: f32,
    faces: u8,
}
pub struct BtaRenderer {
    pub gpu: GpuContext,
    config: RendererConfig,
    assets: Arc<PreparedAssets>,
    scene: Scene,
    atlas: AtlasGpu,
    pipes: Pipelines,
    culler: Option<Culler>,
    depth: TextureView,
    globals: Buffer,
    records: Stream,
    bind: BindGroup,
    arena_generation: u64,
    ui: Stream,
    overlay: Stream,
    overlay_vertices: Vec<overlay::OverlayVertex>,
    visible: Vec<Visible>,
    visibility_camera: Option<Mat4>,
    drawn_quads: u32,
    season: SeasonState,
}
impl BtaRenderer {
    pub fn new_headless(
        assets: impl Into<Arc<PreparedAssets>>,
        config: RendererConfig,
    ) -> Result<Self> {
        let mut gpu = GpuContext::new_headless(config.force_software)?;
        gpu.resize(config.width.max(1), config.height.max(1));
        Self::new(gpu, assets.into(), config)
    }
    pub fn new_windowed(
        window: Arc<Window>,
        assets: impl Into<Arc<PreparedAssets>>,
        config: RendererConfig,
    ) -> Result<Self> {
        let gpu = GpuContext::new_for_window(window, config.force_software)?;
        Self::new(gpu, assets.into(), config)
    }
    fn new(gpu: GpuContext, assets: Arc<PreparedAssets>, config: RendererConfig) -> Result<Self> {
        ensure!(
            config.view_distance.is_finite() && config.view_distance > 0.,
            "view distance must be positive"
        );
        let d = &gpu.device;
        let scene = Scene::new(&gpu, &config)?;
        let atlas = AtlasGpu::new(d, &gpu.queue, &assets)?;
        let pipes = Pipelines::new(d, gpu.format());
        let culler = (gpu.supports_mdi && config.gpu_culling).then(|| Culler::new(d));
        let globals = gpu::buffer(
            d,
            "frame uniforms",
            size_of::<Globals>() as u64,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let records = Stream::new(d, "section records", BufferUsages::STORAGE);
        let bind = pipes.bind(d, &globals, &records.buf, &scene.quads.buffer, &atlas);
        let depth = Self::depth_buffer(&gpu);
        let ui = Stream::new(d, "UI sprites", BufferUsages::VERTEX);
        let overlay = Stream::new(d, "selection entities and hand", BufferUsages::VERTEX);
        Ok(Self {
            gpu,
            config,
            assets,
            scene,
            atlas,
            pipes,
            culler,
            depth,
            globals,
            records,
            bind,
            arena_generation: 0,
            ui,
            overlay,
            overlay_vertices: vec![],
            visible: vec![],
            visibility_camera: None,
            drawn_quads: 0,
            season: SeasonState { time: 6000 },
        })
    }
    fn depth_buffer(g: &GpuContext) -> TextureView {
        let (w, h) = g.dimensions();
        gpu::texture(
            &g.device,
            "reversed Z depth",
            gpu::extent(w, h, 1),
            TextureFormat::Depth32Float,
            TextureUsages::RENDER_ATTACHMENT,
            1,
        )
        .create_view(&Default::default())
    }
    /// Prepared block or item icon layer for UiDrawList::atlas_icon and held_layer.
    pub fn item_icon_layer(&self, item_id: u16) -> u16 {
        self.atlas.item_layers.get(&item_id).copied().unwrap_or(0)
    }
    pub fn adapter_info(&self) -> &AdapterInfo {
        self.gpu.adapter_info()
    }
    pub fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 && (width, height) != self.gpu.dimensions() {
            self.gpu.resize(width, height);
            self.depth = Self::depth_buffer(&self.gpu);
        }
    }
    /// Set before sync for same-tick seasonal meshing. render_frame also updates the season.
    pub fn set_season(&mut self, season: SeasonState) {
        self.season = season
    }
    /// Release geometry and pending jobs before switching to a different World.
    pub fn clear_world(&mut self) -> Result<()> {
        self.scene.reset()
    }
    /// Release geometry and cancel mesh jobs for sections returned by world unloading.
    pub fn evict_sections(&mut self, sections: &[SectionPos]) {
        self.scene.evict_sections(sections);
    }
    pub fn sync_world(&mut self, world: &mut World, camera_pos: DVec3) -> Result<()> {
        self.scene.sync(
            &self.gpu,
            &self.assets,
            &self.config,
            world,
            camera_pos,
            self.season,
            false,
        )
    }
    pub fn flush_all_meshes(&mut self, world: &mut World, camera_pos: DVec3) -> Result<()> {
        self.scene.sync(
            &self.gpu,
            &self.assets,
            &self.config,
            world,
            camera_pos,
            self.season,
            true,
        )
    }
    pub fn capture_offscreen_rgba(&self) -> Result<(u32, u32, Vec<u8>)> {
        self.gpu.capture_offscreen_rgba()
    }
    pub fn capture_screenshot_png(&self, path: &Path) -> Result<()> {
        self.gpu.save_offscreen_png(path)
    }
    pub fn render_frame(&mut self, f: &RenderFrameInput, ui: &UiDrawList) -> Result<FrameStats> {
        let start = Instant::now();
        self.season = f.season;
        let (view, surface) = self.gpu.acquire()?;
        let g = &self.gpu;
        let d = &g.device;
        let q = &g.queue;
        let (width, height) = g.dimensions();
        let eye = f.camera_pos.as_vec3();
        let forward = f
            .forward
            .try_normalize()
            .ok_or_else(|| anyhow::anyhow!("invalid camera direction"))?;
        ensure!(
            eye.is_finite()
                && f.near > 0.
                && f.near.is_finite()
                && (0.001..std::f32::consts::PI).contains(&f.vertical_fov_radians),
            "invalid camera projection"
        );
        let up = if forward.y.abs() > 0.9999 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let vp = Mat4::perspective_infinite_reverse_rh(
            f.vertical_fov_radians,
            width as f32 / height as f32,
            f.near,
        ) * Mat4::look_to_rh(eye, forward, up);
        let scene_changed = self.scene.rebuild();
        let changed = scene_changed && self.records.write(d, q, &self.scene.records);
        if changed || self.arena_generation != self.scene.quads.generation {
            self.bind = self.pipes.bind(
                d,
                &self.globals,
                &self.records.buf,
                &self.scene.quads.buffer,
                &self.atlas,
            );
            self.arena_generation = self.scene.quads.generation;
        }
        let n = self.scene.records.len() as u32;
        let covered = ui.opaque_background(width, height, self.atlas.background_opaque);
        if let Some(culler) = &mut self.culler {
            culler.prepare(d, &self.globals, &self.records.buf, n, changed);
        }
        let culler = self.culler.as_ref().filter(|_| g.supports_mdi && !covered);
        self.atlas.update(q, f.season, f.partial_tick, f.gamma);
        let (fog, sky) = sky::colors(f);
        let dist = self.config.view_distance;
        let globals = Globals {
            vp,
            inv_vp: vp.inverse(),
            camera_distance: eye.extend(dist).to_array(),
            fog: [
                fog[0],
                fog[1],
                fog[2],
                if f.underwater { 16. } else { dist },
            ],
            sky_angle: [
                sky[0],
                sky[1],
                sky[2],
                f.season.celestial_angle(f.partial_tick),
            ],
            screen: [
                width as f32,
                height as f32,
                (f.season.time.rem_euclid(240000) as f32 + f.partial_tick) * 0.025,
                u8::from(f.underwater) as f32,
            ],
            flags: [
                n,
                u32::from(g.supports_mdi_count),
                u32::from(g.format().is_srgb()),
                0,
            ],
        };
        q.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        self.ui.write(d, q, &ui.sprites);
        let line_count = overlay::build(
            f,
            &self.assets,
            &self.atlas.item_layers,
            &mut self.overlay_vertices,
        );
        self.overlay.write(d, q, &self.overlay_vertices);

        if scene_changed || self.visibility_camera != Some(vp) {
            let planes = cull::frustum_planes(vp);
            let mut quads = 0;
            self.visible.clear();
            for (i, (r, extra)) in self
                .scene
                .records
                .iter()
                .zip(&self.scene.ranges)
                .enumerate()
            {
                let o = Vec3::from_slice(&r.origin_blocks);
                if !cull::visible(&planes, o, eye, dist) {
                    continue;
                }
                let mut mask = 0;
                let mut count = 0;
                for (dir, &len) in r.bucket_counts.iter().enumerate() {
                    if len > 0 && cull::bucket_visible(dir, o, eye) {
                        mask |= 1 << dir;
                        count += len;
                    }
                }
                count += extra.water.len() as u32
                    + (extra.custom.len() + extra.custom_water.len()) as u32 / 6;
                if count > 0 {
                    quads += count;
                    self.visible.push(Visible {
                        slot: i as u32,
                        distance: (o + 8.).distance_squared(eye),
                        faces: mask,
                    });
                }
            }
            self.visible.sort_unstable_by(|a, b| {
                b.distance.total_cmp(&a.distance).then(a.slot.cmp(&b.slot))
            });
            self.visibility_camera = Some(vp);
            self.drawn_quads = quads;
        }
        let mut enc = d.create_command_encoder(&Default::default());
        if let Some(culler) = culler {
            culler.encode(&mut enc, n);
        }
        {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                label: Some("BTA scene and UI"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(0.),
                        store: StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.bind, &[]);
            if !covered {
                pass.set_pipeline(&self.pipes.sky);
                pass.draw(0..3, 0..1);
                pass.set_pipeline(&self.pipes.solid);
                if let Some(culler) = culler.filter(|_| n > 0) {
                    if g.supports_mdi_count {
                        pass.multi_draw_indirect_count(
                            &culler.args.buf,
                            0,
                            &culler.count,
                            0,
                            n * 7,
                        );
                    } else {
                        pass.multi_draw_indirect(&culler.args.buf, 0, n * 7);
                    }
                } else {
                    for v in &self.visible {
                        let r = &self.scene.records[v.slot as usize];
                        for dir in 0..7 {
                            if v.faces & (1 << dir) != 0 {
                                let first = r.bucket_offsets[dir] * 6;
                                pass.draw(
                                    first..first + r.bucket_counts[dir] * 6,
                                    v.slot..v.slot + 1,
                                );
                            }
                        }
                    }
                }
                pass.set_pipeline(&self.pipes.custom);
                pass.set_vertex_buffer(0, self.scene.custom.buffer.slice(..));
                for v in &self.visible {
                    let range = &self.scene.ranges[v.slot as usize].custom;
                    if !range.is_empty() {
                        pass.draw(range.clone(), v.slot..v.slot + 1);
                    }
                }
                let overlay_end = self.overlay_vertices.len() as u32;
                let held_start = overlay_end - if f.held_layer.is_some() { 36 } else { 0 };
                if held_start > 0 {
                    pass.set_vertex_buffer(0, self.overlay.buf.slice(..));
                    if line_count > 0 {
                        pass.set_pipeline(&self.pipes.lines);
                        pass.draw(0..line_count, 0..1);
                    }
                    if held_start > line_count {
                        pass.set_pipeline(&self.pipes.boxes);
                        pass.draw(line_count..held_start, 0..1);
                    }
                }
                pass.set_vertex_buffer(0, self.scene.custom.buffer.slice(..));
                for v in &self.visible {
                    let extra = &self.scene.ranges[v.slot as usize];
                    if !extra.water.is_empty() {
                        pass.set_pipeline(&self.pipes.water);
                        pass.draw(
                            extra.water.start * 6..extra.water.end * 6,
                            v.slot..v.slot + 1,
                        );
                    }
                    if !extra.custom_water.is_empty() {
                        pass.set_pipeline(&self.pipes.custom_water);
                        pass.draw(extra.custom_water.clone(), v.slot..v.slot + 1);
                    }
                }
                if held_start < overlay_end {
                    pass.set_pipeline(&self.pipes.boxes);
                    pass.set_vertex_buffer(0, self.overlay.buf.slice(..));
                    pass.draw(held_start..overlay_end, 0..1);
                }
            }
            if !ui.sprites.is_empty() {
                pass.set_pipeline(&self.pipes.ui);
                pass.set_vertex_buffer(0, self.ui.buf.slice(..));
                pass.draw(0..6, 0..ui.sprites.len() as u32);
            }
        }
        q.submit([enc.finish()]);
        let submit = start.elapsed().as_secs_f64() * 1e3;
        if let Some(s) = surface {
            q.present(s);
        } else if matches!(g.target, RenderTarget::Offscreen { .. }) {
            d.poll(PollType::wait_indefinitely())?;
        }
        Ok(FrameStats {
            frame_time_ms: start.elapsed().as_secs_f64() * 1e3,
            cpu_submit_ms: submit,
            resident_sections: n as usize,
            drawn_sections: if covered { 0 } else { self.visible.len() },
            drawn_quads: if covered { 0 } else { self.drawn_quads },
            active_mesh_jobs: self.scene.active(),
            gpu_name: g.adapter_info().name.clone(),
            using_gpu_culling: culler.is_some(),
        })
    }
}
