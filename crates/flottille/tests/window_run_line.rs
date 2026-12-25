//! The scenarios of #2140 and #2445: a shell block of an agent's message has Copy, then Run, whose
//! tooltip says where it runs or why it does not; one click runs it, as a run of the conversation's
//! agent marked as the user's in the Runs, and its result unfolds under the block, which finds it
//! again later. On GPUI's test platform in front of a real daemon whose agents are the fake ACP
//! agent, with throwaway users. No window opens on a screen.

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

/// A command, a block of another language, and one that needs a shell.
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

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// The Run of the shell block `nth` once its machine said what it would run, by what it says.
fn run_said(shell: &Entity<Shell>, cx: &mut VisualTestContext, nth: usize) -> String {
    until(shell, cx, "what it would run", |cx| {
        let run = buttons(cx, "run-code").get(nth).cloned();
        run.and_then(|run| label(cx, run))
            .is_some_and(|said| said != "Run")
    });
    settle(shell, cx);
    let run = buttons(cx, "run-code")[nth].clone();
    label(cx, run).unwrap()
}

/// What the foot of the block `nth` says, its time included: none while it has none.
fn foot(cx: &mut VisualTestContext, nth: usize) -> Option<String> {
    let id = buttons(cx, "run-code").get(nth)?.to_string();
    label(cx, id.replace("run-code", "run-foot"))
}

/// The lines under the foot of the block `nth`.
fn written(cx: &mut VisualTestContext, nth: usize) -> Vec<String> {
    let id = buttons(cx, "run-code")[nth].to_string();
    let id = id.replace("run-code", "run-foot-line");
    let (part, at) = id.rsplit_once('-').unwrap();
    (0..30)
        .map_while(|line| label(cx, format!("{part}-{line}-{at}")))
        .collect()
}

fn click_run(shell: &Entity<Shell>, cx: &mut VisualTestContext, nth: usize) {
    let run = buttons(cx, "run-code")[nth].clone();
    click(shell, cx, run);
}

/// A user whose agent answers with `reply`.
fn answering(reply: &str) -> User {
    let user = user();
    user.fake_script(json!({"turns": [{"when": "show the blocks", "do": [{"say": reply}]}]}));
    user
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
fn a_shell_block_has_copy_then_run_and_another_block_has_copy_alone(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (_shell, cx) = open(&user, &agent, cx);

    let (run, copy) = (buttons(cx, "run-code"), buttons(cx, "copy-code"));

    assert_eq!(copy.len(), 3, "every block has Copy");
    assert_eq!(run.len(), 2, "the two shell blocks alone have Run");
    cx.update(|window, _| {
        let (run, copy) = (
            window.find(run[0].clone()).bounds(),
            window.find(copy[0].clone()).bounds(),
        );
        assert_eq!(run.origin.y, copy.origin.y, "on one line");
        assert!(copy.right() <= run.left(), "Run after Copy, not over it");
    });
}

#[gpui_kit::test]
fn one_click_on_run_starts_the_block_and_its_result_unfolds_under_it(cx: &mut TestAppContext) {
    let user =
        answering("Do:\n\n```sh\necho one\necho 'two words' && echo three\n```\n\nThat is all.");
    let agent = session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&agent)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&agent), cx));
    until(&shell, cx, "the reply shows", |cx| {
        buttons(cx, "run-code").len() == 1
    });
    run_said(&shell, cx, 0);
    assert_eq!(foot(cx, 0), None, "no foot before it ran");
    assert!(runs(&user).is_empty(), "nothing runs before the click");

    click_run(&shell, cx, 0);

    until(&shell, cx, "how it ended", |cx| {
        foot(cx, 0).is_some_and(|said| said.starts_with("Done · 3 commands · "))
    });
    settle(&shell, cx);
    assert_eq!(
        written(cx, 0),
        [
            "$ echo one",
            "one",
            "$ echo 'two words'",
            "two words",
            "$ echo three",
            "three"
        ]
    );
    let listed = runs(&user);
    assert_eq!(listed.len(), 1, "one run for the block: {listed:?}");
    assert_eq!(listed[0]["agent"], agent.as_str());
    assert_eq!(listed[0]["by_user"], true);
    assert_eq!(listed[0]["workspace"], "w");
    assert!(
        toasts(&shell, cx).is_empty(),
        "its block says its end: {:?}",
        toasts(&shell, cx)
    );
    // It is in the page's Runs as any other.
    let id = listed[0]["run"].as_str().unwrap().to_owned();
    let page = page(&shell, cx);
    until(&shell, cx, "it is in the page's Runs", |cx| {
        page.read_with(cx, |page, cx| {
            let list = page.commands(cx).read(cx);
            list.arranged().kept.iter().any(|row| row.run == id)
                && list.said_by(&id).as_deref() == Some("you")
        })
    });
    // A click on the line folds what it wrote, another unfolds it.
    let line = buttons(cx, "run-code")[0]
        .to_string()
        .replace("run-code", "run-foot");
    click(&shell, cx, ElementId::from(line.clone()));
    assert!(written(cx, 0).is_empty(), "folded");
    click(&shell, cx, ElementId::from(line));
    assert_eq!(written(cx, 0).len(), 6, "unfolded");
    assert!(run_said(&shell, cx, 0).starts_with("Run again in "));
}

