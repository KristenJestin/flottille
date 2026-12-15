//! The user's global memory in the hub (`docs/memory.md`, "Machines and the hub"): each global
//! entry, and each type of the global scope, sealed by the machine that wrote it for every machine
//! of the user's, signed with its machine key, and kept by the hub without being read. A removal is
//! a tombstone, signed the same way.
//!
//! A copy is sealed as a value of all machines is (`shared.rs`: a random key, encrypted for each
//! machine's key), under a domain of its own, so that no copy of one kind passes for the other. Its
//! id and its time are outside, for the hub to keep the latest of each id, and bound to the
//! encrypted bytes. A project's entry has no id the hub takes: the hub keeps `G-` ids and
//! `type.<name>` only.
//!
//! What the signature of a copy covers:
//!
//! ```text
//! "flottille-memory-v1" 0x00
//! id         length (4 bytes, big-endian), UTF-8
//! at         8 bytes, big-endian (milliseconds since the Unix epoch, the writing machine's)
//! from       32 bytes (the machine that sealed it)
//! ephemeral  length (4), the X25519 key made for this seal
//! boxes      count (4 bytes, big-endian), then each: to (32 bytes), key length (4), key
//! data       length (4 bytes, big-endian), the encrypted entry
//! ```
//!
//! And of a tombstone: `"flottille-memory-removed-v1" 0x00`, the id with its length, `at`, `from`.
//!
//! What a copy holds, once opened, is an [`Authored`]: the entry or type as the machine that
//! wrote it signed it, so that whichever machine seals it again (for a machine paired since, or for
//! a hub that lost what it held) the entry stays its author's, and is dropped once its author
//! leaves. Its signature covers `"flottille-memory-authored-v1" 0x00`, the id with its length,
//! `at`, `author` and the text with its length.

use ed25519_dalek::Signer;
use serde::{Deserialize, Serialize};

use crate::shared::{Bytes, SealedKey, open_for, prefix, seal_for};
use crate::{KeyError, MachineKey, Members, PublicKey, Role, Signature};

const DOMAIN: &[u8] = b"flottille-memory-v1\0";
const REMOVED: &[u8] = b"flottille-memory-removed-v1\0";
const AUTHORED: &[u8] = b"flottille-memory-authored-v1\0";

/// The most copies the hub keeps, the user's global entries and types together, and the most
/// tombstones.
pub const MOST_ENTRIES: usize = 1000;
/// The size of a machine's box in a seal: a key of 32 bytes and its tag.
const SEALED_KEY: usize = 48;
/// The most a copy holds, its entry and its boxes together: the hub refuses a larger one.
pub const ENTRY_LIMIT: usize = 8 * 1024;
/// The most copies and tombstones one page of `ToDevice::Memory` holds: at their largest, a page
/// fits a line.
pub const MEMORY_PAGE: usize = 256;
/// How long the hub keeps a tombstone, in seconds: a machine off for less than a year does not
/// bring back what was removed meanwhile.
pub const REMOVAL_KEPT_FOR: u64 = 365 * 24 * 60 * 60;

/// Whether `id` names what the hub keeps: a global entry, `G-` and 8 capitals or digits, or a type
/// of the global scope, `type.` and 1 to 48 small letters, digits or `_`. Why not, in a sentence.
pub fn check_memory_id(id: &str) -> Result<(), String> {
    let entry = id.strip_prefix("G-").is_some_and(|rest| {
        rest.len() == 8
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
    });
    let kind = id.strip_prefix("type.").is_some_and(|name| {
        (1..=48).contains(&name.len())
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    });
    match entry || kind {
        true => Ok(()),
        false => Err(
            "the hub keeps a global entry (G- and 8 capitals or digits) or a global type \
             (type.<name>), nothing of a project"
                .to_owned(),
        ),
    }
}

/// A global entry, or a global type, as the hub keeps it: opaque but its id and its time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Remembered {
    /// `G-7Q2MXK4D`, or `type.decision`.
    pub id: String,
    /// When it was last changed, in milliseconds since the Unix epoch: the latest wins.
    pub at: u64,
    /// The machine that sealed it.
    pub from: PublicKey,
    pub ephemeral: Bytes,
    pub boxes: Vec<SealedKey>,
    pub data: Bytes,
    pub sig: Signature,
}

