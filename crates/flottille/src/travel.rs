//! A place's code on its way to another machine, and its new commits on their way back
//! (`docs/remote.md`, "What travels"), over Flottille's own link: the daemons' work, never an
//! agent's. Git's side is `git::bundle`'s; this is what the two daemons say to each other (the
//! `git` machine message), and what each keeps of it (`travels` in the store).
//!
//! A bundle never goes in one frame: the side that sends it offers it, and the side it is offered
//! to reads it on a stream of its own, checks its length and its SHA-256, then has git verify and
//! fetch it. Only that side may read it, and only while it is offered. Nothing is pushed, no
//! remote is contacted, nothing is asked.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use flottille_core::store::{Travel, now_ms};
use flottille_link::{
    Git, GitFetch, GitOffer, GitPlace, GitRepository, Link, LinkError, MachineMessage, Message,
    PublicKey, Received, Role,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};

use crate::daemon::Daemon;
use crate::git::{self, Class, bundle};
use crate::link::Remote;
use crate::projects;
use crate::workspaces::{self, Travelled};

/// The bytes of a bundle in one frame of its stream: well under the link's frame once in base64.
const CHUNK: usize = 192 * 1024;

/// The longest bundle a machine sends or takes: past it, it is refused before a byte is read.
pub(crate) const MOST_BYTES: u64 = 2 << 30;

/// How long a bundle being read may go without a frame before it is given up.
const FRAME_WAIT: Duration = Duration::from_secs(60);

/// Whether code travels between this machine and the others without a launch: only in a test
/// build that asks for it (`test.travel`). Otherwise code is taken only for a launch this
/// machine's gate did not refuse (`launches`), and sent only by a launch.
pub fn on() -> bool {
    cfg!(debug_assertions) && std::env::var_os("FLOTTILLE_TEST_TRAVEL").is_some()
}

/// What a test asks of a travel: its bundle broken, each offer held open a while.
#[derive(Default)]
pub struct Testing {
    pub corrupt: bool,
    pub hold: Duration,
}

/// The machines this one is taking something from: one thing at a time each, so that a machine
/// fills no disk with bundles read side by side and makes no workspace twice. Each with the link
/// it came on.
#[derive(Default)]
pub(crate) struct Receiving {
    held: Mutex<HashMap<[u8; 32], Link>>,
    freed: tokio::sync::Notify,
}

impl Receiving {
    /// Whether something of the machine of key `machine`, as hex, is being taken now.
    pub(crate) fn takes(&self, machine: &str) -> bool {
        let held = self.held.lock().unwrap();
        held.keys().any(|key| hex(key) == machine)
    }

    /// The machine on `link`, `name`, held until what is returned is dropped; refused while it is
    /// already on that link. Held on another link, one let go for this one, it is waited for: what
    /// came on it is sent again on this one once its answer is lost with it (`offer_on`). Refused
    /// once its own link is gone, which waiting may see: its answer cannot be given, and what it
    /// asks is not done for a sender that counts it failed.
    pub(crate) async fn hold<'a>(&'a self, link: &Link, name: &str) -> Result<Held<'a>, String> {
        let peer = *link.peer().as_bytes();
        loop {
            let freed = self.freed.notified();
            tokio::pin!(freed);
            freed.as_mut().enable();
            {
                let mut held = self.held.lock().unwrap();
                match held.get(&peer) {
                    None if link.is_gone() => {
                        return Err(format!(
                            "the link {name} sent it on is gone: nothing of it is done"
                        ));
                    }
                    None => {
                        held.insert(peer, link.clone());
                        return Ok(Held {
                            receiving: self,
                            peer,
                        });
                    }
                    Some(holder) if holder.same(link) => {
                        return Err(format!(
                            "{name} is sending something already: one thing at a time"
                        ));
                    }
                    Some(_) => {}
                }
            }
            freed.await;
        }
    }
}

pub(crate) struct Held<'a> {
    receiving: &'a Receiving,
    peer: [u8; 32],
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.receiving.held.lock().unwrap().remove(&self.peer);
        self.receiving.freed.notify_waiters();
    }
}

/// Refuses a bundle longer than [`MOST_BYTES`].
fn fits(size: u64) -> Result<(), String> {
    if size > MOST_BYTES {
        return Err("the bundle is refused: it is more than 2 GiB".to_owned());
    }
    Ok(())
}

/// Workspaces are made of what came one at a time: a branch found free stays free until its
/// worktree is made.
static PLACING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Code that came is taken into its repository one bundle at a time, from whichever machine: two
/// launches of a new project at once would each find its repository not made yet and make it.
static TAKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The bundles this machine offers, by transfer: the machine each is for, and its file.
#[derive(Default)]
pub(crate) struct Transfers(Mutex<HashMap<String, ([u8; 32], PathBuf)>>);

impl Transfers {
    /// The file of `transfer`, when it is offered to `peer`.
    fn file_for(&self, transfer: &str, peer: &PublicKey) -> Option<PathBuf> {
        let offered = self.0.lock().unwrap();
        let (to, file) = offered.get(transfer)?;
        (to == peer.as_bytes()).then(|| file.clone())
    }
}

/// A bundle offered, until it is dropped.
struct Offered<'a> {
    transfers: &'a Transfers,
    transfer: String,
}

impl<'a> Offered<'a> {
    fn new(transfers: &'a Transfers, transfer: String, peer: &PublicKey, file: &Path) -> Self {
        transfers
            .0
            .lock()
            .unwrap()
            .insert(transfer.clone(), (*peer.as_bytes(), file.to_owned()));
        Offered {
            transfers,
            transfer,
        }
    }
}

impl Drop for Offered<'_> {
    fn drop(&mut self) {
        self.transfers.0.lock().unwrap().remove(&self.transfer);
    }
}

fn remote_of(daemon: &Daemon) -> Result<Arc<Remote>, String> {
    crate::link::remote_of(daemon).map_err(|failure| failure.message)
}