#[gpui_kit::test]
fn run_is_stop_while_it_runs_and_the_foot_says_the_command_under_way(cx: &mut TestAppContext) {
    let user = answering("Do:\n\n```sh\necho one\nsleep 300\ntouch never\n```\n\nThat is all.");
    let agent = session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&agent)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&agent), cx));
    until(&shell, cx, "the reply shows", |cx| {
        buttons(cx, "run-code").len() == 1
    });
    run_said(&shell, cx, 0);

    click_run(&shell, cx, 0);

    until(&shell, cx, "the second command", |cx| {
        foot(cx, 0).is_some_and(|said| said.starts_with("2 of 3 · sleep 300 · "))
    });
    let run = buttons(cx, "run-code")[0].clone();
    assert_eq!(label(cx, run).as_deref(), Some("Stop"));

    // Past the moment a click right after the start is held for.
    settle(&shell, cx);
    click_run(&shell, cx, 0);

    until(&shell, cx, "it stopped", |cx| {
        foot(cx, 0).is_some_and(|said| said.starts_with("Stopped · "))
    });
    assert_eq!(runs(&user)[0]["state"], "stopped");
    assert_eq!(runs(&user)[0]["stopped_by"], "user");
}

/// The review of #2451: the second click of a double one found Stop where Run was.
#[gpui_kit::test]
fn a_second_click_right_after_a_start_or_an_end_does_nothing(cx: &mut TestAppContext) {
    let user = answering("Do:\n\n```sh\nsleep 300\n```\n\nThat is all.");
    let agent = session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&agent)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&agent), cx));
    until(&shell, cx, "the reply shows", |cx| {
        buttons(cx, "run-code").len() == 1
    });
    run_said(&shell, cx, 0);
    let run = buttons(cx, "run-code")[0].clone();
    let states = || -> Vec<Value> { runs(&user).iter().map(|run| run["state"].clone()).collect() };

    cx.update(|window, cx| window.double_click(run.clone(), cx));
    until(&shell, cx, "it runs", |cx| {
        foot(cx, 0).is_some_and(|said| said.starts_with("sleep 300 · "))
    });
    cx.update(|window, cx| window.click(run.clone(), cx));
    settle(&shell, cx);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(states(), ["running"], "the second click stopped nothing");

    // The second click of a double one on Stop runs it no second time.
    cx.update(|window, cx| window.double_click(run.clone(), cx));
    until(&shell, cx, "it stopped", |cx| {
        foot(cx, 0).is_some_and(|said| said.starts_with("Stopped · "))
    });
    cx.update(|window, cx| window.click(run.clone(), cx));
    settle(&shell, cx);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(states(), ["stopped"], "nothing ran again");

    cx.update(|window, cx| window.click(run.clone(), cx));
    until(&shell, cx, "it runs again", |cx| {
        foot(cx, 0).is_some_and(|said| said.starts_with("sleep 300 · "))
    });
    assert_eq!(states().len(), 2);
}

/// The review of #2451: indented with a tab, its closing fence was given to the shell.
#[gpui_kit::test]
fn a_block_indented_with_a_tab_in_a_list_runs_what_it_shows(cx: &mut TestAppContext) {
    let user = answering("1. Do:\n\n\t```sh\n\techo one\n\techo two\n\t```\n\nThat is all.");
    let agent = session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&agent)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&agent), cx));
    until(&shell, cx, "the reply shows", |cx| {
        buttons(cx, "run-code").len() == 1
    });
    let said = run_said(&shell, cx, 0);
    assert!(said.starts_with("Run in "), "{said}");

    click_run(&shell, cx, 0);

    until(&shell, cx, "how it ended", |cx| {
        foot(cx, 0).is_some_and(|said| said.starts_with("Done · 2 commands · "))
    });
    assert_eq!(runs(&user)[0]["line"], "echo one && echo two");
}

#[gpui_kit::test]
fn a_block_that_needs_a_shell_runs_as_one_command(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (shell, cx) = open(&user, &agent, cx);
    let said = run_said(&shell, cx, 1);
    assert!(said.starts_with("Run in "), "{said}");

    click_run(&shell, cx, 1);

    until(&shell, cx, "how it ended", |cx| {
        foot(cx, 1).is_some_and(|said| said.starts_with("Done · "))
    });
    settle(&shell, cx);
    assert!(!foot(cx, 1).unwrap().contains("commands"));
    // README.md and nothing else: what `ls | wc -l` counts.
    assert_eq!(written(cx, 1).len(), 1);
    assert_eq!(foot(cx, 0), None, "the other block's is its own");
}

