//! The "New sessions" section of Settings (#785, `docs/design.md` §10): the provider, model and
//! effort a new session starts on, from the same model choice as everywhere, on GPUI's test
//! platform in front of a real daemon in temporary folders, its providers the fake ones. No window
//! opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::settings::SettingsPage;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_LIST_MODELS", "1");
    user.write_providers("[opencode]\nenabled = true\n");
    user.provider_script(
        "claude",
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"]}),
    );
    user.provider_script(
        "opencode",
        json!({"models": ["open/small", "open/medium"], "efforts": ["low", "high"]}),
    );
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A window whose every connection to the daemon is made through `connect`.
fn window_through<'a>(
    user: &User,
    connect: flottille_window::link::Connect,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(2400.)));
    (shell, cx)
}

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

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// Waits for the element to be drawn, then clicks it: a click on an element the window has not
/// drawn yet is lost, or panics.
fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, &format!("{id} is drawn"), |cx| present(cx, id));
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

/// Waits until the element says `text`.
fn shows(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, text: &str) {
    let started = Instant::now();
    until(shell, cx, &format!("{id} says {text}"), |cx| {
        label(cx, id).as_deref() == Some(text) || started.elapsed() > Duration::from_secs(10)
    });
    assert_eq!(label(cx, id).as_deref(), Some(text), "{id}");
}

fn open_settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SettingsPage> {
    cx.update(|window, cx| window.click("settings", cx));
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .unwrap();
    until(shell, cx, "the providers are listed", |cx| {
        page.read_with(cx, |p, _| p.providers().known)
    });
    settle(cx);
    page
}

/// Opens the panel of the choice `id`, on the models of `provider` when it is named.
fn look_at(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, provider: Option<&str>) {
    if !present(cx, &format!("{id}-model-menu")) {
        click(shell, cx, &format!("{id}-model"));
    }
    if let Some(provider) = provider {
        click(shell, cx, &format!("{id}-provider-{provider}"));
    }
}

/// Closes the panel of the choice `id`.
fn close(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    cx.simulate_keystrokes("escape");
    settle(cx);
    until(shell, cx, &format!("{id} is closed"), |cx| {
        !present(cx, &format!("{id}-model-menu"))
    });
}

/// Chooses the model `key` (`<provider>-<model>`) of the choice `id`.
fn choose(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, key: &str) {
    look_at(shell, cx, id, key.split('-').next());
    click(shell, cx, &format!("{id}-model-{key}"));
    close(shell, cx, id);
}

/// What the lines `keys` of the choice `id` say, each with its note.
fn rows(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, keys: &[&str]) -> Vec<String> {
    let rows = keys
        .iter()
        .map(|key| {
            look_at(shell, cx, id, key.split('-').next());
            let line = format!("{id}-model-{key}");
            until(shell, cx, &format!("{line} is drawn"), |cx| {
                present(cx, &line)
            });
            let note = label(cx, &format!("{line}-note"));
            let said = label(cx, &line).unwrap();
            note.map_or(said.clone(), |note| format!("{said} · {note}"))
        })
        .collect();
    close(shell, cx, id);
    rows
}

/// What the daemon says new sessions start on.
fn chosen(user: &User) -> serde_json::Value {
    user.call("provider.list", serde_json::Value::Null).unwrap()["new_session"].clone()
}

fn settings_page<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    Entity<SettingsPage>,
    &'a mut VisualTestContext,
) {
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = window_through(user, connect, cx);
    let page = open_settings(&shell, cx);
    until(&shell, cx, "the models are known", |cx| {
        page.read_with(cx, |p, _| {
            p.providers()
                .get("claude")
                .is_some_and(|c| c.models.is_some())
        })
    });
    settle(cx);
    (shell, page, cx)
}

