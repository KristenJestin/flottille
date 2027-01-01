//! Machines: the user's computers and phone, a row each: its picture, what it is for, who works
//! there and what it does now; then what is this computer's alone. The list and its changes are
//! this window's machine's, whichever one is chosen ([`MachinesSection`]); where the projects of
//! the others go is the chosen one's.
//!
//! What moves: a row unfolds, folds away and slides (`Item`); a face or a project comes into its
//! pile and leaves it sideways; a pile spreads over `PANEL` under the mouse or the keyboard; the
//! state fades to the next one; a machine that goes off fades; the details, the warnings and the
//! list itself unfold and fold away. The update of a machine (`crate::machine_update`) moves as it
//! says.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Align, Button, Field, Icon, Item, Listing, MenuItem, Modal, Placement, Popover, Select,
    SelectOption, Skeleton, Swatch, Swatches, Switch, changing, enter, fade, icon, palette,
    presence, presence_of, space, tipped,
};
use gpui_kit::base::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, Role, SharedString, StatefulInteractiveElement,
    Styled, Subscription, TestSupportExt as _, WeakEntity, Window, div, px,
};

use super::groups;
use crate::a11y::Told as _;
use crate::commands::{boxed, spaced, stack};
use crate::design::{LABEL, Scale as _, radius, step};
use crate::face::FaceSize;
use crate::fleet::{Doing, Fleet, FleetNow, Working};
use crate::glyphs;
use crate::machines::{Ask, COLOURS, ICONS, Machine, Machines, Member, how_it_failed, shade};
use crate::machines_page::{MachinesSection, Removal};
use crate::model::{Bot, BotLook};
use crate::sentences::{say, say_count};
use crate::settings::SettingsPage;
use crate::settings::card::{SettingsCard, chip, folded, line, part, setting};
use crate::settings::subject::{Line, Subject, place};
use crate::state::{AgentState, StateIcon, Status};
use crate::travelled_folder::TravelledFolder;

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "machines",
    groups::flottille,
    glyphs::MACHINES,
    || say!("settings.subjects.machines.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.waits(|page, cx| {
    let older = page.machines().read(cx).to_update() as u64;
    let said = || say_count!("settings.subjects.machines.to_update", older);
    (older > 0).then(|| said().into())
})
.read(|page, cx| {
    let section = page.machines().clone();
    // Its row says how many are to be updated, whichever subject is shown.
    let follows = cx.observe(&section, |_, _, cx| cx.notify());
    section.update(cx, |section, _| section.opened.followed = Some(follows));
})
.draw(draw);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("devices", || say!("settings.subjects.machines.yours"))
        .also(|| say!("settings.subjects.machines.words.devices")),
    Line::new("remote", || say!("settings.subjects.machines.remote"))
        .also(|| say!("settings.subjects.machines.words.remote")),
    Line::new("hub", || say!("settings.subjects.machines.hub"))
        .also(|| say!("settings.subjects.machines.words.hub"))
        .unfold(|page, cx| {
            page.machines.update(cx, |section, cx| {
                section.opened.details = true;
                cx.notify();
            })
        }),
    Line::new("travelled", || say!("settings.subjects.machines.travelled"))
        .also(|| say!("settings.subjects.machines.words.travelled")),
];

