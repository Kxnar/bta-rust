use crate::{
    arena::Stream,
    atlas_gpu::AtlasGpu,
    cull::{self, Culler},
    dynamic_tex::DynamicTextures,
    effects::{Dimension, FrameEffects},
    entities_gpu::{Group, PreviewSpec, SkinSet},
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
mod passes;
mod uniforms;
use uniforms::{CameraMatrices, Environment, Globals};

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
    pub chunk_rebuilds_per_frame: usize,
    pub frustum_culling: bool,
    pub transparency_depth_check: bool,
    pub aurora: bool,
    pub gpu_culling: bool,
    pub smooth_lighting: bool,
    /// `GameSettings.FOG`: off, terrain and sky skip distance fog.
    pub fog: bool,
    pub clouds: bool,
    pub cloud_height_offset: f32,
    pub cloud_distance_scale: f32,
    pub fancy_clouds: bool,
    pub animate_textures: bool,
    pub use_custom_animations: bool,
    pub render_scale: f32,
    pub colorized_lightmap: bool,
    pub custom_lightmap: bool,
    pub vsync: bool,
    pub font: bta_assets::FontChoice,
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
            chunk_rebuilds_per_frame: 6,
            frustum_culling: true,
            transparency_depth_check: true,
            aurora: true,
            gpu_culling: true,
            smooth_lighting: true,
            fog: true,
            clouds: true,
            cloud_height_offset: 0.,
            cloud_distance_scale: 2.,
            fancy_clouds: true,
            animate_textures: true,
            use_custom_animations: true,
            render_scale: 1.,
            colorized_lightmap: false,
            custom_lightmap: true,
            vsync: false,
            font: bta_assets::FontChoice::Default,
            vertical_fov_radians: None,
        }
    }
}
/// All input for a single render, including the world sampled at the camera's partial tick.
#[derive(Clone, Default)]
pub struct Frame<'a> {
    pub camera: FrameCamera,
    pub world: FrameWorld<'a>,
    pub effects: FrameEffects,
}

pub(crate) struct FrameCtx<'a> {
    pub(crate) smooth_lighting: bool,
    pub(crate) leaf_shadow: bool,
    pub(crate) frame: &'a Frame<'a>,
    pub(crate) dimensions: [u32; 2],
    pub(crate) view_distance: f32,
    pub(crate) assets: &'a PreparedAssets,
    pub(crate) font: bta_assets::FontChoice,
}

/// BTA's 6.25%, 12.5%, 25% and 50% render targets preserve nearest-neighbor texels.
fn linear_display_filter(render_scale: f32) -> bool {
    render_scale >= 1.0
}

