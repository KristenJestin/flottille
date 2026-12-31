//! The Version section of Settings, General (`docs/releases.md`, "Updating"): this build's
//! version, channel and commit, the latest build of the channel as the daemon last checked it,
//! whether the daemon checks on its own, and the actions: Check now, Download, Restart to update.
//! The window decides nothing: each action is a request of the daemon's (`update.*`), and the
//! section shows what the daemon says next (`update.show`, `update.changed`).
//!
//! What moves: the version line and the state line fade when their text changes (`changing`),
//! a download's bar (the kit's `Progress`, its fill easing to each reading over `PANEL`) unfolds
//! under the update line with the amount received and Cancel, fills when the download is done,
//! then folds away (`presence`; the amount moves in place, at most once a second, and does not
//! fade), the message of a failure or a refusal unfolds and folds away (`presence_of`), the
//! What's new link's ink fades over `HOVER` (`hoverable`), the buttons are the kit's (their
//! hover and press fade), the update's choice (Check only, Install when idle, Never) and the
//! channel's (Stable, Beta or Next, acting at once) are the kit's `Segmented`, which slides its
//! highlight; a channel the command line chose (an
//! alpha) is a line with two buttons that fades into the choice when one is taken (`changing`),
//! the sentence of a build newer than its channel fades in the state line like any state, and
//! the restart is asked in the one confirmation dialog (`Confirm`), which the shell draws (the
//! top bar's panel asks it too). In the top bar's panel, the What's new row's dot and its Dismiss
//! fold away sideways and fade over `PANEL` once it is seen, Dismiss's hover and press the kit's.

use gpui_design_system::color::mix;
use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{
    Badge, Button, Confirm, DotKind, Icon, Progress, Section, Segmented, Skeleton, Toast,
    Type as _, awaiting, changing, hoverable, palette, presence, presence_of, space, toast,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, WeakEntity, Window,
    div, px,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::design::{Scale as _, radius};
use crate::shell::Shell;
use crate::update_bar::Close;

/// The What's new row's dot, its gap and Dismiss, an icon button: how wide they unfold.
const MARK_WIDTH: f32 = 8. + 8. + 32.; // the dot, `space::SM`, the kit's icon button

/// What the section says once a build is staged.
pub const READY: &str = "Ready: applied at the next start";

const DOWNLOADING: &str = "Downloading…";

/// The channels the window chooses, as `update.set` takes them, and their words.
const CHANNELS: [(&str, &str); 3] = [("stable", "Stable"), ("beta", "Beta"), ("next", "Next")];

/// What the Next channel is, under the choice: no one picks a channel they cannot read.
const NEXT_IS: &str = "Next is the version after the stable one, built on every change";

/// What `update.show` says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// The daemon's version alone, `0.4.0-beta.124`.
    pub version: String,
    /// The daemon's `--version`, its channel and commit with it: what tells two builds apart.
    pub full: String,
    /// The channel the build was made on (`local` for a build CI did not make).
    pub build_channel: String,
    pub commit: Option<String>,
    /// The channel the daemon checks, the one `flottille update` would take.
    pub channel: String,
    /// The branch of an alpha channel.
    pub branch: Option<String>,
    /// Whether the daemon checks on its own (`updates.toml`'s `check`).
    pub automatically: bool,
    /// Whether it installs each new build by itself once idle (`check = "install"`).
    pub install: bool,
    /// The channel's latest build, when it is newer than this one.
    pub latest: Option<String>,
    /// The channel's latest build, when this build is newer than it (a beta kept above the
    /// latest stable): it stays until a newer one is out.
    pub ahead_of: Option<String>,
    /// Why the next channel has no build now: its line was merged into dev, and no other is open.
    pub no_next: Option<String>,
    /// Why the last check failed.
    pub failed: Option<String>,
    pub checking: bool,
    /// The build a restart applies: downloaded, or installed over the daemon's binary while it
    /// ran (`installed`).
    pub staged: Option<String>,
    /// The bytes downloaded, and of how many when known.
    pub downloading: Option<(u64, Option<u64>)>,
    pub download_failed: Option<String>,
    /// A restart is asked for once idle.
    pub when_idle: bool,
    /// What the daemon's start refused of a staged build.
    pub refused: Option<String>,
    /// The sessions a restart stops, as the daemon said them: each `(id, title)`.
    pub stops: Vec<(String, Option<String>)>,
}

impl Shown {
    pub fn of(value: &Value) -> Shown {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        Shown {
            version: text("version").unwrap_or_default(),
            full: text("full").unwrap_or_default(),
            build_channel: text("build_channel").unwrap_or_default(),
            commit: text("commit"),
            channel: text("channel").unwrap_or_default(),
            branch: text("branch"),
            automatically: value["check"] != "never",
            install: value["check"] == "install",
            latest: text("latest"),
            ahead_of: text("ahead_of"),
            no_next: text("no_next"),
            failed: text("failed"),
            checking: value["checking"] == true,
            staged: text("staged").or_else(|| text("installed")),
            downloading: value["downloading"]
                .as_object()
                .map(|at| (at["done"].as_u64().unwrap_or(0), at["total"].as_u64())),
            download_failed: text("download_failed"),
            when_idle: value["restart"] == "idle",
            refused: text("refused"),
            stops: value["stops"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|session| {
                    let id = session["id"].as_str()?.to_owned();
                    Some((id, session["title"].as_str().map(str::to_owned)))
                })
                .collect(),
        }
    }