fn draw(
    page: &mut SettingsPage,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Vec<AnyElement> {
    let (section, travelled, of) = (
        page.machines.clone(),
        page.travelled.clone(),
        page.of.clone(),
    );
    let Some(fleet) = page
        .shell
        .upgrade()
        .map(|shell| shell.read(cx).fleet.clone())
    else {
        return Vec::new();
    };
    let key = ElementId::Name(
        format!("settings-machines-of-{}", of.as_deref().unwrap_or_default()).into(),
    );
    let view = window.use_keyed_state(key, cx, |window, cx| {
        MachinesPage::new(section, fleet, travelled, of, window, cx)
    });
    vec![view.into_any_element()]
}

// ── The dialogs ───────────────────────────────────────────────────────────────────────────────

/// The dialog of a machine's name, picture and colour.
pub const LOOK_MODAL: &str = "machine-look";
/// The dialog that says what to do where the hub is.
pub const GUIDE_MODAL: &str = "machine-guide";

/// What the page opened: its dialogs keep what they said while they fade out.
#[derive(Default)]
pub(crate) struct Opens {
    /// The address of the hub and how each machine is reached are unfolded.
    pub(crate) details: bool,
    looks: bool,
    look: Look,
    guides: bool,
    guide: Guide,
    /// Kept while a page of settings is open: what its row says follows the machines.
    followed: Option<Subscription>,
}

/// The machine whose look is being chosen, and what is chosen, by its place in `ICONS` and
/// `COLOURS`.
#[derive(Clone, Default)]
struct Look {
    name: String,
    icon: usize,
    colour: usize,
}

/// What is done on the hub's host, as the hub alone adds a machine and gives its role.
#[derive(Clone, Default)]
enum Guide {
    #[default]
    Add,
    /// To let this machine run bots.
    Role(String),
}

pub(crate) fn look_is_open(section: &MachinesSection) -> bool {
    section.opened.looks
}

pub(crate) fn guide_is_open(section: &MachinesSection) -> bool {
    section.opened.guides
}

impl MachinesSection {
    /// Opens the name and look of `name`, what it has now chosen already.
    fn open_card(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(look) = self.look_of(name) else {
            return;
        };
        if let Some(field) = self.rename_field().cloned() {
            field.update(cx, |field, cx| field.set_value(name.to_owned(), window, cx));
        }
        self.opened.look = look;
        self.opened.looks = true;
        self.modals()
            .clone()
            .update(cx, |modals, cx| modals.open(LOOK_MODAL, cx));
        cx.notify();
    }

    fn open_guide(&mut self, guide: Guide, cx: &mut Context<Self>) {
        self.opened.guide = guide;
        self.opened.guides = true;
        self.modals()
            .clone()
            .update(cx, |modals, cx| modals.open(GUIDE_MODAL, cx));
        cx.notify();
    }

    /// The look `name` has now.
    fn look_of(&self, name: &str) -> Option<Look> {
        let member = self.machines()?.members.iter().find(|m| m.name == name)?;
        let (icon, colour) = member.look();
        Some(Look {
            name: name.to_owned(),
            icon: ICONS.iter().position(|(key, _)| *key == icon).unwrap_or(0),
            colour: (COLOURS.iter())
                .position(|(key, ..)| *key == colour)
                .unwrap_or(0),
        })
    }

    /// What the dialog would change, `None` when nothing.
    fn card(&self, cx: &App) -> Option<Ask> {
        let Look { name, icon, colour } = self.opened.look.clone();
        let was = self.look_of(&name)?;
        let typed = self.rename_field()?.read(cx).value().trim().to_owned();
        let new_name = (typed != name && !typed.is_empty()).then_some(typed.clone());
        let look = ((icon, colour) != (was.icon, was.colour))
            .then(|| (ICONS[icon].0.to_owned(), COLOURS[colour].0.to_owned()));
        (!typed.is_empty() && (new_name.is_some() || look.is_some())).then_some(Ask::Card {
            name,
            new_name,
            look,
        })
    }

    fn save_card(&mut self, cx: &mut Context<Self>) {
        if let Some(ask) = self.card(cx) {
            self.opened.looks = false;
            self.change(ask, cx);
        }
    }
}

/// A machine's name, its picture and its colour, and above them what it will look like.
pub(crate) fn look_dialog(
    section: &Entity<MachinesSection>,
    _: &mut Window,
    cx: &mut App,
) -> Modal {
    let s = section.read(cx);
    let (open, look) = (s.opened.looks, s.opened.look.clone());
    let savable = s.card(cx).is_some() && s.waits().is_none();
    let name = s.rename_field().cloned().map(|field| {
        spaced(
            space::XL,
            Field::new(
                "machine-look-name-field",
                say!("settings.subjects.machines.look.name"),
                boxed("machine-look-name", Input::new(&field), cx),
            ),
        )
    });
    let to = section.downgrade();
    let choose = move |change: fn(&mut Look, usize)| {
        let to = to.clone();
        move |at: usize, cx: &mut App| {
            to.update(cx, |s, cx| {
                change(&mut s.opened.look, at);
                cx.notify();
            })
            .ok();
        }
    };
    let pictures = ICONS.iter().enumerate().map(|(at, (key, title))| {
        let choose = choose(|look, at| look.icon = at);
        Button::choice(part("machine-look-icon", key), *title, at == look.icon)
            .leading(glyphs::device(key))
            .icon_only(true)
            .on_click(move |_, _, cx| choose(at, cx))
    });
    let choose_colour = choose(|look, at| look.colour = at);
    let colours = COLOURS
        .iter()
        .fold(
            Swatches::new(
                "machine-look-colour",
                say!("settings.subjects.machines.look.colour"),
            ),
            |swatches, (key, title, _)| swatches.swatch(Swatch::new(*key, *title, shade(key))),
        )
        .chosen(look.colour)
        .on_choose(move |at, _, cx| choose_colour(at, cx));
    let (glyph, colour) = (ICONS[look.icon].0, COLOURS[look.colour].0);
    let drawn = tile(glyph, colour, SEEN, 0., cx);
    let seen = changing(
        "machine-look-seen",
        format!("{glyph} {colour}"),
        move |_| drawn.into_any_element(),
    );
    let (closed, saved) = (section.downgrade(), section.downgrade());
    crate::dialogs::modal_of(
        LOOK_MODAL,
        say!("settings.subjects.machines.look.title"),
        open,
        section,
        cx,
    )
    .takes_focus()
    .on_close(move |_, cx| {
        closed
            .update(cx, |s, cx| {
                s.opened.looks = false;
                cx.notify();
            })
            .ok();
    })
    .child(
        stack(space::XL)
            .child(spaced(space::XL, div().flex().justify_center().child(seen)))
            .children(name)
            .child(spaced(
                space::XL,
                Field::new(
                    "machine-look-icon-field",
                    say!("settings.subjects.machines.look.picture"),
                    div().flex().gap(space::SM).children(pictures),
                ),
            ))
            .child(spaced(
                space::XL,
                Field::new(
                    "machine-look-colour-field",
                    say!("settings.subjects.machines.look.colour"),
                    colours,
                ),
            )),
    )
    .action(
        Button::primary("machine-look-save", say!("common.save"))
            .disabled(!savable)
            .on_click(move |_, _, cx| {
                saved.update(cx, |s, cx| s.save_card(cx)).ok();
            }),
    )
}

/// What to do on the hub's host: a step after the other, the command to copy.
pub(crate) fn guide_dialog(
    section: &Entity<MachinesSection>,
    _: &mut Window,
    cx: &mut App,
) -> Modal {
    let p = palette(cx);
    let s = section.read(cx);
    let (open, guide) = (s.opened.guides, s.opened.guide.clone());
    let (title, first, command, then): (SharedString, _, _, &[&'static str]) = match &guide {
        Guide::Add => (
            say!("settings.subjects.machines.add.title").into(),
            say!("settings.subjects.machines.add.hub"),
            say!("settings.subjects.machines.add.command").to_owned(),
            &[
                say!("settings.subjects.machines.add.computer"),
                say!("settings.subjects.machines.add.phone"),
            ],
        ),
        Guide::Role(name) => (
            say!("settings.subjects.machines.runs.title", name = name).into(),
            say!("settings.subjects.machines.runs.hub"),
            say!("settings.subjects.machines.runs.command", name = name),
            &[],
        ),
    };
    let said = |n: usize, words: &'static str| {
        spaced(
            space::LG,
            div()
                .id(("machine-guide-step", n))
                .reads(words)
                .text_interface()
                .text_color(p.text)
                .child(words)
                .test_support(),
        )
    };
    let closed = section.downgrade();
    crate::dialogs::modal_of(GUIDE_MODAL, title, open, section, cx)
        .takes_focus()
        .on_close(move |_, cx| {
            closed
                .update(cx, |s, cx| {
                    s.opened.guides = false;
                    cx.notify();
                })
                .ok();
        })
        .child(
            stack(space::LG)
                .child(said(0, first))
                .child(spaced(
                    space::LG,
                    div()
                        .px(space::MD)
                        .py(space::SM)
                        .rounded(radius::CONTROL)
                        .bg(p.card)
                        .child(crate::programs::command_row(
                            "machine-guide-command".to_owned(),
                            command.into(),
                            p,
                        )),
                ))
                .children(then.iter().enumerate().map(|(n, words)| said(n + 1, words))),
        )
}

// ── The page ──────────────────────────────────────────────────────────────────────────────────

/// The picture of a machine in its row, and in the dialog that changes it.
const TILE: Pixels = px(32.);
const SEEN: Pixels = px(76.);
/// The least room of what a machine does: the piles before it end at the same place in each row.
const STATE: Pixels = px(128.);
/// The width of its menu.
const MENU: Pixels = px(264.);
/// The box of the mark of a state.
const MARK: Pixels = px(16.);

/// The machines of the user, and what is this one's alone.
pub struct MachinesPage {
    section: Entity<MachinesSection>,
    fleet: Entity<FleetNow>,
    travelled: Entity<TravelledFolder>,
    /// The machine whose settings are shown, when it is another.
    of: Option<String>,
    rows: Listing<Member>,
    menus: HashMap<String, Entity<Popover>>,
    marks: HashMap<String, (Entity<Status>, Entity<StateIcon>)>,
    _follows: Vec<Subscription>,
}

impl MachinesPage {
    fn new(
        section: Entity<MachinesSection>,
        fleet: Entity<FleetNow>,
        travelled: Entity<TravelledFolder>,
        of: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        section.update(cx, |section, cx| section.fields(window, cx));
        let _follows = vec![
            cx.observe(&section, |this: &mut Self, _, cx| this.again(cx)),
            cx.observe(&fleet, |this: &mut Self, _, cx| this.again(cx)),
            cx.observe(&travelled, |_, _, cx| cx.notify()),
        ];
        Self {
            section,
            fleet,
            travelled,
            of,
            rows: Listing::default().at_rest(),
            menus: HashMap::new(),
            marks: HashMap::new(),
            _follows,
        }
    }

    /// Drawn again, an open menu too.
    fn again(&mut self, cx: &mut Context<Self>) {
        for menu in self.menus.values() {
            menu.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// The card of the machines, or the one way in while this one is alone.
    fn yours(
        &mut self,
        read: &Machines,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let forgotten = read.forgotten();
        if !read.member() && !forgotten {
            return self.alone(cx);
        }
        // This one first, then the others as the list has them.
        let is_this = |member: &Member| read.this.as_deref() == Some(member.name.as_str());
        let mut members: Vec<Member> = read.members.clone();
        members.sort_by_key(|member| !is_this(member));
        self.rows.sync(
            members.into_iter().map(|m| (m.name.clone(), m)),
            cx.background_executor().now(),
            cx.reduce_motion(),
        );
        let drawn: Vec<(String, Placement, Member)> = (self.rows.rows())
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let known = |name: &String| drawn.iter().any(|(key, ..)| key == name);
        self.menus.retain(|name, _| known(name));
        self.marks.retain(|name, _| known(name));
        // A list its hub forgot is an old one.
        let old = fade("member-list-old", forgotten, PANEL, window, cx);
        let p = palette(cx);
        let mut rows = Vec::new();
        for (n, (name, placement, member)) in drawn.into_iter().enumerate() {
            let row = self.row(read, &member, window, cx);
            let row = div()
                .when(n > 0, |d| d.border_t_1().border_color(p.line))
                .child(row);
            rows.push(Item::new(part("member-item", &name), placement, row));
        }
        let list = div()
            .id("member-list")
            .role(Role::List)
            .aria_label(say!("settings.subjects.machines.yours"))
            .flex()
            .flex_col()
            .opacity(1. - 0.5 * old)
            .children(rows)
            .test_support();
        let section = self.section.downgrade();
        let add = Button::secondary("add-machine", say!("settings.subjects.machines.add.button"))
            .leading(Icon::Plus)
            .on_click(move |_, _, cx| {
                section
                    .update(cx, |section, cx| section.open_guide(Guide::Add, cx))
                    .ok();
            });
        SettingsCard::new("devices")
            .title(say!("settings.subjects.machines.yours"))
            .sentence(say!("settings.subjects.machines.yours_line"))
            .trailing(add)
            .under(self.warnings(read, cx))
            .line(list)
            .into_any_element()
    }

    /// This machine is linked to no other: what that would bring, and the one way in.
    fn alone(&self, cx: &mut Context<Self>) -> AnyElement {
        let connecting = self.section.read(cx).is_connecting();
        let section = self.section.downgrade();
        let link = Button::primary("connect-hub", say!("settings.subjects.machines.alone.link"))
            .disabled(connecting)
            .on_click(move |_, window, cx| {
                section
                    .update(cx, |section, cx| section.open_connect(window, cx))
                    .ok();
            });
        SettingsCard::new("hub-connect")
            .title(say!("settings.subjects.machines.yours"))
            .line(setting(
                "hub-connect-line",
                say!("settings.subjects.machines.alone.title"),
                Some(say!("settings.subjects.machines.alone.line").into()),
                link,
                cx,
            ))
            .into_any_element()
    }

    /// What is wrong with the hub, in words: it does not know this machine any more, or it does not
    /// answer. How it failed is in the details.
    fn warnings(&self, read: &Machines, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let forgotten = read.forgotten();
        let down = read
            .hub
            .as_ref()
            .is_some_and(|hub| !hub.forgotten && !hub.usable());
        let said = move |id: &'static str, words: &'static str, ink| {
            div()
                .id(id)
                .reads(words)
                .text_detail()
                .text_color(ink)
                .child(words)
                .test_support()
        };
        let section = self.section.downgrade();
        let connecting = self.section.read(cx).is_connecting();
        let lost = div()
            .px(space::LG)
            .pb(space::MD)
            .flex()
            .items_center()
            .gap(space::MD)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(step::HAIR)
                    .child(said(
                        "devices-forgotten",
                        say!("settings.subjects.machines.forgotten.title"),
                        p.text,
                    ))
                    .child(said(
                        "devices-forgotten-sentence",
                        say!("settings.subjects.machines.forgotten.line"),
                        p.mute,
                    )),
            )
            .child(
                div().flex_none().child(
                    Button::primary(
                        "pair-again",
                        say!("settings.subjects.machines.forgotten.again"),
                    )
                    .disabled(connecting)
                    .on_click(move |_, window, cx| {
                        section
                            .update(cx, |section, cx| section.pair_again(window, cx))
                            .ok();
                    }),
                ),
            );
        let silent = down.then(|| SharedString::from(say!("settings.subjects.machines.hub_down")));
        div()
            .flex()
            .flex_col()
            .child(presence("devices-forgotten-block", forgotten, lost))
            .child(presence_of("devices-hub-down", silent, move |words| {
                div()
                    .px(space::LG)
                    .pb(space::MD)
                    .child(
                        div()
                            .id("devices-hub-down-line")
                            .reads(words.clone())
                            .text_detail()
                            .text_color(p.mute)
                            .child(words)
                            .test_support(),
                    )
                    .into_any_element()
            }))
            .into_any_element()
    }

    /// A machine: its picture, its name and what tells it, who works there, what it does, its menu.
    fn row(
        &mut self,
        read: &Machines,
        member: &Member,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let name = member.name.as_str();
        let seen = Seen::of(read, member, &self.fleet.read(cx).fleet);
        let off = fade(
            part(&format!("member-{name}"), "is-off"),
            seen.doing == Doing::Off,
            PANEL,
            window,
            cx,
        );
        let (glyph, colour) = member.look();
        let picture = tile(&glyph, &colour, TILE, off, cx)
            .id(part("member-icon", name))
            .reads(member.look_words())
            .test_support();
        let role = div()
            .id(part("member-runs", name))
            .reads(seen.role)
            .flex_none()
            .child(
                icon(seen.role_glyph())
                    .size(MARK)
                    .text_color(p.faint_over(1.)),
            );
        let role = tipped(role, seen.role, 16., window, cx).into_any_element();
        let hub = chip(
            part("member-hub", name),
            seen.hub
                .then(|| say!("settings.subjects.machines.tag_hub").into()),
            say!("settings.subjects.machines.tag_hub_means"),
            window,
            cx,
        );
        let section = self.section.read(cx);
        let said = (seen.machine.as_ref()).and_then(|machine| section.update_of(machine));
        // Its update takes the place of its number.
        let older = (seen.machine.as_ref())
            .filter(|machine| said.is_none() && section.is_older(machine))
            .and_then(|machine| machine.version.clone());
        let section = self.section.downgrade();
        let update = crate::machine_update::control(section, name, said, window, cx);
        let version = chip(
            part("member-version", name),
            older.map(SharedString::from),
            say!("settings.subjects.machines.tag_old_means"),
            window,
            cx,
        );
        let piles = self.piles(name, &seen, window, cx);
        let state = self.state(name, &seen, window, cx);
        let menu = self.menu(name, cx);
        line()
            .id(part("member", name))
            .role(Role::ListItem)
            .aria_label(SharedString::from(name.to_owned()))
            .child(picture)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .opacity(1. - 0.45 * off)
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_interface()
                            .text_color(p.text)
                            .child(name.to_owned()),
                    )
                    .child(role)
                    .children(hub)
                    .children(version)
                    .children(update),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .opacity(1. - 0.45 * off)
                    .children(piles),
            )
            .child(state)
            .child(div().flex_none().child(menu))
            .test_support()
            .into_any_element()
    }

    /// The bots at work there, then the projects.
    fn piles(
        &self,
        name: &str,
        seen: &Seen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [AnyElement; 2] {
        let now = self.fleet.read(cx);
        let (fleet, pictures) = (&now.fleet, &now.pictures);
        let bots: Vec<Piled> = (seen.bots(fleet).into_iter())
            .map(|(bot, on)| Piled {
                key: bot.id.clone(),
                words: match on.is_empty() {
                    true => bot.name.clone(),
                    false => say!(
                        "settings.subjects.machines.works_on",
                        who = bot.name,
                        what = on.join(", ")
                    ),
                }
                .into(),
                drawn: Drawn::Bot(
                    Box::new(bot.clone()),
                    pictures.get(&bot.id).cloned(),
                    fleet.asking.contains(&bot.id),
                ),
            })
            .collect();
        let projects: Vec<Piled> = (seen.projects(fleet).into_iter())
            .map(|(project, who)| Piled {
                key: project.clone(),
                words: say!(
                    "settings.subjects.machines.worked_by",
                    project = project,
                    who = who.join(", ")
                )
                .into(),
                drawn: Drawn::Project(project),
            })
            .collect();
        // Read whole, whatever is shown of it.
        let names = seen
            .bots(fleet)
            .into_iter()
            .map(|(bot, _)| bot.name.clone());
        let bots_said = say!(
            "settings.subjects.machines.pile_bots",
            names = names.collect::<Vec<_>>().join(", ")
        );
        let names = projects.iter().map(|project| project.key.clone());
        let projects_said = say!(
            "settings.subjects.machines.pile_projects",
            names = names.collect::<Vec<_>>().join(", ")
        );
        [
            pile(format!("member-bots-{name}"), bots_said, bots, window, cx),
            pile(
                format!("member-projects-{name}"),
                projects_said,
                projects,
                window,
                cx,
            ),
        ]
    }

    /// What it does now: its mark and its words, since when it is off under the mouse.
    fn state(
        &mut self,
        name: &str,
        seen: &Seen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let words = seen.state_words();
        let moves = match seen.doing {
            Doing::Works(_) => Some(AgentState::Running),
            Doing::Waits(_) => Some(AgentState::NeedsYou),
            _ => None,
        };
        let mark = moves.map(|state| {
            let (status, mark) = (self.marks.entry(name.to_owned()))
                .or_insert_with(|| {
                    let status = cx.new(|_| Status::new(state));
                    let mark = cx.new(|cx| StateIcon::new(status.clone(), cx));
                    (status, mark)
                })
                .clone();
            if status.read(cx).state() != state {
                status.update(cx, |status, cx| status.set(state, cx));
            }
            mark
        });
        let dot = match seen.doing {
            Doing::On => Some((p.ok, p.ok)),
            Doing::Off | Doing::Apart => Some((p.ok.opacity(0.), p.faint)),
            _ => None,
        };
        let ink = match seen.doing {
            Doing::Waits(_) => p.wait_ink(),
            Doing::Off | Doing::Apart | Doing::Unknown => p.faint,
            _ => p.text,
        };
        let waits = matches!(seen.doing, Doing::Waits(_));
        let id = part("member-state", name);
        let cell = changing(part("member-state-change", name), words, move |words| {
            div()
                .flex()
                .items_center()
                .gap(space::SM)
                .text_interface()
                .text_color(ink)
                .when(waits, |d| d.font_weight(LABEL))
                .child(
                    div()
                        .flex_none()
                        .size(MARK)
                        .flex()
                        .items_center()
                        .justify_center()
                        .children(mark)
                        .children(dot.map(|(fill, edge)| {
                            div()
                                .size(space::SM)
                                .rounded_full()
                                .border_1()
                                .border_color(edge)
                                .bg(fill)
                        })),
                )
                .child(
                    div()
                        .id(id)
                        .reads(words.clone())
                        .min_w_0()
                        .whitespace_nowrap()
                        .child(words)
                        .test_support(),
                )
                .into_any_element()
        });
        let cell = div()
            .id(part("member-since", name))
            .flex_none()
            .min_w(STATE)
            .child(cell);
        match seen.since() {
            Some(since) => tipped(cell, since, 21., window, cx).into_any_element(),
            None => cell.into_any_element(),
        }
    }

    /// Its menu: what the row says in pictures, in words, then what one can do.
    fn menu(&mut self, name: &str, cx: &mut Context<Self>) -> Entity<Popover> {
        if let Some(menu) = self.menus.get(name) {
            return menu.clone();
        }
        let this = cx.entity().downgrade();
        let (button, name_) = (part("member-more", name), name.to_owned());
        let menu = cx.new(|cx: &mut Context<Popover>| {
            let menu = cx.entity().downgrade();
            Popover::new(
                part("member-menu", &name_),
                move |open, toggle, _, _| {
                    Button::icon(button.clone(), Icon::More, say!("common.more"))
                        .tooltip_hidden(open)
                        .expanded(open)
                        .track_focus(toggle.focus())
                        .on_click(move |_, window, cx| toggle.call(window, cx))
                        .into_any_element()
                },
                move |_, cx| Self::menu_content(&this, &menu, &name_, cx),
                cx,
            )
            .align(Align::End)
            .label(say!("common.more"))
        });
        self.menus.insert(name.to_owned(), menu.clone());
        menu
    }

    fn menu_content(
        this: &WeakEntity<Self>,
        menu: &WeakEntity<Popover>,
        name: &str,
        cx: &mut App,
    ) -> AnyElement {
        let p = palette(cx);
        let Some(this) = this.upgrade() else {
            return div().into_any_element();
        };
        let section = this.read(cx).section.clone();
        let fleet = &this.read(cx).fleet.read(cx).fleet;
        let s = section.read(cx);
        let member = s
            .machines()
            .and_then(|read| Some((read, read.members.iter().find(|m| m.name == name)?)));
        let Some((read, member)) = member else {
            return div().into_any_element();
        };
        let seen = Seen::of(read, member, fleet);
        let said = seen.said(fleet);
        let waits = s.waits();
        let could_run = member.role != "runner" && member.could_run_agents();
        let item = |id: &str, words: &'static str, glyph: Icon| {
            let item = MenuItem::new(part(id, name), words).leading(glyph);
            match &waits {
                Some(why) => item.disabled(why.clone()),
                None => item,
            }
        };
        let does =
            |act: fn(&mut MachinesSection, &str, &mut Window, &mut Context<MachinesSection>)| {
                let (menu, section, name) = (menu.clone(), section.clone(), name.to_owned());
                move |window: &mut Window, cx: &mut App| {
                    menu.update(cx, |menu, cx| menu.close(window, cx)).ok();
                    section.update(cx, |section, cx| act(section, &name, window, cx));
                }
            };
        let look = item(
            "member-look",
            say!("settings.subjects.machines.menu_look"),
            glyphs::SLIDERS,
        );
        let look = match waits {
            Some(_) => look,
            None => look.on_click(does(|section, name, window, cx| {
                section.open_card(name, window, cx)
            })),
        };
        let runs = could_run.then(|| {
            MenuItem::new(
                part("member-role", name),
                say!("settings.subjects.machines.menu_runs"),
            )
            .leading(glyphs::BOT)
            .on_click(does(|section, name, _, cx| {
                section.open_guide(Guide::Role(name.to_owned()), cx)
            }))
        });
        let remove = item(
            "member-remove",
            say!("settings.subjects.machines.menu_remove"),
            Icon::Trash,
        );
        let remove = match waits {
            Some(_) => remove,
            None => remove.danger().on_click(does(|section, name, _, cx| {
                section.ask_removal(Removal::Member(name.to_owned()), cx)
            })),
        };
        div()
            .id(part("member-menu-body", name))
            .w(MENU)
            .flex()
            .flex_col()
            .gap(step::HAIR)
            .child(
                div()
                    .px(space::SM)
                    .pt(step::TIGHT)
                    .pb(space::SM)
                    .flex()
                    .gap(space::SM)
                    .child(
                        div().flex_none().pt(step::HAIR).child(
                            icon(seen.role_glyph())
                                .size(MARK)
                                .text_color(p.faint_over(1.)),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(step::HAIR)
                            .child(
                                div()
                                    .id(part("member-says-role", name))
                                    .reads(seen.role)
                                    .text_interface()
                                    .text_color(p.text)
                                    .child(seen.role)
                                    .test_support(),
                            )
                            .children(said.into_iter().enumerate().map(|(n, words)| {
                                div()
                                    .id(part("member-says", &format!("{name}-{n}")))
                                    .reads(words.clone())
                                    .text_detail()
                                    .text_color(p.mute)
                                    .child(words)
                                    .test_support()
                            })),
                    ),
            )
            .child(div().h(px(1.)).mb(step::HAIR).bg(p.line))
            .child(look)
            .children(runs)
            .child(remove)
            .test_support()
            .into_any_element()
    }

    /// What is this machine's alone: whether it is linked, where it makes the projects of the
    /// others, and how it reaches them.
    fn this_one(
        &self,
        shown: Option<&Machines>,
        off: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let section = self.section.read(cx);
        let configuring = section.is_configuring();
        let open = section.opened.details;
        let name = shown
            .and_then(|read| read.this.clone())
            .unwrap_or_else(|| say!("settings.subjects.machines.this").to_owned());
        let to = self.section.downgrade();
        let linked = Switch::new(
            "remote-switch",
            !off,
            say!("settings.subjects.machines.remote"),
        )
        .unlabelled()
        .disabled(configuring)
        .on_click(move |_, _, cx| {
            to.update(cx, |section, cx| match off {
                true => section.turn_on(cx),
                false => section.ask_removal(Removal::Remote, cx),
            })
            .ok();
        });
        let line = match off {
            true => say!("settings.subjects.machines.remote_off_line"),
            false => say!("settings.subjects.machines.remote_line"),
        };
        let mut card = SettingsCard::new("this-machine").title(name).line(place(
            "remote",
            setting(
                "remote",
                say!("settings.subjects.machines.remote"),
                Some(line.into()),
                linked,
                cx,
            ),
        ));
        if self.of.is_none() {
            card = card.line(place("travelled", self.folder(cx)));
        }
        let details = shown.filter(|read| read.hub.is_some());
        if let Some(read) = details {
            card = card.line(place("hub", self.details(read, open, window, cx)));
        }
        card.into_any_element()
    }

    /// Where the machine shown makes the projects that come with another's launches.
    fn folder(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let travelled = self.travelled.read(cx);
        let shown = travelled.shown();
        let own = shown.and_then(|shown| shown.own.clone());
        // Why it cannot be read, or cannot be followed.
        let wrong = match shown {
            None => travelled.problem().map(str::to_owned),
            Some(shown) => (shown.error.as_ref())
                .map(|why| say!("settings.subjects.machines.folder.unread", why = why)),
        };
        let ours = say!("settings.subjects.machines.folder.default");
        let mut options = vec![SelectOption::new("default", ours)];
        let chosen = usize::from(own.is_some());
        options.extend(
            own.map(|own| {
                SelectOption::new("own", crate::workspaces_folder::relative_to_home(&own))
            }),
        );
        options.push(SelectOption::new(
            "another",
            say!("settings.subjects.machines.folder.another"),
        ));
        let last = options.len() - 1;
        let to = self.travelled.downgrade();
        let select = Select::new("travelled-folder-where", options, chosen)
            .fit()
            .disabled(shown.is_none())
            .on_choose(move |at, window, cx| {
                to.update(cx, |travelled, cx| match at {
                    0 => travelled.use_default(cx),
                    at if at == last => travelled.edit(window, cx),
                    _ => {}
                })
                .ok();
            });
        div()
            .flex()
            .flex_col()
            .child(setting(
                "travelled-folder",
                say!("settings.subjects.machines.travelled"),
                Some(say!("settings.subjects.machines.travelled_line").into()),
                select,
                cx,
            ))
            .child(presence_of(
                "travelled-folder-wrong",
                wrong.map(SharedString::from),
                move |why| {
                    div()
                        .id("travelled-folder-error")
                        .reads(why.clone())
                        .pb(space::MD)
                        .text_detail()
                        .text_color(p.fail)
                        .child(why)
                        .test_support()
                        .into_any_element()
                },
            ))
            .into_any_element()
    }

    /// The hub's address and whether it answers, then how each machine is reached: what one reads
    /// when a machine is missing.
    fn details(
        &self,
        read: &Machines,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let fact = |id: String, name: SharedString, says: String, mono: bool| {
            let said = SharedString::from(says);
            div()
                .flex()
                .gap(space::MD)
                .text_detail()
                .child(div().w(STATE).flex_none().text_color(p.mute).child(name))
                .child(
                    div()
                        .id(ElementId::Name(id.into()))
                        .reads(said.clone())
                        .flex_1()
                        .min_w_0()
                        .text_color(p.text)
                        .when(mono, |d| d.mono_code())
                        .child(said)
                        .test_support(),
                )
        };
        let hub = read.hub.as_ref();
        let facts = hub.into_iter().flat_map(|hub| {
            let state = match (hub.usable(), hub.reason.as_deref()) {
                (false, Some(why)) => format!("{}: {}", hub.state_words(), how_it_failed(why)),
                _ => hub.state_words(),
            };
            [
                fact(
                    "hub-address".to_owned(),
                    say!("settings.subjects.machines.hub").into(),
                    hub.url.clone(),
                    true,
                ),
                fact("hub-state".to_owned(), "".into(), state, false),
            ]
        });
        let links = read.machines.iter().map(|machine| {
            fact(
                format!("member-link-{}", machine.name),
                machine.name.clone().into(),
                machine.link_words(),
                false,
            )
        });
        let body = div()
            .flex()
            .flex_col()
            .gap(step::TIGHT)
            .pb(space::XS)
            .child(
                div()
                    .id("hub-sentence")
                    .reads(say!("settings.subjects.machines.hub_line"))
                    .pb(space::XS)
                    .text_detail()
                    .text_color(p.mute)
                    .child(say!("settings.subjects.machines.hub_line"))
                    .test_support(),
            )
            .children(facts)
            .children(links);
        let to = self.section.downgrade();
        folded(
            "machines-details",
            say!("settings.subjects.machines.details"),
            open,
            body,
            move |open, _, cx| {
                to.update(cx, |section, cx| {
                    section.opened.details = open;
                    cx.notify();
                })
                .ok();
            },
            window,
            cx,
        )
    }
}

impl Render for MachinesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let section = self.section.read(cx);
        let Some(read) = section.machines().cloned() else {
            return Skeleton::new("machines-skeleton")
                .h(px(240.))
                .into_any_element();
        };
        let off = read.off.is_some();
        // Turned off, the list folds away as it was.
        let shown = match off {
            true => section.kept().cloned(),
            false => Some(read),
        };
        let yours = shown.as_ref().map(|read| self.yours(read, window, cx));
        let this_one = self.this_one(shown.as_ref(), off, window, cx);
        let theirs = self.of.clone().map(|name| {
            SettingsCard::new("that-machine")
                .title(name)
                .line(place("travelled", self.folder(cx)))
        });
        div()
            .id("machines-blocks")
            .flex()
            .flex_col()
            .child(presence(
                "machines-rest",
                !off && yours.is_some(),
                div()
                    .pb(space::XXL)
                    .children(yours.map(|yours| place("devices", yours))),
            ))
            .child(enter("enter-this-machine", 1, this_one))
            .children(theirs.map(|theirs| {
                div()
                    .pt(space::XXL)
                    .child(enter("enter-that-machine", 2, theirs))
            }))
            .test_support()
            .into_any_element()
    }
}

