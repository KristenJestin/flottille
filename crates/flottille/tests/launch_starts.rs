//! An agent says where the session it launches starts (#2534, `docs/tools.md`, "Where a session
//! starts"): `base`, each time, with the same words on this machine and on another. A hub served in
//! the test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders and fake
//! agents; throwaway repositories, their remote a bare one in the test's own folder.

use std::path::{Path, PathBuf};

use crate::common::mcp::Mcp;
use crate::remote_bot_reads::machines;
use crate::remote_bot_scope::{bot, no_request, passed};
use crate::remote_bot_sessions::task_for;
use crate::remote_launch::{
    Machine, allowing, done, eventually, folder_of, launch_ask, launched, pc_and_server, refused,
    sent_with, server_user, titled,
};

use flottille_link::{BotScope, Call, MachineMessage};
use serde_json::{Value, json};

const CHOICES: [&str; 3] = [
    "\"base branch\", the project's base branch as its remote has it, fetched now",
    "\"as it is\", your place as it is, its commit and its uncommitted changes",
    "the name of a branch, as its remote has it",
];

/// A led launch in Full titled `title`, with `more`.
fn led(title: &str, more: Value) -> Value {
    let mut args = json!({"kind": "led", "title": title, "brief": "Do the work."});
    for (key, value) in more.as_object().unwrap() {
        args[key] = value.clone();
    }
    args
}

/// The forge of `pc`'s project, whose `main` is two commits ahead of what `pc` last fetched and on
/// which `release` is a branch `pc` never saw: its folder, and the commits of `main` and `release`.
fn forge(pc: &Machine) -> (PathBuf, String, String) {
    let (repo, bare) = (pc.folder(), pc.user.path("forge.git"));
    let at = bare.to_str().unwrap().to_owned();
    pc.user.git_init(&bare);
    pc.git(&bare, &["config", "core.bare", "true"]);
    pc.git(&repo, &["remote", "add", "origin", &at]);
    pc.git(&repo, &["push", "--quiet", "origin", "main"]);
    pc.git(&repo, &["fetch", "--quiet", "origin"]);
    let other = pc.user.path("other");
    pc.user.git_init(&other);
    pc.git(&other, &["remote", "add", "origin", &at]);
    pc.git(&other, &["fetch", "--quiet", "origin"]);
    pc.git(
        &other,
        &["checkout", "--quiet", "-B", "main", "origin/main"],
    );
    for n in ["one", "two"] {
        pc.git(&other, &["commit", "--quiet", "--allow-empty", "-m", n]);
    }
    let main = pc.git(&other, &["rev-parse", "HEAD"]);
    pc.git(&other, &["checkout", "--quiet", "-b", "release"]);
    pc.git(
        &other,
        &["commit", "--quiet", "--allow-empty", "-m", "release"],
    );
    let release = pc.git(&other, &["rev-parse", "HEAD"]);
    pc.git(&other, &["push", "--quiet", "origin", "main", "release"]);
    (bare, main, release)
}

/// The commit the session titled `title` of `machine` is on, and what git says changed there.
fn on(machine: &Machine, title: &str) -> (String, String) {
    let folder = folder_of(&titled(machine, title));
    (
        machine.git(&folder, &["rev-parse", "HEAD"]),
        machine.git(&folder, &["status", "--porcelain"]),
    )
}

fn workspaces(machine: &Machine) -> Value {
    machine.user.call("workspace.list", json!({})).unwrap()["workspaces"].clone()
}

fn short(commit: &str) -> &str {
    &commit[..9]
}

#[test]
fn a_launch_that_does_not_say_where_it_starts_is_refused_with_the_choices() {
    let (_hub, pc, _server) = pc_and_server(server_user(None), Some(""));
    let (_root, mcp) = pc.root("ask");

    let answer = launched(&mcp, led("Unsaid", json!({"new_workspace": "w"})));

    let text = refused(&answer);
    for choice in CHOICES {
        assert!(text.contains(choice), "{choice}: {text}");
    }
    // Refused at once: nothing made, nobody asked.
    assert_eq!(workspaces(&pc), json!([]));
    assert!(no_request(&pc), "{:#?}", pc.requests());
    // One that names a repository of the workspace's leaves none out.
    let answer = launched(
        &mcp,
        led("Unsaid", json!({"new_workspace": "w", "base": {}})),
    );
    assert_eq!(refused(&answer), text);
    // In a workspace that exists there is nothing to choose.
    pc.user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "there"}),
        )
        .unwrap();
    let answer = launched(
        &mcp,
        led("There", json!({"workspace": "there", "base": "as it is"})),
    );
    let why = refused(&answer);
    assert!(why.contains("base goes with new_workspace"), "{why}");
}

