//! The scenarios of #2140: a shell block of an agent's message has Run beside Copy; a click asks
//! first, in the confirmation dialog, with the command whole and where it runs; confirmed, it is a
//! run of the conversation's agent, marked as the user's in the Runs, and its end is a toast. On
//! GPUI's test platform in front of a real daemon whose agents are the fake ACP agent, with
//! throwaway users. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::session::SessionPage;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    ElementId, Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext, px, size,
};
use serde_json::{Value, json};

/// A command, a block of another language, and a command that needs a shell.
const REPLY: &str = "Open it:\n\n```sh\necho opened proto.html\n```\n\nIt is:\n\n\
    ```rust\nfn main() {}\n```\n\nOr count:\n\n```bash\nls | wc -l\n```\n\nThat is all.";
const LINE: &str = "echo opened proto.html";

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "show the blocks", "do": [{"say": REPLY}]}]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn idle(user: &User, agent: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] != "idle" {
        assert!(Instant::now() < deadline, "the first turn never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A session in the workspace `w` of the project `app`, its first turn ended on [`REPLY`].
fn session(user: &User) -> String {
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
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "w", "message": "show the blocks"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    idle(user, &id);
    id
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        step(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        step(shell, cx);
    }
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1600.), px(1200.)));
    (shell, cx)
}

/// The session's page, its reply shown.
fn open<'a>(
    user: &User,
    agent: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(agent)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(agent), cx));
    until(&shell, cx, "the reply shows", |cx| {
        buttons(cx, "copy-code").len() == 3
    });
    settle(&shell, cx);
    (shell, cx)
}

/// The buttons `<name>-<at>` of the blocks on screen, in the order of their blocks.
fn buttons(cx: &mut VisualTestContext, name: &str) -> Vec<ElementId> {
    cx.update(|window, _| {
        (0..REPLY.len())
            .map(|at| ElementId::from(format!("{name}-{at}")))
            .filter(|id| window.try_find(id.clone()).is_some())
            .collect()
    })
}

fn label(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn drawn(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// Clicks the Run of the shell block `at`, and waits for what its machine says it would run.
fn ask(shell: &Entity<Shell>, cx: &mut VisualTestContext, at: usize) {
    let run = buttons(cx, "run-code")[at].clone();
    click(shell, cx, run);
    until(shell, cx, "what it would run", |cx| {
        drawn(cx, "run-line-place")
    });
    settle(shell, cx);
}

/// The commands the dialog lists, as it says them.
fn listed_commands(cx: &mut VisualTestContext) -> Vec<String> {
    (0..9)
        .map_while(|nth| label(cx, format!("run-line-command-{nth}")))
        .collect()
}

/// The dialog on `line`, as a click on a block holding it would open it.
fn ask_line(shell: &Entity<Shell>, cx: &mut VisualTestContext, line: &str) {
    let page = page(shell, cx);
    page.update_in(cx, |page, window, cx| {
        page.ask_run_line(line.into(), window, cx)
    });
    until(shell, cx, "what it would run", |cx| {
        drawn(cx, "run-line-place")
    });
    settle(shell, cx);
}

fn page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap()
}

fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|toast| toast.title().to_owned())
            .collect()
    })
}

/// Every run the daemon knows, ended ones too.
fn runs(user: &User) -> Vec<Value> {
    user.call("run.list", json!({"ended": true})).unwrap()["commands"]
        .as_array()
        .unwrap()
        .clone()
}

#[gpui_kit::test]
fn a_shell_block_has_run_beside_copy_and_another_block_has_none(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (_shell, cx) = open(&user, &agent, cx);

    let (run, copy) = (buttons(cx, "run-code"), buttons(cx, "copy-code"));

    assert_eq!(copy.len(), 3, "every block has Copy");
    assert_eq!(run.len(), 2, "the two shell blocks alone have Run");
    assert_eq!(label(cx, run[0].clone()).as_deref(), Some("Run"));
    cx.update(|window, _| {
        let (run, copy) = (
            window.find(run[0].clone()).bounds(),
            window.find(copy[0].clone()).bounds(),
        );
        assert_eq!(run.origin.y, copy.origin.y, "on one line");
        assert!(run.right() <= copy.left(), "Run before Copy, not over it");
    });
}

