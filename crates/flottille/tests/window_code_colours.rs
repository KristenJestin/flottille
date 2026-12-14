//! The scenarios of #1806: a fenced block of code whose info string names a known language is
//! coloured in the window's palette, off the UI thread and once per block; any other stays plain,
//! a block still streaming is plain until its fence closes, and Copy copies the plain text. On
//! GPUI's test platform in front of real daemons whose agent is the fake ACP agent, with
//! throwaway users (and for another machine, a hub served in the test on 127.0.0.1). No window
//! opens on a screen.

use crate::common;
use crate::remote::{Machine, pc_and_server_on};

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::device::Device;
use flottille_window::highlight::{Highlights, MOST};
use flottille_window::model::elsewhere_id;
use flottille_window::session::COPIED;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_design_system::syntax;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, Hsla, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

const RUST: &str = "fn main() {\n    let greeting = \"hello\";\n}";
const TS: &str = "const answer: number = 42;";
const UNKNOWN: &str = "PRINT \"hello\"\nGOTO 10";

const WAIT: Duration = Duration::from_secs(60);

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// One frame of the window: how many animation frames it asked.
fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    asked
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + WAIT;
    loop {
        step(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        step(shell, cx);
    }
}

fn shows(shell: &Entity<Shell>, cx: &mut VisualTestContext, said: &str) -> bool {
    shell.read_with(cx, |s, cx| {
        s.main().read(cx).session_page().is_some_and(|page| {
            page.read(cx)
                .conversation()
                .read(cx)
                .blocks()
                .iter()
                .any(|b| matches!(b, Block::Text { text } if text == said))
        })
    })
}

/// The colours the view was last given for the block of `code`: each token's text and ink.
fn given(cx: &mut VisualTestContext, code: &str) -> Option<Vec<(String, Hsla)>> {
    cx.update(|_, cx| Highlights::given(code, cx))
}

fn coloured(cx: &mut VisualTestContext, code: &str) -> bool {
    given(cx, code).is_some_and(|tokens| !tokens.is_empty())
}

fn inks(cx: &mut VisualTestContext) -> gpui_design_system::Syntax {
    cx.update(|_, cx| syntax(cx))
}

fn user(script: Value) -> User {
    let user = User::with_fake_agent();
    user.fake_script(script);
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

fn run(user: &User, message: &str) -> String {
    user.call("agent.run", json!({"project": "app", "message": message}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The window of `user`, the session `agent` open in it.
fn window<'a>(
    user: &User,
    device: Option<Device>,
    agent: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect = Arc::new(user.connector());
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1440.), px(1200.)));
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(agent)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(agent), cx));
    until(&shell, cx, "the session's page is open", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).session_page().is_some())
    });
    (shell, cx)
}

/// A session whose agent said `reply` and ended its turn, open in the window.
fn answered<'a>(
    reply: &str,
    cx: &'a mut TestAppContext,
) -> (User, Entity<Shell>, &'a mut VisualTestContext) {
    let user = user(json!({"turns": [{"when": "show it", "do": [{"say": reply}]}]}));
    project(&user);
    let agent = run(&user, "show it");
    eventually("the turn ended", || {
        let shown: Value = user.call("agent.show", json!({"agent": agent})).unwrap();
        shown["agent"]["state"] == "idle"
    });
    let (shell, cx) = window(&user, None, &agent, cx);
    until(&shell, cx, "the reply shows", |cx| shows(&shell, cx, reply));
    settle(&shell, cx);
    (user, shell, cx)
}

/// The ink `tokens` give the text `said`.
fn ink_of(tokens: &[(String, Hsla)], said: &str) -> Option<Hsla> {
    tokens
        .iter()
        .find(|(text, _)| text == said)
        .map(|(_, ink)| *ink)
}

