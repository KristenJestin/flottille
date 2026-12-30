//! Where workspaces go, chosen in the window (`docs/projects.md`, "Where the workspaces go"): the
//! "Workspaces" page of Settings for every project, and the "Workspaces folder" section of a
//! project's own Settings. The window writes nothing itself: a choice is the daemon's
//! (`workspaces_folder.set`), and the section shows what the daemon says next.
//!
//! Only the workspaces made after a change follow it: the section says so.
//!
//! A folder of one's own is typed in a dialog, never on the page (#1145, #1650): choosing "A
//! folder you choose" (in a project's settings, "A folder for this project") opens it, and the
//! page then says the folder and holds Change. Settings' dialog is drawn by the window's host, a
//! project's beside its settings' modal, as its other dialogs are.

use gpui_design_system::{
    Button, Field, Modal, RadioChoices, Section, Skeleton, Toast, awaiting, changing, follow_theme,
    palette, presence_of, space, toast,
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
use crate::opening::{For, Opened, Unread, VALUE};

/// The id of the dialog Settings' folder of one's own is typed in; a project's is
/// `workspaces-dialog-<project>`.
pub const MODAL: &str = "workspaces-dialog";

/// What the section says of which workspaces a change reaches.
pub const REACH: &str = "A change applies to the workspaces made from now on. The ones that exist \
                         stay where they are: nothing is moved.";

/// The three kinds of default, and for a project the two kinds of choice (`Data` and `Beside`
/// are not offered to it: it follows the default, or has a folder of its own).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Data,
    Beside,
    Own,
}

impl Place {
    fn word(self) -> &'static str {
        match self {
            Place::Data => "data",
            Place::Beside => "beside",
            Place::Own => "own",
        }
    }
}

/// What `workspaces_folder.show` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The default's place; for a project, `Own` when its file has a folder, else `Data`.
    pub place: Place,
    /// The folder as typed: the default's, or the project's own.
    pub path: Option<String>,
    /// Why the default's file cannot be followed.
    pub error: Option<String>,
    /// A project's: the folder its workspaces are made in now.
    pub folder: Option<String>,
    /// A project's: the folder the default gives it.
    pub default_folder: Option<String>,
    /// A project's: why the default is not followed (the data folder is), when it is the default
    /// the project follows.
    pub fallback: Option<String>,
    /// The default's: Flottille's data folder, where "data" puts workspaces.
    pub data: Option<String>,
}

impl Shown {
    pub fn of(value: &Value, project: bool) -> Shown {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        let place = if project {
            if value["own"].is_string() {
                Place::Own
            } else {
                Place::Data
            }
        } else {
            match value["place"].as_str() {
                Some("beside") => Place::Beside,
                Some("own") => Place::Own,
                _ => Place::Data,
            }
        };
        Shown {
            place,
            path: if project { text("own") } else { text("path") },
            error: text("error"),
            folder: text("folder"),
            default_folder: text("default_folder"),
            fallback: text("fallback"),
            data: text("data"),
        }
    }
}

/// What says that a choice was refused, in a toast: no form is there to say it. `project` is the
/// one it is of, none for the default.
pub fn refused(project: Option<&str>) -> String {
    match project {
        Some(project) => format!("The workspaces folder of {project} was not kept"),
        None => "The workspaces folder was not kept".to_owned(),
    }
}

pub struct WorkspacesFolder {
    shell: crate::commands::ShellOf,
    /// The project it sets the folder of; the default for every project when none.
    project: Option<String>,
    /// Made when first drawn, since a text field needs a window.
    field: Option<Entity<InputState>>,
    shown: Option<Shown>,
    /// The kind chosen, until the daemon answers: "a folder of my own" is chosen before its path
    /// is typed.
    chosen: Option<Place>,
    /// The writes not read again, on which Edit waits.
    unread: Unread,
    /// Why the last write was refused, under the field.
    problem: Option<SharedString>,
    /// The window's host, when it draws the dialog (Settings); a project's settings draw their
    /// own.
    modals: Option<Entity<Modals>>,
    form: Opened,
    /// What all machines have to do with its section, given by the Settings page that shows it.
    pub(crate) scope: crate::all_settings::ScopeSlot,
    _subscriptions: Vec<Subscription>,
}

