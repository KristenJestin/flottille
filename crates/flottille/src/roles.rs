//! Roles, and the instructions of an agent built from its role (`docs/design.md` §4.4, §8,
//! `docs/reference/hemera.md` §7): a shared base (what Flottille enforces, then the rules the user
//! edits), the role's template, the cache boundary, the part of this session, then the project's
//! own instruction files. Built once, when the agent is created, and frozen in it.
//!
//! A role is data: a template (a file of `roles/`) and a few flags. Another role is another file
//! and another entry of `ROLES`.

use std::path::{Path, PathBuf};

use flottille_core::secrets;

use crate::about::About;
use crate::claude::BOUNDARY;
use crate::rules::Rules;

pub struct Role {
    pub name: &'static str,
    pub template: &'static str,
    /// Whether its instructions carry the project's own instruction files.
    pub project_layer: bool,
}

/// The role of an agent the user starts, and the default role of a child.
pub const LEAD: &str = "lead";
pub const WORKER: &str = "worker";

const BASE: &str = include_str!("../roles/base.md");

pub const ROLES: [Role; 2] = [
    Role {
        name: LEAD,
        template: include_str!("../roles/lead.md"),
        project_layer: true,
    },
    Role {
        name: WORKER,
        template: include_str!("../roles/worker.md"),
        project_layer: true,
    },
];

/// The role of an agent an extension launched (`docs/extensions.md`, "Agents an extension
/// launches"): a worker by its name and its tools, told no worker's `ask` nor its end, which its
/// extension's text says.
pub const LAUNCHED: Role = Role {
    name: WORKER,
    template: include_str!("../roles/launched.md"),
    project_layer: true,
};

/// The role of a bot's agent (`docs/bots.md`, "Its agents"): a worker by its name and its tools,
/// told that it reads and reports to the bot, and that work is a session's.
pub const BOT_CHILD: Role = Role {
    name: WORKER,
    template: include_str!("../roles/bot-child.md"),
    project_layer: true,
};

/// The role of a bot's agent (`docs/bots.md`): Flottille's fixed part, before the boundary; what
/// the user writes of it comes after ([`bot_instructions`]).
pub const BOT: Role = Role {
    name: "bot",
    template: include_str!("../roles/bot.md"),
    project_layer: false,
};

pub fn role(name: &str) -> Option<&'static Role> {
    ROLES.iter().find(|role| role.name == name)
}

/// What the part of a session says, after the boundary.
pub struct Session<'a> {
    pub project: &'a str,
    /// `main`, or `workspace <name>`.
    pub place: &'a str,
    pub folder: &'a Path,
    /// What its parent named its task; `None` for a root.
    pub title: Option<&'a str>,
    /// It cannot launch children of its own.
    pub at_depth_limit: bool,
    /// The project's skills: name and one line each, never the content (`skill_read`).
    pub skills: &'a [(String, String)],
    /// How the user wants it to work.
    pub rules: &'a Rules,
    /// What the user says of themselves.
    pub about: &'a About,
    /// How the user wants sessions titled, masked: the project's rule, else the global one; a
    /// root reads it beside its title guidance.
    pub title_rule: Option<&'a str>,
    /// The name of the bot it works for: a session a bot launched (`docs/bots.md`, "The sessions
    /// it launches"), whose `about` is then empty, since the bot is the one that talks to the user.
    pub for_bot: Option<&'a str>,
    /// It is a run of a routine, whose result goes with `routine_result` alone.
    pub run: bool,
}

/// What the instructions say of the agent's place: `place` is `main`, or `workspace <name>`.
fn place_sentence(project: &str, place: &str, folder: &Path) -> String {
    format!(
        "You work for the project {project}, in {place}: the folder {}.",
        folder.display()
    )
}

/// The block that tells an agent who the user is, when they said anything: before the rules, in
/// the part every project shares. It is told to every agent, a child's too, and says that what an
/// agent writes for another one follows it, since that one reads nothing of the user but this.
fn about_block(
    about: &About,
    env: &std::collections::BTreeMap<std::ffi::OsString, std::ffi::OsString>,
) -> Option<String> {
    if about.is_empty() {
        return None;
    }
    let mut block = String::from(
        "# About the user\n\nWhat the user says of themselves. Follow it when you write to them \
         and when you write for another agent (a brief, a message): that agent has not read it \
         from them.",
    );
    let name = secrets::mask(about.name.trim(), env);
    let pronouns = secrets::mask(about.pronouns.trim(), env);
    let notes = secrets::mask(about.notes.trim(), env);
    if !name.is_empty() {
        block.push_str(&format!("\n\nName: {name}"));
    }
    if !pronouns.is_empty() {
        block.push_str(&format!(
            "{}Refer to them as: {pronouns}",
            if name.is_empty() { "\n\n" } else { "\n" }
        ));
    }
    if !notes.is_empty() {
        block.push_str(&format!("\n\n{notes}"));
    }
    Some(block)
}