#[test]
fn a_launch_elsewhere_is_refused_with_the_same_words_as_one_here() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    pc.wait_for_offer("server", 12);
    let (_root, mcp) = pc.root("full");

    let here = launched(&mcp, led("Unsaid", json!({"new_workspace": "w"})));
    let there = launched(&mcp, led("Unsaid", json!({"machine": "server"})));

    assert_eq!(refused(&here), refused(&there));
    assert!(server.agents().is_empty(), "{:#?}", server.agents());
    assert_eq!(workspaces(&server), json!([]));
}

#[test]
fn a_bot_s_refused_launch_says_what_the_main_checkout_is_on() {
    let (_hub, pc, server) = machines();
    let (_forge, _, _) = forge(&pc);
    pc.git(&pc.folder(), &["fetch", "--quiet", "origin"]);
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");
    let asked = |project: &str, more: Value| {
        let mut args = led("Unsaid", more);
        args["project"] = project.into();
        args["task"] = task.into();
        let answer = mcp.call("agent_launch", args);
        refused(&answer).to_owned()
    };

    let here = asked("app", json!({"new_workspace": "w"}));

    assert!(
        here.contains(
            "the main checkout of app as it is (now on feat/export, 2 commits behind origin/main \
             as last fetched)"
        ),
        "{here}"
    );
    // The same words for that place on another machine, and for a project only that one has.
    assert_eq!(asked("app", json!({"machine": "server"})), here);
    let site = asked("site", json!({"new_workspace": "w"}));
    let place = |text: &str| {
        let at = text.find(" (now on ").unwrap();
        let end = at + text[at..].find(')').unwrap() + 1;
        format!("{}{}", &text[..at], &text[end..])
    };
    assert_eq!(place(&site), place(&here).replace("app", "site"));
    assert_eq!(workspaces(&server), json!([]));
}

#[test]
fn a_launch_from_the_base_starts_at_the_forge_s_commit_wherever_it_runs() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    pc.wait_for_offer("server", 12);
    let (_, main, release) = forge(&pc);
    let (_root, mcp) = pc.root("full");

    done(&launched(
        &mcp,
        led("Here", json!({"new_workspace": "w", "base": "base branch"})),
    ));
    done(&launched(
        &mcp,
        led("There", json!({"machine": "server", "base": "base branch"})),
    ));
    done(&launched(
        &mcp,
        led(
            "Release",
            json!({"machine": "server", "base": "release", "branch": "fix/notes"}),
        ),
    ));

    assert_eq!(on(&pc, "Here"), (main.clone(), String::new()));
    assert_eq!(on(&server, "There"), (main, String::new()));
    assert_eq!(on(&server, "Release"), (release, String::new()));
    // On a branch of its own, never the base's name.
    let branch = |title: &str| {
        let folder = folder_of(&titled(&server, title));
        server.git(&folder, &["branch", "--show-current"])
    };
    assert_eq!(branch("There"), "there");
    assert_eq!(branch("Release"), "fix/notes");
    // What it started from is its base there, as it is here.
    let base = |title: &str| {
        let name = titled(&server, title)["workspace"].clone();
        let asked = json!({"project": "app", "name": name});
        let shown = server.user.call("workspace.show", asked).unwrap();
        shown["repositories"][0]["base"]["branch"].clone()
    };
    assert_eq!(base("There"), "main");
    assert_eq!(base("Release"), "release");
    // The caller's place is not touched, and nothing of the sending stays in it.
    let place = pc.folder();
    assert_eq!(pc.git(&place, &["branch", "--show-current"]), "feat/export");
    assert_eq!(
        pc.git(&place, &["for-each-ref", "refs/flottille/outgoing"]),
        ""
    );
}

