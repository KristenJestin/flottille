//! What the user says of themselves, edited in the window (`docs/design.md` §8): the "About you"
//! section of Settings, General. Three fields, each optional: what agents call the user, how to
//! refer to them, and anything every agent should know. The page says them and holds Edit and
//! Reset; they are typed in a dialog of the window's host, never on the page (#1145). The window
//! writes nothing itself: Save and Reset are the daemon's (`about.set`, `about.reset`), and the
//! editor shows what the daemon says next.
//!
//! The text is frozen in an agent when it is created, so a change reaches the agents created
//! after it only: the toast that follows a save says so.
//!
//! With a hub (`docs/remote.md`, "Settings for all machines"), the section is drawn on All machines
//! or on one machine. On All machines it edits the values every machine uses, a change signed with
//! the device key (`about.share`). On a machine each field says where its value comes from, on its
//! label line (`shared_mark`): All machines, or This machine once the machine changed it, its edge
//! then in the colour of what is set apart, with Use all machines' value beside the mark, which
//! drops it (`about.set` of the field empty).

use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, Field, Modal, Section, Toast, changing, follow_theme, palette, presence_of, space,
    tint, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    TestSupportExt as _, Window, div, px,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::{boxed_short, line_field, perform_later, spaced, stack};
use crate::design::{self, Scale as _, radius};
use crate::modals::Modals;
use crate::opening::{For, Opened};
use crate::sentences::say;
use crate::settings::card::{SettingsCard, line};
use crate::shared_mark::SharedMark;

/// The id of the dialog About you is typed in.
pub const MODAL: &str = "about-dialog";

/// What a field with no value says on the page.
pub const NOT_SET: &str = "Not set";

/// The way back of a field changed on a machine.
pub const USE_ALL: &str = "Use all machines' value";

/// What the section says under its title.
const SENTENCE: &str = "What every agent is told about you, before the rules, and what an agent \
                        writes for another one follows. Each field is optional.";

/// The notes' placeholder: invented examples, so a new user sees what fits.
const NOTES_EXAMPLE: &str = "who you are, what you do, the language and tone you want, how much \
                             detail, what to avoid. For example: I'm a backend developer, new to \
                             Rust. Answer in English, short and direct.";

/// What the daemon says of it (`about.show`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub name: String,
    pub pronouns: String,
    pub notes: String,
    /// The notes' limit, in characters.
    pub limit: usize,
    /// Why a text edited by hand past a limit is cut for the agents.
    pub cut: Option<String>,
    /// The fields the machine holds itself, by key (`name`, `pronouns`, `notes`).
    pub own: Vec<String>,
    /// The values of all machines (name, how to refer to the user, notes), with a hub.
    pub all: Option<(String, String, String)>,
    /// Where a change of all machines went (`about.share`): `sent` to the hub, `later` with the
    /// hub out of reach, `old-hub` to a hub that keeps none.
    pub hub: Option<String>,
}

