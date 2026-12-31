//! Programs: what the bots think with, each program with its accounts and what is left of them, and
//! where the code and the tickets are (#2703, `docs/agents.md`, "Accounts" and "Signing in").
//!
//! It is for someone who only wants to use them: a state is said in plain words with the one thing to
//! do beside it, and an address, a file or a line to copy waits under "Details". What stops a program
//! is told by the daemon (`why_kind`), never read in its sentence. The adds, the names and the
//! removals are [`AccountsSection`]'s, the sign-ins [`SignInSection`]'s, with their dialogs.

use std::collections::{HashMap, HashSet};

use flottille_core::provider::{limits_said, on_this_clock, reset_said};
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, Disclosure, Icon, Item, Listing, Menu, Skeleton, Switch, awaiting, changing, enter,
    fade, icon, palette, presence, presence_of, space, tipped,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, Hsla, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, TestSupportExt as _, WeakEntity, Window,
    div, px, relative,
};
use serde_json::{Value, json};

use super::groups;
use crate::a11y::Told as _;
use crate::accounts::{Account, AccountsSection, Added};
use crate::actions::{Command, Login};
use crate::commands::{spaced, stack};
use crate::design::{LABEL, Scale as _, radius, step};
use crate::glyphs::{self, SLIDERS};
use crate::programs::command_row;
use crate::providers::{Provider, Providers};
use crate::sentences::{say, say_count};
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject, place};
use crate::shell::now_ms;
use crate::sign_in::{Asked, SignInRow, SignInSection};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "programs",
    groups::uses,
    glyphs::PROGRAM,
    || say!("settings.subjects.programs.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.draw(draw);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("providers", || say!("settings.subjects.programs.thinking"))
        .also(|| say!("settings.subjects.programs.words.providers")),
    Line::new("providers", || say!("settings.subjects.programs.accounts"))
        .also(|| say!("settings.subjects.programs.words.accounts")),
    Line::new("forges", || say!("settings.subjects.programs.forges"))
        .also(|| say!("settings.subjects.programs.words.forges")),
];

/// How wide a limit is, with its bar.
const METER: Pixels = px(160.);
/// The most a button or a mark takes beside words, whatever the language.
const BESIDE: Pixels = px(200.);
/// Past this share, a limit is soon reached.
const HOT: u64 = 85;

fn draw(
    page: &mut SettingsPage,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Vec<AnyElement> {
    let (of, accounts, sign_in) = (cx.entity(), page.accounts.clone(), page.sign_in.clone());
    // Each machine's page has its own.
    let id = ElementId::Name(format!("programs-{}", of.entity_id()).into());
    // Held, never the state itself: the page is drawn again each time a state it uses changes, and
    // this view each time the page does.
    let held = window.use_keyed_state(id, cx, |window, cx| {
        Held(cx.new(|cx| Programs::new(&of, accounts, sign_in, window, cx)))
    });
    let programs = held.read(cx).0.clone();
    vec![programs.into_any_element()]
}

/// The view of a page, kept while the page draws it.
struct Held(Entity<Programs>);

/// The name of an element of the program or the account `of`.
fn id(part: &str, of: &str) -> ElementId {
    ElementId::Name(format!("{part}-{of}").into())
}

// ── What is said of a program ──────────────────────────────────────────────────────────────────

/// Where a program is, for who wants to use it.
#[derive(Clone, Debug, PartialEq)]
enum Standing {
    Off,
    Checking,
    Absent,
    /// None of its accounts is signed in; `again` once one was.
    SignedOut {
        again: bool,
    },
    /// It is there and cannot be used, by the daemon's word for why.
    Stopped(String),
    Ready,
}

impl Standing {
    fn of(provider: &Provider, accounts: &[Account], row: Option<&SignInRow>) -> Standing {
        if provider.program_path.is_none() && !provider.overridden {
            return Standing::Absent;
        }
        if !provider.enabled {
            return Standing::Off;
        }
        if provider.checking {
            return Standing::Checking;
        }
        // A test program stands for it.
        if provider.overridden && provider.ready {
            return Standing::Ready;
        }
        if provider.why.is_some() {
            return Standing::Stopped(provider.why_kind.clone().unwrap_or_default());
        }
        let mut signed_in = accounts.iter().filter(|one| is_in(provider, one, row));
        match provider.api_key.is_some() || signed_in.next().is_some() {
            true => Standing::Ready,
            false => Standing::SignedOut {
                again: accounts.iter().any(|one| was_in(provider, one)),
            },
        }
    }

    /// What it says, once.
    fn said(&self, provider: &Provider) -> String {
        let title = &provider.title;
        match self {
            Standing::Off => say!("settings.subjects.programs.off").into(),
            Standing::Checking => say!("settings.subjects.programs.checking").into(),
            Standing::Absent => say!("settings.subjects.programs.absent").into(),
            Standing::SignedOut { again: false } => {
                say!("settings.subjects.programs.installed").into()
            }
            Standing::SignedOut { again: true } => {
                say!("settings.subjects.programs.signed_out").into()
            }
            Standing::Stopped(kind) => match kind.as_str() {
                "newer" => say!("settings.subjects.programs.stopped.newer", title = title),
                "misdeed" => say!("settings.subjects.programs.stopped.misdeed", title = title),
                "unchecked" => say!(
                    "settings.subjects.programs.stopped.unchecked",
                    title = title
                ),
                "machine_settings" => {
                    say!("settings.subjects.programs.stopped.machine", title = title)
                }
                "system" => say!("settings.subjects.programs.stopped.system", title = title),
                _ => say!("settings.subjects.programs.stopped.other", title = title),
            },
            Standing::Ready => match &provider.version {
                Some(version) => say!("settings.subjects.programs.version", version = version),
                None => say!("settings.subjects.programs.ready").into(),
            },
        }
    }

    /// What comes of it, or the one thing to do, for one that is stopped.
    fn then(&self) -> Option<&'static str> {
        let Standing::Stopped(kind) = self else {
            return None;
        };
        Some(match kind.as_str() {
            "newer" => say!("settings.subjects.programs.then.newer"),
            "misdeed" => say!("settings.subjects.programs.then.misdeed"),
            "unchecked" => say!("settings.subjects.programs.then.unchecked"),
            "machine_settings" => say!("settings.subjects.programs.then.machine"),
            "system" => say!("settings.subjects.programs.then.system"),
            _ => say!("settings.subjects.programs.then.other"),
        })
    }
}

