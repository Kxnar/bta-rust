//! CommandTeleport's dimension branch and ClientCommandSource.movePlayerToDimension.
use super::{CommandEffect, CommandOutput, Messages, unquoted_token};
use bta_world::{
    BlockPos, Sim,
    portal::{self, PortalDestination},
};
use glam::DVec3;

pub(super) fn execute(
    args: &[&str],
    player: &str,
    sim: &mut Sim,
    msg: Messages<'_>,
) -> Option<CommandOutput> {
    // With three arguments, a leading 0 or 1 is an X coordinate.
    let (first, position) = args.split_first()?;
    if !matches!(position.len(), 0 | 3) {
        return None;
    }
    let (dimension, name) = match unquoted_token(first) {
        "overworld" | "0" => (0, "overworld"),
        "nether" | "1" => (1, "nether"),
        // Java also registers Dimension.DRIFT, for which there is no Rust world generator.
        "drift" | "2" => return Some(CommandOutput::error("Drift is not supported")),
        _ => return None,
    };
    let mut destination = if sim.dimension == dimension {
        PortalDestination {
            dimension,
            position: sim.player.position,
        }
    } else {
        // Only the scale is shared with portals. There is no Y remap, safe
        // landing search, portal construction or cooldown on a command.
        portal::destination(sim.dimension, sim.player.position)?
    };
    destination.position.y += 64.;

    if !position.is_empty() {
        // Resolve against the scaled position without leaving the current
        // world on a parse error. ClientCommandSource reads live coordinates.
        let target = Sim::command_vector_from(position, destination.position);
        let Some(target) = target else {
            return Some(CommandOutput::error("Usage: /tp <dimension> <x> <y> <z>"));
        };
        destination.position = DVec3::from_array(target);
    }

    let old_dimension = sim.dimension;
    let result = travel(sim, destination);
    let refresh = result.is_ok() || sim.dimension != old_dimension;
    let mut output = match result {
        Ok(()) => {
            let sender = format!("§+§0{player}§-");
            let text = if position.is_empty() {
                msg.text(
                    "command.commands.teleport.dimension.success_single_entity",
                    "Teleported %s to dimension %s",
                    &[&sender, &name],
                )
            } else {
                // CommandTeleport evaluates all three expressions a second
                // time *after* absMoveTo, including relative offsets.
                let [x, y, z] = sim
                    .command_vector(position)
                    .unwrap_or(destination.position.to_array())
                    .map(double_text);
                msg.text(
                    "command.commands.teleport.dimension_location.success_single_entity",
                    "Teleported %s to dimension %s at %s, %s, %s",
                    &[&sender, &name, &x, &y, &z],
                )
            };
            CommandOutput::say(text)
        }
        Err(e) => CommandOutput::error(e.to_string()),
    };
    if refresh {
        output.effect = Some(CommandEffect::DimensionChanged);
    }
    Some(output)
}

fn travel(sim: &mut Sim, destination: PortalDestination) -> std::io::Result<()> {
    if sim.dimension == destination.dimension {
        sim.world
            .ensure_chunk(BlockPos::from_coords(destination.position.to_array()).chunk())?;
        sim.sync_chunk_entities();
        sim.player.position = destination.position;
        return Ok(());
    }
    let falling = sim.player.fall_distance;
    let result = sim.travel_to(destination);
    // Unlike usePortal, movePlayerToDimension does not zero fall distance.
    sim.player.fall_distance = falling;
    result
}

// Java Double.toString switches to scientific notation outside this interval.
pub(super) fn double_text(number: f64) -> String {
    if number == 0. || (0.001..1e7).contains(&number.abs()) {
        return format!("{number:?}");
    }
    let raw = format!("{number:e}");
    let (mantissa, exp) = raw.split_once('e').unwrap();
    let decimal = if mantissa.contains('.') { "" } else { ".0" };
    format!("{mantissa}{decimal}E{exp}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::{World, WorldType};

    #[test]
    fn dimension_teleport_tracks_java_coordinates_and_reopens_in_destination() -> std::io::Result<()>
    {
        let dir =
            std::env::temp_dir().join(format!("bta-dimension-command-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let result = (|| -> std::io::Result<()> {
            let mut sim = Sim::new(World::create_new(&dir, "test", 4731, WorldType::Flat)?)?;
            sim.player.position = DVec3::new(0., 5., 4.);
            let run = |s: &mut Sim, args: &[&str]| execute(args, "Player", s, Messages(None));
            assert!(run(&mut sim, &["0", "5", "4"]).is_none());
            assert!(run(&mut sim, &["@s", "1", "2", "3"]).is_none());
            assert!(run(&mut sim, &["Nether"]).is_none());
            run(&mut sim, &["nether", "oops", "2", "3"]).unwrap();
            assert_eq!(sim.dimension, 0);
            let nether = run(&mut sim, &["nether"]).unwrap();
            assert_eq!(nether.effect, Some(CommandEffect::DimensionChanged));
            assert_eq!(
                nether.lines,
                ["Teleported §+§0Player§- to dimension nether"]
            );
            assert_eq!(sim.player.position, DVec3::new(0., 69., 0.5));
            run(&mut sim, &["1"]).unwrap();
            assert_eq!(sim.player.position, DVec3::new(0., 133., 0.5));
            run(&mut sim, &["overworld", "10", "40", "22"]).unwrap();
            assert_eq!(sim.player.position, DVec3::new(10., 40., 22.));
            let relative = run(&mut sim, &["1", "~2", "~3", "~4"]).unwrap();
            assert_eq!(
                relative.lines,
                ["Teleported §+§0Player§- to dimension nether at 5.25, 110.0, 10.75"]
            );
            assert_eq!(sim.player.position, DVec3::new(3.25, 107., 6.75));
            sim.save_dirty_chunks()?;
            drop(sim);
            let mut loaded = Sim::new(World::open_save_dir(&dir)?)?;
            assert_eq!(loaded.dimension, 1);
            assert_eq!(loaded.player.position, DVec3::new(3.25, 107., 6.75));
            run(&mut loaded, &["overworld", "~", "~", "~"]).unwrap();
            assert_eq!(loaded.player.position, DVec3::new(26., 171., 54.));
            Ok(())
        })();
        std::fs::remove_dir_all(dir)?;
        result
    }
}
