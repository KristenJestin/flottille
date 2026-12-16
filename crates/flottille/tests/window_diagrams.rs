//! The scenarios of #1731: an agent's ` ```mermaid ` fence is drawn as a diagram in the
//! conversation, in the window's colours, in the kit's drawn block (Diagram | Source, copy, open
//! larger); still streaming it shows its source, and a fence that cannot be drawn stays its source
//! with the reason. On GPUI's test platform in front of real daemons whose agent is the fake ACP
//! agent, with throwaway users (and for another machine, a hub served in the test on 127.0.0.1).
//! No window opens on a screen.

use crate::common;
use crate::remote::{Machine, pc_and_server_on};

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::device::Device;
use flottille_window::drawn_blocks::{ARRIVING, Diagrams, READABLE, TALLEST};
use flottille_window::model::elsewhere_id;
use flottille_window::session::{COPIED, MarkdownText, SessionPage};
use flottille_window::tree::session_id;
use gpui_design_system::Palette;
use gpui_design_system::omarchy::Environment;
use gpui_design_system::theme::set_palette;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Context, ElementId, Entity, Hsla, IntoElement, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, px, size,
};
use serde_json::{Value, json};

const SOURCE: &str = "flowchart LR\n  Plan --> Build --> Ship";
const REPLY: &str = "Here is the flow:\n\n```mermaid\nflowchart LR\n  Plan --> Build --> Ship\n```\n\nThat is the plan.";
const INVALID: &str = "This one:\n\n```mermaid\nnot a diagram at all\n```\n\nSorry.";

const WAIT: Duration = Duration::from_secs(60);

/// The id of the block a fence of `reply` is drawn in, `part` of it.
fn block(reply: &str, part: &str) -> String {
    format!("diagram-{}-{part}", reply.find("```mermaid").unwrap())
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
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

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
}

fn page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap()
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

fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|toast| toast.title().to_owned())
            .collect()
    })
}

/// The pictures the page's viewer shows, if it is open.
fn viewed(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Vec<u8>> {
    let page = page(shell, cx);
    page.read_with(cx, |page, cx| {
        let viewer = page.picture_viewer().read(cx);
        viewer
            .is_open()
            .then(|| viewer.pictures().first().map(|p| p.bytes.clone()))
            .flatten()
    })
}

/// `#rrggbb` of a colour of the palette, as the diagram is written in.
fn css(color: Hsla) -> String {
    let rgba = color.to_rgb();
    let byte = |c: f32| (c.clamp(0., 1.) * 255.).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        byte(rgba.r),
        byte(rgba.g),
        byte(rgba.b)
    )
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

/// A session of `user` asked `message`: its id.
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
        present(cx, session_id(agent))
    });
    settle(&shell, cx);
    click(cx, session_id(agent));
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
    let user = user(json!({"turns": [{"when": "draw it", "do": [{"say": reply}]}]}));
    project(&user);
    let agent = run(&user, "draw it");
    eventually("the turn ended", || {
        let shown: Value = user.call("agent.show", json!({"agent": agent})).unwrap();
        shown["agent"]["state"] == "idle"
    });
    let (shell, cx) = window(&user, None, &agent, cx);
    until(&shell, cx, "the reply shows", |cx| shows(&shell, cx, reply));
    settle(&shell, cx);
    (user, shell, cx)
}

#[gpui_kit::test]
fn a_closed_mermaid_fence_is_drawn_as_a_diagram(cx: &mut TestAppContext) {
    let (_user, shell, cx) = answered(REPLY, cx);

    until(&shell, cx, "the diagram is drawn", |cx| {
        present(cx, block(REPLY, "drawing"))
    });
    assert_eq!(
        label(cx, &block(REPLY, "title")).as_deref(),
        Some("Diagram")
    );
    assert_eq!(
        label(cx, &block(REPLY, "meta")).as_deref(),
        Some("mermaid · flowchart")
    );
    assert!(
        !present(cx, block(REPLY, "source")),
        "its source is one click away"
    );
    assert!(!present(cx, block(REPLY, "arriving")));
    assert!(!present(cx, block(REPLY, "reason")));
}

