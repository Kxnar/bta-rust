//! ScreenAchievements.drawBackgroundTiles and both native achievement pages.
//! The tile grid is seeded independently of the world's simulation RNG.
use super::{GuiContext, Ui, UiTexture};
use bta_core::rng::JavaRandom;

type Tile = &'static str;
const SPAWNER: Tile = "mobspawner";
const CHEST: Tile = "chest/planks/front";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Grid {
    nether: bool,
    seed: i64,
    origin: [i32; 2],
    size: [i32; 2],
}

#[derive(Clone, Debug, Default)]
pub(super) struct Backdrop {
    grid: Grid,
    shadow_width: f32,
    // Foreground, background. Empty texture names mean transparent cells.
    tiles: Vec<[Tile; 2]>,
}

fn string_hash(text: &str) -> i32 {
    text.bytes()
        .fold(0_i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)))
}

// Objects.hash(Random(world).nextLong(), Random(x).nextLong(), ~Random(y).nextLong())
fn tile_seed(world_long: i64, x: i32, y: i32) -> i64 {
    let values = [
        world_long,
        JavaRandom::new(i64::from(x)).next_long(),
        !JavaRandom::new(i64::from(y)).next_long(),
    ];
    i64::from(values.into_iter().fold(1_i32, |h, v| {
        h.wrapping_mul(31).wrapping_add((v ^ (v >> 32)) as i32)
    }))
}

fn jitter(r: &mut JavaRandom, bound: i32) -> i32 {
    r.next_int_bounded(bound) - r.next_int_bounded(bound)
}

fn tile(nether: bool, page_hash: i64, seed: i64, x: i32, y: i32) -> Tile {
    let mut r = JavaRandom::new(JavaRandom::new(seed).next_long().wrapping_add(page_hash));
    let ox = x + jitter(&mut r, 3);
    let oy = y + jitter(&mut r, 3);
    if oy >= 35 {
        return "bedrock";
    }
    if nether {
        return if r.next_int_bounded(50) < 10 {
            "ore/nethercoal/netherrack"
        } else if r.next_boolean() {
            "netherrack"
        } else {
            "cobbled_netherrack/normal"
        };
    }
    if oy <= -20 {
        return "sand";
    }
    if oy <= 2 {
        return "dirt";
    }
    macro_rules! host {
        ($rock:literal) => {
            [
                $rock,
                concat!("ore/coal/", $rock),
                concat!("ore/iron/", $rock),
                concat!("ore/gold/", $rock),
                concat!("ore/diamond/", $rock),
                concat!("ore/lapis/", $rock),
                concat!("ore/redstone/", $rock),
            ]
        };
    }
    let textures = if oy >= 27 {
        host!("basalt")
    } else if oy < 19 && ox <= 5 {
        host!("granite")
    } else if oy < 19 && ox >= 50 {
        host!("limestone")
    } else {
        host!("stone")
    };
    // WeightedRandomBag uses the original tile Y, not the jittered boundary.
    let weights = [
        300,
        15 * i32::from((2..=20).contains(&y)),
        15 * i32::from((2..=25).contains(&y)),
        3 * i32::from((20..=35).contains(&y)),
        i32::from((25..=35).contains(&y)),
        2 * i32::from((25..=35).contains(&y)),
        5 * i32::from((20..=35).contains(&y)),
    ];
    let roll =
        JavaRandom::new(r.next_long()).next_double() * f64::from(weights.iter().sum::<i32>());
    let mut total = 0;
    for (texture, weight) in textures.into_iter().zip(weights) {
        total += weight;
        if f64::from(total) >= roll {
            return texture;
        }
    }
    unreachable!()
}