/// What the encryption of a copy is bound to: its kind, its id and its time.
fn associated(id: &str, at: u64) -> Vec<u8> {
    let mut bytes = DOMAIN.to_vec();
    bytes.extend_from_slice(id.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(&at.to_be_bytes());
    bytes
}

/// Whether `sig` is `from`'s over `bytes`.
fn signed(from: &PublicKey, bytes: Option<Vec<u8>>, sig: &Signature) -> bool {
    bytes.is_some_and(|bytes| {
        from.0
            .verify_strict(&bytes, &ed25519_dalek::Signature::from_bytes(&sig.0))
            .is_ok()
    })
}

/// Whether `from` may change the user's memory: a member's machine whose role is a runner's or a
/// controller's. Why not, in a sentence.
fn may_write(members: &Members, from: &PublicKey) -> Result<(), String> {
    let member = members
        .by_machine(from)
        .ok_or("only a member's machine writes the user's global memory")?;
    if member.role == Role::Viewer {
        return Err(format!("{} may only view", member.name));
    }
    Ok(())
}

impl Remembered {
    /// `plain`, the entry or type `id` as it is at `at`, sealed for each machine of `to` and signed
    /// with `machine`.
    pub fn seal(
        id: &str,
        at: u64,
        plain: &[u8],
        to: &[PublicKey],
        machine: &MachineKey,
    ) -> Result<Remembered, KeyError> {
        let (ephemeral, boxes, data) = seal_for(&associated(id, at), plain, to)?;
        Remembered {
            id: id.to_owned(),
            at,
            from: machine.public(),
            ephemeral,
            boxes,
            data,
            sig: Signature([0; 64]),
        }
        .resign(machine)
    }

    /// This copy as it is, signed with `machine`, which it names as its sealer.
    pub fn resign(mut self, machine: &MachineKey) -> Result<Remembered, KeyError> {
        self.from = machine.public();
        let bytes = self
            .signed_bytes()
            .ok_or_else(|| KeyError("this entry is too large to seal".to_owned()))?;
        self.sig = Signature(machine.0.sign(&bytes).to_bytes());
        Ok(self)
    }

    /// What the signature covers (the module's documentation); none for a field past its length
    /// prefix.
    fn signed_bytes(&self) -> Option<Vec<u8>> {
        let mut bytes = DOMAIN.to_vec();
        bytes.extend_from_slice(&prefix(self.id.len())?);
        bytes.extend_from_slice(self.id.as_bytes());
        bytes.extend_from_slice(&self.at.to_be_bytes());
        bytes.extend_from_slice(self.from.as_bytes());
        bytes.extend_from_slice(&prefix(self.ephemeral.0.len())?);
        bytes.extend_from_slice(&self.ephemeral.0);
        bytes.extend_from_slice(&prefix(self.boxes.len())?);
        for sealed in &self.boxes {
            bytes.extend_from_slice(sealed.to.as_bytes());
            bytes.extend_from_slice(&prefix(sealed.key.0.len())?);
            bytes.extend_from_slice(&sealed.key.0);
        }
        bytes.extend_from_slice(&prefix(self.data.0.len())?);
        bytes.extend_from_slice(&self.data.0);
        Some(bytes)
    }

    /// How many bytes it holds: what the hub bounds.
    pub fn size(&self) -> usize {
        self.id.len()
            + self.data.0.len()
            + self
                .boxes
                .iter()
                .map(|sealed| 32 + sealed.key.0.len())
                .sum::<usize>()
    }

    /// The machines it is sealed for.
    pub fn recipients(&self) -> impl Iterator<Item = &PublicKey> {
        self.boxes.iter().map(|sealed| &sealed.to)
    }

    /// Whether it may be kept, by the hub and by each machine that takes it: an id the hub keeps,
    /// a seal's key of 32 bytes, a box of 48 bytes for each machine, each machine once (so that
    /// what is counted is what is sent: a page of the largest copies fits a line), at most
    /// [`ENTRY_LIMIT`] bytes, and the signature of a member's machine whose role may write (a
    /// runner's or a controller's). Why not, in a sentence.
    pub fn check(&self, members: &Members) -> Result<(), String> {
        check_memory_id(&self.id)?;
        if self.ephemeral.0.len() != 32 {
            return Err("an entry's seal holds a key of 32 bytes".to_owned());
        }
        for (at, sealed) in self.boxes.iter().enumerate() {
            if sealed.key.0.len() != SEALED_KEY {
                return Err(format!(
                    "an entry's seal holds a box of {SEALED_KEY} bytes for each machine"
                ));
            }
            if self.boxes[..at].iter().any(|before| before.to == sealed.to) {
                return Err("an entry's seal names each machine once".to_owned());
            }
        }
        if self.size() > ENTRY_LIMIT {
            return Err(format!(
                "{} holds {} bytes sealed for every machine, and the hub keeps {ENTRY_LIMIT} at \
                 most an entry: shorten it",
                self.id,
                self.size()
            ));
        }
        may_write(members, &self.from)?;
        if !signed(&self.from, self.signed_bytes(), &self.sig) {
            return Err("this entry is not signed by the machine it names".to_owned());
        }
        Ok(())
    }

    /// Whether this copy takes the place of `kept`, a copy of the same id, so that every machine
    /// and the hub keep the same one. The later wins. Of the same time, a copy sealed for every
    /// machine `kept` is and one more wins (a machine sealed it again for a machine paired since);
    /// one that leaves a machine of `kept` out never does (while two machines see different
    /// member lists, the copy would swing between them); for the same machines, the larger
    /// signature wins.
    pub fn wins_over(&self, kept: &Remembered) -> bool {
        if self.at != kept.at {
            return self.at > kept.at;
        }
        if !kept
            .recipients()
            .all(|machine| self.recipients().any(|to| to == machine))
        {
            return false;
        }
        let adds = self
            .recipients()
            .any(|to| kept.recipients().all(|machine| machine != to));
        adds || self.sig.0 > kept.sig.0
    }

    /// The entry, opened with this machine's key: none when it is not sealed for it, or was
    /// changed on the way.
    pub fn open(&self, machine: &MachineKey) -> Option<Vec<u8>> {
        open_for(
            &associated(&self.id, self.at),
            &self.ephemeral,
            &self.boxes,
            &self.data,
            machine,
        )
    }
}

/// A global entry, or type, removed at `at`, as the machine `from` signed it: the hub keeps it
/// [`REMOVAL_KEPT_FOR`], and refuses a copy of the id of that time or older.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Forgotten {
    pub id: String,
    pub at: u64,
    pub from: PublicKey,
    pub sig: Signature,
}

