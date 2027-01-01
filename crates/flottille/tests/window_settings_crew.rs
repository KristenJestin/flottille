//! General, Bots, Sessions, Reviews and Approvals, in the page of the settings (#2700,
//! `docs/reference/gpui.md`, "A subject of the settings"): what every bot and every session is told,
//! how each starts, and the rules of a session to its end. On GPUI's test platform in front of a
//! real daemon in temporary folders, its providers the fake ones. No window opens on a screen.

use crate::common::User;
use crate::window_any_machine::{click, present, settle, until};

use std::sync::Arc;

use flottille_window::Shell;
use flottille_window::rules::RulesEditor;
use flottille_window::settings::SettingsPage;
use flottille_window::settings::frame::SettingsAsPage;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_providers()
        .with_env("FLOTTILLE_TEST_LIST_MODELS", "1")
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.provider_script(
        "claude",
        json!({"models": ["opus", "haiku"], "efforts": ["low", "high"], "turns": []}),
    );
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A window whose settings are the page, open on `subject`, its models known.
fn window<'a>(
    user: &User,
    subject: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| {
        flottille_window::init_with(env, cx);
        cx.set_global(SettingsAsPage(true));
    });
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    // The subjects are long: tall enough for every control to be reached.
    cx.simulate_resize(size(px(1440.), px(3200.)));
    until(&shell, cx, "the daemon is read", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).read())
    });
    click(&shell, "settings", cx);
    until(&shell, cx, "the models are listed", |cx| {
        let page = page(&shell, cx);
        page.read_with(cx, |page, _| {
            let claude = page.providers().get("claude");
            page.providers().known && claude.is_some_and(|claude| claude.models.is_some())
        })
    });
    click(&shell, &format!("settings-subject-{subject}"), cx);
    settle(&shell, cx);
    (shell, cx)
}

fn page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SettingsPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .expect("the settings are open")
}

fn label(cx: &mut VisualTestContext, id: &str) -> String {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
            .unwrap_or_default()
    })
}

fn choose(shell: &Entity<Shell>, select: &str, key: &str, cx: &mut VisualTestContext) {
    click(shell, select, cx);
    click(shell, &format!("{select}-{key}"), cx);
}

fn types(editor: &Entity<RulesEditor>, text: &str, cx: &mut VisualTestContext) {
    let field = editor.read_with(cx, |editor, _| editor.field().unwrap().clone());
    let text = text.to_owned();
    cx.update(|window, cx| field.update(cx, |field, cx| field.set_value(text, window, cx)));
}

fn asked(user: &User, method: &str) -> Value {
    user.call(method, json!({})).unwrap()
}

#[gpui_kit::test]
fn what_every_bot_is_told_is_kept_apart_from_what_every_session_is(cx: &mut TestAppContext) {
    let user = user();
    user.call(
        "rules.set",
        json!({"text": "Write the failing test first."}),
    )
    .unwrap();
    let (shell, cx) = window(&user, "bots", cx);
    let editor = page(&shell, cx).read_with(cx, |page, _| page.bot_rules().clone());
    until(&shell, cx, "the text they follow is shown", |cx| {
        editor.read_with(cx, |editor, cx| {
            editor.typed(cx).as_deref() == Some("Write the failing test first.")
        })
    });

    types(&editor, "Three lines at most.", cx);
    settle(&shell, cx);
    click(&shell, "bot-rules-save", cx);

    until(&shell, cx, "theirs is kept", |_| {
        let bots = user.call("rules.show", json!({"bots": true})).unwrap();
        bots["text"] == "Three lines at most." && bots["source"] == "bots"
    });
    assert_eq!(
        asked(&user, "rules.show")["text"],
        "Write the failing test first."
    );
    click(&shell, "settings-subject-sessions", cx);
    let sessions = page(&shell, cx).read_with(cx, |page, _| page.rules().clone());
    assert_eq!(
        sessions
            .read_with(cx, |editor, cx| editor.typed(cx))
            .as_deref(),
        Some("Write the failing test first.")
    );
}

#[gpui_kit::test]
fn a_text_is_read_until_edit_is_pressed_and_cancel_leaves_it_as_it_was(cx: &mut TestAppContext) {
    let user = user();
    user.call("rules.set", json!({"bots": true, "text": "Be brief."}))
        .unwrap();
    let (shell, cx) = window(&user, "bots", cx);
    until(&shell, cx, "the text is read", |cx| {
        label(cx, "bot-rules-read") == "Be brief."
    });
    assert!(!present(cx, "bot-rules-text"), "no field at rest");

    click(&shell, "bot-rules-edit", cx);
    until(&shell, cx, "its field takes its place", |cx| {
        present(cx, "bot-rules-text") && !present(cx, "bot-rules-read")
    });
    let editor = page(&shell, cx).read_with(cx, |page, _| page.bot_rules().clone());
    types(&editor, "Be long.", cx);
    settle(&shell, cx);
    click(&shell, "bot-rules-cancel", cx);

    until(&shell, cx, "it is read again", |cx| {
        label(cx, "bot-rules-read") == "Be brief." && !present(cx, "bot-rules-text")
    });
    let kept = user.call("rules.show", json!({"bots": true})).unwrap();
    assert_eq!(kept["text"], "Be brief.");
}