#[test]
fn a_launch_from_the_place_as_it_is_brings_its_branch_and_its_changes() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    pc.wait_for_offer("server", 12);
    let place = pc.folder();
    std::fs::write(place.join(".env"), "KEY=1\n").unwrap();
    let state = || {
        [
            pc.git(&place, &["status", "--porcelain"]),
            pc.git(&place, &["rev-parse", "HEAD"]),
            pc.git(&place, &["branch", "--show-current"]),
            pc.git(&place, &["stash", "list"]),
        ]
    };
    let before = state();
    let (_root, mcp) = pc.root("full");

    done(&launched(
        &mcp,
        led("Here", json!({"new_workspace": "w", "base": "as it is"})),
    ));
    done(&launched(
        &mcp,
        led("There", json!({"machine": "server", "base": "as it is"})),
    ));

    for (machine, title) in [(&pc, "Here"), (&server, "There")] {
        let folder = folder_of(&titled(machine, title));
        let read = |file: &str| std::fs::read_to_string(folder.join(file)).ok();
        assert_eq!(
            machine.git(&folder, &["rev-parse", "HEAD"]),
            before[1],
            "{title}"
        );
        assert_eq!(
            machine.git(&folder, &["status", "--porcelain"]),
            before[0],
            "{title}"
        );
        assert_eq!(read("a.txt").as_deref(), Some("a, changed\n"), "{title}");
        assert_eq!(read("new.txt").as_deref(), Some("new\n"), "{title}");
        // An ignored file is no change: it stays where it is.
        assert_eq!(read(".env"), None, "{title}");
    }
    let here = folder_of(&titled(&pc, "Here"));
    assert_eq!(pc.git(&here, &["branch", "--show-current"]), "w");
    // The caller's own files, branch and stash are as they were.
    assert_eq!(state(), before);
    assert_eq!(
        pc.git(&place, &["for-each-ref", "refs/flottille/outgoing"]),
        ""
    );

    // Its branch is a new one: one that is there already is not started again.
    pc.git(&place, &["branch", "taken"]);
    let there_already = |more: Value| {
        let mut args = led("Taken", more);
        args["base"] = "as it is".into();
        args["branch"] = "taken".into();
        let answer = launched(&mcp, args);
        let text = refused(&answer);
        assert!(text.contains("the branch taken already exists"), "{text}");
    };
    there_already(json!({"new_workspace": "again"}));
    there_already(json!({"machine": "server"}));
    assert!(server.agents().iter().all(|a| a["title"] != "Taken"));
}

#[test]
fn a_launch_from_a_base_that_cannot_be_fetched_says_so() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    pc.wait_for_offer("server", 12);
    let (bare, _, _) = forge(&pc);
    let last = pc.git(&pc.folder(), &["rev-parse", "origin/main"]);
    std::fs::rename(&bare, pc.user.path("gone.git")).unwrap();
    let (_root, mcp) = pc.root("full");

    let here = launched(
        &mcp,
        led("Here", json!({"new_workspace": "w", "base": "base branch"})),
    );
    let there = launched(
        &mcp,
        led("There", json!({"machine": "server", "base": "base branch"})),
    );

    for answer in [&here, &there] {
        let text = done(answer);
        assert!(text.contains("origin could not be fetched"), "{text}");
        assert!(
            text.contains("started from origin/main as last fetched"),
            "{text}"
        );
        assert!(text.contains(short(&last)), "{text}");
        assert!(!text.contains("fetched now"), "{text}");
    }
    assert_eq!(on(&pc, "Here").0, last);
    assert_eq!(on(&server, "There").0, last);

    // A branch neither the forge nor the repository has starts nothing.
    let answer = launched(
        &mcp,
        led("Nowhere", json!({"new_workspace": "n", "base": "nowhere"})),
    );
    assert!(
        refused(&answer).contains("nowhere is not a branch"),
        "{}",
        answer.text
    );
    let answer = launched(
        &mcp,
        led("Nowhere", json!({"machine": "server", "base": "nowhere"})),
    );
    assert!(
        refused(&answer).contains("nowhere is not a branch"),
        "{}",
        answer.text
    );
}

#[test]
fn a_launch_says_what_it_started_from() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    pc.wait_for_offer("server", 12);
    let (_, main, _) = forge(&pc);
    let place = pc.git(&pc.folder(), &["rev-parse", "HEAD"]);
    let from_base = format!("main at {}, fetched now", short(&main));
    let as_it_is = format!(
        "feat/export at {} as it was, with 2 uncommitted files",
        short(&place)
    );
    let (_root, mcp) = pc.root("full");
    for (title, more, said) in [
        (
            "A",
            json!({"new_workspace": "a", "base": "base branch"}),
            &from_base,
        ),
        (
            "B",
            json!({"new_workspace": "b", "base": "as it is"}),
            &as_it_is,
        ),
        (
            "C",
            json!({"machine": "server", "base": "base branch"}),
            &from_base,
        ),
        (
            "D",
            json!({"machine": "server", "base": "as it is"}),
            &as_it_is,
        ),
    ] {
        let answer = launched(&mcp, led(title, more));
        assert!(done(&answer).contains(said), "{said}: {}", answer.text);
    }

    // Held, its card says it too, here and there.
    let (_asking, mcp) = pc.root("ask");
    let held = |machine: &Machine, title: &str, more: Value| {
        done(&launched(&mcp, led(title, more)));
        let requests = machine.requests();
        let request = requests
            .iter()
            .find(|r| r["says"].to_string().contains(title));
        request.unwrap_or_else(|| panic!("{requests:#?}"))["says"].to_string()
    };
    let here = held(
        &pc,
        "Held here",
        json!({"new_workspace": "h", "base": "as it is"}),
    );
    assert!(here.contains("this agent's place as it is"), "{here}");
    assert!(here.contains("on feat/export"), "{here}");
    assert!(here.contains(short(&place)), "{here}");
    assert!(here.contains("2 uncommitted files"), "{here}");
    let fetched = held(
        &pc,
        "Held base",
        json!({"new_workspace": "hb", "base": "base branch"}),
    );
    assert!(
        fetched.contains(&format!("({} as last fetched)", short(&main))),
        "{fetched}"
    );
    let there = held(
        &server,
        "Held there",
        json!({"machine": "server", "base": "base branch"}),
    );
    assert!(there.contains(&from_base), "{there}");
    assert!(!there.contains("its uncommitted changes"), "{there}");
}