impl Forgotten {
    /// The removal of `id` at `at`, signed with `machine`.
    pub fn sign(id: &str, at: u64, machine: &MachineKey) -> Forgotten {
        let mut removed = Forgotten {
            id: id.to_owned(),
            at,
            from: machine.public(),
            sig: Signature([0; 64]),
        };
        // An id is short, its length always fits its prefix.
        let bytes = removed.signed_bytes().expect("an id under 4 GiB");
        removed.sig = Signature(machine.0.sign(&bytes).to_bytes());
        removed
    }

    fn signed_bytes(&self) -> Option<Vec<u8>> {
        let mut bytes = REMOVED.to_vec();
        bytes.extend_from_slice(&prefix(self.id.len())?);
        bytes.extend_from_slice(self.id.as_bytes());
        bytes.extend_from_slice(&self.at.to_be_bytes());
        bytes.extend_from_slice(self.from.as_bytes());
        Some(bytes)
    }

    /// Whether it may be kept, by the hub and by each machine: an id the hub keeps, signed by a
    /// member's machine whose role may write. Why not, in a sentence.
    pub fn check(&self, members: &Members) -> Result<(), String> {
        check_memory_id(&self.id)?;
        may_write(members, &self.from)?;
        if !signed(&self.from, self.signed_bytes(), &self.sig) {
            return Err("this removal is not signed by the machine it names".to_owned());
        }
        Ok(())
    }
}

/// A global entry, or type, as the machine that wrote it signed it: what a copy holds once
/// opened. The text is the entry as JSON, signed as it is sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Authored {
    pub id: String,
    /// When it was changed, in milliseconds since the Unix epoch: the copy's own time.
    pub at: u64,
    /// The machine that wrote it.
    pub author: PublicKey,
    pub text: String,
    pub sig: Signature,
}

impl Authored {
    /// `text`, the entry or type `id` as it is at `at`, signed with `machine`, its author.
    pub fn sign(id: &str, at: u64, text: String, machine: &MachineKey) -> Authored {
        let mut authored = Authored {
            id: id.to_owned(),
            at,
            author: machine.public(),
            text,
            sig: Signature([0; 64]),
        };
        // An entry is bounded far below 4 GiB.
        let bytes = authored.signed_bytes().expect("a text under 4 GiB");
        authored.sig = Signature(machine.0.sign(&bytes).to_bytes());
        authored
    }