fn stored<T>(result: flottille_core::Result<T>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

/// Sends the code of a place to the machine named `machine` for `launch`: for each repository of
/// `place` (its path in `project`, and its folder here), its uncommitted work made a snapshot and
/// a bundle of what that machine lacks; then has it make a workspace of them. What that machine
/// answered, with what was sent of each repository. The launch is kept as sent only when its
/// workspace is made there, or may be: one that failed part way is sent again. The snapshots' refs are
/// removed once it ends, either way.
pub async fn send(
    daemon: &Arc<Daemon>,
    machine: &str,
    launch: &str,
    project: &str,
    place: &[(String, PathBuf)],
    testing: Testing,
) -> Result<Value, String> {
    let mut snapshots = Snapshots::of(launch);
    let mut sent = Ok(Value::Null);
    for (_, folder) in place {
        if let Err(why) = snapshots.take(folder).await {
            sent = Err(why.into());
            break;
        }
    }
    if sent.is_ok() {
        sent = send_placing(daemon, machine, project, place, &snapshots, testing, || ()).await;
    }
    snapshots.remove().await;
    sent.map_err(|unplaced| match unplaced {
        Unplaced::Refused(why) | Unplaced::Cut(why) => why,
    })
}

/// Why no answer says the workspace made of a place that was sent.
pub(crate) enum Unplaced {
    /// None was made there.
    Refused(String),
    /// The link was cut once it was asked: that machine may have made it. What was sent stays
    /// recorded, for the commits that come back.
    Cut(String),
}

impl From<String> for Unplaced {
    fn from(why: String) -> Unplaced {
        Unplaced::Refused(why)
    }
}

/// [`send`] of the `snapshots` taken of `place`, one for each of its repositories in their order,
/// `placing` called once the code is there, as its workspace is asked; the snapshots are the
/// caller's to remove, once it recorded what it must at once.
pub(crate) async fn send_placing(
    daemon: &Arc<Daemon>,
    machine: &str,
    project: &str,
    place: &[(String, PathBuf)],
    snapshots: &Snapshots,
    testing: Testing,
    placing: impl FnOnce(),
) -> Result<Value, Unplaced> {
    let launch = &snapshots.launch;
    let remote = remote_of(daemon)?;
    let (link, key) = remote.link_to(machine)?;
    if !stored(daemon.read(|store| store.travels("out", None, launch)))?.is_empty() {
        return Err(format!("launch {launch} was sent already").into());
    }
    send_place(
        daemon,
        &remote,
        (&link, &key, machine),
        project,
        place,
        snapshots,
        &testing,
        placing,
    )
    .await
}

/// The snapshots made of the repositories of a place for a launch, whose refs are removed once it
/// is sent or its workspace made.
pub(crate) struct Snapshots {
    launch: String,
    made: Vec<(PathBuf, bundle::Snapshot)>,
}

impl Snapshots {
    pub(crate) fn of(launch: &str) -> Snapshots {
        Snapshots {
            launch: launch.to_owned(),
            made: Vec::new(),
        }
    }

    /// The repository at `folder` as it is, its uncommitted work with it.
    pub(crate) async fn take(&mut self, folder: &Path) -> Result<bundle::Snapshot, String> {
        let snapshot = bundle::snapshot(folder, &self.launch).await?;
        self.made.push((folder.to_owned(), snapshot.clone()));
        Ok(snapshot)
    }

    /// The repository at `folder` at `commit`, where `branch` starts, nothing uncommitted with it.
    pub(crate) async fn start(
        &mut self,
        folder: &Path,
        branch: &str,
        commit: &str,
    ) -> Result<(), String> {
        let snapshot = bundle::start(folder, &self.launch, branch, commit).await?;
        self.made.push((folder.to_owned(), snapshot));
        Ok(())
    }

    /// Has each of them travel as `branch`, whatever branch it was taken on.
    pub(crate) fn named(&mut self, branch: &str) {
        for (_, snapshot) in &mut self.made {
            snapshot.branch = branch.to_owned();
        }
    }

    pub(crate) async fn remove(self) {
        let launch = &self.launch;
        for (folder, _) in &self.made {
            if let Err(error) = bundle::remove_ref(folder, &bundle::outgoing_ref(launch)).await {
                eprintln!(
                    "flottille daemon: the snapshot of launch {launch} in {} is kept: {error}",
                    folder.display()
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn send_place(
    daemon: &Arc<Daemon>,
    remote: &Remote,
    (link, key, machine): (&Link, &PublicKey, &str),
    project: &str,
    place: &[(String, PathBuf)],
    snapshots: &Snapshots,
    testing: &Testing,
    placing: impl FnOnce(),
) -> Result<Value, Unplaced> {
    let launch = snapshots.launch.as_str();
    let mut sent = Vec::new();
    let mut records = Vec::new();
    let mut branch = None;
    let taken = place.iter().zip(&snapshots.made);
    for (index, ((repository, folder), (_, snapshot))) in taken.enumerate() {
        branch.get_or_insert_with(|| snapshot.branch.clone());
        let asked = GitRepository {
            project: project.to_owned(),
            repository: repository.clone(),
            launch: Some(launch.to_owned()),
        };
        let has = ask(remote, link, Git::Has(asked)).await?;
        // What a shallow clone lacks, only a machine that has the repository may have.
        let shallow = bundle::shallow(folder).await;
        let lacking = || bundle::unshallow(&folder.display().to_string());
        if shallow && has["commits"].is_null() {
            return Err(lacking().into());
        }
        let has: Vec<String> = serde_json::from_value(has["commits"].clone()).unwrap_or_default();
        let scratch = scratch()?;
        let file = scratch.path().join("bundle");
        if bundle::outgoing(folder, launch, &has, &file).await? == bundle::Bundled::NothingNew {
            return Err(format!("{machine} has the snapshot of {repository} already").into());
        }
        if testing.corrupt {
            corrupted(&file)?;
        }
        let prerequisites = prerequisites(&file).await?;
        let commits = counted(folder, &bundle::outgoing_ref(launch), &prerequisites).await?;
        let (size, sha256) = measured(&file).await?;
        fits(size).map_err(|_| format!("the bundle of {repository} is more than 2 GiB"))?;
        let transfer = format!("{launch}/{index}");
        let _offered = Offered::new(&remote.transfers, transfer.clone(), key, &file);
        eprintln!("flottille daemon: offers {repository} of launch {launch} to {machine}");
        tokio::time::sleep(testing.hold).await;
        let offer = GitOffer {
            transfer,
            launch: launch.to_owned(),
            project: project.to_owned(),
            repository: repository.clone(),
            branch: snapshot.branch.clone(),
            size,
            sha256,
            back: false,
        };
        offer_on(remote, link, offer)
            .await
            .map_err(|why| match shallow {
                true => format!("{why}; {}", lacking()),
                false => why,
            })?;
        records.push(Travel {
            way: "out".into(),
            machine: hex(key.as_bytes()),
            launch: launch.to_owned(),
            repository: repository.clone(),
            project: project.to_owned(),
            folder: folder.to_string_lossy().into_owned(),
            branch: snapshot.branch.clone(),
            tip: snapshot.head.clone(),
            snapshot: snapshot.commit.clone(),
            workspace: None,
            there: None,
            returned: None,
            at: now_ms(),
        });
        sent.push(json!({
            "path": repository,
            "commits": commits,
            "prerequisites": prerequisites,
        }));
    }
    let Some(branch) = branch else {
        return Err("a place has at least one repository".to_owned().into());
    };
    placing();
    // Before its workspace is asked: its answer may be lost, and its commits come back all the same.
    stored(daemon.write(|store| {
        for record in &records {
            store.record_travel(record)?;
        }
        Ok(((), None))
    }))?;
    let asked = Message::Machine(MachineMessage::Git(Git::Place(GitPlace {
        launch: launch.to_owned(),
        project: project.to_owned(),
        branch,
        repositories: place.iter().map(|(path, _)| path.clone()).collect(),
    })));
    match remote.send(link, &asked).await {
        Ok(mut answer) => {
            answer["repositories"] = sent.into();
            Ok(answer)
        }
        Err(LinkError::Closed(why)) => Err(Unplaced::Cut(why)),
        Err(error) => {
            let key = hex(key.as_bytes());
            let _ = daemon.write(|store| {
                store
                    .forget_travels("out", &key, launch)
                    .map(|()| ((), None))
            });
            Err(error.to_string().into())
        }
    }
}

/// Sends back the new commits of the workspace this machine made for `launch`: for each of its
/// repositories, a bundle of the commits of its branch past what was sent and what came back
/// already, fetched there into `refs/flottille/machines/<this machine>/<launch>/<branch>`.
pub async fn send_back(daemon: &Arc<Daemon>, launch: &str) -> Result<Value, String> {
    // One at a time for a launch: an end's delivery and a removal may send the same commits back
    // together, and the second must find them gone already, never fail on the first's transfer.
    // Another launch's waits on none of it.
    let lock = sending(launch);
    let _one = lock.lock().await;
    let remote = remote_of(daemon)?;
    let travels = stored(daemon.read(|store| store.travels("in", None, launch)))?;
    let Some(first) = travels.first() else {
        return Err(format!("nothing came for launch {launch}"));
    };
    if travels.iter().any(|travel| travel.machine != first.machine) {
        return Err(format!("launch {launch} came from more than one machine"));
    }
    let (Some(name), Some(there)) = (&first.workspace, &first.there) else {
        return Err(format!("launch {launch} has no workspace here"));
    };
    let Some(workspace) = stored(daemon.read(|store| store.workspace(&first.project, name)))?
    else {
        // Gone once all of it went back, by its removal or the user's: nothing to say of it.
        if travels.iter().all(|travel| travel.returned.is_some()) {
            return Ok(json!({"repositories": []}));
        }
        return Err(format!("the workspace {name} of launch {launch} is gone"));
    };
    let key: PublicKey = serde_json::from_value(json!(first.machine))
        .map_err(|_| "the machine of the launch is not a key".to_owned())?;
    let machine = remote
        .name_of(&key)
        .ok_or_else(|| format!("the machine launch {launch} came from is not the user's now"))?;
    let (link, key) = remote.link_to(&machine)?;
    // The sender's name of the project, which may be another here.
    let theirs = stored(daemon.read(|store| {
        store.launches(
            "in",
            Some(&first.machine),
            flottille_core::store::LaunchFilter::Named(launch),
        )
    }))?
    .into_iter()
    .find_map(|launch| launch.asked["asked"]["project"].as_str().map(str::to_owned))
    .unwrap_or_else(|| first.project.clone());
    let mut back = Vec::new();
    for (index, travel) in travels.iter().enumerate() {
        let folder = workspace.folder_of(&travel.repository);
        let mut has = vec![travel.tip.clone(), travel.snapshot.clone()];
        has.extend(travel.returned.clone());
        let scratch = scratch()?;
        let file = scratch.path().join("bundle");
        let reference = format!("refs/heads/{there}");
        if bundle::returning(&folder, there, &has, &file).await? == bundle::Bundled::NothingNew {
            // All of it is there already: what a removal and a later end are told of.
            if travel.returned.is_none() {
                let tip = git::output(&folder, &["rev-parse", "--verify", &reference], Class::Read)
                    .await?
                    .trim()
                    .to_owned();
                stored(daemon.write(|store| {
                    store
                        .set_travel_returned(
                            "in",
                            &travel.machine,
                            launch,
                            &travel.repository,
                            &tip,
                        )
                        .map(|()| ((), None))
                }))?;
            }
            back.push(json!({"path": travel.repository, "commits": 0}));
            continue;
        }
        let commits = counted(&folder, &reference, &prerequisites(&file).await?).await?;
        let tip = git::output(&folder, &["rev-parse", "--verify", &reference], Class::Read)
            .await?
            .trim()
            .to_owned();
        let (size, sha256) = measured(&file).await?;
        fits(size)
            .map_err(|_| format!("the bundle of {} is more than 2 GiB", travel.repository))?;
        let transfer = format!("{launch}/back/{index}");
        let _offered = Offered::new(&remote.transfers, transfer.clone(), &key, &file);
        let answered = offer_on(
            &remote,
            &link,
            GitOffer {
                transfer,
                launch: launch.to_owned(),
                project: theirs.clone(),
                repository: travel.repository.clone(),
                branch: there.clone(),
                size,
                sha256,
                back: true,
            },
        )
        .await?;
        stored(daemon.write(|store| {
            store
                .set_travel_returned("in", &travel.machine, launch, &travel.repository, &tip)
                .map(|()| ((), None))
        }))?;
        back.push(json!({
            "path": travel.repository,
            "commits": commits,
            "ref": answered["ref"],
        }));
    }
    Ok(json!({"machine": machine, "repositories": back}))
}

/// The lock the sends back of `launch` take, one at a time: kept while a send holds it or waits.
fn sending(launch: &str) -> Arc<tokio::sync::Mutex<()>> {
    static SENDING: std::sync::Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>> =
        std::sync::Mutex::new(BTreeMap::new());
    let mut locks = SENDING.lock().unwrap();
    // A lock no send holds or waits on any more is only this map's.
    locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    locks.entry(launch.to_owned()).or_default().clone()
}

/// The snapshots laid in `workspace`, the uncommitted work of the agent of another machine whose
/// launch it was made for: each repository's path with its snapshot. What of it is still as it
/// was laid is that agent's, which it still has: no work of the workspace's own. Nothing for a
/// workspace no launch made.
pub(crate) fn laid(
    daemon: &Daemon,
    workspace: &flottille_core::workspace::Workspace,
) -> Vec<(String, String)> {
    launched(daemon, workspace)
        .into_iter()
        .map(|(_, travel)| (travel.repository, travel.snapshot))
        .collect()
}

/// Removes the refs that kept the snapshots laid in `workspace` ([`laid`]), once it is gone.
pub(crate) async fn forget_laid(daemon: &Daemon, workspace: &flottille_core::workspace::Workspace) {
    for (launch, travel) in launched(daemon, workspace) {
        let folder = Path::new(&travel.folder);
        let reference = bundle::incoming_ref(&launch.machine, &launch.launch);
        if let Err(error) = bundle::remove_ref(folder, &reference).await {
            eprintln!(
                "flottille daemon: the snapshot of launch {} in {} is kept: {error}",
                launch.launch,
                folder.display()
            );
        }
    }
}

/// The launches `workspace` was made for, each with its travels.
fn launched(
    daemon: &Daemon,
    workspace: &flottille_core::workspace::Workspace,
) -> Vec<(flottille_core::store::Launch, Travel)> {
    let launches = daemon
        .read(|store| store.launches("in", None, flottille_core::store::LaunchFilter::All))
        .unwrap_or_default();
    launches
        .into_iter()
        .filter(|launch| {
            launch.workspace_id == Some(workspace.id) && launch.project == workspace.project
        })
        .flat_map(|launch| {
            daemon
                .read(|store| store.travels("in", Some(&launch.machine), &launch.launch))
                .unwrap_or_default()
                .into_iter()
                .map(move |travel| (launch.clone(), travel))
        })
        .collect()
}

/// The commits of `workspace` that went back already to the machine whose launch it was made
/// for: each repository's path with the last tip sent. Nothing for a workspace no launch made.
pub(crate) fn returned(
    daemon: &Daemon,
    workspace: &flottille_core::workspace::Workspace,
) -> Vec<(String, String)> {
    let launches = daemon
        .read(|store| store.launches("in", None, flottille_core::store::LaunchFilter::All))
        .unwrap_or_default();
    launches
        .iter()
        .filter(|launch| {
            launch.workspace_id == Some(workspace.id) && launch.project == workspace.project
        })
        .flat_map(|launch| {
            daemon
                .read(|store| store.travels("in", Some(&launch.machine), &launch.launch))
                .unwrap_or_default()
        })
        .filter_map(|travel| Some((travel.repository, travel.returned?)))
        .collect()
}

/// Sends a `git` message on `link`, and gives its answer; the other side's refusal as it said it.
/// Through `Remote::send`: a link let go for another as a machine links, the message goes on the
/// one kept.
pub(crate) async fn ask(remote: &Remote, link: &Link, git: Git) -> Result<Value, String> {
    remote
        .send(link, &Message::Machine(MachineMessage::Git(git)))
        .await
        .map_err(|error| error.to_string())
}

/// Sends the offer of a bundle on `link`, and gives its answer. Taken twice to no harm (a
/// repository of a launch is taken again while it has no workspace, and what comes back lands on
/// the same ref): one cut with a link let go for another is sent again on the link kept
/// (`Remote::send_again`), as `ask` sends again one turned away.
async fn offer_on(remote: &Remote, link: &Link, offer: GitOffer) -> Result<Value, String> {
    let offer = Message::Machine(MachineMessage::Git(Git::Offer(offer)));
    remote
        .send_again(link, &offer)
        .await
        .map_err(|error| error.to_string())
}

/// A `git` message another machine sent on `link`, served while that machine is still one of
/// the user's: what sends code here (`Has`, `Offer`, `Place`) only for a launch this machine's
/// gate did not refuse (or in a test build that travels without one), from a runner's or a
/// controller's machine, one thing at a time.
pub(crate) async fn serve(remote: Arc<Remote>, link: Link, received: Received, git: Git) {
    let from = link.peer();
    let Some(name) = remote.name_of(&from) else {
        received.answer(Err("it was removed from the member list".to_owned()));
        return;
    };
    let Some(daemon) = remote.daemon() else {
        received.answer(Err("the daemon is stopping".to_owned()));
        return;
    };
    if let Git::Fetch(fetch) = git {
        stream(&remote, &from, fetch, received).await;
        return;
    }
    let place = matches!(git, Git::Place(_));
    // The launch the code is for: one this machine's gate did not refuse, waiting for its code.
    let named = match &git {
        Git::Has(asked) => asked.launch.clone(),
        Git::Offer(offer) if !offer.back => Some(offer.launch.clone()),
        Git::Place(place) => Some(place.launch.clone()),
        _ => None,
    };
    let launch = named
        .as_deref()
        .and_then(|named| crate::launches::open(&daemon, &hex(from.as_bytes()), named));
    // Commits coming back: only for a launch this machine sent to that very machine.
    let back = match &git {
        Git::Offer(offer) if offer.back => Some(offer.launch.clone()),
        _ => None,
    };
    if let Some(back) = &back
        && !on()
    {
        let sent = daemon
            .read(|store| {
                store.launches(
                    "out",
                    Some(&hex(from.as_bytes())),
                    flottille_core::store::LaunchFilter::Named(back),
                )
            })
            .is_ok_and(|sent| sent.iter().any(|launch| launch.state != "refused"));
        if !sent {
            received.answer(Err(format!(
                "launch {back} was not sent to {name}: no commits come back for it"
            )));
            return;
        }
    } else if launch.is_none() && !on() {
        received.answer(Err(match named {
            Some(named) => {
                format!(
                    "launch {named} was not accepted by this machine, which takes no code for it"
                )
            }
            None => "this machine takes no code but a launch's: code travels only with a launch \
                     its gate accepted"
                .to_owned(),
        }));
        return;
    }
    // Only the launch's own code: its project, its repositories, its branch.
    if let Some(launch) = &launch
        && let Err(refused) = crate::launches::refuse_other_code(launch, &git)
    {
        received.answer(Err(refused));
        return;
    }
    if let Err(refused) = may_send_code(&remote, &from, &name) {
        received.answer(Err(refused));
        return;
    }
    // Taken into the project of this machine the launch runs in, whatever its name here.
    let git = match &launch {
        Some(launch) => localised(git, &launch.project),
        None => git,
    };
    let sent = launch.clone();
    let answer = match git {
        Git::Fetch(_) => unreachable!("served above"),
        Git::Has(asked) => has(&daemon, &asked).await,
        Git::Offer(offer) => match remote.receiving.hold(&link, &name).await {
            Err(refused) => Err(refused),
            Ok(_held) if offer.back => {
                came_back(&daemon, &remote, &link, &from, &name, offer).await
            }
            // Forgotten since it was found, nothing being taken of its machine then.
            Ok(_held)
                if launch.as_ref().is_some_and(|launch| {
                    crate::launches::open(&daemon, &launch.machine, &launch.launch).is_none()
                }) =>
            {
                Err(format!(
                    "launch {} is not waited for here any more: no code is taken for it",
                    offer.launch
                ))
            }
            Ok(_held) => offered(&daemon, &remote, &link, &from, &name, offer).await,
        },
        Git::Place(place) => match remote.receiving.hold(&link, &name).await {
            Err(refused) => Err(refused),
            Ok(_held) => match launch {
                None => placed(&daemon, &from, &name, place, None).await,
                // Its machine asks what became of it when this answer is lost, as of a call.
                Some(launch) => {
                    let asked = (launch.caller.clone(), launch.launch.clone());
                    let play = async {
                        placed(&daemon, &from, &name, place, Some(launch))
                            .await
                            .map_err(crate::across::Refused::Never)
                    };
                    match crate::across::placed_once(&daemon, &remote, &from, asked, play).await {
                        Some(answer) => answer,
                        None => return,
                    }
                }
            },
        },
    };
    if let (Some(launch), Err(why)) = (&sent, &answer) {
        eprintln!(
            "flottille daemon: the code of launch {} from {name} is not taken: {why}",
            launch.launch
        );
        // Its machine sends it no more, and nothing is started of it.
        if place {
            crate::launches::forget_unplaced(&daemon, launch).await;
        }
    }
    received.answer(answer);
    // Its machine was told meanwhile that this launch, or another of its own, never came: nothing
    // of it stays.
    crate::launches::forget_never_come(&daemon, &hex(from.as_bytes())).await;
}

/// `git` about the project of this machine named `project`.
fn localised(git: Git, project: &str) -> Git {
    match git {
        Git::Has(mut asked) => {
            asked.project = project.to_owned();
            Git::Has(asked)
        }
        Git::Offer(mut offer) if !offer.back => {
            offer.project = project.to_owned();
            Git::Offer(offer)
        }
        Git::Place(mut place) => {
            place.project = project.to_owned();
            Git::Place(place)
        }
        other => other,
    }
}

/// Refuses a machine that is no runner's or controller's: a viewer's, or one of no member.
fn may_send_code(remote: &Remote, from: &PublicKey, name: &str) -> Result<(), String> {
    let refused = |who: &str| {
        Err(format!(
            "{name} is {who}: only a runner's or a controller's machine sends code to run here"
        ))
    };
    match remote.role_of(from) {
        Some(Role::Runner | Role::Controller) => Ok(()),
        Some(Role::Viewer) => refused("a viewer's machine"),
        None => refused("no member's machine"),
    }
}

/// The bytes of a bundle offered to `from`, frame by frame.
async fn stream(remote: &Remote, from: &PublicKey, fetch: GitFetch, received: Received) {
    let mut answer = received.stream();
    let Some(file) = remote.transfers.file_for(&fetch.transfer, from) else {
        let refused = json!({"refused": "no bundle is offered to this machine under that name"});
        answer.send(refused.to_string().as_bytes()).await;
        answer.end().await;
        return;
    };
    let Ok(mut file) = tokio::fs::File::open(&file).await else {
        let refused = json!({"refused": "the bundle cannot be read"});
        answer.send(refused.to_string().as_bytes()).await;
        answer.end().await;
        return;
    };
    let mut buffer = vec![0; CHUNK];
    loop {
        let read = match file.read(&mut buffer).await {
            Ok(0) => break,
            Ok(read) => read,
            Err(_) => {
                let refused = json!({"refused": "the bundle cannot be read"});
                answer.send(refused.to_string().as_bytes()).await;
                break;
            }
        };
        let chunk = base64::engine::general_purpose::STANDARD.encode(&buffer[..read]);
        if !answer
            .send(json!({"chunk": chunk}).to_string().as_bytes())
            .await
        {
            return;
        }
    }
    answer.end().await;
}

/// Reads the bundle offered as `offer` from the machine on `link` into `file`: refused unless it
/// is the length and the SHA-256 offered. Turned away unserved on a link let go for another as a
/// machine links, the bundle is read on the link kept, once (`Remote::kept_after`).
pub(crate) async fn read_offered(
    remote: &Remote,
    link: &Link,
    offer: &GitOffer,
    file: &Path,
) -> Result<(), String> {
    fits(offer.size)?;
    let failed = match read_on(link, offer, file).await {
        Err(Unread::Link(failed)) => failed,
        read => return read.map_err(String::from),
    };
    match remote.kept_after(link, &failed).await {
        Some(kept) => read_on(&kept, offer, file).await.map_err(String::from),
        None => Err(failed.to_string()),
    }
}

/// Why a bundle was not read: its link failed, or what came is refused.
enum Unread {
    Link(LinkError),
    Refused(String),
}

impl From<String> for Unread {
    fn from(refused: String) -> Self {
        Unread::Refused(refused)
    }
}

impl From<&str> for Unread {
    fn from(refused: &str) -> Self {
        Unread::Refused(refused.to_owned())
    }
}

impl From<Unread> for String {
    fn from(unread: Unread) -> Self {
        match unread {
            Unread::Link(failed) => failed.to_string(),
            Unread::Refused(refused) => refused,
        }
    }
}

/// Reads the bundle offered as `offer` on `link` into `file`, from its start.
async fn read_on(link: &Link, offer: &GitOffer, file: &Path) -> Result<(), Unread> {
    let fetch = Git::Fetch(GitFetch {
        transfer: offer.transfer.clone(),
    });
    let mut answers = link
        .ask(&Message::Machine(MachineMessage::Git(fetch)))
        .await
        .map_err(Unread::Link)?;
    let mut written = tokio::fs::File::create(file)
        .await
        .map_err(|error| format!("cannot write the bundle: {error}"))?;
    let mut hash = Sha256::new();
    let mut size = 0u64;
    loop {
        let Ok(frame) = tokio::time::timeout(FRAME_WAIT, answers.next()).await else {
            return Err("the bundle is refused: nothing of it came for a minute".into());
        };
        let Some(frame) = frame else {
            break;
        };
        let frame = frame.map_err(Unread::Link)?;
        let bytes = frame["chunk"]
            .as_str()
            .and_then(|chunk| base64::engine::general_purpose::STANDARD.decode(chunk).ok())
            .ok_or("the bundle is refused: a frame of it is not a chunk")?;
        size += bytes.len() as u64;
        if size > offer.size {
            return Err("the bundle is refused: it is longer than offered".into());
        }
        hash.update(&bytes);
        written
            .write_all(&bytes)
            .await
            .map_err(|error| format!("cannot write the bundle: {error}"))?;
    }
    written
        .flush()
        .await
        .map_err(|error| format!("cannot write the bundle: {error}"))?;
    if size != offer.size || hex(&hash.finalize()) != offer.sha256 {
        return Err("the bundle is refused: it is not what was offered".into());
    }
    Ok(())
}

/// The folder of the project named `project` here, and the folder of its repository
/// `repository`.
fn repository_of(
    daemon: &Daemon,
    project: &str,
    repository: &str,
) -> Result<(PathBuf, PathBuf), String> {
    let project = projects::load_project(daemon, project)
        .map_err(|_| format!("the project {project} is not on this machine"))?;
    if !project.repositories.iter().any(|r| r.path == repository) {
        return Err(format!(
            "the project {} has no repository {repository} on this machine",
            project.name
        ));
    }
    let folder = match repository {
        "." => project.folder.clone(),
        path => project.folder.join(path),
    };
    Ok((project.folder, folder))
}

/// Whether there is a repository at `folder`, which may be a folder of nothing yet.
fn received_before(folder: &Path) -> Result<bool, String> {
    if folder.join(".git").exists() {
        return Ok(true);
    }
    match std::fs::read_dir(folder).map(|mut entries| entries.next().is_none()) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("cannot read {}: {error}", folder.display())),
        Ok(true) => Ok(false),
        Ok(false) => Err(format!(
            "{} is there and is not a repository: nothing is received into it",
            folder.display()
        )),
    }
}

/// [`received_before`] of the repository at `path` of the project folder `root`, looked at off the
/// runtime's thread, refused when it leads out of it.
async fn received_inside(root: &Path, folder: &Path, path: &str) -> Result<bool, String> {
    let (of, at, path) = (root.to_owned(), folder.to_owned(), path.to_owned());
    git::held::read_in(root, Class::Read, move || {
        if !projects::stays_inside(&of, &path) {
            return Err(format!("{path} leads outside the project folder"));
        }
        received_before(&at)
    })
    .await?
}

/// `Has`: the commits of the repository's branches and of `refs/flottille/machines/*`.
async fn has(daemon: &Daemon, asked: &GitRepository) -> Result<Value, String> {
    let (root, folder) = repository_of(daemon, &asked.project, &asked.repository)?;
    // A repository behind a link out of the project is not one of it: its commits are not listed.
    if !received_inside(&root, &folder, &asked.repository).await? {
        return Ok(json!({"commits": null}));
    }
    let listed = git::output(
        &folder,
        &[
            "for-each-ref",
            "--format=%(objectname)",
            "refs/heads",
            "refs/flottille/machines",
        ],
        Class::Read,
    )
    .await?;
    let mut commits: Vec<&str> = listed.lines().collect();
    commits.sort_unstable();
    commits.dedup();
    Ok(json!({"commits": commits}))
}

/// `Offer` of a launch's code: read, checked, and fetched under
/// `refs/flottille/incoming/<machine>/<launch>` of the project's repository, which is cloned from
/// it when this machine never received it. A launch whose workspace is not made yet takes a
/// repository again: its sending failed part way and is tried again.
async fn offered(
    daemon: &Daemon,
    remote: &Remote,
    link: &Link,
    from: &PublicKey,
    name: &str,
    offer: GitOffer,
) -> Result<Value, String> {
    let (root, folder) = repository_of(daemon, &offer.project, &offer.repository)?;
    let machine = hex(from.as_bytes());
    let before = stored(daemon.read(|store| store.travels("in", Some(&machine), &offer.launch)))?;
    if before.iter().any(|travel| travel.workspace.is_some()) {
        return Err(format!("launch {} has a workspace already", offer.launch));
    }
    let scratch = scratch()?;
    let file = scratch.path().join("bundle");
    read_offered(remote, link, &offer, &file).await?;
    if playing_held_receive() {
        eprintln!(
            "flottille daemon: holds the code of launch {} (test)",
            offer.launch
        );
        while playing_held_receive() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    // Waited for before the lock every launch needs.
    git::held::answers(&root).await?;
    let _taking = TAKING.lock().await;
    // Checked here, right before anything is made, and not only when the launch was classed: a
    // link planted since then leads out all the same.
    let before = received_inside(&root, &folder, &offer.repository).await?;
    if playing_slow_receive() {
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let received = if before {
        bundle::receive(&folder, &file, &machine, &offer.launch).await?
    } else {
        let (at, of, path) = (folder.clone(), root.clone(), offer.repository.clone());
        let room = move || match at.exists() {
            true => std::fs::remove_dir(&at)
                .map_err(|error| format!("cannot make {}: {error}", at.display())),
            false => folders_inside(&of, &path),
        };
        git::held::read_in(&root, Class::Read, room).await??;
        bundle::clone(&folder, &file, &machine, &offer.launch).await?
    };
    eprintln!(
        "flottille daemon: received {} of project {} from {name} for launch {}",
        offer.repository, offer.project, offer.launch
    );
    stored(daemon.write(|store| {
        store
            .record_travel(&Travel {
                way: "in".into(),
                machine: machine.clone(),
                launch: offer.launch.clone(),
                repository: offer.repository.clone(),
                project: offer.project.clone(),
                folder: folder.to_string_lossy().into_owned(),
                branch: offer.branch.clone(),
                tip: received.tip.clone(),
                snapshot: received.snapshot.clone(),
                workspace: None,
                there: None,
                returned: None,
                at: now_ms(),
            })
            .map(|_| ((), None))
    }))?;
    Ok(json!({}))
}

/// Whether a test plays a machine slow to take the code it was offered, between seeing whether it
/// has the repository and receiving into it: in a test build, while the file
/// `FLOTTILLE_TEST_SLOW_RECEIVE_FILE` names exists.
fn playing_slow_receive() -> bool {
    cfg!(debug_assertions)
        && std::env::var_os("FLOTTILLE_TEST_SLOW_RECEIVE_FILE")
            .is_some_and(|file| Path::new(&file).exists())
}

/// Whether a test holds the code a machine was offered once it is read, before it is taken: in a
/// test build, while the file `FLOTTILLE_TEST_HELD_RECEIVE_FILE` names exists.
fn playing_held_receive() -> bool {
    cfg!(debug_assertions)
        && std::env::var_os("FLOTTILLE_TEST_HELD_RECEIVE_FILE")
            .is_some_and(|file| Path::new(&file).exists())
}

/// The folders that lead to the repository at `path` of the project folder `root`, made one at a
/// time: one that is there is taken only as a folder, never a link, so that none planted since
/// the check leads what is made out of the project.
pub(crate) fn folders_inside(root: &Path, path: &str) -> Result<(), String> {
    let cannot =
        |at: &Path, why: &dyn std::fmt::Display| format!("cannot make {}: {why}", at.display());
    // The repository `.` is the project folder itself: the clone makes it.
    let first = match path {
        "." => root.parent(),
        _ => Some(root),
    };
    if let Some(first) = first {
        std::fs::create_dir_all(first).map_err(|error| cannot(first, &error))?;
    }
    let mut at = root.to_path_buf();
    for part in Path::new(path)
        .parent()
        .into_iter()
        .flat_map(Path::components)
    {
        let std::path::Component::Normal(part) = part else {
            return Err(cannot(&at.join(part), &"not a folder of the project"));
        };
        at.push(part);
        match std::fs::create_dir(&at) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // A link is refused wherever it leads, inside the project too: following it is
                // what a link planted since the check would use.
                let meta = std::fs::symlink_metadata(&at).map_err(|error| cannot(&at, &error))?;
                let shown = at.strip_prefix(root).unwrap_or(&at).display();
                if meta.is_symlink() {
                    return Err(format!("{shown} is a link: nothing is made through it"));
                }
                if !meta.is_dir() {
                    return Err(format!("{shown} is not a folder: nothing is made in it"));
                }
            }
            Err(error) => return Err(cannot(&at, &error)),
        }
    }
    Ok(())
}

/// `Place`: the workspace made of what came for a launch, on the sender's branch name or the
/// first of `-2`, `-3`… that no repository of it has.
async fn placed(
    daemon: &Arc<Daemon>,
    from: &PublicKey,
    name: &str,
    place: GitPlace,
    launch: Option<crate::launches::Launch>,
) -> Result<Value, String> {
    let machine = hex(from.as_bytes());
    // A workspaces' folder that does not answer is waited for before the lock every launch needs, and
    // refused at once under it.
    if let Ok(project) = projects::load_project(daemon, &place.project) {
        let _ = git::held::answers(&project.workspaces_root).await;
    }
    let placing = PLACING.lock().await;
    let travels = stored(daemon.read(|store| store.travels("in", Some(&machine), &place.launch)))?;
    let made = place_travels(daemon, &machine, name, &place, &travels, launch.as_ref()).await;
    // The snapshot of a launch's workspace is what tells its work from what was laid
    // (`workspaces::as_laid`): its refs stay until the workspace is removed. What came for no
    // workspace is of no use: its refs go.
    let kept = launch.is_some() && made.is_ok();
    for travel in travels.iter().filter(|_| !kept) {
        let folder = Path::new(&travel.folder);
        if let Err(error) =
            bundle::remove_ref(folder, &bundle::incoming_ref(&machine, &place.launch)).await
        {
            eprintln!(
                "flottille daemon: what came for launch {} in {} is kept: {error}",
                place.launch,
                folder.display()
            );
        }
    }
    // Its place is recorded: its agent reads its folder, which holds no other placement.
    drop(placing);
    match launch {
        // Its agent, started or waiting for the user's answer, once its place is made.
        Some(launch) => crate::launches::placed(daemon, launch, made?).await,
        None => made,
    }
}

async fn place_travels(
    daemon: &Arc<Daemon>,
    machine: &str,
    name: &str,
    place: &GitPlace,
    travels: &[Travel],
    launch: Option<&crate::launches::Launch>,
) -> Result<Value, String> {
    let mut repositories = BTreeMap::new();
    let mut folders = Vec::new();
    for path in &place.repositories {
        let travel = travels
            .iter()
            .find(|travel| &travel.repository == path && travel.project == place.project)
            .ok_or_else(|| format!("nothing of {path} came for launch {}", place.launch))?;
        if travel.workspace.is_some() {
            return Err(format!("launch {} has a workspace already", place.launch));
        }
        repositories.insert(path.clone(), (travel.tip.clone(), travel.snapshot.clone()));
        folders.push(PathBuf::from(&travel.folder));
    }
    let branch = free_everywhere(&folders, &place.branch).await?;
    let workspace = free_name(daemon, &place.project, &branch).await?;
    let asked = flottille_core::protocol::WorkspaceCreate {
        project: place.project.clone(),
        name: workspace.clone(),
        repositories: Some(place.repositories.clone()),
        branch: Some(branch.clone()),
        bases: BTreeMap::new(),
        offline: true,
        ticket: None,
        steps: None,
    };
    let travelled = Travelled {
        from: name.to_owned(),
        repositories,
        bases: launch.map(crate::launches::bases_of).unwrap_or_default(),
        setup: launch.is_some(),
    };
    let read = launch.and_then(crate::launches::services_read);
    let brought = BTreeMap::new();
    let read = read.as_deref();
    let made = workspaces::create_from(daemon.clone(), asked, Some(travelled), brought, read)
        .await
        .map_err(|failure| failure.message)?;
    stored(daemon.write(|store| {
        store
            .set_travel_place(machine, &place.launch, &workspace, &branch)
            .map(|()| ((), None))
    }))?;
    eprintln!(
        "flottille daemon: workspace {workspace} of project {} made of launch {} from {name}",
        place.project, place.launch
    );
    Ok(json!({"workspace": workspace, "branch": branch, "folder": made["folder"]}))
}

/// `Offer` of new commits coming back for a launch this machine sent to `from`: fetched into
/// `refs/flottille/machines/<that machine>/<launch>/<branch>` of the repository they were sent from,
/// never onto a branch. A launch this machine did not send to that machine is refused.
async fn came_back(
    daemon: &Daemon,
    remote: &Remote,
    link: &Link,
    from: &PublicKey,
    name: &str,
    offer: GitOffer,
) -> Result<Value, String> {
    let machine = hex(from.as_bytes());
    let travels = stored(daemon.read(|store| store.travels("out", Some(&machine), &offer.launch)))?;
    let travel = travels
        .iter()
        .find(|travel| travel.repository == offer.repository && travel.project == offer.project)
        .ok_or_else(|| {
            format!(
                "{} of launch {} was not sent to {name}",
                offer.repository, offer.launch
            )
        })?;
    let scratch = scratch()?;
    let file = scratch.path().join("bundle");
    read_offered(remote, link, &offer, &file).await?;
    let folder = PathBuf::from(&travel.folder);
    let reference =
        bundle::fetch_returned(&folder, &file, name, &offer.launch, &travel.branch).await?;
    let tip = git::output(&folder, &["rev-parse", "--verify", &reference], Class::Read)
        .await?
        .trim()
        .to_owned();
    stored(daemon.write(|store| {
        store
            .set_travel_returned("out", &machine, &offer.launch, &offer.repository, &tip)
            .map(|()| ((), None))
    }))?;
    eprintln!(
        "flottille daemon: the new commits of launch {} came back from {name} into {reference}",
        offer.launch
    );
    Ok(json!({"ref": reference}))
}

/// The first of `wanted`, `wanted-2`, `wanted-3`… that is no branch of any of `folders`.
async fn free_everywhere(folders: &[PathBuf], wanted: &str) -> Result<String, String> {
    let mut name = wanted.to_owned();
    'names: for n in 2.. {
        for folder in folders {
            if bundle::free_branch(folder, &name).await? != name {
                name = format!("{wanted}-{n}");
                continue 'names;
            }
        }
        break;
    }
    Ok(name)
}

/// A workspace name of the project made of `branch`, free: its letters, digits, dots, dashes and
/// underscores, the others dashes, `-2`, `-3`… when it is taken, or names the project folder
/// (`main`, which a project just made for a launch has no branch of).
async fn free_name(daemon: &Daemon, project: &str, branch: &str) -> Result<String, String> {
    let mut base: String = branch
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' | '_' => c,
            _ => '-',
        })
        .collect();
    base = base.trim_start_matches(['.', '-', '_']).to_owned();
    base.truncate(56);
    if base.is_empty() {
        base = "travelled".to_owned();
    }
    let root = projects::load_project(daemon, project)
        .map_err(|failure| failure.message)?
        .workspaces_root;
    for n in 1.. {
        let name = match n {
            1 => base.clone(),
            n => format!("{base}-{n}"),
        };
        let at = root.join(&name);
        let there = move || std::fs::symlink_metadata(at).is_ok();
        let there = git::held::read_in(&root, Class::Read, there).await?;
        let taken = there
            || flottille_core::workspace::reserved(&name).is_some()
            || stored(daemon.read(|store| store.workspace(project, &name)))?.is_some();
        if !taken && flottille_core::project::valid_name(&name) {
            return Ok(name);
        }
    }
    unreachable!("a workspace name is free past every one taken")
}

fn scratch() -> Result<tempfile::TempDir, String> {
    tempfile::tempdir().map_err(|error| format!("cannot make a folder: {error}"))
}

/// The commits a bundle of `reference` holds past its prerequisites.
async fn counted(folder: &Path, reference: &str, past: &[String]) -> Result<u64, String> {
    let mut args = vec!["rev-list", "--count", reference];
    if !past.is_empty() {
        args.push("--not");
        args.extend(past.iter().map(String::as_str));
    }
    let count = git::output(folder, &args, Class::Read).await?;
    count
        .trim()
        .parse()
        .map_err(|_| format!("git counted {count:?}"))
}

/// The prerequisites written in a bundle's header: its lines up to the first blank one, never
/// the pack after it.
async fn prerequisites(file: &Path) -> Result<Vec<String>, String> {
    let failed = |error: std::io::Error| format!("cannot read the bundle: {error}");
    let mut lines =
        tokio::io::BufReader::new(tokio::fs::File::open(file).await.map_err(failed)?).lines();
    let mut found = Vec::new();
    while let Some(line) = lines.next_line().await.map_err(failed)? {
        if line.is_empty() {
            break;
        }
        if let Some(id) = line
            .strip_prefix('-')
            .and_then(|line| line.split(' ').next())
        {
            found.push(id.to_owned());
        }
    }
    Ok(found)
}

/// The length of a bundle, and its SHA-256 in hexadecimal, read a chunk at a time.
async fn measured(file: &Path) -> Result<(u64, String), String> {
    let failed = |error: std::io::Error| format!("cannot read the bundle: {error}");
    let mut read = tokio::fs::File::open(file).await.map_err(failed)?;
    let mut hash = Sha256::new();
    let mut size = 0u64;
    let mut buffer = vec![0; CHUNK];
    loop {
        let n = read.read(&mut buffer).await.map_err(failed)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        size += n as u64;
    }
    Ok((size, hex(&hash.finalize())))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A test's bundle broken in its pack, for the receiver to refuse.
fn corrupted(file: &Path) -> Result<(), String> {
    let mut bytes =
        std::fs::read(file).map_err(|error| format!("cannot read the bundle: {error}"))?;
    let at = bytes.len().saturating_sub(100);
    if let Some(byte) = bytes.get_mut(at) {
        *byte ^= 0xff;
    }
    std::fs::write(file, bytes).map_err(|error| format!("cannot write the bundle: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_launch_s_send_back_waits_on_no_other_launch_s() {
        let one = sending("one");
        let _held = one.lock().await;

        // The same launch's next send waits; another launch's goes.
        assert!(sending("one").try_lock().is_err());
        assert!(sending("two").try_lock().is_ok());
    }

    #[test]
    fn a_bundle_is_read_only_by_the_machine_it_is_offered_to() {
        let transfers = Transfers::default();
        let keys = tempfile::tempdir().unwrap();
        let key = |name: &str| {
            flottille_link::MachineKey::load_or_make(&keys.path().join(name))
                .unwrap()
                .public()
        };
        let (ours, other) = (key("ours"), key("other"));
        let file = Path::new("/nowhere/bundle");
        {
            let _offered = Offered::new(&transfers, "l1/0".into(), &ours, file);
            assert_eq!(transfers.file_for("l1/0", &ours), Some(file.to_owned()));
            assert_eq!(transfers.file_for("l1/0", &other), None);
            assert_eq!(transfers.file_for("l1/1", &ours), None);
        }
        // Once its offer is answered, no one reads it.
        assert_eq!(transfers.file_for("l1/0", &ours), None);
    }

    #[test]
    fn a_bundle_past_the_ceiling_is_refused_before_it_is_read() {
        assert!(fits(MOST_BYTES).is_ok());
        let refused = fits(MOST_BYTES + 1).unwrap_err();
        assert!(refused.contains("more than 2 GiB"), "{refused}");
        assert_eq!(MOST_BYTES, 2 << 30);
    }

    #[tokio::test]
    async fn a_bundle_s_prerequisites_are_read_from_its_header_alone() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("bundle");
        let header = format!(
            "# v2 git bundle\n-{} first\n{} refs/x\n\n",
            "a".repeat(40),
            "b".repeat(40)
        );
        let mut bytes = header.into_bytes();
        // A pack that happens to hold a line like one of the header's.
        bytes.extend(format!("PACK\n-{} not one\n", "c".repeat(40)).as_bytes());
        std::fs::write(&file, bytes).unwrap();

        assert_eq!(prerequisites(&file).await.unwrap(), vec!["a".repeat(40)]);
    }

    #[tokio::test]
    async fn a_bundle_is_measured_in_chunks() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("bundle");
        let bytes: Vec<u8> = (0..CHUNK * 2 + 7).map(|n| n as u8).collect();
        std::fs::write(&file, &bytes).unwrap();

        let (size, sha256) = measured(&file).await.unwrap();

        assert_eq!(size, bytes.len() as u64);
        assert_eq!(sha256, hex(&Sha256::digest(&bytes)));
    }

    #[test]
    fn a_folder_on_the_way_that_is_a_link_out_of_the_project_is_not_made_through() {
        let folders = tempfile::tempdir().unwrap();
        let root = folders.path().join("app");
        let outside = folders.path().join("elsewhere");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("sub")).unwrap();

        let refused = folders_inside(&root, "sub/lib").unwrap_err();

        assert!(refused.contains("sub"), "{refused}");
        // Nothing was made through the link.
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn a_link_that_stays_inside_the_project_is_refused_as_a_link() {
        let folders = tempfile::tempdir().unwrap();
        let root = folders.path().join("app");
        std::fs::create_dir_all(root.join("real")).unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("sub")).unwrap();

        let refused = folders_inside(&root, "sub/lib").unwrap_err();

        // It does not lead out, and the message does not say it does: following it is what
        // reopens the race, so nothing is made through it.
        assert!(refused.contains("sub is a link"), "{refused}");
        assert!(!refused.contains("outside"), "{refused}");
        assert_eq!(std::fs::read_dir(root.join("real")).unwrap().count(), 0);
    }
}