#[gpui_kit::test]
fn a_fence_still_streaming_shows_its_source_then_the_drawing_when_it_closes(
    cx: &mut TestAppContext,
) {
    let first = "Here is the flow:\n\n```mermaid\nflowchart LR\n  Plan --> Build\n";
    let reply = format!("{first}  Build --> Ship\n```\n\nThat is the plan.");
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
    let id = |part: &str| block(first, part);
    assert!(present(cx, id("source")), "the source shows as it grows");
    assert_eq!(label(cx, &id("arriving")).as_deref(), Some(ARRIVING));
    assert!(!present(cx, id("drawing")));

    std::fs::write(user.path("fake/chunk-0"), "").unwrap();
    until(&shell, cx, "the fence closes", |cx| {
        shows(&shell, cx, &reply)
    });
    until(&shell, cx, "the diagram is drawn", |cx| {
        present(cx, id("drawing"))
    });
    settle(&shell, cx);
    assert!(!present(cx, id("source")), "the source faded out");
    assert!(!present(cx, id("arriving")), "the waiting line folded away");
    assert_eq!(
        label(cx, &id("meta")).as_deref(),
        Some("mermaid · flowchart")
    );
}

#[gpui_kit::test]
fn an_invalid_diagram_stays_its_source_with_the_reason(cx: &mut TestAppContext) {
    let (_user, shell, cx) = answered(INVALID, cx);

    until(&shell, cx, "the reason shows", |cx| {
        present(cx, block(INVALID, "reason"))
    });
    let reason = label(cx, &block(INVALID, "reason")).unwrap();
    assert!(
        reason.starts_with("This diagram could not be drawn: "),
        "{reason}"
    );
    assert!(present(cx, block(INVALID, "source")));
    assert!(!present(cx, block(INVALID, "drawing")));
}

#[gpui_kit::test]
fn diagram_source_switches_copy_copies_the_source_open_larger_opens_the_viewer(
    cx: &mut TestAppContext,
) {
    let (_user, shell, cx) = answered(REPLY, cx);
    let id = |part: &str| block(REPLY, part);
    until(&shell, cx, "the diagram is drawn", |cx| {
        present(cx, id("drawing"))
    });

    click(cx, id("faces-source"));
    settle(&shell, cx);
    assert!(present(cx, id("source")), "Source shows the source");
    assert!(!present(cx, id("drawing")));
    click(cx, id("faces-diagram"));
    settle(&shell, cx);
    assert!(
        present(cx, id("drawing")),
        "Diagram shows the drawing again"
    );
    assert!(!present(cx, id("source")));

    click(cx, id("copy"));
    settle(&shell, cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(SOURCE));
    assert_eq!(toasts(&shell, cx), [COPIED]);

    click(cx, id("open"));
    settle(&shell, cx);
    let svg = viewed(&shell, cx).expect("Open larger opens the viewer on the diagram");
    assert!(String::from_utf8_lossy(&svg).contains("<svg"));
    let page = page(&shell, cx);
    cx.update(|_, cx| {
        page.read(cx)
            .picture_viewer()
            .clone()
            .update(cx, |v, cx| v.close(cx))
    });
    settle(&shell, cx);
    assert_eq!(viewed(&shell, cx), None);

    click(cx, id("drawing"));
    settle(&shell, cx);
    assert!(
        viewed(&shell, cx).is_some(),
        "a click on the diagram opens it too"
    );
}

#[gpui_kit::test]
fn the_theme_changes_the_diagram_is_redrawn_in_the_new_colours(cx: &mut TestAppContext) {
    let (_user, shell, cx) = answered(REPLY, cx);
    let id = |part: &str| block(REPLY, part);
    let drawn = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        click(cx, id("open"));
        settle(shell, cx);
        let svg = String::from_utf8(viewed(shell, cx).unwrap()).unwrap();
        let page = page(shell, cx);
        cx.update(|_, cx| {
            page.read(cx)
                .picture_viewer()
                .clone()
                .update(cx, |v, cx| v.close(cx))
        });
        settle(shell, cx);
        svg
    };
    cx.update(|_, cx| set_palette(Palette::light(), cx));
    settle(&shell, cx);
    until(&shell, cx, "the diagram is drawn", |cx| {
        present(cx, id("drawing"))
    });
    let light = drawn(&shell, cx);
    assert!(
        light.contains(&css(Palette::light().text)),
        "in the light ink"
    );

    cx.update(|_, cx| set_palette(Palette::base(), cx));
    until(&shell, cx, "the diagram is drawn again", |cx| {
        present(cx, id("drawing"))
    });
    settle(&shell, cx);
    let dark = drawn(&shell, cx);
    assert!(dark.contains(&css(Palette::base().text)), "in the dark ink");
    assert!(
        !dark.contains(&css(Palette::light().text)),
        "none of the light ink left"
    );
}

