//! Populations of the loaded world against the pinned Java client.
use bta_world::{ChunkPos, World};

type Region = (&'static str, i64, i32, i32, u64);
/// Preset, seed and center chunk of a 7x7 stream, with a digest of every ID and metadata of the
/// nine center chunks. The digests come from `BtaOracle loaded-region` on the 8.0.1 client.
/// Java rolls fire ages and vent states from an unseeded random, so those count as zero.
const REGIONS: &[Region] = &[
    // GEN-01
    (
        "nether.default",
        6467304094277614532,
        -71,
        38,
        0xcc6e_caae_48a7_a37a,
    ),
    // GEN-01, GEN-17
    (
        "nether.default",
        -1772911248057172099,
        103,
        109,
        0x48d5_409a_3e5e_4b53,
    ),
    // GEN-01
    ("nether.beta_173", 12345, 33, 38, 0xb31a_4cda_9968_253b),
    // GEN-10
    ("nether.skyblock", 12345, 0, 0, 0x0d46_c436_55ab_3800),
    // GEN-03
    ("overworld.beta_173", 12345, 0, 0, 0xa687_76f3_004a_d5f9),
    // GEN-04
    ("overworld.inland", 12345, 33, 38, 0x176b_3f8a_f1e0_aa85),
    // GEN-07
    (
        "overworld.default",
        6265877845678256806,
        -55,
        -60,
        0xba46_2b88_5647_90e7,
    ),
    // GEN-07
    (
        "overworld.paradise",
        6265877845678256806,
        -55,
        -60,
        0xba46_2b88_5647_90e7,
    ),
    // GEN-08
    (
        "overworld.winter",
        6467304094277614532,
        -71,
        38,
        0x399c_bb98_cf21_0203,
    ),
    // GEN-08
    (
        "overworld.winter",
        6265877845678256806,
        -55,
        -60,
        0x8a68_b6f3_3215_969f,
    ),
    // GEN-09
    (
        "overworld.amplified",
        6467304094277614532,
        -71,
        38,
        0xac7b_08f2_2a3d_caed,
    ),
    // GEN-10
    ("overworld.skyblock", 12345, 0, 0, 0xe306_446f_2f48_28f1),
    // GEN-11
    ("overworld.woods", 12345, 0, 0, 0xbf04_4cf2_9462_6881),
    // GEN-11
    (
        "overworld.woods",
        6265877845678256806,
        -55,
        -60,
        0xe1af_e95b_35ec_b407,
    ),
    // GEN-12
    (
        "overworld.inland",
        -1772911248057172099,
        103,
        109,
        0xd944_3894_6c23_2d94,
    ),
    // GEN-13
    ("overworld.retro", 12345, 0, 0, 0x45e3_7896_40c8_41a7),
    // GEN-14
    ("overworld.classic", 12345, 0, 0, 0xbda0_b605_b983_72a6),
    // GEN-15
    ("overworld.indev", 12345, 0, 0, 0xcf1c_018a_49fb_e3ef),
    // GEN-16
    ("overworld.hell", 12345, 0, 0, 0x37f6_4147_47d0_2d59),
    // GEN-16, GEN-22
    (
        "overworld.hell",
        6265877845678256806,
        -55,
        -60,
        0x29ba_c2d3_93b3_8915,
    ),
];

fn digest(&(kind, seed, cx, cz, _): &Region) -> u64 {
    let mut world = World::new(seed, kind.parse().unwrap());
    let mut order: Vec<(i32, i32)> = (-3..=3)
        .flat_map(|x| (-3..=3).map(move |z| (x, z)))
        .collect();
    order.sort_by_key(|&(x, z)| (x * x + z * z, x, z));
    for (x, z) in order {
        world
            .ensure_chunk(ChunkPos {
                x: cx + x,
                z: cz + z,
            })
            .unwrap();
    }
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for z in cz - 1..=cz + 1 {
        for x in cx - 1..=cx + 1 {
            let chunk = world.chunk_data(ChunkPos { x, z }).unwrap();
            for i in 0..65536 {
                let (x, y, z) = (i & 15, i >> 8, i >> 4 & 15);
                let id = chunk.get_block(x, y, z) & 0x3fff;
                let meta = match id {
                    630 | 634 | 1025 => 0,
                    _ => chunk.sections[y / 16]
                        .as_ref()
                        .map_or(0, |s| s.get_meta(x, y % 16, z)),
                };
                hash ^= u64::from(id) | u64::from(meta) << 16;
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    hash
}

#[test]
fn streamed_populations_match_java() {
    let wrong: Vec<_> = std::thread::scope(|scope| {
        let runs: Vec<_> = (0..4)
            .map(|lane| {
                scope.spawn(move || {
                    REGIONS
                        .iter()
                        .skip(lane)
                        .step_by(4)
                        .filter(|region| digest(region) != region.4)
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        runs.into_iter()
            .flat_map(|run| run.join().unwrap())
            .collect()
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
}
