//! The scenarios of #2235: the card of a question stands on the composer as one sheet. Its fold,
//! its growth and its scroll are read frame by frame, at the scales and the heights of real
//! screens, on GPUI's test platform in front of a real daemon whose agents are the fake ACP
//! agent. No window opens on a screen. And those of #2243: the keyboard goes over its choices, each
//! brought into sight.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::question_card::QuestionCard;
use flottille_window::session::SessionPage;
use flottille_window::state::PULSE_SPAN;
use flottille_window::tree::session_id;
use gpui_design_system::motion::PANEL;
use gpui_design_system::omarchy::Environment;
use gpui_design_system::seen::seen;
use gpui_design_system::skeleton::blocks_drawn;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, Bounds, Entity, Focusable as _, Modifiers, MouseButton, Pixels, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext, point, px, size,
};
use serde_json::json;

const SCALES: [f32; 3] = [1., 1.25, 1.5];
/// What the conversation keeps above the card.
const KEPT: f32 = 160.;
/// The padding of the card's questions, above the first and under the last.
const PADDING: f32 = 12.;
/// A device pixel at the smallest scale: what rounding may move.
const PIXEL: f32 = 1.01;

/// Every height of a window from 480 to 1100 px, by steps of 7.
fn heights() -> impl Iterator<Item = f32> {
    (480..=1100).step_by(7).map(|h| h as f32)
}

/// A session whose agent asked two questions after a long text, and says more once released.
struct Asked<'a> {
    user: User,
    shell: Entity<Shell>,
    page: Entity<SessionPage>,
    ask: u64,
    cx: &'a mut VisualTestContext,
}

fn asked(cx: &mut TestAppContext) -> Asked<'_> {
    asked_by("ask me", cx)
}

