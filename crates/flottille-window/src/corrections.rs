//! What the user corrects of the documents, until its machine has it (`docs/documents.md`, "In the
//! window"). It is the window's, not a page's: a document closed, a page left or a save that fails
//! loses nothing of it. It is sent once the user pauses, one at a time for a document, each
//! written from the text its machine had, then the passages chosen in turn; again, later and later,
//! while nothing answers; and as the window closes, which waits for it a moment. What no machine
//! takes is left in a file of the user's (`document::aside`), and said.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use flottille_core::document::{aside, merge};
use gpui_design_system::{Toast, toast};
use gpui_kit::{App, BorrowAppContext as _, Global, Task};
use serde_json::{Value, json};

use crate::actions::{Actions, Told};

/// How long the user stops writing for before it is sent.
const PAUSE: Duration = Duration::from_millis(600);
/// How long one that nothing answered waits before it is sent again, doubled each time, and at
/// most.
const AGAIN: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(30);
/// What the last window left in files, said as the next one starts.
const LEFT: &str = ".left.json";

#[derive(Default)]
struct Corrections {
    /// By document.
    left: HashMap<String, Correction>,
    /// The number of the last request.
    asked: u64,
    /// The user corrected one: they know how.
    known_how: bool,
    /// Where the words no machine takes are left; none for a window that was given no folder.
    folder: Option<PathBuf>,
}

impl Global for Corrections {}

/// Whose document it is and where it is asked.
#[derive(Clone)]
pub(crate) struct Of {
    pub document: String,
    pub title: String,
    pub asks: Actions,
    /// The machine of its session; none for this one.
    pub machine: Option<String>,
}

/// The text of a document as the user wrote it, which its machine does not have yet, and the
/// passages both wrote that they chose.
struct Correction {
    of: Of,
    /// The text its machine has, which this one is written from.
    known: String,
    text: String,
    sent: Option<Sent>,
    /// The text sent last, when nothing says whether it was taken: it goes first again, as it was,
    /// then the one written from it.
    unsure: Option<String>,
    choices: VecDeque<(u64, bool)>,
    /// The first choice was sent before, and may be made already.
    chosen_maybe: bool,
    failures: u32,
    due: Option<Task<()>>,
}

#[derive(Clone)]
enum What {
    Text(String),
    Choice(u64, bool),
}

struct Sent {
    number: u64,
    what: What,
    told: Receiver<Told>,
}

/// What became of a correction, for the page of its document. `more`: another is on its way.
pub(crate) enum Said {
    Saved {
        text: String,
        /// Its machine is off: it waits here.
        waits: bool,
        more: bool,
    },
    Chosen {
        waits: bool,
        more: bool,
    },
    /// Nothing answered, and it is sent again by itself; else its machine refused it, and it waits
    /// for another change.
    NotSaved {
        again: bool,
    },
    /// The document is no longer there.
    Gone,
}

fn with<R>(cx: &mut App, f: impl FnOnce(&mut Corrections, &mut App) -> R) -> R {
    if !cx.has_global::<Corrections>() {
        cx.set_global(Corrections::default());
    }
    cx.update_global(f)
}

/// Leaves in `folder` the words no machine takes (`Paths::corrections`).
pub(crate) fn keep_in(folder: PathBuf, cx: &mut App) {
    with(cx, |all, _| all.folder = Some(folder));
}

impl Corrections {
    fn of(&mut self, of: &Of, known: &str) -> &mut Correction {
        self.left
            .entry(of.document.clone())
            .or_insert_with(|| Correction {
                of: of.clone(),
                known: known.to_owned(),
                text: known.to_owned(),
                sent: None,
                unsure: None,
                choices: VecDeque::new(),
                chosen_maybe: false,
                failures: 0,
                due: None,
            })
    }

    /// Sends what is next of the document's, unless something of it is on its way.
    fn send(&mut self, document: &str) {
        self.asked += 1;
        if let Some(correction) = self.left.get_mut(document) {
            correction.send(self.asked);
        }
    }

