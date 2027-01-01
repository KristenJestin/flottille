//! A project's commands in its Settings (`docs/commands.md`): named instructions that `/name`
//! sends to the session's agent. The window writes nothing itself: every add, edit and removal is
//! the daemon's (`command.*`), and the section shows the list the daemon gives next. The
//! "Commands" section has the modal that adds one (from the list of templates, or blank) or edits
//! one.

use std::collections::HashMap;
use std::rc::Rc;

use flottille_core::commands::TEMPLATES;
use gpui_design_system::toast::uncovered;
use gpui_design_system::{
    Button, Confirm, EmptyLine, Field, Icon, ListCard, ListRow, Listing, Menu, Modal, Section,
    Toast, follow_theme, icon, palette, presence, presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, Focusable as _, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, TestSupportExt as _, WeakEntity, Window, div, px,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::actions::{ClaudeKind, Command, CommandWrite};
use crate::claude::{Found, found_block};
use crate::design::{self, Scale as _, radius};
use crate::opening::{For, Opened, Unread, said_opening};
use crate::sentences::say;
use crate::settings::frame::as_page;
use crate::shell::Shell;
use crate::vault::page::headed;

/// A command as the daemon shows it (`docs/protocol.md`, "The command methods").
#[derive(Clone, Debug, PartialEq)]
pub struct CommandInfo {
    pub name: String,
    pub description: String,
    /// Empty unless the daemon gave it whole (`command.show`).
    pub instructions: String,
}

impl CommandInfo {
    pub fn of(value: &Value) -> Self {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        Self {
            name: text(&value["name"]),
            description: text(&value["description"]),
            instructions: text(&value["instructions"]),
        }
    }
}

/// Sends `command` the way the entity was given when it was made (`asks`: its machine's actions,
/// #1271), or, given none, through the shell.
pub(crate) fn ask(
    shell: &WeakEntity<Shell>,
    asks: &Option<crate::actions::Actions>,
    command: Command,
    cx: &mut App,
) {
    match asks {
        Some(asks) => asks.send(command),
        None => {
            shell.update(cx, |shell, _| shell.perform(command)).ok();
        }
    }
}

/// The shell, as the pages of one machine (`None`: this one) ask it: what they send goes to
/// that machine, whichever is in front when they send it. A section, a dialog, a toast's action
/// or a timer of a machine's pages holds it from the moment it is made, so nothing they do later
/// is addressed by the machine shown then (#1271).
#[derive(Clone)]
pub struct ShellOf {
    shell: WeakEntity<Shell>,
    machine: Option<String>,
}

impl ShellOf {
    /// The shell as the pages of `machine` (`None`: this one) ask it.
    pub fn on(shell: WeakEntity<Shell>, machine: Option<String>) -> Self {
        Self { shell, machine }
    }

    /// The machine these pages are of (`None`: this one).
    pub fn machine(&self) -> Option<&str> {
        self.machine.as_deref()
    }

    /// Asks the daemon of its machine now: from a click, a timer or a dialog, never while the
    /// shell is being updated ([`perform_later`] then).
    pub(crate) fn perform(&self, command: Command, cx: &mut App) {
        let machine = self.machine.as_deref();
        self.shell
            .update(cx, |shell, _| shell.perform_on(machine, command))
            .ok();
    }
}

/// This machine's pages: a section made outside any machine's pages (a test's) is this one's.
impl From<WeakEntity<Shell>> for ShellOf {
    fn from(shell: WeakEntity<Shell>) -> Self {
        Self::on(shell, None)
    }
}

impl std::ops::Deref for ShellOf {
    type Target = WeakEntity<Shell>;

    fn deref(&self) -> &WeakEntity<Shell> {
        &self.shell
    }
}

/// Asks the daemon of the machine `shell` is of, once the update running now is over: the shell
/// hands its answers to these views while it is itself being updated, and a view cannot update it
/// then.
pub(crate) fn perform_later(shell: &ShellOf, command: Command, cx: &mut App) {
    let (shell, machine) = (shell.shell.clone(), shell.machine.clone());
    cx.defer(move |cx| {
        shell
            .update(cx, |shell, _| shell.perform_on(machine.as_deref(), command))
            .ok();
    });
}

/// A one-line field with the window's editor style.
pub(crate) fn line_field(
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut field = InputState::new(window, cx).placeholder(placeholder);
        follow_theme(&mut field, cx);
        field
    })
}