#[test]
fn a_branch_nobody_named_is_never_gone_on_with_here_nor_elsewhere() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    pc.wait_for_offer("server", 12);
    let (_, _, _) = forge(&pc);
    let place = pc.folder();
    pc.git(&place, &["branch", "old", "main"]);
    let old = pc.git(&place, &["rev-parse", "old"]);
    let (_root, mcp) = pc.root("full");

    let here = launched(
        &mcp,
        led(
            "Old",
            json!({"new_workspace": "old", "base": "base branch"}),
        ),
    );
    let there = launched(
        &mcp,
        led("Old", json!({"machine": "server", "base": "base branch"})),
    );

    assert!(
        refused(&here).contains("the branch old already exists in .: choose another"),
        "{}",
        here.text
    );
    assert_eq!(refused(&here), refused(&there));
    assert!(server.agents().is_empty(), "{:#?}", server.agents());

    // Named, it is gone on with.
    let answer = launched(
        &mcp,
        led(
            "Old",
            json!({"machine": "server", "base": "base branch", "branch": "old"}),
        ),
    );
    assert!(done(&answer).contains(short(&old)), "{}", answer.text);
    assert_eq!(on(&server, "Old").0, old);
}

#[test]
fn a_card_says_the_branch_gone_on_with_and_asks_nothing_known_to_be_refused() {
    let (_hub, pc, server) = pc_and_server(server_user(None), Some(""));
    pc.wait_for_offer("server", 12);
    let place = pc.folder();
    pc.git(&place, &["branch", "fix/notes", "main"]);
    let notes = pc.git(&place, &["rev-parse", "fix/notes"]);
    let (_root, mcp) = pc.root("ask");
    let named = |base: &str, branch: &str| {
        led(
            "Notes",
            json!({"new_workspace": "notes", "base": base, "branch": branch}),
        )
    };

    // It is there: no start from the base is said.
    done(&launched(&mcp, named("base branch", "fix/notes")));
    let says = pc.requests()[0]["says"].to_string();
    assert!(
        says.contains(&format!(
            "It goes on from the branch fix/notes, which is there already, at {}",
            short(&notes)
        )),
        "{says}"
    );
    assert!(!says.contains("fetched once allowed"), "{says}");
    let asked = pc.requests().len();

    // A branch that is there, one a checkout is on, and a checkout on no branch.
    let answer = launched(&mcp, named("as it is", "fix/notes"));
    assert!(
        refused(&answer).contains("already exists"),
        "{}",
        answer.text
    );
    let answer = launched(&mcp, named("base branch", "feat/export"));
    assert!(
        refused(&answer).contains("is checked out in"),
        "{}",
        answer.text
    );
    pc.git(&place, &["checkout", "--quiet", "--detach"]);
    for more in [
        json!({"new_workspace": "notes", "base": "as it is"}),
        json!({"machine": "server", "base": "as it is"}),
    ] {
        let answer = launched(&mcp, led("Notes", more));
        assert!(
            refused(&answer).contains("is not on a branch"),
            "{}",
            answer.text
        );
    }
    assert_eq!(pc.requests().len(), asked, "{:#?}", pc.requests());
    assert!(no_request(&server), "{:#?}", server.requests());
}

