//! Where workspaces go, chosen in the window (`docs/projects.md`, "Where the workspaces go"): the
//! "Workspaces" page of Settings for every project, and the "Workspaces folder" section of a
//! project's own Settings. The window writes nothing itself: a choice is the daemon's
//! (`workspaces_folder.set`), and the section shows what the daemon says next.
//!
//! Only the workspaces made after a change follow it: the section says so.
//!
//! In Settings, a folder of one's own is typed in a dialog of the window's host, never on the
//! page (#1145): choosing "A folder you choose" opens it, and the page then says the folder and
//! holds Change. A project's own Settings still type it in place.

use gpui_design_system::{
    Button, Field, Modal, RadioChoices, Section, Skeleton, Toast, Type as _, awaiting, changing,
    follow_theme, palette, presence, presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, TestSupportExt as _, Window, div, px,
};
use serde_json::Value;

use crate::actions::Command;
use crate::commands::{boxed, perform_later};
use crate::modals::Modals;

/// The id of the dialog Settings' folder of one's own is typed in.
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
    /// A write waits for the daemon.
    waiting: bool,
    /// The kind being written, until the daemon answers: a refusal of a path is said under its
    /// field, any other is a toast.
    writing: Option<Place>,
    /// Why the last write was refused, under the field.
    problem: Option<SharedString>,
    /// The window's host, when the folder is typed in a dialog (Settings).
    modals: Option<Entity<Modals>>,
    /// The dialog is open.
    editing: bool,
    _subscriptions: Vec<Subscription>,
}

impl WorkspacesFolder {
    pub fn new(shell: crate::commands::ShellOf, project: Option<String>) -> Self {
        Self {
            shell,
            project,
            field: None,
            shown: None,
            chosen: None,
            waiting: false,
            writing: None,
            problem: None,
            modals: None,
            editing: false,
            _subscriptions: Vec::new(),
        }
    }

    /// The folder of one's own is typed in a dialog of `modals`, not in place.
    pub fn with_dialog(mut self, modals: Entity<Modals>) -> Self {
        self.modals = Some(modals);
        self
    }

