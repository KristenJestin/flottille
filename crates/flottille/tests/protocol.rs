//! The protocol's version and its catalogue of methods (`docs/protocol.md`), against the real
//! binary.

use crate::common;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use common::User;
use flottille_protocol::{METHODS, PROTOCOL, class};
use serde_json::json;

#[test]
fn daemon_status_says_the_protocol_version() {
    let user = User::new();

    assert_eq!(user.status()["protocol"], PROTOCOL);
}

/// The other way, a method answered and not catalogued, is the next test's.
#[test]
fn every_method_of_the_catalogue_is_answered() {
    // The `test.*` methods are answered only with their variables; the providers stand on the
    // fake agent, so that listing them runs no program of the machine's.
    let user = User::with_fake_providers()
        .with_env("FLOTTILLE_TEST_HOLD", "1")
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
        .with_env("FLOTTILLE_TEST_TRAVEL", "1");

    // `daemon.stop` last: it ends the daemon the others ask.
    let mut methods: Vec<&str> = METHODS.iter().map(|(name, _)| *name).collect();
    methods.sort_by_key(|name| *name == "daemon.stop");
    let unknown: Vec<&str> = methods
        .into_iter()
        .filter(|method| {
            matches!(
                user.call(method, json!({})),
                Err((code, _)) if code == "unknown-method"
            )
        })
        .collect();

    assert!(unknown.is_empty(), "answered unknown: {unknown:?}");
}

/// `git worktree prune` makes git forget every worktree whose folder it cannot see, those of a disk
/// that is away with it (#2389): Flottille forgets the one it removes (`git::held::forget_copy`).
#[test]
fn no_source_prunes_the_worktrees() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut folders: Vec<_> = fs::read_dir(crates)
        .unwrap()
        .map(|entry| entry.unwrap().path().join("src"))
        .filter(|sources| sources.is_dir())
        .collect();
    let mut pruning = Vec::new();
    let mut read = 0;
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|kind| kind == "rs") {
                read += 1;
                let mut text = fs::read_to_string(&path).unwrap();
                text.retain(|letter| !letter.is_whitespace());
                if text.contains("\"worktree\",\"prune\"") {
                    pruning.push(path);
                }
            }
        }
    }
    assert!(read > 100, "the sources are read: {read}");
    assert!(pruning.is_empty(), "{pruning:?}");
}

/// Literals written as a method or an event is, that are neither, nor in `docs/events.md`.
const BESIDES: &[&str] = &[
    // Files: the daemon's sessions, and their next version before it takes their place.
    "daemon.sessions",
    "sessions.next",
    // An event, said in `docs/protocol.md` ("Rules").
    "rules.changed",
    // Another, said in the same place.
    "about.changed",
    // The values of all machines, by their names (`docs/remote.md`, "Settings for all
    // machines").
    "about.name",
    "about.pronouns",
    "about.notes",
    "sessions.end_inactive_days",
    "sessions.resume_at_reset",
    "sessions.remind_unanswered_minutes",
    "review.spec_model",
    "review.bugs_model",
    "review.standards_model",
    "review.security_model",
    "review.verifier_model",
    // And the guidance and the rest (#1525).
    "judge.guidance",
    "compaction.guidance",
    "review.guidance",
    "review.passes",
    "tool_results.limit",
    "tool_results.unchanged",
    "tool_results.outline",
    "tool_results.filters",
    "appearance.shade",
    "autosubscriptions.created_pull",
    "autosubscriptions.branch_pull",
    "autosubscriptions.ticket",
    // What a page's script reads, in a test of the live view.
    "document.cookie",
    // The agents' own settings file, beside the `settings.` methods.
    "settings.json",
    // A git setting a push the gate let through keeps of the repository's (`push_folder`).
    "remote.pushdefault",
];