    fn signed_bytes(&self) -> Option<Vec<u8>> {
        let mut bytes = AUTHORED.to_vec();
        bytes.extend_from_slice(&prefix(self.id.len())?);
        bytes.extend_from_slice(self.id.as_bytes());
        bytes.extend_from_slice(&self.at.to_be_bytes());
        bytes.extend_from_slice(self.author.as_bytes());
        bytes.extend_from_slice(&prefix(self.text.len())?);
        bytes.extend_from_slice(self.text.as_bytes());
        Some(bytes)
    }

    /// Whether it is the user's: an id the hub keeps, written by a member's machine whose role may
    /// write (a runner's or a controller's), signed by it. Why not, in a sentence.
    pub fn check(&self, members: &Members) -> Result<(), String> {
        check_memory_id(&self.id)?;
        may_write(members, &self.author)?;
        if !signed(&self.author, self.signed_bytes(), &self.sig) {
            return Err("this entry is not signed by the machine that wrote it".to_owned());
        }
        Ok(())
    }

    /// It, sealed by `machine` for each machine of `to`, of its id and time.
    pub fn seal(&self, to: &[PublicKey], machine: &MachineKey) -> Result<Remembered, KeyError> {
        let plain = serde_json::to_vec(self).map_err(|error| KeyError(error.to_string()))?;
        Remembered::seal(&self.id, self.at, &plain, to, machine)
    }

    /// What `copy` holds, opened with `machine` and checked against `members`: an entry of the id
    /// and time the copy says, the user's (`check`). None when it is not sealed for this machine;
    /// why it is refused otherwise.
    pub fn of(
        copy: &Remembered,
        machine: &MachineKey,
        members: &Members,
    ) -> Option<Result<Authored, String>> {
        Some(Authored::opened(copy, machine)?.and_then(|authored| {
            copy.check(members)?;
            authored.check(members)?;
            Ok(authored)
        }))
    }

