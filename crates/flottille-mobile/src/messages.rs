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
use crate::mobile::{AttachedFile, Core, Inner, Note, Picture, Quote, State, TOO_BIG};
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
    /// Why its machine, which is linked, does not take it for now.
    pub why: Option<String>,
    /// How many pictures it has ([`Core::waiting_picture`]), and the names of its files.
    pub pictures: u32,
    pub files: Vec<String>,
}

/// A message taken back, as it was written.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MessageTakenBack {
    pub text: String,
    pub quotes: Vec<Quote>,
    /// All of its words as text, each passage quoted where it was: what a draft holds.
    pub whole: String,
    pub pictures: Vec<Picture>,
    pub files: Vec<AttachedFile>,
    /// What is still to say of it.
    pub said: Option<String>,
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

fn waiting(write: &Write, machine: String, why: Option<String>) -> MessageWaiting {
    let text = text_of(&write.params);
    let typed = json!({"text": text, "quotes": write.params["quotes"]});
    MessageWaiting {
        id: write.id,
        machine,
        agent: whom(&write.params).to_owned(),
        parts: crate::view::parts(&typed, &text, &[]),
        text: attached::named(&text),
        why,
        pictures: write.pictures,
        files: write.files.clone(),
    }
}

/// The bytes of the picture, or the file, `one` of a message's parameters.
fn data(one: &Value) -> Vec<u8> {
    use base64::Engine;
    let data = one["data"].as_str().unwrap_or_default();
    let engine = base64::engine::general_purpose::STANDARD;
    engine.decode(data).unwrap_or_default()
}

fn taken_back(params: &Value, attached: &Value, said: Option<String>) -> MessageTakenBack {
    let mut whole = params.clone();
    quote::in_words(&mut whole);
    let all = |of: &str| attached[of].as_array().cloned().unwrap_or_default();
    let text = |one: &Value| one.as_str().unwrap_or_default().to_owned();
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
        whole: text_of(&whole),
        pictures: (all("images").iter())
            .map(|one| Picture {
                mime: text(&one["mime"]),
                data: data(one),
            })
            .collect(),
        files: (all("files").iter())
            .map(|one| AttachedFile {
                name: text(&one["name"]),
                data: data(one),
            })
            .collect(),
        said,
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
            // What goes before it is not taken: it says so, as the window's does.
            let before = self.corrections.before(write);
            let blocked = before.is_some_and(|before| before.why.is_some());
            let blocked =
                blocked.then(|| format!("{machine} has yet to take what was written before"));
            let message = waiting(write, machine, write.why.clone().or(blocked));
            self.view
                .keep_place(&message.machine, &message.agent, &write.place);
            shown.push(message);
        }
        self.view.messages(shown);
    }
}

impl Inner {
    /// Sends the message `words` by `method`, with the pictures and files `attached` to it as its
    /// parameters hold them, kept on the phone before it is: whether its machine
    /// has it. It waits otherwise, on its page; or its words are among the view's `asides`.
    pub(crate) async fn write_message(
        self: &Arc<Self>,
        machine: String,
        method: &str,
        mut words: Value,
        attached: Value,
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
        let files = attached["files"].is_array();
        let words = (words, text_of(&plain));
        let write = self.write_in(machine, of, method, words.0, words.1, (place, attached))?;
        self.send_corrections();
        match self.told_of(write).await {
            Some(Told::Taken(_)) => Ok(true),
            Some(Told::Refused { gone: true, why }) => Err(MobileError::Gone { why }),
            // Refused by a machine from before files could be attached, it says so, not what its
            // parser said.
            Some(Told::Refused { why, .. }) => Err(MobileError::new(
                match attached::older(&why).filter(|_| files) {
                    Some(older) => older.to_owned(),
                    None => why,
                },
            )),
            None => Ok(false),
        }
    }

    /// Once `machine` has what was written to `agent` before: a message whose pictures travel before
    /// it, which waits for no machine, never goes before those that did.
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

