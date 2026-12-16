use crate::{
    chunk::ChunkData,
    nbt::{self, NbtTag as T},
    region::RegionFile,
    rng::JavaRandom,
};
use std::{fs, io::Write};
#[test]
fn nbt_wire_utf8_and_empty_lists() {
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
    // Exercise reusable thread-local zlib compressor across empty, repetitive,
    // and incompressible pseudo-random payloads.
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let random: Vec<u8> = (0..96 * 1024)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect();
    for payload in [Vec::new(), vec![0x42; 64 * 1024], random] {
        let tag = T::ByteArray(payload);
        let compressed = nbt::write_zlib_bytes("blob", &tag).unwrap();
        assert_eq!(
            nbt::read_zlib_bytes(&compressed).unwrap(),
            ("blob".into(), tag)
        );
    }
}
/// SAVE-32, SAVE-34, SAVE-35, SCHED-01: dense/sectioned chunk readers, malformed arrays and TicksList.
#[test]
fn chunk_nbt_layouts_and_malformed_recovery() {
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
    // SCHED-01: BTA 8.0.1 neither reads nor writes scheduled ticks; the writer emits an empty TicksList.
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

    // Direct binary NBT and zlib serialization must decode identically to `to_nbt()`.
    let mut rich = ChunkData {
        x_pos: -3,
        z_pos: 7,
        average_block_height: 68,
        ticks_on_unload: 12345,
        terrain_populated: true,
        height_map: std::array::from_fn(|i| (i as i16) - 64),
        temperature_map: [f64::NEG_INFINITY; 256],
        humidity_map: std::array::from_fn(|i| i as f64 / 256.0),
        entities: vec![T::compound([("id", T::String("Pig".into()))])],
        tile_entities: vec![T::compound([("id", T::String("Chest".into()))])],
        ..Default::default()
    };
    rich.biome_registry
        .insert("minecraft:overworld.plains".into(), 0);
    rich.raw_extra_level_tags
        .insert("CustomExtra".into(), T::Int(42));
    rich.raw_extra_level_tags
        .insert("Version".into(), T::Int(999));
    let mut s0 = crate::chunk::ChunkSection::new(0);
    s0.set_block(1, 2, 3, 260);
    s0.set_meta(1, 2, 3, 5);
    s0.set_sky_light(1, 2, 3, 14);
    s0.set_block_light(1, 2, 3, 9);
    s0.set_biome(1, 2, 3, 0);
    rich.sections[0] = Some(Box::new(s0));
    rich.sections[4] = Some(Box::new(crate::chunk::ChunkSection::new(4)));
    let mut direct_raw = Vec::new();
    rich.write_nbt_bytes(&mut direct_raw).unwrap();
    let (root_name, direct_tag) = nbt::read_named_root(&direct_raw[..]).unwrap();
    assert_eq!(root_name, "");
    assert_eq!(direct_tag, rich.to_nbt());
    let zlib_bytes = rich.to_zlib_bytes().unwrap();
    let (zlib_name, zlib_tag) = nbt::read_zlib_bytes(&zlib_bytes).unwrap();
    assert_eq!(zlib_name, "");
    assert_eq!(zlib_tag, rich.to_nbt());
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

/// WORLD-26, SAVE-47: spawn config and legacy fire rule conversions on load.
#[test]
fn level_nbt_spawn_and_fire_rules() {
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
