//! `flottille remote`: Flottille on the user's other machines (`docs/remote.md`). Here, pairing
//! with the hub (`pair`, with the code `flottille-hub pair` printed on the hub's host), the members
//! (`members`, `rename`, `icon`, `colour`, `remove`), and turning remote on and off. Every link
//! goes through the hub: nothing listens, and no address is given.
//!
//! The device key that signs the user's actions is this command's, never the daemon's: it is
//! made and read here, in the session's keyring (or `remote/device.key` without one), and only
//! what it signed goes to the daemon.

use std::process::ExitCode;

use clap::Subcommand;
use flottille_core::paths::Paths;
use serde_json::{Value, json};

use crate::client::Client;
use crate::keyring::Trouble;
use crate::project_command::in_full;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Subcommand)]
pub enum RemoteAction {
    /// Turn remote on: this machine can join a hub and link to your other machines through it
    On {
        #[arg(long)]
        json: bool,
    },
    /// Turn remote off: the links close, this machine stays paired with its hub
    Off {
        #[arg(long)]
        json: bool,
    },
    /// Pair this machine with the user's hub, with the code `flottille-hub pair` printed on the
    /// hub's host, read on the standard input (asked for on a terminal), never on the command line.
    /// The name, icon and role proposed are this machine's own unless given
    Pair {
        /// This device's name among the user's [default: the host's name]
        #[arg(long)]
        name: Option<String>,
        /// What it may do [default: runner with agents signed in or no screen (a server),
        /// controller otherwise]
        #[arg(long, value_enum)]
        role: Option<RoleArg>,
        /// How it is drawn [default: laptop with a battery, desktop with a screen, server]
        #[arg(long, value_enum)]
        icon: Option<IconArg>,
        /// Its colour [default: one of its key's]
        #[arg(long, value_enum)]
        colour: Option<ColourArg>,
        /// Pair this machine with another hub than the one it is paired with
        #[arg(long)]
        replace: bool,
        #[arg(long)]
        json: bool,
    },
    /// The members of the hub's list, as this machine last checked it
    Members {
        /// The runners instead, with what each offers: its projects and their free slots, its
        /// agents signed in
        #[arg(long)]
        runners: bool,
        /// With --runners: only those that would take a session of this project
        #[arg(long, requires = "runners")]
        project: Option<String>,
        /// With --project: only those where this agent is signed in
        #[arg(long, requires = "project")]
        agent: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Rename a member
    Rename {
        name: String,
        new_name: String,
        #[arg(long)]
        json: bool,
    },
    /// Change how a member is drawn
    Icon {
        name: String,
        #[arg(value_enum)]
        icon: IconArg,
        #[arg(long)]
        json: bool,
    },
    /// Change a member's colour
    Colour {
        name: String,
        #[arg(value_enum)]
        colour: ColourArg,
        #[arg(long)]
        json: bool,
    },
    /// Remove a member: its links are cut everywhere; it comes back only paired again on the hub
    Remove {
        name: String,
        #[arg(long)]
        json: bool,
    },
}

/// What a device paired may do (`docs/remote.md`, "Roles").
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum RoleArg {
    Runner,
    Controller,
    Viewer,
}

impl RoleArg {
    fn role(self) -> flottille_link::Role {
        match self {
            RoleArg::Runner => flottille_link::Role::Runner,
            RoleArg::Controller => flottille_link::Role::Controller,
            RoleArg::Viewer => flottille_link::Role::Viewer,
        }
    }
}

/// How a device is drawn (`docs/remote.md`, "A device's card").
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum IconArg {
    Desktop,
    Laptop,
    Server,
    Phone,
    Tablet,
}

impl IconArg {
    fn icon(self) -> flottille_link::Icon {
        flottille_link::Icon::ALL[self as usize]
    }
}

/// A device's colour.
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum ColourArg {
    Grey,
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Purple,
}

impl ColourArg {
    fn colour(self) -> flottille_link::Colour {
        flottille_link::Colour::ALL[self as usize]
    }
}

pub fn run(paths: &Paths, action: RemoteAction) -> Result<ExitCode> {
    let mut client = Client::connect_or_start(paths)?;
    let mut ask = |method: &str, params: Value| {
        client
            .request(method, params)
            .map_err(|error| Box::<dyn std::error::Error>::from(in_full(paths, &error.to_string())))
    };
    match action {
        RemoteAction::On { json } => {
            let settings = ask("remote.configure", json!({"on": true}))?;
            say_settings(
                &settings,
                "Remote is on: its links go through the hub.",
                json,
            );
            Ok(ExitCode::SUCCESS)
        }
        RemoteAction::Off { json } => {
            let settings = ask("remote.configure", json!({"on": false}))?;
            say_settings(
                &settings,
                "Remote is off: the links are closed, this machine stays paired with its hub.",
                json,
            );
            Ok(ExitCode::SUCCESS)
        }
        RemoteAction::Members {
            runners: true,
            project,
            agent,
            json,
        } => {
            let params = match &project {
                Some(project) => json!({"project": project, "agent": agent}),
                None => json!({}),
            };
            let machines = ask("remote.machines", params)?;
            if json {
                println!("{machines}");
                return Ok(ExitCode::SUCCESS);
            }
            let offered = machines["offered"].as_array();
            let others = machines["machines"].as_array().into_iter().flatten();
            for machine in std::iter::once(&machines["this"]).chain(others) {
                let name = machine["name"].as_str().unwrap_or_default();
                let taken = offered.is_none_or(|offered| offered.iter().any(|n| n == name));
                if machine["role"] == "runner" && taken {
                    println!("{name}  {}", offer_line(machine));
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        RemoteAction::Members { json, .. } => {
            let members = ask("remote.members", json!({}))?;
            if json {
                println!("{members}");
            } else {
                for member in members["members"].as_array().into_iter().flatten() {
                    let name = member["name"].as_str().unwrap_or_default();
                    println!(
                        "{name}  {}  {}  added by {}{}",
                        member["role"].as_str().unwrap_or_default(),
                        member["fingerprint"].as_str().unwrap_or_default(),
                        member["added_by"].as_str().unwrap_or_default(),
                        if members["this"] == name {
                            "  (this machine)"
                        } else {
                            ""
                        }
                    );
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        RemoteAction::Rename {
            name,
            new_name,
            json,
        } => {
            let device = device_key(paths)?;
            let members = ask("remote.members", json!({}))?;
            let key = member_key(&members, &name)?;
            let renamed = signed_after(
                &members,
                flottille_link::Action::Rename {
                    key,
                    name: new_name.clone(),
                },
                &device,
            )?;
            let members = ask("remote.change", json!({"change": renamed}))?;
            if json {
                println!("{members}");
            } else {
                println!("{name} is now {new_name}");
            }
            Ok(ExitCode::SUCCESS)
        }
        RemoteAction::Icon { name, icon, json } => {
            look(paths, &mut ask, &name, Some(icon.icon()), None, json)?;
            Ok(ExitCode::SUCCESS)
        }
        RemoteAction::Colour { name, colour, json } => {
            look(paths, &mut ask, &name, None, Some(colour.colour()), json)?;
            Ok(ExitCode::SUCCESS)
        }
        RemoteAction::Remove { name, json } => {
            let device = device_key(paths)?;
            let members = ask("remote.members", json!({}))?;
            let key = member_key(&members, &name)?;
            let removal = signed_after(&members, flottille_link::Action::Remove { key }, &device)?;
            let members = ask("remote.change", json!({"change": removal}))?;
            if json {
                println!("{members}");
            } else {
                println!(
                    "{name} was removed: its links are cut, and it comes back only paired again on \
                     the hub"
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        RemoteAction::Pair {
            name,
            role,
            icon,
            colour,
            replace,
            json,
        } => {
            let code = read_code("The pair code: ", "no pair code")?;
            // Refused here when it is none, before anything is made.
            flottille_link::PairCode::from_code(&code)?;
            let device = device_key_to_pair(paths)?;
            let machines = ask("remote.machines", json!({}))?;
            let proposed = &machines["proposed"];
            let machine: flottille_link::PublicKey =
                serde_json::from_value(machines["this"]["key"].clone())?;
            let given = role.is_some();
            let card = flottille_link::Proposed {
                key: device.public(),
                name: match name {
                    Some(name) => name,
                    None => proposed["name"]
                        .as_str()
                        .ok_or("the host has no name: give one with --name")?
                        .to_owned(),
                },
                role: match role {
                    Some(role) => role.role(),
                    None => serde_json::from_value(proposed["role"].clone())
                        .unwrap_or(flottille_link::Role::Controller),
                },
                icon: match icon {
                    Some(icon) => icon.icon(),
                    None => serde_json::from_value(proposed["icon"].clone())
                        .unwrap_or(flottille_link::Icon::Desktop),
                },
                colour: colour.map_or_else(
                    || flottille_link::Colour::of(&device.public()),
                    ColourArg::colour,
                ),
            };
            // Said before the hub is asked, on stderr so that `--json` stays one document: there
            // is no confirmation to change it on, so `--role` is how.
            eprintln!(
                "pairing as a {}{}",
                json!(card.role).as_str().unwrap_or_default(),
                if given {
                    ""
                } else {
                    " (what this machine proposes; --role chooses another)"
                }
            );
            let paired = ask(
                "remote.pair",
                json!({"code": code.as_str(), "proposed": card, "replace": replace}),
            )?;
            let head: flottille_link::ChangeHash = serde_json::from_value(paired["head"].clone())?;
            // Claimed by the machine's daemon, which holds its key.
            let declared = flottille_link::Change::sign(
                head,
                flottille_link::Action::Machine {
                    key: device.public(),
                    machine,
                },
                &device,
            );
            let pinned = ask("remote.declare", json!({"change": declared}))?;
            if json {
                println!("{}", json!({"paired": paired, "pinned": pinned}));
            } else {
                println!(
                    "{} is paired with the hub at {} as a {}",
                    paired["name"].as_str().unwrap_or_default(),
                    pinned["url"].as_str().unwrap_or_default(),
                    paired["role"].as_str().unwrap_or_default(),
                );
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// A member's icon or colour changed, the other kept, signed with this device's key.
fn look(
    paths: &Paths,
    ask: &mut impl FnMut(&str, Value) -> Result<Value>,
    name: &str,
    icon: Option<flottille_link::Icon>,
    colour: Option<flottille_link::Colour>,
    json: bool,
) -> Result<()> {
    let device = device_key(paths)?;
    let members = ask("remote.members", json!({}))?;
    let key = member_key(&members, name)?;
    let entry = members["members"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|member| member["name"] == name)
        .cloned()
        .unwrap_or_default();
    let icon = icon
        .or_else(|| serde_json::from_value(entry["icon"].clone()).ok())
        .unwrap_or(flottille_link::Icon::Desktop);
    let colour = colour
        .or_else(|| serde_json::from_value(entry["colour"].clone()).ok())
        .unwrap_or_else(|| flottille_link::Colour::of(&key));
    let change = signed_after(
        &members,
        flottille_link::Action::Look { key, icon, colour },
        &device,
    )?;
    let members = ask("remote.change", json!({"change": change}))?;
    if json {
        println!("{members}");
    } else {
        println!("{name} is drawn as a {} {}", colour.word(), icon.word());
    }
    Ok(())
}

/// What a runner offers, as `remote members --runners` says it: `app (3 free), site (none
/// free)  agents: claude`; `offers nothing it said` for one whose offer did not come.
fn offer_line(machine: &Value) -> String {
    let offers = &machine["offers"];
    if offers.is_null() {
        return format!(
            "{}  offers nothing it said",
            machine["state"].as_str().unwrap_or("this machine")
        );
    }
    let projects: Vec<String> = offers["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|project| {
            let name = project["name"].as_str().unwrap_or_default();
            match project["slots"].as_u64().unwrap_or(0) {
                0 => format!("{name} (none free)"),
                slots => format!("{name} ({slots} free)"),
            }
        })
        .collect();
    let agents: Vec<&str> = offers["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let or_none = |list: String| {
        if list.is_empty() {
            "none".to_owned()
        } else {
            list
        }
    };
    format!(
        "projects: {}  agents: {}",
        or_none(projects.join(", ")),
        or_none(agents.join(", "))
    )
}

/// What `remote.configure` answered, as `--json` prints it or in words: what was done.
fn say_settings(settings: &Value, done: &str, json: bool) {
    if json {
        println!("{settings}");
    } else {
        println!("{done}");
    }
}

/// The key of the member named `name` in `remote.members`' answer.
fn member_key(members: &Value, name: &str) -> Result<flottille_link::PublicKey> {
    let found = members["members"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|member| member["name"] == name)
        .ok_or_else(|| format!("{name} is not a member: flottille remote members lists them"))?;
    Ok(serde_json::from_value(found["key"].clone())?)
}

/// `action`, signed with `device` after the head of the list `remote.members` answered.
fn signed_after(
    members: &Value,
    action: flottille_link::Action,
    device: &flottille_link::DeviceKey,
) -> Result<flottille_link::Change> {
    let head: flottille_link::ChangeHash = serde_json::from_value(members["head"].clone())?;
    Ok(flottille_link::Change::sign(head, action, device))
}

/// A pair code, from the standard input: asked for when it is a terminal. Never an argument, which
/// other users of the machine and the shell's history would see.
fn read_code(prompt: &str, none: &str) -> Result<zeroize::Zeroizing<String>> {
    use std::io::{BufRead, IsTerminal, Write};
    if std::io::stdin().is_terminal() {
        eprint!("{prompt}");
        std::io::stderr().flush()?;
    }
    let mut code = zeroize::Zeroizing::new(String::new());
    std::io::stdin().lock().read_line(&mut code)?;
    let trimmed = zeroize::Zeroizing::new(code.trim().to_owned());
    if trimmed.is_empty() {
        return Err(format!("{none} was given: type it, or give it on the standard input").into());
    }
    Ok(trimmed)
}

/// The device key of this user session's clients, a member's: in the session's keyring, or, with
/// none, `remote/device.key`. A pairing makes it.
pub(crate) fn device_key(paths: &Paths) -> Result<flottille_link::DeviceKey> {
    kept_device_key(paths)?.ok_or_else(|| {
        "this device holds no key of a member: flottille remote pair, with the code flottille-hub \
         pair prints on the hub's host"
            .into()
    })
}

fn kept_device_key(paths: &Paths) -> Result<Option<flottille_link::DeviceKey>> {
    with_keyring(paths, |keyring, folder| {
        flottille_link::DeviceKey::load(keyring, folder)
    })
}

/// The device key a pairing is made with: the one kept, made once (`docs/remote.md`, "Identity and
/// keys"); one a setup or a join of before pair mode left pending, kept now; or a new one, kept at
/// once. A device paired again with its key finds its card on the hub.
fn device_key_to_pair(paths: &Paths) -> Result<flottille_link::DeviceKey> {
    if let Some(key) = kept_device_key(paths)? {
        return Ok(key);
    }
    let pending = with_keyring(paths, |keyring, folder| {
        flottille_link::DeviceKey::load_pending(keyring, folder)
    })?;
    let key = match pending {
        Some(pending) => pending,
        None => {
            let key = flottille_link::DeviceKey::make()?;
            let public = key.public();
            let pending = with_keyring(paths, |keyring, folder| key.keep_pending(keyring, folder))?;
            if pending.public() != public {
                return Err(ANOTHER_CLIENT.into());
            }
            pending
        }
    };
    keep_new(paths, key)
}

const ANOTHER_CLIENT: &str = "another client kept a device key at the same moment: run flottille \
                              remote members to see which one is a member";

/// `act` on the keyring of this session's clients, and the key folder.
fn with_keyring<T>(
    paths: &Paths,
    act: impl FnOnce(
        &ClientKeyring,
        &std::path::Path,
    ) -> std::result::Result<T, flottille_link::KeyError>,
) -> Result<T> {
    let keyring = if crate::vault::memory_chosen(paths) {
        ClientKeyring::None(NoKeyring)
    } else {
        ClientKeyring::Session(SessionKeyring)
    };
    Ok(act(&keyring, &crate::remote::folder(paths))?)
}

/// The device key of this session's clients as the window holds it: the same keyring and folder
/// as the commands', which the window signs with.
pub(crate) fn window_device(paths: &Paths) -> flottille_window::device::Device {
    let keyring: std::sync::Arc<dyn flottille_link::Keyring + Send + Sync> =
        if crate::vault::memory_chosen(paths) {
            std::sync::Arc::new(ClientKeyring::None(NoKeyring))
        } else {
            std::sync::Arc::new(ClientKeyring::Session(SessionKeyring))
        };
    flottille_window::device::Device::new(keyring, crate::remote::folder(paths))
}

/// The keyring of this session's clients: none in a test build whose configuration keeps the
/// daemon's secrets in its memory.
enum ClientKeyring {
    None(NoKeyring),
    Session(SessionKeyring),
}

impl flottille_link::Keyring for ClientKeyring {
    fn read(
        &self,
        attributes: &[(&str, &str)],
    ) -> std::result::Result<Option<zeroize::Zeroizing<Vec<u8>>>, flottille_link::KeyringError>
    {
        match self {
            ClientKeyring::None(keyring) => keyring.read(attributes),
            ClientKeyring::Session(keyring) => keyring.read(attributes),
        }
    }

    fn store(
        &self,
        label: &str,
        attributes: &[(&str, &str)],
        secret: &[u8],
    ) -> std::result::Result<(), flottille_link::KeyringError> {
        match self {
            ClientKeyring::None(keyring) => keyring.store(label, attributes, secret),
            ClientKeyring::Session(keyring) => keyring.store(label, attributes, secret),
        }
    }

    fn delete(
        &self,
        attributes: &[(&str, &str)],
    ) -> std::result::Result<(), flottille_link::KeyringError> {
        match self {
            ClientKeyring::None(keyring) => keyring.delete(attributes),
            ClientKeyring::Session(keyring) => keyring.delete(attributes),
        }
    }
}

/// Keeps `key`, the pending key of a pairing.
fn keep_new(paths: &Paths, key: flottille_link::DeviceKey) -> Result<flottille_link::DeviceKey> {
    let public = key.public();
    let kept = with_keyring(paths, |keyring, folder| key.promote(keyring, folder))?;
    if kept.public() != public {
        return Err(ANOTHER_CLIENT.into());
    }
    Ok(kept)
}

/// No keyring: a test build whose configuration keeps the daemon's secrets in its memory.
struct NoKeyring;

impl flottille_link::Keyring for NoKeyring {
    fn read(
        &self,
        _attributes: &[(&str, &str)],
    ) -> std::result::Result<Option<zeroize::Zeroizing<Vec<u8>>>, flottille_link::KeyringError>
    {
        Err(flottille_link::KeyringError::Absent)
    }

    fn store(
        &self,
        _label: &str,
        _attributes: &[(&str, &str)],
        _secret: &[u8],
    ) -> std::result::Result<(), flottille_link::KeyringError> {
        Err(flottille_link::KeyringError::Absent)
    }

    fn delete(
        &self,
        _attributes: &[(&str, &str)],
    ) -> std::result::Result<(), flottille_link::KeyringError> {
        Err(flottille_link::KeyringError::Absent)
    }
}

/// The Secret Service of the session; absent when there is none to reach (a headless server).
struct SessionKeyring;

impl SessionKeyring {
    fn with<T>(
        &self,
        act: impl AsyncFnOnce(
            crate::keyring::Open,
        ) -> std::result::Result<T, flottille_link::KeyringError>,
    ) -> std::result::Result<T, flottille_link::KeyringError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| flottille_link::KeyringError::Failed(error.to_string()))?;
        runtime.block_on(async {
            let keyring = crate::keyring::Open::reached()
                .await
                .map_err(|why| match why {
                    Trouble::Absent => flottille_link::KeyringError::Absent,
                    why => failed(why),
                })?;
            act(keyring).await
        })
    }
}

impl flottille_link::Keyring for SessionKeyring {
    fn read(
        &self,
        attributes: &[(&str, &str)],
    ) -> std::result::Result<Option<zeroize::Zeroizing<Vec<u8>>>, flottille_link::KeyringError>
    {
        self.with(async |keyring| keyring.read_alone(attributes).await.map_err(failed))
    }

    fn store(
        &self,
        label: &str,
        attributes: &[(&str, &str)],
        secret: &[u8],
    ) -> std::result::Result<(), flottille_link::KeyringError> {
        let secret = crate::keyring::Secret::Bytes(secret);
        self.with(async |keyring| {
            let stored = keyring.store(label, attributes, secret, false).await;
            stored.map_err(failed)
        })
    }

    fn delete(
        &self,
        attributes: &[(&str, &str)],
    ) -> std::result::Result<(), flottille_link::KeyringError> {
        self.with(async |keyring| keyring.delete(attributes).await.map_err(failed))
    }
}

/// A failure of a keyring that is there, said: the device key is not made in a file instead, a
/// second identity for a passing failure would be worse than a refusal.
fn failed(why: Trouble) -> flottille_link::KeyringError {
    match why {
        // Two clients kept one at the same moment: which is the member's cannot be told.
        Trouble::Several(items) => flottille_link::KeyringError::Several(items),
        Trouble::Withheld => flottille_link::KeyringError::Failed(WITHHELD.to_owned()),
        why => flottille_link::KeyringError::Failed(crate::vault::said(why)),
    }
}

/// What a device key that another build of Flottille's saved says: it is no entry of the vault, and
/// this device is known by it.
const WITHHELD: &str = "the Keychain keeps this device's key from this build of Flottille, since \
                        another one saved it: in Keychain Access, open the item Flottille: device, \
                        and allow this program under Access Control; or delete that item, and pair \
                        this device again (flottille remote pair)";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_key_kept_from_this_build_says_what_to_do_with_it_and_not_with_a_vault_entry() {
        let flottille_link::KeyringError::Failed(said) = failed(Trouble::Withheld) else {
            panic!("a failure that is said");
        };
        assert!(said.contains("remote pair"), "{said}");
        assert!(!said.contains("remove the entry"), "{said}");
        assert_ne!(said, crate::vault::said(Trouble::Withheld));
        // Two keys are said as two, whatever else is wrong with them.
        assert!(matches!(
            failed(Trouble::Several(2)),
            flottille_link::KeyringError::Several(2)
        ));
    }
}
