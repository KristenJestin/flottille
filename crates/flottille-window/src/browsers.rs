//! The rail's Browser section (#1691, `docs/extensions.md`, "The browser in the window"): one card
//! per browser the session's agents drive that is open, each with its page's title, whether it is
//! shown or headless and its own Show/Hide, a picture of the page that the daemon took through the
//! server it drives, its address and when the picture last changed and after what. A card unfolds
//! when its browser opens and folds away when it closes; a new picture cross-fades over the old.
//!
//! The picture opens a larger view, read only: the kit's large dialog, the address with a lock,
//! the state, Show/Hide and the picture letterboxed to the browser's aspect; its footer says that
//! nothing typed there reaches the page and when it was refreshed. While a shown browser's view is
//! open, the window asks the daemon to look again every two seconds (the user may be using it).
//!
//! The user and the agent are on an equal footing: Show and Hide start the browser again in that
//! mode, as the agent's own `headed` does, and nothing refuses the agent's calls meanwhile. The
//! state lives in the card's word and the view's header and footer, never in a block that moves
//! the picture. Each browser of a connection, its first and each session an agent named, has its
//! own card, its own state and its own Show/Hide, which switches that browser alone.
//!
//! A child of the session that runs on another machine drives its browsers there: their cards are
//! read there and listed here, and their Show and Hide go there (`via`), as one of this machine's.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, Group, Icon, Item, Listing, Placement, Type as _, changing, fade, icon, palette,
    presence_of, pressable, space,
};
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, StyledImage as _, Task, TestSupportExt as _,
    WeakEntity, Window, div, px,
};
use serde_json::Value;

use crate::session::{SessionPage, clock};

/// How often a shown browser whose view is open is looked at again.
pub const REFRESH_EVERY: Duration = Duration::from_secs(2);
/// The thumbnail's size in the rail: 16:9, as a page usually is.
const THUMB_HEIGHT: f32 = 132.;
/// The larger view's picture, at most: its height follows the browser's aspect and the dialog's
/// width below that.
const VIEW_HEIGHT: f32 = 440.;

/// A browser open, as `connection.browsers` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct BrowserCard {
    /// The connection it is of.
    pub name: String,
    /// The browser of the connection it is (`default`: its first, else a session an agent
    /// named), sent with its Show/Hide.
    pub session: String,
    pub title: String,
    pub url: String,
    /// Shown or headless; `None` for a session of its own, whose mode the server does not know.
    pub shown: Option<bool>,
    /// Its picture, a JPEG in base64, as the daemon sent it.
    pub picture: Option<String>,
    pub size: Option<(u32, u32)>,
    pub changed_at: Option<u64>,
    /// What the picture followed: `after click`.
    pub why: Option<String>,
    /// What the last switch between shown and headless did not carry across.
    pub lost: Option<String>,
    /// The launch of another machine of the page's tree it is read from (its watch's key),
    /// `None` for the page's own machine: what is asked of it goes there.
    pub via: Option<String>,
}

impl BrowserCard {
    pub fn of(value: &Value) -> BrowserCard {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        let size = match (value["width"].as_u64(), value["height"].as_u64()) {
            (Some(width), Some(height)) => Some((width as u32, height as u32)),
            _ => None,
        };
        BrowserCard {
            name: text("name"),
            session: text("session"),
            title: text("title"),
            url: text("url"),
            shown: value["shown"].as_bool(),
            picture: value["picture"].as_str().map(str::to_owned),
            size,
            changed_at: value["changed_at"].as_u64(),
            why: value["why"].as_str().map(str::to_owned),
            lost: value["lost"].as_str().map(str::to_owned),
            via: None,
        }
    }

    /// Its key among the cards: one per session of a connection's browser, of each machine.
    pub fn key(&self) -> String {
        match &self.via {
            Some(via) => format!("{via}:{}/{}", self.name, self.session),
            None => format!("{}/{}", self.name, self.session),
        }
    }

    /// What its heading says: the page's title, else its address, else the session's name.
    pub fn heading(&self) -> String {
        [&self.title, &self.url, &self.session]
            .into_iter()
            .find(|text| !text.is_empty())
            .cloned()
            .unwrap_or_default()
    }

