//! CommandParticle and ArgumentTypeParticleId.
use super::{CommandEffect, CommandOutput, Messages, targets_local_player, unquoted_token};
use bta_world::Sim;
use glam::DVec3;

pub(super) const IDS: &[&str] = &[
    "acidBoiling",
    "arrowtrail",
    "ashmote",
    "block",
    "blueflame",
    "bubble",
    "bubbleboiling",
    "dripAcid",
    "dripLava",
    "dripWater",
    "explode",
    "fallingleaf",
    "fireflyBlue",
    "fireflyGreen",
    "fireflyOrange",
    "fireflyRed",
    "flame",
    "footstep",
    "heart",
    "item",
    "largesmoke",
    "lava",
    "note",
    "portal",
    "puffrgb",
    "reddust",
    "rubyglassLightning",
    "slimechunk",
    "smoke",
    "snowshovel",
    "soulflame",
    "splash",
    "ventsmoke",
];

pub(super) fn execute(args: &[&str], player: &str, sim: &Sim, msg: Messages<'_>) -> CommandOutput {
    let invalid = || {
        CommandOutput::error(
            "Usage: /particle <particleId> [<position>|<target>] [<motion> [<data> [<maxDistance>]]]",
        )
    };
    let Some((id, rest)) = args.split_first() else {
        return invalid();
    };
    let id = unquoted_token(id);
    let Some(&name) = IDS.iter().find(|key| key.eq_ignore_ascii_case(id)) else {
        return CommandOutput::error(msg.text(
            "command.argument_types.particle_id.invalid_id",
            "Invalid or unknown particle ID '%s'",
            &[&id],
        ));
    };
    let (position, tail) = match rest {
        [] => (sim.player.position, &[][..]),
        ["@e", tail @ ..] => (sim.player.position, tail),
        [target, tail @ ..] if targets_local_player(target, player) => (sim.player.position, tail),
        [x, y, z, tail @ ..] => {
            let Some(p) = sim.command_vector(&[x, y, z]) else {
                return invalid();
            };
            (DVec3::from_array(p), tail)
        }
        _ => return invalid(),
    };
    let (motion, data, distance) = match tail {
        [] => (DVec3::ZERO, 0, 16.),
        [x, y, z, values @ ..] if values.len() <= 2 => {
            let Some(v) = Sim::command_vector_from(&[x, y, z], DVec3::ZERO) else {
                return invalid();
            };
            let Ok(data) = values.first().unwrap_or(&"0").parse::<i32>() else {
                return invalid();
            };
            let Ok(d) = values.get(1).unwrap_or(&"16").parse::<f64>() else {
                return invalid();
            };
            if !d.is_finite() {
                return invalid();
            }
            (DVec3::from_array(v), data, d)
        }
        _ => return invalid(),
    };
    CommandOutput {
        effect: Some(CommandEffect::Particle {
            name,
            position,
            motion,
            data,
            distance,
            all_entities: rest.first() == Some(&"@e"),
        }),
        ..Default::default()
    }
}
