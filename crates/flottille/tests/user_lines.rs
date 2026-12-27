//! The scenarios of #2140 and #2445 (a block of several commands, `cd`): a command of an agent's message the user runs (`run.start`,
//! `docs/tools.md`, "Tasks and runs"). It is a run of the conversation's agent, which reads it and
//! is told of its end, in the user's own environment, with no card and no shell. The agents are
//! fake ACP agents, in throwaway repositories and temporary XDG folders.

use crate::common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// The display the user's desktop session would give the daemon: no socket is behind it.
const DISPLAY: &str = "wayland-of-the-test";

fn user() -> User {
    User::with_fake_agent().with_env("WAYLAND_DISPLAY", DISPLAY)
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn script(folder: &Path, name: &str, text: &str) {
    let path = folder.join(name);
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The project `app` over a throwaway repository, its workspace `w` holding the scripts, and an
/// agent's session there, idle: its id, its MCP session and the workspace's folder.
fn session(user: &User) -> (String, Mcp, PathBuf) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/app.git");
    let remote = remote.to_str().unwrap();
    user.git(&user.path(""), &["init", "--quiet", "--bare", remote]);
    user.git(&folder, &["remote", "add", "origin", remote]);
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "w", "offline": true}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    let workspace = PathBuf::from(workspace["folder"].as_str().unwrap());
    // Named as the desktop's opener, which the gate refuses an agent: it says what it sees.
    script(
        &workspace,
        "xdg-open",
        "#!/bin/sh\necho \"opened $1 on $WAYLAND_DISPLAY\"\n",
    );
    script(
        &workspace,
        "leaves.sh",
        "#!/bin/sh\n(while :; do echo still here; sleep 0.1; done) &\necho $! > left.pid\n",
    );
    script(
        &workspace,
        "server.sh",
        "#!/bin/sh\necho listening\nexec sleep 300\n",
    );
    // Leaves a program that writes as fast as it can.
    script(
        &workspace,
        "noisy.sh",
        "#!/bin/sh\nyes noise &\necho $! > left.pid\n",
    );
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "w", "message": "hello"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("the first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization), workspace)
}

fn started(user: &User, agent: &str, line: &str) -> Value {
    start(user, agent, line).unwrap()["run"].clone()
}

/// Reads the line, then runs what was read, as the dialog and its Run do.
fn start(user: &User, agent: &str, line: &str) -> Result<Value, (String, String)> {
    let read = checked(user, agent, line);
    start_as(user, agent, line, &read)
}

/// Runs the line as `read`, an answer of `run.check`, was confirmed.
fn start_as(user: &User, agent: &str, line: &str, read: &Value) -> Result<Value, (String, String)> {
    let mut confirmed = json!({"words": read["words"], "folder": read["folder"],
        "machine": read["machine"]});
    // As the window sends them: only what an older machine is never asked.
    if read["commands"].as_array().is_some_and(|c| c.len() > 1) {
        confirmed["commands"] = read["commands"].clone();
    }
    if read["shell"].is_string() {
        confirmed["shell"] = read["shell"].clone();
    }
    user.call(
        "run.start",
        json!({"agent": agent, "line": line, "language": "sh", "read": confirmed}),
    )
}

/// Runs the block and waits for its end: the run, with its output.
fn ended(user: &User, agent: &str, block: &str) -> Value {
    let run = started(user, agent, block);
    let id = run["run"].as_str().unwrap();
    eventually("its end", || output(user, id)["state"] != "running");
    output(user, id)
}

/// Why the block does not run, which its start says as its check does.
fn refused(user: &User, agent: &str, block: &str) -> String {
    let read = checked(user, agent, block);
    let why = read["refused"].as_str().unwrap_or_default().to_owned();
    let (code, said) = start(user, agent, block).unwrap_err();
    assert_eq!((code.as_str(), &said), ("refused", &why), "{block:?}");
    why
}

/// The first prompt the agent was sent that holds every part.
fn prompted(user: &User, parts: &[&str]) -> String {
    let mut found = None;
    eventually(&format!("a prompt with {parts:?}"), || {
        found = user
            .received_requests("session/prompt")
            .iter()
            .map(|request| request["params"]["prompt"][0]["text"].to_string())
            .find(|prompt| parts.iter().all(|part| prompt.contains(part)));
        found.is_some()
    });
    found.unwrap()
}

fn output(user: &User, run: &str) -> Value {
    user.call("run.output", json!({"run": run})).unwrap()
}

fn alive(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        !stat
            .rsplit_once(')')
            .unwrap()
            .1
            .trim_start()
            .starts_with('Z')
    })
}