    /// Opens the dialog, its field holding the folder kept.
    pub fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modals) = self.modals.clone() else {
            return;
        };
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
        self.editing = true;
        modals.update(cx, |modals, cx| modals.open(MODAL, cx));
        cx.notify();
    }

    /// The dialog closed by Cancel, Escape or its scrim: what was typed is dropped, and the
    /// choice goes back to what is kept.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.editing {
            return;
        }
        self.editing = false;
        self.problem = None;
        if self.writing.is_none() {
            self.chosen = None;
        }
        cx.notify();
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.editing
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

    fn write(&mut self, place: Place, path: Option<String>, cx: &mut Context<Self>) {
        if self.waiting {
            return;
        }
        self.waiting = true;
        self.writing = Some(place);
        self.problem = None;
        let command = match &self.project {
            // A project follows the default, or has its own folder.
            Some(project) => Command::WorkspacesFolderSet {
                project: Some(project.clone()),
                place: None,
                path: (place == Place::Own).then_some(path).flatten(),
            },
            None => Command::WorkspacesFolderSet {
                project: None,
                place: Some(place.word().to_owned()),
                path,
            },
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// A click on a kind: "a folder of my own" shows its field first (its dialog, in Settings);
    /// the others are kept at once.
    pub fn choose(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if self.waiting || self.shown.is_none() || self.place() == place {
            return;
        }
        self.problem = None;
        if place == Place::Own {
            self.chosen = Some(Place::Own);
            self.edit(window, cx);
            cx.notify();
        } else {
            self.chosen = Some(place);
            self.write(place, None, cx);
        }
    }

    /// Whether Save has something to write: a path typed that is not the one kept.
    pub fn savable(&self, cx: &gpui_kit::App) -> bool {
        let kept = self.shown.as_ref().and_then(|shown| shown.path.clone());
        self.place() == Place::Own
            && !self.waiting
            && self
                .typed(cx)
                .is_some_and(|typed| !typed.trim().is_empty() && Some(&typed) != kept.as_ref())
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        if !self.savable(cx) {
            return;
        }
        let path = self.typed(cx);
        self.write(Place::Own, path, cx);
    }

    /// The daemon's answer to a read or a write: what it keeps now, or why not. A path refused is
    /// said under the field, any other refusal and a save are toasts; the choice goes back to what
    /// is kept.
    pub fn answered(
        &mut self,
        said: Result<Shown, String>,
        written: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let writing = if written {
            self.waiting = false;
            self.writing.take()
        } else {
            None
        };
        match said {
            Ok(shown) => {
                if written {
                    // A save that went through closes the dialog.
                    self.editing = false;
                    toast(
                        Toast::success("Workspaces folder saved")
                            .detail("It applies to the workspaces made from now on."),
                        cx,
                    );
                }
                self.problem = None;
                // A kind chosen but not yet saved ("my own", its path to type) is kept on a read.
                if written || self.chosen != Some(Place::Own) || shown.place == Place::Own {
                    self.chosen = None;
                }
                if let Some(field) = self.field.clone()
                    && (written || field.read(cx).value().is_empty())
                    && let Some(path) = shown.path.clone()
                {
                    field.update(cx, |field, cx| field.set_value(&path, window, cx));
                }
                self.shown = Some(shown);
            }
            Err(why) if written => {
                // A path is typed in a field and is said under it; the other kinds have no field.
                if writing == Some(Place::Own) {
                    self.problem = Some(why.into());
                } else {
                    toast(
                        Toast::failure("The workspaces folder was not kept").detail(why),
                        cx,
                    );
                }
                // The kind goes back, unless a folder of one's own is being typed.
                if self.chosen != Some(Place::Own) {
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
    /// The dialog Settings' folder of one's own is typed in, drawn by the window's host: open
    /// while editing. A refusal is said under its field, and the dialog stays.
    pub fn dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Modal {
        let p = palette(cx);
        let field = match self.field.clone() {
            Some(field) => field,
            None => self.make_field(window, cx),
        };
        let this = cx.entity().downgrade();
        let path = Field::new(
            "workspaces-path-field-default",
            "Folder",
            boxed("workspaces-path-default", Input::new(&field), cx),
        )
        .hint("A path where <project> is replaced by the project's name and ~ is your home.");
        let problem = presence_of(
            "workspaces-problem-block-default",
            self.problem.clone(),
            move |problem| {
                div()
                    .id("workspaces-problem-default")
                    .aria_label(problem.clone())
                    .text_size(px(12.5))
                    .text_color(p.fail)
                    .child(problem)
                    .test_support()
                    .into_any_element()
            },
        )
        .space(space::MD);
        Modal::new(MODAL, "Workspaces folder")
            .open(self.editing)
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| this.close(cx)).ok();
            })
            .sentence(REACH)
            .child(div().flex().flex_col().child(path).child(problem))
            .action(
                Button::primary("workspaces-save-default", "Save")
                    .disabled(!self.savable(cx))
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
    }
}

impl Render for WorkspacesFolder {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let field = match self.field.clone() {
            Some(field) => field,
            None => self.make_field(window, cx),
        };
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

        let frame = div()
            .id(id("path"))
            .h(px(32.))
            .px(space::MD)
            .rounded(px(8.))
            .bg(p.field)
            .border_1()
            .border_color(p.line2)
            .flex()
            .items_center()
            .mono(12.5)
            .child(Input::new(&field))
            .test_support();
        let save = Button::secondary(id("save"), "Save")
            .disabled(!self.savable(cx))
            .on_click(cx.listener(|this, _, _, cx| this.save(cx)));
        // Save shows once what is typed differs from what is kept (rule 4). A presence is as
        // wide as its parent: the button keeps its own width.
        let save = div()
            .flex_none()
            .child(presence(id("save-block"), self.savable(cx), save));
        // In place, the field unfolds and fades in when "a folder of my own" is chosen, and folds
        // away when another is. In a dialog, the page says the folder kept and holds Change.
        let dialog = self.modals.is_some();
        let kept_own = self
            .shown
            .as_ref()
            .filter(|shown| shown.place == Place::Own)
            .and_then(|shown| shown.path.clone())
            .map(SharedString::from);
        let own_id = named("own");
        let own_line = presence_of(id("own-block"), kept_own.filter(|_| dialog), {
            let change = Button::secondary(id("change"), "Change")
                .disabled(self.waiting)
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
                            .h(px(32.))
                            .px(space::MD)
                            .rounded(px(8.))
                            .border_1()
                            .border_color(p.line2)
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .id(own_id())
                                    .aria_label(folder.clone())
                                    .mono(12.5)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(folder)
                                    .test_support(),
                            ),
                    )
                    .child(div().flex_none().child(change))
                    .into_any_element()
            }
        })
        .space(space::MD);
        let path = presence(
            id("path-block"),
            place == Place::Own && !dialog,
            Field::new(
                id("path-field"),
                "Folder",
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(div().flex_1().min_w_0().child(frame))
                    .child(save),
            ),
        )
        .space(space::MD);

        let (problem_id, error_id) = (named("problem"), named("error"));
        let (folder_change_id, folder_id) = (named("folder-change"), named("folder"));
        let problem = presence_of(id("problem-block"), self.problem.clone(), move |problem| {
            div()
                .id(problem_id())
                .aria_label(problem.clone())
                .text_size(px(12.5))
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
                    .aria_label(error.clone())
                    .text_size(px(12.5))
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
                    .aria_label(line.clone())
                    .mono(12.5)
                    .text_size(px(12.5))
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
        )
        .child(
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
                .child(path)
                .child(own_line)
                .children((!dialog || !known).then_some(problem))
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