/// Whether `account` is signed in: the first one's own program says it better than a file, which some
/// systems keep elsewhere.
fn is_in(provider: &Provider, account: &Account, row: Option<&SignInRow>) -> bool {
    let told = row
        .filter(|_| account.first())
        .and_then(|row| row.signed_in);
    told.unwrap_or(account.signed_in) && !is_expired(provider, account)
}

/// Its sign-in is there and was refused: the only warning of a sign-in there is beside its file.
fn is_expired(provider: &Provider, account: &Account) -> bool {
    account.active && account.signed_in && !provider.sign_in_warnings.is_empty()
}

fn was_in(provider: &Provider, account: &Account) -> bool {
    account.limits_at.is_some() || is_expired(provider, account)
}

/// Its accounts; one of a daemon of before that lists none is its program's own.
fn accounts_of(provider: &Provider) -> Vec<Account> {
    let listed = provider.accounts.clone().filter(|list| !list.is_empty());
    listed.unwrap_or_else(|| {
        let limits = &provider.limits;
        vec![Account::of(&json!({
            "name": flottille_core::provider::DEFAULT_ACCOUNT,
            "signed_in": provider.login_present, "active": true, "limits": limits,
        }))]
    })
}

/// What it takes to use a program: in a line of the list, then where it is set up.
fn takes(program: &str) -> Option<(&'static str, &'static str)> {
    Some(match program {
        "claude" => (
            say!("settings.subjects.programs.with.claude"),
            say!("settings.subjects.programs.needs.claude"),
        ),
        "codex" => (
            say!("settings.subjects.programs.with.codex"),
            say!("settings.subjects.programs.needs.codex"),
        ),
        "opencode" => (
            say!("settings.subjects.programs.with.opencode"),
            say!("settings.subjects.programs.needs.opencode"),
        ),
        _ => return None,
    })
}

/// Who waits for a program, by their names.
fn needed_said(names: &[String]) -> Option<String> {
    Some(match names {
        [] => return None,
        [one] => say!("settings.subjects.programs.needed.one", name = one),
        [one, two] => say!(
            "settings.subjects.programs.needed.two",
            first = one,
            second = two
        ),
        [one, two, three] => say!(
            "settings.subjects.programs.needed.three",
            first = one,
            second = two,
            third = three
        ),
        [one, two, more @ ..] => say!(
            "settings.subjects.programs.needed.more",
            first = one,
            second = two,
            count = more.len()
        ),
    })
}

// ── What is left of an account ─────────────────────────────────────────────────────────────────

/// One limit an account has: those its plan has and no other, each named by its length.
struct Limit {
    used: u64,
    resets_at: Option<u64>,
    /// `5 hours, 67%`.
    name: String,
    /// The whole of it: `5-hour limit: 67% used, resets at 13:00`.
    whole: String,
}

fn limits_of(account: &Account) -> Vec<Limit> {
    let now = now_ms();
    let limit = |window: &Value| {
        // One that has reset since is not said.
        let whole = limits_said(&json!([window]), now)?;
        let used = window["used_percent"].as_u64()?;
        Some(Limit {
            used,
            resets_at: window["resets_at"].as_u64(),
            name: limit_name(window["minutes"].as_u64(), used),
            whole: match account.limits_at.and_then(|at| reset_said(at, now)) {
                Some(when) => say!(
                    "settings.subjects.programs.limit.seen",
                    limit = whole,
                    when = when
                ),
                None => whole,
            },
        })
    };
    account.limits.iter().filter_map(limit).collect()
}

fn limit_name(minutes: Option<u64>, used: u64) -> String {
    const HOUR: u64 = 60;
    const DAY: u64 = 24 * HOUR;
    match minutes {
        Some(minutes) if minutes == 7 * DAY => {
            say!("settings.subjects.programs.limit.week", used = used)
        }
        Some(minutes) if minutes > 0 && minutes % DAY == 0 => say_count!(
            "settings.subjects.programs.limit.days",
            minutes / DAY,
            used = used
        ),
        Some(minutes) if minutes > 0 && minutes % HOUR == 0 => say_count!(
            "settings.subjects.programs.limit.hours",
            minutes / HOUR,
            used = used
        ),
        Some(minutes) if minutes > 0 => say_count!(
            "settings.subjects.programs.limit.minutes",
            minutes,
            used = used
        ),
        _ => say!("settings.subjects.programs.limit.other", used = used),
    }
}

/// When a limit is back, where there is little room: its hour today, else its day.
fn back_said(at: u64) -> Option<String> {
    let when = on_this_clock(now_ms(), |clock| clock.when_brief(at))?;
    Some(say!("settings.subjects.programs.limit.back", when = when))
}

fn account_said(
    provider: &Provider,
    account: &Account,
    limits: &[Limit],
    row: Option<&SignInRow>,
) -> String {
    let row = row.filter(|_| account.first());
    if account.signing_in || row.is_some_and(|row| row.running) {
        return say!("settings.subjects.programs.signing_in").into();
    }
    if !is_in(provider, account, row) {
        return match was_in(provider, account) {
            true => say!("settings.subjects.programs.signed_out").into(),
            false => say!("settings.subjects.programs.not_signed_in").into(),
        };
    }
    let mut full = limits.iter().filter(|limit| limit.used >= 100).peekable();
    if full.peek().is_some() {
        let back = full.filter_map(|limit| limit.resets_at).max();
        return match back.and_then(|at| reset_said(at, now_ms())) {
            Some(when) => say!("settings.subjects.programs.full_until", when = when),
            None => say!("settings.subjects.programs.full").into(),
        };
    }
    match row.and_then(|row| row.account.as_ref()) {
        Some(name) => say!("settings.subjects.programs.signed_in_as", account = name),
        None => say!("settings.subjects.programs.signed_in").into(),
    }
}

// ── Code and tickets ───────────────────────────────────────────────────────────────────────────

/// A forge or a tracker by the name people know, its logo, and the page that says how to install
/// the program that reaches it.
struct Forge {
    name: &'static str,
    logo: Icon,
    page: Option<&'static str>,
}