impl WorkspacesFolder {
    pub fn new(shell: crate::commands::ShellOf, project: Option<String>) -> Self {
        let of = project.as_deref().unwrap_or_default();
        let unread = Unread::of(&shell, format!("{of}/workspaces_folder"));
        Self {
            shell,
            project,
            field: None,
            shown: None,
            chosen: None,
            unread,
            problem: None,
            modals: None,
            form: Opened::default(),
            scope: Default::default(),
            _subscriptions: Vec::new(),
        }
    }

    /// Its dialog is drawn by the window's host, `modals`.
    pub fn with_dialog(mut self, modals: Entity<Modals>) -> Self {
        self.modals = Some(modals);
        self
    }

    /// Opens the dialog, its field holding the folder kept.
    pub fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = match self.field.clone() {
            Some(field) => field,
            None => self.make_field(window, cx),
        };
        let kept = self
            .shown
            .as_ref()
            .and_then(|shown| shown.path.clone())
            .unwrap_or_default();
        field.update(cx, |field, cx| field.set_value(&kept, window, cx));
        self.problem = None;
        // Its field takes the focus, as every form's dialog gives it.
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.form.open(());
        if let Some(modals) = self.modals.clone() {
            modals.update(cx, |modals, cx| modals.open(MODAL, cx));
        }
        cx.notify();
    }

    /// The dialog closed by Cancel, Escape or its scrim: what was typed is dropped, and the
    /// choice goes back to what is kept.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.form.is_open() {
            return;
        }
        self.form.close();
        self.problem = None;
        if !self.unread.is_saving(cx) {
            self.chosen = None;
        }
        cx.notify();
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

    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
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

    /// The kind the radio shows: the one chosen, else the daemon's.
    pub fn place(&self) -> Place {
        self.chosen
            .or(self.shown.as_ref().map(|shown| shown.place))
            .unwrap_or(Place::Data)
    }

    /// The folder this section results in for a project, as the daemon last said it.
    pub fn folder(&self) -> Option<&str> {
        self.shown
            .as_ref()
            .and_then(|shown| shown.folder.as_deref())
    }

    /// The text in the field.
    pub fn typed(&self, cx: &gpui_kit::App) -> Option<String> {
        self.field
            .as_ref()
            .map(|field| field.read(cx).value().to_string())
    }

    /// Asks the daemon.
    pub fn read(&self, cx: &mut Context<Self>) {
        let project = self.project.clone();
        perform_later(&self.shell, Command::WorkspacesFolderRead { project }, cx);
    }

    fn write(&mut self, asked: For<Place>, path: Option<String>, cx: &mut Context<Self>) {
        if self.unread.is_saving(cx) {
            return;
        }
        let place = asked.what;
        self.unread.saving(VALUE, VALUE, &asked, cx);
        self.problem = None;
        let command = match &self.project {
            // A project follows the default, or has its own folder.
            Some(project) => Command::WorkspacesFolderSet {
                project: Some(project.clone()),
                place: None,
                path: (place == Place::Own).then_some(path).flatten(),
                asked,
            },
            None => Command::WorkspacesFolderSet {
                project: None,
                place: Some(place.word().to_owned()),
                path,
                asked,
            },
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// A click on a kind: "a folder of my own" shows its field first (its dialog, in Settings);
    /// the others are kept at once.
    pub fn choose(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if self.unread.is_saving(cx) || self.shown.is_none() || self.place() == place {
            return;
        }
        self.problem = None;
        if place == Place::Own {
            self.chosen = Some(Place::Own);
            self.edit(window, cx);
            cx.notify();
        } else {
            self.chosen = Some(place);
            self.write(For::no_form(place), None, cx);
        }
    }

    /// Whether Save has something to write: a path typed that is not the one kept.
    pub fn savable(&self, cx: &gpui_kit::App) -> bool {
        self.place() == Place::Own && !self.unread.is_saving(cx) && self.is_edited(cx)
    }

    /// Whether the field holds a path that is not the one kept.
    fn is_edited(&self, cx: &gpui_kit::App) -> bool {
        let kept = self.shown.as_ref().and_then(|shown| shown.path.as_ref());
        self.typed(cx)
            .is_some_and(|typed| !typed.trim().is_empty() && Some(&typed) != kept)
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        if !self.savable(cx) {
            return;
        }
        let path = self.typed(cx);
        let asked = self.form.ask(Place::Own);
        self.write(asked, path, cx);
    }

    /// The daemon's answer to the read `asked_at` or to a write: what it keeps now, or why not. A
    /// path refused is said under the field it was typed in, any other refusal and a save are
    /// toasts; the choice goes back to what is kept. What is typed in a dialog opened since stays.
    pub fn answered(
        &mut self,
        asked_at: u64,
        said: Result<Shown, String>,
        written: Option<For<Place>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if written.is_none() && self.unread.is_old(asked_at) {
            return;
        }
        let mut its = false;
        if let Some(asked) = &written {
            its = self.form.answered(asked, said.is_ok());
        }
        let open = self.form.is_open();
        match said {
            Ok(shown) => {
                if written.is_some() {
                    toast(
                        Toast::success("Workspaces folder saved")
                            .detail("It applies to the workspaces made from now on."),
                        cx,
                    );
                }
                // What a dialog open says stays until its text changes.
                if !open {
                    self.problem = None;
                }
                // A kind chosen but not yet saved ("my own", its path to type) is kept.
                if (written.is_some() && !open)
                    || self.chosen != Some(Place::Own)
                    || shown.place == Place::Own
                {
                    self.chosen = None;
                }
                if !(open && self.is_edited(cx))
                    && let Some(field) = self.field.clone()
                    && let Some(path) = shown.path.clone()
                {
                    field.update(cx, |field, cx| field.set_value(&path, window, cx));
                }
                self.shown = Some(shown);
                match written {
                    Some(_) => self.unread.known(cx),
                    None => self.unread.read(asked_at, cx),
                };
            }
            Err(why) if written.is_some() => {
                // Read again: a machine that stopped answering may have kept it.
                self.read(cx);
                if its {
                    self.problem = Some(why.into());
                } else {
                    let said = refused(self.project.as_deref());
                    toast(Toast::failure(said).detail(why), cx);
                }
                // The kind goes back, unless a folder of one's own is being typed.
                if !open {
                    self.chosen = None;
                }
            }
            Err(why) if self.shown.is_none() => self.problem = Some(why.into()),
            Err(_) => {}
        }
        cx.notify();
    }

    fn make_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let field = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("~/Worktrees/<project>");
            follow_theme(&mut field, cx);
            field
        });
        self._subscriptions.push(cx.subscribe_in(
            &field,
            window,
            |this, _, event, _, cx| match event {
                // Save follows what is typed.
                InputEvent::Change => {
                    this.problem = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.save(cx),
                _ => {}
            },
        ));
        if let Some(path) = self.shown.as_ref().and_then(|shown| shown.path.clone()) {
            field.update(cx, |field, cx| field.set_value(&path, window, cx));
        }
        self.field = Some(field.clone());
        field
    }
}

