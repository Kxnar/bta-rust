//! CommandPlaySound and ArgumentTypeSoundCategory.
use super::{
    CommandEffect, CommandOutput, Messages, decimal, targets_local_player, unquoted_token,
};
use bta_audio::SoundCategory;
use bta_world::Sim;

pub(super) const CATEGORIES: [(&str, SoundCategory); 6] = [
    ("music", SoundCategory::Music),
    ("world_sounds", SoundCategory::World),
    ("weather_sounds", SoundCategory::Weather),
    ("entity_sounds", SoundCategory::Entity),
    ("cave_sounds", SoundCategory::Cave),
    ("gui_sounds", SoundCategory::Gui),
];

pub(super) fn execute(args: &[&str], player: &str, sim: &Sim, msg: Messages<'_>) -> CommandOutput {
    let invalid = || {
        CommandOutput::error(
            "Usage: /playsound <soundId> <type> [<position>|<target>] [volume] [pitch]",
        )
    };
    let [event, category, rest @ ..] = args else {
        return invalid();
    };
    let event = unquoted_token(event);
    let category = unquoted_token(category);
    if let Some(assets) = msg.0
        && !assets
            .sounds
            .events
            .keys()
            .any(|k| k.eq_ignore_ascii_case(event))
    {
        return CommandOutput::error(msg.text(
            "command.argument_types.sound_id.invalid_id",
            "Invalid or unknown sound ID '%s'",
            &[&event],
        ));
    }
    let Some(&(_, category)) = CATEGORIES
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(category))
    else {
        return CommandOutput::error(msg.text(
            "command.argument_types.sound_category.invalid_name",
            "Invalid or unknown sound category '%s'",
            &[&category],
        ));
    };
    let (position, values) = match rest {
        [] => (sim.player.position.to_array(), &[][..]),
        [target, values @ ..] if targets_local_player(target, player) => {
            (sim.player.position.to_array(), values)
        }
        [x, y, z, values @ ..] => {
            let Some(pos) = sim.command_vector(&[x, y, z]) else {
                return invalid();
            };
            (pos, values)
        }
        _ => return invalid(),
    };
    let mut vp = [1.; 2];
    if values.len() > 2 {
        return invalid();
    }
    for (arg, v) in values.iter().zip(&mut vp) {
        let Some(value) = decimal(arg).filter(|v| v.is_finite()) else {
            return invalid();
        };
        *v = value;
    }
    CommandOutput {
        effect: Some(CommandEffect::PlaySound {
            event: event.into(),
            category,
            position: position.map(|v| v as f32),
            volume: vp[0],
            pitch: vp[1],
        }),
        ..Default::default()
    }
}

#[test]
fn category_and_target_arguments_match_java() {
    use bta_world::{World, WorldType};
    let sim = Sim::new(World::new(1, WorldType::Empty)).unwrap();
    let play = |args: &[&str]| execute(args, "Steve", &sim, Messages(None));
    for (name, category) in CATEGORIES {
        let out = play(&[
            "random.click",
            &name.to_uppercase(),
            "1",
            "2",
            "3",
            "0.75",
            "1.5",
        ]);
        assert!(out.lines.is_empty());
        assert_eq!(
            out.effect,
            Some(CommandEffect::PlaySound {
                event: "random.click".into(),
                category,
                position: [1., 2., 3.],
                volume: 0.75,
                pitch: 1.5
            })
        );
    }
    assert!(play(&["random.click", "world"]).effect.is_none());
    assert_eq!(
        play(&["random.click", "gui_sounds"]),
        play(&["random.click", "gui_sounds", "@s", "1", "1"])
    );
}