    /// What `copy` holds, opened with `machine`, when it is an entry of the id and time the copy
    /// says: none when it is not sealed for this machine.
    fn opened(copy: &Remembered, machine: &MachineKey) -> Option<Result<Authored, String>> {
        let plain = copy.open(machine)?;
        Some(
            serde_json::from_slice::<Authored>(&plain)
                .map_err(|_| "it holds nothing this version reads".to_owned())
                .and_then(|authored| {
                    if authored.id != copy.id || authored.at != copy.at {
                        return Err("it holds another entry than its id and time say".to_owned());
                    }
                    Ok(authored)
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> (tempfile::TempDir, MachineKey) {
        let folder = tempfile::tempdir().unwrap();
        let key = MachineKey::load_or_make(&folder.path().join("remote")).unwrap();
        (folder, key)
    }

    #[test]
    fn each_machine_an_entry_is_sealed_for_opens_it_and_no_other() {
        let ((_a, pc), (_b, server), (_c, other)) = (machine(), machine(), machine());
        let text = b"Commits are never squashed by hand";
        let sealed =
            Remembered::seal("G-7Q2MXK4D", 7, text, &[pc.public(), server.public()], &pc).unwrap();

        assert_eq!(sealed.open(&pc).as_deref(), Some(&text[..]));
        assert_eq!(sealed.open(&server).as_deref(), Some(&text[..]));
        assert_eq!(sealed.open(&other), None);
        let json = serde_json::to_string(&sealed).unwrap();
        assert!(!json.contains("squashed"), "{json}");
        assert_eq!(serde_json::from_str::<Remembered>(&json).unwrap(), sealed);
    }

    #[test]
    fn an_id_or_a_time_changed_on_the_way_opens_nothing() {
        let (_a, pc) = machine();
        let sealed = Remembered::seal("G-7Q2MXK4D", 7, b"x", &[pc.public()], &pc).unwrap();

        let renamed = Remembered {
            id: "G-AAAAAAAA".into(),
            ..sealed.clone()
        };
        let later = Remembered {
            at: 8,
            ..sealed.clone()
        };

        assert_eq!(renamed.open(&pc), None);
        assert!(!signed(&renamed.from, renamed.signed_bytes(), &renamed.sig));
        assert_eq!(later.open(&pc), None);
        assert!(!signed(&later.from, later.signed_bytes(), &later.sig));
    }

    /// A value of all machines and a global entry are sealed alike: neither passes for the other.
    #[test]
    fn a_value_of_all_machines_does_not_pass_for_an_entry() {
        let (_a, pc) = machine();
        let value = crate::Sealed::seal("about.name", 7, b"Sam", &[pc.public()], &pc).unwrap();
        let posing = Remembered {
            id: value.name.clone(),
            at: value.at,
            from: value.from,
            ephemeral: value.ephemeral.clone(),
            boxes: value.boxes.clone(),
            data: value.data.clone(),
            sig: value.sig,
        };

        assert_eq!(posing.open(&pc), None);
        assert!(!signed(&posing.from, posing.signed_bytes(), &posing.sig));
    }

    #[test]
    fn an_authored_entry_sealed_again_by_another_machine_stays_its_authors() {
        let ((_a, pc), (_b, server), (_c, laptop)) = (machine(), machine(), machine());
        let authored = Authored::sign("G-7Q2MXK4D", 7, "{}".into(), &server);
        let to = [pc.public(), server.public(), laptop.public()];

        // Sealed again by pc, for the laptop paired since: still the server's, its signature
        // whole.
        let resealed = authored.seal(&to, &pc).unwrap();
        assert_eq!(resealed.from, pc.public());
        let opened: Authored = serde_json::from_slice(&resealed.open(&laptop).unwrap()).unwrap();
        assert_eq!(opened, authored);
        assert!(signed(&opened.author, opened.signed_bytes(), &opened.sig));

        // A text changed on the way is not its author's.
        let mut changed = authored.clone();
        changed.text = "{\"x\":1}".into();
        assert!(!signed(
            &changed.author,
            changed.signed_bytes(),
            &changed.sig
        ));
    }

    #[test]
    fn a_copy_holding_another_entry_than_its_id_and_time_say_is_refused() {
        let (_a, pc) = machine();
        let authored = Authored::sign("G-AAAAAAAA", 7, "{}".into(), &pc);
        let plain = serde_json::to_vec(&authored).unwrap();
        let to = [pc.public()];

        let renamed = Remembered::seal("G-BBBBBBBB", 7, &plain, &to, &pc).unwrap();
        let later = Remembered::seal("G-AAAAAAAA", 8, &plain, &to, &pc).unwrap();
        let right = Remembered::seal("G-AAAAAAAA", 7, &plain, &to, &pc).unwrap();

        assert!(Authored::opened(&renamed, &pc).unwrap().is_err());
        assert!(Authored::opened(&later, &pc).unwrap().is_err());
        assert_eq!(Authored::opened(&right, &pc).unwrap(), Ok(authored));
    }

    #[test]
    fn only_global_ids_are_kept() {
        for id in ["G-7Q2MXK4D", "type.decision", "type.lesson_2"] {
            assert_eq!(check_memory_id(id), Ok(()), "{id}");
        }
        for id in [
            "M-212",
            "G-7q2mxk4d",
            "G-7Q2MXK4",
            "type.",
            "type.Decision",
            "web#212",
        ] {
            assert!(check_memory_id(id).is_err(), "{id}");
        }
    }

    /// The most a page holds: copies of the most machines a copy can be sealed for, each box the
    /// size a sealed key is, the entry as short as it can be.
    #[test]
    fn the_largest_page_of_entries_fits_the_line_the_hub_sends_it_in() {
        let folder = tempfile::tempdir().unwrap();
        let machines: Vec<MachineKey> = (0..ENTRY_LIMIT / (32 + SEALED_KEY))
            .map(|n| MachineKey::load_or_make(&folder.path().join(n.to_string())).unwrap())
            .collect();
        let to: Vec<PublicKey> = machines.iter().map(MachineKey::public).collect();
        let mut sealed = Remembered::seal("G-7Q2MXK4D", 1, b"", &to, &machines[0]).unwrap();
        while sealed.size() > ENTRY_LIMIT {
            sealed.boxes.pop();
        }
        assert!(sealed.boxes.len() > 90, "{}", sealed.boxes.len());

        let page = crate::ToDevice::Memory {
            epoch: "0".repeat(32),
            since: u64::MAX,
            until: u64::MAX,
            entries: vec![sealed; crate::MEMORY_PAGE],
            removed: Vec::new(),
        };
        let line = serde_json::to_vec(&page).unwrap();

        assert!(line.len() < crate::LINE_LIMIT, "{} bytes", line.len());
    }
}
