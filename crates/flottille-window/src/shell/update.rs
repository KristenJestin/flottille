//! The window's own update: what is new, the restart, the connection opened again.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{Context, Entity, WeakEntity, Window};

use super::navigation::page_named;
use super::top_bar::{RESTART_POLL, restart_flottille};
use super::{Reexec, Selection, Shell};
use crate::actions::Command;
use crate::link::Connect;
use crate::page::Page;

impl Shell {
    /// This window's build (its `--version`) and how it starts again from its binary, given the
    /// page it shows: what the binary gives; a window given none never starts again.
    /// How the hold on the update reaches the daemon: connecting only (`Build::hold`).
    pub fn set_hold_connect(&mut self, connect: Connect) {
        self.hold_connect = Some(connect);
    }

    pub fn set_build(&mut self, full: String, reexec: Reexec) {
        self.build = Some((full, reexec));
    }

    /// Opens the page the window was started again on once it can be shown: kept until then (a
    /// bot's page waits for the bots' first read), and dropped once the user opens another.
    pub(super) fn reopen_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((page, subject)) = self.reopen.clone()
            && (page == Selection::WhatsNew || self.page_of(&page, cx) != Page::Empty)
        {
            self.reopen = None;
            self.open(page, window, cx);
            if let Some(subject) = subject {
                self.stand_on_subject(&subject, window, cx);
            }
        }
    }

    /// The settings just opened, a machine's or a project's, show `subject`.
    fn stand_on_subject(&mut self, subject: &str, window: &mut Window, cx: &mut Context<Self>) {
        let main = self.main.read(cx);
        if self.selected == Some(Selection::Settings) {
            let frame = main.settings_frame().clone();
            frame.update(cx, |frame, cx| frame.lead_to(subject, "", window, cx));
        } else if let Some(frame) = main.project_frame().cloned() {
            frame.update(cx, |frame, cx| frame.lead_to(subject, "", window, cx));
        }
        self.note_subject(cx);
    }

    /// The page to open once the daemon's first read is in, as [`Shell::page_name`] names it.
    pub fn reopen(&mut self, page: &str) {
        self.reopen = page_named(page);
    }

    /// This window started again from the build that replaced its own: it says the update once
    /// the daemon says its version.
    pub fn after_update(&mut self, cx: &mut Context<Self>) {
        self.version.update(cx, |section, _| section.after_update());
    }

    pub fn version(&self) -> &Entity<crate::version::VersionSection> {
        &self.version
    }

    /// The dialog of what is new, whose notes the top bar's button says too.
    pub fn whats_new(&self) -> &Entity<crate::whats_new::WhatsNew> {
        &self.whats_new
    }

    /// What the daemon says of an update: the Version section and the top bar's button show it,
    /// and a daemon of another build than this window's has the window start again from the
    /// binary that replaced it, on the page it shows.
    pub(super) fn update_shown(&mut self, value: &serde_json::Value, cx: &mut Context<Self>) {
        let shown = crate::version::Shown::of(value);
        let build = shown.build_line();
        let full = shown.full.clone();
        self.version
            .update(cx, |section, cx| section.set_shown(shown, cx));
        self.whats_new
            .update(cx, |page, cx| page.set_build(Some(build), cx));
        let Some((own, reexec)) = self.build.clone() else {
            return;
        };
        if full.is_empty() || full == own || self.reexecuted {
            return;
        }
        self.reexecuted = true;
        let page = self.page_name(cx);
        // What the composers hold reaches the daemon before this process becomes another.
        self.closing(cx);
        if !reexec(page) {
            // No newer file at the binary's path: this window goes on as it is.
            self.closed = false;
        }
    }

    /// What the daemon says is new since the version last run: the dialog, the top bar's button
    /// and the Version section follow it. Never opens the dialog: the user does.
    pub(super) fn whats_new_shown(&mut self, value: &serde_json::Value, cx: &mut Context<Self>) {
        let notes = crate::whats_new::Notes::of(value);
        let since = notes.since.clone();
        self.whats_new
            .update(cx, |page, cx| page.set_notes(notes, cx));
        self.version
            .update(cx, |section, cx| section.set_whats_new(since, cx));
    }

    /// The program "Restart Flottille" runs `daemon stop` with: what the binary gives; a window
    /// given none cannot restart it.
    pub fn set_program(&mut self, program: crate::Program) {
        self.restart = Arc::new(move || restart_flottille(program()));
    }

    /// What "Restart Flottille" runs, in place of `flottille daemon stop`.
    pub fn set_restart(&mut self, restart: Arc<dyn Fn() + Send + Sync>) {
        self.restart = restart;
    }

    /// Restarts a Flottille that does not answer, off the UI's thread: what it ran is ended, and
    /// the link, its connection broken, starts it again. Its button says it runs, and cannot be
    /// clicked again, until it ended.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        if self.main.read(cx).restarting() {
            return;
        }
        let restart = self.restart.clone();
        // Read on the UI's clock: a thread of its own does not wake the UI's tasks.
        let ended = Arc::new(AtomicBool::new(false));
        let ending = ended.clone();
        let started = std::thread::Builder::new()
            .name("flottille-restart".into())
            .spawn(move || {
                restart();
                ending.store(true, Ordering::SeqCst);
            });
        if let Err(error) = started {
            eprintln!("flottille: Flottille cannot be restarted: {error}");
            return;
        }
        self.main
            .update(cx, |main, cx| main.set_restarting(true, cx));
        cx.spawn(async move |this: WeakEntity<Shell>, cx| {
            while !ended.load(Ordering::SeqCst) {
                cx.background_executor().timer(RESTART_POLL).await;
            }
            let _ = this.update(cx, |shell, cx| {
                shell
                    .main
                    .update(cx, |main, cx| main.set_restarting(false, cx))
            });
        })
        .detach();
    }

    /// Whether the parts that show what the daemon says are waiting for it: they show skeletons
    /// until it answered, and stop when it cannot be reached (the top bar says it reconnects).
    pub(super) fn waiting_for_the_daemon(&mut self, waiting: bool, cx: &mut Context<Self>) {
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_loading(waiting, cx));
        self.main
            .update(cx, |main, cx| main.set_reachable(waiting, cx));
    }

    pub(super) fn set_online(&mut self, online: bool, cx: &mut Context<Self>) {
        if self.top.read(cx).online != online {
            self.top.update(cx, |top, cx| top.set_online(online, cx));
        }
    }

    pub(super) fn set_updating(&mut self, updating: bool, cx: &mut Context<Self>) {
        if self.top.read(cx).updating != updating {
            self.top
                .update(cx, |top, cx| top.set_updating(updating, cx));
        }
    }

    pub(super) fn set_finishing(&mut self, finishing: bool, cx: &mut Context<Self>) {
        if self.top.read(cx).finishing != finishing {
            self.top
                .update(cx, |top, cx| top.set_finishing(finishing, cx));
        }
    }

    /// What's new, a dialog of the host over the page shown, which stays as it is: opened, it is
    /// seen for good (the daemon keeps it, and the mark goes). The window's root holds the keys
    /// while it is open, so that Escape closes it; what had them gets them back.
    pub(super) fn open_whats_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.whats_new.read(cx).is_open() {
            return;
        }
        let before = window.focused(cx);
        self.whats_new
            .update(cx, |dialog, cx| dialog.open(before, cx));
        self.modals
            .update(cx, |modals, cx| modals.open(crate::whats_new::DIALOG, cx));
        window.focus(&self.focus, cx);
        self.perform(Command::Update {
            method: "whatsnew.seen",
            params: serde_json::json!({}),
        });
    }
}
