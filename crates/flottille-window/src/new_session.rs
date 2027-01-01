//! The dialog that starts a session: what to do, where, on which machine, on what model. What it
//! asks is the [`Composer`] of the project chosen in it, on the machine chosen in it; the shell
//! makes it and keeps it (`shell/composing.rs`), so that closing the dialog loses nothing written.

use gpui_design_system::Button;
use gpui_kit::{Context, Entity, IntoElement, ParentElement, Render, Subscription, Window, div};

use crate::composer::Composer;
use crate::opening::Opened;
use crate::project::NewWorkspace;
use crate::sentences::say;

/// The dialog's id.
pub const NEW_SESSION: &str = "new-session-dialog";

/// A project of a machine (`None`: this one), by its name there.
pub type On = (Option<String>, String);

/// What the dialog is on: the project, its composer, and the form that makes a workspace of it.
struct Asked {
    on: On,
    composer: Entity<Composer>,
    workspace: Entity<NewWorkspace>,
    _watching: Subscription,
}

#[derive(Default)]
pub struct NewSession {
    form: Opened,
    /// Kept once it is closed: it folds away as it was, and opens again on what was written.
    asked: Option<Asked>,
    /// Whether "Start" starts something: told by the composer, which is written at each read of the
    /// daemon, and would draw the dialog again each time if it was read while drawing.
    ready: bool,
}

impl NewSession {
    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    /// The composer it shows, or showed last.
    pub fn composer(&self) -> Option<&Entity<Composer>> {
        self.asked.as_ref().map(|asked| &asked.composer)
    }

    /// The project it is on, or was on last, and its machine.
    pub fn on(&self) -> Option<&On> {
        self.asked.as_ref().map(|asked| &asked.on)
    }

    /// Opens it on a project, or changes the one it is on.
    pub fn show(
        &mut self,
        on: On,
        (composer, workspace): (Entity<Composer>, Entity<NewWorkspace>),
        cx: &mut Context<Self>,
    ) {
        if !self.form.is_open() {
            self.form.open(());
        }
        self.holds_the_form(false, cx);
        self.ready = composer.read(cx).can_send();
        self.asked = Some(Asked {
            on,
            _watching: cx.observe(&composer, |this, composer, cx| {
                let ready = composer.read(cx).can_send();
                if std::mem::replace(&mut this.ready, ready) != ready {
                    cx.notify();
                }
            }),
            composer,
            workspace,
        });
        self.holds_the_form(true, cx);
        cx.notify();
    }

    /// Closes it: what is written stays in its composer.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.form.is_open() {
            self.form.close();
            self.holds_the_form(false, cx);
            cx.notify();
        }
    }

    /// The form of a workspace is drawn here while the dialog is open, over it, and by the page of
    /// its project otherwise: one view is never drawn twice.
    fn holds_the_form(&self, holds: bool, cx: &mut Context<Self>) {
        if let Some(asked) = &self.asked {
            let form = asked.workspace.clone();
            form.update(cx, |form, cx| form.set_in_a_dialog(holds, cx));
        }
    }
}

impl Render for NewSession {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let mut modal = crate::dialogs::modal(
            NEW_SESSION,
            say!("new_session.title"),
            self.form.is_open(),
            cx,
        )
        .crossed()
        .on_close(move |_, cx| {
            this.update(cx, |this, cx| this.close(cx)).ok();
        });
        let mut workspace = None;
        if let Some(asked) = &self.asked {
            let sends = asked.composer.clone();
            modal = modal.child(asked.composer.clone()).action(
                Button::primary("send", say!("new_session.start"))
                    .disabled(!self.ready)
                    .on_click(move |_, window, cx| {
                        sends.update(cx, |composer, cx| composer.send(window, cx))
                    }),
            );
            workspace = self.form.is_open().then(|| asked.workspace.clone());
        }
        // Over the dialog it was asked from, which waits as it is.
        div().child(modal).children(workspace)
    }
}
