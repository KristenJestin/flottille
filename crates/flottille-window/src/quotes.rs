//! The passages of a conversation the user quoted into a session's composer (#1933), each a chip
//! in the composer's field where the caret was (#2122), as a picture's is: `Quote 1` with the
//! passage's first words, numbered in the order of the field, removed by Backspace or its ×. What
//! is typed after a chip, up to the next one, is its answer; what comes before the first chip is the
//! message's own text. The agent receives each passage whole as a block quote followed by its
//! answer, then the message (`docs/protocol.md`, `agent.send`); the window keeps where each was
//! written, so that the message sent shows the quote as a link back to it.

use flottille_protocol::{Quote, QuoteSource};
use gpui_design_system::{Icon, Piece, Token, TokenEvent, TokenField, TokenLook};
use gpui_kit::{Context, Entity, SharedString, Window};

/// The id of the chip of the quote `key`: `quote-<key>`; in the field `<field>`, its remove button
/// is `<field>-quote-<key>-remove`.
pub fn chip_id(key: u64) -> String {
    format!("quote-{key}")
}

/// The quote a chip's id stands for, when it is a quote's.
pub fn quote_of(id: &str) -> Option<u64> {
    id.strip_prefix("quote-")?.parse().ok()
}

/// What stands for a quote's chip in the text the window makes of its field, to be cut there: a
/// character no one types.
const MARK: char = '\u{1}';

/// The mark of the chip of the quote `key` in that text.
pub fn mark(key: u64) -> String {
    format!("{MARK}{key}{MARK}")
}

/// How many of the passage's words its chip says.
const FIRST_WORDS: usize = 3;

/// How the chip of a quote is drawn: its glyph, `Quote <number>`, the first words of the passage
/// between guillemets, and its remove button.
fn look(number: usize, passage: &str) -> TokenLook {
    let words: Vec<&str> = passage.split_whitespace().collect();
    let first = words[..words.len().min(FIRST_WORDS)].join(" ");
    let cut = if words.len() > FIRST_WORDS { "…" } else { "" };
    TokenLook::new(format!("Quote {number}"))
        .glyph(Icon::Quote)
        .detail(format!("«{first}{cut}»"))
        .removable()
}

/// One passage quoted into the composer.
#[derive(Clone)]
struct Quoted {
    key: u64,
    text: String,
    from: Option<QuoteSource>,
}

/// The quotes of a composer, in the order of their chips.
#[derive(Default)]
pub struct Quotes {
    list: Vec<Quoted>,
    /// The ones whose chip the user removed: an undo or a paste of the chip brings them back.
    gone: Vec<Quoted>,
    next: u64,
}

impl Quotes {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The keys of the quotes, in the order of their chips: a test finds their chips by them.
    pub fn keys(&self) -> Vec<u64> {
        self.list.iter().map(|quoted| quoted.key).collect()
    }

