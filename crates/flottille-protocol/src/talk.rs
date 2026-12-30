//! An exchange between two bots as their conversations show it (`docs/bots.md`, "Bots between
//! them"): one line, `Ada → Grace · 3 messages`, that opens the whole of it. Each message is an
//! event of both conversations; one fold for every client, so that the window and the phone say the
//! same.

use serde_json::Value;

/// The event of one message between two bots, in the conversation of each.
pub const TALKED: &str = "bot.talked";

/// The event that says a message that waited for another machine left: `taken` there, or never to
/// be.
pub const SETTLED: &str = "bot.talk_settled";

/// One message of an exchange.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Message {
    id: String,
    n: u64,
    from: String,
    text: String,
    /// It waits for its reader's machine.
    waits: bool,
    /// It never reached its reader.
    lost: bool,
}

/// The messages of one exchange a conversation holds, as its events gave them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Talk {
    /// Its line, as the last message says it, and that message's number.
    line: (u64, String),
    said: Vec<Message>,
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
        let at = self.said.partition_point(|before| before.n <= n);
        self.said.insert(
            at,
            Message {
                id: text("message"),
                n,
                from: text("from"),
                text: text("text"),
                waits: data["waits"] == true,
                lost: false,
            },
        );
    }

    /// The message the event `data` names left ([`SETTLED`]).
    pub fn settle(&mut self, data: &Value) {
        let left = self
            .said
            .iter_mut()
            .find(|message| data["message"] == message.id.as_str());
        if let Some(message) = left {
            message.waits = false;
            message.lost = data["taken"] == false;
        }
    }

    /// The line it is folded to, how many of its messages wait for a machine said last.
    pub fn line(&self) -> String {
        // A daemon writes it with an arrow, which is no word of ours.
        let line = match self.line.1.split_once(" → ") {
            Some((from, to)) => format!("{from} to {to}"),
            None => self.line.1.clone(),
        };
        match self.said.iter().filter(|message| message.waits).count() {
            0 => line,
            waiting => format!("{line} · {waiting} waiting"),
        }
    }

    /// The whole of it, each message after who wrote it.
    pub fn whole(&self) -> String {
        self.said
            .iter()
            .map(|message| {
                let how = match (message.waits, message.lost) {
                    (true, _) => " (waiting)",
                    (_, true) => " (not received)",
                    _ => "",
                };
                format!("{}{how}: {}", message.from, message.text)
            })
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
        assert_eq!(talk.line(), "Ada to Grace · 2 messages");
        assert_eq!(talk.whole(), "Ada: Is it merged?\n\nGrace: Yes.");
    }

    #[test]
    fn what_waits_for_a_machine_is_counted_until_it_leaves() {
        let mut talk = Talk::default();
        for n in 1..=2 {
            talk.add(
                &json!({"n": n, "message": format!("m{n}"), "from": "Ada", "text": "Up?",
                "line": format!("Ada → Grace · {n} messages"), "waits": true}),
            );
        }
        assert_eq!(talk.line(), "Ada to Grace · 2 messages · 2 waiting");
        talk.settle(&json!({"message": "m1", "taken": true}));
        assert_eq!(talk.line(), "Ada to Grace · 2 messages · 1 waiting");
        talk.settle(&json!({"message": "m2", "taken": false}));
        assert_eq!(talk.line(), "Ada to Grace · 2 messages");
        assert_eq!(talk.whole(), "Ada: Up?\n\nAda (not received): Up?");
    }
}
