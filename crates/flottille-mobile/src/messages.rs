//! A message of the user's to a session or a bot, until its machine has it (`docs/remote.md`, "The
//! Android app"): kept and brought as what they write of a document is ([`crate::corrections`]),
//! the last to come of two bringers changing nothing, by the delivery it names. While it waits it is
//! on its page, where the user takes it back.

use std::sync::Arc;
use std::time::Duration;

use flottille_protocol::{attached, quote};
use serde_json::{Value, json};

use crate::MobileError;
use crate::corrections::{Told, Write};
use crate::mobile::{Core, Inner, Note, Quote, State, TOO_BIG};
use crate::view::Part;

/// The methods that send a message.
pub(crate) const MESSAGES: [&str; 2] = ["agent.send", "bot.send"];
/// How long a message on its way is waited for, by the one the user takes back and by one with
/// pictures, which goes after it.
const GOING: Duration = Duration::from_secs(10);

/// A message its machine does not have yet: on its way while that machine is linked.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MessageWaiting {
    pub id: u64,
    pub machine: String,
    /// The session or the bot it is to.
    pub agent: String,
    pub text: String,
    /// The message cut at its quotes, as an entry's; empty when it has none.
    pub parts: Vec<Part>,
}

/// A message taken back, as it was written.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MessageTakenBack {
    pub text: String,
    pub quotes: Vec<Quote>,
}

/// What the messages to `agent` are written in, among what the user writes.
pub(crate) fn conversation(agent: &str) -> String {
    format!("agent:{agent}")
}

/// The session or the bot the message `params` is to.
fn whom(params: &Value) -> &str {
    let bot = params["bot"].as_str();
    bot.or(params["agent"].as_str()).unwrap_or_default()
}

fn text_of(params: &Value) -> String {
    params["message"].as_str().unwrap_or_default().to_owned()
}

fn waiting(write: &Write, machine: String) -> MessageWaiting {
    let text = text_of(&write.params);
    let typed = json!({"text": text, "quotes": write.params["quotes"]});
    MessageWaiting {
        id: write.id,
        machine,
        agent: whom(&write.params).to_owned(),
        parts: crate::view::parts(&typed, &text, &[]),
        text: attached::named(&text),
    }
}

fn taken_back(params: &Value) -> MessageTakenBack {
    let quotes: Vec<quote::Quote> =
        serde_json::from_value(params["quotes"].clone()).unwrap_or_default();
    let quotes = quotes.into_iter().map(|quote| {
        let (agent, seq) = quote.from.map(|it| (it.agent, it.seq)).unwrap_or_default();
        Quote {
            text: quote.text,
            answer: quote.answer,
            agent,
            seq,
        }
    });
    MessageTakenBack {
        text: text_of(params),
        quotes: quotes.collect(),
    }
}

impl State {
    /// The view shows the messages that wait, and the row of whom each is to, which a phone started
    /// again while their machine is off was told by none.
    pub(crate) fn show_messages(&mut self) {
        let runners = Inner::runners(self);
        let mut shown = Vec::new();
        for write in self.corrections.messages() {
            // By its name of now.
            let mut runners = runners.iter();
            let named = runners.find(|(_, key)| crate::mobile::machine_id(key) == write.key);
            let machine = named.map_or(&write.machine, |(name, _)| name).clone();
            let message = waiting(write, machine);
            self.view
                .keep_place(&message.machine, &message.agent, &write.place);
            shown.push(message);
        }
        self.view.messages(shown);
    }
}

