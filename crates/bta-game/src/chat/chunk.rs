//! CommandChunk and ArgumentTypeChunkCoordinates (8.0.1 singleplayer).
use super::{CommandEffect, CommandOutput, Messages};
use bta_world::Sim;

pub(super) fn execute(args: &[&str], sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    let pos = sim.player.position;
    let (x, z) = match parse(args, [pos.x, pos.z], msg) {
        Ok(coords) => coords,
        // PlayerLocal.sendChatMessage uses TextFormatting.RED for syntax errors.
        Err(message) => return CommandOutput::say(format!("§e{message}")),
    };
    // The default ChunkProviderThreadedClient inherits an unsupported
    // regenerateChunk. ScreenChat catches the failure before closing the
    // editor. No chunk is replaced and no success message is emitted.
    tracing::error!(
        x,
        z,
        "The default threaded chunk provider does not support regeneration"
    );
    CommandOutput {
        effect: Some(CommandEffect::KeepChatOpen),
        ..Default::default()
    }
}

fn parse(args: &[&str], origin: [f64; 2], msg: Messages<'_>) -> Result<(i32, i32), String> {
    let mut input = String::from("chunk");
    for arg in args {
        input.push(' ');
        input.push_str(arg);
    }
    let error = |at: usize, reason: &str| {
        // The cursor only advances through ASCII literals and numeric characters.
        let prefix = if at > 10 { "..." } else { "" };
        let context = &input[at.saturating_sub(10)..at];
        format!("{reason} at position {at}: {prefix}{context}<--[HERE]")
    };
    let incorrect = "Incorrect argument for command";
    match args {
        [] | ["reset"] => return Err(error(input.len(), "Unknown command")),
        ["reset", ..] => {}
        _ => return Err(error("chunk ".len(), incorrect)),
    }

    let coordinate = |at: usize, base: f64| -> Result<(i32, usize), String> {
        let rest = &input[at..];
        let relative = rest.starts_with(['~', '#']);
        let start = at + usize::from(relative);
        let end = start
            + input[start..]
                .find(|ch| !super::numeric_char(ch))
                .unwrap_or(input.len() - start);
        if start == end && !(relative && (end == input.len() || input[end..].starts_with(' '))) {
            return Err(error(start, "Expected integer"));
        }
        let raw = &input[at..end];
        let value = super::integer_coordinate(raw, base / 16., false)
            .ok_or_else(|| error(start, &format!("Invalid integer '{}'", &input[start..end])))?;
        Ok((value, end))
    };

    let start = "chunk reset ".len();
    let (x, mut at) = coordinate(start, origin[0])?;
    // The Java parser peeks past the last character for a lone X.
    if at == input.len() {
        return Err(error(
            at,
            &format!("Could not parse command: String index out of range: {at}"),
        ));
    }
    if input[at..].starts_with(['f', 'd']) {
        at += 1;
    }
    if !input[at..].starts_with(' ') {
        return Err(error(
            start,
            &msg.text("command.exceptions.incomplete", "Incomplete argument", &[]),
        ));
    }
    let (z, end) = coordinate(at + 1, origin[1])?;
    if end < input.len() {
        if input[end..].starts_with(' ') {
            return Err(error(end + 1, incorrect));
        }
        return Err(error(
            end,
            "Expected whitespace to end one argument, but found trailing data",
        ));
    }
    Ok((x, z))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_command_coords_and_syntax() {
        {
            let parse = |args: &[&str]| parse(args, [-0.25, 32.], Messages(None));
            assert_eq!(parse(&["reset", "~", "~"]), Ok((-1, 2)));
            assert_eq!(parse(&["reset", "#1", "#-1"]), Ok((0, 1)));
            assert_eq!(parse(&["reset", "1d", "~2"]), Ok((1, 4)));
            assert_eq!(parse(&["reset", "0f", "2"]), Ok((0, 2)));
            assert_eq!(
                parse(&["reset", "1", "2d"]).unwrap_err(),
                "Expected whitespace to end one argument, but found trailing data at position 15: ... reset 1 2<--[HERE]"
            );
        }
        {
            for (input, expected) in [
                (
                    "reset",
                    "Unknown command at position 11: ...hunk reset<--[HERE]",
                ),
                (
                    "foo 1 2",
                    "Incorrect argument for command at position 6: chunk <--[HERE]",
                ),
                (
                    "reset 1",
                    "Could not parse command: String index out of range: 13 at position 13: ...nk reset 1<--[HERE]",
                ),
                (
                    "reset ~foo 0",
                    "Expected integer at position 13: ...nk reset ~<--[HERE]",
                ),
                (
                    "reset 1.0 2",
                    "Invalid integer '1.0' at position 12: ...unk reset <--[HERE]",
                ),
                (
                    "reset 1 2 3",
                    "Incorrect argument for command at position 16: ...reset 1 2 <--[HERE]",
                ),
                (
                    "reset 0 2147483648",
                    "Invalid integer '2147483648' at position 14: ...k reset 0 <--[HERE]",
                ),
            ] {
                let args = input.split(' ').collect::<Vec<_>>();
                assert_eq!(
                    parse(&args, [0., 0.], Messages(None)).unwrap_err(),
                    expected
                );
            }
        }
    }
}
