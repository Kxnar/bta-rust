//! Per-frame GPU globals, camera matrices, and environment uniform updates.

use super::*;

// WorldRenderer.renderHand translates OpenGL clip Z by -W after scaling it by
// 0.1. Converting to reversed [0, 1] gives W - 0.05 Z. The full scale
// matters for the tiny separation between the bow and its nocked arrow.
pub(super) fn hand_projection(fov: f32, aspect: f32, distance: f32) -> Mat4 {
    let mut projection = Mat4::perspective_rh_gl(fov, aspect, 0.05, (distance * 2.).max(0.1));
    projection.z_axis.z = -1.0 - 0.05 * projection.z_axis.z;
    projection.w_axis.z *= -0.05;
    projection
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Globals {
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
    terrain: [f32; 4],
    pub(super) aurora: [f32; 4],
    color_grade: [f32; 4],
    grade_channels: [f32; 4],
    screen_filters: [f32; 4],
}
pub(super) struct CameraMatrices {
    pub(super) eye: Vec3,
    pub(super) vp: Mat4,
    hand_projection: Mat4,
}
impl CameraMatrices {
    pub(super) fn new(ctx: &FrameCtx<'_>, config: &RendererConfig) -> Result<Self> {
        let camera = &ctx.frame.camera;
        let effects = &ctx.frame.effects;
        let [width, height] = ctx.dimensions;
        let eye = camera.camera_pos.as_vec3();
        let forward = camera
            .forward
            .try_normalize()
            .ok_or_else(|| anyhow::anyhow!("invalid camera direction"))?;
        let fov = config
            .vertical_fov_radians
            .unwrap_or(camera.vertical_fov_radians);
        ensure!(
            eye.is_finite()
                && camera.near > 0.
                && camera.near.is_finite()
                && (0.001..std::f32::consts::PI).contains(&fov),
            "invalid camera projection"
        );
        let up = if forward.y.abs() > 0.9999 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let aspect = width as f32 / height as f32;
        let ortho = effects.photo_ortho;
        let projection = match ortho {
            Some(o) => {
                let hh = o.half_height;
                let hw = hh * aspect;
                let depth = config.view_distance * 2.0;
                // Reversed-Z orthographic projection for BTA ScreenPhotoMode (near=-2F, far=+2F).
                Mat4::orthographic_rh(-hw, hw, -hh, hh, depth, -depth)
            }
            None => Mat4::perspective_infinite_reverse_rh(fov, aspect, camera.near),
        };
        let hand_fov_deg = effects.hand_fov_degrees(camera.underwater);
        let hand_projection =
            hand_projection(hand_fov_deg.to_radians(), aspect, config.view_distance);
        let mut view_m = Mat4::look_to_rh(eye, forward, up);
        if let Some(warp) = effects.screen.portal_warp_matrix() {
            view_m = warp * view_m;
        }
        if ortho.is_none() {
            view_m = ctx.frame.world.view_bob(false) * view_m;
        }
        let hurt = effects.screen.hurt.clamp(0., 1.);
        if hurt > 0. {
            // EntityRenderer.hurtCameraEffect: roll toward the attacker.
            let tilt = (hurt.powi(4) * std::f32::consts::PI).sin() * 14.;
            let yaw = effects.screen.hurt_yaw.to_radians();
            view_m = Mat4::from_rotation_y(-yaw)
                * Mat4::from_rotation_z(-tilt.to_radians())
                * Mat4::from_rotation_y(yaw)
                * view_m;
        }
        let vp = projection * view_m;
        Ok(Self {
            eye,
            vp,
            hand_projection,
        })
    }
}
pub(super) struct Environment {
    pub(super) atmosphere: bta_world::AtmosphereState,
    pub(super) plan: sky::SkyPlan,
    pub(super) fog_hidden: bool,
    pub(super) globals: Globals,
}
impl Environment {
    pub(super) fn sample(
        ctx: &FrameCtx<'_>,
        matrices: &CameraMatrices,
        scene: &Scene,
        g: &GpuContext,
        n: u32,
        config: &RendererConfig,
        post: crate::PostProcessing,
    ) -> Self {
        let frame = ctx.frame;
        let world = &frame.world;
        let effects = &frame.effects;
        let camera = &frame.camera;
        let [width, height] = ctx.dimensions;
        let ortho = effects.photo_ortho;
        let CameraMatrices {
            eye,
            vp,
            hand_projection,
        } = *matrices;
        let sky_darkness = effects
            .sky_darkness
            .unwrap_or_else(|| world.season.sky_darkness(world.partial_tick));

        let dist = ctx.view_distance;
        let camera_light = |p: Vec3| {
            let [x, y, z] = p.floor().as_ivec3().to_array();
            let pos = bta_world::BlockPos { x, y, z };
            match world.source {
                Some(w) if w.height(x, z).is_some() => w.packed_light(pos),
                Some(_) => 0xf0,
                None => scene.camera_light(pos),
            }
        };
        let world_at = |x: i32, z: i32| world.source.and_then(|w| w.temperature_at(x, z));
        let (ex, ez) = (eye.x.floor() as i32, eye.z.floor() as i32);
        let temperature = world_at(ex, ez);
        let nether_fog_rgb = ctx.assets.colormaps.get("fog", "nether").map(|cm| {
            let t = temperature.unwrap_or(1.0);
            let c = cm.sample(t, 0.0);
            [
                ((c >> 16) & 255) as f32 / 255.,
                ((c >> 8) & 255) as f32 / 255.,
                (c & 255) as f32 / 255.,
            ]
        });
        let base = world
            .atmosphere
            .unwrap_or_else(|| sky::atmosphere(frame, dist, temperature.map(|t| t as f32)));
        let in_lava = effects.screen.in_lava;
        let (mut atmosphere, mut plan) =
            sky::finalize(base, ctx, nether_fog_rgb, camera_light(eye), sky_darkness);
        plan.clouds &= config.clouds;
        atmosphere.cloud_height += config.cloud_height_offset;
        let fog_hidden = camera.underwater || in_lava;
        let fog = if in_lava {
            [0.6, 0.1, 0.]
        } else if camera.underwater {
            // FogManager with biome water: the water colour at half brightness.
            let water = if config.mesh_options.biome_water {
                ctx.assets
                    .colormaps
                    .water()
                    .map_or(0x3f76e4, |m| m.sample(temperature.unwrap_or(0.5), 0.5))
            } else if effects.dimension == Dimension::Nether {
                0x660a0a
            } else {
                0x0a0a66
            };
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
        } else if camera.underwater {
            1.
        } else if !config.fog {
            4.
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
        let display_gamma_exp = 1.5 - effects.display_gamma.clamp(0.0, 1.0);
        let display_flags = u32::from(g.format().is_srgb())
            | (u32::from(display_gamma_exp != 1.0) << 1)
            | ((effects.colorblind as u32 & 7) << 2)
            | (u32::from(post.active()) << 5);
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
                (world.season.time.rem_euclid(240000) as f32 + world.partial_tick) * 0.025,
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
                effects.weather.precipitation.clamp(0., 1.),
                dist * config.cloud_distance_scale,
            ],
            aurora: [0., ctx.frame.world.partial_tick, 0., 0.],
            terrain: [
                f32::from(effects.terrain_mipmap_levels.min(4)),
                2048. / ctx.assets.gui_sprites.clouds.width.max(1) as f32,
                u8::from(config.frustum_culling) as f32,
                0.,
            ],
            post: [
                display_gamma_exp,
                (effects.colorblind as u32) as f32,
                u8::from(ortho.is_some()) as f32,
                effects.rainbow_alpha.clamp(0.0, 1.0),
            ],
            color_grade: [
                post.brightness,
                post.contrast,
                post.exposure,
                post.saturation,
            ],
            grade_channels: [
                post.channels[0],
                post.channels[1],
                post.channels[2],
                post.heat_haze,
            ],
            screen_filters: [
                f32::from(u8::from(post.fxaa)),
                f32::from(post.bloom.min(2)),
                post.time,
                0.0,
            ],
        };
        Self {
            atmosphere,
            plan,
            fog_hidden,
            globals,
        }
    }
    pub(super) fn needs_world_post(&self) -> bool {
        self.globals.flags[2] & (1 << 5) != 0
    }

    pub(super) fn needs_world_depth(&self) -> bool {
        self.globals.grade_channels[3] > 0.0
    }

    pub(super) fn needs_final_color(&self) -> bool {
        self.globals.flags[2] & 0b11110 != 0
    }
}
