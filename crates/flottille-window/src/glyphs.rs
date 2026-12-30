//! The icons the window adds to the kit's base set (`gpui-design-system`), and the assets that
//! serve them.

use std::borrow::Cow;

use gpui_design_system::{Icon, Icons};
use gpui_kit::{AssetSource, Result, SharedString};

/// The update in the top bar: an arrow up in a circle.
pub const UPDATE: Icon = Icon::Lucide("circle-arrow-up");
/// The agents: a network of nodes.
pub const AGENTS: Icon = Icon::Lucide("network");
/// Hides a project on this machine.
pub const HIDE: Icon = Icon::Lucide("eye-off");
/// Shows a hidden project again.
pub const SHOW: Icon = Icon::Lucide("eye");
/// What confines the agents' commands.
pub const SHIELD: Icon = Icon::Lucide("shield-check");
/// A pull request.
pub const PULL_REQUEST: Icon = Icon::Lucide("git-pull-request");
/// A ticket of the tracker.
pub const TICKET: Icon = Icon::Lucide("ticket");
/// A picture of a message: its chip in the text.
pub const PICTURE: Icon = Icon::Lucide("image");
/// A large pasted text of a message, attached as a file: its chip in the text.
pub const TEXT_FILE: Icon = Icon::Lucide("file-text");
/// Any other file attached to a message: its chip in the text.
pub const FILE: Icon = Icon::Lucide("file");
pub const MILESTONE: Icon = Icon::Lucide("milestone");
/// Someone else: what a session blocked by a person waits on.
pub const PERSON: Icon = Icon::Lucide("user-round");
/// The address of a page a browser shows.
pub const LOCK: Icon = Icon::Lucide("lock");
/// A session the user pinned: it stays open, never closed for inactivity.
pub const PIN: Icon = Icon::Lucide("pin");
/// Changing how a device is drawn.
pub const LOOK: Icon = Icon::Lucide("palette");
/// A bot whose look is a colour or a picture, in a choice that draws no avatar.
pub const BOT: Icon = Icon::Lucide("bot");
/// A bot's routines, in its menu (#2042) and among what is coming.
pub const ROUTINES: Icon = Icon::Lucide("calendar-clock");
/// A usage limit: how much of it is used.
pub const GAUGE: Icon = Icon::Lucide("gauge");
/// What a bot listens to: an ear, as the prototype draws it.
pub const LISTENS: Icon = Icon::Asset(LISTENS_PATH);
/// A device's icon, by its word in the member list (`desktop`, `laptop`, `server`, `phone`,
/// `tablet`): a desktop that is none of them is the monitor.
pub fn device(word: &str) -> Icon {
    match word {
        "laptop" => Icon::Lucide("laptop"),
        "server" => Icon::Lucide("server"),
        "phone" => Icon::Lucide("smartphone"),
        "tablet" => Icon::Lucide("tablet"),
        _ => Icon::Lucide("monitor"),
    }
}

/// The stop action: a small filled square, not Lucide's square in a circle, which blurs into a
/// muddy ring when it is drawn at 14 px.
pub const STOP: Icon = Icon::Filled(STOP_PATH);

/// Nothing: a button whose glyph moves draws it itself, over it.
pub const BLANK: Icon = Icon::Asset(BLANK_PATH);

const BLANK_PATH: &str = "icons/flottille-blank.svg";
const BLANK_SVG: &[u8] = include_bytes!("../assets/icons/blank.svg");
const STOP_PATH: &str = "icons/flottille-stop.svg";
const STOP_SVG: &[u8] = include_bytes!("../assets/icons/stop.svg");

const LISTENS_PATH: &str = "icons/flottille-listens.svg";
const LISTENS_SVG: &[u8] = include_bytes!("../assets/icons/listens.svg");

/// The mark of what runs, still: a ring open on one quarter, with a unit of room around it, so that
/// no edge is cut as it turns. `state.rs` turns it.
pub(crate) const SPINNER: &str = "icons/flottille-spinner.svg";
const SPINNER_SVG: &[u8] = include_bytes!("../assets/icons/spinner.svg");

gpui_kit::assets::icon_assets!(
    Lucide,
    [
        CircleArrowUp,
        GitPullRequest,
        Network,
        Ticket,
        FileText,
        ScanSearch,
        Shrink,
        Plug,
        Power,
        LogIn,
        Blocks,
        Image,
        Milestone,
        Monitor,
        Laptop,
        Server,
        Smartphone,
        Tablet,
        Palette,
        ShieldCheck,
        UserRound,
        Globe,
        Lock,
        Pin,
        Bot,
        CalendarClock,
        Eye,
        EyeOff,
        ArrowRight,
        Gauge,
        CircleUserRound,
        ArrowRightLeft,
        UsersRound,
        Route
    ]
);

