//! Flottille's own icons: a closed list of 49 drawings in two tones, one file each
//! (`assets/icons/`), and the assets that serve them. The window's assets answer the names the kit
//! (`gpui-design-system`) gives its icons, so its menus and its dialogs take these drawings too, and
//! nothing of the kit's own set is ever served.
//!
//! A state is no icon: it is a mark, told by its shape (`assets/marks/`).

use std::borrow::Cow;

use gpui_design_system::Icon;
use gpui_kit::{AssetSource, Result, SharedString};

/// The agents.
pub const AGENTS: Icon = BOT;
/// A session.
pub const SESSION: Icon = Icon::Lucide("prompt");
/// Shows something hidden, or its work.
pub const SHOW: Icon = Icon::Lucide("eye");
/// What confines the agents' commands: the shield of approvals.
pub const SHIELD: Icon = Icon::Lucide("hand");
/// A pull request.
pub const PULL_REQUEST: Icon = Icon::Lucide("git-branch");
/// A ticket of the tracker.
pub const TICKET: Icon = Icon::Lucide("tag");
/// What is attached to a message: its chip in the text.
pub const FILE: Icon = Icon::Lucide("file-text");
/// A milestone, a list of tickets.
pub const MILESTONE: Icon = Icon::Lucide("list");
/// A bot's work.
pub const WORK: Icon = Icon::Lucide("list");
/// The settings of one thing; Flottille's own have the gear.
pub const SLIDERS: Icon = Icon::Lucide("sliders-horizontal");
/// A bot whose look is a colour or a picture, in a choice that draws no avatar.
pub const BOT: Icon = Icon::Lucide("bot");
/// What a bot knows.
pub const BOOK: Icon = Icon::Lucide("book");
/// A bot's routines, in its menu (#2042) and among what is coming.
pub const ROUTINES: Icon = Icon::Clock;
/// A usage limit: how much of it is used.
pub const GAUGE: Icon = Icon::Lucide("chart-column");
/// What a bot listens to.
pub const LISTENS: Icon = Icon::Bell;
/// Something said, to write again.
pub const MESSAGE: Icon = Icon::Lucide("message-square");
/// A local service, and its page.
pub const SERVICE: Icon = Icon::Lucide("layers");
/// A copy of a project, which a session works in.
pub const WORKSPACE: Icon = Icon::Lucide("copy");
/// A machine that serves, several machines.
pub const MACHINES: Icon = Icon::Lucide("server");
/// A connection.
pub const PLUG: Icon = Icon::Lucide("plug");
/// Something of the web: a page, a ticket or a pull request on its forge, an address.
pub const GLOBE: Icon = Icon::Lucide("globe");
/// Signs in, a secret.
pub const LOCK: Icon = Icon::Lucide("lock");
/// What is not kept, beside [`LOCK`].
pub const OPEN: Icon = Icon::Lucide("lock-open");
/// The programs an agent runs in.
pub const PROGRAM: Icon = Icon::Terminal;
/// Something that failed.
pub const FAILED: Icon = Icon::Warning;
/// The update in the top bar.
pub const UPDATE: Icon = Icon::Send;
/// What can be undone.
pub const UNDO: Icon = Icon::Lucide("undo-2");
/// The stop action.
pub const STOP: Icon = Icon::Lucide("stop");

/// A device's icon, by its word in the member list (`desktop`, `laptop`, `server`, `phone`,
/// `tablet`): a desktop that is none of them is the monitor.
pub fn device(word: &str) -> Icon {
    match word {
        "laptop" => Icon::Lucide("laptop"),
        "server" => MACHINES,
        "phone" => Icon::Lucide("smartphone"),
        "tablet" => Icon::Lucide("tablet"),
        _ => Icon::Lucide("monitor"),
    }
}

/// What a request does, by the kind Flottille gives it (`deeds`): one it does not know is a warning.
pub fn deed(code: &str) -> Icon {
    match code {
        "put_online" | "publish" | "read_page" => GLOBE,
        "install" => Icon::Lucide("box"),
        "delete" => Icon::Trash,
        "write_server" => MACHINES,
        "connection" | "connections" => PLUG,
        "change_file" | "read" => FILE,
        "commit" | "workspace" => Icon::Branch,
        "pull_request" => PULL_REQUEST,
        "ticket" => TICKET,
        "checks" => Icon::Play,
        "routine" => ROUTINES,
        "service" => SERVICE,
        "project" => SLIDERS,
        "bot" => BOT,
        "session" | "read_session" => SESSION,
        "send" => MESSAGE,
        "about" => BOOK,
        _ => Icon::Warning,
    }
}

/// The mark of what runs, still.
pub const RUNS: Icon = Icon::Asset(SPINNER);
/// The mark of what is at rest: stopped, interrupted.
pub const RESTS: Icon = Icon::Asset("marks/rest.svg");
/// The mark of what waits for someone else.
pub const THEM: Icon = Icon::Asset("marks/them.svg");
/// The logos of the forges and the trackers (`assets/logos/README.md`).
pub const GITHUB: Icon = Icon::Asset("logos/github.svg");
pub const GITLAB: Icon = Icon::Asset("logos/gitlab.svg");
pub const JIRA: Icon = Icon::Asset("logos/jira.svg");
pub const BITBUCKET: Icon = Icon::Asset("logos/bitbucket.svg");
/// Nothing, in the place of an icon: the words beside it stay in line with those of the others.
pub const BLANK: Icon = Icon::Asset("marks/blank.svg");

/// The mark of what runs: a ring open on one quarter, with a unit of room around it, so that no edge
/// is cut as it turns. `state.rs` turns it.
pub(crate) const SPINNER: &str = "marks/run.svg";

