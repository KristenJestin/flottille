//! Where this machine makes the projects that come with another machine's launches, chosen in
//! Settings, General (`docs/remote.md`, "Which project"): Flottille's data folder unless the user
//! types a folder of their own. The window writes nothing itself: a choice is the daemon's
//! (`travelled_folder.set`) of the machine shown, this one or another through "Settings of", and
//! the section shows what that daemon says next.
//!
//! Only the projects made after a change go there: the section says so.
//!
//! The page says the folder and holds Change and Use the data folder; the folder is typed in a
//! dialog of the window's host, never on the page (#1145).

use gpui_design_system::{
    Button, Field, Modal, Section, Skeleton, Toast, awaiting, changing, follow_theme, palette,
    presence, presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    TestSupportExt as _, Window, div, px,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::{boxed, perform_later};
use crate::design::{self, Scale as _, radius};
use crate::modals::Modals;
use crate::opening::{For, Opened};

/// The id of the dialog the folder is typed in.
pub const MODAL: &str = "travelled-folder-dialog";

/// What the section says of which projects a change reaches.
pub const REACH: &str = "A change applies to the projects made from now on. The ones that exist \
                         stay where they are: nothing is moved.";

/// What `travelled_folder.show` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// Where the next project is made.
    pub folder: String,
    /// The user's folder as written; `None` while the default is followed.
    pub own: Option<String>,
    /// Why the user's file cannot be followed.
    pub error: Option<String>,
}

impl Shown {
    pub fn of(value: &Value) -> Shown {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        Shown {
            folder: text("folder").unwrap_or_default(),
            own: text("own"),
            error: text("error"),
        }
    }
}

pub struct TravelledFolder {
    shell: crate::commands::ShellOf,
    /// The window's host, which draws the dialog.
    modals: Entity<Modals>,
    form: Opened,
    /// Made when first drawn, since a text field needs a window.
    field: Option<Entity<InputState>>,
    shown: Option<Shown>,
    /// The write that waits for the daemon.
    waiting: Option<For>,
    /// Why the last write was refused, under the field.
    problem: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
    /// What all machines have to do with its section, given by the Settings page that shows it.
    pub(crate) scope: crate::all_settings::ScopeSlot,
}

impl TravelledFolder {
    pub fn new(shell: crate::commands::ShellOf, modals: Entity<Modals>) -> Self {
        Self {
            scope: Default::default(),
            shell,
            modals,
            form: Opened::default(),
            field: None,
            shown: None,
            waiting: None,
            problem: None,
            _subscriptions: Vec::new(),
        }
    }

    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn field(&self) -> Option<&Entity<InputState>> {
        self.field.as_ref()
    }

    /// The text in the field.
    pub fn typed(&self, cx: &gpui_kit::App) -> Option<String> {
        self.field
            .as_ref()
            .map(|field| field.read(cx).value().to_string())
    }