#[gpui_kit::test]
fn a_rust_block_is_coloured_its_keyword_and_string_tokens_in_their_colours(
    cx: &mut TestAppContext,
) {
    let reply = format!("Here:\n\n```rust\n{RUST}\n```\n\nThat is all.");
    let (_user, shell, cx) = answered(&reply, cx);

    until(&shell, cx, "the block is coloured", |cx| coloured(cx, RUST));
    settle(&shell, cx);
    let tokens = given(cx, RUST).unwrap();
    let inks = inks(cx);
    assert_eq!(ink_of(&tokens, "fn"), Some(inks.keyword), "{tokens:?}");
    assert_eq!(ink_of(&tokens, "let"), Some(inks.keyword), "{tokens:?}");
    assert_eq!(
        ink_of(&tokens, "\"hello\""),
        Some(inks.string),
        "{tokens:?}"
    );
    // Punctuation keeps the block's ink.
    assert_eq!(ink_of(&tokens, "{"), None, "{tokens:?}");

    // Once per block: drawn again, it is read from what was kept, not highlighted again.
    let made = cx.update(|_, cx| Highlights::made(cx));
    assert_eq!(made, 1);
    settle(&shell, cx);
    assert_eq!(cx.update(|_, cx| Highlights::made(cx)), made);
}

#[gpui_kit::test]
fn a_typescript_block_named_ts_is_coloured(cx: &mut TestAppContext) {
    let reply = format!("Here:\n\n```ts\n{TS}\n```\n\nThat is all.");
    let (_user, shell, cx) = answered(&reply, cx);

    until(&shell, cx, "the block is coloured", |cx| coloured(cx, TS));
    settle(&shell, cx);
    let tokens = given(cx, TS).unwrap();
    let inks = inks(cx);
    assert_eq!(ink_of(&tokens, "const"), Some(inks.keyword), "{tokens:?}");
    assert_eq!(ink_of(&tokens, "number"), Some(inks.type_), "{tokens:?}");
    assert_eq!(ink_of(&tokens, "42"), Some(inks.number), "{tokens:?}");
}

#[gpui_kit::test]
fn a_block_of_an_unknown_language_stays_plain(cx: &mut TestAppContext) {
    let reply = format!(
        "Here:\n\n```basic\n{UNKNOWN}\n```\n\nAnd none:\n\n```\n{RUST}\n```\n\nThat is all."
    );
    let (_user, shell, cx) = answered(&reply, cx);
    settle(&shell, cx);

    assert_eq!(given(cx, UNKNOWN), Some(Vec::new()), "drawn, and plain");
    assert_eq!(given(cx, RUST), Some(Vec::new()), "no language: plain");
    assert_eq!(
        cx.update(|_, cx| Highlights::made(cx)),
        0,
        "nothing highlighted"
    );
}

#[gpui_kit::test]
fn a_block_still_streaming_is_plain_then_coloured_when_its_fence_closes(cx: &mut TestAppContext) {
    let first = "Here:\n\n```rust\nfn main() {\n    let greeting = \"hello\";\n";
    let code_so_far = "fn main() {\n    let greeting = \"hello\";";
    let reply = format!("{first}}}\n```\n\nThat is all.");
    // The daemon holds back the last word of a reply still streaming and records it when the
    // agent does something else: a permission it asks, which draws nothing.
    let asks = json!({"permission": {"tool": "Bash", "title": "ls"}});
    let user = user(json!({"turns": [{"when": "stream it", "do": [
        {"say": first}, asks, {"hold": "chunk-0"},
        {"say": &reply[first.len()..]}
    ]}]}));
    project(&user);
    let agent = run(&user, "stream it");
    let (shell, cx) = window(&user, None, &agent, cx);

    until(&shell, cx, "the open fence shows", |cx| {
        shows(&shell, cx, first)
    });
    settle(&shell, cx);
    assert_eq!(
        given(cx, code_so_far),
        Some(Vec::new()),
        "its fence open, it is drawn plain"
    );
    assert_eq!(cx.update(|_, cx| Highlights::made(cx)), 0);

    std::fs::write(user.path("fake/chunk-0"), "").unwrap();
    until(&shell, cx, "the fence closes", |cx| {
        shows(&shell, cx, &reply)
    });
    until(&shell, cx, "the block is coloured", |cx| coloured(cx, RUST));
    settle(&shell, cx);
    let tokens = given(cx, RUST).unwrap();
    assert_eq!(ink_of(&tokens, "fn"), Some(inks(cx).keyword), "{tokens:?}");
}