/// What a row and its menu say of a machine.
struct Seen {
    machine: Option<Machine>,
    working: Vec<Working>,
    doing: Doing,
    runs: bool,
    /// Whether it runs bots, or only answers.
    role: &'static str,
    hub: bool,
    this: bool,
    /// Its version, when it is an old one.
    older: Option<String>,
    added_by: Option<String>,
}

impl Seen {
    fn of(read: &Machines, member: &Member, fleet: &Fleet) -> Self {
        let this = read.this.as_deref() == Some(member.name.as_str());
        let machine = read.seen(member).filter(|_| !this).cloned();
        let doing = match (&machine, this) {
            (_, true) => Doing::of(None, fleet.on(&member.name)),
            (Some(machine), _) => Doing::of(Some(&machine.state), fleet.on(&machine.name)),
            // A phone, which is no machine: nothing says whether it is on.
            (None, _) if member.machine.is_none() => Doing::Unknown,
            (None, _) => Doing::Apart,
        };
        let working = match doing {
            Doing::Apart | Doing::Unknown => Vec::new(),
            _ => {
                let name = machine.as_ref().map_or(&member.name, |m| &m.name);
                fleet.on(name).to_vec()
            }
        };
        let older = (machine.as_ref())
            .filter(|machine| machine.behind == Some(true))
            .and_then(|machine| machine.version.clone());
        Self {
            working,
            doing,
            runs: member.role == "runner",
            role: match member.role.as_str() {
                "runner" => say!("settings.subjects.machines.role_runner"),
                "viewer" => say!("settings.subjects.machines.role_viewer"),
                _ => say!("settings.subjects.machines.role_controller"),
            },
            hub: (read.hub.as_ref()).is_some_and(|hub| holds_hub(&hub.url, &member.name, this)),
            this,
            older,
            // By the hub, as every one now: only another machine says something.
            added_by: (read.members.iter())
                .map(|other| &other.name)
                .find(|name| **name == member.added_by && **name != member.name)
                .cloned(),
            machine,
        }
    }

