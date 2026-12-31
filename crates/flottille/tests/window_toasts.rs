//! #2676 in the window: a toast is never over what answers a request nor over a field, Escape closes
//! it once nothing else is open, and a bot that asks shows its face. What each page no longer says in
//! a toast is in the tests of that page. On GPUI's test platform, in front of a real daemon. No
//! window opens on a screen.

use crate::window_notifications::{
    has, held_number, label, open_session, project, rect, session, settle, until, user, window,
};

use gpui_design_system::{Toast, toast};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Bounds, Pixels, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn say(title: &'static str, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        toast(
            Toast::failure(title).detail("Nothing is lost: it is as it was before."),
            cx,
        )
    });
    settle(cx);
}

fn apart(toast: Bounds<Pixels>, other: Bounds<Pixels>, what: &str) {
    assert!(
        !toast.intersects(&other),
        "{toast:?} is over {what}, {other:?}"
    );
}

#[gpui_kit::test]
fn a_toast_never_covers_what_answers_a_request_nor_a_field(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let (lead, mcp) = session(&user, "hello");
    let (shell, cx) = window(&user, cx);
    open_session(&shell, &lead, cx);
    let number = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    let buttons = [format!("allow-{number}"), format!("deny-{number}")];
    until(&shell, cx, "the request's card", |cx| {
        has(buttons[0].clone(), cx)
    });
    // The lower the window, the nearer its buttons are to its top.
    for (at, height) in [900., 520., 420., 360.].into_iter().enumerate() {
        cx.simulate_resize(size(px(1440.), px(height)));
        settle(cx);
        say("The folder was not removed", cx);
        let id = format!("toast-{}", at + 1);
        let said = rect(id.clone(), cx);
        for button in &buttons {
            apart(said, rect(button.clone(), cx), button);
        }
        cx.update(|window, cx| window.click(format!("{id}-dismiss"), cx));
        settle(cx);
        assert!(!has(id, cx), "it is closed");
    }
}

#[gpui_kit::test]
fn a_toast_goes_under_the_field_of_the_search(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let (lead, _) = session(&user, "hello");
    let (shell, cx) = window(&user, cx);
    open_session(&shell, &lead, cx);
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.toggle_switcher(window, cx)));
    until(&shell, cx, "the search", |cx| has("switcher-field", cx));
    settle(cx);

    say("The folder was not removed", cx);

    apart(
        rect("toast-1", cx),
        rect("switcher-field", cx),
        "the search",
    );
    // Escape is the dialog's first, then the toast's.
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!has("switcher-field", cx) && has("toast-1", cx));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!has("toast-1", cx), "closed by the keyboard");
}

#[gpui_kit::test]
fn a_toast_is_in_the_middle_of_the_top(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the window", |cx| has("settings", cx));
    say("The folder was not removed", cx);
    let said = rect("toast-1", cx);
    let wide = cx.update(|window, _| window.viewport_size().width);
    assert!((said.center().x - wide / 2.).abs() < px(1.), "{said:?}");
    assert!(said.top() < px(20.), "{said:?}");
    assert!(
        label("toast-1", cx).is_some_and(|said| said.starts_with("The folder was not removed")),
        "it is read whole"
    );
}