/// An event the daemon emits is written in its sources as a literal `<family>.<what>`: every such
/// literal of a family of events is in `docs/events.md`, or is a method. An event emitted that no
/// document names fails here, and one that a document names is in the window's table of what each
/// event has it read again (`window_refresh`).
#[test]
fn every_event_the_sources_name_is_in_the_contract() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let docs = fs::read_to_string(crates.join("../docs/events.md")).unwrap();
    let events: HashSet<&str> = docs
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|name| {
            name.split_once('.')
                .is_some_and(|(family, what)| is_word(family) && is_word(what))
        })
        .collect();
    let files = [
        "md", "toml", "log", "pdf", "sock", "rs", "token", "why", "sh",
    ];
    let mut families: HashSet<String> = events
        .iter()
        .filter(|name| class(name).is_none())
        .filter_map(|name| name.split_once('.'))
        // `tools.md` is no event of a family.
        .filter(|(_, what)| !files.contains(what))
        .map(|(family, _)| family.to_owned())
        .collect();
    // What the daemon keeps on disk, and a variable of a workspace's setup.
    let besides = [
        "daemon.finishing",
        "daemon.lock",
        "daemon.starting",
        "daemon.updating",
        "workspace.path",
        // An event of a version before, which a store may still hold.
        "agent.requested",
    ];
    let mut sources = Vec::new();
    for folder in ["flottille/src", "flottille-core/src"] {
        rust_files(&crates.join(folder), &mut sources);
    }
    // And the family of each one emitted, were no event of it documented.
    for path in &sources {
        let text = fs::read_to_string(path).unwrap();
        let text: String = text.split_whitespace().collect();
        for emitted in ["emit(\"", "emit(daemon,\"", "emit(&daemon,\""] {
            let names = after(&text, emitted).into_iter();
            families.extend(names.filter_map(|name| Some(name.split_once('.')?.0.to_owned())));
        }
    }
    let mut unsaid = Vec::new();
    for path in &sources {
        let source = fs::read_to_string(path).unwrap();
        for literal in quoted(&source) {
            let Some((family, what)) = literal.split_once('.') else {
                continue;
            };
            if families.contains(family)
                && is_word(what)
                && class(literal).is_none()
                && !events.contains(literal)
                && !BESIDES.contains(&literal)
                && !besides.contains(&literal)
                && !files.contains(&what)
            {
                unsaid.push(format!("{literal} ({})", path.display()));
            }
        }
    }
    assert!(unsaid.is_empty(), "not in docs/events.md: {unsaid:?}");
}

/// A method the daemon routes, the window or the command line sends, or an extension's `call`
/// answers is written in the sources as a literal `<family>.<verb>`: every such literal is
/// catalogued or an event (`docs/events.md`), so that a method added without the catalogue fails
/// here, not at run time with `unknown-method`. The extensions' actions and guidance are their
/// data's (the unit test of `extensions`).
#[test]
fn every_method_the_sources_name_is_catalogued() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let events = fs::read_to_string(crates.join("../docs/events.md")).unwrap();
    // The names of the events are in the headings, one or several per heading.
    let events: HashSet<&str> = events
        .lines()
        .filter(|line| line.starts_with('#'))
        .flat_map(|line| line.split('`').skip(1).step_by(2))
        .collect();
    let daemon = fs::read_to_string(crates.join("flottille/src/daemon.rs")).unwrap();
    // The catalogue's families, and each one `daemon.rs` routes, by a prefix (`"agent."`) or a
    // method (`"daemon.status"`): a family left wholly out of the catalogue is still read.
    let mut families: HashSet<String> = METHODS
        .iter()
        .map(|(name, _)| name.split_once('.').unwrap().0.to_owned())
        .collect();
    families.extend(
        quoted(&daemon)
            .filter_map(|literal| literal.split_once('.'))
            .filter(|(family, verb)| is_word(family) && (verb.is_empty() || is_word(verb)))
            .map(|(family, _)| family.to_owned()),
    );
    // `remote.git` is a bare repository's folder, beside the `remote.` methods; `update.rs` a
    // source file, beside the `update.` ones; `vault.token` and `vault.why` a login's files
    // beside its `vault.sock`, beside the `vault.` methods.
    let files = [
        "md", "toml", "log", "pdf", "sock", "git", "rs", "token", "why",
    ];

    let mut sources = Vec::new();
    for folder in [
        "flottille/src",
        "flottille-client/src",
        "flottille-window/src",
    ] {
        rust_files(&crates.join(folder), &mut sources);
    }
    let mut unknown = Vec::new();
    for path in &sources {
        let source = fs::read_to_string(path).unwrap();
        for literal in quoted(&source) {
            let Some((family, verb)) = literal.split_once('.') else {
                continue;
            };
            if families.contains(family)
                && is_word(verb)
                && class(literal).is_none()
                && !events.contains(literal)
                && !BESIDES.contains(&literal)
                && !files.contains(&verb)
            {
                unknown.push(format!("{literal} ({})", path.display()));
            }
        }
    }

    // `skill import` and `command import` ask `<kind>.<verb>`, built at run time: the kinds are
    // the callers', the verbs `import_command`'s.
    let compact = |path: &Path| -> String {
        let text = fs::read_to_string(path).unwrap();
        text.split_whitespace().collect()
    };
    let kinds: Vec<String> = sources
        .iter()
        .flat_map(|path| after(&compact(path), "import_command::run(&mutclient,\""))
        .collect();
    let verbs = after(
        &compact(&crates.join("flottille/src/import_command.rs")),
        "ask(\"",
    );
    assert!(
        !kinds.is_empty() && !verbs.is_empty(),
        "{kinds:?} {verbs:?}"
    );
    for kind in &kinds {
        for verb in &verbs {
            let method = format!("{kind}.{verb}");
            if class(&method).is_none() {
                unknown.push(format!("{method} (import_command.rs)"));
            }
        }
    }

    assert!(unknown.is_empty(), "not catalogued: {unknown:?}");
}

