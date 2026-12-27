//! What a bot listens to, in the rail of its page (`docs/bots.md`, "What it listens to", "Its
//! rail"): a row for each subscription to what another program of the user's announces, folded at
//! first, its title and its last sign on it; unfolded, what it listens to, the bot's note, its last
//! events and why one was held back, Pause or Resume, and Remove, which asks first. The bot makes
//! and changes them, in the conversation; without any, the section is not there.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use flottille_protocol::listens::{Heard, Listen, Tag, ago, code_spans, deaf_said};
use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::typography::MONO;
use gpui_design_system::{
    Button, Confirm, Icon, Item, Listing, Palette, Placement, Type as _, changing, fade, hoverable,
    icon, palette, presence, presence_of, space, turning,
};
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, HighlightStyle, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled, StyledText,
    TestSupportExt as _, Transformation, WeakEntity, Window, div, px, radians, size,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::actions::ListenAct;
use crate::bot_tasks::rail_tag;
use crate::message_times;
use crate::session::SessionPage;
use crate::shell::now_ms;

/// The heading of the section, its name in what the window keeps, and its scroll area.
pub const HEADING: &str = "rail-listens-heading";
pub const SECTION: &str = "listens";
pub const AREA: &str = "rail-listens-area";
/// The confirmation of a removal.
pub const REMOVAL: &str = "bot-listen-removal";

/// How long the ear of a row shows that something was just heard, as the prototype's does.
const HIT: Duration = Duration::from_millis(900);

/// The part `part` of the row of the subscription `id`: `line`, `sign`, `body`, `pause`…
pub fn part_id(id: u64, part: &str) -> ElementId {
    ElementId::Name(format!("bot-listen-{id}-{part}").into())
}

/// What the machine of the bot answered: its subscriptions, and whether that machine hears none of
/// its own programs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listens {
    listens: Vec<Listen>,
    deaf: bool,
}

impl Listens {
    pub fn of(answer: &Value) -> Listens {
        Listens {
            listens: answer["listens"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Listen::of)
                .collect(),
            deaf: answer["deaf"].is_string(),
        }
    }

    /// Every time ago it says at `now`: what time alone changes of it.
    fn times(&self, now: u64) -> Vec<String> {
        self.listens
            .iter()
            .flat_map(|listen| &listen.last)
            .map(|heard| ago(now, heard.at))
            .collect()
    }
}

/// How far the ear shows that something was heard, `t` of the way through: in over its first fifth,
/// out over the rest.
fn hit_at(t: f32) -> f32 {
    match t {
        t if t <= 0.2 => t / 0.2,
        t => (1. - (t - 0.2) / 0.8).max(0.),
    }
}

/// What the bot listens to, in its rail.
pub struct ListenList {
    page: WeakEntity<SessionPage>,
    /// The bot's name, and the machine it runs on when it is another.
    bot: String,
    machine: Option<String>,
    said: Listens,
    /// They were read once: what is heard from then on lights its row.
    read: bool,
    /// The instant the times ago are said at: it moves on only when one of them changes.
    now: u64,
    listing: Listing<Listen>,
    /// The last events of each, as they come and go.
    heard: HashMap<u64, Listing<Heard>>,
    unfolded: HashSet<u64>,
    /// When each last heard something, while its ear shows it.
    hits: HashMap<u64, Instant>,
    /// The subscription whose removal is asked, and its title, kept while the dialog fades out.
    removing: Option<(u64, String)>,
    asking: bool,
}

impl ListenList {
    pub fn new(page: WeakEntity<SessionPage>) -> Self {
        Self {
            page,
            bot: String::new(),
            machine: None,
            said: Listens::default(),
            read: false,
            now: now_ms(),
            listing: Listing::default(),
            heard: HashMap::new(),
            unfolded: HashSet::new(),
            hits: HashMap::new(),
            removing: None,
            asking: false,
        }
    }

    /// The bot whose page it is, and the machine it runs on when it is another.
    pub fn set_bot(&mut self, name: &str, machine: Option<String>, cx: &mut Context<Self>) {
        if self.bot != name || self.machine != machine {
            self.bot = name.to_owned();
            self.machine = machine;
            cx.notify();
        }
    }

    /// How many things the bot listens to.
    pub fn count(&self) -> usize {
        self.said.listens.len()
    }

    /// The subscription of that title.
    pub fn named(&self, title: &str) -> Option<u64> {
        let mut listens = self.said.listens.iter();
        listens.find(|l| l.title == title).map(|l| l.id)
    }

