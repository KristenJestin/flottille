//! How agents are told to work (`docs/projects.md`, "Rules"): a default text that ships with
//! Flottille, the user's own for all projects (`rules.md` in Flottille's configuration folder) and
//! one per project (the `rules` key of the project's file), the project's replacing the others.
//! What the gate enforces is not here: it is fixed (`roles/base.md`).
//!
//! The bots have a text of their own (`bot-rules.md`), in place of the one for every project, which
//! stays the sessions'. While the user wrote none, a bot follows the sessions' as it always did.
//!
//! The text is read when an agent is created and frozen in its instructions, so a change reaches
//! the agents created after it.

use flottille_core::paths::Paths;
use flottille_core::project::Project;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::projects::{self, Failure};

/// Held while a text is added to the rules: two additions never lose one another.
static ADDING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The text agents work by until the user writes another.
pub const DEFAULT: &str = include_str!("../roles/rules.md");

/// The longest rules, in characters: they ride in every session's instructions.
pub const LIMIT: usize = 8_000;

/// The name of the rules for every project as a value of all machines (`crate::all_settings`).
pub const SHARED: &str = "rules";

/// Where the global rules come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Default,
    Global,
    /// The rules of all machines, while this machine has none of its own (`docs/remote.md`,
    /// "Settings for all machines").
    All,
    /// The user's own for their bots.
    Bots,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Source::Default => "default",
            Source::Global => "global",
            Source::All => "all",
            Source::Bots => "bots",
        }
    }
}

/// The rules an agent of a project works by: the global ones, then the project's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// The user's rules for all projects, else the default: what every project shares. Empty
    /// when the project has `rules_alone`.
    pub shared: String,
    /// Where `shared` comes from (also when the project leaves it out).
    pub source: Source,
    /// The project's own rules, without the part that repeats `shared`.
    pub own: String,
    /// The project gets its own rules alone.
    pub alone: bool,
    /// The project's text starts with the global one, which is left out of `own`.
    pub repeats: bool,
}

/// Why a text was cut to the limit, for each of the two.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cuts {
    pub global: Option<String>,
    pub own: Option<String>,
}

/// The user's rules for all projects; none while the file is absent.
pub fn global(paths: &Paths) -> Result<Option<String>, Failure> {
    written(&paths.rules())
}

fn written(file: &std::path::Path) -> Result<Option<String>, Failure> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Failure::new(
            "unavailable",
            format!("{}: {error}", file.display()),
        )),
    }
}

/// What the user added to the rules for every project from the memory (`rules-added.md`); empty
/// while there is none. A file that cannot be read adds nothing, said in the daemon's log.
pub fn added(paths: &Paths) -> String {
    match std::fs::read_to_string(paths.rules_added()) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            eprintln!(
                "flottille daemon: rules: {}: {error}",
                paths.rules_added().display()
            );
            String::new()
        }
    }
}

/// `text` after `before`, a blank line between, neither trimmed of its own words.
fn joined(before: &str, text: &str) -> String {
    match (before.trim().is_empty(), text.trim().is_empty()) {
        (_, true) => before.to_owned(),
        (true, false) => text.trim().to_owned(),
        (false, false) => format!("{}\n\n{}", before.trim_end(), text.trim()),
    }
}

/// The rules of a project's agents: the user's, else the default, then its own. A file that
/// cannot be read is the default, said in the daemon's log: no agent is kept from starting. Rules
/// edited by hand beyond the limit are cut to it, which the daemon's log says.
pub fn effective(paths: &Paths, project: &Project) -> Rules {
    let (rules, cuts) = resolved(paths, project);
    for cut in [cuts.global, cuts.own].into_iter().flatten() {
        eprintln!("flottille daemon: rules: {cut}");
    }
    rules
}

/// The rules a bot works by in `place`, its own folder: the user's for their bots, else those of the
/// sessions.
pub fn of_bots(paths: &Paths, place: &Project) -> Rules {
    match written(&paths.bot_rules()) {
        Ok(None) => effective(paths, place),
        Ok(Some(text)) => {
            let (shared, cut) = limited(&text, "the rules of your bots");
            if let Some(cut) = cut {
                eprintln!("flottille daemon: rules: {cut}");
            }
            Rules {
                shared,
                source: Source::Bots,
                ..Rules::default()
            }
        }
        Err(failure) => {
            eprintln!("flottille daemon: rules: {}", failure.message);
            effective(paths, place)
        }
    }
}