#[test]
fn a_tree_taken_out_of_full_while_its_place_is_read_starts_nothing_in_full() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    pc.wait_for_offer("server", 12);
    // A filter of the user's holds the reading of the place until the test lets it go.
    let place = pc.folder();
    let (reading, hold) = (pc.user.path("reading"), pc.user.path("hold"));
    std::fs::write(&hold, "").unwrap();
    let script = pc.user.path("slow.sh");
    std::fs::write(
        &script,
        format!(
            "touch {}\nwhile [ -e {} ]; do sleep 0.1; done\ncat\n",
            reading.display(),
            hold.display()
        ),
    )
    .unwrap();
    pc.git(
        &place,
        &[
            "config",
            "filter.slow.clean",
            &format!("sh {}", script.display()),
        ],
    );
    std::fs::write(place.join(".gitattributes"), "slow.txt filter=slow\n").unwrap();
    std::fs::write(place.join("slow.txt"), "slow\n").unwrap();
    let (root, mcp) = pc.root("full");

    std::thread::scope(|scope| {
        let launching = scope.spawn(|| {
            launched(
                &mcp,
                led("Slow", json!({"machine": "server", "base": "as it is"})),
            )
        });
        eventually("the place being read", || reading.exists());
        pc.user
            .call("agent.mode", json!({"agent": root, "mode": "auto"}))
            .unwrap();
        std::fs::remove_file(&hold).unwrap();
        done(&launching.join().unwrap());
    });

    assert_eq!(titled(&server, "Slow")["gate_mode"], "auto");
}

/// A bot's launch in the server's project `site`, as `caller`'s machine sends it, `launch` naming it.
fn sent_by_bot(caller: &str, workspace: &str, launch: Value) -> MachineMessage {
    let args = json!({"kind": "led", "project": "site", "task": 1, "title": workspace,
        "brief": "Do the work.", "provider": "claude", "new_workspace": workspace,
        "launch": launch});
    MachineMessage::Call(Box::new(Call {
        id: launch["id"].as_str().unwrap().into(),
        launch: String::new(),
        caller: caller.into(),
        agent: caller.into(),
        tool: "agent_launch".into(),
        arguments: args.to_string(),
        project: String::new(),
        title: String::new(),
        tree: caller.into(),
        mode: "full".into(),
        switch: None,
        tools: vec!["agent_launch".into()],
        bot: Some(BotScope {
            home_of_before: String::new(),
            all: true,
            projects: Vec::new(),
            tasks: Vec::new(),
        }),
    }))
}

#[test]
fn a_launch_of_a_version_before_without_the_choice_is_taken() {
    let (_hub, pc, server) = machines();
    let (ada, _mcp): (String, Mcp) = bot(&pc, "full", json!(["app", "site"]));
    let key: PathBuf = pc.stand_in();
    let answer = |message: MachineMessage| {
        let key: &Path = &key;
        sent_with(key, &server, vec![message]).remove(0)
    };

    // With its code: the message says nothing of where it starts.
    let mut asked = launch_ask("l1", &ada);
    asked.mode = "full".into();
    let taken = answer(MachineMessage::Launch(Box::new(asked))).unwrap();
    assert_eq!(taken["state"], "accepted", "{taken}");

    // In a project only the server has: its call has no `base`, and does not say it knows one.
    let taken = answer(sent_by_bot(&ada, "before", json!({"id": "call-1"}))).unwrap();
    let text = taken["text"].as_str().unwrap();
    assert!(text.contains("Started a session as your child"), "{taken}");
    assert_eq!(titled(&server, "before")["workspace"], "before");
    // A machine that knows it is refused as one here is.
    let launch = json!({"id": "call-2", "chosen": true});
    let taken = answer(sent_by_bot(&ada, "since", launch)).unwrap();
    let text = taken["text"].as_str().unwrap();
    assert!(
        text.starts_with("refused: say in base where the session's new workspace starts"),
        "{taken}"
    );
    assert!(server.agents().iter().all(|a| a["title"] != "since"));
}

#[test]
fn a_bot_in_a_project_of_another_machine_starts_from_its_checkout_as_it_is() {
    let (_hub, pc, server) = machines();
    let site = server.user.path("work/site");
    std::fs::write(site.join("draft.md"), "draft\n").unwrap();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");
    let mut args = led(
        "Drafts",
        json!({"new_workspace": "drafts", "base": "as it is"}),
    );
    args["project"] = "site".into();
    args["task"] = task.into();

    let answer = mcp.call("agent_launch", args);

    let text = passed(&answer);
    assert!(text.contains("with 1 uncommitted file"), "{text}");
    let folder = folder_of(&titled(&server, "Drafts"));
    assert_eq!(
        std::fs::read_to_string(folder.join("draft.md")).unwrap(),
        "draft\n"
    );
}