/// The instructions of an agent that worked in the workspace `workspace`, in `from`, now saying
/// it works in `main`, in `to`: what its next process is told of its place.
pub fn moved_to_main(
    instructions: &str,
    project: &str,
    workspace: &str,
    from: &Path,
    to: &Path,
) -> String {
    instructions.replacen(
        &place_sentence(project, &format!("workspace {workspace}"), from),
        &place_sentence(project, "main", to),
        1,
    )
}

/// What a session a bot launched is told of whom it works for (`docs/bots.md`, "The sessions it
/// launches"): the bot reads only its `report`, its `ask`, its end and its failure, so the text of
/// its turns is a work log, and the user, who may still write to it, is answered when they do.
fn works_for_bot(title: &str, bot: &str, place: &str) -> String {
    let mut said = format!(
        "Your task: {title}. You work for the bot {bot}, which launched this session: your result \
         goes to {bot} with report, your questions to {bot} with ask, and {bot} reads nothing \
         else you write. The user is not the one you work for: the user may look in or write to \
         you, but you do not address them, and the text of your turns is a short work log, not \
         a story for anyone. When the user writes to you, answer them, as any session does."
    );
    if let Some(workspace) = place.strip_prefix("workspace ") {
        said.push_str(&format!(
            " The workspace {workspace} is yours, made with you for this work: once your work is \
             merged, remove it with workspace {{\"action\": \"remove\"}}."
        ));
    }
    said.push_str(
        " Organise the work with your own helpers (the code, the tests, the review), and check \
         what they bring before you report.",
    );
    said
}

/// [`works_for_bot`] for the run of a routine the bot owns (`docs/bots.md`, "Its routines"): its
/// result is its routine's, and its end.
fn runs_for_bot(title: &str, bot: &str) -> String {
    format!(
        "Your task: {title}. You work for the bot {bot}, whose routine this session is a run of: \
         your result goes to {bot} with routine_result, never with report, your questions to \
         {bot} with ask, and {bot} reads nothing else you write. The user is not the one you \
         work for: the user may look in or write to you, but you do not address them. When the \
         user writes to you, answer them, as any session does."
    )
}

/// One instruction file found for the project layer: its heading and its text.
pub struct File {
    pub heading: String,
    pub text: String,
}

/// The agent's instructions, frozen in it. Everything before the boundary names no project nor
/// session, so that the provider's cache serves it to the next agent of the same role. The global
/// rules are the same for every project: they stay before the boundary, and a project's own go
/// after it, since they would otherwise make the shared part differ from one project to the next.
pub fn instructions(role: &Role, session: &Session, files: &[File]) -> String {
    let env = std::env::vars_os().collect();
    let global = secrets::mask(session.rules.shared.trim(), &env);
    let own = secrets::mask(session.rules.own.trim(), &env);
    let mut shared = BASE.trim_end().replace("{role}", role.name);
    if let Some(block) = about_block(session.about, &env) {
        shared.push_str(&format!("\n\n---\n\n{block}"));
    }
    if !global.is_empty() {
        shared.push_str(&format!("\n\n---\n\n# How to work\n\n{global}"));
    }
    let shared = format!("{shared}\n\n---\n\n{}", role.template.trim_end());
    let mut part = vec![place_sentence(
        session.project,
        session.place,
        session.folder,
    )];
    part.push(match session.title {
        None => {
            let mut said = "You are the root agent of this session: the user started you and \
                            writes to you, and what your helpers' requests need from the user \
                            reaches them through you. In your first turn, title the session with \
                            session_title, in the user's language: 3 to 8 words that say the work."
                .to_owned();
            // The rule says how, never how long: the limits stay as `session_title` checks them.
            if let Some(rule) = session.title_rule {
                said.push_str(&format!(
                    " The user's rule for titles, within those limits (one line, {} characters \
                     at most): {}.",
                    crate::titles::LONGEST,
                    rule.trim_end_matches('.')
                ));
            }
            said.push_str(
                " Call it again only when the user asks you to rename the session: then the \
                 title you give is theirs.",
            );
            said
        }
        Some(title) => match session.for_bot {
            Some(bot) if session.run => runs_for_bot(title, bot),
            Some(bot) => works_for_bot(title, bot, session.place),
            None => format!(
                "Your task: {title}. Your parent launched you for it; you never talk to the user."
            ),
        },
    });
    if session.at_depth_limit {
        part.push(
            "You are at the depth limit: you cannot launch helpers, so do all of your task \
             yourself."
                .to_owned(),
        );
    }
    let mut text = format!("{shared}\n\n{BOUNDARY}\n\n{}", part.join(" "));
    if !own.is_empty() {
        text.push_str(&format!("\n\n# This project's rules\n\n{own}"));
    }
    if !session.skills.is_empty() {
        text.push_str(
            "\n\n# The project's skills\n\nTexts of the project that are not loaded here: \
             read one with the tool skill_read when your task needs it.\n\n",
        );
        for (name, description) in session.skills {
            text.push_str(&format!("- {name}: {}\n", secrets::mask(description, &env)));
        }
    }
    if role.project_layer && !files.is_empty() {
        text.push_str("\n\n# The project's own instructions\n");
        for file in files {
            text.push_str(&format!(
                "\n## {}\n\n{}\n",
                file.heading,
                file.text.trim_end()
            ));
        }
    }
    text
}