fn forge(row: &SignInRow) -> Option<Forge> {
    let (name, logo, page) = match row.program.as_str() {
        "gh" => (
            say!("settings.subjects.programs.forge.gh"),
            glyphs::GITHUB,
            "https://cli.github.com/",
        ),
        "acli" => (
            say!("settings.subjects.programs.forge.acli"),
            glyphs::JIRA,
            "https://developer.atlassian.com/cloud/acli/guides/install-acli/",
        ),
        "bkt" => (
            say!("settings.subjects.programs.forge.bkt"),
            glyphs::BITBUCKET,
            "https://github.com/avivsinai/bitbucket-cli",
        ),
        "glab" => (
            say!("settings.subjects.programs.forge.glab"),
            glyphs::GITLAB,
            "https://gitlab.com/gitlab-org/cli",
        ),
        _ => return None,
    };
    let page = (!row.found).then_some(page);
    Some(Forge { name, logo, page })
}

fn forge_said(row: &SignInRow) -> String {
    if row.running && row.found {
        return say!("settings.subjects.programs.signing_in").into();
    }
    if row.checking {
        return say!("settings.subjects.programs.checking").into();
    }
    if !row.found {
        return say!("settings.subjects.programs.absent").into();
    }
    match (row.signed_in, &row.account, &row.host) {
        (Some(true), Some(account), Some(host)) => say!(
            "settings.subjects.programs.signed_in_as_on",
            account = account,
            host = host
        ),
        (Some(true), Some(account), None) => {
            say!("settings.subjects.programs.signed_in_as", account = account)
        }
        (Some(true), None, Some(host)) => {
            say!("settings.subjects.programs.signed_in_on", host = host)
        }
        (Some(true), None, None) => say!("settings.subjects.programs.signed_in").into(),
        (Some(false), ..) => say!("settings.subjects.programs.not_signed_in").into(),
        (None, ..) => match &row.problem {
            Some(_) if row.unreached => {
                say!("settings.subjects.programs.unchecked.unreached").into()
            }
            Some(_) if row.is_late() => say!("settings.subjects.programs.unchecked.late").into(),
            Some(_) => say!("settings.subjects.programs.unchecked.failed").into(),
            None => say!("settings.subjects.programs.unchecked.unsaid").into(),
        },
    }
}

// ── The page ───────────────────────────────────────────────────────────────────────────────────

/// The three places a program has: over the ready ones when something waits for it, a card of its
/// own, or under them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seat {
    Over,
    Card,
    Under,
}

/// What a menu offers, by what it was made for: one is made again when that changes.
type Offered = (String, Entity<Menu>);

struct Programs {
    page: WeakEntity<SettingsPage>,
    accounts: Entity<AccountsSection>,
    sign_in: Entity<SignInSection>,
    /// The accounts of each program as drawn: one that is removed folds away.
    rows: HashMap<String, Listing<Account>>,
    menus: HashMap<String, Offered>,
    /// The details unfolded, by what they are of.
    open: HashSet<String>,
    _subscriptions: [Subscription; 4],
}

/// A program with what is known of it, as the page draws it.
struct Drawn {
    provider: Provider,
    accounts: Vec<Account>,
    row: Option<SignInRow>,
    standing: Standing,
    /// Its accounts are under it.
    unfolds: bool,
}

impl Drawn {
    fn of(provider: Provider, row: Option<SignInRow>) -> Drawn {
        let accounts = accounts_of(&provider);
        let standing = Standing::of(&provider, &accounts, row.as_ref());
        let there = !matches!(standing, Standing::Off | Standing::Absent);
        let used = accounts.len() > 1
            || provider.api_key.is_some()
            || standing == Standing::Ready
            || accounts
                .iter()
                .any(|one| is_in(&provider, one, row.as_ref()));
        Drawn {
            unfolds: there && used,
            provider,
            accounts,
            row,
            standing,
        }
    }

    fn needed_by(&self) -> &[String] {
        self.row.as_ref().map_or(&[], |row| &row.needed_by)
    }

    fn seat(&self, one_is_ready: bool) -> Seat {
        let there = self.provider.program_path.is_some() || self.provider.overridden;
        match self.standing {
            Standing::Off => Seat::Card,
            _ if self.unfolds => Seat::Card,
            _ if one_is_ready && (there || !self.needed_by().is_empty()) => Seat::Over,
            _ => Seat::Under,
        }
    }

    /// What the dialog of its sign-in is opened with, on `account`.
    fn asked(&self, account: &Account) -> Asked {
        let Drawn { provider, .. } = self;
        let (login, called) = match account.first() && self.accounts.len() < 2 {
            true => (Login::first(&provider.name), provider.title.clone()),
            false => (
                Login {
                    program: provider.name.clone(),
                    account: (!account.first()).then(|| account.name.clone()),
                },
                account.called(),
            ),
        };
        let signed_in =
            |one: &&Account| one.name != account.name && is_in(provider, one, self.row.as_ref());
        Asked {
            login,
            title: say!("settings.subjects.programs.sign_in_to", name = called),
            called,
            line: Some(account.sign_in_command(&provider.sign_in)),
            other: self.accounts.iter().find(signed_in).map(Account::called),
            ..Asked::default()
        }
    }
}

impl Programs {
    fn new(
        page: &Entity<SettingsPage>,
        accounts: Entity<AccountsSection>,
        sign_in: Entity<SignInSection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = [
            cx.observe(page, |_, _, cx| cx.notify()),
            cx.observe(&accounts, |_, _, cx| cx.notify()),
            cx.observe(&sign_in, |_, _, cx| cx.notify()),
            cx.subscribe_in(&accounts, window, |this, _, added: &Added, window, cx| {
                this.added(added, window, cx)
            }),
        ];
        Self {
            page: page.downgrade(),
            accounts,
            sign_in,
            rows: HashMap::new(),
            menus: HashMap::new(),
            open: HashSet::new(),
            _subscriptions: subscriptions,
        }
    }

    fn providers(&self, cx: &App) -> Providers {
        let page = self.page.upgrade();
        page.map_or_else(Providers::default, |page| page.read(cx).providers.clone())
    }

    fn drawn(&self, provider: Provider, cx: &App) -> Drawn {
        let row = self.sign_in.read(cx).row(&provider.name).cloned();
        Drawn::of(provider, row)
    }