impl WorkspacesFolder {
    /// The dialog a folder of one's own is typed in: open while editing. A refusal is said
    /// under its field, and the dialog stays.
    pub fn dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let s = this.read(cx);
        let open = s.form.is_open();
        let modal: SharedString = match &s.project {
            Some(project) => format!("{MODAL}-{project}").into(),
            None => MODAL.into(),
        };
        let closed = this.downgrade();
        let modal = crate::dialogs::modal_of(modal, "Workspaces folder", open, this, cx)
            .on_close(move |_, cx| {
                closed.update(cx, |this, cx| this.close(cx)).ok();
            })
            .sentence(REACH);
        let s = this.read(cx);
        // Made with the section's page, or as it opens (`edit`).
        let Some(field) = s.field.clone() else {
            return modal;
        };
        let p = palette(cx);
        let scope = s.project.clone().unwrap_or_else(|| "default".to_owned());
        let id = |part: &str| ElementId::Name(format!("workspaces-{part}-{scope}").into());
        let path = Field::new(
            id("path-field"),
            "Folder",
            boxed(id("path"), Input::new(&field), cx),
        )
        .hint("A path where <project> is replaced by the project's name and ~ is your home.");
        let problem_id = id("problem");
        let problem = presence_of(id("problem-block"), s.problem.clone(), move |problem| {
            div()
                .id(problem_id.clone())
                .reads(problem.clone())
                .text_detail()
                .text_color(p.fail)
                .child(problem)
                .test_support()
                .into_any_element()
        })
        .space(space::MD);
        modal
            .child(div().flex().flex_col().child(path).child(problem))
            .action(
                Button::primary(id("save"), "Save")
                    .disabled(!s.savable(cx))
                    .on_click(window.listener_for(this, |this, _, _, cx| this.save(cx))),
            )
    }
}

