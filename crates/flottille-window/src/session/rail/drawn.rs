//! The panel drawn.

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius};
use crate::glyphs;
use crate::state::AgentState;
use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{
    Button, Icon, Type, awaiting, changed, changing, fade, fold_frame, follow_theme, hoverable,
    icon, palette, presence, presence_of, selectable, space, text_input, tipped, tipped_when_cut,
    toggle_id, tree_through, turning, with_menu,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt as _, Transformation, Window, div, px, radians, size,
};

use super::agents::{
    Act, BotAgentRow, bot_agent_menu, bot_agent_row, remote_launch, remote_row, show_remote,
};
use super::tie::{
    FIRST_LINE, GAUGE, Lines, MARK, REMOTE_MARK, Turn, mark_column, rail_lines,
    says_what_it_waits_for, second_line, second_line_column, through_of, tie_at, tied,
};
use super::workspace::{
    FACT_ICON, fact_line, pull_hover, pull_row, skeleton_line, workspace_skeleton,
};
use super::{
    AGENTS_LIST, AGENTS_SHARE, BotSection, RAIL_ROW, RailAgent, RailRow, SECTION_EDGE, SessionRail,
    fold_key, held_said, review_findings, review_said, tokens,
};
use crate::actions::{Command, RepositoryStatus};
use crate::coming::ComingList;
use crate::listens::ListenList;
use crate::project::removal_refused;
use crate::runs::{rail_fold, rail_section};
use crate::sentences::say;
use crate::session::RAIL;
use crate::session::about::{About, is_that_pull, pull_number, same_ticket, ticket_key};
use crate::session::column::WorkPlace;
use crate::session::menu::PINNED;
use crate::session::row::COMPACTING;
use crate::session::words::{blocked_line, blocked_tip, clock};
use crate::session_link::RepositoryFacts;

/// The share of the page the bot's work takes at most over its talk.
const OVER_SHARE: f32 = 0.4;

