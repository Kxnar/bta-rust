//! ItemMap, ItemMapSavedData and SavedDataStorage (8.0.1).
use super::Sim;
use crate::{BlockPos, ItemData, ItemStack, World};
use bta_core::nbt::{self, NbtTag as Tag};
use std::{collections::BTreeMap, fs, io, path::Path, sync::Arc};

pub const MAP: u16 = 16486;
const AREA: usize = 128 * 128;
#[derive(Default)]
pub(super) struct Maps {
    pages: BTreeMap<(i16, u8), Page>,
    last_id: Option<i16>,
    error: Option<io::Error>,
}
struct Page {
    center: [i32; 2],
    dimension: i32,
    scale: u8,
    tick: i32,
    colors: Arc<[u8; AREA]>,
    dirty: bool,
    root: Tag,
    marker: Option<[i8; 3]>,
}
#[derive(Clone, Debug)]
pub struct HeldMap {
    pub colors: Arc<[u8; AREA]>,
    pub marker: Option<[i8; 3]>,
    pub flags: Vec<([i8; 2], [u8; 9])>,
}
fn scale(stack: ItemStack) -> Option<u8> {
    if stack.id != MAP {
        return None;
    }
    let data = stack.data.get();
    if !matches!(data.get("initialized"),Some(Tag::Byte(n)) if *n!=0) {
        return None;
    }
    Some(match data.get("scale") {
        Some(Tag::Byte(s)) => (*s).clamp(0, 4) as u8,
        _ => 3,
    })
}
/// RecipeEntryMapDuplication counts occupied blank slots, not individual maps.
pub fn duplicate_result(grid: &[Option<ItemStack>; 9]) -> Option<ItemStack> {
    let mut source = None;
    let mut blanks = 0;
    for &stack in grid.iter().flatten() {
        if stack.id != MAP || stack.count == 0 {
            return None;
        }
        if scale(stack).is_some() {
            if source.replace(stack).is_some() {
                return None;
            }
        } else {
            blanks += 1;
        }
    }
    let original = source?;
    (blanks > 0).then_some(ItemStack {
        count: blanks + 1,
        ..original
    })
}

pub fn duplicate(grid: &mut [Option<ItemStack>; 9]) -> Option<ItemStack> {
    let result = duplicate_result(grid)?;
    for slot in grid {
        crate::inventory::consume(slot, 1);
    }
    Some(result)
}

