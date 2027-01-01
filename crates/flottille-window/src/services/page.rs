//! The local services as a subject of the settings of their machine: each one a line that says
//! whether it is on, started and stopped there, which unfolds what it is made of (its address, its
//! command, what it starts first, what uses it) and the last things it said. It is the machine's
//! page of services ([`super::ServicesPage`]) drawn for the settings: the same list, the same
//! form, the same asks.
//!
//! What moves: a line comes, goes and unfolds; the words of its state fade to the new ones; its
//! last lines unfold as they come.

use gpui_design_system::{
    Button, Confirm, EmptyLine, Icon, Item, LabelledLine, ListCard, ListRow, TextStep, Type as _,
    Unfolding, changing, hoverable, icon, look, palette, presence, presence_of, space,
};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div,
};

use super::{ServiceInfo, ServicesPage, said::Said};
use crate::a11y::Told as _;
use crate::commands::problem_line;
use crate::design::{Scale as _, radius};
use crate::glyphs;
use crate::project_settings::Reveal;
use crate::runs::{CommandOutput, address_link};
use crate::sentences::say;
use crate::settings::subject::place;
use crate::vault::page::headed;

/// How many of its last lines an unfolded service shows.
const LAST: usize = 3;

/// The last lines of an output, without their colours.
fn last_of(output: &CommandOutput) -> Vec<String> {
    let from = output.lines.len().saturating_sub(LAST);
    let last = output.lines[from..].iter();
    last.map(|line| flottille_core::ansi::strip(line)).collect()
}

/// `names` in one sentence, the last after `and`.
fn named(names: &[String]) -> String {
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => say!(
            "settings.subjects.services.and",
            first = rest.join(", "),
            last = last
        ),
    }
}

/// The tasks that need the service, as a sentence names them: `api of app`.
fn tasks_of(info: &ServiceInfo) -> Vec<(String, String)> {
    let tasks = |(project, tasks): &(String, Vec<String>)| {
        let project = project.clone();
        let tasks = tasks.clone().into_iter();
        tasks.map(move |task| (project.clone(), task))
    };
    info.needed_by.iter().flat_map(tasks).collect()
}

fn task_said(project: &str, task: &str) -> String {
    say!(
        "settings.subjects.services.task",
        task = task,
        project = project
    )
}

impl ServicesPage {
    /// Whether it is shown in the settings.
    pub fn in_settings(&self) -> bool {
        self.in_settings
    }

    /// The panel of what a service says.
    pub fn said(&self) -> &Entity<Said> {
        &self.said
    }

    /// What slides in over the settings with it.
    pub(crate) fn said_drawer(&self) -> &Entity<gpui_design_system::Drawer> {
        &self.said_drawer
    }

    /// The settings show the machine's services: they are read, and followed while they are there.
    pub(crate) fn enter_settings(&mut self, cx: &mut Context<Self>) {
        if !self.in_settings {
            self.in_settings = true;
            // Their words are the page's they are drawn on.
            self.menus.clear();
            self.opened(cx);
        }
        self.follow(cx);
    }

    /// The settings show something else: nothing is read any more.
    pub(crate) fn leave_settings(&mut self, cx: &mut Context<Self>) {
        if self.in_settings {
            self.close_said(cx);
            self.in_settings = false;
            self.menus.clear();
            self.follow(cx);
        }
    }

    /// Whether what changes on its machine is asked for: this machine tells its own.
    pub(super) fn asks_what_changes(&self) -> bool {
        self.in_settings && self.shell.machine().is_some()
    }

    /// The service `name` unfolds or folds away; unfolded, what it said last is read.
    pub fn unfold(&mut self, name: &str, open: bool, cx: &mut Context<Self>) {
        match open {
            true => self.unfolded.insert(name.to_owned()),
            false => self.unfolded.remove(name),
        };
        self.read_last(cx);
        self.follow(cx);
        cx.notify();
    }

    /// The runs of the services unfolded in the settings.
    fn unfolded_runs(&self) -> impl Iterator<Item = (&ServiceInfo, &String)> {
        let listed = self.listed.iter().flatten();
        listed
            .filter(|info| self.in_settings && self.unfolded.contains(&info.name))
            .filter_map(|info| Some((info, info.run.as_ref()?)))
    }

