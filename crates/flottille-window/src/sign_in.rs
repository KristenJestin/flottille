//! Signing the agents and the forge programs in, in Settings, Agents (#1185, `docs/agents.md`,
//! "Signing in"): each program's row says whether it is signed in, as the daemon read its own
//! status (`signin.list`), and offers its own sign-in, run by the daemon of the machine shown. The
//! dialog shows what the user needs (the address, opened with this machine's handler, and the
//! one-time code with a copy button, or a hidden field for a code the browser shows) while the
//! user finishes in their browser; it closes when the daemon says how it ended. Sign out is asked
//! once. A program that signs in only in a terminal says the line to type there.
//!
//! The window keeps nothing of a sign-in: the address and the code live in the dialog while it is
//! open, the pasted code leaves the field as it is sent, and none is ever written anywhere.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui_design_system::{
    Button, Confirm, Field, Icon, ListCard, ListRow, Listing, Modal, Section, Skeleton, Toast,
    awaiting, changing, hoverable, icon, palette, presence, presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Task, TestSupportExt as _, Window, div, px,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::actions::{Command, Login, PastedCode};
use crate::commands::{boxed, perform_later, problem_line, spaced};
use crate::design::Scale as _;
use crate::modals::Modals;
use crate::providers::Providers;
use crate::sentences::say;

/// The id of the sign-in's dialog, the one the window's host holds.
pub const MODAL: &str = "sign-in-modal";

/// What the section says under its title.
pub const SENTENCE: &str = "The command lines your projects' forges and trackers use. Each signs \
                            in with its own login, on this machine.";

/// What the dialog says under its title.
pub const DIALOG_SENTENCE: &str = "Finish in your browser, on any device. Flottille never sees your \
                                   password and keeps nothing the program prints.";

/// What the dialog says when the program shows a code and none could be read from what it printed.
pub const NO_CODE_SENTENCE: &str = "Finish in your browser with the code the program shows.";

/// What the field of a pasted code says under it.
pub const PASTED_HINT: &str = "If your browser shows a code, paste it here: it goes to the program \
                               once and is kept nowhere.";

/// How often the dialog looks whether what the user does outside the window is done.
const LOOKS_EVERY: Duration = Duration::from_secs(5);

/// The row of `program` in what `signin.list` answered: an older daemon answers the whole list
/// whatever the program asked.
fn row_of(answer: &Value, program: &str) -> Option<SignInRow> {
    answer["programs"]
        .as_array()?
        .iter()
        .map(SignInRow::of)
        .find(|row| row.program == program)
}

/// A program as `signin.list` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct SignInRow {
    pub program: String,
    pub title: String,
    pub agent: bool,
    pub host: Option<String>,
    pub found: bool,
    pub version: Option<String>,
    /// What its own status says; `None` when it could not say.
    pub signed_in: Option<bool>,
    pub account: Option<String>,
    pub can_sign_in: bool,
    /// The line to type in a terminal when it cannot sign in from here.
    pub line: Option<String>,
    pub running: bool,
    /// Its check runs: the row says so, and offers nothing, until the daemon says the result.
    pub checking: bool,
    /// Why its check could not be made (#1315): the command line's first error line, masked, or
    /// `no answer in N s`. A program that could not be checked is not a program that is not signed
    /// in: it is never offered a sign-in.
    pub problem: Option<String>,
    /// The window's own request for the check failed, so no command line ever said anything:
    /// `problem` says why the window could not ask, not what a program answered.
    pub unreached: bool,
    /// The bots and the projects that need it, by their names.
    pub needed_by: Vec<String>,
}

impl SignInRow {
    pub fn of(value: &Value) -> SignInRow {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        let needs = &value["needed_by"];
        let of = |list: &Value| list.as_array().cloned().unwrap_or_default();
        let bots = of(&needs["bots"])
            .into_iter()
            .map(|bot| bot["name"].clone());
        let needed_by = bots.chain(of(&needs["projects"]));
        SignInRow {
            program: text("program").unwrap_or_default(),
            title: text("title").unwrap_or_default(),
            agent: value["kind"] == "agent",
            host: text("host"),
            found: value["found"] == true,
            version: text("version"),
            signed_in: value["signed_in"].as_bool(),
            account: text("account"),
            can_sign_in: value["can_sign_in"] == true,
            line: text("line"),
            running: value["running"] == true,
            checking: value["checking"] == true,
            problem: text("problem"),
            unreached: false,
            needed_by: needed_by
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect(),
        }
    }

    /// Its state, once: signing in, checking, not installed, signed in (as whom), not signed in,
    /// or could not be checked.
    pub fn said(&self) -> String {
        if self.running && self.found {
            return "Signing in…".into();
        }
        // Never a guessed state while its check runs: not the last result as if it were fresh.
        if self.checking {
            return "Checking…".into();
        }
        if !self.found {
            return "Not installed".into();
        }
        match (self.signed_in, &self.account, &self.problem) {
            (Some(true), Some(account), _) => format!("Signed in as {account}"),
            (Some(true), None, _) => "Signed in".into(),
            (Some(false), ..) => "Not signed in".into(),
            (None, _, Some(problem)) if problem.starts_with("no answer in") => {
                format!("Could not check: {problem}")
            }
            (None, _, Some(_)) if self.unreached => {
                "Could not check: Flottille is not answering".into()
            }
            (None, _, Some(_)) => format!("Could not check: {} failed", self.program),
            (None, _, None) => format!("{} did not say whether it is signed in", self.program),
        }
    }