#[gpui_kit::test]
fn a_new_bot_starts_with_what_is_proposed_once_it_is_saved(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "bots", cx);
    until(&shell, cx, "the form is there", |cx| {
        present(cx, "bot-starts-model")
    });
    assert!(!present(cx, "bot-starts-save"), "nothing was changed");

    click(&shell, "bot-starts-propose", cx);

    until(&shell, cx, "the models are proposed", |cx| {
        present(cx, "bot-starts-save")
    });
    assert_eq!(
        asked(&user, "bot.starts")["models"],
        Value::Null,
        "proposed, and nothing kept"
    );
    settle(&shell, cx);
    click(&shell, "bot-starts-save", cx);
    until(&shell, cx, "they are kept", |_| {
        let models = &asked(&user, "bot.starts")["models"];
        models["bot"] == "opus"
            && models["sessions_models"][0]["model"] == "opus"
            && models["sessions_models"][1]["model"] == "haiku"
            && models["helpers_models"][0]["model"] == "haiku"
    });
    until(&shell, cx, "there is nothing more to save", |cx| {
        !present(cx, "bot-starts-save")
    });

    click(&shell, "bot-starts-clear", cx);
    until(&shell, cx, "nothing is chosen again", |_| {
        asked(&user, "bot.starts")["models"].is_null()
    });
}

#[gpui_kit::test]
fn choose_them_fills_one_list_of_what_a_new_bot_starts_with(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "bots", cx);
    until(&shell, cx, "the form is there", |cx| {
        present(cx, "bot-starts-sessions-model-choose")
    });
    settle(&shell, cx);

    click(&shell, "bot-starts-sessions-model-choose", cx);

    until(&shell, cx, "its sessions have a list", |cx| {
        present(cx, "bot-starts-sessions-model-for") && present(cx, "bot-starts-save")
    });
    settle(&shell, cx);
    click(&shell, "bot-starts-save", cx);
    until(&shell, cx, "it is kept", |_| {
        let models = &asked(&user, "bot.starts")["models"];
        models["sessions_models"][0]["model"] == "opus"
            && models["helpers_models"] == json!([])
            && models["bot"].is_null()
    });
}

#[gpui_kit::test]
fn nothing_chosen_the_page_says_what_flottille_does_by_default(cx: &mut TestAppContext) {
    // As the daemon is for everyone: the others of these tests cut no result.
    let user = user().with_cut_results();
    let before = [
        "sessions.show",
        "tool_results.show",
        "compaction.show",
        "rules.show",
    ]
    .map(|method| user.call(method, json!({})).ok());

    let (shell, cx) = window(&user, "sessions", cx);
    until(&shell, cx, "the sessions are read", |cx| {
        page(&shell, cx).read_with(cx, |page, _| page.sessions_known())
    });
    settle(&shell, cx);

    for (select, says) in [
        ("sessions-remind-minutes", "After 3 minutes"),
        ("sessions-days", "Never"),
        ("tool-results-limit", "8,000 characters"),
        ("sessions-workspaces", "In Flottille's folder"),
    ] {
        let said = label(cx, select);
        assert!(said.contains(says), "{select}: {said:?} is not {says:?}");
    }
    // No program is ready to sum up: it is off, and its lines are not there.
    assert!(!present(cx, "compaction-threshold"));
    let settings = page(&shell, cx);
    settings.read_with(cx, |page, _| {
        assert_eq!(page.filters_said(), Some(true));
        assert_eq!(page.outline_said(), Some(true));
        assert_eq!(page.unchanged_said(), Some(false));
    });
    let after = [
        "sessions.show",
        "tool_results.show",
        "compaction.show",
        "rules.show",
    ]
    .map(|method| user.call(method, json!({})).ok());
    assert_eq!(before, after, "opening the page chose nothing");
}

#[gpui_kit::test]
fn a_choice_of_a_session_s_rules_acts_at_once(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "sessions", cx);
    let settings = page(&shell, cx);
    until(&shell, cx, "the sessions are read", |cx| {
        settings.read_with(cx, |page, _| {
            page.sessions_known() && page.remind_said().is_some() && page.filters_said().is_some()
        })
    });
    settle(&shell, cx);

    click(&shell, "sessions-days", cx);
    assert!(
        present(cx, "sessions-days-90"),
        "ended after 90 days at most"
    );
    click(&shell, "sessions-days-7", cx);
    until(&shell, cx, "ended after 7 days", |cx| {
        settings.read_with(cx, |page, _| page.sessions_said() == Some(Some(7)))
    });
    choose(&shell, "sessions-remind-minutes", "never", cx);
    until(&shell, cx, "never reminded", |cx| {
        settings.read_with(cx, |page, _| page.remind_said() == Some(None))
    });
    choose(&shell, "tool-results-limit", "16000", cx);
    until(&shell, cx, "cut later", |cx| {
        settings.read_with(cx, |page, _| page.tool_results_said() == Some(Some(16_000)))
    });
    click(&shell, "tool-results-unchanged-switch", cx);
    until(&shell, cx, "an unchanged file is said", |cx| {
        settings.read_with(cx, |page, _| page.unchanged_said() == Some(true))
    });
    choose(&shell, "sessions-workspaces", "beside", cx);
    until(&shell, cx, "the workspaces go beside", |_| {
        asked(&user, "workspaces_folder.show")["place"] == "beside"
    });
}