    /// `headless` or `shown`, as the card and the view's pill say it; nothing for a session of
    /// its own.
    pub fn state_word(&self) -> Option<&'static str> {
        self.shown.map(|shown| match shown {
            true => "shown",
            false => "headless",
        })
    }

    /// The faint line under the address: `after click · 14:03:41`.
    pub fn changed_line(&self) -> Option<String> {
        let at = self.changed_at?;
        Some(match &self.why {
            Some(why) => format!("{why} · {}", clock(at)),
            None => clock(at),
        })
    }

    /// The view's footer: that it is read only, and when it was refreshed.
    pub fn footer(&self) -> String {
        let how = match self.shown == Some(true) {
            true => {
                "Refreshed after each action of the agent, and every 2 s while this view is open"
            }
            false => "Refreshed after each action of the agent",
        };
        match self.changed_line() {
            Some(last) => format!("Read only. {how} · last {last}"),
            None => format!("Read only. {how}"),
        }
    }

    /// What Show/Hide says; none for a session of its own, which the server cannot switch.
    pub fn toggle_label(&self) -> Option<&'static str> {
        self.shown.map(|shown| match shown {
            true => "Hide",
            false => "Show",
        })
    }

    /// What Show/Hide says while the switch it asked runs.
    fn pending_label(&self) -> &'static str {
        match self.shown == Some(true) {
            true => "Hiding…",
            false => "Showing…",
        }
    }
}

/// The pictures decoded, by the text the daemon sent: each is decoded once.
#[derive(Default)]
struct Pictures {
    decoded: HashMap<String, Arc<gpui_kit::Image>>,
}

impl Pictures {
    fn of(&mut self, picture: &str) -> Option<Arc<gpui_kit::Image>> {
        use base64::Engine as _;
        if let Some(image) = self.decoded.get(picture) {
            return Some(image.clone());
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(picture)
            .ok()?;
        let image = Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Jpeg,
            bytes,
        ));
        self.decoded.insert(picture.to_owned(), image.clone());
        Some(image)
    }

    /// Only those still drawn are kept.
    fn keep(&mut self, cards: &[BrowserCard], frames: &HashMap<String, Vec<Frame>>) {
        self.decoded.retain(|picture, _| {
            cards
                .iter()
                .any(|card| card.picture.as_ref() == Some(picture))
                || frames
                    .values()
                    .flatten()
                    .any(|frame| &frame.picture == picture)
        });
    }
}

/// A picture a card drew, numbered as it came: its layer's id, which no other picture shares, so
/// that the old one fades out under the new one, each with its own fade.
#[derive(Clone)]
struct Frame {
    number: u64,
    picture: String,
}

/// The rail's Browser section.
pub struct BrowserList {
    page: WeakEntity<SessionPage>,
    cards: Vec<BrowserCard>,
    /// The cards as drawn: one that closes folds away before it is gone.
    list: Listing<BrowserCard>,
    pictures: Pictures,
    /// The pictures each card drew, the newest last: the one before fades out under the new.
    frames: HashMap<String, Vec<Frame>>,
    /// The number of the next picture.
    next_frame: u64,
    /// How many pictures each card drew in the last frame: two while one fades over the other.
    drawn: HashMap<String, usize>,
    /// The card whose Show or Hide runs, and the state it asked: its button says so until the
    /// card says that state, or the daemon refuses.
    pending: Option<(String, bool)>,
    /// Open under its heading: it is what the agents do now.
    open: bool,
    /// The card whose larger view is open.
    viewing: Option<String>,
    /// Looks at a shown browser again while its view is open.
    refresher: Option<Task<()>>,
    error: Option<SharedString>,
}

impl BrowserList {
    pub fn new(page: WeakEntity<SessionPage>) -> Self {
        Self {
            page,
            cards: Vec::new(),
            list: Listing::default(),
            pictures: Pictures::default(),
            frames: HashMap::new(),
            next_frame: 0,
            drawn: HashMap::new(),
            pending: None,
            open: true,
            viewing: None,
            refresher: None,
            error: None,
        }
    }

