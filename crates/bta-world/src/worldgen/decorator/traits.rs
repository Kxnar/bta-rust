//! Registered block properties from the pinned build, used while decorating.
//! Live block tables only describe blocks with loaded assets, so these stay constant.

/// `Material.isSolid` and `blocksMotion`, which agree for every block.
pub(super) const SOLID: u8 = 1;
/// `Block.solid`, the cached `isSolidRender`.
pub(super) const OPAQUE: u8 = 2;
/// `BlockTags.PLACE_OVERWRITES`.
pub(super) const OVERWRITE: u8 = 4;
/// `BlockTags.BROKEN_BY_FLUIDS`.
const WASHABLE: u8 = 8;
/// `BlockTags.GROWS_FLOWERS`.
pub(super) const GROWS_FLOWERS: u8 = 16;
/// `BlockTags.GROWS_TREES`.
pub(super) const GROWS_TREES: u8 = 32;
/// Full support on the top face.
pub(super) const SUPPORTS: u8 = 64;
/// `Blocks.lightBlock` is not zero.
pub(super) const CASTS_SHADE: u8 = 128;

const COUNT: usize = 1152;

const fn flags(id: u16) -> u8 {
    let mut f = 0;
    if !matches!(id, 0 | 60 | 270..=273 | 310..=341 | 450..=480 | 510..=512 | 540..=542 | 630 | 633..=634 | 690..=691 | 720 | 723 | 770 | 825 | 830..=831 | 880 | 1030..=1031 | 1060..=1063 | 1120..)
    {
        f |= SOLID;
    }
    if matches!(id, 1..=51 | 100..=110 | 120..=137 | 180 | 200..=202 | 220..=261 | 280..=287 | 350..=440 | 500..=501 | 530 | 560..=561 | 580 | 650..=683 | 731..=741 | 760 | 771..=804 | 810..=822 | 824 | 826..=827 | 850..=867 | 910 | 1025 | 1032..=1034 | 1040..=1041 | 1065..=1070 | 1072 | 1085..=1086 | 1089 | 1092..=1098)
    {
        f |= OPAQUE;
    }
    if matches!(id, 0 | 270..=273 | 320..=324 | 630 | 633..=634 | 720..=721 | 723 | 1030..=1031 | 1062..=1063)
    {
        f |= OVERWRITE;
    }
    if matches!(id, 60 | 111 | 310..=341 | 450..=480 | 510..=512 | 540..=542 | 630 | 633..=634 | 690..=691 | 720..=721 | 723 | 750 | 770 | 830..=841 | 870..=880 | 920..=923 | 1030..=1031 | 1060..=1061 | 1120..)
    {
        f |= WASHABLE;
    }
    if matches!(id, 11 | 16..=18 | 122 | 200..=202 | 220..=222 | 225..=226 | 240..=243 | 285) {
        f |= GROWS_FLOWERS;
    }
    if matches!(id, 200..=202 | 220..=221 | 225..=226) {
        f |= GROWS_TREES;
    }
    if !matches!(id, 0 | 60..=91 | 111 | 140..=177 | 270..=273 | 310..=341 | 450..=493 | 510..=525 | 540..=550 | 570..=574 | 590..=599 | 610..=634 | 690..=723 | 750 | 770 | 805..=809 | 830..=841 | 870..=900 | 920..=1021 | 1030..=1031 | 1035..=1039 | 1048..=1063 | 1071 | 1075..=1082 | 1087..=1088 | 1090..=1091 | 1100..)
    {
        f |= SUPPORTS;
    }
    if !matches!(id, 0 | 60..=91 | 111 | 160..=177 | 190 | 192 | 310..=341 | 450..=493 | 510..=525 | 540..=542 | 570..=574 | 590..=611 | 630..=641 | 690..=691 | 710..=723 | 750 | 770 | 808..=809 | 823 | 825 | 830..=841 | 870..=900 | 920..=923 | 1010..=1021 | 1030..=1031 | 1038..=1039 | 1048..=1063 | 1075..=1082 | 1088 | 1091 | 1100..)
    {
        f |= CASTS_SHADE;
    }
    f
}
static FLAGS: [u8; COUNT] = {
    let mut table = [0; COUNT];
    let mut i = 0;
    while i < COUNT {
        table[i] = flags(i as u16);
        i += 1;
    }
    table
};
/// True when the block has any of the requested flags.
#[inline]
pub(super) fn has(id: u16, flag: u8) -> bool {
    FLAGS.get(id as usize).is_some_and(|f| f & flag != 0)
}
#[inline]
pub(super) fn is_fluid(id: u16) -> bool {
    matches!(id, 270..=273 | 1062..=1063)
}
/// Inverse of `BlockLogicFluidFlowing.isFluidBlocking`. The fluids carry `PLACE_OVERWRITES`.
#[inline]
pub(super) fn fluid_passes(id: u16) -> bool {
    has(id, OVERWRITE | WASHABLE)
}
/// `Blocks.lightBlock`, with full blockers reduced to the skylight maximum.
#[inline]
pub(super) fn light_block(id: u16) -> u8 {
    match id {
        140..=159 | 290..=300 | 620 | 805..=807 | 998..=1009 | 1035..=1037 | 1071 | 1087 | 1090 => {
            1
        }
        270..=271 | 550 | 730 => 3,
        _ if has(id, CASTS_SHADE) => 15,
        _ => 0,
    }
}
