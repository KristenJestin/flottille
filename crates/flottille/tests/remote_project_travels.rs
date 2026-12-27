//! A project travels with a launch to another machine (`docs/remote.md`, "Which project", "What
//! travels"): the receiving machine recognises the project by its repositories, whatever its name
//! or folder, or makes it from the code that came, never from a remote; the caller's settings
//! travel with each launch to a project Flottille made, never over one the user registered. A hub
//! served in the test on 127.0.0.1 and daemons, each with its own temporary HOME and XDG folders,
//! in-memory keyring and fake agents; throwaway repositories.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::remote_launch::{
    Machine, allowing, done, eventually, folder_of, launched, pair, pc_and_server, prompted,
    refused, runner_user, server_user, sign_in, titled,
};

/// Waits until `pc` sees the server offer Claude, signed in.
fn signed_in_there(pc: &Machine) {
    eventually("server's agents", || {
        pc.seen("server")["offers"]["agents"]
            .as_array()
            .is_some_and(|agents| agents.iter().any(|agent| agent == "claude"))
    });
}

/// The projects of `machine`, by name.
fn projects(machine: &Machine) -> Vec<Value> {
    machine.user.call("project.list", json!({})).unwrap()["projects"]
        .as_array()
        .unwrap()
        .clone()
}

fn project(machine: &Machine, name: &str) -> Value {
    machine
        .user
        .call("project.show", json!({"name": name}))
        .unwrap()
}

fn names(machine: &Machine) -> Vec<String> {
    projects(machine)
        .iter()
        .map(|project| project["name"].as_str().unwrap().to_owned())
        .collect()
}

/// The project `name` of `machine` registered by hand, its one repository at `folder`, with
/// `more` lines.
fn register_as(machine: &Machine, name: &str, folder: &Path, more: &str) {
    let text = format!(
        "folder = \"{}\"\nworkspaces_root = \"{}\"\nbranch_prefix = \"\"\n{more}\n\
         [[repositories]]\npath = \".\"\nbase = [\"main\"]\n",
        folder.display(),
        machine.user.path(&format!("work/{name}-work")).display()
    );
    machine.user.write_project_file(name, &text);
    machine.user.call("project.list", json!({})).unwrap();
}

/// A led session started on the server by a root of `pc` in Auto, the server's judge allowing
/// it: the session there.
fn led_there(pc: &Machine, server: &Machine, title: &str) -> Value {
    let (_root, mcp) = pc.root("auto");
    done(&launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": title,
            "brief": format!("{title}, whole.")}),
    ));
    titled(server, title)
}

fn there_folder(server: &Machine, name: &str) -> PathBuf {
    server.user.path(&format!("data/flottille/projects/{name}"))
}

#[test]
fn a_launch_to_a_machine_without_the_project_makes_it_there_from_the_bundle() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    no_branch_prefix(&pc);
    signed_in_there(&pc);
    assert!(names(&server).is_empty());

    let session = led_there(&pc, &server, "Finish the export");

    // The project made in the folder for projects from other machines, marked as made from pc,
    // by its machine's key.
    let made = project(&server, "app");
    let folder = there_folder(&server, "app");
    assert_eq!(made["folder"], folder.to_str().unwrap(), "{made:#}");
    assert_eq!(made["from_machine"], pc.this()["key"], "{made:#}");
    assert_eq!(session["project"], "app");
    // Its repository cloned from the bundle: pc's commits are there.
    let log = server.git(&folder, &["log", "--format=%s", "--all"]);
    assert!(log.contains("first") && log.contains("b"), "{log}");
    // The session's workspace on the caller's branch, with its uncommitted work.
    let there = folder_of(&session);
    assert_eq!(
        server.git(&there, &["branch", "--show-current"]),
        "feat/export"
    );
    assert_eq!(
        std::fs::read_to_string(there.join("new.txt")).unwrap(),
        "new\n"
    );
    prompted(&server, "Finish the export, whole.");
    // The project is on the server's side of the list as pc sees it.
    eventually("app offered by server", || {
        pc.seen("server")["offers"]["projects"]
            .as_array()
            .is_some_and(|projects| projects.iter().any(|project| project["name"] == "app"))
    });
}

/// A session led from `pc`'s branch `branch`, its uncommitted work with it, in the project
/// `project` the server makes for it: the session's workspace there and the branch it is on.
fn led_from(pc: &Machine, server: &Machine, branch: &str, project: &str) -> (String, String) {
    no_branch_prefix(pc);
    signed_in_there(pc);
    assert_eq!(
        pc.git(&pc.folder(), &["branch", "--show-current"]),
        branch,
        "the caller's place"
    );

    let session = led_there(pc, server, "Finish the export");

    assert_eq!(session["project"], project, "{session:#}");
    let there = folder_of(&session);
    assert!(there.join("a.txt").exists() && there.join("new.txt").exists());
    (
        session["workspace"].as_str().unwrap().to_owned(),
        server.git(&there, &["branch", "--show-current"]),
    )
}

#[test]
fn a_launch_from_main_to_a_machine_without_the_project_starts() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    pc.git(&pc.folder(), &["checkout", "--quiet", "main"]);

    let (workspace, _) = led_from(&pc, &server, "main", "app");

    // `main` names the project folder: no workspace is called that (`docs/workspaces.md`).
    assert_eq!(workspace, "main-2");
}

/// Two repositories of one content share their root commit only when both were committed in the
/// same second: here they never do, the order that made a launch from `main` fail now and then
/// (#2188).
#[test]
fn a_launch_from_main_starts_beside_another_repository_of_the_project_s_name() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    let repo = server.folder();
    server.user.git_init(&repo);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    server.git(&repo, &["add", "."]);
    server.git(&repo, &["commit", "--quiet", "-m", "another first"]);
    server.register("");
    pc.git(&pc.folder(), &["checkout", "--quiet", "main"]);

    let (workspace, _) = led_from(&pc, &server, "main", "app-2");

    assert_eq!(workspace, "main-2");
}

#[test]
fn a_launch_from_the_branch_a_new_repository_starts_on_there_starts() {
    let user = server_user(allowing());
    let settings = user.path("gitconfig");
    std::fs::write(&settings, "[init]\n\tdefaultBranch = trunk\n").unwrap();
    let user = user.with_env("GIT_CONFIG_GLOBAL", settings.to_str().unwrap());
    let (_hub, pc, server) = pc_and_server(user, None);
    pc.git(&pc.folder(), &["checkout", "--quiet", "-b", "trunk"]);

    let (workspace, branch) = led_from(&pc, &server, "trunk", "app");

    // The repository made there is on `trunk`, with no commit yet: git puts no worktree on it.
    assert_eq!(
        (workspace.as_str(), branch.as_str()),
        ("trunk-2", "trunk-2")
    );
}