fn waypoint_pos(t: &Tag) -> Option<BlockPos> {
    Some(BlockPos {
        x: t.get_int("xPos")?,
        y: t.get_int("yPos")?,
        z: t.get_int("zPos")?,
    })
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid map data")
}
fn filename(id: i16, s: u8) -> String {
    format!("map_{id}_scale_{s}.dat")
}
fn replace(path: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    let tmp = path.with_extension("dat.tmp");
    write(&tmp)?;
    fs::rename(tmp, path)
}
impl Maps {
    fn allocate(&mut self, world: &World) -> io::Result<i16> {
        let Some(storage) = &world.storage else {
            let id = self.last_id.unwrap_or(-1).wrapping_add(1);
            self.last_id = Some(id);
            return Ok(id);
        };
        let dir = storage.map_directory();
        fs::create_dir_all(&dir)?;
        let path = dir.join("idcounts.dat");
        let (name, Tag::Compound(mut data)) = (if path.try_exists()? {
            nbt::read_named_root(fs::File::open(&path)?)?
        } else {
            (String::new(), Tag::Compound(Default::default()))
        }) else {
            return Err(invalid());
        };
        let id = match data.get("map") {
            None => 0,
            Some(Tag::Short(n)) => n.wrapping_add(1),
            _ => return Err(invalid()),
        };
        data.insert("map".into(), Tag::Short(id));
        replace(&path, |p| {
            nbt::write_named_root(fs::File::create(p)?, &name, &Tag::Compound(data))
        })?;
        Ok(id)
    }
    fn create(&mut self, id: i16, center: [i32; 2], dimension: i32) {
        for s in 0..5 {
            self.pages.insert((id, s), Page::new(center, dimension, s));
        }
    }
    fn ensure(&mut self, id: i16, world: &World, spawn: [i32; 2]) -> io::Result<()> {
        if self.pages.contains_key(&(id, 4)) {
            return Ok(());
        }
        let dir = world.storage.as_ref().map(|s| s.map_directory());
        let mut pages = Vec::new();
        for s in 0..5 {
            let mut page = Page::new(spawn, world.generator.world_type.dimension(), s);
            if let Some(dir) = &dir {
                let path = dir.join(filename(id, s));
                if path.try_exists()? {
                    page = Page::read(&path)?;
                } else if s == 3 && dir.join(format!("map_{id}.dat")).try_exists()? {
                    page = Page::read(&dir.join(format!("map_{id}.dat")))?;
                    page.dirty = true;
                    self.create(id, page.center, page.dimension);
                    self.pages.insert((id, 3), page);
                    return Ok(());
                }
            }
            pages.push(page)
        }
        for p in pages.into_iter().enumerate() {
            self.pages.insert((id, p.0 as u8), p.1);
        }
        Ok(())
    }
    pub(super) fn save(&mut self, world: &World) -> io::Result<()> {
        let Some(storage) = &world.storage else {
            return Ok(());
        };
        for (&(id, s), page) in &mut self.pages {
            if !page.dirty {
                continue;
            }
            let dir = storage.map_directory();
            fs::create_dir_all(&dir)?;
            let tag = page.tag();
            replace(&dir.join(filename(id, s)), |p| {
                nbt::write_gzip_file(p, "", &tag)
            })?;
            page.dirty = false;
        }
        Ok(())
    }
}
impl Page {
    fn new(center: [i32; 2], dimension: i32, scale: u8) -> Self {
        Self {
            center,
            dimension,
            scale,
            tick: 0,
            colors: Arc::new([0; AREA]),
            dirty: true,
            marker: None,
            root: Tag::compound([(
                "data",
                Tag::compound([(
                    "Waypoints",
                    Tag::List {
                        elem_tag: 10,
                        items: vec![],
                    },
                )]),
            )]),
        }
    }
    fn read(path: &Path) -> io::Result<Self> {
        let (_, root) = nbt::read_gzip_file(path)?;
        let d = root.get("data").ok_or_else(invalid)?;
        let mut p = Self::new(
            [
                d.get_int("xCenter").ok_or_else(invalid)?,
                d.get_int("zCenter").ok_or_else(invalid)?,
            ],
            d.get_int("dimension")
                .or_else(|| d.get_byte("dimension").map(i32::from))
                .unwrap_or(0),
            d.get_byte("scale").ok_or_else(invalid)?.clamp(0, 4) as u8,
        );
        let w = d.get_short("width").ok_or_else(invalid)? as usize;
        let h = d.get_short("height").ok_or_else(invalid)? as usize;
        let bytes = d.get_byte_array("colors").ok_or_else(invalid)?;
        if !(1..=128).contains(&w) || !(1..=128).contains(&h) || bytes.len() != w * h {
            return Err(invalid());
        }
        for (row, line) in bytes.chunks_exact(w).enumerate() {
            let start = (row + (128 - h) / 2) * 128 + (128 - w) / 2;
            Arc::make_mut(&mut p.colors)[start..start + w].copy_from_slice(line);
        }
        p.root = root;
        p.dirty = false;
        Ok(p)
    }
    fn waypoints(&mut self) -> Option<&mut Vec<Tag>> {
        let Tag::Compound(root) = &mut self.root else {
            return None;
        };
        let Tag::Compound(data) = root.get_mut("data")? else {
            return None;
        };
        let Tag::List { items, elem_tag } =
            data.entry("Waypoints".into()).or_insert_with(|| Tag::List {
                elem_tag: 10,
                items: vec![],
            })
        else {
            return None;
        };
        if items.is_empty() {
            *elem_tag = 10;
        }
        Some(items)
    }
    fn tag(&self) -> Tag {
        let mut root = self.root.clone();
        let Tag::Compound(fields) = &mut root else {
            unreachable!()
        };
        let Some(Tag::Compound(data)) = fields.get_mut("data") else {
            unreachable!()
        };
        for (k, v) in [
            ("xCenter", Tag::Int(self.center[0])),
            ("zCenter", Tag::Int(self.center[1])),
            ("dimension", Tag::Int(self.dimension)),
            ("scale", Tag::Byte(self.scale as i8)),
            ("width", Tag::Short(128)),
            ("height", Tag::Short(128)),
            ("colors", Tag::ByteArray(self.colors.to_vec())),
        ] {
            data.insert(k.into(), v);
        }
        root
    }
}
impl Sim {
    pub fn held_map(&self) -> Option<HeldMap> {
        let stack = self.inventory.held()?;
        let page = self.maps.pages.get(&(stack.meta, scale(stack)?))?;
        let flags = page
            .root
            .get("data")?
            .get_list("Waypoints")
            .unwrap_or_default()
            .iter()
            .filter_map(|t| {
                Some((
                    [t.get_byte("MapCoordX")?, t.get_byte("MapCoordZ")?],
                    t.get_byte_array("Colors")?.try_into().ok()?,
                ))
            })
            .collect();
        Some(HeldMap {
            colors: page.colors.clone(),
            marker: page.marker,
            flags,
        })
    }
    fn ensure_map(&mut self, id: i16) -> io::Result<()> {
        let spawn = self.world.storage.as_ref().map_or(
            [
                self.spawn_position.x.floor() as i32,
                self.spawn_position.z.floor() as i32,
            ],
            |st| [st.level.spawn_x, st.level.spawn_z],
        );
        self.maps.ensure(id, &self.world, spawn)
    }
    pub(super) fn mark_map_flag(&mut self, p: BlockPos, stack: ItemStack) -> bool {
        if scale(stack).is_none() {
            return false;
        }
        let Some((pixels, dyes)) = self.flag(p) else {
            return false;
        };
        if let Err(e) = self.ensure_map(stack.meta) {
            self.maps.error = Some(e);
            return true;
        }
        // TileEntityFlag.getColor clamps the final samples (24,16) to (23,15).
        let mut colors = vec![15; 9];
        for (i, color) in colors.iter_mut().enumerate() {
            let index = pixels[[0, 12, 23][i / 3] + 24 * [0, 8, 15][i % 3]];
            if let Some(Some(dye)) = dyes.get(index.wrapping_sub(1) as usize)
                && dye.id == crate::ids::DYE
            {
                *color = dye.meta as u8;
            }
        }
        for s in 0..5 {
            let page = self.maps.pages.get_mut(&(stack.meta, s)).unwrap();
            let [x, z] = [p.x - page.center[0], p.z - page.center[1]]
                .map(|d| d as f32 / (1 << page.scale) as f32);
            let Some(flags) = page.waypoints() else {
                continue;
            };
            if flags.len() >= 32 {
                break;
            }
            if x.abs() > 64. || z.abs() > 64. {
                continue;
            }
            let coord = |v: f32| Tag::Byte((v * 2. + 0.5) as i32 as i8);
            flags.push(Tag::compound([
                ("MapCoordX", coord(x)),
                ("MapCoordZ", coord(z)),
                ("xPos", Tag::Int(p.x)),
                ("yPos", Tag::Int(p.y)),
                ("zPos", Tag::Int(p.z)),
                ("Colors", Tag::ByteArray(colors.clone())),
            ]));
            page.dirty = true;
        }
        true
    }
    pub(super) fn use_map(&mut self) -> bool {
        let Some(mut stack) = self.inventory.held().filter(|s| s.id == MAP) else {
            return false;
        };
        let mut data = (*stack.data.get()).clone();
        let mut insert = false;
        if let Some(s) = scale(stack) {
            data.insert(
                "scale".into(),
                Tag::Byte(((s + if self.player.crouched { 1 } else { 4 }) % 5) as i8),
            );
        } else {
            stack.meta = match self.maps.allocate(&self.world) {
                Ok(n) => n,
                Err(e) => {
                    self.maps.error = Some(e);
                    return true;
                }
            };
            insert = stack.count > 1;
            stack.count = 1;
            let p = self.player.position;
            self.maps.create(
                stack.meta,
                [p.x.floor() as i32 & !15, p.z.floor() as i32 & !15],
                self.world.generator.world_type.dimension(),
            );
            data.insert("initialized".into(), Tag::Byte(1));
        }
        stack.data = ItemData::intern(data);
        if insert {
            self.inventory.take_one();
            self.inventory.insert(stack, &self.registry);
        } else {
            self.inventory.slots[self.inventory.active_slot_index()] = Some(stack)
        }
        true
    }
    pub(super) fn tick_maps(&mut self, advance: bool) -> io::Result<()> {
        if let Some(e) = self.maps.error.take() {
            return Err(e);
        }
        for slot in 0..self.inventory.slots.len() {
            let Some(stack) = self.inventory.slots[slot] else {
                continue;
            };
            let Some(s) = scale(stack) else { continue };
            self.ensure_map(stack.meta)?;
            if advance {
                for zoom in 0..5 {
                    let page = self.maps.pages.get_mut(&(stack.meta, zoom)).unwrap();
                    let Some(flags) = page.waypoints() else {
                        continue;
                    };
                    if let Some(i) = flags.iter().position(|t| {
                        let Some(p) = waypoint_pos(t) else {
                            return false;
                        };
                        let delta = self.player.position
                            - glam::DVec3::new(p.x as f64, p.y as f64, p.z as f64);
                        delta.length_squared() <= 256.
                            && self.world.height(p.x, p.z).is_some()
                            && self.world.block(p) != 712
                    }) {
                        flags.remove(i);
                        page.dirty = true;
                    }
                }
            }
            let page = self.maps.pages.get_mut(&(stack.meta, s)).unwrap();
            let pos = self.player.position;
            if self.world.generator.world_type.dimension() != page.dimension {
                page.marker = None;
                continue;
            }
            let delta = [pos.x - page.center[0] as f64, pos.z - page.center[1] as f64];
            let factor = 1 << page.scale;
            let [x, z] = delta
                .map(|v| ((v as f32 / factor as f32 * 2.) as f64 + 0.5).clamp(-128., 127.) as i8);
            // inventoryTick runs both the five-scale loop and the selected-page path.
            for _ in 0..2 {
                let rot = if page.dimension == 1 {
                    let n = page.tick / 10;
                    (n.wrapping_mul(n)
                        .wrapping_mul(34187121)
                        .wrapping_add(n.wrapping_mul(121))
                        >> 15
                        & 15) as i8
                } else {
                    ((self.player.yaw % 360. * 16. / 360. + 0.5).floor() as i8) % 16
                };
                page.marker = Some([x, z, rot]);
                if advance && slot == self.inventory.active_slot_index() {
                    page.update(&self.world, delta.map(|v| v.floor() as i32 / factor + 64));
                }
            }
        }
        Ok(())
    }
}