    pub fn cards(&self) -> &[BrowserCard] {
        &self.cards
    }

    pub fn viewing(&self) -> Option<&BrowserCard> {
        let key = self.viewing.as_ref()?;
        self.cards.iter().find(|card| &card.key() == key)
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Whether the daemon is asked to look at the viewed browser again every [`REFRESH_EVERY`].
    pub fn refreshing_now(&self) -> bool {
        self.refresher.is_some()
    }

    /// How many pictures the card `key` drew in its rail in the last frame.
    pub fn layers_drawn(&self, key: &str) -> usize {
        self.drawn.get(key).copied().unwrap_or(0)
    }

    /// The card whose Show or Hide runs.
    pub fn pending(&self) -> Option<&str> {
        self.pending.as_ref().map(|(key, _)| key.as_str())
    }

    /// What the daemon listed; nothing is drawn again when it is what was drawn.
    pub fn set(&mut self, cards: Vec<BrowserCard>, cx: &mut Context<Self>) {
        if self.cards == cards {
            return;
        }
        for card in &cards {
            if let Some(picture) = &card.picture {
                let frames = self.frames.entry(card.key()).or_default();
                if frames.last().map(|frame| &frame.picture) != Some(picture) {
                    frames.push(Frame {
                        number: self.next_frame,
                        picture: picture.clone(),
                    });
                    self.next_frame += 1;
                    // The new one and the one it fades over.
                    let extra = frames.len().saturating_sub(2);
                    frames.drain(..extra);
                }
            }
        }
        // A switch ends when its card says the state asked, or goes with its card.
        if let Some((key, shown)) = &self.pending {
            let card = cards.iter().find(|card| &card.key() == key);
            if card.is_none_or(|card| card.shown == Some(*shown)) {
                self.pending = None;
            }
        }
        self.frames
            .retain(|key, _| cards.iter().any(|card| &card.key() == key));
        self.pictures.keep(&cards, &self.frames);
        // A view whose browser closed closes with it.
        if let Some(key) = &self.viewing
            && !cards.iter().any(|card| &card.key() == key)
        {
            self.close_view(cx);
        }
        self.cards = cards;
        self.refreshing(cx);
        cx.notify();
    }

    /// The daemon refused to show or hide a browser, and why; none clears it. A refusal ends the
    /// switch that waited.
    pub fn failed(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        if why.is_some() {
            self.pending = None;
        }
        self.error = why.map(Into::into);
        cx.notify();
    }

    /// The daemon answered Show or Hide, refusing it and why or not: the switch that waited ends
    /// whatever the answer, as one that changed nothing has no card to end it.
    pub fn answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.pending = None;
        self.failed(refused, cx);
    }

    /// The larger view of the card `key` opens.
    pub fn view(&mut self, key: &str, cx: &mut Context<Self>) {
        self.viewing = Some(key.to_owned());
        self.refreshing(cx);
        cx.notify();
    }

    pub fn close_view(&mut self, cx: &mut Context<Self>) {
        self.viewing = None;
        self.refresher = None;
        cx.notify();
    }