    /// Whether the line to type in a terminal is shown: only for a program known not to be signed
    /// in, never while it checks nor when its check could not be made.
    fn shows_line(&self) -> bool {
        self.found && self.signed_in != Some(true) && !self.checking && self.problem.is_none()
    }

    /// The window's own request for this row's check failed: the daemon never said anything.
    fn failed(&mut self, why: String) {
        self.checking = false;
        self.signed_in = None;
        self.problem = Some(why);
        self.unreached = true;
    }

    /// Its check got no answer in time.
    pub(crate) fn is_late(&self) -> bool {
        let problem = self.problem.as_deref();
        problem.is_some_and(|problem| problem.starts_with("no answer in"))
    }

    /// What the command line said of the failure, under the row: none for a check that got no
    /// answer, which the state says whole.
    pub(crate) fn reason(&self) -> Option<&str> {
        self.problem
            .as_deref()
            .filter(|_| !self.is_late())
            .filter(|_| !self.checking && self.signed_in.is_none())
    }

    pub(crate) fn offers_sign_in(&self) -> bool {
        self.found
            && self.can_sign_in
            && self.signed_in != Some(true)
            && self.problem.is_none()
            && !self.running
            && !self.checking
    }

    fn offers_sign_out(&self) -> bool {
        self.found && self.signed_in == Some(true) && !self.running && !self.checking
    }
}

/// What the dialog is opened for: whose sign-in, and how the window names it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub login: Login,
    /// The dialog's title.
    pub title: String,
    /// Its name in what is said of it once it ended.
    pub called: String,
    /// The line that signs it in in a terminal, for one that cannot be signed in from here.
    pub line: Option<String>,
    /// The page that says how to install its program, while it is not there.
    pub install: Option<&'static str>,
    /// What it takes to use it, said while it is set up.
    pub needs: Option<&'static str>,
    /// Another account of its program that is signed in: the browser may still be on it.
    pub other: Option<String>,
}

/// Where a sign-in is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Step {
    /// Its program is not there yet: the user installs it.
    Install,
    /// The user signs in in a terminal.
    Terminal,
    /// Its program runs its own sign-in, which the user finishes in their browser.
    #[default]
    Browser,
}

/// A sign-in the dialog shows: what the daemon answered of it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Flow {
    asked: Asked,
    step: Step,
    /// The user asked whether it is done, and what the answer was: not yet.
    looking: bool,
    not_yet: bool,
    address: Option<String>,
    code: Option<String>,
    asks_code: bool,
    /// The program shows a one-time code (a device flow).
    shows_code: bool,
    /// The daemon answered the start.
    started: bool,
    /// The pasted code was sent.
    sent: bool,
}

pub struct SignInSection {
    shell: crate::commands::ShellOf,
    modals: Entity<Modals>,
    /// The programs as last listed; `None` until the daemon said.
    listed: Option<Vec<SignInRow>>,
    /// The forges' rows as drawn: a row arrives, leaves and moves animated.
    rows: Listing<SignInRow>,
    problem: Option<SharedString>,
    /// The sign-in the dialog shows, while it is open.
    flow: Option<Flow>,
    /// The last one shown, kept while the dialog fades away.
    shown: Flow,
    /// The field of a pasted code, made when the dialog first opens, masked.
    pasted: Option<Entity<InputState>>,
    /// The one whose sign-out is asked.
    confirming: Option<Login>,
    /// How it is named, kept while the confirmation fades away.
    asked: String,
    /// The ones signed out, by the name each was asked by, for what its answer says.
    leaving: HashMap<Login, String>,
    /// The ones a request is out for: their buttons wait for the daemon.
    pending: HashSet<Login>,
    /// Looks again while the user is in a terminal, or installs a program.
    looks: Task<()>,
    /// The programs whose check is asked and not answered: a list read again meanwhile does not
    /// ask it twice.
    checks: HashSet<String>,
    /// What all machines have to do with its section, given by the Settings page that shows it.
    pub(crate) scope: crate::all_settings::ScopeSlot,
}

impl SignInSection {
    pub fn new(shell: crate::commands::ShellOf, modals: Entity<Modals>) -> Self {
        Self {
            scope: Default::default(),
            shell,
            modals,
            listed: None,
            rows: Listing::default(),
            problem: None,
            flow: None,
            shown: Flow::default(),
            pasted: None,
            confirming: None,
            asked: String::new(),
            leaving: HashMap::new(),
            pending: HashSet::new(),
            looks: Task::ready(()),
            checks: HashSet::new(),
        }
    }

    /// The programs as last listed.
    pub fn programs(&self) -> Option<&[SignInRow]> {
        self.listed.as_deref()
    }