    /// Whether `machine` is linked, or is within `GOING`: at once no for one off for longer.
    async fn linked_in_time(&self, machine: &str) -> bool {
        let until = tokio::time::Instant::now() + GOING;
        while !self.is_linked(machine) {
            let off = self
                .state()
                .view
                .off_since(machine, GOING.as_millis() as u64);
            if off || tokio::time::Instant::now() >= until {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        true
    }

    /// Asks the message `id` back from each machine that was given it: none has it once this is
    /// done, nor will send it. `Some`: what one that is no longer the user's may have done of it
    /// before. Refused, saying why, when one has it still or sent it. `wait`: for those that are being
    /// linked.
    pub(crate) async fn reclaim(&self, id: u64, wait: bool) -> Result<Option<String>, String> {
        let Some(write) = self.state().corrections.write(id).cloned() else {
            return Ok(None);
        };
        let mut said = None;
        let mut keepers = Vec::new();
        for offered in &write.offered {
            let named = Inner::named(&self.state(), &offered.key);
            // It can send nothing any more.
            let Some(name) = named else {
                said = Some(format!(
                    "{}, no longer one of your machines, had it too and may have sent it before",
                    offered.name
                ));
                continue;
            };
            let linked = self.is_linked(&name) || wait && self.linked_in_time(&name).await;
            if !linked {
                return Err(format!(
                    "{name} keeps it too and is off, so it may still be sent"
                ));
            }
            keepers.push((name, offered));
        }
        for (name, offered) in keepers {
            let asked = json!({"machine": write.key, "nonce": offered.nonce});
            let answer = self.call(&name, "remote.take_back", asked).await;
            match answer {
                Ok(answer) if answer["taken_back"] == true => {
                    let mut state = self.state();
                    let kept = state.corrections.change(id, |write| {
                        write.offered.retain(|one| one != offered);
                        write.left_with = None;
                        // That machine keeps this one no more: left again, it is another.
                        write.request = None;
                    });
                    kept.map_err(|why| why.to_string())?;
                }
                Ok(_) => {
                    let machine = &write.machine;
                    return Err(format!("it left {name} for {machine}, which may have it"));
                }
                Err(_) => {
                    return Err(format!(
                        "{name} keeps it too and did not give it back, so it may still be sent"
                    ));
                }
            }
        }
        Ok(said)
    }

    /// Asks back all the messages other machines were given, from those that are linked now: this
    /// phone leaves the hub.
    pub(crate) async fn reclaim_all(&self) {
        let given: Vec<u64> = {
            let state = self.state();
            let messages = state.corrections.messages();
            let given = messages.filter(|write| !write.offered.is_empty());
            given.map(|write| write.id).collect()
        };
        let asking = async {
            for id in given {
                let _ = self.reclaim(id, false).await;
            }
        };
        let _ = tokio::time::timeout(GOING, asking).await;
    }

    /// Takes the message `id` back, from the machines that were given it first. Not one its machine
    /// may have, nor one that another cannot give back now: it waits as it did, and the user is told
    /// that it may still be read.
    async fn take_back(&self, id: u64) -> Result<MessageTakenBack, MobileError> {
        let there = || {
            let state = self.state();
            let write = state.corrections.write(id).cloned();
            write.ok_or_else(|| MobileError::new("this message was sent already"))
        };
        let write = there()?;
        let turn = self.turn(&write.key, &write.of);
        let going = tokio::time::timeout(GOING, turn.taken.lock()).await;
        // What went meanwhile is known now.
        let write = there()?;
        if write.tried || going.is_err() {
            return Err(MobileError::new(format!(
                "Not taken back: it was sent to {}, which may have it",
                write.machine
            )));
        }
        let said = self.reclaim(id, false).await;
        let said = said.map_err(|why| MobileError::new(format!("Not taken back: {why}")))?;
        let mut state = self.state();
        let attached = state.corrections.attached(&write);
        let taken = state.corrections.take_out(id)?;
        state.show_kept();
        drop(state);
        self.note(Note::Changed);
        // What waited behind it goes.
        turn.wake.notify_waiters();
        let taken = taken.ok_or_else(|| MobileError::new("this message was sent already"))?;
        Ok(taken_back(&taken.params, &attached, said))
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

    /// The picture `at` of the message `message`, which waits.
    pub async fn waiting_picture(&self, message: u64, at: u32) -> Result<Vec<u8>, MobileError> {
        let inner = self.inner.clone();
        let read = crate::documents::away(move || {
            let state = inner.state();
            let write = state.corrections.write(message)?;
            let attached = state.corrections.attached(write);
            Some(data(&attached["images"][at as usize]))
        });
        let gone = || MobileError::new("this message was sent already");
        self.inner
            .on(async move { read.await?.ok_or_else(gone) })
            .await
    }
}