    /// An account was added: it is signed in next, before the daemon listed it.
    fn added(&mut self, added: &Added, window: &mut Window, cx: &mut Context<Self>) {
        let providers = self.providers(cx);
        let Some(provider) = providers.get(&added.provider) else {
            return;
        };
        let account = Account::of(&json!({"name": added.name, "folder": added.folder}));
        let mut asked = self.drawn(provider.clone(), cx).asked(&account);
        asked.called = added.name.clone();
        self.sign_in
            .update(cx, |section, cx| section.open(asked, window, cx));
    }

    fn sign_in(&mut self, asked: Asked, window: &mut Window, cx: &mut Context<Self>) {
        self.sign_in
            .update(cx, |section, cx| section.open(asked, window, cx));
    }

    fn on_page(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut SettingsPage, &mut Context<SettingsPage>),
    ) {
        self.page.update(cx, f).ok();
    }

    /// The program is looked at again: by its start check when it has one, by the list otherwise.
    fn check(&mut self, name: &str, by_check: bool, cx: &mut Context<Self>) {
        self.on_page(cx, |page, cx| match by_check {
            true => page.check_provider(name, cx),
            false => page.shell.perform(Command::ReadProviders, cx),
        });
    }

    /// The details of `of`, folded until they are asked.
    fn details(&self, of: &str, body: impl IntoElement, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let key = of.to_owned();
        Disclosure::new(
            id("provider-details", of),
            say!("settings.subjects.programs.details"),
            self.open.contains(of),
        )
        .body(body)
        .on_toggle(move |open, _, cx| {
            this.update(cx, |this, cx| {
                match open {
                    true => this.open.insert(key.clone()),
                    false => this.open.remove(&key),
                };
                cx.notify();
            })
            .ok();
        })
        .into_any_element()
    }

    /// The menu `key` that offers what `offers` says, made again when it offers something else.
    fn menu(
        &mut self,
        key: ElementId,
        offers: String,
        cx: &mut Context<Self>,
        make: impl FnOnce(Menu) -> Menu,
    ) -> Entity<Menu> {
        let name = key.to_string();
        if let Some((made_for, menu)) = self.menus.get(&name)
            && *made_for == offers
        {
            return menu.clone();
        }
        let menu = cx.new(|cx| make(Menu::new(key, say!("common.more"), cx)));
        self.menus.insert(name, (offers, menu.clone()));
        menu
    }

    // ── A program ──────────────────────────────────────────────────────────────────────────────

    /// What it says, the one thing to do, and its switch; its details under it while it is stopped
    /// and has no accounts to show.
    fn head(&self, drawn: &Drawn, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let Drawn {
            provider, standing, ..
        } = drawn;
        let name = provider.name.clone();
        let needed = needed_said(drawn.needed_by());
        let hot = match standing {
            Standing::Absent => needed.is_some(),
            Standing::SignedOut { .. } | Standing::Stopped(_) => true,
            _ => false,
        };
        // Who waits for it, else what it takes.
        let waits = match standing {
            Standing::Off | Standing::Checking | Standing::Ready => None,
            Standing::Absent => {
                let takes = || takes(&name).map(|(with, _)| with.to_owned());
                needed.or_else(takes)
            }
            _ => needed,
        };
        let button = match standing {
            Standing::Absent => provider.install_page().map(|page| {
                let asked = Asked {
                    title: say!(
                        "settings.subjects.programs.set_up_one",
                        name = provider.title
                    ),
                    install: Some(page),
                    needs: takes(&name).map(|(_, needs)| needs),
                    ..drawn.asked(&drawn.accounts[0])
                };
                let (of, enabled) = (name.clone(), provider.enabled);
                Button::secondary(
                    id("provider-set-up", &name),
                    say!("settings.subjects.programs.set_up"),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !enabled {
                        this.on_page(cx, |page, cx| page.flip(&of, cx));
                    }
                    this.sign_in(asked.clone(), window, cx)
                }))
            }),
            Standing::SignedOut { .. } if !drawn.unfolds => {
                let active = drawn.accounts.iter().find(|account| account.active);
                let asked = drawn.asked(active.unwrap_or(&drawn.accounts[0]));
                let pending = self.sign_in.read(cx).is_pending(&asked.login);
                Some(
                    Button::secondary(
                        id("sign-in", &name),
                        say!("settings.subjects.programs.sign_in"),
                    )
                    .disabled(pending)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.sign_in(asked.clone(), window, cx)
                    })),
                )
            }
            Standing::Stopped(kind) if kind != "system" => {
                Some(self.check_button(provider, false, cx))
            }
            _ => None,
        };
        // One that is not there has nothing to turn off.
        let switch = (*standing != Standing::Absent).then(|| {
            let page = self.page.upgrade();
            let (on, pending) = page.map_or((false, false), |page| {
                let page = page.read(cx);
                (page.switch_on(&name), page.is_pending(&name))
            });
            let of = name.clone();
            Switch::new(id("provider-switch", &name), on, provider.title.clone())
                .unlabelled()
                .disabled(pending)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.on_page(cx, |page, cx| page.flip(&of, cx))
                }))
        });
        let line = |part: &'static str, ink: Hsla| {
            let of = name.clone();
            move |words: SharedString| {
                div()
                    .id(id(part, &of))
                    .reads(words.clone())
                    .text_detail()
                    .text_color(ink)
                    .child(words)
                    .test_support()
                    .into_any_element()
            }
        };
        let ink = if hot { p.wait_ink() } else { p.mute };
        let waits_ink = if hot { p.wait_ink() } else { p.faint };
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(mark(&provider.name).size(space::LG).text_color(p.text))
                    .child(
                        div()
                            .text_interface()
                            .child(SharedString::from(provider.title.clone())),
                    ),
            )
            .child(changing(
                id("provider-state-change", &name),
                standing.said(provider),
                line("provider-state", ink),
            ))
            .child(presence_of(
                id("provider-then-block", &name),
                standing.then().map(SharedString::from),
                line("provider-then", p.mute),
            ))
            .child(presence_of(
                id("provider-needed-block", &name),
                waits.map(SharedString::from),
                line("provider-needed", waits_ink),
            ));
        let details = matches!(standing, Standing::Stopped(_)) && !drawn.unfolds;
        let told = self.details(&name, self.told(drawn, cx), cx);
        let details = presence(
            id("provider-details-block", &name),
            details,
            div().pb(space::MD).child(told),
        );
        let has_button = button.is_some();
        let button = beside(
            id("provider-action", &name),
            has_button,
            BESIDE,
            div().children(button),
            window,
            cx,
        );
        div()
            .child(
                div()
                    .id(id("provider-row", &name))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(provider.title.clone()))
                    .py(step::SNUG)
                    .flex()
                    .items_center()
                    .gap(space::MD)
                    .child(words)
                    .children(button)
                    .children(switch)
                    .test_support(),
            )
            .child(details)
    }

    fn check_button(&self, provider: &Provider, quiet: bool, cx: &mut Context<Self>) -> Button {
        let (name, by_check) = (provider.name.clone(), provider.checked);
        let words = say!("settings.subjects.programs.check");
        let button = match quiet {
            true => Button::quiet(id("provider-check", &name), words),
            false => Button::secondary(id("provider-check", &name), words),
        };
        button
            .disabled(provider.checking)
            .on_click(cx.listener(move |this, _, _, cx| this.check(&name, by_check, cx)))
    }

    /// What its details hold: the daemon's own words, the lines that accept what was refused, what it
    /// warns of, the key and where its program is.
    fn told(&self, drawn: &Drawn, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let provider = &drawn.provider;
        let name = &provider.name;
        let text = |part: &str, words: String| {
            let words = SharedString::from(words);
            div()
                .id(id(part, name))
                .reads(words.clone())
                .text_detail()
                .text_color(p.mute)
                .child(words)
                .test_support()
        };
        let stopped = matches!(drawn.standing, Standing::Stopped(_));
        let why = provider.reason().filter(|_| stopped);
        let consent = provider.offered_consent().filter(|_| stopped);
        let consent = consent.map(|lines| {
            let rows = lines.split('\n').enumerate().map(|(at, line)| {
                let id = format!("provider-accept-{name}-{at}");
                command_row(id, SharedString::from(line.to_owned()), p)
            });
            let rows: Vec<_> = rows.collect();
            div()
                .flex()
                .flex_col()
                .gap(space::XS)
                .child(text(
                    "provider-accept-line",
                    say!("settings.providers.accept", name = name),
                ))
                .children(rows)
        });
        // One about a sign-in is said by its account.
        let warnings = provider.warnings.iter();
        let warnings: Vec<_> = warnings
            .filter(|warning| !provider.sign_in_warnings.contains(warning))
            .cloned()
            .collect();
        let warnings = (!warnings.is_empty()).then(|| warnings.join(" · "));
        let key = provider.api_key.as_ref();
        let key = key.map(|key| say!("settings.subjects.programs.key.where", name = key));
        let path = provider.program_path.as_ref();
        let path = path.map(|path| say!("settings.subjects.programs.path", path = path));
        let again = (!stopped).then(|| div().flex().child(self.check_button(provider, true, cx)));
        div()
            .flex()
            .flex_col()
            .gap(space::SM)
            .children(why.map(|why| text("provider-why", why.to_owned())))
            .children(consent)
            .children(warnings.map(|words| text("provider-warning", words)))
            .children(key.map(|words| text("provider-key", words)))
            .children(path.map(|words| text("provider-path", words)))
            .children(again)
    }

    /// A program that has accounts, or is off: a card of its own.
    fn card(&mut self, drawn: &Drawn, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let head = self.head(drawn, window, cx);
        // Drawn while it folds away too.
        let body = self.body(drawn, window, cx);
        card(cx).child(head).child(presence(
            id("provider-body", &drawn.provider.name),
            drawn.unfolds,
            body,
        ))
    }

    /// Its accounts, one more, and its details.
    fn body(&mut self, drawn: &Drawn, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let provider = &drawn.provider;
        let name = provider.name.clone();
        let key = provider.api_key.is_some().then(|| {
            let title = &provider.title;
            SharedString::from(match provider.sign_in.key_overrides {
                true => say!("settings.subjects.programs.key.before", title = title),
                false => say!("settings.subjects.programs.key.beside", title = title),
            })
        });
        let said = id("accounts-api-key", &name);
        let key = presence_of(id("accounts-api-key-block", &name), key, move |words| {
            div()
                .py(space::MD)
                .border_t_1()
                .border_color(p.line)
                .flex()
                .gap(space::SM)
                .child(
                    icon(glyphs::LOCK)
                        .flex_none()
                        .size(space::LG)
                        .text_color(p.wait),
                )
                .child(
                    div()
                        .id(said)
                        .reads(words.clone())
                        .flex_1()
                        .min_w_0()
                        .text_detail()
                        .text_color(p.mute)
                        .child(words)
                        .test_support(),
                )
                .into_any_element()
        });
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let rows = self.rows.entry(name.clone()).or_default();
        let keyed = drawn
            .accounts
            .iter()
            .map(|one| (one.name.clone(), one.clone()));
        rows.sync(keyed, now, reduce);
        let rows: Vec<_> = rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let rows: Vec<_> = rows
            .into_iter()
            .map(|(key, placement, account)| {
                let row = self.account(drawn, &account, window, cx);
                Item::new(id("account-item", &format!("{name}-{key}")), placement, row)
            })
            .collect();
        // A daemon of before lists none for it, and takes none.
        let add = provider.accounts.is_some().then(|| {
            let of = name.clone();
            Button::quiet(
                id("account-new", &name),
                say!("settings.subjects.programs.add"),
            )
            .leading(Icon::Plus)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.accounts
                    .update(cx, |section, cx| section.add_guided(&of, window, cx))
            }))
        });
        let details = self.details(&name, self.told(drawn, cx), cx);
        div().flex().flex_col().child(key).children(rows).child(
            div()
                .py(space::SM)
                .border_t_1()
                .border_color(p.line)
                .flex()
                .flex_col()
                .gap(space::XS)
                // Its icon stands under the names.
                .children(add.map(|add| div().flex().ml(-space::MD).child(add)))
                .child(div().pb(space::XS).child(details)),
        )
    }

    /// An account: its name, what is left of it, or its sign-in.
    fn account(
        &mut self,
        drawn: &Drawn,
        account: &Account,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let provider = &drawn.provider;
        let key = format!("{}-{}", provider.name, account.name);
        let row = drawn.row.as_ref();
        let signed_in = is_in(provider, account, row);
        let limits = limits_of(account);
        let several = drawn.accounts.len() > 1;
        let asked = drawn.asked(account);
        let login = asked.login.clone();
        let (changes, pending) = (
            self.accounts.read(cx).is_changing(),
            self.sign_in.read(cx).is_pending(&login),
        );
        let runs = account.signing_in || row.is_some_and(|row| account.first() && row.running);
        let waits = !signed_in || limits.iter().any(|limit| limit.used >= 100);
        let ink = match waits && !runs {
            true => p.wait_ink(),
            false => p.faint,
        };
        let line_id = id("account", &format!("{key}-line"));
        let line = changing(
            id("account-line-change", &key),
            account_said(provider, account, &limits, row),
            move |words| {
                div()
                    .id(line_id)
                    .reads(words.clone())
                    .text_detail()
                    .text_color(ink)
                    .child(words)
                    .test_support()
                    .into_any_element()
            },
        );
        let default = say!("settings.subjects.programs.default");
        let default = beside(
            id("account-mark-block", &key),
            several && account.active,
            BESIDE,
            div()
                .id(id("account-mark", &key))
                .reads(default)
                .px(space::SM)
                .py(step::HAIR)
                .rounded_full()
                .bg(p.acc.opacity(0.24))
                .flex_none()
                .whitespace_nowrap()
                .text_small()
                .font_weight(LABEL)
                .text_color(p.acc_ink())
                .child(default)
                .test_support(),
            window,
            cx,
        );
        let of = (provider.name.clone(), account.name.clone());
        let make = beside(
            id("account-default-block", &key),
            several && !account.active && signed_in,
            BESIDE,
            Button::quiet(
                id("account-default", &key),
                say!("settings.subjects.programs.make_default"),
            )
            .disabled(changes)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.accounts
                    .update(cx, |section, cx| section.choose(&of.0, &of.1, cx))
            })),
            window,
            cx,
        );
        let called = SharedString::from(account.called());
        let words = div()
            .flex_1()
            .min_w(METER)
            .child(
                div()
                    // As high with its button as without.
                    .h(space::XL)
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_interface()
                            .child(called.clone()),
                    )
                    .children(default)
                    .children(make),
            )
            .child(line);
        let end = match signed_in {
            true => {
                let meters: Vec<_> = limits
                    .iter()
                    .enumerate()
                    .map(|(at, limit)| meter(&format!("{key}-{at}"), limit, window, cx))
                    .collect();
                let meters = div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(space::LG)
                    .children(meters);
                let has = !limits.is_empty();
                let widest = (METER + space::LG) * limits.len() as f32;
                let block = id("account-limits-block", &key);
                beside(block, has, widest, meters, window, cx)
            }
            false => beside(
                id("account-signs-in-block", &key),
                !runs,
                BESIDE,
                Button::secondary(
                    id("account-signs-in", &key),
                    say!("settings.subjects.programs.sign_in"),
                )
                .disabled(pending)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.sign_in(asked.clone(), window, cx)),
                ),
                window,
                cx,
            ),
        };
        let more = self.account_menu(drawn, account, login, signed_in, cx);
        div()
            .id(id("account", &key))
            .role(Role::ListItem)
            .aria_label(called)
            .py(step::SNUG)
            .border_t_1()
            .border_color(p.line)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space::MD)
            .child(words)
            .children(end)
            .children(more)
            .test_support()
            .into_any_element()
    }

    /// What can be done with an account: a menu of one thing is that thing's own button.
    fn account_menu(
        &mut self,
        drawn: &Drawn,
        account: &Account,
        login: Login,
        signed_in: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let provider = drawn.provider.name.clone();
        let key = format!("{provider}-{}", account.name);
        let named = drawn.provider.accounts.is_some();
        let this = cx.entity().downgrade();
        let name = {
            let (this, provider, account) = (this.clone(), provider.clone(), account.clone());
            move |window: &mut Window, cx: &mut App| {
                let named = |this: &mut Self, cx: &mut Context<Self>| {
                    let (provider, account) = (&provider, account.clone());
                    this.accounts.update(cx, |section, cx| {
                        section.name(provider, account, window, cx)
                    });
                };
                this.update(cx, named).ok();
            }
        };
        let called = match drawn.accounts.len() {
            1 => drawn.provider.title.clone(),
            _ => account.called(),
        };
        let out = {
            let (this, called) = (this.clone(), called.clone());
            move |_: &mut Window, cx: &mut App| {
                let (login, called) = (login.clone(), called.clone());
                this.update(cx, |this, cx| {
                    this.sign_in
                        .update(cx, |section, cx| section.sign_out(login, called, cx))
                })
                .ok();
            }
        };
        let words = say!("settings.subjects.programs.name_and_folder");
        let sign_out = say!("settings.subjects.programs.sign_out");
        match (named, signed_in, account.first()) {
            (false, false, _) => None,
            (false, true, _) => Some(
                Button::quiet(id("sign-out-account", &key), sign_out)
                    .on_click(move |_, window, cx| out(window, cx))
                    .into_any_element(),
            ),
            (true, false, true) => Some(
                Button::icon(id("name-account", &key), SLIDERS, words)
                    .on_click(move |_, window, cx| name(window, cx))
                    .into_any_element(),
            ),
            (true, ..) => {
                let offers = format!("{signed_in} {} {called}", account.called());
                let (first, of) = (account.first(), account.name.clone());
                let menu = self.menu(id("account-more", &key), offers, cx, |menu| {
                    let menu = menu.entry(id("name-account", &key), words, Some(SLIDERS), name);
                    let menu = match signed_in {
                        true => menu.entry(
                            id("sign-out-account", &key),
                            sign_out,
                            Some(Icon::Close),
                            out,
                        ),
                        false => menu,
                    };
                    if first {
                        return menu;
                    }
                    let remove = say!("settings.subjects.programs.remove");
                    menu.danger(id("remove-account", &key), remove, move |_, cx| {
                        this.update(cx, |this, cx| {
                            this.accounts
                                .update(cx, |section, cx| section.remove(&provider, &of, cx))
                        })
                        .ok();
                    })
                });
                Some(menu.into_any_element())
            }
        }
    }

    // ── The groups ─────────────────────────────────────────────────────────────────────────────

    fn thinking(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let providers = self.providers(cx);
        let list = providers.list.into_iter();
        let list: Vec<Drawn> = list.map(|provider| self.drawn(provider, cx)).collect();
        let ready = list.iter().any(|one| one.standing == Standing::Ready);
        let sentence = match list.iter().any(|one| one.unfolds && one.accounts.len() > 1) {
            _ if !ready && providers.known => say!("settings.subjects.programs.none_ready"),
            true => say!("settings.subjects.programs.several"),
            false => say!("settings.subjects.programs.own"),
        };
        let seats: Vec<Seat> = list.iter().map(|one| one.seat(ready)).collect();
        let over = self.lines(&list, &seats, Seat::Over, window, cx);
        let under = self.lines(&list, &seats, Seat::Under, window, cx);
        let cards: Vec<_> = list
            .iter()
            .zip(&seats)
            .map(|(one, seat)| {
                let its = *seat == Seat::Card;
                let card = self.card(one, window, cx);
                presence(id("programs-card", &one.provider.name), its, card).space(space::MD)
            })
            .collect();
        let error = presence_of(
            "providers-error-line",
            providers.error.map(SharedString::from),
            move |error| {
                div()
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .px(space::LG)
                    .text_detail()
                    .child(
                        div()
                            .text_color(p.fail)
                            .child(say!("settings.subjects.programs.unread")),
                    )
                    .child(
                        div()
                            .id("providers-error")
                            .reads(error.clone())
                            .text_color(p.mute)
                            .child(error)
                            .test_support(),
                    )
                    .into_any_element()
            },
        )
        .space(space::MD);
        let content = stack(space::MD)
            .child(error)
            .child(over)
            .children(cards)
            .child(under);
        group(
            "programs-thinking",
            say!("settings.subjects.programs.thinking"),
            sentence,
            awaiting(
                "providers-waiting",
                !providers.known,
                Skeleton::new("providers-skeleton").h(px(96.)),
                content,
            ),
            cx,
        )
    }

    /// The programs that cannot be used yet, a line each in one card.
    fn lines(
        &self,
        list: &[Drawn],
        seats: &[Seat],
        seat: Seat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = palette(cx);
        let part = match seat {
            Seat::Over => "programs-over",
            _ => "programs-under",
        };
        let mut before = false;
        let mut lines = card(cx);
        for (one, its) in list.iter().zip(seats) {
            let its = *its == seat;
            let line = self.head(one, window, cx);
            let line = line.when(before, |d| d.border_t_1().border_color(p.line));
            before |= its;
            lines = lines.child(presence(id(part, &one.provider.name), its, line));
        }
        presence(part, before, lines).space(space::MD)
    }

    fn forges(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let section = self.sign_in.read(cx);
        let known = section.programs().is_some();
        let problem = section.problem();
        let rows = section.programs().unwrap_or_default().iter();
        let rows: Vec<SignInRow> = rows.filter(|row| !row.agent).cloned().collect();
        let rows: Vec<_> = rows
            .iter()
            .filter_map(|row| Some((row, forge(row)?)))
            .enumerate()
            .map(|(at, (row, forge))| {
                let row = self.forge(row, forge, window, cx);
                row.when(at > 0, |d| d.border_t_1().border_color(p.line))
            })
            .collect();
        let content = stack(space::MD)
            .child(crate::commands::problem_line(
                "forges-problem",
                problem,
                space::MD,
                cx,
            ))
            .child(spaced(space::MD, card(cx).children(rows)));
        group(
            "forges",
            say!("settings.subjects.programs.forges"),
            say!("settings.subjects.programs.forges_line"),
            awaiting(
                "forges-waiting",
                !known,
                Skeleton::new("forges-skeleton").h(px(96.)),
                content,
            ),
            cx,
        )
    }

    /// One forge or tracker: its state, and the one thing to do.
    fn forge(
        &mut self,
        row: &SignInRow,
        forge: Forge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = palette(cx);
        let program = row.program.clone();
        let login = Login::first(&program);
        let pending = self.sign_in.read(cx).is_pending(&login);
        let missing = !row.found && !row.checking;
        let out = row.signed_in != Some(true) && row.problem.is_none();
        let signs_in = row.found && out && !row.running && !row.checking;
        let waits = (missing || signs_in)
            .then(|| needed_said(&row.needed_by))
            .flatten();
        let failed = row.problem.is_some() && !row.checking;
        let ink = match waits.is_some() || failed {
            true => p.wait_ink(),
            false => p.faint,
        };
        let asked = Asked {
            login: login.clone(),
            title: match missing {
                true => say!("settings.subjects.programs.set_up_one", name = forge.name),
                false => say!("settings.subjects.programs.sign_in_to", name = forge.name),
            },
            called: forge.name.to_owned(),
            install: forge.page,
            ..Asked::default()
        };
        let end = if failed {
            let of = program.clone();
            Some(
                Button::secondary(
                    id("sign-in-check", &program),
                    say!("settings.subjects.programs.check"),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.sign_in
                        .update(cx, |section, cx| section.check(&of, cx))
                }))
                .into_any_element(),
            )
        } else if missing || signs_in {
            let (part, words) = match missing {
                true => ("sign-in-set-up", say!("settings.subjects.programs.set_up")),
                false => ("sign-in", say!("settings.subjects.programs.sign_in")),
            };
            Some(
                Button::secondary(id(part, &program), words)
                    .disabled(pending)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.sign_in(asked.clone(), window, cx)
                    }))
                    .into_any_element(),
            )
        } else if row.signed_in == Some(true) && !row.running && !row.checking {
            Some(
                self.forge_menu(row, login, forge.name, cx)
                    .into_any_element(),
            )
        } else {
            None
        };
        let line = |part: &'static str| {
            let of = program.clone();
            move |words: SharedString| {
                div()
                    .id(id(part, &of))
                    .reads(words.clone())
                    .text_detail()
                    .text_color(ink)
                    .child(words)
                    .test_support()
                    .into_any_element()
            }
        };
        let why = row.reason().map(|why| {
            let words: AnyElement = command_row(
                format!("sign-in-reason-{program}"),
                SharedString::from(why.to_owned()),
                p,
            );
            // Under the words, past the logo.
            div()
                .pl(space::XL + space::MD)
                .pb(space::MD)
                .child(self.details(&program, words, cx))
        });
        let has_why = why.is_some();
        let why = presence(
            id("sign-in-details-block", &program),
            has_why,
            div().children(why),
        );
        let has_end = end.is_some();
        let end = beside(
            id("sign-in-action", &program),
            has_end,
            BESIDE,
            div().children(end),
            window,
            cx,
        );
        div()
            .child(
                div()
                    .id(id("sign-in-row", &program))
                    .role(Role::ListItem)
                    .aria_label(forge.name)
                    .py(step::SNUG)
                    .flex()
                    .items_center()
                    .gap(space::MD)
                    .child(
                        icon(forge.logo)
                            .flex_none()
                            .size(space::XL)
                            .text_color(p.text),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_interface().child(forge.name))
                            .child(changing(
                                id("sign-in-state-change", &program),
                                forge_said(row),
                                line("sign-in-state"),
                            ))
                            .child(presence_of(
                                id("sign-in-needed-block", &program),
                                waits.map(SharedString::from),
                                line("sign-in-needed"),
                            )),
                    )
                    .children(end)
                    .test_support(),
            )
            .child(why)
    }

    fn forge_menu(
        &mut self,
        row: &SignInRow,
        login: Login,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> Entity<Menu> {
        let program = row.program.clone();
        // The command's name and its version are for who asks.
        let command = match &row.version {
            Some(version) => format!("{program} {version}"),
            None => program.clone(),
        };
        let this = cx.entity().downgrade();
        let again = this.clone();
        self.menu(id("forge-more", &program), command.clone(), cx, |menu| {
            let of = program.clone();
            let check = say!("settings.subjects.programs.check");
            menu.entry(
                id("sign-in-check", &program),
                check,
                Some(Icon::Restart),
                move |_, cx| {
                    again
                        .update(cx, |this, cx| {
                            this.sign_in
                                .update(cx, |section, cx| section.check(&of, cx))
                        })
                        .ok();
                },
            )
            .detail(command)
            .entry(
                id("sign-out", &program),
                say!("settings.subjects.programs.sign_out"),
                Some(Icon::Close),
                move |_, cx| {
                    let login = login.clone();
                    this.update(cx, |this, cx| {
                        this.sign_in.update(cx, |section, cx| {
                            section.sign_out(login, name.to_owned(), cx)
                        })
                    })
                    .ok();
                },
            )
        })
    }
}

