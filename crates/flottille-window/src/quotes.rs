//! The passages of a conversation the user quoted into a composer (#1933), each a chip in the field
//! where the caret was (#2122), as a picture's is: `Quote 1` with the passage's first words,
//! numbered in the order of the field, removed by Backspace or its ×. A quote is sent as a picture
//! is: its chip is its marker in the message's text (`[Quote 1]`, `flottille_core::quote`), and the
//! passages go beside the text in that order; the agent reads each passage where its chip stood,
//! in the order the user wrote (`docs/protocol.md`, `agent.send`). The window keeps where each was
//! written, so that the message sent shows the quote as a link back to it.
//!
//! A chip's id is unique across composers, and its passage is kept by the window for as long as
//! it runs: a chip copied and pasted in another composer, or in the same one after a send, still
//! quotes its passage.

use std::collections::HashMap;

use flottille_protocol::Quote;
use gpui_design_system::{Icon, Piece, Token, TokenEvent, TokenField, TokenLook};
use gpui_kit::{App, Context, Entity, Global, SharedString, Window};

/// The id of the chip of the quote `key`: `quote-<key>`; in the field `<field>`, its remove button
/// is `<field>-quote-<key>-remove`.
pub fn chip_id(key: u64) -> String {
    format!("quote-{key}")
}

/// The quote a chip's id stands for, when it is a quote's.
pub fn quote_of(id: &str) -> Option<u64> {
    id.strip_prefix("quote-")?.parse().ok()
}

/// How many of the passage's words its chip says.
const FIRST_WORDS: usize = 3;

/// How the chip of a quote is drawn: its glyph, `Quote <number>`, the first words of the passage
/// between guillemets.
pub fn look(number: usize, passage: &str) -> TokenLook {
    let words: Vec<&str> = passage.split_whitespace().collect();
    let first = words[..words.len().min(FIRST_WORDS)].join(" ");
    // A passage of one long word (an address) is cut by its characters, not left whole.
    let shown = crate::tokens::cut(&first);
    let cut = if words.len() > FIRST_WORDS && shown == first {
        "…"
    } else {
        ""
    };
    TokenLook::new(format!("Quote {number}"))
        .glyph(Icon::Quote)
        .detail(format!("«{shown}{cut}»"))
}

/// The passages of the chips the window made, by key, for as long as it runs.
#[derive(Default)]
struct Passages(HashMap<u64, Quote>);

impl Global for Passages {}

/// A key no other chip of the window has: a chip pasted in another composer is never taken for
/// one of its own.
fn next_key() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Keeps `quote` under a new key. Its answer, a word of an older window's, is not kept: what the
/// user writes is in the text.
fn keep(quote: Quote, cx: &mut App) -> u64 {
    let key = next_key();
    let quote = Quote {
        answer: String::new(),
        ..quote
    };
    cx.default_global::<Passages>().0.insert(key, quote);
    key
}

/// The passage of the chip `key`, when the window knows it.
pub fn passage(key: u64, cx: &App) -> Option<Quote> {
    cx.try_global::<Passages>()?.0.get(&key).cloned()
}

/// The quotes of a composer, in the order of their chips in its field.
#[derive(Default)]
pub struct Quotes {
    list: Vec<u64>,
}

impl Quotes {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The keys of the quotes, in the order of their chips: a test finds their chips by them.
    pub fn keys(&self) -> Vec<u64> {
        self.list.clone()
    }