    /// Opens the dialog, its field holding the folder kept.
    pub fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = match self.field.clone() {
            Some(field) => field,
            None => self.make_field(window, cx),
        };
        if let Some(shown) = &self.shown {
            field.update(cx, |field, cx| field.set_value(&shown.folder, window, cx));
        }
        self.problem = None;
        // Its field takes the focus, as every form's dialog gives it.
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.form.open(());
        self.modals.update(cx, |modals, cx| modals.open(MODAL, cx));
        cx.notify();
    }

    /// The dialog closed by Cancel, Escape or its scrim: what was typed is dropped.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.form.is_open() {
            self.form.close();
            self.problem = None;
            cx.notify();
        }
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    /// The field takes the focus when the dialog is on top.
    pub fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        self.field
            .as_ref()
            .map(|field| field.read(cx).focus_handle(cx))
    }

    /// Asks the daemon.
    pub fn read(&self, cx: &mut Context<Self>) {
        perform_later(&self.shell, Command::TravelledFolderRead, cx);
    }

    fn write(&mut self, folder: Option<String>, asked: For, cx: &mut Context<Self>) {
        if self.waiting.is_some() {
            return;
        }
        self.waiting = Some(asked.clone());
        self.problem = None;
        perform_later(
            &self.shell,
            Command::TravelledFolderSet { folder, asked },
            cx,
        );
        cx.notify();
    }

    /// Whether Save has something to write: a folder typed that is not the one kept.
    pub fn savable(&self, cx: &gpui_kit::App) -> bool {
        self.waiting.is_none() && self.is_edited(cx)
    }

    /// Whether the field holds a folder that is not the one kept.
    fn is_edited(&self, cx: &gpui_kit::App) -> bool {
        match (&self.shown, self.typed(cx)) {
            (Some(shown), Some(typed)) => !typed.trim().is_empty() && typed != shown.folder,
            _ => false,
        }
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        if !self.savable(cx) {
            return;
        }
        let folder = self.typed(cx);
        let asked = self.form.ask(());
        self.write(folder, asked, cx);
    }

    /// Back to Flottille's data folder.
    pub fn use_default(&mut self, cx: &mut Context<Self>) {
        if self.shown.as_ref().is_some_and(|shown| shown.own.is_some()) {
            self.write(None, For::no_form(()), cx);
        }
    }

    /// The daemon's answer to a read or a write: what it keeps now, or why not. A refusal is
    /// said under the field it was typed in, else in a toast, and what is typed stays.
    pub fn answered(
        &mut self,
        said: Result<Shown, String>,
        written: Option<For>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut its = false;
        if let Some(asked) = &written {
            self.waiting.take_if(|waiting| waiting == asked);
            its = self.form.answered(asked, said.is_ok());
        }
        let open = self.form.is_open();
        match said {
            Ok(shown) => {
                // What a dialog open says stays until its text changes.
                if !open {
                    self.problem = None;
                }
                if !(open && self.is_edited(cx))
                    && let Some(field) = self.field.clone()
                {
                    field.update(cx, |field, cx| field.set_value(&shown.folder, window, cx));
                }
                self.shown = Some(shown);
            }
            Err(why) if written.is_some() && !its => toast(
                Toast::failure("The folder of the projects from other machines was not kept")
                    .detail(why),
                cx,
            ),
            Err(why) if its || self.shown.is_none() => self.problem = Some(why.into()),
            Err(_) => {}
        }
        cx.notify();
    }

    fn make_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let field = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("~/Projects/from-others");
            follow_theme(&mut field, cx);
            field
        });
        self._subscriptions.push(cx.subscribe_in(
            &field,
            window,
            |this, _, event, _, cx| match event {
                // Save follows what is typed, and a refusal goes once it changes.
                InputEvent::Change => {
                    this.problem = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.save(cx),
                _ => {}
            },
        ));
        if let Some(shown) = &self.shown {
            field.update(cx, |field, cx| field.set_value(&shown.folder, window, cx));
        }
        self.field = Some(field.clone());
        field
    }
}

impl TravelledFolder {
    /// The dialog the folder is typed in, drawn by the window's host: open while editing. A
    /// refusal is said under its field, and the dialog stays.
    pub fn dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let open = this.read(cx).form.is_open();
        let closed = this.downgrade();
        let modal = crate::dialogs::modal_of(MODAL, "Projects from other machines", open, this, cx)
            .on_close(move |_, cx| {
                closed.update(cx, |this, cx| this.close(cx)).ok();
            })
            .sentence(
                "Where this machine makes a project that comes with another machine's launch.",
            );
        let s = this.read(cx);
        // Made as it opens (`edit`): a dialog never opened has nothing to show.
        let Some(field) = s.field.clone() else {
            return modal;
        };
        let p = palette(cx);
        let path = Field::new(
            "travelled-folder-field",
            "Folder",
            boxed("travelled-folder-path", Input::new(&field), cx),
        )
        .hint(REACH);
        let problem = presence_of(
            "travelled-folder-problem-block",
            s.problem.clone(),
            move |problem| {
                div()
                    .id("travelled-folder-problem")
                    .reads(problem.clone())
                    .text_detail()
                    .text_color(p.fail)
                    .child(problem)
                    .test_support()
                    .into_any_element()
            },
        )
        .space(space::MD);
        modal
            .child(div().flex().flex_col().child(path).child(problem))
            .action(
                Button::primary("travelled-folder-save", "Save")
                    .disabled(!s.savable(cx))
                    .on_click(window.listener_for(this, |this, _, _, cx| this.save(cx))),
            )
    }
}

