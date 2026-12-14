//! The scenarios of #529: a reply still arriving never shows the markers of what it has not
//! closed yet. The fake ACP agent streams the reply a chunk at a time and holds after each, on
//! GPUI's test platform in front of a real daemon with a throwaway user. No window opens on a
//! screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::session::SessionPage;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// Runs the window until `check` holds: takes what the links sent, then draws what changed.
fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// A reply the fake agent streams in `chunks`, shown in its session's page.
struct Streaming<'a> {
    user: User,
    shell: Entity<Shell>,
    page: Entity<SessionPage>,
    chunks: Vec<String>,
    came: usize,
    cx: &'a mut VisualTestContext,
}

impl<'a> Streaming<'a> {
    /// Each chunk reaches the window whole: the daemon holds back the last word of a reply
    /// still streaming, and records it when the agent does something else, here a permission it
    /// asks, which draws nothing.
    fn start(chunks: &[&str], cx: &'a mut TestAppContext) -> Self {
        Self::agent(chunks, true, cx)
    }

    fn agent(chunks: &[&str], whole: bool, cx: &'a mut TestAppContext) -> Self {
        let user = User::with_fake_agent();
        let asks = json!({"permission": {"tool": "Bash", "title": "ls"}});
        let steps: Vec<Value> = chunks
            .iter()
            .enumerate()
            .flat_map(|(n, chunk)| {
                let release = whole.then(|| asks.clone());
                [
                    Some(json!({"say": chunk})),
                    release,
                    Some(json!({"hold": format!("chunk-{n}")})),
                ]
            })
            .flatten()
            .collect();
        user.fake_script(json!({"turns": [{"when": "stream it", "do": steps}]}));
        std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
        let folder = user.path("work/app");
        user.git_init(&folder);
        std::fs::write(folder.join("README.md"), "app\n").unwrap();
        user.git(&folder, &["add", "."]);
        user.git(&folder, &["commit", "--quiet", "-m", "start"]);
        user.call("project.add", json!({"folder": folder, "name": "app"}))
            .unwrap();
        let agent = user
            .call(
                "agent.run",
                json!({"project": "app", "message": "stream it"}),
            )
            .unwrap()["agent"]["id"]
            .as_str()
            .unwrap()
            .to_owned();

        let env = Environment {
            os_release: user.path("os-release"),
            state_home: user.path("state"),
        };
        cx.update(|cx| flottille_window::init_with(env, cx));
        let connect = Arc::new(user.connector());
        let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
        cx.simulate_resize(size(px(1440.), px(800.)));
        until(&shell, cx, "the session is in the tree", |cx| {
            cx.update(|window, _| window.try_find(session_id(&agent)).is_some())
        });
        cx.update(|window, cx| window.click(session_id(&agent), cx));
        until(&shell, cx, "the session's page is open", |cx| {
            shell.read_with(cx, |s, cx| s.main().read(cx).session_page().is_some())
        });
        let page = shell
            .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
            .unwrap();
        Self {
            user,
            shell,
            page,
            chunks: chunks.iter().map(|&chunk| chunk.to_owned()).collect(),
            came: 0,
            cx,
        }
    }

    /// The row of the reply, once it holds exactly `said`.
    fn reply(&mut self, said: &str) -> usize {
        let page = self.page.clone();
        let find = move |cx: &mut VisualTestContext| {
            page.read_with(cx, |page, cx| {
                page.conversation()
                    .read(cx)
                    .blocks()
                    .iter()
                    .position(|b| matches!(b, Block::Text { text } if text == said))
            })
        };
        until(&self.shell, self.cx, said, |cx| find(cx).is_some());
        find(self.cx).unwrap()
    }

    fn drawn(&mut self, at: usize) -> String {
        self.cx.run_until_parked();
        self.page.read_with(self.cx, |page, cx| {
            let row = page.conversation().read(cx).rows()[at].clone();
            row.read(cx).rendered(cx).unwrap().trim_end().to_owned()
        })
    }

    /// What the reply draws once its next chunk has come, the agent still writing.
    fn next(&mut self) -> String {
        if self.came > 0 {
            self.release(self.came - 1);
        }
        self.came += 1;
        let said = self.chunks[..self.came].concat();
        let at = self.reply(&said);
        self.drawn(at)
    }

    fn release(&self, chunk: usize) {
        std::fs::write(self.user.path(&format!("fake/chunk-{chunk}")), "").unwrap();
    }