impl Page {
    fn update(&mut self, world: &World, [cx, cz]: [i32; 2]) {
        let size = 1 << self.scale;
        let ceiling = world.generator.world_type.has_ceiling();
        let r = 128 / size / if ceiling { 2 } else { 1 };
        self.tick = self.tick.wrapping_add(1);
        if !(-r..128 + r).contains(&cx) || !(-r..128 + r).contains(&cz) {
            return;
        }
        let mut counts = Counts::default();
        for x in (cx - r + 1).max(0)..(cx + r).min(128) {
            if x & 15 != self.tick & 15 {
                continue;
            }
            let mut last = None;
            for z in (cz - r - 1).max(-1)..(cz + r).min(128) {
                let bx = (self.center[0] / size + x - 64) * size;
                let bz = (self.center[1] / size + z - 64) * size;
                if world.height(bx, bz).is_none() {
                    last = None;
                    continue;
                }
                let (height, color, water) = if ceiling {
                    let n = bx.wrapping_add(bz.wrapping_mul(231871));
                    let bit = n
                        .wrapping_mul(n)
                        .wrapping_mul(31287121)
                        .wrapping_add(n.wrapping_mul(11))
                        >> 20
                        & 1;
                    (100., 10 + bit as u8, 0)
                } else {
                    counts.sample(world, bx, bz, size)
                };
                let Some(previous) = last.replace(height) else {
                    continue;
                };
                let dist = (x - cx).pow(2) + (z - cz).pow(2);
                let parity = (x + z) & 1;
                if z < 0 || dist >= r * r || (dist > (r - 2).pow(2) && parity == 0) {
                    continue;
                }
                let shade = if color == 12 {
                    let d = water as f64 * 0.1 + parity as f64 * 0.2;
                    if d < 0.5 {
                        2
                    } else if d > 0.9 {
                        0
                    } else {
                        1
                    }
                } else {
                    let d =
                        (height - previous) * 4. / (size + 4) as f64 + (parity as f64 - 0.5) * 0.4;
                    if d > 0.6 {
                        2
                    } else if d < -0.6 {
                        0
                    } else {
                        1
                    }
                };
                let i = (x + 128 * z) as usize;
                let pixel = color << 2 | shade;
                if self.colors[i] != pixel {
                    Arc::make_mut(&mut self.colors)[i] = pixel;
                    self.dirty = true
                }
            }
        }
    }
}
// Fastutil's Int2ObjectOpenHashMap iterates zero first, then occupied slots
// backwards. Its iteration order decides equal block counts.
#[derive(Default)]
struct Counts {
    slots: Vec<Option<(u16, u16)>>,
    used: usize,
    samples: Vec<(u16, u8)>,
}
impl Counts {
    fn add(&mut self, id: u16, n: u16) {
        let mask = self.slots.len() - 2;
        let hash = (id as u32).wrapping_mul(0x9e3779b9);
        let mut i = if id == 0 {
            mask + 1
        } else {
            (hash ^ (hash >> 16)) as usize & mask
        };
        while let Some((key, count)) = &mut self.slots[i] {
            if *key == id {
                *count += n;
                return;
            }
            i = (i + 1) & mask;
        }
        self.slots[i] = Some((id, n));
        self.used += 1;
        if self.used > (mask + 1) * 3 / 4 {
            let old = std::mem::replace(&mut self.slots, vec![None; 2 * (mask + 1) + 1]);
            self.used = 0;
            for (key, count) in old.into_iter().rev().flatten() {
                self.add(key, count)
            }
        }
    }
    fn sample(&mut self, world: &World, bx: i32, bz: i32, size: i32) -> (f64, u8, i32) {
        self.slots.resize(33, None);
        self.slots.fill(None);
        self.samples.clear();
        self.used = 0;
        let (mut total, mut water) = (0, 0);
        for x in bx..bx + size {
            for z in bz..bz + size {
                let mut p = BlockPos {
                    x,
                    y: world.height(x, z).unwrap_or(0),
                    z,
                };
                let mut id = 0;
                if p.y > 0 {
                    loop {
                        id = world.block(p);
                        if p.y <= 0 || material(id) != 0 {
                            break;
                        }
                        p.y -= 1;
                    }
                    if matches!(id, 270 | 271) {
                        let mut q = p;
                        water += 1;
                        while q.y > 1 && matches!(world.block(q), 270 | 271) {
                            q.y -= 1;
                            water += 1;
                        }
                    }
                }
                total += p.y;
                self.add(id, 1);
                self.samples.push((id, world.meta(p)));
            }
        }
        let (id, _) = self
            .slots
            .iter()
            .flatten()
            .max_by_key(|(_, n)| *n)
            .copied()
            .unwrap();
        let mut metas = [0u16; 256];
        let mut best = 0;
        for &(key, m) in &self.samples {
            if key == id {
                let m = m as usize;
                metas[m] += 1;
                if metas[m] > metas[best] || (metas[m] == metas[best] && m < best) {
                    best = m
                }
            }
        }
        let meta = best as u8;
        let color = match id {
            51 | 81 | 110 | 850..=853 => 48 + if meta < 16 { meta } else { 0 },
            154 | 171 | 493 | 573 | 594 | 595 | 681 | 683 => 48 + (meta >> 4),
            700 if meta != 0 => 42,
            _ => material(id),
        };
        (
            total as f64 / (size * size) as f64,
            color,
            water / (size * size),
        )
    }
}