/// A field in the modals: a box around an input.
pub(crate) fn boxed(
    id: impl Into<ElementId>,
    field: impl IntoElement,
    cx: &App,
) -> impl IntoElement {
    boxed_edged(id, field, palette(cx).field_line, cx)
}

/// [`boxed`] for a short value (a name, a word, a number): as wide as what it holds, at most
/// `SHORT_FIELD`, where a long text keeps the column's width (#1689).
pub(crate) fn boxed_short(
    id: impl Into<ElementId>,
    field: impl IntoElement,
    cx: &App,
) -> impl IntoElement {
    div()
        .w_full()
        .max_w(space::SHORT_FIELD)
        .child(boxed(id, field, cx))
}

/// [`boxed`], its edge in `edge`: a field whose edge says something of its value.
pub(crate) fn boxed_edged(
    id: impl Into<ElementId>,
    field: impl IntoElement,
    edge: gpui_kit::Hsla,
    cx: &App,
) -> impl IntoElement {
    let p = palette(cx);
    div()
        .id(id)
        .min_h(design::FIELD)
        .px(space::MD)
        .py(space::XS)
        .rounded(radius::CONTROL)
        .bg(p.field)
        .border_1()
        .border_color(edge)
        .flex()
        .items_center()
        .mono_code()
        .child(field)
        .child(uncovered("uncovered"))
        .test_support()
}

/// A line that says what went wrong, in the alarm colour: it unfolds when there is one and folds
/// away when it is cleared. `id` is the line's; `above` is the space above it, folded with it.
pub(crate) fn problem_line(
    id: &'static str,
    problem: Option<SharedString>,
    above: Pixels,
    cx: &App,
) -> impl IntoElement + use<> {
    let p = palette(cx);
    presence_of(format!("{id}-block"), problem, move |problem| {
        div()
            .id(id)
            .reads(problem.clone())
            .text_detail()
            .text_color(p.fail)
            .child(problem)
            .test_support()
            .into_any_element()
    })
    .space(above)
}

/// The line of a long form that says once what is above it is required and what is below can stay
/// empty: "Optional", its words, a rule to the end. It is drawn with what is there, and says the
/// same in its label.
pub(crate) fn optional_line(id: &'static str, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    div()
        .id(id)
        .reads("Optional: everything below can stay empty")
        .flex()
        .items_center()
        .gap(space::SM)
        .child(div().mono_small().text_color(p.faint).child("Optional"))
        .child(
            div()
                .text_detail()
                .text_color(p.mute)
                .child("everything below can stay empty"),
        )
        .child(div().flex_1().h(px(1.)).bg(p.line))
        .test_support()
}

/// A column whose children each hold the space above them themselves: a block with
/// `.space(gap)`, a child that is always there through [`spaced`]. It is pulled up by `gap`, so
/// its first child lands where the column's own parent put it (a `Section`'s gap under its
/// header). A column of blocks that are all folded is not nothing: it still takes its slot (the
/// parent's gap above it, and its pull is not counted in the parent's height); a `Section`'s
/// column is drawn through [`section_blocks`] for that.
pub(crate) fn stack(gap: Pixels) -> gpui_kit::Div {
    div().flex().flex_col().mt(-gap)
}

/// The [`stack`] of blocks under the header of a `Section`, which is drawn while `open` (while one
/// of its blocks is shown) and folds away with the last: a `Section` puts its own gap above each
/// child, so a column of blocks that are all folded would leave that gap under the header. It
/// is the one block of the window that keeps the gap of its parent (`.gap(..)`), because the
/// kit's `Section` is the parent, and keeps its gap.
pub(crate) fn section_blocks(
    id: &'static str,
    open: bool,
    gap: Pixels,
    blocks: gpui_kit::Div,
) -> impl IntoElement {
    presence(id, open, blocks).gap(gap)
}

/// A child that is always there, in a [`stack`] of the same `gap`.
pub(crate) fn spaced(gap: Pixels, child: impl IntoElement) -> gpui_kit::Div {
    div().mt(gap).child(child)
}

/// How much of what one may press is shown on its button: the rest is said once it is pressed.
const OFFERED: usize = 72;