/// Flottille's mark, the boat, as the brand draws it: its colour is the text's.
pub(crate) const BOAT: &str = "brand/mark.svg";

macro_rules! drawn {
    ($($name:literal,)+) => {
        /// The closed list: a new icon is validated first, then added here with its file.
        pub const DRAWN: &[(&str, &[u8])] =
            &[$(($name, include_bytes!(concat!("../assets/icons/", $name, ".svg"))),)+];
    };
}

drawn![
    "app-window",
    "arrow-up",
    "ask",
    "bell",
    "book",
    "bot",
    "box",
    "chart-column",
    "check",
    "chevron-left",
    "chevron-right",
    "circle-alert",
    "clock",
    "copy",
    "database",
    "ellipsis",
    "eye",
    "file-text",
    "folder",
    "git-branch",
    "globe",
    "hand",
    "laptop",
    "layers",
    "list",
    "lock",
    "lock-open",
    "mail",
    "message-square",
    "monitor",
    "panel-right-open",
    "paperclip",
    "play",
    "plug",
    "plus",
    "prompt",
    "search",
    "server",
    "settings",
    "sliders-horizontal",
    "smartphone",
    "sparkles",
    "stop",
    "tablet",
    "tag",
    "trash",
    "undo-2",
    "x",
    "zap",
];

/// What else is served, by its path.
const OTHERS: [(&str, &[u8]); 9] = [
    (SPINNER, include_bytes!("../assets/marks/run.svg")),
    ("marks/rest.svg", include_bytes!("../assets/marks/rest.svg")),
    ("marks/them.svg", include_bytes!("../assets/marks/them.svg")),
    (
        "marks/blank.svg",
        include_bytes!("../assets/marks/blank.svg"),
    ),
    (BOAT, include_bytes!("../../../assets/brand/mark.svg")),
    (
        "logos/github.svg",
        include_bytes!("../assets/logos/github.svg"),
    ),
    (
        "logos/gitlab.svg",
        include_bytes!("../assets/logos/gitlab.svg"),
    ),
    ("logos/jira.svg", include_bytes!("../assets/logos/jira.svg")),
    (
        "logos/bitbucket.svg",
        include_bytes!("../assets/logos/bitbucket.svg"),
    ),
];

/// The names the kit asks for that are no file of the list: the drawing that answers each, and how
/// far it is turned, in degrees.
const ANSWERS: &[(&str, &str, i32)] = &[
    ("arrow-down", "arrow-up", 180),
    ("chevron-down", "chevron-right", 90),
    ("chevron-up", "chevron-right", -90),
    ("chevrons-up-down", "chevron-right", 90),
    ("external-link", "globe", 0),
    ("file", "file-text", 0),
    ("key-round", "lock", 0),
    ("maximize-2", "eye", 0),
    ("menu", "panel-right-open", 180),
    ("pencil", "sliders-horizontal", 0),
    ("quote", "message-square", 0),
    ("replace", "tag", 0),
    ("rotate-cw", "undo-2", 0),
    ("terminal", "app-window", 0),
    ("triangle-alert", "circle-alert", 0),
];

/// The names of the kit that have no drawing: the window says those things by their words alone, or
/// by a mark, and draws none of the kit's components that would ask for one (the two steppers ask
/// for `minus`). `tests/icons.rs` holds it to that.
pub const UNDRAWN: [&str; 8] = [
    "circle-dot",
    "fold-vertical",
    "grip-vertical",
    "minus",
    "slash",
    "square",
    "unlink",
    "unplug",
];

/// The assets of the window: its icons, its marks and the boat.
#[derive(Clone, Copy, Debug, Default)]
pub struct Assets;

fn drawn(name: &str) -> Option<&'static [u8]> {
    let (_, svg) = DRAWN.iter().find(|(drawn, _)| *drawn == name)?;
    Some(svg)
}

/// `svg` turned by `degrees` around the middle of its 24 units.
fn turned(svg: &[u8], degrees: i32) -> Option<Vec<u8>> {
    let svg = std::str::from_utf8(svg).ok()?;
    let (open, rest) = svg.split_at(svg.find("<svg")?);
    let (root, rest) = rest.split_at(rest.find('>')? + 1);
    let body = rest.trim_end().strip_suffix("</svg>")?;
    let whole = format!("{open}{root}<g transform=\"rotate({degrees} 12 12)\">{body}</g></svg>");
    Some(whole.into_bytes())
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let mut others = OTHERS.iter().chain(crate::brands::FILES);
        if let Some((_, svg)) = others.find(|(other, _)| *other == path) {
            return Ok(Some(Cow::Borrowed(svg)));
        }
        if let Some(picture) = crate::project_picture::asset(path) {
            return Ok(Some(picture));
        }
        let name = path
            .strip_prefix("icons/")
            .and_then(|name| name.strip_suffix(".svg"));
        let Some(name) = name else { return Ok(None) };
        if let Some(svg) = drawn(name) {
            return Ok(Some(Cow::Borrowed(svg)));
        }
        let answer = ANSWERS.iter().find(|(asked, ..)| *asked == name);
        Ok(answer.and_then(|(_, by, degrees)| match degrees {
            0 => drawn(by).map(Cow::Borrowed),
            degrees => turned(drawn(by)?, *degrees).map(Cow::Owned),
        }))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let drawn = DRAWN.iter().map(|(name, _)| *name);
        let icons = drawn.chain(ANSWERS.iter().map(|(asked, ..)| *asked));
        Ok(icons
            .map(|name| format!("icons/{name}.svg"))
            .chain(OTHERS.iter().map(|(other, _)| (*other).to_owned()))
            .chain(
                crate::brands::FILES
                    .iter()
                    .map(|(brand, _)| (*brand).to_owned()),
            )
            .chain(crate::project_picture::assets())
            .filter(|served| served.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}
