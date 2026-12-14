//! The user's global memory in the hub (`docs/memory.md`, "Machines and the hub"): sealed copies
//! kept by id, tombstones, the list from a time and the caps, in a temporary state folder with a
//! clock the tests move; then a machine's session to a hub served on 127.0.0.1. Every entry is
//! invented.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use flottille_hub::{Clock, Hub, HubError, SystemClock, reset};
use flottille_link::{
    Action, Change, Colour, Device, DeviceKey, ENTRY_LIMIT, Forgotten, Hello, Icon, Keyring,
    KeyringError, MEMORY_PAGE, MOST_ENTRIES, MachineKey, Proposed, PublicKey, Pushed,
    REMOVAL_KEPT_FOR, Remembered, Role, Session, Tls, ToDevice,
};
use zeroize::Zeroizing;

/// 2027-01-15, in seconds since 1970.
const START: u64 = 1_800_000_000;
/// `START` in the milliseconds of an entry's time.
const START_MS: u64 = START * 1000;
const DAY: u64 = 24 * 60 * 60;

/// A clock the tests move.
#[derive(Clone)]
struct Time(Rc<Cell<u64>>);

impl Time {
    fn new() -> Time {
        Time(Rc::new(Cell::new(START)))
    }

    fn pass(&self, seconds: u64) {
        self.0.set(self.0.get() + seconds);
    }
}

impl Clock for Time {
    fn now(&self) -> u64 {
        self.0.get()
    }
}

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

fn key(n: u8) -> DeviceKey {
    DeviceKey::load_or_make(&Seeded([n; 32]), Path::new("/nonexistent")).unwrap()
}

fn proposed(key: &DeviceKey, name: &str, role: Role) -> Proposed {
    Proposed {
        key: key.public(),
        name: name.to_owned(),
        role,
        icon: Icon::Laptop,
        colour: Colour::of(&key.public()),
    }
}

/// A hub's state folder, not made yet, and the machines' key folders beside it.
struct Place {
    dir: tempfile::TempDir,
}

impl Place {
    fn new() -> Place {
        Place {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join("state/flottille-hub")
    }

    fn machine(&self, name: &str) -> MachineKey {
        MachineKey::load_or_make(&self.dir.path().join("machines").join(name)).unwrap()
    }

    fn open(&self, time: &Time) -> Hub<Time> {
        Hub::open(&self.folder(), time.clone()).unwrap()
    }
}

/// `device` paired with `role`, its machine `machine` declared.
fn with_machine(hub: &mut Hub<Time>, device: &DeviceKey, machine: &MachineKey, role: Role) {
    let (_, code) = hub.open_pairing("https://hub.example.net", None).unwrap();
    let secret = code.secret;
    let name = format!("device{}", hub.list().changes().len());
    hub.pair(
        &proposed(device, &name, role),
        |held| *held == secret,
        "0.6.0",
    )
    .unwrap();
    let declared = Change::sign(
        hub.list().head(),
        Action::Machine {
            key: device.public(),
            machine: machine.public(),
        },
        device,
    )
    .claimed_by(machine);
    hub.submit(declared).unwrap();
}

/// A hub with one runner's machine, `pc`.
fn hub_with_pc(place: &Place, time: &Time) -> (Hub<Time>, MachineKey) {
    let mut hub = place.open(time);
    let pc = place.machine("pc");
    with_machine(&mut hub, &key(1), &pc, Role::Runner);
    (hub, pc)
}

fn seal(id: &str, at: u64, text: &str, to: &[PublicKey], machine: &MachineKey) -> Remembered {
    Remembered::seal(id, at, text.as_bytes(), to, machine).unwrap()
}

fn error<T: std::fmt::Debug>(result: Result<T, HubError>) -> String {
    result.unwrap_err().to_string()
}

/// What the hub kept after its mark `since`, its pages joined: the marks it went from and to,
/// the copies and the tombstones.
fn changes(hub: &Hub<Time>, since: u64) -> (u64, u64, Vec<Remembered>, Vec<Forgotten>) {
    changes_of(hub, since, &hub.memory_epoch())
}

/// [`changes`], asked from a mark of the memory's `epoch`.
fn changes_of(
    hub: &Hub<Time>,
    since: u64,
    epoch: &str,
) -> (u64, u64, Vec<Remembered>, Vec<Forgotten>) {
    let pages = hub.memory_pages(since, epoch);
    let (mut from, mut to, mut all, mut gone) = (None, since, Vec::new(), Vec::new());
    for page in pages {
        let ToDevice::Memory {
            since,
            until,
            entries,
            removed,
            ..
        } = page
        else {
            panic!("{page:?}");
        };
        from.get_or_insert(since);
        to = until;
        all.extend(entries);
        gone.extend(removed);
    }
    (from.unwrap_or(since), to, all, gone)
}

/// The ids of the copies the hub keeps.
fn kept(hub: &Hub<Time>) -> Vec<String> {
    changes(hub, 0).2.into_iter().map(|copy| copy.id).collect()
}

#[test]
fn the_hub_keeps_a_global_entry_it_cannot_open() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    let server = place.machine("server");
    let text = "Commits are never squashed by hand: the user squashes at the merge";
    let copy = seal(
        "G-7Q2MXK4D",
        START_MS,
        text,
        &[pc.public(), server.public()],
        &pc,
    );