#[gpui_kit::test]
fn the_setting_s_pickers_name_the_real_value_never_default(cx: &mut TestAppContext) {
    let user = user();
    let (shell, _page, cx) = settings_page(&user, cx);

    // Left alone, the first provider's recommended model and its effort are selected and named.
    shows(
        &shell,
        cx,
        "new-sessions-on-model",
        "Claude · fake-small · Low",
    );
    let mut said = vec![label(cx, "new-sessions-on-model").unwrap()];
    look_at(&shell, cx, "new-sessions-on", None);
    for level in ["low", "high"] {
        said.push(label(cx, &format!("new-sessions-on-effort-{level}")).unwrap());
    }
    assert!(!present(cx, "new-sessions-on-effort-default"));
    said.push(label(cx, "new-sessions-on-effort-note").unwrap());
    assert_eq!(said.last().unwrap(), "as recommended");
    said.extend(rows(
        &shell,
        cx,
        "new-sessions-on",
        &[
            "claude-fake-small",
            "claude-fake-large",
            "opencode-open-small",
            "opencode-open-medium",
        ],
    ));
    assert_eq!(said.len(), 8, "{said:?}");
    for said in &said {
        assert!(!said.to_lowercase().contains("default"), "{said}");
    }
    assert!(!present(cx, "new-sessions-on-model-first"));
    assert_eq!(chosen(&user), serde_json::Value::Null, "nothing was chosen");
}

#[gpui_kit::test]
fn choosing_the_recommended_model_back_clears_the_choice(cx: &mut TestAppContext) {
    let user = user();
    let (shell, _page, cx) = settings_page(&user, cx);

    // OpenCode's recommended model: its provider chosen, its model left to it.
    choose(&shell, cx, "new-sessions-on", "opencode-open-small");
    until(&shell, cx, "the choice is stored", |_| {
        chosen(&user) == json!({"provider": "opencode"})
    });
    shows(
        &shell,
        cx,
        "new-sessions-on-model",
        "OpenCode · small · Low",
    );
    look_at(&shell, cx, "new-sessions-on", None);
    click(&shell, cx, "new-sessions-on-effort-high");
    close(&shell, cx, "new-sessions-on");
    until(&shell, cx, "the effort is stored", |_| {
        chosen(&user) == json!({"provider": "opencode", "effort": "high"})
    });
    shows(
        &shell,
        cx,
        "new-sessions-on-model",
        "OpenCode · small · High",
    );
    // Another model of it, whose efforts no session said: the effort goes.
    choose(&shell, cx, "new-sessions-on", "opencode-open-medium");
    until(&shell, cx, "the model is stored", |_| {
        let chosen = chosen(&user);
        chosen["provider"] == "opencode" && chosen["model"] == "open/medium"
    });
    until(&shell, cx, "the model is shown", |cx| {
        label(cx, "new-sessions-on-model").is_some_and(|said| said.contains("medium"))
    });
    // The first provider's recommended model and effort, back: no choice at all, as before.
    choose(&shell, cx, "new-sessions-on", "claude-fake-small");
    look_at(&shell, cx, "new-sessions-on", None);
    click(&shell, cx, "new-sessions-on-effort-low");
    until(&shell, cx, "the choice is cleared", |cx| {
        chosen(&user) == serde_json::Value::Null
            && label(cx, "new-sessions-on-model").as_deref() == Some("Claude · fake-small · Low")
    });
    let text = std::fs::read_to_string(user.path("config/flottille/providers.toml")).unwrap();
    assert!(!text.contains("new_session"), "{text}");
}

#[gpui_kit::test]
fn a_model_no_longer_offered_falls_back_to_what_the_provider_proposes(cx: &mut TestAppContext) {
    let user = user();
    user.write_providers(
        "[opencode]\nenabled = true\n[new_session]\nprovider = \"claude\"\nmodel = \"retired\"\n",
    );
    let (shell, _page, cx) = settings_page(&user, cx);

    // The page says so once, and the pickers show what the session starts on.
    shows(
        &shell,
        cx,
        "new-sessions-fallback",
        "Claude no longer offers retired: new sessions start on what it proposes.",
    );
    shows(
        &shell,
        cx,
        "new-sessions-on-model",
        "Claude · fake-small · Low",
    );
    // Once another model is chosen, it says nothing.
    choose(&shell, cx, "new-sessions-on", "claude-fake-large");
    // The notice folds away: its animation runs on the clock, which only `settle` advances.
    until(&shell, cx, "the notice is gone", |cx| {
        settle(cx);
        !present(cx, "new-sessions-fallback")
    });
    until(&shell, cx, "the choice is stored", |_| {
        chosen(&user) == json!({"provider": "claude", "model": "fake-large"})
    });
}