/// Words one may press in place of writing them, a button each, `<id>-<its place>`; `on_press` is
/// given the place of the one pressed.
pub(crate) fn offered(
    id: &str,
    words: &[String],
    on_press: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> gpui_kit::Div {
    let on_press = Rc::new(on_press);
    let buttons = words.iter().enumerate().map(move |(at, words)| {
        let on_press = on_press.clone();
        let shown = match words.char_indices().nth(OFFERED) {
            Some((end, _)) => format!("{}…", words[..end].trim_end()),
            None => words.clone(),
        };
        Button::secondary(format!("{id}-{at}"), shown)
            .on_click(move |_, window, cx| on_press(at, window, cx))
    });
    div()
        .flex()
        .flex_wrap()
        .gap(design::step::TIGHT)
        .children(buttons)
}

/// The "⋯" menu of a row of a list, made once per row and kept: its button is
/// `<prefix>-more-<key>`. `make` gets the key and the empty menu.
pub(crate) fn menu_of<V: 'static>(
    menus: &mut HashMap<String, Entity<Menu>>,
    prefix: &str,
    key: &str,
    cx: &mut Context<V>,
    make: impl FnOnce(&str, Menu) -> Menu,
) -> Entity<Menu> {
    if let Some(menu) = menus.get(key) {
        return menu.clone();
    }
    let id = ElementId::Name(format!("{prefix}-more-{key}").into());
    let menu = cx.new(|cx| make(key, Menu::new(id, "More", cx)));
    menus.insert(key.to_owned(), menu.clone());
    menu
}

// ── The section ────────────────────────────────────────────────────────────────────────────────

/// What the section says a command is.
pub const SENTENCE: &str = "Instructions you send to a session by typing /name in its composer, \
                            so you never type them again.";

/// What the dialog says a command is, before its templates.
pub const EXPLAINED: &str = "A command is instructions you send to a session by typing /name in \
                             its composer. Start from one of these, or from nothing; you can edit \
                             it before saving.";

/// What the dialog is open on.
#[derive(Clone, Debug, PartialEq)]
enum Form {
    /// Which template, or a blank one.
    Choosing,
    /// A command written out: a new one, or the one named.
    Editing(Option<String>),
}

struct Fields {
    name: Entity<InputState>,
    description: Entity<InputState>,
    instructions: Entity<TextareaState>,
}

/// What a write was, for the toast its answer says.
#[derive(Clone, Debug, PartialEq)]
pub enum Writing {
    Added(String),
    Saved(String),
    Removed(String),
}

impl Writing {
    /// What says it was refused, in a toast: no form is there to say it.
    pub fn refused(&self) -> String {
        match self {
            Writing::Added(name) => format!("The command {name} was not added"),
            Writing::Saved(name) => format!("The command {name} was not saved"),
            Writing::Removed(name) => format!("The command {name} was not removed"),
        }
    }
}

pub struct CommandsSection {
    shell: ShellOf,
    project: String,
    listed: Option<Vec<CommandInfo>>,
    /// The rows as drawn: a removed command folds away before it is gone.
    rows: Listing<CommandInfo>,
    menus: HashMap<String, Entity<Menu>>,
    /// Why the list cannot be read.
    problem: Option<SharedString>,
    form: Opened<Form>,
    /// Made when the dialog first opens, which is when a window is at hand.
    fields: Option<Fields>,
    form_error: Option<SharedString>,
    /// The command being read to be edited.
    reading: Opened<String>,
    /// The commands saved and not answered, on which Edit waits.
    unread: Unread,
    confirming: Option<String>,
    /// The command the confirmation names, kept while it fades away.
    asked: String,
    /// What the project's `.claude/commands` holds, as the daemon last found it.
    found: Option<Vec<Found>>,
    found_rows: Listing<Found>,
    importing: bool,
    _subscriptions: Vec<Subscription>,
}

impl CommandsSection {
    pub fn new(shell: ShellOf, project: String) -> Self {
        let unread = Unread::of(&shell, format!("{project}/commands"));
        Self {
            shell,
            project,
            listed: None,
            rows: Listing::default(),
            menus: HashMap::new(),
            problem: None,
            form: Opened::default(),
            fields: None,
            form_error: None,
            reading: Opened::default(),
            unread,
            confirming: None,
            asked: String::new(),
            found: None,
            found_rows: Listing::default(),
            importing: false,
            _subscriptions: Vec::new(),
        }
    }