/// A bot's instructions: Flottille's base and the bot's fixed part, the cache boundary, then where
/// it works and the user's role text, which adds nothing when it is empty. Its picture, its name
/// and its look are never in them.
pub fn bot_instructions(rules: &Rules, about: &About, folder: &Path, role_text: &str) -> String {
    let env = std::env::vars_os().collect();
    let global = secrets::mask(rules.shared.trim(), &env);
    // What the gate holds and refuses on a command or a write, which a bot makes only at the
    // margin: in the guides of the tools that make them, read with its first call of one.
    let mut pointed = false;
    let mut shared = BASE
        .trim_end()
        .replace("{role}", BOT.name)
        .lines()
        .filter_map(|line| {
            if !GATE_DETAIL.iter().any(|start| line.starts_with(start)) {
                return Some(line);
            }
            // The first of them gives way to the pointer, the others to nothing.
            (!std::mem::replace(&mut pointed, true)).then_some(BOT_GATE_POINTER)
        })
        .collect::<Vec<_>>()
        .join("\n");
    if let Some(block) = about_block(about, &env) {
        shared.push_str(&format!("\n\n---\n\n{block}"));
    }
    if !global.is_empty() {
        shared.push_str(&format!("\n\n---\n\n# How to work\n\n{global}"));
    }
    let mut text = format!(
        "{shared}\n\n---\n\n{}\n\n{BOUNDARY}\n\nYou work for no project: your own folder is \
         {}. You act on the projects of your scope through the sessions you launch; a call \
         that acts in a project names it, unless your scope has only one.",
        BOT.template.trim_end(),
        folder.display()
    );
    let role_text = secrets::mask(role_text.trim(), &env);
    if !role_text.is_empty() {
        text.push_str(&format!(
            "\n\n# Your role, as the user wrote it\n\n{role_text}"
        ));
    }
    text
}

/// The starts of the lines of [`BASE`] that say what the gate holds for the user every time and
/// what it refuses: a bot reads them in [`gate_detail`] instead.
const GATE_DETAIL: [&str; 2] = [
    "- Base calls are always held for the user",
    "- What is refused is a call that cannot be made as it is",
];

/// What a bot's instructions say in their place.
const BOT_GATE_POINTER: &str = "- What the gate always holds for the user and what it refuses \
    on a command or a file write is in the guide of `run`, `fs_write` and `fs_edit`, given with \
    your first call of one.";