    assert!(hub.remember(copy.clone()).unwrap());

    // On disk, the user's only, and not a word of the entry.
    let file = place.folder().join("memory.json");
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(!written.contains("squash"), "{written}");
    let mode = std::fs::metadata(&file).unwrap().permissions();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
        0o600
    );
    // Kept across a start, and given back as it was sealed: each machine opens it, not the hub.
    drop(hub);
    let hub = place.open(&time);
    let (_, _, entries, removed) = changes(&hub, 0);
    assert_eq!(entries, [copy]);
    assert!(removed.is_empty());
    assert_eq!(entries[0].open(&server).unwrap(), text.as_bytes());
}

#[test]
fn a_project_entry_never_reaches_the_hub() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);

    for id in ["M-212", "web#212", "G-7q2mxk4d"] {
        let refused = error(hub.remember(seal(id, START_MS, "x", &[pc.public()], &pc)));
        assert!(refused.contains("nothing of a project"), "{refused}");
    }
    let refused = error(hub.forget(Forgotten::sign("M-212", START_MS, &pc)));
    assert!(refused.contains("nothing of a project"), "{refused}");

    assert!(kept(&hub).is_empty());
    assert!(!place.folder().join("memory.json").exists());
}

#[test]
fn a_global_type_travels_as_an_entry_does() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);

    let copy = seal("type.tool_quirk", START_MS, "{}", &[pc.public()], &pc);

    assert!(hub.remember(copy).unwrap());
    assert_eq!(kept(&hub), ["type.tool_quirk"]);
}

#[test]
fn a_removed_global_entry_does_not_come_back_from_a_machine_that_was_off() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    let laptop = place.machine("laptop");
    with_machine(&mut hub, &key(2), &laptop, Role::Runner);
    let both = [pc.public(), laptop.public()];
    let first = seal("G-7Q2MXK4D", START_MS, "first", &both, &pc);
    hub.remember(first.clone()).unwrap();

    // The user removes it on the pc; the laptop, off meanwhile, still has the copy, and an edit of
    // its own made before the removal.
    time.pass(60);
    assert!(
        hub.forget(Forgotten::sign("G-7Q2MXK4D", START_MS + 60_000, &pc))
            .unwrap()
    );
    let edited = seal("G-7Q2MXK4D", START_MS + 30_000, "edited", &both, &laptop);

    for older in [first, edited] {
        let refused = error(hub.remember(older));
        assert!(refused.contains("was removed"), "{refused}");
    }
    let (_, _, entries, removed) = changes(&hub, 0);
    assert!(entries.is_empty());
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].id, "G-7Q2MXK4D");

    // Changed again after the removal: the latest wins, and the tombstone goes.
    let again = seal("G-7Q2MXK4D", START_MS + 90_000, "again", &both, &laptop);
    assert!(hub.remember(again).unwrap());
    let (_, _, entries, removed) = changes(&hub, 0);
    assert_eq!(entries.len(), 1);
    assert!(removed.is_empty());
}

#[test]
fn a_removal_older_than_the_kept_copy_changes_nothing() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    hub.remember(seal("G-7Q2MXK4D", START_MS, "x", &[pc.public()], &pc))
        .unwrap();

    let older = Forgotten::sign("G-7Q2MXK4D", START_MS - 1, &pc);

    assert!(!hub.forget(older).unwrap());
    assert_eq!(kept(&hub), ["G-7Q2MXK4D"]);
}