    /// Leaves the words of `correction` in a file: which one, or why there is none.
    fn leave(&self, correction: &Correction) -> Result<PathBuf, String> {
        let folder = self.folder.as_ref().ok_or("this window keeps no file")?;
        let Of {
            document, title, ..
        } = &correction.of;
        let text = flottille_core::secrets::mask(&correction.text, &std::env::vars_os().collect());
        let name = format!("{document}-{}", crate::shell::now_ms());
        aside::leave(folder, title, &name, &merge::normal(&text)).map_err(|why| why.to_string())
    }
}

impl Correction {
    fn is_saved(&self) -> bool {
        self.text == self.known && self.unsure.is_none()
    }

    fn is_done(&self) -> bool {
        self.is_saved() && self.choices.is_empty()
    }

    fn send(&mut self, number: u64) {
        if self.sent.is_some() {
            return;
        }
        // What is written goes before a choice, which is of the text as it is saved.
        let what = match (&self.unsure, self.choices.front()) {
            (Some(unsure), _) => What::Text(unsure.clone()),
            (None, _) if self.text != self.known => What::Text(self.text.clone()),
            (None, Some((choice, take))) => What::Choice(*choice, *take),
            (None, None) => return,
        };
        let document = &self.of.document;
        let (method, params) = match &what {
            What::Text(text) => {
                let mut params = json!({"document": document, "text": text, "from": self.known});
                // It may be made there already: while it waits, the next is not gathered with it.
                if self.unsure.is_some() && self.of.machine.is_some() {
                    params["apart"] = json!(true);
                }
                ("document.edit", params)
            }
            What::Choice(choice, take) => (
                "document.choose",
                json!({"document": document, "choice": choice, "take": take}),
            ),
        };
        let told = self.of.asks.ask_told(method, params, document, number);
        self.sent = Some(Sent { number, what, told });
    }

    /// What its machine told of `what`: whether it answered, be it to refuse.
    fn told(&mut self, what: &What, told: &Told) -> bool {
        match (what, told) {
            (What::Text(text), Told::Done(_)) => {
                self.known = text.clone();
                self.unsure = None;
            }
            (What::Text(_), Told::Refused { .. }) => self.unsure = None,
            (What::Text(text), Told::Unknown(_)) => self.unsure = Some(text.clone()),
            (What::Choice(..), Told::Unknown(_)) => self.chosen_maybe = true,
            (What::Choice(..), _) => {
                self.choices.pop_front();
                self.chosen_maybe = false;
            }
        }
        !matches!(told, Told::Unknown(_))
    }
}

/// The user made `text` of the document, written from `known`: whether something of it is left to
/// save.
pub(crate) fn wrote(of: &Of, known: &str, text: String, cx: &mut App) -> bool {
    with(cx, |all, cx| {
        all.known_how = true;
        let correction = all.of(of, known);
        correction.text = text;
        if correction.sent.is_some() {
            return true;
        }
        // Written, then taken back: there is nothing to save.
        if correction.is_done() {
            all.left.remove(&of.document);
            return false;
        }
        correction.due = Some(after(PAUSE, &of.document, cx));
        true
    })
}

/// Chooses a passage of the document, once what is written of it is saved and the choices before
/// are made.
pub(crate) fn choose(of: &Of, known: &str, choice: u64, take: bool, cx: &mut App) {
    with(cx, |all, _| {
        all.of(of, known).choices.push_back((choice, take));
        all.send(&of.document);
    });
}

/// Whether the user corrected a document since the window opened: how is no longer said.
pub(crate) fn known_how(cx: &App) -> bool {
    let all = cx.try_global::<Corrections>();
    all.is_some_and(|all| all.known_how)
}

/// The text its machine has of the document and what the user made of it, while that is not saved
/// or a passage they chose is not settled.
pub(crate) fn pending(document: &str, cx: &App) -> Option<(String, String)> {
    let correction = cx.try_global::<Corrections>()?.left.get(document)?;
    Some((correction.known.clone(), correction.text.clone()))
}