/// `effective`, with why each text was cut when it was.
pub fn resolved(paths: &Paths, project: &Project) -> (Rules, Cuts) {
    let (global, source, global_cut) = users(paths);
    let (stored, own_cut) = own(project);
    let alone = project.rules_alone;
    let rest = if alone {
        None
    } else {
        without(&global, &stored)
    };
    let repeats = rest.is_some();
    // What was added from the memory comes after the text it adds to, whatever that text is: the
    // user's, all machines', or Flottille's default.
    let global = joined(&global, &added(paths));
    let rest = rest.map(|rest| joined(&rest, project.rules_added.as_deref().unwrap_or_default()));
    let stored = joined(&stored, project.rules_added.as_deref().unwrap_or_default());
    let rules = Rules {
        shared: if alone { String::new() } else { global },
        source,
        own: rest.unwrap_or(stored),
        alone,
        repeats,
    };
    (
        rules,
        Cuts {
            global: global_cut,
            own: own_cut,
        },
    )
}

/// The project's own rules as stored, cut to the limit; empty when it has none.
pub fn own(project: &Project) -> (String, Option<String>) {
    match &project.rules {
        Some(text) => limited(
            text,
            &format!(
                "the rules of project {} (the rules key of its file)",
                project.name
            ),
        ),
        None => (String::new(), None),
    }
}

/// What the project's text adds to the global one when it starts with it (a copy made by hand,
/// as the doc once advised); none when it does not. Line endings and trailing spaces do not
/// count: a copy made on another system or in another editor still matches.
fn without(global: &str, own: &str) -> Option<String> {
    let global = plain(global);
    let global = global.trim();
    let own = plain(own);
    let rest = own.trim_start().strip_prefix(global)?;
    (!global.is_empty() && rest.chars().next().is_none_or(char::is_whitespace))
        .then(|| rest.trim().to_owned())
}

