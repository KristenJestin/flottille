//! What a bot listens to, in the rail of its page (`docs/bots.md`, "What it listens to", "Its
//! rail"): a row for each subscription to what another program of the user's announces, folded at
//! first, its title and its last sign on it; unfolded, what it listens to, the bot's note, its last
//! events and why one was held back, Pause or Resume, and Remove, which asks first. The bot makes
//! and changes them, in the conversation; without any, the section is not there.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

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
/// What the limit held back is said for as long as the daemon says it: an hour after the last.
const HOUR_MS: u64 = 3_600_000;

/// The part `part` of the row of the subscription `id`: `line`, `sign`, `body`, `pause`…
pub fn part_id(id: u64, part: &str) -> ElementId {
    ElementId::Name(format!("bot-listen-{id}-{part}").into())
}

/// An event the bot's page shows (`bot.listens`, `last`).
#[derive(Clone, Debug, PartialEq)]
struct Heard {
    name: String,
    /// The value of the condition's field in it.
    value: Option<String>,
    at: u64,
    /// The other machine it was announced on.
    machine: Option<String>,
    /// Why it woke nobody: `condition`, `too_many`, `offline`.
    held: Option<String>,
    /// How many it stands for.
    count: u64,
}

/// What the limit of wakes held back.
#[derive(Clone, Debug, PartialEq)]
struct TooMany {
    held_back: u64,
    since: u64,
    woken: u64,
}

/// A subscription of the bot, as `bot.listens` gives it.
#[derive(Clone, Debug, PartialEq)]
struct Listen {
    id: u64,
    title: String,
    program: String,
    /// The events it follows, `None` for all of them.
    events: Option<Vec<String>>,
    /// The field its condition looks at, and the condition in words (`score < 60`).
    field: Option<String>,
    only_when: Option<String>,
    note: String,
    paused: bool,
    /// Its last events, the newest first.
    last: Vec<Heard>,
    too_many: Option<TooMany>,
    /// How many of the program's announcements were lost, any of which it may wait for, and since
    /// when.
    lost: Option<(u64, u64)>,
}

/// What the machine of the bot answered: its subscriptions, and whether that machine hears none of
/// its own programs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listens {
    listens: Vec<Listen>,
    deaf: bool,
}

fn text_of(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
}

impl Heard {
    fn of(value: &Value) -> Heard {
        Heard {
            name: text_of(&value["name"]).unwrap_or_default(),
            value: text_of(&value["value"]),
            at: value["at"].as_u64().unwrap_or_default(),
            machine: text_of(&value["machine"]),
            held: text_of(&value["held"]),
            count: value["count"].as_u64().unwrap_or(1),
        }
    }

    /// When it came: `2 h ago`, `on server · 2 h ago` when another machine heard it.
    fn when(&self, now: u64) -> String {
        match &self.machine {
            Some(machine) => format!("on {machine} · {}", ago(now, self.at)),
            None => ago(now, self.at),
        }
    }
}

impl Listen {
    fn of(value: &Value) -> Option<Listen> {
        let too_many = &value["too_many"];
        let lost = &value["lost"];
        Some(Listen {
            id: value["id"].as_u64()?,
            title: text_of(&value["title"]).unwrap_or_default(),
            program: text_of(&value["program"]).unwrap_or_default(),
            events: value["events"]
                .as_array()
                .map(|names| names.iter().filter_map(text_of).collect()),
            field: text_of(&value["condition"]["field"]),
            only_when: text_of(&value["only_when"]),
            note: text_of(&value["note"]).unwrap_or_default(),
            paused: value["paused"] == true,
            last: value["last"]
                .as_array()
                .into_iter()
                .flatten()
                .map(Heard::of)
                .collect(),
            too_many: too_many["held_back"].as_u64().map(|held_back| TooMany {
                held_back,
                since: too_many["since"].as_u64().unwrap_or_default(),
                woken: too_many["woken"].as_u64().unwrap_or_default(),
            }),
            lost: lost["count"].as_u64().zip(lost["since"].as_u64()),
        })
    }

    /// What it listens to: `app.timer · Finished`, `app.printer · all its events`.
    fn what(&self) -> String {
        match &self.events {
            Some(names) => format!("{} · {}", self.program, names.join(", ")),
            None => format!("{} · all its events", self.program),
        }
    }

    /// What the limit holds back now.
    fn flood(&self, now: u64) -> Option<&TooMany> {
        let last = self.last.first().map_or(0, |heard| heard.at);
        self.too_many
            .as_ref()
            .filter(|_| now.saturating_sub(last) < HOUR_MS)
    }

    /// The last sign of its row, after its tag when it has one: `2 h ago`, `Nothing heard yet`,
    /// `Now, held back by its condition`. A paused one says only that it is.
    fn sign(&self, bot: &str, now: u64) -> (Option<Tagged>, String) {
        if self.paused {
            return (Some(Tagged::Paused), String::new());
        }
        let Some(last) = self.last.first() else {
            return (None, "Nothing heard yet".into());
        };
        let when = ago(now, last.at);
        if self.flood(now).is_some() {
            return (Some(Tagged::TooMany), when);
        }
        let mut when = capitalised(&when);
        match last.held.as_deref() {
            Some("condition") => when.push_str(", held back by its condition"),
            Some("offline") => when.push_str(&format!(", told once {bot} is back")),
            _ => {}
        }
        (None, when)
    }