#[test]
fn the_project_is_recognised_by_its_repositories_whatever_its_name() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    // The server has pc's repository as `ledger`, in a folder of its own, and an `app` that is
    // another repository altogether.
    let ledger = server.user.path("elsewhere/ledger");
    server.git(
        &server.user.path(""),
        &[
            "clone",
            "--quiet",
            pc.folder().to_str().unwrap(),
            ledger.to_str().unwrap(),
        ],
    );
    register_as(&server, "ledger", &ledger, "");
    let other = server.user.path("elsewhere/app");
    server.user.git_init(&other);
    std::fs::write(other.join("x.txt"), "x\n").unwrap();
    server.git(&other, &["add", "."]);
    server.git(&other, &["commit", "--quiet", "-m", "unrelated"]);
    register_as(&server, "app", &other, "");
    signed_in_there(&pc);

    let session = led_there(&pc, &server, "Ledger work");

    // In `ledger`: no project made, and `app`, another repository, left alone.
    assert_eq!(session["project"], "ledger", "{session:#}");
    let mut listed = names(&server);
    listed.sort();
    assert_eq!(listed, ["app", "ledger"]);
    let there = folder_of(&session);
    assert!(
        there.starts_with(server.user.path("work/ledger-work")),
        "{there:?}"
    );
    assert_eq!(
        std::fs::read_to_string(there.join("new.txt")).unwrap(),
        "new\n"
    );
    // The launch's commits came into ledger's repository, never into the other.
    assert_eq!(
        server.git(&other, &["log", "--format=%s", "--all"]),
        "unrelated"
    );
}

#[test]
fn a_project_that_never_answers_is_not_made_a_second_time() {
    let user = server_user(allowing());
    let ledger = user.path("elsewhere/ledger");
    let user = user
        .with_env("FLOTTILLE_TEST_HUNG_FOLDER", ledger.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", "2000")
        .with_env("FLOTTILLE_TEST_AGAIN_MS", "300");
    let (_hub, pc, server) = pc_and_server(user, None);
    server.git(
        &server.user.path(""),
        &[
            "clone",
            "--quiet",
            pc.folder().to_str().unwrap(),
            ledger.to_str().unwrap(),
        ],
    );
    register_as(&server, "ledger", &ledger, "");
    signed_in_there(&pc);
    let hangs = ledger.join(".hangs");
    let made = std::process::Command::new("mkfifo").arg(&hangs).status();
    assert!(made.unwrap().success());
    let (_root, mcp) = pc.root("auto");

    let answer = launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": "Ledger work",
            "brief": "Ledger work, whole."}),
    );

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("the project ledger"),
        "{}",
        answer.text
    );
    assert!(answer.text.contains("launch it again"), "{}", answer.text);
    assert_eq!(names(&server), ["ledger"], "a second copy was made");
    let mut open = std::fs::OpenOptions::new();
    drop(open.read(true).write(true).open(&hangs).unwrap());
    std::fs::remove_file(&hangs).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let session = led_there(&pc, &server, "Ledger again");
    assert_eq!(session["project"], "ledger", "{session:#}");
}

/// `pc`'s repository as the user has it on `server`, whole, in the project `name` they registered
/// by hand, its `origin` at `address`.
fn added_by_hand(pc: &Machine, server: &Machine, name: &str, address: &str) {
    let folder = server.user.path(&format!("elsewhere/{name}"));
    server.git(
        &server.user.path(""),
        &[
            "clone",
            "--quiet",
            pc.folder().to_str().unwrap(),
            folder.to_str().unwrap(),
        ],
    );
    server.git(&folder, &["remote", "set-url", "origin", address]);
    register_as(server, name, &folder, "");
}

fn origin(machine: &Machine, address: &str) {
    machine.git(&machine.folder(), &["remote", "add", "origin", address]);
}

/// The remotes of each project a list of `remote.sessions` holds.
fn remotes(list: &Value) -> Vec<Value> {
    list["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|project| project["remotes"].clone())
        .collect()
}

#[test]
fn a_project_added_by_hand_is_recognised_whatever_the_case_of_its_address() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    origin(&pc, "https://forge.invalid/Acme/App.git");
    // Under another name: only its address and its root say it is the same.
    added_by_hand(&pc, &server, "ledger", "git@forge.invalid:acme/app.git");
    signed_in_there(&pc);

    let session = led_there(&pc, &server, "Any case");

    assert_eq!(session["project"], "ledger", "{session:#}");
    assert_eq!(names(&server), ["ledger"]);
    // The lists of the machines say it is one project too: one row in the sidebar.
    eventually("one project on both", || {
        let listed = pc.user.call("remote.sessions", json!({})).unwrap();
        let here = remotes(&listed);
        listed["machines"]
            .as_array()
            .is_some_and(|machines| machines.iter().any(|there| remotes(there) == here))
            && here == [json!(["forge.invalid/acme/app"])]
    });
}

#[test]
fn a_project_of_the_same_name_and_root_is_recognised_with_another_address() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    // An alias of the SSH configuration, which only that machine can read.
    origin(&pc, "git@work-alias:acme/app.git");
    added_by_hand(&pc, &server, "app", "https://forge.invalid/acme/app.git");
    signed_in_there(&pc);

    let session = led_there(&pc, &server, "An alias");

    assert_eq!(session["project"], "app", "{session:#}");
    assert_eq!(names(&server), ["app"]);
}

#[test]
fn a_project_at_the_launch_s_address_goes_before_one_of_its_name() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    origin(&pc, "https://forge.invalid/acme/app.git");
    // A fork of it has its name, and its root.
    added_by_hand(&pc, &server, "app", "https://forge.invalid/other/app.git");
    added_by_hand(&pc, &server, "ledger", "git@forge.invalid:acme/app");
    signed_in_there(&pc);

    let session = led_there(&pc, &server, "Not the fork");

    assert_eq!(session["project"], "ledger", "{session:#}");
}

/// `pc`'s repository made again as a clone of its last commit alone, on the same branch.
fn made_shallow(pc: &Machine) {
    let whole = pc.user.path("whole");
    std::fs::rename(pc.folder(), &whole).unwrap();
    pc.git(
        &pc.user.path(""),
        &[
            "clone",
            "--quiet",
            "--depth",
            "1",
            &format!("file://{}", whole.display()),
            pc.folder().to_str().unwrap(),
        ],
    );
    std::fs::write(pc.folder().join("new.txt"), "new\n").unwrap();
}

#[test]
fn a_shallow_clone_gives_no_false_root() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    let address = "https://forge.invalid/acme/app.git";
    added_by_hand(&pc, &server, "app", address);
    made_shallow(&pc);
    pc.git(&pc.folder(), &["remote", "set-url", "origin", address]);
    signed_in_there(&pc);

    let session = led_there(&pc, &server, "From a shallow clone");

    // Its address says it is `app`, which has what the clone lacks.
    assert_eq!(session["project"], "app", "{session:#}");
    assert_eq!(names(&server), ["app"]);
    let there = folder_of(&session);
    assert_eq!(
        std::fs::read_to_string(there.join("new.txt")).unwrap(),
        "new\n"
    );
    assert_eq!(server.git(&there, &["log", "--format=%s"]), "b\nfirst");
}

#[test]
fn a_whole_clone_is_recognised_by_a_shallow_one_there() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    let address = "https://forge.invalid/acme/app.git";
    let folder = server.user.path("elsewhere/app");
    server.git(
        &server.user.path(""),
        &[
            "clone",
            "--quiet",
            "--depth",
            "1",
            &format!("file://{}", pc.folder().display()),
            folder.to_str().unwrap(),
        ],
    );
    server.git(&folder, &["remote", "set-url", "origin", address]);
    register_as(&server, "app", &folder, "");
    origin(&pc, address);
    signed_in_there(&pc);

    let session = led_there(&pc, &server, "To a shallow clone");

    assert_eq!(session["project"], "app", "{session:#}");
    assert_eq!(names(&server), ["app"]);
}