#[gpui_kit::test]
fn a_session_on_another_machine_shows_the_same_diagram(cx: &mut TestAppContext) {
    let script = json!({"turns": [{"when": "", "do": [{"say": REPLY}]}]});
    let (_hub, pc, server) = pc_and_server_on(Machine::of(user(script.clone())), user(script));
    project(&server.user);
    let started = server
        .user
        .call(
            "agent.start",
            json!({"project": "app", "message": "Draw the flow"}),
        )
        .unwrap();
    let there = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the server's session answered", || {
        let shown = server
            .user
            .call("agent.show", json!({"agent": there, "after": 0}))
            .unwrap();
        shown.to_string().contains("Ship")
    });

    let device = Some(Device::in_folder(pc.folder()));
    let (shell, cx) = window(&pc.user, device, &elsewhere_id("server", &there), cx);
    until(&shell, cx, "the server's reply shows", |cx| {
        shows(&shell, cx, REPLY)
    });
    until(&shell, cx, "the diagram is drawn here", |cx| {
        present(cx, block(REPLY, "drawing"))
    });
    assert_eq!(
        label(cx, &block(REPLY, "meta")).as_deref(),
        Some("mermaid · flowchart")
    );
}

#[gpui_kit::test]
fn a_fence_ended_by_its_list_item_is_drawn_while_the_reply_arrives(cx: &mut TestAppContext) {
    let first =
        "Steps:\n\n- Draw it:\n  ```mermaid\n  flowchart LR\n    Plan --> Ship\n- Then ship it.\n";
    let asks = json!({"permission": {"tool": "Bash", "title": "ls"}});
    let user = user(json!({"turns": [{"when": "stream it", "do": [
        {"say": first}, asks, {"hold": "chunk-0"},
        {"say": "\nDone."}
    ]}]}));
    project(&user);
    let agent = run(&user, "stream it");
    let (shell, cx) = window(&user, None, &agent, cx);

    until(&shell, cx, "the list shows", |cx| shows(&shell, cx, first));
    // The next item ended the fence: it is drawn though the reply is still arriving.
    until(&shell, cx, "the diagram is drawn", |cx| {
        present(cx, block(first, "drawing"))
    });
    settle(&shell, cx);
    assert!(
        !present(cx, block(first, "arriving")),
        "the waiting line folded away"
    );
    std::fs::write(user.path("fake/chunk-0"), "").unwrap();
}

#[gpui_kit::test]
fn a_diagram_drawn_once_is_read_again_not_drawn_again(cx: &mut TestAppContext) {
    let user = user(json!({"turns": [{"when": "", "do": [{"say": REPLY}]}]}));
    project(&user);
    let first = run(&user, "Draw the flow");
    let second = run(&user, "Draw it again");
    for agent in [&first, &second] {
        eventually("the turn ended", || {
            let shown: Value = user.call("agent.show", json!({"agent": agent})).unwrap();
            shown["agent"]["state"] == "idle"
        });
    }
    let (shell, cx) = window(&user, None, &first, cx);
    until(&shell, cx, "the diagram is drawn", |cx| {
        present(cx, block(REPLY, "drawing"))
    });
    settle(&shell, cx);
    let renders = cx.update(|_, cx| Diagrams::renders(cx));
    assert_eq!(renders, 1, "one drawing for the diagram");

    // Another session's reply with the same diagram is parsed anew: it reads the drawing.
    click(cx, session_id(&second));
    until(&shell, cx, "the other session shows", |cx| {
        page(&shell, cx).read_with(cx, |page, _| page.id() == second) && shows(&shell, cx, REPLY)
    });
    until(&shell, cx, "its diagram shows", |cx| {
        present(cx, block(REPLY, "drawing"))
    });
    settle(&shell, cx);
    assert_eq!(
        cx.update(|_, cx| Diagrams::renders(cx)),
        1,
        "nothing drawn again"
    );
}

/// A text shown outside the conversation: a pull request's description.
struct Described(MarkdownText);

impl Render for Described {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.view("described"))
    }
}

#[gpui_kit::test]
fn a_text_outside_the_conversation_draws_no_diagram(cx: &mut TestAppContext) {
    let user = user(json!({"turns": []}));
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let (_, cx) = cx.add_window_view(|_, cx| Described(MarkdownText::new(REPLY, cx)));
    for _ in 0..10 {
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
    }
    let at = REPLY.find("```mermaid").unwrap();
    assert!(
        present(cx, format!("copy-code-{at}")),
        "the fence is a block of code"
    );
    assert!(!present(cx, block(REPLY, "title")), "no diagram is drawn");
    assert_eq!(cx.update(|_, cx| Diagrams::renders(cx)), 0);
}