    /// An event of its list: the value its condition looks at when there is one (`score 51`), after
    /// the event's name when it follows several, else the name; and that it was held back.
    fn heard(&self, heard: &Heard) -> String {
        let one = self.events.as_ref().is_some_and(|names| names.len() == 1);
        let mut said = match (&self.field, &heard.value) {
            (Some(field), Some(value)) if one => format!("{field} {value}"),
            (Some(field), Some(value)) => format!("{}, {field} {value}", heard.name),
            _ => heard.name.clone(),
        };
        match (&heard.held, heard.count) {
            (Some(_), 0 | 1) => said.push_str(", held back"),
            (Some(_), count) => said.push_str(&format!(", {count} held back")),
            (None, 0 | 1) => {}
            (None, count) => said.push_str(&format!(", {count} times")),
        }
        said
    }

    /// The sentence of a flood: `41 held back in an hour: Ada was woken 6 times.`
    fn flooded(&self, bot: &str, now: u64) -> Option<String> {
        let flood = self.flood(now)?;
        let since = match now.saturating_sub(flood.since) < HOUR_MS {
            true => "in an hour".to_owned(),
            false => format!("since {}", crate::session::clock(flood.since)),
        };
        let times = match flood.woken {
            1 => "once".to_owned(),
            times => format!("{times} times"),
        };
        Some(format!(
            "{} held back {since}: {bot} was woken {times}.",
            flood.held_back
        ))
    }
}

/// What says that some were lost: `9 more were lost since 14:05: too many at once, or not readable.`
fn lost_said((count, since): (u64, u64)) -> String {
    let more = match count {
        1 => "1 more was".to_owned(),
        count => format!("{count} more were"),
    };
    let since = crate::session::clock(since);
    format!("{more} lost since {since}: too many at once, or not readable.")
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

/// The small tag of a row's sign.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tagged {
    Paused,
    TooMany,
}

impl Tagged {
    fn said(self) -> &'static str {
        match self {
            Tagged::Paused => "Paused",
            Tagged::TooMany => "Too many",
        }
    }
}