impl Render for Programs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let thinking = self.thinking(window, cx);
        let forges = self.forges(window, cx);
        let removal = AccountsSection::confirmation(&self.accounts, cx);
        let leaves = SignInSection::confirmation(&self.sign_in, cx);
        div()
            .text_color(palette(cx).text)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::XXL)
                    .child(enter(
                        "enter-programs-thinking",
                        0,
                        place("providers", thinking),
                    ))
                    .child(enter("enter-programs-forges", 1, place("forges", forges))),
            )
            .child(removal)
            .child(leaves)
    }
}

// ── The parts of the page ──────────────────────────────────────────────────────────────────────

/// What stands beside words on their line, and comes and goes: it unfolds to its own width, never
/// more than `widest`, and fades in. A `presence` there would take the whole line from the words.
fn beside(
    key: ElementId,
    shown: bool,
    widest: Pixels,
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> Option<Div> {
    let shown = fade(key, shown, PANEL, window, cx);
    (shown > 0.).then(|| {
        div()
            .flex_none()
            .when(shown < 1., |d| {
                d.max_w(widest * shown).overflow_hidden().opacity(shown)
            })
            .child(content)
    })
}

/// The mark of who makes a program.
fn mark(program: &str) -> gpui_kit::Svg {
    icon(crate::brands::mark(program).unwrap_or(glyphs::PROGRAM)).flex_none()
}

/// A group of the page: its title and its sentence, over its cards.
fn group(
    key: &'static str,
    title: &'static str,
    sentence: &'static str,
    content: impl IntoElement,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let part = |part: &str| ElementId::Name(format!("{key}-{part}").into());
    let said = part("sentence");
    div()
        .flex()
        .flex_col()
        .gap(space::MD)
        .child(
            div()
                .px(space::LG)
                .child(
                    div()
                        .id(part("title"))
                        .reads(title)
                        .text_heading()
                        .child(title)
                        .test_support(),
                )
                .child(changing(part("sentence-change"), sentence, move |words| {
                    div()
                        .id(said)
                        .reads(words.clone())
                        .text_detail()
                        .text_color(p.mute)
                        .child(words)
                        .test_support()
                        .into_any_element()
                })),
        )
        .child(content)
        .into_any_element()
}

fn card(cx: &App) -> Div {
    div()
        .px(space::LG)
        .rounded(radius::CARD)
        .bg(palette(cx).card)
}

/// A limit: its length and how much of it is used, when it is back, and its bar, which waits for
/// nobody until it is nearly full. The kit's `Progress` is in the accent and never goes back.
fn meter(key: &str, limit: &Limit, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = palette(cx);
    let share = limit.used.min(100) as f32 / 100.;
    let ink = match limit.used > HOT {
        true => p.wait,
        false => p.text.opacity(0.6),
    };
    let used = id("account-limit", &format!("{key}-used"));
    let back = limit.resets_at.filter(|_| limit.used > 0);
    let back = back.and_then(back_said).map(SharedString::from);
    let words = changing(
        id("account-limit-change", key),
        limit.name.clone(),
        move |words| {
            div()
                .id(used)
                .noted(words.clone())
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(words)
                .test_support()
                .into_any_element()
        },
    );
    let back = back.map(|back| {
        div()
            .flex_none()
            .whitespace_nowrap()
            .text_color(p.faint)
            .child(back)
    });
    let bar = changing(
        id("account-limit-bar", key),
        limit.used.to_string(),
        move |_| {
            div()
                .h(space::XS)
                .rounded_full()
                .bg(p.card2)
                .child(div().h_full().w(relative(share)).rounded_full().bg(ink))
                .into_any_element()
        },
    );
    let whole = SharedString::from(limit.whole.clone());
    let meter = div()
        .id(id("account-limit", key))
        .reads(whole.clone())
        .w(METER)
        .flex()
        .flex_col()
        .gap(space::XS)
        .text_small()
        .text_color(p.mute)
        .child(
            div()
                .flex()
                .justify_between()
                .gap(space::SM)
                .child(div().flex_1().min_w_0().child(words))
                .children(back),
        )
        .child(bar);
    tipped(meter, whole, 20., window, cx).into_any_element()
}