#[test]
fn a_line_the_user_runs_is_a_run_of_the_agent_which_is_told_of_its_end() {
    let user = user();
    let (agent, mcp, workspace) = session(&user);

    let run = started(&user, &agent, "./xdg-open proto.html");

    let id = run["run"].as_str().unwrap();
    assert_eq!(run["agent"], agent.as_str(), "{run}");
    assert_eq!(run["by_user"], true, "{run}");
    assert_eq!(
        Path::new(run["folder"].as_str().unwrap()),
        workspace.canonicalize().unwrap()
    );
    prompted(
        &user,
        &[
            "[flottille:command-ended]",
            &format!("The user ran `./xdg-open proto.html` (run {id})"),
            "exited with code 0",
            "opened proto.html",
        ],
    );
    let read = mcp.call("run_status", json!({"run": id}));
    assert!(
        !read.error && read.text.contains("opened proto.html"),
        "{}",
        read.text
    );
    let list = mcp.call("run_status", json!({}));
    assert!(list.text.contains("run by the user"), "{}", list.text);
    let listed = user
        .call("run.list", json!({"tree": agent, "ended": true}))
        .unwrap();
    assert_eq!(listed["commands"][0]["run"], id, "{listed}");
    assert_eq!(listed["commands"][0]["by_user"], true, "{listed}");
}

#[test]
fn a_line_the_user_runs_is_in_their_desktop_session_with_no_card() {
    let user = user();
    let (agent, ..) = session(&user);

    let run = started(&user, &agent, "./xdg-open proto.html");

    let id = run["run"].as_str().unwrap();
    eventually("its end", || output(&user, id)["state"] == "exited");
    assert_eq!(
        output(&user, id)["output"],
        format!("opened proto.html on {DISPLAY}")
    );
    let asked = user.call("approval.list", json!({})).unwrap();
    assert_eq!(asked["requests"], json!([]), "{asked}");
}

#[test]
fn a_command_that_shows_a_masked_secret_is_refused() {
    let user = user();
    let (agent, ..) = session(&user);

    let (code, why) = start(&user, &agent, "./xdg-open [masked]").unwrap_err();

    assert_eq!(code, "refused");
    assert!(why.contains("secret"), "{why}");
}

#[test]
fn what_a_line_of_the_user_left_open_stays_once_it_ended() {
    let user = user();
    let (agent, _, workspace) = session(&user);

    let run = started(&user, &agent, "./leaves.sh");

    let id = run["run"].as_str().unwrap();
    eventually("its end", || output(&user, id)["state"] == "exited");
    let pid = std::fs::read_to_string(workspace.join("left.pid")).unwrap();
    // It goes on writing: a closed pipe would end it.
    std::thread::sleep(Duration::from_millis(600));
    let left = alive(pid.trim());
    let _ = std::process::Command::new("kill").arg(pid.trim()).status();
    assert!(left, "what the user opened was ended with the line");
}

#[test]
fn a_line_of_the_user_is_stopped_and_restarted_as_theirs() {
    let user = user();
    let (agent, ..) = session(&user);
    let run = started(&user, &agent, "./server.sh");
    let first = run["run"].as_str().unwrap();

    let new = user.call("run.restart", json!({"run": first})).unwrap()["run"].clone();

    assert_eq!(new["by_user"], true, "{new}");
    assert_eq!(new["agent"], agent.as_str(), "{new}");
    let second = new["run"].as_str().unwrap();
    let stopped = user.call("run.stop", json!({"run": second})).unwrap();
    assert_eq!(stopped["run"]["state"], "stopped", "{stopped}");
    prompted(
        &user,
        &[
            &format!("(run {second})"),
            "The user ran",
            "stopped by the user",
        ],
    );
    let told = prompted(
        &user,
        &[&format!("(run {first}) was restarted by the user")],
    );
    assert!(
        told.contains("The command the user ran from your message,")
            && !told.contains("Your command"),
        "{told}"
    );
}

#[test]
fn a_line_is_not_run_in_a_session_that_ended() {
    let user = user();
    let (agent, ..) = session(&user);
    user.call("agent.stop", json!({"agent": agent})).unwrap();
    eventually("its end", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "ended"
    });

    let (code, why) = start(&user, &agent, "./xdg-open a").unwrap_err();

    assert_eq!(code, "refused");
    assert!(why.contains("ended"), "{why}");
}

#[test]
fn a_line_of_a_bot_s_message_runs_in_the_user_s_home_and_wakes_the_bot() {
    let user = user();
    let bot = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "ask"}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let run = started(&user, &bot, "pwd");

    let id = run["run"].as_str().unwrap();
    assert_eq!(run["agent"], bot.as_str(), "{run}");
    eventually("its end", || output(&user, id)["state"] == "exited");
    let home = user.path("home").canonicalize().unwrap();
    assert_eq!(output(&user, id)["output"], home.to_str().unwrap());
    prompted(&user, &["The user ran `pwd`", "exited with code 0"]);
    let again = user.call("run.restart", json!({"run": id})).unwrap();
    assert_eq!(again["run"]["by_user"], true, "{again}");
}

/// What `run.check` says of a line, for the dialog.
fn checked(user: &User, agent: &str, line: &str) -> Value {
    user.call(
        "run.check",
        json!({"agent": agent, "line": line, "language": "sh"}),
    )
    .unwrap()
}