#[gpui_kit::test]
fn run_says_the_folder_and_the_machine_and_why_it_cannot(cx: &mut TestAppContext) {
    let user = answering(
        "Go:\n\n```sh\ncd ~/app/api\npwd\n```\n\nOr:\n\n```sh\ncd ~/gone\npwd\n```\n\nOr:\n\n\
         ```sh\necho [masked]\n```\n\nThat is all.",
    );
    std::fs::create_dir_all(user.path("home/app/api")).unwrap();
    let agent = session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&agent)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&agent), cx));
    until(&shell, cx, "the reply shows", |cx| {
        buttons(cx, "run-code").len() == 3
    });

    // The machine is said when it is another (`run_line.rs`, `window_remote_rail_runs.rs`).
    assert_eq!(run_said(&shell, cx, 0), "Run in ~/app/api");
    let gone = run_said(&shell, cx, 1).replace('\n', " ");
    assert!(gone.contains("There is no folder"), "{gone}");
    let masked = run_said(&shell, cx, 2).replace('\n', " ");
    assert!(masked.contains("It holds a secret"), "{masked}");
    // Dimmed, it does nothing.
    click_run(&shell, cx, 1);
    settle(&shell, cx);
    assert_eq!(foot(cx, 1), None);
    assert!(runs(&user).is_empty());
}

#[gpui_kit::test]
fn a_block_finds_its_last_run_again_after_a_restart(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (shell, cx) = open(&user, &agent, cx);
    run_said(&shell, cx, 0);
    click_run(&shell, cx, 0);
    until(&shell, cx, "how it ended", |cx| {
        foot(cx, 0).is_some_and(|said| said.starts_with("Done · "))
    });
    let said = foot(cx, 0).unwrap();

    // Another window, the daemon started again.
    assert!(user.run(&["daemon", "stop"]).status.success());
    let connect = Arc::new(user.connector());
    let (again, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1600.), px(1200.)));
    until(&again, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&agent)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&agent), cx));

    until(&again, cx, "the block says its last run", |cx| {
        foot(cx, 0).is_some()
    });
    settle(&again, cx);
    assert_eq!(foot(cx, 0).unwrap(), said);
    assert!(written(cx, 0).is_empty(), "its line alone");
    assert_eq!(foot(cx, 1), None, "the other block never ran");
}

#[gpui_kit::test]
fn a_command_of_a_bot_s_message_runs_in_the_home(cx: &mut TestAppContext) {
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
    assert_eq!(run_said(&shell, cx, 0), "Run in ~");

    click_run(&shell, cx, 0);

    until(&shell, cx, "how it ended", |cx| {
        foot(cx, 0).is_some_and(|said| said.starts_with("Done · "))
    });
    settle(&shell, cx);
    assert_eq!(written(cx, 0), ["opened proto.html"]);
    let listed = runs(&user);
    assert_eq!(listed[0]["agent"], bot.as_str(), "{listed:?}");
    assert_eq!(listed[0]["line"], LINE);
    assert_eq!(
        listed[0]["folder"],
        user.path("home").canonicalize().unwrap().to_str().unwrap()
    );
}

#[gpui_kit::test]
fn a_place_that_changed_before_run_starts_nothing_and_the_foot_says_so(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);
    let (shell, cx) = open(&user, &agent, cx);
    let before = run_said(&shell, cx, 0);
    user.call("agent.mode", json!({"agent": agent, "mode": "full"}))
        .unwrap();
    let removed = mcp.call("workspace", json!({"action": "remove"}));
    assert!(!removed.error, "{}", removed.text);

    click_run(&shell, cx, 0);

    until(&shell, cx, "the foot says it", |cx| {
        foot(cx, 0).is_some_and(|said| said.contains("where it runs has changed"))
    });
    assert!(runs(&user).is_empty(), "nothing ran");
    // Read again, Run says where it runs now, and runs there.
    until(&shell, cx, "Run says the new place", |cx| {
        let run = buttons(cx, "run-code")[0].clone();
        label(cx, run).is_some_and(|said| said != before && said != "Run")
    });
    click_run(&shell, cx, 0);
    until(&shell, cx, "it ran", |cx| {
        foot(cx, 0).is_some_and(|said| said.starts_with("Done · "))
    });
    assert_eq!(runs(&user)[0]["workspace"], Value::Null);
}

#[gpui_kit::test]
fn the_keys_reach_copy_run_and_the_foot(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let (shell, cx) = open(&user, &agent, cx);
    run_said(&shell, cx, 0);
    let ring = format!("{}-focus-ring", buttons(cx, "run-code")[0]);
    // Tab goes from one stop to the next until Run has the focus, and says so.
    let reached = (0..80).any(|_| {
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| window.focus_next(cx));
        settle(&shell, cx);
        gpui_design_system::seen::seen(ring.clone()).is_some_and(|shown| shown > 0.)
    });
    assert!(reached, "Run is a stop of the Tab key");

    cx.simulate_keystrokes("enter");
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
    });

    until(&shell, cx, "how it ended", |cx| {
        foot(cx, 0).is_some_and(|said| said.starts_with("Done · "))
    });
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