impl Shown {
    pub fn of(value: &Value) -> Shown {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        let all = value["all"].as_object().map(|all| {
            let text = |key: &str| {
                all.get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            (text("name"), text("pronouns"), text("notes"))
        });
        Shown {
            name: text("name"),
            pronouns: text("pronouns"),
            notes: text("notes"),
            own: value["own"]
                .as_array()
                .map(|own| {
                    own.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            all,
            limit: value["limit"]
                .as_u64()
                .map_or(8_000, |limit| limit as usize),
            cut: value["cut"].as_str().map(str::to_owned),
            hub: value["hub"].as_str().map(str::to_owned),
        }
    }

    /// Nothing is said: there is nothing to reset.
    pub fn is_empty(&self) -> bool {
        [&self.name, &self.pronouns, &self.notes]
            .iter()
            .all(|text| text.trim().is_empty())
    }
}

/// What a save or a reset is of, as it is asked: the page may show another place by its answer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Writing {
    /// Of the values of all machines.
    all: bool,
    reset: bool,
}

pub struct AboutEditor {
    shell: crate::commands::ShellOf,
    /// The window's host, which draws the dialog.
    modals: Entity<Modals>,
    form: Opened,
    /// Made when first drawn, since a text field needs a window.
    fields: Option<Fields>,
    shown: Option<Shown>,
    /// The save or the reset that waits for the daemon.
    waiting: Option<For<Writing>>,
    /// The section is drawn on All machines: it edits the values every machine uses.
    on_all: bool,
    /// The machine has a hub and another machine to share with: Settings offers All machines.
    hub: bool,
    /// The other machine whose page this is, by name: its mark names it, since "This machine"
    /// would read as the window's own.
    of: Option<String>,
    _subscriptions: Vec<Subscription>,
}

/// The keys of the fields, in their order.
const KEYS: [&str; 3] = ["name", "pronouns", "notes"];

#[derive(Clone)]
struct Fields {
    name: Entity<InputState>,
    pronouns: Entity<InputState>,
    notes: Entity<TextareaState>,
}

impl AboutEditor {
    pub fn new(shell: crate::commands::ShellOf, modals: Entity<Modals>) -> Self {
        Self {
            shell,
            modals,
            form: Opened::default(),
            fields: None,
            shown: None,
            waiting: None,
            on_all: false,
            hub: false,
            of: None,
            _subscriptions: Vec::new(),
        }
    }

    /// Where the section is drawn: on All machines, or on a machine, which has a hub and another
    /// machine to share with or not. Coming to All machines or leaving it puts in the fields what
    /// that place holds.
    pub fn place(
        &mut self,
        on_all: bool,
        hub: bool,
        of: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hub = hub;
        self.of = of;
        if self.on_all == on_all {
            return;
        }
        self.on_all = on_all;
        if let (Some(fields), Some(shown)) = (self.fields.clone(), self.shown.clone()) {
            let (name, pronouns, notes) = self.values_of(&shown);
            Self::put(&fields, [&name, &pronouns, &notes], window, cx);
        }
    }

    /// Whether it is placed as [`AboutEditor::place`] would place it: nothing to change.
    pub fn is_placed(&self, on_all: bool, hub: bool, of: &Option<String>) -> bool {
        self.on_all == on_all && self.hub == hub && self.of == *of
    }

    /// Whether the section is drawn on All machines.
    pub fn on_all(&self) -> bool {
        self.on_all
    }

    /// What the fields show of `shown` where the section is drawn: all machines' values on All
    /// machines, what the machine's agents read on a machine.
    fn values_of(&self, shown: &Shown) -> (String, String, String) {
        match (self.on_all, &shown.all) {
            (true, Some(all)) => all.clone(),
            (true, None) => Default::default(),
            (false, _) => (
                shown.name.clone(),
                shown.pronouns.clone(),
                shown.notes.clone(),
            ),
        }
    }

    /// The fields that differ from what the daemon last said, with what they hold.
    fn changed(&self, cx: &gpui_kit::App) -> Vec<(String, String)> {
        let (Some(shown), Some((name, pronouns, notes))) = (&self.shown, self.typed(cx)) else {
            return Vec::new();
        };
        let (was_name, was_pronouns, was_notes) = self.values_of(shown);
        KEYS.iter()
            .zip([
                (name, was_name),
                (pronouns, was_pronouns),
                (notes, was_notes),
            ])
            .filter(|(_, (now, was))| now != was)
            .map(|(key, (now, _))| (key.to_string(), now))
            .collect()
    }

    /// Whether the machine holds the field `key` itself, while it has a hub.
    pub fn is_own(&self, key: &str) -> bool {
        !self.on_all
            && self.hub
            && self
                .shown
                .as_ref()
                .is_some_and(|shown| shown.all.is_some() && shown.own.iter().any(|own| own == key))
    }

    /// Drops the machine's own `key`: the field follows all machines again.
    pub fn use_all(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.waiting.is_some() || !self.is_own(key) {
            return;
        }
        let asked = For::no_form(Writing {
            all: false,
            reset: false,
        });
        self.waiting = Some(asked.clone());
        perform_later(
            &self.shell,
            Command::AboutWrite {
                fields: Some(vec![(key.to_owned(), String::new())]),
                asked,
            },
            cx,
        );
        cx.notify();
    }

    /// Opens the dialog, its fields holding what the page says.
    pub fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fields = match self.fields.clone() {
            Some(fields) => fields,
            None => self.make_fields(window, cx),
        };
        if let Some(shown) = self.shown.clone() {
            let (name, pronouns, notes) = self.values_of(&shown);
            Self::put(&fields, [&name, &pronouns, &notes], window, cx);
        }
        // The first field takes the focus, as every form's dialog gives it.
        let focus = fields.name.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.form.open(());
        self.modals.update(cx, |modals, cx| modals.open(MODAL, cx));
        cx.notify();
    }

    /// The dialog closed by Cancel, Escape or its scrim: what was typed is dropped.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.form.is_open() {
            self.form.close();
            cx.notify();
        }
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    /// The name's field takes the focus when the dialog is on top.
    pub fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        self.fields
            .as_ref()
            .map(|fields| fields.name.read(cx).focus_handle(cx))
    }

    /// Asks the daemon for what the user said.
    pub fn read(&self, cx: &mut Context<Self>) {
        perform_later(&self.shell, Command::AboutRead, cx);
    }

    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    pub fn name_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|fields| &fields.name)
    }

    pub fn pronouns_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|fields| &fields.pronouns)
    }

    pub fn notes_field(&self) -> Option<&Entity<TextareaState>> {
        self.fields.as_ref().map(|fields| &fields.notes)
    }

    /// What the fields hold: name, how to refer to the user, notes.
    pub fn typed(&self, cx: &gpui_kit::App) -> Option<(String, String, String)> {
        self.fields.as_ref().map(|fields| {
            (
                fields.name.read(cx).value().to_string(),
                fields.pronouns.read(cx).value().to_string(),
                fields.notes.read(cx).value().to_string(),
            )
        })
    }

    /// A field differs from what the daemon last said.
    pub fn is_edited(&self, cx: &gpui_kit::App) -> bool {
        !self.changed(cx).is_empty()
    }

    /// Whether Reset has something to forget: on All machines a value, on a machine with a hub
    /// a field of its own, else a field.
    pub fn is_set(&self) -> bool {
        let Some(shown) = &self.shown else {
            return false;
        };
        match (self.on_all, &shown.all) {
            (true, _) => {
                let (name, pronouns, notes) = self.values_of(shown);
                [name, pronouns, notes]
                    .iter()
                    .any(|text| !text.trim().is_empty())
            }
            (false, Some(_)) if self.hub => !shown.own.is_empty(),
            (false, _) => !shown.is_empty(),
        }
    }

    fn make_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Fields {
        let name = line_field("Sam", window, cx);
        let pronouns = line_field("he/him, she/her, they", window, cx);
        let notes = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .auto_grow(6, 18)
                .placeholder(NOTES_EXAMPLE);
            follow_theme(&mut field, cx);
            field
        });
        for input in [&name, &pronouns] {
            self._subscriptions
                .push(cx.subscribe(input, |_, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }));
        }
        self._subscriptions
            .push(cx.subscribe(&notes, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        let fields = Fields {
            name,
            pronouns,
            notes,
        };
        if let Some(shown) = self.shown.clone() {
            let (name, pronouns, notes) = self.values_of(&shown);
            Self::put(&fields, [&name, &pronouns, &notes], window, cx);
        }
        self.fields = Some(fields.clone());
        fields
    }

    fn put(
        fields: &Fields,
        [name, pronouns, notes]: [&String; 3],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        fields
            .name
            .update(cx, |field, cx| field.set_value(name, window, cx));
        fields
            .pronouns
            .update(cx, |field, cx| field.set_value(pronouns, window, cx));
        fields
            .notes
            .update(cx, |field, cx| field.set_value(notes, window, cx));
    }

    /// The daemon's answer to a read, a save or a reset. Typing in progress is kept when a read
    /// comes back, or the answer of a save asked from a dialog closed since.
    pub fn answered(
        &mut self,
        said: Result<Shown, String>,
        written: Option<For<Writing>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(asked) = written {
            self.waiting.take_if(|waiting| *waiting == asked);
            // A save that went through closes the dialog; a refusal keeps it, and what is typed.
            self.form.answered(&asked, said.is_ok());
            let Writing { all, reset } = asked.what;
            // What was saved or reset is in the section: only what it does not show is said.
            let said = match &said {
                Ok(shown) if all && !reset => match shown.hub.as_deref() {
                    Some("later") => {
                        Some(Toast::success("About you saved on this machine").detail(
                            "The hub is out of reach: the other machines get it once it answers.",
                        ))
                    }
                    Some("old-hub") => Some(
                        Toast::failure("About you saved on this machine only").detail(
                            "The hub is of a version that keeps no settings for all machines: \
                             update it.",
                        ),
                    ),
                    _ => None,
                },
                Ok(_) => None,
                Err(why) if reset => {
                    Some(Toast::failure("About you not reset").detail(why.clone()))
                }
                Err(why) => Some(Toast::failure("About you not saved").detail(why.clone())),
            };
            if let Some(said) = said {
                toast(said, cx);
            }
        }
        if let Ok(shown) = said {
            let keep = self.form.is_open() && self.is_edited(cx);
            if !keep && let Some(fields) = self.fields.clone() {
                let (name, pronouns, notes) = self.values_of(&shown);
                Self::put(&fields, [&name, &pronouns, &notes], window, cx);
            }
            self.shown = Some(shown);
        }
        cx.notify();
    }

    /// Saves the fields changed: for all machines on All machines, else as the machine's own.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let fields = self.changed(cx);
        if self.waiting.is_some() || fields.is_empty() {
            return;
        }
        let asked = self.form.ask(Writing {
            all: self.on_all,
            reset: false,
        });
        self.waiting = Some(asked.clone());
        let command = match self.on_all {
            true => Command::AboutShare { fields, asked },
            false => Command::AboutWrite {
                fields: Some(fields),
                asked,
            },
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        if self.waiting.is_some() || !self.is_set() {
            return;
        }
        let asked = For::no_form(Writing {
            all: self.on_all,
            reset: true,
        });
        self.waiting = Some(asked.clone());
        let command = match self.on_all {
            true => Command::AboutShare {
                fields: KEYS
                    .iter()
                    .map(|key| (key.to_string(), String::new()))
                    .collect(),
                asked,
            },
            false => Command::AboutWrite {
                fields: None,
                asked,
            },
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// The mark of where the value of `key` comes from, for its field's label line while the
    /// machine has a hub: All machines, or the machine with the way back.
    fn mark_of(&self, key: &'static str, shown: bool, cx: &mut Context<Self>) -> SharedMark {
        let editor = cx.entity().downgrade();
        SharedMark::new(format!("about-{key}"))
            .shown(shown)
            .own(self.is_own(key))
            .machine(self.of.clone())
            .on_reset(move |_, cx| {
                editor.update(cx, |editor, cx| editor.use_all(key, cx)).ok();
            })
    }

    /// The edge of the field `key`'s box: the colour of what is set apart while the machine holds
    /// it itself, the line's otherwise, fading over `PANEL`.
    fn edge(&self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::Hsla {
        let p = palette(cx);
        let target = if self.is_own(key) { p.wait } else { p.line2 };
        tint(
            gpui_kit::ElementId::Name(format!("about-{key}-edge").into()),
            target,
            PANEL,
            window,
            cx,
        )
    }
}

impl AboutEditor {
    /// The dialog About you is typed in, drawn by the window's host: open while editing.
    pub fn dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let s = this.read(cx);
        let title = match s.on_all {
            true => "About you, for all machines",
            false => "About you",
        };
        let open = s.form.is_open();
        let closed = this.downgrade();
        let modal = crate::dialogs::modal_of(MODAL, title, open, this, cx)
            .on_close(move |_, cx| {
                closed.update(cx, |this, cx| this.close(cx)).ok();
            })
            .sentence(SENTENCE);
        let s = this.read(cx);
        // Made as it opens (`edit`): a dialog never opened has nothing to show.
        let Some(fields) = s.fields.clone() else {
            return modal;
        };
        let p = palette(cx);
        let limit = s.shown.as_ref().map_or(8_000, |shown| shown.limit);
        let name = Field::new(
            "about-name-field",
            "Name",
            boxed_short("about-name-field-box", Input::new(&fields.name), cx),
        )
        .optional()
        .hint("What agents call you.");
        let pronouns = Field::new(
            "about-pronouns-field",
            "How to refer to you",
            boxed_short("about-pronouns-field-box", Input::new(&fields.pronouns), cx),
        )
        .optional()
        .hint("One line: he/him, she/her, they.");
        let notes = Field::new(
            "about-notes-field",
            "Anything every agent should know",
            div()
                .id("about-notes-field-box")
                .min_h(px(120.))
                .px(space::MD)
                .py(space::MD)
                .rounded(radius::CARD)
                .bg(p.field)
                .border_1()
                .border_color(p.field_line)
                .text_interface()
                .child(fields.notes.clone())
                .test_support(),
        )
        .optional()
        .hint(format!("At most {limit} characters."));
        modal
            .child(
                stack(space::MD)
                    .child(spaced(space::MD, name))
                    .child(spaced(space::MD, pronouns))
                    .child(spaced(space::MD, notes)),
            )
            .action(
                Button::primary("about-save", "Save")
                    .disabled(s.waiting.is_some() || !s.is_edited(cx))
                    .on_click(window.listener_for(this, |this, _, _, cx| this.save(cx))),
            )
    }

    /// The value of `key` as the page says it: its box, whose edge says whether the machine holds
    /// it itself, and its words, which fade back in when they change.
    fn value(
        &self,
        key: &'static str,
        text: String,
        edge: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = palette(cx);
        let set = !text.trim().is_empty();
        let said = SharedString::from(if set { text } else { NOT_SET.to_owned() });
        let ink = if set { p.text } else { p.faint };
        let value = changing(
            ElementId::Name(format!("about-{key}-value-change").into()),
            said,
            move |said| {
                div()
                    .id(ElementId::Name(format!("about-{key}-value").into()))
                    .reads(said.clone())
                    .text_interface()
                    .text_color(ink)
                    .line_clamp(4)
                    .text_ellipsis()
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        );
        div()
            .id(ElementId::Name(format!("about-{key}-box").into()))
            .min_h(design::FIELD)
            .px(space::MD)
            .py(space::XS)
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(edge)
            .flex()
            .items_center()
            .child(value)
            .test_support()
    }
}

impl AboutEditor {
    /// What the page of the settings draws: a card, a line for each thing said of oneself, and the
    /// dialog behind "Edit".
    fn card<M: IntoElement>(&mut self, marks: [M; 3], cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let values = (self.shown.as_ref()).map(|shown| self.values_of(shown));
        let (name, pronouns, notes) = values.unwrap_or_default();
        let names = [
            say!("settings.subjects.general.name"),
            say!("settings.subjects.general.pronouns"),
            say!("settings.subjects.general.notes"),
        ];
        let waiting = self.waiting.is_some();
        let buttons = div()
            .flex()
            .gap(space::SM)
            .child(
                Button::quiet("about-reset", say!("settings.subjects.general.forget"))
                    .disabled(!self.is_set() || waiting)
                    .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
            )
            .child(
                Button::secondary("about-edit", say!("common.edit"))
                    .disabled(self.shown.is_none() || waiting)
                    .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx))),
            );
        let cut = (self.shown.as_ref()).and_then(|shown| shown.cut.clone());
        let card = SettingsCard::new("about")
            .title(say!("settings.subjects.general.about"))
            .sentence(say!("settings.subjects.general.about_line"))
            .trailing(buttons);
        let rows = (KEYS.iter().zip(names))
            .zip([name, pronouns, notes])
            .zip(marks);
        let card = rows.fold(card, |card, (((key, name), value), mark)| {
            let value = match value.trim() {
                "" => SharedString::from(say!("settings.subjects.general.not_set")),
                _ => SharedString::from(value),
            };
            let id = ElementId::Name(format!("about-{key}-value").into());
            let change = ElementId::Name(format!("about-{key}-change").into());
            let said = changing(change, value, move |said| {
                div()
                    .id(id.clone())
                    .reads(said.clone())
                    .text_interface()
                    .text_color(p.mute)
                    .child(said)
                    .test_support()
                    .into_any_element()
            });
            card.line(
                line()
                    .child(div().flex_none().text_interface().child(name))
                    .child(mark)
                    .child(div().flex_1().min_w_0().flex().justify_end().child(said)),
            )
        });
        let why = presence_of("about-cut-block", cut.map(SharedString::from), move |cut| {
            div()
                .id("about-cut")
                .reads(cut.clone())
                .pt(space::SM)
                .text_detail()
                .text_color(p.fail)
                .child(cut)
                .test_support()
                .into_any_element()
        });
        div().child(card).child(why).into_any_element()
    }
}