#[test]
fn the_latest_of_two_changes_of_one_entry_wins() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    let to = [pc.public()];
    let early = seal("G-7Q2MXK4D", START_MS, "early", &to, &pc);
    let late = seal("G-7Q2MXK4D", START_MS + 1, "late", &to, &pc);

    assert!(hub.remember(late.clone()).unwrap());
    assert!(!hub.remember(early).unwrap());
    assert_eq!(changes(&hub, 0).2, [late]);

    // Two changes of the same time, for the same machines: the same one wins whichever came
    // first, on every hub and every machine.
    let (one, two) = (
        seal("G-AAAAAAAA", START_MS, "one", &to, &pc),
        seal("G-AAAAAAAA", START_MS, "two", &to, &pc),
    );
    assert!(one.wins_over(&two) != two.wins_over(&one));
    let winner = if one.wins_over(&two) { &one } else { &two };
    for order in [[&one, &two], [&two, &one]] {
        let (other, time) = (Place::new(), Time::new());
        let mut hub = other.open(&time);
        with_machine(&mut hub, &key(1), &pc, Role::Runner);
        for copy in order {
            hub.remember(copy.clone()).unwrap();
        }
        assert_eq!(&changes(&hub, 0).2[0], winner);
    }
}

#[test]
fn a_copy_sealed_again_for_a_machine_paired_later_is_kept() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    hub.remember(seal("G-7Q2MXK4D", START_MS, "x", &[pc.public()], &pc))
        .unwrap();
    let laptop = place.machine("laptop");
    with_machine(&mut hub, &key(2), &laptop, Role::Runner);
    let (_, mark, _, _) = changes(&hub, 0);

    let again = seal(
        "G-7Q2MXK4D",
        START_MS,
        "x",
        &[pc.public(), laptop.public()],
        &pc,
    );
    assert!(hub.remember(again).unwrap());

    let (_, _, entries, _) = changes(&hub, mark);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].open(&laptop).unwrap(), b"x");
    // One that leaves a machine out of the kept one is not.
    let fewer = seal("G-7Q2MXK4D", START_MS, "x", &[laptop.public()], &pc);
    assert!(!hub.remember(fewer).unwrap());
}

#[test]
fn the_hub_keeps_a_thousand_global_entries_at_most() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    let to = [pc.public()];
    let id = |n: usize| format!("G-{n:08}");
    for n in 0..MOST_ENTRIES {
        hub.remember(seal(&id(n), START_MS, "x", &to, &pc)).unwrap();
    }

    let refused = error(hub.remember(seal(&id(MOST_ENTRIES), START_MS, "x", &to, &pc)));

    assert!(refused.contains("1000 global entries at most"), "{refused}");
    // An entry kept is still changed, and one removed makes room.
    assert!(
        hub.remember(seal(&id(0), START_MS + 1, "y", &to, &pc))
            .unwrap()
    );
    hub.forget(Forgotten::sign(&id(1), START_MS + 1, &pc))
        .unwrap();
    assert!(
        hub.remember(seal(&id(MOST_ENTRIES), START_MS, "x", &to, &pc))
            .unwrap()
    );
}

#[test]
fn an_entry_larger_than_8_kib_is_refused_with_why() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);

    let large = "x".repeat(ENTRY_LIMIT);
    let refused = error(hub.remember(seal("G-7Q2MXK4D", START_MS, &large, &[pc.public()], &pc)));

    assert!(refused.contains("8192 at most"), "{refused}");
    assert!(kept(&hub).is_empty());
}

#[test]
fn only_a_runners_or_a_controllers_machine_writes_the_memory() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    let (phone, stranger) = (place.machine("phone"), place.machine("stranger"));
    with_machine(&mut hub, &key(3), &phone, Role::Viewer);

    for machine in [&phone, &stranger] {
        assert!(
            hub.remember(seal("G-7Q2MXK4D", START_MS, "x", &[pc.public()], machine))
                .is_err()
        );
        assert!(
            hub.forget(Forgotten::sign("G-7Q2MXK4D", START_MS, machine))
                .is_err()
        );
    }
    // A copy whose machine is changed on the way does not check.
    let mut lying = seal("G-7Q2MXK4D", START_MS, "x", &[pc.public()], &stranger);
    lying.from = pc.public();
    let refused = error(hub.remember(lying));
    assert!(refused.contains("not signed"), "{refused}");
    assert!(kept(&hub).is_empty());
}