    /// Puts `quote` in `field` as a chip in place of its selection, its caret right after it.
    pub fn add<T: 'static>(
        &mut self,
        quote: Quote,
        field: &Entity<TokenField>,
        window: &mut Window,
        cx: &mut Context<T>,
    ) {
        let text = quote.text.clone();
        let key = keep(quote, cx);
        // Its number is its place among the chips before the caret; those after it follow.
        let before = {
            let input = field.read(cx).input().read(cx);
            let caret = input.selected_range().start;
            input
                .tokens()
                .iter()
                .filter(|span| span.range().end <= caret)
                .filter(|span| quote_of(span.token().id()).is_some())
                .count()
        };
        let token = Token::new(chip_id(key), look(before + 1, &text).removable());
        field.update(cx, |field, cx| field.insert(token, window, cx).ok());
        self.follow(field, cx);
    }

    /// What the user did to the chips: the quotes follow the chips (a removed one goes, one pasted
    /// or brought back by an undo comes).
    pub fn chip_changed<T: 'static>(
        &mut self,
        event: &TokenEvent,
        field: &Entity<TokenField>,
        cx: &mut Context<T>,
    ) {
        let (TokenEvent::Removed(id) | TokenEvent::Added(id)) = event;
        if quote_of(id).is_some() {
            self.follow(field, cx);
            cx.notify();
        }
    }

    /// The quotes in the order of their chips, and each chip numbered by its place. A chip still
    /// folding away waits: the numbers are not set under it.
    pub fn follow<T: 'static>(&mut self, field: &Entity<TokenField>, cx: &mut Context<T>) {
        let value = field.read(cx).value(cx);
        let chips = value
            .iter()
            .filter(|piece| matches!(piece, Piece::Token(_)))
            .count();
        if field.read(cx).input().read(cx).tokens().len() != chips {
            return;
        }
        let mut list: Vec<u64> = Vec::new();
        let mut renumbered: Vec<(SharedString, TokenLook)> = Vec::new();
        for piece in value {
            let Piece::Token(token) = piece else { continue };
            let Some(key) = quote_of(&token.id) else {
                continue;
            };
            let Some(quote) = passage(key, cx) else {
                continue;
            };
            if !list.contains(&key) {
                list.push(key);
            }
            let number = list.iter().position(|k| *k == key).unwrap_or(0) + 1;
            // Renumbered in place, the ink fading out and back: no undo step of its own.
            let look = look(number, &quote.text).removable();
            if look != token.look {
                renumbered.push((token.id, look));
            }
        }
        self.list = list;
        field.update(cx, |field, cx| {
            for (id, look) in renumbered {
                field.relabel(&id, look, cx);
            }
        });
    }

    /// Forgets the chips, as a message sent takes them: their passages stay known.
    pub fn take(&mut self) {
        self.list.clear();
    }

    /// The marker of the chip `id` in the message `quotes` is being made for, and its passage added
    /// to them, when it is a quote's chip whose passage is known: numbered in the order of the
    /// chips, a copy of a chip is its first's. Any other chip is left to its caller (its words).
    pub fn mark(id: &str, quotes: &mut Vec<(u64, Quote)>, cx: &App) -> Option<String> {
        let key = quote_of(id)?;
        if let Some(at) = quotes.iter().position(|(seen, _)| *seen == key) {
            return Some(flottille_core::quote::marker(at + 1));
        }
        let quote = passage(key, cx)?;
        quotes.push((key, quote));
        Some(flottille_core::quote::marker(quotes.len()))
    }

    /// The text of a draft or of a message taken back with its quotes, each quote's marker to be
    /// made its chip by [`Quotes::chips`]: the keys the quotes are kept under, in their order. A
    /// quote of an older window, whose marker is not in the text, goes before it on a line of its
    /// own, its answer after it, as the agent would have read it.
    pub fn restore(text: &str, quotes: Vec<Quote>, cx: &mut App) -> (String, Vec<u64>) {
        let placed: Vec<usize> = flottille_core::quote::placed(text, quotes.len())
            .iter()
            .map(|found| found.number)
            .collect();
        let mut lines: Vec<String> = Vec::new();
        let mut keys = Vec::new();
        for (at, quote) in quotes.into_iter().enumerate() {
            if !placed.contains(&(at + 1)) {
                let marker = flottille_core::quote::marker(at + 1);
                lines.push(match quote.answer.trim() {
                    "" => marker,
                    answer => format!("{marker} {answer}"),
                });
            }
            keys.push(keep(quote, cx));
        }
        if !text.trim().is_empty() || lines.is_empty() {
            lines.push(text.to_owned());
        }
        (lines.join("\n"), keys)
    }

    /// The pieces of a field with each marker of a quote `keys` holds its chip, numbered in their
    /// order; a marker of no quote stays text.
    pub fn chips(pieces: Vec<Piece>, keys: &[u64], cx: &App) -> Vec<Piece> {
        let mut out = Vec::new();
        let mut used: Vec<u64> = Vec::new();
        for piece in pieces {
            let Piece::Text(text) = piece else {
                out.push(piece);
                continue;
            };
            let mut at = 0;
            for found in flottille_core::quote::placed(&text, keys.len()) {
                let key = keys[found.number - 1];
                let Some(quote) = passage(key, cx) else {
                    continue;
                };
                if found.range.start > at {
                    out.push(Piece::Text(text[at..found.range.start].to_owned().into()));
                }
                if !used.contains(&key) {
                    used.push(key);
                }
                let number = used.iter().position(|k| *k == key).unwrap_or(0) + 1;
                out.push(Piece::Token(Token::new(
                    chip_id(key),
                    look(number, &quote.text).removable(),
                )));
                at = found.range.end;
            }
            if at < text.len() {
                out.push(Piece::Text(text[at..].to_owned().into()));
            }
        }
        out
    }

    /// A message's text as pieces with its quotes' markers made chips that say their passage's
    /// first words, for a message shown (sent, waiting): `sent-quote-<n>` (from 0), which a click
    /// opens where it was written. The others stay as they are.
    pub fn shown(pieces: Vec<Piece>, quotes: &[Quote]) -> Vec<Piece> {
        let mut out = Vec::new();
        for piece in pieces {
            let Piece::Text(text) = piece else {
                out.push(piece);
                continue;
            };
            let mut at = 0;
            for found in flottille_core::quote::placed(&text, quotes.len()) {
                if found.range.start > at {
                    out.push(Piece::Text(text[at..found.range.start].to_owned().into()));
                }
                let quote = &quotes[found.number - 1];
                out.push(Piece::Token(Token::new(
                    shown_id(found.number - 1),
                    look(found.number, &quote.text),
                )));
                at = found.range.end;
            }
            if at < text.len() {
                out.push(Piece::Text(text[at..].to_owned().into()));
            }
        }
        out
    }

    /// Which quotes of a message shown stand in its text: the others, an older window's, are
    /// drawn above it.
    pub fn placed_in(text: &str, quotes: &[Quote]) -> Vec<bool> {
        let placed = flottille_core::quote::placed(text, quotes.len());
        (1..=quotes.len())
            .map(|n| placed.iter().any(|found| found.number == n))
            .collect()
    }
}