/// How long ago, in the rail's words: `now`, `5 min ago`, `2 h ago`, `yesterday`, `3 days ago`.
fn ago(now: u64, then: u64) -> String {
    let minutes = now.saturating_sub(then) / 60_000;
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes} min ago"),
        60..1_440 => format!("{} h ago", minutes / 60),
        1_440..2_880 => "yesterday".into(),
        _ => format!("{} days ago", minutes / 1_440),
    }
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The spans of `text` between backquotes, and the text without these.
fn code_spans(text: &str) -> (String, Vec<std::ops::Range<usize>>) {
    let (mut plain, mut spans) = (String::new(), Vec::new());
    let mut rest = text;
    while let Some((before, (code, after))) = rest
        .split_once('`')
        .and_then(|(before, inside)| Some((before, inside.split_once('`')?)))
    {
        plain.push_str(before);
        spans.push(plain.len()..plain.len() + code.len());
        plain.push_str(code);
        rest = after;
    }
    plain.push_str(rest);
    (plain, spans)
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
                                    Tagged::Paused => (p.mute, p.card2),
                                    Tagged::TooMany => (p.wait, p.wait_bg),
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
        let rows = self.heard.entry(id).or_default();
        // A row keeps its key as the list goes on, the oldest of a name first; what the limit holds
        // back is one row whose time and count move.
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut entries: Vec<(String, Heard)> = listen
            .last
            .iter()
            .rev()
            .map(|heard| {
                let key = match heard.held.as_deref() {
                    Some("too_many") => format!("{}-many", heard.name),
                    _ => format!("{}-{}", heard.name, heard.at),
                };
                let same = seen.entry(key.clone()).or_default();
                *same += 1;
                (format!("{key}-{same}"), heard.clone())
            })
            .collect();
        entries.reverse();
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
                    listen.flooded(&self.bot, now).map(SharedString::from),
                    sentence(part("flood")),
                )
                .space(space::SM),
            )
            .child(
                presence_of(
                    part("lost-shown"),
                    listen.lost.map(lost_said).map(SharedString::from),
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
        let place = self.machine.as_deref().unwrap_or("This machine");
        self.said.deaf.then(|| {
            SharedString::from(format!(
                "{place} hears no program itself: {} is woken by what your other machines hear.",
                self.bot
            ))
        })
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MINUTE: u64 = 60_000;
    const NOW: u64 = 100 * 24 * 60 * MINUTE;

    fn event(name: &str, minutes: u64, held: Value, count: u64) -> Value {
        json!({"name": name, "data": "", "value": null, "at": NOW - minutes * MINUTE,
            "machine": null, "held": held, "count": count})
    }

    fn listen(change: Value) -> Listen {
        let mut value = json!({"id": 1, "bot": "b1", "title": "Practice under 60",
            "program": "app.timer", "events": ["Finished"],
            "condition": {"field": "score", "is": "less", "value": 60}, "only_when": "score < 60",
            "note": "", "paused": false, "made_at": 1, "last": [], "too_many": null});
        for (key, change) in change.as_object().unwrap() {
            value[key] = change.clone();
        }
        Listen::of(&value).unwrap()
    }

    fn sign(change: Value) -> (Option<Tagged>, String) {
        listen(change).sign("Ada", NOW)
    }

    #[test]
    fn a_row_says_its_last_sign() {
        assert_eq!(sign(json!({})), (None, "Nothing heard yet".into()));
        let heard = |held: Value| json!({"last": [event("Finished", 120, held, 1)]});
        assert_eq!(sign(heard(json!(null))), (None, "2 h ago".into()));
        assert_eq!(
            sign(json!({"last": [event("Finished", 0, json!("condition"), 1)]})),
            (None, "Now, held back by its condition".into())
        );
        assert_eq!(
            sign(heard(json!("offline"))),
            (None, "2 h ago, told once Ada is back".into())
        );
        assert_eq!(
            sign(json!({"paused": true, "last": [event("Finished", 120, json!(null), 1)]})),
            (Some(Tagged::Paused), String::new())
        );
    }

    #[test]
    fn a_flood_is_said_for_an_hour() {
        let flood = |minutes: u64, since: u64| {
            json!({"events": null, "condition": null, "only_when": null,
                "last": [event("Progress", minutes, json!("too_many"), 41)],
                "too_many": {"held_back": 41, "since": NOW - since * MINUTE, "woken": 6}})
        };
        let now = listen(flood(5, 30));
        assert_eq!(
            now.sign("Ada", NOW),
            (Some(Tagged::TooMany), "5 min ago".into())
        );
        assert_eq!(now.heard(&now.last[0]), "Progress, 41 held back");
        assert_eq!(
            now.flooded("Ada", NOW).unwrap(),
            "41 held back in an hour: Ada was woken 6 times."
        );
        let long = listen(flood(5, 300)).flooded("Ada", NOW).unwrap();
        assert!(long.starts_with("41 held back since "), "{long}");
        let past = listen(flood(61, 90));
        assert_eq!(past.sign("Ada", NOW), (None, "1 h ago".into()));
        assert_eq!(past.flooded("Ada", NOW), None);
    }

    #[test]
    fn what_was_lost_is_counted() {
        assert_eq!(listen(json!({})).lost, None);
        let lost = |count: u64| {
            let listen = listen(json!({"lost": {"count": count, "since": NOW}}));
            lost_said(listen.lost.unwrap())
        };
        assert!(lost(1).starts_with("1 more was lost since "), "{}", lost(1));
        assert!(
            lost(9).starts_with("9 more were lost since "),
            "{}",
            lost(9)
        );
    }

    #[test]
    fn an_event_says_the_value_its_condition_looks_at() {
        let scored = |events: Value, held: Value| {
            let mut heard = event("Finished", 1, held, 1);
            heard["value"] = json!("78");
            let listen = listen(json!({"events": events, "last": [heard]}));
            listen.heard(&listen.last[0])
        };
        assert_eq!(scored(json!(["Finished"]), json!(null)), "score 78");
        assert_eq!(
            scored(json!(["Finished"]), json!("condition")),
            "score 78, held back"
        );
        assert_eq!(scored(json!(null), json!(null)), "Finished, score 78");
        // The field is not in it: its name says what came.
        let bare = listen(json!({"last": [event("Finished", 1, json!("condition"), 1)]}));
        assert_eq!(bare.heard(&bare.last[0]), "Finished, held back");
    }

    #[test]
    fn an_event_of_another_machine_names_it_beside_its_time() {
        let mut heard = event("Finished", 5, json!(null), 1);
        assert_eq!(Heard::of(&heard).when(NOW), "5 min ago");
        heard["machine"] = json!("server");
        assert_eq!(Heard::of(&heard).when(NOW), "on server · 5 min ago");
    }

    #[test]
    fn the_times_are_said_in_the_rail_s_words() {
        for (minutes, said) in [
            (0, "now"),
            (1, "1 min ago"),
            (59, "59 min ago"),
            (60, "1 h ago"),
            (23 * 60, "23 h ago"),
            (24 * 60, "yesterday"),
            (3 * 24 * 60, "3 days ago"),
        ] {
            assert_eq!(ago(NOW, NOW - minutes * MINUTE), said);
        }
    }

    #[test]
    fn the_code_of_a_note_loses_its_backquotes() {
        let (plain, spans) = code_spans("Read with `timer show`, then `é`: a ` alone");
        assert_eq!(plain, "Read with timer show, then é: a ` alone");
        let code: Vec<&str> = spans.into_iter().map(|span| &plain[span]).collect();
        assert_eq!(code, ["timer show", "é"]);
    }
}