#[gpui_kit::test]
fn a_deeply_nested_diagram_stays_its_source_and_the_window_lives_on(cx: &mut TestAppContext) {
    // Three hundred nested subgraphs on one line: within the window's limits, past merman's depth.
    let mut nested = String::from("flowchart LR\n");
    for n in 0..300 {
        nested.push_str(&format!("subgraph S{n};"));
    }
    nested.push_str("A --> B;");
    nested.push_str(&"end;".repeat(300));
    let reply =
        format!("Deep:\n\n```mermaid\n{nested}\n```\n\nThen:\n\n```mermaid\n{SOURCE}\n```\n");
    let (_user, shell, cx) = answered(&reply, cx);
    let deep = |part: &str| block(&reply, part);
    // The reply is longer than a Markdown piece: the second begins at `Then:`, and a block's id
    // counts from the start of its piece.
    assert!(reply.len() > 4096);
    let next_at = reply.rfind("```mermaid").unwrap() - reply.find("Then:").unwrap();
    let next = |part: &str| format!("diagram-{next_at}-{part}");

    until(&shell, cx, "the reason shows", |cx| {
        present(cx, deep("reason"))
    });
    let reason = label(cx, &deep("reason")).unwrap();
    assert!(
        reason.contains("nesting_depth"),
        "merman's own reason: {reason}"
    );
    assert!(present(cx, deep("source")), "it stays its source");
    until(&shell, cx, "the next diagram is drawn", |cx| {
        present(cx, next("drawing"))
    });
}

/// A top-to-bottom flowchart of twenty steps (#1940): taller than a card, and than the window.
fn tall_source() -> String {
    let mut source = String::from("flowchart TB\n");
    for n in 1..20 {
        source.push_str(&format!(
            "  S{n}[Step {n}] --> S{}[Step {}]\n",
            n + 1,
            n + 1
        ));
    }
    source
}

fn tall_reply() -> String {
    format!(
        "The steps:\n\n```mermaid\n{}```\n\nThat is all.",
        tall_source()
    )
}

fn bounds_of(
    cx: &mut VisualTestContext,
    id: impl Into<ElementId>,
) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let id = id.into();
    cx.update(|window, _| window.find(id).bounds())
}

fn size_of(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> (f32, f32) {
    let bounds = bounds_of(cx, id);
    (f32::from(bounds.size.width), f32::from(bounds.size.height))
}

/// Whether a click on `id` leaves the viewer's picture as it is: the button is disabled.
fn inert(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) -> bool {
    let before = (size_of(cx, "picture-large-0"), said_scale(cx));
    click(cx, id.to_owned());
    settle(shell, cx);
    before == (size_of(cx, "picture-large-0"), said_scale(cx))
}

fn close_enough(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 1. && (a.1 - b.1).abs() < 1.
}

/// The tall diagram's reply, drawn: its size in points as it was drawn.
fn tall_drawn(
    cx: &mut TestAppContext,
) -> (
    User,
    Entity<Shell>,
    &mut VisualTestContext,
    String,
    (f32, f32),
) {
    let reply = tall_reply();
    let (user, shell, cx) = answered(&reply, cx);
    until(&shell, cx, "the diagram is drawn", |cx| {
        present(cx, block(&reply, "drawing"))
    });
    settle(&shell, cx);
    let natural = cx
        .update(|_, cx| Diagrams::size_of(tall_source().trim_end(), cx))
        .expect("the diagram is drawn");
    (user, shell, cx, reply, natural)
}

#[gpui_kit::test]
fn a_tall_diagram_keeps_a_readable_scale_and_scrolls_in_its_card(cx: &mut TestAppContext) {
    let (_user, shell, cx, reply, natural) = tall_drawn(cx);
    let id = |part: &str| block(&reply, part);

    let picture = size_of(cx, id("picture"));
    assert!(
        picture.0 / natural.0 >= READABLE - 1e-3,
        "never smaller than its text matching the code text: {picture:?} of {natural:?}"
    );
    assert!(
        (picture.0 / picture.1 - natural.0 / natural.1).abs() < 0.01,
        "in proportion: {picture:?} of {natural:?}"
    );
    let view = size_of(cx, id("view"));
    assert!(
        picture.1 > view.1 && view.1 <= TALLEST + 0.5,
        "the card is no taller than its most, and the diagram is not shrunk to it: {view:?}, {picture:?}"
    );

    let before = bounds_of(cx, id("picture")).origin;
    let at = bounds_of(cx, id("view")).center();
    cx.simulate_event(gpui_kit::ScrollWheelEvent {
        position: at,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-200.))),
        ..Default::default()
    });
    settle(&shell, cx);
    let after = bounds_of(cx, id("picture")).origin;
    assert!(
        after.y < before.y,
        "the wheel scrolls it in its card: {before:?} then {after:?}"
    );
    assert_eq!(
        bounds_of(cx, id("view")).center(),
        at,
        "the card did not move: the diagram scrolled in it"
    );
}