    fn role_glyph(&self) -> Icon {
        match self.runs {
            true => glyphs::BOT,
            false => glyphs::MESSAGE,
        }
    }

    fn state_words(&self) -> SharedString {
        match self.doing {
            Doing::Unknown => "".into(),
            Doing::Off => say!("settings.subjects.machines.off").into(),
            Doing::Apart => say!("settings.subjects.machines.apart").into(),
            Doing::On => say!("settings.subjects.machines.on").into(),
            Doing::Works(n) => say_count!("settings.subjects.machines.works", n as u64).into(),
            Doing::Waits(n) => say_count!("settings.subjects.machines.waits", n as u64).into(),
        }
    }

    /// Since when it is off.
    fn since(&self) -> Option<SharedString> {
        let since = self.machine.as_ref()?.since?;
        (self.doing == Doing::Off).then(|| {
            let when = crate::session::said_at(since);
            say!("settings.subjects.machines.off_since", when = when).into()
        })
    }

    /// The bots at work there, each once, with the projects it works on.
    fn bots<'a>(&self, fleet: &'a Fleet) -> Vec<(&'a Bot, Vec<String>)> {
        let mut bots: Vec<(&Bot, Vec<String>)> = Vec::new();
        for working in &self.working {
            let Some(bot) = working.bot.as_deref().and_then(|id| fleet.bot(id)) else {
                continue;
            };
            let at = bots.iter().position(|(known, _)| known.id == bot.id);
            let at = at.unwrap_or_else(|| {
                bots.push((bot, Vec::new()));
                bots.len() - 1
            });
            let on = &mut bots[at].1;
            on.extend(working.project.clone().filter(|p| !on.contains(p)));
        }
        bots
    }

    /// The projects worked on there, each once, with who does.
    fn projects(&self, fleet: &Fleet) -> Vec<(String, Vec<String>)> {
        let mut projects: Vec<(String, Vec<String>)> = Vec::new();
        for working in &self.working {
            let Some(project) = working.project.clone() else {
                continue;
            };
            let at = projects.iter().position(|(known, _)| *known == project);
            let at = at.unwrap_or_else(|| {
                projects.push((project, Vec::new()));
                projects.len() - 1
            });
            let who = who(working, fleet);
            let by = &mut projects[at].1;
            if !by.contains(&who) {
                by.push(who);
            }
        }
        projects
    }

    /// What its menu says at its top, a line each.
    fn said(&self, fleet: &Fleet) -> Vec<SharedString> {
        /// The most of those at work a menu names.
        const NAMED: usize = 6;
        let mut said: Vec<SharedString> = Vec::new();
        if self.this {
            said.push(say!("settings.subjects.machines.this_one").into());
        }
        if self.hub {
            said.push(say!("settings.subjects.machines.tag_hub_means").into());
        }
        said.extend(self.since());
        if self.doing == Doing::Apart {
            let older = (self.machine.as_ref()).is_some_and(|m| m.behind == Some(true));
            said.push(match older {
                true => say!("settings.subjects.machines.apart_older").into(),
                false => say!("settings.subjects.machines.apart_means").into(),
            });
        }
        if let Some(older) = &self.older {
            said.push(say!("settings.subjects.machines.still_on", version = older).into());
        }
        for working in self.working.iter().take(NAMED) {
            let who = who(working, fleet);
            said.push(match &working.project {
                Some(project) => say!(
                    "settings.subjects.machines.works_on",
                    who = who,
                    what = project
                )
                .into(),
                None => who.into(),
            });
        }
        let more = self.working.len().saturating_sub(NAMED) as u64;
        if more > 0 {
            said.push(say_count!("settings.subjects.machines.more", more).into());
        }
        if let Some(by) = &self.added_by {
            said.push(say!("settings.subjects.machines.added_by", name = by).into());
        }
        said
    }
}