/// Every label a choice of a model says, closed and opened: the models it offers, and its efforts.
fn said(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    id: &str,
    models: &[&str],
    efforts: &[&str],
) -> Vec<String> {
    let mut said = vec![label(cx, &format!("{id}-model")).unwrap()];
    look_at(shell, cx, id, None);
    for effort in efforts {
        said.push(label(cx, &format!("{id}-effort-{effort}")).unwrap());
    }
    assert!(
        !present(cx, &format!("{id}-model-first")),
        "{id}: a row of the rule"
    );
    said.extend(rows(shell, cx, id, models));
    said
}

#[gpui_kit::test]
fn no_select_of_the_window_has_a_default_row(cx: &mut TestAppContext) {
    let user = user();
    user.write_providers("[opencode]\nenabled = true\n[judge]\nprovider = \"claude\"\n");
    std::fs::write(
        user.path("config/flottille/compaction.toml"),
        "[compactor]\nprovider = \"claude\"\n",
    )
    .unwrap();
    let (shell, _page, cx) = settings_page(&user, cx);
    let models = [
        "claude-fake-small",
        "claude-fake-large",
        "opencode-open-small",
        "opencode-open-medium",
    ];
    let mut every = Vec::new();

    // The new sessions' pickers, the judge's, and the compactor's: each opens on what applies,
    // selected and marked, and none has a row named default.
    every.extend(said(
        &shell,
        cx,
        "new-sessions-on",
        &models,
        &["low", "high"],
    ));
    click(&shell, cx, "settings-tabs-approvals");
    until(&shell, cx, "the judge's select", |cx| {
        present(cx, "judge-model")
    });
    settle(cx);
    every.extend(said(&shell, cx, "judge", &models, &[]));
    assert!(
        !present(cx, "judge-effort"),
        "the judge keeps its model's own effort"
    );
    click(&shell, cx, "settings-tabs-features");
    until(&shell, cx, "the compaction row", |cx| {
        present(cx, "features-compaction")
    });
    click(&shell, cx, "features-compaction");
    until(&shell, cx, "the compactor's select", |cx| {
        present(cx, "compaction-summary-model")
    });
    settle(cx);
    every.extend(said(
        &shell,
        cx,
        "compaction-summary",
        &models,
        &["low", "high"],
    ));

    assert!(every.len() > 12, "{every:?}");
    for said in &every {
        assert!(!said.to_lowercase().contains("default"), "{said}");
    }
    assert!(
        every.iter().any(|said| said.ends_with(" · recommended")),
        "the recommended value is marked: {every:?}"
    );
}