    pub fn row(&self, program: &str) -> Option<&SignInRow> {
        self.listed
            .iter()
            .flatten()
            .find(|row| row.program == program)
    }

    /// Why the programs could not be listed.
    pub fn problem(&self) -> Option<SharedString> {
        self.problem.clone()
    }

    pub fn is_open(&self) -> bool {
        self.flow.is_some()
    }

    pub fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        self.flow
            .as_ref()
            .filter(|flow| flow.asks_code)
            .and(self.pasted.as_ref())
            .map(|field| field.read(cx).focus_handle(cx))
    }

    /// Asks the daemon for the rows: each says it is being checked, and its check is asked as the
    /// rows arrive (`listed`).
    pub fn read(&self, cx: &mut Context<Self>) {
        perform_later(&self.shell, Command::SignIns, cx);
    }

    /// Checks one program again: its row says so at once and its buttons wait.
    pub fn check(&mut self, program: &str, cx: &mut Context<Self>) {
        if let Some(row) = self
            .listed
            .iter_mut()
            .flatten()
            .find(|row| row.program == program)
        {
            row.checking = true;
        }
        self.checks.insert(program.to_owned());
        perform_later(&self.shell, Command::SignInCheck(program.to_owned()), cx);
        cx.notify();
    }

    /// The daemon's rows, in the daemon's fixed order; the check of each that has not been made is
    /// asked, one by one, each answered by its own result (`checked`).
    pub fn listed(&mut self, listed: Result<Value, String>, cx: &mut Context<Self>) {
        match listed {
            Ok(listed) => {
                self.problem = None;
                let rows: Vec<SignInRow> = listed["programs"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(SignInRow::of)
                    .collect();
                for row in rows.iter().filter(|row| row.checking) {
                    if self.checks.insert(row.program.clone()) {
                        perform_later(&self.shell, Command::SignInCheck(row.program.clone()), cx);
                    }
                }
                if self.listed.as_ref() != Some(&rows) {
                    self.listed = Some(rows);
                }
            }
            Err(why) => self.problem = Some(why.into()),
        }
        cx.notify();
    }

    /// One program's result replaces its row where it stands: the others keep their places. A check
    /// the daemon could not answer is that row's reason, not a sign-in to offer.
    pub fn checked(
        &mut self,
        program: &str,
        answer: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        self.checks.remove(program);
        let Some(row) = self
            .listed
            .iter_mut()
            .flatten()
            .find(|row| row.program == program)
        else {
            return;
        };
        match answer {
            Ok(answer) => {
                if let Some(checked) = row_of(&answer, program) {
                    *row = checked;
                }
            }
            Err(why) => row.failed(why),
        }
        self.looked_at(program, cx);
        cx.notify();
    }

    fn field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if self.pasted.is_none() {
            self.pasted = Some(cx.new(|cx| {
                let mut field = InputState::new(window, cx).masked(true);
                gpui_design_system::follow_theme(&mut field, cx);
                field
            }));
        }
        self.pasted.clone().expect("made above")
    }

    /// The pasted code leaves the field as soon as it is sent, or the dialog closed.
    fn clear_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = &self.pasted {
            field.update(cx, |f, cx| f.set_value("", window, cx));
        }
    }

    /// "Sign in": the daemon starts the program's own sign-in; the dialog opens at once and
    /// shows what the program says as soon as the daemon answers.
    pub fn start(&mut self, program: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.row(program) else {
            return;
        };
        let asked = Asked {
            login: Login::first(program),
            title: format!("Sign {} in", row.title),
            called: program.to_owned(),
            ..Asked::default()
        };
        self.open(asked, window, cx);
    }

    /// Opens the dialog on what `asked` says, at the step its program is at.
    pub fn open(&mut self, asked: Asked, window: &mut Window, cx: &mut Context<Self>) {
        self.field(window, cx);
        self.clear_field(window, cx);
        self.go_to(asked, cx);
        self.modals.update(cx, |modals, cx| modals.open(MODAL, cx));
    }

    fn go_to(&mut self, asked: Asked, cx: &mut Context<Self>) {
        let in_terminal = |row: &SignInRow| row.found && !row.can_sign_in;
        let step = match asked.install {
            Some(_) => Step::Install,
            None if self.row(&asked.login.program).is_some_and(in_terminal) => Step::Terminal,
            None => Step::Browser,
        };
        match step {
            Step::Browser => {
                self.looks = Task::ready(());
                self.pending.insert(asked.login.clone());
                perform_later(&self.shell, Command::SignInStart(asked.login.clone()), cx);
            }
            _ => self.look_now_and_then(cx),
        }
        let flow = Flow {
            asked,
            step,
            ..Flow::default()
        };
        self.shown = flow.clone();
        self.flow = Some(flow);
        cx.notify();
    }

    /// Looks whether the user is done outside the window, until they are or the dialog closes.
    fn look_now_and_then(&mut self, cx: &mut Context<Self>) {
        self.looks = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOKS_EVERY).await;
                if this.update(cx, |this, cx| this.look(cx)).is_err() {
                    break;
                }
            }
        });
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(flow) = &self.flow else { return };
        let login = &flow.asked.login;
        // Whether an added account is signed in is what the list of the programs says.
        let command = match (flow.step, &login.account) {
            (Step::Browser, _) => return,
            (Step::Terminal, Some(_)) => Command::ReadProviders,
            _ => Command::SignInCheck(login.program.clone()),
        };
        perform_later(&self.shell, command, cx);
    }

    /// "Check now": the same, and it says so when it is not done.
    fn check_now(&mut self, cx: &mut Context<Self>) {
        if let Some(flow) = &mut self.flow {
            flow.looking = true;
            flow.not_yet = false;
            self.shown = flow.clone();
        }
        self.look(cx);
        cx.notify();
    }

    /// `program` was looked at: a sign-in that waited for the user outside the window goes on.
    fn looked_at(&mut self, program: &str, cx: &mut Context<Self>) {
        let Some(flow) = &self.flow else { return };
        let login = &flow.asked.login;
        let Some(row) = self.row(program).filter(|_| login.program == program) else {
            return;
        };
        let signed_in = row.signed_in == Some(true) && login.account.is_none();
        match flow.step {
            Step::Install if row.found => {
                let asked = Asked {
                    install: None,
                    ..flow.asked.clone()
                };
                perform_later(&self.shell, Command::ReadProviders, cx);
                match signed_in {
                    true => self.done(cx),
                    false => self.go_to(asked, cx),
                }
            }
            Step::Terminal if signed_in => self.done(cx),
            Step::Terminal if login.account.is_some() => {}
            _ => self.still_waits(cx),
        }
    }

    /// The programs were listed: one of their accounts may be signed in since.
    pub fn accounts_listed(&mut self, providers: &Providers, cx: &mut Context<Self>) {
        let Some(flow) = self.flow.as_ref().filter(|f| f.step == Step::Terminal) else {
            return;
        };
        let Some(name) = &flow.asked.login.account else {
            return;
        };
        let provider = providers.get(&flow.asked.login.program);
        let mut accounts = provider
            .iter()
            .flat_map(|one| one.accounts.iter().flatten());
        match accounts.any(|account| account.name == *name && account.signed_in) {
            true => self.done(cx),
            false => self.still_waits(cx),
        }
    }

    fn still_waits(&mut self, cx: &mut Context<Self>) {
        if let Some(flow) = self.flow.as_mut().filter(|flow| flow.looking) {
            flow.looking = false;
            flow.not_yet = true;
            self.shown = flow.clone();
            cx.notify();
        }
    }

    /// The user signed in outside the window: the dialog closes.
    fn done(&mut self, cx: &mut Context<Self>) {
        self.looks = Task::ready(());
        if let Some(flow) = self.flow.take() {
            perform_later(&self.shell, Command::ReadProviders, cx);
            toast(signed_in(&flow.asked.called), cx);
        }
        cx.notify();
    }

    /// The daemon's answer to a start: what the user needs, or why it did not start.
    pub fn started(
        &mut self,
        login: &Login,
        answer: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        self.pending.remove(login);
        let flow = self.flow.as_mut();
        let Some(flow) = flow.filter(|flow| flow.asked.login == *login) else {
            cx.notify();
            return;
        };
        match answer {
            Ok(answer) => {
                flow.started = true;
                flow.address = answer["address"].as_str().map(str::to_owned);
                flow.code = answer["code"].as_str().map(str::to_owned);
                flow.asks_code = answer["asks_code"] == true;
                flow.shows_code = answer["shows_code"] == true;
                self.shown = flow.clone();
            }
            Err(why) => {
                let called = flow.asked.called.clone();
                // A machine of before signs no added account in from here: its line is left.
                if flow.asked.line.is_some() && login.account.is_some() {
                    flow.step = Step::Terminal;
                    self.shown = flow.clone();
                    self.look_now_and_then(cx);
                } else {
                    self.flow = None;
                }
                toast(
                    Toast::failure(format!("{called} could not start its sign-in")).detail(why),
                    cx,
                );
            }
        }
        self.read_again(login, cx);
        cx.notify();
    }

    /// What is known of `login` is read again: an added account is told with its program's others.
    fn read_again(&mut self, login: &Login, cx: &mut Context<Self>) {
        match login.account {
            Some(_) => perform_later(&self.shell, Command::ReadProviders, cx),
            None => self.check(&login.program, cx),
        }
    }

    /// The daemon said that a program's sign-in moved (`signin.changed`): the list is read again,
    /// and the dialog of that program closes once it ended, saying how.
    pub fn changed(
        &mut self,
        login: &Login,
        state: &str,
        why: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.read_again(login, cx);
        if self.row(&login.program).is_some_and(|row| row.agent) && login.account.is_none() {
            perform_later(&self.shell, Command::ReadProviders, cx);
        }
        if !matches!(state, "signed_in" | "failed" | "cancelled") {
            return;
        }
        let of = |flow: &mut Flow| flow.asked.login == *login;
        if let Some(flow) = self.flow.take_if(of) {
            let called = flow.asked.called;
            match state {
                "signed_in" => toast(signed_in(&called), cx),
                "failed" => toast(
                    Toast::failure(format!("{called} is not signed in"))
                        .detail(why.unwrap_or_default()),
                    cx,
                ),
                _ => {}
            }
        }
        cx.notify();
    }

    /// "Send code": the pasted code goes to the daemon once, and leaves the field.
    fn send_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = self
            .flow
            .as_mut()
            .filter(|flow| flow.asks_code && !flow.sent)
        else {
            return;
        };
        let Some(field) = self.pasted.clone() else {
            return;
        };
        let code = field.read(cx).value().trim().to_owned();
        if code.is_empty() {
            return;
        }
        flow.sent = true;
        self.shown = flow.clone();
        let login = flow.asked.login.clone();
        self.clear_field(window, cx);
        perform_later(
            &self.shell,
            Command::SignInCode(login, PastedCode::from(code)),
            cx,
        );
        cx.notify();
    }

    /// The dialog closed by Cancel, Escape or its scrim: a sign-in that runs is stopped.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.looks = Task::ready(());
        if let Some(flow) = self.flow.take().filter(|flow| flow.step == Step::Browser) {
            perform_later(&self.shell, Command::SignInCancel(flow.asked.login), cx);
        }
        self.clear_field(window, cx);
        cx.notify();
    }

    /// What the daemon answered to a code, a cancel or a sign-out: a refusal is a toast.
    pub fn answered(
        &mut self,
        login: &Login,
        what: &str,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.pending.remove(login);
        let left = self.leaving.remove(login);
        let called = left.unwrap_or_else(|| login.program.clone());
        match (what, refused) {
            ("sign_out", Some(why)) => toast(
                Toast::failure(format!("{called} was not signed out")).detail(why),
                cx,
            ),
            ("code", Some(why)) => {
                let mut called = called;
                let flow = self.flow.as_mut();
                if let Some(flow) = flow.filter(|flow| flow.asked.login == *login) {
                    flow.sent = false;
                    called = flow.asked.called.clone();
                }
                toast(
                    Toast::failure(format!("The code did not reach {called}")).detail(why),
                    cx,
                )
            }
            _ => {}
        }
        self.read_again(login, cx);
        cx.notify();
    }

    /// Asks whether to sign `login` out, by the name `called`.
    pub fn sign_out(&mut self, login: Login, called: String, cx: &mut Context<Self>) {
        self.asked = called;
        self.confirming = Some(login);
        cx.notify();
    }

    fn confirmed(&mut self, cx: &mut Context<Self>) {
        if let Some(login) = self.confirming.take() {
            self.pending.insert(login.clone());
            self.leaving.insert(login.clone(), self.asked.clone());
            perform_later(&self.shell, Command::SignOut(login), cx);
        }
        cx.notify();
    }

    /// Whether a request for `login` is out: its buttons wait for the daemon.
    pub fn is_pending(&self, login: &Login) -> bool {
        self.pending.contains(login)
    }

    /// What a row offers: its state, said once (its ink and text cross-fade when it changes),
    /// the line to type when it signs in only in a terminal, and its buttons. `line` is false
    /// where the row already says that line (a provider's own sign-in block), `again` where it has a
    /// Check again of its own (a provider that has a start check). Made with the
    /// section read, `this` its entity: what draws it writes nothing of it, as a provider's row
    /// of Settings draws it (#2019).
    pub fn controls(
        &self,
        this: &Entity<Self>,
        program: &str,
        line: bool,
        again: bool,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let p = palette(cx);
        let Some(row) = self.row(program).cloned() else {
            return div().into_any_element();
        };
        let said = row.said();
        let ink = match row.signed_in {
            _ if row.checking => p.mute,
            Some(true) if row.found => p.ok,
            _ if !row.found => p.faint,
            _ => p.mute,
        };
        let state_id = format!("sign-in-state-{program}");
        let state = changing(format!("{state_id}-text"), said, move |said| {
            div()
                .id(ElementId::Name(state_id.into()))
                .reads(said.clone())
                .text_detail()
                .text_color(ink)
                .child(said)
                .test_support()
                .into_any_element()
        });
        let pending = self.is_pending(&Login::first(program));
        let buttons = div()
            .flex()
            .items_center()
            .gap(space::SM)
            .child(presence(
                format!("sign-in-{program}-block"),
                row.offers_sign_in(),
                Button::secondary(
                    ElementId::Name(format!("sign-in-{program}").into()),
                    "Sign in",
                )
                .disabled(pending)
                .on_click({
                    let program = program.to_owned();
                    window.listener_for(this, move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start(&program, window, cx)
                    })
                }),
            ))
            .child(presence(
                format!("sign-out-{program}-block"),
                row.offers_sign_out(),
                Button::quiet(
                    ElementId::Name(format!("sign-out-{program}").into()),
                    "Sign out",
                )
                .disabled(pending)
                .on_click({
                    let program = program.to_owned();
                    window.listener_for(this, move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.sign_out(Login::first(&program), program.clone(), cx)
                    })
                }),
            ))
            .child(presence(
                format!("sign-in-check-{program}-block"),
                row.found && again,
                Button::quiet(
                    ElementId::Name(format!("sign-in-check-{program}").into()),
                    "Check again",
                )
                .disabled(row.checking)
                .on_click({
                    let program = program.to_owned();
                    window.listener_for(this, move |this, _, _, cx| {
                        cx.stop_propagation();
                        if this.row(&program).is_some_and(|row| !row.checking) {
                            this.check(&program, cx)
                        }
                    })
                }),
            ));
        // A skeleton under the state while its check runs (rule 11: a part that waits for a slow
        // read): it pulses, and fades out when the result comes; the state keeps saying Checking….
        let checking = awaiting(
            format!("sign-in-checking-{program}"),
            row.checking,
            div().pt(space::SM).child(
                Skeleton::new(format!("sign-in-checking-{program}-skeleton"))
                    .w(px(64.))
                    .h(px(6.)),
            ),
            div(),
        );
        // What the command line said when its check could not be made, under the state.
        let reason = presence_of(
            format!("sign-in-reason-{program}-block"),
            row.reason().map(|why| SharedString::from(why.to_owned())),
            {
                let id = format!("sign-in-reason-{program}");
                move |why| crate::programs::command_row(id, why, p)
            },
        )
        .space(space::SM);
        let typed = presence_of(
            format!("sign-in-line-{program}-block"),
            row.line
                .clone()
                .filter(|_| line && row.shows_line())
                .map(SharedString::from),
            {
                let id = format!("sign-in-line-{program}");
                move |line| crate::programs::command_row(id, line, p)
            },
        )
        .space(space::SM);
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::MD)
                    .child(div().flex_1().min_w_0().child(state))
                    .child(buttons),
            )
            .child(checking)
            .child(reason)
            .child(typed)
            .into_any_element()
    }

    /// The confirmation of a sign-out, for the page that draws these rows itself.
    pub(crate) fn confirmation(this: &Entity<Self>, cx: &mut App) -> Confirm {
        let section = this.read(cx);
        let (program, open) = (section.asked.clone(), section.confirming.is_some());
        Self::confirm(this, program, open, cx)
    }

    /// The confirmation of the sign-out of what is called `program`.
    fn confirm(this: &Entity<Self>, program: String, open: bool, cx: &mut App) -> Confirm {
        let (of, again) = (this, this.downgrade());
        let this = this.downgrade();
        crate::dialogs::confirm_of("sign-out", format!("Sign {program} out?"), open, of, cx)
            .sentence(format!(
                "{program} runs its own sign-out on this machine: what uses it stops working until \
                 it is signed in again."
            ))
            .action("Sign out")
            .on_confirm(move |_, cx| {
                this.update(cx, |this, cx| this.confirmed(cx)).ok();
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

    /// The dialog of a sign-in, drawn by the window's host: open while a sign-in is shown.
    pub fn dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let s = this.read(cx);
        let flow = s.flow.clone().unwrap_or_else(|| s.shown.clone());
        let open = s.flow.is_some();
        let closed = this.downgrade();
        let machine = s.shell.machine().map(str::to_owned);
        let sentence: SharedString = match (flow.step, machine) {
            (Step::Browser, _) => DIALOG_SENTENCE.into(),
            (Step::Install, None) => say!("sign_in.install.here").into(),
            (Step::Install, Some(machine)) => {
                say!("sign_in.install.there", machine = machine).into()
            }
            (Step::Terminal, None) => say!("sign_in.terminal.here").into(),
            (Step::Terminal, Some(machine)) => {
                say!("sign_in.terminal.there", machine = machine).into()
            }
        };
        let modal = crate::dialogs::modal_of(MODAL, flow.asked.title.clone(), open, this, cx)
            .on_close(move |window, cx| {
                closed.update(cx, |this, cx| this.close(window, cx)).ok();
            })
            .sentence(sentence);
        let s = this.read(cx);
        // Made as it opens (`start`): a dialog never opened has nothing to show.
        let Some(field) = s.pasted.clone() else {
            return modal;
        };
        if flow.step != Step::Browser {
            return Self::outside(this, modal, &flow, window, cx);
        }
        let p = palette(cx);
        let shell = s.shell.clone();
        let other = Self::other_line(&flow, cx);
        let address = flow.address.clone().map(SharedString::from);
        let link = presence_of("sign-in-address-block", address, move |address| {
            let opened = address.to_string();
            hoverable(
                div()
                    .id("sign-in-address")
                    // The user's own to open: it may hold the code.
                    .noted(address.clone())
                    .text_interface()
                    .text_color(p.run)
                    .cursor_pointer()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(address)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        if opens(&opened) {
                            shell.update(cx, |shell, _| shell.open_link(&opened)).ok();
                        }
                    }),
                move |link, t| link.bg(p.hover.opacity(t)),
            )
            .into_any_element()
        });
        let code = presence_of(
            "sign-in-code-block",
            flow.code.clone().map(SharedString::from),
            move |code| crate::programs::code_row("sign-in-code".into(), code, p),
        )
        .space(space::MD);
        let no_code = presence(
            "sign-in-no-code-block",
            flow.shows_code && flow.code.is_none() && flow.address.is_some(),
            div()
                .id("sign-in-no-code")
                .reads(NO_CODE_SENTENCE)
                .text_detail()
                .text_color(p.mute)
                .child(NO_CODE_SENTENCE)
                .test_support(),
        )
        .space(space::MD);
        let pasted = presence(
            "sign-in-pasted-block",
            flow.asks_code,
            Field::new(
                "sign-in-pasted-field",
                "Code from your browser",
                boxed("sign-in-pasted", Input::new(&field), cx),
            )
            .hint(PASTED_HINT),
        )
        .space(space::LG);
        let waiting_line = presence(
            "sign-in-waiting-line-block",
            flow.started,
            div()
                .id("sign-in-waiting-line")
                .text_detail()
                .text_color(p.mute)
                .child(if flow.sent {
                    "The code was sent: waiting for the program to say it is signed in."
                } else {
                    "Waiting for you to finish in your browser."
                })
                .test_support(),
        )
        .space(space::MD);
        let body = div()
            .id("sign-in-body")
            .flex()
            .flex_col()
            .child(other)
            .child(awaiting(
                "sign-in-starting",
                !flow.started,
                Skeleton::new("sign-in-skeleton").h(px(48.)),
                div()
                    .flex()
                    .flex_col()
                    .child(link)
                    .child(code)
                    .child(no_code),
            ))
            .child(pasted)
            .child(waiting_line);
        let modal = modal.child(body);
        match flow.asks_code {
            true => modal.action(
                Button::primary("sign-in-send-code", "Send code")
                    .disabled(flow.sent)
                    .on_click(
                        window.listener_for(this, |this, _, window, cx| this.send_code(window, cx)),
                    ),
            ),
            false => modal,
        }
    }

    /// That the browser may still be on another account of the program.
    fn other_line(flow: &Flow, cx: &App) -> impl IntoElement + use<> {
        let p = palette(cx);
        let other = flow.asked.other.as_ref();
        let hint = other.map(|other| SharedString::from(say!("sign_in.other", account = other)));
        presence_of("sign-in-hint-block", hint, move |hint| {
            div()
                .flex()
                .gap(space::SM)
                .pb(space::LG)
                .child(
                    icon(Icon::Warning)
                        .flex_none()
                        .size(space::LG)
                        .text_color(p.wait),
                )
                .child(
                    div()
                        .id("sign-in-hint")
                        .reads(hint.clone())
                        .flex_1()
                        .min_w_0()
                        .text_detail()
                        .text_color(p.mute)
                        .child(hint)
                        .test_support(),
                )
                .into_any_element()
        })
    }

    /// The dialog while the user is outside the window: they install the program, or sign in in a
    /// terminal. It goes on by itself once they are done.
    fn outside(
        this: &Entity<Self>,
        modal: Modal,
        flow: &Flow,
        window: &mut Window,
        cx: &mut App,
    ) -> Modal {
        let p = palette(cx);
        let section = this.read(cx);
        let shell = section.shell.clone();
        let installs = flow.step == Step::Install;
        let row = section.row(&flow.asked.login.program);
        let line = match flow.asked.login.account {
            None => row.and_then(|row| row.line.clone()),
            Some(_) => None,
        };
        let line = line.or_else(|| flow.asked.line.clone());
        let line = line.filter(|_| !installs).map(SharedString::from);
        let line = presence_of("sign-in-terminal-line-block", line, move |line| {
            crate::programs::command_row("sign-in-terminal-line".into(), line, p)
        });
        let needs = flow.asked.needs.filter(|_| installs);
        let needs = presence_of("sign-in-needs-block", needs.map(Into::into), move |needs| {
            div()
                .id("sign-in-needs")
                .reads(needs.clone())
                .text_interface()
                .child(needs)
                .test_support()
                .into_any_element()
        });
        let waits = match (installs, flow.looking, flow.not_yet) {
            (_, true, _) => say!("sign_in.looking"),
            (true, _, true) => say!("sign_in.install.not_yet"),
            (false, _, true) => say!("sign_in.terminal.not_yet"),
            (true, ..) => say!("sign_in.install.waits"),
            (false, ..) => say!("sign_in.terminal.waits"),
        };
        let waits = changing("sign-in-waiting-line-change", waits, move |waits| {
            div()
                .id("sign-in-waiting-line")
                .reads(waits.clone())
                .text_detail()
                .text_color(p.mute)
                .child(waits)
                .test_support()
                .into_any_element()
        });
        let look = Button::secondary("sign-in-look", say!("sign_in.look"))
            .disabled(flow.looking)
            .on_click(window.listener_for(this, |this, _, _, cx| this.check_now(cx)));
        let other = Self::other_line(flow, cx);
        let modal = modal.child(
            div()
                .id("sign-in-body")
                .flex()
                .flex_col()
                .child(other)
                .child(needs)
                .child(line)
                .child(
                    div()
                        .pt(space::LG)
                        .flex()
                        .items_center()
                        .gap(space::MD)
                        .child(div().flex_1().min_w_0().child(waits))
                        .child(look),
                ),
        );
        match flow.asked.install {
            Some(page) => modal.action(
                Button::primary("sign-in-open-page", say!("sign_in.install.open")).on_click(
                    move |_, _, cx| {
                        shell.update(cx, |shell, _| shell.open_link(page)).ok();
                    },
                ),
            ),
            None => modal,
        }
    }
}