#[gpui_kit::test]
fn run_opens_the_dialog_with_the_command_and_where_it_runs(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (shell, cx) = open(&user, &agent, cx);
    assert!(!drawn(cx, "run-line-place"));

    ask(&shell, cx, 0);

    // The program and each argument apart, as they are given.
    for (at, word) in ["echo", "opened", "proto.html"].into_iter().enumerate() {
        let shown = label(cx, format!("run-line-word-{at}"));
        assert_eq!(shown.as_deref(), Some(word));
    }
    assert!(!drawn(cx, "run-line-word-3"));
    let place = label(cx, "run-line-place").unwrap();
    assert!(place.starts_with("On "), "the machine is named: {place}");
    assert!(place.contains("the workspace w of app (/"), "{place}");
    assert!(place.contains("The agent sees its output"), "{place}");
    assert!(!drawn(cx, "run-line-more"), "it is all in sight");
    assert!(runs(&user).is_empty(), "nothing runs before the answer");
}

#[gpui_kit::test]
fn confirming_starts_a_run_of_the_agent_listed_as_the_user_s(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (shell, cx) = open(&user, &agent, cx);
    ask(&shell, cx, 0);

    // Run has the focus: Enter is the answer, once the key is released.
    cx.simulate_keystrokes("enter");
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
    });

    until(&shell, cx, "its end said in a toast", |cx| {
        toasts(&shell, cx) == ["The command ended"]
    });
    let listed = runs(&user);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["agent"], agent.as_str());
    assert_eq!(listed[0]["by_user"], true);
    assert_eq!(listed[0]["line"], LINE);
    assert_eq!(listed[0]["workspace"], "w");
    let id = listed[0]["run"].as_str().unwrap().to_owned();
    let page = page(&shell, cx);
    until(&shell, cx, "it is in the page's Runs", |cx| {
        page.read_with(cx, |page, cx| {
            let list = page.commands(cx).read(cx);
            list.arranged().kept.iter().any(|row| row.run == id)
                && list.said_by(&id).as_deref() == Some("you")
        })
    });
    settle(&shell, cx);
    assert!(!drawn(cx, "run-line-place"), "the dialog closed");
}

#[gpui_kit::test]
fn escape_and_cancel_run_nothing(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (shell, cx) = open(&user, &agent, cx);
    ask(&shell, cx, 0);
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert!(!drawn(cx, "run-line-place"), "Escape closed it");

    ask(&shell, cx, 0);
    click(&shell, cx, "run-line-cancel");
    assert!(!drawn(cx, "run-line-place"), "Cancel closed it");
    assert!(runs(&user).is_empty(), "nothing ran");
}

#[gpui_kit::test]
fn a_command_that_needs_a_shell_says_why_and_does_not_run(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (shell, cx) = open(&user, &agent, cx);

    ask(&shell, cx, 1);

    assert_eq!(label(cx, "run-line-text").as_deref(), Some("ls | wc -l"));
    let why = label(cx, "run-line-refused").unwrap();
    assert!(why.contains("without a shell"), "{why}");
    click(&shell, cx, "run-line-action");
    assert!(drawn(cx, "run-line-text"), "its button does nothing");
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert!(!drawn(cx, "run-line-text"));
    assert!(runs(&user).is_empty());
}

