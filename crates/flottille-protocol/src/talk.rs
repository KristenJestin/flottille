//! An exchange between two bots as their conversations show it (`docs/bots.md`, "Bots between
//! them"): one line, `Ada → Grace · 3 messages`, that opens the whole of it. Each message is an
//! event of both conversations; one fold for every client, so that the window and the phone say the
//! same.

use serde_json::Value;

/// The event of one message between two bots, in the conversation of each.
pub const TALKED: &str = "bot.talked";

/// The event that says what became of a message: `taken`, or never to be; `read`, or given back to
/// be read again; `answered` or not, once the turn that read it is over.
pub const SETTLED: &str = "bot.talk_settled";

const WAITS: &str = "waits to be read";
const UNANSWERED: &str = "read, no answer";

/// Where a message is, as far as its conversation knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// It waits to be read: its reader is in a turn, off, at its limit, or on a machine that is.
    Waits,
    /// Read, or of a machine that says nothing of it.
    Plain,
    /// Read in a turn that ended with no message back.
    Unanswered,
    /// It never reached its reader.
    Lost,
}

/// One message of an exchange.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Message {
    id: String,
    n: u64,
    /// The bot that wrote it.
    writer: String,
    from: String,
    text: String,
    state: State,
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
        let state = match data["waits"] == true || data["unread"] == true {
            true => State::Waits,
            false => State::Plain,
        };
        let at = self.said.partition_point(|before| before.n <= n);
        self.said.insert(
            at,
            Message {
                id: text("message"),
                n,
                writer: text("writer"),
                from: text("from"),
                text: text("text"),
                state,
            },
        );
    }

    /// What became of the message the event `data` names ([`SETTLED`]).
    pub fn settle(&mut self, data: &Value) {
        // Its machine took it, and says later when it is read.
        if data["unread"] == true {
            return;
        }
        let found = self
            .said
            .iter_mut()
            .find(|message| data["message"] == message.id.as_str());
        if let Some(message) = found {
            message.state = if data["taken"] == false {
                State::Lost
            } else if data["read"] == false {
                State::Waits
            } else if data["answered"] == false {
                State::Unanswered
            } else {
                State::Plain
            };
        }
    }

    /// Whether `message` was read and left with no message back, however late.
    fn unanswered(&self, message: &Message) -> bool {
        message.state == State::Unanswered
            && !self
                .said
                .iter()
                .any(|other| other.n > message.n && other.writer != message.writer)
    }

    /// The line it is folded to, what became of its messages said last.
    pub fn line(&self) -> String {
        // A daemon writes it with an arrow, which is no word of ours.
        let line = match self.line.1.split_once(" → ") {
            Some((from, to)) => format!("{from} to {to}"),
            None => self.line.1.clone(),
        };
        let waits = |message: &&Message| message.state == State::Waits;
        match self.said.iter().filter(waits).count() {
            0 if self.said.iter().any(|message| self.unanswered(message)) => {
                format!("{line} · {UNANSWERED}")
            }
            0 => line,
            1 => format!("{line} · {WAITS}"),
            waiting => format!("{line} · {waiting} wait to be read"),
        }
    }

    /// The whole of it, each message after who wrote it.
    pub fn whole(&self) -> String {
        self.said
            .iter()
            .map(|message| {
                let how = match message.state {
                    State::Waits => format!(" ({WAITS})"),
                    State::Lost => " (not received)".to_owned(),
                    _ if self.unanswered(message) => format!(" ({UNANSWERED})"),
                    _ => String::new(),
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
        assert_eq!(talk.line(), "Ada to Grace · 2 messages · 2 wait to be read");
        talk.settle(&json!({"message": "m1", "taken": true}));
        assert_eq!(talk.line(), "Ada to Grace · 2 messages · waits to be read");
        talk.settle(&json!({"message": "m2", "taken": false}));
        assert_eq!(talk.line(), "Ada to Grace · 2 messages");
        assert_eq!(talk.whole(), "Ada: Up?\n\nAda (not received): Up?");
    }

    #[test]
    fn a_message_waits_is_read_and_is_said_unanswered_until_an_answer_comes() {
        let mut talk = Talk::default();
        let message = |n: u64, writer: &str| {
            json!({"n": n, "message": format!("m{n}"), "writer": writer, "from": writer,
                "text": "Up?", "line": format!("{n}"), "unread": true})
        };
        talk.add(&message(1, "ada"));
        // Its machine took it: it still waits for its reader.
        talk.settle(&json!({"message": "m1", "taken": true, "unread": true}));
        assert_eq!(talk.line(), "1 · waits to be read");
        assert_eq!(talk.whole(), "ada (waits to be read): Up?");
        talk.settle(&json!({"message": "m1", "taken": true, "read": true}));
        assert_eq!(talk.line(), "1");
        // Refused by a usage limit, it is to be read again.
        talk.settle(&json!({"message": "m1", "taken": true, "read": false}));
        assert_eq!(talk.line(), "1 · waits to be read");
        talk.settle(&json!({"message": "m1", "taken": true, "read": true, "answered": false}));
        assert_eq!(talk.line(), "1 · read, no answer");
        assert_eq!(talk.whole(), "ada (read, no answer): Up?");
        // Another of its own is no answer.
        talk.add(&message(2, "ada"));
        talk.settle(&json!({"message": "m2", "taken": true, "read": true, "answered": true}));
        assert_eq!(talk.line(), "2 · read, no answer");
        talk.add(&message(3, "grace"));
        talk.settle(&json!({"message": "m3", "taken": true, "read": true}));
        assert_eq!(talk.line(), "3");
    }
}