/// `docs/protocol.md` says each method's class beside it, in the table of "The classes": the
/// same methods and the same classes as the catalogue, and every method a heading of the
/// reference names is in it, so that a method documented and not catalogued fails here. The
/// `test.*` methods are the tests' own, not the reference's.
#[test]
fn every_method_has_a_class() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let reference = fs::read_to_string(crates.join("../docs/protocol.md")).unwrap();
    let mut table = Vec::new();
    let mut inside = false;
    for line in reference.lines() {
        if line.starts_with('#') {
            inside = line == "### The classes";
            continue;
        }
        if !inside || !line.starts_with("| `") {
            continue;
        }
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        let name = cells[1].trim_matches('`').to_owned();
        table.push((name, cells[2].to_owned()));
    }
    let catalogue: Vec<(String, String)> = METHODS
        .iter()
        .filter(|(name, _)| !name.starts_with("test."))
        .map(|(name, class)| ((*name).to_owned(), format!("{class:?}").to_lowercase()))
        .collect();
    let missing: Vec<&(String, String)> = catalogue
        .iter()
        .filter(|method| !table.contains(method))
        .collect();
    let extra: Vec<&(String, String)> = table
        .iter()
        .filter(|method| !catalogue.contains(method))
        .collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "not said, or not as the catalogue: {missing:?}; said and not catalogued so: {extra:?}"
    );
    let unclassed: Vec<&str> = reference
        .lines()
        .filter(|line| line.starts_with('#'))
        .flat_map(|line| line.split('`').skip(1).step_by(2))
        .filter(|name| {
            name.split_once('.')
                .is_some_and(|(family, verb)| family != "test" && is_word(family) && is_word(verb))
        })
        .filter(|name| !table.iter().any(|(said, _)| said == name))
        .collect();
    assert!(
        unclassed.is_empty(),
        "headings with no class: {unclassed:?}"
    );
}

/// Each text between two quotes of `source`, a literal or not: one that reads `family.verb` can
/// only be a literal.
fn quoted(source: &str) -> impl Iterator<Item = &str> {
    source.split('"')
}

fn is_word(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// Each text written between `opening` and the next quote in `text`.
fn after(text: &str, opening: &str) -> Vec<String> {
    text.split(opening)
        .skip(1)
        .filter_map(|rest| rest.split_once('"'))
        .map(|(word, _)| word.to_owned())
        .collect()
}

fn rust_files(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}
