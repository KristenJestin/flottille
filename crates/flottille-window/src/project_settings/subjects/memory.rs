//! Memory: whether what is learned in the project is kept, and where it is read.

use gpui_design_system::{Button, Skeleton, Switch, awaiting};
use gpui_kit::{AnyElement, Context, IntoElement, Window};

use super::super::ProjectSettingsPage;
use super::groups;
use crate::design::HEADER;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::Reveal;
use crate::settings::card::{SettingsCard, setting};
use crate::settings::own::Own;
use crate::settings::subject::{Line, Subject, place};

pub static SUBJECT: Subject<ProjectSettingsPage> = Subject::new(
    "memory",
    groups::uses,
    glyphs::BOOK,
    || say!("settings.subjects.memory.title"),
    LINES,
)
.off(|page, cx| page.memory.read(cx).is_off())
.draw(draw);

const LINES: &[Line<ProjectSettingsPage>] = &[
    Line::new("memory", || say!("settings.subjects.memory.switch"))
        .also(|| say!("project_settings.words.memory")),
    Line::new("memory", || say!("project_settings.memory.kept")),
];

fn draw(
    page: &mut ProjectSettingsPage,
    _: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> Vec<AnyElement> {
    let memory = page.memory.read(cx);
    // Off for every project, no project keeps any.
    let (known, everywhere, own) = (memory.is_known(), memory.is_on_everywhere(), memory.on());
    let waits = memory.is_switching();
    let flips = page.memory.downgrade();
    let switch = Switch::new(
        "project-memory-on",
        everywhere && own,
        say!("settings.subjects.memory.switch"),
    )
    .unlabelled()
    .disabled(!everywhere || waits)
    .on_click(move |_, _, cx| {
        flips.update(cx, |memory, cx| memory.flip(cx)).ok();
    });
    let follows = page.memory.downgrade();
    let said = match everywhere {
        true => say!("common.is_on"),
        false => say!("common.is_off"),
    };
    let line = Own::new(
        "project-memory",
        say!("settings.subjects.memory.switch"),
        everywhere && !own,
        said,
    )
    .held((!everywhere).then(|| say!("project_settings.memory.off_everywhere")))
    .base(&page.shell, Reveal::Line("memory", "memory-on"))
    .on_follow(move |_, cx| {
        follows.update(cx, |memory, cx| memory.flip(cx)).ok();
    })
    .line(switch, cx);
    let (shell, project) = (page.shell.clone(), page.name.clone());
    let read = Button::secondary("project-memory-read", say!("project_settings.memory.read"))
        .on_click(move |_, window, cx| {
            shell
                .update(cx, |shell, cx| shell.open_memory(&project, window, cx))
                .ok();
        });
    let card = SettingsCard::new("project-memory")
        .sentence(say!("project_settings.memory.line"))
        .line(line)
        .line(setting(
            "project-memory-kept",
            say!("project_settings.memory.kept"),
            None,
            read,
            cx,
        ));
    let card = awaiting(
        "project-memory-waiting",
        !known,
        Skeleton::new("project-memory-skeleton").h(HEADER),
        card,
    );
    vec![place("memory", card).into_any_element()]
}