    /// This build as the window says it: its version, channel and commit.
    pub fn build_line(&self) -> String {
        match &self.commit {
            Some(commit) => format!("{} · {} · {commit}", self.version, self.build_channel),
            None => format!("{} · {}", self.version, self.build_channel),
        }
    }

    /// The line of the update's state: a download is said once here, its amount and its bar
    /// are beside it.
    pub fn state_line(&self) -> String {
        if let Some(waiting) = self.installed_when_idle() {
            return waiting;
        }
        if self.when_idle {
            return "Restarts to update once Flottille is idle".to_owned();
        }
        if self.staged.is_some() {
            return READY.to_owned();
        }
        if self.downloading.is_some() {
            return DOWNLOADING.to_owned();
        }
        if let Some(latest) = &self.latest {
            return format!("{latest} is available");
        }
        if self.checking {
            return "Checking…".to_owned();
        }
        if self.failed.is_some() {
            return "Could not check for an update".to_owned();
        }
        // Going down is refused, as `flottille update` refuses it without `--force`: say why.
        if let Some(ahead) = &self.ahead_of {
            return format!(
                "This build is newer than {} {ahead}: it stays until a newer one is out, as the \
                 store is not migrated down",
                self.channel
            );
        }
        if let Some(none) = &self.no_next {
            let mut said = none.chars();
            return said
                .next()
                .map(|first| first.to_uppercase().chain(said).collect())
                .unwrap_or_default();
        }
        "Up to date".to_owned()
    }

    /// What Install when idle says while its restart waits: `0.4.5-beta.7 will be installed when
    /// idle`.
    fn installed_when_idle(&self) -> Option<String> {
        let staged = self
            .staged
            .as_ref()
            .filter(|_| self.install && self.when_idle)?;
        Some(format!("{staged} will be installed when idle"))
    }

    /// The channel as the window says it: an alpha with its branch.
    pub fn channel_line(&self) -> String {
        match (self.channel.as_str(), &self.branch) {
            ("alpha", Some(branch)) => format!("alpha · {branch}"),
            _ => self.channel.clone(),
        }
    }

    /// Which of the choices of the window the channel is: none for an alpha or an rc, which the
    /// command line chose.
    pub fn choice(&self) -> Option<usize> {
        CHANNELS.iter().position(|(key, _)| *key == self.channel)
    }

    /// The amount a download has read, beside its bar: `69.7 MB of 93.1 MB`, or the bytes alone
    /// when the server does not say the size.
    pub fn amount_line(&self) -> Option<String> {
        let (done, total) = self.downloading?;
        Some(match total {
            Some(total) if total > 0 => format!("{} of {}", megabytes(done), megabytes(total)),
            _ => megabytes(done),
        })
    }

