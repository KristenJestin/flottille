//! Bots between them in the window (#2238, `docs/bots.md`, "Bots between them"): both
//! conversations show an exchange folded to one line, with Show its work off, which a click opens
//! whole and which grows in place. On GPUI's test platform in front of a real daemon whose agent
//! is the fake ACP agent, with throwaway users. No window opens on a screen.

use crate::common;
use crate::window_bot_tell::{
    blocks, click, eventually, height, label, present, settle, step, until, user, window,
};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::conversation::{Block, TALK_KIND};
use flottille_window::session::SessionPage;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use serde_json::json;

/// The bot `name`, once it answered its first message: its id and its MCP session.
fn bot(user: &User, name: &str, default: bool) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#4f8cf7"}, "mode": "ask",
                "default": default}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

fn write(mcp: &Mcp, bot: &str, text: &str) {
    let sent = mcp.call("bot_send", json!({"bot": bot, "text": text}));
    assert!(!sent.error, "{}", sent.text);
}

fn page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap()
}

/// The rows of the exchanges in the page in front.
fn exchanges(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<usize> {
    let page = page(shell, cx);
    blocks(&page, cx)
        .iter()
        .enumerate()
        .filter(|(_, block)| matches!(block, Block::Notice { kind, .. } if kind == TALK_KIND))
        .map(|(at, _)| at)
        .collect()
}

/// The line of the one exchange of the page in front, once it says `line`: its row.
fn exchange(shell: &Entity<Shell>, cx: &mut VisualTestContext, line: &str) -> usize {
    until(shell, cx, line, |cx| {
        let rows = exchanges(shell, cx);
        rows.first()
            .is_some_and(|at| label(cx, format!("row-{at}-notice-toggle")).as_deref() == Some(line))
    });
    let rows = exchanges(shell, cx);
    assert_eq!(rows.len(), 1, "one line for one exchange");
    rows[0]
}

#[gpui_kit::test]
fn both_conversations_show_the_exchange_folded(cx: &mut TestAppContext) {
    let user = user();
    let (_, his) = bot(&user, "Ada", true);
    let (grace, hers) = bot(&user, "Grace", false);
    write(&his, "Grace", "Is the login merged?");
    write(&hers, "Ada", "Yes: #12 is in.");
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));

    let at = exchange(&shell, cx, "Ada to Grace · 2 messages");
    settle(&shell, cx);
    assert!(
        !present(cx, format!("row-{at}-notice-text")),
        "it is folded"
    );

    // A click opens it whole, unfolding.
    cx.update(|window, cx| {
        gpui_kit::test::TestWindowExt::click(window, format!("row-{at}-notice-toggle"), cx)
    });
    let mut heights = Vec::new();
    for _ in 0..30 {
        step(&shell, cx);
        heights.push(height(cx, format!("row-{at}-notice-body")));
    }
    let full = *heights.last().unwrap();
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it unfolds: {heights:?}"
    );
    let text = label(cx, format!("row-{at}-notice-text")).unwrap();
    assert_eq!(text, "Ada: Is the login merged?\n\nGrace: Yes: #12 is in.");

    // Another message grows the same line, where it is, still open.
    write(&his, "Grace", "Then I release it.");
    let read = "Ada to Grace · 3 messages · read, no answer";
    assert_eq!(exchange(&shell, cx, read), at);
    let text = label(cx, format!("row-{at}-notice-text")).unwrap();
    assert!(
        text.ends_with("Ada (read, no answer): Then I release it."),
        "{text}"
    );
    click(&shell, cx, format!("row-{at}-notice-toggle"));
    assert!(
        !present(cx, format!("row-{at}-notice-text")),
        "folded again"
    );

    // The other's page holds the same.
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&grace, window, cx));
    let at = exchange(&shell, cx, read);
    settle(&shell, cx);
    assert!(
        !present(cx, format!("row-{at}-notice-text")),
        "it is folded"
    );

    // Answered, it says it no more.
    write(&hers, "Ada", "Do.");
    assert_eq!(exchange(&shell, cx, "Ada to Grace · 4 messages"), at);
}
