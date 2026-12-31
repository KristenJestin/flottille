//! A bot's face as a picture in its own folder (`docs/bots.md`, "Its look"), for the program a
//! bot gives it to: the window's own drawing, never a second one.

use flottille_core::bot::{Bot, Look};

use crate::daemon::Daemon;

/// The file, in the bot's folder.
pub const FILE: &str = "face.png";
/// Its side in pixels: transparent around the head.
const SIDE: u32 = 256;

/// The face of `look` at `expression` and `side` as a PNG: `None` for a colour, an icon or a
/// picture, which the window draws with GPUI alone.
pub fn drawn(look: &Look, expression: &str, side: u32) -> Option<Vec<u8>> {
    let Look::Face {
        head,
        colour,
        mouth,
        style,
    } = look
    else {
        return None;
    };
    let style = flottille_face::Style::named(
        style.eyes.as_deref(),
        style.top.as_deref(),
        style.mark.as_deref(),
        style.temper.as_deref(),
    );
    flottille_window::face::Still::named_dressed(head, colour, expression, side, *mouth, style)
        .ok()?
        .png()
        .ok()
}

/// Keeps the face of `bot` in its folder, awake and at rest: the picture it has, the face the
/// window draws, or no file for a colour or an icon (the window draws their tile with GPUI, which
/// no window-less code can). Written only when it differs, so that a start or a change that is not
/// its look's leaves it alone.
pub fn keep(daemon: &Daemon, bot: &Bot) {
    if bot.machine.is_some() {
        return;
    }
    let picture = match &bot.look {
        Look::Picture(true) => daemon
            .read(|store| store.bot_picture(&bot.id))
            .ok()
            .flatten(),
        look => drawn(look, "awake", SIDE),
    };
    let file = daemon.paths.bot(&bot.id).join(FILE);
    match picture {
        Some(bytes) if std::fs::read(&file).ok().as_deref() != Some(&bytes) => {
            // Never through a link the bot left there.
            let _ = std::fs::remove_file(&file);
            let written = flottille_core::paths::ensure_private_dir(&daemon.paths.bot(&bot.id))
                .map_err(|error| error.to_string())
                .and_then(|()| std::fs::write(&file, bytes).map_err(|error| error.to_string()));
            if let Err(error) = written {
                eprintln!("flottille daemon: the face of {}: {error}", bot.id);
            }
        }
        Some(_) => {}
        None => {
            let _ = std::fs::remove_file(&file);
        }
    }
}

/// Keeps the face of every bot of this machine, once the daemon starts: a bot of before has none
/// yet, and one whose look changed while no daemon ran has the former one.
pub fn keep_all(daemon: &Daemon) {
    for bot in daemon.read(|store| store.bots()).unwrap_or_default() {
        keep(daemon, &bot);
    }
}