    /// The share of the download received, 0 to 1, when the server said the size.
    pub fn share(&self) -> Option<f32> {
        let (done, total) = self.downloading?;
        let total = total.filter(|total| *total > 0)?;
        Some((done as f64 / total as f64).min(1.0) as f32)
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// What the top bar's button says of an update, or of what is new: a dot of a kind on its corner
/// (a ring around the icon instead while a build downloads and the server says its size) and its
/// tooltip, the state in words. `Shown::mark` has none when nothing is there to say.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub dot: Option<DotKind>,
    /// The share of a download received, 0 to 1: the ring that fills around the icon.
    pub share: Option<f32>,
    pub tooltip: String,
}

/// The What's new row of the panel: its words, and whether it was not opened yet (its dot).
#[derive(Clone, Debug, PartialEq)]
pub struct News {
    pub line: SharedString,
    pub unread: bool,
}

impl Shown {
    /// What the top bar's button says: the state with the most to act on first, then what is new
    /// (`unread`, its tooltip). None when there is nothing to say: no button.
    pub fn mark(&self, unread: Option<&str>) -> Option<Mark> {
        let said = |dot, tooltip: String| {
            Some(Mark {
                dot: Some(dot),
                share: None,
                tooltip,
            })
        };
        if let Some(waiting) = self.installed_when_idle() {
            return said(DotKind::Hollow, waiting);
        }
        if self.when_idle {
            return said(DotKind::Hollow, "Updates once Flottille is idle".to_owned());
        }
        if self.staged.is_some() {
            return said(DotKind::Ok, "Ready: restart to update".to_owned());
        }
        if self.downloading.is_some() {
            let share = self.share();
            let percent = share.map(|share| (share * 100.0).round() as u32);
            let tooltip = match (&self.latest, percent) {
                (Some(latest), Some(percent)) => format!("Downloading {latest} · {percent} %"),
                (Some(latest), None) => format!("Downloading {latest}"),
                (None, Some(percent)) => format!("Downloading · {percent} %"),
                (None, None) => "Downloading…".to_owned(),
            };
            // A ring says how far it is; with no size to say it, the dot of a build to download.
            return Some(Mark {
                dot: share.is_none().then_some(DotKind::Run),
                share,
                tooltip,
            });
        }
        if let Some(latest) = &self.latest {
            return said(DotKind::Run, format!("{latest} is available"));
        }
        // The daemon keeps the failure while it checks again: the button stays, and the panel's
        // line says "Checking…".
        if self.failed.is_some() {
            return said(DotKind::Needs, "Could not check for an update".to_owned());
        }
        unread.and_then(|tooltip| said(DotKind::Ink, tooltip.to_owned()))
    }
}

pub struct VersionSection {
    shell: WeakEntity<Shell>,
    shown: Option<Shown>,
    /// A request sent, until the daemon answers: its buttons wait.
    asking: bool,
    /// Restart to update was clicked: the daemon's answer to `update.show` says which sessions
    /// it stops, read then rather than from the last event (an agent starting sends none).
    restarting: bool,
    /// The sessions the restart stops, while its confirmation is open (kept while it fades out).
    stopping: Vec<String>,
    confirming: bool,
    /// The version last run, once the daemon says something is new since it: the section then
    /// offers its page.
    whats_new: Option<String>,
    /// The bar of the download last shown, kept while it folds away.
    download: Option<Download>,
    /// How many downloads the section has seen: each has a bar of its own, which starts empty.
    downloads: u32,
    /// A download is done: its bar is full and about to fold away.
    finishing: bool,
    /// The window started again from the build that replaced its own: the update is said once the
    /// daemon says its version.
    announce: bool,
    /// What all machines have to do with its section, given by the Settings page that shows it.
    pub(crate) scope: crate::all_settings::ScopeSlot,
    /// How far the panel's What's new dot and Dismiss are unfolded; none until the panel was
    /// first drawn, where they are simply there or not.
    news_mark: Option<Motion>,
    /// The page of the settings unfolded this build's details, and what is for who works on
    /// Flottille.
    pub(crate) details: bool,
    pub(crate) working_on_it: bool,
}

/// What a download's bar says.
struct Download {
    n: u32,
    done: u64,
    total: Option<u64>,
}

impl VersionSection {
    pub fn new(shell: WeakEntity<Shell>) -> Self {
        Self {
            shell,
            shown: None,
            asking: false,
            restarting: false,
            stopping: Vec::new(),
            confirming: false,
            whats_new: None,
            download: None,
            downloads: 0,
            finishing: false,
            announce: false,
            scope: Default::default(),
            news_mark: None,
            details: false,
            working_on_it: false,
        }
    }

    /// The window started again from the build that replaced its own: the update is said.
    pub fn after_update(&mut self) {
        self.announce = true;
    }

    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    /// The version last run, when something is new since it.
    pub(crate) fn whats_new(&self) -> Option<&str> {
        self.whats_new.as_deref()
    }

    /// Whether a request waits for its answer: the buttons wait with it.
    pub(crate) fn is_asking(&self) -> bool {
        self.asking
    }

    /// The update once no agent runs, asked at once: nothing is cut short.
    pub(crate) fn restart_when_idle(&mut self, cx: &mut Context<Self>) {
        self.ask("update.restart", json!({"when": "idle"}), cx);
    }

    /// The bar of the download last shown and how much came, which it keeps while it folds away.
    pub(crate) fn download_bar(&self, id: &str) -> Option<(Progress, SharedString)> {
        let Download { n, done, total } = self.download.as_ref()?;
        let id = ElementId::Name(format!("{id}-{n}").into());
        Some(match total.filter(|total| *total > 0) {
            Some(total) => (
                Progress::new(id, (*done as f64 / total as f64) as f32),
                format!("{} of {}", megabytes(*done), megabytes(total)).into(),
            ),
            None => (Progress::indeterminate(id), megabytes(*done).into()),
        })
    }

    /// Whether the restart's confirmation is open.
    pub fn is_confirming(&self) -> bool {
        self.confirming
    }

    /// The sessions the confirmation says stop.
    pub fn stopping(&self) -> &[String] {
        &self.stopping
    }

