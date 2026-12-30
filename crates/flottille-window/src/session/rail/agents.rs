//! The agents of the panel: a row on another machine, a bot's agent, their menus.

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius, step};
use crate::glyphs;
use crate::state::AgentState;
use std::rc::Rc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::HOVER;
use gpui_design_system::{
    Button, Icon, Menu, Palette, Type, changed, changing, fade, hoverable, palette, presence,
    selectable, space, tipped_when_cut, with_menu,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _, WeakEntity, Window, div,
    px,
};

use super::RAIL_ROW;
use super::tie::{FIRST_LINE, Lines, REMOTE_MARK, Turn, mark_column, second_line_column, tied};
use crate::session::SessionPage;
use crate::session::launched::Launch;
use crate::session::menu::{COMPACT, DETACH, PIN_ENTRY, RELOAD_TOOLS};
use crate::shell::Shell;
use flottille_protocol::usage_limits::Room;

/// The ink the words of a launch's row take while they ask: that of the mark of what it waits
/// for, and, when nothing here names it, that of its own mark, which says the user is needed
/// there (`server · needs you`); else the muted one.
pub(in crate::session) fn launch_ink(
    p: &Palette,
    asked: Option<AgentState>,
    mark: AgentState,
) -> gpui_kit::Hsla {
    asked
        .or((mark == AgentState::NeedsYou).then_some(mark))
        .map_or(p.faint, |state| state.colors(p).0)
}

/// The row of a session or a child this tree started on another machine, in the rail's Agents:
/// its machine's icon in its colour, its title, and the machine and its state. A click brings
/// that machine in front on it. It unfolds as it comes and folds away as it goes, and fades while
/// its machine is off. A session it leads says there too what it waits for, in place of its state,
/// and its failing pull request (`led`), as the row of one of this machine does, and sits under
/// its pilot as its child does, indented and joined by its branch line (`branch`).
pub(super) fn remote_row(
    remote: &crate::model::RemoteAgent,
    present: bool,
    led: Option<crate::leads::Facts>,
    branch: Option<(&Lines, u64)>,
    (shell, page): (Option<WeakEntity<Shell>>, WeakEntity<SessionPage>),
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let id = format!("rail-remote-{}", remote.agent);
    let off = fade(format!("{id}-off"), remote.offline, HOVER, window, cx);
    let (waits, ink) = match led {
        Some(led) => (led.waits, led.ink),
        None => (None, None),
    };
    // Its words take the ink of the mark of what it waits for, and give it back as it ends.
    let asks = waits.is_some() || remote.mark == AgentState::NeedsYou;
    let asking = fade(format!("{id}-asks"), asks, HOVER, window, cx);
    let ink = launch_ink(&p, ink, remote.mark);
    let said = SharedString::from(format!(
        "{} · {}",
        remote.machine,
        waits.as_deref().unwrap_or(&remote.state)
    ));
    let said_id = match waits {
        Some(_) => crate::leads::led_waits_id(&remote.key),
        None => ElementId::Name(format!("{id}-state").into()),
    };
    let shown = changed(
        &ElementId::Name(format!("{id}-said").into()),
        &said,
        window,
        cx,
    );
    let words = tipped_when_cut(
        div()
            .id(ElementId::Name(format!("{id}-words").into()))
            .mono_small()
            .text_color(mix(p.faint, ink, asking))
            .text_ellipsis()
            .overflow_hidden()
            .opacity(shown)
            .child(said.clone()),
        said.clone(),
        window,
        cx,
    );
    let state = div().id(said_id).reads(said).child(words).test_support();
    // One launched here by an agent of another machine is read here.
    let machine = (!remote.here).then(|| remote.machine.clone());
    let launch = Launch {
        key: remote.key.clone(),
        agent: remote.agent.clone(),
        launcher: remote.caller.clone(),
        title: remote.title.clone(),
        lasting: remote.kind != "child",
    };
    let mark = crate::machines::mark(
        format!("{id}-mark"),
        &remote.icon,
        &remote.colour,
        REMOTE_MARK,
        window,
        cx,
    );
    let row = div()
        .id(ElementId::Name(format!("{id}-row").into()))
        .aria_label(SharedString::from(format!(
            "{} on {}",
            remote.title, remote.machine
        )))
        .w_full()
        .h(px(RAIL_ROW))
        .flex()
        .items_center()
        .gap(space::SM)
        .pl(space::SM)
        .pr(space::XS)
        .rounded(radius::CONTROL)
        .opacity(1.0 - 0.45 * off)
        .cursor_pointer()
        .child(
            div()
                .flex_1()
                .min_w_0()
                // Its icon on the first line, where its turn meets it (#1641); each line clips
                // its own words, and the icon's pulse is not clipped.
                .child(
                    div()
                        .h(px(FIRST_LINE))
                        .flex()
                        .items_center()
                        .child(mark_column(mark))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .medium()
                                .text_interface()
                                .text_ellipsis()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(SharedString::from(remote.title.clone())),
                        ),
                )
                .child(second_line_column(state)),
        )
        // It opens in its launcher's page, as an agent of its tree does, read on its machine
        // (#1537).
        .presses(move |_, _, cx| {
            if let (Some(shell), Some(page)) = (&shell, page.upgrade()) {
                let (machine, launch) = (machine.clone(), launch.clone());
                shell
                    .update(cx, |shell, cx| {
                        shell.show_launch(&page, machine, launch, cx)
                    })
                    .ok();
            }
        });
    let named = div()
        .id(ElementId::Name(id.clone().into()))
        .noted(SharedString::from(format!(
            "{} on {}",
            remote.title, remote.machine
        )))
        .when(branch.is_some(), |d| d.flex_1().min_w_0())
        .child(hoverable(row, move |d, t| d.bg(p.hover.opacity(t))))
        .test_support();
    let named = match branch {
        Some((tie, depth)) => {
            // A machine's icon is drawn at 13 px, below.
            let turn = Turn {
                second: 1.,
                glyph: REMOTE_MARK,
            };
            tied(&remote.key, depth, Some(turn), tie, p, named, cx).into_any_element()
        }
        None => named.into_any_element(),
    };
    presence(
        ElementId::Name(format!("{id}-block").into()),
        present,
        named,
    )
    .into_any_element()
}