#[test]
fn a_leading_tilde_is_the_user_s_home_as_the_dialog_shows_it() {
    let user = user();
    // A stand-in for the desktop's opener, found in the user's `PATH`.
    let bin = user.path("desktop-bin");
    std::fs::create_dir_all(&bin).unwrap();
    script(&bin, "xdg-open", "#!/bin/sh\necho \"$1\"\n");
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let user = user.with_env("PATH", &path);
    let (agent, ..) = session(&user);
    let line = "xdg-open ~/Projects/demo/proto.html";
    let whole = format!("{}/Projects/demo/proto.html", user.path("home").display());

    let read = checked(&user, &agent, line);

    assert_eq!(read["words"], json!(["xdg-open", whole]), "{read}");
    assert_eq!(read["refused"], Value::Null, "{read}");
    let run = started(&user, &agent, line);
    let id = run["run"].as_str().unwrap();
    eventually("its end", || output(&user, id)["state"] == "exited");
    assert_eq!(output(&user, id)["output"], whole);
}

#[test]
fn a_comment_and_an_escaped_space_delete_what_is_read_and_nothing_else() {
    let user = user();
    let (agent, _, workspace) = session(&user);
    for folder in ["build", "src", "not", "My Folder", "My\\", "Folder"] {
        std::fs::create_dir_all(workspace.join(folder)).unwrap();
    }

    for line in ["rm -rf build # not src", "rm -r My\\ Folder"] {
        let run = started(&user, &agent, line);
        let id = run["run"].as_str().unwrap();
        eventually("its end", || output(&user, id)["state"] == "exited");
        assert_eq!(output(&user, id)["exit_code"], 0, "{line}");
    }

    assert!(!workspace.join("build").exists(), "what it names is gone");
    assert!(
        !workspace.join("My Folder").exists(),
        "what it names is gone"
    );
    for kept in ["src", "not", "My\\", "Folder"] {
        assert!(workspace.join(kept).exists(), "{kept} is still there");
    }
}

#[test]
fn a_line_with_a_character_that_does_not_show_is_refused() {
    let user = user();
    let (agent, ..) = session(&user);
    for hidden in ['\u{202e}', '\u{200b}', '\u{a0}', '\u{1b}', '\r'] {
        let line = format!("./xdg-open a{hidden}b");
        let read = checked(&user, &agent, &line);
        let why = read["refused"].as_str().unwrap_or_default();
        assert!(why.contains("does not show"), "{hidden:?}: {read}");
        let (code, _) = start(&user, &agent, &line).unwrap_err();
        assert_eq!(code, "refused", "{hidden:?}");
    }
}

#[test]
fn every_refusal_is_known_before_the_run_in_the_user_s_words() {
    let user = user();
    let (agent, ..) = session(&user);
    for (line, said) in [
        ("./xdg-open [masked]", "a secret"),
        ("./xdg-open [masked] | cat", "a secret"),
        ("./xdg-open 'a", "never closed"),
        ("", "no command"),
        ("ls | flottille daemon stop", "a command of Flottille's own"),
        (
            "./xdg-open a\nno-such-program-here",
            "no program no-such-program-here",
        ),
        ("./xdg-open a\nflottille status", "Flottille's own"),
        ("flottille daemon stop", "a command of Flottille's own"),
        ("env A=1 flottille status", "a command of Flottille's own"),
        ("no-such-program-here a", "no program no-such-program-here"),
        ("./gone.sh", "no program ./gone.sh"),
    ] {
        let read = checked(&user, &agent, line);
        let why = read["refused"].as_str().unwrap_or_default();
        assert!(why.contains(said), "{line:?}: {read}");
        assert!(!why.contains("fs_") && !why.contains("run_status"), "{why}");
        let (code, refused) = start(&user, &agent, line).unwrap_err();
        assert_eq!((code.as_str(), refused.as_str()), ("refused", why));
    }
    let listed = user.call("run.list", json!({"ended": true})).unwrap();
    assert_eq!(listed["commands"], json!([]));
}

#[test]
fn the_check_names_the_place_the_line_runs_in() {
    let user = user();
    let (agent, _, workspace) = session(&user);

    let read = checked(&user, &agent, "./xdg-open a");

    assert_eq!(read["project"], "app");
    assert_eq!(read["workspace"], "w");
    let name = workspace.file_name().unwrap().to_str().unwrap();
    let folder = read["folder"].as_str().unwrap();
    assert!(folder.ends_with(name), "{read}");
}

#[test]
fn a_noisy_program_left_open_holds_neither_the_end_of_the_run_nor_its_stop() {
    let user = user();
    let (agent, _, workspace) = session(&user);

    let run = started(&user, &agent, "./noisy.sh");

    let id = run["run"].as_str().unwrap();
    eventually("its end", || output(&user, id)["state"] == "exited");
    // Asked once it ended or as it ends, its Stop answers.
    let stopped = user.call("run.stop", json!({"run": id})).unwrap();
    let pid = std::fs::read_to_string(workspace.join("left.pid")).unwrap();
    let left = alive(pid.trim());
    let _ = std::process::Command::new("kill").arg(pid.trim()).status();
    assert_eq!(stopped["run"]["state"], "exited", "{stopped}");
    assert!(left, "what it left open stays");
}