    pub fn set_shown(&mut self, shown: Shown, cx: &mut Context<Self>) {
        if self.shown.as_ref() == Some(&shown) {
            return;
        }
        let was = self
            .shown
            .as_ref()
            .is_some_and(|was| was.downloading.is_some());
        match shown.downloading {
            Some((done, total)) => {
                if !was {
                    self.downloads += 1;
                }
                self.download = Some(Download {
                    n: self.downloads,
                    done,
                    total,
                });
                self.finishing = false;
            }
            // Done: the bar fills before it folds away (at once with reduced motion, which
            // has no fill to wait for).
            None if was && shown.staged.is_some() && !cx.reduce_motion() => {
                if let Some(download) = &mut self.download
                    && let Some(total) = download.total
                {
                    download.done = total;
                    self.finishing = true;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(PANEL).await;
                        this.update(cx, |this, cx| {
                            this.finishing = false;
                            cx.notify();
                        })
                        .ok();
                    })
                    .detach();
                }
            }
            None => {}
        }
        // The daemon came back on the build it staged, or this window on its new build.
        let updated = self.shown.as_ref().is_some_and(|was| {
            was.staged.as_ref() == Some(&shown.version) && was.version != shown.version
        });
        if !shown.version.is_empty() && (updated || std::mem::take(&mut self.announce)) {
            toast(Toast::success(format!("Updated to {}", shown.version)), cx);
        }
        self.shown = Some(shown);
        cx.notify();
    }

    /// What the daemon says is new since `since`, the version last run; none when nothing is.
    pub fn set_whats_new(&mut self, since: Option<String>, cx: &mut Context<Self>) {
        if self.whats_new != since {
            self.whats_new = since;
            cx.notify();
        }
    }

    /// The dialog of what is new since the version last run, over Settings.
    pub(crate) fn open_whats_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| {
                shell.open(crate::shell::Selection::WhatsNew, window, cx)
            })
            .ok();
    }

    /// Dismiss, from the top bar's panel: What's new is recorded as seen, as opening it does,
    /// without opening it.
    fn dismiss_whats_new(&mut self, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, _| {
                shell.perform(Command::Update {
                    method: "whatsnew.seen",
                    params: json!({}),
                })
            })
            .ok();
    }

    fn ask(&mut self, method: &'static str, params: Value, cx: &mut Context<Self>) {
        if self.asking {
            return;
        }
        self.asking = true;
        // The version is this machine's own, in every machine's Settings: its daemon is asked,
        // whichever is in front, now or once a confirmation is answered (#1271).
        self.shell
            .update(cx, |shell, _| {
                shell.perform_on(None, Command::Update { method, params })
            })
            .ok();
        cx.notify();
    }

    /// The daemon's answer to a request: which sessions a restart stops when that was asked, a
    /// toast of why not when it was refused.
    pub fn answered(
        &mut self,
        method: &'static str,
        answer: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        self.asking = false;
        if method == "update.show" && std::mem::take(&mut self.restarting) {
            if let Ok(answer) = &answer {
                // The sessions alone: the rest is told by `update.changed` (below).
                let stops = Shown::of(answer).stops;
                if let Some(shown) = &mut self.shown {
                    shown.stops = stops;
                }
                // The shell is being updated while it hands the answer: read it after.
                let this = cx.entity().downgrade();
                cx.defer(move |cx| {
                    this.update(cx, |this, cx| this.ask_restart(cx)).ok();
                });
            }
            cx.notify();
            return;
        }
        match answer {
            // Every change is told by `update.changed`, on a connection of its own: an answer that
            // came after it would bring back what was true before (a check that ended would go on
            // for ever).
            Ok(_) => {}
            Err(why) if method != "update.show" => {
                let what = match method {
                    "update.download" => "The update was not downloaded",
                    "update.cancel" => "The download was not cancelled",
                    "update.restart" => "Flottille did not restart",
                    "update.set" => "The update settings were not changed",
                    _ => "Flottille did not check for an update",
                };
                toast(Toast::failure(what).detail(why), cx);
            }
            Err(_) => {}
        }
        cx.notify();
    }

    pub fn check_now(&mut self, cx: &mut Context<Self>) {
        self.ask("update.check", json!({}), cx);
    }

    pub fn download(&mut self, cx: &mut Context<Self>) {
        self.ask("update.download", json!({}), cx);
    }

    pub fn cancel_download(&mut self, cx: &mut Context<Self>) {
        self.ask("update.cancel", json!({}), cx);
    }

    /// Chooses the channel, stable, beta or next: the daemon remembers it and checks it at once.
    pub fn set_channel(&mut self, channel: &'static str, cx: &mut Context<Self>) {
        self.ask("update.set", json!({"channel": channel}), cx);
    }

    /// What the daemon does of updates by itself: `automatically` (Check only), `install` or
    /// `never`.
    pub fn set_check(&mut self, check: &'static str, cx: &mut Context<Self>) {
        self.ask("update.set", json!({"check": check}), cx);
        // Chosen here, it is this machine's own, which its Settings mark.
        self.shell
            .update(cx, |shell, _| {
                shell.perform_on(None, Command::AllSettingsRead)
            })
            .ok();
    }

    /// Restart to update: the daemon says which sessions a restart stops, then the confirmation
    /// lists them, if any, and offers Restart now or to wait until no agent runs.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        if self.asking {
            return;
        }
        self.restarting = true;
        self.ask("update.show", json!({}), cx);
    }

    fn ask_restart(&mut self, cx: &mut Context<Self>) {
        let stops = self
            .shown
            .as_ref()
            .map(|shown| shown.stops.clone())
            .unwrap_or_default();
        // Asked even when no session stops: the button stands where Download was, and one click
        // must not apply the build unasked (#2062). The window's title of each session, as its
        // sidebar says it, else the daemon's.
        let titles = self
            .shell
            .upgrade()
            .map(|shell| {
                let shell = shell.read(cx);
                let sessions = &shell.snapshot().sessions;
                stops
                    .iter()
                    .map(|(id, title)| {
                        sessions
                            .iter()
                            .find(|session| &session.id == id)
                            .map(|session| session.title.clone())
                            .or_else(|| title.clone())
                            .unwrap_or_else(|| id.clone())
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.stopping = titles;
        self.confirming = true;
        cx.notify();
    }

    /// The confirmation's answer: now, stopping the sessions, or once Flottille is idle.
    pub fn confirm_restart(&mut self, idle: bool, cx: &mut Context<Self>) {
        self.confirming = false;
        let when = if idle { "idle" } else { "now" };
        self.ask("update.restart", json!({"when": when}), cx);
    }

    fn cancel_restart(&mut self, cx: &mut Context<Self>) {
        self.confirming = false;
        cx.notify();
    }

    pub(crate) fn confirm(&self, cx: &mut Context<Self>) -> Confirm {
        let p = palette(cx);
        let (now, idle, cancel) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let count = self.stopping.len();
        let sessions = div()
            .id("version-restart-sessions")
            .flex()
            .flex_col()
            .gap(space::XS)
            .children(self.stopping.iter().enumerate().map(|(n, title)| {
                div()
                    .id(("version-restart-session", n))
                    .reads(SharedString::from(title.clone()))
                    .text_interface()
                    .text_color(p.text)
                    .child(SharedString::from(title.clone()))
                    .test_support()
            }))
            .test_support();
        let wait = div().pt(space::SM).child(
            Button::secondary("version-restart-idle", "Restart when idle").on_click(
                move |_, _, cx| {
                    idle.update(cx, |this, cx| this.confirm_restart(true, cx))
                        .ok();
                },
            ),
        );
        let sentence = if count == 0 {
            "Flottille stops and starts again on the new build; no session is running."
        } else if count == 1 {
            "This session stops; it is resumed once Flottille is back, as after any restart."
        } else {
            "These sessions stop; they are resumed once Flottille is back, as after any restart."
        };
        crate::dialogs::confirm(
            "version-restart",
            "Restart Flottille to update?",
            self.confirming,
            cx,
        )
        .sentence(sentence)
        .action("Restart now")
        .on_confirm(move |_, cx| {
            now.update(cx, |this, cx| this.confirm_restart(false, cx))
                .ok();
        })
        .on_cancel(move |_, cx| {
            cancel.update(cx, |this, cx| this.cancel_restart(cx)).ok();
        })
        .child(sessions)
        .child(wait)
    }

    fn line(
        id: &'static str,
        label: &'static str,
        value: AnyElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        Self::line_in(palette(cx), id, label, value)
    }

    fn line_in(
        p: gpui_design_system::Palette,
        id: &'static str,
        label: &'static str,
        value: AnyElement,
    ) -> AnyElement {
        div()
            .id(id)
            .flex()
            .gap(space::MD)
            .text_interface()
            .child(div().w(px(96.)).flex_none().text_color(p.mute).child(label))
            .child(div().min_w_0().text_color(p.text).child(value))
            .test_support()
            .into_any_element()
    }
}

impl VersionSection {
    /// The value of the Channel row: Stable, Beta or Next as a choice that acts at once, as
    /// Appearance and the update's choice do, and what Next is under it; a channel the command
    /// line chose (an alpha with its branch) is said, with a way back to each. The swap between
    /// the two fades.
    fn channel_choice(&self, shown: &Shown, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let choice = Self::channel_control(cx.entity().downgrade(), shown, self.asking);
        div()
            .flex()
            .flex_col()
            .gap(space::XS)
            .child(choice)
            .child(
                div()
                    .id("version-channel-next-line")
                    .reads(NEXT_IS)
                    .text_detail()
                    .text_color(p.mute)
                    .child(NEXT_IS)
                    .test_support(),
            )
            .into_any_element()
    }

    /// The choice alone, waiting while a request of the section `this` does (`busy`).
    pub(crate) fn channel_control(this: WeakEntity<Self>, shown: &Shown, busy: bool) -> AnyElement {
        match shown.choice() {
            Some(chosen) => changing("version-channel-value", "choice", move |_| {
                Segmented::new("version-channel", "Update channel", CHANNELS, chosen)
                    .disabled(busy)
                    .on_choose(move |index, _, cx| {
                        let channel = CHANNELS[index].0;
                        this.update(cx, |this, cx| this.set_channel(channel, cx))
                            .ok();
                    })
                    .into_any_element()
            })
            .into_any_element(),
            None => {
                let line = SharedString::from(shown.channel_line());
                changing("version-channel-value", line.clone(), move |_| {
                    div()
                        .flex()
                        .items_center()
                        .gap(space::MD)
                        .child(
                            div()
                                .id("version-channel-other")
                                .reads(line.clone())
                                .child(line)
                                .test_support(),
                        )
                        .children(CHANNELS.map(|(channel, words)| {
                            let this = this.clone();
                            Button::secondary(
                                SharedString::from(format!("version-channel-{channel}")),
                                SharedString::from(format!("Use {words}")),
                            )
                            .disabled(busy)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |this, cx| this.set_channel(channel, cx))
                                    .ok();
                            })
                        }))
                        .into_any_element()
                })
                .into_any_element()
            }
        }
    }

    /// The row of a download: its bar, the amount received in the quiet ink, and Cancel, in the
    /// column of the other values. Drawn from the download last shown, so that it keeps its
    /// content while it folds away.
    fn download_row(&self, p: gpui_design_system::Palette, cx: &mut Context<Self>) -> AnyElement {
        let Some((bar, amount)) = self.download_bar("version-bar") else {
            return div().into_any_element();
        };
        div()
            .id("version-download")
            .flex()
            .gap(space::MD)
            .child(div().w(px(96.)).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(space::MD)
                    .child(div().flex_1().min_w_0().child(bar))
                    .child(
                        div()
                            .id("version-download-amount")
                            .reads(amount.clone())
                            .flex_none()
                            .text_detail()
                            .text_color(p.mute)
                            .child(amount)
                            .test_support(),
                    )
                    .child(
                        Button::quiet("version-download-cancel", "Cancel")
                            .disabled(self.asking || self.finishing)
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_download(cx))),
                    ),
            )
            .test_support()
            .into_any_element()
    }
}

