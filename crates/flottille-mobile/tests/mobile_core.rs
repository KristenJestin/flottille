//! The mobile core against a hub and a runner on loopback (`docs/remote.md`, "The Android app"):
//! the hub served in this process from a temporary state folder, the runner `server` paired on it,
//! and the runner `server`'s endpoint, which stands for its daemon: it takes the phone's client
//! link as a daemon does (the peer a member's machine), checks each request as a daemon does
//! (`Requests::check`: a member, its signature, its time, its nonce, its role) and answers it,
//! `events.watch` with its stored events after the number asked, then the new ones. The phone is a
//! `Core` over a temporary folder, its device key sealed by a test sealer, paired from the code of
//! the hub's pair mode (#1146).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use base64::Engine;
use flottille_hub::{Hub, Served, SystemClock};
use flottille_link::{
    Accepted, Action, Change, Colour, Device, DeviceKey, Endpoint, Hello, HubKey, Icon, Keyring,
    KeyringError, Link, MachineKey, Members, Message, PairCode, Proposed, PublicKey, Pushed,
    Requests, Role, Tls, ToDevice, arrive,
};
use flottille_mobile::{
    AttachedFile, Batch, BotChanges, Core, DocumentAgainst, LimitAct, LimitBarSaid, LimitWaiter,
    LimitsSaid, Listener, MobileError, Moment, Offsets, Picture, Quote, Reply, Sealer, ViewState,
    hub_card, limit_bar_said, limits_said, listen_said,
};
use serde_json::{Value, json};
use zeroize::Zeroizing;

/// A keyring that holds one device key, made from a fixed seed.
struct Seeded([u8; 32]);

impl Keyring for Seeded {
    fn read(
        &self,
        _attributes: &[(&str, &str)],
    ) -> Result<Option<Zeroizing<Vec<u8>>>, KeyringError> {
        Ok(Some(Zeroizing::new(self.0.to_vec())))
    }

    fn store(
        &self,
        _label: &str,
        _attributes: &[(&str, &str)],
        _secret: &[u8],
    ) -> Result<(), KeyringError> {
        unreachable!("the key is there")
    }
}

fn device_key(n: u8) -> DeviceKey {
    DeviceKey::load_or_make(&Seeded([n; 32]), Path::new("/nonexistent")).unwrap()
}

fn hello() -> Hello {
    Hello::ours(env!("CARGO_PKG_VERSION"))
}

/// What the app's Keystore does, played: the bytes turned and marked, so that a file holding the
/// key in clear is seen.
struct TestSealer;

const MARK: &[u8] = b"sealed:";

impl Sealer for TestSealer {
    fn seal(&self, plain: Vec<u8>) -> Result<Vec<u8>, MobileError> {
        let mut sealed = MARK.to_vec();
        sealed.extend(plain.iter().map(|byte| byte ^ 0x5a));
        Ok(sealed)
    }

    fn open(&self, sealed: Vec<u8>) -> Result<Vec<u8>, MobileError> {
        let Some(body) = sealed.strip_prefix(MARK) else {
            return Err(MobileError::Refused {
                why: "not sealed here".to_owned(),
            });
        };
        Ok(body.iter().map(|byte| byte ^ 0x5a).collect())
    }
}

/// The batches the app's `Flow` would take.
#[derive(Default)]
struct Taken(Mutex<Vec<Batch>>);

impl Listener for Taken {
    fn batch(&self, batch: Batch) {
        self.0.lock().unwrap().push(batch);
    }
}

impl Taken {
    fn batches(&self) -> Vec<Batch> {
        self.0.lock().unwrap().clone()
    }