#[gpui_kit::test]
fn a_narrow_diagram_keeps_its_natural_size(cx: &mut TestAppContext) {
    let (_user, shell, cx) = answered(REPLY, cx);
    until(&shell, cx, "the diagram is drawn", |cx| {
        present(cx, block(REPLY, "drawing"))
    });
    settle(&shell, cx);
    let natural = cx
        .update(|_, cx| Diagrams::size_of(SOURCE, cx))
        .expect("the diagram is drawn");
    let picture = size_of(cx, block(REPLY, "picture"));
    assert!(close_enough(picture, natural), "{picture:?} is {natural:?}");
}

/// The viewer's scale, as its header says it.
fn said_scale(cx: &mut VisualTestContext) -> String {
    label(cx, "picture-zoom-level").unwrap_or_default()
}

#[gpui_kit::test]
fn a_tall_diagram_opens_whole_in_the_viewer_and_zooms_back_to_it(cx: &mut TestAppContext) {
    let (_user, shell, cx, reply, natural) = tall_drawn(cx);
    click(cx, block(&reply, "open"));
    settle(&shell, cx);

    let fitted = size_of(cx, "picture-large-0");
    let stage = size_of(cx, "picture-stage");
    assert!(
        fitted.1 < natural.1 && fitted.0 < natural.0,
        "scaled down to fit: {fitted:?} of {natural:?}"
    );
    assert!(
        (fitted.0 / fitted.1 - natural.0 / natural.1).abs() < 0.01,
        "in proportion: {fitted:?} of {natural:?}"
    );
    assert!(
        close_enough(stage, fitted),
        "the whole of it shows: {stage:?}"
    );
    let percent = (fitted.1 / natural.1 * 100.).round();
    assert_eq!(said_scale(cx), format!("{percent} %"), "the scale is said");
    assert!(
        inert(&shell, cx, "picture-zoom-out"),
        "nothing below fitted"
    );
    assert!(inert(&shell, cx, "picture-fit"), "it is fitted");

    click(cx, "picture-zoom-in");
    settle(&shell, cx);
    assert_eq!(said_scale(cx), "100 %");
    assert!(close_enough(size_of(cx, "picture-large-0"), natural));

    click(cx, "picture-zoom-out");
    settle(&shell, cx);
    assert!(
        close_enough(size_of(cx, "picture-large-0"), fitted),
        "− comes back to fitted"
    );
    assert!(
        inert(&shell, cx, "picture-zoom-out"),
        "and is disabled there"
    );
}

#[gpui_kit::test]
fn a_zoomed_diagram_pans_by_dragging_and_fit_brings_it_whole(cx: &mut TestAppContext) {
    let (_user, shell, cx, reply, _natural) = tall_drawn(cx);
    click(cx, block(&reply, "open"));
    settle(&shell, cx);
    let fitted = size_of(cx, "picture-large-0");

    // Ctrl and the wheel zoom.
    let stage = bounds_of(cx, "picture-stage");
    cx.simulate_event(gpui_kit::ScrollWheelEvent {
        position: stage.center(),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(10.))),
        modifiers: gpui_kit::Modifiers::control(),
        ..Default::default()
    });
    settle(&shell, cx);
    assert_eq!(said_scale(cx), "100 %", "Ctrl and the wheel zoom in");

    let stage = bounds_of(cx, "picture-stage");
    let before = bounds_of(cx, "picture-large-0").origin;
    let from = stage.center();
    cx.update(|window, cx| window.drag(from, from - gpui_kit::point(px(0.), px(150.)), cx));
    settle(&shell, cx);
    let after = bounds_of(cx, "picture-large-0").origin;
    assert_eq!(after.y - before.y, px(-150.), "the drag pans it");

    click(cx, "picture-fit");
    settle(&shell, cx);
    assert!(
        close_enough(size_of(cx, "picture-large-0"), fitted),
        "Fit brings back the whole diagram"
    );
    assert!(close_enough(size_of(cx, "picture-stage"), fitted));
}
