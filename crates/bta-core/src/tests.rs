use crate::{
    chunk::ChunkData,
    nbt::{self, NbtTag as T},
    pos::Aabb,
    region::RegionFile,
    rng::JavaRandom,
};
use std::{fs, io::Write};
#[test]
fn extended_nbt_wire_bytes() {
    for (tag, id, payload) in [
        (
            T::ShortArray(vec![260, 2]),
            11,
            vec![0, 0, 0, 2, 4, 1, 2, 0],
        ),
        (
            T::DoubleArray(vec![-2.5]),
            12,
            vec![0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 4, 192],
        ),
        (
            T::LongArray(vec![0x123456789abcdef]),
            13,
            vec![0, 0, 0, 1, 0xef, 0xcd, 0xab, 0x89, 0x67, 0x45, 0x23, 1],
        ),
    ] {
        let mut wire = vec![];
        nbt::write_named_root(&mut wire, "", &tag).unwrap();
        assert_eq!(wire, [vec![id, 0, 0], payload].concat());
        assert_eq!(nbt::read_named_root(&wire[..]).unwrap().1, tag);
    }
}
#[test]
fn modified_utf_and_empty_list() {
    let s = "A\0🦀";
    let mut b = vec![];
    let t = T::String(s.into());
    nbt::write_named_root(&mut b, s, &t).unwrap();
    let encoded = [0, 9, 65, 0xc0, 0x80, 0xed, 0xa0, 0xbe, 0xed, 0xb6, 0x80];
    assert_eq!(b, [&[8][..], &encoded, &encoded].concat());
    assert_eq!(nbt::read_named_root(&b[..]).unwrap(), (s.into(), t));
    assert!(nbt::read_named_root(&[8, 0, 0, 0, 3, 0xed, 0xa0, 0xbe][..]).is_err());
    for elem_tag in 0..=13 {
        let t = T::List {
            elem_tag,
            items: vec![],
        };
        let b = nbt::write_zlib_bytes("list", &t).unwrap();
        assert_eq!(nbt::read_zlib_bytes(&b).unwrap(), ("list".into(), t))
    }
}
#[test]
fn java_random_sequences() {
    let mut r = JavaRandom::new(0);
    assert_eq!(r.next_int(), -1155484576);
    assert_eq!(r.next_int(), -723955400);
    r.set_seed(0);
    assert_eq!(r.next_long(), -4962768465676381896);
    r.set_seed(0);
    assert_eq!(r.next_double(), 0.730967787376657);
    r.set_seed(0);
    assert_eq!(r.next_float(), 0.73096776);
    r.set_seed(0);
    assert!(r.next_boolean());
    r.set_seed(0);
    assert_eq!(
        (0..5).map(|_| r.next_int_bounded(10)).collect::<Vec<_>>(),
        [0, 8, 9, 7, 5]
    );
    r.set_seed(0);
    assert_eq!(r.next_int_bounded(16), 11);
    r.set_seed(0);
    let g = r.next_gaussian();
    assert_eq!(g, 0.8025330637390305);
    r.set_seed(0);
    assert_eq!(g, r.next_gaussian());
}
#[test]
fn directional_axis_clipping() {
    let b = Aabb {
        min_x: 0.,
        min_y: 0.,
        min_z: 0.,
        max_x: 1.,
        max_y: 1.,
        max_z: 1.,
    };
    let wall = b.offset(2., 0., 0.);
    assert!(!b.intersects(&b.offset(1., 0., 0.)));
    assert!(b.intersects(&b.offset(0.9, 0., 0.)));
    assert_eq!(wall.clip_x_collide(&b, 4.), 1.);
    assert_eq!(b.clip_x_collide(&wall, -3.), -1.);
    let step = b.offset(2., 1., 0.);
    assert_eq!(b.clip_movement(&[step], 3., 1., 2.), (1., 1., 2.));
    assert_eq!(
        b.clip_movement(&[b.offset(0., 0., -2.)], 0., 0., -3.),
        (0., 0., -1.)
    );
    let expanded = b.expand(-1., 2., 0.);
    assert_eq!((expanded.min_x, expanded.max_y), (-1., 3.));
}
/// SAVE-32 and SAVE-35: both dense readers take a short palette, masked to 14
/// bits; only version 1 reads biomes.
#[test]
fn sectioned_and_dense_layouts() {
    for version in [-1, 1] {
        let (x, y, z) = (7, 249, 13);
        let i = y + z * 256 + x * 4096;
        let mut b = vec![0i16; 65536];
        b[i] = if version == 1 { -1 } else { 212 };
        let blocks = T::ShortArray(b);
        let mut meta = vec![0; 65536];
        meta[i] = 232;
        let mut sky = vec![0; 32768];
        sky[i >> 1] = 0xb4;
        let mut biome = vec![0; 8192];
        biome[z + 16 * x + 256 * (y >> 3)] = 224;
        let t = T::compound([(
            "Level",
            T::compound([
                ("Version", T::Int(version)),
                ("Blocks", blocks),
                ("Data", T::ByteArray(meta)),
                ("SkyLight", T::ByteArray(sky)),
                ("BiomeMap", T::ByteArray(biome)),
            ]),
        )]);
        let mut c = ChunkData::from_nbt(&t).unwrap();
        let s = c.sections[15].as_ref().unwrap();
        assert_eq!(
            s.get_block(x, y & 15, z),
            if version == 1 { 0x3fff } else { 212 }
        );
        assert_eq!(s.get_meta(x, 9, z), 232);
        assert_eq!(s.get_sky_light(x, 9, z), 11);
        assert_eq!(s.get_sky_light(x, 8, z), 4);
        assert_eq!(s.get_biome(x, 9, z), if version == 1 { -32 } else { -1 });
        let canonical = c.to_nbt();
        c.version = 3;
        assert_eq!(ChunkData::from_nbt(&canonical).unwrap(), c);
    }
    for version in [2, 3] {
        let s = T::compound([("yPos", T::Int(8))]);
        let t = T::compound([(
            "Level",
            T::compound([
                ("Version", T::Int(version)),
                (
                    "Sections",
                    T::List {
                        elem_tag: 10,
                        items: vec![s],
                    },
                ),
            ]),
        )]);
        let c = ChunkData::from_nbt(&t).unwrap();
        let canonical = c.to_nbt();
        let level = canonical.get("Level").unwrap();
        let s = &level.get_list("Sections").unwrap()[0];
        assert_eq!(s.get_byte_array("BiomeMap"), Some(&[255; 512][..]));
        for k in ["Blocks", "Data", "SkyLight", "BlockLight"] {
            assert!(s.get(k).is_none())
        }
        assert_eq!(
            level.get("TicksList"),
            Some(&T::List {
                elem_tag: 1,
                items: vec![]
            })
        );
    }
}
/// SAVE-34, SAVE-35: the tolerant parts of Java's three chunk readers.
#[test]
fn malformed_chunk_arrays_read_like_java() {
    let compound = |fields: Vec<(&str, T)>| {
        T::Compound(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
    };
    let read =
        |fields: Vec<(&str, T)>| ChunkData::from_nbt(&T::compound([("Level", compound(fields))]));
    let section = |fields: Vec<(&str, T)>| {
        read(vec![
            ("Version", T::Int(3)),
            (
                "Sections",
                T::List {
                    elem_tag: 10,
                    items: vec![compound(fields)],
                },
            ),
        ])
    };
    // Wrong-length metadata and biomes are replaced; a long palette is cut.
    let c = section(vec![
        ("yPos", T::Int(2)),
        ("Blocks", T::ShortArray(vec![1; 5000])),
        ("Data", T::ByteArray(vec![3; 7])),
        ("BiomeMap", T::ByteArray(vec![3; 7])),
    ])
    .unwrap();
    let s = c.sections[2].as_ref().unwrap();
    assert_eq!((s.get_block(15, 15, 15), s.get_meta(0, 0, 0)), (1, 0));
    assert_eq!(s.get_biome(0, 0, 0), -1);
    // A short palette still fails the chunk.
    assert!(section(vec![("Blocks", T::ShortArray(vec![1; 9]))]).is_err());
    // A missing yPos is section 0, one outside the world is never read.
    let c = section(vec![("Blocks", T::ShortArray(vec![1; 4096]))]).unwrap();
    assert_eq!(c.get_block(0, 0, 0), 1);
    let c = section(vec![
        ("yPos", T::Int(16)),
        ("Blocks", T::ShortArray(vec![1; 9])),
    ])
    .unwrap();
    assert!(c.sections.iter().all(Option::is_none));
    // An unknown version uses the dense reader; its arrays are tested per
    // section, so the complete lower sections of a truncated one survive.
    let mut blocks = vec![1i16; 65536];
    blocks.truncate(65536 - 100);
    let c = read(vec![
        ("Version", T::Int(9)),
        ("Blocks", T::ShortArray(blocks)),
    ])
    .unwrap();
    assert_eq!((c.get_block(15, 0, 15), c.get_block(0, 255, 0)), (1, 0));
    // A byte palette needs world conversion and reads as absent.
    let c = read(vec![
        ("Version", T::Int(1)),
        ("Blocks", T::ByteArray(vec![1; 65536])),
    ])
    .unwrap();
    assert_eq!(c.get_block(0, 0, 0), 0);
    // SAVE-09: absent climate maps stay marked until the provider fills them.
    assert!(c.temperature_map.iter().all(|&v| v == f64::NEG_INFINITY));
}
#[test]
fn region_allocation_and_compression() {
    let tmp = std::env::temp_dir().join(format!(
        "bta-core-region-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&tmp).unwrap();
    let path = tmp.join("region.mcr");
    let mut r = RegionFile::open_or_create(&path).unwrap();
    let small = T::compound([("xPos", T::Int(-1))]);
    let mut rng = JavaRandom::new(728);
    let big = T::ByteArray((0..22000).map(|_| rng.next(8) as u8).collect());
    for (x, t) in [(0, &small), (-1, &big), (0, &big), (-1, &small), (0, &big)] {
        r.write_chunk_nbt(x, 1, "n", t).unwrap();
        assert_eq!(r.read_chunk_nbt(x, 1).unwrap(), ("n".into(), t.clone()));
    }
    drop(r);
    let mut r = RegionFile::open_readonly(&path).unwrap();
    assert_eq!(
        r.list_present_slots().collect::<Vec<_>>(),
        [(0, 1), (31, 1)]
    );
    assert_eq!(r.read_chunk_nbt(31, 1).unwrap().1, small);
    assert!(r.write_chunk_nbt(3, 1, "", &small).is_err());
    // Construct both alternate record types independently of the region writer.
    let mut raw = Vec::new();
    nbt::write_named_root(&mut raw, "alt", &small).unwrap();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), Default::default());
    gzip.write_all(&raw).unwrap();
    for (kind, data) in [(1, gzip.finish().unwrap()), (3, raw)] {
        let mut file = vec![0; 3 * 4096];
        file[..4].copy_from_slice(&513u32.to_be_bytes());
        file[8192..8196].copy_from_slice(&((data.len() + 1) as u32).to_be_bytes());
        file[8196] = kind;
        file[8197..8197 + data.len()].copy_from_slice(&data);
        fs::write(&path, file).unwrap();
        assert_eq!(
            RegionFile::open_readonly(&path)
                .unwrap()
                .read_chunk_nbt(0, 0)
                .unwrap()
                .1,
            small
        );
    }
    fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn chunk_bounds_and_pending_ticks() {
    let mut c = ChunkData::default();
    assert_eq!(c.get_block(0, 300, 0), 0);
    let ticks = T::List {
        elem_tag: 10,
        items: vec![T::compound([
            ("x", T::Int(1)),
            ("y", T::Int(7)),
            ("z", T::Int(2)),
            ("t", T::Int(5)),
        ])],
    };
    c.raw_extra_level_tags
        .insert("TicksList".into(), ticks.clone());
    // SCHED-01: BTA 8.0.1 neither reads nor writes scheduled ticks; the
    // writer always emits an empty TicksList.
    let empty = T::List {
        elem_tag: 1,
        items: vec![],
    };
    let mut nbt = c.to_nbt();
    assert_eq!(nbt.get("Level").unwrap().get("TicksList"), Some(&empty));
    if let Some(T::Compound(level)) = match &mut nbt {
        T::Compound(root) => root.get_mut("Level"),
        _ => None,
    } {
        level.insert("TicksList".into(), ticks);
    }
    let decoded = ChunkData::from_nbt(&nbt).unwrap();
    assert_eq!(decoded.raw_extra_level_tags.get("TicksList"), None);
    let nbt = decoded.to_nbt();
    assert_eq!(nbt.get("Level").unwrap().get("TicksList"), Some(&empty));
}

/// WORLD-26: a saved tag without a category flag turns that category off, as
/// `SpawnerConfig.readFromTag` does. No tag at all keeps both on.
#[test]
fn missing_spawn_flags_read_like_java() {
    let read = |config: Option<T>| {
        let mut data = crate::nbt::Compound::default();
        if let Some(c) = config {
            data.insert("SpawnConfig".into(), c);
        }
        let level =
            crate::level::LevelData::from_nbt(&T::compound([("Data", T::Compound(data))])).unwrap();
        ["passive", "hostile"].map(|k| level.spawn_config[k].clone())
    };
    assert_eq!(read(None), [T::Byte(1), T::Byte(1)]);
    let hostile = T::compound([("hostile", T::Byte(1))]);
    assert_eq!(read(Some(hostile)), [T::Byte(0), T::Byte(1)]);
    let overrides = T::compound([("overrides", T::compound([]))]);
    assert_eq!(read(Some(overrides)), [T::Byte(0), T::Byte(0)]);
}

/// SAVE-47: `doFireSpread` alone sets `fireSpread` and `doFireBurn`, and the old key
/// is not written again.
#[test]
fn legacy_fire_rule_converts_on_load() {
    let read = |rules: T| {
        let data = T::compound([("Data", T::compound([("GameRules", rules)]))]);
        crate::level::LevelData::from_nbt(&data).unwrap().game_rules
    };
    for (old, spread) in [(0, "none"), (1, "all")] {
        let rules = read(T::compound([("doFireSpread", T::Byte(old))]));
        assert_eq!(rules["fireSpread"], T::String(spread.into()));
        assert_eq!(rules["doFireBurn"], T::Byte(old));
        assert!(!rules.contains_key("doFireSpread"));
    }
    let rules = read(T::compound([
        ("doFireSpread", T::Byte(0)),
        ("fireSpread", T::String("foliage".into())),
    ]));
    assert_eq!(rules["fireSpread"], T::String("foliage".into()));
    assert!(!rules.contains_key("doFireBurn"));
}