#[cfg(test)]
#[test]
fn renderer_scale_filter_and_entity_outlines() {
    for forward in [Vec3::Y, Vec3::NEG_Y] {
        for right in [Vec3::NEG_X, Vec3::NEG_Z] {
            let camera = FrameCamera {
                forward,
                right: Some(right),
                ..Default::default()
            };
            let (_, up) = camera.axes();
            let view = Mat4::look_to_rh(Vec3::ZERO, forward, up);
            assert_eq!(view.transform_vector3(right), Vec3::X);
        }
    }
    {
        let projection = uniforms::hand_projection(70_f32.to_radians(), 16. / 9., 192.);
        let depth = |distance| projection.project_point3(Vec3::NEG_Z * distance).z;
        assert!((depth(384.) - 0.95).abs() < 1e-6);
        // The nocked arrow is scaled to 0.999 of the bow's thickness.
        let half = 0.68 / 32.;
        assert!(depth(0.725 - half) > depth(0.725 - half * 0.999));
    }
    {
        assert_eq!(
            [0.0625, 0.125, 0.25, 0.5, 1., 2., 4.].map(linear_display_filter),
            [false, false, false, false, true, true, true]
        );
    }
    {
        use bta_world::{ChunkPos, Sim, WorldType, entities::WorldEntityKind};
        for (kind, thickness) in [
            (
                WorldEntityKind::Painting,
                2. * (0.5 / 32. + f64::from(0.01f32)),
            ),
            (WorldEntityKind::FallingBlock, 1.),
        ] {
            let mut world = World::new(0, WorldType::Empty);
            world.ensure_chunk(ChunkPos::default()).unwrap();
            let mut sim = Sim::new(world).unwrap();
            sim.world
                .set_block(bta_world::BlockPos { x: 8, y: 11, z: 11 }, 1, 0);
            sim.player.position = DVec3::new(8.5, 10., 8.5);
            assert!(sim.target().is_some());
            sim.entities
                .spawn_extended(kind, DVec3::new(8.5, 11.5, 10.), DVec3::ZERO);
            let frame = FrameWorld::from_sim(&sim, 4, 1.);
            assert!(frame.selection.is_none());
            let bounds = frame.selected_entity_bounds.unwrap();
            assert_eq!(bounds.max_x - bounds.min_x, 1.);
            assert!((bounds.max_z - bounds.min_z - thickness).abs() < 1e-12);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct PhotoUniforms {
    shader: u32,
    intensity: f32,
    srgb: u32,
    linear_depth: u32,
    window: [f32; 2],
    pad2: [f32; 2],
}

#[derive(Default)]
struct DisplayTransition {
    tick: Option<u64>,
    previous: [f32; 8],
    current: [f32; 8],
}

impl DisplayTransition {
    fn sample(
        &mut self,
        mut target: crate::PostProcessing,
        tick: Option<u64>,
        partial: f32,
    ) -> crate::PostProcessing {
        let Some(tick) = tick else { return target };
        let goal = [
            target.brightness,
            target.contrast,
            target.exposure,
            target.saturation,
            target.channels[0],
            target.channels[1],
            target.channels[2],
            target.heat_haze,
        ];
        if self.tick != Some(tick) {
            let count = self.tick.map_or(1, |last| tick.saturating_sub(last).max(1));
            let decay = |ticks: u64| 0.95_f32.powf(ticks as f32);
            for (i, goal) in goal.into_iter().enumerate() {
                self.previous[i] = goal + (self.current[i] - goal) * decay(count - 1);
                self.current[i] = goal + (self.current[i] - goal) * decay(count);
            }
            self.tick = Some(tick);
        }
        let [
            brightness,
            contrast,
            exposure,
            saturation,
            r,
            g,
            b,
            heat_haze,
        ] = std::array::from_fn(|i| {
            self.previous[i] + (self.current[i] - self.previous[i]) * partial.clamp(0.0, 1.0)
        });
        target.brightness = brightness;
        target.contrast = contrast;
        target.exposure = exposure;
        target.saturation = saturation;
        target.channels = [r, g, b];
        target.heat_haze = heat_haze;
        target
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FrameCamera {
    pub camera_pos: DVec3,
    pub forward: Vec3,
    /// Yaw-derived screen right. A vertical direction alone loses yaw.
    pub right: Option<Vec3>,
    pub vertical_fov_radians: f32,
    pub near: f32,
    pub underwater: bool,
}
impl FrameCamera {
    pub(crate) fn axes(&self) -> (Vec3, Vec3) {
        let right = self.right.unwrap_or_else(|| {
            self.forward
                .cross(Vec3::Y)
                .try_normalize()
                .unwrap_or(Vec3::NEG_X)
        });
        (right, right.cross(self.forward).normalize_or_zero())
    }
}
impl Default for FrameCamera {
    fn default() -> Self {
        Self {
            camera_pos: DVec3::ZERO,
            forward: Vec3::NEG_Z,
            right: None,
            vertical_fov_radians: 70f32.to_radians(),
            near: 0.05,
            underwater: false,
        }
    }
}
/// Per-frame world state accompanying the camera (season, partial tick, target
/// selection, held item, entities, and optional borrowed `World`). Coordinates in
/// `selected_bounds` are block-local `[min_x, min_y, min_z, max_x, max_y, max_z]`.
/// `show_hand` defaults to `false`; callers that want the first-person hand or
/// held item must set it explicitly alongside `held_layer` / `held_item_id`.
#[derive(Clone)]
pub struct FrameWorld<'a> {
    pub held_layer: Option<u16>,
    pub selection: Option<RaycastHit>,
    pub partial_tick: f32,
    pub season: SeasonState,
    pub compass_angle: f64,
    pub atmosphere: Option<bta_world::AtmosphereState>,
    /// Ambient light at the frame fraction and the end of the tick, respectively.
    pub ambient_light: Option<[f32; 2]>,
    pub lightmap_sky_darkness: Option<u8>,
    pub smoothed_sky_darkness: Option<f32>,
    pub swing_progress: f32,
    pub equip_progress: f32,
    pub walk_dist: f32,
    pub bob_velocity: f32,
    pub bob_pitch: f32,
    pub bob_skating: bool,
    pub bob_riding_pig: bool,
    pub held_item_id: Option<u16>,
    /// Full stack key, including bucket state in the upper byte.
    pub held_item_meta: i16,
    /// The arrow on a held bow (`Player.getNextArrow`).
    pub nocked_arrow: Option<u16>,
    /// The block and metadata the player carries in both arms.
    pub carried: Option<(u16, u8)>,
    pub selected_bounds: Option<[f32; 6]>,
    pub selected_entity_bounds: Option<bta_world::Aabb>,
    pub entities: Vec<EntityRenderState<crate::EntityAppearance>>,
    pub mob_labels: Vec<(&'a str, u8, DVec3, f32)>,
    pub source: Option<&'a World>,
    /// Local player's current yaw/pitch and the block containing its brightness sample.
    pub first_person_overlay: Option<([f32; 2], bta_world::BlockPos)>,
    pub show_hand: bool,
}
impl Default for FrameWorld<'_> {
    fn default() -> Self {
        Self {
            season: SeasonState::new(6000),
            partial_tick: 0.,
            selection: None,
            held_layer: None,
            atmosphere: None,
            ambient_light: None,
            lightmap_sky_darkness: None,
            smoothed_sky_darkness: None,
            swing_progress: 0.,
            equip_progress: 1.,
            walk_dist: 0.,
            bob_velocity: 0.,
            bob_pitch: 0.,
            bob_skating: false,
            bob_riding_pig: false,
            held_item_id: None,
            held_item_meta: 0,
            nocked_arrow: None,
            carried: None,
            selected_bounds: None,
            selected_entity_bounds: None,
            entities: Vec::new(),
            mob_labels: Vec::new(),
            source: None,
            compass_angle: 0.,
            first_person_overlay: None,
            show_hand: false,
        }
    }
}
impl<'a> FrameWorld<'a> {
    pub(crate) fn view_bob(&self, hand: bool) -> Mat4 {
        let mut distance = -self.walk_dist;
        let mut speed = self.bob_velocity;
        let mut pitch = self.bob_pitch;
        if hand && self.bob_riding_pig {
            speed /= 4.0;
            distance /= 2.0;
        }
        if self.bob_skating {
            distance *= 0.25;
            pitch *= 0.25;
        }
        let step = distance * std::f32::consts::PI;
        let (sin, cos) = step.sin_cos();
        Mat4::from_translation(Vec3::new(sin * speed * 0.5, -(cos * speed).abs(), 0.0))
            * Mat4::from_rotation_z((sin * speed * 3.0).to_radians())
            * Mat4::from_rotation_x((((step - 0.2).cos() * speed).abs() * 5.0).to_radians())
            * Mat4::from_rotation_x(pitch.to_radians())
    }

    /// Sample the state that accompanies a game camera for a partial simulation tick.
    pub fn from_sim(
        sim: &'a bta_world::Sim,
        render_distance_chunks: u32,
        partial_tick: f32,
    ) -> Self {
        Self::from_sim_with_ray(
            sim,
            render_distance_chunks,
            partial_tick,
            sim.player.eye(),
            sim.player.look(),
        )
    }

    /// Pick blocks and entities along the same interpolated player ray, even in third person.
    pub fn from_sim_with_ray(
        sim: &'a bta_world::Sim,
        render_distance_chunks: u32,
        partial_tick: f32,
        eye: DVec3,
        look: DVec3,
    ) -> Self {
        let p = &sim.player;
        let t = partial_tick.clamp(0., 1.);
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        let swing = (p.swing_progress - p.prev_swing_progress).rem_euclid(1.);
        let carried = p.held_object.as_ref().map(|held| (held.block, held.meta));
        let held = sim.inventory.held();
        let block = sim.target_from(eye, look);
        let entity = sim.hovered_entity_from(eye, look, block, t);
        let selection = block.filter(|_| entity.is_none());
        let selected_entity_bounds = entity.and_then(|(_, kind, bounds)| {
            use bta_world::entities::WorldEntityKind::{FallingBlock, Painting};
            matches!(kind, FallingBlock | Painting).then_some(bounds)
        });
        let selected_bounds = selection.map(|hit| {
            let p = hit.pos;
            let b = bta_world::physics::selection_bounds_at(
                &sim.world,
                p,
                sim.world.block(p),
                sim.world.meta(p),
            )
            .offset(-f64::from(p.x), -f64::from(p.y), -f64::from(p.z));
            [b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z].map(|v| v as f32)
        });
        Self {
            season: sim.seasons,
            partial_tick,
            selection,
            held_layer: None,
            atmosphere: Some(sim.atmosphere(render_distance_chunks)),
            ambient_light: Some([
                sim.ambient_brightness(partial_tick),
                sim.ambient_brightness(1.),
            ]),
            lightmap_sky_darkness: Some(sim.sky_darkness(1.)),
            smoothed_sky_darkness: Some(sim.smoothed_sky_darkness(partial_tick)),
            walk_dist: lerp(p.prev_walk_dist, p.walk_dist),
            bob_velocity: lerp(p.prev_bob_velocity, p.bob_velocity),
            bob_pitch: lerp(p.prev_bob_pitch, p.bob_pitch),
            bob_skating: p.is_skating(),
            bob_riding_pig: sim.mounted_entity().is_some_and(|id| {
                sim.extended_entities().any(|e| {
                    e.pose.id == id
                        && e.pose.kind
                            == bta_world::entities::WorldEntityKind::Mob(
                                bta_world::entities::MobSpecies::Pig,
                            )
                })
            }),
            swing_progress: (p.prev_swing_progress + t * swing).fract(),
            equip_progress: lerp(p.prev_equip_progress, p.equip_progress),
            held_item_id: held.map(|s| s.id),
            held_item_meta: held.map_or(0, |s| s.meta),
            nocked_arrow: held
                .filter(|s| s.id == bta_world::ids::TOOL_BOW)
                .and_then(|_| sim.next_arrow()),
            carried,
            selected_bounds,
            selected_entity_bounds,
            entities: sim
                .entities
                .interpolated_states_with_data(partial_tick)
                .map(|(e, data)| e.map_kind(|kind| crate::EntityAppearance::from_saved(kind, data)))
                .chain(
                    sim.entities
                        .interpolated_hostiles(t)
                        .map(|e| e.map_kind(crate::EntityAppearance::Hostile)),
                )
                .collect(),
            mob_labels: sim.entities.named_mobs(t).collect(),
            source: Some(&sim.world),
            compass_angle: {
                let spawn = sim.world_spawn_position();
                let dx = f64::from(spawn.x) - sim.player.position.x;
                let dz = f64::from(spawn.z) - sim.player.position.z;
                f64::from(sim.player.yaw - 90.).to_radians() - dz.atan2(dx)
            },
            first_person_overlay: Some((
                [p.yaw, p.pitch],
                bta_world::BlockPos::from_coords(
                    (p.position
                        + DVec3::Y * f64::from(if p.crouched { 1.5_f32 } else { 1.8 }) * 0.66)
                        .to_array(),
                ),
            )),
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
    pub using_gpu_culling: bool,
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
    aurora: crate::aurora::Aurora,
    models: crate::entities_gpu::Models,
    culler: Option<Culler>,
    depth: TextureView,
    depth_gen: u64,
    hiz_settled: bool,
    hiz_bootstrap: bool,
    display_target: Option<(TextureView, BindGroup, TextureView)>,
    photo_bind: Option<BindGroup>,
    final_color_target: Option<(TextureView, BindGroup)>,
    display_transition: DisplayTransition,
    globals: Buffer,
    photo_uniforms: Buffer,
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
    visibility_mdi_count: bool,
    drawn_sections: usize,
    drawn_quads: u32,
    season: SeasonState,
    dynamic: DynamicTextures,
    instruments: Vec<crate::dynamic_tex::InstrumentTexture>,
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
        use crate::dynamic_tex::{Instrument, InstrumentTexture};
        let mut instruments = Vec::new();
        for kind in [Instrument::Clock, Instrument::Calendar, Instrument::Compass] {
            let texture = format!("minecraft:{}", kind.texture());
            if let Some(&layer) = assets
                .registry
                .items
                .iter()
                .find(|item| item.icon_texture.as_deref() == Some(texture.as_str()))
                .and_then(|item| atlas.item_layers.get(&item.id))
                .filter(|&&layer| layer != 0)
            {
                instruments.push(InstrumentTexture::load(&assets, layer, kind)?);
            }
        }
        let dynamic = DynamicTextures::new(
            &assets.atlas,
            &atlas.item_animations,
            config.animate_textures,
            config.use_custom_animations,
        );
        let pipes = Pipelines::new(d, gpu.format());
        let mut culler = (gpu.supports_mdi && config.gpu_culling).then(|| Culler::new(d));
        let globals = gpu::buffer(
            d,
            "frame uniforms",
            size_of::<Globals>() as u64,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let photo_uniforms = gpu::buffer(
            d,
            "photo mode uniforms",
            size_of::<PhotoUniforms>() as u64,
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
        if let Some(c) = culler.as_mut() {
            let (w, h) = gpu.dimensions();
            c.prepare(
                d,
                &globals,
                &records.buf,
                &depth,
                w,
                h,
                (0, false),
                1,
                false,
            );
        }
        let ui = Stream::new(d, "UI sprites", BufferUsages::VERTEX);
        let overlay = Stream::new(d, "selection entities and hand", BufferUsages::VERTEX);
        let sky = sky::SkyGeometry::new(d, &gpu.queue, &assets);
        let mut items = overlay::ItemMeshes::new(&assets);
        items.leaves_quality = config.mesh_options.leaves_quality;
        Ok(Self {
            items,
            sky,
            aurora: crate::aurora::Aurora::new(d),
            models,
            gpu,
            config,
            assets,
            scene,
            atlas,
            pipes,
            culler,
            depth,
            depth_gen: 0,
            hiz_settled: false,
            hiz_bootstrap: true,
            display_target: None,
            photo_bind: None,
            final_color_target: None,
            display_transition: DisplayTransition::default(),
            globals,
            photo_uniforms,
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
            visibility_mdi_count: false,
            drawn_sections: 0,
            drawn_quads: 0,
            season: SeasonState::new(6000),
            dynamic,
            instruments,
        })
    }
    fn depth_buffer(g: &GpuContext) -> TextureView {
        let (w, h) = g.dimensions();
        Self::depth_at(g, w, h)
    }
    fn depth_at(g: &GpuContext, w: u32, h: u32) -> TextureView {
        gpu::texture(
            &g.device,
            "reversed Z depth",
            gpu::extent(w, h, 1),
            TextureFormat::Depth32Float,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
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
        self.item_stack_icon_in_world(item_id, meta, None)
    }

    pub fn item_stack_icon_in_world(&self, id: u16, meta: i16, world: Option<&World>) -> u16 {
        self.atlas.stack_layer(id, meta, world).unwrap_or(0)
    }
    pub fn update_config(&mut self, cfg: RendererConfig) {
        self.gpu.set_vsync(cfg.vsync);
        if cfg.animate_textures != self.config.animate_textures
            || cfg.use_custom_animations != self.config.use_custom_animations
        {
            self.atlas
                .restore_animated_layers(&self.gpu.queue, &self.assets.atlas);
            self.dynamic = DynamicTextures::new(
                &self.assets.atlas,
                &self.atlas.item_animations,
                cfg.animate_textures,
                cfg.use_custom_animations,
            );
        }
        if cfg.mesh_options != self.config.mesh_options
            || cfg.smooth_lighting != self.config.smooth_lighting
        {
            self.scene.invalidate_meshes();
        }
        if cfg.gpu_culling != self.config.gpu_culling {
            self.culler =
                (self.gpu.supports_mdi && cfg.gpu_culling).then(|| Culler::new(&self.gpu.device));
            self.hiz_settled = false;
            self.hiz_bootstrap = true;
        }
        if cfg.render_scale != self.config.render_scale {
            self.display_target = None;
            self.photo_bind = None;
            self.depth_gen = self.depth_gen.wrapping_add(1);
            self.hiz_settled = false;
            self.hiz_bootstrap = true;
        }
        self.visibility_camera = None;
        self.hiz_settled = false;
        if self.items.leaves_quality != cfg.mesh_options.leaves_quality {
            self.items.leaves_quality = cfg.mesh_options.leaves_quality;
            self.items.geometry.clear();
            self.items.moving.clear();
        }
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
        crate::ui::measure_text(&self.assets, self.config.font, text, scale)
    }
    pub fn set_font(&mut self, font: bta_assets::FontChoice) {
        self.config.font = font;
    }
    pub fn adapter_info(&self) -> &AdapterInfo {
        self.gpu.adapter_info()
    }
    pub fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 && (width, height) != self.gpu.dimensions() {
            self.gpu.resize(width, height);
            self.depth = Self::depth_buffer(&self.gpu);
            self.depth_gen = self.depth_gen.wrapping_add(1);
            self.hiz_settled = false;
            self.hiz_bootstrap = true;
            self.display_target = None;
            self.photo_bind = None;
            self.final_color_target = None;
        }
    }
    /// Set before sync for same-tick seasonal meshing. render_frame also updates the season.
    pub fn set_season(&mut self, season: SeasonState) {
        self.season = season
    }
    /// Release geometry and pending jobs before switching to a different World.
    pub fn clear_world(&mut self) -> Result<()> {
        self.aurora.clear();
        self.display_transition = DisplayTransition::default();
        self.hiz_settled = false;
        self.hiz_bootstrap = true;
        self.items.landing.clear();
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
            crate::scene::SceneView {
                camera: camera_pos,
                season: self.season,
            },
            crate::scene::SceneSync::Interactive,
        )
    }
    pub fn sync_world_quickly(&mut self, world: &mut World, camera_pos: DVec3) -> Result<()> {
        for _ in 0..40 {
            self.scene.sync(
                &self.gpu,
                &self.assets,
                &self.config,
                world,
                crate::scene::SceneView {
                    camera: camera_pos,
                    season: self.season,
                },
                crate::scene::SceneSync::Quick,
            )?;
        }
        Ok(())
    }
    pub fn flush_all_meshes(&mut self, world: &mut World, camera_pos: DVec3) -> Result<()> {
        self.scene.sync(
            &self.gpu,
            &self.assets,
            &self.config,
            world,
            crate::scene::SceneView {
                camera: camera_pos,
                season: self.season,
            },
            crate::scene::SceneSync::Flush,
        )
    }
    pub fn capture_offscreen_rgba(&self) -> Result<(u32, u32, Vec<u8>)> {
        self.gpu.capture_offscreen_rgba()
    }
    pub fn capture_screenshot_png(&self, path: &Path) -> Result<()> {
        self.gpu.save_offscreen_png(path)
    }
    pub fn render_frame(&mut self, frame: &Frame<'_>, ui: &UiDrawList) -> Result<FrameStats> {
        let world = &frame.world;
        let effects = &frame.effects;
        let start = Instant::now();
        self.season = world.season;
        let (view, surface) = self.gpu.acquire()?;
        let (width, height) = self.gpu.dimensions();
        let ctx = FrameCtx {
            smooth_lighting: self.config.smooth_lighting,
            leaf_shadow: self.config.mesh_options.leaf_shadow,
            frame,
            dimensions: [width, height],
            view_distance: self.config.view_distance,
            assets: &self.assets,
            font: self.config.font,
        };
        let matrices = CameraMatrices::new(&ctx, &self.config)?;
        let eye = matrices.eye;
        let vp = matrices.vp;
        let ortho = effects.photo_ortho;
        self.dynamic.set_water_style(
            effects.dimension == Dimension::Nether,
            self.config.mesh_options.biome_water,
        );
        let tick = effects
            .animation_tick
            .unwrap_or(world.season.time.max(0) as u64);
        self.dynamic.advance_to(tick);
        self.atlas.set_mipmaps(
            &self.gpu.queue,
            &self.assets.atlas,
            effects.terrain_mipmap_levels,
            effects.terrain_mipmap_smooth,
        );
        for (layer, rgba) in self.dynamic.take_dirty() {
            self.atlas.upload_layer(&self.gpu.queue, layer, &rgba);
        }
        for instrument in &mut self.instruments {
            let layer = instrument.layer;
            if let Some(pixels) = instrument.update(tick, world) {
                self.atlas.upload_layer(&self.gpu.queue, layer, pixels);
            }
        }
        for (plane, layer, pixels) in self.dynamic.dirty_masks.drain(..) {
            self.atlas
                .upload_mask(&self.gpu.queue, plane, layer, pixels);
        }
        let g = &self.gpu;
        let d = &g.device;
        let q = &g.queue;
        let previews: Vec<PreviewSpec> = ui.previews().collect();
        let scene_update = self.scene.sync_records(eye);
        let (scene_changed, hiz_full_reset, changed, dirty_slots) = match scene_update {
            crate::scene::SceneUpdate::Unchanged => (false, false, false, Vec::new()),
            crate::scene::SceneUpdate::Full => (
                true,
                true,
                self.records.write(d, q, &self.scene.records),
                Vec::new(),
            ),
            crate::scene::SceneUpdate::Incremental(slots) => {
                let stride = size_of::<cull::SectionGpuRecord>() as u64;
                let needed = self.scene.records.len() as u64 * stride;
                let reallocated = self.records.reserve(d, needed);
                if reallocated {
                    q.write_buffer(
                        &self.records.buf,
                        0,
                        bytemuck::cast_slice(&self.scene.records),
                    );
                } else {
                    let mut i = 0;
                    while i < slots.len() {
                        let start = slots[i];
                        let mut end = start;
                        while i + 1 < slots.len() && slots[i + 1] == end + 1 {
                            i += 1;
                            end = slots[i];
                        }
                        q.write_buffer(
                            &self.records.buf,
                            u64::from(start) * stride,
                            bytemuck::cast_slice(
                                &self.scene.records[start as usize..=end as usize],
                            ),
                        );
                        i += 1;
                    }
                }
                (true, false, reallocated, slots)
            }
        };
        let covered = ui.opaque_background(width, height, self.atlas.background_opaque);
        let sample_light = |p: Vec3| {
            let [x, y, z] = p.floor().as_ivec3().to_array();
            let pos = bta_world::BlockPos { x, y, z };
            world.source.map_or_else(
                || self.scene.packed_light(pos),
                |world| world.packed_light(pos),
            )
        };
        let poses_changed = (!covered || !previews.is_empty())
            && self.models.prepare(d, q, &ctx, &previews, &sample_light);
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
        self.atlas.update(q, world, effects, &self.config);
        let filters = self.display_transition.sample(
            effects.post_processing,
            effects.animation_tick,
            world.partial_tick,
        );
        let mut env =
            Environment::sample(&ctx, &matrices, &self.scene, g, n, &self.config, filters);
        env.globals.aurora[0] = self.aurora.prepare(
            d,
            q,
            &ctx,
            self.config.aurora && !covered && ortho.is_none(),
        );
        let dist = ctx.view_distance;
        if !covered && !env.fog_hidden && env.plan.clouds && ortho.is_none() {
            self.sky.prepare(
                d,
                q,
                &self.assets.gui_sprites.clouds,
                eye,
                &env.atmosphere,
                (self.config.cloud_distance_scale, self.config.fancy_clouds),
            );
        }
        let limit = g.device.limits().max_texture_dimension_2d;
        let scale = self
            .config
            .render_scale
            .clamp(0.0625, 4.)
            .min(limit as f32 / width.max(height) as f32);
        let scaled_width = ((width as f32 * scale) as u32).max(1);
        let scaled_height = ((height as f32 * scale) as u32).max(1);
        let scaled = (width, height) != (scaled_width, scaled_height);
        let photo_fx = effects.photo_ortho.is_some() && effects.photo_shader != 0;
        let post = if ((env.needs_world_post() || scaled) && !covered) || (photo_fx && !covered) {
            if self.display_target.is_none() {
                self.photo_bind = None;
            }
            let depth_gen = &mut self.depth_gen;
            self.display_target.get_or_insert_with(|| {
                *depth_gen = depth_gen.wrapping_add(1);
                let view = gpu::texture(
                    d,
                    "unadjusted world color",
                    gpu::extent(scaled_width, scaled_height, 1),
                    g.format(),
                    TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
                    1,
                )
                .create_view(&Default::default());
                let depth = Self::depth_at(g, scaled_width, scaled_height);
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
                        BindGroupEntry {
                            binding: 3,
                            resource: BindingResource::TextureView(&depth),
                        },
                        BindGroupEntry {
                            binding: 4,
                            resource: BindingResource::Sampler(
                                if linear_display_filter(self.config.render_scale) {
                                    &self.atlas.linear
                                } else {
                                    &self.atlas.nearest
                                },
                            ),
                        },
                    ],
                });
                (view, bind, depth)
            });
            if photo_fx {
                let (view, _, depth) = self.display_target.as_ref().unwrap();
                self.photo_bind.get_or_insert_with(|| {
                    d.create_bind_group(&BindGroupDescriptor {
                        label: Some("photo mode post"),
                        layout: &self.pipes.photo.get_bind_group_layout(0),
                        entries: &[
                            BindGroupEntry {
                                binding: 0,
                                resource: self.photo_uniforms.as_entire_binding(),
                            },
                            BindGroupEntry {
                                binding: 1,
                                resource: BindingResource::TextureView(view),
                            },
                            BindGroupEntry {
                                binding: 2,
                                resource: BindingResource::TextureView(depth),
                            },
                            BindGroupEntry {
                                binding: 3,
                                resource: BindingResource::Sampler(
                                    if linear_display_filter(self.config.render_scale) {
                                        &self.atlas.linear
                                    } else {
                                        &self.atlas.nearest
                                    },
                                ),
                            },
                        ],
                    })
                });
            }
            self.display_target.as_ref()
        } else {
            None
        };
        let (scene_depth, scene_depth_w, scene_depth_h) = post
            .map_or((&self.depth, width, height), |p| {
                (&p.2, scaled_width, scaled_height)
            });
        let depth_key = (self.depth_gen, post.is_some());
        let (culler_rebuilt, hiz_rebuilt) = self.culler.as_mut().map_or((false, false), |c| {
            c.prepare(
                d,
                &self.globals,
                &self.records.buf,
                scene_depth,
                scene_depth_w,
                scene_depth_h,
                depth_key,
                n,
                changed,
            )
        });
        let use_gpu_cull = self.culler.is_some() && g.supports_mdi && !covered;
        let needs_final_color = env.needs_final_color();
        if needs_final_color {
            self.final_color_target.get_or_insert_with(|| {
                let color = gpu::texture(
                    d,
                    "composited game color",
                    gpu::extent(width, height, 1),
                    g.format(),
                    TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
                    1,
                )
                .create_view(&Default::default());
                let bind = d.create_bind_group(&BindGroupDescriptor {
                    label: Some("final gamma and color correction"),
                    layout: &self.pipes.final_color.get_bind_group_layout(0),
                    entries: &[
                        BindGroupEntry {
                            binding: 0,
                            resource: self.globals.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 2,
                            resource: BindingResource::TextureView(&color),
                        },
                    ],
                });
                (color, bind)
            });
        }
        let final_color = self
            .final_color_target
            .as_ref()
            .filter(|_| needs_final_color);
        let game_view = final_color.map_or(&view, |(color, _)| color);
        q.write_buffer(&self.globals, 0, bytemuck::bytes_of(&env.globals));
        if photo_fx {
            q.write_buffer(
                &self.photo_uniforms,
                0,
                bytemuck::bytes_of(&PhotoUniforms {
                    shader: u32::from(effects.photo_shader),
                    intensity: effects.photo_intensity,
                    srgb: u32::from(g.format().is_srgb()),
                    linear_depth: u32::from(linear_display_filter(self.config.render_scale)),
                    window: [width as f32, height as f32],
                    pad2: [0.; 2],
                }),
            );
        }
        self.sprites.clear();
        if !covered {
            Self::screen_overlays(&mut self.sprites, &ctx, &sample_light);
        }
        let prefix = self.sprites.len();
        ui.resolve(&self.assets, self.config.font, &mut self.sprites);
        for s in &mut self.sprites[prefix..] {
            s.fit_texture(&self.atlas.sprite_sizes);
        }
        self.ui.write(d, q, &self.sprites);
        let scene_ref = &self.scene;
        let height_fn = |x: i32, z: i32| {
            world
                .source
                .and_then(|w| w.height(x, z))
                .or_else(|| scene_ref.height_at(x, z))
        };
        // Hand off between animated and terrain geometry at upload time.
        // The old section still draws the stationary piston until then.
        self.items.landing.retain(|&pos, target| {
            scene_ref.pending_mesh(pos.section())
                && world.source.is_some_and(|w| {
                    w.block(pos) == 523 || (w.block(pos) == target.0 && w.meta(pos) == target.1)
                })
        });
        for tile in &effects.tile_entities {
            if let crate::TileEntityKind::MovingBlock {
                block,
                meta,
                retracting_base,
                ..
            } = tile.kind
                && (!scene_ref.pending_mesh(tile.pos.section())
                    || self.items.landing.contains_key(&tile.pos))
            {
                self.items
                    .landing
                    .insert(tile.pos, (retracting_base.unwrap_or(block), meta));
            }
        }
        let ranges = overlay::build(
            &mut self.items,
            &sample_light,
            &ctx,
            &height_fn,
            vp,
            &self.atlas,
            &mut self.overlay_vertices,
        );
        self.overlay.write(d, q, &self.overlay_vertices);

        let camera_moved = self.visibility_camera != Some(vp);
        let vis_dirty = scene_changed
            || camera_moved
            || self.visibility_gpu_cull != use_gpu_cull
            || self.visibility_mdi_count != g.supports_mdi_count;
        if vis_dirty {
            let planes = if self.config.frustum_culling {
                cull::frustum_planes(vp)
            } else {
                [glam::Vec4::ZERO; 6]
            };
            let mut quads = 0;
            let mut sections_drawn = 0;
            self.visible.clear();
            self.visible_extra.clear();
            if use_gpu_cull {
                let need_extra_sort = !self.config.transparency_depth_check;
                for (i, (r, ranges)) in self
                    .scene
                    .records
                    .iter()
                    .zip(&self.scene.ranges)
                    .enumerate()
                {
                    if r.origin_blocks[3] < 0.5 {
                        continue;
                    }
                    let o = Vec3::from_slice(&r.origin_blocks);
                    let bmin = Vec3::from_slice(&r.aabb_min);
                    let bmax = Vec3::from_slice(&r.aabb_max);
                    if ortho.is_none() && !cull::visible_aabb(&planes, o, bmin, bmax, eye, dist) {
                        continue;
                    }
                    let mut count = 0;
                    for dir in 0..7 {
                        let len = r.bucket_counts[dir] + r.cutout_counts[dir];
                        if len > 0 && (ortho.is_some() || cull::bucket_visible(dir, o, eye)) {
                            count += len;
                        }
                    }
                    let extra_quads = ranges.extra_quads();
                    count += extra_quads;
                    if count > 0 {
                        quads += count;
                        sections_drawn += 1;
                    }
                    if need_extra_sort
                        && (!ranges.water.is_empty() || !ranges.custom_water.is_empty())
                    {
                        self.visible_extra.push(Visible {
                            slot: i as u32,
                            distance: (o + 8.).distance_squared(eye),
                            faces: 0,
                        });
                    }
                }
                if need_extra_sort {
                    self.visible_extra.sort_unstable_by(|a, b| {
                        b.distance.total_cmp(&a.distance).then(a.slot.cmp(&b.slot))
                    });
                }
            } else {
                for (i, (r, ranges)) in self
                    .scene
                    .records
                    .iter()
                    .zip(&self.scene.ranges)
                    .enumerate()
                {
                    if r.origin_blocks[3] < 0.5 {
                        continue;
                    }
                    let o = Vec3::from_slice(&r.origin_blocks);
                    let bmin = Vec3::from_slice(&r.aabb_min);
                    let bmax = Vec3::from_slice(&r.aabb_max);
                    if ortho.is_none() && !cull::visible_aabb(&planes, o, bmin, bmax, eye, dist) {
                        continue;
                    }
                    let mut mask = 0;
                    let mut count = 0;
                    for dir in 0..7 {
                        let len = r.bucket_counts[dir] + r.cutout_counts[dir];
                        if len > 0 && (ortho.is_some() || cull::bucket_visible(dir, o, eye)) {
                            mask |= 1 << dir;
                            count += len;
                        }
                    }
                    let extra_quads = ranges.extra_quads();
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
            self.visibility_gpu_cull = use_gpu_cull;
            self.visibility_mdi_count = g.supports_mdi_count;
            self.drawn_sections = sections_drawn;
            self.drawn_quads = quads;
        }
        let can_hiz = use_gpu_cull
            && g.supports_mdi_count
            && self.config.frustum_culling
            && ortho.is_none()
            && n > 0;
        // Moving frames use 1-pass GPU culling (1 compute + 1 render pass, no depth
        // store/reload). Stationary frames settle with exact 2-phase Hi-Z, then reuse
        // the occluded indirect draw buffers with zero compute passes.
        let use_hiz = can_hiz && !camera_moved;
        let hiz_bootstrap = hiz_full_reset || culler_rebuilt || hiz_rebuilt || self.hiz_bootstrap;
        let hiz_settled = use_hiz && !vis_dirty && !hiz_bootstrap && self.hiz_settled;
        if let Some(c) = self.culler.as_mut().filter(|_| use_gpu_cull) {
            c.update_params(q, hiz_bootstrap);
            if use_hiz && !hiz_bootstrap && !dirty_slots.is_empty() {
                for &slot in &dirty_slots {
                    if slot < c.cap {
                        q.write_buffer(&c.visibility.buf, u64::from(slot) * 4, &[0u8; 4]);
                    }
                }
            }
        }
        if use_hiz {
            if !hiz_settled {
                self.hiz_settled = !hiz_bootstrap;
                self.hiz_bootstrap = false;
            }
        } else {
            self.hiz_settled = false;
            self.hiz_bootstrap = true;
        }
        let culler = self.culler.as_ref().filter(|_| use_gpu_cull);
        let mut enc = d.create_command_encoder(&Default::default());
        let need_post_depth = post.is_some() && (env.needs_world_depth() || photo_fx);
        let scene_target = post.map_or(game_view, |p| &p.0);
        if let Some(culler) = culler.filter(|_| use_hiz && !hiz_settled) {
            // Exact 2-phase same-frame Hi-Z occlusion culling: zero 1-frame lag/popping.
            culler.encode_phase1(&mut enc, n, hiz_bootstrap);
            {
                let mut p1 = passes::scene_pass(
                    &mut enc,
                    scene_target,
                    scene_depth,
                    true,
                    "BTA Hi-Z phase 1 occluders",
                );
                p1.set_bind_group(0, &self.bind, &[]);
                self.draw_opaque_phase1(&mut p1, culler, n);
            }
            culler.encode_hiz(&mut enc);
            culler.encode_phase2(&mut enc, n);
            let mut pass = passes::scene_pass_continue(
                &mut enc,
                scene_target,
                scene_depth,
                need_post_depth,
                "BTA Hi-Z phase 2 scene and UI",
            );
            pass.set_bind_group(0, &self.bind, &[]);
            self.draw_opaque_phase2(&mut pass, culler, n);
            self.draw_sky(&mut pass, &env, false, &ranges);
            self.draw_blended_entities(&mut pass);
            self.draw_block_overlays(&mut pass, &ranges);
            self.draw_water(&mut pass, Some(culler), n);
            self.draw_translucent_and_hand(&mut pass, &ranges);
            if let Some((_, bind, _)) = post {
                drop(pass);
                pass = passes::scene_pass(
                    &mut enc,
                    game_view,
                    &self.depth,
                    false,
                    "BTA world post-processing and HUD",
                );
                if photo_fx {
                    pass.set_pipeline(&self.pipes.photo);
                    pass.set_bind_group(0, self.photo_bind.as_ref().unwrap(), &[]);
                } else {
                    pass.set_pipeline(&self.pipes.display);
                    pass.set_bind_group(0, bind, &[]);
                }
                pass.draw(0..3, 0..1);
                pass.set_bind_group(0, &self.bind, &[]);
            }
            if self.sprites.iter().any(|sprite| sprite.posed_block()) {
                drop(pass);
                pass = passes::model_ui_pass(&mut enc, game_view, &self.depth);
                pass.set_bind_group(0, &self.bind, &[]);
            }
            self.draw_ui(&mut pass);
        } else {
            if let Some(culler) = culler
                && !hiz_settled
                && (vis_dirty || culler_rebuilt)
            {
                culler.encode_single(&mut enc, n);
            }
            let mut pass = passes::scene_pass(
                &mut enc,
                scene_target,
                scene_depth,
                need_post_depth,
                "BTA scene and UI",
            );
            pass.set_bind_group(0, &self.bind, &[]);
            if !covered {
                self.draw_opaque(&mut pass, culler, n);
                self.draw_sky(&mut pass, &env, ortho.is_some(), &ranges);
                self.draw_blended_entities(&mut pass);
                self.draw_block_overlays(&mut pass, &ranges);
                self.draw_water(&mut pass, culler, n);
                self.draw_translucent_and_hand(&mut pass, &ranges);
            }
            if let Some((_, bind, _)) = post {
                drop(pass);
                pass = passes::scene_pass(
                    &mut enc,
                    game_view,
                    &self.depth,
                    false,
                    "BTA world post-processing and HUD",
                );
                if photo_fx {
                    pass.set_pipeline(&self.pipes.photo);
                    pass.set_bind_group(0, self.photo_bind.as_ref().unwrap(), &[]);
                } else {
                    pass.set_pipeline(&self.pipes.display);
                    pass.set_bind_group(0, bind, &[]);
                }
                pass.draw(0..3, 0..1);
                pass.set_bind_group(0, &self.bind, &[]);
            }
            if self.sprites.iter().any(|sprite| sprite.posed_block()) {
                drop(pass);
                pass = passes::model_ui_pass(&mut enc, game_view, &self.depth);
                pass.set_bind_group(0, &self.bind, &[]);
            }
            self.draw_ui(&mut pass);
        }
        if !previews.is_empty() {
            self.draw_preview(&mut enc, game_view, &previews);
        }
        if let Some((_, bind)) = final_color {
            let mut pass = passes::fullscreen_pass(&mut enc, &view, "BTA final color");
            pass.set_pipeline(&self.pipes.final_color);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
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
            resident_sections: self.scene.resident_count(),
            drawn_sections: if covered { 0 } else { self.drawn_sections },
            drawn_quads: if covered { 0 } else { self.drawn_quads },
            active_mesh_jobs: self.scene.active(),
            using_gpu_culling: culler.is_some(),
        })
    }
}