impl Render for SignInSection {
    /// The section of the forges and trackers: a card of rows, a skeleton until the daemon said
    /// them, and the confirmation of a sign-out.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let this = cx.entity();
        let forges: Vec<SignInRow> = self
            .listed
            .iter()
            .flatten()
            .filter(|row| !row.agent)
            .cloned()
            .collect();
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.rows.sync(
            forges.into_iter().map(|row| (row.program.clone(), row)),
            now,
            reduce,
        );
        let drawn: Vec<_> = self
            .rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new("forges-list");
        for (key, placement, row) in drawn {
            let mut item = ListRow::new(
                ElementId::Name(format!("sign-in-row-{key}").into()),
                SharedString::from(row.title.clone()),
            )
            .tag(SharedString::from(row.program.clone()));
            if let Some(version) = &row.version {
                item = item.tag(SharedString::from(version.clone()));
            }
            if let Some(host) = &row.host {
                item = item.tag(SharedString::from(host.clone()));
            }
            let controls = self.controls(&this, &key, true, true, window, cx);
            list = list.item(
                ElementId::Name(format!("sign-in-item-{key}").into()),
                placement,
                item.below(controls),
            );
        }
        let known = self.listed.is_some();
        let count = self
            .listed
            .iter()
            .flatten()
            .filter(|row| !row.agent && row.signed_in == Some(true))
            .count();
        let check = Button::secondary("forges-check", "Check again")
            .on_click(cx.listener(|this, _, _, cx| this.read(cx)));
        let section = crate::all_settings::scoped(
            Section::new("forges", "Forges and trackers"),
            self.scope.get(),
            cx,
        )
        .when(known, |section| section.count(count.to_string()))
        .sentence(SENTENCE)
        .action(check)
        .child(
            div()
                .flex()
                .flex_col()
                .child(problem_line(
                    "forges-problem",
                    self.problem.clone(),
                    space::MD,
                    cx,
                ))
                .child(spaced(
                    space::MD,
                    awaiting(
                        "forges-waiting",
                        !known,
                        Skeleton::new("forges-skeleton").h(px(96.)),
                        presence("forges-list-block", !self.rows.is_empty(), list),
                    ),
                )),
        );
        div().text_color(p.text).child(section).child(Self::confirm(
            &this,
            self.asked.clone(),
            self.confirming.is_some(),
            cx,
        ))
    }
}