/// The same, asked by the turn that `message` starts.
fn asked_by<'a>(message: &str, cx: &'a mut TestAppContext) -> Asked<'a> {
    let user = User::with_fake_agent();
    let lines = |what: &str| {
        (1..=40)
            .map(|n| format!("Line {n} of {what}."))
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let one = |question: &str, options: [&str; 3]| {
        let options: Vec<_> = options.map(|label| json!({"label": label})).into();
        json!({"mcp": {"tool": "ask", "arguments": {"questions": [
            {"question": question, "options": options}]}}})
    };
    user.fake_script(json!({"turns": [
        {"when": "two asks", "do": [
            one("Which database?", ["Postgres", "SQLite", "None"]),
            one("Which cache?", ["Redis", "Memory", "None"]),
            {"hold": "release"}]},
        {"when": "ask me", "do": [
            {"say": lines("a long look at the code")},
            {"mcp": {"tool": "ask", "arguments": {"questions": [
                {"question": "Which database?", "options": [
                    {"label": "Postgres", "description": "A server of its own"},
                    {"label": "SQLite", "description": "A file beside the program"}]},
                {"question": "Which regions?", "multiple": true, "options": [
                    {"label": "Europe"}, {"label": "America"}, {"label": "Asia"},
                    {"label": "Africa"}]}
            ]}}},
            {"hold": "release"},
            {"say": lines("what came after")}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let deadline = Instant::now() + Duration::from_secs(20);
    while user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] != "idle" {
        assert!(Instant::now() < deadline, "its first turn never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    user.call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();
    user.call("agent.send", json!({"agent": id, "message": message}))
        .unwrap();

    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(user.connector());
    // Under the root the real window has, which moves the focus on Tab.
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|cx| Shell::new_polled(connect, window, cx));
        built = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    let shell = built.unwrap();
    cx.simulate_resize(size(px(1280.), px(1100.)));
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    // The first page arrives by timers too, which ask for no frame: a second of its clock.
    for _ in 0..60 {
        frame(16, cx);
    }
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "its page is open", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).session_page().is_some())
    });
    until(&shell, cx, "its card is docked", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| page.read(cx).ask_dock().read(cx).shown().is_some())
        })
    });
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    let ask = page.read_with(cx, |page, cx| {
        page.ask_dock().read(cx).shown().unwrap().read(cx).seq()
    });
    // What the page reads beside its conversation has come: a skeleton that waits for it pulses ten
    // times a second, which draws the page more than what a test counts.
    until(&shell, cx, "what the page reads", |cx| {
        let drawn = blocks_drawn();
        for _ in 0..8 {
            frame(16, cx);
        }
        blocks_drawn() == drawn
    });
    // Its row pulses while the wait is new, by design.
    cx.executor().advance_clock(PULSE_SPAN);
    rest(cx);
    Asked {
        user,
        shell,
        page,
        ask,
        cx,
    }
}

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
        frame(16, cx);
        if check(cx) {
            return;
        }
        if Instant::now() >= deadline {
            let blocks = shell.read_with(cx, |s, cx| {
                let page = s.main().read(cx).session_page()?.read(cx);
                Some(format!("{:?}", page.conversation().read(cx).blocks()))
            });
            panic!("{what} never happened: {blocks:.600?}");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The next frame, `by` milliseconds later: how many animation frames had been asked.
fn frame(by: u64, cx: &mut VisualTestContext) -> usize {
    cx.executor().advance_clock(Duration::from_millis(by));
    cx.run_until_parked();
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    asked
}

/// Draws until no frame is asked, twice in a row; it never takes more than two seconds of the
/// window's clock.
fn rest(cx: &mut VisualTestContext) {
    let mut quiet = 0;
    for _ in 0..125 {
        quiet = if frame(16, cx) == 0 { quiet + 1 } else { 0 };
        if quiet == 2 {
            return;
        }
    }
    let window = cx.update(|window, _| (window.viewport_size(), window.scale_factor()));
    panic!("frames are asked for ever at {window:?}");
}

impl Asked<'_> {
    fn id(&self, part: &str) -> String {
        format!("ask-{}-{part}", self.ask)
    }

    fn find(&mut self, id: impl Into<String>) -> Option<Bounds<Pixels>> {
        let id = id.into();
        self.cx
            .update(|window, _| window.try_find(id).map(|found| found.bounds()))
    }

    fn bounds(&mut self, part: &str) -> Bounds<Pixels> {
        let id = self.id(part);
        self.find(id.clone())
            .unwrap_or_else(|| panic!("{id} is not drawn"))
    }

    fn click(&mut self, part: &str) {
        let id = self.id(part);
        self.cx.update(|window, cx| window.click(id, cx));
        self.cx.run_until_parked();
    }

    /// The Tab key, or Shift+Tab when `back`.
    fn tab(&mut self, back: bool) {
        self.press(if back { "shift-tab" } else { "tab" });
    }

    fn press(&mut self, key: &str) {
        self.cx.update(|window, cx| window.press(key, cx));
        rest(self.cx);
    }

    /// Whether `part` has the focus.
    fn on(&mut self, part: &str) -> bool {
        let id = self.id(part);
        let found = |window: &mut gpui_kit::Window, _: &mut gpui_kit::App| {
            window.try_find(id).and_then(|found| found.focused())
        };
        self.cx.update(found) == Some(true)
    }

    fn chosen(&mut self, part: &str) -> bool {
        let id = self.id(part);
        self.cx.update(|window, _| window.find(id).selected()) == Some(true)
    }

    /// The card shown takes the focus, as it does when its page opens on it.
    fn focus_card(&mut self) {
        let card = self.shown();
        self.cx
            .update(|window, cx| window.focus(&card.read(cx).focus_handle(cx), cx));
        rest(self.cx);
    }

    fn shown(&mut self) -> Entity<QuestionCard> {
        self.page.read_with(self.cx, |page, cx| {
            page.ask_dock().read(cx).shown().unwrap().clone()
        })
    }

    fn card(&mut self) -> Bounds<Pixels> {
        self.bounds("question-text")
    }

    /// From the card's bottom to the composer's top.
    fn gap(&mut self) -> f32 {
        let composer = self.find("reply").unwrap().top();
        f32::from(composer - self.card().bottom())
    }

    fn header(&mut self) -> f32 {
        f32::from(self.bounds("question-title").top())
    }

    fn resize(&mut self, height: f32, scale: f32) {
        self.cx.simulate_scale_factor_change(scale);
        self.cx.simulate_resize(size(px(1280.), px(height)));
        rest(self.cx);
    }

    fn wheel(&mut self, at: gpui_kit::Point<Pixels>, by: f32) {
        self.cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(by))),
            ..Default::default()
        });
    }

    /// How far the conversation is scrolled from its top.
    fn conversation_offset(&mut self) -> f32 {
        self.page.read_with(self.cx, |page, cx| {
            f32::from(page.conversation().read(cx).scroll_offset())
        })
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= PIXEL
}