#[gpui_kit::test]
fn copy_of_a_coloured_block_copies_its_plain_text(cx: &mut TestAppContext) {
    let reply = format!("Here:\n\n```rust\n{RUST}\n```\n\nThat is all.");
    let (_user, shell, cx) = answered(&reply, cx);
    until(&shell, cx, "the block is coloured", |cx| coloured(cx, RUST));

    let copy = (0..reply.len())
        .map(|at| ElementId::from(format!("copy-code-{at}")))
        .find(|id| cx.update(|window, _| window.try_find(id.clone()).is_some()))
        .expect("the block's Copy");
    cx.update(|window, cx| window.click(copy, cx));
    settle(&shell, cx);
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some(RUST)
    );
    let toasts: Vec<String> = shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|toast| toast.title().to_owned())
            .collect()
    });
    assert_eq!(toasts, [COPIED]);
}

#[gpui_kit::test]
fn a_block_above_the_size_bound_stays_plain(cx: &mut TestAppContext) {
    let line = "let a = \"a\";\n";
    let big = line.repeat(MOST / line.len() + 1);
    let big = big.trim_end();
    assert!(big.len() > MOST);
    let reply = format!("Here:\n\n```rust\n{big}\n```\n\nThat is all.");
    let (_user, shell, cx) = answered(&reply, cx);
    settle(&shell, cx);

    assert_eq!(given(cx, big), Some(Vec::new()), "drawn, and plain");
    assert_eq!(
        cx.update(|_, cx| Highlights::made(cx)),
        0,
        "never highlighted"
    );
}

#[gpui_kit::test]
fn a_session_on_another_machine_colours_the_same(cx: &mut TestAppContext) {
    let reply = format!("Here:\n\n```rust\n{RUST}\n```\n\nThat is all.");
    let script = json!({"turns": [{"when": "", "do": [{"say": reply}]}]});
    let (_hub, pc, server) = pc_and_server_on(Machine::of(user(script.clone())), user(script));
    project(&server.user);
    let started = server
        .user
        .call(
            "agent.start",
            json!({"project": "app", "message": "Show it"}),
        )
        .unwrap();
    let there = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the server's session answered", || {
        let shown = server
            .user
            .call("agent.show", json!({"agent": there, "after": 0}))
            .unwrap();
        shown.to_string().contains("That is all.")
    });

    let device = Some(Device::in_folder(pc.folder()));
    let (shell, cx) = window(&pc.user, device, &elsewhere_id("server", &there), cx);
    until(&shell, cx, "the server's reply shows", |cx| {
        shows(&shell, cx, &reply)
    });
    until(&shell, cx, "the block is coloured here", |cx| {
        coloured(cx, RUST)
    });
    settle(&shell, cx);
    let tokens = given(cx, RUST).unwrap();
    assert_eq!(ink_of(&tokens, "fn"), Some(inks(cx).keyword), "{tokens:?}");
}

#[gpui_kit::test]
fn the_colours_fade_in_from_the_block_s_ink_then_nothing_moves(cx: &mut TestAppContext) {
    let reply = format!("Here:\n\n```rust\n{RUST}\n```\n\nThat is all.");
    let user = user(json!({"turns": [{"when": "show it", "do": [{"say": reply}]}]}));
    project(&user);
    let agent = run(&user, "show it");
    eventually("the turn ended", || {
        let shown: Value = user.call("agent.show", json!({"agent": agent})).unwrap();
        shown["agent"]["state"] == "idle"
    });
    let (shell, cx) = window(&user, None, &agent, cx);

    // The colours move from the block's ink to their own over a few frames, not at once.
    until(&shell, cx, "the block is coloured", |cx| coloured(cx, RUST));
    let keyword = inks(cx).keyword;
    let mut seen = Vec::new();
    for _ in 0..40 {
        let ink = ink_of(&given(cx, RUST).unwrap(), "fn").unwrap();
        if seen.last() != Some(&ink) {
            seen.push(ink);
        }
        if ink == keyword {
            break;
        }
        step(&shell, cx);
    }
    assert_eq!(seen.last(), Some(&keyword), "it ends in the keyword's ink");
    assert!(seen.len() >= 3, "it passes through inks between: {seen:?}");

    // Faded in, the window comes to rest: a second of its clock with no animation frame asked.
    let deadline = Instant::now() + WAIT;
    let mut quiet = 0;
    while quiet < 60 {
        assert!(Instant::now() < deadline, "the window never came to rest");
        quiet = if step(&shell, cx) == 0 { quiet + 1 } else { 0 };
    }
    assert_eq!(
        ink_of(&given(cx, RUST).unwrap(), "fn"),
        Some(keyword),
        "and stays in its ink"
    );
}