#[test]
fn an_agent_that_works_is_told_of_the_end_of_a_line_run_meanwhile() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "work on it", "times": 1, "do": [{"hold": "release"}]}
    ]}));
    let (agent, mcp, _) = session(&user);
    user.call(
        "agent.send",
        json!({"agent": agent, "message": "work on it"}),
    )
    .unwrap();
    eventually("it works", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "working"
    });

    let run = started(&user, &agent, "./xdg-open proto.html");

    let id = run["run"].as_str().unwrap();
    eventually("its end", || output(&user, id)["state"] == "exited");
    // In the middle of a turn, on the result of its next call, as any end is.
    let told = format!("The user ran `./xdg-open proto.html` (run {id})");
    let mut result = String::new();
    eventually("the end on the result of its next call", || {
        result = mcp.call("run_status", json!({"run": id})).text;
        result.contains(&told)
    });
    assert!(result.contains("exited with code 0"), "{result}");
    let shown = user.call("agent.show", json!({"agent": agent})).unwrap();
    assert_eq!(shown["agent"]["state"], "working", "its turn goes on");
}

#[test]
fn a_workspace_removed_between_the_check_and_the_start_runs_nothing_in_the_main_checkout() {
    let user = user();
    let (agent, mcp, workspace) = session(&user);
    // Nothing in it would be lost: the agent may remove it.
    for made in ["xdg-open", "leaves.sh", "server.sh", "noisy.sh"] {
        std::fs::remove_file(workspace.join(made)).unwrap();
    }
    let main = user.path("work/app");
    std::fs::create_dir_all(main.join("build")).unwrap();
    let line = "rm -rf build";
    let read = checked(&user, &agent, line);
    assert_eq!(read["refused"], Value::Null, "{read}");
    assert_eq!(read["workspace"], "w", "{read}");
    user.call("agent.mode", json!({"agent": agent, "mode": "full"}))
        .unwrap();
    let removed = mcp.call("workspace", json!({"action": "remove"}));
    assert!(!removed.error, "{}", removed.text);
    assert!(!workspace.exists(), "{}", removed.text);

    let (code, why) = start_as(&user, &agent, line, &read).unwrap_err();

    assert_eq!(code, "changed", "{why}");
    assert!(why.contains("the place changed since you read it"), "{why}");
    assert!(
        main.join("build").exists(),
        "the main checkout is untouched"
    );
    let listed = user.call("run.list", json!({"ended": true})).unwrap();
    assert_eq!(listed["commands"], json!([]));
    // Read again, it says where it would run now; confirmed there, it runs there.
    let again = checked(&user, &agent, line);
    assert_eq!(again["workspace"], Value::Null, "{again}");
    assert_ne!(again["folder"], read["folder"], "{again}");
    let run = start_as(&user, &agent, line, &again).unwrap()["run"].clone();
    let id = run["run"].as_str().unwrap();
    eventually("its end", || output(&user, id)["state"] == "exited");
    assert!(!main.join("build").exists());
}

#[test]
fn only_the_words_the_folder_and_the_machine_confirmed_are_run() {
    let user = user();
    let (agent, ..) = session(&user);
    let line = "./xdg-open a";
    let read = checked(&user, &agent, line);
    for (key, other) in [
        ("words", json!(["./xdg-open", "b"])),
        ("folder", json!("~")),
        ("machine", json!("elsewhere")),
    ] {
        let mut confirmed = read.clone();
        confirmed[key] = other;
        let (code, _) = start_as(&user, &agent, line, &confirmed).unwrap_err();
        assert_eq!(code, "changed", "{key}");
    }
    let listed = user.call("run.list", json!({"ended": true})).unwrap();
    assert_eq!(listed["commands"], json!([]));
    start_as(&user, &agent, line, &read).unwrap();
}

#[test]
fn a_cd_on_the_first_line_is_where_the_block_runs() {
    let user = user();
    let (agent, _, workspace) = session(&user);
    let api = workspace.join("api");
    let notes = user.path("home/notes");
    std::fs::create_dir_all(&api).unwrap();
    std::fs::create_dir_all(&notes).unwrap();
    std::os::unix::fs::symlink(&notes, workspace.join("linked")).unwrap();
    let (api, notes) = (api.canonicalize().unwrap(), notes.canonicalize().unwrap());

    for (block, folder, project) in [
        ("cd api\npwd".to_owned(), &api, json!("app")),
        (format!("cd {} && pwd", api.display()), &api, json!("app")),
        ("cd ~/notes\npwd".to_owned(), &notes, Value::Null),
        // The folder a link leads to is the one said and run in.
        ("cd linked\npwd".to_owned(), &notes, Value::Null),
        ("cd linked\ncd ../api\npwd".to_owned(), &api, json!("app")),
    ] {
        let read = checked(&user, &agent, &block);
        assert_eq!(read["refused"], Value::Null, "{block:?}: {read}");
        assert_eq!(read["words"], json!(["pwd"]), "{block:?}: {read}");
        assert_eq!(read["project"], project, "{block:?}: {read}");
        if folder == &notes {
            assert_eq!(read["folder"], "~/notes", "{block:?}: {read}");
        }
        let run = ended(&user, &agent, &block);
        assert_eq!(run["output"], folder.to_str().unwrap(), "{block:?}");
        assert_eq!(run["folder"], folder.to_str().unwrap(), "{block:?}");
        assert_eq!(run["line"], "pwd", "{block:?}");
    }
}