/// The menu of the root's row in the rail, opened with a right click or from the keyboard: each
/// action has its own icon, and Detach is there while an agent that started the session
/// (`detach`) still has it, as in the sidebar.
pub(super) fn agent_menu(
    page: &WeakEntity<SessionPage>,
    detach: Option<&str>,
    pinned: bool,
    places: &[Room],
    waits: bool,
    cx: &mut Context<Menu>,
) -> Menu {
    let (reloader, compactor, pinner, detacher, ender) = (
        page.clone(),
        page.clone(),
        page.clone(),
        page.clone(),
        page.clone(),
    );
    let mut menu = Menu::new("rail-agent-menu", "Session actions", cx)
        .context()
        .entry(
            "rail-agent-reload-tools",
            RELOAD_TOOLS,
            Some(Icon::Restart),
            move |_, cx| {
                reloader.update(cx, |page, cx| page.reload_tools(cx)).ok();
            },
        )
        .entry(
            "rail-agent-compact",
            COMPACT,
            Some(Icon::Fold),
            move |_, cx| {
                compactor.update(cx, |page, cx| page.compact(cx)).ok();
            },
        )
        .switch(
            "rail-agent-pin",
            PIN_ENTRY,
            Some(glyphs::PIN),
            pinned,
            move |_, cx| {
                pinner.update(cx, |page, cx| page.pin(cx)).ok();
            },
        );
    let goer = page.clone();
    menu = crate::limit_bar::place_entries(menu, "rail-agent", places, waits, move |place, cx| {
        goer.update(cx, |page, cx| page.go_on(place, cx)).ok();
    });
    if let Some(by) = detach {
        menu = menu
            .entry(
                "rail-agent-detach",
                DETACH,
                Some(Icon::Detach),
                move |_, cx| {
                    detacher.update(cx, |page, cx| page.detach(cx)).ok();
                },
            )
            .detail(by.to_owned());
    }
    menu.entry(
        "rail-agent-end",
        "End session…",
        Some(glyphs::STOP),
        move |_, cx| {
            ender.update(cx, |page, cx| page.ask_end(cx)).ok();
        },
    )
}

/// What an entry of a menu, or a click, does.
pub(super) type Act = Rc<dyn Fn(&mut App)>;

/// The "⋯" of one of a bot's agents in its rail: its conversation opens, or it stops.
pub(super) fn bot_agent_menu(agent: &str, open: Act, stop: Act, cx: &mut Context<Menu>) -> Menu {
    // Its list opens on a right click, and from the row's "⋯" button: no trigger of its own.
    Menu::new(
        ElementId::Name(format!("rail-agent-menu-{agent}").into()),
        "Agent actions",
        cx,
    )
    .context()
    .entry(
        ElementId::Name(format!("rail-agent-menu-{agent}-open").into()),
        "Open its conversation",
        None,
        move |_, cx| open(cx),
    )
    .entry(
        ElementId::Name(format!("rail-agent-menu-{agent}-stop").into()),
        "Stop",
        None,
        move |_, cx| stop(cx),
    )
}