    /// The texts of the events of every batch, in order.
    fn texts(&self) -> Vec<String> {
        self.batches()
            .iter()
            .flat_map(|batch| batch.events.iter())
            .map(|event| {
                serde_json::from_str::<Value>(&event.data).unwrap()["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }

    /// Until `holds` says yes of the texts, within 10 s.
    async fn until(&self, what: &str, holds: impl Fn(&[String]) -> bool) {
        for _ in 0..500 {
            if holds(&self.texts()) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{what} within 10 s: the texts are {:?}", self.texts());
    }

    /// The events of every batch, in order: `(seq, name)`.
    fn events(&self) -> Vec<(u64, String)> {
        self.batches()
            .iter()
            .flat_map(|batch| batch.events.iter())
            .map(|event| (event.seq, event.name.clone()))
            .collect()
    }
}

/// Waits until the core's view says yes, within 10 s.
async fn until(core: &Core, what: &str, holds: impl Fn(&ViewState) -> bool) -> ViewState {
    for _ in 0..500 {
        let view = core.view();
        if holds(&view) {
            return view;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{what} within 10 s: the view is {:#?}", core.view());
}

/// A request the runner took, and what its check said.
type Took = (Value, Result<Accepted, String>);

/// What became of what was left with a machine.
#[derive(Clone, Copy, PartialEq)]
enum Left {
    Kept,
    Sent,
    Back,
}

/// The code and the sentence of a daemon's refusal.
type Refusal = (String, String);

/// The runner `server`: its endpoint, its daemon's events, and every request it took.
#[derive(Clone)]
struct Runner {
    members: Arc<Mutex<Option<Members>>>,
    events: Arc<Mutex<Vec<Value>>>,
    emitted: tokio::sync::broadcast::Sender<Value>,
    taken: Arc<Mutex<Vec<Took>>>,
    answers: Arc<Mutex<HashMap<String, Value>>>,
    /// The agent whose `agent.show` is answered page by page, as its daemon does, and how many
    /// events a page holds.
    paged: Arc<Mutex<Option<(Value, usize)>>>,
    /// It answers a write it took already, and keeps those for a machine that is off (`kept_by` of
    /// the daemon's `link.rs`); one of before refuses both.
    keeps: Arc<std::sync::atomic::AtomicBool>,
    /// What the user wrote that it served, by the number of the request, and how it refused it.
    served: Arc<Mutex<HashMap<String, Option<Refusal>>>>,
    /// What was left with it for another machine, by the number of its request, and whether it was
    /// sent there, or taken back (`left_writes` and the outbox of the daemon).
    left: Arc<Mutex<HashMap<String, (Value, Left)>>>,
    /// The methods it takes and does not answer: the answer is lost on the way.
    lost: Arc<Mutex<Vec<String>>>,
    /// The methods it refuses, with the code and the sentence it says: a daemon's own refusal.
    refusals: Arc<Mutex<HashMap<String, Refusal>>>,
    /// The message, by its words, that it cannot take now, and why.
    busy: Arc<Mutex<Option<(String, String)>>>,
    /// The method it takes and does not answer, for as long as the link holds.
    silent: Arc<Mutex<Option<String>>>,
    links: Arc<Mutex<Vec<Link>>>,
    requests: Arc<Mutex<Requests>>,
    /// The watches subscribed, which no new event can miss from then on.
    watching: Arc<AtomicUsize>,
    /// The phone's links that ended.
    ended: Arc<AtomicUsize>,
    /// Where a tunnel's connections go on this machine: a fake server standing for the run's port.
    tunnel_target: Arc<Mutex<Option<SocketAddr>>>,
    /// Says `closed` with the reason to every tunnel it serves: the run ended.
    tunnel_ends: tokio::sync::broadcast::Sender<String>,
    /// The `tunnel.open` streams the phone dropped (it closed the tunnel).
    tunnel_gone: Arc<AtomicUsize>,
    /// The connections of a tunnel it took.
    tunnel_connections: Arc<AtomicUsize>,
    /// The tunnels it opened: each is `t<n>`.
    tunnels_opened: Arc<AtomicUsize>,
    /// How long it takes to answer `tunnel.open`: a machine that is slow to say yes.
    tunnel_delay: Arc<Mutex<Duration>>,
    /// What it says first on a link: another protocol than the phone's makes it a runner that needs
    /// an update.
    hello: Hello,
    name: String,
    /// Its endpoint's key: the machine the phone dials.
    machine: PublicKey,
    /// What asks its session to the hub: what tells the phones a notice, as its daemon does.
    asker: Arc<Mutex<Option<flottille_link::Asker>>>,
}

impl Runner {
    fn new(name: &str, machine: PublicKey) -> Runner {
        let mut answers = HashMap::new();
        answers.insert("agent.list".to_owned(), json!({"agents": []}));
        answers.insert("approval.list".to_owned(), json!({"requests": []}));
        Runner {
            members: Arc::default(),
            events: Arc::default(),
            emitted: tokio::sync::broadcast::channel(4096).0,
            taken: Arc::default(),
            answers: Arc::new(Mutex::new(answers)),
            paged: Arc::default(),
            keeps: Arc::default(),
            served: Arc::default(),
            left: Arc::default(),
            lost: Arc::default(),
            refusals: Arc::default(),
            busy: Arc::default(),
            silent: Arc::default(),
            links: Arc::default(),
            requests: Arc::new(Mutex::new(Requests::new(SystemTime::now()))),
            watching: Arc::default(),
            ended: Arc::default(),
            tunnel_target: Arc::default(),
            tunnel_ends: tokio::sync::broadcast::channel(8).0,
            tunnel_gone: Arc::default(),
            tunnel_connections: Arc::default(),
            tunnels_opened: Arc::default(),
            tunnel_delay: Arc::default(),
            hello: hello(),
            name: name.to_owned(),
            machine,
            asker: Arc::default(),
        }
    }

    /// Tells the user's phones `notice` through the hub, as its daemon does
    /// (`crates/flottille/src/phone.rs`).
    async fn notify(&self, notice: Value) {
        let asker = self
            .asker
            .lock()
            .unwrap()
            .clone()
            .expect("its session to the hub");
        asker
            .ask(flottille_link::Ask::Notify {
                notice: serde_json::from_value(notice).unwrap(),
            })
            .await
            .unwrap();
    }

    /// An event of its daemon's, numbered after the last.
    fn emit(&self, name: &str, data: Value) -> u64 {
        let mut events = self.events.lock().unwrap();
        let seq = events.len() as u64 + 1;
        let event = json!({
            "seq": seq,
            "at": SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as u64,
            "name": name,
            "data": data,
        });
        events.push(event.clone());
        let _ = self.emitted.send(event);
        seq
    }

    fn answer(&self, method: &str, result: Value) {
        self.answers
            .lock()
            .unwrap()
            .insert(method.to_owned(), result);
    }

    /// From now on it refuses `method` with `why`, as its daemon would.
    fn refuse(&self, method: &str, why: &str) {
        self.refuse_as(method, "refused", why);
    }

    /// As [`Runner::refuse`], with the code of the daemon's error (`not-found`, `refused`).
    fn refuse_as(&self, method: &str, code: &str, why: &str) {
        self.refusals
            .lock()
            .unwrap()
            .insert(method.to_owned(), (code.to_owned(), why.to_owned()));
    }

    /// How it refuses what `request` asks, if it does.
    fn refusal(&self, request: &Value) -> Option<Refusal> {
        let method = request["signed"]["method"].as_str().unwrap();
        let params = request["signed"]["params"].as_str().unwrap_or_default();
        if let Some((words, why)) = &*self.busy.lock().unwrap()
            && params.contains(words)
        {
            return Some(("unavailable".to_owned(), why.clone()));
        }
        self.refusals.lock().unwrap().get(method).cloned()
    }

    /// Serves what the user wrote once, and says each time how it was refused then.
    fn serve_write(&self, request: &Value) -> Option<Refusal> {
        let nonce = request["signed"]["nonce"].as_str().unwrap().to_owned();
        let mut served = self.served.lock().unwrap();
        served
            .entry(nonce)
            .or_insert_with(|| self.refusal(request))
            .clone()
    }

    /// Keeps `request` for the machine it is for, unless it was taken back.
    fn keep_left(&self, request: &Value) -> Result<Value, Refusal> {
        let nonce = request["signed"]["nonce"].as_str().unwrap().to_owned();
        let mut left = self.left.lock().unwrap();
        let kept = left.entry(nonce).or_insert((request.clone(), Left::Kept));
        match kept.1 {
            Left::Back => Err(("unavailable".to_owned(), "it was taken back".to_owned())),
            _ => Ok(json!({"waits": "it is off"})),
        }
    }

    /// `remote.take_back`, as its daemon answers it.
    fn take_back(&self, params: &Value) -> Value {
        assert!(params["machine"].is_string());
        let nonce = params["nonce"].as_str().unwrap().to_owned();
        let mut left = self.left.lock().unwrap();
        let kept = left.entry(nonce).or_insert((Value::Null, Left::Back));
        if kept.1 == Left::Kept {
            kept.1 = Left::Back;
        }
        json!({"taken_back": kept.1 == Left::Back})
    }

    /// Brings `other`, which is back, what was left here for it: it reads it.
    fn delivers(&self, other: &Runner) {
        for (request, left) in self.left.lock().unwrap().values_mut() {
            if *left == Left::Kept && request["machine"] == other.name.as_str() {
                *left = Left::Sent;
                let refused = Err("brought by another machine".to_owned());
                other.taken.lock().unwrap().push((request.clone(), refused));
            }
        }
    }

    /// What its daemon gives of the session `agent` as `agent.show`: the events it emitted of it
    /// (the last `last` ones when that is given), whether older ones remain, and the agent.
    fn show(&self, agent: Value, last: Option<usize>) {
        let all: Vec<Value> = self
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| event["data"]["agent"] == agent["id"])
            .cloned()
            .collect();
        let from = last.map_or(0, |last| all.len().saturating_sub(last));
        self.answer(
            "agent.show",
            json!({"agent": agent, "events": all[from..], "more": from > 0}),
        );
    }

    /// What its daemon gives of a page of `agent`, `size` events before the one asked.
    fn page(&self, agent: &Value, size: usize, before: u64) -> Value {
        let events = self.events.lock().unwrap();
        let all: Vec<&Value> = events
            .iter()
            .filter(|event| event["data"]["agent"] == agent["id"])
            .filter(|event| event["seq"].as_u64().unwrap() < before)
            .collect();
        let from = all.len().saturating_sub(size);
        json!({"agent": agent, "events": all[from..], "more": from > 0})
    }

    /// The requests it took of `method`.
    fn taken(&self, method: &str) -> Vec<Took> {
        self.taken
            .lock()
            .unwrap()
            .iter()
            .filter(|(request, _)| request["signed"]["method"] == method)
            .cloned()
            .collect()
    }

    /// Once the phone's watch is subscribed: one more than the `before` already were.
    async fn watched_after(&self, before: usize) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while self.watching.load(Ordering::SeqCst) <= before {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the phone watches within 10 s");
    }

    async fn watched(&self) {
        self.watched_after(0).await;
    }

    /// Ends every client link it holds.
    fn cut(&self) {
        for link in self.links.lock().unwrap().drain(..) {
            link.close("cut by the test");
        }
    }

    /// Takes the phone's links, as a daemon does: a member's machine only.
    async fn serve(self, endpoint: Endpoint) {
        while let Some(accepting) = endpoint.accept().await {
            let runner = self.clone();
            tokio::spawn(async move {
                // The list that declares the phone's machine may reach the runner a moment after
                // the phone.
                let mut known = false;
                for _ in 0..100 {
                    let members = runner.members.lock().unwrap().clone();
                    if members
                        .is_some_and(|members| members.by_machine(&accepting.peer()).is_some())
                    {
                        known = true;
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                if !known {
                    accepting.refuse("refused: this machine's key is not one of the user's");
                    return;
                }
                let Ok(link) = accepting.handshake(&runner.hello, "phone").await else {
                    return;
                };
                runner.links.lock().unwrap().push(link.clone());
                runner.serve_link(link).await;
                runner.ended.fetch_add(1, Ordering::SeqCst);
            });
        }
    }

    async fn serve_link(&self, link: Link) {
        while let Some(received) = link.next().await {
            // A tunnel's connection: raw bytes to the fake server that stands for the run's port.
            let received = match received.take_tunnel() {
                Ok((_id, stream)) => {
                    self.tunnel_connections.fetch_add(1, Ordering::SeqCst);
                    let target = *self.tunnel_target.lock().unwrap();
                    tokio::spawn(async move {
                        let Some(target) = target else { return };
                        let Ok(mut tcp) = tokio::net::TcpStream::connect(target).await else {
                            return;
                        };
                        let mut stream = stream;
                        let _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream).await;
                    });
                    continue;
                }
                Err(received) => *received,
            };
            let Message::Client(request) = received.message().clone() else {
                received.answer(Err(
                    "a machine's message is not taken on a client link".into()
                ));
                continue;
            };
            let members = self.members.lock().unwrap().clone().unwrap();
            let checked = self
                .requests
                .lock()
                .unwrap()
                .check(
                    &request.to_string(),
                    &self.name,
                    &members,
                    SystemTime::now(),
                )
                .map_err(|error| error.to_string());
            self.taken
                .lock()
                .unwrap()
                .push((request.clone(), checked.clone()));
            let runner = self.clone();
            tokio::spawn(async move {
                let mut stream = received.stream();
                let line = |value: Value| serde_json::to_vec(&value).unwrap();
                let accepted = match checked {
                    Ok(accepted) => accepted,
                    Err(why) => {
                        let id = request["id"].clone();
                        let writes = request["signed"]["method"]
                            .as_str()
                            .is_some_and(|method| flottille_link::KEPT_WRITES.contains(&method));
                        let kept = writes && runner.keeps.load(Ordering::SeqCst);
                        let method = request["signed"]["method"].as_str().unwrap_or_default();
                        let other = request["machine"] != runner.name.as_str();
                        if kept
                            && other
                            && runner
                                .lost
                                .lock()
                                .unwrap()
                                .iter()
                                .any(|lost| lost == method)
                        {
                            let _ = runner.keep_left(&request);
                            stream.end().await;
                            return;
                        }
                        let error = |(code, why): (String, String)| json!({"id": id, "error": {"code": code, "message": why}});
                        // A message is known by its delivery alone.
                        let message = request["signed"]["method"] == "agent.send"
                            || request["signed"]["method"] == "bot.send";
                        let refused = match request["machine"] == runner.name.as_str() {
                            true if kept && !message => runner
                                .serve_write(&request)
                                .map_or_else(|| json!({"id": id, "result": {"mark": 3}}), error),
                            // One that has nothing of what it is about refuses it.
                            false if kept => runner
                                .refusal(&request)
                                .map_or_else(|| runner.keep_left(&request), Err)
                                .map_or_else(error, |kept| json!({"id": id, "result": kept})),
                            _ => error(("refused".to_owned(), why)),
                        };
                        stream.send(&line(refused)).await;
                        stream.end().await;
                        return;
                    }
                };
                let silent = runner.silent.lock().unwrap().clone();
                if silent.as_deref() == Some(accepted.method.as_str()) {
                    stream.gone().await;
                    return;
                }
                if accepted.method != "events.watch" {
                    if flottille_link::KEPT_WRITES.contains(&accepted.method.as_str()) {
                        runner.serve_write(&request);
                    }
                    if runner.lost.lock().unwrap().contains(&accepted.method) {
                        stream.end().await;
                        return;
                    }
                    let refusal = runner.refusal(&request);
                    if let Some((code, why)) = refusal {
                        let refused =
                            json!({"id": accepted.id, "error": {"code": code, "message": why}});
                        stream.send(&line(refused)).await;
                        stream.end().await;
                        return;
                    }
                    if accepted.method == "remote.take_back" {
                        let result = runner.take_back(&accepted.params);
                        stream
                            .send(&line(json!({"id": accepted.id, "result": result})))
                            .await;
                        stream.end().await;
                        return;
                    }
                    // A version of a document has an answer of its own (`document.show@2`).
                    let of = format!("{}@{}", accepted.method, accepted.params["version"]);
                    let answers = runner.answers.lock().unwrap().clone();
                    let result = answers
                        .get(&of)
                        .or_else(|| answers.get(&accepted.method))
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    // A list of several pages, each asked for by its number, or one of a runner of
                    // a version before the pages, which knows no `cursor`.
                    let cursor = accepted.params["cursor"].as_str();
                    if result["released"] == true && cursor.is_some() {
                        let refused = json!({"id": accepted.id, "error": {"code": "invalid-params",
                            "message": "unknown field `cursor`, expected `project`"}});
                        stream.send(&line(refused)).await;
                        stream.end().await;
                        return;
                    }
                    let page = cursor
                        .and_then(|cursor| cursor.parse::<usize>().ok())
                        .unwrap_or(0);
                    let result = match result["pages"].as_array() {
                        Some(pages) => pages[page].clone(),
                        None => result,
                    };
                    if let Some(why) = result["refused"].as_str() {
                        let refused = json!({"id": accepted.id,
                            "error": {"code": "unavailable", "message": why}});
                        stream.send(&line(refused)).await;
                        stream.end().await;
                        return;
                    }
                    let paged = runner.paged.lock().unwrap().clone();
                    let result = match paged.filter(|_| accepted.method == "agent.show") {
                        Some((agent, size)) => {
                            let before = accepted.params["before"].as_u64().unwrap_or(u64::MAX);
                            runner.page(&agent, size, before)
                        }
                        None => result,
                    };
                    if accepted.method == "tunnel.open" {
                        // As the daemon does: the answer, then the stream stays open until the
                        // tunnel ends, and its last frame says why.
                        let mut ends = runner.tunnel_ends.subscribe();
                        let gone = stream.gone();
                        let delay = *runner.tunnel_delay.lock().unwrap();
                        tokio::time::sleep(delay).await;
                        let number = runner.tunnels_opened.fetch_add(1, Ordering::SeqCst) + 1;
                        let shown = json!({"tunnel": format!("t{number}"), "run": accepted.params["run"],
                            "port": accepted.params["port"].as_u64().unwrap_or(result["port"].as_u64().unwrap_or(5173))});
                        if !stream
                            .send(&line(json!({"id": accepted.id, "result": shown})))
                            .await
                        {
                            return;
                        }
                        tokio::select! {
                            reason = ends.recv() => {
                                let reason = reason.unwrap_or_default();
                                stream.send(&line(json!({"closed": reason}))).await;
                                stream.end().await;
                            }
                            _ = gone => {
                                runner.tunnel_gone.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                        return;
                    }
                    stream
                        .send(&line(json!({"id": accepted.id, "result": result})))
                        .await;
                    stream.end().await;
                    return;
                }
                // Subscribed before the stored events are read: none falls between.
                let mut emitted = runner.emitted.subscribe();
                runner.watching.fetch_add(1, Ordering::SeqCst);
                let stored = runner.events.lock().unwrap().clone();
                let last = stored.len() as u64;
                let after = accepted.params["after"].as_u64();
                let started = after.unwrap_or(last);
                if !stream
                    .send(&line(
                        json!({"id": accepted.id, "result": {"after": started}}),
                    ))
                    .await
                {
                    return;
                }
                let mut sent = started;
                if after.is_some() {
                    for event in stored.iter().skip(started as usize) {
                        if !stream.send(&line(json!({"event": event}))).await {
                            return;
                        }
                        sent = event["seq"].as_u64().unwrap();
                    }
                }
                while let Ok(event) = emitted.recv().await {
                    if event["seq"].as_u64().unwrap() <= sent {
                        continue;
                    }
                    sent = event["seq"].as_u64().unwrap();
                    if !stream.send(&line(json!({"event": event}))).await {
                        return;
                    }
                }
            });
        }
    }
}

/// A test's folders, its hub, the runner `server` paired on it, and the runner's endpoint.
struct Place {
    dir: tempfile::TempDir,
    served: Served<SystemClock>,
    runner: Runner,
}

impl Place {
    /// A hub and its runner `server`, reached through the hub.
    async fn new() -> Place {
        let dir = tempfile::tempdir().unwrap();
        let hub = Hub::open(&dir.path().join("hub"), SystemClock).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let served = flottille_hub::serve(hub, listener, None, hello()).unwrap();
        let runner = add_runner(&served, dir.path(), "server", 1).await;
        Place {
            dir,
            served,
            runner,
        }
    }

    /// Another runner paired on the hub, named `name`, its device key made from `seed`.
    async fn runner(&self, name: &str, seed: u8) -> Runner {
        add_runner(&self.served, self.dir.path(), name, seed).await
    }

    /// Another runner, which differs as `behaviour` says.
    async fn runner_as(&self, name: &str, seed: u8, behaviour: Behaviour) -> Runner {
        add_runner_as(&self.served, self.dir.path(), name, seed, behaviour).await
    }

    /// Pair mode opened on the hub, as `flottille-hub pair` opens it: the code its QR holds.
    fn pair_code(&self) -> String {
        self.pair_code_at(self.served.address())
    }

    /// The same code, naming `address` as the hub's: a proxy in front of it.
    fn pair_code_at(&self, address: SocketAddr) -> String {
        let at = url(address);
        let code = self
            .served
            .with_hub(|hub| hub.open_pairing(&at, None).unwrap().1);
        code.code().unwrap()
    }

    fn phone_folder(&self) -> String {
        self.dir.path().join("phone").to_string_lossy().into_owned()
    }

    fn phone(&self) -> Arc<Core> {
        Core::new(self.phone_folder(), Arc::new(TestSealer)).unwrap()
    }

    /// The phone paired from the QR of the hub's pair mode, as `phone`, a controller.
    async fn joined(&self, phone: &Core) {
        self.joined_by(phone, self.pair_code()).await;
    }

    async fn joined_by(&self, phone: &Core, code: String) {
        tokio::time::timeout(
            Duration::from_secs(10),
            phone.join(code, "phone".to_owned(), "controller".to_owned()),
        )
        .await
        .expect("paired within 10 s")
        .unwrap();
    }

    /// The phone joined, connected, and linked to `server`.
    async fn linked(&self) -> (Arc<Core>, Arc<Taken>) {
        let phone = self.phone();
        self.joined(&phone).await;
        let taken = Arc::new(Taken::default());
        connected(&phone, taken.clone(), &self.runner).await;
        (phone, taken)
    }
}

/// A runner paired on the hub as a computer pairs: its machine's session, then its machine
/// declared; its endpoint serving the phone's links.
async fn add_runner(served: &Served<SystemClock>, dir: &Path, name: &str, seed: u8) -> Runner {
    add_runner_as(served, dir, name, seed, Behaviour::default()).await
}

/// How a runner of a test differs from the one a phone links to.
#[derive(Default)]
struct Behaviour {
    /// Its session to the hub closed once it is paired: the phone cannot reach it.
    offline: bool,
    /// What it says first on a link, when not this build's.
    hello: Option<Hello>,
}

async fn add_runner_as(
    served: &Served<SystemClock>,
    dir: &Path,
    name: &str,
    seed: u8,
    behaviour: Behaviour,
) -> Runner {
    let server = device_key(seed);
    let machine = MachineKey::load_or_make(&dir.join(format!("machines/{name}-{seed}"))).unwrap();
    let code = served.with_hub(|hub| hub.open_pairing(&url(served.address()), None).unwrap().1);
    let mut paired = Device::pair(
        &code,
        Proposed {
            key: server.public(),
            name: name.to_owned(),
            role: Role::Runner,
            icon: Icon::Server,
            colour: Colour::of(&server.public()),
        },
        &machine,
        &hello(),
        &Tls::System,
    )
    .await
    .unwrap();
    let (mut device, _) = paired.listed().await.unwrap();
    let declared = Change::sign(
        device.list.head(),
        Action::Machine {
            key: server.public(),
            machine: machine.public(),
        },
        &server,
    )
    .claimed_by(&machine);
    device.submit(&mut paired.session, declared).await.unwrap();
    let mut session = paired.session;

    let mut runner = Runner::new(name, machine.public());
    if let Some(hello) = behaviour.hello {
        runner.hello = hello;
    }
    *runner.members.lock().unwrap() = Some(device.members().unwrap());
    if behaviour.offline {
        drop(session);
        return runner;
    }
    *runner.asker.lock().unwrap() = Some(session.asker());
    // As the daemon does: the links to this machine go through its session to the hub.
    let endpoint = Endpoint::new(&machine).unwrap();
    endpoint.through(session.relay().expect("the session's relay"));
    tokio::spawn(runner.clone().serve(endpoint));
    // From then on the runner takes every list the hub sends, as its daemon does.
    let members = runner.members.clone();
    tokio::spawn(async move {
        while let Some(pushed) = session.next().await {
            if let Pushed::List(list) = pushed
                && let Ok(checked) = device.take(list)
                // One that is off (`turned_off`) hears nothing.
                && let Some(members) = members.lock().unwrap().as_mut()
            {
                *members = checked;
            }
        }
    });
    runner
}

/// `phone` connected, `listener` taking its batches, and linked to `runner`, which it watches.
async fn connected(phone: &Core, listener: Arc<dyn Listener>, runner: &Runner) {
    let before = runner.watching.load(Ordering::SeqCst);
    tokio::time::timeout(Duration::from_secs(10), phone.connect(listener))
        .await
        .expect("connected within 10 s")
        .unwrap();
    until(phone, "the runner online", |view| {
        view.machines
            .iter()
            .any(|machine| machine.name == runner.name && machine.online)
    })
    .await;
    runner.watched_after(before).await;
}

fn url(address: SocketAddr) -> String {
    format!("http://{address}")
}
#[tokio::test(flavor = "multi_thread")]
async fn the_core_joins_through_the_hub_from_a_qr_and_links_to_the_runner() {
    let place = Place::new().await;
    let phone = place.phone();
    assert!(!phone.joined());
    place.joined(&phone).await;
    assert!(phone.joined());

    // A member of the hub's list, a controller, its endpoint declared as its machine.
    let members = place.served.with_hub(|hub| hub.members().unwrap().clone());
    let member = members
        .members()
        .iter()
        .find(|member| member.name == "phone")
        .expect("the phone in the hub's list")
        .clone();
    assert_eq!(member.role, Role::Controller);
    assert_eq!(Some(member.key.fingerprint()), phone.fingerprint());
    assert!(member.machine.is_some());

    // The device key is kept sealed by the app's key, never in clear, and no other copy of it is
    // left in the folder: neither the pending one nor a file half written.
    let sealed = std::fs::read(Path::new(&place.phone_folder()).join("device.sealed")).unwrap();
    assert!(sealed.starts_with(MARK));
    let mut files: Vec<String> = std::fs::read_dir(place.phone_folder())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(files, ["device.sealed", "endpoint", "hub.json"]);

    // Connected: present on the hub, linked to the runner, its role in the view.
    let taken = Arc::new(Taken::default());
    phone.connect(taken.clone()).await.unwrap();
    let view = until(&phone, "server online", |view| {
        view.machines
            .iter()
            .any(|machine| machine.name == "server" && machine.online)
    })
    .await;
    assert_eq!(view.role, "controller");
    assert_eq!(view.name, "phone");
    assert!(
        place
            .served
            .with_hub(|hub| hub.presence(&member.key))
            .is_some_and(|presence| presence.active)
    );
    place.runner.watched().await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while taken.batches().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("a batch within 10 s");

    // A new core over the same folder, as at the app's next start, is the same member.
    let fingerprint = phone.fingerprint();
    drop(phone);
    let again = place.phone();
    assert_eq!(again.fingerprint(), fingerprint);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_core_pins_the_hub_its_pair_code_names() {
    let place = Place::new().await;
    let phone = place.phone();
    // A code whose hub key is not the hub's: another hub answers at its address.
    let good = place.pair_code();
    let code = PairCode::from_code(&good).unwrap();
    let other = PairCode {
        hub_key: device_key(9).public(),
        ..code
    }
    .code()
    .unwrap();
    let refused = phone
        .join(other, "phone".to_owned(), "controller".to_owned())
        .await
        .unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("another key than the one this device pinned"),
        "{refused}"
    );
    assert!(!phone.joined());

    // The hub's own code, still open, pairs; the hub's key is the one the phone kept.
    phone
        .join(good, "phone".to_owned(), "controller".to_owned())
        .await
        .unwrap();
    assert!(phone.joined());
    let file = Path::new(&place.phone_folder()).join("hub.json");
    let kept: Device = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(kept.hub, place.served.with_hub(|hub| hub.key()));
    place.served.stop().await;
}

/// A hub that lies: it holds the real hub's key and, to every device that connects, welcomes it
/// and says `frames`.
async fn lying_hub(folder: &Path, frames: Vec<ToDevice>) -> SocketAddr {
    let key = HubKey::load_or_make(folder).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let key = Arc::new(key);
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let (key, frames) = (key.clone(), frames.clone());
            tokio::spawn(async move {
                let arriving = arrive(Box::new(stream), &key, &hello()).await.unwrap();
                let mut session = arriving.welcome().await.unwrap();
                for frame in &frames {
                    session.send(frame).await.unwrap();
                }
                while let Ok(asked) = session.ask().await {
                    let answer = ToDevice::Answer {
                        id: asked.id,
                        refused: None,
                    };
                    if session.send(&answer).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    address
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_change_no_member_signed_is_refused_by_the_core() {
    let place = Place::new().await;
    let phone = place.phone();
    place.joined(&phone).await;
    drop(phone);

    // The phone's hub, as it kept it, and a list one change longer that no member signed: a key
    // of no one's adds itself as a runner.
    let file = Path::new(&place.phone_folder()).join("hub.json");
    let mut kept: Device = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let before = kept.list.changes().len();
    let mut forged = kept.list.clone();
    let stranger = device_key(9);
    forged.sign(
        Action::Add {
            key: stranger.public(),
            name: "stranger".to_owned(),
            role: Role::Runner,
        },
        &stranger,
    );
    let lying = lying_hub(&place.dir.path().join("hub"), vec![ToDevice::List(forged)]).await;
    kept.url = format!("http://{lying}/");
    std::fs::write(&file, serde_json::to_vec(&kept).unwrap()).unwrap();

    let phone = place.phone();
    let taken = Arc::new(Taken::default());
    tokio::time::timeout(Duration::from_secs(10), phone.connect(taken.clone()))
        .await
        .expect("connected within 10 s")
        .unwrap();
    let view = until(&phone, "the list refused", |view| !view.said.is_empty()).await;
    assert!(
        view.said[0].contains("refused") && view.said[0].contains("neither a member nor the hub"),
        "{:?}",
        view.said
    );
    assert!(
        view.machines
            .iter()
            .all(|machine| machine.name != "stranger")
    );
    // The list kept is the one checked before.
    let after: Device = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(after.list.changes().len(), before);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn requests_are_signed_with_the_device_key() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    place
        .runner
        .answer("project.list", json!({"projects": [{"name": "app"}]}));

    let result = phone
        .request(
            "server".to_owned(),
            "project.list".to_owned(),
            "{}".to_owned(),
        )
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&result).unwrap(),
        json!({"projects": [{"name": "app"}]})
    );

    // The runner took it as the phone's: a member's signature over it, checked as a daemon checks.
    // The last: the phone's link lists the projects as it loads (#1768).
    let taken = place.runner.taken("project.list");
    let (request, checked) = taken.last().unwrap();
    let accepted = checked.as_ref().expect("the runner accepted it");
    assert_eq!(accepted.device.name, "phone");
    assert_eq!(Some(accepted.device.key.fingerprint()), phone.fingerprint());
    assert_eq!(request["machine"], "server");

    // The same request with another signature is refused: nothing but the device key signs.
    let mut forged: flottille_link::Request = serde_json::from_value(request.clone()).unwrap();
    forged.signed.nonce = flottille_link::Nonce([7; 16]);
    let members = place.runner.members.lock().unwrap().clone().unwrap();
    let refused = place
        .runner
        .requests
        .lock()
        .unwrap()
        .check(
            &serde_json::to_string(&forged).unwrap(),
            "server",
            &members,
            SystemTime::now(),
        )
        .unwrap_err();
    assert!(
        refused.to_string().contains("not signed by a member"),
        "{refused}"
    );

    // Answer and stop go the same way.
    phone
        .answer("server".to_owned(), 3, true, None)
        .await
        .unwrap();
    phone
        .stop("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();
    let approved = place.runner.taken("approval.approve");
    assert_eq!(
        approved[0].0["signed"]["params"],
        json!({"number": 3}).to_string()
    );
    assert!(approved[0].1.is_ok());
    assert!(place.runner.taken("agent.cancel")[0].1.is_ok());
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn events_resume_after_the_last_seen_on_a_new_link() {
    let place = Place::new().await;
    let (phone, taken) = place.linked().await;
    for n in 1..=3 {
        place.runner.emit(
            "agent.message",
            json!({"agent": "a1", "text": format!("{n}")}),
        );
    }
    tokio::time::timeout(Duration::from_secs(10), async {
        while taken.events().len() < 3 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("three events within 10 s");

    // The link ends; the runner's daemon goes on meanwhile.
    place.runner.cut();
    place
        .runner
        .emit("agent.message", json!({"agent": "a1", "text": "4"}));
    place
        .runner
        .emit("agent.message", json!({"agent": "a1", "text": "5"}));

    tokio::time::timeout(Duration::from_secs(10), async {
        while taken.events().len() < 5 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the two missed events within 10 s");
    let watches = place.runner.taken("events.watch");
    assert!(watches.len() >= 2, "a new link watches again");
    let resumed: Value =
        serde_json::from_str(watches[1].0["signed"]["params"].as_str().unwrap()).unwrap();
    assert_eq!(resumed["after"], 3, "resumed after the last event seen");
    // Every event once, in order.
    let seqs: Vec<u64> = taken.events().iter().map(|(seq, _)| *seq).collect();
    assert_eq!(seqs, vec![1, 2, 3, 4, 5]);
    drop(phone);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_view_state_follows_a_conversation_in_batches() {
    let place = Place::new().await;
    place.runner.answer(
        "agent.list",
        json!({"agents": [{"id": "a1", "project": "app", "title": "Fix the login", "state": "idle",
            "parent": null, "exchanged_at": 1}]}),
    );
    let (phone, taken) = place.linked().await;
    until(&phone, "the session listed", |view| {
        !view.projects.is_empty()
    })
    .await;
    phone
        .follow("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();

    place
        .runner
        .emit("agent.prompted", json!({"agent": "a1", "text": "hello"}));
    let mut reply = String::new();
    for n in 0..120 {
        let piece = format!("w{n} ");
        reply.push_str(&piece);
        place.runner.emit(
            "agent.message",
            json!({"agent": "a1", "text": piece, "message_id": "m1", "replay": false}),
        );
    }
    let number = 7;
    place.runner.emit(
        "approval.requested",
        json!({"number": number, "agent": "a1", "tool": "command", "reasons": ["it runs make"],
            "held_by": "user"}),
    );
    let asked = place.runner.emit(
        "agent.asked",
        json!({"agent": "a1", "question": "Which branch?", "to": "user"}),
    );

    let view = until(&phone, "the whole conversation", |view| {
        view.conversation.as_ref().is_some_and(|conversation| {
            conversation
                .entries
                .last()
                .is_some_and(|entry| entry.text == reply)
        }) && !view.asks.is_empty()
    })
    .await;
    let conversation = view.conversation.unwrap();
    assert_eq!(
        (conversation.machine.as_str(), conversation.agent.as_str()),
        ("server", "a1")
    );
    let kinds: Vec<(&str, &str)> = conversation
        .entries
        .iter()
        .map(|entry| (entry.kind.as_str(), entry.text.as_str()))
        .collect();
    assert_eq!(kinds, vec![("user", "hello"), ("agent", reply.as_str())]);

    // One list for every machine, by project, each session tagged with its machine.
    assert_eq!(view.projects.len(), 1);
    assert_eq!(view.projects[0].name, "app");
    let session = &view.projects[0].sessions[0];
    assert_eq!(
        (
            session.machine.as_str(),
            session.agent.as_str(),
            session.title.as_str()
        ),
        ("server", "a1", "Fix the login")
    );
    assert_eq!(session.state, "working");
    assert_eq!(view.requests.len(), 1);
    assert_eq!(view.requests[0].number, number);
    assert_eq!(view.requests[0].tool, "command");
    assert_eq!(view.asks[0].asked, asked);
    assert_eq!(view.asks[0].question, "Which branch?");
    assert_eq!(view.role, "controller");

    // In batches: 123 events, far fewer batches, each with the view as it was then.
    let batches: Vec<Batch> = taken
        .batches()
        .into_iter()
        .filter(|batch| !batch.events.is_empty())
        .collect();
    let events: usize = batches.iter().map(|batch| batch.events.len()).sum();
    assert_eq!(events, 123);
    assert!(
        batches.len() < 40,
        "{} batches for 123 events",
        batches.len()
    );
    let last = batches.last().unwrap();
    assert_eq!(last.events.last().unwrap().name, "agent.asked");
    assert_eq!(last.view.asks.len(), 1);

    // Answered and denied: they leave the view.
    place.runner.emit(
        "approval.decided",
        json!({"number": number, "agent": "a1", "decision": "deny"}),
    );
    place
        .runner
        .emit("agent.answered", json!({"agent": "a1", "asked": asked}));
    until(&phone, "nothing waits", |view| {
        view.requests.is_empty() && view.asks.is_empty()
    })
    .await;
    place.served.stop().await;
}

/// `text` from the runner's daemon, as an agent's message.
fn say(runner: &Runner, text: &str) -> u64 {
    runner.emit("agent.message", json!({"agent": "a1", "text": text}))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_removed_from_the_list_is_unlinked_at_once() {
    let place = Place::new().await;
    let (phone, taken) = place.linked().await;
    say(&place.runner, "before");
    taken
        .until("the first event", |texts| texts == ["before"])
        .await;

    // The user removes the runner: its link ends at once, nothing of it reaches the phone any
    // more, and nothing of the phone's reaches it.
    place
        .served
        .with_hub(|hub| hub.remove("server").map(drop))
        .unwrap();
    until(&phone, "the runner gone from the view", |view| {
        view.machines.is_empty()
    })
    .await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while place.runner.ended.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the removed runner's link ends within 5 s");
    say(&place.runner, "after");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(taken.texts(), ["before"]);
    let refused = phone
        .answer("server".to_owned(), 1, true, None)
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("server"), "{refused}");
    assert!(place.runner.taken("approval.approve").is_empty());
    let view = phone.view();
    assert!(view.projects.is_empty() && view.requests.is_empty() && view.asks.is_empty());
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phone_joins_again_after_it_was_removed() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let before = phone.fingerprint();
    place
        .served
        .with_hub(|hub| hub.remove("phone").map(drop))
        .unwrap();
    // The hub ends the session of a device it removed.
    until(&phone, "the hub's refusal said", |view| {
        view.hub.contains("not one of this hub's members")
    })
    .await;

    // Paired again: the key the hub admitted is the one that signs.
    place.joined(&phone).await;
    assert_ne!(phone.fingerprint(), before);
    let member = place.served.with_hub(|hub| {
        hub.members()
            .unwrap()
            .members()
            .iter()
            .find(|member| member.name == "phone")
            .cloned()
            .unwrap()
    });
    assert_eq!(Some(member.key.fingerprint()), phone.fingerprint());
    let taken = Arc::new(Taken::default());
    connected(&phone, taken, &place.runner).await;
    phone
        .request(
            "server".to_owned(),
            "project.list".to_owned(),
            "{}".to_owned(),
        )
        .await
        .unwrap();
    let (_, checked) = place.runner.taken("project.list").pop().unwrap();
    assert_eq!(
        Some(checked.unwrap().device.key.fingerprint()),
        phone.fingerprint()
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phone_joins_again_after_its_hub_was_reset() {
    let place = Place::new().await;
    let phone = place.phone();
    place.joined(&phone).await;
    let before = phone.fingerprint();
    drop(phone);

    // A hub started anew, with a runner of its own: the phone, over the same folder, pairs with it.
    let reset = Place::new().await;
    let phone = place.phone();
    reset.joined(&phone).await;
    assert_ne!(phone.fingerprint(), before);
    let taken = Arc::new(Taken::default());
    connected(&phone, taken, &reset.runner).await;
    phone
        .request(
            "server".to_owned(),
            "project.list".to_owned(),
            "{}".to_owned(),
        )
        .await
        .unwrap();
    let (_, checked) = reset.runner.taken("project.list").pop().unwrap();
    assert_eq!(
        Some(checked.unwrap().device.key.fingerprint()),
        phone.fingerprint()
    );
    // At the next start, the same member.
    let fingerprint = phone.fingerprint();
    drop(phone);
    assert_eq!(place.phone().fingerprint(), fingerprint);
    place.served.stop().await;
    reset.served.stop().await;
}

/// Another Keystore's key, as after a restore on a new phone: it opens nothing the first sealed.
struct OtherSealer;

const OTHER: &[u8] = b"other:";

impl Sealer for OtherSealer {
    fn seal(&self, plain: Vec<u8>) -> Result<Vec<u8>, MobileError> {
        let mut sealed = OTHER.to_vec();
        sealed.extend(plain.iter().map(|byte| byte ^ 0x33));
        Ok(sealed)
    }

    fn open(&self, sealed: Vec<u8>) -> Result<Vec<u8>, MobileError> {
        let Some(body) = sealed.strip_prefix(OTHER) else {
            return Err(MobileError::Refused {
                why: "the Keystore has no such key".to_owned(),
            });
        };
        Ok(body.iter().map(|byte| byte ^ 0x33).collect())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_key_that_will_not_open_at_start_leaves_the_phone_not_joined() {
    let place = Place::new().await;
    let phone = place.phone();
    place.joined(&phone).await;
    drop(phone);

    // The app starts and its Keystore cannot open the key: the phone is not joined, and says so.
    let phone = Core::new(place.phone_folder(), Arc::new(OtherSealer)).unwrap();
    assert!(!phone.joined());
    assert_eq!(phone.fingerprint(), None);
    let view = phone.view();
    assert!(
        view.said.iter().any(|said| said.contains("pair it again")),
        "{:?}",
        view.said
    );
    assert!(view.role.is_empty() && view.machines.is_empty());

    // Paired again, under another name (its old key, which nothing opens now, is still listed),
    // it is a member with a key this Keystore sealed.
    phone
        .join(
            place.pair_code(),
            "new phone".to_owned(),
            "controller".to_owned(),
        )
        .await
        .unwrap();
    assert!(phone.joined());
    let sealed = std::fs::read(Path::new(&place.phone_folder()).join("device.sealed")).unwrap();
    assert!(sealed.starts_with(OTHER));
    let taken = Arc::new(Taken::default());
    connected(&phone, taken, &place.runner).await;
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn events_of_a_new_runner_on_a_freed_name_are_all_shown() {
    let place = Place::new().await;
    let (phone, taken) = place.linked().await;
    for text in ["a1", "a2", "a3"] {
        say(&place.runner, text);
    }
    taken
        .until("the old runner's events", |texts| texts.len() == 3)
        .await;

    // The runner removed, another machine paired under its name: its events start at 1 again.
    place
        .served
        .with_hub(|hub| hub.remove("server").map(drop))
        .unwrap();
    until(&phone, "the old runner gone", |view| {
        view.machines.is_empty()
    })
    .await;
    let new = place.runner("server", 2).await;
    until(&phone, "the new runner online", |view| {
        view.machines
            .iter()
            .any(|machine| machine.name == "server" && machine.online)
    })
    .await;
    new.watched().await;
    say(&new, "b1");
    say(&new, "b2");
    taken
        .until("the new runner's events", |texts| texts.len() == 5)
        .await;
    assert_eq!(taken.texts(), ["a1", "a2", "a3", "b1", "b2"]);
    place.served.stop().await;
}

/// The seen numbers the core kept in its folder.
fn seen_file(place: &Place) -> HashMap<String, u64> {
    std::fs::read(Path::new(&place.phone_folder()).join("seen.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn events_resume_after_the_last_seen_at_the_next_start() {
    let place = Place::new().await;
    let (phone, taken) = place.linked().await;
    for text in ["1", "2", "3"] {
        say(&place.runner, text);
    }
    taken.until("three events", |texts| texts.len() == 3).await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while !seen_file(&place).values().any(|seen| *seen == 3) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the third event kept as seen within 10 s");
    // Kept by the runner's machine key, never by its name, which another runner may take.
    assert!(!seen_file(&place).contains_key("server"));

    // The app is gone; the runner's daemon goes on; the app starts again.
    drop(phone);
    say(&place.runner, "4");
    say(&place.runner, "5");
    let phone = place.phone();
    let again = Arc::new(Taken::default());
    connected(&phone, again.clone(), &place.runner).await;
    again
        .until("the two missed events", |texts| texts.len() >= 2)
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(again.texts(), ["4", "5"]);
    place.served.stop().await;
}

/// An app that dies as its first batch with events comes, before it took it: the batch never
/// reaches the screens, nor does any after it.
#[derive(Default)]
struct Dying(std::sync::atomic::AtomicBool);

impl Listener for Dying {
    fn batch(&self, batch: Batch) {
        if !batch.events.is_empty() || self.0.load(Ordering::SeqCst) {
            self.0.store(true, Ordering::SeqCst);
            panic!("the app died before it took the batch");
        }
    }
}

/// The phone joined and connected, its batches to an app that dies at the first event; three
/// events sent, which it never took.
async fn three_events_never_taken(place: &Place) -> Arc<Core> {
    let phone = place.phone();
    place.joined(&phone).await;
    let dying = Arc::new(Dying::default());
    connected(&phone, dying.clone(), &place.runner).await;
    for text in ["1", "2", "3"] {
        say(&place.runner, text);
    }
    tokio::time::timeout(Duration::from_secs(10), async {
        while !dying.0.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the app dies within 10 s");
    // What is still on its way reaches the core meanwhile.
    tokio::time::sleep(Duration::from_millis(300)).await;
    phone
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_not_handed_over_at_disconnect_is_sent_again() {
    let place = Place::new().await;
    let phone = three_events_never_taken(&place).await;
    phone.disconnect();

    // Connected again: what the app never took comes, once.
    let again = Arc::new(Taken::default());
    connected(&phone, again.clone(), &place.runner).await;
    again
        .until("the three events", |texts| texts.len() >= 3)
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(again.texts(), ["1", "2", "3"]);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_not_handed_over_before_the_app_was_killed_comes_at_the_next_start() {
    let place = Place::new().await;
    let phone = three_events_never_taken(&place).await;
    drop(phone);

    let phone = place.phone();
    let again = Arc::new(Taken::default());
    connected(&phone, again.clone(), &place.runner).await;
    again
        .until("the three events", |texts| texts.len() >= 3)
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(again.texts(), ["1", "2", "3"]);
    place.served.stop().await;
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pair_code_shows_the_hub_s_card_before_anything_is_sent() {
    let place = Place::new().await;
    let code = place.pair_code();
    let card = hub_card(code).unwrap();
    assert_eq!(card.url, url(place.served.address()));
    assert_eq!(
        card.fingerprint,
        place.served.with_hub(|hub| hub.key().fingerprint())
    );
    // Nothing crossed the network: the hub is not asked, and no pair mode was spent.
    let refused = hub_card("not a code".to_owned()).unwrap_err();
    assert!(!refused.to_string().is_empty());
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_says_its_state_and_since_when() {
    let place = Place::new().await;
    // Not connected to the hub: offline, and why.
    place
        .runner_as(
            "far",
            2,
            Behaviour {
                offline: true,
                ..Behaviour::default()
            },
        )
        .await;
    // Another protocol than the phone's: it needs an update, which is not being offline.
    let mut other = hello();
    other.flottille = "9.9.9".to_owned();
    other.protocols = vec![99];
    place
        .runner_as(
            "old",
            3,
            Behaviour {
                hello: Some(other),
                ..Behaviour::default()
            },
        )
        .await;
    let before = now_millis();
    let (phone, _taken) = place.linked().await;
    let view = until(&phone, "each machine said", |view| {
        let state = |name: &str| {
            view.machines
                .iter()
                .find(|machine| machine.name == name)
                .map(|machine| machine.state.clone())
        };
        state("server").as_deref() == Some("online")
            && state("far").as_deref() == Some("offline")
            && state("old").as_deref() == Some("needs an update")
    })
    .await;
    let machine = |name: &str| view.machines.iter().find(|m| m.name == name).unwrap();
    for name in ["server", "far", "old"] {
        let since = machine(name).since;
        assert!(
            since >= before && since <= now_millis(),
            "{name} since {since}"
        );
    }
    assert!(machine("server").why.is_empty());
    assert!(
        !machine("far").why.is_empty(),
        "the sentence says why it is not linked"
    );
    assert!(
        machine("old").why.contains("9.9.9"),
        "the sentence names the version to update: {}",
        machine("old").why
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_view_lists_the_members_and_marks_this_device() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let view = phone.view();
    let names: Vec<&str> = view
        .members
        .iter()
        .map(|member| member.name.as_str())
        .collect();
    assert_eq!(names, ["server", "phone"]);
    let me = view.members.iter().find(|member| member.you).unwrap();
    assert_eq!(
        (me.name.as_str(), me.role.as_str(), me.icon.as_str()),
        ("phone", "controller", "phone")
    );
    assert!(!view.members[0].you);
    assert_eq!(view.members[0].role, "runner");
    assert_eq!(view.members[0].icon, "server");
    assert_eq!(me.added_by, "the hub");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn leaving_removes_this_device_from_the_list_and_says_it() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    tokio::time::timeout(Duration::from_secs(10), phone.leave())
        .await
        .expect("left within 10 s")
        .unwrap();
    let gone = place.served.with_hub(|hub| {
        hub.members()
            .unwrap()
            .members()
            .iter()
            .all(|member| member.name != "phone")
    });
    assert!(gone, "the hub's list no longer holds the phone");
    let view = until(&phone, "the removal said", |view| view.role.is_empty()).await;
    assert!(view.members.iter().all(|member| !member.you));
    assert!(
        view.said.iter().any(|said| said.contains("removed")),
        "{:?}",
        view.said
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_left_is_not_joined_when_it_starts_again() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    tokio::time::timeout(Duration::from_secs(10), phone.leave())
        .await
        .expect("left within 10 s")
        .unwrap();
    assert!(!phone.joined(), "the phone that left says it is not joined");
    // The app starts again over the same folder: the hub's file and the key are gone, so it does
    // not dial the hub with a key the hub revoked.
    let again = Core::new(place.phone_folder(), Arc::new(TestSealer)).unwrap();
    assert!(!again.joined(), "the phone starts again as not joined");
    assert!(again.fingerprint().is_none());
    assert!(again.view().machines.is_empty(), "{:#?}", again.view());
    place.served.stop().await;
}

/// The view's line of the runner `name`.
fn machine(view: &ViewState, name: &str) -> flottille_mobile::MachineView {
    view.machines
        .iter()
        .find(|machine| machine.name == name)
        .unwrap_or_else(|| panic!("{name} in the view: {view:#?}"))
        .clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phone_links_to_a_runner_through_the_hub() {
    let place = Place::new().await;
    assert!(
        place
            .served
            .with_hub(|hub| hub.members().unwrap().clone())
            .members()
            .iter()
            .any(|member| member.name == "server")
    );
    let (phone, _taken) = place.linked().await;

    let view = phone.view();
    let server = machine(&view, "server");
    assert!(server.online, "{view:#?}");
    assert!(server.through_hub, "{view:#?}");
    // What the phone asks goes over that link, signed and answered as on any other.
    place.runner.watched().await;
    assert!(!place.runner.taken("agent.list").is_empty());
    assert!(
        place
            .runner
            .taken("agent.list")
            .iter()
            .all(|(_, checked)| checked.is_ok())
    );
    place.served.stop().await;
}

/// A proxy between the phone and its hub, as a hub that lies would be: what the phone sends for
/// the runner `real` it sends for `other`, and what the hub says is from `other` it says is from
/// `real`. Both are members, and `other` answers, with its own key.
struct Lying {
    address: SocketAddr,
    /// The keys `(real, other)` swapped, while it lies.
    swap: Arc<Mutex<Option<(Value, Value)>>>,
    /// The frames it changed.
    changed: Arc<AtomicUsize>,
}

impl Lying {
    fn to(hub: SocketAddr, real: &PublicKey, other: &PublicKey) -> Lying {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let lying = Lying {
            address: listener.local_addr().unwrap(),
            swap: Arc::new(Mutex::new(Some((json!(real), json!(other))))),
            changed: Arc::default(),
        };
        let (swap, changed) = (lying.swap.clone(), lying.changed.clone());
        std::thread::spawn(move || {
            for phone in listener.incoming() {
                let Ok(phone) = phone else { return };
                let Ok(hub) = TcpStream::connect(hub) else {
                    continue;
                };
                let (swap_up, changed_up) = (swap.clone(), changed.clone());
                let (phone_in, mut hub_out) =
                    (phone.try_clone().unwrap(), hub.try_clone().unwrap());
                std::thread::spawn(move || {
                    // Up, what the phone sends: its packets for `real` go to `other`.
                    pass(phone_in, &mut hub_out, |frame| {
                        let swapped = swap_up.lock().unwrap().clone();
                        if let Some((real, other)) = swapped
                            && frame["relay"]["to"] == real
                        {
                            frame["relay"]["to"] = other;
                            changed_up.fetch_add(1, Ordering::SeqCst);
                        }
                    });
                    let _ = hub_out.shutdown(Shutdown::Both);
                });
                let (swap_down, changed_down) = (swap.clone(), changed.clone());
                std::thread::spawn(move || {
                    let mut phone_out = phone;
                    // Down, what the hub sends: the packets of `other` are said to be `real`'s.
                    pass(hub, &mut phone_out, |frame| {
                        let swapped = swap_down.lock().unwrap().clone();
                        if let Some((real, other)) = swapped
                            && frame["relayed"]["from"] == other
                        {
                            frame["relayed"]["from"] = real;
                            changed_down.fetch_add(1, Ordering::SeqCst);
                        }
                    });
                    let _ = phone_out.shutdown(Shutdown::Both);
                });
            }
        });
        lying
    }

    /// From now on it tells the truth.
    fn tells_truth(&self) {
        self.swap.lock().unwrap().take();
    }

    fn changed(&self) -> usize {
        self.changed.load(Ordering::SeqCst)
    }
}

/// Copies the lines of `from` to `to`, `change` applied to each one that is a JSON frame.
fn pass(from: TcpStream, to: &mut TcpStream, change: impl Fn(&mut Value)) {
    let mut lines = BufReader::new(from);
    let mut line = Vec::new();
    while lines
        .read_until(b'\n', &mut line)
        .is_ok_and(|read| read > 0)
    {
        if let Ok(mut frame) = serde_json::from_slice::<Value>(&line) {
            change(&mut frame);
            line = serde_json::to_vec(&frame).unwrap();
            line.push(b'\n');
        }
        if to.write_all(&line).is_err() {
            return;
        }
        line.clear();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_through_the_hub_checks_the_runner_s_key() {
    // `server` and `other` are members, both reached through the hub.
    let place = Place::new().await;
    let other = add_runner(&place.served, place.dir.path(), "other", 2).await;
    let lying = Lying::to(
        place.served.address(),
        &place.runner.machine,
        &other.machine,
    );
    let phone = place.phone();
    place
        .joined_by(&phone, place.pair_code_at(lying.address))
        .await;
    let taken = Arc::new(Taken::default());
    phone.connect(taken).await.unwrap();

    // The hub hands the phone `other`'s packets as `server`'s: the link it dials does not
    // check, `server`'s key is not the one the answer proves, and nothing is asked of it.
    let within = |what: &'static str, holds: Box<dyn Fn(&ViewState) -> bool>| {
        let phone = phone.clone();
        async move {
            for _ in 0..1500 {
                let view = phone.view();
                if holds(&view) {
                    return view;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            panic!("{what} within 30 s: the view is {:#?}", phone.view());
        }
    };
    let view = within(
        "the link to server failed through the hub",
        Box::new(|view| {
            machine(view, "server").why.contains("through the hub") && lying.changed() > 0
        }),
    )
    .await;
    assert!(!machine(&view, "server").online, "{view:#?}");
    assert!(place.runner.taken("agent.list").is_empty());
    assert_eq!(place.runner.watching.load(Ordering::SeqCst), 0);
    // The hub tells the truth: the same dial, through the hub, links.
    lying.tells_truth();
    let view = within(
        "server linked through the hub once it is told apart",
        Box::new(|view| machine(view, "server").online),
    )
    .await;
    assert!(machine(&view, "server").through_hub, "{view:#?}");
    place.runner.watched().await;
    place.served.stop().await;
}

// ---- The session page (#826): the conversation, the composer, the cards, the controls ----

/// The agent `a1` as its daemon's `agent.show` and `agent.tree` give it.
fn a1(mode: &str, state: &str) -> Value {
    json!({"id": "a1", "title": "Fix the login", "project": "app", "parent": null,
        "state": state, "gate_mode": mode})
}

fn tree_of(agents: Value) -> Value {
    json!({"agents": agents})
}

fn the_page(view: &ViewState) -> &flottille_mobile::ConversationView {
    view.conversation.as_ref().expect("a page is followed")
}

fn params_of(took: &Took) -> Value {
    serde_json::from_str(took.0["signed"]["params"].as_str().unwrap()).unwrap()
}

/// The message `took` is, without the delivery the phone names.
fn written(took: &Took) -> Value {
    let mut params = params_of(took);
    let delivery = params.as_object_mut().unwrap().remove("delivery").unwrap();
    assert!(delivery.as_str().unwrap().starts_with("user-"));
    params
}

fn png() -> Vec<u8> {
    vec![0x89, b'P', b'N', b'G', 1, 2, 3]
}

#[tokio::test(flavor = "multi_thread")]
async fn the_conversation_follows_live() {
    let place = Place::new().await;
    let runner = &place.runner;
    runner.emit(
        "agent.prompted",
        json!({"agent": "a1", "text": "Fix it [Image 1: shot.png]", "images": ["shot.png"]}),
    );
    runner.emit(
        "agent.message",
        json!({"agent": "a1", "text": "On it.", "message_id": "m1"}),
    );
    runner.emit(
        "agent.tool_call",
        json!({"agent": "a1", "id": "t1", "title": "Read login.rs", "update": false}),
    );
    runner.show(a1("auto", "idle"), None);
    runner.answer(
        "agent.tree",
        tree_of(
            json!([{"agent": a1("auto", "idle"), "doing": "idle", "waiting_on": null,
            "needs_user": false, "questions": []}]),
        ),
    );
    let (phone, _taken) = place.linked().await;
    phone
        .follow("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();

    let view = phone.view();
    let page = the_page(&view);
    assert_eq!(
        (page.title.as_str(), page.mode.as_str(), page.child),
        ("Fix the login", "auto", false)
    );
    let shown: Vec<(&str, &str)> = page
        .entries
        .iter()
        .map(|entry| (entry.kind.as_str(), entry.text.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("user", "Fix it [Image 1: shot.png]"),
            ("agent", "On it."),
            ("tool", "Read login.rs")
        ]
    );
    assert_eq!(page.entries[0].images, ["shot.png"]);
    assert!(page.entries.iter().all(|entry| entry.seq > 0));
    assert!(!page.working);

    // Live: a turn starts, its words come, then the mode changes under the user's hand.
    runner.emit(
        "agent.prompted",
        json!({"agent": "a1", "text": "And the tests"}),
    );
    runner.emit(
        "agent.message",
        json!({"agent": "a1", "text": "Done.", "message_id": "m2"}),
    );
    let view = until(&phone, "the live words", |view| {
        view.conversation.as_ref().is_some_and(|page| {
            page.entries
                .last()
                .is_some_and(|entry| entry.text == "Done.")
        })
    })
    .await;
    assert!(the_page(&view).working, "a turn runs");
    runner.emit("agent.turn_ended", json!({"agent": "a1"}));
    runner.emit(
        "agent.gate_mode_changed",
        json!({"agent": "a1", "mode": "full"}),
    );
    let view = until(&phone, "the mode and the end of the turn", |view| {
        view.conversation
            .as_ref()
            .is_some_and(|page| page.mode == "full" && !page.working)
    })
    .await;
    assert_eq!(the_page(&view).entries.len(), 5);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_conversation_pages_in_and_is_never_loaded_whole() {
    let place = Place::new().await;
    let runner = &place.runner;
    for n in 1..=30 {
        runner.emit(
            "agent.prompted",
            json!({"agent": "a1", "text": format!("message {n}")}),
        );
    }
    runner.show(a1("auto", "idle"), Some(10));
    let (phone, _taken) = place.linked().await;
    phone
        .follow("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();

    let view = phone.view();
    let page = the_page(&view);
    assert_eq!(page.entries.len(), 10);
    assert_eq!(page.entries[0].text, "message 21");
    assert!(page.more, "older messages remain");
    // One page was asked, the latest: a `before` past every event, never the whole conversation.
    let asked = runner.taken("agent.show");
    assert_eq!(asked.len(), 1);
    assert!(params_of(&asked[0])["before"].as_u64().unwrap() > 30);

    // Older ones come on request, before the first shown.
    runner.show(a1("auto", "idle"), Some(30));
    runner.answer(
        "agent.show",
        json!({"agent": a1("auto", "idle"), "more": false,
            "events": runner.events.lock().unwrap()[10..20].to_vec()}),
    );
    phone
        .older("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();
    let view = phone.view();
    let page = the_page(&view);
    assert_eq!(page.entries.len(), 20);
    assert_eq!(page.entries[0].text, "message 11");
    assert!(!page.more);
    let asked = runner.taken("agent.show");
    assert_eq!(params_of(&asked[1])["before"], 21);
    place.served.stop().await;
}

/// #2334: a bot whose last pages are all work, which its page hides.
#[tokio::test(flavor = "multi_thread")]
async fn older_events_of_a_bot_are_read_until_something_of_them_shows() {
    let place = Place::new().await;
    let runner = &place.runner;
    for n in 1..=20 {
        runner.emit(
            "agent.told",
            json!({"agent": "b1", "text": format!("told {n}")}),
        );
    }
    for n in 1..=35 {
        runner.emit(
            "agent.message",
            json!({"agent": "b1", "text": "work", "message_id": format!("m{n}")}),
        );
    }
    runner.answer(
        "bot.list",
        json!({"bots": [{"id": "b1", "name": "Ada", "look": {}, "state": "at_rest",
            "created_at": 1}]}),
    );
    let mut agent = a1("full", "idle");
    agent["id"] = json!("b1");
    *runner.paged.lock().unwrap() = Some((agent, 10));
    let (phone, _taken) = place.linked().await;
    until(&phone, "the bot", |view| !view.bots.is_empty()).await;
    let (server, bot) = ("server".to_owned(), "b1".to_owned());
    phone.follow(server.clone(), bot.clone()).await.unwrap();
    let shown = |view: &ViewState| -> Vec<String> {
        let entries = the_page(view).entries.iter();
        let kept = entries.filter(|entry| !entry.work);
        kept.map(|entry| entry.text.clone()).collect()
    };
    assert_eq!(shown(&phone.view()), Vec::<String>::new(), "all work");

    phone.older(server, bot).await.unwrap();
    let view = phone.view();
    let expected: Vec<String> = (16..=20).map(|n| format!("told {n}")).collect();
    assert_eq!(shown(&view), expected);
    assert!(the_page(&view).more, "none more than it needs");
    assert_eq!(runner.taken("agent.show").len(), 4);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn leaving_the_page_stops_following_it() {
    let place = Place::new().await;
    place.runner.show(a1("auto", "idle"), None);
    let (phone, _taken) = place.linked().await;
    phone
        .follow("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();
    assert!(phone.view().conversation.is_some());
    phone.unfollow();
    assert!(phone.view().conversation.is_none());
    place
        .runner
        .emit("agent.message", json!({"agent": "a1", "text": "late"}));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(phone.view().conversation.is_none(), "nothing is kept of it");
    place.served.stop().await;
}

/// #2219: the phone says which ask's card was in sight, and a machine of before takes the message.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_says_the_ask_in_sight() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let send = || {
        phone.send(
            "server".to_owned(),
            "a1".to_owned(),
            "Postgres.".to_owned(),
            vec![],
            vec![],
            vec![],
            vec![7],
        )
    };
    send().await.unwrap();
    let sent = place.runner.taken("agent.send");
    assert_eq!(params_of(&sent[0])["seen"], json!([7]));

    place.runner.refuse_as(
        "agent.send",
        "invalid-params",
        "unknown field `seen`, expected one of `agent`, `message`",
    );
    // Refused both times by this one; the second is sent without it.
    send().await.unwrap_err();
    let sent = place.runner.taken("agent.send");
    assert_eq!(sent.len(), 3);
    assert!(params_of(&sent[2])["seen"].is_null());
    place.served.stop().await;
}

/// #2428: a bot takes the phone's quotes as a session does, and a machine of before, whose
/// `bot.send` knows none, gets the passage in the words.
#[tokio::test(flavor = "multi_thread")]
async fn a_quote_to_a_bot_of_a_machine_of_before_is_in_its_words() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let send = || {
        phone.send_bot(
            "server".to_owned(),
            "b1".to_owned(),
            "I agree with [Quote 1] but not yet".to_owned(),
            vec![],
            vec![],
            vec![Quote {
                text: "Merged this morning.".to_owned(),
                answer: String::new(),
                agent: "b1".to_owned(),
                seq: 4,
            }],
        )
    };
    send().await.unwrap();
    let sent = params_of(&place.runner.taken("bot.send")[0]);
    assert_eq!(sent["message"], "I agree with [Quote 1] but not yet");
    assert_eq!(
        sent["quotes"],
        json!([{"text": "Merged this morning.", "from": {"agent": "b1", "seq": 4}}])
    );

    place.runner.refuse_as(
        "bot.send",
        "invalid-params",
        "unknown field `quotes`, expected one of `agent`, `message`",
    );
    // Refused both times by this one; the second has the passage in its words.
    send().await.unwrap_err();
    let sent = place.runner.taken("bot.send");
    assert_eq!(sent.len(), 3);
    assert_eq!(
        written(&sent[2]),
        json!({"bot": "b1", "message": "I agree with\n> Merged this morning.\n\nbut not yet"})
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_with_a_picture_is_sent() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    phone
        .send(
            "server".to_owned(),
            "a1".to_owned(),
            "look at this".to_owned(),
            vec![Picture {
                mime: "image/png".to_owned(),
                data: png(),
            }],
            vec![],
            vec![],
            vec![],
        )
        .await
        .unwrap();
    let sent = place.runner.taken("agent.send");
    assert_eq!(sent.len(), 1);
    assert!(sent[0].1.is_ok(), "signed as a member's");
    let params = params_of(&sent[0]);
    assert_eq!(params["agent"], "a1");
    assert_eq!(params["message"], "look at this");
    assert_eq!(params["images"][0]["mime"], "image/png");
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(params["images"][0]["data"].as_str().unwrap())
            .unwrap(),
        png()
    );

    // A picture alone is a message.
    phone
        .send(
            "server".to_owned(),
            "a1".to_owned(),
            String::new(),
            vec![Picture {
                mime: "image/jpeg".to_owned(),
                data: vec![0xFF, 0xD8, 1],
            }],
            vec![],
            vec![],
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(place.runner.taken("agent.send").len(), 2);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_with_quotes_sends_each_with_its_answer_and_where_it_was_written() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let quote = |text: &str, answer: &str, seq: u64| Quote {
        text: text.to_owned(),
        answer: answer.to_owned(),
        agent: "a1".to_owned(),
        seq,
    };
    phone
        .send(
            "server".to_owned(),
            "a1".to_owned(),
            "and ship it".to_owned(),
            vec![],
            vec![],
            vec![
                quote("Run the migration first", "done", 4),
                quote("Then the tests", "", 6),
            ],
            vec![],
        )
        .await
        .unwrap();
    let sent = place.runner.taken("agent.send");
    assert_eq!(sent.len(), 1);
    let params = params_of(&sent[0]);
    assert_eq!(params["message"], "and ship it");
    assert_eq!(
        params["quotes"],
        json!([
            {"text": "Run the migration first", "answer": "done", "from": {"agent": "a1", "seq": 4}},
            {"text": "Then the tests", "from": {"agent": "a1", "seq": 6}},
        ]),
        "in order, an empty answer left out, as the window sends them"
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_quote_alone_is_a_message() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    phone
        .send(
            "server".to_owned(),
            "a1".to_owned(),
            String::new(),
            vec![],
            vec![],
            vec![Quote {
                text: "Run the migration first".to_owned(),
                answer: String::new(),
                agent: "a1".to_owned(),
                seq: 4,
            }],
            vec![],
        )
        .await
        .unwrap();
    let sent = place.runner.taken("agent.send");
    assert_eq!(sent.len(), 1);
    let params = params_of(&sent[0]);
    assert_eq!(params["message"], "");
    assert_eq!(params["quotes"][0]["text"], "Run the migration first");
    // Without a quote, a message says nothing of them.
    phone
        .send(
            "server".to_owned(),
            "a1".to_owned(),
            "hello".to_owned(),
            vec![],
            vec![],
            vec![],
            vec![],
        )
        .await
        .unwrap();
    let sent = place.runner.taken("agent.send");
    assert!(params_of(&sent[1]).get("quotes").is_none());
    place.served.stop().await;
}

/// #2132: the phone attaches any file, sent beside the pictures as the window sends it.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_with_a_file_is_sent_with_its_name() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let decoded = |data: &Value| {
        base64::engine::general_purpose::STANDARD
            .decode(data.as_str().unwrap())
            .unwrap()
    };
    let send = |files: Vec<AttachedFile>| {
        phone.send(
            "server".to_owned(),
            "a1".to_owned(),
            String::new(),
            vec![Picture {
                mime: "image/png".to_owned(),
                data: png(),
            }],
            files,
            vec![],
            vec![],
        )
    };
    let file = |name: &str, data: Vec<u8>| AttachedFile {
        name: name.to_owned(),
        data,
    };
    send(vec![file("shares.csv", b"alder,40".to_vec())])
        .await
        .unwrap();
    let params = params_of(&place.runner.taken("agent.send")[0]);
    assert_eq!(params["files"][0]["name"], "shares.csv");
    assert_eq!(decoded(&params["files"][0]["data"]), b"alder,40");
    assert_eq!(params["images"][0]["mime"], "image/png");

    // Larger than a frame of the link, it goes in chunks with its name.
    let big: Vec<u8> = (0..3 * 1024 * 1024).map(|n| (n % 253) as u8).collect();
    send(vec![file("mandate.docx", big.clone())]).await.unwrap();
    let mut arrived = Vec::new();
    for chunk in place.runner.taken("agent.upload") {
        let params = params_of(&chunk);
        if params["kind"] == "file" {
            assert_eq!(params["name"], "mandate.docx");
            assert_eq!(params["file"], 1);
            arrived.extend(decoded(&params["data"]));
        }
    }
    assert!(arrived == big, "the whole file");

    // A machine from before files could be attached: said older, not in its parser's words.
    place.runner.refuse_as(
        "agent.send",
        "invalid-params",
        "unknown field `files`, expected one of `agent`, `message`",
    );
    let refused = send(vec![file("a.csv", vec![1])]).await.unwrap_err();
    assert!(
        refused.to_string().contains("older Flottille: update it"),
        "{refused}"
    );

    // The window's limits hold before anything is sent.
    let sent = place.runner.taken("agent.send").len();
    let most = 20 * 1024 * 1024;
    for (files, why) in [
        (vec![file("a", vec![1]); 21], "20 files"),
        (vec![file("a", vec![1; most + 1])], "20 MiB"),
        (vec![file("a", vec![1; most]); 3], "50 MiB"),
        (vec![file("a", vec![])], "empty"),
    ] {
        let refused = send(files).await.unwrap_err().to_string();
        assert!(refused.contains(why), "{refused}");
    }
    assert_eq!(place.runner.taken("agent.send").len(), sent);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_window_s_limits_on_pictures_hold_before_anything_is_sent() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let send = |text: &str, pictures: Vec<Picture>| {
        phone.send(
            "server".to_owned(),
            "a1".to_owned(),
            text.to_owned(),
            pictures,
            vec![],
            vec![],
            vec![],
        )
    };
    let picture = |mime: &str, size: usize| Picture {
        mime: mime.to_owned(),
        data: vec![7; size],
    };
    let refused = |why: Result<bool, MobileError>| why.unwrap_err().to_string();
    assert!(refused(send("x", vec![picture("image/png", 1); 21]).await).contains("20"));
    assert!(
        refused(send("x", vec![picture("image/png", 5 * 1024 * 1024 + 1)]).await).contains("5 MiB")
    );
    assert!(refused(send("x", vec![picture("image/bmp", 1)]).await).contains("image/bmp"));
    assert!(refused(send("", vec![]).await).contains("empty"));
    assert!(
        place.runner.taken("agent.send").is_empty()
            && place.runner.taken("agent.upload").is_empty(),
        "nothing was sent"
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phone_sends_a_full_size_picture() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    // 5 MiB, the most a message's picture is: far more than a frame of the link (1 MiB).
    let photo: Vec<u8> = (0..5 * 1024 * 1024).map(|n| (n % 253) as u8).collect();
    phone
        .send(
            "server".to_owned(),
            "a1".to_owned(),
            "the whole photo".to_owned(),
            vec![Picture {
                mime: "image/jpeg".to_owned(),
                data: photo.clone(),
            }],
            vec![],
            vec![],
            vec![],
        )
        .await
        .unwrap();

    // In chunks, each a signed request of its own, before the message that names them.
    let chunks = place.runner.taken("agent.upload");
    assert!(chunks.len() >= 10, "{} chunks", chunks.len());
    let mut arrived = Vec::new();
    let upload = params_of(&chunks[0])["upload"].clone();
    for chunk in &chunks {
        assert!(chunk.1.is_ok(), "signed as a member's");
        let params = params_of(chunk);
        assert_eq!(params["upload"], upload);
        assert_eq!(params["file"], 1);
        assert_eq!(params["kind"], "image");
        assert_eq!(params["mime"], "image/jpeg");
        assert_eq!(params["size"], photo.len());
        assert_eq!(params["offset"], arrived.len());
        arrived.extend(
            base64::engine::general_purpose::STANDARD
                .decode(params["data"].as_str().unwrap())
                .unwrap(),
        );
    }
    assert!(arrived == photo, "the photo as it was, never shrunk");
    let sent = place.runner.taken("agent.send");
    assert_eq!(sent.len(), 1);
    let params = params_of(&sent[0]);
    assert_eq!(params["upload"], upload);
    assert_eq!(params["message"], "the whole photo");
    assert!(params.get("images").is_none(), "{params}");

    // A small one still goes with its message.
    phone
        .send(
            "server".to_owned(),
            "a1".to_owned(),
            "small".to_owned(),
            vec![Picture {
                mime: "image/png".to_owned(),
                data: png(),
            }],
            vec![],
            vec![],
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(place.runner.taken("agent.upload").len(), chunks.len());
    assert_eq!(
        params_of(&place.runner.taken("agent.send")[1])["images"][0]["mime"],
        "image/png"
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_of_the_conversation_is_read_back() {
    let place = Place::new().await;
    place.runner.answer(
        "agent.image",
        json!({"mime": "image/png", "data": base64::engine::general_purpose::STANDARD.encode(png())}),
    );
    let (phone, _taken) = place.linked().await;
    let bytes = phone
        .image("server".to_owned(), "a1".to_owned(), "shot.png".to_owned())
        .await
        .unwrap();
    assert_eq!(bytes, png());
    let asked = place.runner.taken("agent.image");
    assert_eq!(
        params_of(&asked[0]),
        json!({"agent": "a1", "name": "shot.png"})
    );
    place.served.stop().await;
}

fn ask_event(runner: &Runner) -> u64 {
    runner.emit(
        "agent.asked",
        json!({"agent": "a1", "to": "user", "question": "1. Push?\n2. Title?",
            "questions": [
                {"question": "Push `feat/42-export` and open the pull request?",
                 "options": [{"label": "Yes", "description": "Squash first"}, {"label": "No"}]},
                {"question": "Title of the pull request?"}]}),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_is_answered_from_its_card() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let asked = ask_event(&place.runner);
    let view = until(&phone, "the ask", |view| !view.asks.is_empty()).await;
    let card = &view.asks[0];
    assert_eq!((card.agent.as_str(), card.asked), ("a1", asked));
    assert_eq!(card.questions.len(), 2);
    assert_eq!(card.questions[0].options[0].label, "Yes");
    assert_eq!(card.questions[0].options[0].description, "Squash first");
    assert!(!card.questions[0].multiple);
    assert!(card.questions[1].options.is_empty());

    phone
        .answer_ask(
            "server".to_owned(),
            "a1".to_owned(),
            asked,
            vec![
                Reply {
                    choices: vec!["Yes".to_owned()],
                    text: "Squash it first.".to_owned(),
                },
                Reply {
                    choices: vec![],
                    text: "Export orders as CSV".to_owned(),
                },
            ],
        )
        .await
        .unwrap();
    let answered = place.runner.taken("agent.answer");
    assert_eq!(
        params_of(&answered[0]),
        json!({"agent": "a1", "question": asked, "answers": [
            {"choices": ["Yes"], "text": "Squash it first."},
            {"text": "Export orders as CSV"}]})
    );

    // An ask the daemon no longer waits for is refused, and the sentence reaches the card.
    place
        .runner
        .refuse("agent.answer", "that question does not wait for an answer");
    let why = phone
        .answer_ask("server".to_owned(), "a1".to_owned(), asked, vec![])
        .await
        .unwrap_err();
    assert_eq!(why.to_string(), "that question does not wait for an answer");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_that_waits_when_the_page_opens_is_on_its_card() {
    let place = Place::new().await;
    place.runner.show(a1("auto", "idle"), None);
    place.runner.answer(
        "agent.tree",
        tree_of(
            json!([{"agent": a1("auto", "idle"), "doing": "waiting for you",
            "waiting_on": "user", "needs_user": true,
            "questions": [{"seq": 12, "at": 1, "question": "Which branch?",
                "questions": [{"question": "Which branch?",
                    "options": [{"label": "main"}, {"label": "dev"}], "multiple": true}]}]}]),
        ),
    );
    let (phone, _taken) = place.linked().await;
    phone
        .follow("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();
    let view = phone.view();
    assert_eq!(view.asks.len(), 1);
    assert_eq!(view.asks[0].asked, 12);
    assert!(view.asks[0].questions[0].multiple);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_card_reworded_is_read_again_and_an_answer_names_the_words_it_showed() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let card = |says: &str, words: &str| {
        json!({"number": 4, "agent": "a1", "tool": "workspace", "call": {"action": "remove"},
            "reasons": [], "class": "base", "kind": "action", "judgement": null,
            "held_by": "user", "created_at": 1, "words": words,
            "says": ["Remove the workspace login", flottille_protocol::words::LOSES, says]})
    };
    place
        .runner
        .emit("approval.requested", card("a.txt", "0ld0"));
    let shown = until(&phone, "the card", |view| view.requests.len() == 1).await;
    assert_eq!(shown.requests[0].losses[0].lines, ["a.txt"]);

    place.runner.answer(
        "approval.list",
        json!({"requests": [card("notes/: 3 files", "4e44")]}),
    );
    place
        .runner
        .emit("approval.reworded", json!({"number": 4, "agent": "a1"}));
    let now = until(&phone, "its new words", |view| {
        view.requests.iter().any(|r| r.words == "4e44")
    })
    .await;
    assert_eq!(now.requests[0].losses[0].lines, ["notes/: 3 files"]);

    // A tap on the card as it was drawn before names what it said: the machine refuses it.
    place
        .runner
        .refuse("approval.approve", "request #4 says something else");
    let old = shown.requests[0].words.clone();
    phone
        .allow_discarding("server".to_owned(), 4, old)
        .await
        .unwrap_err();
    let taken = place.runner.taken("approval.approve");
    assert_eq!(
        params_of(taken.last().unwrap()),
        json!({"number": 4, "discard": true, "words": "0ld0"})
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_card_of_a_launch_is_read_again_with_the_brief_its_event_leaves_out() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let card = |brief: &str, cut: Value| {
        json!({"number": 4, "agent": "a1", "tool": "agent_launch",
            "call": {"kind": "led", "new_workspace": "export", "title": "Export", "brief": brief},
            "reasons": [], "class": "base", "kind": "action", "judgement": null,
            "held_by": "user", "created_at": 1, "words": "0ld0", "cut": cut,
            "says": ["Create the workspace export", format!("Its first message: {brief}")]})
    };
    place.runner.answer(
        "approval.list",
        json!({"requests": [card("Sign the export.", Value::Null)]}),
    );
    place.runner.emit(
        "approval.requested",
        card("‹+16 chars›", json!({"chars": 16, "items": 0})),
    );

    let shown = until(&phone, "its brief", |view| {
        view.requests.iter().any(|request| !request.cut)
    })
    .await;
    let said = format!("{:?}", shown.requests[0]);
    assert!(
        said.contains("Its first message: Sign the export."),
        "{said}"
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_is_allowed_or_denied() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    place.runner.emit(
        "approval.requested",
        json!({"number": 4, "agent": "a1", "tool": "run", "call": {"line": "rm -rf build"},
            "reasons": ["it deletes files", "outside the project"], "class": "base",
            "kind": "call", "says": [], "judgement": null, "held_by": "user"}),
    );
    place.runner.emit(
        "approval.requested",
        json!({"number": 5, "agent": "a1", "tool": "fs_read", "call": {"path": ".env"},
            "reasons": ["a sensitive place"], "class": "judge", "kind": "call", "says": [],
            "judgement": {"by": "claude haiku", "verdict": "ask", "reason": "it reads secrets"},
            "held_by": "user"}),
    );
    let view = until(&phone, "both requests", |view| view.requests.len() == 2).await;
    let base = view.requests.iter().find(|r| r.number == 4).unwrap();
    // The call as the window shows it, and the base class that always asks.
    assert_eq!(base.call, "rm -rf build");
    assert!(base.base);
    assert_eq!(base.kind, "call");
    let judged = view.requests.iter().find(|r| r.number == 5).unwrap();
    assert_eq!(judged.call, r#"fs_read {"path":".env"}"#);
    assert!(!judged.base);
    assert_eq!(
        judged.judgement,
        "The judge (claude haiku) asks you: it reads secrets"
    );

    phone
        .answer("server".to_owned(), 4, true, None)
        .await
        .unwrap();
    phone
        .answer("server".to_owned(), 5, false, None)
        .await
        .unwrap();
    assert_eq!(
        params_of(&place.runner.taken("approval.approve")[0]),
        json!({"number": 4})
    );
    assert_eq!(
        params_of(&place.runner.taken("approval.deny")[0]),
        json!({"number": 5})
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_card_says_what_the_window_says() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    place.runner.emit(
        "approval.requested",
        json!({"number": 6, "agent": "a1", "tool": "run", "call": {"line": "rm -rf build"},
            "reasons": ["it deletes files", "outside the project"], "class": "base",
            "kind": "call", "says": [], "judgement": null, "held_by": "user",
            "forwards": [{"by": "a2", "why": "it needs the build gone"}]}),
    );
    place.runner.emit(
        "approval.requested",
        json!({"number": 7, "agent": "a1", "tool": "session_send", "call": {"line": "hello"},
            "reasons": ["this session has not written to that one before: the user lets it"],
            "class": "base", "kind": "call", "says": [], "judgement": null, "held_by": "user"}),
    );
    let view = until(&phone, "both requests", |view| view.requests.len() == 2).await;
    let base = view.requests.iter().find(|r| r.number == 6).unwrap();
    // Every reason and who forwarded it, as the window says them, and who asked.
    assert_eq!(
        base.why,
        "It deletes files. Outside the project. Agent a2 forwards it: it needs the build gone."
    );
    assert_eq!(
        base.source,
        "asked by agent a1 · forwarded by agent a2 · #6"
    );
    // The strong warning of a base request: the window's own sentence, shared.
    assert_eq!(base.always, flottille_protocol::words::BASE_SAYS);
    assert!(base.always.contains("in Ask and in Auto"));
    // The first message to another session says what it asks, not the generic warning.
    let leave = view.requests.iter().find(|r| r.number == 7).unwrap();
    assert_eq!(leave.always, flottille_protocol::words::LEAVE_SAYS);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_card_says_which_agent_of_the_tree_asked() {
    let place = Place::new().await;
    place.runner.show(a1("ask", "idle"), None);
    place.runner.answer(
        "agent.tree",
        tree_of(json!([
            {"agent": a1("ask", "idle"), "doing": "idle", "waiting_on": null,
                "needs_user": false, "questions": []},
            {"agent": {"id": "c1", "title": "Check the tests", "parent": "a1", "depth": 1,
                "role": "worker", "state": "working", "model": "sonnet"},
                "doing": "working", "waiting_on": null, "needs_user": false, "questions": []}])),
    );
    let (phone, _taken) = place.linked().await;
    phone
        .follow("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();
    for (number, agent) in [(1, "a1"), (2, "c1")] {
        place.runner.emit(
            "approval.requested",
            json!({"number": number, "agent": agent, "tool": "run", "call": {"line": "ls"},
                "reasons": ["it runs"], "class": "judge", "kind": "call", "says": [],
                "judgement": null, "held_by": "user"}),
        );
    }
    let view = until(&phone, "both requests", |view| view.requests.len() == 2).await;
    let source = |number| {
        view.requests
            .iter()
            .find(|r| r.number == number)
            .unwrap()
            .source
            .clone()
    };
    assert_eq!(source(1), "asked by the conversation · #1");
    assert_eq!(source(2), "asked by Check the tests · #2");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_proposal_is_an_action_the_phone_cannot_allow() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    place.runner.emit(
        "approval.requested",
        json!({"number": 8, "agent": "a1", "tool": "connections", "call": {"action": "save"},
            "reasons": ["it writes a connection"], "class": "judge", "kind": "action",
            "says": ["Adds the connection `docs`."], "judgement": null, "held_by": "user"}),
    );
    let view = until(&phone, "the request", |view| !view.requests.is_empty()).await;
    assert_eq!(view.requests[0].kind, "action");
    assert_eq!(view.requests[0].tool, "connections");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_for_a_request_that_is_decided_or_gone_says_so() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let answer = || phone.answer("server".to_owned(), 4, true, None);
    // The daemon's own words for a request already decided, and for one it has not.
    place.runner.refuse(
        "approval.approve",
        "request #4 is already decided: it was once",
    );
    assert!(matches!(
        answer().await.unwrap_err(),
        MobileError::Gone { .. }
    ));
    place
        .runner
        .refuse_as("approval.approve", "not-found", "there is no request #4");
    assert!(matches!(
        answer().await.unwrap_err(),
        MobileError::Gone { .. }
    ));
    // Any other refusal is not the end of the request: its card stays.
    place
        .runner
        .refuse("approval.approve", "waiting for the vault entries it names");
    assert!(matches!(
        answer().await.unwrap_err(),
        MobileError::Refused { .. }
    ));
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_whose_escapes_pass_the_frame_is_refused() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    // 400,000 quotes are 800 KB as parameters, but the request carries them as a string, escaped
    // a second time: the frame is past 1 MiB while the parameters are not.
    let quotes = "\"".repeat(400_000);
    let why = phone
        .send(
            "server".to_owned(),
            "a1".to_owned(),
            quotes,
            vec![],
            vec![],
            vec![],
            vec![],
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(why.contains("too big for the link"), "{why}");
    assert!(
        place.runner.taken("agent.send").is_empty(),
        "nothing was sent"
    );
    // The link is still there for what follows.
    phone
        .send(
            "server".to_owned(),
            "a1".to_owned(),
            "hello".to_owned(),
            vec![],
            vec![],
            vec![],
            vec![],
        )
        .await
        .unwrap();
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_mode_is_switched_and_stop_interrupts_the_turn() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    for mode in ["ask", "auto", "full"] {
        phone
            .set_mode("server".to_owned(), "a1".to_owned(), mode.to_owned())
            .await
            .unwrap();
    }
    let modes: Vec<Value> = place
        .runner
        .taken("agent.mode")
        .iter()
        .map(params_of)
        .collect();
    assert_eq!(
        modes,
        [
            json!({"agent": "a1", "mode": "ask"}),
            json!({"agent": "a1", "mode": "auto"}),
            json!({"agent": "a1", "mode": "full"})
        ]
    );
    let why = phone
        .set_mode("server".to_owned(), "a1".to_owned(), "reckless".to_owned())
        .await
        .unwrap_err();
    assert!(why.to_string().contains("reckless"), "{why}");
    assert_eq!(place.runner.taken("agent.mode").len(), 3);

    phone
        .stop("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();
    assert_eq!(
        params_of(&place.runner.taken("agent.cancel")[0]),
        json!({"agent": "a1"})
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_switch_pins_and_unpins_a_root_session_through_agent_pin() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    for pinned in [true, false] {
        phone
            .pin("server".to_owned(), "a1".to_owned(), pinned)
            .await
            .unwrap();
    }
    let pins: Vec<Value> = place
        .runner
        .taken("agent.pin")
        .iter()
        .map(params_of)
        .collect();
    assert_eq!(
        pins,
        [
            json!({"agent": "a1", "pinned": true}),
            json!({"agent": "a1", "pinned": false})
        ]
    );

    // A child is the machine's to refuse, in its words.
    place
        .runner
        .refuse("agent.pin", "only a root session can be pinned");
    let why = phone
        .pin("server".to_owned(), "c1".to_owned(), true)
        .await
        .unwrap_err();
    assert!(why.to_string().contains("only a root session"), "{why}");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_child_s_conversation_is_a_child_s_and_the_tree_is_read() {
    let place = Place::new().await;
    place.runner.show(
        json!({"id": "c1", "title": "Check the tests", "parent": "a1", "state": "working",
            "gate_mode": "ask"}),
        None,
    );
    place.runner.answer(
        "agent.tree",
        tree_of(json!([
            {"agent": a1("ask", "working"), "doing": "working", "waiting_on": null,
                "needs_user": false, "questions": []},
            {"agent": {"id": "c1", "title": "Check the tests", "parent": "a1", "depth": 1,
                "role": "worker", "state": "working", "model": "sonnet"},
                "doing": "running `cargo test` for 12 min", "waiting_on": null,
                "needs_user": false, "questions": []}])),
    );
    let (phone, _taken) = place.linked().await;
    phone
        .follow("server".to_owned(), "c1".to_owned())
        .await
        .unwrap();
    let view = phone.view();
    let page = the_page(&view);
    assert!(page.child, "a child's page has no composer");
    assert_eq!(page.children.len(), 1);
    assert_eq!(page.children[0].agent, "c1");
    assert_eq!(page.children[0].doing, "running `cargo test` for 12 min");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_viewer_s_writes_are_refused_by_the_machine() {
    let place = Place::new().await;
    let phone = place.phone();
    tokio::time::timeout(
        Duration::from_secs(10),
        phone.join(place.pair_code(), "tablet".to_owned(), "viewer".to_owned()),
    )
    .await
    .expect("paired within 10 s")
    .unwrap();
    let taken = Arc::new(Taken::default());
    connected(&phone, taken, &place.runner).await;
    assert_eq!(phone.view().role, "viewer");

    let (server, agent) = ("server".to_owned(), "a1".to_owned());
    let refusals = [
        (
            "send a message",
            phone
                .send(
                    server.clone(),
                    agent.clone(),
                    "hi".into(),
                    vec![],
                    vec![],
                    vec![],
                    vec![],
                )
                .await
                .map(drop),
        ),
        (
            "answer a question",
            phone
                .answer_ask(server.clone(), agent.clone(), 1, vec![])
                .await,
        ),
        (
            "answer a request",
            phone.answer(server.clone(), 4, true, None).await,
        ),
        (
            "answer a request",
            phone.answer(server.clone(), 4, false, None).await,
        ),
        (
            "switch the mode",
            phone
                .set_mode(server.clone(), agent.clone(), "full".into())
                .await,
        ),
        (
            "stop a turn",
            phone.stop(server.clone(), agent.clone()).await,
        ),
    ];
    for (deed, result) in refusals {
        let why = result.unwrap_err().to_string();
        assert!(
            why.contains(&format!(
                "may only view: a controller or a runner may {deed}"
            )),
            "{why}"
        );
    }
    // The machine served none of them, and reads still work.
    for method in [
        "agent.send",
        "agent.answer",
        "approval.approve",
        "approval.deny",
        "agent.mode",
        "agent.cancel",
    ] {
        assert!(
            place
                .runner
                .taken(method)
                .iter()
                .all(|(_, checked)| checked.is_err()),
            "{method}"
        );
    }
    place.runner.show(a1("auto", "idle"), None);
    phone.follow(server, agent).await.unwrap();
    place.served.stop().await;
}

// ---- Tunnels on the phone (#831): a run's page, reached through the machine's link ----

/// A server that stands for a run's port: it answers every request with `hello from the run`.
async fn fake_run() -> SocketAddr {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = [0u8; 512];
                let _ = tcp.read(&mut request).await;
                let _ = tcp
                    .write_all(b"HTTP/1.0 200 OK\r\n\r\nhello from the run")
                    .await;
            });
        }
    });
    address
}

/// A server that stands for a run's port and keeps every connection open, saying nothing.
async fn holding_run() -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buffer = [0u8; 64];
                // Until the phone's end goes.
                while let Ok(read) = tokio::io::AsyncReadExt::read(&mut tcp, &mut buffer).await {
                    if read == 0 {
                        break;
                    }
                }
            });
        }
    });
    address
}

/// What the phone reads at `127.0.0.1:<port>`: the whole answer.
async fn fetch(port: u16) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut tcp = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    tcp.write_all(b"GET / HTTP/1.0\r\n\r\n").await.unwrap();
    let mut body = String::new();
    tokio::time::timeout(Duration::from_secs(10), tcp.read_to_string(&mut body))
        .await
        .expect("the run answers within 10 s")
        .unwrap();
    body
}

/// A runner whose run `r1` listens on the fake server, and a phone linked to it.
async fn with_a_run(place: &Place) -> (Arc<Core>, Arc<Taken>) {
    *place.runner.tunnel_target.lock().unwrap() = Some(fake_run().await);
    place.runner.answer(
        "run.list",
        json!({"commands": [
            {"run": "r1", "state": "running", "url": "http://localhost:5173/app?x=1#top"},
            {"run": "r2", "state": "running", "url": "http://localhost:8080/"},
        ]}),
    );
    place.linked().await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_s_address_opens_through_a_tunnel_on_the_phone() {
    let place = Place::new().await;
    let (phone, taken) = with_a_run(&place).await;
    let opened = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/app?x=1#top".to_owned(),
            false,
        )
        .await
        .unwrap();
    // The request is the one the command line signs: the run, no port.
    let asked = place.runner.taken("tunnel.open");
    assert_eq!(asked.len(), 1);
    assert!(asked[0].1.is_ok(), "{:?}", asked[0].1);
    assert_eq!(params_of(&asked[0]), json!({"run": "r1"}));
    // The address is read on the phone, its path, query and fragment kept.
    assert_eq!(
        opened.url,
        format!("http://localhost:{}/app?x=1#top", opened.tunnel.local_port)
    );
    assert_eq!(opened.tunnel.run, "r1");
    // The bytes cross: what the phone's local port says is what the run says.
    assert_eq!(
        fetch(opened.tunnel.local_port).await,
        "HTTP/1.0 200 OK\r\n\r\nhello from the run"
    );
    assert_eq!(place.runner.tunnel_connections.load(Ordering::SeqCst), 1);
    let view = until(&phone, "the tunnel in the view", |view| {
        view.tunnels.len() == 1
    })
    .await;
    assert_eq!(view.tunnels[0], opened.tunnel);
    drop(taken);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tunnel_listens_on_the_loopback_only() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    let opened = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/".to_owned(),
            false,
        )
        .await
        .unwrap();
    let port = opened.tunnel.local_port;
    // Reachable on 127.0.0.1, and on no other address of the phone's.
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_an_agent_shows_names_the_run_that_serves_its_port() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    let opened = phone
        .open_address(
            "server".to_owned(),
            None,
            "http://localhost:8080/docs".to_owned(),
            false,
        )
        .await
        .unwrap();
    // `run.list` was asked, then the run that reports port 8080 was named with that port.
    assert_eq!(place.runner.taken("run.list").len(), 1);
    assert_eq!(
        params_of(&place.runner.taken("tunnel.open")[0]),
        json!({"run": "r2", "port": 8080})
    );
    assert_eq!(opened.tunnel.run, "r2");
    assert_eq!(
        opened.url,
        format!("http://localhost:{}/docs", opened.tunnel.local_port)
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_of_the_web_opens_through_no_tunnel() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    let why = phone
        .open_address(
            "server".to_owned(),
            None,
            "https://example.org/a".to_owned(),
            false,
        )
        .await
        .unwrap_err();
    assert!(why.to_string().contains("open it as it is"), "{why}");
    assert!(place.runner.taken("tunnel.open").is_empty());
    assert!(!flottille_mobile::address_is_local(
        "https://example.org/a".to_owned()
    ));
    assert!(flottille_mobile::address_is_local(
        "http://127.0.0.1:3000".to_owned()
    ));
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_tap_on_the_same_address_makes_no_second_tunnel() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    let first = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/".to_owned(),
            false,
        )
        .await
        .unwrap();
    let again = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/other".to_owned(),
            false,
        )
        .await
        .unwrap();
    assert_eq!(again.tunnel, first.tunnel);
    assert_eq!(
        again.url,
        format!("http://localhost:{}/other", first.tunnel.local_port)
    );
    assert_eq!(place.runner.taken("tunnel.open").len(), 1);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_tunnel_says_the_machine_s_reason_and_opens_nothing() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    place
        .runner
        .refuse("tunnel.open", "refused: port 22 is none of run r1's");
    let why = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:22/".to_owned(),
            false,
        )
        .await
        .unwrap_err();
    assert_eq!(why.to_string(), "refused: port 22 is none of run r1's");
    assert!(phone.view().tunnels.is_empty());
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tunnel_ends_with_its_run_and_the_view_says_why() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    let opened = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/".to_owned(),
            false,
        )
        .await
        .unwrap();
    place
        .runner
        .tunnel_ends
        .send("run r1 ended".to_owned())
        .unwrap();
    let view = until(&phone, "the tunnel to end", |view| view.tunnels.is_empty()).await;
    assert_eq!(
        view.tunnels_ended,
        [flottille_mobile::TunnelEnd {
            tunnel: opened.tunnel.tunnel.clone(),
            machine: "server".to_owned(),
            run: "r1".to_owned(),
            reason: "run r1 ended".to_owned(),
        }]
    );
    // Nothing listens any more.
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", opened.tunnel.local_port))
            .await
            .is_err()
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_a_tunnel_stops_its_listener_and_tells_the_machine() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    let opened = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/".to_owned(),
            false,
        )
        .await
        .unwrap();
    phone.close_tunnel(opened.tunnel.tunnel.clone()).unwrap();
    let view = until(&phone, "the tunnel to close", |view| {
        view.tunnels.is_empty()
    })
    .await;
    assert_eq!(view.tunnels_ended[0].reason, "closed by the user");
    for _ in 0..500 {
        if place.runner.tunnel_gone.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        place.runner.tunnel_gone.load(Ordering::SeqCst),
        1,
        "the machine saw it closed"
    );
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", opened.tunnel.local_port))
            .await
            .is_err()
    );
    // A tunnel that is not held is said.
    let why = phone.close_tunnel(opened.tunnel.tunnel).unwrap_err();
    assert!(why.to_string().contains("no tunnel"), "{why}");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_still_opening_when_its_caller_goes_is_not_left_open() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    *place.runner.tunnel_delay.lock().unwrap() = Duration::from_millis(400);
    // The panel opens the page, then the user presses Back before the machine answers: the
    // coroutine is cancelled, which drops this future; the open itself runs on the core's runtime.
    let asking = tokio::spawn({
        let phone = phone.clone();
        async move {
            phone
                .open_address(
                    "server".to_owned(),
                    Some("r1".to_owned()),
                    "http://localhost:5173/".to_owned(),
                    false,
                )
                .await
        }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    asking.abort();
    // Past the machine's answer: nothing is held, nothing listens.
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(
        phone.view().tunnels.is_empty(),
        "{:?}",
        phone.view().tunnels
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_open_leaves_a_tunnel_held_before_alone() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    let held = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/".to_owned(),
            true,
        )
        .await
        .unwrap();
    // The same address again, dropped at once: it finds the tunnel held and opens none, so it
    // has none to close.
    let again = phone.open_address(
        "server".to_owned(),
        Some("r1".to_owned()),
        "http://localhost:5173/".to_owned(),
        true,
    );
    let _ = tokio::time::timeout(Duration::from_millis(0), again).await;
    assert!(still_held(&phone, &held.tunnel.tunnel, Duration::from_millis(500)).await);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tunnel_ends_with_its_link() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    let opened = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/".to_owned(),
            false,
        )
        .await
        .unwrap();
    place.runner.cut();
    let view = until(&phone, "the tunnel to end with its link", |view| {
        view.tunnels.is_empty()
    })
    .await;
    assert_eq!(view.tunnels_ended.len(), 1);
    assert_eq!(view.tunnels_ended[0].tunnel, opened.tunnel.tunnel);
    assert!(!view.tunnels_ended[0].reason.is_empty());
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_lists_the_runs_that_have_an_address_and_the_links_shown() {
    let place = Place::new().await;
    let runner = &place.runner;
    runner.emit(
        "run.started",
        json!({"agent": "a1", "run": "r1", "name": null, "line": "pnpm dev", "folder": "/w",
            "ready": "starting", "url": null, "url_error": null}),
    );
    runner.emit(
        "run.started",
        json!({"agent": "a1", "run": "r2", "name": null, "line": "cargo test", "folder": "/w",
            "ready": null, "url": null, "url_error": null}),
    );
    runner.emit(
        "run.ready",
        json!({"agent": "a1", "run": "r1", "url": "http://localhost:5173/"}),
    );
    runner.emit(
        "agent.tool_call",
        json!({"agent": "a1", "id": "w", "title": "mcp__flottille__web", "update": false,
            "raw_input": {"action": "show_link", "url": "http://localhost:5173/"}}),
    );
    runner.emit(
        "agent.link_shown",
        json!({"agent": "a1", "kind": "url", "target": "http://localhost:5173/", "title": "The app",
            "host": "localhost", "shown": null}),
    );
    runner.emit(
        "agent.link_shown",
        json!({"agent": "a1", "kind": "file", "target": "/w/report.html", "title": null,
            "host": null, "shown": "report.html"}),
    );
    runner.show(a1("auto", "idle"), None);
    runner.answer(
        "agent.tree",
        tree_of(json!([{"agent": a1("auto", "idle"), "doing": "idle",
        "waiting_on": null, "needs_user": false, "questions": []}])),
    );
    let (phone, _taken) = place.linked().await;
    phone
        .follow("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();
    let view = phone.view();
    let page = the_page(&view);
    // Only the run with an address, and each link as an entry of its own (the step that showed it
    // is not drawn): the link of the web, and the file of the machine, whose card opens its copy.
    assert_eq!(
        page.runs,
        [flottille_mobile::RunView {
            run: "r1".to_owned(),
            line: "pnpm dev".to_owned(),
            url: "http://localhost:5173/".to_owned(),
        }]
    );
    let links: Vec<(&str, &str, &str)> = page
        .entries
        .iter()
        .map(|entry| {
            (
                entry.kind.as_str(),
                entry.text.as_str(),
                entry.link.as_str(),
            )
        })
        .collect();
    assert_eq!(
        links,
        [
            ("link", "The app", "http://localhost:5173/"),
            ("link", "report.html", "/w/report.html")
        ]
    );
    // The run ends: it is no longer on the page.
    runner.emit(
        "run.ended",
        json!({"agent": "a1", "run": "r1", "state": "exited", "exit_code": 0}),
    );
    until(&phone, "the run to leave the page", |view| {
        view.conversation
            .as_ref()
            .is_some_and(|page| page.runs.is_empty())
    })
    .await;
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tunnel_listens_on_a_random_port_never_the_run_s_own() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    // The run's port is a guessable one (5173), free on this machine: it is still not the one taken,
    // for another app of the phone would find it first.
    let opened = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/".to_owned(),
            false,
        )
        .await
        .unwrap();
    assert_eq!(opened.tunnel.port, 5173);
    assert_ne!(opened.tunnel.local_port, 5173);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_carries_at_most_64_connections_at_once() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    *place.runner.tunnel_target.lock().unwrap() = Some(holding_run().await);
    let opened = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/".to_owned(),
            false,
        )
        .await
        .unwrap();
    let port = opened.tunnel.local_port;
    let mut held = Vec::new();
    for _ in 0..64 {
        held.push(
            tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .unwrap(),
        );
    }
    for _ in 0..500 {
        if place.runner.tunnel_connections.load(Ordering::SeqCst) == 64 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(place.runner.tunnel_connections.load(Ordering::SeqCst), 64);
    // The 65th is closed at once, and never reaches the machine.
    let mut past = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let mut byte = [0u8; 1];
    let read = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::io::AsyncReadExt::read(&mut past, &mut byte),
    )
    .await
    .expect("the connection past 64 is closed, not kept");
    assert!(matches!(read, Ok(0) | Err(_)), "{read:?}");
    assert_eq!(place.runner.tunnel_connections.load(Ordering::SeqCst), 64);
    // One of the 64 goes: a place is free again.
    drop(held.pop());
    let mut carried = false;
    for _ in 0..250 {
        let _again = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        if place.runner.tunnel_connections.load(Ordering::SeqCst) > 64 {
            carried = true;
            break;
        }
    }
    assert!(carried, "a connection is carried again once one went");
    place.served.stop().await;
}

/// A tunnel the machine stops being asked about: for how long the view still holds it.
async fn still_held(phone: &Core, tunnel: &str, for_how_long: Duration) -> bool {
    let end = tokio::time::Instant::now() + for_how_long;
    while tokio::time::Instant::now() < end {
        if !phone
            .view()
            .tunnels
            .iter()
            .any(|held| held.tunnel == tunnel)
        {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    true
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_for_the_browser_ends_when_it_is_idle_and_the_view_says_why() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    phone.set_browser_idle(Duration::from_millis(300));
    let opened = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/".to_owned(),
            true,
        )
        .await
        .unwrap();
    // One page load, then nothing: ended 300 ms after it.
    assert!(fetch(opened.tunnel.local_port).await.contains("hello"));
    let view = until(&phone, "the idle tunnel to end", |view| {
        view.tunnels.is_empty()
    })
    .await;
    assert!(
        view.tunnels_ended[0]
            .reason
            .starts_with("no connection for"),
        "{:?}",
        view.tunnels_ended
    );
    for _ in 0..500 {
        if place.runner.tunnel_gone.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(place.runner.tunnel_gone.load(Ordering::SeqCst), 1);
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", opened.tunnel.local_port))
            .await
            .is_err()
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_for_the_browser_is_not_idle_while_a_connection_is_open() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    *place.runner.tunnel_target.lock().unwrap() = Some(holding_run().await);
    phone.set_browser_idle(Duration::from_millis(300));
    let opened = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/".to_owned(),
            true,
        )
        .await
        .unwrap();
    let held = tokio::net::TcpStream::connect(("127.0.0.1", opened.tunnel.local_port))
        .await
        .unwrap();
    assert!(still_held(&phone, &opened.tunnel.tunnel, Duration::from_millis(900)).await);
    // Its last connection goes: the idle time runs from then.
    drop(held);
    until(&phone, "the tunnel to end once idle", |view| {
        view.tunnels.is_empty()
    })
    .await;
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_of_the_app_has_no_idle_end() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    phone.set_browser_idle(Duration::from_millis(200));
    let opened = phone
        .open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/".to_owned(),
            false,
        )
        .await
        .unwrap();
    assert!(still_held(&phone, &opened.tunnel.tunnel, Duration::from_millis(800)).await);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_and_the_browser_never_share_a_tunnel() {
    let place = Place::new().await;
    let (phone, _taken) = with_a_run(&place).await;
    let open = |browser| {
        phone.open_address(
            "server".to_owned(),
            Some("r1".to_owned()),
            "http://localhost:5173/".to_owned(),
            browser,
        )
    };
    let app = open(false).await.unwrap();
    let browser = open(true).await.unwrap();
    assert_ne!(app.tunnel.tunnel, browser.tunnel.tunnel);
    assert_ne!(app.tunnel.local_port, browser.tunnel.local_port);
    // Each use finds its own again.
    assert_eq!(open(false).await.unwrap().tunnel, app.tunnel);
    assert_eq!(open(true).await.unwrap().tunnel, browser.tunnel);
    // The app closes its own: the browser's stays.
    phone.close_tunnel(app.tunnel.tunnel.clone()).unwrap();
    until(&phone, "the app's tunnel to close", |view| {
        view.tunnels.len() == 1
    })
    .await;
    assert!(still_held(&phone, &browser.tunnel.tunnel, Duration::from_millis(200)).await);
    place.served.stop().await;
}

/// The runner `server` with a session `a1` whose child `c1` holds the request 7 for the user, and
/// the row 12 of its notification centre about it; the phone linked to it.
async fn a_request_held(place: &Place) -> Arc<Core> {
    place.runner.answer(
        "agent.list",
        json!({"agents": [
            {"id": "a1", "project": "app", "title": "Fix the login", "state": "idle", "parent": null},
            {"id": "c1", "project": "app", "title": "Run the tests", "state": "working", "parent": "a1"},
        ]}),
    );
    place.runner.answer(
        "notifications.list",
        json!({"notifications": [{"id": 12, "at": 1, "kind": "request", "session": "a1",
            "project": "app", "workspace": null, "title": "Request #7 waits for you",
            "excerpt": "Run make", "read_at": null, "resolved": false, "needs_you": true,
            "request": 7, "words": "a1b2"}],
            "unread": {"needs_you": 1, "new": 0}}),
    );
    let (phone, _taken) = place.linked().await;
    place.runner.emit(
        "approval.requested",
        json!({"number": 7, "agent": "c1", "tool": "command", "held_by": "user"}),
    );
    until(&phone, "the request held", |view| view.requests.len() == 1).await;
    phone
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_notice_is_in_the_view_with_the_request_to_answer() {
    let place = Place::new().await;
    let phone = a_request_held(&place).await;
    place
        .runner
        .notify(json!({"kind": "request", "notification": 12, "session": "a1"}))
        .await;
    let view = until(&phone, "the notice in the view", |view| {
        !view.notices.is_empty()
    })
    .await;
    let notice = &view.notices[0];
    assert_eq!(
        (
            notice.machine.as_str(),
            notice.notification,
            notice.kind.as_str()
        ),
        ("server", 12, "request")
    );
    assert_eq!(notice.session, "a1");
    assert_eq!(notice.title, "Request #7 waits for you");
    assert_eq!(notice.excerpt, "Run make");
    // The request of the session's tree that waits: what Allow and Deny answer, and the words
    // Allow is to.
    assert_eq!((notice.request, notice.words.as_str()), (7, "a1b2"));
    // A runner of before does not say what it offers: both, as it was.
    assert!(notice.allows && notice.denies && notice.choices.is_empty());
    // The row was read from the runner, after the one before it.
    let listed = place.runner.taken("notifications.list");
    assert_eq!(
        serde_json::from_str::<Value>(listed[0].0["signed"]["params"].as_str().unwrap()).unwrap(),
        json!({"after": 11, "limit": 1})
    );
    // Another request of the tree waits too: the notice names its own, so it still answers 7.
    place.runner.emit(
        "approval.requested",
        json!({"number": 8, "agent": "a1", "tool": "command", "held_by": "user"}),
    );
    let view = until(&phone, "the second request held", |view| {
        view.requests.len() == 2
    })
    .await;
    assert_eq!(view.notices[0].request, 7);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_answered_elsewhere_then_a_new_one_never_moves_the_notice() {
    let place = Place::new().await;
    let phone = a_request_held(&place).await;
    place
        .runner
        .notify(json!({"kind": "request", "notification": 12, "session": "a1"}))
        .await;
    until(&phone, "the notice in the view", |view| {
        !view.notices.is_empty()
    })
    .await;
    // 7 is answered at the desk and its dismissal never reaches the phone; 9 then waits alone in
    // the same tree.
    place
        .runner
        .emit("approval.decided", json!({"number": 7, "agent": "c1"}));
    place.runner.emit(
        "approval.requested",
        json!({"number": 9, "agent": "c1", "tool": "command", "held_by": "user"}),
    );
    let view = until(&phone, "9 alone held", |view| {
        view.requests.len() == 1 && view.requests[0].number == 9
    })
    .await;
    // Allow on the notification of 7 must never answer 9.
    assert_eq!(view.notices[0].request, 7);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dismissed_notice_leaves_the_view_and_is_said_dismissed() {
    let place = Place::new().await;
    let phone = a_request_held(&place).await;
    place
        .runner
        .notify(json!({"kind": "request", "notification": 12, "session": "a1"}))
        .await;
    until(&phone, "the notice in the view", |view| {
        !view.notices.is_empty()
    })
    .await;
    place
        .runner
        .notify(json!({"kind": "dismissed", "notification": 12, "session": "a1"}))
        .await;
    let view = until(&phone, "the notice dismissed", |view| {
        view.notices.is_empty()
    })
    .await;
    let dismissed: Vec<(&str, u64)> = view
        .dismissed
        .iter()
        .map(|gone| (gone.machine.as_str(), gone.notification))
        .collect();
    assert_eq!(dismissed, vec![("server", 12)]);
    place.served.stop().await;
}

/// A session as `agent.list` gives it, about `subject`, named by `titled_by`.
fn about(id: &str, titled_by: Value, subject: Value) -> Value {
    json!({"id": id, "project": "app", "title": "Fix the login", "state": "idle",
        "created_at": 1, "titled_by": titled_by, "subject": subject})
}

/// What a session's row is given: its agent, its subject's kind, key and words, and `renamed`.
type Said = (String, Option<(String, String, String)>, bool);

#[tokio::test(flavor = "multi_thread")]
async fn the_mobile_view_carries_a_session_s_subject() {
    let ticket = json!({"kind": "ticket", "key": "SHOP-60", "title": "Refunds in the export",
        "from": "a ticket it changed", "last": null, "pull_request": null});
    let untitled = json!({"kind": "pull_request", "key": "#12", "title": null,
        "from": "a pull request it opened", "last": null, "pull_request": null});
    let free = json!({"kind": "free", "key": null, "title": null, "from": "what it last held",
        "last": "SHOP-60 done", "pull_request": null});
    let place = Place::new().await;
    place.runner.answer(
        "agent.list",
        json!({"agents": [
            about("a1", Value::Null, ticket.clone()),
            about("a2", json!("agent"), untitled),
            about("a3", Value::Null, free.clone()),
            about("a4", json!("user"), ticket.clone()),
            about("a5", Value::Null, Value::Null),
        ]}),
    );
    let (phone, _taken) = place.linked().await;

    fn said(view: &ViewState) -> Vec<Said> {
        let mut said: Vec<_> = view
            .projects
            .iter()
            .flat_map(|project| &project.sessions)
            .map(|session| {
                let subject = session.subject.as_ref().map(|subject| {
                    (
                        subject.kind.clone(),
                        subject.key.clone(),
                        subject.line.clone(),
                    )
                });
                (session.agent.clone(), subject, session.renamed)
            })
            .collect();
        said.sort();
        said
    }
    let row = |agent: &str, subject: Option<(&str, &str, &str)>, renamed: bool| {
        let subject =
            subject.map(|(kind, key, line)| (kind.to_owned(), key.to_owned(), line.to_owned()));
        (agent.to_owned(), subject, renamed)
    };
    let refunds = Some(("ticket", "SHOP-60", "Refunds in the export"));
    let nothing = Some(("free", "", "Free · nothing in hand"));
    let listed = vec![
        row("a1", refunds, false),
        row("a2", Some(("pull_request", "#12", "#12")), false),
        row("a3", nothing, false),
        row("a4", refunds, true),
        row("a5", None, false),
    ];
    until(&phone, "the subjects listed", |view| said(view) == listed).await;

    // It follows the events: a change of subject, one that leaves none, a rename by the user; an
    // update that says nothing of the subject, and an agent's own title, leave the row as it was.
    let runner = &place.runner;
    runner.emit("agent.updated", json!({"agent": "a1", "subject": free}));
    runner.emit("agent.updated", json!({"agent": "a2", "tools": []}));
    runner.emit("agent.updated", json!({"agent": "a3", "subject": null}));
    runner.emit("agent.updated", json!({"agent": "a5", "subject": ticket}));
    runner.emit(
        "agent.titled",
        json!({"agent": "a2", "title": "Named by it", "by": "agent"}),
    );
    runner.emit(
        "agent.titled",
        json!({"agent": "a5", "title": "Mine", "by": "user"}),
    );
    let followed = vec![
        row("a1", nothing, false),
        row("a2", Some(("pull_request", "#12", "#12")), false),
        row("a3", None, false),
        row("a4", refunds, true),
        row("a5", refunds, true),
    ];
    until(&phone, "the subjects followed", |view| {
        said(view) == followed
    })
    .await;
    place.served.stop().await;
}

/// A session as `agent.list` gives it, waiting on someone else as `blocked` says.
fn waiting(id: &str, blocked: Value) -> Value {
    json!({"id": id, "project": "app", "title": "Fix the login", "state": "idle",
        "created_at": 1, "blocked": blocked})
}

/// What a session's row is given of its wait: its agent, and who, what for and since when.
type Wait = (String, Option<(Vec<String>, String, u64)>);

#[tokio::test(flavor = "multi_thread")]
async fn the_mobile_view_carries_a_session_s_wait() {
    let maya = json!({"by": ["Maya"], "why": "review of #12",
        "on": {"kind": "pull_request", "repository": "api", "number": 12}, "since": 1_700});
    let both = json!({"by": ["Maya", "Noor"], "why": "ticket SHOP-12",
        "on": {"kind": "ticket", "key": "SHOP-12"}, "since": 2_400});
    let place = Place::new().await;
    place.runner.answer(
        "agent.list",
        json!({"agents": [waiting("a1", maya), waiting("a2", Value::Null)]}),
    );
    let (phone, _taken) = place.linked().await;

    fn said(view: &ViewState) -> Vec<Wait> {
        let mut said: Vec<_> = view
            .projects
            .iter()
            .flat_map(|project| &project.sessions)
            .map(|session| {
                let wait = session
                    .blocked
                    .as_ref()
                    .map(|wait| (wait.by.clone(), wait.why.clone(), wait.since));
                (session.agent.clone(), wait)
            })
            .collect();
        said.sort();
        said
    }
    let row = |agent: &str, wait: Option<(&[&str], &str, u64)>| {
        let wait = wait.map(|(by, why, since)| {
            (
                by.iter().map(|name| (*name).to_owned()).collect(),
                why.to_owned(),
                since,
            )
        });
        (agent.to_owned(), wait)
    };
    let listed = vec![
        row("a1", Some((&["Maya"], "review of #12", 1_700))),
        row("a2", None),
    ];
    until(&phone, "the waits listed", |view| said(view) == listed).await;

    // `agent.blocked` says each change: the review came for one, the other now waits on two people.
    let runner = &place.runner;
    runner.emit("agent.blocked", json!({"agent": "a1", "blocked": null}));
    runner.emit("agent.blocked", json!({"agent": "a2", "blocked": both}));
    let followed = vec![
        row("a1", None),
        row("a2", Some((&["Maya", "Noor"], "ticket SHOP-12", 2_400))),
    ];
    until(&phone, "the waits followed", |view| said(view) == followed).await;
    place.served.stop().await;
}

/// The network between the phone and its hub, which a test cuts and mends: each dial of the phone
/// is counted; cut, it ends every connection it carries and takes no new one (the dial fails).
struct Road {
    address: SocketAddr,
    up: Arc<std::sync::atomic::AtomicBool>,
    /// When each dial came, in order.
    dials: Arc<Mutex<Vec<tokio::time::Instant>>>,
    cuts: tokio::sync::broadcast::Sender<()>,
    /// How many of the next dials it takes and never answers: a hub that hangs.
    hangs: Arc<AtomicUsize>,
    /// How long a connection it carries lasts, when it ends them: a hub that drops the phone at
    /// once.
    lifetime: Arc<Mutex<Option<Duration>>>,
}

impl Road {
    async fn to(hub: SocketAddr) -> Road {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let road = Road {
            address: listener.local_addr().unwrap(),
            up: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            dials: Arc::default(),
            cuts: tokio::sync::broadcast::channel(4).0,
            hangs: Arc::default(),
            lifetime: Arc::default(),
        };
        let (up, dials, cuts) = (road.up.clone(), road.dials.clone(), road.cuts.clone());
        let (hangs, lifetime) = (road.hangs.clone(), road.lifetime.clone());
        tokio::spawn(async move {
            while let Ok((mut phone, _)) = listener.accept().await {
                dials.lock().unwrap().push(tokio::time::Instant::now());
                if !up.load(Ordering::SeqCst) {
                    continue;
                }
                let mut cut = cuts.subscribe();
                let hang = hangs
                    .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                        left.checked_sub(1)
                    })
                    .is_ok();
                let lasts = lifetime.lock().unwrap().unwrap_or(Duration::MAX);
                tokio::spawn(async move {
                    if hang {
                        // Held open, never a word.
                        let _ = cut.recv().await;
                        drop(phone);
                        return;
                    }
                    let Ok(mut hub) = tokio::net::TcpStream::connect(hub).await else {
                        return;
                    };
                    tokio::select! {
                        _ = tokio::io::copy_bidirectional(&mut phone, &mut hub) => {}
                        _ = cut.recv() => {}
                        _ = tokio::time::sleep(lasts) => {}
                    }
                });
            }
        });
        road
    }

    fn cut(&self) {
        self.up.store(false, Ordering::SeqCst);
        let _ = self.cuts.send(());
    }

    fn mend(&self) {
        self.up.store(true, Ordering::SeqCst);
    }

    /// The next `count` dials are taken and never answered.
    fn hang(&self, count: usize) {
        self.hangs.store(count, Ordering::SeqCst);
    }

    /// From now on each connection it carries ends after `lasts`.
    fn lasting(&self, lasts: Duration) {
        *self.lifetime.lock().unwrap() = Some(lasts);
    }

    fn dials(&self) -> Vec<tokio::time::Instant> {
        self.dials.lock().unwrap().clone()
    }

    /// Until `count` dials came, within 20 s.
    async fn dialled(&self, count: usize) {
        tokio::time::timeout(Duration::from_secs(20), async {
            while self.dials().len() < count {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{count} dials within 20 s: {}", self.dials().len()));
    }
}

/// A hub with its runner `server`, and a phone that joined it over a road it then connects
/// through, linked to `server`.
async fn linked_by_road() -> (Place, Road, Arc<Core>, Arc<Taken>) {
    let place = Place::new().await;
    let road = Road::to(place.served.address()).await;
    let phone = place.phone();
    place
        .joined_by(&phone, place.pair_code_at(road.address))
        .await;
    let taken = Arc::new(Taken::default());
    connected(&phone, taken.clone(), &place.runner).await;
    (place, road, phone, taken)
}

/// Whether the view says the phone dials its hub again, and why.
fn reconnecting(view: &ViewState) -> bool {
    view.reconnecting && !view.hub.is_empty()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_control_session_ended_by_the_network_is_dialled_again_and_the_app_reconnects_without_leaving_the_foreground()
 {
    let (place, road, phone, taken) = linked_by_road().await;
    say(&place.runner, "before");
    taken
        .until("the first event", |texts| texts == ["before"])
        .await;
    let watches = place.runner.watching.load(Ordering::SeqCst);

    // The network goes: the session ends, and the view says the phone dials its hub again, why
    // under it.
    road.cut();
    let view = until(&phone, "reconnecting said", reconnecting).await;
    assert!(view.hub.contains("ended"), "{}", view.hub);
    say(&place.runner, "meanwhile");

    // It comes back: the phone dials again by itself, its runner linked as at a first connect,
    // its events resumed where they stopped.
    road.mend();
    until(&phone, "the hub reached again", |view| {
        view.hub.is_empty()
            && !view.reconnecting
            && view
                .machines
                .iter()
                .any(|machine| machine.name == "server" && machine.online)
    })
    .await;
    place.runner.watched_after(watches).await;
    say(&place.runner, "after");
    taken
        .until("the events of the gap, then the new one", |texts| {
            texts == ["before", "meanwhile", "after"]
        })
        .await;
    phone
        .request(
            "server".to_owned(),
            "project.list".to_owned(),
            "{}".to_owned(),
        )
        .await
        .unwrap();
    phone.presence(true).await.unwrap();
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wait_grows_while_the_hub_cannot_be_reached_and_a_network_change_dials_at_once() {
    let (place, road, phone, _taken) = linked_by_road().await;
    let before = road.dials().len();
    road.cut();
    // Five dials that fail: 250 ms, 500 ms, 1 s, 2 s between them; the next in 4 s.
    road.dialled(before + 5).await;
    let dials = road.dials()[before..].to_vec();
    let gaps: Vec<Duration> = dials.windows(2).map(|two| two[1] - two[0]).collect();
    assert!(
        gaps.windows(2).all(|two| two[1] > two[0]),
        "the wait grows: {gaps:?}"
    );
    assert!(gaps[3] >= Duration::from_millis(1500), "{gaps:?}");
    let view = phone.view();
    assert!(reconnecting(&view), "{view:#?}");

    // Android says the network changed: the phone dials at once, not at the end of its wait.
    road.mend();
    let changed = tokio::time::Instant::now();
    phone.network_changed();
    until(&phone, "the hub reached again", |view| {
        view.hub.is_empty() && !view.reconnecting
    })
    .await;
    assert!(
        changed.elapsed() < Duration::from_secs(3),
        "reached {:?} after the change",
        changed.elapsed()
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_that_refuses_the_phone_is_not_dialled_again() {
    let (place, road, phone, _taken) = linked_by_road().await;
    place
        .served
        .with_hub(|hub| hub.remove("phone").map(drop))
        .unwrap();
    // The hub ends the session of a device it removed, and refuses it when it dials again: said,
    // and not dialled again.
    let view = until(&phone, "the hub's refusal said", |view| {
        view.hub.contains("not one of this hub's members") && !view.reconnecting
    })
    .await;
    assert!(!view.hub.is_empty());
    let dials = road.dials().len();
    phone.network_changed();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(road.dials().len(), dials, "dialled again after a refusal");
    assert!(!phone.view().reconnecting);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_in_the_background_dials_nothing() {
    let (place, road, phone, _taken) = linked_by_road().await;
    road.cut();
    until(&phone, "reconnecting said", reconnecting).await;
    // The app goes to the background: no dial, whatever the network does.
    phone.disconnect();
    let dials = road.dials().len();
    road.mend();
    phone.network_changed();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(road.dials().len(), dials, "dialled in the background");
    place.served.stop().await;
}

/// A hub and its runner `server`, and a phone that joined it over a road, not connected yet.
async fn joined_by_road() -> (Place, Road, Arc<Core>) {
    let place = Place::new().await;
    let road = Road::to(place.served.address()).await;
    let phone = place.phone();
    place
        .joined_by(&phone, place.pair_code_at(road.address))
        .await;
    (place, road, phone)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_ended_while_its_first_dial_hangs_dials_nothing_afterwards() {
    let (place, road, phone) = joined_by_road().await;
    road.hang(1);
    let before = road.dials().len();
    let connecting = tokio::spawn({
        let phone = phone.clone();
        async move { phone.connect(Arc::new(Taken::default())).await }
    });
    road.dialled(before + 1).await;
    // The app goes to the background while the hub does not answer.
    phone.disconnect();
    let ended = tokio::time::timeout(Duration::from_secs(20), connecting)
        .await
        .expect("the first dial gives up within 20 s")
        .unwrap();
    assert!(ended.is_err(), "a connection ended is not made");
    let dials = road.dials().len();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(road.dials().len(), dials, "dialled after the app left");
    let view = phone.view();
    assert!(!view.reconnecting, "{view:#?}");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn of_two_connects_in_a_row_the_second_stays_live() {
    let (place, road, phone) = joined_by_road().await;
    road.hang(1);
    let before = road.dials().len();
    let first = Arc::new(Taken::default());
    let connecting = tokio::spawn({
        let (phone, first) = (phone.clone(), first.clone());
        async move { phone.connect(first).await }
    });
    road.dialled(before + 1).await;
    // The app comes back before the first dial gave up: the second connection is the one.
    let second = Arc::new(Taken::default());
    connected(&phone, second.clone(), &place.runner).await;
    let ended = tokio::time::timeout(Duration::from_secs(20), connecting)
        .await
        .expect("the first dial gives up within 20 s")
        .unwrap();
    assert!(ended.is_err(), "the connection replaced is not made");
    say(&place.runner, "after");
    second
        .until("the event on the second connection", |texts| {
            texts == ["after"]
        })
        .await;
    assert!(first.texts().is_empty(), "{:?}", first.texts());
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_that_drops_the_phone_at_once_is_dialled_with_growing_waits() {
    let (place, road, phone, _taken) = linked_by_road().await;
    // Each session is made, then ends half a second later.
    road.lasting(Duration::from_millis(500));
    road.cut();
    road.mend();
    let before = road.dials().len();
    road.dialled(before + 5).await;
    let dials = road.dials()[before..].to_vec();
    let gaps: Vec<Duration> = dials.windows(2).map(|two| two[1] - two[0]).collect();
    assert!(
        gaps.windows(2).all(|two| two[1] > two[0]),
        "the wait grows: {gaps:?}"
    );
    assert!(gaps[3] >= Duration::from_millis(2000), "{gaps:?}");
    drop(phone);
    place.served.stop().await;
}

/// The rows `numbers` of the runner's notification centre, each a request that waits for the user:
/// what the phone reads back of a notice.
fn requests_in_the_centre(runner: &Runner, numbers: &[u64]) {
    let rows: Vec<Value> = numbers
        .iter()
        .map(|number| {
            json!({"id": number, "at": 1, "kind": "request", "session": "a1", "project": "app",
                "workspace": null, "title": format!("Request #{number} waits for you"),
                "excerpt": "Run make", "read_at": null, "resolved": false, "needs_you": true,
                "request": number})
        })
        .collect();
    runner.answer(
        "notifications.list",
        json!({"notifications": rows, "unread": {"needs_you": numbers.len(), "new": 0}}),
    );
}

/// The numbers of the notices the view holds.
fn noticed(view: &ViewState) -> Vec<u64> {
    view.notices
        .iter()
        .map(|notice| notice.notification)
        .collect()
}

/// The road cut, then mended once the runner told `notices` meanwhile: the phone back, its runner
/// linked again.
async fn away_while(place: &Place, road: &Road, phone: &Core, notices: &[Value]) {
    road.cut();
    until(phone, "reconnecting said", reconnecting).await;
    for notice in notices {
        place.runner.notify(notice.clone()).await;
    }
    road.mend();
    phone.network_changed();
    until(phone, "the hub reached again", |view| {
        view.hub.is_empty()
            && !view.reconnecting
            && view
                .machines
                .iter()
                .any(|machine| machine.name == "server" && machine.online)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_made_while_the_phone_was_disconnected_is_notified_once_it_reconnects() {
    let (place, road, phone, _taken) = linked_by_road().await;
    requests_in_the_centre(&place.runner, &[12]);
    away_while(
        &place,
        &road,
        &phone,
        &[json!({"kind": "request", "notification": 12, "session": "a1"})],
    )
    .await;
    let view = until(&phone, "the missed notice in the view", |view| {
        noticed(view) == [12]
    })
    .await;
    assert_eq!(view.notices[0].title, "Request #12 waits for you");
    assert_eq!(view.notices[0].request, 12);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_answered_at_the_desk_meanwhile_is_not_notified() {
    let (place, road, phone, _taken) = linked_by_road().await;
    requests_in_the_centre(&place.runner, &[12, 13]);
    // 12 is told, then answered at the desk, while the phone is away; 13 still waits.
    away_while(
        &place,
        &road,
        &phone,
        &[
            json!({"kind": "request", "notification": 12, "session": "a1"}),
            json!({"kind": "dismissed", "notification": 12, "session": "a1"}),
            json!({"kind": "request", "notification": 13, "session": "a1"}),
        ],
    )
    .await;
    until(&phone, "13 in the view", |view| noticed(view).contains(&13)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(noticed(&phone.view()), [13]);
    // Never read back: the phone did not handle it at all.
    let read: Vec<Value> = place
        .runner
        .taken("notifications.list")
        .iter()
        .map(|took| serde_json::from_str(took.0["signed"]["params"].as_str().unwrap()).unwrap())
        .collect();
    assert_eq!(read, [json!({"after": 12, "limit": 1})]);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_notice_is_never_shown_twice_after_several_reconnects() {
    let (place, road, phone, _taken) = linked_by_road().await;
    requests_in_the_centre(&place.runner, &[12, 13, 14, 15]);
    place
        .runner
        .notify(json!({"kind": "request", "notification": 12, "session": "a1"}))
        .await;
    until(&phone, "12 in the view", |view| noticed(view) == [12]).await;
    // 13 is told while the phone is away; then the session ends twice more.
    away_while(
        &place,
        &road,
        &phone,
        &[json!({"kind": "request", "notification": 13, "session": "a1"})],
    )
    .await;
    until(&phone, "13 in the view", |view| noticed(view) == [12, 13]).await;
    away_while(&place, &road, &phone, &[]).await;
    away_while(&place, &road, &phone, &[]).await;
    place
        .runner
        .notify(json!({"kind": "request", "notification": 14, "session": "a1"}))
        .await;
    until(&phone, "14 in the view", |view| {
        noticed(view) == [12, 13, 14]
    })
    .await;
    // Each read back once: none handled again.
    assert_eq!(place.runner.taken("notifications.list").len(), 3);

    // The app is gone and starts again: what it handled before is not shown again.
    phone.disconnect();
    drop(phone);
    let phone = place.phone();
    connected(&phone, Arc::new(Taken::default()), &place.runner).await;
    place
        .runner
        .notify(json!({"kind": "request", "notification": 15, "session": "a1"}))
        .await;
    until(&phone, "15 in the view", |view| noticed(view).contains(&15)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(noticed(&phone.view()), [15]);
    assert_eq!(place.runner.taken("notifications.list").len(), 4);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_answered_at_the_desk_whose_dismissal_was_lost_is_not_shown_once_back() {
    let (place, road, phone, _taken) = linked_by_road().await;
    // 12 was answered at the desk, and its dismissal never reached the hub (the runner's session
    // to it was down, or the runner started again): only its row says so. 13 still waits.
    place.runner.answer(
        "notifications.list",
        json!({"notifications": [
            {"id": 12, "at": 1, "kind": "request", "session": "a1", "project": "app",
                "workspace": null, "title": "Request #12 waits for you", "excerpt": "Run make",
                "read_at": 2, "resolved": true, "needs_you": true, "request": 12},
            {"id": 13, "at": 1, "kind": "request", "session": "a1", "project": "app",
                "workspace": null, "title": "Request #13 waits for you", "excerpt": "Run make",
                "read_at": null, "resolved": false, "needs_you": true, "request": 13},
        ], "unread": {"needs_you": 1, "new": 0}}),
    );
    away_while(
        &place,
        &road,
        &phone,
        &[
            json!({"kind": "request", "notification": 12, "session": "a1"}),
            json!({"kind": "request", "notification": 13, "session": "a1"}),
        ],
    )
    .await;
    until(&phone, "13 in the view", |view| noticed(view).contains(&13)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(noticed(&phone.view()), [13]);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_notice_whose_row_could_not_be_read_is_read_again_when_the_hub_sends_it_again() {
    let (place, road, phone, _taken) = linked_by_road().await;
    requests_in_the_centre(&place.runner, &[12]);
    place
        .runner
        .refuse("notifications.list", "the store is busy");
    place
        .runner
        .notify(json!({"kind": "request", "notification": 12, "session": "a1"}))
        .await;
    until(&phone, "12 in the view, unread", |view| {
        noticed(view) == [12]
    })
    .await;
    // The runner reads its centre again; the session to the hub ends and comes back.
    place
        .runner
        .refusals
        .lock()
        .unwrap()
        .remove("notifications.list");
    away_while(&place, &road, &phone, &[]).await;
    let view = until(&phone, "12 read back", |view| {
        view.notices
            .iter()
            .any(|notice| notice.title == "Request #12 waits for you")
    })
    .await;
    assert_eq!(noticed(&view), [12]);
    place.served.stop().await;
}

// ---- A new session from the phone (#1768): any project of any machine, the window's method ----

/// The projects the New session sheet lists, as `(machine, project)`, in order.
fn listed(view: &ViewState) -> Vec<(String, String)> {
    view.listed
        .iter()
        .map(|project| (project.machine.clone(), project.name.clone()))
        .collect()
}

fn pair(machine: &str, project: &str) -> (String, String) {
    (machine.to_owned(), project.to_owned())
}

/// `phone` linked to `runner` too, another machine of the list.
async fn linked_to(phone: &Core, runner: &Runner) {
    until(phone, "the other runner online", |view| {
        view.machines
            .iter()
            .any(|machine| machine.name == runner.name && machine.online)
    })
    .await;
}

fn projects_of(names: &[&str]) -> Value {
    json!({"projects": names.iter().map(|name| json!({"name": name, "folder": format!("/work/{name}")})).collect::<Vec<_>>(), "errors": []})
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phone_starts_a_session_in_a_project_with_no_session_yet_on_this_machine_and_on_another()
 {
    let place = Place::new().await;
    place.runner.answer("project.list", projects_of(&["atlas"]));
    place.runner.answer(
        "agent.start",
        json!({"agent": {"id": "s1", "title": "Fix the login"}, "after": 3}),
    );
    let laptop = place.runner("laptop", 2).await;
    laptop.answer("project.list", projects_of(&["shop"]));
    laptop.answer("agent.start", json!({"agent": {"id": "l1"}, "after": 1}));
    let (phone, _taken) = place.linked().await;
    linked_to(&phone, &laptop).await;
    until(&phone, "both machines' projects listed", |view| {
        listed(view).contains(&pair("server", "atlas"))
            && listed(view).contains(&pair("laptop", "shop"))
    })
    .await;

    let started = phone
        .start(
            "server".to_owned(),
            "atlas".to_owned(),
            None,
            Some("claude".to_owned()),
            Some("opus".to_owned()),
            None,
            "auto".to_owned(),
            "Fix the login\nand its test".to_owned(),
        )
        .await
        .unwrap();
    assert_eq!(started, "s1");
    // The window's own method and parameters (`actions.rs`, `start_params`), on the project's
    // machine, signed by the phone.
    let took = place.runner.taken("agent.start");
    assert_eq!(took.len(), 1);
    assert!(took[0].1.is_ok(), "{:?}", took[0].1);
    assert_eq!(
        params_of(&took[0]),
        json!({"project": "atlas", "workspace": null, "provider": "claude", "model": "opus",
            "effort": null, "gate_mode": "auto", "message": "Fix the login\nand its test"})
    );
    assert!(laptop.taken("agent.start").is_empty());
    // Under its project at once, before its machine's event says more.
    let view = phone.view();
    let atlas = view
        .projects
        .iter()
        .find(|p| p.name == "atlas")
        .expect("atlas listed");
    assert_eq!(atlas.sessions[0].agent, "s1");
    assert_eq!(atlas.sessions[0].machine, "server");

    // On another machine, in one of its workspaces, the same way.
    let started = phone
        .start(
            "laptop".to_owned(),
            "shop".to_owned(),
            Some("checkout".to_owned()),
            None,
            None,
            None,
            "ask".to_owned(),
            "Refunds".to_owned(),
        )
        .await
        .unwrap();
    assert_eq!(started, "l1");
    let took = laptop.taken("agent.start");
    assert_eq!(
        params_of(&took[0]),
        json!({"project": "shop", "workspace": "checkout", "provider": null, "model": null,
            "effort": null, "gate_mode": "ask", "message": "Refunds"})
    );
    assert_eq!(place.runner.taken("agent.start").len(), 1);
    let view = phone.view();
    let shop = view
        .projects
        .iter()
        .find(|p| p.name == "shop")
        .expect("shop listed");
    assert_eq!(
        (
            shop.sessions[0].machine.as_str(),
            shop.sessions[0].agent.as_str()
        ),
        ("laptop", "l1")
    );
    place.served.stop().await;
}

/// #2481: a runner with more sessions than one answer holds shows them all on the phone.
#[tokio::test(flavor = "multi_thread")]
async fn a_list_of_several_answers_is_read_whole_on_the_phone() {
    let place = Place::new().await;
    let session = |id: &str| {
        json!({"id": id, "depth": 0, "title": id, "project": "atlas", "state": "idle",
            "created_at": 100})
    };
    place.runner.answer(
        "agent.list",
        json!({"pages": [
            {"agents": [session("a1"), session("a2")], "more": true, "cursor": "1"},
            {"agents": [session("a3")], "more": false},
        ]}),
    );
    let (phone, _taken) = place.linked().await;
    let view = until(&phone, "every session", |view| {
        view.projects
            .iter()
            .any(|project| project.sessions.len() == 3)
    })
    .await;
    assert!(view.said.is_empty(), "{:?}", view.said);
    place.served.stop().await;
}

/// #2481: a list whose second page is refused adds to the cards known and drops none, and says so
/// once, however many times it is read.
#[tokio::test(flavor = "multi_thread")]
async fn a_list_refused_half_way_drops_no_card_and_is_said_once() {
    let place = Place::new().await;
    let card = |number: u64| {
        json!({"number": number, "agent": "a1", "tool": "run", "call": {"line": "make"},
            "reasons": [], "class": "base", "kind": "call", "says": [], "judgement": null,
            "held_by": "user", "created_at": number})
    };
    place
        .runner
        .answer("approval.list", json!({"requests": [card(1), card(2)]}));
    let (phone, _taken) = place.linked().await;
    until(&phone, "both cards", |view| view.requests.len() == 2).await;

    place.runner.answer(
        "approval.list",
        json!({"pages": [
            {"requests": [card(1), card(3)], "more": true, "cursor": "1"},
            {"refused": "the store is busy"},
        ]}),
    );
    place
        .runner
        .emit("approval.reworded", json!({"number": 1, "agent": "a1"}));
    let view = until(&phone, "the card it gave", |view| view.requests.len() == 3).await;
    let said = [
        "server: The requests that wait for you could not be read: the store is busy".to_owned(),
    ];
    assert_eq!(view.said, said);

    // Read again, with another card: nothing more is said.
    place.runner.answer(
        "approval.list",
        json!({"pages": [
            {"requests": [card(4)], "more": true, "cursor": "1"},
            {"refused": "the store is busy"},
        ]}),
    );
    place
        .runner
        .emit("approval.reworded", json!({"number": 1, "agent": "a1"}));
    let view = until(&phone, "the next card", |view| view.requests.len() == 4).await;
    assert_eq!(view.said, said);
    place.served.stop().await;
}

/// #2481: a runner of a released version, which cannot give the rest, is read as before, and the
/// phone says what is missing.
#[tokio::test(flavor = "multi_thread")]
async fn a_released_runner_that_cannot_give_the_rest_is_said_on_the_phone() {
    let place = Place::new().await;
    place.runner.answer(
        "agent.list",
        json!({"released": true, "more": true, "agents": [{"id": "a1", "parent": null,
            "depth": 0, "title": "Notes", "project": "atlas", "state": "idle",
            "created_at": 100}]}),
    );
    let (phone, _taken) = place.linked().await;
    let view = until(&phone, "the session it gave", |view| {
        view.projects
            .iter()
            .any(|project| project.sessions.len() == 1)
    })
    .await;
    assert_eq!(
        view.said,
        [
            "server: Some sessions are not shown: the Flottille of that machine is too old to give \
             them all. Update it there to see them."
        ]
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_project_list_holds_every_project_of_every_machine_most_recent_first() {
    let place = Place::new().await;
    place
        .runner
        .answer("project.list", projects_of(&["atlas", "beta", "zephyr"]));
    place.runner.answer(
        "agent.list",
        json!({"agents": [
            {"id": "z1", "parent": null, "depth": 0, "title": "Old", "project": "zephyr",
                "state": "idle", "created_at": 100, "exchanged_at": 500},
            {"id": "b1", "parent": null, "depth": 0, "title": "New", "project": "beta",
                "state": "idle", "created_at": 200, "exchanged_at": 900},
        ]}),
    );
    let laptop = place.runner("laptop", 2).await;
    laptop.answer("project.list", projects_of(&["atlas"]));
    let (phone, _taken) = place.linked().await;
    linked_to(&phone, &laptop).await;
    let view = until(&phone, "both machines' projects listed", |view| {
        view.listed.len() == 4
    })
    .await;
    // The most recent first; those with no session yet after, by name, each with its machine.
    assert_eq!(
        listed(&view),
        [
            pair("server", "beta"),
            pair("server", "zephyr"),
            pair("laptop", "atlas"),
            pair("server", "atlas"),
        ]
    );
    // A project added or removed on a machine is in the list, or out of it, at once.
    place.runner.emit(
        "project.added",
        json!({"name": "comet", "folder": "/work/comet"}),
    );
    place
        .runner
        .emit("project.removed", json!({"name": "zephyr"}));
    let view = until(&phone, "comet in, zephyr out", |view| {
        listed(view).contains(&pair("server", "comet"))
            && !listed(view).contains(&pair("server", "zephyr"))
    })
    .await;
    assert_eq!(view.listed.len(), 4);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_new_session_s_choices_are_the_window_s_defaults() {
    let place = Place::new().await;
    let providers = |project: Value| {
        json!({
            "providers": [
                {"name": "claude", "title": "Claude", "enabled": true, "ready": true, "why": null,
                    "warnings": [], "warning_kinds": []},
                {"name": "codex", "title": "Codex", "enabled": true, "ready": true, "why": null,
                    "warnings": ["Codex's login expired: sign in again (run codex login)",
                        "version 0.9 is not the one checked"],
                    "warning_kinds": ["sign_in", "version"],
                    "limits": [
                        {"minutes": 300, "used_percent": 67, "resets_at": 1_797_940_800_000_u64},
                        {"minutes": 10_080, "used_percent": 11, "resets_at": null}]},
                {"name": "gemini", "title": "Gemini", "enabled": true, "ready": false,
                    "why": "is not signed in (run gemini)", "warnings": [], "warning_kinds": []},
                {"name": "opencode", "title": "OpenCode", "enabled": false, "ready": false,
                    "why": "is not enabled", "warnings": [], "warning_kinds": []}
            ],
            "project": project,
            "new_session": {"provider": "codex", "model": "gpt-5", "effort": "high"},
            "new_session_mode": "ask"
        })
    };
    place.runner.answer(
        "provider.list",
        providers(json!({"name": "atlas", "provider": "claude", "model": "sonnet"})),
    );
    place.runner.answer(
        "workspace.list",
        json!({"workspaces": [
            {"project": "atlas", "name": "login",
                "steps": [{"state": "done"}, {"state": "skipped"}]},
            {"project": "atlas", "name": "export",
                "steps": [{"state": "done"}, {"state": "running"}]}
        ]}),
    );
    let (phone, _taken) = place.linked().await;
    let choices = phone
        .start_choices("server".to_owned(), "atlas".to_owned())
        .await
        .unwrap();
    assert_eq!(
        params_of(&place.runner.taken("provider.list")[0]),
        json!({"project": "atlas"})
    );
    assert_eq!(
        params_of(&place.runner.taken("workspace.list")[0]),
        json!({"project": "atlas"})
    );
    // The agents a session can start on (enabled and ready), as the window's picker offers them;
    // the project's chosen, on its model; the one chosen for new sessions on its own.
    let agents: Vec<(&str, &str, Option<&str>, Option<&str>)> = choices
        .agents
        .iter()
        .map(|agent| {
            (
                agent.name.as_str(),
                agent.title.as_str(),
                agent.model.as_deref(),
                agent.effort.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        agents,
        [
            ("claude", "Claude", Some("sonnet"), None),
            ("codex", "Codex", Some("gpt-5"), Some("high"))
        ]
    );
    assert_eq!(choices.agent, "claude");
    // The sign-in warnings, as the window says them under its pickers; never the others.
    assert!(choices.agents[0].warnings.is_empty());
    assert_eq!(
        choices.agents[1].warnings,
        ["Codex's login expired: sign in again (run codex login)"]
    );
    // The limits of its account, in the window's words; none for an agent that gives none.
    let limits: Vec<(&str, Option<u64>)> = choices.agents[1]
        .limits
        .iter()
        .map(|limit| (limit.said.as_str(), limit.resets_at))
        .collect();
    assert_eq!(
        limits,
        [
            ("5-hour limit: 67% used", Some(1_797_940_800_000)),
            ("Weekly limit: 11% used", None)
        ]
    );
    assert!(choices.agents[0].limits.is_empty());
    assert!(choices.why_none.is_empty());
    assert_eq!(choices.mode, "ask");
    let places: Vec<(&str, bool)> = choices
        .places
        .iter()
        .map(|place| (place.workspace.as_str(), place.ready))
        .collect();
    // By name, as the window's place menu: one still prepared cannot take a session yet.
    assert_eq!(places, [("export", false), ("login", true)]);

    // A project that names no provider starts on the one chosen for new sessions.
    place.runner.answer(
        "provider.list",
        providers(json!({"name": "atlas", "provider": null, "model": null})),
    );
    let choices = phone
        .start_choices("server".to_owned(), "atlas".to_owned())
        .await
        .unwrap();
    assert_eq!(choices.agent, "codex");

    // None that can start a session: why each cannot, in the window's words.
    place.runner.answer(
        "provider.list",
        json!({"providers": [
            {"name": "gemini", "title": "Gemini", "enabled": true, "ready": false,
                "why": "is not signed in (run gemini)", "warnings": [], "warning_kinds": []}],
            "project": {"name": "atlas", "provider": null, "model": null},
            "new_session": null, "new_session_mode": "auto"}),
    );
    let choices = phone
        .start_choices("server".to_owned(), "atlas".to_owned())
        .await
        .unwrap();
    assert!(choices.agents.is_empty());
    assert_eq!(choices.agent, "");
    assert_eq!(choices.why_none, ["gemini is not signed in (run gemini)"]);
    assert_eq!(choices.mode, "auto");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_off_says_so_and_starts_nothing() {
    let place = Place::new().await;
    place
        .runner_as(
            "far",
            2,
            Behaviour {
                offline: true,
                ..Behaviour::default()
            },
        )
        .await;
    let (phone, _taken) = place.linked().await;
    let start = |machine: &str, mode: &str, message: &str| {
        phone.start(
            machine.to_owned(),
            "atlas".to_owned(),
            None,
            None,
            None,
            None,
            mode.to_owned(),
            message.to_owned(),
        )
    };
    let why = start("far", "auto", "Fix the login")
        .await
        .unwrap_err()
        .to_string();
    assert!(why.starts_with("far is not linked: "), "{why}");
    // What the window refuses before it sends is refused here too, and nothing reaches a machine.
    let why = start("server", "reckless", "Fix the login")
        .await
        .unwrap_err()
        .to_string();
    assert!(why.contains("reckless"), "{why}");
    let why = start("server", "auto", "  \n")
        .await
        .unwrap_err()
        .to_string();
    assert_eq!(why, "the message is empty");
    assert!(place.runner.taken("agent.start").is_empty());
    // A refusal of the machine is said in its own words.
    place.runner.refuse(
        "agent.start",
        "provider `codex` is not ready: Codex is not signed in (run codex login)",
    );
    let why = start("server", "auto", "Fix the login")
        .await
        .unwrap_err()
        .to_string();
    assert_eq!(
        why,
        "provider `codex` is not ready: Codex is not signed in (run codex login)"
    );
    assert!(
        !phone.view().projects.iter().any(|p| p.name == "atlas"),
        "nothing started"
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_list_that_fails_keeps_the_machine_s_last_list() {
    let place = Place::new().await;
    place
        .runner
        .answer("project.list", projects_of(&["atlas", "beta"]));
    let (phone, _taken) = place.linked().await;
    until(&phone, "both projects listed", |view| {
        view.listed.len() == 2
    })
    .await;
    let loads = place.runner.taken("agent.list").len();

    // The app goes and comes back; this time the machine will not list its projects.
    place
        .runner
        .refuse("project.list", "the configuration folder cannot be read");
    phone.disconnect();
    let taken = Arc::new(Taken::default());
    connected(&phone, taken, &place.runner).await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while place.runner.taken("project.list").len() < 2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("its projects asked again within 10 s");
    assert!(
        place.runner.taken("agent.list").len() > loads,
        "loaded again"
    );
    // The batch of that load is handed over.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        listed(&phone.view()),
        [pair("server", "atlas"), pair("server", "beta")],
        "the last list stays"
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_the_list_dropped_or_an_effort_not_offered_is_kept_as_the_window_keeps_it() {
    let place = Place::new().await;
    let models = json!([
        {"id": "gpt-5.1", "name": "GPT-5.1", "efforts": ["low", "medium"], "default": true},
        {"id": "o4", "name": "o4", "efforts": ["low", "medium", "high"]}
    ]);
    let answer = |setting: Value, project: Value| {
        json!({
            "providers": [
                {"name": "codex", "title": "Codex", "enabled": true, "ready": true, "why": null,
                    "warnings": [], "warning_kinds": [], "models": models}
            ],
            "project": project,
            "new_session": setting,
            "new_session_mode": "auto"
        })
    };
    let no_project = json!({"name": "atlas", "provider": null, "model": null});
    let (phone, _taken) = place.linked().await;
    let chosen = |phone: Arc<Core>| async move {
        let choices = phone
            .start_choices("server".to_owned(), "atlas".to_owned())
            .await
            .unwrap();
        (
            choices.agents[0].model.clone(),
            choices.agents[0].effort.clone(),
        )
    };

    // A model the list dropped is the newest of its family; an effort it does not offer goes.
    place.runner.answer(
        "provider.list",
        answer(
            json!({"provider": "codex", "model": "gpt-5", "effort": "high"}),
            no_project.clone(),
        ),
    );
    assert_eq!(
        chosen(phone.clone()).await,
        (Some("gpt-5.1".to_owned()), None)
    );

    // A model of no family offered goes, with its effort.
    place.runner.answer(
        "provider.list",
        answer(
            json!({"provider": "codex", "model": "zeta-9", "effort": "low"}),
            no_project.clone(),
        ),
    );
    assert_eq!(chosen(phone.clone()).await, (None, None));

    // No model: the effort is the default model's to offer.
    place.runner.answer(
        "provider.list",
        answer(
            json!({"provider": "codex", "model": null, "effort": "high"}),
            no_project,
        ),
    );
    assert_eq!(chosen(phone.clone()).await, (None, None));

    // The project's model stays, even one the list does not offer: the machine says why.
    place.runner.answer(
        "provider.list",
        answer(
            json!({"provider": "codex", "model": "o4", "effort": "high"}),
            json!({"name": "atlas", "provider": "codex", "model": "retired-1"}),
        ),
    );
    assert_eq!(
        chosen(phone.clone()).await,
        (Some("retired-1".to_owned()), None)
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_workspace_is_made_through_the_window_s_method_and_waits_until_it_is_ready() {
    let place = Place::new().await;
    place.runner.answer(
        "project.list",
        json!({"projects": [{"name": "atlas", "folder": "/work/atlas",
            "default_repositories": ["api", "web"]}], "errors": []}),
    );
    place.runner.answer(
        "project.repositories",
        json!({"name": "atlas", "folder": "/work/atlas", "repositories": [
            {"path": "api", "base": ["main", "master"]},
            {"path": "web", "base": []},
            {"path": "docs", "base": ["main"]}
        ], "new": []}),
    );
    place.runner.answer(
        "workspace.create",
        json!({"project": "atlas", "name": "login-fix", "steps": [{"state": "pending"}]}),
    );
    let (phone, _taken) = place.linked().await;
    until(&phone, "atlas listed", |view| view.listed.len() == 1).await;

    // The form's bases: the default set's repositories, each with the rule its field proposes.
    let choices = phone
        .start_choices("server".to_owned(), "atlas".to_owned())
        .await
        .unwrap();
    assert_eq!(
        params_of(&place.runner.taken("project.repositories")[0]),
        json!({"name": "atlas"})
    );
    let repositories: Vec<(&str, &str, &str)> = choices
        .repositories
        .iter()
        .map(|r| (r.path.as_str(), r.label.as_str(), r.rule.as_str()))
        .collect();
    assert_eq!(
        repositories,
        [
            ("api", "api", "base: main, else master"),
            ("web", "web", "base: the project's rule")
        ]
    );

    // Nothing is sent without a name.
    let why = phone
        .create_workspace(
            "server".to_owned(),
            "atlas".to_owned(),
            " ".to_owned(),
            None,
            HashMap::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(why.to_string(), "a workspace needs a name");
    assert!(place.runner.taken("workspace.create").is_empty());

    // The window's method and parameters: the bases typed, the branch left to the machine.
    let made = phone
        .create_workspace(
            "server".to_owned(),
            "atlas".to_owned(),
            " login-fix ".to_owned(),
            Some("  ".to_owned()),
            HashMap::from([
                ("api".to_owned(), "release".to_owned()),
                ("web".to_owned(), " ".to_owned()),
            ]),
        )
        .await
        .unwrap();
    assert_eq!(made, "login-fix");
    let took = place.runner.taken("workspace.create");
    assert_eq!(
        params_of(&took[0]),
        json!({"project": "atlas", "name": "login-fix", "ticket": null, "repositories": null,
            "branch": null, "bases": {"api": "release"}})
    );
    let state = |view: &ViewState| {
        view.workspaces
            .iter()
            .find(|w| {
                (w.machine.as_str(), w.project.as_str(), w.name.as_str())
                    == ("server", "atlas", "login-fix")
            })
            .map(|w| w.state.clone())
    };
    assert_eq!(state(&phone.view()).as_deref(), Some("preparing"));
    // Ready once its machine says so, and a session can start there.
    place.runner.emit(
        "workspace.ready",
        json!({"project": "atlas", "workspace": "login-fix", "total_ms": 900}),
    );
    until(&phone, "the workspace ready", |view| {
        state(view).as_deref() == Some("ready")
    })
    .await;

    // A branch typed is sent as typed; the machine's refusal is its sentence.
    place.runner.refuse(
        "workspace.create",
        "the project has a workspace named login-fix",
    );
    let why = phone
        .create_workspace(
            "server".to_owned(),
            "atlas".to_owned(),
            "login-fix".to_owned(),
            Some("feat/login".to_owned()),
            HashMap::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(
        why.to_string(),
        "the project has a workspace named login-fix"
    );
    assert_eq!(
        params_of(&place.runner.taken("workspace.create")[1])["branch"],
        "feat/login"
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_path_written_in_a_message_is_a_link_of_its_entry() {
    let place = Place::new().await;
    let runner = &place.runner;
    runner.emit(
        "agent.message",
        json!({"agent": "a1", "text": "The report: `/w/out/report.html`, and /w/missing.md."}),
    );
    let shown = runner.emit(
        "agent.path_shown",
        json!({"agent": "a1", "src": "/w/out/report.html", "sources": ["/w/out/report.html"],
            "kind": "file", "target": "/w/out/report.html", "shown": "out/report.html",
            "line": null}),
    );
    runner.show(a1("auto", "idle"), None);
    runner.answer(
        "agent.tree",
        tree_of(json!([{"agent": a1("auto", "idle"), "doing": "idle",
        "waiting_on": null, "needs_user": false, "questions": []}])),
    );
    let (phone, _taken) = place.linked().await;
    phone
        .follow("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();
    let view = phone.view();
    let page = the_page(&view);
    let reply = page
        .entries
        .iter()
        .find(|entry| entry.kind == "agent")
        .expect("the reply is an entry");
    // Only the path the daemon said is a link: the other stays text.
    assert_eq!(
        reply.files,
        [flottille_mobile::FileLink {
            src: "/w/out/report.html".to_owned(),
            shown,
            name: "report.html".to_owned(),
            folder: false,
            program: false,
            refused: String::new(),
            machine: String::new(),
        }]
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_an_agent_showed_is_a_card_that_opens_its_copy() {
    let place = Place::new().await;
    let runner = &place.runner;
    let shown = runner.emit(
        "agent.link_shown",
        json!({"agent": "a1", "kind": "file", "target": "/w/out/notes.md", "title": "Notes",
            "host": null, "shown": "out/notes.md", "dev": 1, "ino": 2}),
    );
    let folder = runner.emit(
        "agent.link_shown",
        json!({"agent": "a1", "kind": "folder", "target": "/w/out", "title": null,
            "host": null, "machine": "nas", "shown": "out", "dev": 1, "ino": 3}),
    );
    runner.show(a1("auto", "idle"), None);
    runner.answer(
        "agent.tree",
        tree_of(json!([{"agent": a1("auto", "idle"), "doing": "idle",
        "waiting_on": null, "needs_user": false, "questions": []}])),
    );
    let (phone, _taken) = place.linked().await;
    phone
        .follow("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();
    let view = phone.view();
    let page = the_page(&view);
    let cards: Vec<_> = page
        .entries
        .iter()
        .filter(|entry| entry.kind == "link")
        .collect();
    assert_eq!(cards.len(), 2, "{:?}", page.entries);
    assert_eq!(cards[0].text, "Notes");
    assert_eq!(
        cards[0].files,
        [flottille_mobile::FileLink {
            src: "/w/out/notes.md".to_owned(),
            shown,
            name: "notes.md".to_owned(),
            folder: false,
            program: false,
            refused: String::new(),
            machine: String::new(),
        }]
    );
    assert_eq!(cards[1].text, "out");
    assert_eq!(cards[1].files[0].shown, folder);
    assert!(cards[1].files[0].folder);
    // One of a project of another machine says which.
    assert_eq!(cards[1].files[0].machine, "nas");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_markdown_link_the_daemon_refused_is_a_link_that_says_why() {
    let place = Place::new().await;
    let runner = &place.runner;
    runner.emit(
        "agent.message",
        json!({"agent": "a1", "text": "See [the brief](/w/brief.md) and [the tool](/w/tool)."}),
    );
    let refused = runner.emit(
        "agent.path_shown",
        json!({"agent": "a1", "src": "/w/brief.md", "sources": ["/w/brief.md"],
            "refused": "/w/brief.md is outside what this agent may show", "line": null}),
    );
    let program = runner.emit(
        "agent.path_shown",
        json!({"agent": "a1", "src": "/w/tool", "sources": ["/w/tool"], "kind": "file",
            "target": "/w/tool", "shown": "tool", "program": true, "line": null}),
    );
    runner.show(a1("auto", "idle"), None);
    runner.answer(
        "agent.tree",
        tree_of(json!([{"agent": a1("auto", "idle"), "doing": "idle",
        "waiting_on": null, "needs_user": false, "questions": []}])),
    );
    let (phone, _taken) = place.linked().await;
    phone
        .follow("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();
    let view = phone.view();
    let page = the_page(&view);
    let reply = page
        .entries
        .iter()
        .find(|entry| entry.kind == "agent")
        .expect("the reply is an entry");
    assert_eq!(
        reply.files,
        [
            flottille_mobile::FileLink {
                src: "/w/brief.md".to_owned(),
                shown: refused,
                name: "file".to_owned(),
                folder: false,
                program: false,
                refused: "/w/brief.md is outside what this agent may show".to_owned(),
                machine: String::new(),
            },
            flottille_mobile::FileLink {
                src: "/w/tool".to_owned(),
                shown: program,
                name: "tool".to_owned(),
                folder: false,
                program: true,
                refused: String::new(),
                machine: String::new(),
            }
        ]
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_of_a_message_is_copied_to_the_phone_with_agent_file() {
    let place = Place::new().await;
    place.runner.answer(
        "agent.file",
        json!({"mime": "application/octet-stream", "size": 15, "offset": 0,
            "data": base64::engine::general_purpose::STANDARD.encode(b"<h1>report</h1>")}),
    );
    let (phone, _taken) = place.linked().await;
    let folder = tempfile::tempdir().unwrap();
    let to = folder.path().join("7-report.html");
    phone
        .file(
            "server".to_owned(),
            "a1".to_owned(),
            7,
            to.to_str().unwrap().to_owned(),
        )
        .await
        .unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), b"<h1>report</h1>");
    let asked = place.runner.taken("agent.file");
    assert_eq!(
        params_of(&asked[0]),
        json!({"agent": "a1", "shown": 7, "offset": 0})
    );
    place.served.stop().await;
}

/// A bot of the runner's, as `bot.list` gives it (`docs/protocol.md`, "The bot methods").
fn ada(default: bool) -> Value {
    json!({"id": "b1", "name": "Ada", "role": "", "look": {"colour": "#4f8cf7"}, "mode": "ask",
        "models": {"sessions": null, "helpers": null}, "home": "app", "scope": "all",
        "machine": null, "default": default, "state": "at_rest", "created_at": 1,
        "updated_at": 1})
}

/// The phone linked to a runner whose bot is Ada, its page followed.
async fn on_ada_s_page(place: &Place) -> (Arc<Core>, Arc<Taken>) {
    place
        .runner
        .answer("bot.list", json!({"bots": [ada(true)]}));
    place.runner.show(
        json!({"id": "b1", "title": "", "parent": null, "state": "idle", "gate_mode": "ask"}),
        None,
    );
    place.runner.answer(
        "agent.tree",
        tree_of(
            json!([{"agent": {"id": "b1", "parent": null}, "doing": "idle",
            "waiting_on": null, "needs_user": false, "questions": []}]),
        ),
    );
    place
        .runner
        .answer("bot.tasks", json!({"bot": "b1", "open": [], "history": []}));
    let (phone, taken) = place.linked().await;
    until(&phone, "Ada listed", |view| !view.bots.is_empty()).await;
    phone
        .follow("server".to_owned(), "b1".to_owned())
        .await
        .unwrap();
    (phone, taken)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_s_agents_on_another_machine_follow_their_news() {
    let place = Place::new().await;
    place
        .runner
        .answer("remote.launches", json!({"launches": []}));
    let (phone, _taken) = on_ada_s_page(&place).await;
    // It launches an agent on the laptop: the runner says so, and its rail lists it.
    place.runner.answer(
        "remote.launches",
        json!({"launches": [{"machine": "laptop", "launch": "l1", "caller": "b1",
            "kind": "child", "title": "Read the logs", "state": "started", "heard": null}]}),
    );
    place.runner.emit(
        "agent.tool_served",
        json!({"agent": "b1", "tool": "agent_launch"}),
    );
    let view = until(&phone, "its agent on the laptop", |view| {
        view.conversation
            .as_ref()
            .is_some_and(|page| page.children.iter().any(|child| child.agent == "l1"))
    })
    .await;
    let child = &the_page(&view).children[0];
    assert_eq!(child.doing, "running · on laptop");

    // It reports to the bot: a delivery to it, and it leaves the rail.
    place.runner.answer(
        "remote.launches",
        json!({"launches": [{"machine": "laptop", "launch": "l1", "caller": "b1",
            "kind": "child", "title": "Read the logs", "state": "started",
            "heard": "child-report"}]}),
    );
    place.runner.emit(
        "delivery.queued",
        json!({"agent": "b1", "kind": "child-report"}),
    );
    until(&phone, "its agent gone from the rail", |view| {
        view.conversation
            .as_ref()
            .is_some_and(|page| page.children.is_empty())
    })
    .await;
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_view_state_lists_the_bots_and_marks_the_default() {
    let place = Place::new().await;
    place
        .runner
        .answer("bot.list", json!({"bots": [ada(true)]}));
    let (phone, _taken) = place.linked().await;
    let view = until(&phone, "Ada listed", |view| !view.bots.is_empty()).await;
    let bot = &view.bots[0];
    assert_eq!(
        (
            bot.machine.as_str(),
            bot.bot.as_str(),
            bot.name.as_str(),
            bot.state.as_str(),
            bot.default
        ),
        ("server", "b1", "Ada", "at_rest", true)
    );

    // A bot made at the desk comes whole: its machine's list is read again.
    let mut bea = ada(false);
    bea["id"] = json!("b2");
    bea["name"] = json!("Bea");
    bea["look"] = json!({"icon": "rocket"});
    bea["created_at"] = json!(2);
    place
        .runner
        .answer("bot.list", json!({"bots": [ada(true), bea]}));
    place.runner.emit(
        "bot.created",
        json!({"bot": "b2", "name": "Bea", "agent": "b2"}),
    );
    let view = until(&phone, "Bea's look", |view| {
        view.bots.len() == 2 && view.bots[1].icon == "rocket"
    })
    .await;
    assert_eq!(view.bots[1].name, "Bea");

    // A turn starts: the row says it.
    place
        .runner
        .emit("bot.state", json!({"bot": "b1", "state": "working"}));
    until(&phone, "Ada working", |view| {
        view.bots[0].state == "working"
    })
    .await;
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_from_the_phone_reaches_the_bot_and_its_reply_streams_in() {
    let place = Place::new().await;
    let (phone, _taken) = on_ada_s_page(&place).await;
    let view = phone.view();
    let page = the_page(&view);
    assert!(page.bot);
    assert_eq!(page.title, "Ada");

    phone
        .send_bot(
            "server".to_owned(),
            "b1".to_owned(),
            "Ship the export".to_owned(),
            vec![],
            vec![],
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(
        written(&place.runner.taken("bot.send")[0]),
        json!({"bot": "b1", "message": "Ship the export"})
    );
    assert!(place.runner.taken("agent.send").is_empty());

    place.runner.emit(
        "agent.prompted",
        json!({"agent": "b1", "text": "Ship the export"}),
    );
    place
        .runner
        .emit("bot.state", json!({"bot": "b1", "state": "working"}));
    for piece in ["On it", ", I split it in two."] {
        place.runner.emit(
            "agent.message",
            json!({"agent": "b1", "text": piece, "message_id": "m1"}),
        );
    }
    let view = until(&phone, "the reply streamed in", |view| {
        view.conversation.as_ref().is_some_and(|page| {
            page.entries
                .last()
                .is_some_and(|entry| entry.text == "On it, I split it in two.")
        })
    })
    .await;
    assert!(the_page(&view).working);

    // The limits of a message hold as they do for a session's.
    let why = phone
        .send_bot(
            "server".to_owned(),
            "b1".to_owned(),
            " ".to_owned(),
            vec![],
            vec![],
            vec![],
        )
        .await
        .unwrap_err();
    assert_eq!(why.to_string(), "the message is empty");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_card_answered_on_the_phone_answers_the_bot_s_ask() {
    let place = Place::new().await;
    let (phone, _taken) = on_ada_s_page(&place).await;
    let asked = place.runner.emit(
        "agent.asked",
        json!({"agent": "b1", "to": "user", "question": "Merge #7?",
            "questions": [{"question": "Merge #7?",
                "options": [{"label": "Merge"}, {"label": "Wait"}]}]}),
    );
    let view = until(&phone, "the bot's ask", |view| !view.asks.is_empty()).await;
    assert_eq!(
        (view.asks[0].agent.as_str(), view.asks[0].asked),
        ("b1", asked)
    );
    assert_eq!(view.bots[0].waiting, 1);

    phone
        .answer_ask(
            "server".to_owned(),
            "b1".to_owned(),
            asked,
            vec![Reply {
                choices: vec!["Merge".to_owned()],
                text: String::new(),
            }],
        )
        .await
        .unwrap();
    assert_eq!(
        params_of(&place.runner.taken("agent.answer")[0]),
        json!({"agent": "b1", "question": asked, "answers": [{"choices": ["Merge"]}]})
    );
    place
        .runner
        .emit("agent.answered", json!({"agent": "b1", "asked": asked}));
    let view = until(&phone, "the ask answered", |view| view.asks.is_empty()).await;
    assert_eq!(view.bots[0].waiting, 0);
    place.served.stop().await;
}

/// What Ada listens to, as `bot.listens` gives it.
fn practice(paused: bool, last: Value) -> Value {
    json!({"id": 3, "bot": "b1", "title": "Practice under 60", "program": "app.timer",
        "events": ["Finished"], "condition": {"field": "score", "is": "less", "value": 60},
        "only_when": "score < 60", "note": "Read `timer show`.", "paused": paused, "made_at": 1,
        "last": last, "too_many": null, "lost": null})
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_of_a_bot_follows_what_it_listens_to() {
    let place = Place::new().await;
    place.runner.answer(
        "bot.listens",
        json!({"listens": [practice(false, json!([]))], "deaf": null}),
    );
    let (phone, _taken) = on_ada_s_page(&place).await;
    let listens = |view: &ViewState| match &view.conversation {
        Some(page) => page.listens.clone(),
        None => Vec::new(),
    };
    let view = until(&phone, "what Ada listens to", |view| {
        !listens(view).is_empty()
    })
    .await;
    assert_eq!(
        params_of(&place.runner.taken("bot.listens")[0]),
        json!({"bot": "b1"})
    );
    assert_eq!(the_page(&view).deaf, None);
    let at = 1_795_000_200_000;
    let now = Moment {
        ms: at + 5 * 60_000,
        offset: 0,
    };
    let said = |view: &ViewState| {
        let kept = listens(view)[0].kept.clone();
        listen_said(kept, "Ada".to_owned(), now, false)
    };
    let first = said(&view);
    assert_eq!(
        (
            first.sign.as_str(),
            first.what.as_str(),
            first.only_when.as_str()
        ),
        (
            "Nothing heard yet",
            "app.timer · Finished",
            "only when score < 60"
        )
    );

    // Something is heard: the event says only whose it is, and it is read again.
    let heard = json!([{"name": "Finished", "data": "{\"score\":78}", "value": "78", "at": at,
        "machine": null, "held": "condition", "count": 1}]);
    place.runner.answer(
        "bot.listens",
        json!({"listens": [practice(false, heard)], "deaf": "no session bus"}),
    );
    place
        .runner
        .emit("bot_listen.changed", json!({"bot": "b1"}));
    let view = until(&phone, "what it heard", |view| {
        view.conversation
            .as_ref()
            .is_some_and(|page| page.deaf.is_some())
    })
    .await;
    let row = said(&view);
    assert_eq!(row.sign, "5 min ago, held back by its condition");
    assert_eq!((row.newest, row.heard[0].held), (at, true));
    assert_eq!(
        (row.heard[0].said.as_str(), row.heard[0].when.as_str()),
        ("score 78, held back", "5 min ago")
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_bot_listens_to_is_paused_resumed_and_removed_on_its_machine() {
    let place = Place::new().await;
    let (phone, _taken) = on_ada_s_page(&place).await;
    let server = || "server".to_owned();
    phone.pause_listen(server(), 3, true).await.unwrap();
    phone.pause_listen(server(), 3, false).await.unwrap();
    phone.remove_listen(server(), 3).await.unwrap();
    for method in ["bot.listen_pause", "bot.listen_resume", "bot.listen_remove"] {
        let asked = place.runner.taken(method);
        assert_eq!(asked.len(), 1, "{method}");
        assert_eq!(params_of(&asked[0]), json!({"listen": 3}));
    }
    place.runner.refuse_as(
        "bot.listen_remove",
        "not-found",
        "no bot listens to anything as 3",
    );
    let refused = phone.remove_listen(server(), 3).await.unwrap_err();
    assert!(refused.to_string().contains("no bot listens"), "{refused}");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_of_before_what_a_bot_listens_to_says_nothing_of_it() {
    let place = Place::new().await;
    place.runner.refuse_as(
        "bot.listens",
        "unknown-method",
        "unknown method `bot.listens`",
    );
    let (phone, _taken) = on_ada_s_page(&place).await;
    assert_eq!(place.runner.taken("bot.listens").len(), 1);
    let view = phone.view();
    let page = the_page(&view);
    assert!(page.listens.is_empty() && page.deaf.is_none());
    assert!(view.said.is_empty(), "{:?}", view.said);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_added_by_the_bot_appears_in_the_phone_s_light_list() {
    let place = Place::new().await;
    let (phone, _taken) = on_ada_s_page(&place).await;
    assert_eq!(
        params_of(&place.runner.taken("bot.tasks")[0]),
        json!({"bot": "b1"})
    );
    let view = phone.view();
    assert!(the_page(&view).tasks_read && the_page(&view).tasks.is_empty());

    place.runner.emit(
        "bot_task.changed",
        json!({"bot": "b1", "agent": "b1", "task": {"id": 3, "bot": "b1",
            "title": "Add the export", "state": "in_progress",
            "sessions": [{"id": "s1", "title": "Export", "state": "working", "machine": null,
                "pull_request": null}],
            "pull": null, "ticket": null, "proof": null, "reason": null,
            "created_at": 5, "updated_at": 5}}),
    );
    place.runner.emit(
        "bot.task_card",
        json!({"agent": "b1", "task": 3, "title": "Add the export"}),
    );
    let view = until(&phone, "the task and its card", |view| {
        view.conversation
            .as_ref()
            .is_some_and(|page| !page.tasks.is_empty() && !page.entries.is_empty())
    })
    .await;
    let page = the_page(&view);
    let task = &page.tasks[0];
    assert_eq!(
        (task.title.as_str(), task.said.as_str(), task.open),
        ("Add the export", "In progress", true)
    );
    assert_eq!(
        (
            task.sessions[0].machine.as_str(),
            task.sessions[0].agent.as_str()
        ),
        ("server", "s1")
    );
    assert_eq!(
        (page.entries[0].kind.as_str(), page.entries[0].task),
        ("task", 3)
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_notice_for_a_bot_s_question_carries_its_kind_and_ids_only() {
    let place = Place::new().await;
    place
        .runner
        .answer("bot.list", json!({"bots": [ada(false)]}));
    place.runner.answer(
        "notifications.list",
        json!({"notifications": [{"id": 4, "at": 1, "kind": "question", "session": "b1",
            "project": "app", "workspace": null, "title": "Ada asks you",
            "excerpt": "Merge #7?", "read_at": null, "resolved": false, "needs_you": true,
            "request": null}],
            "unread": {"needs_you": 1, "new": 0}}),
    );
    let (phone, _taken) = place.linked().await;
    // Only a kind and ids ride through the hub: a title would be refused on both sides.
    assert!(
        serde_json::from_value::<flottille_link::Notice>(
            json!({"kind": "question", "notification": 4, "session": "b1", "title": "Ada"})
        )
        .is_err()
    );
    place
        .runner
        .notify(json!({"kind": "question", "notification": 4, "session": "b1"}))
        .await;
    let view = until(&phone, "the notice", |view| !view.notices.is_empty()).await;
    let notice = &view.notices[0];
    assert_eq!(
        (
            notice.kind.as_str(),
            notice.notification,
            notice.session.as_str()
        ),
        ("question", 4, "b1")
    );
    // Its words are read from the bot's machine, and its session is the bot whose page it opens.
    assert_eq!(notice.title, "Ada asks you");
    assert!(view.bots.iter().any(|bot| bot.bot == notice.session));
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_notice_offers_what_the_runner_says_and_nothing_more() {
    let place = Place::new().await;
    let row = |id: u64, kind: &str, more: Value| {
        let mut row = json!({"id": id, "at": 1, "kind": kind, "session": "b1", "project": null,
            "workspace": null, "title": "Title", "excerpt": "Run make", "read_at": null,
            "resolved": false});
        for (key, value) in more.as_object().unwrap() {
            row[key] = value.clone();
        }
        row
    };
    place.runner.answer(
        "notifications.list",
        json!({"notifications": [
            row(4, "question", json!({"question": 31, "offers": {"choices": ["main", "dev"],
                "written": {"label": "Answer", "placeholder": "Your answer"}}})),
            row(5, "told", json!({"offers": {"written": {"label": "Reply",
                "placeholder": "Message Ada"}}})),
            row(6, "request", json!({"request": 7, "offers": {"deny": true}})),
            row(7, "request", json!({"request": 8, "whole": "Run make\nit runs a command",
                "offers": {"allow": true, "deny": true}})),
        ]}),
    );
    let (phone, _taken) = place.linked().await;
    for (kind, id) in [
        ("question", 4),
        ("report", 5),
        ("request", 6),
        ("request", 7),
    ] {
        place
            .runner
            .notify(json!({"kind": kind, "notification": id, "session": "b1"}))
            .await;
    }
    let view = until(&phone, "the notices", |view| view.notices.len() == 4).await;
    let notice = |id: u64| {
        let found = view.notices.iter().find(|one| one.notification == id);
        found.unwrap().clone()
    };
    let asked = notice(4);
    assert_eq!((asked.question, asked.choices.len()), (31, 2));
    let field = (asked.written.as_str(), asked.placeholder.as_str());
    assert_eq!(field, ("Answer", "Your answer"));
    let told = notice(5);
    let field = (told.written.as_str(), told.placeholder.as_str());
    assert_eq!((told.question, field), (0, ("Reply", "Message Ada")));
    // Not said whole: no Allow.
    assert!(!notice(6).allows && notice(6).denies);
    // Said whole: what Allow is to is what the phone shows.
    assert!(notice(7).allows);
    assert_eq!(notice(7).excerpt, "Run make\nit runs a command");

    // What is written back to a bot names its delivery, so that it is taken once.
    place.runner.answer("bot.send", json!({}));
    let (bot, text) = ("b1".to_owned(), "Now the export".to_owned());
    phone
        .reply("server".to_owned(), bot, text, "user-0a".to_owned())
        .await
        .unwrap();
    assert_eq!(
        params_of(&place.runner.taken("bot.send")[0]),
        json!({"bot": "b1", "message": "Now the export", "delivery": "user-0a"})
    );

    // The one answered from the phone is read everywhere.
    place
        .runner
        .answer("notifications.read", json!({"read": [5]}));
    phone.read_notice("server".to_owned(), 5).await.unwrap();
    let read = place.runner.taken("notifications.read");
    assert_eq!(params_of(&read[0]), json!({"ids": [5]}));
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_s_picture_is_read_from_its_machine() {
    let place = Place::new().await;
    let mut pictured = ada(false);
    pictured["look"] = json!({"picture": true});
    place
        .runner
        .answer("bot.list", json!({"bots": [pictured.clone()]}));
    pictured["picture"] = json!(base64::engine::general_purpose::STANDARD.encode(png()));
    place.runner.answer("bot.show", json!({"bot": pictured}));
    let (phone, _taken) = place.linked().await;
    let view = until(&phone, "Ada listed", |view| !view.bots.is_empty()).await;
    assert!(view.bots[0].picture);
    let bytes = phone
        .bot_picture("server".to_owned(), "b1".to_owned())
        .await
        .unwrap();
    assert_eq!(bytes, png());
    assert_eq!(
        params_of(&place.runner.taken("bot.show")[0]),
        json!({"bot": "b1"})
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_s_settings_are_read_with_bot_show_and_changed_with_bot_set() {
    let place = Place::new().await;
    let mut shown = ada(false);
    shown["role"] = json!("Review what I name.");
    shown["mode"] = json!("auto");
    shown["scope"] = json!(["app", "site"]);
    shown["stale_days"] = json!(5);
    shown["ceiling"] = json!(120000);
    shown["apart"] = json!(true);
    shown["models"] = json!({"bot": "opus", "sessions": null, "helpers": "haiku",
        "bot_effort": "high"});
    place.runner.answer("bot.show", json!({"bot": shown}));
    let (phone, _taken) = place.linked().await;
    let settings = phone
        .bot_settings("server".to_owned(), "b1".to_owned())
        .await
        .unwrap();
    assert_eq!(
        params_of(&place.runner.taken("bot.show")[0]),
        json!({"bot": "b1"})
    );
    assert_eq!(settings.name, "Ada");
    assert_eq!(settings.role, "Review what I name.");
    assert_eq!(settings.mode, "auto");
    assert_eq!(settings.scope, ["app", "site"]);
    assert!(!settings.all_projects);
    assert_eq!((settings.stale_days, settings.ceiling), (5, 120000));
    assert!(settings.apart);
    assert_eq!(
        (
            settings.bot_model.as_str(),
            settings.bot_effort.as_str(),
            settings.sessions_model.as_str(),
            settings.helpers_model.as_str()
        ),
        ("opus", "high", "", "haiku"),
        "a model left alone is empty"
    );
    assert_eq!(settings.machine, "server", "none named: the machine asked");

    // What the user changed, and nothing else.
    phone
        .set_bot(
            "server".to_owned(),
            "b1".to_owned(),
            BotChanges {
                name: Some("Ada Two".to_owned()),
                all_projects: Some(true),
                stale_days: Some(7),
                ..BotChanges::default()
            },
        )
        .await
        .unwrap();
    phone
        .set_bot(
            "server".to_owned(),
            "b1".to_owned(),
            BotChanges {
                scope: Some(vec!["app".to_owned()]),
                mode: Some("ask".to_owned()),
                role: Some(String::new()),
                ceiling: Some(60000),
                apart: Some(false),
                ..BotChanges::default()
            },
        )
        .await
        .unwrap();
    phone
        .set_bot(
            "server".to_owned(),
            "b1".to_owned(),
            BotChanges {
                show_work: Some(true),
                default: Some(true),
                ..BotChanges::default()
            },
        )
        .await
        .unwrap();
    let sets: Vec<Value> = place
        .runner
        .taken("bot.set")
        .iter()
        .map(params_of)
        .collect();
    assert_eq!(
        sets,
        [
            json!({"bot": "b1", "name": "Ada Two", "scope": "all", "stale_days": 7}),
            json!({"bot": "b1", "scope": ["app"], "mode": "ask", "role": "", "ceiling": 60000,
                "apart": false}),
            json!({"bot": "b1", "show_work": true, "default": true}),
        ]
    );

    // Refused in its machine's words.
    place
        .runner
        .refuse("bot.set", "there is no project nowhere");
    let why = phone
        .set_bot(
            "server".to_owned(),
            "b1".to_owned(),
            BotChanges {
                scope: Some(vec!["nowhere".to_owned()]),
                ..BotChanges::default()
            },
        )
        .await
        .unwrap_err();
    assert!(why.to_string().contains("no project nowhere"), "{why}");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_s_notebook_is_read_with_bot_notebook() {
    let place = Place::new().await;
    place.runner.answer(
        "bot.notebook",
        json!({"bot": "b1", "text": "## Now\nThe export waits on a review."}),
    );
    let (phone, _taken) = place.linked().await;
    let text = phone
        .bot_notebook("server".to_owned(), "b1".to_owned())
        .await
        .unwrap();
    assert_eq!(text, "## Now\nThe export waits on a review.");
    assert_eq!(
        params_of(&place.runner.taken("bot.notebook")[0]),
        json!({"bot": "b1"})
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_s_memory_is_listed_and_an_entry_removed() {
    let place = Place::new().await;
    place.runner.answer(
        "memory.list",
        json!({"entries": [
            {"id": "m1", "scope": "bot", "bot": "b1", "type": "decision",
                "title": "Reviews go to the author", "body": "Never to the channel.",
                "at": 1000, "state": "current"},
            {"id": "m2", "scope": "bot", "bot": "b1", "type": "fact",
                "title": "The export is weekly", "body": "", "at": 2000, "state": "current"}],
            "cursor": null}),
    );
    let (phone, _taken) = place.linked().await;
    let entries = phone
        .bot_memory("server".to_owned(), "b1".to_owned())
        .await
        .unwrap();
    assert_eq!(
        params_of(&place.runner.taken("memory.list")[0]),
        json!({"bot": "b1", "state": "all", "limit": 50})
    );
    let said: Vec<(&str, &str, &str, &str, u64)> = entries
        .iter()
        .map(|e| {
            (
                e.id.as_str(),
                e.kind.as_str(),
                e.title.as_str(),
                e.body.as_str(),
                e.at,
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            (
                "m1",
                "decision",
                "Reviews go to the author",
                "Never to the channel.",
                1000
            ),
            ("m2", "fact", "The export is weekly", "", 2000),
        ]
    );

    phone
        .remove_memory("server".to_owned(), "m1".to_owned())
        .await
        .unwrap();
    assert_eq!(
        params_of(&place.runner.taken("memory.remove")[0]),
        json!({"id": "m1"})
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_is_removed_with_bot_remove() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    phone
        .remove_bot("server".to_owned(), "b1".to_owned())
        .await
        .unwrap();
    assert_eq!(
        params_of(&place.runner.taken("bot.remove")[0]),
        json!({"bot": "b1"})
    );
    place.served.stop().await;
}

// ---- The documents a bot or a session hands (#2555) ----

/// The document `d1` of the bot `b1`, its last version `number`, by `by`.
fn week(number: u64, by: &str, at: u64) -> Value {
    json!({"id": "d1", "agent": "b1", "author": "Ada", "project": null, "title": "The week",
        "kind": "summary", "version": {"number": number, "by": by, "said": "Numbers added",
        "at": at, "characters": 40}, "choices": 0, "created_at": 1})
}

/// The bot `b1` of `server`, whose page is followed.
async fn with_a_bot(place: &Place) -> Arc<Core> {
    place.runner.answer(
        "bot.list",
        json!({"bots": [{"id": "b1", "name": "Ada", "look": {}, "state": "at_rest",
            "created_at": 1}]}),
    );
    let mut agent = a1("full", "idle");
    agent["id"] = json!("b1");
    place.runner.show(agent, None);
    let (phone, _taken) = place.linked().await;
    until(&phone, "the bot", |view| !view.bots.is_empty()).await;
    phone.follow("server".into(), "b1".into()).await.unwrap();
    phone
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phone_lists_the_documents_of_a_bot() {
    let place = Place::new().await;
    let runner = &place.runner;
    let mut plan = week(1, "agent", 9_000);
    plan["id"] = json!("d2");
    plan["title"] = json!("Plan of the export");
    plan["kind"] = json!("plan");
    runner.answer(
        "document.list",
        json!({"documents": [week(2, "agent", 5_000), plan], "more": false}),
    );
    let phone = with_a_bot(&place).await;
    let listed = |view: &ViewState| -> Vec<(String, String, u64, bool)> {
        let documents = the_page(view).documents.iter();
        documents
            .map(|it| (it.title.clone(), it.kind.clone(), it.version, it.by_user))
            .collect()
    };
    let view = until(&phone, "its documents", |view| listed(view).len() == 2).await;
    assert!(the_page(&view).documents_read);
    assert_eq!(
        params_of(&runner.taken("document.list")[0])["agent"],
        json!("b1")
    );
    assert_eq!(
        listed(&view),
        [
            ("Plan of the export".into(), "Plan".into(), 1, false),
            ("The week".into(), "Summary".into(), 2, false),
        ]
    );

    // The user corrects one, from any client: it goes first. The copy another machine's document
    // has there, and what another agent handed, are none of its own.
    runner.emit(
        "document.changed",
        json!({"document": week(3, "user", 9_500)}),
    );
    let mut copy = week(4, "agent", 9_900);
    copy["machine"] = json!("laptop");
    runner.emit("document.changed", json!({"document": copy}));
    let mut other = week(1, "agent", 9_950);
    (other["id"], other["agent"]) = (json!("d3"), json!("a1"));
    runner.emit("document.changed", json!({"document": other}));
    // One is removed.
    let mut gone = week(1, "agent", 9_000);
    gone["id"] = json!("d2");
    runner.emit(
        "document.changed",
        json!({"document": gone, "removed": true}),
    );
    let view = until(&phone, "one alone", |view| listed(view).len() == 1).await;
    assert_eq!(
        listed(&view),
        [("The week".into(), "Summary".into(), 3, true)]
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phone_reads_a_document_from_its_card_with_its_versions() {
    let place = Place::new().await;
    let runner = &place.runner;
    let handed = |version: u64| {
        json!({"agent": "b1", "document": "d1", "title": "The week", "kind": "summary",
            "version": version, "said": "Numbers added", "line": "Eleven merged."})
    };
    runner.emit("agent.document_handed", handed(1));
    runner.emit("agent.document_handed", handed(2));
    runner.answer(
        "document.list",
        json!({"documents": [week(3, "user", 9_500)], "more": false}),
    );
    let phone = with_a_bot(&place).await;
    let view = until(&phone, "its card corrected", |view| {
        let last = the_page(view).entries.last();
        last.and_then(|it| it.document.as_ref())
            .is_some_and(|card| card.corrected)
    })
    .await;
    let cards: Vec<_> = (the_page(&view).entries.iter())
        .filter_map(|entry| entry.document.clone())
        .collect();
    assert_eq!(
        [cards[0].newer, cards[1].newer, cards[0].corrected],
        [true, false, false],
        "the one before is a line"
    );
    let card = &cards[1];
    assert_eq!((card.kind.as_str(), card.version), ("Summary", 2));
    assert_eq!(card.line, "Eleven merged.");

    // Its text, what the user corrected of the last its agent handed, and its versions: the
    // agent's, the user's, the agent's merged with it, then the user's.
    let shown = |number: u64, by: &str, text: &str, given: Value| {
        json!({"document": week(4, "user", 9_500), "version": number, "text": text,
            "given": given, "by": by, "choices": []})
    };
    let last = "# The week\n\nNine.\n\nMore.\n";
    runner.answer("document.show", shown(4, "user", last, Value::Null));
    runner.answer("document.show@4", shown(4, "user", last, Value::Null));
    runner.answer(
        "document.show@3",
        shown(
            3,
            "agent",
            "# The week\n\nNine.\n",
            json!("# The week\n\nTen.\n"),
        ),
    );
    runner.answer(
        "document.show@1",
        shown(1, "agent", "# The week\n", Value::Null),
    );
    let versions = json!([
        {"number": 1, "by": "agent", "said": "First version", "at": 1_000, "characters": 9},
        {"number": 2, "by": "user", "said": "1 changed", "at": 5_000, "characters": 9},
        {"number": 3, "by": "agent", "said": "Numbers added", "at": 6_000, "characters": 9},
        {"number": 4, "by": "user", "said": "1 added", "at": 9_500, "characters": 9},
    ]);
    runner.answer(
        "document.history",
        json!({"document": week(4, "user", 9_500), "versions": versions, "dropped": 0}),
    );
    let read = phone.document("server".into(), "d1".into()).await.unwrap();
    assert_eq!((read.author.as_str(), read.version), ("Ada", 4));
    assert!(read.by_user && !read.last_copy);
    let mine: Vec<bool> = read.passages.iter().map(|it| it.mine).collect();
    assert_eq!(
        mine,
        [false, true, true],
        "against what it handed as version 3"
    );
    let numbers: Vec<u64> = read.versions.iter().map(|it| it.number).collect();
    assert_eq!(numbers, [1, 2, 3, 4]);

    // What a version changed: of the one before, the user's, and of the one its agent handed
    // before.
    runner.answer(
        "document.compare",
        json!({"changes": [{"change": "changed", "before": "Eleven merged.", "after": "Nine.",
            "at": 1, "passages": 1}]}),
    );
    let compared = async |number, against| {
        let read = phone.document_version("server".into(), "d1".into(), number, against);
        read.await.unwrap()
    };
    let since = compared(3, DocumentAgainst::Before).await;
    assert_eq!(
        (since.from, since.said.as_str()),
        (Some(2), "Numbers added")
    );
    let changes: Vec<&str> = (since.passages.iter())
        .map(|it| it.change.as_str())
        .collect();
    assert_eq!(changes, ["", "changed"]);
    let made = compared(3, DocumentAgainst::Handed).await;
    assert_eq!(made.from, Some(1));
    let asked: Vec<Value> = (runner.taken("document.compare").iter())
        .map(params_of)
        .collect();
    assert_eq!(
        asked,
        [
            json!({"document": "d1", "from": 2, "to": 3}),
            json!({"document": "d1", "from": 1, "to": 3})
        ]
    );
    // The first is as it was: nothing of it is a change.
    let first = compared(1, DocumentAgainst::Before).await;
    assert_eq!(first.from, None);
    assert!(first.passages.iter().all(|it| it.change.is_empty()));

    // One put back is a new version.
    runner.answer(
        "document.restore",
        json!({"document": week(5, "user", 9_900), "changed": true}),
    );
    let restored = phone.restore_document("server".into(), "d1".into(), 1);
    assert_eq!(restored.await.unwrap(), Some(5));
    assert_eq!(
        params_of(&runner.taken("document.restore")[0]),
        json!({"document": "d1", "version": 1})
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phone_keeps_or_takes_a_passage_both_wrote() {
    let place = Place::new().await;
    let runner = &place.runner;
    let (phone, _taken) = place.linked().await;
    runner.answer(
        "document.show",
        json!({"document": week(3, "agent", 9_500), "version": 3,
            "text": "# The week\n\nWe keep it.\n", "given": "# The week\n\nDrop it.\n",
            "choices": [{"id": 7, "at": 1, "mine": "We keep it.", "other": "Drop it.",
                "by": "agent"}]}),
    );
    let read = phone.document("server".into(), "d1".into()).await.unwrap();
    let choice = &read.passages[1].choices[0];
    assert_eq!(
        (
            choice.id,
            choice.other[0].markdown.as_str(),
            choice.take.as_str()
        ),
        (7, "Drop it.", "Take Ada's")
    );
    for take in [false, true] {
        let chosen = phone.choose_passage("server".into(), "d1".into(), 7, take);
        chosen.await.unwrap();
    }
    let asked: Vec<Value> = (runner.taken("document.choose").iter())
        .map(params_of)
        .collect();
    assert_eq!(
        asked,
        [
            json!({"document": "d1", "choice": 7, "take": false}),
            json!({"document": "d1", "choice": 7, "take": true})
        ]
    );
    // Its machine's refusal is said, and nothing else is shown for it.
    runner.refuse_as("document.show", "not-found", "there is no document d1");
    let gone = phone.document("server".into(), "d1".into()).await;
    assert!(matches!(gone, Err(MobileError::Gone { .. })), "{gone:?}");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_document_of_a_machine_that_is_off_reads_from_its_last_copy() {
    let place = Place::new().await;
    let laptop = place.runner("laptop", 2).await;
    let (phone, _taken) = place.linked().await;
    let online = |view: &ViewState| {
        let machines = view.machines.iter();
        machines
            .filter(|it| it.name == "laptop")
            .any(|it| it.online)
    };
    until(&phone, "the laptop online", online).await;
    laptop.watched().await;
    let text = |at: u64, text: &str| {
        json!({"document": week(2, "agent", at), "version": 2, "text": text, "given": null,
            "choices": []})
    };
    laptop.answer("document.show", text(5_000, "Eleven merged.\n"));
    // The other machine's own document of that name is no copy of the laptop's.
    place
        .runner
        .answer("document.show", text(9_000, "Its own.\n"));
    let read = || phone.document("laptop".into(), "d1".into());

    // A link cut for a moment is waited for: its last copy is not shown for that.
    assert!(!read().await.unwrap().last_copy);
    laptop.cut();
    let again = read().await.unwrap();
    assert!(!again.last_copy, "it is linked again");

    // The laptop goes off: what this phone read of it is its last copy.
    let members = laptop.members.lock().unwrap().take();
    laptop.cut();
    until(&phone, "the laptop off", |view| !online(view)).await;
    let off = read().await.unwrap();
    assert!(off.last_copy);
    assert_eq!((off.text.as_str(), off.at), ("Eleven merged.\n", 5_000));
    // Another machine keeps a newer one.
    let mut copy = text(6_000, "Twelve merged.\n");
    copy["document"]["machine"] = json!("laptop");
    place.runner.answer("document.show", copy);
    let newer = read().await.unwrap();
    assert!(newer.last_copy && newer.versions.is_empty());
    assert_eq!((newer.text.as_str(), newer.at), ("Twelve merged.\n", 6_000));
    // What the user puts back there waits for it.
    let restored = phone.restore_document("laptop".into(), "d1".into(), 1);
    assert_eq!(restored.await.unwrap(), None);

    // It is back.
    *laptop.members.lock().unwrap() = members;
    until(&phone, "the laptop back", online).await;
    assert!(!read().await.unwrap().last_copy);
    eventually(|| laptop.taken("document.restore").len() == 1).await;
    place.served.stop().await;
}

/// `holds` within ten seconds.
async fn eventually(holds: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !holds() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("it never happened");
}

const NINE: &str = "# The week\n\nNine merged.\n\n- One waits\n";

/// The document `d1` of `runner` says `text`, the version `number` of its agent's.
fn says(runner: &Runner, number: u64, text: &str) {
    runner.answer(
        "document.show",
        json!({"document": week(number, "agent", number * 1_000), "version": number,
            "text": text, "given": null, "choices": []}),
    );
}

/// The user makes `words` of the passage `place` of `from`.
async fn correct(
    phone: &Core,
    machine: &str,
    from: &str,
    place: u32,
    words: &str,
) -> flottille_mobile::DocumentCorrection {
    let title = "The week".to_owned();
    phone
        .correct_document(
            machine.into(),
            "d1".into(),
            title,
            from.into(),
            place,
            words.into(),
        )
        .await
        .unwrap()
}

/// The corrections `runner` was sent, each once however often it came: its nonce and its params.
fn edits(runner: &Runner) -> Vec<Value> {
    let mut nonces = Vec::new();
    let mut found = Vec::new();
    for took in runner.taken("document.edit") {
        let nonce = took.0["signed"]["nonce"].clone();
        if !nonces.contains(&nonce) {
            nonces.push(nonce);
            found.push(params_of(&took));
        }
    }
    found
}

/// The laptop, linked, whose document says `NINE`; its members, to put it off with.
async fn with_a_laptop(place: &Place) -> (Runner, Arc<Core>) {
    let laptop = place.runner("laptop", 2).await;
    let (phone, _taken) = place.linked().await;
    until(&phone, "the laptop online", |view| {
        machine(view, "laptop").online
    })
    .await;
    laptop.watched().await;
    says(&laptop, 1, NINE);
    (laptop, phone)
}

async fn turned_off(phone: &Core, runner: &Runner) -> Option<Members> {
    let members = runner.members.lock().unwrap().take();
    runner.cut();
    let name = runner.name.clone();
    until(phone, "it is off", |view| !machine(view, &name).online).await;
    members
}

#[tokio::test(flavor = "multi_thread")]
async fn a_passage_is_corrected_from_the_text_it_was_read_in() {
    let place = Place::new().await;
    let runner = &place.runner;
    let (phone, _taken) = place.linked().await;
    says(runner, 1, NINE);
    let read = phone.document("server".into(), "d1".into()).await.unwrap();
    let typed: Vec<(bool, u32, &str)> = (read.passages.iter())
        .map(|it| (it.corrected, it.place, it.written.as_str()))
        .collect();
    assert_eq!(
        typed,
        [
            (true, 0, "The week"),
            (true, 1, "Nine merged."),
            (true, 2, "One waits")
        ]
    );

    runner.answer(
        "document.edit",
        json!({"document": week(2, "user", 2_000), "changed": true, "masked": true}),
    );
    let made = correct(&phone, "server", &read.text, 2, "Two wait").await;
    let page = made.text.unwrap();
    assert_eq!(page.text, "# The week\n\nNine merged.\n\n- Two wait\n");
    let mine: Vec<bool> = page.passages.iter().map(|it| it.mine).collect();
    assert_eq!(mine, [false, false, true]);
    let settled = phone.correction_settled(made.write).await.unwrap();
    let flottille_mobile::DocumentSettled::Saved { notices } = settled else {
        panic!("{settled:?}");
    };
    assert_eq!(notices.len(), 1);
    assert_eq!(
        edits(runner),
        [json!({"document": "d1", "from": NINE, "text": page.text})]
    );

    // Typed as it was, there is nothing to save.
    let made = correct(&phone, "server", NINE, 1, "Nine merged.\n").await;
    assert_eq!(made.write, 0);
    assert_eq!(edits(runner).len(), 1);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_typed_is_there_after_the_app_was_killed_and_goes_once_linked() {
    let place = Place::new().await;
    let (laptop, phone) = with_a_laptop(&place).await;
    let read = phone.document("laptop".into(), "d1".into()).await.unwrap();
    let members = turned_off(&phone, &laptop).await;
    // Two of them, the second written in what the first made.
    let first = correct(&phone, "laptop", &read.text, 1, "Ten merged.").await;
    let settled = phone.correction_settled(first.write).await.unwrap();
    assert_eq!(settled, flottille_mobile::DocumentSettled::Waits);
    let first = first.text.unwrap().text;
    let second = correct(&phone, "laptop", &first, 2, "Nobody waits").await;
    let second = second.text.unwrap().text;
    assert_eq!(second, "# The week\n\nTen merged.\n\n- Nobody waits\n");
    // Killed: nothing of it is told to end.
    drop(phone);

    let phone = place.phone();
    phone.connect(Arc::new(Taken::default())).await.unwrap();
    until(&phone, "the server", |view| machine(view, "server").online).await;
    assert!(edits(&laptop).is_empty());
    // Its page reads with them, from the copy of another machine.
    let mut copy = json!({"document": week(1, "agent", 1_000), "version": 1, "text": NINE,
        "given": null, "choices": []});
    copy["document"]["machine"] = json!("laptop");
    place.runner.answer("document.show", copy);
    let read = phone.document("laptop".into(), "d1".into()).await.unwrap();
    assert!(read.last_copy);
    assert_eq!(read.text, second);
    let mine: Vec<bool> = read.passages.iter().map(|it| it.mine).collect();
    assert_eq!(mine, [false, true, true]);

    *laptop.members.lock().unwrap() = members;
    until(&phone, "the laptop back", |view| {
        machine(view, "laptop").online
    })
    .await;
    eventually(|| edits(&laptop).len() == 2).await;
    assert_eq!(
        edits(&laptop),
        [
            json!({"document": "d1", "from": NINE, "text": first, "apart": true}),
            json!({"document": "d1", "from": first, "text": second, "apart": true}),
        ]
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_comes_while_the_user_types_undoes_nothing() {
    let place = Place::new().await;
    let runner = &place.runner;
    let (phone, _taken) = place.linked().await;
    says(runner, 1, NINE);
    let read = phone.document("server".into(), "d1".into()).await.unwrap();
    // Its machine keeps the answer for itself: the correction waits, and shows.
    runner.answer("document.edit", json!({"refused": "busy"}));
    // The agent changed the title and took what waits away meanwhile.
    says(runner, 2, "# Our week\n\nNine merged.\n");
    let newer = phone.document("server".into(), "d1".into()).await.unwrap();
    assert_eq!(newer.passages.len(), 2);

    let made = correct(&phone, "server", &read.text, 1, "Ten merged.").await;

    // Written from what was read then: the words are the user's, the rest the agent's.
    assert_eq!(made.text.unwrap().text, "# Our week\n\nTen merged.\n");
    eventually(|| !edits(runner).is_empty()).await;
    assert_eq!(edits(runner)[0]["from"], NINE);
    // Read again before it is taken, it is there.
    let read = phone.document("server".into(), "d1".into()).await.unwrap();
    assert_eq!(read.text, "# Our week\n\nTen merged.\n");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_correction_for_a_machine_that_is_off_waits_and_is_said() {
    let place = Place::new().await;
    let (laptop, phone) = with_a_laptop(&place).await;
    place.runner.keeps.store(true, Ordering::SeqCst);
    laptop.keeps.store(true, Ordering::SeqCst);
    let read = phone.document("laptop".into(), "d1".into()).await.unwrap();
    let members = turned_off(&phone, &laptop).await;

    let made = correct(&phone, "laptop", &read.text, 1, "Ten merged.").await;
    assert!(made.text.unwrap().text.contains("Ten merged."));
    let settled = phone.correction_settled(made.write).await.unwrap();
    assert_eq!(settled, flottille_mobile::DocumentSettled::Waits);

    // Another machine of the user's that is there has it too, the very request.
    eventually(|| place.runner.taken("document.edit").len() == 1).await;
    let left = place.runner.taken("document.edit").remove(0).0;
    assert_eq!(left["machine"], "laptop");
    // A choice waits as well.
    let chosen = phone.choose_passage("laptop".into(), "d1".into(), 7, true);
    assert!(!chosen.await.unwrap());

    *laptop.members.lock().unwrap() = members;
    until(&phone, "the laptop back", |view| {
        machine(view, "laptop").online
    })
    .await;
    eventually(|| !laptop.taken("document.choose").is_empty()).await;
    let sent = laptop.taken("document.edit").remove(0).0;
    assert_eq!(sent, left, "the same request, whoever brings it");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_correction_whose_answer_is_lost_is_sent_as_it_was() {
    let place = Place::new().await;
    let runner = &place.runner;
    runner.keeps.store(true, Ordering::SeqCst);
    runner.lost.lock().unwrap().push("document.edit".into());
    let (phone, _taken) = place.linked().await;
    says(runner, 1, NINE);
    let made = correct(&phone, "server", NINE, 1, "Ten merged.").await;
    let settled = phone.correction_settled(made.write).await.unwrap();
    assert!(matches!(
        settled,
        flottille_mobile::DocumentSettled::Saved { .. }
    ));
    let sent = runner.taken("document.edit");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].0, sent[1].0, "its machine knows it");

    // A machine of before refuses it so: it is signed again.
    runner.keeps.store(false, Ordering::SeqCst);
    let made = correct(&phone, "server", NINE, 1, "Twelve merged.").await;
    eventually(|| runner.taken("document.edit").len() == 3).await;
    runner.lost.lock().unwrap().clear();
    let settled = phone.correction_settled(made.write).await.unwrap();
    assert!(matches!(
        settled,
        flottille_mobile::DocumentSettled::Saved { .. }
    ));
    assert_eq!(edits(runner).len(), 3);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn words_no_machine_takes_are_said_until_the_user_lets_them_go() {
    let place = Place::new().await;
    let runner = &place.runner;
    let (phone, _taken) = place.linked().await;
    says(runner, 1, NINE);
    // The document was removed meanwhile.
    runner.refuse_as("document.edit", "not-found", "there is no document d1");
    let made = correct(&phone, "server", NINE, 1, "Ten merged.").await;
    let settled = phone.correction_settled(made.write).await.unwrap();
    assert_eq!(settled, flottille_mobile::DocumentSettled::Aside);
    runner.refuse_as("document.edit", "refused", "what you wrote is too long");
    let made = correct(&phone, "server", NINE, 1, "Too long.").await;
    phone.correction_settled(made.write).await.unwrap();

    let said = |phone: &Core| -> Vec<(String, String, String)> {
        let asides = phone.view().asides.into_iter();
        asides.map(|it| (it.title, it.words, it.why)).collect()
    };
    let expected = [
        (
            "The week".to_owned(),
            "Ten merged.".to_owned(),
            "This document was removed.".to_owned(),
        ),
        (
            "The week".to_owned(),
            "Too long.".to_owned(),
            "server did not take it: what you wrote is too long.".to_owned(),
        ),
    ];
    assert_eq!(said(&phone), expected);
    // Killed before they were read: they are there still.
    drop(phone);
    let phone = place.phone();
    assert_eq!(said(&phone), expected);
    let first = phone.view().asides[0].id;
    phone.let_aside_go(first).await.unwrap();
    assert_eq!(said(&phone), expected[1..]);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn words_that_wait_as_the_phone_leaves_its_hub_are_said() {
    let place = Place::new().await;
    let (laptop, phone) = with_a_laptop(&place).await;
    turned_off(&phone, &laptop).await;
    let made = correct(&phone, "laptop", NINE, 1, "Ten merged.").await;
    phone.correction_settled(made.write).await.unwrap();

    phone.leave().await.unwrap();

    let asides = phone.view().asides;
    assert_eq!(asides.len(), 1);
    assert_eq!(asides[0].words, "Ten merged.");
    assert!(asides[0].why.contains("removed from your hub"));
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_of_before_lists_no_document_and_nothing_is_said_of_it() {
    let place = Place::new().await;
    place.runner.refuse_as(
        "document.list",
        "unknown-method",
        "unknown method `document.list`",
    );
    let phone = with_a_bot(&place).await;
    assert_eq!(place.runner.taken("document.list").len(), 1);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let view = phone.view();
    assert!(!the_page(&view).documents_read);
    assert_eq!(view.said, Vec::<String>::new());
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_passage_of_a_document_is_quoted_with_no_message_it_was_written_in() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let passage = Quote {
        text: "Eleven merged.".into(),
        answer: String::new(),
        agent: String::new(),
        seq: 0,
    };
    phone
        .send_bot(
            "server".into(),
            "b1".into(),
            "[Quote 1] Which?".into(),
            vec![],
            vec![],
            vec![passage],
        )
        .await
        .unwrap();
    let sent = params_of(&place.runner.taken("bot.send")[0]);
    assert_eq!(sent["quotes"][0]["text"], "Eleven merged.");
    assert!(sent["quotes"][0]["from"].is_null());
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_correction_refused_whose_answer_is_lost_is_refused_again_and_said() {
    let place = Place::new().await;
    let runner = &place.runner;
    runner.keeps.store(true, Ordering::SeqCst);
    let (phone, _taken) = place.linked().await;
    says(runner, 1, NINE);
    runner.refuse_as("document.edit", "not-found", "there is no document d1");
    runner.lost.lock().unwrap().push("document.edit".into());

    let made = correct(&phone, "server", NINE, 1, "Ten merged.").await;
    let settled = phone.correction_settled(made.write).await.unwrap();

    assert_eq!(settled, flottille_mobile::DocumentSettled::Aside);
    assert_eq!(phone.view().asides[0].words, "Ten merged.");
    let sent = runner.taken("document.edit");
    assert_eq!(sent.len(), 2, "as it was, and never signed again");
    assert_eq!(sent[0].0, sent[1].0);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_waits_of_a_document_is_left_with_one_machine_in_its_order() {
    let place = Place::new().await;
    let other = place.runner("spare", 3).await;
    let (laptop, phone) = with_a_laptop(&place).await;
    until(&phone, "the spare", |view| machine(view, "spare").online).await;
    other.watched().await;
    for relay in [&place.runner, &other] {
        relay.keeps.store(true, Ordering::SeqCst);
    }
    turned_off(&phone, &laptop).await;
    let first = correct(&phone, "laptop", NINE, 1, "Ten merged.").await;
    let left = |runner: &Runner| edits(runner).len();
    eventually(|| left(&place.runner) + left(&other) == 1).await;
    let (keeper, spare) = match left(&other) {
        1 => (&other, &place.runner),
        _ => (&place.runner, &other),
    };
    // Its answer said, before that machine goes.
    phone.correction_settled(first.write).await.unwrap();
    let members = turned_off(&phone, keeper).await;

    // The same passage again: the other machine is there, and is not given it.
    correct(&phone, "laptop", NINE, 1, "Eleven merged.").await;
    // What waits of another document is not stopped by it.
    let title = "Plan".to_owned();
    let text = "One.\n".to_owned();
    let plan = phone.correct_document(
        "laptop".into(),
        "d2".into(),
        title,
        text,
        0,
        "Two.".to_owned(),
    );
    plan.await.unwrap();
    eventually(|| left(spare) == 1).await;
    assert_eq!(edits(spare)[0]["document"], "d2");

    // It is back: what follows goes there, after the first.
    *keeper.members.lock().unwrap() = members;
    eventually(|| left(keeper) == 2).await;
    let texts: Vec<String> = edits(keeper)
        .iter()
        .map(|edit| edit["text"].as_str().unwrap().to_owned())
        .collect();
    assert!(texts[0].contains("Ten merged.") && texts[1].contains("Eleven merged."));
    assert_eq!(left(spare), 1);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_a_machine_does_not_keep_stops_its_document_alone() {
    let place = Place::new().await;
    let (laptop, phone) = with_a_laptop(&place).await;
    place.runner.keeps.store(true, Ordering::SeqCst);
    // It has no such choice in its copy.
    place
        .runner
        .refuse_as("document.choose", "not-found", "nothing to choose as 7");
    turned_off(&phone, &laptop).await;
    let chosen = phone.choose_passage("laptop".into(), "d1".into(), 7, true);
    assert!(!chosen.await.unwrap());
    correct(&phone, "laptop", NINE, 1, "Ten merged.").await;
    let plan = phone.correct_document(
        "laptop".into(),
        "d2".into(),
        "Plan".into(),
        "One.\n".into(),
        0,
        "Two.".into(),
    );
    plan.await.unwrap();

    eventually(|| !edits(&place.runner).is_empty()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let left: Vec<Value> = edits(&place.runner)
        .iter()
        .map(|edit| edit["document"].clone())
        .collect();
    assert_eq!(left, ["d2"], "what follows the choice waits with it");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_correction_left_with_a_machine_is_read_until_its_copy_says_it_holds_it() {
    let place = Place::new().await;
    let (laptop, phone) = with_a_laptop(&place).await;
    place.runner.keeps.store(true, Ordering::SeqCst);
    let read = || phone.document("laptop".into(), "d1".into());
    read().await.unwrap();
    turned_off(&phone, &laptop).await;
    let made = correct(&phone, "laptop", NINE, 1, "Ten merged.").await;
    let ten = made.text.unwrap().text;
    phone.correction_settled(made.write).await.unwrap();
    eventually(|| edits(&place.runner).len() == 1).await;
    let copy = |text: &str, holds: Value| {
        let mut document = week(1, "agent", 1_500);
        document["machine"] = json!("laptop");
        document["waiting"] = json!(holds.as_array().unwrap().len());
        json!({"document": document, "version": 1, "text": text, "given": null, "choices": [],
            "holds": holds})
    };

    // Read as it was before it was left there.
    place.runner.answer("document.show", copy(NINE, json!([])));
    assert_eq!(read().await.unwrap().text, ten);
    // It holds it, and what was written over it there since.
    let nonce = place.runner.taken("document.edit")[0].0["signed"]["nonce"].clone();
    let over = ten.replace("Ten", "Twelve");
    place
        .runner
        .answer("document.show", copy(&over, json!([nonce, "another"])));
    assert_eq!(read().await.unwrap().text, over);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_choice_or_a_version_put_back_that_waited_and_is_refused_is_said() {
    let place = Place::new().await;
    let (laptop, phone) = with_a_laptop(&place).await;
    phone.document("laptop".into(), "d1".into()).await.unwrap();
    let members = turned_off(&phone, &laptop).await;
    let chosen = phone.choose_passage("laptop".into(), "d1".into(), 7, true);
    assert!(!chosen.await.unwrap());
    let restored = phone.restore_document("laptop".into(), "d1".into(), 1);
    assert_eq!(restored.await.unwrap(), None);
    laptop.refuse("document.choose", "there is nothing to choose as 7");
    laptop.refuse("document.restore", "it says so already");

    *laptop.members.lock().unwrap() = members;

    let view = until(&phone, "both said", |view| view.said.len() >= 2).await;
    assert_eq!(
        view.said,
        [
            "Your choice in “The week” is not made. laptop did not take it: there is nothing to \
             choose as 7.",
            "Version 1 of “The week” is not put back. laptop did not take it: it says so already.",
        ]
    );
    // One its page waits for is said there alone.
    let refused = phone.choose_passage("laptop".into(), "d1".into(), 8, true);
    assert!(refused.await.is_err());
    assert_eq!(phone.view().said.len(), 2);
    place.served.stop().await;
}

/// A clock at UTC.
struct Utc;

impl Offsets for Utc {
    fn at(&self, _ms: u64) -> i32 {
        0
    }
}

const HOUR: u64 = 3_600_000;

fn now() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.unwrap().as_millis() as u64
}

/// What the bar of the page says, `None` for no bar.
fn bar(view: &ViewState) -> Option<LimitBarSaid> {
    let page = view.conversation.as_ref()?;
    let whom = if page.bot { &page.title } else { "" };
    limit_bar_said(
        page.limit.clone()?,
        whom.to_owned(),
        now(),
        false,
        Arc::new(Utc),
    )
}

/// The wait of a session or a bot, as its machine says it.
fn waits(reset_at: Option<u64>, limited_at: u64) -> Value {
    json!({"reset_at": reset_at, "resume": reset_at.is_some(), "limited_at": limited_at,
        "sentence": null, "limit": "Weekly", "account": "Claude", "tried_at": null,
        "again_at": null, "waiting": 3})
}

/// What the runner says of `agent` from now on, `limit` added to its line.
fn at_a_limit(runner: &Runner, agent: &str, limit: &Value) {
    let mut line = json!({"id": agent, "project": "app", "title": "Fix the login",
        "parent": null, "state": "idle", "gate_mode": "auto"});
    for (key, value) in limit.as_object().unwrap() {
        line[key] = value.clone();
    }
    runner.show(line.clone(), None);
    runner.answer(
        "agent.tree",
        tree_of(json!([{"agent": line, "doing": "idle", "questions": []}])),
    );
    runner.answer("agent.status", json!({"agent": line}));
}

/// The phone on the page of the session `a1`, whose line says `limit`.
async fn on_a_page_at_a_limit(place: &Place, limit: Value) -> Arc<Core> {
    at_a_limit(&place.runner, "a1", &limit);
    place
        .runner
        .answer("agent.list", json!({"agents": [a1("auto", "idle")]}));
    let (phone, _taken) = place.linked().await;
    until(&phone, "the session listed", |view| {
        !view.projects.is_empty()
    })
    .await;
    phone
        .follow("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();
    phone
}

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_limit_is_said_by_a_bar_over_the_composer() {
    // A session's.
    let place = Place::new().await;
    let phone = on_a_page_at_a_limit(&place, json!({})).await;
    assert_eq!(bar(&phone.view()), None);
    let reset = now() + 96 * HOUR;
    let limit = json!({"quota": waits(Some(reset), 1)});
    at_a_limit(&place.runner, "a1", &limit);
    place
        .runner
        .emit("agent.quota", json!({"agent": "a1", "limited": true}));
    let view = until(&phone, "the bar", |view| bar(view).is_some()).await;
    let said = bar(&view).unwrap();
    assert_eq!(said.title, "Usage limit reached");
    assert!(said.detail.starts_with("Weekly · resumes "), "{said:?}");
    assert_eq!(said.waiting.as_deref(), Some("3 things wait for it"));
    assert!(view.projects[0].sessions[0].limit.is_some(), "its row too");

    // Over before its reset: said for a moment, then the bar goes.
    at_a_limit(&place.runner, "a1", &json!({}));
    place.runner.emit(
        "agent.quota",
        json!({"agent": "a1", "limited": false, "why": "resumed"}),
    );
    let view = until(&phone, "the end", |view| {
        bar(view).is_some_and(|bar| bar.over)
    })
    .await;
    let said = bar(&view).unwrap();
    assert_eq!(
        (said.title.as_str(), said.detail.as_str(), said.act),
        ("Limit lifted early", "resuming", None)
    );
    assert_eq!(view.projects[0].sessions[0].limit, None);
    until(&phone, "the bar gone", |view| bar(view).is_none()).await;
    place.served.stop().await;

    // A bot's, which says what waits by its name.
    let place = Place::new().await;
    let (phone, _taken) = on_ada_s_page(&place).await;
    at_a_limit(&place.runner, "b1", &limit);
    place
        .runner
        .emit("agent.quota", json!({"agent": "b1", "limited": true}));
    let view = until(&phone, "her bar", |view| bar(view).is_some()).await;
    let said = bar(&view).unwrap();
    assert_eq!(said.waiting.as_deref(), Some("3 things wait for Ada"));
    assert!(view.bots[0].limit.is_some(), "her row too");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_choice_for_the_reset_is_taken_from_the_phone() {
    let place = Place::new().await;
    let mut quota = waits(Some(now() + HOUR), 1);
    let phone = on_a_page_at_a_limit(&place, json!({"quota": quota})).await;
    let act = |phone: &Core| bar(&phone.view()).and_then(|bar| bar.act);
    assert_eq!(act(&phone), Some(LimitAct::DontResume));

    quota["resume"] = json!(false);
    place
        .runner
        .answer("agent.quota_resume", json!({"quota": quota}));
    let choose = |resume: bool| phone.quota_resume("server".to_owned(), "a1".to_owned(), resume);
    choose(false).await.unwrap();
    let said = bar(&phone.view()).unwrap();
    assert_eq!(said.button, "Resume at the reset");
    assert!(said.quiet && said.enabled, "{said:?}");
    assert!(said.detail.starts_with("Weekly · resets "), "{said:?}");
    assert_eq!(
        params_of(&place.runner.taken("agent.quota_resume")[0]),
        json!({"agent": "a1", "resume": false})
    );

    // Refused, it goes back, and the phone says why.
    place
        .runner
        .refuse("agent.quota_resume", "agent a1 does not wait");
    let why = choose(true).await.unwrap_err();
    assert_eq!(
        why.to_string(),
        "The resume at the reset was not changed: agent a1 does not wait"
    );
    assert_eq!(act(&phone), Some(LimitAct::Resume));
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn try_now_is_offered_when_the_reset_is_unknown() {
    let place = Place::new().await;
    let quota = json!({"reset_at": null, "resume": false, "limited_at": 1, "waiting": 0});
    let phone = on_a_page_at_a_limit(&place, json!({"quota": quota})).await;
    let said = bar(&phone.view()).unwrap();
    assert_eq!(
        (said.detail.as_str(), said.button.as_str(), said.enabled),
        ("reset time unknown", "Try now", true)
    );
    let tries = || phone.quota_try("server".to_owned(), "a1".to_owned());
    tries().await.unwrap();
    let said = bar(&phone.view()).unwrap();
    assert_eq!((said.detail.as_str(), said.enabled), ("trying…", false));
    // One at a time.
    tries().await.unwrap();
    assert_eq!(place.runner.taken("agent.quota_try").len(), 1);

    // Refused again by its provider.
    let quota = json!({"reset_at": null, "resume": false, "limited_at": 2, "tried_at": 2,
        "waiting": 0});
    at_a_limit(&place.runner, "a1", &json!({"quota": quota}));
    place
        .runner
        .emit("agent.quota", json!({"agent": "a1", "limited": true}));
    until(&phone, "still reached", |view| {
        bar(view).is_some_and(|bar| bar.detail.starts_with("still reached"))
    })
    .await;

    // Refused by its machine: nothing tries.
    place
        .runner
        .refuse("agent.quota_try", "agent a1 does not wait");
    let why = tries().await.unwrap_err();
    assert_eq!(why.to_string(), "Not tried: agent a1 does not wait");
    assert!(bar(&phone.view()).unwrap().enabled);

    // A machine of before 0.7.7, which names neither the limit nor its account, takes no try.
    let quota = json!({"reset_at": null, "resume": false, "limited_at": 3});
    at_a_limit(&place.runner, "a1", &json!({"quota": quota}));
    place
        .runner
        .emit("agent.quota", json!({"agent": "a1", "limited": true}));
    let view = until(&phone, "no button", |view| {
        bar(view).is_some_and(|bar| bar.act.is_none())
    })
    .await;
    assert_eq!(bar(&view).unwrap().detail, "reset time unknown");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_limit_whose_read_was_lost_is_read_by_the_next_link() {
    let place = Place::new().await;
    place
        .runner
        .answer("agent.list", json!({"agents": [a1("auto", "idle")]}));
    let (phone, _taken) = place.linked().await;
    until(&phone, "the session listed", |view| {
        !view.projects.is_empty()
    })
    .await;
    let limit = json!({"quota": waits(Some(now() + HOUR), 1)});
    at_a_limit(&place.runner, "a1", &limit);
    let silent = &place.runner.silent;
    *silent.lock().unwrap() = Some("agent.status".to_owned());
    place
        .runner
        .emit("agent.quota", json!({"agent": "a1", "limited": true}));
    for _ in 0..500 {
        if !place.runner.taken("agent.status").is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    *silent.lock().unwrap() = None;
    place.runner.cut();
    until(&phone, "its row says it", |view| {
        let mut sessions = view.projects.iter().flat_map(|project| &project.sessions);
        sessions.any(|session| session.limit.is_some())
    })
    .await;
    assert_eq!(
        place.runner.taken("agent.status").len(),
        2,
        "asked once more"
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn several_on_one_limit_have_one_line_in_the_list() {
    let place = Place::new().await;
    let quota = waits(Some(now() + 96 * HOUR), 1);
    let session = |id: &str, quota: &Value| {
        json!({"id": id, "project": "app", "title": id, "parent": null, "state": "idle",
            "quota": quota})
    };
    let mut bot = ada(true);
    bot["quota"] = quota.clone();
    place.runner.answer(
        "agent.list",
        json!({"agents": [session("a1", &quota), session("a2", &quota), session("a3", &json!(null))]}),
    );
    place.runner.answer("bot.list", json!({"bots": [bot]}));
    let (phone, _taken) = place.linked().await;
    let view = until(&phone, "all listed", |view| {
        !view.projects.is_empty() && !view.bots.is_empty()
    })
    .await;
    let said = |view: &ViewState| -> LimitsSaid {
        let sessions = view.projects.iter().flat_map(|project| &project.sessions);
        let sessions = sessions.map(|held| (&held.agent, &held.limit, None));
        let bots = view.bots.iter();
        let bots = bots.map(|held| (&held.bot, &held.limit, Some(held.name.clone())));
        let waiters = sessions.chain(bots).filter_map(|(id, limit, bot)| {
            Some(LimitWaiter {
                id: id.clone(),
                wait: limit.clone()?,
                bot,
            })
        });
        limits_said(waiters.collect(), now(), false, Arc::new(Utc))
    };
    let all = said(&view);
    assert_eq!(all.lines.len(), 1);
    assert_eq!(all.lines[0].title, "Claude · weekly limit");
    assert_eq!(all.lines[0].who, "2 sessions and Ada resume");
    let rows = all.rows.iter();
    let rows: Vec<(&str, &str)> = rows.map(|row| (&*row.id, &*row.said)).collect();
    assert_eq!(rows, [("a1", ""), ("a2", ""), ("b1", "")]);

    // Alone, the row says it.
    for id in ["a2", "b1"] {
        place.runner.emit(
            "agent.quota",
            json!({"agent": id, "limited": false, "why": "resumed"}),
        );
    }
    let view = until(&phone, "one waits", |view| said(view).rows.len() == 1).await;
    let alone = said(&view);
    assert!(alone.lines.is_empty());
    assert!(alone.rows[0].said.starts_with("resumes "), "{alone:?}");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_limit_near_is_closed_once() {
    let place = Place::new().await;
    let near = |reset_at: u64| {
        json!({"limit_near": {"limit": "Weekly", "used": 92, "reset_at": reset_at,
            "account": "Claude"}})
    };
    let reset = now() + 96 * HOUR;
    let phone = on_a_page_at_a_limit(&place, near(reset)).await;
    let said = bar(&phone.view()).unwrap();
    assert_eq!(said.title, "92% of the weekly limit used");
    assert_eq!((said.act, said.quiet), (Some(LimitAct::Close), true));
    phone.close_limit();
    assert_eq!(bar(&phone.view()), None);

    // The phone keeps it, for the app's next start.
    phone.disconnect();
    let again = place.phone();
    connected(&again, Arc::new(Taken::default()), &place.runner).await;
    until(&again, "the session listed", |view| {
        !view.projects.is_empty()
    })
    .await;
    again
        .follow("server".to_owned(), "a1".to_owned())
        .await
        .unwrap();
    assert_eq!(bar(&again.view()), None);

    // Its next window is another limit.
    at_a_limit(&place.runner, "a1", &near(reset + 168 * HOUR));
    place
        .runner
        .emit("provider.limits_read", json!({"name": "claude"}));
    until(&again, "the next one", |view| bar(view).is_some()).await;
    place.served.stop().await;
}

/// The user writes `text` to the session `a1` of the laptop.
async fn write(phone: &Core, text: &str, quotes: Vec<Quote>) -> Result<bool, MobileError> {
    phone
        .send(
            "laptop".to_owned(),
            "a1".to_owned(),
            text.to_owned(),
            vec![],
            vec![],
            quotes,
            vec![],
        )
        .await
}

/// The messages `runner` was brought for `machine`, each once however often it came: a session
/// reads a delivery once.
fn brought(runner: &Runner, machine: &str) -> Vec<String> {
    let mut deliveries = Vec::new();
    let mut found = Vec::new();
    for method in ["agent.send", "bot.send"] {
        for took in runner.taken(method) {
            let params = params_of(&took);
            if took.0["machine"] == machine && !deliveries.contains(&params["delivery"]) {
                found.push(params["message"].as_str().unwrap().to_owned());
                deliveries.push(params["delivery"].clone());
            }
        }
    }
    found
}

fn waiting_messages(phone: &Core) -> Vec<String> {
    let messages = phone.view().messages.into_iter();
    messages.map(|message| message.text).collect()
}

/// The laptop is off, the server on, which keeps what is written for it; the laptop holds the
/// session `a1` and the bot Ada.
async fn with_a_laptop_off(place: &Place) -> (Runner, Arc<Core>, Option<Members>) {
    let laptop = place.runner("laptop", 2).await;
    laptop.answer(
        "agent.list",
        json!({"agents": [{"id": "a1", "project": "app", "title": "Fix the login",
            "parent": null, "state": "idle", "created_at": 5, "exchanged_at": 9}]}),
    );
    laptop.answer("bot.list", json!({"bots": [ada(false)]}));
    for runner in [&laptop, &place.runner] {
        runner.keeps.store(true, Ordering::SeqCst);
    }
    let (phone, _taken) = place.linked().await;
    until(&phone, "the laptop's session and bot", |view| {
        !view.projects.is_empty() && !view.bots.is_empty()
    })
    .await;
    laptop.watched().await;
    let members = turned_off(&phone, &laptop).await;
    (laptop, phone, members)
}

async fn back(phone: &Core, laptop: &Runner, members: Option<Members>) {
    *laptop.members.lock().unwrap() = members;
    until(phone, "the laptop back", |view| {
        machine(view, "laptop").online
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_to_a_machine_that_is_off_waits_and_is_read_once_it_is_back() {
    let place = Place::new().await;
    let (laptop, phone, members) = with_a_laptop_off(&place).await;

    assert!(!write(&phone, "Ship it.", vec![]).await.unwrap());

    let shown = phone.view().messages;
    assert_eq!(shown.len(), 1);
    assert_eq!(
        (shown[0].machine.as_str(), shown[0].agent.as_str()),
        ("laptop", "a1")
    );
    assert_eq!(shown[0].text, "Ship it.");
    // The machine that is on has it too, the very request, then the second after it.
    eventually(|| brought(&place.runner, "laptop") == ["Ship it."]).await;
    assert!(!write(&phone, "Then sleep.", vec![]).await.unwrap());
    eventually(|| brought(&place.runner, "laptop") == ["Ship it.", "Then sleep."]).await;
    assert_eq!(waiting_messages(&phone), ["Ship it.", "Then sleep."]);

    back(&phone, &laptop, members).await;
    // One written now goes after those that waited.
    assert!(write(&phone, "Good night.", vec![]).await.unwrap());
    assert_eq!(
        brought(&laptop, "laptop"),
        ["Ship it.", "Then sleep.", "Good night."]
    );
    assert_eq!(
        laptop.taken("agent.send")[0].0,
        place.runner.taken("agent.send")[0].0,
        "the same request, whoever brings it"
    );
    assert!(phone.view().messages.is_empty());
    assert!(phone.view().asides.is_empty());
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_to_a_bot_of_a_machine_that_is_off_waits_with_its_quotes() {
    let place = Place::new().await;
    let (laptop, phone, members) = with_a_laptop_off(&place).await;
    let quote = Quote {
        text: "Merged this morning.".to_owned(),
        answer: String::new(),
        agent: "b1".to_owned(),
        seq: 4,
    };
    let sent = phone.send_bot(
        "laptop".to_owned(),
        "b1".to_owned(),
        "I agree with [Quote 1]".to_owned(),
        vec![],
        vec![],
        vec![quote],
    );
    assert!(!sent.await.unwrap());

    let shown = phone.view().messages.remove(0);
    assert_eq!(shown.agent, "b1");
    let parts: Vec<(&str, u32, &str)> = (shown.parts.iter())
        .map(|part| (part.words.as_str(), part.number, part.quote.as_str()))
        .collect();
    assert_eq!(
        parts,
        [("I agree with ", 0, ""), ("", 1, "Merged this morning.")]
    );
    back(&phone, &laptop, members).await;
    eventually(|| !laptop.taken("bot.send").is_empty()).await;
    assert_eq!(
        params_of(&laptop.taken("bot.send")[0])["quotes"][0]["text"],
        "Merged this morning."
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_waits_is_taken_back() {
    let place = Place::new().await;
    let (laptop, phone, members) = with_a_laptop_off(&place).await;
    let quote = Quote {
        text: "Merged this morning.".to_owned(),
        answer: String::new(),
        agent: "a1".to_owned(),
        seq: 4,
    };
    write(&phone, "No: [Quote 1]", vec![quote.clone()])
        .await
        .unwrap();
    write(&phone, "Ship it.", vec![]).await.unwrap();
    eventually(|| brought(&place.runner, "laptop").len() == 2).await;
    let left = place.runner.taken("agent.send").remove(0).0;
    // Its answer lost, it is asked again.
    let method = "remote.take_back".to_owned();
    place.runner.lost.lock().unwrap().push(method);
    let first = phone.view().messages[0].id;
    let why = phone.take_message_back(first).await.unwrap_err();
    assert!(why.to_string().contains("may still be sent"), "{why}");
    assert_eq!(waiting_messages(&phone).len(), 2);
    place.runner.lost.lock().unwrap().clear();
    // It took it back all the same: asked again, it says so.
    let nonce = left["signed"]["nonce"].clone();
    place
        .runner
        .take_back(&json!({"machine": "laptop", "nonce": nonce}));

    let first = phone.view().messages[0].id;
    let taken = phone.take_message_back(first).await.unwrap();

    assert_eq!(taken.text, "No: [Quote 1]");
    assert_eq!(taken.quotes, [quote]);
    assert_eq!(taken.whole, "No:\n> Merged this morning.");
    assert_eq!(taken.said, None);
    // From the machine it was left with too, by the number of its request.
    let asked = params_of(&place.runner.taken("remote.take_back")[1]);
    assert_eq!(asked["nonce"], left["signed"]["nonce"]);
    let key: String = (laptop.machine.as_bytes().iter())
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(asked["machine"], key);
    assert_eq!(waiting_messages(&phone), ["Ship it."]);
    // It is not there after the app was killed either, and never sent.
    drop(phone);
    let phone = place.phone();
    assert_eq!(waiting_messages(&phone), ["Ship it."]);
    phone.connect(Arc::new(Taken::default())).await.unwrap();
    back(&phone, &laptop, members).await;
    eventually(|| phone.view().messages.is_empty()).await;
    assert_eq!(brought(&laptop, "laptop"), ["Ship it."]);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_kept_by_a_machine_that_is_off_is_not_said_taken_back() {
    let place = Place::new().await;
    let (laptop, phone, members) = with_a_laptop_off(&place).await;
    write(&phone, "Ship it.", vec![]).await.unwrap();
    eventually(|| !brought(&place.runner, "laptop").is_empty()).await;
    let message = phone.view().messages[0].id;
    let refused = async || {
        let taken = phone.take_message_back(message).await;
        taken.unwrap_err().to_string()
    };

    // One of before cannot give it back.
    place
        .runner
        .refuse_as("remote.take_back", "unknown-method", "unknown method");
    assert!(refused().await.contains("may still be sent"));
    // It sent it already.
    place.runner.refusals.lock().unwrap().clear();
    place.runner.delivers(&laptop);
    assert_eq!(
        refused().await,
        "Not taken back: it left server for laptop, which may have it"
    );
    turned_off(&phone, &place.runner).await;
    assert_eq!(
        refused().await,
        "Not taken back: server keeps it too and is off, so it may still be sent"
    );

    // It waits as it did, and is sent.
    assert_eq!(waiting_messages(&phone), ["Ship it."]);
    back(&phone, &laptop, members).await;
    eventually(|| brought(&laptop, "laptop") == ["Ship it."]).await;
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_whose_answer_is_lost_is_not_taken_back_and_is_brought_again() {
    let place = Place::new().await;
    let (laptop, phone, members) = with_a_laptop_off(&place).await;
    write(&phone, "Ship it.", vec![]).await.unwrap();
    laptop.lost.lock().unwrap().push("agent.send".into());
    back(&phone, &laptop, members).await;
    eventually(|| !laptop.taken("agent.send").is_empty()).await;
    let members = turned_off(&phone, &laptop).await;

    let message = phone.view().messages[0].id;
    let why = phone.take_message_back(message).await.unwrap_err();
    assert_eq!(
        why.to_string(),
        "Not taken back: it was sent to laptop, which may have it"
    );

    laptop.lost.lock().unwrap().clear();
    back(&phone, &laptop, members).await;
    until(&phone, "nothing waits", |view| view.messages.is_empty()).await;
    assert!(laptop.taken("agent.send").len() > 1);
    assert_eq!(brought(&laptop, "laptop"), ["Ship it."], "one delivery");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_waits_is_there_after_the_app_was_killed() {
    let place = Place::new().await;
    let (laptop, phone, members) = with_a_laptop_off(&place).await;
    write(&phone, "Ship it.", vec![]).await.unwrap();
    let to_ada = phone.send_bot(
        "laptop".to_owned(),
        "b1".to_owned(),
        "Watch it.".to_owned(),
        vec![],
        vec![],
        vec![],
    );
    to_ada.await.unwrap();
    drop(phone);

    let phone = place.phone();
    phone.connect(Arc::new(Taken::default())).await.unwrap();
    until(&phone, "the server", |view| machine(view, "server").online).await;
    // Its machine is off since before the app started: the rows are there to open its page.
    let view = phone.view();
    let row = &view.projects[0].sessions[0];
    assert_eq!(view.projects[0].name, "app");
    assert_eq!(
        (row.agent.as_str(), row.title.as_str(), row.created),
        ("a1", "Fix the login", 5)
    );
    assert_eq!(view.bots[0].name, "Ada");
    assert_eq!(view.bots[0].state, "offline");
    phone.follow("laptop".into(), "a1".into()).await.unwrap();
    let view = phone.view();
    let page = the_page(&view);
    assert_eq!(page.title, "Fix the login");
    assert!(!page.child && !page.ended && page.entries.is_empty());
    assert_eq!(waiting_messages(&phone), ["Ship it.", "Watch it."]);

    back(&phone, &laptop, members).await;
    until(&phone, "nothing waits", |view| view.messages.is_empty()).await;
    let mut brought = brought(&laptop, "laptop");
    brought.sort();
    assert_eq!(brought, ["Ship it.", "Watch it."]);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_refused_once_its_machine_is_back_is_said_with_its_words() {
    let place = Place::new().await;
    let (laptop, phone, members) = with_a_laptop_off(&place).await;
    write(&phone, "Ship it.", vec![]).await.unwrap();
    eventually(|| !brought(&place.runner, "laptop").is_empty()).await;
    laptop.refuse_as("agent.send", "not-found", "there is no agent a1");
    back(&phone, &laptop, members).await;
    let view = until(&phone, "its words are said", |view| !view.asides.is_empty()).await;
    assert!(view.messages.is_empty());
    assert!(view.said.is_empty(), "said once: {:?}", view.said);
    // The server, which had it, gave it back: it was not read, and is not sent.
    assert!(
        place
            .runner
            .left
            .lock()
            .unwrap()
            .values()
            .all(|(_, left)| *left == Left::Back)
    );
    let aside = &view.asides[0];
    assert!(aside.message && !aside.unsure);
    assert_eq!(
        (
            aside.title.as_str(),
            aside.why.as_str(),
            aside.words.as_str()
        ),
        (
            "Fix the login",
            "This session is no longer there.",
            "Ship it."
        )
    );

    // Refused as it is sent, it is back in its composer, and nowhere else.
    laptop.refuse_as("agent.send", "refused", "agent a1 has ended");
    let why = write(&phone, "And now?", vec![]).await.unwrap_err();
    assert_eq!(why.to_string(), "agent a1 has ended");
    assert_eq!(phone.view().asides.len(), 1);
    assert!(phone.view().messages.is_empty());
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_read_before_its_session_went_is_not_said_unsent() {
    let place = Place::new().await;
    let (laptop, phone, members) = with_a_laptop_off(&place).await;
    write(&phone, "Ship it.", vec![]).await.unwrap();
    eventually(|| !brought(&place.runner, "laptop").is_empty()).await;
    place.runner.delivers(&laptop);
    laptop.refuse_as("agent.send", "not-found", "there is no agent a1");
    back(&phone, &laptop, members).await;
    let view = until(&phone, "its words are said", |view| !view.asides.is_empty()).await;
    assert!(view.asides[0].unsure);
    assert_eq!(
        view.asides[0].why,
        "This session is no longer there. It may have been read all the same."
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_waits_as_the_phone_leaves_its_hub_is_taken_back_first() {
    let place = Place::new().await;
    let (laptop, phone, _) = with_a_laptop_off(&place).await;
    write(&phone, "Read already.", vec![]).await.unwrap();
    eventually(|| brought(&place.runner, "laptop").len() == 1).await;
    place.runner.delivers(&laptop);
    write(&phone, "Ship it.", vec![]).await.unwrap();
    eventually(|| brought(&place.runner, "laptop").len() == 2).await;

    phone.leave().await.unwrap();

    let view = phone.view();
    assert!(view.messages.is_empty());
    let said: Vec<(&str, bool)> = (view.asides.iter())
        .map(|aside| (aside.words.as_str(), aside.unsure))
        .collect();
    assert_eq!(said, [("Read already.", true), ("Ship it.", false)]);
    assert!(view.asides[1].why.contains("removed from your hub"));
    let kept = |place: &Place| {
        let left = place.runner.left.lock().unwrap();
        left.values().any(|(_, left)| *left == Left::Kept)
    };
    assert!(!kept(&place));
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_whose_machine_leaves_the_hub_is_asked_back_and_said() {
    let place = Place::new().await;
    let (laptop, phone, _) = with_a_laptop_off(&place).await;
    write(&phone, "Ship it.", vec![]).await.unwrap();
    eventually(|| !brought(&place.runner, "laptop").is_empty()).await;
    place
        .served
        .with_hub(|hub| hub.remove("laptop").map(drop))
        .unwrap();
    let view = until(&phone, "its words are said", |view| !view.asides.is_empty()).await;
    assert_eq!(
        view.asides[0].why,
        "laptop is no longer one of your machines."
    );
    assert!(!view.asides[0].unsure);
    assert!(brought(&laptop, "laptop").is_empty());
    place.served.stop().await;
}

/// The phone starts again a month after the messages it keeps were signed.
fn a_month_later(place: &Place, phone: Arc<Core>) -> Arc<Core> {
    drop(phone);
    let file = place.dir.path().join("phone/corrections.json");
    let mut kept: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let month = 30 * 24 * 60 * 60 * 1000 + 1_000;
    for write in kept["writes"].as_array_mut().unwrap() {
        write["request"]["signed"]["at"] = json!(now_millis() - month);
    }
    std::fs::write(&file, kept.to_string()).unwrap();
    place.phone()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_whose_machine_is_off_for_thirty_days_is_said_as_it_was() {
    let place = Place::new().await;
    let (laptop, phone, _) = with_a_laptop_off(&place).await;
    write(&phone, "Read already.", vec![]).await.unwrap();
    eventually(|| brought(&place.runner, "laptop").len() == 1).await;
    // The server brings the first while the app is closed.
    place.runner.delivers(&laptop);
    write(&phone, "Ship it.", vec![]).await.unwrap();
    eventually(|| brought(&place.runner, "laptop").len() == 2).await;

    let phone = a_month_later(&place, phone);
    phone.connect(Arc::new(Taken::default())).await.unwrap();

    let view = until(&phone, "both are said", |view| view.asides.len() == 2).await;
    assert!(view.messages.is_empty());
    let said: Vec<(&str, &str, bool)> = (view.asides.iter())
        .map(|aside| (aside.words.as_str(), aside.why.as_str(), aside.unsure))
        .collect();
    let why = "laptop did not link to this phone for 30 days.";
    let read = format!("{why} It may have been read all the same.");
    assert_eq!(
        said,
        [
            ("Read already.", read.as_str(), true),
            ("Ship it.", why, false)
        ]
    );
    // The server brings it no more.
    place.runner.delivers(&laptop);
    assert_eq!(brought(&laptop, "laptop"), ["Read already."]);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_refused_for_its_date_alone_waits_and_says_why() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let soon = SystemTime::now() + Duration::from_secs(4);
    *place.runner.requests.lock().unwrap() = Requests::new(soon);
    let sent = phone.send(
        "server".to_owned(),
        "a1".to_owned(),
        "Ship it.".to_owned(),
        vec![],
        vec![],
        vec![],
        vec![],
    );
    assert!(!sent.await.unwrap(), "it waits");
    let shown = phone.view().messages.remove(0);
    assert_eq!(
        shown.why.as_deref(),
        Some("server just started, and its clock is ahead of this phone's")
    );
    until(&phone, "it is taken", |view| view.messages.is_empty()).await;
    assert!(phone.view().asides.is_empty());
    let sent = place.runner.taken("agent.send");
    assert!(sent.last().unwrap().1.is_ok());
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_its_machine_cannot_take_now_is_said_at_once_with_its_words() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let why = "app has 8 agents already: wait for one to end";
    place.runner.refuse_as("agent.send", "unavailable", why);
    let refused = phone.send(
        "server".to_owned(),
        "a1".to_owned(),
        "/review".to_owned(),
        vec![],
        vec![],
        vec![],
        vec![],
    );
    assert_eq!(refused.await.unwrap_err().to_string(), why);
    assert!(phone.view().messages.is_empty() && phone.view().asides.is_empty());
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(place.runner.taken("agent.send").len(), 1, "it is run once");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_waited_and_is_not_taken_says_why_and_is_taken_back() {
    let place = Place::new().await;
    let (laptop, phone, members) = with_a_laptop_off(&place).await;
    write(&phone, "/review", vec![]).await.unwrap();
    let why = "app has 8 agents already: wait for one to end";
    *laptop.busy.lock().unwrap() = Some(("/review".to_owned(), why.to_owned()));
    back(&phone, &laptop, members).await;
    let said = format!("laptop: {why}");
    let view = until(&phone, "it says why", |view| {
        view.messages[0].why.as_deref() == Some(&said)
    })
    .await;
    // What is written next goes at once, as from the window: the laptop knows it did not do it.
    assert!(write(&phone, "Then sleep.", vec![]).await.unwrap());
    assert_eq!(waiting_messages(&phone), ["/review"]);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(brought(&laptop, "laptop"), ["/review", "Then sleep."]);
    assert_eq!(laptop.taken("agent.send").len(), 2, "it is not run again");

    let taken = phone.take_message_back(view.messages[0].id).await.unwrap();
    assert_eq!(taken.text, "/review");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_put_off_for_the_clocks_goes_as_they_agree_again() {
    let place = Place::new().await;
    let (phone, _taken) = place.linked().await;
    let ahead = SystemTime::now() + Duration::from_secs(600);
    *place.runner.requests.lock().unwrap() = Requests::new(ahead);
    let sent = phone.send(
        "server".to_owned(),
        "a1".to_owned(),
        "Ship it.".to_owned(),
        vec![],
        vec![],
        vec![],
        vec![],
    );
    assert!(!sent.await.unwrap());
    // Tried after 2, 4 and 8 seconds: the next is far.
    tokio::time::sleep(Duration::from_secs(7)).await;
    let tries = place.runner.taken("agent.send").len();
    let before = SystemTime::now() - Duration::from_secs(600);
    *place.runner.requests.lock().unwrap() = Requests::new(before);
    phone.stop("server".into(), "a1".into()).await.unwrap();
    let gone = async {
        while !phone.view().messages.is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(3), gone)
        .await
        .expect("it goes at once");
    assert!(place.runner.taken("agent.send").len() > tries);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_given_again_to_a_machine_that_sent_it_is_not_said_taken_back() {
    let place = Place::new().await;
    let (laptop, phone, _) = with_a_laptop_off(&place).await;
    place.runner.lost.lock().unwrap().push("agent.send".into());
    write(&phone, "Ship it.", vec![]).await.unwrap();
    eventually(|| !place.runner.taken("agent.send").is_empty()).await;
    // It brought it, and its machine refuses it a second time.
    place.runner.delivers(&laptop);
    place.runner.lost.lock().unwrap().clear();
    let twice = "refused: this request was received already";
    place.runner.refuse_as("agent.send", "refused", twice);
    write(&phone, "Then sleep.", vec![]).await.unwrap();
    eventually(|| place.runner.taken("agent.send").len() > 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;

    let first = phone.view().messages[0].id;
    let why = phone.take_message_back(first).await.unwrap_err();
    assert_eq!(
        why.to_string(),
        "Not taken back: it left server for laptop, which may have it"
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_ends_on_a_full_disk_is_tried_as_any() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new().await;
    let (_laptop, phone, _) = with_a_laptop_off(&place).await;
    write(&phone, "Ship it.", vec![]).await.unwrap();
    eventually(|| !brought(&place.runner, "laptop").is_empty()).await;
    // Asked at each try: how many there are is seen.
    place
        .runner
        .refuse_as("remote.take_back", "unavailable", "the store is busy");
    let writes = |mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(place.phone_folder(), mode).unwrap();
    };
    writes(0o500);
    place
        .served
        .with_hub(|hub| hub.remove("laptop").map(drop))
        .unwrap();
    eventually(|| !place.runner.taken("remote.take_back").is_empty()).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let asked = place.runner.taken("remote.take_back").len();
    assert!(asked <= 3, "asked {asked} times in 3 s");
    assert!(phone.view().asides.is_empty());

    writes(0o700);
    let view = until(&phone, "it is said", |view| !view.asides.is_empty()).await;
    assert_eq!(view.asides[0].words, "Ship it.");
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_a_machine_could_not_keep_is_taken_back_without_it() {
    let place = Place::new().await;
    let (_laptop, phone, _) = with_a_laptop_off(&place).await;
    let full = "100 messages wait for laptop already";
    place.runner.refuse_as("agent.send", "unavailable", full);
    write(&phone, "Ship it.", vec![]).await.unwrap();
    eventually(|| !place.runner.taken("agent.send").is_empty()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    turned_off(&phone, &place.runner).await;
    let message = phone.view().messages[0].id;
    assert_eq!(
        phone.take_message_back(message).await.unwrap().text,
        "Ship it."
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_kept_by_a_machine_no_longer_the_user_s_is_taken_back_and_says_so() {
    let place = Place::new().await;
    let (_laptop, phone, _) = with_a_laptop_off(&place).await;
    write(&phone, "Ship it.", vec![]).await.unwrap();
    eventually(|| !brought(&place.runner, "laptop").is_empty()).await;
    place
        .served
        .with_hub(|hub| hub.remove("server").map(drop))
        .unwrap();
    until(&phone, "the server gone", |view| view.machines.len() == 1).await;
    let view = phone.view();
    assert_eq!(view.messages.len(), 1, "{view:#?}");
    let message = view.messages[0].id;
    let taken = phone.take_message_back(message).await.unwrap();
    assert_eq!(taken.text, "Ship it.");
    assert_eq!(
        taken.said.as_deref(),
        Some("server, no longer one of your machines, had it too and may have sent it before")
    );
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_with_a_small_picture_and_a_file_waits_with_them() {
    let place = Place::new().await;
    let (laptop, phone, members) = with_a_laptop_off(&place).await;
    let pictured = async |phone: &Core, text: &str| {
        let picture = Picture {
            mime: "image/png".to_owned(),
            data: png(),
        };
        let file = AttachedFile {
            name: "notes.txt".to_owned(),
            data: b"Ask Linus.".to_vec(),
        };
        let (machine, agent) = ("laptop".to_owned(), "a1".to_owned());
        phone
            .send(
                machine,
                agent,
                text.to_owned(),
                vec![picture],
                vec![file],
                vec![],
                vec![],
            )
            .await
            .unwrap()
    };
    assert!(!pictured(&phone, "Look.").await);
    assert!(!pictured(&phone, "").await);
    // Killed, they are there still.
    drop(phone);
    let phone = place.phone();
    let shown = phone.view().messages;
    assert_eq!(shown.len(), 2);
    assert_eq!((shown[0].pictures, shown[0].files.len()), (1, 1));
    let read = phone.waiting_picture(shown[0].id, 0).await.unwrap();
    assert_eq!(read, png());

    let taken = phone.take_message_back(shown[1].id);
    phone.connect(Arc::new(Taken::default())).await.unwrap();
    until(&phone, "the server", |view| machine(view, "server").online).await;
    let taken = taken.await.unwrap();
    assert_eq!(taken.pictures[0].data, png());
    assert_eq!(taken.files[0].data, b"Ask Linus.");

    back(&phone, &laptop, members).await;
    until(&phone, "nothing waits", |view| view.messages.is_empty()).await;
    let sent = laptop.taken("agent.send");
    let read = sent.iter().find(|took| took.1.is_ok()).unwrap();
    let params = params_of(read);
    assert_eq!(params["message"], "Look.");
    assert_eq!(params["images"][0]["mime"], "image/png");
    assert_eq!(params["files"][0]["name"], "notes.txt");
    // Nothing of them stays on the phone.
    let kept = std::fs::read_dir(place.phone_folder()).unwrap().flatten();
    let kept = kept.filter(|file| {
        file.file_name()
            .to_str()
            .is_some_and(|name| name.starts_with("message-"))
    });
    assert_eq!(kept.count(), 0);
    place.served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_with_a_large_picture_waits_for_no_machine_and_goes_after_those_that_do() {
    let place = Place::new().await;
    let (laptop, phone, members) = with_a_laptop_off(&place).await;
    let pictured = async || {
        let picture = Picture {
            mime: "image/png".to_owned(),
            data: vec![7; 2 * 1024 * 1024],
        };
        phone
            .send(
                "laptop".to_owned(),
                "a1".to_owned(),
                "Look.".to_owned(),
                vec![picture],
                vec![],
                vec![],
                vec![],
            )
            .await
    };
    assert!(pictured().await.is_err());
    assert!(phone.view().messages.is_empty());

    write(&phone, "Ship it.", vec![]).await.unwrap();
    // Back, its answers lost for a while: what waits is not known to be taken at once.
    laptop.lost.lock().unwrap().push("agent.send".into());
    back(&phone, &laptop, members).await;
    eventually(|| !laptop.taken("agent.send").is_empty()).await;
    let ready = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        laptop.lost.lock().unwrap().clear();
    };
    let (sent, ()) = tokio::join!(pictured(), ready);
    assert!(sent.unwrap());
    let mut sent: Vec<Value> = (laptop.taken("agent.send").iter())
        .map(|took| params_of(took)["message"].clone())
        .collect();
    sent.dedup();
    assert_eq!(sent, ["Ship it.", "Look."]);
    place.served.stop().await;
}