    pub fn set(&mut self, said: Listens, cx: &mut Context<Self>) {
        let first = !std::mem::replace(&mut self.read, true);
        if self.said == said {
            return;
        }
        if !first && !cx.reduce_motion() {
            let at = cx.background_executor().now();
            for listen in &said.listens {
                let before = self.said.listens.iter().find(|old| old.id == listen.id);
                let newest = |listen: &Listen| listen.last.first().map(|h| (h.at, h.count));
                if before.is_some_and(|old| newest(old) != newest(listen)) {
                    self.hits.insert(listen.id, at);
                }
            }
        }
        self.unfolded
            .retain(|id| said.listens.iter().any(|listen| listen.id == *id));
        // Gone meanwhile (the bot removed it): there is nothing left to confirm.
        self.asking &= self
            .removing
            .as_ref()
            .is_some_and(|(id, _)| said.listens.iter().any(|listen| listen.id == *id));
        self.said = said;
        self.now = now_ms();
        cx.notify();
    }

    /// The times ago move on by themselves: drawn again only when one of their words changes.
    pub fn tick(&mut self, now: u64, cx: &mut Context<Self>) {
        if self.said.times(now) != self.said.times(self.now) {
            self.now = now;
            cx.notify();
        }
    }

    pub fn toggle(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.unfolded.remove(&id) {
            self.unfolded.insert(id);
        }
        cx.notify();
    }

    fn act(&self, id: u64, act: ListenAct, cx: &mut Context<Self>) {
        self.page
            .update(cx, |page, cx| page.act_on_listen(id, act, cx))
            .ok();
    }

    /// "Remove" on a row: its confirmation opens.
    pub fn ask_removal(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(listen) = self.said.listens.iter().find(|listen| listen.id == id) {
            self.removing = Some((id, listen.title.clone()));
            self.asking = true;
            cx.notify();
        }
    }