    /// While the view of a shown browser is open, the daemon looks at it again every
    /// [`REFRESH_EVERY`]; otherwise nothing is asked.
    fn refreshing(&mut self, cx: &mut Context<Self>) {
        if self.viewing().is_none_or(|card| card.shown != Some(true)) {
            self.refresher = None;
            return;
        }
        if self.refresher.is_some() {
            return;
        }
        let page = self.page.clone();
        self.refresher = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH_EVERY).await;
                let Ok(Some(card)) = this.update(cx, |list, _| list.viewing().cloned()) else {
                    break;
                };
                if page
                    .update(cx, |page, cx| page.refresh_browser(&card, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// Show or Hide, for the browser of `card`: a quiet button `id`, its word fading into the
    /// other's as the browser switches, and into `Showing…` or `Hiding…`, the button disabled,
    /// while the switch it asked runs. None for a session of its own.
    fn toggle(&self, card: &BrowserCard, id: String, cx: &mut Context<Self>) -> Option<AnyElement> {
        let label = card.toggle_label()?;
        let key = card.key();
        let pending = self.pending.as_ref().is_some_and(|(of, _)| of == &key);
        let label = match pending {
            true => card.pending_label(),
            false => label,
        };
        let (page, list, target) = (self.page.clone(), cx.entity().downgrade(), card.clone());
        let shown = card.shown != Some(true);
        Some(
            changing(format!("{id}-fade"), label, move |label| {
                let (page, list, target, key) =
                    (page.clone(), list.clone(), target.clone(), key.clone());
                Button::quiet(ElementId::Name(id.clone().into()), label.clone())
                    .disabled(pending)
                    .on_click(move |_, _, cx| {
                        list.update(cx, |list, cx| {
                            list.pending = Some((key.clone(), shown));
                            cx.notify();
                        })
                        .ok();
                        page.update(cx, |page, cx| page.show_browser(&target, shown, cx))
                            .ok();
                    })
                    .into_any_element()
            })
            .into_any_element(),
        )
    }

    /// The card's pictures, the newest fading in over the one before, `height` high, letterboxed.
    fn picture(
        &mut self,
        card: &BrowserCard,
        part: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let key = card.key();
        let frames = self.frames.get(&key).cloned().unwrap_or_default();
        let newest = frames.len().saturating_sub(1);
        let layers: Vec<AnyElement> = frames
            .iter()
            .enumerate()
            .filter_map(|(n, frame)| {
                let image = self.pictures.of(&frame.picture)?;
                let shown = fade(
                    ElementId::Name(format!("browser-{part}-frame-{key}-{}", frame.number).into()),
                    n == newest,
                    PANEL,
                    window,
                    cx,
                );
                (n == newest || shown > 0.0).then(|| {
                    div()
                        .absolute()
                        .inset_0()
                        .opacity(shown)
                        .child(
                            gpui_kit::img(image)
                                .size_full()
                                .object_fit(gpui_kit::ObjectFit::Contain),
                        )
                        .into_any_element()
                })
            })
            .collect();
        if part == "thumb" {
            self.drawn.insert(key, layers.len());
        }
        div()
            .relative()
            .size_full()
            .children(layers)
            .into_any_element()
    }

    /// One card: its heading (title, state word, Show/Hide), its picture, its address and when it
    /// changed.
    fn card(
        &mut self,
        card: &BrowserCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let key = card.key();
        let id = |part: &str| ElementId::Name(format!("browser-{part}-{key}").into());
        let heading = changing(id("title-fade"), card.heading(), {
            let line = id("title");
            move |said| {
                div()
                    .id(line)
                    .min_w_0()
                    .text_size(px(13.))
                    .medium()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .aria_label(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            }
        });
        let word = card.state_word().map(|word| {
            changing(id("state-fade"), word, {
                let line = id("state");
                move |said| {
                    div()
                        .id(line)
                        .mono(11.)
                        .text_color(p.faint)
                        .aria_label(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                }
            })
        });
        let picture = self.picture(card, "thumb", window, cx);
        let thumb = {
            let list = cx.entity().downgrade();
            let key_open = key.clone();
            pressable(
                div()
                    .id(id("thumb"))
                    .relative()
                    .w_full()
                    .h(px(THUMB_HEIGHT))
                    .rounded(px(8.))
                    .border_1()
                    .overflow_hidden()
                    .bg(p.card)
                    .cursor_pointer()
                    .aria_label(SharedString::from(format!(
                        "Open the larger view of {}",
                        card.heading()
                    )))
                    .child(picture)
                    .on_click(move |_, _, cx| {
                        list.update(cx, |list, cx| list.view(&key_open, cx)).ok();
                    }),
                move |d, hover, press| {
                    // The expand glyph fades in with the hover, as the border does.
                    d.border_color(mix(p.line, p.mute, hover))
                        .opacity(1.0 - 0.15 * press)
                        .child(
                            div()
                                .absolute()
                                .top(px(6.))
                                .right(px(6.))
                                .size(px(22.))
                                .rounded(px(6.))
                                .bg(p.bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .opacity(hover)
                                .child(icon(Icon::Expand).size(px(13.)).text_color(p.text)),
                        )
                },
            )
        };
        let address = changing(id("url-fade"), card.url.clone(), {
            let line = id("url");
            move |said| {
                div()
                    .id(line)
                    .mono(11.)
                    .text_color(p.faint)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .aria_label(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            }
        });
        let changed = presence_of(
            id("changed-block"),
            card.changed_line().map(SharedString::from),
            {
                let (fade_id, line) = (id("changed-fade"), id("changed"));
                move |said| {
                    changing(fade_id, said, move |said| {
                        div()
                            .id(line)
                            .mono(11.)
                            .text_color(p.faint)
                            .aria_label(said.clone())
                            .child(said)
                            .test_support()
                            .into_any_element()
                    })
                    .into_any_element()
                }
            },
        );
        div()
            .id(id("card"))
            .flex()
            .flex_col()
            .gap(space::XS)
            .px(space::SM)
            .py(space::SM)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(div().flex_1().min_w_0().child(heading))
                    .children(word)
                    .children(self.toggle(card, format!("browser-toggle-{key}"), cx)),
            )
            .child(thumb)
            .child(address)
            .child(changed)
            .test_support()
            .into_any_element()
    }

    /// The larger view of the card being viewed, read only: the kit's large dialog, open while
    /// there is one.
    fn view_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let card = self.viewing().cloned();
        let open = card.is_some();
        let Some(card) = card.or_else(|| self.cards.first().cloned()) else {
            return crate::dialogs::modal(VIEW, "Browser", false, cx).into_any_element();
        };
        let key = card.key();
        // The browser's aspect, 16:10 until a picture says it: the dialog's width decides the
        // height, never a width assumed here.
        let aspect = card
            .size
            .map(|(width, height)| width.max(1) as f32 / height.max(1) as f32)
            .unwrap_or(16. / 10.);
        let address = div()
            .id("browser-view-address")
            .flex()
            .items_center()
            .gap(space::XS)
            .min_w_0()
            .child(icon(crate::glyphs::LOCK).size(px(12.)).text_color(p.faint))
            .child(changing(
                "browser-view-url-fade",
                card.url.clone(),
                move |said| {
                    div()
                        .id("browser-view-url")
                        .mono(11.5)
                        .text_color(p.mute)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .aria_label(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            ))
            .test_support();
        // The kit's tag: a bordered mono chip whose word fades into the next.
        let pill = card
            .state_word()
            .map(|word| gpui_design_system::Tag::new("browser-view-state", word));
        let picture = self.picture(&card, "view", window, cx);
        let footer = changing("browser-view-footer-fade", card.footer(), move |said| {
            div()
                .id("browser-view-footer")
                .text_size(px(11.5))
                .text_color(p.faint)
                .aria_label(said.clone())
                .child(said)
                .test_support()
                .into_any_element()
        });
        let lost = presence_of(
            "browser-view-lost-block",
            card.lost.clone().map(SharedString::from),
            move |said| {
                div()
                    .id("browser-view-lost")
                    .text_size(px(11.5))
                    .text_color(p.faint)
                    .aria_label(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        );
        let this = cx.entity().downgrade();
        crate::dialogs::modal(VIEW, SharedString::from(card.heading()), open, cx)
            .large()
            .under_title(Some(address))
            .action(
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .children(pill)
                    .children(self.toggle(&card, "browser-view-toggle".to_owned(), cx)),
            )
            .on_close(move |_, cx| {
                this.update(cx, |list, cx| list.close_view(cx)).ok();
            })
            .child(
                div()
                    .id("browser-view")
                    .flex()
                    .flex_col()
                    .gap(space::SM)
                    .child(
                        div()
                            .id(ElementId::Name(
                                format!("browser-view-picture-{key}").into(),
                            ))
                            .w_full()
                            .aspect_ratio(aspect)
                            .max_h(px(VIEW_HEIGHT))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(p.line)
                            .bg(p.card)
                            .overflow_hidden()
                            .child(picture)
                            .test_support(),
                    )
                    .child(footer)
                    .child(lost)
                    .test_support(),
            )
            .into_any_element()
    }
}

/// The larger view's dialog.
pub const VIEW: &str = "browser-view-modal";

impl Render for BrowserList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries: Vec<(String, BrowserCard)> = self
            .cards
            .iter()
            .map(|card| (card.key(), card.clone()))
            .collect();
        let at = cx.background_executor().now();
        self.list.sync(entries, at, cx.reduce_motion());
        let p = palette(cx);
        let present = !self.list.is_empty();
        let listed: Vec<(String, BrowserCard, Placement)> = self
            .list
            .rows()
            .map(|listed| {
                (
                    listed.key.to_owned(),
                    listed.value.clone(),
                    listed.placement,
                )
            })
            .collect();
        let cards: Vec<AnyElement> = listed
            .into_iter()
            .map(|(key, card, placement)| {
                let content = self.card(&card, window, cx);
                Item::new(
                    ElementId::Name(format!("browser-item-{key}").into()),
                    placement,
                    content,
                )
                .into_any_element()
            })
            .collect();
        let count = self.cards.len();
        let this = cx.entity().downgrade();
        let section = div()
            .id("rail-browser")
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.line)
            .pt(space::SM)
            .pb(space::MD)
            .child(
                Group::new("rail-browser-heading", "Browser", count)
                    .header_height(px(32.))
                    .open(self.open)
                    .on_toggle(move |open, _, cx| {
                        this.update(cx, |list, cx| {
                            list.open = open;
                            cx.notify();
                        })
                        .ok();
                    })
                    .child(div().flex().flex_col().children(cards)),
            )
            .child(presence_of(
                "rail-browser-error-block",
                self.error.clone(),
                move |error| {
                    div()
                        .id("rail-browser-error")
                        .px(space::SM)
                        .py(space::XS)
                        .text_size(px(11.5))
                        .text_color(p.fail)
                        .aria_label(error.clone())
                        .child(error)
                        .test_support()
                        .into_any_element()
                },
            ))
            .test_support();
        let view = self.view_dialog(window, cx);
        div()
            .child(gpui_design_system::presence(
                "rail-browser-presence",
                present,
                section,
            ))
            .child(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn card(shown: bool) -> BrowserCard {
        BrowserCard::of(&json!({
            "name": "browser", "session": "default", "title": "Delivery · Invented shop",
            "url": "https://shop.example.com/products", "shown": shown, "picture": null,
            "changed_at": 0, "why": "after open",
        }))
    }

    #[test]
    fn a_card_says_its_state_and_what_its_toggle_does() {
        assert_eq!(card(false).state_word(), Some("headless"));
        assert_eq!(card(false).toggle_label(), Some("Show"));
        assert_eq!(card(true).state_word(), Some("shown"));
        assert_eq!(card(true).toggle_label(), Some("Hide"));
    }

    #[test]
    fn a_session_of_its_own_has_no_state_and_no_toggle() {
        let mut card = card(false);
        card.shown = None;
        assert_eq!(card.state_word(), None);
        assert_eq!(card.toggle_label(), None);
    }

    #[test]
    fn a_card_of_another_machine_has_a_key_of_its_own() {
        let mut there = card(false);
        there.via = Some("server-1".into());
        assert_ne!(there.key(), card(false).key());
    }

    #[test]
    fn the_footer_says_it_is_read_only_and_how_it_is_refreshed() {
        let footer = card(false).footer();
        assert!(
            footer.starts_with(
                "Read only. Refreshed after each action of the agent · last after open · "
            ),
            "{footer}"
        );
        assert!(
            card(true)
                .footer()
                .contains("every 2 s while this view is open")
        );
    }

    #[test]
    fn a_card_without_a_title_is_named_by_its_address_then_its_session() {
        let mut card = card(false);
        card.title.clear();
        assert_eq!(card.heading(), "https://shop.example.com/products");
        card.url.clear();
        assert_eq!(card.heading(), "default");
    }
}