// MaterialColor.id from Blocks.blocksList in the pinned 8.0.1 JVM.
// RGB alone loses the distinction between metal and wool.
fn material(id: u16) -> u8 {
    match id {
        200..=201 | 240..=243 | 320..=321 => 1,
        30 | 123 | 142 | 174..=175 | 250 | 1000 | 1085 => 2,
        110..=111 | 620 | 891 | 910 => 3,
        232..=233 | 272..=273 | 580 => 4,
        730..=731 => 5,
        550 | 600 | 631..=632 | 890 => 6,
        290..=291
        | 295..=296
        | 298
        | 310..=319
        | 323..=324
        | 690..=691
        | 721
        | 750
        | 793
        | 1060..=1061 => 7,
        720 | 740 => 8,
        760 => 9,
        220 | 226 | 700 => 10,
        1
        | 10..=11
        | 40
        | 121..=122
        | 131
        | 141
        | 143..=144
        | 156
        | 161..=162
        | 173
        | 251
        | 260..=261
        | 350
        | 360
        | 370
        | 380
        | 390
        | 400
        | 410
        | 490
        | 492
        | 500..=501
        | 520..=523
        | 560
        | 660..=661
        | 670..=671
        | 850..=853
        | 860
        | 1010..=1011
        | 1116..=1117 => 11,
        270..=271 => 12,
        50..=51
        | 70
        | 80..=81
        | 90..=91
        | 100
        | 140
        | 154
        | 160
        | 171
        | 280..=287
        | 322
        | 491
        | 493
        | 530
        | 570
        | 573
        | 590..=591
        | 594..=595
        | 610..=611
        | 650
        | 680..=683
        | 710..=714
        | 772
        | 780
        | 900
        | 1072 => 13,
        3
        | 13
        | 17
        | 42
        | 127
        | 149
        | 152
        | 158
        | 165
        | 168
        | 352
        | 362
        | 372
        | 382
        | 392
        | 402
        | 412
        | 862
        | 1014..=1015
        | 1101
        | 1111 => 14,
        4
        | 14
        | 18
        | 41
        | 128
        | 150
        | 153
        | 157
        | 166
        | 169
        | 353
        | 363
        | 373
        | 383
        | 393
        | 403
        | 413
        | 861
        | 1016..=1017
        | 1102
        | 1112 => 15,
        2
        | 12
        | 16
        | 43
        | 46
        | 126
        | 148
        | 151
        | 159
        | 164
        | 167
        | 351
        | 361
        | 371
        | 381
        | 391
        | 401
        | 411
        | 421
        | 863
        | 1012..=1013
        | 1025
        | 1035
        | 1100
        | 1110 => 16,
        7
        | 15
        | 44
        | 132
        | 176..=177
        | 354
        | 364
        | 374
        | 384
        | 394
        | 404
        | 414
        | 865
        | 1001..=1003
        | 1077..=1078
        | 1103
        | 1113 => 17,
        5 | 20..=21 | 129 | 145 | 147 | 163 | 1018..=1021 | 1030 | 1118 => 18,
        6 | 130 | 155 | 172 | 722 | 864 | 1070..=1071 | 1075..=1076 | 1119 => 19,
        45 | 420 | 436 | 561 | 800..=809 | 866 | 1040..=1041 | 1079..=1080 | 1104 | 1114 => 20,
        120 | 146 | 170 => 21,
        133 | 431 | 571 | 592..=593 | 1004 | 1050 => 30,
        124 | 432 | 601 | 1005 | 1051 => 31,
        125 | 433 | 640..=641 | 1007 | 1053 => 32,
        430 | 440 => 33,
        135 | 439 | 1008 | 1054 => 34,
        136 | 438 | 1009 | 1055 => 35,
        434 | 450 | 460..=461 | 510..=512 => 36,
        134 | 437 | 524..=525 | 574 | 598..=599 | 662..=663 | 892 | 1006 | 1052 => 37,
        137 | 435 | 999 | 1049 => 38,
        221..=222 => 40,
        202 | 210 => 41,
        225 => 42,
        293 => 43,
        299 => 44,
        292 => 45,
        300 => 46,
        294 | 297 => 47,
        335 | 790..=792 | 841 => 49,
        334 => 51,
        230..=231 | 330 | 820 | 1062..=1063 | 1092 | 1098 => 52,
        770..=771 => 53,
        332 => 54,
        723 | 741 => 55,
        831 => 56,
        333 | 422 | 830 | 867 | 1032..=1034 | 1036..=1039 | 1081..=1082 | 1105 | 1115 => 58,
        340 | 810..=811 | 1031 => 60,
        331 | 341 | 821..=827 | 998 | 1048 => 62,
        180 | 1065 | 1086..=1091 => 63,
        _ => 0,
    }
}
/// MaterialColor.getColorFromIndex, including unassigned slots.
pub const PALETTE: [u32; 64] = [
    0, 8368696, 16247203, 10987431, 16711680, 10526975, 10987431, 31744, 16777215, 10791096,
    8872261, 7368816, 4210943, 6837042, 14273434, 13345147, 3026478, 10991308, 15395552, 7236499,
    7016467, 8144182, 0, 0, 0, 0, 0, 0, 0, 0, 15527148, 16643670, 1984679, 1315860, 8182073,
    16043475, 9633792, 4276545, 8709087, 0, 11693101, 11507802, 4795920, 6526066, 9605952, 2440229,
    6320915, 12808079, 16777215, 15233318, 11813826, 5930698, 13878623, 5550671, 14380941, 4737096,
    9871006, 3770262, 8144091, 2175465, 7221788, 2515750, 248722484, 131586,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        WorldType,
        ids::{AIR, DYE},
    };

    #[test]
    fn wiki_map_centers_on_chunk_and_tracks_flag_until_broken() {
        let mut sim = Sim::new(World::new(17, WorldType::Flat)).unwrap();
        sim.player.position = glam::DVec3::new(-0.5, 7., 19.5);
        let pos = BlockPos { x: -2, y: 7, z: 21 };
        sim.world.ensure_chunk(pos.chunk()).unwrap();
        sim.inventory.slots[0] = Some(ItemStack::new(MAP, 1));
        assert!(sim.use_map());
        let map = sim.inventory.held().unwrap();
        assert_eq!(sim.maps.pages[&(map.meta, 3)].center, [-16, 16]);
        sim.world.set_block(pos, 712, 0);
        let dyes = [Some(ItemStack::with_meta(DYE, 1, 4)), None, None];
        assert!(sim.set_flag(pos, [1; 384], dyes));
        assert!(sim.mark_map_flag(pos, map));
        assert!(sim.set_flag(pos, [0; 384], dyes));
        sim.tick_maps(true).unwrap();
        assert_eq!(sim.held_map().unwrap().flags, [([4, 1], [4; 9])]);
        sim.world.set_block(pos, AIR, 0);
        sim.tick_maps(true).unwrap();
        assert!(sim.held_map().unwrap().flags.is_empty());
    }
}