    /// The confirmation of a removal, which the rail `list` is drawn in draws.
    pub fn confirm<T: 'static>(list: &Entity<Self>, cx: &mut Context<T>) -> Confirm {
        let this = list.read(cx);
        let (open, bot) = (this.asking, this.bot.clone());
        let title = match &this.removing {
            Some((_, title)) => title.clone(),
            None => String::new(),
        };
        let (removes, closes) = (list.downgrade(), list.downgrade());
        crate::dialogs::confirm(REMOVAL, "Stop listening?", open, cx)
            .sentence(format!(
                "{bot} is no longer woken by “{title}”. It can listen to it again if you ask."
            ))
            .action("Remove")
            .on_confirm(move |_, cx| {
                removes
                    .update(cx, |list, cx| {
                        let asked = list.removing.as_ref().map(|(id, _)| *id);
                        if let Some(id) = asked.filter(|_| std::mem::take(&mut list.asking)) {
                            list.act(id, ListenAct::Remove, cx);
                        }
                        cx.notify();
                    })
                    .ok();
            })
            .on_cancel(move |_, cx| {
                closes
                    .update(cx, |list, cx| {
                        list.asking = false;
                        cx.notify();
                    })
                    .ok();
            })
    }

    /// The row of a subscription: its ear, its title and its last sign, a click on which unfolds
    /// the rest under it.
    fn row(
        &mut self,
        listen: &Listen,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = listen.id;
        let part = |name: &str| part_id(id, name);
        let unfolded = self.unfolded.contains(&id);
        let turn = turning(part("line"), unfolded, window, cx);
        let paused = fade(part("paused"), listen.paused, PANEL, window, cx);
        let hit = self.hits.get(&id).map_or(0., |at| {
            let since = cx.background_executor().now();
            hit_at(since.saturating_duration_since(*at).as_secs_f32() / HIT.as_secs_f32())
        });
        let (tag, said) = listen.sign(&self.bot, self.now);
        let sign = SharedString::from(match tag {
            Some(tag) if said.is_empty() => tag.said().to_owned(),
            Some(tag) => format!("{}, {said}", tag.said()),
            None => said.clone(),
        });
        let toggles = cx.entity().downgrade();
        let (sign_id, tag_id) = (part("sign"), part("tag"));
        let line = div()
            .id(part("line"))
            .aria_expanded(unfolded)
            .aria_label(SharedString::from(format!("{} · {sign}", listen.title)))
            .flex()
            .items_start()
            .gap(space::SM)
            .min_w_0()
            .p(space::SM)
            .rounded(px(8.))
            .cursor_pointer()
            .child(
                div().flex_none().w(px(18.)).mt(px(2.)).child(
                    icon(crate::glyphs::LISTENS)
                        .size(px(15.))
                        .text_color(mix(mix(p.mute, p.faint, paused), p.run, hit))
                        .with_transformation(Transformation::scale(size(
                            1. + 0.18 * hit,
                            1. + 0.18 * hit,
                        ))),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(changing(part("title-fade"), listen.title.clone(), {
                        let title_id = part("title");
                        move |title| {
                            div()
                                .id(title_id)
                                .text_size(px(13.5))
                                .text_color(mix(p.text, p.faint, paused))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(title)
                                .test_support()
                                .into_any_element()
                        }
                    }))
                    .child(changing(part("sign-fade"), sign, move |sign| {
                        div()
                            .id(sign_id)
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(p.faint)
                            .noted(sign)
                            .children(tag.map(|tag| {
                                let (ink, tint) = match tag {
                                    Tag::Paused => (p.mute, p.card2),
                                    Tag::TooMany => (p.wait, p.wait_bg),
                                };
                                rail_tag(tag_id, tag.said().into(), ink, tint)
                            }))
                            .child(div().min_w_0().child(said))
                            .test_support()
                            .into_any_element()
                    })),
            )
            .child(
                icon(Icon::Chevron)
                    .mt(px(4.))
                    .size(px(12.))
                    .flex_none()
                    .text_color(p.faint)
                    .with_transformation(Transformation::rotate(radians(
                        -std::f32::consts::FRAC_PI_2 * turn,
                    ))),
            )
            .presses(move |_, _, cx| {
                toggles.update(cx, |list, cx| list.toggle(id, cx)).ok();
            });
        let line = hoverable(line, move |d, t| d.bg(p.hover.opacity(t)));
        div()
            .flex()
            .flex_col()
            .child(line)
            .child(presence(part("fold"), unfolded, self.body(listen, p, cx)))
            .into_any_element()
    }

    /// What a row unfolds to.
    fn body(&mut self, listen: &Listen, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let id = listen.id;
        let part = |name: &str| part_id(id, name);
        let key =
            move |said: &'static str| div().text_size(px(12.)).text_color(p.faint).child(said);
        let words = move |id: ElementId| {
            move |said: SharedString| {
                div()
                    .id(id)
                    .mono(12.)
                    .text_color(p.text)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            }
        };
        let sentence = |id: ElementId| {
            move |said: SharedString| {
                div()
                    .id(id)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            }
        };
        let condition = listen
            .only_when
            .as_ref()
            .map(|only_when| SharedString::from(format!("only when {only_when}")));
        let note = Some(&listen.note).filter(|note| !note.is_empty());
        let note_id = part("note");
        let now = self.now;
        let (moment, twelve) = (message_times::moment(now), message_times::twelve_hours());
        let rows = self.heard.entry(id).or_default();
        let entries = listen
            .keyed()
            .into_iter()
            .map(|(key, heard)| (key, heard.clone()));
        rows.sync(entries, cx.background_executor().now(), cx.reduce_motion());
        let rows: Vec<AnyElement> = rows
            .rows()
            .map(|row| {
                let part = |name: &str| part_id(id, &format!("heard-{}-{name}", row.key));
                let said = SharedString::from(listen.heard(row.value));
                let when = SharedString::from(row.value.when(now));
                let ink = match row.value.held {
                    Some(_) => p.faint,
                    None => p.mute,
                };
                let (said_id, when_id) = (part("said"), part("when"));
                let line = div()
                    .flex()
                    .items_start()
                    .gap(space::SM)
                    .mono(11.5)
                    .child(div().flex_1().min_w_0().child(changing(
                        part("said-fade"),
                        said,
                        move |said| {
                            div()
                                .id(said_id)
                                .text_color(ink)
                                .reads(said.clone())
                                .child(said)
                                .test_support()
                                .into_any_element()
                        },
                    )))
                    .child(div().flex_none().text_color(p.faint).child(changing(
                        part("when-fade"),
                        when,
                        move |when| {
                            div()
                                .id(when_id)
                                .reads(when.clone())
                                .child(when)
                                .test_support()
                                .into_any_element()
                        },
                    )));
                Item::new(part("item"), row.placement, line).into_any_element()
            })
            .collect();
        let (pauses, removes) = (cx.entity().downgrade(), cx.entity().downgrade());
        let (label, act) = match listen.paused {
            true => ("Resume", ListenAct::Resume),
            false => ("Pause", ListenAct::Pause),
        };
        let pause_id = part("pause");
        div()
            .id(part("body"))
            .ml(space::LG)
            .mr(space::SM)
            .mb(space::MD)
            .pl(space::LG)
            .py(space::XS)
            .border_l_1()
            .border_color(p.line2)
            .flex()
            .flex_col()
            .text_size(px(12.5))
            .text_color(p.mute)
            .child(key("Listens to"))
            .child(changing(
                part("what-fade"),
                listen.what(),
                words(part("what")),
            ))
            .child(presence_of(
                part("when-shown"),
                condition,
                words(part("when")),
            ))
            .child(
                presence_of(
                    part("note-shown"),
                    note.map(|note| SharedString::from(note.clone())),
                    move |note| {
                        let (plain, spans) = code_spans(&note);
                        let plain = SharedString::from(plain);
                        let code = HighlightStyle {
                            color: Some(p.text),
                            ..Default::default()
                        };
                        div()
                            .flex()
                            .flex_col()
                            .child(key("Its note"))
                            .child(
                                div()
                                    .id(note_id)
                                    .reads(plain.clone())
                                    // The runs the ink cuts are those the face is given to.
                                    .child(
                                        StyledText::new(plain)
                                            .with_highlights(
                                                spans.iter().map(|span| (span.clone(), code)),
                                            )
                                            .with_font_family_overrides(
                                                spans
                                                    .iter()
                                                    .map(|span| (span.clone(), MONO.into())),
                                            ),
                                    )
                                    .test_support(),
                            )
                            .into_any_element()
                    },
                )
                .space(space::SM),
            )
            .child(div().pt(space::SM).child(key("Last heard")))
            .child(presence(
                part("none-shown"),
                listen.last.is_empty(),
                div()
                    .id(part("none"))
                    .reads("Nothing yet")
                    .child("Nothing yet")
                    .test_support(),
            ))
            .children(rows)
            .child(
                presence_of(
                    part("flood-shown"),
                    listen
                        .flooded(&self.bot, moment, twelve)
                        .map(SharedString::from),
                    sentence(part("flood")),
                )
                .space(space::SM),
            )
            .child(
                presence_of(
                    part("lost-shown"),
                    listen.lost_said(moment, twelve).map(SharedString::from),
                    sentence(part("lost")),
                )
                .space(space::SM),
            )
            .child(
                div()
                    .flex()
                    .gap(space::XS)
                    .pt(space::SM)
                    .child(changing(part("pause-fade"), label, move |label| {
                        Button::secondary(pause_id, label)
                            .on_click(move |_, _, cx| {
                                pauses.update(cx, |list, cx| list.act(id, act, cx)).ok();
                            })
                            .into_any_element()
                    }))
                    .child(
                        Button::quiet(part("remove"), "Remove").on_click(move |_, _, cx| {
                            removes.update(cx, |list, cx| list.ask_removal(id, cx)).ok();
                        }),
                    ),
            )
            .test_support()
            .into_any_element()
    }

    /// What says that the bot's machine hears no program itself: the others' still reach the bot.
    fn deaf(&self) -> Option<SharedString> {
        let machine = self.machine.as_deref().unwrap_or("This machine");
        self.said.deaf.then(|| deaf_said(machine, &self.bot).into())
    }
}