impl Render for VersionSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let skeleton = Skeleton::new("version-skeleton").h(px(160.));
        let Some(shown) = self.shown.clone() else {
            return crate::all_settings::scoped(
                Section::new("version", "Version"),
                self.scope.get(),
                cx,
            )
            .child(awaiting("version-awaiting", true, skeleton, div()))
            .into_any_element();
        };
        let this_build = changing("version-build", shown.build_line(), |text| {
            div()
                .id("version-build-text")
                .reads(text.clone())
                .child(text)
                .test_support()
                .into_any_element()
        })
        .into_any_element();
        // The state fades when it changes.
        let line = SharedString::from(shown.state_line());
        let state = changing("version-state", shown.state_line(), move |_| {
            div()
                .id("version-state-text")
                .reads(line.clone())
                .child(line)
                .test_support()
                .into_any_element()
        })
        .into_any_element();
        // One message at a time, the most recent cause first.
        let message = shown
            .refused
            .clone()
            .or(shown.download_failed.clone())
            .or(shown.failed.clone())
            .map(SharedString::from);
        let busy = self.asking || shown.downloading.is_some();
        let mut actions = div().flex().gap(space::SM).pt(space::MD);
        if shown.staged.is_some() {
            actions = actions.child(
                Button::primary("version-restart-button", "Restart to update")
                    .disabled(busy || shown.when_idle)
                    .on_click(cx.listener(|this, _, _, cx| this.restart(cx))),
            );
        } else if shown.latest.is_some() {
            actions = actions.child(
                Button::primary("version-download", "Download")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.download(cx))),
            );
        }
        actions = actions.child(
            Button::secondary("version-check-now", "Check now")
                .disabled(busy || shown.checking)
                .on_click(cx.listener(|this, _, _, cx| this.check_now(cx))),
        );
        let channel = self.channel_choice(&shown, cx);
        const CHECKS: [(&str, &str); 3] = [
            ("automatically", "Check only"),
            ("install", "Install when idle"),
            ("never", "Never"),
        ];
        let chosen = match (shown.install, shown.automatically) {
            (true, _) => 1,
            (false, true) => 0,
            (false, false) => 2,
        };
        let check = Segmented::new("version-check", "Updates", CHECKS, chosen)
            .disabled(self.asking)
            .on_choose({
                let this = cx.entity().downgrade();
                move |index, _, cx| {
                    this.update(cx, |this, cx| this.set_check(CHECKS[index].0, cx))
                        .ok();
                }
            });
        let card = div()
            .id("version-card")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(radius::CARD)
            .bg(p.card)
            .border_1()
            .border_color(p.card)
            .child(Self::line("version-this", "This build", this_build, cx))
            .child(div().pt(space::SM).child(Self::line(
                "version-channel-line",
                "Channel",
                channel,
                cx,
            )))
            .child(
                div()
                    .pt(space::SM)
                    .child(Self::line("version-latest", "Update", state, cx)),
            )
            .child(
                presence(
                    "version-download-line",
                    shown.downloading.is_some() || self.finishing,
                    self.download_row(p, cx),
                )
                .space(space::SM),
            )
            .child(
                presence_of(
                    "version-whats-new-line",
                    self.whats_new
                        .clone()
                        .map(|since| SharedString::from(format!("Since {since}"))),
                    {
                        let this = cx.entity().downgrade();
                        move |since| {
                            // A quiet link: it reads as text, its ink fades to the accent.
                            let link = div()
                                .id("version-whats-new-open")
                                .aria_label(since.clone())
                                .cursor_pointer()
                                .child(since)
                                .presses(move |_, window, cx| {
                                    this.update(cx, |this, cx| this.open_whats_new(window, cx))
                                        .ok();
                                });
                            let link = hoverable(link, move |d, t| {
                                d.text_color(mix(p.mute, p.acc_ink(), t))
                            });
                            Self::line_in(
                                p,
                                "version-whats-new",
                                "What's new",
                                link.into_any_element(),
                            )
                        }
                    },
                )
                .space(space::SM),
            )
            .child(
                presence_of("version-message-line", message, move |why| {
                    div()
                        .id("version-message")
                        .reads(why.clone())
                        .text_detail()
                        .text_color(p.fail)
                        .child(why)
                        .test_support()
                        .into_any_element()
                })
                .space(space::SM),
            )
            .child(div().pt(space::MD).child(check))
            .child(actions)
            .test_support();
        crate::all_settings::scoped(Section::new("version", "Version"), self.scope.get(), cx)
            .child(awaiting("version-awaiting", false, skeleton, card))
            .into_any_element()
    }
}

