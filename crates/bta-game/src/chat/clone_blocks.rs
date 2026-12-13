//! Brigadier CommandClone grammar, including the optional dimension qualifiers.
use super::{CommandOutput, Messages, command_block_argument, command_block_pos, unquoted_token};
use bta_world::{
    Sim,
    sim::clone_blocks::{CloneError, CloneMode},
    world::CommandBlock,
};

fn dimension(value: &str) -> Option<i32> {
    match unquoted_token(value) {
        "overworld" | "0" => Some(0),
        "nether" | "1" => Some(1),
        "drift" | "2" => Some(2),
        _ => None,
    }
}

pub(super) fn execute(args: &[&str], sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    let invalid_dimension = || {
        CommandOutput::error(msg.text(
            "command.argument_types.dimension.invalid_dimension",
            "Invalid dimension ID",
            &[],
        ))
    };
    let usage = || {
        CommandOutput::error(
            "Usage: /clone [from <dimension>] <begin> <end> [to <dimension>] <destination> [replace|masked|filtered <block>] [normal|force|move]",
        )
    };
    let (source_dim, args) = if let ["from", name, rest @ ..] = args {
        let Some(dim) = dimension(name) else {
            return invalid_dimension();
        };
        (dim, rest)
    } else {
        (sim.dimension, args)
    };
    let [x, y, z, x2, y2, z2, rest @ ..] = args else {
        return usage();
    };
    let (dest_dim, rest) = if let ["to", name, rest @ ..] = rest {
        let Some(dim) = dimension(name) else {
            return invalid_dimension();
        };
        (dim, rest)
    } else {
        (sim.dimension, rest)
    };
    let [dx, dy, dz, suffix @ ..] = rest else {
        return usage();
    };
    let [Some(a), Some(b), Some(dest)] =
        [[*x, *y, *z], [*x2, *y2, *z2], [*dx, *dy, *dz]].map(|v| command_block_pos(v, sim))
    else {
        return CommandOutput::error("Invalid block position");
    };
    let (filter, mode) = match suffix {
        [] => (None, suffix),
        ["replace", rest @ ..] => (None, rest),
        ["masked", rest @ ..] => (
            Some(CommandBlock {
                id: 0,
                metadata: 0,
                data: Default::default(),
            }),
            rest,
        ),
        ["filtered", value, rest @ ..] => {
            let Some(block) = command_block_argument(value, sim) else {
                return CommandOutput::error("Invalid block filter");
            };
            (Some(block), rest)
        }
        _ => return usage(),
    };
    let mode = match mode {
        [] | ["normal"] => CloneMode::Normal,
        ["move"] => CloneMode::Move,
        ["force"] => CloneMode::Force,
        _ => return usage(),
    };
    match sim.clone_blocks(source_dim, [a, b], dest_dim, dest, filter.as_ref(), mode) {
        Ok(n) => {
            let (key, fallback) = if n == 1 {
                ("command.commands.clone.success_single", "%s block cloned")
            } else {
                (
                    "command.commands.clone.success_multiple",
                    "%s blocks cloned",
                )
            };
            CommandOutput::say(msg.text(key, fallback, &[&n]))
        }
        Err(error) => {
            let (key, fallback) = match error {
                CloneError::Inside => (
                    "command.commands.clone.exception_inside_cloned_area",
                    "Destination is inside the cloned area",
                ),
                CloneError::Source => (
                    "command.commands.clone.exception_source_not_loaded",
                    "Source is not loaded",
                ),
                CloneError::Destination => (
                    "command.commands.clone.exception_destination_not_loaded",
                    "Destination is not loaded",
                ),
                CloneError::Both => (
                    "command.commands.clone.exception_nowhere_loaded",
                    "Source and destination are not loaded",
                ),
            };
            CommandOutput::error(msg.text(key, fallback, &[]))
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::chat::{execute, tests::block_command_fixture};
    use bta_world::{BlockPos, Sim};

    fn pos(x: i32) -> BlockPos {
        BlockPos { x, y: 8, z: 2 }
    }
    fn fixture() -> Sim {
        let mut sim = block_command_fixture();
        sim.player.position.x = 2.5;
        sim.player.position.y = 8.1;
        sim.player.position.z = 2.5;
        sim.world.set_block(pos(2), 1, 3);
        sim.world.set_block(pos(3), 280, 0);
        sim.world.set_block(pos(5), 280, 0);
        sim
    }

    #[test]
    fn clone_command_masks_overlap_and_bounds() {
        {
            for (suffix, expected, ids) in [
                ("", "2 blocks cloned", [1, 280, 1, 280]),
                (" masked", "1 block cloned", [1, 280, 280, 280]),
                (
                    " filtered block/log_oak normal",
                    "1 block cloned",
                    [1, 280, 1, 0],
                ),
                (
                    " filtered block/log_oak move",
                    "1 block cloned",
                    [0, 0, 1, 0],
                ),
                (
                    " filtered block/log_oak[1]",
                    "0 blocks cloned",
                    [1, 280, 280, 0],
                ),
            ] {
                let mut sim = fixture();
                let line = format!("/clone from overworld ~1 ~ ~ ~ ~ ~ to 0 ~3 ~ ~{suffix}");
                assert_eq!(execute(&line, "Steve", &mut sim).lines, [expected]);
                assert_eq!([2, 3, 5, 6].map(|x| sim.world.block(pos(x))), ids);
                if ids[2] == 1 {
                    assert_eq!(sim.world.meta(pos(5)), 3);
                }
            }
        }
        {
            let mut sim = fixture();
            assert_eq!(
                execute("/clone 2 8 2 4 10 4 3 9 3", "Steve", &mut sim).lines,
                ["§eDestination is inside the cloned area"]
            );
            assert_eq!(
                execute("/clone 2 8 2 3 8 2 3 8 2", "Steve", &mut sim).lines,
                ["2 blocks cloned"]
            );
            assert_eq!([2, 3, 4].map(|x| sim.world.block(pos(x))), [1, 1, 280]);
            assert_eq!(
                execute("/clone 2 8 2 2 8 2 2 8 2", "Steve", &mut sim).lines,
                ["0 blocks cloned"]
            );
            assert!(
                execute("/clone 2 8 2 4 10 4 3 9 3 replace force", "Steve", &mut sim).lines[0]
                    .ends_with("blocks cloned")
            );
            assert!(
                execute("/clone 2 8 2 3 8 2 5 8 2 force", "Steve", &mut sim).lines[0]
                    .starts_with("§e")
            );
        }
        {
            let mut sim = fixture();
            for (x, text) in [(2, "source"), (5, "destination")] {
                let line =
                    format!("/setblock {x} 8 2 block/sign_post_planks_oak{{Text1:'{text}'}}");
                assert!(!execute(&line, "Steve", &mut sim).lines[0].starts_with("§e"));
            }
            let line = "/clone 2 8 2 2 8 2 5 8 2 filtered block/sign_post_planks_oak";
            assert_eq!(
                execute(&format!("{line}{{Text1:'destination'}}"), "Steve", &mut sim).lines,
                ["0 blocks cloned"]
            );
            assert!(!sim.world.command_blocks_equal(pos(2), pos(5)));
            assert_eq!(execute(line, "Steve", &mut sim).lines, ["0 blocks cloned"]);
            assert!(sim.world.command_blocks_equal(pos(2), pos(5)));
        }
        {
            let mut sim = fixture();
            for (line, error) in [
                (
                    "/clone from nether 2 8 2 3 8 2 5 8 2",
                    "§eSource is not loaded",
                ),
                (
                    "/clone from 1 2 8 2 3 8 2 to drift 5 8 2",
                    "§eSource and destination are not loaded",
                ),
                (
                    "/clone 2 8 2 3 8 2 to nether 5 8 2",
                    "§eDestination is not loaded",
                ),
                ("/clone 2 8 2 3 8 2 to sky 5 8 2", "§eInvalid dimension ID"),
                ("/clone 2 8 2 3 8 2 80 8 2", "§eDestination is not loaded"),
            ] {
                assert_eq!(execute(line, "Steve", &mut sim).lines, [error]);
            }
            assert!(!sim.world.contains(pos(80)));
            assert_eq!(
                execute("/clone 2 8 2 3 8 2 15 8 2", "Steve", &mut sim).lines,
                ["2 blocks cloned"]
            );
            assert_eq!(sim.world.block(pos(16)), 280);
            assert_eq!(
                execute("/clone 2 8 2 3 8 2 5 256 2 replace move", "Steve", &mut sim).lines,
                ["§eDestination is not loaded"]
            );
            assert_eq!([2, 3].map(|x| sim.world.block(pos(x))), [0, 0]);
        }
    }
}