    /// The runs whose output is on the screen and goes on.
    pub(super) fn followed(&self) -> Vec<String> {
        let mut runs: Vec<String> = self.watching.iter().cloned().collect();
        for (info, run) in self.unfolded_runs() {
            if info.runs() && !runs.contains(run) {
                runs.push(run.clone());
            }
        }
        runs
    }

    /// Reads what every unfolded service said last, one that ended too.
    pub(super) fn read_last(&self, cx: &mut App) {
        for (_, run) in self.unfolded_runs() {
            self.read_run(run.clone(), cx);
        }
    }

    /// Whether an `output` of the daemon changes what is shown: the page is touched only then.
    pub(crate) fn hears(&self, output: &CommandOutput, cx: &App) -> bool {
        !self.in_settings
            || self.last_said.get(&output.row.run) != Some(&last_of(output))
            || self.said.read(cx).takes(output)
    }

    /// Whether the list, read each second of another machine, says what is shown already.
    pub(crate) fn knows(&self, listed: &Result<Vec<ServiceInfo>, String>, cx: &App) -> bool {
        self.asks_what_changes()
            && self.problem.is_none()
            && !self.unread.is_waiting(cx)
            && listed.as_ref().ok() == self.listed.as_ref()
    }

    /// What the daemon gave of a run's output: to its line and to the panel, each only when it
    /// says something new.
    pub(super) fn heard(&mut self, output: CommandOutput, cx: &mut Context<Self>) {
        let last = last_of(&output);
        if self.last_said.get(&output.row.run) != Some(&last) {
            self.last_said.insert(output.row.run.clone(), last);
            cx.notify();
        }
        if self.said.read(cx).takes(&output) {
            self.said.update(cx, |said, cx| said.set(output, cx));
        }
    }

    /// Opens all that a service says, at the right.
    pub fn open_said(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let run = (self.listed.iter().flatten())
            .find(|info| info.name == name)
            .and_then(|info| info.run.clone());
        let Some(run) = run else {
            return;
        };
        self.said
            .update(cx, |said, cx| said.open(name, &run, window, cx));
        self.said_of = Some(name.to_owned());
        self.watching = Some(run);
        self.said_drawer
            .update(cx, |drawer, cx| drawer.show(window, cx));
        self.read_output(cx);
        self.follow(cx);
    }

    pub(crate) fn close_said(&mut self, cx: &mut Context<Self>) {
        if self.said_of.take().is_some() {
            self.watching = None;
            self.said_drawer.update(cx, |drawer, cx| drawer.close(cx));
            self.follow(cx);
        }
    }

    /// The list was read: a service started again is followed in its new run, and what the
    /// unfolded ones said last is read.
    pub(super) fn listed_in_settings(&mut self, cx: &mut Context<Self>) {
        let run = self.said_of.as_ref().and_then(|name| {
            let mut listed = self.listed.iter().flatten();
            listed.find(|info| info.name == *name)?.run.clone()
        });
        if let Some(run) = run
            && self.watching.as_ref() != Some(&run)
        {
            self.said.update(cx, |said, cx| said.follow(&run, cx));
            self.watching = Some(run);
            self.read_output(cx);
        }
        self.read_last(cx);
        self.follow(cx);
    }

