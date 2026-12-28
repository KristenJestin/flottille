//! A passage the user quoted from a message of the conversation (`docs/protocol.md`,
//! `agent.send`). A quote stands in the message's text where the user put it, as a picture does: a
//! marker `[Quote 1]` (#2122), which the agent reads as the passage itself, a Markdown block quote,
//! in the order the user wrote. A quote whose marker is not in the text (a message of an older
//! window, which carried an answer per quote) is read before the text, followed by its answer.
//! Nothing of the window (where the passage was written) goes into the prompt: it is kept beside
//! the message for the window alone. The daemon, the window and the phone read this.

use serde_json::Value;

pub use crate::{Quote, QuoteSource as Source};

/// The most quotes one message carries.
pub const MOST_QUOTES: usize = 20;
/// The longest passage, or answer, in bytes: more than any passage selected by hand.
pub const MOST_BYTES: usize = 64 * 1024;

/// Why quotes are refused: a sentence for the user.
pub fn refusal(quotes: &[Quote]) -> Option<String> {
    if quotes.len() > MOST_QUOTES {
        return Some(format!("a message carries {MOST_QUOTES} quotes at most"));
    }
    for (at, quote) in quotes.iter().enumerate() {
        let n = at + 1;
        if quote.text.trim().is_empty() {
            return Some(format!("quote {n} is empty"));
        }
        if quote.text.len() > MOST_BYTES || quote.answer.len() > MOST_BYTES {
            return Some(format!("quote {n} is over {} KiB", MOST_BYTES / 1024));
        }
        if let Some(from) = &quote.from
            && (from.agent.is_empty() || from.agent.len() > 200)
        {
            return Some(format!("quote {n} names no agent it was written in"));
        }
    }
    None
}