    /// The commands as last listed; `None` until the daemon has said.
    pub fn commands(&self) -> Option<&[CommandInfo]> {
        self.listed.as_deref()
    }

    /// What `.claude/commands` holds, as the daemon last found it.
    pub fn found(&self) -> Option<&[Found]> {
        self.found.as_deref()
    }

    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    pub fn is_confirming(&self) -> bool {
        self.confirming.is_some()
    }

    pub fn form_error(&self) -> Option<&str> {
        self.form_error.as_deref()
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn description_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.description)
    }

    pub fn name_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.name)
    }

    pub fn instructions_field(&self) -> Option<&Entity<TextareaState>> {
        self.fields.as_ref().map(|f| &f.instructions)
    }

    /// Asks the daemon for the list, and for what `.claude/commands` holds.
    pub fn read(&self, cx: &mut Context<Self>) {
        let project = self.project.clone();
        perform_later(
            &self.shell,
            Command::Commands {
                project: project.clone(),
            },
            cx,
        );
        let kind = ClaudeKind::Command;
        perform_later(&self.shell, Command::ClaudeFound { project, kind }, cx);
    }

    /// The daemon's list.
    pub fn listed(&mut self, listed: Result<Vec<CommandInfo>, String>, cx: &mut Context<Self>) {
        match listed {
            Ok(list) => {
                self.problem = None;
                if self.listed.as_ref() != Some(&list) {
                    self.listed = Some(list);
                }
            }
            Err(why) => self.problem = Some(why.into()),
        }
        cx.notify();
    }

    /// What the daemon found in `.claude/commands`. A folder that cannot be read offers nothing.
    pub fn found_listed(&mut self, found: Result<Vec<Found>, String>, cx: &mut Context<Self>) {
        let found = found.unwrap_or_default();
        if self.found.as_ref() != Some(&found) {
            self.found = Some(found);
            cx.notify();
        }
    }

    /// Imports `name` from `.claude/commands`, or all that can be.
    pub fn import(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if self.importing {
            return;
        }
        self.importing = true;
        let command = Command::ClaudeImport {
            project: self.project.clone(),
            kind: ClaudeKind::Command,
            names: name.map(|name| vec![name]),
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// The daemon's answer to an import: the lists, read again, show it, and a toast says what they
    /// do not.
    pub fn imported(&mut self, read: Result<Value, String>, cx: &mut Context<Self>) {
        self.importing = false;
        if let Some(said) = crate::claude::imported_toast(ClaudeKind::Command, &read) {
            toast(said, cx);
        }
        self.read(cx);
        cx.notify();
    }

    fn fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Fields {
        if self.fields.is_none() {
            let name = line_field("open-prs", window, cx);
            let description = line_field("Open the workspace's pull requests", window, cx);
            let instructions = cx.new(|cx| {
                let mut field = TextareaState::new(window, cx)
                    .auto_grow(4, 10)
                    .placeholder("What the agent is sent");
                follow_theme(&mut field, cx);
                field
            });
            // Typing clears what a refusal said.
            for input in [&name, &description] {
                self._subscriptions
                    .push(cx.subscribe(input, |this, _, event, cx| {
                        if matches!(event, InputEvent::Change) && this.form_error.take().is_some() {
                            cx.notify();
                        }
                    }));
            }
            self.fields = Some(Fields {
                name,
                description,
                instructions,
            });
        }
        self.fields.as_ref().expect("made above")
    }

    /// "New command": what a command is, the templates, and a blank one.
    pub fn add(&mut self, cx: &mut Context<Self>) {
        self.form.open(Form::Choosing);
        // The one being read to be edited no longer opens over it.
        self.unread.forget(cx);
        self.form_error = None;
        cx.notify();
    }

    fn blank(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fill(None, window, cx);
    }

    /// Opens the form on `info`, or empty.
    fn fill(&mut self, info: Option<&CommandInfo>, window: &mut Window, cx: &mut Context<Self>) {
        let fields = self.fields(window, cx);
        let (name, description, instructions) = (
            fields.name.clone(),
            fields.description.clone(),
            fields.instructions.clone(),
        );
        let text = |f: fn(&CommandInfo) -> &str| info.map(f).unwrap_or_default().to_owned();
        name.update(cx, |f, cx| {
            f.set_value(text(|i| &i.name), window, cx);
        });
        description.update(cx, |f, cx| {
            f.set_value(text(|i| &i.description), window, cx);
        });
        instructions.update(cx, |f, cx| {
            f.set_value(text(|i| &i.instructions), window, cx);
        });
        self.form
            .open(Form::Editing(info.map(|info| info.name.clone())));
        // The one being read to be edited no longer opens over it.
        self.unread.forget(cx);
        self.form_error = None;
        let focus = if info.is_some() { description } else { name }
            .read(cx)
            .focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Reads the command whole, then opens it for editing.
    /// One whose save is not answered yet is read once it is: read before, it would be what it was.
    pub fn edit(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.unread.waits(name, cx) {
            return;
        }
        self.unread.reads_first(name, cx);
        self.reading.open(name.to_owned());
        self.problem = None;
        let command = Command::CommandRead {
            project: self.project.clone(),
            name: name.to_owned(),
            asked: self.reading.ask(()),
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// The daemon's reading of the command to edit. Another form opened since it was asked
    /// stays, and one forgotten since (the user went to another page) does not open.
    pub fn read_whole(
        &mut self,
        asked: &For,
        name: &str,
        read: Result<CommandInfo, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.reading.answered(asked, true) || !self.unread.is_awaited(name, cx) {
            return;
        }
        match read {
            Ok(info) => self.fill(Some(&info), window, cx),
            Err(why) => {
                self.unread.forget(cx);
                toast(
                    Toast::failure(format!("The command {name} cannot be read")).detail(why),
                    cx,
                );
                cx.notify();
            }
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form.close();
        self.form_error = None;
        cx.notify();
    }

    fn write(&mut self, write: CommandWrite, asked: For<Writing>, cx: &mut Context<Self>) {
        self.form_error = None;
        self.problem = None;
        let command = Command::CommandWrite {
            project: self.project.clone(),
            write,
            asked,
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    fn template(&mut self, template: &str, cx: &mut Context<Self>) {
        let asked = self.form.ask(Writing::Added(template.to_owned()));
        self.write(
            CommandWrite::Template {
                template: template.to_owned(),
            },
            asked,
            cx,
        );
    }

    /// Saves the form: a new command, or the one being edited.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(Form::Editing(original)) = self.form.on().cloned() else {
            return;
        };
        let Some(fields) = &self.fields else {
            return;
        };
        let name = match &original {
            Some(name) => name.clone(),
            None => fields.name.read(cx).value().trim().to_owned(),
        };
        let (description, instructions) = (
            fields.description.read(cx).value().trim().to_owned(),
            fields.instructions.read(cx).value().trim().to_owned(),
        );
        let (write, writing) = match original {
            Some(_) => (
                CommandWrite::Edit {
                    name: name.clone(),
                    description,
                    instructions,
                },
                Writing::Saved(name),
            ),
            None => (
                CommandWrite::Add {
                    name: name.clone(),
                    description,
                    instructions,
                },
                Writing::Added(name),
            ),
        };
        let asked = self.form.ask(writing);
        if let Writing::Saved(name) = &asked.what {
            self.unread.saving(name, name, &asked, cx);
        }
        self.write(write, asked, cx);
    }

    /// Asks to remove, in a confirmation; called again from it, removes.
    pub fn remove(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.confirming.as_deref() != Some(name) {
            self.confirming = Some(name.to_owned());
            self.asked = name.to_owned();
            cx.notify();
            return;
        }
        self.confirming = None;
        self.write(
            CommandWrite::Remove {
                name: name.to_owned(),
            },
            For::no_form(Writing::Removed(name.to_owned())),
            cx,
        );
    }

    /// The daemon's answer to a write: the list, read again, shows it; a refusal of
    /// the dialog it was asked from stays in it, and another opened since is left as it is.
    pub fn written(
        &mut self,
        asked: For<Writing>,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let its = self.form.answered(&asked, refused.is_none());
        if let Writing::Saved(_) = &asked.what {
            // Read from here on, it is as saved.
            if let Some([name, _]) = self.unread.known(cx) {
                self.edit(&name, cx);
            }
        }
        match refused {
            None => {
                self.read(cx);
            }
            Some(why) if !its => toast(Toast::failure(asked.what.refused()).detail(why), cx),
            Some(why) => self.form_error = Some(why.into()),
        }
        cx.notify();
    }

    fn menu(&mut self, name: &str, cx: &mut Context<Self>) -> Entity<Menu> {
        let this = cx.entity().downgrade();
        menu_of(&mut self.menus, "command", name, cx, move |name, menu| {
            let (edit, remove) = (this.clone(), this.clone());
            let (to_edit, to_remove) = (name.to_owned(), name.to_owned());
            menu.entry(
                format!("edit-command-{name}"),
                "Edit",
                None,
                move |_, cx| {
                    edit.update(cx, |this, cx| this.edit(&to_edit, cx)).ok();
                },
            )
            .danger(
                format!("remove-command-{name}"),
                "Remove…",
                move |_, cx| {
                    remove
                        .update(cx, |this, cx| this.remove(&to_remove, cx))
                        .ok();
                },
            )
        })
    }

    fn row(&mut self, info: &CommandInfo, cx: &mut Context<Self>) -> ListRow {
        let name = info.name.clone();
        let menu = self.menu(&name, cx);
        let waits = self.unread.is_awaited(&name, cx);
        let row = ListRow::new(
            ElementId::Name(format!("command-{name}").into()),
            SharedString::from(format!("/{name}")),
        )
        .mono()
        .line(SharedString::from(info.description.clone()))
        .more(menu)
        .on_click(cx.listener(move |this, _, _, cx| {
            if !this.unread.is_awaited(&name, cx) {
                this.edit(&name, cx)
            }
        }));
        said_opening(row, waits)
    }

    /// The confirmation of a removal.
    fn confirm(&self, cx: &mut Context<Self>) -> Confirm {
        let name = self.asked.clone();
        let (this, again) = (cx.entity().downgrade(), cx.entity().downgrade());
        crate::dialogs::confirm(
            "command-removal",
            format!("Remove the command {name}?"),
            self.confirming.is_some(),
            cx,
        )
        .sentence(format!(
            "Typing /{name} in a composer sends it as text from now on."
        ))
        .action("Remove command")
        .on_confirm(move |_, cx| {
            let name = name.clone();
            this.update(cx, |this, cx| this.remove(&name, cx)).ok();
        })
        .on_cancel(move |_, cx| {
            again
                .update(cx, |this, cx| {
                    this.confirming = None;
                    cx.notify();
                })
                .ok();
        })
    }

    fn modal(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Modal {
        let p = palette(cx);
        let this = cx.entity().downgrade();
        let open = self.form.is_open();
        let title = match self.form.on() {
            Some(Form::Editing(Some(name))) => format!("Command /{name}"),
            _ => "New command".to_owned(),
        };
        let modal =
            crate::dialogs::modal("command-modal", title, open, cx).on_close(move |_, cx| {
                this.update(cx, |this, cx| this.close(cx)).ok();
            });
        let error = problem_line("command-error", self.form_error.clone(), space::LG, cx)
            .into_any_element();
        match self.form.on().cloned() {
            None => modal,
            Some(Form::Choosing) => {
                let templates = TEMPLATES.into_iter().map(|template| {
                    let shown = flottille_core::commands::template(template);
                    let description = shown
                        .as_ref()
                        .map(|t| t.description.clone())
                        .unwrap_or_default();
                    ListRow::new(
                        ElementId::Name(format!("template-{template}").into()),
                        format!("/{template}"),
                    )
                    .mono()
                    .leading(icon(Icon::Branch).size(px(14.)).text_color(p.faint))
                    .line(description)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.form.is_waiting() {
                            this.template(template, cx)
                        }
                    }))
                });
                let blank = ListRow::new("blank-command", "Blank command")
                    .leading(icon(Icon::Plus).size(px(14.)).text_color(p.faint))
                    .line(
                        "A name, one line on what it does, and the instructions the agent is sent.",
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.blank(window, cx)));
                modal.sentence(EXPLAINED).child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("command-templates")
                                .flex()
                                .flex_col()
                                .gap(space::XS)
                                .children(templates)
                                .child(blank)
                                .test_support(),
                        )
                        .child(error),
                )
            }
            Some(Form::Editing(original)) => {
                let fields = self.fields.as_ref().expect("made when the form opens");
                let name = match &original {
                    Some(name) => div()
                        .id("command-name")
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .mono_code()
                        .text_color(p.mute)
                        .child(SharedString::from(format!("/{name}")))
                        .test_support()
                        .into_any_element(),
                    None => {
                        boxed_short("command-name", Input::new(&fields.name), cx).into_any_element()
                    }
                };
                let body = div()
                    .id("command-form")
                    .max_h(window.viewport_size().height - px(240.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(space::LG)
                    .child(
                        Field::new("command-name-field", "Name", name)
                            .hint("Typed after / in a session's composer."),
                    )
                    .child(Field::new(
                        "command-description",
                        "What it does",
                        boxed(
                            "command-description-field",
                            Input::new(&fields.description),
                            cx,
                        ),
                    ))
                    .child(Field::new(
                        "command-instructions-field",
                        "Instructions",
                        div()
                            .id("command-instructions")
                            .min_h(px(96.))
                            .px(space::MD)
                            .py(space::SM)
                            .rounded(radius::CONTROL)
                            .bg(p.field)
                            .border_1()
                            .border_color(p.field_line)
                            .text_detail()
                            .child(fields.instructions.clone())
                            .test_support(),
                    ))
                    .test_support();
                modal
                    .sentence("Instructions you send to a session by typing /name in its composer.")
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(crate::dialogs::following("command-form", body, window, cx))
                            .child(error),
                    )
                    .action(
                        Button::primary(
                            "save-command",
                            if original.is_some() { "Save" } else { "Add" },
                        )
                        .disabled(self.form.is_waiting())
                        .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    )
            }
        }
    }
}

impl Render for CommandsSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        if let Some(listed) = self.listed.clone() {
            let now = cx.background_executor().now();
            let reduce = cx.reduce_motion();
            self.rows
                .sync(listed.into_iter().map(|c| (c.name.clone(), c)), now, reduce);
        }
        crate::claude::sync(&mut self.found_rows, self.found.as_deref(), cx);
        let drawn: Vec<_> = self
            .rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new("command-list");
        for (key, placement, info) in drawn {
            let row = self.row(&info, cx);
            list = list.item(
                ElementId::Name(format!("command-item-{key}").into()),
                placement,
                row,
            );
        }
        let count = self.rows.len();
        let empty = self.listed.as_ref().is_some_and(Vec::is_empty);
        let modal = self.modal(window, cx);
        let this = cx.entity().downgrade();
        let found = found_block(
            "command",
            "commands",
            &self.found_rows,
            self.importing,
            move |name, _, cx| {
                this.update(cx, |this, cx| this.import(name, cx)).ok();
            },
            cx,
        );
        let on_page = as_page(cx);
        let add = Button::secondary(
            "add-command",
            match on_page {
                true => say!("project_settings.add"),
                false => "New command",
            },
        )
        .leading(Icon::Plus)
        .on_click(cx.listener(|this, _, _, cx| this.add(cx)));
        let none = match on_page {
            true => say!("project_settings.told.commands_none"),
            false => {
                "No command yet. Start from a template (open the pull requests, merge a stack, \
                 close a workspace) or write your own."
            }
        };
        let blocks = section_blocks(
            "commands-blocks",
            count > 0 || empty || !self.found_rows.is_empty() || self.problem.is_some(),
            space::MD,
            stack(space::MD)
                .child(presence("command-list-block", count > 0, list).space(space::MD))
                .child(
                    presence(
                        "no-commands-block",
                        empty,
                        EmptyLine::new("no-commands", Icon::Terminal, none),
                    )
                    .space(space::MD),
                )
                .child(found)
                .child(problem_line(
                    "commands-problem",
                    self.problem.clone(),
                    space::MD,
                    cx,
                )),
        );
        let section = match on_page {
            true => headed(
                "commands",
                Some(say!("project_settings.told.commands")),
                Some(say!("project_settings.told.commands_line")),
                Some(add),
                blocks,
                cx,
            )
            .into_any_element(),
            false => Section::new("commands", "Commands")
                .count(count.to_string())
                .sentence(SENTENCE)
                .action(add)
                .child(blocks)
                .into_any_element(),
        };
        div()
            .text_color(p.text)
            .child(section)
            .child(modal)
            .child(self.confirm(cx))
    }
}