/// The bot's name, or that it is the user's own session.
fn who(working: &Working, fleet: &Fleet) -> String {
    match working.bot.as_deref().and_then(|id| fleet.bot(id)) {
        Some(bot) => bot.name.clone(),
        None => say!("settings.subjects.machines.your_session").to_owned(),
    }
}

/// Whether the hub at `url` runs on the machine `name`: nothing says it but its address, which is
/// this computer's own, or begins with the machine's name (`server.example.net`).
fn holds_hub(url: &str, name: &str, this: bool) -> bool {
    let host = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = host.split(['/', ':']).next().unwrap_or_default();
    match host {
        "localhost" | "127.0.0.1" => this,
        host => {
            let first = host.split('.').next().unwrap_or_default();
            !first.is_empty() && first.eq_ignore_ascii_case(name)
        }
    }
}

/// A machine's picture: its icon in its colour on a ground of it, `side` wide, greyed as far as it
/// is `off`.
fn tile(glyph: &str, colour: &str, side: Pixels, off: f32, cx: &App) -> gpui_kit::Div {
    let p = palette(cx);
    let colour = mix(shade(colour), p.faint, off);
    let (corner, inside) = match side > TILE {
        true => (radius::DIALOG, 0.52),
        false => (radius::CONTROL, 0.56),
    };
    div()
        .flex_none()
        .size(side)
        .rounded(corner)
        .flex()
        .items_center()
        .justify_center()
        .bg(colour.opacity(0.18))
        .opacity(1. - 0.5 * off)
        .child(
            icon(glyphs::device(glyph))
                .size(side * inside)
                .text_color(mix(p.text, colour, 0.82)),
        )
}