#[gpui_kit::test]
fn a_command_of_a_bot_s_message_runs_in_the_home_and_opens_its_drawer(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    // A bot speaks to the user through `tell` alone.
    user.fake_script(json!({"turns": [{"when": "show the blocks", "do": [
        {"mcp": {"tool": "tell", "arguments": {"text": REPLY}}}]}]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "ask",
                "default": true}),
        )
        .unwrap();
    let bot = made["bot"]["id"].as_str().unwrap().to_owned();
    user.call(
        "bot.send",
        json!({"bot": bot, "message": "show the blocks"}),
    )
    .unwrap();
    idle(&user, &bot);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's reply", |cx| {
        buttons(cx, "run-code").len() == 2
    });
    settle(&shell, cx);

    ask(&shell, cx, 0);
    let place = label(cx, "run-line-place").unwrap();
    assert!(place.contains("your home folder (~)"), "{place}");
    click(&shell, cx, "run-line-action");

    let page = page(&shell, cx);
    until(&shell, cx, "its output in its drawer", |cx| {
        page.read_with(cx, |page, cx| {
            let panel = page.command_panel().read(cx);
            panel.run().is_some() && panel.text().contains("opened proto.html")
        })
    });
    let listed = runs(&user);
    assert_eq!(listed[0]["agent"], bot.as_str(), "{listed:?}");
    assert_eq!(
        listed[0]["folder"],
        user.path("home").canonicalize().unwrap().to_str().unwrap()
    );
}

#[gpui_kit::test]
fn the_dialog_shows_the_home_expanded_and_no_comment(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (shell, cx) = open(&user, &agent, cx);

    ask_line(&shell, cx, "ls ~/Projects/demo/proto.html # not src");

    let whole = format!("{}/Projects/demo/proto.html", user.path("home").display());
    assert_eq!(
        label(cx, "run-line-word-1").as_deref(),
        Some(whole.as_str())
    );
    assert!(!drawn(cx, "run-line-word-2"), "the comment is not run");
    assert!(!drawn(cx, "run-line-refused"));
}

#[gpui_kit::test]
fn a_character_that_does_not_show_and_a_masked_secret_are_said_in_the_dialog(
    cx: &mut TestAppContext,
) {
    let user = user();
    let agent = session(&user);
    let (shell, cx) = open(&user, &agent, cx);
    for (line, said) in [
        ("echo a\u{202e}b", "does not show"),
        ("echo [masked]", "a secret"),
        ("sh -c 'ls | wc'", "gives a shell a command"),
        ("flottille status", "Flottille's own"),
    ] {
        ask_line(&shell, cx, line);
        let why = label(cx, "run-line-refused").unwrap_or_default();
        assert!(why.contains(said), "{line:?}: {why}");
        click(&shell, cx, "run-line-action");
        assert!(drawn(cx, "run-line-refused"), "its button does nothing");
        cx.simulate_keystrokes("escape");
        settle(&shell, cx);
    }
    assert!(runs(&user).is_empty());
}

#[gpui_kit::test]
fn a_command_higher_than_the_dialog_says_there_is_more_below(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (shell, cx) = open(&user, &agent, cx);
    let line = format!("echo {}", vec!["argument"; 40].join(" "));

    ask_line(&shell, cx, &line);

    let more = label(cx, "run-line-more").unwrap_or_default();
    assert!(more.contains("goes on below"), "{more}");
}

#[gpui_kit::test]
fn a_place_that_changed_before_run_is_read_again_and_nothing_runs(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);
    let (shell, cx) = open(&user, &agent, cx);
    ask(&shell, cx, 0);
    let place = label(cx, "run-line-place").unwrap();
    assert!(place.contains("the workspace w of app"), "{place}");
    assert!(!drawn(cx, "run-line-changed"));
    user.call("agent.mode", json!({"agent": agent, "mode": "full"}))
        .unwrap();
    let removed = mcp.call("workspace", json!({"action": "remove"}));
    assert!(!removed.error, "{}", removed.text);

    click(&shell, cx, "run-line-action");

    until(&shell, cx, "the dialog asks again", |cx| {
        drawn(cx, "run-line-changed")
            && label(cx, "run-line-place")
                .is_some_and(|place| place.contains("in the folder of app"))
    });
    let said = label(cx, "run-line-changed").unwrap();
    assert!(
        said.contains("The place changed since you read it"),
        "{said}"
    );
    assert!(runs(&user).is_empty(), "nothing ran");
    settle(&shell, cx);
    // What is read now runs once confirmed.
    click(&shell, cx, "run-line-action");
    until(&shell, cx, "it ran", |_| runs(&user).len() == 1);
    assert_eq!(runs(&user)[0]["workspace"], Value::Null);
}