#[gpui_kit::test]
fn the_card_stays_against_the_composer_at_every_frame_of_its_fold(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    for scale in SCALES {
        for height in heights() {
            t.resize(height, scale);
            let stands = t.gap();
            for way in ["folds", "unfolds"] {
                t.click("question-fold");
                for n in 0..PANEL.as_millis() / 16 + 2 {
                    frame(16, t.cx);
                    let gap = t.gap();
                    assert!(
                        near(gap, stands),
                        "{height} px at {scale}, it {way}, frame {n}: {gap} for {stands}"
                    );
                }
                rest(t.cx);
            }
        }
    }
}

#[gpui_kit::test]
fn the_card_stays_against_the_composer_as_the_next_question_comes(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    let stands = t.gap();
    let first = f32::from(t.card().size.height);
    for step in ["question-next", "question-previous"] {
        t.click(step);
        let mut heights = Vec::new();
        for _ in 0..PANEL.as_millis() / 16 + 2 {
            frame(16, t.cx);
            assert!(near(t.gap(), stands), "{step}: {} for {stands}", t.gap());
            heights.push(f32::from(t.card().size.height));
        }
        let grows = step == "question-next";
        assert!(
            heights
                .windows(2)
                .all(|w| if grows { w[0] <= w[1] } else { w[0] >= w[1] }),
            "{step}: one movement: {heights:?}"
        );
        rest(t.cx);
    }
    assert_eq!(f32::from(t.card().size.height), first);
}

#[gpui_kit::test]
fn the_header_only_goes_down_as_it_folds(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    for scale in SCALES {
        for height in heights().step_by(5) {
            t.resize(height, scale);
            for way in [1., -1.] {
                let mut tops = vec![t.header()];
                t.click("question-fold");
                // Frames of 8 ms: the kit's ease-out does a sixth of its way in the first 16 ms.
                for _ in 0..PANEL.as_millis() / 8 + 2 {
                    frame(8, t.cx);
                    tops.push(t.header());
                }
                rest(t.cx);
                tops.push(t.header());
                let all = (tops[tops.len() - 1] - tops[0]) * way;
                assert!(all > 40., "{height} px at {scale}: it folds: {tops:?}");
                for pair in tops.windows(2) {
                    let moved = (pair[1] - pair[0]) * way;
                    assert!(
                        moved >= -0.01 && moved <= all / 10. + PIXEL,
                        "{height} px at {scale}: {moved} of {all}: {tops:?}"
                    );
                }
            }
        }
    }
}

#[gpui_kit::test]
fn a_line_typed_moves_the_card_once_and_never_back(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    for (height, scale) in [(1100., 1.), (900., 1.25), (697., 1.5), (606., 1.25)] {
        t.resize(height, scale);
        let field = t.page.read_with(t.cx, |page, cx| {
            page.reply().unwrap().read(cx).field().clone()
        });
        t.cx.update(|window, cx| window.focus(&field.read(cx).focus_handle(cx), cx));
        t.cx.simulate_input("one");
        rest(t.cx);
        let stands = t.gap();
        // The first lines may fit in the field as it stands: a few more make it grow.
        for _ in 0..4 {
            let mut bottoms = vec![f32::from(t.card().bottom())];
            t.cx.simulate_keystrokes("shift-enter");
            for _ in 0..40 {
                frame(8, t.cx);
                bottoms.push(f32::from(t.card().bottom()));
                assert!(near(t.gap(), stands), "{height}: it stays on the composer");
            }
            assert!(
                bottoms.windows(2).all(|w| w[1] <= w[0]),
                "{height} px at {scale}: up, never back: {bottoms:?}"
            );
            rest(t.cx);
        }
        field.update_in(t.cx, |field, window, cx| field.set_value("", window, cx));
        rest(t.cx);
    }
}