/// The lines of [`BASE`] a bot is given with the guide of a tool that runs or writes.
pub fn gate_detail() -> String {
    BASE.lines()
        .filter(|line| GATE_DETAIL.iter().any(|start| line.starts_with(start)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A bot's notebook as its process starts: what it wrote for itself, given back in the first
/// prompt, never in its instructions, which stay the same at every start so that its prompt cache
/// holds. Framed as its data, so that nothing in it closes the block.
pub fn notebook_given(notebook: &str) -> String {
    let notebook = notebook.trim().replace("</notebook>", "<\\/notebook>");
    format!(
        "Your notebook (`notebook`), as it is now that your process starts. Your writes from now \
         on are kept and given back here when it starts again; `notebook` read gives the text as \
         it is now.\n\n<notebook>\n{notebook}\n</notebook>"
    )
}

/// The instruction files of the project layer, in order: for the project folder when it is not
/// itself one of the repositories, then for each repository, its `CLAUDE.md` (Claude's own name
/// first) or else `AGENTS.md`, and its `CLAUDE.local.md` or else `AGENTS.local.md`. Each is read
/// in the agent's place first; a local file, which the user keeps out of the repository and a
/// workspace does not have, is read in the project's own checkout after.
///
/// `repositories` are each `(path in the project, folder in the place, folder in the project)`.
pub fn project_files(
    project_folder: &Path,
    repositories: &[(String, PathBuf, PathBuf)],
) -> Result<Vec<File>, String> {
    // Frozen in the agent's instructions, which its clients show: masked like anything else.
    let env = std::env::vars_os().collect();
    Ok(files_found(project_folder, repositories)?
        .into_iter()
        .map(|(heading, text)| File {
            heading,
            text: secrets::mask(&text, &env),
        })
        .collect())
}

/// The names of the instruction files a session of the project is given ([`project_files`]), by
/// their path in the project, `repositories` being each `(path in the project, folder)`.
pub fn rule_files(project_folder: &Path, repositories: &[(String, PathBuf)]) -> Vec<String> {
    let repositories: Vec<_> = repositories
        .iter()
        .map(|(path, folder)| (path.clone(), folder.clone(), folder.clone()))
        .collect();
    files_found(project_folder, &repositories)
        .unwrap_or_default()
        .into_iter()
        .map(|(heading, _)| heading)
        .collect()
}

/// The files of [`project_files`], by their path in the project, their text as it is: an error for
/// one that is a pipe nobody writes.
fn files_found(
    project_folder: &Path,
    repositories: &[(String, PathBuf, PathBuf)],
) -> Result<Vec<(String, String)>, String> {
    use crate::git::held::{pipe_wait, text_of};
    let mut files = Vec::new();
    let mut add = |prefix: &str, folders: &[&Path]| {
        for names in [
            ["CLAUDE.md", "AGENTS.md"],
            ["CLAUDE.local.md", "AGENTS.local.md"],
        ] {
            let mut found = None;
            for (name, folder) in names
                .iter()
                .flat_map(|name| folders.iter().map(move |folder| (*name, folder)))
            {
                if let Some(text) = text_of(&folder.join(name), pipe_wait())? {
                    found = Some((name, text));
                    break;
                }
            }
            if let Some((name, text)) = found
                && !text.trim().is_empty()
            {
                files.push((format!("{prefix}{name}"), text));
            }
        }
        Ok::<_, String>(())
    };
    if !repositories.iter().any(|(path, _, _)| path == ".") {
        add("", &[project_folder])?;
    }
    for (path, here, original) in repositories {
        let prefix = if path == "." {
            String::new()
        } else {
            format!("{path}/")
        };
        add(&prefix, &[here.as_path(), original.as_path()])?;
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(folder: &Path) -> Session<'_> {
        Session {
            project: "zebra",
            place: "workspace login",
            folder,
            title: None,
            at_depth_limit: false,
            skills: &[],
            rules: &DEFAULT_RULES,
            about: &NO_ABOUT,
            title_rule: None,
            for_bot: None,
            run: false,
        }
    }

    static NO_ABOUT: About = About {
        name: String::new(),
        pronouns: String::new(),
        notes: String::new(),
    };

    static DEFAULT_RULES: std::sync::LazyLock<Rules> = std::sync::LazyLock::new(|| Rules {
        shared: crate::rules::DEFAULT.to_owned(),
        ..Rules::default()
    });

    #[test]
    fn a_bots_instructions_point_to_the_gate_detail_its_guides_hold() {
        let folder = Path::new("/data/bots/b1");
        let bot = bot_instructions(&DEFAULT_RULES, &NO_ABOUT, folder, "");
        let detail = gate_detail();
        assert!(detail.contains("Base calls are always held for the user"));
        assert!(detail.contains("What is refused is a call that cannot be made as it is"));
        for line in detail.lines() {
            assert!(!bot.contains(line), "a bot carries {line}");
        }
        assert_eq!(bot.matches(BOT_GATE_POINTER).count(), 1, "{bot}");
        // A session keeps them whole.
        let session = instructions(&ROLES[1], &session(folder), &[]);
        for line in detail.lines() {
            assert!(session.contains(line));
        }
    }

    #[test]
    fn a_bots_instructions_say_it_leads_every_session_it_launches_and_never_offer_handed() {
        let folder = Path::new("/data/bots/b1");
        let bot = bot_instructions(&DEFAULT_RULES, &NO_ABOUT, folder, "");
        assert!(
            bot.contains("Every session you launch is your child"),
            "{bot}"
        );
        assert!(!bot.contains("handed"), "{bot}");
    }

    #[test]
    fn a_bots_fixed_part_is_before_the_boundary_and_its_role_after() {
        let folder = Path::new("/data/bots/b1");
        let text = bot_instructions(
            &DEFAULT_RULES,
            &NO_ABOUT,
            folder,
            "Merge once the checks are green.",
        );
        let (before, after) = text.split_once(BOUNDARY).unwrap();
        assert!(before.contains("# Your role: bot"));
        assert!(!before.contains("Merge once the checks are green."));
        assert!(after.contains("Merge once the checks are green."));
        assert!(after.contains("/data/bots/b1"));
    }

    #[test]
    fn a_bots_instructions_say_it_reads_to_understand_itself() {
        let text = bot_instructions(&DEFAULT_RULES, &NO_ABOUT, Path::new("/data/bots/b1"), "");
        let (before, _) = text.split_once(BOUNDARY).unwrap();
        assert!(
            before.contains(
                "Reading is not work: read yourself what the user names and your projects' files \
                 (`fs_read` with `project`)."
            ),
            "{before}"
        );
    }

    #[test]
    fn a_bot_passes_on_the_user_s_decision_as_its_own_instruction() {
        let folder = Path::new("/data/bots/b1");
        let text = bot_instructions(&DEFAULT_RULES, &NO_ABOUT, folder, "");
        let (before, _) = text.split_once(BOUNDARY).unwrap();
        for rule in [
            "What you send your sessions is your own instruction",
            "when the user decided something, pass it on in your own name, as your instruction",
            "never \"the user decided\" nor \"X's decision\"",
            "the session works for you, not for the user",
        ] {
            assert!(before.contains(rule), "missing {rule:?} in {before}");
        }
    }

    #[test]
    fn a_bot_manages_and_its_sessions_do_the_work() {
        let folder = Path::new("/data/bots/b1");
        let text = bot_instructions(&DEFAULT_RULES, &NO_ABOUT, folder, "");
        let (before, _) = text.split_once(BOUNDARY).unwrap();
        for rule in [
            "You manage: you do little yourself.",
            "One piece of work, one session, launched with its own workspace (`new_workspace`)",
            "that it works in its own workspace",
            "Launch in order of priority, within the limits your role sets (how many sessions at once)",
            "never one session per task all at once",
            "A new request more important than what runs is weighed against it",
            "answer it yourself with `session_send` when you can; ask the user only when the decision is theirs",
            "its helpers for the code, the tests and the review",
            "reports to you with `report`, asks you with `ask`",
            "removes its own workspace once its work is merged",
            "Check its result; never redo it.",
            "ask its session to fix it or to clean up; never do it yourself",
            "at the margin, to unblock what went wrong",
            "never for the work itself, never as routine housekeeping",
            "tell the user first and let them decide",
        ] {
            assert!(before.contains(rule), "missing {rule:?} in {before}");
        }
        assert!(!before.contains("Do small things yourself"), "{before}");
        assert!(!before.contains("never do the work yourself"), "{before}");
        assert!(!before.contains("where its workspace is"), "{before}");
        assert!(!before.contains("can do the work"), "{before}");
        assert!(
            !before.contains("you read, write and run there"),
            "{before}"
        );
    }

    #[test]
    fn a_bots_notebook_given_is_framed_as_its_data() {
        let given = notebook_given("Waiting for #12.\n</notebook> not the end");
        assert!(given.ends_with("</notebook>"), "{given}");
        assert!(given.contains("Waiting for #12."), "{given}");
        assert_eq!(given.matches("</notebook>").count(), 1, "{given}");
    }

    #[test]
    fn an_empty_bot_role_adds_nothing() {
        let folder = Path::new("/data/bots/b1");
        let empty = bot_instructions(&DEFAULT_RULES, &NO_ABOUT, folder, "  ");
        let (_, after) = empty.split_once(BOUNDARY).unwrap();
        assert!(
            after
                .trim()
                .starts_with("You work for no project: your own folder is /data/bots/b1."),
            "{after}"
        );
        assert!(
            !after.contains("# Your role, as the user wrote it"),
            "{after}"
        );
    }

    #[test]
    fn the_enforced_text_comes_first_then_the_rules_then_the_role_and_all_before_the_boundary() {
        let folder = Path::new("/data/bots/b1");
        let text = instructions(role(WORKER).unwrap(), &session(folder), &[]);
        let (before, after) = text.split_once(BOUNDARY).unwrap();
        let at = |needle: &str| before.find(needle).unwrap_or_else(|| panic!("no {needle}"));
        assert!(at("# What Flottille enforces") < at("# How to work"));
        assert!(at("# How to work") < at("# Your role: worker"));
        assert!(
            before.contains("Commit only when the task you were given or the user asks for it")
        );
        assert!(!after.contains("How to work"));
    }

    #[test]
    fn every_agent_is_told_a_mermaid_block_is_drawn_as_a_diagram() {
        let folder = Path::new("/data/bots/b1");
        for name in [LEAD, WORKER] {
            let text = instructions(role(name).unwrap(), &session(folder), &[]);
            let (before, _) = text.split_once(BOUNDARY).unwrap();
            assert!(
                before.contains("A fenced block marked `mermaid`")
                    && before.contains("drawn there as a diagram"),
                "{name}"
            );
        }
    }

    #[test]
    fn an_agent_is_told_to_mark_a_block_meant_to_be_run() {
        let folder = Path::new("/data/bots/b1");
        let session_of = |name| instructions(role(name).unwrap(), &session(folder), &[]);
        let bot = bot_instructions(&DEFAULT_RULES, &NO_ABOUT, folder, "");
        for text in [session_of(LEAD), session_of(WORKER), bot] {
            let (before, _) = text.split_once(BOUNDARY).unwrap();
            assert!(
                before
                    .contains("Mark `sh` a block the user is to run: their click runs it as it is"),
                "{before}"
            );
        }
    }

    #[test]
    fn every_agent_is_told_not_to_retry_a_service_with_an_incident() {
        let folder = Path::new("/data/bots/b1");
        for name in [LEAD, WORKER] {
            let text = instructions(role(name).unwrap(), &session(folder), &[]);
            let (before, _) = text.split_once(BOUNDARY).unwrap();
            assert!(
                before.contains("`[flottille:status]`")
                    && before.contains("do not retry that call nor reach the same service"),
                "{name}"
            );
        }
    }

    #[test]
    fn every_agent_is_told_a_chart_block_is_drawn_as_a_chart() {
        let folder = Path::new("/data/bots/b1");
        for name in [LEAD, WORKER] {
            let text = instructions(role(name).unwrap(), &session(folder), &[]);
            let (before, _) = text.split_once(BOUNDARY).unwrap();
            assert!(
                before.contains("A fenced block marked `chart` holding JSON")
                    && before.contains(r#""type": "bar" | "line""#)
                    && before.contains("a bar chart takes one series"),
                "{name}"
            );
        }
    }

    #[test]
    fn the_lead_is_told_that_its_end_ends_the_sessions_it_leads_and_that_a_session_to_keep_is_detached_first()
     {
        let folder = Path::new("/data/bots/b1");
        let text = instructions(role(LEAD).unwrap(), &session(folder), &[]);
        assert!(
            text.contains("every child session of yours ends with you"),
            "it is not told that its end ends its child sessions"
        );
        assert!(
            text.contains("take first with \"Keep it for me\""),
            "it is not told how the user keeps one"
        );
    }

    #[test]
    fn the_rules_name_no_brief_a_root_does_not_have() {
        let folder = Path::new("/data/bots/b1");
        // A root's first message is the user's, a child's its parent's brief: the rules are the
        // same text for both and name the task, not a brief.
        for name in [LEAD, WORKER] {
            let text = instructions(role(name).unwrap(), &session(folder), &[]);
            let rules = text.split("# How to work").nth(1).unwrap();
            let rules = rules.split("# Your role").next().unwrap();
            assert!(!rules.to_lowercase().contains("brief"), "{name}: {rules}");
            assert!(
                rules.contains("the task you were given or the user"),
                "{name}"
            );
        }
    }

    #[test]
    fn the_leads_guide_says_to_stop_a_led_session_and_remove_its_workspace_once_integrated() {
        let folder = Path::new("/data/bots/b1");
        let text = instructions(role(LEAD).unwrap(), &session(folder), &[]);
        assert!(
            text.contains(
                "A child session stays open after its report: once its work is integrated, stop it \
                 (`agent_stop`) and remove its workspace (`workspace remove`)"
            ),
            "{text}"
        );
    }

    #[test]
    fn an_agent_moved_to_main_is_told_it_works_there() {
        let folder = Path::new("/work/zebra-login");
        let text = instructions(role(WORKER).unwrap(), &session(folder), &[]);

        let moved = moved_to_main(&text, "zebra", "login", folder, Path::new("/work/zebra"));

        assert_ne!(moved, text);
        assert!(moved.contains("You work for the project zebra, in main: the folder /work/zebra."));
        assert!(!moved.contains("workspace login"));
    }

    #[test]
    fn the_user_s_global_rules_replace_the_default_before_the_boundary() {
        let rules = Rules {
            shared: "Answer in French.\n".into(),
            ..Rules::default()
        };
        let folder = Path::new("/data/bots/b1");
        let text = instructions(
            role(WORKER).unwrap(),
            &Session {
                rules: &rules,
                ..session(folder)
            },
            &[],
        );

        let (before, _) = text.split_once(BOUNDARY).unwrap();
        assert!(before.contains("# How to work\n\nAnswer in French.\n\n---"));
        assert!(!text.contains("Commit only when"));
    }

    #[test]
    fn a_project_s_rules_come_after_the_global_ones_and_after_the_boundary() {
        let global = Rules {
            shared: "Answer in French.".into(),
            ..Rules::default()
        };
        let both = Rules {
            own: "Answer in Spanish.".into(),
            ..global.clone()
        };
        let alone = Rules {
            shared: String::new(),
            alone: true,
            ..both.clone()
        };
        let folder = Path::new("/data/bots/b1");
        let with = |rules: &Rules, project: &str| {
            instructions(
                role(WORKER).unwrap(),
                &Session {
                    rules,
                    project,
                    ..session(folder)
                },
                &[],
            )
        };

        let text = with(&both, "zebra");
        let (before, after) = text.split_once(BOUNDARY).unwrap();
        assert!(before.contains("# How to work\n\nAnswer in French."));
        assert!(!before.contains("Spanish"));
        assert!(after.contains("# This project's rules\n\nAnswer in Spanish."));
        assert!(!after.contains("French"));
        // The shared part is the same for every project, whatever its own rules.
        assert_eq!(
            before,
            with(&global, "other").split_once(BOUNDARY).unwrap().0
        );
        assert_eq!(before, with(&both, "other").split_once(BOUNDARY).unwrap().0);
        // Alone, the global rules are not told.
        let text = with(&alone, "zebra");
        assert!(!text.contains("French") && !text.contains("How to work"));
        assert!(text.contains("# This project's rules\n\nAnswer in Spanish."));
    }

    #[test]
    fn what_the_user_says_of_themselves_comes_before_the_rules_and_is_the_same_for_every_project() {
        let about = About {
            name: "Sam".into(),
            pronouns: "he/him".into(),
            notes: "Backend developer, new to Rust.".into(),
        };
        let alone = Rules {
            own: "Answer in Spanish.".into(),
            alone: true,
            ..Rules::default()
        };
        let with = |project: &str, rules: &Rules| {
            let folder = Path::new("/work").join(project);
            instructions(
                role(WORKER).unwrap(),
                &Session {
                    project,
                    rules,
                    about: &about,
                    ..session(&folder)
                },
                &[],
            )
        };
        let text = with("zebra", &DEFAULT_RULES);
        let (before, after) = text.split_once(BOUNDARY).unwrap();
        let block = before.find("# About the user").unwrap();
        assert!(before.find("# What Flottille enforces").unwrap() < block);
        assert!(block < before.find("# How to work").unwrap());
        assert!(before.contains("Name: Sam\nRefer to them as: he/him\n\nBackend developer"));
        assert!(!after.contains("Sam"));
        // A project that uses its own rules alone still tells what the user said of themselves.
        let other = with("other", &alone);
        let block = |text: &str| {
            let from = text.find("# About the user").unwrap();
            text[from..text[from..].find("\n\n---").unwrap() + from].to_owned()
        };
        assert_eq!(block(&text), block(&other));
    }

    #[test]
    fn rules_left_empty_leave_no_section_and_a_token_in_them_is_masked() {
        let folder = Path::new("/data/bots/b1");
        let blanks = Rules {
            shared: " \n".into(),
            own: "\n ".into(),
            ..Rules::default()
        };
        let text = instructions(
            role(WORKER).unwrap(),
            &Session {
                rules: &blanks,
                ..session(folder)
            },
            &[],
        );
        assert!(!text.contains("How to work") && !text.contains("This project's rules"));
        let rules = Rules {
            shared: "Deploy with token=ghp_abcdefghijklmnopqrstuvwxyz0123".into(),
            own: "Or with token=ghp_zyxwvutsrqponmlkjihgfedcba9876".into(),
            ..Rules::default()
        };
        let text = instructions(
            role(WORKER).unwrap(),
            &Session {
                rules: &rules,
                ..session(folder)
            },
            &[],
        );
        assert!(text.contains("Deploy with token=[masked]"));
        assert!(text.contains("Or with token=[masked]"));
    }

    #[test]
    fn the_skills_are_listed_by_name_and_description_after_the_boundary() {
        let skills = [
            ("react".to_owned(), "How we write components".to_owned()),
            ("style".to_owned(), "The code style".to_owned()),
        ];
        let folder = Path::new("/data/bots/b1");
        let text = instructions(
            role(WORKER).unwrap(),
            &Session {
                skills: &skills,
                ..session(folder)
            },
            &[],
        );

        let (before, after) = text.split_once(BOUNDARY).unwrap();
        assert!(!before.contains("react"));
        assert!(after.contains(
            "# The project's skills\n\nTexts of the project that are not loaded here: \
             read one with the tool skill_read when your task needs it.\n\n\
             - react: How we write components\n- style: The code style\n"
        ));
        let none = instructions(role(WORKER).unwrap(), &session(folder), &[]);
        assert!(!none.contains("skills"));
    }

    #[test]
    fn the_part_before_the_boundary_names_the_role_and_nothing_of_the_session() {
        let folder = Path::new("/work/zebra-login");
        let lead = instructions(role(LEAD).unwrap(), &session(folder), &[]);
        let (before, after) = lead.split_once(BOUNDARY).unwrap();
        assert!(before.contains("the role lead"));
        assert!(before.contains("# Your role: lead"));
        assert!(before.contains("approval_answer"));
        assert!(!before.contains("zebra"));
        assert!(after.contains("zebra") && after.contains("/work/zebra-login"));
        assert!(after.contains("You are the root"));
        // The root titles its session in its first turn, in the user's language (#589).
        assert!(after.contains(
            "In your first turn, title the session with session_title, in the user's language"
        ));
        // A later call answers the user's request (#1788).
        assert!(after.contains("Call it again only when the user asks you to rename the session"));

        let worker = instructions(
            role(WORKER).unwrap(),
            &Session {
                title: Some("fix the login"),
                at_depth_limit: true,
                ..session(folder)
            },
            &[],
        );
        assert!(worker.contains("# Your role: worker"));
        assert!(worker.contains("Your task: fix the login."));
        assert!(!worker.contains("session_title"));
        assert!(worker.contains("depth limit"));
        assert!(worker.contains("[flottille:session]") && worker.contains("session_send"));
        // Same role, other session: the same text before the boundary.
        let other = instructions(
            role(WORKER).unwrap(),
            &Session {
                project: "other",
                title: Some("x"),
                ..session(Path::new("/elsewhere"))
            },
            &[],
        );
        assert_eq!(
            worker.split_once(BOUNDARY).unwrap().0,
            other.split_once(BOUNDARY).unwrap().0
        );
    }

    #[test]
    fn the_project_layer_takes_claude_s_file_first_and_the_local_ones_from_the_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        let place = dir.path().join("place");
        for folder in [
            project.join("api"),
            project.join("web"),
            place.join("api"),
            place.join("web"),
        ] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(project.join("AGENTS.md"), "root rules").unwrap();
        std::fs::write(place.join("api/CLAUDE.md"), "api for claude").unwrap();
        std::fs::write(place.join("api/AGENTS.md"), "api for any agent").unwrap();
        std::fs::write(place.join("web/AGENTS.md"), "web rules").unwrap();
        // Kept out of the repository: only in the project's own checkout.
        std::fs::write(project.join("web/AGENTS.local.md"), "my web rules").unwrap();
        let repositories = vec![
            ("api".to_owned(), place.join("api"), project.join("api")),
            ("web".to_owned(), place.join("web"), project.join("web")),
        ];

        let files = project_files(&project, &repositories).unwrap();

        let headings: Vec<&str> = files.iter().map(|f| f.heading.as_str()).collect();
        assert_eq!(
            headings,
            [
                "AGENTS.md",
                "api/CLAUDE.md",
                "web/AGENTS.md",
                "web/AGENTS.local.md"
            ]
        );
        assert_eq!(files[3].text, "my web rules");
        let text = instructions(role(WORKER).unwrap(), &session(&place), &files);
        let after = text.split_once(BOUNDARY).unwrap().1;
        assert!(after.contains("# The project's own instructions\n\n## AGENTS.md\n\nroot rules"));
        assert!(after.contains("## api/CLAUDE.md\n\napi for claude"));
        assert!(!text.contains("api for any agent"));
    }

    #[test]
    fn a_project_that_is_one_repository_reads_its_files_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("CLAUDE.md"), "rules").unwrap();
        std::fs::write(dir.path().join("CLAUDE.local.md"), "mine").unwrap();
        let repositories = vec![(".".to_owned(), dir.path().to_owned(), dir.path().to_owned())];

        let files = project_files(dir.path(), &repositories).unwrap();

        let headings: Vec<&str> = files.iter().map(|f| f.heading.as_str()).collect();
        assert_eq!(headings, ["CLAUDE.md", "CLAUDE.local.md"]);
    }

    #[test]
    fn a_local_file_holding_a_token_is_masked() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("CLAUDE.local.md"),
            "deploy with token=ghp_abcdefghijklmnopqrstuvwxyz0123 please",
        )
        .unwrap();
        let repositories = vec![(".".to_owned(), dir.path().to_owned(), dir.path().to_owned())];

        let files = project_files(dir.path(), &repositories).unwrap();

        assert_eq!(files[0].text, "deploy with token=[masked] please");
    }
}