/// #2445: a block of several commands, with a `cd` before them and one between two.
#[gpui_kit::test]
fn the_dialog_lists_every_command_with_its_folder(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    for folder in ["home/app/api", "home/app/web"] {
        std::fs::create_dir_all(user.path(folder)).unwrap();
    }
    let (shell, cx) = open(&user, &agent, cx);
    let block = "cd ~/app/api\necho one\necho 'two words' && cd ../web\npwd";

    ask_line(&shell, cx, block);

    let place = label(cx, "run-line-place").unwrap();
    assert!(place.contains("in the folder ~/app/api."), "{place}");
    assert!(
        place.contains("the first that fails stops the rest"),
        "{place}"
    );
    assert_eq!(
        listed_commands(cx),
        ["Command 1", "Command 2", "Command 3, in ~/app/web"]
    );
    for (id, word) in [
        ("run-line-word-0", "echo"),
        ("run-line-word-1", "one"),
        ("run-line-1-word-0", "echo"),
        ("run-line-1-word-1", "two words"),
        ("run-line-2-word-0", "pwd"),
    ] {
        assert_eq!(label(cx, id).as_deref(), Some(word), "{id}");
    }
    assert!(runs(&user).is_empty(), "nothing runs before the answer");

    click(&shell, cx, "run-line-action");

    until(&shell, cx, "the three ran", |_| {
        runs(&user)
            .first()
            .is_some_and(|run| run["state"] == "exited")
    });
    let ran = runs(&user);
    assert_eq!(ran.len(), 1, "one run for the block: {ran:?}");
    assert_eq!(ran[0]["exit_code"], 0, "{ran:?}");
    let web = user.path("home/app/web").canonicalize().unwrap();
    assert_eq!(ran[0]["last_line"], web.to_str().unwrap(), "{ran:?}");

    // One command is said as it was, its folder in the sentence alone.
    ask_line(&shell, cx, "cd ~/app/api\npwd");
    until(&shell, cx, "one command and its folder", |cx| {
        label(cx, "run-line-place")
            .is_some_and(|place| place.contains("in the folder ~/app/api. It runs as you."))
    });
    settle(&shell, cx);
    assert!(listed_commands(cx).is_empty());
    assert_eq!(label(cx, "run-line-word-0").as_deref(), Some("pwd"));
}

/// #2445: whatever asked for it, a block is one row of the Runs and one drawer.
#[gpui_kit::test]
fn a_run_of_several_commands_is_one_row_and_one_drawer(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let block = "echo one\necho 'two words' && echo three";
    let read = user
        .call("run.check", json!({"agent": agent, "line": block}))
        .unwrap();
    let confirmed = json!({"words": read["words"], "folder": read["folder"],
        "machine": read["machine"], "commands": read["commands"]});
    let started = user
        .call(
            "run.start",
            json!({"agent": agent, "line": block, "read": confirmed}),
        )
        .unwrap();
    let id = started["run"]["run"].as_str().unwrap().to_owned();
    let (shell, cx) = open(&user, &agent, cx);
    let page = page(&shell, cx);

    until(&shell, cx, "its row", |cx| {
        page.read_with(cx, |page, cx| {
            let rows = page.commands(cx).read(cx).rows();
            rows.iter().filter(|row| row.by_user).count() == 1 && rows.iter().any(|r| r.run == id)
        })
    });
    page.update(cx, |page, cx| page.open_command(&id, cx));

    let whole = "$ echo one\none\n$ echo 'two words'\ntwo words\n$ echo three\nthree";
    until(&shell, cx, "each command above its output", |cx| {
        page.read_with(cx, |page, cx| page.command_panel().read(cx).text() == whole)
    });
    assert_eq!(
        label(cx, "run-drawer-line").as_deref(),
        Some("echo one && echo 'two words' && echo three")
    );
}