/// The machines whose documents have something left to save.
pub(crate) fn machines(cx: &App) -> Vec<String> {
    let all = cx.try_global::<Corrections>().into_iter();
    all.flat_map(|all| all.left.values())
        .filter_map(|correction| correction.of.machine.clone())
        .collect()
}

/// The document is removed: what the user wrote of it and is not saved is left in a file.
pub(crate) fn removed(document: &str, cx: &mut App) {
    if let Some(correction) = with(cx, |all, _| all.left.remove(document)) {
        set_aside(&correction, "was removed", cx);
    }
}

/// `machine` is no longer one of the user's, and its documents with it.
pub(crate) fn machine_left(machine: &str, cx: &mut App) {
    let gone: Vec<Correction> = with(cx, |all, _| {
        let gone = |_: &String, one: &mut Correction| one.of.machine.as_deref() == Some(machine);
        all.left.extract_if(gone).map(|(_, one)| one).collect()
    });
    for correction in gone {
        let why = format!("went with {machine}, no longer one of your machines");
        set_aside(&correction, &why, cx);
    }
}

/// Leaves the words of a document that is no longer there in a file, and says it.
fn set_aside(correction: &Correction, why: &str, cx: &mut App) {
    if correction.text == correction.known {
        return;
    }
    let left = with(cx, |all, _| all.leave(correction));
    let title = &correction.of.title;
    let said = match left {
        // Until it is dismissed: it says where the words are.
        Ok(file) => Toast::failure(format!("“{title}” {why}"))
            .detail(format!("What you wrote in it is in {}.", shown(&file))),
        Err(error) => Toast::failure(format!("“{title}” {why}"))
            .detail(format!("What you wrote in it could not be kept: {error}")),
    };
    toast(said, cx);
}

/// A path, from the user's home when it is there.
fn shown(file: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.as_ref().and_then(|home| file.strip_prefix(home).ok()) {
        Some(inside) => format!("~/{}", inside.display()),
        None => file.display().to_string(),
    }
}

fn after(wait: Duration, document: &str, cx: &mut App) -> Task<()> {
    let document = document.to_owned();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        cx.update(|cx| with(cx, |all, _| all.send(&document)));
    })
}

/// Its machine told what became of the request `number` of the document.
pub(crate) fn told(document: &str, number: u64, told: Told, cx: &mut App) -> Option<Said> {
    let mut toasts = Vec::new();
    let mut gone = None;
    let said = with(cx, |all, cx| {
        let correction = all.left.get_mut(document)?;
        let sent = correction.sent.take_if(|sent| sent.number == number)?;
        let maybe = correction.chosen_maybe;
        if !correction.told(&sent.what, &told) {
            let Told::Unknown(why) = told else {
                return None;
            };
            let wait = AGAIN * 2u32.pow(correction.failures.min(4));
            correction.failures += 1;
            correction.due = Some(after(wait.min(LONGEST), document, cx));
            // Said once, however many times it is tried.
            if correction.failures == 1 {
                toasts.push(
                    Toast::failure("Your correction is not saved yet")
                        .detail(format!("{why}. It is kept here and tried again.")),
                );
            }
            return Some(Said::NotSaved { again: true });
        }
        correction.failures = 0;
        let waits = match &told {
            Told::Done(answer) => {
                toasts.extend(notices(answer));
                answer["waits"].is_string()
            }
            _ => false,
        };
        match (&sent.what, told) {
            (What::Text(_), Told::Refused { code, .. }) if code == "not-found" => {
                gone = all.left.remove(document);
                return Some(Said::Gone);
            }
            (What::Text(text), Told::Refused { why, .. }) => {
                // Said already of the same words: what they wrote since is another try.
                if *text != correction.text {
                    let (text, more) = (correction.known.clone(), !correction.is_done());
                    match more {
                        true => all.send(document),
                        false => drop(all.left.remove(document)),
                    }
                    return Some(Said::Saved { text, waits, more });
                }
                toasts.push(
                    Toast::failure("Your correction is not saved")
                        .detail(format!("{why}. It is kept here until you change it.")),
                );
                return Some(Said::NotSaved { again: false });
            }
            (What::Choice(..), Told::Refused { code, why }) => {
                // Sent twice, the first may have been taken: there is nothing to choose any more.
                if !(maybe && code == "not-found") {
                    toasts.push(Toast::failure("Not chosen").detail(why));
                }
            }
            _ => {}
        }
        let more = !correction.is_done();
        match more {
            true => all.send(document),
            false => drop(all.left.remove(document)),
        }
        Some(match sent.what {
            What::Text(text) => Said::Saved { text, waits, more },
            What::Choice(..) => Said::Chosen { waits, more },
        })
    });
    if let Some(gone) = gone {
        set_aside(&gone, "was removed", cx);
    }
    for said in toasts {
        toast(said, cx);
    }
    said
}