fn signed_in(called: &str) -> Toast {
    Toast::success(format!("{called} is signed in"))
}

/// Whether the dialog opens `address`: one of the web only, since the handler it is given to
/// would open a file or run a scheme's program as readily.
fn opens(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("http://")
}

#[cfg(test)]
mod tests {
    use super::{SignInRow, opens, row_of};
    use serde_json::json;

    #[test]
    fn a_check_is_found_by_its_program_whatever_the_order_of_the_answer() {
        // An older daemon answers every program, not the one asked.
        let answer = json!({"programs": [
            {"program": "gh", "found": true, "signed_in": true},
            {"program": "glab", "found": true, "signed_in": false},
        ]});

        let row = row_of(&answer, "glab").expect("glab's row");

        assert_eq!(row.program, "glab");
        assert_eq!(row.signed_in, Some(false));
        assert!(row_of(&answer, "bkt").is_none());
    }

    #[test]
    fn the_line_to_type_is_shown_only_to_a_program_known_not_to_be_signed_in() {
        let with = |extra: serde_json::Value| {
            let mut value = json!({"program": "bkt", "found": true, "line": "bkt auth login"});
            for (key, field) in extra.as_object().unwrap() {
                value[key] = field.clone();
            }
            SignInRow::of(&value)
        };

        assert!(
            with(json!({"signed_in": false})).shows_line(),
            "not signed in"
        );
        assert!(!with(json!({"signed_in": true})).shows_line(), "signed in");
        assert!(
            !with(json!({"checking": true})).shows_line(),
            "while it checks"
        );
        assert!(
            !with(json!({"problem": "Error: 503 Service Unavailable"})).shows_line(),
            "could not check"
        );
        assert!(!with(json!({"found": false})).shows_line(), "not installed");
    }

    #[test]
    fn a_request_the_window_could_not_make_does_not_blame_the_program() {
        let mut row = SignInRow::of(&json!({"program": "gh", "found": true, "checking": true}));

        row.failed("the daemon did not answer".to_owned());

        let said = row.said();
        assert!(!said.contains("gh failed"), "{said}");
        assert!(said.starts_with("Could not check"), "{said}");
        assert_eq!(row.reason(), Some("the daemon did not answer"));
    }

    /// #1185 round 2: the dialog opens an address of the web only, whatever a daemon answered.
    #[test]
    fn the_dialog_opens_only_an_address_of_the_web() {
        assert!(opens("https://github.com/login/device"));
        assert!(opens("http://127.0.0.1:8080/callback"));
        for refused in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ssh://git.example.com",
            "/home/someone/.bashrc",
            "",
        ] {
            assert!(!opens(refused), "{refused}");
        }
    }
}