impl VersionSection {
    /// How many downloads the section has seen: a download's ring and bar are its own.
    pub fn downloads(&self) -> u32 {
        self.downloads
    }

    /// A download is done: its bar is full and about to fold away.
    pub fn finishing(&self) -> bool {
        self.finishing
    }

    /// The top bar's panel (#1574): the build, the state's line, the action the state offers, and
    /// the ways on (What's new, Version settings). Each action unfolds and folds away with its
    /// state, the state's line cross-fades, the download's bar fills; a button's hover and press
    /// are the kit's; the What's new row's dot and Dismiss fold away sideways and fade once it is
    /// seen. `close` shuts the popover as the user goes somewhere from it.
    pub(crate) fn panel(
        &mut self,
        news: Option<News>,
        close: Close,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let Some(shown) = self.shown.clone() else {
            return div().into_any_element();
        };
        let busy = self.asking || shown.downloading.is_some();
        let build = SharedString::from(match &shown.commit {
            Some(commit) => format!("{} · {commit}", shown.build_channel),
            None => shown.build_channel.clone(),
        });
        let title = SharedString::from(format!("Flottille {}", shown.version));
        let state = changing("update-state", shown.state_line(), |line| {
            div()
                .id("update-state-text")
                .reads(line.clone())
                .child(line)
                .test_support()
                .into_any_element()
        });
        let message = shown
            .refused
            .clone()
            .or(shown.download_failed.clone())
            .or(shown.failed.clone())
            .map(SharedString::from);
        let downloadable = shown.staged.is_none()
            && shown.latest.is_some()
            && shown.downloading.is_none()
            && !self.finishing;
        let nothing_waits =
            shown.staged.is_none() && shown.latest.is_none() && shown.downloading.is_none();
        let unread = news.as_ref().is_some_and(|news| news.unread);
        let mark = self.news_mark(unread, window, cx);
        let (to_news, to_settings) = (cx.entity().downgrade(), cx.entity().downgrade());
        let to_dismiss = cx.entity().downgrade();
        // The restart's confirmation is a dialog, which the panel's backdrop would be over.
        let restart = |close: &Close, this: &WeakEntity<Self>| {
            let (close, this) = (close.clone(), this.clone());
            move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut gpui_kit::App| {
                close(window, cx);
                this.update(cx, |this, cx| this.restart(cx)).ok();
            }
        };
        let (restart_to, restart_now) = (restart(&close, &to_news), restart(&close, &to_settings));
        let (close_news, close_settings) = (close.clone(), close);
        div()
            .id("update-panel")
            .w(px(288.))
            .p(space::MD)
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("update-title")
                            .reads(title.clone())
                            .ui_text()
                            .medium()
                            .text_color(p.text)
                            .child(title)
                            .test_support(),
                    )
                    .child(
                        div()
                            .id("update-build")
                            .reads(build.clone())
                            .mono_small()
                            .text_color(p.mute)
                            .child(build)
                            .test_support(),
                    ),
            )
            .child(
                div()
                    .mt(space::SM)
                    .ui_text()
                    .text_color(p.text)
                    .child(state),
            )
            .child(
                presence(
                    "update-download-line",
                    downloadable,
                    Button::primary("update-download", "Download")
                        .full_width()
                        .disabled(self.asking)
                        .on_click(cx.listener(|this, _, _, cx| this.download(cx))),
                )
                .space(space::SM),
            )
            .child(
                presence(
                    "update-progress-line",
                    shown.downloading.is_some() || self.finishing,
                    self.panel_progress(p, cx),
                )
                .space(space::SM),
            )
            .child(
                presence(
                    "update-restart-line",
                    shown.staged.is_some() && !shown.when_idle,
                    Button::primary("update-restart", "Restart to update")
                        .full_width()
                        .disabled(busy)
                        .on_click(restart_to),
                )
                .space(space::SM),
            )
            .child(
                presence(
                    "update-restart-now-line",
                    shown.when_idle,
                    Button::secondary("update-restart-now", "Restart now")
                        .full_width()
                        .disabled(self.asking)
                        .on_click(restart_now),
                )
                .space(space::SM),
            )
            .child(
                presence(
                    "update-check-line",
                    nothing_waits,
                    Button::secondary("update-check", "Check again")
                        .full_width()
                        .disabled(busy || shown.checking)
                        .on_click(cx.listener(|this, _, _, cx| this.check_now(cx))),
                )
                .space(space::SM),
            )
            .child(
                presence_of("update-message-line", message, move |why| {
                    div()
                        .id("update-message")
                        .reads(why.clone())
                        .text_detail()
                        .text_color(p.fail)
                        .child(why)
                        .test_support()
                        .into_any_element()
                })
                .space(space::SM),
            )
            // The ways on, under a line.
            .child(
                div()
                    .mt(space::SM)
                    .flex()
                    .flex_col()
                    .pt(space::SM)
                    .border_t_1()
                    .border_color(p.line)
                    .child(presence_of(
                        "update-whats-new-line",
                        news.map(|news| news.line),
                        move |line| {
                            // Its own space under it, which folds away with it.
                            div()
                                .flex()
                                .items_center()
                                .gap(space::SM)
                                .pb(space::SM)
                                .child(
                                    div().flex_1().min_w_0().child(
                                        Button::quiet("update-whats-new", line)
                                            .full_width()
                                            .on_click(move |_, window, cx| {
                                                close_news(window, cx);
                                                to_news
                                                    .update(cx, |this, cx| {
                                                        this.open_whats_new(window, cx)
                                                    })
                                                    .ok();
                                            }),
                                    ),
                                )
                                // The dot says it was not opened yet, Dismiss records it without
                                // opening it; both leave together, sideways.
                                .children((mark > 0.0).then(|| {
                                    let gap = f32::from(space::SM);
                                    div()
                                        .id("update-whats-new-mark")
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .gap(space::SM)
                                        .ml(px(-gap * (1.0 - mark)))
                                        .when(mark < 1.0, |d| {
                                            d.w(px(MARK_WIDTH * mark))
                                                .overflow_hidden()
                                                .opacity(mark)
                                        })
                                        .child(
                                            div()
                                                .id("update-whats-new-dot")
                                                .flex_none()
                                                .child(Badge::dot(DotKind::Ink))
                                                .test_support(),
                                        )
                                        .child(
                                            Button::icon(
                                                "update-whats-new-dismiss",
                                                Icon::Close,
                                                "Dismiss",
                                            )
                                            .disabled(!unread)
                                            .on_click(
                                                move |_, _, cx| {
                                                    to_dismiss
                                                        .update(cx, |this, cx| {
                                                            this.dismiss_whats_new(cx)
                                                        })
                                                        .ok();
                                                },
                                            ),
                                        )
                                        .test_support()
                                }))
                                .into_any_element()
                        },
                    ))
                    .child(
                        Button::quiet("update-settings", "Version settings")
                            .full_width()
                            .on_click(move |_, window, cx| {
                                close_settings(window, cx);
                                to_settings
                                    .update(cx, |this, cx| this.open_settings(window, cx))
                                    .ok();
                            }),
                    ),
            )
            .into_any_element()
    }

    /// The panel's download: its bar, the amount received and Cancel. Drawn from the download
    /// last shown, so that it keeps its content while it folds away.
    fn panel_progress(&self, p: gpui_design_system::Palette, cx: &mut Context<Self>) -> AnyElement {
        let Some((bar, amount)) = self.download_bar("update-bar") else {
            return div().into_any_element();
        };
        div()
            .id("update-progress")
            .flex()
            .flex_col()
            .gap(space::XS)
            .child(bar)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(
                        div()
                            .id("update-amount")
                            .reads(amount.clone())
                            .flex_1()
                            .min_w_0()
                            .text_detail()
                            .text_color(p.mute)
                            .child(amount)
                            .test_support(),
                    )
                    .child(
                        Button::quiet("update-cancel", "Cancel")
                            .disabled(self.asking || self.finishing)
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_download(cx))),
                    ),
            )
            .test_support()
            .into_any_element()
    }

    /// How far the What's new row's dot and Dismiss are unfolded now (0 to 1), moving toward
    /// `unread` over `PANEL`.
    fn news_mark(&mut self, unread: bool, window: &mut Window, cx: &mut Context<Self>) -> f32 {
        let target = if unread { 1.0 } else { 0.0 };
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let mark = self.news_mark.get_or_insert(Motion::settled(target));
        if mark.target() != target {
            mark.animate(target, PANEL, now, reduce);
        }
        if mark.is_running(now) {
            window.request_animation_frame();
        } else {
            mark.settle(now);
        }
        mark.value(now)
    }

    /// Settings, General, Version.
    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| {
                shell.open_settings_at(crate::settings::Reveal::Version, window, cx)
            })
            .ok();
    }
}