#[test]
fn an_entry_dated_later_than_the_hubs_clock_is_refused() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    let ahead = START_MS + 3_600_000;

    let refused = error(hub.remember(seal("G-7Q2MXK4D", ahead, "x", &[pc.public()], &pc)));
    assert!(refused.contains("later than the hub's clock"), "{refused}");
    let refused = error(hub.forget(Forgotten::sign("G-7Q2MXK4D", ahead, &pc)));
    assert!(refused.contains("later than the hub's clock"), "{refused}");
}

#[test]
fn a_tombstone_is_kept_a_year() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    let copy = seal("G-7Q2MXK4D", START_MS, "x", &[pc.public()], &pc);
    hub.remember(copy.clone()).unwrap();
    hub.forget(Forgotten::sign("G-7Q2MXK4D", START_MS, &pc))
        .unwrap();

    time.pass(REMOVAL_KEPT_FOR - DAY);
    assert!(hub.remember(copy.clone()).is_err());
    time.pass(2 * DAY);

    assert!(changes(&hub, 0).3.is_empty());
    assert!(hub.remember(copy).unwrap());
}

#[test]
fn a_machine_back_from_a_week_off_is_given_only_what_changed() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    let to = [pc.public()];
    hub.remember(seal("G-AAAAAAAA", START_MS, "a", &to, &pc))
        .unwrap();
    hub.remember(seal("G-BBBBBBBB", START_MS, "b", &to, &pc))
        .unwrap();
    let (from, mark, entries, _) = changes(&hub, 0);
    assert_eq!((from, entries.len()), (0, 2));

    // A week later: one entry changed, one removed, and one written, with an older time than the
    // mark (a machine that was off gives what waited on it).
    time.pass(7 * DAY);
    let now = (START + 7 * DAY) * 1000;
    hub.remember(seal("G-AAAAAAAA", now, "a, again", &to, &pc))
        .unwrap();
    hub.forget(Forgotten::sign("G-BBBBBBBB", now, &pc)).unwrap();
    hub.remember(seal("G-CCCCCCCC", START_MS - DAY * 1000, "c", &to, &pc))
        .unwrap();

    let (from, until, entries, removed) = changes(&hub, mark);

    assert_eq!(from, mark);
    assert!(until > mark);
    let ids: Vec<_> = entries.iter().map(|copy| copy.id.as_str()).collect();
    assert_eq!(ids, ["G-AAAAAAAA", "G-CCCCCCCC"]);
    assert_eq!(removed[0].id, "G-BBBBBBBB");
    // Nothing more since.
    assert!(hub.memory_pages(until, &hub.memory_epoch()).is_empty());
}

#[test]
fn a_hub_reset_starts_the_list_again_from_nothing() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    hub.remember(seal("G-7Q2MXK4D", START_MS, "x", &[pc.public()], &pc))
        .unwrap();
    let (_, mark, _, _) = changes(&hub, 0);
    let epoch = hub.memory_epoch();
    drop(hub);

    reset(&place.folder()).unwrap();
    let hub = place.open(&time);

    // A machine that asks from its mark is told the hub starts from nothing: it gives what it has.
    assert_ne!(hub.memory_epoch(), epoch);
    let (from, until, entries, removed) = changes_of(&hub, mark, &epoch);
    assert_eq!((from, until), (0, 0));
    assert!(entries.is_empty() && removed.is_empty());
}

/// After a reset, the hub's marks pass the old ones as soon as anything is written: the epoch, not
/// the mark, tells a machine of before the reset.
#[test]
fn a_machine_with_a_mark_from_before_a_reset_is_given_everything() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, a) = hub_with_pc(&place, &time);
    let b = place.machine("laptop");
    with_machine(&mut hub, &key(2), &b, Role::Runner);
    let both = [a.public(), b.public()];
    hub.remember(seal("G-AAAAAAAA", START_MS, "a", &both, &a))
        .unwrap();
    let (_, mark, _, _) = changes(&hub, 0);
    let epoch = hub.memory_epoch();
    drop(hub);

    reset(&place.folder()).unwrap();
    time.pass(DAY);
    let mut hub = place.open(&time);
    with_machine(&mut hub, &key(1), &a, Role::Runner);
    with_machine(&mut hub, &key(2), &b, Role::Runner);
    let now = (START + DAY) * 1000;
    hub.remember(seal("G-BBBBBBBB", now, "b", &both, &a))
        .unwrap();
    assert!(changes(&hub, 0).1 > mark);

    let (from, _, entries, _) = changes_of(&hub, mark, &epoch);

    assert_eq!(from, 0);
    let ids: Vec<_> = entries.iter().map(|copy| copy.id.as_str()).collect();
    assert_eq!(ids, ["G-BBBBBBBB"]);
}