#[gpui_kit::test]
fn a_message_that_comes_does_not_move_the_card(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    t.resize(690., 1.25);
    let (card, title) = (t.card(), t.header());
    let rows = |t: &mut Asked| {
        t.page
            .read_with(t.cx, |page, cx| page.conversation().read(cx).rows().len())
    };
    let before = rows(&mut t);
    std::fs::write(t.user.path("fake/release"), "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(25);
    let mut after = 0;
    while after < 60 {
        t.shell
            .update_in(t.cx, |shell, window, cx| shell.poll(window, cx));
        frame(16, t.cx);
        assert_eq!((t.card(), t.header()), (card, title), "it has not moved");
        after += usize::from(rows(&mut t) > before);
        assert!(Instant::now() < deadline, "the message never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui_kit::test]
fn the_page_with_a_card_asks_no_frame_at_rest(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    for scale in SCALES {
        for height in heights() {
            // `resize` rests: it fails when a frame is still asked after two seconds.
            t.resize(height, scale);
            let card = t.card();
            // The window's own timers (a time said again) may fall in one stretch, never in two.
            let mut asked = frame(100, t.cx);
            if asked > 0 {
                rest(t.cx);
                asked = frame(100, t.cx);
            }
            assert_eq!(asked, 0, "{height} px at {scale}");
            assert_eq!(t.card(), card);
        }
    }
}

#[gpui_kit::test]
fn a_note_opened_makes_the_card_grow(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    let stands = t.gap();
    let mut heights = vec![f32::from(t.card().size.height)];
    t.click("note-0-add");
    for _ in 0..PANEL.as_millis() / 16 + 4 {
        frame(16, t.cx);
        heights.push(f32::from(t.card().size.height));
        assert!(near(t.gap(), stands));
    }
    rest(t.cx);
    heights.push(f32::from(t.card().size.height));
    assert!(
        heights.windows(2).all(|w| w[0] <= w[1]),
        "one movement: {heights:?}"
    );
    assert!(heights[heights.len() - 1] > heights[0] + 20., "{heights:?}");
    let (note, footer) = (t.bounds("note-0-frame"), t.bounds("answer-footer"));
    assert!(
        note.bottom() + px(PADDING - PIXEL) <= footer.top(),
        "whole, with its padding: {note:?} {footer:?}"
    );
}

#[gpui_kit::test]
fn a_note_opened_with_no_room_left_is_whole_in_sight(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    for (height, scale) in [(599., 1.), (613., 1.25), (627., 1.5)] {
        t.resize(height, scale);
        let before = t.card();
        let scroll = t.bounds("question-0-area-scroll");
        // The user goes down to the button, then opens the note.
        t.wheel(scroll.center(), -1000.);
        rest(t.cx);
        let card = t.page.read_with(t.cx, |page, cx| {
            page.ask_dock().read(cx).shown().unwrap().clone()
        });
        let had = card.read_with(t.cx, |card, _| card.note(0).clone());
        if t.find(t.id("note-0-add")).is_some() {
            t.click("note-0-add");
        }
        rest(t.cx);
        assert!(
            t.cx.update(|window, cx| had.read(cx).focus_handle(cx).is_focused(window)),
            "the note has the caret"
        );
        let whole = |t: &mut Asked, when: &str| {
            let (note, scroll) = (t.bounds("note-0-frame"), t.bounds("question-0-area-scroll"));
            let footer = t.bounds("answer-footer");
            assert!(
                note.top() >= scroll.top() && note.bottom() + px(8.) <= footer.top(),
                "{height} px at {scale}, {when}: {note:?} in {scroll:?}, over {footer:?}"
            );
        };
        whole(&mut t, "opened");
        assert!(near(t.card().bottom().into(), before.bottom().into()));
        // A field that grows by a line stays whole too.
        t.cx.simulate_input("one");
        t.cx.simulate_keystrokes("enter");
        t.cx.simulate_input("two");
        rest(t.cx);
        whole(&mut t, "two lines long");
        had.update_in(t.cx, |field, window, cx| field.set_value("", window, cx));
        rest(t.cx);
    }
}

#[gpui_kit::test]
fn a_card_that_fits_does_not_scroll(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    for scale in SCALES {
        for height in [900., 957., 1013., 1100.] {
            t.resize(height, scale);
            let first = t.bounds("question-0-option-0");
            let over = t.bounds("question-0-area-scroll").center();
            assert!(
                t.find(t.id("question-0-area-scrollbar")).is_none(),
                "no bar"
            );
            for by in [-300., 300.] {
                t.wheel(over, by);
                for _ in 0..4 {
                    frame(16, t.cx);
                    assert_eq!(
                        t.bounds("question-0-option-0"),
                        first,
                        "{height} at {scale}"
                    );
                }
                rest(t.cx);
            }
        }
    }
}

#[gpui_kit::test]
fn the_content_keeps_its_padding_at_both_ends(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    for scale in SCALES {
        t.resize(599., scale);
        // Where the scale before left it: at the end.
        let over = t.bounds("question-0-area-scroll").center();
        t.wheel(over, 1000.);
        rest(t.cx);
        let scroll = t.bounds("question-0-area-scroll");
        let text = t.bounds("question-0-text");
        assert!(
            text.top() - scroll.top() >= px(PADDING - PIXEL),
            "at the top: {text:?} {scroll:?}"
        );
        assert!(t.find(t.id("question-0-area-scrollbar")).is_some(), "a bar");
        t.wheel(scroll.center(), -1000.);
        rest(t.cx);
        let (add, scroll) = (t.bounds("note-0-add"), t.bounds("question-0-area-scroll"));
        assert!(
            scroll.bottom() - add.bottom() >= px(PADDING - PIXEL),
            "at the bottom: {add:?} {scroll:?}"
        );
    }
}

#[gpui_kit::test]
fn the_wheel_moves_the_card_then_the_conversation(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    t.resize(599., 1.25);
    let over = t.bounds("question-0-area-scroll").center();
    let (conversation, first) = (t.conversation_offset(), t.bounds("question-0-option-0"));
    // At its top, the card cannot go up: the conversation does.
    t.wheel(over, 90.);
    rest(t.cx);
    assert_eq!(t.bounds("question-0-option-0"), first);
    let moved = t.conversation_offset();
    assert!(near(conversation - moved, 90.), "{conversation} {moved}");
    // Down, the card goes first, from its header too, and the conversation stays.
    let header = t.bounds("question-title").center();
    t.wheel(header, -20.);
    rest(t.cx);
    assert!(near(
        (first.top() - t.bounds("question-0-option-0").top()).into(),
        20.
    ));
    t.wheel(over, -1000.);
    rest(t.cx);
    assert_eq!(t.conversation_offset(), moved, "not both");
    // At its end, the conversation again.
    t.wheel(over, -40.);
    rest(t.cx);
    assert!(near(t.conversation_offset() - moved, 40.));
}

#[gpui_kit::test]
fn the_conversation_keeps_its_height_over_a_card_that_grows(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    let id = t.page.read_with(t.cx, |page, _| page.id().to_owned());
    for scale in SCALES {
        // Under this height the questions keep one option in sight, at the cost of the conversation.
        for height in heights().filter(|h| *h > 640.) {
            t.resize(height, scale);
            let conversation = t.find(format!("conversation-{id}")).unwrap();
            assert!(
                conversation.size.height >= px(KEPT - 2. * PIXEL),
                "{height} px at {scale}: {conversation:?}"
            );
        }
    }
}

#[gpui_kit::test]
fn a_selection_in_the_card_leaves_the_conversation_where_it_is(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    t.resize(900., 1.25);
    let was = t.conversation_offset();
    let text = t.bounds("question-0-text");
    let none = Modifiers::default();
    let from = text.origin + point(px(4.), px(8.));
    t.cx.simulate_mouse_down(from, MouseButton::Left, none);
    // Down past the card, then up over it: the text turns the wheel at each of its edges.
    for to in [
        point(from.x + px(60.), text.bottom() + px(60.)),
        point(from.x + px(60.), text.top() - px(60.)),
    ] {
        t.cx.simulate_mouse_move(to, Some(MouseButton::Left), none);
        for _ in 0..40 {
            frame(16, t.cx);
        }
        // The wheel a selection turns by itself, where it began.
        t.wheel(from, 40.);
        t.wheel(from, -40.);
        t.wheel(from, 40.);
        rest(t.cx);
        assert_eq!(t.conversation_offset(), was);
    }
    t.cx.simulate_mouse_up(from, MouseButton::Left, none);
    // Let go, the wheel is the user's again.
    t.wheel(from, 40.);
    rest(t.cx);
    assert!(near(was - t.conversation_offset(), 40.));
}

#[gpui_kit::test]
fn the_next_ask_unfolds_after_a_folded_card(cx: &mut TestAppContext) {
    let mut t = asked_by("two asks", cx);
    let whole = f32::from(t.card().size.height);
    t.click("question-fold");
    rest(t.cx);
    let folded = f32::from(t.card().size.height);
    // Answered from elsewhere, the folded card gives way to the next ask's.
    let id = t.page.read_with(t.cx, |page, _| page.id().to_owned());
    t.user
        .call(
            "agent.answer",
            json!({"agent": id, "question": t.ask, "answers": [{"choices": ["SQLite"]}]}),
        )
        .unwrap();
    std::fs::write(t.user.path("fake/release"), "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        t.shell
            .update_in(t.cx, |shell, window, cx| shell.poll(window, cx));
        // The clock holds still: the move starts at the frame the next card comes.
        frame(0, t.cx);
        let shown = t.page.read_with(t.cx, |page, cx| {
            let dock = page.ask_dock().read(cx);
            dock.shown().map(|card| card.read(cx).seq())
        });
        if let Some(shown) = shown.filter(|shown| *shown != t.ask) {
            t.ask = shown;
            break;
        }
        assert!(Instant::now() < deadline, "the next card never came");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut heights = Vec::new();
    for _ in 0..PANEL.as_millis() / 8 + 2 {
        heights.push(f32::from(t.card().size.height));
        frame(8, t.cx);
    }
    rest(t.cx);
    assert!(near(t.card().size.height.into(), whole), "{heights:?}");
    assert!(near(heights[0], folded), "from the folded one: {heights:?}");
    assert!(
        heights
            .windows(2)
            .all(|w| w[0] <= w[1] && w[1] - w[0] <= (whole - folded) / 10. + PIXEL),
        "{heights:?}"
    );
}

#[gpui_kit::test]
fn a_field_too_tall_for_the_scroll_is_followed_by_its_caret(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    t.resize(599., 1.25);
    let over = t.bounds("question-0-area-scroll").center();
    t.wheel(over, -1000.);
    rest(t.cx);
    t.click("note-0-add");
    for n in 0..6 {
        t.cx.simulate_input(&format!("line {n}"));
        t.cx.simulate_keystrokes("enter");
    }
    rest(t.cx);
    let field = t.page.read_with(t.cx, |page, cx| {
        let dock = page.ask_dock().read(cx);
        dock.shown().unwrap().read(cx).note(0).clone()
    });
    let caret = |t: &mut Asked| {
        field.read_with(t.cx, |field, _| {
            field.prepaint_caret_geometry().unwrap().cursor_bounds()
        })
    };
    let in_sight = |t: &mut Asked, when: &str| {
        let (caret, scroll) = (caret(t), t.bounds("question-0-area-scroll"));
        assert!(
            caret.top() >= scroll.top() && caret.bottom() <= scroll.bottom(),
            "{when}: {caret:?} in {scroll:?}"
        );
    };
    in_sight(&mut t, "at the end");
    for _ in 0..6 {
        t.cx.simulate_keystrokes("up");
    }
    rest(t.cx);
    in_sight(&mut t, "at the top");

    // Scrolled away, then written in again: it comes back.
    t.wheel(over, 1000.);
    rest(t.cx);
    let scroll = t.bounds("question-0-area-scroll");
    assert!(caret(&mut t).top() > scroll.bottom(), "out of sight");
    t.cx.simulate_input("x");
    rest(t.cx);
    in_sight(&mut t, "written in");
}

#[gpui_kit::test]
fn the_wheel_goes_as_fast_over_the_header_as_over_the_questions(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    t.resize(599., 1.25);
    let first = |t: &mut Asked| f32::from(t.bounds("question-0-option-0").top());
    let mut ways = Vec::new();
    for part in ["question-title", "question-0-area-scroll"] {
        let (over, was) = (t.bounds(part).center(), first(&mut t));
        // A trackpad turns several times between two frames.
        for _ in 0..5 {
            t.cx.update(|window, cx| {
                let turn = ScrollEvent {
                    position: over,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-8.))),
                    ..Default::default()
                };
                window.dispatch_event(gpui_kit::PlatformInput::Scroll(turn), cx);
            });
        }
        rest(t.cx);
        ways.push(was - first(&mut t));
        t.wheel(over, 1000.);
        rest(t.cx);
    }
    assert!(near(ways[0], 40.) && near(ways[1], 40.), "{ways:?}");
}

/// How many times the page, its conversation and the card were rendered as `tick` was called 45
/// times, each followed by a frame.
fn renders(
    t: &mut Asked,
    tick: impl Fn(&Entity<SessionPage>, &mut VisualTestContext),
) -> [usize; 3] {
    let read = |t: &mut Asked| {
        t.page.read_with(t.cx, |page, cx| {
            [
                page.renders(),
                page.conversation().read(cx).renders(),
                page.ask_dock().read(cx).renders(),
            ]
        })
    };
    let page = t.page.clone();
    let before = read(t);
    for _ in 0..45 {
        tick(&page, t.cx);
        frame(66, t.cx);
    }
    let after = read(t);
    [0, 1, 2].map(|n| after[n] - before[n])
}

#[gpui_kit::test]
fn a_conversation_drawn_again_under_a_card_draws_the_page_no_more_than_before(
    cx: &mut TestAppContext,
) {
    let mut t = asked(cx);
    for _ in 0..400 {
        frame(16, t.cx);
    }
    // A reply that streams: the conversation says that it changed.
    let streams = renders(&mut t, |page, cx| {
        let conversation = page.read_with(cx, |page, _| page.conversation().clone());
        conversation.update(cx, |_, cx| cx.notify());
    });
    let [page, conversation, card] = streams;
    assert!(conversation >= 45, "{streams:?}");
    assert!(page <= conversation && card <= conversation, "{streams:?}");
    // A label that pulses: a row of it does. The page is drawn half as often, as it was before
    // the card was laid out first (#2235).
    let pulses = renders(&mut t, |page, cx| {
        let row = page.read_with(cx, |page, cx| {
            page.conversation().read(cx).rows().last().unwrap().clone()
        });
        row.update(cx, |_, cx| cx.notify());
    });
    let [page, conversation, card] = pulses;
    assert!(conversation >= 45, "{pulses:?}");
    assert!(
        page * 2 <= conversation + 1 && card <= conversation,
        "{pulses:?}"
    );
}

#[gpui_kit::test]
fn tab_goes_from_choice_to_choice(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    t.focus_card();
    let stops = [
        "question-0-option-0",
        "question-0-option-1",
        "question-0-other",
        "note-0-add",
    ];
    for stop in stops {
        t.tab(false);
        assert!(t.on(stop), "Tab goes to {stop}");
        let ring = seen(t.id(&format!("{stop}-focus-ring")));
        assert_eq!(ring, Some(1.), "{stop} shows its ring");
    }
    for stop in stops.iter().rev().skip(1) {
        t.tab(true);
        assert!(t.on(stop), "Shift+Tab goes back to {stop}");
    }

    // The arrows move between the questions from a row too, and the card takes the focus.
    t.press("right");
    assert_eq!(t.shown().read_with(t.cx, |card, _| card.current()), 1);
    t.tab(false);
    assert!(t.on("question-1-option-0"), "the next question's first");
    t.press("left");
    assert_eq!(t.shown().read_with(t.cx, |card, _| card.current()), 0);

    // Every question answered, Answer is the last stop.
    t.click("question-0-option-0");
    rest(t.cx);
    t.click("question-1-option-0");
    rest(t.cx);
    for _ in 0..6 {
        t.tab(false);
    }
    assert!(t.on("note-1-add"));
    t.tab(false);
    assert!(t.on("answer-send"), "then Answer");
    t.press("enter");
    let card = t.shown();
    assert!(
        t.cx.update(|window, cx| card.read(cx).has_focus(window)),
        "sent, the card has the focus"
    );
}

#[gpui_kit::test]
fn space_picks_the_choice_that_has_the_focus(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    t.focus_card();
    t.tab(false);
    t.tab(false);
    // One choice is the whole answer: the next question comes, its first choice one Tab away.
    t.press("space");
    assert_eq!(t.shown().read_with(t.cx, |card, _| card.current()), 1);
    t.tab(false);
    // Several: the row keeps the focus, and lets go of what it picked.
    t.press("space");
    assert!(t.chosen("question-1-option-0") && t.on("question-1-option-0"));
    t.press("space");
    assert!(!t.chosen("question-1-option-0"));
    t.tab(false);
    t.press("enter");
    assert!(t.chosen("question-1-option-1"), "Enter picks too");
    t.press("left");
    assert!(t.chosen("question-0-option-1"), "what Space picked");
    assert!(!t.chosen("question-0-option-0"));

    // "Something else…" asks for its words at once, and the keys are the field's there.
    t.focus_card();
    for _ in 0..3 {
        t.tab(false);
    }
    t.press("space");
    let card = t.shown();
    let field = card.read_with(t.cx, |card, _| card.field(0).clone());
    assert!(
        t.cx.update(|window, cx| field.read(cx).focus_handle(cx).is_focused(window)),
        "its field has the caret"
    );
    t.cx.simulate_input("a b");
    t.press("left");
    assert_eq!(card.read_with(t.cx, |card, _| card.current()), 0);
    assert!(t.chosen("question-0-other"), "a space typed picks nothing");
    assert_eq!(
        field.read_with(t.cx, |field, _| field.value().to_string()),
        "a b"
    );
}

#[gpui_kit::test]
fn the_choice_that_has_the_focus_is_whole_in_sight(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    let stops = [
        "question-0-option-0",
        "question-0-option-1",
        "question-0-other",
        "note-0-add",
    ];
    for (height, scale) in [(480., 1.), (508., 1.25), (536., 1.5)] {
        t.resize(height, scale);
        let scroll = t.bounds("question-0-area-scroll");
        let hidden = t.bounds("note-0-add").bottom() > scroll.bottom();
        assert!(hidden, "{height} px at {scale}: the card scrolls");
        t.focus_card();
        let whole = |t: &mut Asked, stop: &str| {
            assert!(t.on(stop), "{height} px at {scale}: on {stop}");
            let (row, scroll) = (t.bounds(stop), t.bounds("question-0-area-scroll"));
            assert!(
                row.top() >= scroll.top() - px(PIXEL)
                    && row.bottom() <= scroll.bottom() + px(PIXEL),
                "{height} px at {scale}: {stop} {row:?} in {scroll:?}"
            );
        };
        for stop in stops {
            t.tab(false);
            whole(&mut t, stop);
        }
        for stop in stops.iter().rev().skip(1) {
            t.tab(true);
            whole(&mut t, stop);
        }
    }
}

/// A dialog open over the card holds the keys: Tab goes round its stops, and no key answers the
/// question behind it.
#[gpui_kit::test]
fn space_behind_an_open_dialog_answers_nothing(cx: &mut TestAppContext) {
    let mut t = asked(cx);
    // Every question answered: Answer is a stop too, one Space away from sending.
    t.click("question-0-option-0");
    rest(t.cx);
    t.click("question-1-option-0");
    rest(t.cx);
    t.focus_card();
    let answers = |t: &mut Asked| {
        let card = t.shown();
        card.read_with(t.cx, |card, cx| (card.answers(cx), card.is_sent(cx)))
    };
    let before = answers(&mut t);
    assert!(!before.1);
    t.cx.update(|window, cx| window.click(flottille_window::bots::new_bot_id(), cx));
    rest(t.cx);
    let within = |t: &mut Asked| {
        let found = |window: &mut gpui_kit::Window, _: &mut gpui_kit::App| {
            window.find("new-bot-dialog").focused()
        };
        t.cx.update(found) == Some(true)
    };
    assert!(within(&mut t), "the dialog has the focus");

    // As many times as it has stops: back on the first.
    let mut stops = Vec::new();
    loop {
        t.tab(false);
        assert!(within(&mut t), "in the dialog after {} stops", stops.len());
        let on = t.cx.update(|window, cx| window.focused(cx)).unwrap();
        if stops.first() == Some(&on) {
            break;
        }
        assert!(!stops.contains(&on) && stops.len() < 100, "round its stops");
        stops.push(on);
    }
    assert!(stops.len() > 3, "its fields and its modes");
    // The first is its cross, which Space would press: its name is next.
    t.tab(false);
    t.press("space");
    t.tab(true);
    assert!(within(&mut t), "Shift+Tab too");
    // The focus put behind it by something else: still nothing is pressed there.
    t.focus_card();
    t.press("ctrl-enter");
    assert!(within(&mut t));
    assert_eq!(answers(&mut t), before, "nothing picked nor sent");

    t.press("escape");
    let card = t.shown();
    assert!(
        t.cx.update(|window, cx| card.read(cx).has_focus(window)),
        "closed, the card has the focus back"
    );
}