/// A bot's agent in its rail, of this machine or another: what [`bot_agent_row`] draws.
pub(super) struct BotAgentRow {
    /// Its row's key: its id, or the key of a launch of another machine.
    pub(super) id: String,
    pub(super) name: SharedString,
    /// What it runs on and does (`laptop · running` for one of another machine).
    pub(super) said: SharedString,
    pub(super) mark: AnyElement,
    pub(super) selected: bool,
    /// Drawn: false while it unfolds in or folds away.
    pub(super) present: bool,
    pub(super) menu: Option<Entity<Menu>>,
    /// What a click on it does: its conversation opens.
    pub(super) open: Act,
}

/// A bot's agent, as the prototype draws it, whatever machine it runs on: its mark, its whole
/// name over the row's width, what it runs on and does under it, and its "⋯" at the right end on
/// hover and while its menu is open, its list on a right click too.
pub(super) fn bot_agent_row(row: BotAgentRow, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = palette(cx);
    let BotAgentRow {
        id,
        name,
        said,
        mark,
        selected,
        present,
        menu,
        open,
    } = row;
    let line = div()
        .id(ElementId::Name(format!("rail-row-{id}").into()))
        .aria_label(name.clone())
        .aria_selected(selected)
        .flex()
        .items_start()
        .gap(space::SM)
        .px(space::SM)
        .py(space::XS)
        .rounded(radius::CONTROL)
        .cursor_pointer()
        .child(
            div()
                .id(ElementId::Name(format!("rail-mark-{id}").into()))
                .mt(step::HAIR)
                .flex_none()
                .child(mark)
                .test_support(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id(ElementId::Name(format!("rail-name-{id}").into()))
                        .medium()
                        .text_interface()
                        .noted(name.clone())
                        .child(name)
                        .test_support(),
                )
                .child(
                    div()
                        .id(ElementId::Name(format!("rail-said-{id}").into()))
                        .mono_small()
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(changing(
                            ElementId::Name(format!("rail-said-{id}-fade").into()),
                            said,
                            |said| div().child(said).into_any_element(),
                        ))
                        .test_support(),
                ),
        )
        .presses(move |_, _, cx| open(cx));
    let (line, lit) = match &menu {
        Some(menu) => with_menu(line, menu, window, cx),
        None => (line, 0.),
    };
    // Its "⋯": its click is its own, never the row's.
    let more = menu.map(|menu| {
        div()
            .id(ElementId::Name(format!("rail-agent-more-{id}").into()))
            .flex_none()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                Button::icon(
                    ElementId::Name(format!("rail-agent-more-{id}-button").into()),
                    Icon::More,
                    "Agent actions",
                )
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    menu.update(cx, |menu, cx| menu.open(window, cx));
                }),
            )
            .test_support()
    });
    let drawn = selectable(line, selected, move |d, hover, chosen| {
        d.bg(mix(p.hover.opacity(hover.max(lit)), p.card2, chosen))
            .children(more.map(|more| div().flex_none().opacity(hover.max(lit)).child(more)))
    })
    .into_any_element();
    presence(
        ElementId::Name(format!("rail-agent-item-{id}").into()),
        present,
        div()
            .id(ElementId::Name(format!("rail-agent-{id}").into()))
            .child(drawn)
            .test_support(),
    )
    .into_any_element()
}

/// The machine of a launch of another machine, `None` when it runs here, and its launch as the
/// page shows it.
pub(super) fn remote_launch(remote: &crate::model::RemoteAgent) -> (Option<String>, Launch) {
    (
        (!remote.here).then(|| remote.machine.clone()),
        Launch {
            key: remote.key.clone(),
            agent: remote.agent.clone(),
            launcher: remote.caller.clone(),
            title: remote.title.clone(),
            lasting: remote.kind != "child",
        },
    )
}

/// Shows the launch of another machine in its launcher's page, read on its machine (#1537).
pub(super) fn show_remote(
    shell: &Option<WeakEntity<Shell>>,
    page: &WeakEntity<SessionPage>,
    machine: &Option<String>,
    launch: &Launch,
    cx: &mut App,
) {
    if let (Some(shell), Some(page)) = (shell, page.upgrade()) {
        let (machine, launch) = (machine.clone(), launch.clone());
        shell
            .update(cx, |shell, cx| {
                shell.show_launch(&page, machine, launch, cx)
            })
            .ok();
    }
}