impl Render for SessionRail {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        crate::timings::shown_once_drawn("panel", window, cx);
        let p = palette(cx);
        // The sessions and children this tree started on other machines. A child among them that
        // reported has ended: it leaves the panel, as one of this machine (#1537).
        let remote = self
            .page
            .upgrade()
            .map(|page| page.read(cx).remote(cx))
            .unwrap_or_default();
        let now = cx.background_executor().now();
        // The live sessions and children this tree started on other machines: a row each, with
        // its machine's icon. One that is gone, or ended among its parent's, folds away with its
        // words, and is forgotten, with the lines it was in, once it has.
        let live: Vec<&crate::model::RemoteAgent> = remote.iter().collect();
        // One that comes unfolds its row into the panel (#1537); the first frame of the rail
        // draws what it holds as it is.
        for found in &live {
            let new = self
                .remote_seen
                .insert(found.key.clone(), (*found).clone())
                .is_none();
            if new && self.renders > 1 {
                self.arriving.insert(found.key.clone());
            }
            self.remote_left.remove(&found.key);
        }
        let reduce = cx.reduce_motion();
        let gone: Vec<String> = self
            .remote_seen
            .keys()
            .filter(|key| !live.iter().any(|found| &found.key == *key))
            .cloned()
            .collect();
        for key in gone {
            let left = *self.remote_left.entry(key.clone()).or_insert(now);
            if reduce || now.saturating_duration_since(left) >= PANEL {
                self.remote_seen.remove(&key);
                self.remote_left.remove(&key);
            } else {
                window.request_animation_frame();
            }
        }
        // An agent that ended keeps its row while it folds away, then leaves the panel.
        let left: Vec<String> = self
            .leaving
            .iter()
            .filter(|(_, at)| reduce || now.saturating_duration_since(**at) >= PANEL)
            .map(|(id, _)| id.clone())
            .collect();
        for id in left {
            self.leaving.remove(&id);
        }
        if !self.leaving.is_empty() {
            window.request_animation_frame();
        }
        // An agent that came unfolds its row: drawn folded until the frame that drew it so has
        // passed, however many times the rail is built meanwhile, then unfolding from nothing.
        for id in std::mem::take(&mut self.arriving) {
            if self.coming.insert(id.clone()) {
                cx.on_next_frame(window, move |rail, _, cx| {
                    rail.coming.remove(&id);
                    cx.notify();
                });
            }
        }
        let arriving = self.coming.clone();
        // A folding row still has what is under it until the fold ends.
        let open_now = self.open_keys(cx);
        let mut drawn_open = open_now.clone();
        for (parent, fold) in &mut self.ended_folds {
            if fold.motion.is_running(now) {
                window.request_animation_frame();
                drawn_open.insert(parent.clone());
            } else {
                fold.motion.settle(now);
            }
        }
        for motion in self.gauges.values_mut() {
            if motion.is_running(now) {
                window.request_animation_frame();
            } else {
                motion.settle(now);
            }
        }
        // The root alone is ended (the daemon refuses a child), and only while it is not ended.
        let endable = self.agents.iter().any(|a| {
            a.parent.is_none()
                && !matches!(
                    a.status.read(cx).state(),
                    AgentState::Failed | AgentState::Completed | AgentState::Stopped
                )
        });
        let listed = self.rows_among(&drawn_open);
        // The sessions it leads come last, as its children: those of this machine, then the
        // launches on other machines of the sessions it leads, then what its tree launched
        // there that no agent of the tree started.
        let in_tree: Vec<crate::model::RemoteAgent> = self.remote_children().cloned().collect();
        let mut seen: Vec<_> = self
            .remote_seen
            .values()
            .filter(|found| !in_tree.iter().any(|tree| tree.key == found.key))
            .cloned()
            .collect();
        seen.sort_by(|a, b| (a.kind != "led", &a.key).cmp(&(b.kind != "led", &b.key)));
        // A led session its tree holds is a row of that tree; one launched on another machine is
        // its launch's row.
        let held: HashMap<String, ()> = self
            .remote_seen
            .keys()
            .chain(self.agents.iter().map(|a| &a.id))
            .map(|key| (key.clone(), ()))
            .collect();
        self.led.sync(&held, cx);
        // The lines that tie each child to its parent, from the order the rows are drawn in.
        let mut keys: Vec<String> = listed
            .iter()
            .map(|row| match row {
                RailRow::Agent(id) | RailRow::Fold { holder: id, .. } => id.clone(),
            })
            .collect();
        let pilot = self.agents.iter().find(|a| a.depth == 0).map(|a| &a.id);
        let mut parents: Vec<Option<(&str, u64)>> = listed
            .iter()
            .map(|row| match row {
                RailRow::Agent(id) | RailRow::Fold { holder: id, .. } => self
                    .agents
                    .iter()
                    .find(|a| &a.id == id)
                    .and_then(|a| (a.depth > 0).then_some((a.parent.as_deref()?, a.depth))),
            })
            .collect();
        // A child of another machine is a child of its caller, one level under it.
        for (row, parent) in listed.iter().zip(&mut parents) {
            if let (RailRow::Agent(id), None) = (row, &*parent)
                && let Some(found) = in_tree.iter().find(|found| &found.key == id)
            {
                *parent = self
                    .agents
                    .iter()
                    .find(|a| a.id == found.caller)
                    .map(|caller| (caller.id.as_str(), caller.depth + 1));
            }
        }
        for key in self.led.keys().chain(
            seen.iter()
                .filter(|found| found.kind == "led")
                .map(|found| found.key.as_str()),
        ) {
            keys.push(key.to_owned());
            parents.push(pilot.map(|pilot| (pilot.as_str(), 1)));
        }
        // A parent's icon is on the first of its two lines; the root's second line, what it
        // waits for, unfolds and folds away, and its icon moves with it.
        let root_second = self
            .agents
            .iter()
            .find(|a| a.depth == 0)
            .map_or(0., |root| {
                let id = format!("rail-waiting-{}-lines", root.id);
                fade(id, says_what_it_waits_for(root), PANEL, window, cx)
            });
        let second_line_of = |parent: &str| match self.agents.iter().find(|a| a.id == parent) {
            Some(a) if a.depth == 0 => root_second,
            _ => 1.,
        };
        // A parent's icon as drawn in this frame, swaps included. Every agent of the rail has
        // its icon; a parent the rail does not list has none drawn, and no row of its own for a
        // line to leave from.
        let glyph_of = |id: &str| {
            self.marks
                .get(id)
                .map_or(0., |mark| mark.read(cx).drawn(cx))
        };
        let lines: HashMap<String, Lines> = keys
            .into_iter()
            .zip(
                rail_lines(&parents)
                    .into_iter()
                    .zip(&parents)
                    .map(|(mut lines, parent)| {
                        lines.parent_second_line =
                            parent.map_or(0., |(parent, _)| second_line_of(parent));
                        lines.parent_glyph = parent.map_or(MARK, |(parent, _)| glyph_of(parent));
                        lines
                    }),
            )
            .collect();
        let lines_of = |key: &str| lines.get(key).cloned().unwrap_or_default();
        // The chevrons of the rows that fold turn as what is under them folds.
        let turns: HashMap<String, f32> = listed
            .iter()
            .filter_map(|row| match row {
                RailRow::Fold { holder, .. } => {
                    Some((fold_key(holder), format!("rail-review-{holder}")))
                }
                RailRow::Agent(_) => None,
            })
            .map(|(key, id)| {
                let open = open_now.contains(&key);
                let id = ElementId::Name(id.into());
                (key, turning(id, open, window, cx))
            })
            .collect();
        // The "⋯" of each of a bot's agents, made once and dropped with it; one of another machine
        // has the same, its actions sent to that machine.
        if self.bot.is_some() {
            let keep = self.bot_agents(cx);
            self.bot_agent_menus.retain(|id, _| keep.contains(id));
            let shell = self.page.upgrade().map(|page| page.read(cx).shell.clone());
            let elsewhere = cx
                .try_global::<crate::model::RemoteAgents>()
                .map(|launched| launched.0.clone())
                .unwrap_or_default();
            for id in keep {
                if self.bot_agent_menus.contains_key(&id) {
                    continue;
                }
                let page = self.page.clone();
                let (open, stop): (Act, Act) = match elsewhere.iter().find(|found| found.key == id)
                {
                    Some(found) => {
                        let (machine, launch) = remote_launch(found);
                        let (shell, stops) = (shell.clone(), shell.clone());
                        let (there, agent) = (machine.clone(), launch.agent.clone());
                        let open: Act = Rc::new(move |cx: &mut App| {
                            show_remote(&shell, &page, &machine, &launch, cx)
                        });
                        // Stopped on its machine, by the Stop the page sends one of this machine.
                        let stop: Act = Rc::new(move |cx: &mut App| {
                            let Some(shell) = stops.as_ref().and_then(|s| s.upgrade()) else {
                                return;
                            };
                            let (there, session) = (there.clone(), agent.clone());
                            shell.update(cx, |shell, _| {
                                shell.reach_of(there).0.send(Command::Stop { session });
                            });
                        });
                        (open, stop)
                    }
                    None => {
                        let (a, b, stops) = (id.clone(), id.clone(), page.clone());
                        let open: Act = Rc::new(move |cx: &mut App| {
                            page.update(cx, |page, cx| page.select(&a, cx)).ok();
                        });
                        let stop: Act = Rc::new(move |cx: &mut App| {
                            stops.update(cx, |page, cx| page.stop_agent(&b, cx)).ok();
                        });
                        (open, stop)
                    }
                };
                let menu = cx.new(|cx| bot_agent_menu(&id, open, stop, cx));
                self.bot_agent_menus.insert(id, menu);
            }
        }
        let agent_menu = self.agent_menu.clone();
        // A row that holds agents says how many beside its own line, folded or not (#1804).
        let held = self.held();
        // An agent waiting on its wake says when it is due, as its row in the sidebar does: one a
        // day away or more is a date it keeps, not what it waits for.
        let far = crate::shell::now_ms() + flottille_core::subscription::NEAR_MS;
        let wakes: HashMap<String, u64> = self
            .subscriptions
            .read(cx)
            .rows()
            .iter()
            .filter(|row| row.wake && row.expires_at < far)
            .fold(HashMap::new(), |mut wakes, row| {
                // The next one, of those it has.
                let next = wakes.entry(row.agent.clone()).or_insert(row.expires_at);
                *next = row.expires_at.min(*next);
                wakes
            });
        // The bar of a gauge unfolds, its gap with it, once the window's size is known.
        let bars: HashMap<String, f32> = self
            .agents
            .iter()
            .map(|agent| {
                let bar = fade(
                    format!("rail-context-bar-{}", agent.id),
                    agent.context.is_some(),
                    PANEL,
                    window,
                    cx,
                );
                (agent.id.clone(), bar)
            })
            .collect();
        // The task runs each agent has going, said on its row in the list while another agent is
        // shown: nothing running in the tree stays hidden.
        let mut going: HashMap<String, usize> = HashMap::new();
        for run in self.commands.read(cx).rows() {
            if run.running() && run.is_listed() {
                *going.entry(run.agent.clone()).or_default() += 1;
            }
        }
        self.last_runs.extend(going.clone());
        let counts: HashMap<String, f32> = self
            .agents
            .iter()
            .filter(|agent| agent.depth > 0)
            .map(|agent| {
                let on = agent.id != self.selected && going.contains_key(&agent.id);
                let id = format!("rail-runs-count-fade-{}", agent.id);
                (agent.id.clone(), fade(id, on, PANEL, window, cx))
            })
            .collect();
        let shell = self.page.upgrade().map(|page| page.read(cx).shell.clone());
        // A child of another machine, live or among the ended, drawn one level under its caller
        // with its branch line, as a child of this machine is.
        let bot = self.bot.is_some();
        let remote_child_row = |id: &str, window: &mut Window, cx: &mut App| {
            let found = in_tree.iter().find(|found| found.key == id)?;
            let depth = self
                .agents
                .iter()
                .find(|a| a.id == found.caller)
                .map_or(1, |a| a.depth + 1);
            // One that ended and is not folding away in the tree is gathered as it is.
            let here = (live.iter().any(|now| now.key == found.key)
                || !self.remote_seen.contains_key(&found.key))
                && !arriving.contains(&found.key);
            // A bot's agent of another machine has the row of one of this machine: machines are
            // one.
            if bot {
                let (shell, page) = (shell.clone(), self.page.clone());
                let (machine, launch) = remote_launch(found);
                let mark = crate::machines::mark(
                    format!("rail-remote-{}-mark", found.agent),
                    &found.icon,
                    &found.colour,
                    REMOTE_MARK,
                    window,
                    cx,
                )
                .into_any_element();
                return Some(bot_agent_row(
                    BotAgentRow {
                        id: found.key.clone(),
                        name: found.title.clone().into(),
                        said: format!("{} · {}", found.machine, found.state).into(),
                        mark,
                        selected: found.key == self.selected,
                        present: here,
                        menu: self.bot_agent_menus.get(&found.key).cloned(),
                        open: Rc::new(move |cx: &mut App| {
                            show_remote(&shell, &page, &machine, &launch, cx)
                        }),
                    },
                    window,
                    cx,
                ));
            }
            Some(remote_row(
                found,
                here,
                None,
                Some((&lines_of(&found.key), depth)),
                (shell.clone(), self.page.clone()),
                window,
                cx,
            ))
        };
        let rail = cx.entity().downgrade();
        // `fold` is `Some((open, turned))` on a review's row, which folds what is under it.
        let agent_row = |agent: &RailAgent,
                         tie: &Lines,
                         fold: Option<(bool, f32)>,
                         window: &mut Window,
                         cx: &mut App| {
            let mark = self.marks[&agent.id].clone();
            let page = self.page.clone();
            let target = agent.id.clone();
            // A bot's agent, as the prototype draws it (`bot_agent_row`).
            if bot {
                let id = agent.id.clone();
                let present = !self.leaving.contains_key(&id) && !arriving.contains(&id);
                return bot_agent_row(
                    BotAgentRow {
                        id: id.clone(),
                        name: agent.name.clone().into(),
                        said: second_line(agent).into(),
                        mark: mark.into_any_element(),
                        selected: id == self.selected,
                        present,
                        menu: self.bot_agent_menus.get(&id).cloned(),
                        open: Rc::new(move |cx: &mut App| {
                            if let Some(page) = page.upgrade() {
                                page.update(cx, |page, cx| page.select(&target, cx));
                            }
                        }),
                    },
                    window,
                    cx,
                );
            }
            let kid = agent.depth > 0;
            let runs = agent.runs_on.clone();
            // The root has no name on screen: what it runs on says it, alone on its row.
            let top_id = match kid {
                false => format!("rail-runs-on-{}", agent.id),
                true => format!("rail-name-{}", agent.id),
            };
            let review = agent.extensions["review"]["kind"] == "pilot";
            let (name, said) = match kid {
                false => (runs, None),
                // A review's line counts its checks already.
                true if review => (agent.name.clone(), Some(review_said(&agent.extensions))),
                // A session it leads is named by its own title, as the sidebar would.
                true => (
                    match agent.lasting {
                        true => self
                            .led
                            .title_of(&agent.id)
                            .unwrap_or(&agent.name)
                            .to_owned(),
                        false => agent.name.clone(),
                    },
                    Some(match held.get(&agent.id) {
                        Some(&held) if fold.is_some() => match second_line(agent) {
                            line if line.is_empty() => held_said(held),
                            line => format!("{line} · {}", held_said(held)),
                        },
                        _ => second_line(agent),
                    }),
                ),
            };
            let waiting_line = says_what_it_waits_for(agent).then(|| {
                SharedString::from(match wakes.get(&agent.id) {
                    _ if agent.compacting => COMPACTING.to_owned(),
                    _ if let Some(wait) = &agent.out_of_quota => {
                        wait.row(&crate::limit_bar::clock_now())
                    }
                    Some(at) => format!("waiting: wake at {}", clock(*at)),
                    None => agent.doing.clone(),
                })
            });
            // A child with task runs going says how many; a click opens it with its Runs section.
            let chip_t = counts.get(&agent.id).copied().unwrap_or_default();
            let runs_chip = (kid && chip_t > 0.).then(|| {
                let n = self.last_runs.get(&agent.id).copied().unwrap_or_default();
                let said = SharedString::from(format!("{n} run{}", if n == 1 { "" } else { "s" }));
                let (page, target) = (self.page.clone(), agent.id.clone());
                let chip = div()
                    .id(ElementId::Name(
                        format!("rail-runs-count-{}", agent.id).into(),
                    ))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(space::XS)
                    .h(px(18.))
                    .px(space::XS)
                    .rounded(radius::SMALL)
                    .max_w(px(80.) * chip_t)
                    .opacity(chip_t)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .mono_small()
                    .text_color(p.faint)
                    .cursor_pointer()
                    .aria_label(said.clone())
                    .child(icon(Icon::Play).size(px(9.)))
                    .child(said)
                    .presses(move |_, _, cx| {
                        cx.stop_propagation();
                        if let Some(page) = page.upgrade() {
                            page.update(cx, |page, cx| page.select(&target, cx));
                        }
                    });
                hoverable(chip, move |d, t| {
                    d.bg(p.hover.opacity(t)).text_color(mix(p.faint, p.text, t))
                })
            });
            let bar = bars.get(&agent.id).copied().unwrap_or_default();
            let fill = self.gauges.get(&agent.id).map_or(0., |m| m.value(now));
            let gauge_text = match (agent.context, agent.context_tokens) {
                (Some(used), _) => Some((
                    format!("{}%", used.min(100)),
                    format!("{}% of the context used", used.min(100)),
                )),
                (None, Some(used)) => Some((
                    tokens(used),
                    format!("{} tokens in the context", tokens(used)),
                )),
                (None, None) => None,
            };
            let has_gauge = gauge_text.is_some();
            let gauge = match gauge_text {
                Some((text, label)) => {
                    // The share (or the tokens used) and its bar on one line, the share before it.
                    div()
                        .id(ElementId::Name(format!("rail-context-{}", agent.id).into()))
                        .w(GAUGE)
                        .flex()
                        .items_center()
                        .justify_end()
                        .mono_small()
                        .text_color(p.faint)
                        .reads(SharedString::from(label))
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("rail-context-text-{}", agent.id).into(),
                                ))
                                .child(SharedString::from(text))
                                .test_support(),
                        )
                        // Drawn while it unfolds and while it folds away, too.
                        .when(agent.context.is_some() || bar > 0., |d| {
                            d.child(
                                div()
                                    .id(ElementId::Name(
                                        format!("rail-context-bar-{}", agent.id).into(),
                                    ))
                                    .ml(space::XS * bar)
                                    .w(px(32.) * bar)
                                    .h(px(3.))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(p.line2)
                                    .opacity(bar)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(px(32. * fill.clamp(0., 100.) / 100.) * bar)
                                            .rounded_full()
                                            .bg(p.mute),
                                    )
                                    .test_support(),
                            )
                        })
                        .test_support()
                        .into_any_element()
                }
                None => div().into_any_element(),
            };
            // The whole gauge unfolds and fades in when the first usage arrives.
            let gauge = presence(
                ElementId::Name(format!("rail-context-{}-block", agent.id).into()),
                has_gauge,
                gauge,
            );
            let named = SharedString::from(name.clone());
            // A bot's agent says its name whole, wrapped on as many lines as it takes (#2124).
            let name_element = match bot {
                true => div()
                    .id(ElementId::Name(top_id.into()))
                    .medium()
                    .text_interface()
                    .noted(SharedString::from(name.clone()))
                    // The rail's width less the mark's column and the "⋯": its words wrap there,
                    // not at its longest word.
                    .w(px(RAIL - 96.))
                    .min_w_0()
                    .child(SharedString::from(name))
                    .test_support()
                    .into_any_element(),
                false => tipped_when_cut(
                    div()
                        .id(ElementId::Name(top_id.into()))
                        .medium()
                        .text_interface()
                        .text_ellipsis()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .noted(SharedString::from(name.clone()))
                        .flex_1()
                        .min_w_0()
                        .child(SharedString::from(name.clone())),
                    SharedString::from(name),
                    window,
                    cx,
                )
                .into_any_element(),
            };
            let row = div()
                .id(ElementId::Name(format!("rail-row-{}", agent.id).into()))
                .aria_label(named)
                .aria_selected(agent.id == self.selected)
                .flex_1()
                .min_w_0()
                .when(!bot, |d| d.h(px(RAIL_ROW)))
                .when(bot, |d| d.min_h(px(RAIL_ROW)).py(space::XS))
                .flex()
                .items_center()
                .gap(space::SM)
                .pl(space::SM)
                .pr(space::XS)
                .rounded(radius::CONTROL)
                .cursor_pointer()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        // The icon sits on the first line, where the turn of a child meets it
                        // (#1641), and the gauge at its right, so that the second line says its
                        // words whole with all the row's width but the icon's column. Each line
                        // clips its own words, and the icon's pulse is not clipped.
                        .child(
                            div()
                                .when(!bot, |d| d.h(px(FIRST_LINE)).items_center())
                                .when(bot, |d| d.min_h(px(FIRST_LINE)).items_start())
                                .flex()
                                .child(
                                    mark_column(mark)
                                        .id(ElementId::Name(
                                            format!("rail-mark-{}", agent.id).into(),
                                        ))
                                        .test_support(),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(space::XS)
                                        .child(name_element)
                                        .children(runs_chip)
                                        .child(
                                            div()
                                                .w(GAUGE)
                                                .flex_none()
                                                .whitespace_nowrap()
                                                .flex()
                                                .justify_end()
                                                .child(gauge),
                                        ),
                                ),
                        )
                        .child(second_line_column(
                            div()
                                .children(said.map(|said| {
                                    let said = SharedString::from(said);
                                    let id = ElementId::Name(
                                        format!("rail-runs-on-{}", agent.id).into(),
                                    );
                                    // A new state fades in as it changes.
                                    let shown = changed(&id, &said, window, cx);
                                    tipped_when_cut(
                                        div()
                                            .id(id)
                                            .mono_small()
                                            .text_color(p.faint)
                                            .text_ellipsis()
                                            .overflow_hidden()
                                            .opacity(shown)
                                            .reads(said.clone())
                                            .child(said.clone()),
                                        said,
                                        window,
                                        cx,
                                    )
                                }))
                                // What the root waits for between turns, folding in and away with it.
                                .when(!kid, |d| {
                                    d.child(presence_of(
                                        ElementId::Name(
                                            format!("rail-waiting-{}-block", agent.id).into(),
                                        ),
                                        waiting_line.clone(),
                                        {
                                            let (id, p) = (agent.id.clone(), p);
                                            move |line| {
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("rail-waiting-{id}").into(),
                                                    ))
                                                    .mono_small()
                                                    .text_color(p.faint)
                                                    .text_ellipsis()
                                                    .overflow_hidden()
                                                    .reads(line.clone())
                                                    .child(line)
                                                    .test_support()
                                                    .into_any_element()
                                            }
                                        },
                                    ))
                                }),
                        )),
                )
                .map(|d| match (fold, !kid && endable) {
                    (Some((open, turn)), _) => {
                        // At the row's end, as the sidebar's rows have it: it folds what is under
                        // the review, and never opens the review's conversation.
                        let (rail, pilot) = (rail.clone(), agent.id.clone());
                        let mark = hoverable(
                            div()
                                .id(ElementId::Name(
                                    format!("rail-review-{}-mark", agent.id).into(),
                                ))
                                .size(px(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(radius::SMALL)
                                .child(
                                    icon(Icon::Chevron)
                                        .size(px(12.))
                                        .text_color(p.faint)
                                        .with_transformation(Transformation::rotate(radians(
                                            -FRAC_PI_2 * turn,
                                        ))),
                                ),
                            move |d, t| d.bg(p.hover.opacity(t)),
                        );
                        d.child(
                            div()
                                .id(toggle_id(ElementId::Name(
                                    format!("rail-row-{}", agent.id).into(),
                                )))
                                .flex_none()
                                .cursor_pointer()
                                .aria_expanded(open)
                                .aria_label(match (open, review) {
                                    (true, true) => "Fold the review",
                                    (false, true) => "Unfold the review",
                                    (true, false) => "Fold its agents",
                                    (false, false) => "Unfold its agents",
                                })
                                .presses(move |_, _, cx| {
                                    cx.stop_propagation();
                                    rail.update(cx, |rail, cx| rail.toggle_review(&pilot, cx))
                                        .ok();
                                })
                                .child(mark)
                                .test_support(),
                        )
                    }
                    // Its menu opens with a right click or from the keyboard: no button.
                    (None, _) => d.child(div().w(px(28.)).flex_none()),
                })
                .presses(move |_, _, cx| {
                    if let Some(page) = page.upgrade() {
                        page.update(cx, |page, cx| page.select(&target, cx));
                    }
                });
            let (row, lit) = match fold.is_none() && !kid && endable {
                true => with_menu(row, &agent_menu, window, cx),
                false => (row, 0.),
            };
            let drawn = tied(
                &agent.id,
                agent.depth,
                // A child's row always has its second line.
                kid.then(|| Turn {
                    second: 1.,
                    glyph: self.marks[&agent.id].read(cx).drawn(cx),
                }),
                tie,
                p,
                selectable(row, agent.id == self.selected, move |d, hover, chosen| {
                    d.bg(mix(p.hover.opacity(hover.max(lit)), p.card2, chosen))
                }),
                cx,
            )
            .id(ElementId::Name(format!("rail-agent-{}", agent.id).into()))
            .test_support();
            // It unfolds as it comes and folds away as it ends (#1537).
            let present = !self.leaving.contains_key(&agent.id) && !arriving.contains(&agent.id);
            presence(
                ElementId::Name(format!("rail-agent-item-{}", agent.id).into()),
                present,
                drawn,
            )
            .into_any_element()
        };
        /// A fold open in the walk: the rows under its holder, gathered until it has them all.
        struct Open {
            holder: String,
            left: usize,
            children: Vec<AnyElement>,
            last: String,
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut opened: Vec<Open> = Vec::new();
        // A bot's rail lists its own agents, here and on other machines (`bot_agents`): not its
        // own row, nor the sessions it leads, its tasks', nor what is under one. An agent that
        // ends keeps its row while it folds away.
        let listed: Vec<RailRow> = match bot {
            true => {
                let root = self
                    .agents
                    .iter()
                    .find(|a| a.depth == 0)
                    .map(|a| a.id.clone());
                listed
                    .into_iter()
                    .filter(|row| {
                        let (RailRow::Agent(id) | RailRow::Fold { holder: id, .. }) = row;
                        let Some(root) = &root else {
                            return false;
                        };
                        match self.agents.iter().find(|a| &a.id == id) {
                            Some(agent) => self.is_bot_agent(root, agent),
                            None => in_tree
                                .iter()
                                .any(|found| &found.key == id && &found.caller == root),
                        }
                    })
                    .collect()
            }
            false => listed,
        };
        for row in listed {
            let (id, fold) = match &row {
                RailRow::Agent(id) => (id.clone(), None),
                RailRow::Fold {
                    holder,
                    count,
                    open,
                } => (holder.clone(), Some((*count, *open))),
            };
            let drawn = match self.agents.iter().find(|a| a.id == id) {
                Some(agent) => {
                    let chevron = fold.map(|_| {
                        (
                            self.review_open(&agent.id, cx),
                            turns.get(&fold_key(&id)).copied().unwrap_or(0.0),
                        )
                    });
                    Some(agent_row(agent, &lines_of(&id), chevron, window, cx))
                }
                None => remote_child_row(&id, window, cx),
            };
            // The row is one of what the open folds hold.
            for open in &mut opened {
                open.left = open.left.saturating_sub(1);
                open.last = id.clone();
            }
            match opened.last_mut() {
                Some(open) => open.children.extend(drawn),
                None => rows.extend(drawn),
            }
            if let Some((count, open)) = fold
                && open
                && self.ended_folds.contains_key(&fold_key(&id))
            {
                opened.push(Open {
                    holder: id.clone(),
                    left: count,
                    children: Vec::new(),
                    last: id.clone(),
                });
            }
            // A fold that has all its rows closes, and those around it that do too.
            while opened.last().is_some_and(|open| open.left == 0) {
                let Some(mut open) = opened.pop() else {
                    break;
                };
                let key = fold_key(&open.holder);
                if let Some(holder) = self.agents.iter().find(|a| a.id == open.holder) {
                    // A review's findings close what is under it; the lines above go on past.
                    let findings = review_findings(&open.holder, &holder.extensions, p);
                    if !findings.is_empty() {
                        let indent = space::LG * (holder.depth as f32 + 1.0);
                        let through = lines_of(&open.last).through;
                        let levels = through.iter().copied().max().unwrap_or_default();
                        open.children.push(
                            div()
                                .relative()
                                .child(tree_through(
                                    ElementId::Name(format!("findings-{}", open.holder).into()),
                                    &through_of(
                                        &Lines {
                                            through,
                                            ..Lines::default()
                                        },
                                        levels,
                                    ),
                                    &tie_at(&Lines::default(), MARK, p),
                                    cx,
                                ))
                                .children(
                                    findings
                                        .into_iter()
                                        .map(|row| div().pl(indent).child(row).into_any_element()),
                                )
                                .into_any_element(),
                        );
                    }
                }
                let Some(fold) = self.ended_folds.get(&key) else {
                    continue;
                };
                let frame = fold_frame(
                    ElementId::Name(format!("rail-review-children-{}", open.holder).into()),
                    open_now.contains(&key),
                    fold.motion.is_running(now),
                    fold.motion.value(now),
                    &fold.height,
                    div().flex().flex_col().children(open.children),
                )
                .into_any_element();
                match opened.last_mut() {
                    Some(around) => around.children.push(frame),
                    None => rows.push(frame),
                }
            }
        }
        // The sessions it leads that have no such row (those of this machine, and every one of a
        // session of another machine) and the launches on other machines of the sessions it
        // leads sit under it as its children do, after its own.
        if !bot {
            rows.extend(
                self.led
                    .draw(&lines, shell.clone(), self.page.clone(), window, cx),
            );
        }
        for found in seen.into_iter().filter(|_| !bot) {
            let here =
                live.iter().any(|now| now.key == found.key) && !arriving.contains(&found.key);
            let led = self.led.facts(&found.key);
            let tie = (found.kind == "led").then(|| (lines_of(&found.key), 1));
            rows.push(remote_row(
                &found,
                here,
                Some(led),
                tie.as_ref().map(|(lines, depth)| (lines, *depth)),
                (shell.clone(), self.page.clone()),
                window,
                cx,
            ));
        }
        // A bot's rail: its open tasks, and while there is some, what it did lately, its helpers, what
        // is coming (#2752), its sessions and what it listens to (#2365),
        // each counted by its heading, all in sight at once (#2124, #2251), and what waits for the
        // user, pinned under them as in a session's (#2327); nothing else of a session's.
        if let Some(tasks) = self.bot.clone() {
            // A task shown from its card: its section scrolls it into sight once it is drawn, its
            // line a little under the top.
            let now = cx.background_executor().now();
            match tasks.update(cx, |tasks, _| tasks.scroll_target(now)) {
                Some(Some(line)) => {
                    let view = self.tasks_scroll.bounds();
                    // Clear of the fade of either edge.
                    let margin = SECTION_EDGE;
                    let offset = self.tasks_scroll.offset();
                    if line.top() < view.top() + margin || line.bottom() > view.bottom() - margin {
                        let max = self.tasks_scroll.max_offset().y;
                        let y = (offset.y + (view.top() + margin - line.top())).clamp(-max, px(0.));
                        // It moves there, on the window's own easing.
                        let mut motion = Motion::settled(f32::from(offset.y));
                        motion.animate(f32::from(y), PANEL, now, cx.reduce_motion());
                        self.scrolling = Some(motion);
                    }
                    tasks.update(cx, |tasks, _| tasks.scrolled());
                }
                Some(None) => window.request_animation_frame(),
                None => {}
            }
            if let Some(motion) = &self.scrolling {
                let offset = self.tasks_scroll.offset();
                self.tasks_scroll
                    .set_offset(gpui_kit::point(offset.x, px(motion.value(now))));
                match motion.is_running(now) {
                    true => window.request_animation_frame(),
                    false => self.scrolling = None,
                }
            }
            let count = tasks.read(cx).tasks().open.len();
            let helpers = self.bot_agents(cx).len();
            // One that ends folds away in its section, which goes with the last.
            let any_helper = helpers > 0 || !rows.is_empty();
            // With nothing at all, its tasks say so for the whole.
            let idle = self.is_idle(cx);
            tasks.update(cx, |tasks, _| tasks.idle = idle);
            let agents = div()
                .id(AGENTS_LIST)
                .w_full()
                .flex()
                .flex_col()
                .children(rows)
                .test_support();
            // Until the window read which sections are folded, none is drawn: one the user folded
            // never shows unfolded first, in a drawer opened at once either.
            let known = self.page.upgrade().is_none_or(|page| {
                let page = page.read(cx);
                page.bot_section_open(crate::bot_tasks::TASKS_SECTION, cx)
                    .is_some()
            });
            let shown = fade("rail-sections-known", known, PANEL, window, cx);
            if !known {
                return div().id("rail").size_full().test_support();
            }
            // Each of those that come and go is a section while it holds something: it unfolds with
            // the first and folds away with the last.
            let lately = self.lately.clone();
            let any_lately = !tasks.read(cx).lately().is_empty();
            let coming = self.dates.clone();
            let any_coming = !coming.read(cx).rows().is_empty();
            let launched = self.bot_sessions.as_ref().map(|(list, _)| list.clone());
            let any_session = launched
                .as_ref()
                .is_some_and(|list| !list.read(cx).is_empty(cx));
            let listens = self.listens.clone();
            let heard = listens.as_ref().map_or(0, |list| list.read(cx).count());
            let mut there = |id: &'static str, there: bool| fade(id, there, PANEL, window, cx);
            let lately_there = there("rail-lately-there", any_lately);
            let helpers_there = there("rail-agents-there", any_helper);
            let coming_there = there("rail-coming-there", any_coming);
            let sessions_there = there("rail-sessions-there", any_session);
            let listens_there = there("rail-listens-there", heard > 0);
            use crate::bot_tasks as ids;
            let mut sections = vec![BotSection {
                name: ids::TASKS_SECTION,
                heading: ids::TASKS_HEADING,
                title: "Tasks",
                count,
                there: 1.,
                area: ids::TASKS_AREA,
                scroll: &self.tasks_scroll,
                list: tasks.into_any_element(),
            }];
            sections.extend(lately.map(|list| BotSection {
                name: crate::bot_lately::SECTION,
                heading: crate::bot_lately::HEADING,
                title: say!("bot_page.lately"),
                count: 0,
                there: lately_there,
                area: crate::bot_lately::AREA,
                scroll: &self.lately_scroll,
                list: list.into_any_element(),
            }));
            sections.push(BotSection {
                name: ids::AGENTS_SECTION,
                heading: ids::AGENTS_HEADING,
                title: say!("bot_page.helpers"),
                count: helpers,
                there: helpers_there,
                area: ids::AGENTS_AREA,
                scroll: &self.agents_scroll,
                list: agents.into_any_element(),
            });
            sections.push(BotSection {
                name: crate::coming::SECTION,
                heading: crate::coming::HEADING,
                title: say!("coming.title"),
                count: 0,
                there: coming_there,
                area: crate::coming::AREA,
                scroll: &self.coming_scroll,
                list: coming.into_any_element(),
            });
            // Its sessions are no line of the list at the left: they are here.
            sections.extend(launched.map(|list| BotSection {
                name: crate::bots::sessions::SECTION,
                heading: crate::bots::sessions::HEADING,
                title: say!("bot_page.sessions"),
                count: list.read(cx).rows().len(),
                there: sessions_there,
                area: crate::bots::sessions::AREA,
                scroll: &self.sessions_scroll,
                list: list.into_any_element(),
            }));
            sections.extend(listens.clone().map(|list| BotSection {
                name: crate::listens::SECTION,
                heading: crate::listens::HEADING,
                title: "Listens to",
                count: heard,
                there: listens_there,
                area: crate::listens::AREA,
                scroll: &self.listens_scroll,
                list: list.into_any_element(),
            }));
            sections.retain(|section| section.there > 0.);
            let (place, sheet) = self.stands;
            let surface = match place {
                WorkPlace::Bubble => p.card,
                _ => crate::design::work(&p),
            };
            let sections: Vec<_> = sections
                .into_iter()
                .map(|section| {
                    let open = self
                        .page
                        .upgrade()
                        .and_then(|page| page.read(cx).bot_section_open(section.name, cx))
                        .unwrap_or(true);
                    section.drawn(open, &self.page, &rail, surface, window, cx)
                })
                .collect();
            let removal = listens.map(|list| ListenList::confirm(&list, cx));
            let stacked = |sections, room| crate::rail_layout::Sections {
                sections,
                gap: space::MD,
                room,
            };
            // As tall as what it holds where nothing gives it a height, up to a share of the page
            // that leaves what waits for the user in sight.
            let waits = self.waiting.read(cx).waits();
            let sections = match place {
                WorkPlace::Beside => div()
                    .flex_1()
                    .min_h_0()
                    .child(stacked(sections, None))
                    .into_any_element(),
                WorkPlace::Bubble => {
                    let most = match waits {
                        true => sheet.height * 0.4,
                        false => sheet.height - crate::design::HEADER - space::XXXL * 2.,
                    };
                    let wide = crate::design::WORK - space::SM * 2.;
                    stacked(sections, Some(size(wide, most.max(px(0.))))).into_any_element()
                }
                // Its tasks, what it did lately, then the rest, beside each other.
                WorkPlace::Over => {
                    let inside = sheet.width - space::LG * 2. - space::SM * 2.;
                    let wide = (inside - space::MD * 2.) / 3.;
                    let most = sheet.height * OVER_SHARE;
                    let mut sections = sections.into_iter();
                    let lately = usize::from(lately_there > 0.);
                    // The one that comes and goes takes its room as it does: how many sections each
                    // holds, how far it is there, and the gap before it.
                    let columns = [
                        (1, 1., px(0.)),
                        (lately, lately_there, space::MD),
                        (usize::MAX, 1., space::MD),
                    ];
                    let columns = columns.map(|(count, there, before)| {
                        let part: Vec<_> = sections.by_ref().take(count).collect();
                        let part = stacked(part, Some(size(wide, most)));
                        div()
                            .flex_none()
                            .w(wide * there)
                            .ml(before * there)
                            .overflow_hidden()
                            .child(div().w(wide).child(part))
                    });
                    div()
                        .flex()
                        .items_start()
                        .children(columns)
                        .into_any_element()
                }
            };
            return div()
                .id("rail")
                .w_full()
                .when(place == WorkPlace::Beside, |d| d.h_full())
                .flex()
                .flex_col()
                .p(space::SM)
                .opacity(shown)
                .children(removal)
                .child(sections)
                .child(div().flex_none().child(self.waiting.clone()))
                .test_support();
        }
        // The list scrolls within about half the window's height: it never pushes the sections
        // under it out of sight (#1537).
        let agents = div()
            .id("rail-agents")
            .flex()
            .flex_col()
            .pb(space::MD)
            .child(
                rail_section("rail-agents-heading", "Agents", self.agents_open, {
                    rail_fold(rail.clone(), |rail: &mut Self, open| {
                        rail.agents_open = open
                    })
                })
                // Said once, under the heading: it unfolds as the session is pinned and folds
                // away, its words with it, as it is unpinned.
                .child(presence_of(
                    "rail-pinned-line",
                    self.pinned.then(|| PINNED.into()),
                    move |said| {
                        div()
                            .id("rail-pinned")
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .px(space::XS)
                            .pb(space::XS)
                            .text_detail()
                            .text_color(p.faint)
                            .reads(said.clone())
                            .child(said)
                            .test_support()
                            .into_any_element()
                    },
                ))
                .child(
                    div()
                        .id(AGENTS_LIST)
                        .flex()
                        .flex_col()
                        .max_h(window.viewport_size().height * AGENTS_SHARE)
                        .overflow_y_scroll()
                        .track_scroll(&self.agents_scroll)
                        .children(rows)
                        .test_support(),
                ),
            )
            .test_support();

        // The workspace: one labelled line each, as its place on the project page.
        let pull_of = |path: &str| {
            self.place
                .iter()
                .flat_map(|place| place.pulls.iter())
                .find(|pull| pull.repository == path)
                .cloned()
        };
        let status_of = |path: &str| {
            self.place
                .iter()
                .flat_map(|place| place.statuses.iter())
                .find(|status| status.path == path)
                .cloned()
        };
        let repositories: Vec<(String, String, RepositoryFacts, Option<RepositoryStatus>)> = self
            .place
            .iter()
            .flat_map(|place| place.repositories.iter())
            .map(|(path, facts)| {
                (
                    path.clone(),
                    crate::project::repository_label(&self.project, path),
                    facts.clone(),
                    status_of(path),
                )
            })
            .collect();
        let several = repositories.len() > 1;
        let forge_pending = self.place.as_ref().is_some_and(|place| place.forge_pending);
        // What the session is about, when the section does not say it already: a ticket or a pull
        // request, its key, its title and a button that opens it. The ticket the workspace links
        // and a pull request that has its own line say it above.
        let about_now = self
            .page
            .upgrade()
            .map(|page| page.read(cx).about_now())
            .unwrap_or_default();
        let about_last = about_now.about.clone();
        let linked_reference = self
            .place
            .as_ref()
            .and_then(|place| place.ticket.as_ref())
            .map(|ticket| ticket.reference.clone());
        let said_above = |about: &About| match about.pull {
            true => pull_number(&about.key).is_some_and(|number| {
                self.place
                    .iter()
                    .flat_map(|place| place.pulls.iter())
                    .any(|pull| {
                        is_that_pull(
                            about.repository.as_deref(),
                            number,
                            Some(&pull.repository),
                            pull.number,
                        )
                    })
            }),
            false => linked_reference
                .as_deref()
                .is_some_and(|linked| same_ticket(linked, &about.key)),
        };
        let about_shown =
            about_now.present && about_last.as_ref().is_some_and(|about| !said_above(about));
        let about_content = match about_last.clone() {
            Some(about) => {
                let said = SharedString::from(match &about.title {
                    Some(title) => format!("{} {title}", about.key),
                    None => about.key.to_string(),
                });
                let key = about.key.clone();
                let open = about.url.clone().map(|url| {
                    let page = self.page.clone();
                    Button::icon("rail-about-open", glyphs::GLOBE, format!("Open {key}")).on_click(
                        move |_, _, cx| {
                            page.update(cx, |page, _| page.open_link(&url)).ok();
                        },
                    )
                });
                let row = div()
                    .id("rail-about-line")
                    .px(space::XS)
                    .min_h(px(24.))
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .text_detail()
                    .child(
                        div().w(px(FACT_ICON)).flex_none().child(
                            icon(match about.pull {
                                true => glyphs::PULL_REQUEST,
                                false => glyphs::TICKET,
                            })
                            .size(px(FACT_ICON))
                            .text_color(p.faint),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .gap(space::XS)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .mono_code()
                            .child(div().flex_none().child(key))
                            .children(about.title.clone().map(|title| {
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(SharedString::from(title))
                            })),
                    )
                    .children(open);
                div()
                    .id(match about.pull {
                        true => "rail-about-pull",
                        false => "rail-about-ticket",
                    })
                    .reads(said)
                    .child(tipped(
                        row,
                        format!("What it is about, from {}.", about.from),
                        24.,
                        window,
                        cx,
                    ))
                    .test_support()
                    .into_any_element()
            }
            None => div().into_any_element(),
        };
        let about_line = presence("rail-about-block", about_shown, about_content);
        // What a free session last held, under the line of what it was about.
        let held_content = match &about_now.held {
            Some(held) => {
                let said = SharedString::from(held.clone());
                let row = div()
                    .id("rail-about-last-row")
                    .px(space::XS)
                    .min_h(px(24.))
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .text_detail()
                    .child(div().w(px(FACT_ICON)).flex_none())
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .mono_code()
                            .text_color(p.faint)
                            .child(said.clone()),
                    );
                div()
                    .id("rail-about-last")
                    .reads(said)
                    .child(tipped(
                        row,
                        "What it is about, from what it last held.",
                        24.,
                        window,
                        cx,
                    ))
                    .test_support()
                    .into_any_element()
            }
            None => div().into_any_element(),
        };
        let held_line = presence(
            "rail-about-last-block",
            about_now.held_present,
            held_content,
        );
        // What it waits on, said under the line of what it waits on: the ticket's, or the pull
        // request's. It comes back by itself when they answer; anywhere else it says what for.
        let (waiting, waited) = self
            .page
            .upgrade()
            .map(|page| page.read(cx).wait_now())
            .unwrap_or_default();
        let wait_on = waiting
            .as_ref()
            .or(waited.as_ref())
            .and_then(|blocked| blocked.on.clone());
        // Under the line of the ticket or the pull request it waits on, when the section says it
        // just above: the workspace's ticket, or the session's subject.
        let under_subject = match &wait_on {
            Some(crate::model::WaitOn::Ticket(key)) => {
                linked_reference
                    .as_deref()
                    .is_some_and(|linked| same_ticket(linked, key))
                    || (about_shown
                        && about_last
                            .as_ref()
                            .is_some_and(|about| !about.pull && same_ticket(&about.key, key)))
            }
            Some(crate::model::WaitOn::PullRequest { repository, number }) => {
                about_shown
                    && about_last.as_ref().is_some_and(|about| {
                        about.pull
                            && pull_number(&about.key).is_some_and(|said| {
                                is_that_pull(
                                    repository.as_deref(),
                                    *number,
                                    about.repository.as_deref(),
                                    said,
                                )
                            })
                    })
            }
            None => false,
        };
        // One instance of the line each place it can be in: it folds away where it was and
        // unfolds where it comes, never jumping from one to the other.
        let make_wait = {
            let present = waiting.is_some();
            let shown = waiting.clone().or(waited.clone());
            move |window: &mut Window,
                  cx: &mut App,
                  block: ElementId,
                  here: bool,
                  what: bool|
                  -> AnyElement {
                let content = match &shown {
                    Some(blocked) => {
                        let said = SharedString::from(blocked_line(blocked, what));
                        let row =
                            div()
                                .id("rail-wait-line")
                                .px(space::XS)
                                .min_h(px(24.))
                                .flex()
                                .items_center()
                                .gap(space::SM)
                                .text_detail()
                                .text_color(p.away)
                                .child(div().w(px(FACT_ICON)).flex_none().child(
                                    icon(glyphs::THEM).size(px(FACT_ICON)).text_color(p.away),
                                ))
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(said.clone()),
                                );
                        div()
                            .id("rail-wait")
                            .reads(said)
                            .child(tipped(row, blocked_tip(blocked), 24., window, cx))
                            .test_support()
                            .into_any_element()
                    }
                    None => div().into_any_element(),
                };
                presence(block, present && here, content).into_any_element()
            }
        };
        // Under the line of the pull request it waits on when the section draws that line (the
        // first of its repository, the one `pull_of` gives): the repository's path. Else at the
        // top.
        let wait_under_pull: Option<String> = match &wait_on {
            Some(crate::model::WaitOn::PullRequest { repository, number }) => repositories
                .iter()
                .map(|(path, ..)| path)
                .find(|path| {
                    pull_of(path).is_some_and(|pull| {
                        is_that_pull(
                            repository.as_deref(),
                            *number,
                            Some(&pull.repository),
                            pull.number,
                        )
                    })
                })
                .cloned(),
            _ => None,
        };
        let mut lines: Vec<AnyElement> = Vec::new();
        // The icon before each repository says where the session works, as the sidebar's does.
        let (place_icon, place_said) = match &self.workspace {
            None => (
                Icon::Folder,
                SharedString::from("Works in the project folder itself"),
            ),
            Some(_) => (
                Icon::Branch,
                SharedString::from(match self.place.as_ref().and_then(|p| p.folder.as_ref()) {
                    Some(folder) => format!("Works in a workspace of its own: {folder}"),
                    None => "Works in a workspace of its own".to_owned(),
                }),
            ),
        };
        for (path, name, facts, status) in repositories {
            let changes = match facts {
                RepositoryFacts::Changes(Some(c)) if c.added == 0 && c.removed == 0 => {
                    div().text_color(p.faint).child("clean").into_any_element()
                }
                RepositoryFacts::Changes(Some(c)) => div()
                    .flex()
                    .gap(space::XS)
                    .child(div().text_color(p.ok).child(SharedString::from(format!(
                        "{}+{}",
                        if c.capped { "≥" } else { "" },
                        c.added
                    ))))
                    .child(
                        div()
                            .text_color(p.fail)
                            .child(SharedString::from(format!("−{}", c.removed))),
                    )
                    .into_any_element(),
                RepositoryFacts::Changes(None) => div()
                    .text_color(p.faint)
                    .child("unreadable")
                    .into_any_element(),
                // A long branch is cut with an ellipsis, its whole name in a tooltip: the
                // repository's name beside it keeps its room.
                RepositoryFacts::Branch(branch) => {
                    let branch =
                        SharedString::from(branch.unwrap_or_else(|| "no branch".to_owned()));
                    tipped_when_cut(
                        div()
                            .id(ElementId::Name(
                                format!("rail-repository-{path}-branch").into(),
                            ))
                            .min_w_0()
                            .text_color(p.faint)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(branch.clone()),
                        branch,
                        window,
                        cx,
                    )
                    .into_any_element()
                }
            };
            lines.push(
                div()
                    .id(ElementId::Name(
                        format!("rail-line-repository-{path}").into(),
                    ))
                    .flex()
                    .flex_col()
                    .px(space::XS)
                    .py(space::XS)
                    .role(Role::Group)
                    .aria_label(SharedString::from(format!("Repository {name}")))
                    .child(
                        div()
                            .id(ElementId::Name(format!("rail-repository-{path}").into()))
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .text_interface()
                            .medium()
                            .child(tipped(
                                div()
                                    .id(ElementId::Name(
                                        format!("rail-repository-{path}-icon").into(),
                                    ))
                                    .reads(place_said.clone())
                                    .w(px(FACT_ICON))
                                    .flex_none()
                                    .child(
                                        icon(place_icon).size(px(FACT_ICON)).text_color(p.faint),
                                    ),
                                place_said.clone(),
                                FACT_ICON,
                                window,
                                cx,
                            ))
                            .child(
                                div()
                                    .id(ElementId::Name(
                                        format!("rail-repository-{path}-label").into(),
                                    ))
                                    .flex_none()
                                    .whitespace_nowrap()
                                    .noted(SharedString::from(name.clone()))
                                    .child(SharedString::from(name.clone()))
                                    .test_support(),
                            )
                            // The facts keep the rest of the line, at its right edge.
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id(ElementId::Name(
                                        format!("rail-repository-{path}-value").into(),
                                    ))
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .mono_small()
                                    .child(changes)
                                    .test_support(),
                            )
                            .test_support(),
                    )
                    // Its branch, commits ahead, files not committed and setup played; it
                    // unfolds once the daemon said, and fades back in when it says another
                    // (a branch renamed).
                    .child(
                        presence(
                            ElementId::Name(format!("rail-status-{path}-block").into()),
                            status.is_some(),
                            {
                                let said = SharedString::from(
                                    status.as_ref().map(|s| s.line()).unwrap_or_default(),
                                );
                                let line = tipped_when_cut(
                                    div()
                                        .id(ElementId::Name(format!("rail-status-{path}").into()))
                                        .pl(space::XL)
                                        .mono_small()
                                        .text_color(p.faint)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .reads(SharedString::from(status.as_ref().map_or(
                                            String::new(),
                                            |s| match &s.note {
                                                Some(note) => format!("{} · {note}", s.line()),
                                                None => s.line(),
                                            },
                                        )))
                                        .child(said.clone()),
                                    said.clone(),
                                    window,
                                    cx,
                                );
                                changing(
                                    ElementId::Name(format!("rail-status-{path}-change").into()),
                                    said,
                                    move |_| line,
                                )
                            },
                        )
                        .space(space::XS),
                    )
                    .test_support()
                    .into_any_element(),
            );
            let pull_line = pull_of(&path).map(|pull| {
                let page = self.page.clone();
                let url = pull.url.clone();
                let row = pull_row(
                    ElementId::Name(format!("rail-pull-{path}").into()),
                    &pull,
                    cx,
                )
                .presses(move |_, _, cx| {
                    page.update(cx, |page, _| page.open_link(&url)).ok();
                });
                let key = match several {
                    true => format!(
                        "Pull request · {}",
                        crate::project::repository_label(&self.project, &path)
                    ),
                    false => "Pull request".to_owned(),
                };
                fact_line(
                    format!("rail-line-pull-{path}"),
                    Some(glyphs::PULL_REQUEST),
                    key,
                    pull.label(),
                    pull_hover(row, cx),
                    p,
                )
                .into_any_element()
            });
            // A workspace's pull request waits for its forge: a skeleton stands for the row, and
            // folds away when the repository turns out to have none.
            match self.workspace.is_some() {
                true => lines.push(
                    awaiting(
                        ElementId::Name(format!("rail-pull-wait-{path}").into()),
                        forge_pending,
                        skeleton_line(format!("rail-pull-skeleton-{path}"), 44.),
                        pull_line.unwrap_or_else(|| div().into_any_element()),
                    )
                    .into_any_element(),
                ),
                false => lines.extend(pull_line),
            }
            // Built for each repository on every frame: the line unfolds where the wait comes
            // and folds away where it was, a block present at its first frame would pop in.
            lines.push(make_wait(
                window,
                cx,
                ElementId::Name(format!("rail-wait-pull-block-{path}").into()),
                wait_under_pull.as_deref() == Some(path.as_str()),
                false,
            ));
        }
        // On top, under the ticket's line, when it waits on a ticket or on a pull request the
        // section does not show.
        let wait_top = make_wait(
            window,
            cx,
            ElementId::Name("rail-wait-block".into()),
            wait_under_pull.is_none(),
            !under_subject,
        );
        let forge_problem = self.place.as_ref().and_then(|p| p.forge_problem.clone());
        // The forge is the project's setting, not a line of the workspace: the section only says
        // which repositories have none, once, since their pull requests cannot show.
        let no_forge: Vec<String> = self
            .place
            .iter()
            .flat_map(|place| place.forges.iter())
            .filter(|(_, line)| line.starts_with(flottille_core::declared::NO_FORGE))
            .map(|(path, _)| crate::project::repository_label(&self.project, path))
            .collect();
        let no_forge = (!no_forge.is_empty()).then(|| {
            SharedString::from(format!(
                "No forge set for {}: choose it in the project's Settings",
                no_forge.join(", ")
            ))
        });
        if self.workspace.is_some() && self.ticket_field.is_none() {
            let field = cx.new(|cx| {
                let mut field = InputState::new(window, cx).placeholder("#123 or ABC-123");
                follow_theme(&mut field, cx);
                field
            });
            self._ticket_subscription =
                Some(
                    cx.subscribe_in(&field, window, |this, field, event, _, cx| {
                        if let InputEvent::PressEnter { .. } = event {
                            let typed = field.read(cx).value().trim().to_owned();
                            if !typed.is_empty() {
                                this.link_ticket(Some(typed), cx);
                            }
                        }
                    }),
                );
            self.ticket_field = Some(field);
        }
        let linked = self.place.as_ref().and_then(|p| p.ticket.clone());
        if linked.is_some() {
            self.last_ticket = linked.clone();
        }
        let ticket = linked.or_else(|| self.last_ticket.clone());
        // The ticket is why the workspace exists: its line opens the section's lines, before any
        // pull request.
        let ticket_content = ticket.map(|ticket| {
            let page = self.page.clone();
            let said = match (&ticket.title, &ticket.problem) {
                (_, Some(problem)) => problem.clone(),
                (title, None) => title.clone().unwrap_or_default(),
            };
            let url = ticket.url.clone();
            let row = div()
                .id("rail-ticket")
                .min_w_0()
                .flex()
                .items_center()
                .gap(space::XS)
                .overflow_hidden()
                .whitespace_nowrap()
                .mono_code()
                .when(url.is_some(), |d| d.cursor_pointer())
                .aria_label(SharedString::from(
                    format!(
                        "{} {} {said}",
                        ticket.reference,
                        ticket.state.clone().unwrap_or_default()
                    )
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                ))
                .child(
                    div()
                        .flex_none()
                        .child(SharedString::from(ticket.reference.clone())),
                )
                .child(tipped_when_cut(
                    div()
                        .id("rail-ticket-title")
                        .min_w_0()
                        .text_ellipsis()
                        .overflow_hidden()
                        .child(SharedString::from(said.clone())),
                    SharedString::from(said),
                    window,
                    cx,
                ))
                .presses(move |_, _, cx| {
                    if let Some(url) = &url {
                        page.update(cx, |page, _| page.open_link(url)).ok();
                    }
                });
            let row = hoverable(row, move |d, t| d.text_color(mix(p.mute, p.text, t)));
            fact_line(
                "rail-line-ticket".to_owned(),
                Some(glyphs::TICKET),
                "Ticket",
                ticket.reference.clone(),
                row,
                p,
            )
            .into_any_element()
        });
        // A linked ticket waits for its tracker: a skeleton holds its line's place until it is read.
        let ticket_pending = self
            .place
            .as_ref()
            .is_some_and(|place| place.ticket_pending);
        // Unlinked, the line folds away with what it last said.
        let ticket_present =
            ticket_pending || self.place.as_ref().is_some_and(|p| p.ticket.is_some());
        let ticket_line = presence(
            "rail-ticket-block",
            ticket_present,
            awaiting(
                "rail-ticket-wait",
                ticket_pending,
                skeleton_line("rail-ticket-skeleton".to_owned(), 150.),
                ticket_content.unwrap_or_else(|| div().into_any_element()),
            ),
        );
        // What the session noted for the memory: a link to the project's Memory tab, on what it
        // noted (`docs/memory.md`, "In the window").
        let noted = self.page.upgrade().map(|page| {
            let page = page.read(cx);
            (
                page.memory_noted(),
                page.id().to_owned(),
                page.title().to_owned(),
                page.shell(),
            )
        });
        let memory_line = {
            let count = noted.as_ref().map_or(0, |(count, ..)| *count);
            let said = format!("{count} noted");
            // The count fades to its new words as the session notes more.
            let value = noted.map(|(_, session, title, shell)| {
                let project = self.project.clone();
                changing(
                    "rail-memory-change",
                    SharedString::from(said.clone()),
                    move |said| {
                        hoverable(
                            div()
                                .id("rail-memory")
                                .aria_label(said.clone())
                                .cursor_pointer()
                                .child(said)
                                .presses(move |_, window, cx| {
                                    shell
                                        .update(cx, |shell, cx| {
                                            shell.open_memory_of_session(
                                                &project, &session, &title, window, cx,
                                            )
                                        })
                                        .ok();
                                }),
                            move |d, t| d.text_color(mix(p.mute, p.text, t)),
                        )
                        .into_any_element()
                    },
                )
            });
            presence(
                "rail-memory-block",
                count > 0,
                fact_line(
                    "rail-line-memory".to_owned(),
                    Some(glyphs::BOOK),
                    "Memory",
                    said.clone(),
                    div().children(value),
                    p,
                ),
            )
        };
        // Where the session runs, and goes with its next turn, while there is a choice.
        let account_line = {
            let runs = flottille_protocol::usage_limits::runs_said(&self.places);
            presence_of(
                "rail-account-block",
                runs.map(SharedString::from),
                move |said| {
                    let value = changing("rail-account-change", said.clone(), |said| {
                        div().child(said).into_any_element()
                    });
                    fact_line(
                        "rail-line-account".to_owned(),
                        None,
                        "Account",
                        said.to_string(),
                        value,
                        p,
                    )
                    .into_any_element()
                },
            )
        };
        let ticket_field = self
            .ticket_field
            .clone()
            .filter(|_| self.workspace.is_some());
        let ticket_error = self.ticket_error.clone();
        let mut facts: Vec<(&str, String)> = Vec::new();
        if let (Some(_), Some(place)) = (&self.workspace, &self.place)
            && !place.bases.is_empty()
        {
            facts.push(("From", place.bases.join(", ")));
        }
        // What the window knows of the section before the daemon answers: its repositories and
        // the base they started from, and whether the session is about a ticket.
        let (skeleton_repositories, skeleton_ticket, skeleton_from) = match self.page.upgrade() {
            Some(page) => {
                let page = page.read(cx);
                let ticket = page.subject().and_then(ticket_key).is_some();
                let (repositories, from) = page.shell().upgrade().map_or((0, false), |shell| {
                    let snapshot = shell.read(cx).snapshot();
                    match &self.workspace {
                        Some(name) => snapshot
                            .workspace(&self.project, name)
                            .map_or((0, false), |w| (w.repositories.len(), !w.bases.is_empty())),
                        None => snapshot
                            .projects
                            .iter()
                            .find(|p| p.name == self.project)
                            .map_or((0, false), |p| (p.repositories.len(), false)),
                    }
                });
                (repositories, ticket, from)
            }
            None => (0, false, false),
        };
        let workspace = div()
            .id("rail-workspace")
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.line)
            .pt(space::SM)
            .pb(space::MD)
            .child(
                rail_section(
                    "rail-workspace-heading",
                    "Workspace",
                    self.workspace_open,
                    {
                        rail_fold(rail.clone(), |rail: &mut Self, open| {
                            rail.workspace_open = open
                        })
                    },
                )
                .trailing(self.menu.clone())
                // Before the daemon's first answer the section is a skeleton; its lines replace it.
                .child(awaiting(
                    "rail-workspace-wait",
                    !self.place_known,
                    workspace_skeleton(skeleton_repositories, skeleton_ticket, skeleton_from),
                    div()
                        .id("rail-workspace-read")
                        .test_support()
                        .flex()
                        .flex_col()
                        .child(presence(
                            "rail-removing-block",
                            self.removing,
                            div()
                                .id("rail-removing")
                                .px(space::XS)
                                .py(space::XS)
                                .text_small()
                                .text_color(p.faint)
                                .child("Removing the workspace…")
                                .reads("Removing the workspace…")
                                .test_support(),
                        ))
                        .child(ticket_line)
                        .child(about_line)
                        .child(held_line)
                        .child(wait_top)
                        .child(memory_line)
                        .child(account_line)
                        .children(lines)
                        .child(presence(
                            "rail-no-forge-block",
                            no_forge.is_some(),
                            div()
                                .id("rail-no-forge")
                                .px(space::XS)
                                .py(space::XS)
                                .text_small()
                                .text_color(p.faint)
                                .children(no_forge.clone())
                                .reads(no_forge.unwrap_or_default())
                                .test_support(),
                        ))
                        .children(forge_problem.map(|problem| {
                            div()
                                .id("rail-forge-problem")
                                .px(space::XS)
                                .py(space::XS)
                                .text_small()
                                .text_color(p.faint)
                                .child(SharedString::from(problem))
                                .test_support()
                        }))
                        .child(presence(
                            "rail-ticket-field-block",
                            self.linking && ticket_field.is_some(),
                            div()
                                .id("rail-ticket-field")
                                .h(px(30.))
                                .mx(space::XS)
                                .my(space::XS)
                                .px(space::SM)
                                .rounded(radius::CONTROL)
                                .bg(p.field)
                                .border_1()
                                .border_color(p.field_line)
                                .flex()
                                .items_center()
                                .mono_small()
                                .children(ticket_field.map(|field| {
                                    text_input(
                                        div().id("rail-ticket-input").flex_1(),
                                        &field,
                                        "Ticket",
                                        window,
                                        cx,
                                    )
                                    .child(Input::new(&field))
                                }))
                                .test_support(),
                        ))
                        .child(presence_of(
                            "rail-ticket-error-block",
                            ticket_error,
                            move |error| {
                                div()
                                    .id("rail-ticket-error")
                                    .px(space::XS)
                                    .py(space::XS)
                                    .text_small()
                                    .text_color(p.fail)
                                    .child(error)
                                    .test_support()
                                    .into_any_element()
                            },
                        ))
                        .child(
                            div()
                                .id("rail-facts")
                                .pt(space::SM)
                                .flex()
                                .flex_col()
                                .children(facts.into_iter().map(|(key, value)| {
                                    let said = SharedString::from(value.clone());
                                    let value = tipped_when_cut(
                                        div()
                                            .id(ElementId::Name(
                                                format!("rail-fact-{key}-value").into(),
                                            ))
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .mono_code()
                                            .child(SharedString::from(value)),
                                        said.clone(),
                                        window,
                                        cx,
                                    );
                                    fact_line(format!("rail-fact-{key}"), None, key, said, value, p)
                                }))
                                .test_support(),
                        ),
                )),
            )
            .test_support();
        // Removed, the whole section folds away; the page and the rest of the rail stay.
        let workspace = presence("rail-workspace-block", !self.removed, workspace);
        let confirm = self.workspace.clone().map(|name| {
            let (this, again) = (cx.entity().downgrade(), cx.entity().downgrade());
            crate::dialogs::confirm(
                "rail-workspace-removal",
                format!("Remove the workspace {name}?"),
                self.confirming,
                cx,
            )
            .sentence(crate::project::removal_sentence(self.left()))
            .action("Remove workspace")
            .refused({
                let living = self
                    .page
                    .read_with(cx, |page, cx| page.living_here(cx))
                    .unwrap_or_default();
                let statuses = self.place.as_ref().map(|place| &place.statuses[..]);
                removal_refused(&self.project, statuses.unwrap_or_default(), &living)
            })
            .when(
                !self.teardown().is_empty() && self.left().is_none(),
                |confirm| {
                    let rail = cx.entity().downgrade();
                    confirm.child(crate::teardown::boxes(
                        "rail",
                        self.teardown(),
                        &self.teardown_checked,
                        0,
                        move |index, _, cx| {
                            rail.update(cx, |rail, cx| rail.toggle_teardown(index, cx))
                                .ok();
                        },
                        cx,
                    ))
                },
            )
            .on_confirm(move |_, cx| {
                this.update(cx, |rail, cx| rail.remove_workspace(cx)).ok();
            })
            .on_cancel(move |_, cx| {
                again
                    .update(cx, |rail, cx| {
                        rail.confirming = false;
                        cx.notify();
                    })
                    .ok();
            })
        });
        let removal = ComingList::confirm(&self.dates, cx);
        div()
            .id("rail")
            .size_full()
            .flex()
            .flex_col()
            .children(confirm)
            .child(removal)
            .child(
                div()
                    .id("rail-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(space::MD)
                    .pt(space::SM)
                    .pb(space::LG)
                    .flex()
                    .flex_col()
                    .child(agents)
                    .child(self.browsers.clone())
                    .child(workspace)
                    .child(self.dates.clone())
                    .child(self.subscriptions.clone())
                    .child(self.leaves.clone())
                    .child(self.exceptions.clone())
                    .child(self.commands.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .px(space::MD)
                    .pb(space::MD)
                    .child(self.waiting.clone()),
            )
            .test_support()
    }
}
