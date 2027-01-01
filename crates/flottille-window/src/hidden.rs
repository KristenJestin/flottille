//! Settings, General: the projects and the bots this machine hides (`docs/design.md` §10, the
//! sidebar; #1526, #2101). One list of the one pattern (`ListCard`), each row with a Show that
//! brings the project or the bot back: a row unfolds when one is hidden and folds away when it is
//! shown, and an empty list is one line that says what it is for.

use gpui_design_system::{
    Button, EmptyLine, Icon, ListCard, ListRow, Listing, Section, icon, palette, presence, space,
};
use gpui_kit::{
    Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    Styled, TestSupportExt as _, Window, div, px,
};

use crate::a11y::Told as _;
use crate::commands::ShellOf;
use crate::design::{Scale as _, radius};
use crate::glyphs;
use crate::sentences::say;
use crate::vault::page::headed;

/// A row of the list: a project by its name, or a bot by its id with its name.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Project(String),
    Bot { id: String, name: String },
}

pub struct Hidden {
    shell: ShellOf,
    names: Vec<String>,
    /// The bots, by their ids, each with its name (its id when it is no longer listed).
    bots: Vec<(String, String)>,
    /// The rows as drawn: one that is shown folds away before it is gone.
    rows: Listing<Row>,
    /// What all machines have to do with its section, given by the Settings page that shows it.
    pub(crate) scope: crate::all_settings::ScopeSlot,
}

impl Hidden {
    pub fn new(shell: ShellOf) -> Self {
        Self {
            scope: Default::default(),
            shell,
            names: Vec::new(),
            bots: Vec::new(),
            rows: Listing::default(),
        }
    }

    /// The names of the project rows this machine hides, in the order they were hidden.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// The bots this machine hides, in the order they were hidden: each id with the name its row
    /// says.
    pub fn bots(&self) -> &[(String, String)] {
        &self.bots
    }

    /// What the window says this machine hides; nothing is drawn again when it is what was drawn.
    pub fn set(&mut self, names: Vec<String>, bots: Vec<(String, String)>, cx: &mut Context<Self>) {
        if self.names != names || self.bots != bots {
            self.names = names;
            self.bots = bots;
            cx.notify();
        }
    }
}

impl Render for Hidden {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        // Keyed apart: a bot's id is no project's name.
        let rows = self
            .names
            .iter()
            .map(|name| (format!("project:{name}"), Row::Project(name.clone())))
            .chain(self.bots.iter().map(|(id, name)| {
                (
                    format!("bot:{id}"),
                    Row::Bot {
                        id: id.clone(),
                        name: name.clone(),
                    },
                )
            }));
        self.rows.sync(rows, now, reduce);
        let drawn: Vec<_> = self
            .rows
            .rows()
            .map(|row| (row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new("hidden-projects-list");
        for (placement, row) in drawn {
            // Its ids, its words and its icon: a project's as they were, a bot's beside them.
            let (prefix, key, title, glyph) = match &row {
                Row::Project(name) => ("hidden-project", name.clone(), name.clone(), Icon::Folder),
                Row::Bot { id, name } => ("hidden-bot", id.clone(), name.clone(), glyphs::BOT),
            };
            let id = |part: &str| ElementId::Name(format!("{prefix}-{part}-{key}").into());
            // Not a `cx.listener`: showing it updates this section (its list), which would be
            // updated twice.
            let show = {
                let (shell, row) = (self.shell.clone(), row.clone());
                Button::secondary(id("show"), say!("settings.hidden.show")).on_click(
                    move |_, window, cx| {
                        let row = row.clone();
                        shell
                            .update(cx, |shell, cx| match &row {
                                Row::Project(name) => shell.show_project(name, window, cx),
                                Row::Bot { id, .. } => shell.show_bot(id, window, cx),
                            })
                            .ok();
                    },
                )
            };
            let line = ListRow::new(id("row"), SharedString::from(title))
                .leading(
                    div()
                        .id(id("mark"))
                        .child(icon(glyph).size(px(14.)).text_color(p.faint))
                        .test_support(),
                )
                .trailing(show);
            list = list.item(id("item"), placement, line);
        }
        if crate::settings::frame::as_page(cx) {
            let empty = self.rows.is_empty();
            let none = div()
                .id("hidden-projects-empty")
                .reads(say!("settings.hidden.empty"))
                .text_interface()
                .text_color(p.mute)
                .child(say!("settings.hidden.empty"))
                .test_support();
            let none = div()
                .px(space::LG)
                .py(space::MD)
                .rounded(radius::CARD)
                .bg(p.card)
                .child(none);
            let lines = div()
                .flex()
                .flex_col()
                .child(presence("hidden-projects-list-block", !empty, list))
                .child(presence("hidden-projects-empty-block", empty, none));
            let title = Some(say!("settings.subjects.general.hidden"));
            return headed("hidden-projects", title, None, None, lines, cx).into_any_element();
        }
        let count = self.names.len() + self.bots.len();
        let section = crate::all_settings::scoped(
            Section::new("hidden-projects", say!("settings.hidden.title")),
            self.scope.get(),
            cx,
        )
        .count(count.to_string())
        .sentence(say!("settings.hidden.sentence"))
        .child(
            div()
                .flex()
                .flex_col()
                .child(presence(
                    "hidden-projects-list-block",
                    !self.rows.is_empty(),
                    list,
                ))
                .child(presence(
                    "hidden-projects-empty-block",
                    self.rows.is_empty(),
                    EmptyLine::new(
                        "hidden-projects-empty",
                        glyphs::SHOW,
                        say!("settings.hidden.empty"),
                    ),
                )),
        );
        div().text_color(p.text).child(section).into_any_element()
    }
}