#[test]
fn the_commands_of_a_block_run_in_order_and_the_first_that_fails_stops_the_rest() {
    let user = user();
    let (agent, _, workspace) = session(&user);
    std::fs::create_dir_all(workspace.join("api")).unwrap();
    let api = workspace.join("api").canonicalize().unwrap();
    script(&workspace, "fails.sh", "#!/bin/sh\necho broken\nexit 3\n");

    let run = ended(
        &user,
        &agent,
        "echo one\ncd api\npwd && echo 'two  words'\n",
    );

    let api = api.to_str().unwrap();
    assert_eq!(
        run["output"],
        format!("$ echo one\none\n$ cd {api}\n$ pwd\n{api}\n$ echo 'two  words'\ntwo  words")
    );
    assert_eq!(run["exit_code"], 0, "{run}");
    assert_eq!(
        run["line"],
        format!("echo one && cd {api} && pwd && echo 'two  words'")
    );
    prompted(
        &user,
        &[
            "exited with code 0",
            "Ran, in order: `echo one`, `pwd`, `echo 'two  words'`.",
        ],
    );

    let run = ended(&user, &agent, "echo one\n./fails.sh\ntouch never\n");

    assert_eq!(run["exit_code"], 3, "{run}");
    assert_eq!(run["output"], "$ echo one\none\n$ ./fails.sh\nbroken");
    assert!(
        !workspace.join("never").exists(),
        "what follows did not run"
    );
    let id = run["run"].as_str().unwrap();
    let told = prompted(&user, &[&format!("(run {id})")]);
    assert!(
        told.contains("exited with code 3")
            && told.contains(
                "Ran, in order: `echo one`, `./fails.sh`, which failed. Not run: `touch never`."
            ),
        "{told}"
    );
    let listed = user
        .call("run.list", json!({"tree": agent, "ended": true}))
        .unwrap();
    assert_eq!(listed["commands"].as_array().unwrap().len(), 2, "{listed}");

    // One the block was to make, and that is not there when its turn comes.
    let run = ended(&user, &agent, "echo one\n./made.sh\ntouch never\n");
    assert_eq!(run["exit_code"], 127, "{run}");
    assert!(
        run["output"]
            .as_str()
            .unwrap()
            .contains("cannot run ./made.sh"),
        "{run}"
    );
    assert!(!workspace.join("never").exists());
}

#[test]
fn a_folder_that_is_not_there_runs_nothing_and_says_so() {
    let user = user();
    let (agent, _, workspace) = session(&user);
    std::fs::create_dir_all(workspace.join("closed")).unwrap();
    let closed = std::fs::Permissions::from_mode(0o600);
    std::fs::set_permissions(workspace.join("closed"), closed).unwrap();

    for (block, said) in [
        ("cd gone\ntouch made", "There is no folder gone"),
        ("touch made\ncd gone\nls", "There is no folder gone"),
        ("cd gone/..\ntouch made", "There is no folder gone/.."),
        ("cd ~/gone\ntouch made", "There is no folder ~/gone"),
        ("cd ~/gone\nls | tee made", "There is no folder ~/gone"),
        ("cd README.md\ntouch made", "README.md is not a folder"),
        ("cd closed\ntouch made", "may not enter the folder closed"),
        ("cd\ntouch made", "“cd” takes one folder"),
        ("cd -\ntouch made", "“cd” takes one folder"),
        ("cd ~", "no command"),
    ] {
        let why = refused(&user, &agent, block);
        assert!(why.contains(said), "{block:?}: {why}");
    }

    assert!(!workspace.join("made").exists());
    let listed = user.call("run.list", json!({"ended": true})).unwrap();
    assert_eq!(listed["commands"], json!([]));
}

#[test]
fn a_block_with_a_pipe_runs_in_a_shell_on_the_user_s_click() {
    let user = user();
    let (agent, _, workspace) = session(&user);
    std::fs::create_dir_all(workspace.join("api")).unwrap();
    std::fs::write(workspace.join("api/items.txt"), "b\na\nc\n").unwrap();
    let api = workspace.join("api").canonicalize().unwrap();
    let block = "cd api\n# the two first\nsort items.txt | head -n 2 > first.txt\n\
                 for x in $(cat first.txt); do echo \"item $x in $WAYLAND_DISPLAY\"; done\npwd";

    let read = checked(&user, &agent, block);

    assert_eq!(read["refused"], Value::Null, "{read}");
    assert_eq!(read["commands"], json!([]), "{read}");
    assert_eq!(read["words"], json!([]), "an older window runs none of it");
    let text = block.strip_prefix("cd api\n").unwrap();
    assert_eq!(read["shell"], text, "whole, as written");
    let folder = read["folder"].as_str().unwrap();
    assert!(folder.ends_with("/api"), "{read}");
    let run = ended(&user, &agent, block);
    assert_eq!(
        run["output"],
        format!(
            "item a in {DISPLAY}\nitem b in {DISPLAY}\n{}",
            api.display()
        )
    );
    assert_eq!(run["exit_code"], 0, "{run}");
    assert_eq!(run["line"], text, "{run}");
    assert_eq!(run["folder"], api.to_str().unwrap(), "{run}");
    // Told of its end as of any run of the user's.
    let id = run["run"].as_str().unwrap();
    prompted(&user, &["The user ran `", &format!("(run {id})")]);
    // Run again from its drawer, it is given to a shell again.
    let again = user.call("run.restart", json!({"run": id})).unwrap();
    let again = again["run"]["run"].as_str().unwrap().to_owned();
    eventually("its end", || output(&user, &again)["state"] == "exited");
    assert_eq!(output(&user, &again)["output"], run["output"]);
}