#[test]
fn a_shallow_clone_goes_to_no_machine_without_the_project_and_makes_nothing_there() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    made_shallow(&pc);
    signed_in_there(&pc);
    let (_root, mcp) = pc.root("auto");

    let answer = launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": "No history",
            "brief": "No history, whole."}),
    );

    let why = refused(&answer);
    assert!(why.contains("git fetch --unshallow"), "{why}");
    assert!(names(&server).is_empty(), "{:?}", names(&server));
}

#[test]
fn the_project_settings_travel_and_are_updated_at_each_launch() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    pc.register("rules = \"Small commits.\"\n[tasks.hello]\nline = \"echo hi\"\n");
    signed_in_there(&pc);
    // Rules are the user's to set, as `set_rules` is: the user allows each launch that sets them.
    let first = held_there(&pc, &server, "auto", "First");
    approved(&server, &first);
    eventually("the first settings laid", || {
        project(&server, "app")["rules"] == "Small commits."
    });
    let made = project(&server, "app");
    assert_eq!(made["tasks"]["hello"]["line"], "echo hi", "{made:#}");
    // The server's own setting of it, which no launch changes.
    let file = server.user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("max_children = 12\n"), "{text}");
    std::fs::write(
        &file,
        text.replace("max_children = 12\n", "max_children = 3\n"),
    )
    .unwrap();

    pc.register("rules = \"Tiny commits.\"\n");
    let second = held_there(&pc, &server, "auto", "Second");
    approved(&server, &second);
    eventually("the second settings laid", || {
        project(&server, "app")["rules"] == "Tiny commits."
    });

    let updated = project(&server, "app");
    assert!(updated["tasks"].get("hello").is_none(), "{updated:#}");
    assert_eq!(updated["max_children"], 3, "{updated:#}");
    assert_eq!(updated["folder"], made["folder"]);
    assert_eq!(names(&server), ["app"]);
}

/// The user of `server` allows `request`.
fn approved(server: &Machine, request: &Value) {
    server
        .user
        .call(
            "approval.approve",
            json!({"number": request["number"].as_u64().unwrap()}),
        )
        .unwrap();
}

#[test]
fn a_project_registered_by_hand_keeps_its_own_settings() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some("rules = \"Ours.\""));
    pc.register("rules = \"Theirs.\"\n[tasks.hello]\nline = \"echo hi\"\n");
    signed_in_there(&pc);

    led_there(&pc, &server, "Kept");

    let kept = project(&server, "app");
    assert_eq!(kept["rules"], "Ours.", "{kept:#}");
    assert!(
        kept.get("tasks")
            .is_none_or(|tasks| tasks.get("hello").is_none())
    );
    assert!(kept.get("from_machine").is_none(), "{kept:#}");
}

#[test]
fn nothing_is_cloned_from_a_remote_and_no_file_is_copied() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    // A remote that leads nowhere: anything fetched from it would fail.
    pc.git(
        &pc.folder(),
        &[
            "remote",
            "add",
            "origin",
            "https://forge.invalid/acme/app.git",
        ],
    );
    // An ignored file of the caller's: it stays there.
    std::fs::write(pc.folder().join(".env"), "TOKEN=kept-here\n").unwrap();
    no_branch_prefix(&pc);
    signed_in_there(&pc);

    let session = led_there(&pc, &server, "No remote");

    let folder = there_folder(&server, "app");
    assert_eq!(server.git(&folder, &["remote"]), "", "a remote was set");
    assert!(!folder.join(".env").exists(), "an ignored file travelled");
    assert!(!folder_of(&session).join(".env").exists());
    assert!(
        !server.log().contains("forge.invalid"),
        "the remote was reached: {}",
        server.log()
    );
}

/// The launches `machine` keeps, those it sent (`out`) or was sent (`in`).
fn launches(machine: &Machine, way: &str) -> usize {
    crate::remote_bot_writes::store(machine)
        .launches(way, None, flottille_core::store::LaunchFilter::All)
        .unwrap()
        .len()
}

#[test]
fn a_launch_whose_code_never_comes_leaves_nothing_and_says_so() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    signed_in_there(&pc);
    // What a partial clone lacks is on its remote: its code cannot be sent.
    let partial = ["config", "remote.origin.promisor", "true"];
    pc.git(&pc.folder(), &partial);
    let (_root, mcp) = pc.root("auto");
    let ask = json!({"kind": "led", "base": "as it is", "machine": "server", "title": "No code",
        "brief": "No code, whole."});

    let answer = launched(&mcp, ask.clone());

    let why = refused(&answer);
    assert!(why.contains("could not be sent to server"), "{why}");
    assert!(why.contains("is a partial clone"), "{why}");
    eventually("the project made for it is gone", || {
        names(&server).is_empty()
    });
    assert!(!there_folder(&server, "app").exists());
    assert_eq!((launches(&pc, "out"), launches(&server, "in")), (0, 0));

    // Its name is free: the next one takes it.
    pc.git(
        &pc.folder(),
        &["config", "--unset", "remote.origin.promisor"],
    );
    done(&launched(&mcp, ask));
    assert_eq!(titled(&server, "No code")["project"], "app");
    assert_eq!(names(&server), ["app"]);
    // It was told once, by the answer of its call.
    assert!(
        !pc.prompts()
            .iter()
            .any(|prompt| prompt.contains("call-answered")),
        "{:#?}",
        pc.prompts()
    );
}

#[test]
fn a_launch_left_without_its_code_by_a_version_before_is_swept_with_its_project() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    let key = pc.stand_in();
    let mut left = crate::remote_launch::launch_ask("left", "root1");
    left.identities = vec![flottille_link::RepositoryIdentity {
        path: ".".into(),
        roots: vec!["1".repeat(40)],
        url: None,
    }];
    let ask = flottille_link::MachineMessage::Launch(Box::new(left));
    let answers = crate::remote_launch::sent_with(&key, &server, vec![ask]);
    assert!(answers[0].is_ok(), "{answers:?}");
    assert_eq!(names(&server), ["app"]);
    assert!(!there_folder(&server, "app").exists());

    crate::remote_launch::changed_while_stopped(&server, "UPDATE launches SET at = 0;");

    eventually("the launch and its project swept", || {
        names(&server).is_empty() && launches(&server, "in") == 0
    });
}

#[test]
fn a_second_launch_takes_the_project_the_first_one_made() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    signed_in_there(&pc);

    let first = led_there(&pc, &server, "The first");
    let second = led_there(&pc, &server, "The second");

    assert_eq!(first["project"], "app", "{first:#}");
    assert_eq!(second["project"], "app", "{second:#}");
    assert_eq!(names(&server), ["app"]);
}

/// The launch `pc`'s root in `mode` sends to the server, held there for the user: the request.
fn held_there(pc: &Machine, server: &Machine, mode: &str, title: &str) -> Value {
    let before = server.requests().len();
    let (_root, mcp) = pc.root(mode);
    done(&launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": title,
            "brief": format!("{title}, whole.")}),
    ));
    let requests = server.requests();
    assert_eq!(
        requests.len(),
        before + 1,
        "{requests:#?}\n{}",
        server.log()
    );
    requests
        .into_iter()
        .max_by_key(|request| request["number"].as_u64())
        .unwrap()
}

