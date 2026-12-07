use crate::{
    arena::Stream,
    atlas_gpu::AtlasGpu,
    cull::{self, Culler},
    dynamic_tex::DynamicTextures,
    entities_gpu::{Group, PreviewSpec, SkinSet},
    extra::{Dimension, RenderExtraState},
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
    pub smooth_lighting: bool,
    pub colorized_lightmap: bool,
    pub vsync: bool,
    /// Overrides the per-frame projection when supplied.
    pub vertical_fov_radians: Option<f32>,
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
            smooth_lighting: true,
            colorized_lightmap: false,
            vsync: false,
            vertical_fov_radians: None,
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
            season: SeasonState::new(6000),
            partial_tick: 0.,
            gamma: 0.,
            underwater: false,
            selection: None,
            entities: vec![],
            held_layer: None,
        }
    }
}
/// Optional per-frame data for callers which have a simulation. Coordinates in
/// selected_bounds are block-local [min_x, min_y, min_z, max_x, max_y, max_z].
#[derive(Clone)]
pub struct FrameDetails<'a> {
    pub atmosphere: Option<bta_world::AtmosphereState>,
    pub swing_progress: f32,
    pub equip_progress: f32,
    pub walk_dist: f32,
    pub bob_velocity: f32,
    pub held_item_id: Option<u16>,
    pub held_item_meta: u8,
    pub selected_bounds: Option<[f32; 6]>,
    pub hostiles: Vec<bta_world::entities::EntityRenderState<bta_world::entities::HostileKind>>,
    pub spiders: Vec<EntityRenderState<crate::Spider>>,
    pub world: Option<&'a World>,
    pub show_hand: bool,
}
impl Default for FrameDetails<'_> {
    fn default() -> Self {
        Self {
            atmosphere: None,
            swing_progress: 0.,
            equip_progress: 1.,
            walk_dist: 0.,
            bob_velocity: 0.,
            held_item_id: None,
            held_item_meta: 0,
            selected_bounds: None,
            hostiles: Vec::new(),
            spiders: Vec::new(),
            world: None,
            show_hand: true,
        }
    }
}
impl<'a> FrameDetails<'a> {
    /// Sample the state that accompanies a game camera for a partial simulation tick.
    pub fn from_sim(
        sim: &'a bta_world::Sim,
        render_distance_chunks: u32,
        partial_tick: f32,
    ) -> Self {
        let p = &sim.player;
        let t = partial_tick.clamp(0., 1.);
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        let swing = (p.swing_progress - p.prev_swing_progress).rem_euclid(1.);
        let held = sim.inventory.held();
        let selected_bounds = sim.target().map(|hit| {
            let p = hit.pos;
            let b =
                bta_world::physics::bounds_at(&sim.world, p, sim.world.block(p), sim.world.meta(p))
                    .offset(-f64::from(p.x), -f64::from(p.y), -f64::from(p.z));
            [b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z].map(|v| v as f32)
        });
        Self {
            atmosphere: Some(sim.atmosphere(render_distance_chunks)),
            walk_dist: lerp(p.prev_walk_dist, p.walk_dist),
            bob_velocity: lerp(p.prev_bob_velocity, p.bob_velocity),
            swing_progress: (p.prev_swing_progress + t * swing).fract(),
            equip_progress: lerp(p.prev_equip_progress, p.equip_progress),
            held_item_id: held.map(|s| s.id),
            held_item_meta: held.map_or(0, |s| s.meta as u8),
            selected_bounds,
            hostiles: sim.entities.interpolated_hostiles(t).collect(),
            spiders: Vec::new(),
            world: Some(&sim.world),
            show_hand: true,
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
    sunrise: [f32; 4],
    clouds: [f32; 4],
    projection: Mat4,
    /// x: sun/moon alpha (rain), y: fog mode (0 linear, 1 water, 2 lava, 3 Nether linear),
    /// z: precipitation strength (cloud greying), w: unscaled view distance (cloud fade).
    effects: [f32; 4],
    /// x: display gamma exponent (1.5 - GAMMA), y: colorblind mode (0..4),
    /// z: ortho camera flag (1.0 in Photo Mode), w: rainbow alpha (0..1).
    post: [f32; 4],
}
#[derive(Clone, Copy)]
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
    sky: sky::SkyGeometry,
    models: crate::entities_gpu::Models,
    culler: Option<Culler>,
    depth: TextureView,
    display_target: Option<(TextureView, BindGroup)>,
    globals: Buffer,
    records: Stream,
    bind: BindGroup,
    arena_generation: u64,
    ui: Stream,
    sprites: Vec<crate::ui::Sprite>,
    overlay: Stream,
    items: overlay::ItemMeshes,
    overlay_vertices: Vec<overlay::OverlayVertex>,
    visible: Vec<Visible>,
    visible_extra: Vec<Visible>,
    visibility_camera: Option<Mat4>,
    visibility_gpu_cull: bool,
    drawn_sections: usize,
    drawn_quads: u32,
    season: SeasonState,
    extra: RenderExtraState,
    dynamic: DynamicTextures,
    explicit_tick: Option<u64>,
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
    fn new(
        mut gpu: GpuContext,
        assets: Arc<PreparedAssets>,
        config: RendererConfig,
    ) -> Result<Self> {
        ensure!(
            config.view_distance.is_finite() && config.view_distance > 0.,
            "view distance must be positive"
        );
        gpu.set_vsync(config.vsync);
        let d = &gpu.device;
        let scene = Scene::new(&gpu, &config)?;
        let skins = SkinSet::load(&assets);
        let atlas = AtlasGpu::new(d, &gpu.queue, &assets, &skins)?;
        let dynamic = DynamicTextures::new(&assets.atlas);
        let pipes = Pipelines::new(d, gpu.format());
        let culler = (gpu.supports_mdi && config.gpu_culling).then(|| Culler::new(d));
        let globals = gpu::buffer(
            d,
            "frame uniforms",
            size_of::<Globals>() as u64,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let records = Stream::new(d, "section records", BufferUsages::STORAGE);
        let models = crate::entities_gpu::Models::new(d, &gpu.queue, &assets.entity_geo, &skins);
        let bind = pipes.bind(
            d,
            &globals,
            &records.buf,
            &scene.quads.buffer,
            &atlas,
            &models.poses.buf,
        );
        let depth = Self::depth_buffer(&gpu);
        let ui = Stream::new(d, "UI sprites", BufferUsages::VERTEX);
        let overlay = Stream::new(d, "selection entities and hand", BufferUsages::VERTEX);
        let sky = sky::SkyGeometry::new(d, &gpu.queue, &assets);
        let items = overlay::ItemMeshes::new(&assets);
        Ok(Self {
            items,
            sky,
            models,
            gpu,
            config,
            assets,
            scene,
            atlas,
            pipes,
            culler,
            depth,
            display_target: None,
            globals,
            records,
            bind,
            arena_generation: 0,
            ui,
            sprites: vec![],
            overlay,
            overlay_vertices: vec![],
            visible: vec![],
            visible_extra: vec![],
            visibility_camera: None,
            visibility_gpu_cull: false,
            drawn_sections: 0,
            drawn_quads: 0,
            season: SeasonState::new(6000),
            extra: RenderExtraState::default(),
            dynamic,
            explicit_tick: None,
        })
    }
    /// Optional effects, entities and environment beyond [`FrameDetails`].
    pub fn set_extra_state(&mut self, extra: RenderExtraState) {
        self.extra = extra;
    }
    pub fn extra_state(&self) -> &RenderExtraState {
        &self.extra
    }
    /// Advance water, lava, fire, portal and `.mcmeta` animations to an absolute
    /// game tick. Without a call the renderer follows `season.time`.
    pub fn tick_animations(&mut self, ticks: u64) {
        self.explicit_tick = Some(ticks);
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
    /// Icon layer for a specific stack: the creative catalog's per-metadata sprite
    /// (`ItemDye` colours...) when it differs, else [`Self::item_icon_layer`].
    pub fn item_stack_icon_layer(&self, item_id: u16, meta: i16) -> u16 {
        self.atlas
            .stack_layers
            .get(&(item_id, meta))
            .copied()
            .unwrap_or_else(|| self.item_icon_layer(item_id))
    }
    pub fn update_config(&mut self, cfg: RendererConfig) {
        self.gpu.set_vsync(cfg.vsync);
        if cfg.mesh_options.greedy_meshing != self.config.mesh_options.greedy_meshing
            || cfg.smooth_lighting != self.config.smooth_lighting
        {
            self.scene.invalidate_meshes();
        }
        if cfg.gpu_culling != self.config.gpu_culling {
            self.culler =
                (self.gpu.supports_mdi && cfg.gpu_culling).then(|| Culler::new(&self.gpu.device));
        }
        self.visibility_camera = None;
        self.config = cfg;
    }
    pub fn set_title_backdrop(&mut self, index: usize) -> Result<()> {
        let image = self.assets.gui_sprites.load_title_background(index)?;
        self.atlas.backdrop = crate::atlas_gpu::image_view(
            &self.gpu.device,
            &self.gpu.queue,
            "title backdrop",
            &image,
        );
        self.bind = self.pipes.bind(
            &self.gpu.device,
            &self.globals,
            &self.records.buf,
            &self.scene.quads.buffer,
            &self.atlas,
            &self.models.poses.buf,
        );
        Ok(())
    }
    pub fn measure_text(&self, text: &str, scale: f32) -> f32 {
        crate::ui::measure_text(&self.assets.font, text, scale)
    }
    pub fn adapter_info(&self) -> &AdapterInfo {
        self.gpu.adapter_info()
    }
    pub fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 && (width, height) != self.gpu.dimensions() {
            self.gpu.resize(width, height);
            self.depth = Self::depth_buffer(&self.gpu);
            self.display_target = None;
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
        self.render_frame_with_details(
            f,
            &FrameDetails {
                show_hand: f.held_layer.is_some(),
                ..Default::default()
            },
            ui,
        )
    }
    pub fn render_frame_with_details(
        &mut self,
        f: &RenderFrameInput,
        details: &FrameDetails<'_>,
        ui: &UiDrawList,
    ) -> Result<FrameStats> {
        let start = Instant::now();
        self.season = f.season;
        let (view, surface) = self.gpu.acquire()?;
        let (width, height) = self.gpu.dimensions();
        let eye = f.camera_pos.as_vec3();
        let forward = f
            .forward
            .try_normalize()
            .ok_or_else(|| anyhow::anyhow!("invalid camera direction"))?;
        let fov = self
            .config
            .vertical_fov_radians
            .unwrap_or(f.vertical_fov_radians);
        ensure!(
            eye.is_finite()
                && f.near > 0.
                && f.near.is_finite()
                && (0.001..std::f32::consts::PI).contains(&fov),
            "invalid camera projection"
        );
        let up = if forward.y.abs() > 0.9999 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let aspect = width as f32 / height as f32;
        let ortho = self.extra.photo_ortho;
        let projection = match ortho {
            Some(o) => {
                let hh = o.half_height.max(1.0);
                let hw = hh * aspect;
                let depth = (self.config.view_distance * 2.0).max(512.0);
                // Reversed-Z orthographic projection for BTA ScreenPhotoMode (near=-2F, far=+2F).
                Mat4::orthographic_rh(-hw, hw, -hh, hh, depth, -depth)
            }
            None => Mat4::perspective_infinite_reverse_rh(fov, aspect, f.near),
        };
        // Java WorldRenderer.renderHand(float): hand always renders with fixed 70° FOV
        // (60° underwater, scaled only by zoom), independent of the world FOV setting.
        let hand_fov_deg = ((70.0_f32 - if f.underwater { 10.0 } else { 0.0 })
            * self.extra.hand_fov_scale.clamp(0.1, 2.0))
        .clamp(10.0, 110.0);
        let hand_projection =
            Mat4::perspective_infinite_reverse_rh(hand_fov_deg.to_radians(), aspect, 0.05);
        let mut view_m = Mat4::look_to_rh(eye, forward, up);
        let hurt = self.extra.screen.hurt.clamp(0., 1.);
        if hurt > 0. {
            // EntityRenderer.hurtCameraEffect: roll toward the attacker.
            let tilt = (hurt.powi(4) * std::f32::consts::PI).sin() * 14.;
            let yaw = self.extra.screen.hurt_yaw.to_radians();
            view_m = Mat4::from_rotation_y(-yaw)
                * Mat4::from_rotation_z(-tilt.to_radians())
                * Mat4::from_rotation_y(yaw)
                * view_m;
        }
        let vp = projection * view_m;
        self.dynamic
            .set_nether(self.extra.dimension == Dimension::Nether);
        let tick = self
            .explicit_tick
            .or(self.extra.animation_tick)
            .unwrap_or(f.season.time.max(0) as u64);
        self.dynamic.advance_to(tick);
        for (layer, rgba) in self.dynamic.take_dirty() {
            self.atlas.upload_layer(&self.gpu.queue, layer, &rgba);
        }
        let g = &self.gpu;
        let d = &g.device;
        let q = &g.queue;
        let previews: Vec<PreviewSpec> = ui.previews().collect();
        let scene_changed = self.scene.rebuild(eye);
        let changed = scene_changed && self.records.write(d, q, &self.scene.records);
        let covered = ui.opaque_background(width, height, self.atlas.background_opaque);
        let sample_light = |p: Vec3| {
            let [x, y, z] = p.floor().as_ivec3().to_array();
            let pos = bta_world::BlockPos { x, y, z };
            details.world.map_or_else(
                || self.scene.packed_light(pos),
                |world| world.packed_light(pos),
            )
        };
        let poses_changed = (!covered || !previews.is_empty())
            && self.models.prepare(
                d,
                q,
                &self.assets.entity_geo,
                f,
                details,
                &self.extra,
                &previews,
                &sample_light,
            );
        if poses_changed || changed || self.arena_generation != self.scene.quads.generation {
            self.bind = self.pipes.bind(
                d,
                &self.globals,
                &self.records.buf,
                &self.scene.quads.buffer,
                &self.atlas,
                &self.models.poses.buf,
            );
            self.arena_generation = self.scene.quads.generation;
        }
        let n = self.scene.records.len() as u32;

        let culler_rebuilt = self
            .culler
            .as_mut()
            .is_some_and(|c| c.prepare(d, &self.globals, &self.records.buf, n, changed));
        let culler = self.culler.as_ref().filter(|_| g.supports_mdi && !covered);
        let lightmap_k = self
            .extra
            .brightness_setting
            .map_or(f.gamma, |b| b.clamp(0.0, 1.0) - 0.5);
        let min_light = if self.extra.dimension == Dimension::Nether {
            0.15
        } else {
            0.05
        };
        self.atlas.update(
            q,
            f.season,
            f.partial_tick,
            lightmap_k,
            self.config.colorized_lightmap,
            self.extra.sky_darkness,
            min_light,
        );
        let sky_darkness = self
            .extra
            .sky_darkness
            .unwrap_or_else(|| f.season.sky_darkness(f.partial_tick));

        let dist = self.config.view_distance;
        let camera_light = |p: Vec3| {
            let [x, y, z] = p.floor().as_ivec3().to_array();
            let pos = bta_world::BlockPos { x, y, z };
            match details.world {
                Some(w) if w.height(x, z).is_some() => w.packed_light(pos),
                Some(_) => 0xf0,
                None => self.scene.camera_light(pos),
            }
        };
        let world_at = |x: i32, z: i32| details.world.and_then(|w| w.temperature_at(x, z));
        let (ex, ez) = (eye.x.floor() as i32, eye.z.floor() as i32);
        let temperature = world_at(ex, ez);
        let nether_fog_rgb = self.assets.colormaps.get("fog", "nether").map(|cm| {
            let t = temperature.unwrap_or(1.0);
            let c = cm.sample(t, 0.0);
            [
                ((c >> 16) & 255) as f32 / 255.,
                ((c >> 8) & 255) as f32 / 255.,
                (c & 255) as f32 / 255.,
            ]
        });
        let caller_supplied = details.atmosphere.is_some();
        let base = details
            .atmosphere
            .unwrap_or_else(|| sky::atmosphere(f, dist, temperature.map(|t| t as f32)));
        let rd = ((dist / 16.).round() as u32).clamp(2, 32);
        let in_lava = self.extra.screen.in_lava;
        let (atmosphere, plan) = sky::finalize(
            base,
            details.world.map(|w| w.generator.world_type),
            &self.extra,
            nether_fog_rgb,
            camera_light(eye),
            sky_darkness,
            rd,
            f.underwater || in_lava,
            caller_supplied,
        );
        let fog_hidden = f.underwater || in_lava;
        if !covered && !fog_hidden && plan.clouds && ortho.is_none() {
            self.sky.prepare(
                d,
                q,
                &self.assets.gui_sprites.clouds,
                eye,
                &atmosphere,
                dist,
            );
        }
        let fog = if in_lava {
            [0.6, 0.1, 0.]
        } else if f.underwater {
            // FogManager with biome water: the water colour at half brightness.
            let water = self
                .assets
                .colormaps
                .water()
                .map_or(0x3f76e4, |m| m.sample(temperature.unwrap_or(0.5), 0.5));
            let light = sky::brightness_ramp({
                let l = camera_light(eye);
                (l >> 4).saturating_sub(sky_darkness).max(l & 15)
            });
            [16, 8, 0].map(|s| f32::from((water >> s) as u8) / 255. * 0.5 * light.max(0.2))
        } else {
            atmosphere.fog_color
        };
        let fog_mode = if in_lava {
            2.
        } else if f.underwater {
            1.
        } else if plan.fog_from_camera {
            3.
        } else {
            0.
        };
        let sky = atmosphere.sky_color;
        // FogManager.setupFog: maxDistance = RENDER_DISTANCE.highest (32) * 16 = 512.
        // fogEnd clamps against 512 * weatherScale (not farPlane * weatherScale), while
        // fogStart = fogEnd * 0.25 * weatherScale.
        let weather_fog_scale = plan.fog_distance_scale.clamp(0.05, 1.);
        let ortho_fog_mult = ortho.map_or(1.0, |o| o.fog_multiplier.max(0.001));
        let fog_end =
            (dist * ortho_fog_mult).min(512. * weather_fog_scale * ortho_fog_mult.max(1.0));
        let fog_start_frac = 0.25 * weather_fog_scale;
        let display_gamma_exp = 1.5 - self.extra.display_gamma.clamp(0.0, 1.0);
        let display_flags = u32::from(g.format().is_srgb())
            | (u32::from((display_gamma_exp - 1.0).abs() > 0.0005) << 1)
            | ((self.extra.colorblind as u32 & 7) << 2);
        let post = if display_flags != 0 && !covered {
            Some(self.display_target.get_or_insert_with(|| {
                let view = gpu::texture(
                    d,
                    "unadjusted world color",
                    gpu::extent(width, height, 1),
                    g.format(),
                    TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
                    1,
                )
                .create_view(&Default::default());
                let bind = d.create_bind_group(&BindGroupDescriptor {
                    label: Some("world display correction"),
                    layout: &self.pipes.display.get_bind_group_layout(0),
                    entries: &[
                        BindGroupEntry {
                            binding: 0,
                            resource: self.globals.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 2,
                            resource: BindingResource::TextureView(&view),
                        },
                    ],
                });
                (view, bind)
            }))
        } else {
            None
        };
        let globals = Globals {
            sunrise: atmosphere.sunrise_sunset_color.unwrap_or([0.; 4]),
            clouds: [
                atmosphere.cloud_offset[0],
                atmosphere.cloud_offset[1],
                atmosphere.cloud_height + 0.33,
                atmosphere.star_brightness,
            ],
            projection: hand_projection,
            vp,
            inv_vp: vp.inverse(),
            camera_distance: eye.extend(dist).to_array(),
            fog: [fog[0], fog[1], fog[2], fog_end],
            sky_angle: [sky[0], sky[1], sky[2], atmosphere.celestial_angle],
            screen: [
                width as f32,
                height as f32,
                (f.season.time.rem_euclid(240000) as f32 + f.partial_tick) * 0.025,
                u8::from(fog_hidden || !plan.sky) as f32,
            ],
            flags: [
                n,
                u32::from(g.supports_mdi_count),
                display_flags,
                fog_start_frac.to_bits(),
            ],
            effects: [
                plan.celestial_alpha,
                fog_mode,
                self.extra.weather.precipitation.clamp(0., 1.),
                dist,
            ],
            post: [
                display_gamma_exp,
                (self.extra.colorblind as u32) as f32,
                u8::from(ortho.is_some()) as f32,
                self.extra.rainbow_alpha.clamp(0.0, 1.0),
            ],
        };
        q.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        self.sprites.clear();
        if !covered {
            Self::screen_overlays(
                &mut self.sprites,
                &self.extra,
                &self.assets,
                f,
                width as f32,
                height as f32,
                &sample_light,
            );
        }
        let prefix = self.sprites.len();
        ui.resolve(
            &self.assets.font,
            &self.assets.gui_sprites,
            &mut self.sprites,
        );
        for s in &mut self.sprites[prefix..] {
            s.fit_texture(&self.atlas.sprite_sizes);
        }
        self.ui.write(d, q, &self.sprites);
        let scene_ref = &self.scene;
        let height_fn = |x: i32, z: i32| {
            details
                .world
                .and_then(|w| w.height(x, z))
                .or_else(|| scene_ref.height_at(x, z))
        };
        let ranges = overlay::build(
            &mut self.items,
            &sample_light,
            f,
            details,
            &self.extra,
            &overlay::EffectWorld {
                world: details.world,
                height: &height_fn,
            },
            &self.assets,
            &self.atlas,
            &mut self.overlay_vertices,
        );
        self.overlay.write(d, q, &self.overlay_vertices);

        let vis_dirty = scene_changed
            || self.visibility_camera != Some(vp)
            || self.visibility_gpu_cull != culler.is_some();
        if vis_dirty {
            let planes = cull::frustum_planes(vp);
            let mut quads = 0;
            let mut sections_drawn = 0;
            self.visible.clear();
            self.visible_extra.clear();
            if culler.is_some() {
                for (i, (r, extra)) in self
                    .scene
                    .records
                    .iter()
                    .zip(&self.scene.ranges)
                    .enumerate()
                {
                    let o = Vec3::from_slice(&r.origin_blocks);
                    if ortho.is_none() && !cull::visible(&planes, o, eye, dist) {
                        continue;
                    }
                    let mut count = 0;
                    for (dir, &len) in r.bucket_counts.iter().enumerate() {
                        if len > 0 && (ortho.is_some() || cull::bucket_visible(dir, o, eye)) {
                            count += len;
                        }
                    }
                    let extra_quads = extra.water.len() as u32
                        + (extra.custom.len() + extra.custom_water.len()) as u32 / 6;
                    count += extra_quads;
                    if count > 0 {
                        quads += count;
                        sections_drawn += 1;
                    }
                    if extra_quads > 0 {
                        self.visible_extra.push(Visible {
                            slot: i as u32,
                            distance: (o + 8.).distance_squared(eye),
                            faces: 0,
                        });
                    }
                }
                self.visible_extra.sort_unstable_by(|a, b| {
                    b.distance.total_cmp(&a.distance).then(a.slot.cmp(&b.slot))
                });
            } else {
                for (i, (r, extra)) in self
                    .scene
                    .records
                    .iter()
                    .zip(&self.scene.ranges)
                    .enumerate()
                {
                    let o = Vec3::from_slice(&r.origin_blocks);
                    if ortho.is_none() && !cull::visible(&planes, o, eye, dist) {
                        continue;
                    }
                    let mut mask = 0;
                    let mut count = 0;
                    for (dir, &len) in r.bucket_counts.iter().enumerate() {
                        if len > 0 && (ortho.is_some() || cull::bucket_visible(dir, o, eye)) {
                            mask |= 1 << dir;
                            count += len;
                        }
                    }
                    let extra_quads = extra.water.len() as u32
                        + (extra.custom.len() + extra.custom_water.len()) as u32 / 6;
                    count += extra_quads;
                    if count > 0 {
                        quads += count;
                        sections_drawn += 1;
                        let v = Visible {
                            slot: i as u32,
                            distance: (o + 8.).distance_squared(eye),
                            faces: mask,
                        };
                        self.visible.push(v);
                        if extra_quads > 0 {
                            self.visible_extra.push(v);
                        }
                    }
                }
                self.visible.sort_unstable_by(|a, b| {
                    a.distance.total_cmp(&b.distance).then(a.slot.cmp(&b.slot))
                });
                self.visible_extra.sort_unstable_by(|a, b| {
                    b.distance.total_cmp(&a.distance).then(a.slot.cmp(&b.slot))
                });
            }
            self.visibility_camera = Some(vp);
            self.visibility_gpu_cull = culler.is_some();
            self.drawn_sections = sections_drawn;
            self.drawn_quads = quads;
        }
        let mut enc = d.create_command_encoder(&Default::default());
        if let Some(culler) = culler
            && (vis_dirty || culler_rebuilt)
        {
            culler.encode(&mut enc, n);
        }
        {
            fn scene_color(target: &TextureView) -> RenderPassColorAttachment<'_> {
                RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                }
            }
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                label: Some("BTA scene and UI"),
                color_attachments: &[Some(scene_color(post.as_ref().map_or(&view, |p| &p.0)))],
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
                // Draw opaque terrain and opaque entities BEFORE sky so RADV Early-Z
                // rejects all sky/celestial fragments occluded by solid geometry.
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
                for v in self.visible_extra.iter().rev() {
                    let range = &self.scene.ranges[v.slot as usize].custom;
                    if !range.is_empty() {
                        pass.draw(range.clone(), v.slot..v.slot + 1);
                    }
                }
                self.models
                    .draw(&mut pass, &self.pipes.entity, Group::Opaque);
                pass.set_pipeline(&self.pipes.sky);
                pass.draw(0..3, 0..1);
                if !fog_hidden && plan.sky {
                    if atmosphere.sunrise_sunset_color.is_some() {
                        pass.set_pipeline(&self.pipes.sunrise);
                        pass.draw(0..48, 0..1);
                    }
                    pass.set_pipeline(&self.pipes.celestial);
                    pass.draw(0..6, 0..2);
                    if atmosphere.star_brightness > 0. {
                        pass.set_pipeline(&self.pipes.stars);
                        pass.set_vertex_buffer(0, self.sky.stars.buf.slice(..));
                        pass.draw(0..self.sky.star_vertices, 0..1);
                    }
                }
                if !fog_hidden && plan.clouds && ortho.is_none() && self.sky.cloud_faces > 0 {
                    pass.set_vertex_buffer(0, self.sky.clouds.buf.slice(..));
                    for pipeline in [&self.pipes.cloud_depth, &self.pipes.cloud] {
                        pass.set_pipeline(pipeline);
                        pass.draw(0..6, 0..self.sky.cloud_faces);
                    }
                }
                pass.set_vertex_buffer(0, self.overlay.buf.slice(..));
                if !ranges.lines.is_empty() {
                    pass.set_pipeline(&self.pipes.lines);
                    pass.draw(ranges.lines.clone(), 0..1);
                }
                if !ranges.opaque.is_empty() {
                    pass.set_pipeline(&self.pipes.boxes);
                    pass.draw(ranges.opaque.clone(), 0..1);
                }
                if !ranges.mul.is_empty() {
                    pass.set_pipeline(&self.pipes.overlay_mul);
                    pass.draw(ranges.mul.clone(), 0..1);
                }
                pass.set_vertex_buffer(0, self.scene.custom.buffer.slice(..));
                for (packed, custom) in [
                    (&self.pipes.water_depth, &self.pipes.custom_water_depth),
                    (&self.pipes.water, &self.pipes.custom_water),
                ] {
                    let mut water_pipe = 0u8;
                    for v in &self.visible_extra {
                        let extra = &self.scene.ranges[v.slot as usize];
                        if !extra.water.is_empty() {
                            if water_pipe != 1 {
                                pass.set_pipeline(packed);
                                water_pipe = 1;
                            }
                            pass.draw(
                                extra.water.start * 6..extra.water.end * 6,
                                v.slot..v.slot + 1,
                            );
                        }
                        if !extra.custom_water.is_empty() {
                            if water_pipe != 2 {
                                pass.set_pipeline(custom);
                                water_pipe = 2;
                            }
                            pass.draw(extra.custom_water.clone(), v.slot..v.slot + 1);
                        }
                    }
                }
                self.models
                    .draw(&mut pass, &self.pipes.entity_blend, Group::Translucent);
                pass.set_vertex_buffer(0, self.overlay.buf.slice(..));
                if !ranges.blend.is_empty() {
                    pass.set_pipeline(&self.pipes.overlay_blend);
                    pass.draw(ranges.blend.clone(), 0..1);
                }
                if !ranges.add.is_empty() {
                    pass.set_pipeline(&self.pipes.overlay_add);
                    pass.draw(ranges.add.clone(), 0..1);
                }
                self.models.draw(&mut pass, &self.pipes.entity, Group::Hand);
                if !ranges.hand.is_empty() {
                    pass.set_pipeline(&self.pipes.boxes);
                    pass.set_vertex_buffer(0, self.overlay.buf.slice(..));
                    pass.draw(ranges.hand.clone(), 0..1);
                }
            }
            if let Some((_, bind)) = post {
                drop(pass);
                pass = enc.begin_render_pass(&RenderPassDescriptor {
                    label: Some("BTA world gamma and HUD"),
                    color_attachments: &[Some(scene_color(&view))],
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
                pass.set_pipeline(&self.pipes.display);
                pass.set_bind_group(0, &*bind, &[]);
                pass.draw(0..3, 0..1);
                pass.set_bind_group(0, &self.bind, &[]);
            }
            if !self.sprites.is_empty() {
                pass.set_vertex_buffer(0, self.ui.buf.slice(..));
                let mut first = 0;
                for batch in self.sprites.chunk_by(|a, b| a.inverted() == b.inverted()) {
                    pass.set_pipeline(if batch[0].inverted() {
                        &self.pipes.invert
                    } else {
                        &self.pipes.ui
                    });
                    let end = first + batch.len() as u32;
                    pass.draw(0..6, first..end);
                    first = end;
                }
            }
        }
        if self.models.has(Group::Preview) {
            // GuiInventory's player model: its own depth range over the GUI.
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                label: Some("BTA GUI player preview"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: Operations {
                        load: LoadOp::Load,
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
            self.models
                .draw(&mut pass, &self.pipes.entity, Group::Preview);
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
            drawn_sections: if covered { 0 } else { self.drawn_sections },
            drawn_quads: if covered { 0 } else { self.drawn_quads },
            active_mesh_jobs: self.scene.active(),
            gpu_name: g.adapter_info().name.clone(),
            using_gpu_culling: culler.is_some(),
        })
    }
    /// `ItemRenderer.renderOverlays` and `GuiIngame` vignette, under the HUD.
    #[allow(clippy::too_many_arguments)]
    fn screen_overlays(
        sprites: &mut Vec<crate::ui::Sprite>,
        extra: &RenderExtraState,
        assets: &PreparedAssets,
        f: &RenderFrameInput,
        w: f32,
        h: f32,
        light: &impl Fn(Vec3) -> u8,
    ) {
        use crate::{atlas_gpu::misc, ui::Sprite};
        if extra.photo_ortho.is_some() {
            // WorldRenderer skips HudIngame overlays (vignette/pumpkin/etc.) in Photo Mode.
            return;
        }
        let fx = extra.screen;
        let full = [0., 0., w, h];
        if fx.pumpkin {
            sprites.push(Sprite::new(
                full,
                [0., 0., 1., 1.],
                [255; 4],
                12,
                misc::PUMPKIN,
            ));
        }
        if fx.vignette > 0. {
            let a = (fx.vignette.clamp(0., 1.) * 255.) as u8;
            sprites.push(Sprite::new(
                full,
                [0., 0., 1., 1.],
                [255, 255, 255, a],
                13,
                misc::VIGNETTE,
            ));
        }
        if f.underwater {
            // Scrolls with the view: yaw / 64 and pitch / 64 texture offsets, 4x tiling.
            let yaw = f.forward.x.atan2(-f.forward.z).to_degrees();
            let pitch = (-f.forward.y).asin().to_degrees();
            let (u, v) = (-yaw / 64., pitch / 64.);
            let l = light(f.camera_pos.as_vec3());
            let b = sky::brightness_ramp((l >> 4).max(l & 15));
            let c = (b * 255.) as u8;
            sprites.push(Sprite::new(
                full,
                [u, v, u + 4., v + 4.],
                [c, c, c, 128],
                12,
                misc::WATER,
            ));
        }
        if fx.burning {
            let layer = u32::from(assets.atlas.layer("minecraft:block/fire"));
            if layer != 0 {
                // Two tilted fire sheets rising from the bottom corners.
                for (x0, flip) in [(-0.1 * w, false), (0.5 * w, true)] {
                    let uv = if flip {
                        [1., 0., 0., 1.]
                    } else {
                        [0., 0., 1., 1.]
                    };
                    sprites.push(Sprite::new(
                        [x0, 0.45 * h, 0.6 * w, 0.6 * h],
                        uv,
                        [255, 255, 255, 230],
                        3,
                        layer,
                    ));
                }
            }
        }
        if fx.portal > 0. {
            let layer = u32::from(assets.atlas.layer("minecraft:block/portal_nether"));
            if layer != 0 {
                let mut p = fx.portal.clamp(0., 1.);
                if p < 1. {
                    p = p * p * p * 0.8 + 0.2;
                }
                sprites.push(Sprite::new(
                    full,
                    [0., 0., 1., 1.],
                    [255, 255, 255, (p * 255.) as u8],
                    3,
                    layer,
                ));
            }
        }
    }
}