#[test]
fn a_block_given_to_a_shell_stops_where_the_shell_does() {
    let user = user();
    let (agent, _, workspace) = session(&user);

    let run = ended(&user, &agent, "echo one | cat\nfalse\ntouch never");

    assert_eq!(run["exit_code"], 1, "{run}");
    assert_eq!(run["output"], "one", "{run}");
    assert!(!workspace.join("never").exists());
    // Not at a part of a pipe that the next one closes.
    let run = ended(&user, &agent, "yes | head -n 1\necho two");
    assert_eq!(run["output"], "y\ntwo", "{run}");
    // Nor at a failure on the left of `&&`, as in the user's terminal.
    let run = ended(&user, &agent, "false && ls | wc -l\necho two");
    assert_eq!(run["output"], "two", "{run}");
}

#[test]
fn a_block_with_hidden_characters_is_refused_with_or_without_a_shell() {
    let user = user();
    let (agent, _, workspace) = session(&user);

    for block in ["touch made\u{202e}", "touch made\u{200b} | cat"] {
        let why = refused(&user, &agent, block);
        assert!(why.contains("does not show"), "{block:?}: {why}");
        assert_eq!(checked(&user, &agent, block)["shell"], Value::Null);
    }

    let listed = user.call("run.list", json!({"ended": true})).unwrap();
    assert_eq!(listed["commands"], json!([]));
    let made = std::fs::read_dir(&workspace).unwrap().any(|entry| {
        let name = entry.unwrap().file_name();
        name.to_string_lossy().starts_with("made")
    });
    assert!(!made, "nothing ran");
}

#[test]
fn only_the_text_the_check_read_is_given_to_a_shell() {
    let user = user();
    let (agent, _, workspace) = session(&user);
    let block = "touch made | cat";
    let read = checked(&user, &agent, block);

    for other in [json!("touch made | wc"), Value::Null] {
        let mut confirmed = read.clone();
        confirmed["shell"] = other;
        let (code, _) = start_as(&user, &agent, block, &confirmed).unwrap_err();
        assert_eq!(code, "changed");
    }
    // A shell said of a block that needs none starts nothing either.
    let mut confirmed = checked(&user, &agent, "touch made");
    confirmed["shell"] = json!("touch made");
    let (code, _) = start_as(&user, &agent, "touch made", &confirmed).unwrap_err();
    assert_eq!(code, "changed");
    assert!(!workspace.join("made").exists());
}

/// The way a shell runs the user's block is the user's client alone: `run.start`, on a connection
/// no agent started (`daemon.rs`) or signed by the device of a member. An agent has its tools, and
/// none of them leads there.
#[test]
fn no_call_of_an_agent_starts_a_shell_this_way() {
    // The daemon's refusal by the client's ancestry is what is tested: the run's private mount
    // namespace, which hides the daemon's socket before that, is left out.
    let user = User::with_fake_agent()
        .with_allowing_judge()
        .with_env("FLOTTILLE_TEST_NO_USER_NAMESPACES", "1");
    let (agent, mcp, workspace) = session(&user);
    let block = "echo a | tee made";
    let read = checked(&user, &agent, block);
    assert_eq!(read["shell"], block, "the user's own click would run it");

    // Its process speaks to the socket as the window does, with what the window would send.
    let confirmed = json!({"words": [], "folder": read["folder"], "machine": read["machine"],
        "shell": block});
    let asked = [
        json!({"id": "1", "method": "run.check", "params": {"agent": agent, "line": block, "language": "sh"}}),
        json!({"id": "2", "method": "run.start",
            "params": {"agent": agent, "line": block, "language": "sh", "read": confirmed}}),
    ];
    std::fs::write(
        workspace.join("asks.py"),
        format!(
            "import socket\ns = socket.socket(socket.AF_UNIX)\ns.connect({:?})\n\
             s.settimeout(10)\nf = s.makefile('r')\nfor line in {:?}:\n    \
             s.sendall(line.encode() + b'\\n')\n    print(f.readline(), flush=True)\n",
            user.path("runtime/flottille/daemon.sock")
                .display()
                .to_string(),
            asked.iter().map(Value::to_string).collect::<Vec<_>>(),
        ),
    )
    .unwrap();
    let answer = mcp.call("run", json!({"line": "python3 asks.py"}));
    let said = "refused: this client was started by an agent";
    assert_eq!(answer.text.matches(said).count(), 2, "{}", answer.text);

    // Its tools: none has the method's name, and `run` takes no shell.
    for tool in ["run.start", "run.check", "run_start"] {
        let called = mcp.call(
            tool,
            json!({"agent": agent, "line": block, "read": confirmed}),
        );
        assert!(called.error, "{tool}: {}", called.text);
    }
    for args in [
        json!({"line": block}),
        json!({"line": block, "by_user": true}),
        json!({"line": block, "read": confirmed}),
        json!({"line": "ls", "shell": block}),
    ] {
        let called = mcp.call("run", args.clone());
        assert!(called.error, "{args}: {}", called.text);
    }

    assert!(!workspace.join("made").exists(), "nothing ran");
    let listed = user.call("run.list", json!({"ended": true})).unwrap();
    let by_user = |run: &&Value| run["by_user"] == true;
    let commands = listed["commands"].as_array().unwrap();
    assert_eq!(commands.iter().filter(by_user).count(), 0, "{listed}");
}