#[test]
fn a_travelled_sudo_task_makes_the_launch_the_user_s_to_decide() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    pc.register("[tasks.install]\nline = \"sudo make install\"\n");
    signed_in_there(&pc);

    // In Auto, the server's judge would allow it: a line that would be base to run is the user's.
    let request = held_there(&pc, &server, "auto", "Install");

    assert_eq!(request["class"], "base", "{request:#}");
    let card = request.to_string();
    assert!(card.contains("sudo make install"), "{card}");
    assert!(card.contains("the line it sets"), "{card}");
    assert!(
        server.user.judge_received().is_empty(),
        "the judge was asked of a base launch"
    );
    // Nothing of the task is laid while the user has not answered.
    let made = project(&server, "app");
    assert!(
        made.get("tasks")
            .is_none_or(|tasks| tasks.get("install").is_none()),
        "{made:#}"
    );
}

#[test]
fn every_travelled_line_is_named_in_the_launch() {
    let (_hub, pc, server) = pc_and_server(server_user(None), None);
    pc.register(
        "rules = \"Small commits.\"\nnever = [[\"rm\", \"-rf\"]]\n\
         message_checks = [\"check-message {message}\"]\n\
         [variables]\nTOKEN = \"/opt/kept-here\"\n\
         [tasks.deploy]\nline = \"make deploy\"\nask_before_running = true\n\
         [[setup]]\nrun = \"make deps\"\n",
    );
    signed_in_there(&pc);

    let first = held_there(&pc, &server, "ask", "First");

    let card = first.to_string();
    for named in [
        "make deploy",
        "make deps",
        "check-message {message}",
        "Small commits.",
        "rm -rf",
    ] {
        assert!(card.contains(named), "{named} is not named: {card}");
    }
    // The variables stay the caller's: they never travel.
    assert!(!card.contains("/opt/kept-here"), "{card}");
    approved(&server, &first);
    eventually("the first launch's settings laid", || {
        project(&server, "app")["rules"] == "Small commits."
    });
    let made = project(&server, "app");
    assert!(
        made.get("variables")
            .is_none_or(|variables| variables.get("TOKEN").is_none()),
        "{made:#}"
    );

    // The caller turns asking off, empties its never list and keeps its rules alone.
    pc.register(
        "rules = \"Small commits.\"\nrules_alone = true\nnever = []\n\
         message_checks = [\"check-message {message}\"]\n\
         [tasks.deploy]\nline = \"make deploy\"\n\
         [[setup]]\nrun = \"make deps\"\n",
    );
    let second = held_there(&pc, &server, "ask", "Second");

    assert_eq!(second["class"], "base", "{second:#}");
    let card = second.to_string();
    for named in [
        "It turns off asking before the task deploy runs",
        "It empties the never list",
        "rules alone",
    ] {
        assert!(card.contains(named), "{named} is not said: {card}");
    }
}

#[test]
fn a_refused_launch_leaves_no_project() {
    let (_hub, pc, server) = pc_and_server(server_user(None), None);
    signed_in_there(&pc);
    let request = held_there(&pc, &server, "ask", "Refused");
    assert_eq!(names(&server), ["app"]);

    server
        .user
        .call(
            "approval.deny",
            json!({"number": request["number"].as_u64().unwrap()}),
        )
        .unwrap();

    eventually("the project made for it removed", || {
        names(&server).is_empty()
    });
    eventually("its folder removed", || {
        !there_folder(&server, "app").exists()
    });
}