#[gpui_kit::test]
fn with_the_first_provider_s_models_unknown_the_select_opens_on_it(cx: &mut TestAppContext) {
    // Claude, the provider new sessions start on, has said no model yet; OpenCode has.
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_LIST_MODELS", "1");
    user.write_providers("[opencode]\nenabled = true\n");
    user.provider_script("claude", json!({"die_on_open": 3}));
    user.provider_script(
        "opencode",
        json!({"models": ["open/small", "open/medium"], "efforts": ["low", "high"]}),
    );
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = window_through(&user, connect, cx);
    let page = open_settings(&shell, cx);
    until(&shell, cx, "OpenCode's models are known", |cx| {
        page.read_with(cx, |p, _| {
            p.providers()
                .get("opencode")
                .is_some_and(|o| o.models.is_some())
        })
    });
    settle(cx);
    assert!(page.read_with(cx, |p, _| {
        p.providers()
            .get("claude")
            .is_some_and(|c| c.models.is_none())
    }));

    // The value that applies is Claude's, its models learnt at its first session: never
    // OpenCode's recommended model.
    shows(
        &shell,
        cx,
        "new-sessions-on-model",
        "Claude · models learnt at its first session",
    );
    assert_eq!(
        rows(&shell, cx, "new-sessions-on", &["opencode-open-small"]),
        vec!["small · recommended".to_owned()]
    );
    // Chosen, OpenCode's is a choice; Claude's back clears it.
    choose(&shell, cx, "new-sessions-on", "opencode-open-small");
    until(&shell, cx, "the choice is stored", |_| {
        chosen(&user) == json!({"provider": "opencode"})
    });
    // The window shows the choice before Claude's row is clicked: until then, picking it would
    // change nothing from the window's point of view.
    shows(
        &shell,
        cx,
        "new-sessions-on-model",
        "OpenCode · small · Low",
    );
    choose(&shell, cx, "new-sessions-on", "claude-recommended");
    until(&shell, cx, "the choice is cleared", |cx| {
        chosen(&user) == serde_json::Value::Null
            && label(cx, "new-sessions-on-model").as_deref()
                == Some("Claude · models learnt at its first session")
    });
}

#[gpui_kit::test]
fn the_judge_and_the_compactor_mark_the_model_flottille_applies_for_them(cx: &mut TestAppContext) {
    // Claude proposes fake-large; Flottille's judge and compactor run on its smallest, haiku.
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_LIST_MODELS", "1");
    user.write_providers("[opencode]\nenabled = true\n[judge]\nprovider = \"claude\"\n");
    std::fs::write(
        user.path("config/flottille/compaction.toml"),
        "[compactor]\nprovider = \"claude\"\n",
    )
    .unwrap();
    user.provider_script(
        "claude",
        json!({"models": ["fake-large", "haiku"], "efforts": ["low", "high"]}),
    );
    user.provider_script("opencode", json!({"models": ["open/small"]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let (shell, _page, cx) = settings_page(&user, cx);

    click(&shell, cx, "settings-tabs-approvals");
    until(&shell, cx, "the judge's select", |cx| {
        present(cx, "judge-model")
    });
    settle(cx);
    // A judge without a model runs on the provider's: shown as it is, not as the recommended.
    shows(&shell, cx, "judge-model", "Claude · fake-large");
    assert_eq!(
        rows(&shell, cx, "judge", &["claude-haiku"]),
        vec!["haiku · recommended".to_owned()]
    );
    choose(&shell, cx, "judge", "claude-haiku");
    until(&shell, cx, "the judge is haiku", |_| {
        let listed = user.call("provider.list", serde_json::Value::Null).unwrap();
        listed["judge"]["provider"] == "claude" && listed["judge"]["model"] == "haiku"
    });

    click(&shell, cx, "settings-tabs-features");
    until(&shell, cx, "the compaction row", |cx| {
        present(cx, "features-compaction")
    });
    click(&shell, cx, "features-compaction");
    until(&shell, cx, "the compactor's select", |cx| {
        present(cx, "compaction-summary-model")
    });
    settle(cx);
    until(&shell, cx, "the compactor's model", |cx| {
        label(cx, "compaction-summary-model")
            .is_some_and(|said| said.starts_with("Claude · fake-large"))
    });
    assert_eq!(
        rows(&shell, cx, "compaction-summary", &["claude-haiku"]),
        vec!["haiku · recommended".to_owned()]
    );
    choose(&shell, cx, "compaction-summary", "claude-haiku");
    until(&shell, cx, "the compactor is haiku", |_| {
        let shown = user.call("compaction.show", json!({})).unwrap();
        shown["compactor"]["provider"] == "claude" && shown["compactor"]["model"] == "haiku"
    });
}

// ── The mode a new session starts in (#1325) ─────────────────────────────────────────────────

/// What the daemon says a new session starts in.
fn mode_of(user: &User) -> serde_json::Value {
    user.call("provider.list", serde_json::Value::Null).unwrap()["new_session_mode"].clone()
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

fn selected(cx: &mut VisualTestContext, id: &str) -> Option<bool> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.selected())
    })
}

