//! The commands typed with "/" in the composer.

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius};

use gpui_design_system::Afloat;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{ListRow, palette, presence, section_label, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Styled,
    TestSupportExt as _, WeakEntity, Window, div,
};

use super::Reply;
use crate::actions::Command;
use crate::commands::CommandInfo;
use crate::session::menu::{RELOAD_COMMAND, RELOAD_COMMAND_LINE};

impl Reply {
    /// The commands the `/` list offers now, each with its description: those whose name holds
    /// what follows the `/`, the project's, then the composer's own (`/reload-tools`), which
    /// takes the place of a project's command of its name. None while the list is closed.
    pub fn slash_entries(&self) -> Vec<(String, String)> {
        let (Some(typed), Some(commands), false) = (&self.slash, &self.commands, self.dismissed)
        else {
            return Vec::new();
        };
        let typed = typed.to_lowercase();
        let reviews = |name: &str| self.review && crate::extensions::review::is_command(name);
        commands
            .iter()
            .filter(|p| p.name != RELOAD_COMMAND && p.name.to_lowercase().contains(&typed))
            .filter(|p| !reviews(&p.name))
            .map(|p| (p.name.clone(), p.description.clone()))
            .chain(
                // A bot's tools are its settings' business, never its page's.
                (!self.to_bot && RELOAD_COMMAND.contains(&typed))
                    .then(|| (RELOAD_COMMAND.to_owned(), RELOAD_COMMAND_LINE.to_owned())),
            )
            .chain(
                crate::extensions::review::COMMANDS
                    .iter()
                    .filter(|(name, _)| self.review && name.contains(&typed))
                    .map(|(name, line)| ((*name).to_owned(), (*line).to_owned())),
            )
            .collect()
    }

    /// The daemon has listed the project's commands since the composer was made.
    pub fn knows_commands(&self) -> bool {
        self.commands.is_some()
    }

    pub(super) fn slash_open(&self) -> bool {
        self.slash.is_some() && !self.dismissed
    }

    /// The composer, knowing what the window knows of the parts the user can turn off.
    pub fn with_extensions(mut self, extensions: WeakEntity<crate::extensions::Registry>) -> Self {
        self.extensions = extensions;
        self
    }

    /// The message changed, its cursor at its end: a text set from code says it here.
    pub fn typed(&mut self, text: &str, cx: &mut Context<Self>) {
        self.typed_at(text, text.len(), cx);
    }

    /// The message changed, its cursor at the byte `cursor`: a word there that starts with `/`
    /// opens the list, asking the daemon for the commands again (the project's file is the user's
    /// to edit). The field says it when the user types.
    pub fn typed_at(&mut self, text: &str, cursor: usize, cx: &mut Context<Self>) {
        let cursor = cursor.min(text.len());
        let start = text[..cursor].rfind(char::is_whitespace).map_or(0, |at| {
            at + text[at..].chars().next().map_or(1, char::len_utf8)
        });
        let end = text[cursor..]
            .find(char::is_whitespace)
            .map_or(text.len(), |at| cursor + at);
        // A command's chip is a command already: it opens no list.
        let chipped = self
            .field
            .read(cx)
            .tokens()
            .iter()
            .any(|span| span.range().start < end.max(start + 1) && start < span.range().end);
        let slash = text[start..end]
            .strip_prefix('/')
            .filter(|_| !chipped)
            .map(str::to_owned);
        self.slash_at = start..end;
        // `/review` is offered while Review is on in the project. Not read through the shell,
        // which may be the one setting the text.
        self.review = self.extensions.upgrade().is_some_and(|extensions| {
            extensions
                .read(cx)
                .active(crate::extensions::review::NAME, &self.project)
        });
        if slash.is_none() {
            self.dismissed = false;
        }
        if slash.is_some() && self.slash.is_none() {
            self.list_commands(cx);
        }
        if self.slash != slash {
            self.slash = slash;
            self.highlighted = 0;
            cx.notify();
        }
    }

    /// Asks the daemon for the project's commands: the `/` list offers them, and the chips know
    /// them.
    pub(super) fn list_commands(&self, _: &mut Context<Self>) {
        // A bot is of no project: it has no commands to offer.
        if self.project.is_empty() {
            return;
        }
        let command = Command::Commands {
            project: self.project.clone(),
        };
        self.asks.send(command);
    }