impl Inner {
    /// Sends the message `words` by `method`, kept on the phone before it is: whether its machine
    /// has it. It waits otherwise, on its page; or its words are among the view's `asides`.
    pub(crate) async fn write_message(
        self: &Arc<Self>,
        machine: String,
        method: &str,
        mut words: Value,
    ) -> Result<bool, MobileError> {
        if !flottille_link::fits(method, &words) {
            return Err(MobileError::new(TOO_BIG));
        }
        let id = flottille_link::upload_name().map_err(MobileError::new)?;
        words["delivery"] = json!(format!("user-{id}"));
        let agent = whom(&words).to_owned();
        let mut plain = words.clone();
        quote::in_words(&mut plain);
        let place = self.state().view.place(&machine, &agent);
        let name = place["name"].as_str().or(place["title"].as_str());
        let name = name.filter(|name| !name.is_empty());
        let title = name.unwrap_or("a session").to_owned();
        let of = (conversation(&agent), title);
        let write = self.write_in(machine, of, method, words, text_of(&plain), place)?;
        self.send_corrections();
        match self.told_of(write).await {
            Some(Told::Taken(_)) => Ok(true),
            Some(Told::Refused { gone: true, why }) => Err(MobileError::Gone { why }),
            Some(Told::Refused { why, .. }) => Err(MobileError::new(why)),
            None => Ok(false),
        }
    }

    /// Once `machine` has what was written to `agent` before: a message with pictures, which waits
    /// for no machine, never goes before those that did.
    pub(crate) async fn after_waiting(
        &self,
        machine: &str,
        agent: &str,
    ) -> Result<(), MobileError> {
        let mut changed = self.state().corrections.changed.subscribe();
        let until = tokio::time::Instant::now() + GOING;
        loop {
            changed.borrow_and_update();
            if self.writes_of(&conversation(agent)).is_empty() {
                return Ok(());
            }
            self.link_of(machine)?;
            if tokio::time::timeout_at(until, changed.changed())
                .await
                .is_err()
            {
                let why = format!("{machine} has yet to take what was written before");
                return Err(MobileError::new(why));
            }
        }
    }

    /// Takes the message `id` back, from the machine that keeps it too first. Not one its machine
    /// may have, nor one that machine cannot give back now: it waits as it did, and the user is told
    /// that it may still be read.
    async fn take_back(&self, id: u64) -> Result<MessageTakenBack, MobileError> {
        let there = || {
            let state = self.state();
            let write = state.corrections.write(id).cloned();
            write.ok_or_else(|| MobileError::new("this message was sent already"))
        };
        let write = there()?;
        let turn = self.turn(&write.key, &write.of);
        let going = tokio::time::timeout(GOING, turn.lock()).await;
        // What went meanwhile is known now.
        let write = there()?;
        let machine = &write.machine;
        if write.tried || going.is_err() {
            return Err(MobileError::new(format!(
                "Not taken back: it was sent to {machine}, which may have it"
            )));
        }
        for keeper in &write.offered {
            if !self.is_linked(keeper) {
                return Err(MobileError::new(format!(
                    "Not taken back: {keeper} keeps it too and is off, so it may still be sent"
                )));
            }
        }
        let nonce = write.request.as_ref();
        let nonce = nonce.map(|request| request["signed"]["nonce"].clone());
        for keeper in &write.offered {
            let given = json!({"nonce": nonce});
            let answer = self.call(keeper, "remote.take_back", given).await;
            match answer {
                Ok(answer) if answer["taken_back"] == true => {
                    let mut state = self.state();
                    state.corrections.change(id, |write| {
                        write.offered.retain(|offered| offered != keeper);
                        write.left_with = None;
                    })?;
                }
                Ok(_) => {
                    return Err(MobileError::new(format!(
                        "Not taken back: it left {keeper} for {machine}, which may have it"
                    )));
                }
                Err(_) => {
                    return Err(MobileError::new(format!(
                        "Not taken back: {keeper} keeps it too and did not give it back, so it may \
                         still be sent"
                    )));
                }
            }
        }
        let mut state = self.state();
        let taken = state.corrections.take_out(id)?;
        state.show_kept();
        drop(state);
        self.note(Note::Changed);
        let taken = taken.ok_or_else(|| MobileError::new("this message was sent already"))?;
        Ok(taken_back(&taken.params))
    }
}

#[uniffi::export]
impl Core {
    /// The user takes back the message `message`, which waits ([`crate::ViewState::messages`]): what
    /// they wrote. Refused, saying why, when it may be read all the same.
    pub async fn take_message_back(&self, message: u64) -> Result<MessageTakenBack, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move { inner.take_back(message).await })
            .await
    }
}