/// A text with LF line endings and no trailing spaces on its lines, to compare copies.
fn plain(text: &str) -> String {
    text.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The rules a project without its own follows: the user's on this machine, else all machines',
/// else the default.
fn users(paths: &Paths) -> (String, Source, Option<String>) {
    match global(paths) {
        Ok(Some(text)) => {
            let (text, cut) = limited(
                &text,
                &format!("your rules for all projects ({})", paths.rules().display()),
            );
            (text, Source::Global, cut)
        }
        Ok(None) => match crate::all_settings::text(paths, SHARED) {
            Some(text) => {
                let (text, cut) = limited(&text, "the rules of all machines");
                (text, Source::All, cut)
            }
            None => (DEFAULT.to_owned(), Source::Default, None),
        },
        Err(failure) => {
            eprintln!("flottille daemon: rules: {}", failure.message);
            (DEFAULT.to_owned(), Source::Default, None)
        }
    }
}

/// The rules as stored, cut to the limit when a hand edit went past it: `rules.set` refuses such
/// a text, a file edited by hand does not go through it.
fn limited(text: &str, whose: &str) -> (String, Option<String>) {
    let count = text.chars().count();
    if count <= LIMIT {
        return (text.to_owned(), None);
    }
    let cut = format!(
        "{whose} are {count} characters long and may hold {LIMIT}: agents get the first {LIMIT} \
         only, since the rules ride in every agent's instructions; shorten them"
    );
    (text.chars().take(LIMIT).collect(), Some(cut))
}

/// What is wrong with a text offered as rules.
pub fn check(text: &str) -> Result<(), String> {
    let count = text.chars().count();
    if count > LIMIT {
        return Err(format!(
            "the rules are {count} characters long and may hold {LIMIT}: they ride in every \
             session's instructions, so keep what matters"
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Which {
    project: Option<String>,
    /// The rules of the bots, which no project has.
    #[serde(default)]
    bots: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Append {
    project: Option<String>,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    project: Option<String>,
    /// The rules of the bots: `text` alone goes with it.
    #[serde(default)]
    bots: bool,
    /// Left out on a project: its text is kept.
    text: Option<String>,
    /// What was added from the memory, as the user edited it; empty removes it. Left out: kept.
    added: Option<String>,
    /// Whether the project gets its own rules alone; left out: unchanged.
    alone: Option<bool>,
}

/// Answers a `rules.*` request: `rules.show`, `rules.set`, `rules.reset`, for the user's rules
/// (no `project`) or one project's.
pub fn call(daemon: &Daemon, method: &str, params: Value) -> Result<Value, Failure> {
    match method {
        "rules.show" => {
            let Which { project, bots } = serde_json::from_value(params)?;
            if bots {
                return of_bots_alone(project.is_none(), || show_bots(daemon));
            }
            show(daemon, project.as_deref())
        }
        "rules.append" => {
            let Append { project, text } = serde_json::from_value(params)?;
            append(daemon, project.as_deref(), &text)?;
            show(daemon, project.as_deref())
        }
        "rules.set" => {
            let Set {
                project,
                bots,
                text,
                added,
                alone,
            } = serde_json::from_value(params)?;
            if bots {
                let alone = project.is_none() && added.is_none() && alone.is_none();
                return of_bots_alone(alone, || {
                    let text = text.ok_or_else(|| Failure::refused("rules.set needs text"))?;
                    check(&text).map_err(Failure::refused)?;
                    write(daemon, &daemon.paths.bot_rules(), &text)?;
                    show_bots(daemon)
                });
            }
            if let Some(added) = added {
                set_added(daemon, project.as_deref(), &added)?;
                if text.is_none() && alone.is_none() {
                    return show(daemon, project.as_deref());
                }
            }
            if let Some(text) = &text {
                check(text).map_err(Failure::refused)?;
            }
            match (&project, text) {
                (Some(name), text) => {
                    if text.is_none() && alone.is_none() {
                        return Err(Failure::refused("rules.set needs text or alone"));
                    }
                    set_project(daemon, name, text.as_deref(), alone)?;
                }
                (None, Some(text)) => {
                    if alone.is_some() {
                        return Err(Failure::refused(
                            "alone is a project's: the rules for all projects have no such switch",
                        ));
                    }
                    write(daemon, &daemon.paths.rules(), &text)?;
                }
                (None, None) => return Err(Failure::refused("rules.set needs text")),
            }
            show(daemon, project.as_deref())
        }
        "rules.reset" => {
            let Which { project, bots } = serde_json::from_value(params)?;
            if bots {
                return of_bots_alone(project.is_none(), || {
                    remove(daemon, &daemon.paths.bot_rules())?;
                    show_bots(daemon)
                });
            }
            match &project {
                Some(name) => {
                    reset_project(daemon, name)?;
                }
                None => remove(daemon, &daemon.paths.rules())?,
            }
            show(daemon, project.as_deref())
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// What `answer` says of the bots' rules, when nothing else was named with them (`alone`).
fn of_bots_alone(
    alone: bool,
    answer: impl FnOnce() -> Result<Value, Failure>,
) -> Result<Value, Failure> {
    match alone {
        true => answer(),
        false => Err(Failure::refused(
            "the rules of the bots are one text: no project, no addition, no switch",
        )),
    }
}

/// Writes one of the user's own texts, and says it changed.
fn write(daemon: &Daemon, file: &std::path::Path, text: &str) -> Result<(), Failure> {
    std::fs::create_dir_all(&daemon.paths.config)
        .and_then(|()| crate::providers::write_in_place(file, text))
        .map_err(|e| Failure::new("unavailable", format!("{}: {e}", file.display())))?;
    announce(daemon, None)
}

/// Removes one, and says it changed: what stands under it holds again.
fn remove(daemon: &Daemon, file: &std::path::Path) -> Result<(), Failure> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Failure::new(
            "unavailable",
            format!("{}: {e}", file.display()),
        )),
        _ => announce(daemon, None),
    }
}

/// `show` for the bots: `text` is theirs with `source` `bots`, else the sessions' they follow, with
/// where it comes from.
fn show_bots(daemon: &Daemon) -> Result<Value, Failure> {
    let mut shown = show(daemon, None)?;
    if let Some(text) = written(&daemon.paths.bot_rules())? {
        let (text, cut) = limited(&text, "the rules of your bots");
        shown["text"] = text.into();
        shown["source"] = Source::Bots.word().into();
        shown["cut"] = cut.into();
        // What was copied from the memory is the sessions'.
        shown["added"] = "".into();
    }
    Ok(shown)
}

/// Adds `text` to what was added to the rules of `project`, or to those for every project, after
/// what is there, at once: read and written while held, so that two additions keep both. Never
/// copies the rules that apply into a file: the addition is kept apart (`rules-added.md`, a
/// project's `rules_added`), and follows whatever rules apply.
fn append(daemon: &Daemon, project: Option<&str>, text: &str) -> Result<(), Failure> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Failure::refused("rules.append needs a text"));
    }
    let _adding = ADDING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let before = match project {
        Some(name) => projects::load_project(daemon, name)?
            .rules_added
            .unwrap_or_default(),
        None => added(&daemon.paths),
    };
    set_added(daemon, project, &joined(&before, text))
}

/// Writes what was added to the rules of `project`, or to those for every project; an empty text
/// removes it.
fn set_added(daemon: &Daemon, project: Option<&str>, text: &str) -> Result<(), Failure> {
    check(text).map_err(Failure::refused)?;
    let empty = text.trim().is_empty();
    match project {
        Some(name) => {
            projects::rewrite(daemon, name, |_, document| {
                match empty {
                    true => {
                        document.remove("rules_added");
                    }
                    false => document["rules_added"] = toml_edit::value(text),
                }
                Ok(())
            })?;
        }
        None => {
            let file = daemon.paths.rules_added();
            let written = match empty {
                true => match std::fs::remove_file(&file) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                    _ => Ok(()),
                },
                false => std::fs::create_dir_all(&daemon.paths.config)
                    .and_then(|()| crate::providers::write_in_place(&file, text)),
            };
            written.map_err(|e| Failure::new("unavailable", format!("rules-added.md: {e}")))?;
            announce(daemon, None)?;
        }
    }
    Ok(())
}

/// `{"project"?, "text", "source", "cut", "default", "global", "global_source", "global_cut",
/// "alone", "repeats"}`. For the user's rules, `text` is what every project follows and `source`
/// where it comes from (`default` or `global`). For a project, `text` is its own rules (empty
/// when it has none), `source` is `project` when it has some and else the global source, `cut`
/// says why its text was cut to the limit (`null` when it was not), `alone` that it leaves the
/// global rules out and `repeats` that its text starts with the global one, which is then left out
/// of its agents'. `default` is Flottille's text, `global` the text every project shares.
fn show(daemon: &Daemon, project: Option<&str>) -> Result<Value, Failure> {
    let paths = &daemon.paths;
    // A file that cannot be read is said to the user, not taken for the default.
    global(paths)?;
    let (followed, source, global_cut) = users(paths);
    let mut shown = json!({"project": project, "text": followed, "source": source.word(),
        "cut": global_cut, "default": DEFAULT, "global": followed,
        "global_source": source.word(), "global_cut": global_cut, "alone": false,
        "repeats": false, "added": added(paths)});
    if let Some(name) = project {
        let project = projects::load_project(daemon, name)?;
        let (rules, cuts) = resolved(paths, &project);
        let (stored, _) = own(&project);
        shown["text"] = stored.into();
        shown["source"] = if project.rules.is_some() {
            "project"
        } else {
            source.word()
        }
        .into();
        shown["cut"] = cuts.own.into();
        shown["added"] = project.rules_added.clone().unwrap_or_default().into();
        shown["alone"] = rules.alone.into();
        shown["repeats"] = rules.repeats.into();
    }
    Ok(shown)
}

/// Writes the project's rules in its file, where the keys stand: the text and whether it is
/// alone, each only when given. The file is read back as a project before it is written.
pub fn set_project(
    daemon: &Daemon,
    name: &str,
    text: Option<&str>,
    alone: Option<bool>,
) -> Result<Project, Failure> {
    if let Some(text) = text {
        check(text).map_err(Failure::refused)?;
    }
    projects::rewrite(daemon, name, |_, document| {
        if let Some(text) = text {
            document["rules"] = toml_edit::value(text);
        }
        match alone {
            Some(true) => document["rules_alone"] = toml_edit::value(true),
            Some(false) => {
                document.remove("rules_alone");
            }
            None => {}
        }
        Ok(())
    })
}

/// Removes the project's rules and its `rules_alone`: it gets the global rules again.
pub fn reset_project(daemon: &Daemon, name: &str) -> Result<Project, Failure> {
    projects::rewrite(daemon, name, |_, document| {
        document.remove("rules");
        document.remove("rules_alone");
        Ok(())
    })
}

fn announce(daemon: &Daemon, project: Option<&str>) -> Result<(), Failure> {
    daemon
        .emit("rules.changed", json!({"project": project}))
        .map(|_| ())
        .map_err(|error| Failure::new("unavailable", error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_rules_name_only_what_agents_are_told_to_use() {
        // They are shown to the user in the window, who edits them: keep them plain text.
        assert!(!DEFAULT.trim().is_empty());
        assert!(DEFAULT.chars().count() < LIMIT);
        assert!(
            !DEFAULT.starts_with('#'),
            "the heading is added around them"
        );
    }

    #[test]
    fn a_bot_works_by_its_own_text_and_by_the_sessions_while_there_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            runtime: dir.path().join("runtime"),
            state: dir.path().join("state"),
            config: dir.path().join("config"),
            data: dir.path().join("data"),
        };
        std::fs::create_dir_all(&paths.config).unwrap();
        let place = Project::new("", dir.path().join("bot"), Vec::new(), &paths.data);
        assert_eq!(of_bots(&paths, &place).shared, DEFAULT);
        std::fs::write(paths.rules(), "Name branches.").unwrap();
        assert_eq!(of_bots(&paths, &place).shared, "Name branches.");
        std::fs::write(paths.bot_rules(), "Be brief.").unwrap();
        assert_eq!(of_bots(&paths, &place).shared, "Be brief.");
        assert_eq!(effective(&paths, &place).shared, "Name branches.");
    }

    #[test]
    fn rules_longer_than_the_limit_are_refused_with_the_limit() {
        assert!(check(&"é".repeat(LIMIT)).is_ok());
        let why = check(&"é".repeat(LIMIT + 1)).unwrap_err();
        assert!(why.contains("8000"), "{why}");
    }

    #[test]
    fn only_a_copy_of_the_whole_global_text_is_left_out() {
        assert_eq!(
            without("Be brief.\n", "  Be brief.\n\nName branches."),
            Some("Name branches.".to_owned())
        );
        assert_eq!(without("Be brief.", "Be brief.\n"), Some(String::new()));
        // A project's sentence that merely begins like the global one is its own.
        assert_eq!(without("Be brief", "Be briefer than that."), None);
        assert_eq!(without("Be brief.", "Name branches."), None);
        assert_eq!(without("  \n", "Name branches."), None);
    }

    #[test]
    fn a_copy_made_with_other_line_endings_is_left_out() {
        // CRLF in the user's file, LF in the project's, and the other way round.
        assert_eq!(
            without(
                "Be brief.\r\nName commits.\r\n",
                "Be brief.\nName commits.\n\nName branches."
            ),
            Some("Name branches.".to_owned())
        );
        assert_eq!(
            without("Be brief.\n", "Be brief.\r\n\r\nName branches.\r\n"),
            Some("Name branches.".to_owned())
        );
    }

    #[test]
    fn a_copy_with_trailing_spaces_is_left_out() {
        assert_eq!(
            without(
                "Be brief.  \nName commits.\n",
                "Be brief.\nName commits.\n\nName branches."
            ),
            Some("Name branches.".to_owned())
        );
        assert_eq!(
            without("Be brief.\n", "Be brief.   \n\nName branches."),
            Some("Name branches.".to_owned())
        );
    }
}
