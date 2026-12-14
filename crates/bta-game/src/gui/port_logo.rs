//! Shared title and credits wordmark with a silver Rust cog.
use super::{Ui, WHITE, sheets::PixelSprite};
use bta_render::UiSprite;
use std::sync::LazyLock;

const GEAR: [&[u8; 34]; 31] = [
    b"..........####.....####...........",
    b".........#gmmg#...#gmmg#..........",
    b"........#bgmmg#..#bgmmg#..........",
    b".......#bbgwwg#####gwwg#..........",
    b".......#bmmwgmmmmmmmgwmm#.........",
    b".......#wwwgwwwwwwwwwgwww##.......",
    b"......#bwgggggggggggggggggw#......",
    b"....##bmwgg#############ggwm###...",
    b"...#gggmwg#wwwwwwwwwww#s#gwmggg#..",
    b"..#bmmwwgg#ooooo++oooow##ggwwmm#..",
    b".#bbmmwgwg###gmo####gom##gwgwmm#..",
    b".#bbgggmwg#s#ooo#ss#ooo##gwmggg#..",
    b".#sssss#mwg#b#gow####gow##gwms#...",
    b".#sssss#mwg#b#gmowwwwoo+##gwm#....",
    b"..####b#mwg#b#gooomooo+#b#gwm#....",
    b".....#b#mwg#b#goo+ooom##b#gwm#....",
    b".....#bbmwg#b#+oo##ooow#b#gwm####.",
    b".....#gggmwg#b#gow###gow#b#gwmggg#",
    b"....#bmmwgwg###gom#s#goo###gwgwmm#",
    b"...#bbmmwwgg#wwooow##gooww#ggwwmm#",
    b"...#bbgggmwg#o++++o##++++o#gwmggg#",
    b"...#sssssmwgg#############ggwmss#.",
    b"...#sssssswgggggggggggggggggwss#..",
    b"....###ssssswwwgwwwwwwwwwgwww##...",
    b".......#sssssmmwgmmmmmmmgwmm#.....",
    b"........##ssssgwwg#####gwwg#......",
    b"..........#sbbgmmgssssbgmmg#......",
    b"...........#bbgmmg###bbgmmg#......",
    b"...........#sssss#..#sssss#.......",
    b"...........#ssss#...#ssss#........",
    b"............####.....####.........",
];

pub(super) fn draw(ui: &mut Ui<'_>, cx: f32, y: f32) {
    static MARK: LazyLock<PixelSprite> = LazyLock::new(|| {
        let rgba = GEAR
            .iter()
            .flat_map(|row| row.iter())
            .flat_map(|pixel| match pixel {
                b'w' => [221, 218, 211, 255],
                b'm' => [171, 168, 165, 255],
                b'g' => [119, 116, 116, 255],
                b'#' => [10, 9, 12, 255],
                b'+' => [231, 228, 222, 255],
                b'o' => [183, 180, 179, 255],
                b'b' => [70, 68, 70, 255],
                b's' => [40, 38, 42, 255],

                _ => [0; 4],
            })
            .collect();
        PixelSprite::from_image(&bta_assets::RgbaImage {
            width: GEAR[0].len() as u32,
            height: GEAR.len() as u32,
            rgba,
        })
    });
    ui.sprite(UiSprite::McLogo, cx - 137., y, 274., 50., WHITE);
    ui.pixel_sprite(&MARK, cx + 90., y + 28., 1.);
}