    /// Its page in the settings.
    pub(super) fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let drawn = self.drawn(cx);
        let count = self.rows.len();
        let empty = self.listed.as_ref().is_some_and(Vec::is_empty);
        let mut card = div()
            .id("service-list")
            .flex()
            .flex_col()
            .bg(p.card)
            .rounded(radius::CARD)
            .overflow_hidden();
        for (at, (key, placement, info)) in drawn.into_iter().enumerate() {
            let line = (at > 0).then(|| div().flex_none().h(look().border).bg(p.line));
            let row = div()
                .flex()
                .flex_col()
                .children(line)
                .child(self.line(&info, window, cx));
            card = card.child(Item::new(
                ElementId::Name(format!("service-item-{key}").into()),
                placement,
                row,
            ));
        }
        let new = Button::secondary("add-service", say!("settings.subjects.services.new"))
            .leading(Icon::Plus)
            .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx)));
        let section = headed(
            "services",
            None,
            Some(say!("settings.subjects.services.sentence")),
            Some(new),
            div()
                .flex()
                .flex_col()
                .child(presence(
                    "service-list-block",
                    count > 0,
                    card.test_support(),
                ))
                .child(presence(
                    "no-services-block",
                    empty,
                    EmptyLine::new(
                        "no-services",
                        glyphs::SERVICE,
                        say!("settings.subjects.services.none"),
                    ),
                ))
                .child(problem_line(
                    "services-problem",
                    self.problem.clone(),
                    space::MD,
                    cx,
                )),
            cx,
        );
        let brought = self.brought(cx);
        div()
            .id("services-subject")
            .flex()
            .flex_col()
            .text_color(p.text)
            .child(place("services", section))
            .child(
                presence(
                    "tunnels-section-block",
                    !self.tunnel_rows.is_empty(),
                    brought,
                )
                .space(space::XXL),
            )
            .child(self.form.clone())
            .child(self.ask_removal(cx))
            .child(self.ask_stop(cx))
            .test_support()
            .into_any_element()
    }

    /// What a service's line says of it, and whether it is something to look at.
    fn state_words(info: &ServiceInfo) -> (String, bool) {
        let without = named(&info.needs_stopped);
        match info.state.as_str() {
            "starting" if !without.is_empty() => (
                say!("settings.subjects.services.state.waits", name = without),
                false,
            ),
            "starting" => (
                say!("settings.subjects.services.state.starting").into(),
                false,
            ),
            "ready" | "running" if !without.is_empty() => (
                say!("settings.subjects.services.state.without", name = without),
                true,
            ),
            "ready" | "running" => (say!("settings.subjects.services.state.on").into(), false),
            "outside" => (
                say!("settings.subjects.services.state.outside").into(),
                false,
            ),
            "failed" => (
                info.why
                    .as_deref()
                    .filter(|why| !why.is_empty())
                    .map(super::capitalized)
                    .unwrap_or_else(|| say!("settings.subjects.services.state.failed").into()),
                true,
            ),
            _ => (say!("settings.subjects.services.state.off").into(), false),
        }
    }

    /// A service's line, and what it unfolds.
    fn line(
        &mut self,
        info: &ServiceInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let name = info.name.clone();
        let id = |part: &str| ElementId::Name(format!("service-{part}-{name}").into());
        let mark = self.state_mark(info, window, cx);
        let menu = self.menu(&name, cx);
        let (words, look_at) = Self::state_words(info);
        let ink = match (info.state.as_str(), look_at) {
            ("failed", _) => p.fail,
            (_, true) => p.wait_ink(),
            _ => p.mute,
        };
        let words_id = id("words");
        let said = div()
            .py(space::SM)
            .flex()
            .flex_col()
            .child(
                div()
                    .text_interface()
                    .medium()
                    .text_color(p.text)
                    .child(SharedString::from(name.clone())),
            )
            .child(changing(
                id("words-change"),
                SharedString::from(words),
                move |words| {
                    div()
                        .id(words_id.clone())
                        .reads(words.clone())
                        .text_detail()
                        .text_color(ink)
                        .child(words)
                        .test_support()
                        .into_any_element()
                },
            ));
        let start = match info.state.as_str() {
            "failed" => say!("settings.subjects.services.again"),
            _ => say!("settings.subjects.services.start"),
        };
        let stop = say!("settings.subjects.services.stop");
        let act = (info.state != "outside").then(|| self.act_button(info, start, stop, window, cx));
        let facts = self.facts(info, window, cx);
        let this = cx.entity().downgrade();
        let toggled = name.clone();
        Unfolding::new(
            ElementId::Name(format!("service-{name}").into()),
            self.unfolded.contains(&name),
        )
        .label(SharedString::from(name.clone()))
        .leading(mark)
        .line(said)
        .trailing(
            div()
                .flex()
                .items_center()
                .gap(space::SM)
                .children(act)
                .child(menu),
        )
        .body(facts)
        .on_toggle(move |open, _, cx| {
            this.update(cx, |this, cx| this.unfold(&toggled, open, cx))
                .ok();
        })
        .into_any_element()
    }

    /// What a service is made of, one line each, and the last things it said.
    fn facts(
        &self,
        info: &ServiceInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = palette(cx);
        let name = info.name.clone();
        let id = |part: &str| ElementId::Name(format!("service-{part}-{name}").into());
        let fact = |part: &str, glyph: Icon, label: &'static str, value: String| {
            let value = SharedString::from(value);
            LabelledLine::new(id(part), glyph, label, value.clone()).child(value)
        };
        let run = info.run.clone();
        let address = info.address.as_ref().map(|url| {
            LabelledLine::new(
                id("address"),
                glyphs::GLOBE,
                say!("settings.subjects.services.address"),
                SharedString::from(url.clone()),
            )
            .child(address_link(
                id("link"),
                url,
                TextStep::Code,
                move |url, cx| crate::tunnels::open_address(run.as_deref(), url, cx),
                window,
                cx,
            ))
        });
        let folder = info.folder.clone().unwrap_or_else(|| "~".to_owned());
        let first = (!info.needs.is_empty()).then(|| {
            fact(
                "needs",
                glyphs::SERVICE,
                say!("settings.subjects.services.first"),
                named(&info.needs),
            )
        });
        let note = |part: &str, said: Option<String>| {
            let said_id = id(part);
            presence_of(
                id(&format!("{part}-line")),
                said.map(SharedString::from),
                move |said| {
                    div()
                        .id(said_id.clone())
                        .reads(said.clone())
                        .text_detail()
                        .text_color(p.mute)
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            )
            .space(space::XS)
        };
        div()
            .id(id("facts"))
            .flex()
            .flex_col()
            .pr(space::MD)
            .pb(space::SM)
            .children(address)
            .child(fact(
                "line",
                Icon::Terminal,
                say!("settings.subjects.services.runs"),
                info.line.clone(),
            ))
            .child(fact(
                "folder",
                Icon::Folder,
                say!("settings.subjects.services.folder"),
                folder,
            ))
            .children(first)
            .child(self.used_by(info, cx))
            .child(note(
                "asks",
                (info.ask_before_running)
                    .then(|| say!("settings.subjects.services.asks").to_owned()),
            ))
            .child(note(
                "outside",
                (info.state == "outside")
                    .then(|| say!("settings.subjects.services.outside").to_owned()),
            ))
            .child(self.last_words(info, cx))
            .test_support()
    }

    /// The tasks that start the service, each leading to its project's tasks.
    fn used_by(&self, info: &ServiceInfo, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let id = ElementId::Name(format!("service-needed-{}", info.name).into());
        let label = say!("settings.subjects.services.used_by");
        let tasks = tasks_of(info);
        if tasks.is_empty() {
            let said = say!("settings.subjects.services.unused");
            return LabelledLine::new(id, Icon::Play, label, said)
                .child(said)
                .into_any_element();
        }
        let words = |(project, task): &(String, String)| match info.task_runs(project, task) {
            true => say!(
                "settings.subjects.services.task_running",
                task = task,
                project = project
            ),
            false => task_said(project, task),
        };
        let said: Vec<String> = tasks.iter().map(words).collect();
        let links = tasks.iter().zip(&said).map(|((project, task), words)| {
            let (shell, to) = (self.shell.clone(), project.clone());
            hoverable(
                div()
                    .id(ElementId::Name(
                        format!("service-used-{}-{project}-{task}", info.name).into(),
                    ))
                    .aria_label(SharedString::from(words.clone()))
                    .cursor_pointer()
                    .underline()
                    .presses(move |_, window, cx| {
                        shell
                            .update(cx, |shell, cx| {
                                shell.open_project_settings_at(&to, Reveal::Tasks, window, cx)
                            })
                            .ok();
                    })
                    .child(SharedString::from(words.clone())),
                move |d, t| d.text_color(gpui_design_system::color::mix(p.mute, p.text, t)),
            )
        });
        LabelledLine::new(id, Icon::Play, label, SharedString::from(named(&said)))
            .child(div().flex().flex_wrap().gap_x(space::MD).children(links))
            .into_any_element()
    }

    /// The last lines a service that is on or failed said, and what opens all of them.
    fn last_words(&self, info: &ServiceInfo, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let name = info.name.clone();
        let id = |part: &str| ElementId::Name(format!("service-{part}-{name}").into());
        let last = (info.run.as_ref())
            .filter(|_| info.runs() || info.state == "failed")
            .and_then(|run| self.last_said.get(run))
            .filter(|lines| !lines.is_empty())
            .map(|lines| SharedString::from(lines.join("\n")));
        let lines_id = id("last");
        let opened = name.clone();
        presence(
            id("said-block"),
            info.run.is_some(),
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(presence_of(id("last-block"), last, move |lines| {
                    div()
                        .id(lines_id.clone())
                        .reads(lines.clone())
                        .w_full()
                        .px(space::MD)
                        .py(space::SM)
                        .rounded(radius::CONTROL)
                        .bg(p.field)
                        .mono_small()
                        .text_color(p.mute)
                        .child(lines)
                        .test_support()
                        .into_any_element()
                }))
                .child(
                    Button::quiet(id("output"), say!("settings.subjects.services.all")).on_click(
                        cx.listener(move |this, _, window, cx| this.open_said(&opened, window, cx)),
                    ),
                ),
        )
        .space(space::SM)
        .into_any_element()
    }

    /// What runs on another machine and is opened at an address of this one.
    fn brought(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        let p = palette(cx);
        let mut list = ListCard::new("tunnels-list");
        for row in self.tunnel_rows.rows() {
            let (tunnel, close) = (row.value, row.value.id.clone());
            list = list.item(
                ElementId::Name(format!("tunnels-item-{}", row.key).into()),
                row.placement,
                ListRow::new(
                    ElementId::Name(format!("tunnels-row-{}", row.key).into()),
                    say!(
                        "settings.subjects.services.brought.at",
                        port = tunnel.local_port,
                        machine = tunnel.machine
                    ),
                )
                .leading(icon(glyphs::MACHINES).size(space::LG).text_color(p.faint))
                .line(say!(
                    "settings.subjects.services.brought.run",
                    run = tunnel.run,
                    port = tunnel.port
                ))
                .trailing(
                    Button::quiet(
                        ElementId::Name(format!("tunnels-row-{}-close", row.key).into()),
                        say!("settings.subjects.services.brought.close"),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.close_tunnel(&close, cx);
                    })),
                ),
            );
        }
        headed(
            "tunnels",
            Some(say!("settings.subjects.services.brought.title")),
            Some(say!("settings.subjects.services.brought.sentence")),
            None,
            list,
            cx,
        )
    }

    /// Before a stop that something running would feel: what it is.
    fn ask_stop(&self, cx: &mut Context<Self>) -> Confirm {
        let (name, needed) = &self.stop_asked;
        crate::dialogs::confirm(
            "service-stopping",
            say!("settings.subjects.services.stops", name = name),
            self.stopping.is_some(),
            cx,
        )
        .sentence(say!(
            "settings.subjects.services.stops_line",
            needed = named(needed)
        ))
        .action(say!("settings.subjects.services.stop"))
        .on_confirm(self.on_stop(cx))
        .on_cancel(self.on_kept(cx))
    }

    /// Before a removal: one that something starts first cannot be done, and says what.
    fn ask_removal(&self, cx: &mut Context<Self>) -> Confirm {
        let name = &self.asked;
        let listed = self.listed.as_deref().unwrap_or_default();
        let mut needing: Vec<String> = (listed.iter())
            .find(|info| info.name == *name)
            .map(|info| {
                let tasks = tasks_of(info);
                tasks.iter().map(|(p, t)| task_said(p, t)).collect()
            })
            .unwrap_or_default();
        let services = listed.iter().filter(|info| info.needs.contains(name));
        needing.extend(services.map(|info| info.name.clone()));
        let needed = !needing.is_empty();
        let title = match needed {
            true => say!("settings.subjects.services.still_needed", name = name),
            false => say!("settings.subjects.services.removes", name = name),
        };
        let refused = needed.then(|| {
            SharedString::from(say!(
                "settings.subjects.services.needed",
                needing = named(&needing)
            ))
        });
        crate::dialogs::confirm("service-removal", title, self.confirming.is_some(), cx)
            .sentence(say!("settings.subjects.services.removes_line"))
            .action(say!("settings.subjects.services.removes_action"))
            .refused(refused)
            .on_confirm(self.on_remove(cx))
            .on_cancel(self.on_stays(cx))
    }
}