/// What is counted is what is sent: a seal whose boxes are not a sealed key each, or that names a
/// machine twice, is refused, or a page of them would not fit a line.
#[test]
fn a_seal_with_forged_boxes_is_refused() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    let server = place.machine("server");
    let copy = seal(
        "G-7Q2MXK4D",
        START_MS,
        "x",
        &[pc.public(), server.public()],
        &pc,
    );
    let resigned = |boxes: Vec<flottille_link::SealedKey>| {
        let mut forged = copy.clone();
        forged.boxes = boxes;
        forged.resign(&pc).unwrap()
    };

    let empty = resigned(
        (0..200)
            .map(|_| flottille_link::SealedKey {
                to: pc.public(),
                key: flottille_link::Bytes(Vec::new()),
            })
            .collect(),
    );
    let refused = error(hub.remember(empty));
    assert!(refused.contains("48 bytes"), "{refused}");
    let twice = resigned(vec![copy.boxes[0].clone(), copy.boxes[0].clone()]);
    let refused = error(hub.remember(twice));
    assert!(refused.contains("each machine once"), "{refused}");
    assert!(kept(&hub).is_empty());
}

#[test]
fn the_hub_keeps_a_thousand_removals_at_most() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    let id = |n: usize| format!("G-{n:08}");
    for n in 0..MOST_ENTRIES {
        hub.forget(Forgotten::sign(&id(n), START_MS, &pc)).unwrap();
    }

    let refused = error(hub.forget(Forgotten::sign(&id(MOST_ENTRIES), START_MS, &pc)));

    assert!(refused.contains("1000 removals at most"), "{refused}");
    // A removal kept is still moved later.
    assert!(
        hub.forget(Forgotten::sign(&id(0), START_MS + 1, &pc))
            .unwrap()
    );
}

#[test]
fn the_whole_memory_comes_in_pages_that_each_fit_a_line() {
    let (place, time) = (Place::new(), Time::new());
    let (mut hub, pc) = hub_with_pc(&place, &time);
    let widest = "x".repeat(ENTRY_LIMIT - 1024);
    for n in 0..MEMORY_PAGE + 10 {
        hub.remember(seal(
            &format!("G-{n:08}"),
            START_MS,
            &widest,
            &[pc.public()],
            &pc,
        ))
        .unwrap();
    }

    let pages = hub.memory_pages(0, &hub.memory_epoch());

    assert_eq!(pages.len(), 2);
    let mut mark = 0;
    for page in &pages {
        assert!(serde_json::to_vec(page).unwrap().len() < flottille_link::LINE_LIMIT);
        let ToDevice::Memory { since, until, .. } = page else {
            panic!()
        };
        assert_eq!(*since, mark);
        mark = *until;
    }
    assert_eq!(changes(&hub, 0).2.len(), MEMORY_PAGE + 10);
}

// --------------------------------------------------------------------------------------------
// A machine's session.

fn hello() -> Hello {
    Hello::ours("0.6.0")
}

/// `device` paired through the hub served, its machine declared: its session.
async fn paired(
    served: &flottille_hub::Served<SystemClock>,
    device: &DeviceKey,
    machine: &MachineKey,
    name: &str,
    role: Role,
) -> Session {
    let at = served.address();
    let code = served.with_hub(|hub| hub.open_pairing(&format!("http://{at}"), None).unwrap().1);
    let mut pairing = Device::pair(
        &code,
        proposed(device, name, role),
        machine,
        &hello(),
        &Tls::System,
    )
    .await
    .unwrap();
    let (mut pinned, _) = pairing.listed().await.unwrap();
    let declared = Change::sign(
        pinned.list.head(),
        Action::Machine {
            key: device.public(),
            machine: machine.public(),
        },
        device,
    )
    .claimed_by(machine);
    pinned.submit(&mut pairing.session, declared).await.unwrap();
    pairing.session
}