#[test]
fn an_agent_s_run_with_a_pipe_is_refused_and_says_the_user_can_run_it() {
    let user = user();
    let (_, mcp, workspace) = session(&user);

    let called = mcp.call("run", json!({"line": "echo a | tee made"}));

    assert!(called.error, "{}", called.text);
    assert!(
        called.text.contains("runs a command without a shell")
            && called.text.contains("The user can run it")
            && called.text.contains("marked `sh`"),
        "{}",
        called.text
    );
    assert!(!workspace.join("made").exists());
}

#[test]
fn a_block_finds_its_last_run_again_after_a_restart() {
    let user = user();
    let (agent, ..) = session(&user);
    let ask = |block: &str| {
        user.call(
            "run.check",
            json!({"agent": agent, "line": "echo one\necho two", "block": block}),
        )
        .unwrap()
    };
    assert_eq!(ask("12:0")["last"], Value::Null);
    let read = ask("12:0");
    let confirmed = json!({"words": [], "folder": read["folder"], "machine": read["machine"],
        "commands": read["commands"]});
    let mut ids = Vec::new();
    for _ in 0..2 {
        let started = user
            .call(
                "run.start",
                json!({"agent": agent, "line": "echo one\necho two", "read": confirmed,
                    "block": "12:0"}),
            )
            .unwrap();
        let id = started["run"]["run"].as_str().unwrap().to_owned();
        eventually("its end", || output(&user, &id)["state"] == "exited");
        ids.push(id);
    }
    // Dismissed from the Runs, it is still the block's.
    user.call("run.dismiss", json!({"run": ids[1]})).unwrap();

    assert!(user.run(&["daemon", "stop"]).status.success());

    let last = ask("12:0")["last"].clone();
    assert_eq!(last["run"], ids[1].as_str(), "the last of its runs: {last}");
    assert_eq!(last["block"], "12:0", "{last}");
    assert_eq!(last["begun"], 2, "both commands started: {last}");
    assert_eq!(
        last["tail"],
        json!(["$ echo one", "one", "$ echo two", "two"])
    );
    assert_eq!(ask("12:1")["last"], Value::Null, "another block's");
}

#[test]
fn stopping_the_run_starts_none_of_those_left() {
    let user = user();
    let (agent, _, workspace) = session(&user);
    let run = started(&user, &agent, "echo one\n./server.sh\ntouch never");
    let id = run["run"].as_str().unwrap();
    eventually("the second command", || {
        let shown = output(&user, id);
        shown["output"].as_str().unwrap().ends_with("listening")
    });

    let stopped = user.call("run.stop", json!({"run": id})).unwrap();

    assert_eq!(stopped["run"]["state"], "stopped", "{stopped}");
    assert_eq!(stopped["run"]["stopped_by"], "user", "{stopped}");
    let told = prompted(&user, &[&format!("(run {id})"), "stopped by the user"]);
    assert!(
        told.contains("Ran, in order: `echo one`, `./server.sh`. Not run: `touch never`."),
        "{told}"
    );
    assert!(!workspace.join("never").exists());
}

#[test]
fn a_block_of_several_commands_restarts_whole() {
    let user = user();
    let (agent, _, workspace) = session(&user);
    std::fs::create_dir_all(workspace.join("my api")).unwrap();
    let first = ended(&user, &agent, "echo one\ncd 'my api'\npwd\ncd ..\npwd");

    let again = user
        .call("run.restart", json!({"run": first["run"]}))
        .unwrap()["run"]
        .clone();

    let id = again["run"].as_str().unwrap();
    eventually("its end", || output(&user, id)["state"] == "exited");
    assert_eq!(again["line"], first["line"]);
    assert_eq!(output(&user, id)["output"], first["output"]);
}