// ── A pile ────────────────────────────────────────────────────────────────────────────────────

/// How many of a pile are shown at rest.
const AT_REST: usize = 3;
/// The room of a face in its pile, and the face, which is a little larger.
const FACE_SEAT: f32 = 30.;
const FACE: f32 = 34.;
/// A picture that is no face.
const MARK_OF_A_BOT: f32 = 26.;
/// The room of a project's picture: the picture and the edge that parts it from the one under it.
const PROJECT_SEAT: f32 = 22.;
/// How far each goes over the one before at rest, and how far apart they are once spread.
const OVER: f32 = -9.;
const APART: f32 = 4.;
/// The room of "+N".
const MORE: f32 = 32.;

/// One of a pile, and what is said of it under the mouse.
#[derive(Clone, PartialEq)]
struct Piled {
    key: String,
    words: SharedString,
    drawn: Drawn,
}

#[derive(Clone)]
enum Drawn {
    /// With its picture, when it has one, and whether something of it waits for the user.
    Bot(Box<Bot>, Option<Arc<gpui_kit::Image>>, bool),
    Project(String),
}

impl PartialEq for Drawn {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bot(a, a_picture, a_asks), Self::Bot(b, b_picture, b_asks)) => {
                let id = |picture: &Option<Arc<gpui_kit::Image>>| picture.as_ref().map(|p| p.id());
                a == b && a_asks == b_asks && id(a_picture) == id(b_picture)
            }
            (Self::Project(a), Self::Project(b)) => a == b,
            _ => false,
        }
    }
}