/// What the answer of a correction has to say besides.
fn notices(answer: &Value) -> Vec<Toast> {
    let mut said = Vec::new();
    if answer["masked"] == true {
        said.push(
            Toast::notice("What looked like a secret was masked")
                .detail("The text keeps the mask."),
        );
    }
    if let Some(over) = answer["over"].as_str() {
        said.push(
            Toast::notice("This document is long")
                .detail(format!("With what you both wrote, it {over}.")),
        );
    }
    said
}

/// The window closes: what is not saved yet is sent, and waited for `wait` at most. The words not
/// known to be taken by then are left in a file, which the next window says; a passage not chosen
/// is still to choose.
pub(crate) fn finish(wait: Duration, cx: &mut App) {
    let until = Instant::now() + wait;
    with(cx, |all, _| {
        let Corrections { left, asked, .. } = all;
        for correction in left.values_mut() {
            loop {
                *asked += 1;
                correction.send(*asked);
                let Some(sent) = correction.sent.take() else {
                    break;
                };
                let told = sent
                    .told
                    .recv_timeout(until.saturating_duration_since(Instant::now()))
                    .unwrap_or_else(|_| Told::Unknown("the window closed".into()));
                let answered = correction.told(&sent.what, &told);
                let refused = matches!((&sent.what, &told), (What::Text(text), Told::Refused { .. })
                    if *text == correction.text);
                if !answered || refused {
                    break;
                }
            }
        }
        let mut said = Vec::new();
        for correction in all.left.values() {
            // Words undone since are none to keep.
            if correction.text == correction.known {
                continue;
            }
            match all.leave(correction) {
                Ok(file) => said.push(json!({"title": correction.of.title, "file": file})),
                Err(why) => eprintln!("flottille: a correction could not be left in a file: {why}"),
            }
        }
        if let Some(folder) = all.folder.as_ref().filter(|_| !said.is_empty()) {
            // One the window before left and none said is said with them.
            let mut all_said = left_before(folder);
            all_said.extend(said);
            if let Err(why) = std::fs::write(folder.join(LEFT), Value::from(all_said).to_string()) {
                eprintln!("flottille: what is left in a file cannot be said: {why}");
            }
        }
    });
}

fn left_before(folder: &std::path::Path) -> Vec<Value> {
    let read = std::fs::read(folder.join(LEFT)).ok();
    let read = read.and_then(|read| serde_json::from_slice(&read).ok());
    read.unwrap_or_default()
}