/// The review of #2451: read a second time, a line lost its second `cd`.
#[test]
fn a_restart_runs_what_ran_where_it_ran_whatever_the_cds_it_begins_with() {
    let user = user();
    let (agent, _, workspace) = session(&user);
    std::fs::create_dir_all(workspace.join("app/build/cd")).unwrap();
    std::fs::create_dir_all(workspace.join("my app")).unwrap();
    for block in [
        "cd app\npwd",
        "cd app\ncd build\npwd",
        "cd app && cd build && pwd",
        "cd app && cd build\npwd\ncd ..\npwd",
        "cd 'my app'\npwd && pwd",
        "cd app; pwd",
        "cd app; cd build; pwd",
        "cd app;\ncd build\npwd",
        "cd app;\ncd build;\npwd",
        "cd app\ncd build; pwd",
        "cd app && cd build; pwd | cat",
        "cd app\ncd build\npwd | cat",
        "cd app\npwd | cat\ncd build\npwd",
        "cd app || exit 1\ncd build\npwd",
        "cd app; cd build && cd cd; pwd",
        "cd app; # there\ncd build\npwd",
    ] {
        let first = ended(&user, &agent, block);
        assert_eq!(first["exit_code"], 0, "{block:?}: {first}");
        // Twice: the run of a restart restarts too.
        let mut last = first["run"].clone();
        for _ in 0..2 {
            let again = user.call("run.restart", json!({"run": last})).unwrap();
            last = again["run"]["run"].clone();
            let id = last.as_str().unwrap();
            eventually("its end", || output(&user, id)["state"] != "running");
            let again = output(&user, id);
            for key in ["output", "folder", "line", "exit_code"] {
                assert_eq!(again[key], first[key], "{block:?}: {key}");
            }
        }
    }

    // What it deletes is what it deleted, where it did.
    let run = ended(&user, &agent, "cd app; cd build; rm -rf *");
    assert!(!workspace.join("app/build/cd").exists(), "{run}");
    let again = user
        .call("run.restart", json!({"run": run["run"]}))
        .unwrap();
    let id = again["run"]["run"].as_str().unwrap();
    eventually("its end", || output(&user, id)["state"] != "running");
    assert!(workspace.join("app/build").exists(), "the folder above");
}

#[test]
fn a_block_of_another_shell_that_needs_one_is_refused_and_its_plain_commands_run() {
    let user = user();
    let (agent, _, workspace) = session(&user);
    std::fs::create_dir_all(workspace.join("build/kept")).unwrap();
    let asked = |language: Option<&str>, block: &str| {
        let mut params = json!({"agent": agent, "line": block});
        if let Some(language) = language {
            params["language"] = language.into();
        }
        let read = user.call("run.check", params.clone()).unwrap();
        params["read"] = json!({"words": read["words"], "folder": read["folder"],
            "machine": read["machine"]});
        if read["shell"].is_string() {
            params["read"]["shell"] = read["shell"].clone();
        }
        (read, user.call("run.start", params))
    };

    for language in ["fish", "zsh", "ksh"] {
        let (read, started) = asked(Some(language), "set DIR build\nrm -rf $DIR/*");
        let why = read["refused"].as_str().unwrap_or_default();
        assert!(why.contains(&format!("a {language} block")), "{read}");
        assert_eq!(read["shell"], Value::Null, "{read}");
        assert_eq!(started.unwrap_err(), ("refused".to_owned(), why.to_owned()));
        let (read, started) = asked(Some(language), "echo plain");
        assert_eq!(read["refused"], Value::Null, "{read}");
        started.unwrap();
    }
    // A client that does not say it may hold any.
    let (read, started) = asked(None, "echo a | cat");
    let why = read["refused"].as_str().unwrap_or_default();
    assert!(why.contains("update"), "{read}");
    assert_eq!(started.unwrap_err().0, "refused");
    for language in ["sh", "bash", "shell", "Bash"] {
        let (read, started) = asked(Some(language), "echo a | cat");
        assert_eq!(read["shell"], "echo a | cat", "{language}: {read}");
        started.unwrap();
    }
    assert!(workspace.join("build/kept").exists());
}

#[test]
fn a_command_that_cannot_start_is_the_one_the_run_is_at() {
    let user = user();
    let (agent, ..) = session(&user);

    let run = ended(&user, &agent, "echo one\n./made.sh\necho never");

    assert_eq!(run["exit_code"], 127, "{run}");
    assert_eq!(run["begun"], 2, "the one that could not start: {run}");
}

#[test]
fn a_stop_ends_what_every_command_of_the_block_left_open() {
    let user = user();
    let (agent, _, workspace) = session(&user);
    let run = started(&user, &agent, "./leaves.sh\necho two\n./server.sh");
    let id = run["run"].as_str().unwrap();
    eventually("the last command", || {
        let shown = output(&user, id);
        shown["output"].as_str().unwrap().contains("listening")
    });
    let pid = std::fs::read_to_string(workspace.join("left.pid")).unwrap();
    assert!(alive(pid.trim()), "it stays while the block goes on");

    user.call("run.stop", json!({"run": id})).unwrap();

    let left = alive(pid.trim());
    let _ = std::process::Command::new("kill").arg(pid.trim()).status();
    assert!(!left, "what the first command left open goes on");
}

/// A window that knows one command only reads `words` and confirms them.
#[test]
fn an_older_window_never_runs_the_first_of_several_commands() {
    let user = user();
    let (agent, _, workspace) = session(&user);
    let block = "touch made\ntouch other";

    let read = checked(&user, &agent, block);

    assert_eq!(read["words"], json!([]), "it has nothing to run: {read}");
    let mut confirmed = read.clone();
    confirmed["commands"] = Value::Null;
    for words in [json!([]), json!(["touch", "made"])] {
        confirmed["words"] = words;
        let (code, _) = start_as(&user, &agent, block, &confirmed).unwrap_err();
        assert_eq!(code, "changed");
    }
    assert!(!workspace.join("made").exists());
}