    /// Puts `quote` in `field` as a chip in place of its selection, its caret right after it.
    pub fn add<T: 'static>(
        &mut self,
        quote: Quote,
        field: &Entity<TokenField>,
        window: &mut Window,
        cx: &mut Context<T>,
    ) {
        let key = self.register(quote);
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
        let token = Token::new(
            chip_id(key),
            look(before + 1, &self.list[self.list.len() - 1].text),
        );
        field.update(cx, |field, cx| field.insert(token, window, cx).ok());
        self.follow(field, cx);
    }

    /// Keeps `quote`, its chip not placed yet. Its key.
    fn register(&mut self, quote: Quote) -> u64 {
        let key = self.next;
        self.next += 1;
        self.list.push(Quoted {
            key,
            text: quote.text,
            from: quote.from,
        });
        key
    }

    /// What the user did to the chips: a quote's chip removed takes its quote away, one that came
    /// back (an undo, a paste) brings it back.
    pub fn chip_changed<T: 'static>(
        &mut self,
        event: &TokenEvent,
        field: &Entity<TokenField>,
        cx: &mut Context<T>,
    ) {
        match event {
            TokenEvent::Removed(id) => {
                let Some(key) = quote_of(id) else { return };
                if let Some(at) = self.list.iter().position(|q| q.key == key) {
                    self.gone.push(self.list.remove(at));
                }
            }
            TokenEvent::Added(id) => {
                let Some(key) = quote_of(id) else { return };
                if let Some(at) = self.gone.iter().position(|q| q.key == key) {
                    self.list.push(self.gone.remove(at));
                }
            }
        }
        self.follow(field, cx);
        cx.notify();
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
        let order: Vec<u64> = value
            .iter()
            .filter_map(|piece| match piece {
                Piece::Token(token) => quote_of(&token.id),
                Piece::Text(_) => None,
            })
            .collect();
        let rank = |q: &Quoted| order.iter().position(|k| *k == q.key).unwrap_or(usize::MAX);
        self.list.sort_by_key(rank);
        // Renumbered in place, the ink fading out and back: no undo step of its own.
        let renumbered: Vec<(SharedString, TokenLook)> = value
            .into_iter()
            .filter_map(|piece| {
                let Piece::Token(token) = piece else {
                    return None;
                };
                let key = quote_of(&token.id)?;
                let at = self.list.iter().position(|q| q.key == key)?;
                let look = look(at + 1, &self.list[at].text);
                (look != token.look).then_some((token.id, look))
            })
            .collect();
        field.update(cx, |field, cx| {
            for (id, look) in renumbered {
                field.relabel(&id, look, cx);
            }
        });
    }

    /// Cuts `marked`, the field's text with each quote's chip as its [`mark`], into the message's
    /// own text (what comes before the first chip) and the quotes, each with what follows its chip
    /// as its answer, in the order of the chips. A copy of a chip is its first's: what follows it
    /// goes on the answer it is in.
    pub fn split(&self, marked: &str) -> (String, Vec<Quote>) {
        let mut parts = marked.split(MARK);
        let message = parts.next().unwrap_or_default().trim().to_owned();
        let mut quotes: Vec<(u64, String)> = Vec::new();
        while let (Some(key), Some(after)) = (parts.next(), parts.next()) {
            let key = key.parse().ok();
            match key.filter(|key| !quotes.iter().any(|(seen, _)| seen == key)) {
                Some(key) if self.list.iter().any(|q| q.key == key) => {
                    quotes.push((key, after.to_owned()))
                }
                _ => {
                    if let Some((_, answer)) = quotes.last_mut() {
                        answer.push_str(after);
                    }
                }
            }
        }
        let quotes = quotes
            .into_iter()
            .filter_map(|(key, answer)| {
                let quoted = self.list.iter().find(|q| q.key == key)?;
                Some(Quote {
                    text: quoted.text.clone(),
                    answer: answer.trim().to_owned(),
                    from: quoted.from.clone(),
                })
            })
            .collect();
        (message, quotes)
    }

    /// Takes every quote out, as a message sent takes them with its chips.
    pub fn take(&mut self) {
        self.list.clear();
        self.gone.clear();
    }

    /// The quotes of a draft or of a message taken back, kept after those there are: the text that
    /// puts each chip back after `text`, a line each, its answer after it, for
    /// [`Quotes::chips`] to make chips of.
    pub fn restore(&mut self, text: &str, quotes: Vec<Quote>) -> String {
        let mut joined = text.to_owned();
        for quote in quotes {
            let answer = quote.answer.clone();
            let key = self.register(quote);
            if !joined.is_empty() {
                joined.push('\n');
            }
            joined.push_str(&mark(key));
            if !answer.is_empty() {
                joined.push(' ');
                joined.push_str(&answer);
            }
        }
        joined
    }

    /// The pieces of a field with each quote's [`mark`] its chip, numbered in their order.
    pub fn chips(&self, pieces: Vec<Piece>) -> Vec<Piece> {
        let mut out = Vec::new();
        let mut number = 0;
        for piece in pieces {
            let text = match piece {
                Piece::Token(token) => {
                    if let Some(key) = quote_of(&token.id)
                        && let Some(quoted) = self.list.iter().find(|q| q.key == key)
                    {
                        number += 1;
                        out.push(Piece::Token(Token::new(
                            token.id,
                            look(number, &quoted.text),
                        )));
                    } else {
                        out.push(Piece::Token(token));
                    }
                    continue;
                }
                Piece::Text(text) => text,
            };
            let mut parts = text.split(MARK);
            let first = parts.next().unwrap_or_default();
            if !first.is_empty() {
                out.push(Piece::Text(first.to_owned().into()));
            }
            while let (Some(key), Some(after)) = (parts.next(), parts.next()) {
                if let Some(quoted) = key
                    .parse::<u64>()
                    .ok()
                    .and_then(|key| self.list.iter().find(|q| q.key == key))
                {
                    number += 1;
                    out.push(Piece::Token(Token::new(
                        chip_id(quoted.key),
                        look(number, &quoted.text),
                    )));
                }
                if !after.is_empty() {
                    out.push(Piece::Text(after.to_owned().into()));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quote(text: &str, answer: &str) -> Quote {
        Quote {
            text: text.into(),
            answer: answer.into(),
            from: None,
        }
    }

    #[test]
    fn the_text_before_the_first_chip_is_the_message_and_each_chip_takes_what_follows_it() {
        let mut quotes = Quotes::default();
        let a = quotes.register(quote("first passage", ""));
        let b = quotes.register(quote("second passage", ""));
        let marked = format!("restart it {} 8080 {}\n yes ", mark(a), mark(b));
        let (message, sent) = quotes.split(&marked);
        assert_eq!(message, "restart it");
        assert_eq!(
            sent.iter()
                .map(|q| (q.text.as_str(), q.answer.as_str()))
                .collect::<Vec<_>>(),
            [("first passage", "8080"), ("second passage", "yes")]
        );
    }

    #[test]
    fn a_copy_of_a_chip_goes_on_the_answer_it_is_in() {
        let mut quotes = Quotes::default();
        let a = quotes.register(quote("passage", ""));
        let marked = format!("{} one {} two", mark(a), mark(a));
        let (_, sent) = quotes.split(&marked);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].answer, "one  two");
    }

    #[test]
    fn a_draft_restored_puts_each_chip_on_a_line_with_its_answer_after_it() {
        let mut quotes = Quotes::default();
        let joined = quotes.restore(
            "half a thought",
            vec![
                quote("Which port should the preview server listen on", "8080"),
                quote("lead", ""),
            ],
        );
        let pieces = quotes.chips(vec![Piece::Text(joined.clone().into())]);
        let reads: String = pieces
            .iter()
            .map(|piece| match piece {
                Piece::Text(text) => text.to_string(),
                Piece::Token(token) => format!(
                    "[{} {}]",
                    token.look.label,
                    token.look.detail.as_deref().unwrap_or_default()
                ),
            })
            .collect();
        assert_eq!(
            reads,
            "half a thought\n[Quote 1 «Which port should…»] 8080\n[Quote 2 «lead»]"
        );
        let (message, sent) = quotes.split(&joined);
        assert_eq!(message, "half a thought");
        assert_eq!(
            sent.iter().map(|q| q.answer.as_str()).collect::<Vec<_>>(),
            ["8080", ""]
        );
    }
}