impl Render for TravelledFolder {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let id = |part: &str| ElementId::Name(format!("travelled-folder-{part}").into());
        let known = self.shown.is_some();
        let own = self.shown.as_ref().is_some_and(|shown| shown.own.is_some());
        let folder = SharedString::from(
            self.shown
                .as_ref()
                .map(|shown| shown.folder.clone())
                .unwrap_or_default(),
        );
        // The folder kept, read only: its words fade back in when it changes.
        let value = changing(id("value-change"), folder, move |folder| {
            div()
                .id("travelled-folder-value")
                .reads(folder.clone())
                .mono_code()
                .text_color(p.text)
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(folder)
                .test_support()
                .into_any_element()
        });
        let frame = div()
            .id(id("box"))
            .h(design::FIELD)
            .px(space::MD)
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(p.line2)
            .flex()
            .items_center()
            .child(div().min_w_0().child(value))
            .test_support();
        let change = Button::secondary(id("change"), "Change")
            .disabled(!known || self.waiting.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx)));
        // "Use the data folder" shows while a folder of the user's is kept. A presence is as
        // wide as its parent: the button keeps its own width.
        let default = Button::quiet(id("default"), "Use the data folder")
            .disabled(self.waiting.is_some())
            .on_click(cx.listener(|this, _, _, cx| this.use_default(cx)));
        let default = div()
            .flex_none()
            .child(presence(id("default-block"), own, default));
        let path = Field::new(
            id("field"),
            "Folder",
            div()
                .flex()
                .items_center()
                .gap(space::SM)
                .child(div().flex_1().min_w_0().child(frame))
                .child(div().flex_none().child(change))
                .child(default),
        );

        let named = |part: &'static str| move || id(part);
        let (error_id, change_id, made_id) = (named("error"), named("made-change"), named("made"));
        let unread = presence_of(
            id("error-block"),
            self.shown
                .as_ref()
                .and_then(|shown| shown.error.clone())
                .map(|error| {
                    SharedString::from(format!(
                        "travelled.toml cannot be followed, so the data folder is used: {error}."
                    ))
                }),
            move |error| {
                div()
                    .id(error_id())
                    .reads(error.clone())
                    .text_detail()
                    .text_color(p.fail)
                    .child(error)
                    .test_support()
                    .into_any_element()
            },
        )
        .space(space::MD);
        // Where the next one is made, and that a change reaches only those: the line fades when
        // the folder changes.
        let made = self.shown.as_ref().map(|shown| {
            SharedString::from(format!(
                "The next one is made in {}/<project>. {REACH}",
                shown.folder
            ))
        });
        let made = presence_of(id("made-block"), made, move |line| {
            changing(change_id(), line, move |line| {
                div()
                    .id(made_id())
                    .reads(line.clone())
                    .text_detail()
                    .text_color(p.mute)
                    .child(line)
                    .test_support()
                    .into_any_element()
            })
            .into_any_element()
        })
        .space(space::MD);
        // A refusal of the first read has no dialog to be said in: it is said on the page.
        let unknown = presence_of(
            id("unknown-block"),
            self.problem.clone().filter(|_| !known),
            move |problem| {
                div()
                    .id("travelled-folder-unknown")
                    .reads(problem.clone())
                    .text_detail()
                    .text_color(p.fail)
                    .child(problem)
                    .test_support()
                    .into_any_element()
            },
        )
        .space(space::MD);

        crate::all_settings::scoped(
            Section::new("travelled-folder", "Projects from other machines"),
            self.scope.get(),
            cx,
        )
        .sentence("Where this machine makes a project that comes with another machine's launch.")
        .child(
            div()
                .flex()
                .flex_col()
                // A skeleton stands for the folder until the daemon says it.
                .child(awaiting(
                    id("waiting"),
                    !known && self.problem.is_none(),
                    Skeleton::new(id("skeleton")).h(px(56.)),
                    path,
                ))
                .child(unknown)
                .child(unread)
                .child(made),
        )
    }
}