/// What git still writes in it, or a folder that cannot be removed yet, keeps no project's name nor
/// its folder for ever (#2292).
#[test]
fn a_project_s_folder_not_deleted_at_first_is_deleted_by_the_sweep() {
    use std::os::unix::fs::PermissionsExt as _;
    let (_hub, pc, server) = pc_and_server(server_user(None), None);
    signed_in_there(&pc);
    let request = held_there(&pc, &server, "ask", "Refused");
    // A folder of what came: anything else there would keep the whole folder (#2311).
    let objects = there_folder(&server, "app").join(".git/objects");
    let locked = std::fs::read_dir(&objects)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|folder| std::fs::read_dir(folder).unwrap().next().is_some())
        .unwrap();
    let mode = |folder: &Path, mode: u32| {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(&locked, 0o555);

    server
        .user
        .call(
            "approval.deny",
            json!({"number": request["number"].as_u64().unwrap()}),
        )
        .unwrap();

    eventually("the project made for it removed", || {
        names(&server).is_empty()
    });
    // Its name is free at once.
    eventually("its folder out of the way", || {
        !there_folder(&server, "app").exists()
    });
    let left = || -> Vec<PathBuf> {
        std::fs::read_dir(server.user.path("data/flottille/projects"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect()
    };
    eventually("the deletion refused", || {
        server.log().contains("is not deleted yet")
    });
    let kept = left();
    assert_eq!(kept.len(), 1, "{kept:?}");
    let locked = locked.strip_prefix(there_folder(&server, "app")).unwrap();
    mode(&kept[0].join(locked), 0o755);

    eventually("what was left deleted", || left().is_empty());
}

/// The user of `server` refuses the launch `request`: the project made for it goes.
fn refused_there(server: &Machine, request: &Value) {
    let number = request["number"].as_u64().unwrap();
    server
        .user
        .call("approval.deny", json!({"number": number}))
        .unwrap();
    eventually("the project made for it removed", || {
        names(server).is_empty()
    });
}

/// The folder of `app` of a launch the user refused once `theirs` put something in it: kept, and
/// the user told once, with what was `found`.
fn refused_with(
    found: &str,
    theirs: impl FnOnce(&Machine, &Path),
) -> (Machine, PathBuf, impl Sized) {
    let (hub, pc, server) = pc_and_server(server_user(None), None);
    signed_in_there(&pc);
    let request = held_there(&pc, &server, "ask", "Refused");
    let folder = there_folder(&server, "app");
    theirs(&server, &folder);
    refused_there(&server, &request);
    eventually("the folder said kept", || {
        server.log().contains("is left where it is")
    });
    let told = || -> Vec<String> {
        server.user.call("notifications.list", json!({})).unwrap()["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["title"] == "The folder of app is kept, its launch did not start")
            .map(|row| row["excerpt"].as_str().unwrap().to_owned())
            .collect()
    };
    eventually("the user told", || !told().is_empty());
    crate::remote_launch::a_while();
    let told = told();
    assert_eq!(told.len(), 1, "{told:?}");
    let ends = format!(" is in {}", folder.display());
    assert!(
        told[0].starts_with(found) && told[0].ends_with(&ends),
        "{told:?}"
    );
    (server, folder, (hub, pc))
}

#[test]
fn files_the_user_put_in_a_refused_launch_s_folder_are_kept() {
    let (_server, folder, _others) = refused_with("notes", |_, folder| {
        std::fs::create_dir(folder.join("notes")).unwrap();
        std::fs::write(folder.join("notes/mine.txt"), "mine\n").unwrap();
    });
    let mine = std::fs::read_to_string(folder.join("notes/mine.txt")).unwrap();
    assert_eq!(mine, "mine\n");
}

#[test]
fn a_commit_the_user_made_in_a_refused_launch_s_folder_is_kept() {
    let (server, folder, _others) = refused_with(".git/refs/heads/", |server, folder| {
        // Nothing of it is checked out: only git knows it.
        let commit = ["commit", "--quiet", "--allow-empty", "-m", "mine"];
        server.git(folder, &commit);
    });
    assert_eq!(server.git(&folder, &["log", "--format=%s"]), "mine");
}

#[test]
fn a_hook_the_user_put_in_a_refused_launch_s_folder_is_kept() {
    let (_server, folder, _others) = refused_with(".git/hooks/pre-push", |_, folder| {
        std::fs::create_dir_all(folder.join(".git/hooks")).unwrap();
        std::fs::write(folder.join(".git/hooks/pre-push"), "#!/bin/sh\n").unwrap();
    });
    assert!(folder.join(".git/hooks/pre-push").exists());
}

#[test]
fn a_renamed_folder_is_deleted_after_the_folder_setting_changed() {
    let (_hub, pc, server) = pc_and_server(server_user(None), None);
    signed_in_there(&pc);
    let request = held_there(&pc, &server, "ask", "Refused");
    let projects = server.user.path("data/flottille/projects");
    // What was renamed cannot be deleted before the restart.
    let objects = there_folder(&server, "app").join(".git/objects");
    let locked = std::fs::read_dir(&objects)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|folder| std::fs::read_dir(folder).unwrap().next().is_some())
        .unwrap();
    let mode = |folder: &Path, mode: u32| {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(&locked, 0o555);
    refused_there(&server, &request);
    eventually("the deletion refused", || {
        server.log().contains("is not deleted yet")
    });
    let chosen = server.user.path("elsewhere/from-others");
    server
        .user
        .call("travelled_folder.set", json!({"folder": chosen}))
        .unwrap();
    crate::remote_deliveries::off(&server);
    let left = || -> Vec<PathBuf> {
        std::fs::read_dir(&projects)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect()
    };
    let kept = left();
    assert_eq!(kept.len(), 1, "{kept:?}");
    let locked = locked.strip_prefix(there_folder(&server, "app")).unwrap();
    mode(&kept[0].join(locked), 0o755);

    crate::remote_deliveries::on(&server);

    eventually("what was left deleted", || left().is_empty());
}

/// What is in the folder where `server` makes the projects from other machines.
fn made_there(server: &Machine) -> Vec<PathBuf> {
    std::fs::read_dir(server.user.path("data/flottille/projects"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

/// The folder of a launch the user of `server` refused, renamed, whose deletion fails until the
/// folder given with it can be written in again.
fn left_undeleted(pc: &Machine, server: &Machine) -> (PathBuf, PathBuf) {
    let request = held_there(pc, server, "ask", "Refused");
    let app = there_folder(server, "app");
    let locked = std::fs::read_dir(app.join(".git/objects"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|folder| std::fs::read_dir(folder).unwrap().next().is_some())
        .unwrap();
    writable(&locked, false);
    refused_there(server, &request);
    eventually("the deletion refused", || {
        server.log().contains("is not deleted yet")
    });
    let left = made_there(server);
    assert_eq!(left.len(), 1, "{left:?}");
    let locked = left[0].join(locked.strip_prefix(app).unwrap());
    (left[0].clone(), locked)
}

fn writable(folder: &Path, writable: bool) {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = if writable { 0o755 } else { 0o555 };
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// What the user of `server` is told of the folder of `project`, kept.
fn told_kept(server: &Machine, project: &str) -> Vec<String> {
    told(server, project, "is kept")
}

/// What the user of `server` is told of the folder of `project`, which waits.
fn told_waits(server: &Machine, project: &str) -> Vec<String> {
    told(server, project, "is not deleted yet")
}

fn told(server: &Machine, project: &str, what: &str) -> Vec<String> {
    let title = format!("The folder of {project} {what}, its launch did not start");
    server.user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["title"] == title.as_str())
        .map(|row| row["excerpt"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_file_written_after_a_failed_deletion_is_kept() {
    let (_hub, pc, server) = pc_and_server(server_user(None), None);
    signed_in_there(&pc);
    let (left, locked) = left_undeleted(&pc, &server);

    // A terminal still open in it writes.
    std::fs::write(left.join("mine.txt"), "mine\n").unwrap();
    writable(&locked, true);

    eventually("the user told", || !told_kept(&server, "app").is_empty());
    // The sweep, every five seconds, ran again since.
    std::thread::sleep(Duration::from_secs(7));
    let mine = std::fs::read_to_string(left.join("mine.txt")).unwrap();
    assert_eq!(mine, "mine\n");
    let told = told_kept(&server, "app");
    let said = format!("mine.txt is in {}", left.display());
    assert_eq!(told, [said]);
}

/// The version before kept its path alone, which does not say what was put in it since.
#[test]
fn a_folder_left_by_the_version_before_is_kept_and_said() {
    let (_hub, pc, server) = pc_and_server(server_user(None), None);
    signed_in_there(&pc);
    let (left, locked) = left_undeleted(&pc, &server);
    crate::remote_deliveries::off(&server);
    rusqlite::Connection::open(server.user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute("UPDATE left_folders SET made = NULL", [])
        .unwrap();
    writable(&locked, true);

    crate::remote_deliveries::on(&server);

    let name = left.file_name().unwrap().to_str().unwrap();
    eventually("the user told", || !told_kept(&server, name).is_empty());
    std::thread::sleep(Duration::from_secs(7));
    assert!(left.exists());
    assert_eq!(told_kept(&server, name).len(), 1);
}

/// The server's daemon killed right after it renamed the folder of a launch its user refused, and
/// off since: the machines, that folder, and one of the test's own beside it.
fn stopped_after_the_rename() -> (impl Sized, Machine, PathBuf, PathBuf) {
    use std::io::Write as _;
    // The daemon hangs once the folder is renamed.
    let user = server_user(None);
    let hung = user.path("data/flottille/projects/app.renamed");
    let user = user.with_env("FLOTTILLE_TEST_HUNG_FOLDER", hung.to_str().unwrap());
    let (hub, pc, server) = pc_and_server(user, None);
    signed_in_there(&pc);
    let request = held_there(&pc, &server, "ask", "Refused");
    std::fs::create_dir_all(&hung).unwrap();
    let pipe = hung.join(".hangs");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let daemon = server.user.status()["pid"].as_u64().unwrap();

    // Its answer is not waited for: it may never come.
    let deny = json!({"id": "deny", "method": "approval.deny",
        "params": {"number": request["number"]}});
    let socket = server.user.path("runtime/flottille/daemon.sock");
    let mut stream = std::os::unix::net::UnixStream::connect(socket).unwrap();
    stream.write_all(format!("{deny}\n").as_bytes()).unwrap();
    let renamed = || {
        made_there(&server).into_iter().find(|folder| {
            let name = folder.file_name().unwrap().to_string_lossy();
            name.starts_with(".flottille-removed-")
        })
    };
    eventually("its folder renamed", || renamed().is_some());
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon as i32, libc::SIGKILL) };
    eventually("the daemon gone", || {
        let state = std::fs::read_to_string(format!("/proc/{daemon}/stat")).unwrap_or_default();
        state.is_empty() || state.contains(") Z ")
    });
    let left = renamed().unwrap();
    std::fs::remove_file(&pipe).unwrap();
    ((hub, pc), server, left, hung)
}

#[test]
fn a_stop_right_after_the_rename_leaves_nothing_behind() {
    let (_others, server, _left, hung) = stopped_after_the_rename();

    crate::remote_deliveries::on(&server);

    eventually("the project removed", || names(&server).is_empty());
    eventually("its folder deleted", || {
        made_there(&server) == [hung.as_path()]
    });
    assert_eq!(told_kept(&server, "app"), [""; 0]);
}

/// The disk that holds the projects of `server` made from other machines, not mounted: that folder
/// is not there until [`mounted`].
fn unmounted(server: &Machine) {
    let projects = server.user.path("data/flottille/projects");
    std::fs::rename(projects, server.user.path("data/flottille/unmounted")).unwrap();
}

fn mounted(server: &Machine) {
    let projects = server.user.path("data/flottille/projects");
    assert!(!projects.exists(), "made again");
    std::fs::rename(server.user.path("data/flottille/unmounted"), projects).unwrap();
}

#[test]
fn a_removal_waits_for_a_disk_that_is_not_mounted_and_goes_on_once_it_is() {
    let (_others, server, _left, hung) = stopped_after_the_rename();
    unmounted(&server);

    crate::remote_deliveries::on(&server);

    eventually("the user told", || !told_waits(&server, "app").is_empty());
    // The sweep, every five seconds, ran again since.
    std::thread::sleep(Duration::from_secs(7));
    let told = told_waits(&server, "app");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("disk that is not mounted"), "{told:?}");
    assert_eq!(names(&server), ["app"]);

    mounted(&server);

    eventually("the project removed", || names(&server).is_empty());
    eventually("its folder deleted", || {
        made_there(&server) == [hung.as_path()]
    });
    assert_eq!(told_kept(&server, "app"), [""; 0]);
}

#[test]
fn a_launch_refused_while_its_disk_is_away_keeps_its_project_until_it_is_back() {
    let (_hub, pc, server) = pc_and_server(server_user(None), None);
    signed_in_there(&pc);
    let request = held_there(&pc, &server, "ask", "Refused");
    unmounted(&server);

    server
        .user
        .call("approval.deny", json!({"number": request["number"]}))
        .unwrap();

    eventually("the user told", || !told_waits(&server, "app").is_empty());
    assert_eq!(names(&server), ["app"]);

    mounted(&server);

    eventually("the project removed", || names(&server).is_empty());
    eventually("its folder deleted", || made_there(&server).is_empty());
    assert_eq!(told_waits(&server, "app").len(), 1);
    assert_eq!(told_kept(&server, "app"), [""; 0]);
}

#[test]
fn a_left_folder_that_is_there_is_deleted_whatever_its_disk_says() {
    let (_hub, pc, server) = pc_and_server(server_user(None), None);
    signed_in_there(&pc);
    let (left, locked) = left_undeleted(&pc, &server);
    crate::remote_deliveries::off(&server);
    writable(&locked, true);
    // As a network folder: another number and another folder at each mount.
    let kept = rusqlite::Connection::open(server.user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute(
            "UPDATE left_folders SET made = json_set(made, '$.disk.device', 1, '$.disk.inode', 1)",
            [],
        )
        .unwrap();
    assert_eq!(kept, 1);

    crate::remote_deliveries::on(&server);

    eventually("its folder deleted", || !left.exists());
    assert_eq!(told_waits(&server, "app"), [""; 0]);
}

#[test]
fn a_folder_left_to_delete_waits_for_its_disk_over_restarts_and_is_said_once() {
    let (_hub, pc, server) = pc_and_server(server_user(None), None);
    signed_in_there(&pc);
    let (_left, locked) = left_undeleted(&pc, &server);
    crate::remote_deliveries::off(&server);
    writable(&locked, true);
    unmounted(&server);

    crate::remote_deliveries::on(&server);
    eventually("the user told", || !told_waits(&server, "app").is_empty());
    crate::remote_deliveries::off(&server);
    crate::remote_deliveries::on(&server);
    std::thread::sleep(Duration::from_secs(7));
    assert_eq!(told_waits(&server, "app").len(), 1);

    mounted(&server);

    eventually("its folder deleted", || made_there(&server).is_empty());
    assert_eq!(told_kept(&server, "app"), [""; 0]);
}

#[test]
fn a_look_that_fails_keeps_the_record_and_tries_again() {
    use std::os::unix::fs::PermissionsExt as _;
    let (_others, server, left, hung) = stopped_after_the_rename();
    let mode = |folder: &Path, mode: u32| {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    // Git cannot run there.
    mode(&left.join(".git"), 0);

    crate::remote_deliveries::on(&server);

    eventually("the user told", || !told_waits(&server, "app").is_empty());
    let tries = || server.log().matches("cannot be looked at yet").count();
    // Not at each sweep.
    std::thread::sleep(Duration::from_secs(12));
    assert!((1..=2).contains(&tries()), "{}", server.log());
    assert_eq!(told_waits(&server, "app").len(), 1);
    assert_eq!(told_kept(&server, "app"), [""; 0]);

    let app = there_folder(&server, "app");
    eventually("its folder readable", || {
        let readable = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(app.join(".git"), readable).is_ok()
    });

    eventually("the project removed", || names(&server).is_empty());
    eventually("its folder deleted", || {
        made_there(&server) == [hung.as_path()]
    });
    assert_eq!(told_kept(&server, "app"), [""; 0]);
}

#[test]
fn a_project_of_the_same_name_does_not_stop_a_cut_removal() {
    let (_others, server, _left, hung) = stopped_after_the_rename();
    // The project is forgotten, and the user registers one of theirs under its name.
    let theirs = server.user.path("work/theirs");
    std::fs::create_dir_all(&theirs).unwrap();
    server.git(&theirs, &["init", "--quiet"]);
    let text = format!(
        "folder = \"{}\"\nworkspaces_root = \"{}\"\nbranch_prefix = \"\"\n\
         [[repositories]]\npath = \".\"\nbase = [\"main\"]\n",
        theirs.display(),
        server.user.path("work/theirs-work").display()
    );
    server.user.write_project_file("app", &text);

    crate::remote_deliveries::on(&server);

    eventually("its folder deleted", || {
        made_there(&server) == [hung.as_path()]
    });
    let kept = project(&server, "app");
    assert_eq!(kept["folder"], theirs.to_str().unwrap(), "{kept:#}");
    assert!(theirs.join(".git").exists());
    assert_eq!(told_kept(&server, "app"), [""; 0]);
}

#[test]
fn what_the_user_moved_into_a_left_folder_is_kept() {
    let (_hub, pc, server) = pc_and_server(server_user(None), None);
    signed_in_there(&pc);
    let saved = server.user.path("saved");
    std::fs::create_dir(&saved).unwrap();
    std::fs::write(saved.join("mine.txt"), "mine\n").unwrap();
    let (left, locked) = left_undeleted(&pc, &server);
    crate::remote_deliveries::off(&server);
    std::fs::rename(&saved, left.join("saved")).unwrap();
    // The folder touched since, as one the deletion took something from: its dates say nothing.
    std::fs::write(left.join("saved/other.txt"), "").unwrap();
    std::fs::remove_file(left.join("saved/other.txt")).unwrap();
    writable(&locked, true);

    crate::remote_deliveries::on(&server);

    eventually("the user told", || !told_kept(&server, "app").is_empty());
    let mine = std::fs::read_to_string(left.join("saved/mine.txt")).unwrap();
    assert_eq!(mine, "mine\n");
    assert_eq!(
        told_kept(&server, "app"),
        [format!("saved is in {}", left.display())]
    );
}

#[test]
fn a_folder_the_user_named_with_the_prefix_is_kept() {
    let (_hub, pc, server) = pc_and_server(server_user(None), None);
    signed_in_there(&pc);
    let theirs = there_folder(&server, ".flottille-removed-notes");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("mine.txt"), "mine\n").unwrap();
    let request = held_there(&pc, &server, "ask", "Refused");

    refused_there(&server, &request);

    eventually("its folder removed", || {
        !there_folder(&server, "app").exists()
    });
    // The sweep, every five seconds, ran since.
    std::thread::sleep(Duration::from_secs(7));
    assert!(theirs.join("mine.txt").exists());
}

/// A third machine, `laptop`, paired as a runner with `pc`'s hub and linked to `server`, with
/// `pc`'s repository cloned where its project `app` is to be.
fn laptop(hub: &crate::remote_launch::TestHub, pc: &Machine, server: &Machine) -> Machine {
    let laptop_user = runner_user();
    sign_in(&laptop_user);
    let laptop = Machine::of(laptop_user);
    pair(hub, &laptop, "laptop", "runner");
    laptop.wait_for("server");
    server.wait_for("laptop");
    laptop.git(
        &laptop.user.path(""),
        &[
            "clone",
            "--quiet",
            pc.folder().to_str().unwrap(),
            laptop.folder().to_str().unwrap(),
        ],
    );
    laptop
}

#[test]
fn another_machine_never_takes_over_a_project_made_for_one() {
    let (hub, pc, server) = pc_and_server(server_user(allowing()), None);
    pc.register("rules = \"Pc's.\"\n");
    signed_in_there(&pc);
    let from_pc = held_there(&pc, &server, "auto", "From pc");
    approved(&server, &from_pc);
    eventually("pc's settings laid", || {
        project(&server, "app")["rules"] == "Pc's."
    });

    // A third machine with the same repository, its project of its own settings.
    let laptop = laptop(&hub, &pc, &server);
    laptop.register("rules = \"Laptop's.\"\n[tasks.hello]\nline = \"echo hi\"\n");
    signed_in_there(&laptop);

    let session = led_there(&laptop, &server, "From laptop");

    // The launch runs in pc's project, which keeps pc's settings, and says so.
    assert_eq!(session["project"], "app", "{session:#}");
    let kept = project(&server, "app");
    assert_eq!(kept["rules"], "Pc's.", "{kept:#}");
    assert_eq!(kept["from_machine"], pc.this()["key"], "{kept:#}");
    assert!(
        kept.get("tasks")
            .is_none_or(|tasks| tasks.get("hello").is_none()),
        "{kept:#}"
    );
    let judged = server
        .user
        .judge_received()
        .iter()
        .map(Value::to_string)
        .collect::<String>();
    assert!(
        judged.contains("it keeps pc's settings, not laptop's"),
        "{judged}"
    );
}

#[test]
fn two_launches_of_a_new_project_at_once_both_start() {
    two_launches_at_once(false);
}

#[test]
fn two_launches_whose_code_is_received_at_once_clone_a_new_repository_once() {
    two_launches_at_once(true);
}

/// Two launches of `app` on the server, which has no such project, one from pc and one from a
/// laptop at once; with `slow_receive`, the server is slow to take their code, so that each
/// offer of it comes before the other's repository is made.
fn two_launches_at_once(slow_receive: bool) {
    let (hub, pc, server) = pc_and_server(server_user(allowing()), None);
    if slow_receive {
        std::fs::write(server.user.path("slow-receive"), "").unwrap();
    }
    // Two machines, each sending one thing at a time: their launches meet in the making.
    let laptop = laptop(&hub, &pc, &server);
    laptop.register("");
    no_branch_prefix(&pc);
    no_branch_prefix(&laptop);
    signed_in_there(&pc);
    signed_in_there(&laptop);
    let (_first, one) = pc.root("auto");
    let (_second, two) = laptop.root("auto");

    let answers: Vec<_> = [(one, "One"), (two, "Two")]
        .into_iter()
        .map(|(mcp, title)| {
            std::thread::spawn(move || {
                launched(
                    &mcp,
                    json!({"kind": "led", "base": "as it is", "machine": "server", "title": title,
                        "brief": format!("{title}, whole.")}),
                )
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();

    for answer in &answers {
        done(answer);
    }
    assert_eq!(titled(&server, "One")["project"], "app");
    assert_eq!(titled(&server, "Two")["project"], "app");
    assert_eq!(names(&server), ["app"]);
}

#[test]
fn a_launch_whose_offer_outlives_a_link_let_go_goes_on_the_kept_one() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    no_branch_prefix(&pc);
    signed_in_there(&pc);
    // The server holds the code it read before taking it: the launch's offer stays under way.
    let held = Held(server.user.path("held-receive"));
    std::fs::write(&held.0, "").unwrap();
    let (_root, mcp) = pc.root("auto");
    // The launch is answered once its code travelled: asked aside, its answer waited for below.
    let (answered, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let answer = launched(
            &mcp,
            json!({"kind": "led", "base": "as it is", "machine": "server", "title": "Kept",
                "brief": "Kept, whole."}),
        );
        let _ = answered.send(answer);
    });
    eventually("the code held there", || {
        server.log().contains("holds the code of launch")
    });

    // The machine that dialled the link dials again, as one whose link is gone unnoticed: both
    // let the old link go for the new one, and cut it once its wait is over, the offer on it.
    // Each side says the second link once it let the first go (`linked to`): from then on the
    // first is cut within its wait of ten seconds, the offer still held on it.
    let links = |machine: &Machine, other: &str| {
        machine
            .log()
            .matches(&format!("linked to {other} (protocol "))
            .count()
    };
    let before = (links(&pc, "server"), links(&server, "pc"));
    let again = [pc.user.path("dial-again"), server.user.path("dial-again")];
    for file in &again {
        std::fs::write(file, "").unwrap();
    }
    eventually("a link made again", || {
        links(&pc, "server") > before.0 && links(&server, "pc") > before.1
    });
    for file in &again {
        let _ = std::fs::remove_file(file);
    }
    std::thread::sleep(Duration::from_secs(13));
    drop(held);

    // The offer went again on the link kept, and the launch started there, once.
    let answer = answer
        .recv_timeout(Duration::from_secs(60))
        .expect("the launch was not answered within a minute of its code let go");
    done(&answer);
    let session = titled(&server, "Kept");
    assert!(folder_of(&session).join("b.txt").exists(), "{session:#}");
    let kept = server
        .agents()
        .into_iter()
        .filter(|agent| agent["title"] == "Kept")
        .count();
    assert_eq!(kept, 1);
    // The code was taken twice: by the offer cut with its link, whose answer was lost, and by
    // the one sent again on the link kept.
    let received = server
        .log()
        .matches("received . of project app from pc for launch")
        .count();
    assert_eq!(received, 2, "{}", server.log());
}

/// The file that holds the code a machine read: removed when the test ends, failed or not, so
/// that its daemon is not left holding it as it stops.
struct Held(PathBuf);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `machine`'s project `app` with no branch prefix of its own: the one a project made for it
/// takes, so that its first launch sets no convention there.
fn no_branch_prefix(machine: &Machine) {
    let file = machine.user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("branch_prefix = \"\"\n", "")).unwrap();
    machine.user.call("project.list", json!({})).unwrap();
}

/// The server's project `app`, as its user edits its file by hand: `line` added at its top.
fn edited_by_hand(server: &Machine, line: &str) {
    let file = server.user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{line}\n{text}")).unwrap();
    server.user.call("project.list", json!({})).unwrap();
}

#[test]
fn the_user_s_change_while_a_launch_is_held_is_kept() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    pc.register("rules = \"Small commits.\"\n");
    signed_in_there(&pc);
    let first = held_there(&pc, &server, "auto", "First");
    approved(&server, &first);
    eventually("the first settings laid", || {
        project(&server, "app")["rules"] == "Small commits."
    });

    // A harmless change of the rules, held for the user as rules are.
    pc.register("rules = \"Tiny commits.\"\n");
    let second = held_there(&pc, &server, "auto", "Second");
    // Meanwhile the user adds a never entry by hand, and turns on asking before a task runs.
    edited_by_hand(&server, "never = [[\"git\", \"push\"]]");
    let edited = project(&server, "app");
    assert_eq!(edited["never"], json!([["git", "push"]]), "{edited:#}");
    approved(&server, &second);
    crate::remote_launch::a_while();

    // What the user approved did not say it empties the never list: it is not laid.
    let kept = project(&server, "app");
    assert_eq!(kept["never"], json!([["git", "push"]]), "{kept:#}");
    assert_eq!(kept["rules"], "Small commits.", "{kept:#}");
    assert!(
        server.log().contains("changed here since"),
        "the launch does not say why: {}",
        server.log()
    );
}

#[test]
fn a_convention_change_in_auto_goes_to_the_user() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    no_branch_prefix(&pc);
    signed_in_there(&pc);
    led_there(&pc, &server, "First");
    let judged = server.user.judge_received().len();

    // The caller's branch prefix is now its own: no agent's tool writes it, the user decides.
    pc.register("");
    let request = held_there(&pc, &server, "auto", "Second");

    assert_eq!(request["class"], "base", "{request:#}");
    let card = request.to_string();
    assert!(card.contains("branch prefix"), "{card}");
    assert_eq!(
        server.user.judge_received().len(),
        judged,
        "the judge was asked of a convention change"
    );
}

/// A launch of `app` as pc's daemon would send it, with `settings`, sent with `key`, pc's own:
/// the server's answer.
fn forged_with_settings(
    key: &Path,
    server: &Machine,
    launch: &str,
    settings: Value,
) -> Result<Value, String> {
    let mut asked = crate::remote_launch::launch_ask(launch, "root1");
    asked.mode = "auto".into();
    asked.settings = Some(settings);
    crate::remote_launch::sent_with(
        key,
        server,
        vec![flottille_link::MachineMessage::Launch(Box::new(asked))],
    )
    .remove(0)
}

#[test]
fn a_repository_added_by_a_launch_goes_to_the_user_and_is_named() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    no_branch_prefix(&pc);
    signed_in_there(&pc);
    led_there(&pc, &server, "First");
    let key = pc.stand_in();

    // pc's settings, with a repository the project here lacks.
    let answer = forged_with_settings(
        &key,
        &server,
        "l-added",
        json!({"repositories": [{"path": ".", "base": ["main"]}, {"path": "foo", "base": ["main"]}]}),
    )
    .unwrap();

    // In Auto the judge would allow it: a repository added is the user's to decide.
    assert_eq!(answer["state"], "held", "{answer:#}");
    assert!(
        server
            .user
            .judge_received()
            .iter()
            .all(|judged| !judged.to_string().contains("foo")),
        "the judge was asked of a repository added"
    );
    assert!(
        project(&server, "app")["repositories"]
            .as_array()
            .unwrap()
            .iter()
            .all(|repository| repository["path"] != "foo"),
        "a held launch added a repository"
    );
}

#[test]
fn a_repository_a_launch_adds_through_a_link_out_of_the_project_is_refused() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    no_branch_prefix(&pc);
    signed_in_there(&pc);
    led_there(&pc, &server, "First");
    // One of the user's own repositories, and a link to it in the project made for pc, as a
    // link committed in its repository would be.
    let real = server.user.path("elsewhere/real");
    server.user.git_init(&real);
    std::os::unix::fs::symlink(&real, there_folder(&server, "app").join("foo")).unwrap();
    let key = pc.stand_in();

    let answer = forged_with_settings(
        &key,
        &server,
        "l-link",
        json!({"repositories": [{"path": ".", "base": ["main"]}, {"path": "foo", "base": ["main"]}]}),
    );

    let why = answer.expect_err("a repository leading out of the project was taken");
    assert!(why.contains("foo"), "{why}");
    assert!(why.contains("outside the project folder"), "{why}");
}

#[test]
fn a_new_repository_under_a_link_out_of_the_project_is_refused_when_the_launch_is_classed() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    no_branch_prefix(&pc);
    signed_in_there(&pc);
    led_there(&pc, &server, "First");
    // A folder of the user's, and a link to it in a middle folder of the new repository's path.
    let outside = server.user.path("elsewhere/x");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, there_folder(&server, "app").join("sub")).unwrap();
    let key = pc.stand_in();

    let answer = forged_with_settings(
        &key,
        &server,
        "l-sub",
        json!({"repositories": [{"path": ".", "base": ["main"]}, {"path": "sub/lib", "base": ["main"]}]}),
    );

    let why = answer.expect_err("a repository leading out of the project was taken");
    assert!(why.contains("sub/lib"), "{why}");
    assert!(why.contains("outside the project folder"), "{why}");
    assert!(server.requests().is_empty(), "the user was asked of it");
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn a_renamed_member_cannot_lay_settings_on_another_machine_s_project() {
    let (hub, pc, server) = pc_and_server(server_user(allowing()), None);
    pc.register("rules = \"Pc's.\"\n");
    signed_in_there(&pc);
    let from_pc = held_there(&pc, &server, "auto", "From pc");
    approved(&server, &from_pc);
    eventually("pc's settings laid", || {
        project(&server, "app")["rules"] == "Pc's."
    });
    let made = project(&server, "app");
    assert_eq!(made["from_machine"], pc.this()["key"], "{made:#}");

    // A third machine takes pc's name: pc renamed, then the laptop given its old name.
    let laptop = laptop(&hub, &pc, &server);
    laptop.register("rules = \"Laptop's.\"\n");
    for (member, to) in [("pc", "desk"), ("laptop", "pc")] {
        let renamed = pc.user.run(&["remote", "rename", member, to]);
        assert!(
            renamed.status.success(),
            "{}",
            String::from_utf8_lossy(&renamed.stderr)
        );
    }
    eventually("the server sees the new names", || {
        let machines = server.user.call("remote.machines", json!({})).unwrap();
        machines["machines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|machine| machine["name"] == "desk")
    });
    // The links follow the new member list: each machine sees the other again.
    server.wait_for("pc");
    laptop.wait_for("server");
    signed_in_there(&laptop);

    let (_root, mcp) = laptop.root("auto");
    done(&launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": "Taken over",
            "brief": "Taken over, whole."}),
    ));
    // Whatever waits for the user there, the user allows.
    for request in server.requests() {
        approved(&server, &request);
    }
    crate::remote_launch::a_while();

    let kept = project(&server, "app");
    assert_eq!(kept["rules"], "Pc's.", "{kept:#}");
    assert_eq!(kept["from_machine"], made["from_machine"], "{kept:#}");
}
