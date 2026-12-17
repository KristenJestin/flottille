//! A passage the user quoted from a message of the conversation, with their answer to it
//! (`docs/protocol.md`, `agent.send`). The agent reads plain Markdown, each quote as a block quote
//! followed by its answer, then the message: nothing of the window (where the passage was written)
//! goes into its prompt. Where it was written is kept beside the message for the window alone.

pub use flottille_protocol::{Quote, QuoteSource as Source};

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

/// The message as the agent reads it: each quote as a block quote, then its answer when it has
/// one, in the order they were added, then the message's own text; a blank line between each.
pub fn prompt(quotes: &[Quote], message: &str) -> String {
    let mut parts = Vec::new();
    for quote in quotes {
        parts.push(block_quote(&quote.text));
        let answer = quote.answer.trim();
        if !answer.is_empty() {
            parts.push(answer.to_owned());
        }
    }
    let message = message.trim();
    if !message.is_empty() {
        parts.push(message.to_owned());
    }
    parts.join("\n\n")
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
