//! The passages of a conversation the user quoted into a session's composer, each with its answer
//! (#1933): a selection in a message is Quoted, and comes here as a chip above the field (the kit's
//! `QuoteChip`), which opens into a small field for the answer. The agent receives each quote as a
//! block quote followed by its answer, then the message (`docs/protocol.md`, `agent.send`); the
//! window keeps where each was written, so that the message sent shows the quote as a link back
//! to it.

use flottille_protocol::{Quote, QuoteSource};
use gpui_design_system::{Item, Listing, QuoteChip, follow_theme, space};
use gpui_kit::base::input::{InputEvent, TextareaState};
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, Focusable as _, InteractiveElement,
    IntoElement, ParentElement, Styled, Subscription, TestSupportExt as _, Window, div, px,
};

/// What the field of an answer says while it is empty.
pub const ANSWER_PLACEHOLDER: &str = "Your answer to this (optional)";

/// The id of the chip of the quote `key`: `quote-<key>`, its line `quote-<key>-line`, its remove
/// button `quote-<key>-remove`, its answer's field `quote-<key>-answer`.
pub fn chip_id(key: u64) -> String {
    format!("quote-{key}")
}

/// One passage quoted into the composer.
struct Quoted {
    key: u64,
    text: String,
    from: Option<QuoteSource>,
    answer: Entity<TextareaState>,
    open: bool,
    _changes: Subscription,
}

/// What a chip draws, kept by the list while it folds away once removed.
#[derive(Clone)]
struct Shown {
    text: String,
    answer: Entity<TextareaState>,
    open: bool,
}

/// The quotes of a composer, in the order they were added.
#[derive(Default)]
pub struct Quotes {
    list: Vec<Quoted>,
    rows: Listing<(u64, Shown)>,
    next: u64,
}

/// What a composer that holds quotes is told: a quote or an answer changed, its draft too.
pub trait HoldsQuotes: Sized + 'static {
    fn quotes(&mut self) -> &mut Quotes;
    fn quotes_changed(&mut self, cx: &mut Context<Self>);
}

impl Quotes {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The passages, in order, with their answers as typed and where each was written.
    pub fn quotes(&self, cx: &gpui_kit::App) -> Vec<Quote> {
        self.list
            .iter()
            .map(|quoted| Quote {
                text: quoted.text.clone(),
                answer: quoted.answer.read(cx).value().trim().to_owned(),
                from: quoted.from.clone(),
            })
            .collect()
    }

    /// The keys of the quotes, in order: a test finds their chips by them.
    pub fn keys(&self) -> Vec<u64> {
        self.list.iter().map(|quoted| quoted.key).collect()
    }

    /// Adds `quote` after the others, its answer already typed when it has one, and opens its
    /// answer when `open`. Its key.
    pub fn add<T: HoldsQuotes>(
        this: &mut T,
        quote: Quote,
        open: bool,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> u64 {
        let answer = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .placeholder(ANSWER_PLACEHOLDER);
            follow_theme(&mut field, cx);
            field
        });
        if !quote.answer.is_empty() {
            answer.update(cx, |field, cx| {
                field.set_value(quote.answer.as_str(), window, cx)
            });
        }
        let changes = cx.subscribe(&answer, |this: &mut T, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.quotes_changed(cx);
            }
        });
        let quotes = this.quotes();
        let key = quotes.next;
        quotes.next += 1;
        quotes.list.push(Quoted {
            key,
            text: quote.text,
            from: quote.from,
            answer,
            open,
            _changes: changes,
        });
        this.quotes_changed(cx);
        cx.notify();
        key
    }

    /// The quote `key` goes: its chip folds away.
    pub fn remove<T: HoldsQuotes>(this: &mut T, key: u64, cx: &mut Context<T>) {
        let quotes = this.quotes();
        let before = quotes.list.len();
        quotes.list.retain(|quoted| quoted.key != key);
        if quotes.list.len() != before {
            this.quotes_changed(cx);
            cx.notify();
        }
    }

    /// The answer of the quote `key` opens, its caret in it, or folds away.
    pub fn toggle<T: HoldsQuotes>(
        this: &mut T,
        key: u64,
        open: bool,
        window: &mut Window,
        cx: &mut Context<T>,
    ) {
        let Some(quoted) = this.quotes().list.iter_mut().find(|q| q.key == key) else {
            return;
        };
        quoted.open = open;
        if open {
            let focus = quoted.answer.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// Takes every quote out, as a message sent takes them: the chips fold away.
    pub fn take(&mut self, cx: &gpui_kit::App) -> Vec<Quote> {
        let quotes = self.quotes(cx);
        self.list.clear();
        quotes
    }

    /// The chips, one under the other above the field, each folding its gap with it. The rows of
    /// a column whose gap is `gap`.
    pub fn render<T: HoldsQuotes>(
        this: &mut T,
        gap: gpui_kit::Pixels,
        cx: &mut Context<T>,
    ) -> Vec<AnyElement> {
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let quotes = this.quotes();
        let items: Vec<(String, (u64, Shown))> = quotes
            .list
            .iter()
            .map(|quoted| {
                (
                    chip_id(quoted.key),
                    (
                        quoted.key,
                        Shown {
                            text: quoted.text.clone(),
                            answer: quoted.answer.clone(),
                            open: quoted.open,
                        },
                    ),
                )
            })
            .collect();
        quotes.rows.sync(items, now, reduce);
        let rows: Vec<(u64, Shown, gpui_design_system::Placement)> = quotes
            .rows
            .rows()
            .map(|row| (row.value.0, row.value.1.clone(), row.placement))
            .collect();
        rows.into_iter()
            .map(|(key, shown, placement)| {
                let id = chip_id(key);
                let gone = placement.is_gone();
                let mut chip = QuoteChip::new(ElementId::Name(id.clone().into()), shown.text)
                    .open(shown.open)
                    .slot(
                        div()
                            .id(ElementId::Name(format!("{id}-answer").into()))
                            .min_h(px(30.))
                            .px(space::MD)
                            .py(space::XS)
                            .rounded(px(8.))
                            .bg(gpui_design_system::palette(cx).field)
                            .border_1()
                            .border_color(gpui_design_system::palette(cx).line2)
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .child(shown.answer.clone())
                            .test_support(),
                    );
                // A chip folding away takes no more clicks.
                if !gone {
                    let toggled = cx.entity().downgrade();
                    chip = chip
                        .on_toggle(move |open, window, cx| {
                            toggled
                                .update(cx, |this, cx| Quotes::toggle(this, key, open, window, cx))
                                .ok();
                        })
                        .on_remove(
                            cx.listener(move |this, _, _, cx| Quotes::remove(this, key, cx)),
                        );
                }
                Item::new(ElementId::Name(format!("{id}-row").into()), placement, chip)
                    .gap(gap)
                    .into_any_element()
            })
            .collect()
    }
}