    /// What the reply draws once its turn has ended.
    fn finished(&mut self, drawn: &str) -> String {
        self.release(self.came - 1);
        let at = self.reply(&self.chunks.concat());
        let page = self.page.clone();
        until(&self.shell, self.cx, drawn, |cx| {
            page.read_with(cx, |page, cx| {
                let row = page.conversation().read(cx).rows()[at].clone();
                row.read(cx).rendered(cx).unwrap().trim_end() == drawn
            })
        });
        self.drawn(at)
    }
}

#[gpui_kit::test]
fn an_unclosed_emphasis_streams_as_already_styled(cx: &mut TestAppContext) {
    let mut reply = Streaming::start(
        &[
            "This is **ver",
            "y** *so",
            "me* ~~ol",
            "d~~ `co",
            "de` with 2 * 3 in snake_case",
        ],
        cx,
    );

    assert_eq!(reply.next(), "This is ver");
    assert_eq!(reply.next(), "This is very so");
    assert_eq!(reply.next(), "This is very some ol");
    assert_eq!(reply.next(), "This is very some old co");
    assert_eq!(
        reply.next(),
        "This is very some old code with 2 * 3 in snake_case"
    );
}

#[gpui_kit::test]
fn a_link_still_arriving_never_shows_its_brackets(cx: &mut TestAppContext) {
    let mut reply = Streaming::start(
        &["See [the do", "cs]", "(https://exa", "mple.com/docs) now."],
        cx,
    );

    assert_eq!(reply.next(), "See the do");
    assert_eq!(reply.next(), "See the docs");
    assert_eq!(reply.next(), "See the docs");
    assert_eq!(reply.next(), "See the docs now.");
}

#[gpui_kit::test]
fn a_bracket_that_is_no_link_shows_as_written(cx: &mut TestAppContext) {
    let mut reply = Streaming::start(&["Item [1", "] is done."], cx);

    assert_eq!(reply.next(), "Item 1");
    assert_eq!(reply.next(), "Item [1] is done.");
}

#[gpui_kit::test]
fn trailing_markers_wait_for_the_next_character(cx: &mut TestAppContext) {
    let mut reply = Streaming::start(&["Take 2 *", " 3, then **", "stop** now"], cx);

    assert_eq!(reply.next(), "Take 2");
    assert_eq!(reply.next(), "Take 2 * 3, then");
    assert_eq!(reply.next(), "Take 2 * 3, then stop now");
}

#[gpui_kit::test]
fn a_table_header_never_lays_out_as_a_paragraph(cx: &mut TestAppContext) {
    let mut reply = Streaming::start(
        &[
            "Results:\n\n| Name | Count |",
            "\n|--",
            "-|---|\n| apples | 3 |",
        ],
        cx,
    );

    assert_eq!(reply.next(), "Results:");
    assert_eq!(reply.next(), "Results:");
    let table = reply.next();
    for cell in ["Name", "Count", "apples", "3"] {
        assert!(table.contains(cell), "{cell} in {table:?}");
    }
    assert!(!table.contains('|'), "{table:?}");
}

#[gpui_kit::test]
fn a_finished_reply_is_parsed_as_before(cx: &mut TestAppContext) {
    let mut reply = Streaming::start(&["It stays **open and [so"], cx);

    assert_eq!(reply.next(), "It stays open and so");
    assert_eq!(
        reply.finished("It stays **open and [so"),
        "It stays **open and [so"
    );
}

#[gpui_kit::test]
fn a_span_of_several_words_shows_no_marker_as_the_daemon_delivers_it(cx: &mut TestAppContext) {
    let said = "This is **very bold and it goes on for a good while without closing, as long \
                spans do in a reply that is still being written by its agent ";
    let mut reply = Streaming::agent(&[said], false, cx);

    // The daemon holds back the end of a reply still streaming: any start of it that opened the
    // span will do.
    let page = reply.page.clone();
    let delivered = move |cx: &mut VisualTestContext| {
        page.read_with(cx, |page, cx| {
            page.conversation()
                .read(cx)
                .blocks()
                .iter()
                .position(|b| matches!(b, Block::Text { text } if text.contains("**very ")))
        })
    };
    until(&reply.shell, reply.cx, "the span is opened", |cx| {
        delivered(cx).is_some()
    });
    let at = delivered(reply.cx).unwrap();

    let drawn = reply.drawn(at);
    assert!(drawn.starts_with("This is very bold"), "{drawn:?}");
    assert!(!drawn.contains("**"), "{drawn:?}");
}