impl Render for ListenList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        self.listing.sync(
            self.said
                .listens
                .iter()
                .map(|listen| (listen.id.to_string(), listen.clone())),
            now,
            cx.reduce_motion(),
        );
        self.hits
            .retain(|_, at| now.saturating_duration_since(*at) < HIT);
        if !self.hits.is_empty() {
            window.request_animation_frame();
        }
        let rows: Vec<(Listen, Placement)> = self
            .listing
            .rows()
            .map(|row| (row.value.clone(), row.placement))
            .collect();
        self.heard
            .retain(|id, _| rows.iter().any(|(listen, _)| listen.id == *id));
        let rows: Vec<AnyElement> = rows
            .into_iter()
            .map(|(listen, placement)| {
                let row = self.row(&listen, p, window, cx);
                Item::new(part_id(listen.id, "item"), placement, row).into_any_element()
            })
            .collect();
        div()
            .id("bot-listens")
            .w_full()
            .flex()
            .flex_col()
            .children(rows)
            .child(presence_of(
                "bot-listens-deaf-shown",
                self.deaf(),
                move |said| {
                    div()
                        .id("bot-listens-deaf")
                        .px(space::SM)
                        .py(space::XS)
                        .text_size(px(12.))
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            ))
            .test_support()
    }
}