#[gpui_kit::test]
fn how_a_conversation_is_summed_up_is_folded_under_its_switch(cx: &mut TestAppContext) {
    let user = user();
    // By the session itself: no program is signed in here to write it.
    user.call("compaction.set", json!({"summary": "agent"}))
        .unwrap();
    let (shell, cx) = window(&user, "sessions", cx);
    let settings = page(&shell, cx);
    until(&shell, cx, "the summing up is read", |cx| {
        settings.read_with(cx, |page, _| page.compaction().is_some())
    });
    until(&shell, cx, "what it needs is under it", |cx| {
        present(cx, "compaction-more")
    });
    settle(&shell, cx);
    assert!(!present(cx, "compaction-kept"));

    click(&shell, "compaction-more", cx);
    choose(&shell, "compaction-kept", "40000", cx);
    until(&shell, cx, "more is kept", |_| {
        asked(&user, "compaction.show")["kept"] == 40_000
    });
    settle(&shell, cx);
    choose(&shell, "compaction-threshold", "never", cx);
    until(&shell, cx, "never by itself", |_| {
        asked(&user, "compaction.show")["automatic"] == false
    });

    settle(&shell, cx);
    click(&shell, "compaction-switch", cx);
    until(&shell, cx, "the rest folds away", |cx| {
        !present(cx, "compaction-more") && !present(cx, "compaction-threshold")
    });
}

fn review(user: &User) -> Value {
    let listed = asked(user, "extension.list");
    let mut listed = listed["extensions"].as_array().unwrap().iter();
    listed
        .find(|listed| listed["name"] == "review")
        .unwrap()
        .clone()
}

#[gpui_kit::test]
fn the_switch_of_the_reviews_is_under_their_subject_and_what_they_need_under_it(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, "reviews", cx);
    until(&shell, cx, "the switch is there", |cx| {
        present(cx, "review-switch")
    });
    let was = review(&user)["enabled"] == true;
    assert_eq!(present(cx, "review-checks"), was);

    click(&shell, "review-switch", cx);

    until(&shell, cx, "it is turned", |_| {
        (review(&user)["enabled"] == true) != was
    });
    until(&shell, cx, "what it needs follows", |cx| {
        present(cx, "review-checks") != was && present(cx, "review-door-agents_start-switch") != was
    });
    click(&shell, "settings-subject-sessions", cx);
    let said = if was { "Off" } else { "On" };
    until(&shell, cx, "Sessions says it", |cx| {
        label(cx, "sessions-reviewed-state") == said
    });
    click(&shell, "sessions-reviewed-open", cx);
    until(&shell, cx, "it leads there", |cx| {
        label(cx, "settings-subject-title") == "Reviews"
    });
}

#[gpui_kit::test]
fn who_decides_in_auto_and_what_it_is_told(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "approvals", cx);
    let settings = page(&shell, cx);
    let was = settings.read_with(cx, |page, _| page.judge_on());

    click(&shell, "judge-switch", cx);
    until(&shell, cx, "it is turned", |cx| {
        settings.read_with(cx, |page, _| page.judge_on()) != was
    });

    let editor = settings.read_with(cx, |page, _| page.judge_guidance().clone());
    until(&shell, cx, "what it is told is read", |cx| {
        editor.read_with(cx, |editor, _| editor.shown().is_some())
    });
    types(&editor, "Anything on staging asks me.", cx);
    settle(&shell, cx);
    click(&shell, "judge-guidance-save", cx);
    until(&shell, cx, "it is kept", |_| {
        asked(&user, "judge.show")["text"] == "Anything on staging asks me."
    });
}

#[gpui_kit::test]
fn general_says_who_one_is_the_look_and_what_is_hidden(cx: &mut TestAppContext) {
    let user = user();
    user.call("about.set", json!({"name": "Sam", "pronouns": "they/them"}))
        .unwrap();
    let (shell, cx) = window(&user, "general", cx);

    until(&shell, cx, "the name is said", |cx| {
        label(cx, "about-name-value") == "Sam"
    });
    assert_eq!(label(cx, "about-pronouns-value"), "they/them");
    assert_eq!(label(cx, "about-notes-value"), "Not set");
    assert!(present(cx, "hidden-projects-empty"));
    // No Omarchy here: nothing to follow, and the shade is chosen.
    click(&shell, "appearance-shade-light", cx);
    until(&shell, cx, "the light is kept", |_| {
        asked(&user, "appearance.show")["shade"] == "light"
    });
    click(&shell, "about-edit", cx);
    assert!(present(cx, "about-dialog"), "it is typed in its dialog");
}
