//! Fixed starting islands are addressed in world coordinates, including negative chunks.
use super::*;
use crate::ids::*;
pub(super) fn fill(c: &mut ChunkData, nether: bool) {
    for x in 0..16 {
        for z in 0..16 {
            let wx = c.x_pos.wrapping_mul(16).wrapping_add(x as i32);
            let wz = c.z_pos.wrapping_mul(16).wrapping_add(z as i32);
            let mut column = |low: usize, blocks: &[u16]| {
                for (dy, &id) in blocks.iter().enumerate() {
                    put(c, x, low + dy, z, id);
                }
            };
            if nether {
                if (-1..=1).contains(&wx) && (-1..=1).contains(&wz) {
                    column(63, &[820; 3]);
                }
                if wx == 2 && (-1..=2).contains(&wz) {
                    if wz == -1 || wz == 2 {
                        column(65, &[OBSIDIAN; 5]);
                    } else {
                        column(
                            65,
                            &[
                                OBSIDIAN,
                                PORTAL_NETHER,
                                PORTAL_NETHER,
                                PORTAL_NETHER,
                                OBSIDIAN,
                            ],
                        );
                    }
                }
            } else if ((-1..=1).contains(&wx) && (-1..=1).contains(&wz))
                || ((-1..=4).contains(&wx) && (-4..=-2).contains(&wz))
            {
                column(
                    64,
                    &[
                        if (wx, wz) == (0, -3) { BEDROCK } else { DIRT },
                        DIRT,
                        GRASS,
                    ],
                );
            } else if (-68..=-66).contains(&wx) && (-1..=1).contains(&wz) {
                column(64, &[SAND; 3]);
                if (wx, wz) == (-68, 1) {
                    column(67, &[CACTUS]);
                }
            }
        }
    }
}