impl Render for WorkspacesFolder {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        // Made with the page: the dialog fills it as it opens.
        if self.field.is_none() {
            self.make_field(window, cx);
        }
        let scope = self.project.clone().unwrap_or_else(|| "default".to_owned());
        let id = |part: &str| ElementId::Name(format!("workspaces-{part}-{scope}").into());
        let named = |part: &'static str| {
            let scope = scope.clone();
            move || ElementId::Name(format!("workspaces-{part}-{scope}").into())
        };
        let project = self.project.is_some();
        let known = self.shown.is_some();
        let place = self.place();

        let this = cx.entity().downgrade();
        let mut kinds = RadioChoices::new(id("choice"), "Where");
        let order: &[Place] = if project {
            &[Place::Data, Place::Own]
        } else {
            &[Place::Data, Place::Beside, Place::Own]
        };
        for kind in order {
            kinds = match (kind, project) {
                (Place::Data, true) => kinds.choice(
                    "data",
                    "As in Settings",
                    // The folder it gives, relative to `~`.
                    match self
                        .shown
                        .as_ref()
                        .and_then(|shown| shown.default_folder.as_deref())
                    {
                        Some(folder) => relative_to_home(folder),
                        None => "The folder set for every project in Settings.".to_owned(),
                    },
                ),
                (Place::Data, false) => kinds.choice(
                    "data",
                    "In Flottille's data folder",
                    // The real folder, which XDG_DATA_HOME may have moved, relative to `~`.
                    match self.shown.as_ref().and_then(|shown| shown.data.as_deref()) {
                        Some(data) => format!("{}/workspaces/<project>", relative_to_home(data)),
                        None => "<data folder>/workspaces/<project>".to_owned(),
                    },
                ),
                (Place::Beside, _) => kinds.choice(
                    "beside",
                    "Beside each project",
                    "<parent of the project folder>/<project>-work.",
                ),
                (Place::Own, true) => kinds.choice(
                    "own",
                    "A folder for this project",
                    "Where its workspaces go, whatever Settings says.",
                ),
                (Place::Own, false) => kinds.choice(
                    "own",
                    "A folder you choose",
                    "A path where <project> is replaced by the project's name and ~ is your home.",
                ),
            };
        }
        let chosen = order.iter().position(|kind| *kind == place).unwrap_or(0);
        let kinds = kinds.chosen(chosen).on_choose(move |index, window, cx| {
            let kind = order[index];
            this.update(cx, |this, cx| this.choose(kind, window, cx))
                .ok();
        });

        // The page says the folder kept and holds Change; the folder is typed in a dialog.
        let kept_own = self
            .shown
            .as_ref()
            .filter(|shown| shown.place == Place::Own)
            .and_then(|shown| shown.path.clone())
            .map(SharedString::from);
        let (own_id, own_change_id) = (named("own"), named("own-change"));
        let own_line = presence_of(id("own-block"), kept_own, {
            let change = Button::secondary(id("change"), "Change")
                .disabled(self.unread.holds(VALUE, cx))
                .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx)));
            move |folder| {
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(design::FIELD)
                            .px(space::MD)
                            .rounded(radius::CONTROL)
                            .border_1()
                            .border_color(p.line2)
                            .flex()
                            .items_center()
                            // Another folder fades in where the last one was.
                            .child(changing(own_change_id(), folder, {
                                let own_id = own_id.clone();
                                move |folder| {
                                    div()
                                        .id(own_id())
                                        .reads(folder.clone())
                                        .mono_code()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(folder)
                                        .test_support()
                                        .into_any_element()
                                }
                            })),
                    )
                    .child(div().flex_none().child(change))
                    .into_any_element()
            }
        })
        .space(space::MD);

        let (problem_id, error_id) = (named("problem"), named("error"));
        let (folder_change_id, folder_id) = (named("folder-change"), named("folder"));
        let problem = presence_of(id("problem-block"), self.problem.clone(), move |problem| {
            div()
                .id(problem_id())
                .reads(problem.clone())
                .text_detail()
                .text_color(p.fail)
                .child(problem)
                .test_support()
                .into_any_element()
        })
        .space(space::MD);
        let unread = presence_of(
            id("error-block"),
            self.shown
                .as_ref()
                .and_then(|shown| shown.error.clone())
                .map(|error| {
                    SharedString::from(format!(
                        "workspaces.toml cannot be followed, so the data folder is used: {error}."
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

        // The folder that results, for a project: its line fades when it changes.
        let resulting = self.folder().map(|folder| {
            let fallback = self
                .shown
                .as_ref()
                .and_then(|shown| shown.fallback.as_deref())
                .map(|why| {
                    format!(". The default cannot be followed, so the data folder is used: {why}")
                })
                .unwrap_or_default();
            SharedString::from(format!("Its workspaces are made in {folder}{fallback}"))
        });
        let resulting = presence_of(id("folder-block"), resulting, move |line| {
            changing(folder_change_id(), line, move |line| {
                div()
                    .id(folder_id())
                    .reads(line.clone())
                    .mono_code()
                    .text_detail()
                    .text_color(p.mute)
                    .child(line)
                    .test_support()
                    .into_any_element()
            })
            .into_any_element()
        })
        .space(space::MD);

        // A project's section has no sentence: the choice says it all.
        let (title, sentence): (&str, Option<&str>) = if project {
            ("Folder", None)
        } else {
            (
                "Workspaces folder",
                Some("Where new workspaces are made. A project can choose its own."),
            )
        };
        let section = Section::new(
            // The global page's tab is "workspaces", and its section is named by its tab.
            if project {
                format!("workspaces-section-{scope}")
            } else {
                "workspaces".to_owned()
            },
            title,
        );
        let section = crate::all_settings::scoped(section, self.scope.get(), cx).child(
            div()
                .flex()
                .flex_col()
                // A skeleton stands for the choice until the daemon says it.
                .child(awaiting(
                    id("waiting"),
                    !known && self.problem.is_none(),
                    Skeleton::new(id("skeleton")).h(px(96.)),
                    Field::new(id("choice-field"), "Where", kinds),
                ))
                .child(own_line)
                .children((!known).then_some(problem))
                .child(unread)
                .children(project.then_some(resulting)),
        );
        match sentence {
            Some(sentence) => section.sentence(sentence),
            None => section,
        }
    }
}

/// A folder as the window says it: relative to the user's home, with `~`.
fn relative_to_home(folder: &str) -> String {
    relative_to(folder, std::env::var("HOME").ok().as_deref())
}

/// [`relative_to_home`] with the home given.
fn relative_to(folder: &str, home: Option<&str>) -> String {
    match home {
        Some(home) if !home.is_empty() => match folder.strip_prefix(home) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
            _ => folder.to_owned(),
        },
        _ => folder.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::relative_to;

    #[test]
    fn a_folder_under_the_home_is_said_from_the_tilde() {
        assert_eq!(
            relative_to(
                "/home/user/.local/share/app/workspaces/api",
                Some("/home/user")
            ),
            "~/.local/share/app/workspaces/api"
        );
        assert_eq!(relative_to("/home/user", Some("/home/user")), "~");
    }

    #[test]
    fn a_folder_outside_the_home_is_said_whole() {
        // A sibling whose name starts with the home's is not under it.
        assert_eq!(
            relative_to("/home/username/work", Some("/home/user")),
            "/home/username/work"
        );
        assert_eq!(relative_to("/srv/work", Some("/home/user")), "/srv/work");
    }

    #[test]
    fn with_no_home_a_folder_is_said_whole() {
        assert_eq!(relative_to("/home/user/work", None), "/home/user/work");
        assert_eq!(relative_to("/home/user/work", Some("")), "/home/user/work");
    }
}