#[gpui_kit::test]
fn the_new_sessions_settings_choose_the_mode(cx: &mut TestAppContext) {
    let user = user();
    let (shell, _page, cx) = settings_page(&user, cx);

    // Left alone, Auto: chosen once, by the segmented choice, and no note.
    until(&shell, cx, "the mode is drawn", |cx| {
        present(cx, "new-sessions-mode")
    });
    assert_eq!(label(cx, "new-sessions-mode").as_deref(), Some("Mode"));
    assert_eq!(selected(cx, "new-sessions-mode-ask"), Some(false));
    assert_eq!(selected(cx, "new-sessions-mode-auto"), Some(true));
    assert_eq!(selected(cx, "new-sessions-mode-full"), Some(false));
    assert!(!present(cx, "new-sessions-full-note"));
    assert_eq!(
        label(cx, "new-sessions-mode-hint").as_deref(),
        Some("Sessions agents start, and helpers, keep their own rules.")
    );

    // Full: the daemon keeps it, and the page says once what Full lends.
    click(&shell, cx, "new-sessions-mode-full");
    until(&shell, cx, "the daemon holds Full", |_| {
        mode_of(&user) == "full"
    });
    until(&shell, cx, "the note unfolds", |cx| {
        present(cx, "new-sessions-full-note")
    });
    settle(cx);
    assert_eq!(selected(cx, "new-sessions-mode-full"), Some(true));
    assert_eq!(selected(cx, "new-sessions-mode-auto"), Some(false));
    // The note is a line of text under the choice, as the page's other lines: no padded box
    // around it, so it is as tall as the hint's line of the same size.
    cx.update(|window, _| {
        assert_eq!(
            window.find("new-sessions-full-note").bounds().size.height,
            window.find("new-sessions-mode-hint").bounds().size.height,
        );
    });
    assert_eq!(
        label(cx, "new-sessions-full-note").as_deref(),
        Some(
            "In Full, a session's commands run as yours, as in your terminal: nothing is \
             held back, the vault included."
        )
    );

    // The mode says it was saved in a toast of its own, not the one of the provider's choice.
    until(&shell, cx, "the mode's toast", |cx| {
        toasts(&shell, cx).contains(&"New session mode saved".to_owned())
    });
    assert!(
        !toasts(&shell, cx).contains(&"New sessions saved".to_owned()),
        "{:?}",
        toasts(&shell, cx)
    );

    // Ask: the note leaves, and the daemon holds Ask.
    click(&shell, cx, "new-sessions-mode-ask");
    until(&shell, cx, "the daemon holds Ask", |_| {
        mode_of(&user) == "ask"
    });
    until(&shell, cx, "the note folds away", |cx| {
        !present(cx, "new-sessions-full-note")
    });
    assert_eq!(selected(cx, "new-sessions-mode-ask"), Some(true));

    // Back on Auto, which is what the file does not say.
    click(&shell, cx, "new-sessions-mode-auto");
    until(&shell, cx, "the daemon holds Auto", |_| {
        mode_of(&user) == "auto"
    });
    until(&shell, cx, "Auto is chosen", |cx| {
        selected(cx, "new-sessions-mode-auto") == Some(true)
    });
}

#[gpui_kit::test]
fn the_mode_chosen_before_the_window_opened_is_shown(cx: &mut TestAppContext) {
    let user = user();
    user.call(
        "provider.set_new_session_mode",
        serde_json::json!({"mode": "full"}),
    )
    .unwrap();
    let (shell, _page, cx) = settings_page(&user, cx);

    until(&shell, cx, "Full is chosen", |cx| {
        selected(cx, "new-sessions-mode-full") == Some(true)
    });
    until(&shell, cx, "the note is shown", |cx| {
        present(cx, "new-sessions-full-note")
    });
}