/// The id of the chip of the quote `at` (from 0) in a message shown.
pub fn shown_id(at: usize) -> String {
    format!("sent-quote-{at}")
}

/// The quote a chip of a message shown stands for, by its id.
pub fn shown_of(id: &str) -> Option<usize> {
    id.strip_prefix("sent-quote-")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_says_quote_and_the_passage_s_first_words() {
        let shown = look(2, "Which port should the preview server listen on");
        assert_eq!(shown.label.as_ref(), "Quote 2");
        assert_eq!(shown.detail.as_deref(), Some("«Which port should…»"));
        assert_eq!(look(1, "lead").detail.as_deref(), Some("«lead»"));
    }

    #[test]
    fn a_passage_of_one_long_word_is_cut_by_its_characters() {
        let address = format!("https://example.test/{}", "a".repeat(200));
        let detail = look(1, &address).detail.unwrap();
        let shown: String = detail.trim_matches(|c| c == '«' || c == '»').to_owned();
        assert_eq!(shown.chars().count(), 41);
        assert!(shown.starts_with("https://example.test/aaa"));
        assert!(shown.ends_with('…'), "{shown}");
        // Three words that together are too long are cut the same way, once.
        let long = format!(
            "{} {} {} more",
            "x".repeat(20),
            "y".repeat(20),
            "z".repeat(20)
        );
        let detail = look(1, &long).detail.unwrap();
        assert_eq!(detail.matches('…').count(), 1);
    }

    #[test]
    fn a_message_shown_makes_its_placed_markers_chips_and_leaves_the_rest() {
        let quotes = vec![
            Quote {
                text: "first passage".into(),
                answer: String::new(),
                from: None,
            },
            Quote {
                text: "second".into(),
                answer: "old".into(),
                from: None,
            },
        ];
        let pieces = Quotes::shown(
            vec![Piece::Text("I agree with [Quote 1] and [Quote 3]".into())],
            &quotes,
        );
        let reads: Vec<String> = pieces
            .iter()
            .map(|piece| match piece {
                Piece::Text(text) => text.to_string(),
                Piece::Token(token) => format!("[{}]", token.id),
            })
            .collect();
        assert_eq!(reads, ["I agree with ", "[sent-quote-0]", " and [Quote 3]"]);
        assert_eq!(
            Quotes::placed_in("I agree with [Quote 1]", &quotes),
            [true, false]
        );
    }
}