/// The next page of the memory this session is given, within a few seconds.
async fn next_page(session: &mut Session) -> (String, u64, u64, Vec<Remembered>, Vec<Forgotten>) {
    let waited = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match session.next().await {
                Some(Pushed::Memory {
                    epoch,
                    since,
                    until,
                    entries,
                    removed,
                }) => return (epoch, since, until, entries, removed),
                Some(_) => continue,
                None => panic!("the session ended: {}", session.ended()),
            }
        }
    });
    waited.await.expect("a page within 10 s")
}

#[tokio::test]
async fn a_machine_is_given_the_global_memory_then_each_change() {
    let place = Place::new();
    let hub = Hub::open(&place.folder(), SystemClock).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let served = flottille_hub::serve(hub, listener, None, hello()).unwrap();
    let (pc, laptop) = (place.machine("pc"), place.machine("laptop"));
    let mut pc_session = paired(&served, &key(1), &pc, "pc", Role::Runner).await;
    let mut laptop_session = paired(&served, &key(2), &laptop, "laptop", Role::Runner).await;
    let (pc_asker, laptop_asker) = (pc_session.asker(), laptop_session.asker());
    assert!(pc_asker.takes_memory());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let both = [pc.public(), laptop.public()];

    // Nothing yet: the laptop is told so, from the start.
    laptop_asker
        .ask(flottille_link::Ask::Memory {
            since: 0,
            epoch: String::new(),
        })
        .await
        .unwrap();
    let (epoch, since, mark, entries, _) = next_page(&mut laptop_session).await;
    assert!(!epoch.is_empty());
    assert_eq!((since, entries.len()), (0, 0));

    // The pc writes one: the laptop is given it at once.
    let copy = seal("G-7Q2MXK4D", now, "Prefers small pull requests", &both, &pc);
    pc_asker
        .ask(flottille_link::Ask::Remember {
            sealed: copy.clone(),
        })
        .await
        .unwrap();
    let (_, since, until, entries, _) = next_page(&mut laptop_session).await;
    assert_eq!(since, mark);
    assert_eq!(entries, [copy]);
    assert_eq!(
        entries[0].open(&laptop).unwrap(),
        b"Prefers small pull requests"
    );

    // A project's entry is refused, saying why.
    let project = seal("M-212", now, "web", &both, &pc);
    let refused = pc_asker
        .ask(flottille_link::Ask::Remember { sealed: project })
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("nothing of a project"), "{refused}");

    // The pc removes it; a session asking from the last mark is given the removal only.
    pc_asker
        .ask(flottille_link::Ask::Forget {
            removed: Forgotten::sign("G-7Q2MXK4D", now + 1, &pc),
        })
        .await
        .unwrap();
    let (_, _, _, entries, removed) = next_page(&mut laptop_session).await;
    assert!(entries.is_empty());
    assert_eq!(removed[0].id, "G-7Q2MXK4D");
    pc_asker
        .ask(flottille_link::Ask::Memory {
            since: until,
            epoch: epoch.clone(),
        })
        .await
        .unwrap();
    let (_, since, _, entries, removed) = next_page(&mut pc_session).await;
    assert_eq!(since, until);
    assert!(entries.is_empty());
    assert_eq!(removed.len(), 1);
}

/// A viewer's session keeps and removes nothing, whoever signed what it gives: only a runner's or
/// a controller's machine writes the user's memory.
#[tokio::test]
async fn a_viewers_session_neither_keeps_nor_removes_an_entry() {
    let place = Place::new();
    let hub = Hub::open(&place.folder(), SystemClock).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let served = flottille_hub::serve(hub, listener, None, hello()).unwrap();
    let (pc, phone) = (place.machine("pc"), place.machine("phone"));
    let _pc_session = paired(&served, &key(1), &pc, "pc", Role::Runner).await;
    let phone_session = paired(&served, &key(3), &phone, "phone", Role::Viewer).await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    // A copy the pc signed, given by the viewer.
    let copy = seal("G-7Q2MXK4D", now, "x", &[pc.public()], &pc);
    let asker = phone_session.asker();

    let refused = asker
        .ask(flottille_link::Ask::Remember { sealed: copy })
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("may only view"), "{refused}");
    let refused = asker
        .ask(flottille_link::Ask::Forget {
            removed: Forgotten::sign("G-7Q2MXK4D", now, &pc),
        })
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("may only view"), "{refused}");
    let empty = served.with_hub(|hub| {
        hub.memory_pages(0, "").into_iter().all(|page| {
            matches!(page, ToDevice::Memory { entries, removed, .. }
                if entries.is_empty() && removed.is_empty())
        })
    });
    assert!(empty);
}
