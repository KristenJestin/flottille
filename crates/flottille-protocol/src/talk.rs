//! An exchange between two bots as their conversations show it (`docs/bots.md`, "Bots between
//! them"): one line, `Ada → Grace · 3 messages`, that opens the whole of it. Each message is an
//! event of both conversations; one fold for every client, so that the window and the phone say the
//! same.

use serde_json::Value;

/// The event of one message between two bots, in the conversation of each.
pub const TALKED: &str = "bot.talked";

/// The messages of one exchange a conversation holds, as its events gave them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Talk {
    /// Its line, as the last message says it, and that message's number.
    line: (u64, String),
    /// Each message: its number in the exchange, who wrote it, its text.
    said: Vec<(u64, String, String)>,
}

/// The exchange the event `data` is of.
pub fn exchange(data: &Value) -> &str {
    data["exchange"].as_str().unwrap_or_default()
}

impl Talk {
    /// Adds the message the event `data` says, in its place: two that crossed keep the order they
    /// came in.
    pub fn add(&mut self, data: &Value) {
        let text = |key: &str| data[key].as_str().unwrap_or_default().to_owned();
        let n = data["n"].as_u64().unwrap_or_default();
        if n >= self.line.0 {
            self.line = (n, text("line"));
        }
        let at = self.said.partition_point(|(before, ..)| *before <= n);
        self.said.insert(at, (n, text("from"), text("text")));
    }

    /// The line it is folded to.
    pub fn line(&self) -> &str {
        &self.line.1
    }

    /// The whole of it, each message after who wrote it.
    pub fn whole(&self) -> String {
        self.said
            .iter()
            .map(|(_, from, text)| format!("{from}: {text}"))
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_exchange_is_one_line_and_its_messages_in_their_order() {
        let mut talk = Talk::default();
        // The answer's event may be kept before that of the message it answers.
        for (n, from, text, line) in [
            (2, "Grace", "Yes.", "Ada → Grace · 2 messages"),
            (1, "Ada", "Is it merged?", "Ada → Grace · 1 message"),
        ] {
            talk.add(&json!({"n": n, "from": from, "text": text, "line": line}));
        }
        assert_eq!(talk.line(), "Ada → Grace · 2 messages");
        assert_eq!(talk.whole(), "Ada: Is it merged?\n\nGrace: Yes.");
    }
}