/// The assets of the window: the icons of the kit, the Lucide icons the window adds and its own
/// glyphs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == STOP_PATH {
            return Ok(Some(Cow::Borrowed(STOP_SVG)));
        }
        if path == SPINNER {
            return Ok(Some(Cow::Borrowed(SPINNER_SVG)));
        }
        if path == BLANK_PATH {
            return Ok(Some(Cow::Borrowed(BLANK_SVG)));
        }
        if path == LISTENS_PATH {
            return Ok(Some(Cow::Borrowed(LISTENS_SVG)));
        }
        if let Some(picture) = crate::project_picture::asset(path) {
            return Ok(Some(picture));
        }
        match Lucide.load(path)? {
            Some(found) => Ok(Some(found)),
            None => Icons.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Icons.list(path)?;
        paths.extend(Lucide.list(path)?);
        paths.extend(
            crate::project_picture::assets()
                .filter(|own| own.starts_with(path))
                .map(SharedString::from),
        );
        for own in [STOP_PATH, BLANK_PATH, SPINNER, LISTENS_PATH] {
            if own.starts_with(path) {
                paths.push(own.into());
            }
        }
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(icon: Icon) -> String {
        let bytes = Assets.load(&icon.path()).unwrap().unwrap();
        String::from_utf8(bytes.into_owned()).unwrap()
    }

    #[test]
    fn every_icon_the_window_adds_is_embedded_and_listed() {
        let listed = Assets.list("").unwrap();
        for icon in [
            AGENTS,
            UPDATE,
            SHIELD,
            PULL_REQUEST,
            TICKET,
            MILESTONE,
            PIN,
            BOT,
            ROUTINES,
            GAUGE,
            LISTENS,
            STOP,
            Icon::Lucide("power"),
            Icon::Lucide("log-in"),
            device("desktop"),
            device("laptop"),
            device("server"),
            device("phone"),
            device("tablet"),
            LOOK,
            PERSON,
            LOCK,
            crate::tree::GLOBE,
        ] {
            assert!(
                Assets.load(&icon.path()).unwrap().is_some(),
                "{icon:?} is not embedded"
            );
            assert!(listed.contains(&icon.path()), "{icon:?} is not listed");
        }
        assert!(
            Assets.load(&Icon::Plus.path()).unwrap().is_some(),
            "the base set is served too"
        );
    }

    #[test]
    fn every_icon_a_declaration_can_name_is_embedded() {
        for name in [
            "file-text",
            "scan-search",
            "shrink",
            "plug",
            "something-else",
        ] {
            let icon = crate::extensions::icon_named(name);
            assert!(
                Assets.load(&icon.path()).unwrap().is_some(),
                "{name}: {icon:?} is not embedded"
            );
        }
    }

    #[test]
    fn stop_is_a_small_filled_rounded_square_of_flottille_s_own() {
        let svg = text(STOP);
        assert!(svg.contains("fill=\"currentColor\""), "{svg}");
        assert!(!svg.contains("stroke"), "no outline: {svg}");
        assert!(!svg.contains("<circle"), "no circle: {svg}");
        assert!(svg.contains("viewBox=\"0 0 24 24\""));
        let number = |name: &str| -> f32 {
            let at = svg.find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
            svg[at..].split('"').next().unwrap().parse().unwrap()
        };
        let side = number("width");
        assert!((side / 24.0 - 0.45).abs() <= 0.03, "about 45 %: {side}");
        assert!(number("rx") > 0.0, "rounded corners");
        assert!(
            (number("x") + side / 2.0 - 12.0).abs() < 0.01
                && (number("y") + side / 2.0 - 12.0).abs() < 0.01,
            "centred"
        );
    }

    #[test]
    fn the_circled_stop_of_lucide_is_not_embedded_any_more() {
        let listed = Assets.list("").unwrap();
        assert!(!listed.iter().any(|path| path.contains("circle-stop")));
    }

    #[test]
    fn the_stop_action_and_the_ended_mark_are_told_apart() {
        assert_ne!(STOP.path(), Icon::Stopped.path());
        // A small filled square against a large outlined one.
        assert!(!text(STOP).contains("stroke"));
        assert!(text(Icon::Stopped).contains("stroke=\"currentColor\""));
        assert!(text(Icon::Stopped).contains("fill=\"none\""));
    }
}