/// One drawn in a pile, those that leave included while they fold away.
#[derive(Clone)]
struct Kept {
    piled: Piled,
    gone: bool,
    /// Not drawn yet: it comes in from nothing.
    new: bool,
}

/// What a pile remembers.
struct Pile {
    hovered: bool,
    focus: FocusHandle,
    kept: Vec<Kept>,
}

impl Pile {
    /// Takes the pile as it is now, in its order; one that left stays where it was.
    fn take(&mut self, now: Vec<Piled>) {
        let mut before = std::mem::take(&mut self.kept);
        self.kept = now
            .into_iter()
            .map(|piled| {
                let at = before.iter().position(|kept| kept.piled.key == piled.key);
                let known = at.map(|at| before.remove(at));
                Kept {
                    piled,
                    gone: false,
                    new: known.is_none_or(|known| known.new),
                }
            })
            .collect();
        // One that was leaving already is let go.
        self.kept.extend(
            before
                .into_iter()
                .filter(|kept| !kept.gone)
                .map(|kept| Kept { gone: true, ..kept }),
        );
    }

    fn holds(&self, now: &[Piled]) -> bool {
        let live = self.kept.iter().filter(|kept| !kept.gone);
        live.map(|kept| &kept.piled).eq(now)
    }
}

/// Faces or pictures over one another, three at most, then how many more. The mouse or the keyboard
/// spreads it, which shows them all; a reader is told them all at once (`label`).
fn pile(
    id: String,
    label: String,
    items: Vec<Piled>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let first = items.clone();
    let state = window.use_keyed_state(ElementId::Name(id.clone().into()), cx, |_, cx| Pile {
        hovered: false,
        focus: cx.focus_handle().tab_stop(true),
        // Those it is first drawn with are simply there.
        kept: (first.into_iter())
            .map(|piled| Kept {
                piled,
                gone: false,
                new: false,
            })
            .collect(),
    });
    if !state.read(cx).holds(&items) {
        state.update(cx, |pile, _| pile.take(items));
    }
    let (kept, focus, hovered) = {
        let pile = state.read(cx);
        (pile.kept.clone(), pile.focus.clone(), pile.hovered)
    };
    let live = kept.iter().filter(|kept| !kept.gone).count();
    let reached = focus.is_focused(window) && window.last_input_was_keyboard();
    let lit = fade(part(&id, "lit"), reached, PANEL, window, cx);
    let wide = fade(part(&id, "wide"), hovered || reached, PANEL, window, cx);
    let p = palette(cx);
    let mut drawn = Vec::new();
    let (mut before, mut news) = (0, false);
    for kept in kept {
        let key = part(&id, &kept.piled.key);
        let there = fade(
            part(&id, &format!("{}-there", kept.piled.key)),
            !kept.gone && !kept.new,
            PANEL,
            window,
            cx,
        );
        let seated = fade(
            part(&id, &format!("{}-seated", kept.piled.key)),
            before < AT_REST,
            PANEL,
            window,
            cx,
        );
        news |= kept.new;
        let shown = there * seated.max(wide);
        let is_first = before == 0;
        before += usize::from(!kept.gone);
        if shown <= 0. {
            continue;
        }
        let side = kept.piled.drawn.side();
        let margin = match is_first {
            true => 0.,
            false => (OVER + (APART - OVER) * wide) * shown,
        };
        let content = kept.piled.drawn.element(key.clone(), window, cx);
        let one = div()
            .id(key)
            .flex_none()
            .w(px(side * shown))
            .ml(px(margin))
            .opacity(shown)
            .when(shown < 1., |d| d.overflow_hidden())
            .child(content);
        drawn.push(tipped(one, kept.piled.words, side, window, cx).into_any_element());
    }
    if news {
        // Drawn once from nothing, they come in from the next frame.
        let state = state.clone();
        window.on_next_frame(move |_, cx| {
            state.update(cx, |pile, cx| {
                pile.kept.iter_mut().for_each(|kept| kept.new = false);
                cx.notify();
            });
        });
        window.request_animation_frame();
    }
    let more = live.saturating_sub(AT_REST);
    let closed = 1. - wide;
    let more = (more > 0 && closed > 0.).then(|| {
        let words = SharedString::from(format!("+{more}"));
        div()
            .id(part(&id, "more"))
            .noted(words.clone())
            .min_w_0()
            .max_w(px(MORE * closed))
            .overflow_hidden()
            .whitespace_nowrap()
            .ml(step::TIGHT * closed)
            .opacity(closed)
            .text_small()
            .text_color(p.mute)
            .child(words)
            .test_support()
    });
    if drawn.is_empty() && more.is_none() {
        return div().into_any_element();
    }
    div()
        .id(ElementId::Name(id.into()))
        .role(Role::Group)
        .aria_label(SharedString::from(label))
        .track_focus(&focus)
        .flex()
        .flex_none()
        .items_center()
        .min_h(px(FACE + 2.))
        .px(step::TIGHT)
        .rounded(radius::CONTROL)
        .bg(p.card2.opacity(lit))
        .on_hover(move |hovered, _, cx| {
            state.update(cx, |pile, cx| {
                pile.hovered = *hovered;
                cx.notify();
            })
        })
        .children(drawn)
        .children(more)
        .test_support()
        .into_any_element()
}