/// Says the words the last window could not save, and where they are.
pub(crate) fn say_left(cx: &mut App) {
    let Some(folder) = with(cx, |all, _| all.folder.clone()) else {
        return;
    };
    for left in left_before(&folder) {
        let title = left["title"].as_str().unwrap_or_default();
        let file = PathBuf::from(left["file"].as_str().unwrap_or_default());
        toast(
            Toast::failure(format!("Your last words in “{title}” were not saved"))
                .detail(format!("They are in {}.", shown(&file))),
            cx,
        );
    }
    std::fs::remove_file(folder.join(LEFT)).ok();
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;

    use futures::channel::mpsc::{UnboundedReceiver, unbounded};
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::actions::Outcome;
    use crate::link::{Connect, Update};

    /// Actions on a daemon that answers every request with `error`, and what they say.
    fn refusing(error: &'static str) -> (Actions, UnboundedReceiver<Update>) {
        let connect: Connect = Arc::new(move || {
            let (window, daemon) = UnixStream::pair()?;
            std::thread::spawn(move || {
                let mut to = daemon.try_clone().unwrap();
                for line in BufReader::new(daemon).lines().map_while(Result::ok) {
                    let request: Value = serde_json::from_str(&line).unwrap();
                    let said = json!({"id": request["id"],
                        "error": {"code": error, "message": "there is no document d"}});
                    if writeln!(to, "{said}").is_err() {
                        return;
                    }
                }
            });
            Ok(window)
        });
        let (updates, said) = unbounded();
        (Actions::spawn(connect, updates), said)
    }

    fn of(asks: Actions, machine: Option<&str>) -> Of {
        Of {
            document: "d".into(),
            title: "The week".into(),
            asks,
            machine: machine.map(str::to_owned),
        }
    }

    fn answer(said: &mut UnboundedReceiver<Update>) -> (u64, Told) {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            if let Ok(Update::Done(Outcome::Corrected { number, told, .. })) = said.try_recv() {
                return (number, told);
            }
            assert!(Instant::now() < until, "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn files(folder: &std::path::Path) -> Vec<String> {
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        files
            .map(|file| std::fs::read_to_string(file.path()).unwrap())
            .collect()
    }

    #[gpui_kit::test]
    fn a_correction_of_a_document_no_longer_there_is_left_in_a_file_and_tried_no_more(
        cx: &mut TestAppContext,
    ) {
        let folder = tempfile::tempdir().unwrap();
        let (asks, mut said) = refusing("not-found");
        cx.update(|cx| {
            keep_in(folder.path().join("corrections"), cx);
            assert!(wrote(&of(asks, None), "One.\n", "One, mine.\n".into(), cx));
        });
        cx.executor().advance_clock(PAUSE);
        cx.run_until_parked();

        let (number, answer) = answer(&mut said);
        let became = cx.update(|cx| told("d", number, answer, cx));

        assert!(matches!(became, Some(Said::Gone)));
        assert_eq!(files(&folder.path().join("corrections")), ["One, mine.\n"]);
        assert!(cx.update(|cx| pending("d", cx).is_none()));
    }

    #[gpui_kit::test]
    fn a_correction_whose_machine_left_is_left_in_a_file(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let (asks, _said) = refusing("unavailable");
        cx.update(|cx| {
            keep_in(folder.path().join("corrections"), cx);
            let of = of(asks, Some("server"));
            wrote(&of, "One.\n", "One, mine.\n".into(), cx);
        });
        // Its answer never comes to this window.
        cx.executor().advance_clock(PAUSE);
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| machines(cx)), ["server"]);

        cx.update(|cx| machine_left("server", cx));

        assert_eq!(files(&folder.path().join("corrections")), ["One, mine.\n"]);
        assert!(cx.update(|cx| machines(cx).is_empty()));
    }

    #[gpui_kit::test]
    fn a_correction_refused_waits_for_another_change(cx: &mut TestAppContext) {
        let (asks, mut said) = refusing("refused");
        cx.update(|cx| {
            wrote(&of(asks, None), "One.\n", "One, mine.\n".into(), cx);
        });
        cx.executor().advance_clock(PAUSE);
        cx.run_until_parked();
        let (number, answer) = answer(&mut said);
        let became = cx.update(|cx| told("d", number, answer, cx));
        assert!(matches!(became, Some(Said::NotSaved { again: false })));

        cx.executor().advance_clock(LONGEST * 2);
        cx.run_until_parked();
        assert!(said.try_recv().is_err(), "it is not sent again by itself");
        let kept = cx.update(|cx| pending("d", cx));
        assert_eq!(kept.unwrap().1, "One, mine.\n");
    }
}