#[gpui_kit::test]
fn code_lines_streamed_one_at_a_time_inside_an_open_fence_stay_plain_until_it_closes(
    cx: &mut TestAppContext,
) {
    let lines = [
        "Here:\n\n```rust\nfn main() {\n",
        "    let greeting = \"hello\";\n",
        "    let answer = 42;\n",
        "}\n",
    ];
    let reply = format!("{}```\n\nThat is all.", lines.concat());
    // Each chunk is recorded when the agent asks a permission, then the next waits for its file.
    let asks = json!({"permission": {"tool": "Bash", "title": "ls"}});
    let mut steps = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        steps.push(json!({"say": line}));
        steps.push(asks.clone());
        steps.push(json!({"hold": format!("chunk-{at}")}));
    }
    steps.push(json!({"say": &reply[lines.concat().len()..]}));
    let user = user(json!({"turns": [{"when": "stream it", "do": steps}]}));
    project(&user);
    let agent = run(&user, "stream it");
    let (shell, cx) = window(&user, None, &agent, cx);

    let mut said = String::new();
    for (at, line) in lines.iter().enumerate() {
        said.push_str(line);
        until(&shell, cx, "the chunk shows", |cx| shows(&shell, cx, &said));
        settle(&shell, cx);
        assert_eq!(
            cx.update(|_, cx| Highlights::made(cx)),
            0,
            "nothing coloured while the fence is open, after chunk {at}"
        );
        std::fs::write(user.path(&format!("fake/chunk-{at}")), "").unwrap();
    }
    until(&shell, cx, "the fence closes", |cx| {
        shows(&shell, cx, &reply)
    });
    let code = lines.concat()["Here:\n\n```rust\n".len()..]
        .trim_end()
        .to_owned();
    until(&shell, cx, "the block is coloured", |cx| {
        coloured(cx, &code)
    });
}

#[gpui_kit::test]
fn the_colours_of_a_thought_s_code_are_muted_as_its_text(cx: &mut TestAppContext) {
    let code = "fn think() {}";
    let thought = format!("Maybe:\n\n```rust\n{code}\n```");
    let user = user(json!({"turns": [{"when": "show it", "do": [
        {"think": thought}, {"say": "Done."}
    ]}]}));
    project(&user);
    let agent = run(&user, "show it");
    eventually("the turn ended", || {
        let shown: Value = user.call("agent.show", json!({"agent": agent})).unwrap();
        shown["agent"]["state"] == "idle"
    });
    let (shell, cx) = window(&user, None, &agent, cx);
    until(&shell, cx, "the reply shows", |cx| {
        shows(&shell, cx, "Done.")
    });
    settle(&shell, cx);
    // The thought is folded in its group, then under its own toggle.
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    let at = page
        .read_with(cx, |page, cx| {
            page.conversation()
                .read(cx)
                .blocks()
                .iter()
                .position(|b| matches!(b, Block::Thought { .. }))
        })
        .expect("the thought");
    let groups = page.read_with(cx, |page, cx| page.conversation().read(cx).groups());
    if let Some(group) = groups.into_iter().find(|group| group.contains(&at)) {
        let line = page
            .read_with(cx, |page, cx| page.conversation().read(cx).group_id(&group))
            .expect("a group's line");
        if cx.update(|window, _| window.find(line.clone()).expanded()) == Some(false) {
            cx.update(|window, cx| window.click(line, cx));
            settle(&shell, cx);
        }
    }
    cx.update(|window, cx| window.click(format!("row-{at}-thought-toggle"), cx));
    until(&shell, cx, "the thought's code is coloured", |cx| {
        coloured(cx, code)
    });
    settle(&shell, cx);

    let ink = ink_of(&given(cx, code).unwrap(), "fn").unwrap();
    let (keyword, mute) = (
        inks(cx).keyword,
        cx.update(|_, cx| gpui_design_system::palette(cx).mute),
    );
    assert!(ink != keyword && ink != mute, "between the two: {ink:?}");
}