impl Backdrop {
    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let [w, h] = self.grid.size;
        ((0..w).contains(&x) && (0..h).contains(&y)).then(|| (y * w + x) as usize)
    }
    fn generate(&mut self, grid: Grid) {
        self.grid = grid;
        let [ox, oy] = grid.origin;
        let [w, h] = grid.size;
        self.tiles.clear();
        let world_long = JavaRandom::new(grid.seed).next_long();
        let page_hash = i64::from(string_hash(if grid.nether {
            "gui.achievements.page.nether"
        } else {
            "gui.achievements.page.overworld"
        }));
        for y in oy..oy + h {
            for x in ox..ox + w {
                // Each layer starts with the same seed before post-processing.
                self.tiles
                    .push([tile(grid.nether, page_hash, tile_seed(world_long, x, y), x, y); 2]);
            }
        }
        let mut r = JavaRandom::new(grid.seed);
        if !grid.nether {
            r.set_seed(world_long.wrapping_add(page_hash));
            let (mut y, mut delta) = (5, 0);
            for x in -100..100 {
                delta = (delta + jitter(&mut r, 2)).clamp(-3, 3);
                if delta != 0 {
                    y += delta.signum() * r.next_int_bounded(delta.abs());
                }
                if y > -6 {
                    delta -= 1;
                }
                if y < -2 {
                    delta += 1;
                }
                y = y.min(0);
                for row in oy..=y {
                    if let Some(i) = self.index(x - ox, row - oy) {
                        self.tiles[i] = if row == y {
                            ["grass/side_colored_achievement", ""]
                        } else {
                            ["", ""]
                        };
                    }
                }
            }
        }
        let mut brick = None;
        for (chance, length, depth, spread, radius) in [(20, 20, 25, 4, 2), (10, 5, 10, 2, 0)] {
            let (mut cave, mut last_y) = (-1, 0);
            for x in -100..=100 {
                if r.next_int_bounded(chance) == 0 && cave <= 0 {
                    cave = length + jitter(&mut r, 5);
                }
                if cave > 0 {
                    last_y = depth + jitter(&mut r, spread);
                    let rad = radius + r.next_int_bounded(3);
                    for dx in -rad..rad {
                        for dy in -rad..rad {
                            // Test the cell's centre, using half-tile units.
                            if (2 * dx + 1).pow(2) + (2 * dy + 1).pow(2) < 4 * rad * rad
                                && let Some(i) = self.index(x + dx - ox, last_y + dy - oy)
                            {
                                self.tiles[i][0] = "";
                            }
                        }
                    }
                }
                if depth == 25 && cave == 0 && (-10..=40).contains(&x) {
                    brick = Some([x, last_y]);
                }
                cave -= 1;
            }
        }
        if !grid.nether {
            let mut position = |y, spread| {
                [
                    5 + r.next_int_bounded(20) + r.next_int_bounded(20),
                    y + r.next_int_bounded(spread),
                ]
            };
            self.dungeon(brick.unwrap_or_else(|| position(15, 10)), true);
            self.dungeon(position(5, 5), false);
        }
        for [front, back] in &mut self.tiles {
            if !front.is_empty() && *front != SPAWNER {
                *back = "";
            }
        }
    }

    fn dungeon(&mut self, [x, y]: [i32; 2], brick: bool) {
        // AchievementPageOverworld.PageStructure in layer, row, column order.
        let rows = if brick {
            [
                "bbbbbbb", "b     b", "b     b", "b  s cb", "bbbbbbb", "bbbbbbb", "bbbbbbb",
                "bbbbbbb", "bbbbbbb", "bbbbbbb",
            ]
        } else {
            [
                "ooomomo", "o     m", "m     o", "oc s  m", "mommmoo", "ooomooo", "omoomoo",
                "omommoo", "ooommoo", "ooooooo",
            ]
        };
        for (row, line) in rows.iter().enumerate() {
            let layer = row / 5;
            for (col, c) in line.bytes().enumerate() {
                let Some(i) = self.index(
                    x + col as i32 - self.grid.origin[0],
                    y + (row % 5) as i32 - self.grid.origin[1],
                ) else {
                    continue;
                };
                let slot = &mut self.tiles[i][layer];
                if slot.is_empty() && !matches!(c, b'c' | b's') {
                    continue;
                }
                *slot = match c {
                    b'b' => "brick_clay",
                    b'o' => "cobbled_stone",
                    b'm' => "cobbled_stone_mossy",
                    b'c' => CHEST,
                    b's' => SPAWNER,
                    _ => "",
                };
            }
        }
    }
}

#[test]
fn java_achievement_background_tiles() {
    // Pinned page methods with each IconCoordinate represented by its
    // block-relative texture name. Hash both BGLayer arrays in Java order.
    let cases = [
        (
            0,
            [
                3878659098575812238,
                5220862420997216401,
                -935125782347677221,
                -7234702057349016424,
            ],
        ),
        (
            123456789,
            [
                1848483412676843871,
                -5964165008921664572,
                4410584669884522302,
                7361689651934344961,
            ],
        ),
        (
            -88888888,
            [
                -4875812483273008362,
                5253922509195478851,
                -8186962107371253135,
                -4247436119314347617,
            ],
        ),
    ];
    for (seed, expected) in cases {
        for (i, hash) in expected.into_iter().enumerate() {
            let (origin, size) = if i % 2 == 0 {
                ([-15, -10], [78, 56])
            } else {
                ([9, 9], [32, 20])
            };
            let mut bg = Backdrop::default();
            bg.generate(Grid {
                nether: i >= 2,
                seed,
                origin,
                size,
            });
            let mut h = 0_i64;
            for layer in 0..2 {
                for cell in &bg.tiles {
                    h = h
                        .wrapping_mul(31)
                        .wrapping_add(i64::from(string_hash(cell[layer])));
                }
            }
            assert_eq!(h, hash, "{:?}", bg.grid);
        }
    }
}