impl Drawn {
    fn side(&self) -> f32 {
        match self {
            Self::Bot(..) => FACE_SEAT,
            Self::Project(_) => PROJECT_SEAT,
        }
    }

    fn element(&self, id: ElementId, window: &mut Window, cx: &mut App) -> AnyElement {
        match self {
            Self::Bot(bot, picture, asks) => {
                let face = ElementId::NamedChild(Arc::new(id), "face".into());
                let drawn = match bot.look {
                    BotLook::Face { .. } => {
                        crate::bots::face(bot, face, FaceSize::Row, FACE, *asks, window, cx)
                    }
                    _ => {
                        let side = MARK_OF_A_BOT;
                        let picture = picture.clone();
                        Some(crate::bots::avatar(bot, side, picture, *asks, window, cx))
                    }
                };
                let side = match bot.look {
                    BotLook::Face { .. } => FACE,
                    _ => MARK_OF_A_BOT,
                };
                // A face goes past its seat on both sides.
                div()
                    .size(px(side))
                    .ml(px((FACE_SEAT - side) / 2.))
                    .children(drawn)
                    .into_any_element()
            }
            Self::Project(name) => div()
                .size(px(PROJECT_SEAT))
                .rounded(radius::SMALL)
                .border_2()
                .border_color(palette(cx).card)
                .bg(palette(cx).card)
                .child(crate::project_picture::drawn(
                    name,
                    crate::design::list::PICTURE,
                    cx,
                ))
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hub_is_on_the_machine_its_address_names() {
        assert!(holds_hub("http://127.0.0.1:7420", "pc", true));
        assert!(!holds_hub("http://127.0.0.1:7420", "server", false));
        assert!(holds_hub(
            "https://server.example.net:7420",
            "Server",
            false
        ));
        assert!(holds_hub("http://server:7420/", "server", false));
        // Its address says nothing of any of them.
        assert!(!holds_hub("https://hub.example.net", "server", false));
        assert!(!holds_hub("http://192.0.2.10:7420", "pc", true));
    }
}