    /// The project's commands, as the daemon listed them.
    pub fn commands_listed(
        &mut self,
        project: &str,
        listed: &Result<Vec<CommandInfo>, String>,
        cx: &mut Context<Self>,
    ) {
        if project != self.project {
            return;
        }
        if let Ok(list) = listed
            && self.commands.as_ref() != Some(list)
        {
            self.commands = Some(list.clone());
            self.highlighted = 0;
            // The commands of a message put back become chips once they are known.
            self.rechip = true;
            cx.notify();
        }
    }

    pub(super) fn highlight(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.slash_entries().len();
        if count > 0 {
            self.highlighted = (self.highlighted as isize + by).rem_euclid(count as isize) as usize;
            cx.notify();
        }
    }

    /// Enter: picks the command the `/` list is on; with none offered, the message is sent as
    /// text.
    pub(super) fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.slash_entries();
        match entries.get(self.highlighted).or(entries.first()) {
            Some((name, _)) => {
                let name = name.clone();
                self.complete(&name, true, window, cx)
            }
            None => self.send(window, cx),
        }
    }

    /// Completes the `/` word at the cursor into `/name `, the rest of the message as it was, for
    /// the user to add what the command is about before sending.
    pub fn pick(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.complete(name, false, window, cx);
    }

    /// `pick`; `entered` when Enter picked it, whose line break the field put after the word.
    /// `/reload-tools` is done at once, its word taken out of the message.
    fn complete(&mut self, name: &str, entered: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.slash = None;
        self.dismissed = true;
        self.has_text = true;
        let now = self.field.read(cx).value().to_string();
        let at = self.slash_at.start.min(now.len())..self.slash_at.end.min(now.len());
        let after = &now[at.end..];
        // The line break Enter put after the word goes.
        let broken = entered && after.starts_with('\n');
        let after = if broken { &after[1..] } else { after };
        if (self.review && crate::extensions::review::is_command(name))
            || (name == RELOAD_COMMAND && !self.to_bot)
        {
            // Done at once: its word leaves the message, and the spaces after it.
            let spaces = after.len() - after.trim_start().len();
            let end = at.end + usize::from(broken) + spaces;
            self.field.update(cx, |field, cx| {
                field.set_selected_range(at.start..end, cx);
                field.replace("", window, cx);
            });
            self.has_text = !self.field.read(cx).value().trim().is_empty();
            if name == RELOAD_COMMAND {
                let command = Command::ReloadTools {
                    session: self.session.clone(),
                };
                self.asks.send(command);
            } else if name == crate::extensions::review::STOP_COMMAND {
                crate::extensions::review::stop(&self.asks, &self.session);
            } else {
                crate::extensions::review::start(&self.asks, &self.session);
            }
            cx.notify();
            return;
        }
        if broken {
            self.field.update(cx, |field, cx| {
                field.set_selected_range(at.end..at.end + 1, cx);
                field.replace("", window, cx);
            });
        }
        // The word becomes the command's chip, a space after it for what it is about.
        self.field
            .update(cx, |field, cx| field.set_selected_range(at.clone(), cx));
        self.tokens.update(cx, |field, cx| {
            field.insert(crate::tokens::command(name), window, cx).ok()
        });
        if !after.starts_with(char::is_whitespace) {
            self.field
                .update(cx, |field, cx| field.insert(" ", window, cx));
        } else {
            let caret = at.start + name.len() + 2;
            self.field
                .update(cx, |field, cx| field.set_selected_range(caret..caret, cx));
        }
        cx.notify();
    }

    /// The commands the message uses now, in the order of their first use: the chips under the
    /// field.
    pub fn commands_used(&self, cx: &App) -> Vec<String> {
        let Some(commands) = &self.commands else {
            return Vec::new();
        };
        let text = self.field.read(cx).value().to_string();
        let mut used: Vec<String> = Vec::new();
        for (_, name) in flottille_core::commands::used(&text, |name| {
            commands.iter().any(|command| command.name == name)
        }) {
            if !used.iter().any(|known| known == name) {
                used.push(name.to_owned());
            }
        }
        used
    }

    /// The `/` list, over the composer: the commands offered. It unfolds when it opens and folds
    /// away when it closes, and its height follows its rows.
    pub(super) fn render_slash(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let entries = self.slash_entries();
        // A word that names no command is a message like any other: nothing to show, unless the
        // project has no command at all.
        let none = self.slash_open()
            && self.slash.as_deref() == Some("")
            && self.commands.as_ref().is_some_and(|c| c.is_empty());
        let open = !entries.is_empty() || none;
        let on = entries.get(self.highlighted).or(entries.first()).cloned();
        if open {
            let now = cx.background_executor().now();
            self.slash_rows.sync(
                entries.into_iter().map(|entry| (entry.0.clone(), entry)),
                now,
                cx.reduce_motion(),
            );
        }
        // The composer's own commands sit under their heading, the project's under theirs: the
        // note about the project's commands belongs to the second one alone.
        let mut builtin: Vec<AnyElement> = Vec::new();
        let mut project: Vec<AnyElement> = Vec::new();
        for row in self.slash_rows.rows() {
            let (name, description) = row.value.clone();
            let is_builtin = name == RELOAD_COMMAND
                || (self.review && crate::extensions::review::is_command(&name));
            let picked = name.clone();
            let mut line = ListRow::new(
                ElementId::Name(format!("slash-{name}").into()),
                format!("/{name}"),
            )
            .line(description)
            .selected(open && on.as_ref().is_some_and(|(on, _)| *on == name));
            if open && !row.placement.is_gone() {
                line = line.on_click(
                    cx.listener(move |this, _, window, cx| this.pick(&picked, window, cx)),
                );
            }
            let item = gpui_design_system::Item::new(
                ElementId::Name(format!("slash-item-{name}").into()),
                row.placement,
                line,
            )
            .gap(space::XS)
            .into_any_element();
            if is_builtin {
                builtin.push(item);
            } else {
                project.push(item);
            }
        }
        let flottille_s = |name: &str| {
            name == RELOAD_COMMAND || (self.review && crate::extensions::review::is_command(name))
        };
        let builtin_listed = self
            .slash_rows
            .rows()
            .any(|row| flottille_s(&row.value.0) && !row.placement.is_gone());
        let project_listed = self
            .slash_rows
            .rows()
            .any(|row| !flottille_s(&row.value.0) && !row.placement.is_gone());
        let note = div()
            .id("slash-none")
            .reads("No command of this project yet: add one in its settings.")
            .px(space::MD)
            .py(space::SM)
            .text_detail()
            .text_color(p.faint)
            .child("No command of this project yet: add one in its settings.")
            .test_support();
        let card = div()
            .id("slash-list")
            .when(open, |card| card.occlude())
            .p(space::SM)
            .rounded(radius::CARD)
            .bg(p.card)
            .border_1()
            .border_color(p.line2)
            .shadow(design::shadow(Afloat::Menu, &p))
            .flex()
            .flex_col()
            // The rows are `Item`s, which fold the gap of this column: it keeps it, and the labels
            // and the note borrow it (`KEPT` in `tests/a_block_has_its_own_space.rs`).
            .gap(space::XS)
            .child(
                presence(
                    "slash-builtin-label",
                    builtin_listed,
                    section_label("Flottille", cx),
                )
                .gap(space::XS),
            )
            .children(builtin)
            .child(
                presence(
                    "slash-project-label",
                    project_listed || none,
                    section_label("This project", cx),
                )
                .gap(space::XS),
            )
            .children(project)
            .child(presence("slash-note", none, note).gap(space::XS))
            .test_support();
        let panel = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(gpui_kit::relative(1.))
            .pb(space::SM)
            .child(presence("slash-panel", open, card));
        // Drawn over the page (deferred) only while it is open or folds away: a deferred draw
        // keeps GPUI from drawing the views around it again from their last frame, so a closed
        // list would have every frame of a face on the page or in the sidebar build the page
        // or the whole shell again (#2047). Folded, it draws nothing, in place.
        let now = cx.background_executor().now();
        if open {
            self.slash_leaving = Some(now + PANEL);
        }
        if self.slash_leaving.is_some_and(|until| now < until) {
            if !open {
                // One frame past the fold, to draw it in place again.
                window.request_animation_frame();
            }
            gpui_kit::deferred(panel).priority(1).into_any_element()
        } else {
            self.slash_leaving = None;
            panel.into_any_element()
        }
    }
}