// Rendering
impl Backdrop {
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        area: [f32; 4],
        page: usize,
        shift: [f64; 2],
        zoom: f64,
    ) {
        let [left, top, w, h] = area;
        let half = [w, h].map(|n| (f64::from(n) / (16. * zoom) + 2.) as i32 / 2 + 1);
        let grid = Grid {
            nether: page == 1,
            seed: ctx.sim.map_or(0, |sim| sim.world.generator.seed),
            origin: std::array::from_fn(|i| (shift[i].floor() as i32 + 288) / 16 - half[i]),
            size: half.map(|v| v * 2),
        };
        if self.grid != grid {
            self.generate(grid);
            // Java records the fade distance only when rebuilding the grid.
            self.shadow_width = (6. * zoom) as f32;
        }
        let start: [f32; 2] = std::array::from_fn(|i| {
            let center = f64::from(area[i]) + f64::from(area[i + 2]) / 2.;
            (center - zoom * (f64::from(half[i] * 16) + (shift[i] + 288.) % 16.)) as f32
        });
        ui.fill(
            area,
            if grid.nether {
                [0, 0, 0, 255]
            } else {
                [118, 182, 255, 255]
            },
        );
        let width = 16. * zoom as f32;
        let mut textures = std::collections::BTreeMap::new();
        for y in 0..grid.size[1] {
            let brightness = 0.6 - (grid.origin[1] + y) as f32 / 25. * 0.3;
            for x in 0..grid.size[0] {
                let px = start[0] + x as f32 * width;
                let py = start[1] + y as f32 * width;
                if px + width <= left || py + width <= top || px >= left + w || py >= top + h {
                    continue;
                }
                let [front, back] = self.tiles[(y * grid.size[0] + x) as usize];
                let rect = ui.px([px, py, width, width]);
                let shadow = if front.is_empty() { 0.65 } else { 0.65 * 0.5 };
                for (texture, multiplier) in [(back, shadow), (front, 1.)] {
                    if texture.is_empty() {
                        continue;
                    }
                    let layer = *textures.entry(texture).or_insert_with(|| {
                        ctx.assets
                            .atlas
                            .layer(&format!("minecraft:block/{texture}"))
                    });
                    // Color.floatToIntARGB truncates then masks each channel.
                    let shade = (brightness * multiplier * 255.) as i32 as u8;
                    ui.list.textured_rect(
                        rect,
                        UiTexture::Atlas(layer),
                        [0., 0., 1., 1.],
                        [shade, shade, shade, 255],
                    );
                }
                if !back.is_empty() && front.is_empty() {
                    self.shadows(ui, x, y, [px, py], zoom as f32);
                }
            }
        }
    }

    fn shadows(&self, ui: &mut Ui<'_>, x: i32, y: i32, [px, py]: [f32; 2], zoom: f32) {
        let solid = |dx, dy| {
            self.index(x + dx, y + dy)
                .is_some_and(|i| !self.tiles[i][0].is_empty())
        };
        // The recorded buffer is scaled again on draw. Diagonals fade
        // over a single triangle.
        let size = 16. * zoom;
        let fade = self.shadow_width * zoom;
        let mut draw = |rect, uv| ui.list.linear_fade(ui.px(rect), uv, [0, 0, 0, 128]);
        for (dx, dy) in [
            (0, -1),
            (-1, 0),
            (0, 1),
            (1, 0),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ] {
            if !solid(dx, dy) || (dx != 0 && dy != 0 && (solid(dx, 0) || solid(0, dy))) {
                continue;
            }
            let axis = |p: f32, d: i32| match d {
                -1 => (p, fade, 0., 1.),
                1 => (p + size - fade, fade, 1., 0.),
                _ => (p, size, 0., 0.),
            };
            let (x, w, u0, u1) = axis(px, dx);
            let (y, h, v0, v1) = axis(py, dy);
            draw([x, y, w, h], [u0, v0, u1, v1]);
        }
    }
}