/// The passage as a Markdown block quote: each of its lines after `> `, an empty one as `>`.
fn block_quote(text: &str) -> String {
    text.trim_matches('\n')
        .lines()
        .map(|line| match line.trim_end() {
            "" => ">".to_owned(),
            line => format!("> {line}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The last line of a passage quoted from a document: its title, the version read, and whether the
/// user corrected it since. The agent reads it, and so does the window, which goes back to the
/// document by it: a machine, a draft or a phone of before refuses a field it does not know.
pub fn of_document(title: &str, version: u64, corrected: bool) -> String {
    let since = if corrected { CORRECTED } else { "" };
    format!("{FROM_DOCUMENT}{title}{VERSION}{version}{since}.")
}

const FROM_DOCUMENT: &str = "From the document «";
const VERSION: &str = "», version ";
const CORRECTED: &str = ", which I corrected since";

/// What is said when the document a passage was quoted from is gone, and when the passage is no
/// longer there as it was quoted.
pub const DOCUMENT_GONE: &str = "That document is no longer here";
pub const PASSAGE_CHANGED: &str = "That passage changed since";
pub const PASSAGE_CHANGED_SAYS: &str = "The document says something else there now.";

/// The document a passage was quoted from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FromDocument {
    pub title: String,
    pub version: u64,
    /// The passage alone, without the line that names its document.
    pub passage: String,
}

impl FromDocument {
    /// What [`of_document`] wrote at the end of `quote`; none for a passage of a message.
    pub fn of(quote: &Quote) -> Option<FromDocument> {
        if quote.from.is_some() {
            return None;
        }
        let (passage, line) = quote.text.rsplit_once("\n\n")?;
        let line = line.strip_prefix(FROM_DOCUMENT)?.strip_suffix('.')?;
        let line = line.strip_suffix(CORRECTED).unwrap_or(line);
        let (title, version) = line.rsplit_once(VERSION)?;
        Some(FromDocument {
            title: title.to_owned(),
            version: version.parse().ok()?,
            passage: passage.to_owned(),
        })
    }
}

/// The marker of the quote `number` (from 1) in a message's text: where its chip stands.
pub fn marker(number: usize) -> String {
    format!("[Quote {number}]")
}

/// A marker found in a text by [`markers`]: where it is and its number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub range: std::ops::Range<usize>,
    pub number: usize,
}

/// The markers of `text` ([`marker`]), in their order.
pub fn markers(text: &str) -> Vec<Marker> {
    const OPEN: &str = "[Quote ";
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(OPEN).map(|at| from + at) {
        from = at + OPEN.len();
        let rest = &text[from..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits == 0 || !rest[digits..].starts_with(']') {
            continue;
        }
        let Ok(number) = rest[..digits].parse() else {
            continue;
        };
        found.push(Marker {
            range: at..from + digits + 1,
            number,
        });
    }
    found
}

/// The markers of `text` that stand for one of `count` quotes: the first of each number.
pub fn placed(text: &str, count: usize) -> Vec<Marker> {
    let mut seen = Vec::new();
    markers(text)
        .into_iter()
        .filter(|found| {
            let new = (1..=count).contains(&found.number) && !seen.contains(&found.number);
            seen.push(found.number);
            new
        })
        .collect()
}

/// `text` typed by the user with each quote's marker it holds made text: a word joiner after its
/// `[`, which the agent does not see, so that a `[Quote 1]` written by hand is never taken for a
/// quote's place (as `crate::pasted::as_typed` does for a pasted text's).
pub fn as_typed(text: &str) -> std::borrow::Cow<'_, str> {
    let found = markers(text);
    if found.is_empty() {
        return text.into();
    }
    let mut typed = text.to_owned();
    for marker in found.iter().rev() {
        typed.insert(marker.range.start + 1, '\u{2060}');
    }
    typed.into()
}

/// The message as the agent reads it: the text in the order it was written, each quote's marker
/// the passage as a block quote on lines of its own, a blank line after it so that what follows is
/// never read as part of the quote. A quote whose marker is not in the text comes first, followed
/// by its answer, as an older window sent it; a blank line between each.
pub fn prompt(quotes: &[Quote], message: &str) -> String {
    let placed = placed(message, quotes.len());
    let mut parts = Vec::new();
    for (at, quote) in quotes.iter().enumerate() {
        if placed.iter().any(|found| found.number == at + 1) {
            continue;
        }
        parts.push(block_quote(&quote.text));
        let answer = quote.answer.trim();
        if !answer.is_empty() {
            parts.push(answer.to_owned());
        }
    }
    let mut body = String::new();
    let mut at = 0;
    for found in &placed {
        body.push_str(message[at..found.range.start].trim_end_matches([' ', '\t']));
        if !body.is_empty() && !body.ends_with('\n') {
            body.push('\n');
        }
        let quote = &quotes[found.number - 1];
        body.push_str(&block_quote(&quote.text));
        body.push_str("\n\n");
        let answer = quote.answer.trim();
        if !answer.is_empty() {
            body.push_str(answer);
            body.push_str("\n\n");
        }
        at = found.range.end;
        let rest = &message[at..];
        at += rest.len() - rest.trim_start_matches([' ', '\t']).len();
    }
    body.push_str(&message[at..]);
    let body = body.trim();
    if !body.is_empty() {
        parts.push(body.to_owned());
    }
    parts.join("\n\n")
}

/// The parameters of a message (`agent.send`, `bot.send`) for a machine of before, which takes no
/// quotes there: each passage is in its words, where it was put, as the agent reads it.
pub fn in_words(params: &mut Value) {
    let quotes = params.as_object_mut().and_then(|it| it.remove("quotes"));
    let quotes: Vec<Quote> = quotes
        .and_then(|quotes| serde_json::from_value(quotes).ok())
        .unwrap_or_default();
    let message = params["message"].as_str().unwrap_or_default();
    params["message"] = prompt(&quotes, message).into();
}

/// What the user wrote, cut at its quotes: the words as they are, and each quote where its marker
/// stands. `None` when a quote has no place in the text (an older window's, read before it).
pub fn pieces<'a>(text: &'a str, quotes: &'a [Quote]) -> Option<Vec<Piece<'a>>> {
    let placed = placed(text, quotes.len());
    if placed.len() < quotes.len() {
        return None;
    }
    let mut pieces = Vec::new();
    let mut at = 0;
    for found in placed {
        if found.range.start > at {
            pieces.push(Piece::Words(&text[at..found.range.start]));
        }
        pieces.push(Piece::Quote(found.number, &quotes[found.number - 1]));
        at = found.range.end;
    }
    if at < text.len() {
        pieces.push(Piece::Words(&text[at..]));
    }
    Some(pieces)
}

/// A part of a message that quotes ([`pieces`]): words, or a quote and its number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    Words(&'a str),
    Quote(usize, &'a Quote),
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
    fn a_passage_of_a_document_says_where_it_is_from() {
        for (title, corrected) in [("The week", false), ("A «quoted», version 3", true)] {
            let line = of_document(title, 2, corrected);
            let quoted = quote(&format!("Two merged.\n\nOne waits.\n\n{line}"), "");
            let from = FromDocument::of(&quoted).unwrap();
            assert_eq!((from.title.as_str(), from.version), (title, 2));
            assert_eq!(from.passage, "Two merged.\n\nOne waits.");
        }
        assert_eq!(
            FromDocument::of(&quote("Two merged.\n\nOne waits.", "")),
            None
        );
        // A message that says such a line is a message's passage.
        let mut said = quote(
            &format!("Read it.\n\n{}", of_document("The week", 1, false)),
            "",
        );
        said.from = Some(Source {
            agent: "ag1".into(),
            seq: 7,
        });
        assert_eq!(FromDocument::of(&said), None);
    }

    #[test]
    fn two_quotes_with_their_answers_then_the_text() {
        let quotes = [quote("q1", "a1"), quote("q2", "a2")];
        assert_eq!(prompt(&quotes, "text"), "> q1\n\na1\n\n> q2\n\na2\n\ntext");
    }

    #[test]
    fn an_empty_answer_sends_the_quote_alone() {
        let quotes = [quote("q1", "  "), quote("q2", "a2")];
        assert_eq!(prompt(&quotes, ""), "> q1\n\n> q2\n\na2");
    }

    #[test]
    fn each_line_of_a_passage_is_quoted() {
        let quotes = [quote("Which port?\n\n- 5173\n- 8080  \n", "8080")];
        assert_eq!(
            prompt(&quotes, "and restart it"),
            "> Which port?\n>\n> - 5173\n> - 8080\n\n8080\n\nand restart it"
        );
    }

    #[test]
    fn each_quote_is_read_where_its_marker_stands_in_the_order_written() {
        let quotes = [quote("passage 1", ""), quote("passage 2", "")];
        assert_eq!(
            prompt(
                &quotes,
                "I agree with [Quote 1] but not with [Quote 2], because it is slow"
            ),
            "I agree with\n> passage 1\n\nbut not with\n> passage 2\n\n, because it is slow"
        );
    }

    #[test]
    fn a_quote_alone_in_its_text_is_its_block_quote() {
        assert_eq!(prompt(&[quote("a\nb", "")], "[Quote 1]"), "> a\n> b");
    }

    #[test]
    fn a_quote_without_its_marker_comes_first_with_its_answer_as_before() {
        let quotes = [quote("old", "yes"), quote("new", "")];
        assert_eq!(
            prompt(&quotes, "see [Quote 2] then"),
            "> old\n\nyes\n\nsee\n> new\n\nthen"
        );
    }

    #[test]
    fn a_marker_past_the_quotes_or_a_second_copy_stays_text() {
        let quotes = [quote("q", "")];
        assert_eq!(
            prompt(&quotes, "[Quote 1] and [Quote 1] or [Quote 3]"),
            "> q\n\nand [Quote 1] or [Quote 3]"
        );
    }

    #[test]
    fn two_markers_in_a_row_are_two_block_quotes_a_blank_line_apart() {
        let quotes = [quote("first", ""), quote("second", "")];
        assert_eq!(
            prompt(&quotes, "[Quote 1][Quote 2] then"),
            "> first\n\n> second\n\nthen"
        );
    }

    #[test]
    fn a_message_is_cut_at_the_quotes_that_stand_in_it() {
        let quotes = [quote("first", ""), quote("second", "")];
        assert_eq!(
            pieces("see [Quote 2] and [Quote 1]", &quotes),
            Some(vec![
                Piece::Words("see "),
                Piece::Quote(2, &quotes[1]),
                Piece::Words(" and "),
                Piece::Quote(1, &quotes[0]),
            ])
        );
        assert_eq!(pieces("see [Quote 1]", &quotes), None, "one has no place");
    }

    #[test]
    fn a_marker_typed_by_hand_stays_text() {
        let typed = as_typed("see [Quote 1] and [Quote 2]");
        assert_eq!(typed, "see [\u{2060}Quote 1] and [\u{2060}Quote 2]");
        assert!(markers(&typed).is_empty());
        let quotes = [quote("q", "")];
        assert_eq!(
            prompt(&quotes, &format!("{typed} [Quote 1]")),
            "see [\u{2060}Quote 1] and [\u{2060}Quote 2]\n> q"
        );
    }

    #[test]
    fn a_message_without_quotes_is_its_text() {
        assert_eq!(prompt(&[], "  look  "), "look");
    }

    #[test]
    fn quotes_past_the_bounds_are_refused() {
        assert_eq!(refusal(&[quote("q", "")]), None);
        assert_eq!(
            refusal(&[quote("q", ""), quote(" \n", "a")]).as_deref(),
            Some("quote 2 is empty")
        );
        let many = vec![quote("q", ""); MOST_QUOTES + 1];
        assert_eq!(
            refusal(&many).as_deref(),
            Some("a message carries 20 quotes at most")
        );
        let long = quote(&"x".repeat(MOST_BYTES + 1), "");
        assert_eq!(refusal(&[long]).as_deref(), Some("quote 1 is over 64 KiB"));
        let nameless = Quote {
            from: Some(Source {
                agent: String::new(),
                seq: 3,
            }),
            ..quote("q", "")
        };
        assert!(refusal(&[nameless]).is_some());
    }

    #[test]
    fn a_quote_reads_and_writes_its_source_and_leaves_out_what_it_lacks() {
        let read: Quote =
            serde_json::from_str(r#"{"text":"q","answer":"a","from":{"agent":"ag1","seq":7}}"#)
                .unwrap();
        assert_eq!(
            read.from,
            Some(Source {
                agent: "ag1".into(),
                seq: 7
            })
        );
        assert_eq!(
            serde_json::to_string(&quote("q", "")).unwrap(),
            r#"{"text":"q"}"#
        );
        assert!(serde_json::from_str::<Quote>(r#"{"text":"q","url":"x"}"#).is_err());
    }
}