impl Render for AboutEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        if self.fields.is_none() {
            self.make_fields(window, cx);
        }
        let edges = KEYS.map(|key| self.edge(key, window, cx));
        // On a machine that has a hub, each field says where its value comes from.
        let follows = !self.on_all
            && self.hub
            && self.shown.as_ref().is_some_and(|shown| shown.all.is_some());
        let marks = KEYS.map(|key| self.mark_of(key, follows, cx));
        if !self.on_all && crate::settings::frame::as_page(cx) {
            return self.card(marks, cx);
        }
        let [name_mark, pronouns_mark, notes_mark] = marks;
        let (name, pronouns, notes) = self
            .shown
            .clone()
            .map(|shown| self.values_of(&shown))
            .unwrap_or_default();
        let name = Field::new("about-name", "Name", self.value("name", name, edges[0], cx))
            .trailing(name_mark);
        let pronouns = Field::new(
            "about-pronouns",
            "How to refer to you",
            self.value("pronouns", pronouns, edges[1], cx),
        )
        .trailing(pronouns_mark);
        let notes = Field::new(
            "about-notes",
            "Anything every agent should know",
            self.value("notes", notes, edges[2], cx),
        )
        .trailing(notes_mark);
        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(space::SM)
            .child(
                Button::quiet("about-reset", "Reset")
                    .disabled(!self.is_set() || self.waiting.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
            )
            .child(
                Button::secondary("about-edit", "Edit")
                    .disabled(self.shown.is_none() || self.waiting.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx))),
            );
        Section::new("about", "About you")
            .sentence(SENTENCE)
            .child(
                stack(space::MD)
                    // A name and a pronoun are a few words: their fields as wide as what they hold.
                    .child(spaced(
                        space::MD,
                        div().max_w(space::SHORT_FIELD).child(name),
                    ))
                    .child(spaced(
                        space::MD,
                        div().max_w(space::SHORT_FIELD).child(pronouns),
                    ))
                    .child(spaced(space::MD, notes))
                    .child(
                        presence_of(
                            "about-cut-block",
                            self.shown
                                .as_ref()
                                .and_then(|shown| shown.cut.clone())
                                .map(|cut| SharedString::from(format!("Cut: {cut}."))),
                            move |cut| {
                                div()
                                    .id("about-cut")
                                    .text_detail()
                                    .text_color(p.fail)
                                    .child(cut)
                                    .test_support()
                                    .into_any_element()
                            },
                        )
                        .space(space::MD),
                    )
                    .child(spaced(space::MD + space::XS, footer)),
            )
            .into_any_element()
    }
}
