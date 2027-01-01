//! The scenarios of #1462 in the window: the settings of all machines a machine often overrides
//! (`docs/remote.md`, "Settings for all machines"). On All machines, a section for each chooses
//! the value every machine follows, signed with the device key; on a machine, a section it changed
//! is marked ("Changed on server" and Use all machines' value), a value it cannot follow is said,
//! and Appearance and Version say what stays the machine's. On GPUI's test platform in front of
//! real daemons, each with its own temporary HOME and XDG folders and no keyring, a hub served in
//! the test on 127.0.0.1. No window opens on a screen; the servers are invented.

use crate::common::User;
use crate::remote::{Machine, NoKeyring, pc_and_server_on, signed};
use crate::window_any_machine::{click, present, project, runner, settle, step, until, window};

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use flottille_link::{DeviceKey, Request};
use flottille_window::Shell;
use flottille_window::about::USE_ALL;
use flottille_window::link::Sign;
use flottille_window::shared_mark::{ALL, THIS};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

const ALMANAC: &str = "https://almanac.invalid/mcp";

/// How this test's window signs, as the device of `machine`.
fn signing(machine: &Machine) -> Sign {
    let folder = machine.folder();
    Arc::new(move |target, request| {
        let key = DeviceKey::load(&NoKeyring, &folder)
            .map_err(|error| std::io::Error::other(error.to_string()))?
            .ok_or_else(|| std::io::Error::other("no device key"))?;
        let signed = Request::sign(
            &key,
            &request.id,
            target,
            &request.method,
            &request.params,
            SystemTime::now(),
        )
        .map_err(|error| std::io::Error::other(error.to_string()))?;
        serde_json::to_value(signed).map_err(std::io::Error::other)
    })
}

fn pc_and_server() -> (crate::remote::TestHub, Machine, Machine) {
    pc_and_server_on(Machine::of(runner()), runner())
}

/// `values` shared from `pc` as the user's device signs them there.
fn share(pc: &Machine, values: Value) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let answer = pc.raw(&signed(
        &pc.device(),
        &format!("window-{}", NEXT.fetch_add(1, Ordering::Relaxed)),
        "pc",
        "settings.share",
        json!({"values": values}),
    ));
    assert!(answer["error"].is_null(), "{answer}");
}

fn call(machine: &Machine, method: &str) -> Value {
    machine.user.call(method, json!({})).unwrap()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// Settings, its tab `tab`.
fn settings(shell: &Entity<Shell>, tab: &str, cx: &mut VisualTestContext) {
    click(shell, "settings", cx);
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    click(shell, &format!("settings-tabs-{tab}"), cx);
}

/// The picker on `key`: `all`, `here` or a machine's name.
fn choose(shell: &Entity<Shell>, key: &str, cx: &mut VisualTestContext) {
    click(shell, "settings-machine", cx);
    click(shell, &format!("settings-machine-{key}"), cx);
    settle(shell, cx);
}

/// All machines, once its values are read.
fn all_machines(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    settings(shell, "general", cx);
    choose(shell, "all", cx);
    // Its sections are drawn before: what the first read brings is there at once, not unfolded.
    until(shell, cx, "All machines' values are read", |cx| {
        present(cx, "all-connections-title")
            && shell.read_with(cx, |s, cx| {
                let page = s.main().read(cx).settings_page().cloned();
                page.is_some_and(|page| page.read(cx).all_settings().read(cx).shown().is_some())
            })
    });
    settle(shell, cx);
}

/// `text` typed in the field of the box `id`.
fn type_in(shell: &Entity<Shell>, id: &str, text: &str, cx: &mut VisualTestContext) {
    click(shell, id, cx);
    cx.simulate_input(text);
    settle(shell, cx);
}

#[gpui_kit::test]
fn all_machines_offers_each_setting_a_machine_often_overrides(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);

    all_machines(&shell, cx);

    for section in [
        "all-new-sessions",
        "all-models",
        "all-sessions",
        "all-workspaces",
        "all-updates",
        "all-connections",
    ] {
        assert!(present(cx, &format!("{section}-title")), "{section}");
        // Nothing to save until something changes.
        assert!(!present(cx, &format!("{section}-save")), "{section}");
    }
}

#[gpui_kit::test]
fn a_value_chosen_on_all_machines_reaches_every_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    shell.update(cx, |s, _| s.sign_with(signing(&pc)));
    all_machines(&shell, cx);

    type_in(&shell, "all-days-box", "30", cx);
    click(&shell, "all-sessions-save", cx);
    eventually("the server ends sessions after 30 days", || {
        call(&server, "sessions.show")["days"] == 30
    });
    until(&shell, cx, "the Save folds away", |cx| {
        !present(cx, "all-sessions-save")
    });

    click(&shell, "all-new_session-model", cx);
    click(&shell, "all-new_session-model-claude-recommended", cx);
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    click(&shell, "all-new-sessions-save", cx);
    eventually("the server starts new sessions on Claude", || {
        call(&server, "provider.list")["new_session"]["provider"] == "claude"
    });
    // The window takes the answer before the next choice: its controls wait for it.
    until(&shell, cx, "the Save folds away", |cx| {
        !present(cx, "all-new-sessions-save")
    });

    click(&shell, "all-judge-model", cx);
    click(&shell, "all-judge-model-none", cx);
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    click(&shell, "all-models-save", cx);
    eventually("the server has no judge", || {
        call(&server, "settings.shared")["all"]["judge"] == "none"
    });
    assert_eq!(call(&server, "settings.shared")["own"], json!([]));
}

#[gpui_kit::test]
fn install_when_idle_is_chosen_on_all_machines(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    shell.update(cx, |s, _| s.sign_with(signing(&pc)));
    all_machines(&shell, cx);

    // Four choices: the kit's select, opened then chosen in.
    click(&shell, "all-update-check", cx);
    click(&shell, "all-update-check-install", cx);
    click(&shell, "all-updates-save", cx);

    eventually("the server installs its updates when idle", || {
        call(&server, "settings.shared")["all"]["update.check"] == "install"
    });
}

#[gpui_kit::test]
fn all_machines_shares_a_connection_with_every_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    pc.user
        .call(
            "connection.add",
            json!({"name": "almanac", "about": "Notes of the team.", "url": ALMANAC}),
        )
        .unwrap();
    let (shell, cx) = window(&pc, cx);
    // Tall enough for Connections' Save, under New sessions and its title rule.
    cx.simulate_resize(size(px(1280.), px(3000.)));
    shell.update(cx, |s, _| s.sign_with(signing(&pc)));
    all_machines(&shell, cx);
    until(&shell, cx, "the connection is offered", |cx| {
        present(cx, "all-connection-almanac")
    });

    click(&shell, "all-connection-almanac", cx);
    click(&shell, "all-connections-save", cx);

    eventually("the server declares the connection", || {
        call(&server, "connection.list")["connections"]
            .as_array()
            .is_some_and(|all| all.iter().any(|c| c["url"] == ALMANAC))
    });
}

#[gpui_kit::test]
fn a_section_changed_on_a_machine_is_its_own_until_it_uses_all_machines_value(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    share(&pc, json!({"sessions.end_inactive_days": "30"}));
    eventually("the server follows", || {
        call(&server, "sessions.show")["days"] == 30
    });
    server
        .user
        .call("sessions.set", json!({"days": 3}))
        .unwrap();
    let (shell, cx) = window(&pc, cx);
    // Tall enough for the whole Agents tab, whose last block is Sessions.
    cx.simulate_resize(size(px(1280.), px(3000.)));
    settings(&shell, "general", cx);
    choose(&shell, "server", cx);
    click(&shell, "settings-tabs-agents", cx);

    until(&shell, cx, "the section is the server's own", |cx| {
        label(cx, "shared-sessions-mark-tag").as_deref() == Some("server")
    });
    settle(&shell, cx);
    assert_eq!(label(cx, "shared-sessions-reset").as_deref(), Some(USE_ALL));
    // Another section follows all machines: it says so.
    assert_eq!(
        label(cx, "shared-new-sessions-mark-tag").as_deref(),
        Some(ALL)
    );
    assert!(!present(cx, "shared-new-sessions-reset"));

    cx.update(|window, cx| window.click("shared-sessions-reset".to_owned(), cx));
    until(&shell, cx, "the section follows all machines", |cx| {
        label(cx, "shared-sessions-mark-tag").as_deref() == Some(ALL)
    });
    settle(&shell, cx);
    assert!(!present(cx, "shared-sessions-reset"), "the way back went");
    eventually("the server follows all machines again", || {
        call(&server, "sessions.show")["days"] == 30
    });
}

/// From pc's window, pc's own page says "This machine"; another machine's names it.
#[gpui_kit::test]
fn on_the_windows_own_page_a_changed_section_says_this_machine(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    share(&pc, json!({"sessions.end_inactive_days": "30"}));
    eventually("pc follows", || call(&pc, "sessions.show")["days"] == 30);
    pc.user.call("sessions.set", json!({"days": 3})).unwrap();
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "general", cx);
    click(&shell, "settings-tabs-agents", cx);

    until(&shell, cx, "the section is pc's own", |cx| {
        label(cx, "shared-sessions-mark-tag").as_deref() == Some(THIS)
    });
    assert_eq!(
        label(cx, "shared-new-sessions-mark-tag").as_deref(),
        Some(ALL)
    );
}

#[gpui_kit::test]
fn a_value_a_machine_lacks_is_said_on_its_page(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    // Codex is enabled on no machine of the test.
    share(&pc, json!({"new_session": r#"{"provider":"codex"}"#}));
    eventually("the server says it ignores it", || {
        call(&server, "settings.shared")["ignored"]["new_session"].is_string()
    });
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "general", cx);
    choose(&shell, "server", cx);
    click(&shell, "settings-tabs-agents", cx);

    until(&shell, cx, "the ignored value is said", |cx| {
        present(cx, "shared-new-sessions-ignored")
    });

    let said = label(cx, "shared-new-sessions-ignored").unwrap();
    assert!(said.contains("codex"), "{said}");
    assert!(said.contains("ignored here"), "{said}");
}

#[gpui_kit::test]
fn appearance_and_version_say_what_stays_the_machine_s(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);

    settings(&shell, "general", cx);
    until(&shell, cx, "what stays is said", |cx| {
        present(cx, "settings-stays-appearance")
    });

    let appearance = label(cx, "settings-stays-appearance").unwrap();
    assert!(appearance.contains("Omarchy"), "{appearance}");
    let version = label(cx, "settings-stays-version").unwrap();
    assert!(version.contains("update channel"), "{version}");
}

/// The connections of `machine` as it lists them.
fn connection(machine: &Machine, name: &str) -> Option<Value> {
    call(machine, "connection.list")["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|connection| connection["name"] == name)
        .cloned()
}

/// A page of Settings' Features, open from its row; `id` is drawn once it is in.
fn feature_page(shell: &Entity<Shell>, feature: &str, id: &str, cx: &mut VisualTestContext) {
    // Tall enough for every row of Features.
    cx.simulate_resize(size(px(1280.), px(2400.)));
    settings(shell, "features", cx);
    until(shell, cx, "the feature is a row", |cx| {
        present(cx, &format!("features-{feature}"))
    });
    // The list replaces its skeleton over a motion that clips the rows below the skeleton's height
    // until it ends: a row is there before it can be clicked, whenever the answer came late.
    settle(shell, cx);
    click(shell, &format!("features-{feature}"), cx);
    until(shell, cx, "its page is in", |cx| present(cx, id));
    settle(shell, cx);
}

fn height(cx: &mut VisualTestContext, id: &str) -> f32 {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

/// The heights `id` is drawn at, a frame at a time, until `done` and every motion ended.
fn heights_until(
    shell: &Entity<Shell>,
    id: &str,
    cx: &mut VisualTestContext,
    done: impl Fn(&mut VisualTestContext) -> bool,
) -> Vec<f32> {
    let mut heights = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut after = 0;
    while after < 40 {
        assert!(Instant::now() < deadline, "{id} never settled: {heights:?}");
        step(shell, cx);
        heights.push(height(cx, id));
        match done(cx) {
            true => after += 1,
            false => std::thread::sleep(Duration::from_millis(25)),
        }
    }
    heights
}

/// Whether some height of `heights` is part way to `whole`: a motion, not a jump.
fn moved(heights: &[f32], whole: f32) -> bool {
    heights.iter().any(|h| *h > 0.5 && *h < whole - 0.5)
}

#[gpui_kit::test]
fn a_connection_from_all_machines_has_no_remove_on_a_machine(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    let declared = json!([{"name": "almanac", "about": "Notes of the team.", "url": ALMANAC}]);
    share(&pc, json!({"connections": declared.to_string()}));
    pc.user
        .call(
            "connection.add",
            json!({"name": "ledger", "about": "Accounts.", "url": "https://ledger.invalid/mcp"}),
        )
        .unwrap();
    eventually("pc declares the shared connection", || {
        connection(&pc, "almanac").is_some()
    });
    pc.user
        .call(
            "extension.set",
            json!({"name": "connections", "enabled": true}),
        )
        .unwrap();
    let (shell, cx) = window(&pc, cx);
    feature_page(&shell, "connections", "connection-almanac", cx);

    let tag = "connection-from-all-almanac";
    assert_eq!(label(cx, tag).as_deref(), Some("From all machines"));
    click(&shell, "connection-more-almanac", cx);
    assert!(present(cx, "edit-connection-almanac"));
    assert!(!present(cx, "remove-connection-almanac"));
    click(&shell, "connection-more-almanac", cx);
    // This machine's own connection says nothing of it and can be removed.
    assert!(!present(cx, "connection-from-all-ledger"));
    click(&shell, "connection-more-ledger", cx);
    assert!(present(cx, "remove-connection-ledger"));
    click(&shell, "connection-more-ledger", cx);

    // Edited here, it is this machine's own: what it said folds away and Remove comes.
    let block = "connection-from-all-block-almanac";
    let whole = height(cx, block);
    assert!(whole > 0.5, "{whole}");
    pc.user
        .call(
            "connection.edit",
            json!({"name": "almanac", "about": "My own notes."}),
        )
        .unwrap();
    let left = heights_until(&shell, block, cx, |cx| !present(cx, tag));
    assert!(moved(&left, whole), "it went at once: {left:?}");
    click(&shell, "connection-more-almanac", cx);
    assert!(present(cx, "remove-connection-almanac"));
    click(&shell, "connection-more-almanac", cx);

    // Removed, all machines' applies again: it unfolds.
    pc.user
        .call("connection.remove", json!({"name": "almanac"}))
        .unwrap();
    let came = heights_until(&shell, block, cx, |cx| present(cx, tag));
    assert!(moved(&came, whole), "it came at once: {came:?}");
}

#[gpui_kit::test]
fn a_connection_naming_a_vault_entry_says_why_it_is_not_shared(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    all_machines(&shell, cx);
    let (line, block) = ("all-connections-kept", "all-connections-kept-block");
    assert!(!present(cx, line));

    // The entry's name only: no secret is anywhere in this test.
    pc.user
        .call(
            "connection.add",
            json!({"name": "tracker", "about": "Tickets.", "url": "https://tracker.invalid/mcp",
                "secrets": [{"in": "header", "name": "Authorization", "entry": "tracker-token"}]}),
        )
        .unwrap();
    let came = heights_until(&shell, block, cx, |cx| present(cx, line));

    let said = label(cx, line).unwrap();
    assert!(said.contains("tracker"), "{said}");
    assert!(said.contains("vault entry"), "{said}");
    assert!(!said.contains("tracker-token"), "{said}");
    assert!(!present(cx, "all-connection-tracker"));
    // The one line says it: the empty line does not say it again.
    assert!(!present(cx, "all-connections-none"));
    let whole = height(cx, block);
    assert!(moved(&came, whole), "it came at once: {came:?}");
}

#[gpui_kit::test]
fn a_review_model_of_all_machines_still_shows_on_a_machine(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    pc.user
        .call("extension.set", json!({"name": "review", "enabled": true}))
        .unwrap();
    share(
        &pc,
        json!({"review.bugs_model": r#"{"provider":"claude","model":"fake-large"}"#}),
    );
    eventually("pc follows", || {
        call(&pc, "extension.list")
            .to_string()
            .contains("fake-large")
    });
    let (shell, cx) = window(&pc, cx);

    feature_page(&shell, "review", "review-checks", cx);

    until(&shell, cx, "the model of all machines is shown", |cx| {
        label(cx, "review-setting-bugs_model-model").is_some_and(|said| said.contains("fake-large"))
    });
}

/// #1689: why a value of all machines is ignored is said under the section's heading, never
/// above it.
#[gpui_kit::test]
fn the_ignored_value_is_said_under_the_heading(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    share(&pc, json!({"new_session": r#"{"provider":"codex"}"#}));
    eventually("the server says it ignores it", || {
        call(&server, "settings.shared")["ignored"]["new_session"].is_string()
    });
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "general", cx);
    choose(&shell, "server", cx);
    click(&shell, "settings-tabs-agents", cx);
    until(&shell, cx, "the ignored value is said", |cx| {
        present(cx, "shared-new-sessions-ignored")
    });
    settle(&shell, cx);

    let (title, sentence, ignored) = cx.update(|window, _| {
        (
            window.find("new-sessions-title").bounds(),
            window.find("new-sessions-sentence").bounds(),
            window.find("shared-new-sessions-ignored").bounds(),
        )
    });
    assert!(
        ignored.top() >= title.bottom() && ignored.top() >= sentence.bottom(),
        "under the heading and its sentence: {ignored:?} / {title:?} / {sentence:?}"
    );
    assert_eq!(ignored.left(), title.left(), "on the heading's left edge");
}

/// #1889's title rule shared, as All machines and the toasts name it.
const TITLE_RULE: &str = "Start with the ticket's key, then what is done";

/// The title rule new sessions follow on `machine`.
fn title_rule(machine: &Machine) -> Value {
    call(machine, "provider.list")["new_session_title_rule"].clone()
}

/// The "Session titles" block says `All machines`, `This machine` once the machine has its own
/// rule, and "Use all machines' value" brings all machines' back; emptying the machine's own
/// says, in its toast, that it follows all machines' rule.
#[gpui_kit::test]
fn the_session_titles_block_says_whose_rule_it_is_and_goes_back(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    share(&pc, json!({"new_session_title_rule": TITLE_RULE}));
    eventually("pc follows the rule", || title_rule(&pc) == TITLE_RULE);
    let (shell, cx) = window(&pc, cx);
    cx.simulate_resize(size(px(1280.), px(3000.)));
    settings(&shell, "general", cx);
    click(&shell, "settings-tabs-agents", cx);
    let mark = "shared-title-rule-mark-tag";

    until(&shell, cx, "the block follows all machines", |cx| {
        label(cx, mark).as_deref() == Some(ALL)
    });
    assert!(!present(cx, "shared-title-rule-reset"));

    pc.user
        .call(
            "provider.set_new_session_title_rule",
            json!({"title_rule": "Name the screen first"}),
        )
        .unwrap();
    until(&shell, cx, "the block is this machine's", |cx| {
        label(cx, mark).as_deref() == Some(THIS)
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, "shared-title-rule-reset").as_deref(),
        Some(USE_ALL)
    );
    cx.update(|window, cx| window.click("shared-title-rule-reset".to_owned(), cx));
    until(&shell, cx, "the block follows all machines again", |cx| {
        label(cx, mark).as_deref() == Some(ALL)
    });
    eventually("pc follows all machines' rule again", || {
        title_rule(&pc) == TITLE_RULE
    });

    // Its own again, then emptied in its dialog: the toast names all machines' rule.
    pc.user
        .call(
            "provider.set_new_session_title_rule",
            json!({"title_rule": "Name the screen first"}),
        )
        .unwrap();
    until(&shell, cx, "the block is this machine's again", |cx| {
        label(cx, mark).as_deref() == Some(THIS)
    });
    let section = shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .settings_page()
            .unwrap()
            .read(cx)
            .title_rule()
            .clone()
    });
    section.update_in(cx, |s, window, cx| s.edit(window, cx));
    settle(&shell, cx);
    section.update_in(cx, |s, window, cx| s.type_text("", window, cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("global-title-rule-save".to_owned(), cx));
    until(&shell, cx, "the block follows all machines", |cx| {
        label(cx, mark).as_deref() == Some(ALL)
    });
}

#[gpui_kit::test]
fn all_machines_shares_the_title_rule_typed_in_new_sessions(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    cx.simulate_resize(size(px(1280.), px(3000.)));
    shell.update(cx, |s, _| s.sign_with(signing(&pc)));
    all_machines(&shell, cx);
    assert!(
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .settings_page()
                .unwrap()
                .read(cx)
                .all_settings()
                .read(cx)
                .title_rule_field()
                .is_some()
        }),
        "the field is made with the section"
    );

    type_in(&shell, "all-title-rule-box", TITLE_RULE, cx);
    click(&shell, "all-new-sessions-save", cx);

    eventually("the server follows the rule", || {
        title_rule(&server) == TITLE_RULE
    });
    assert_eq!(title_rule(&pc), TITLE_RULE);
}

/// A user whose agents are Codex's, on the fake `codex`, its account's windows used at `five_hour`
/// and `weekly` percent, with the project `app`.
fn codex_runner(five_hour: u64, weekly: u64) -> User {
    let user = User::with_fake_codex().with_env("FLOTTILLE_TEST_OFFER_MS", "300");
    user.write_providers("[claude]\nenabled = false\n[codex]\nenabled = true\n");
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    codex_limits(&user, five_hour, weekly);
    user
}

/// The windows the next Codex session of `user` says.
fn codex_limits(user: &User, five_hour: u64, weekly: u64) {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let window = |used: u64, minutes: u64, ahead: u64| json!({"usedPercent": used, "windowDurationMins": minutes, "resetsAt": now + ahead});
    user.codex_script(json!({"limits": {"limitId": "codex",
        "primary": window(five_hour, 300, 3600),
        "secondary": window(weekly, 10_080, 5 * 86_400)}}));
}

/// A Codex session of `machine` that said hello.
fn codex_session(machine: &Machine) {
    machine
        .user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
}

/// Whether the bars of the first account of `provider` say so.
fn limits_say(cx: &mut VisualTestContext, provider: &str, five_hour: u64, weekly: u64) -> bool {
    let mut says = |at: u64, start: String| {
        let said = label(cx, &format!("account-limit-{provider}-Default-{at}"));
        said.is_some_and(|said| said.starts_with(&start))
    };
    says(0, format!("5-hour limit: {five_hour}% used, resets "))
        && says(1, format!("Weekly limit: {weekly}% used, resets "))
}

#[gpui_kit::test]
fn codexs_usage_windows_are_shown_as_claudes(cx: &mut TestAppContext) {
    let (_hub, pc, server) =
        pc_and_server_on(Machine::of(codex_runner(67, 11)), codex_runner(23, 4));
    for machine in [&pc, &server] {
        project(&machine.user, "app");
    }
    codex_session(&server);
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "agents", cx);
    until(&shell, cx, "the providers are listed", |cx| {
        present(cx, "provider-state-codex")
    });
    assert!(
        !present(cx, "account-limit-codex-Default-0"),
        "none said yet"
    );

    // On this machine, as soon as a session said them, with the page open.
    codex_session(&pc);
    let says = |five_hour: u64, weekly: u64| {
        move |cx: &mut VisualTestContext| limits_say(cx, "codex", five_hour, weekly)
    };
    until(&shell, cx, "pc's limits are shown", says(67, 11));
    settle(&shell, cx);

    // Its numbers move while it stays: the line fades to them, never jumps.
    codex_limits(&pc.user, 70, 12);
    codex_session(&pc);
    let faded = std::cell::Cell::new(false);
    let drawn = || gpui_design_system::seen::seen("account-limit-codex-Default-0-change");
    until(&shell, cx, "pc's new limits are shown", |cx| {
        faded.set(faded.get() || drawn().is_some_and(|t| 0. < t && t < 1.));
        says(70, 12)(cx) && drawn() == Some(1.)
    });
    assert!(faded.get(), "the line moved, not a jump");

    // On another one, its own, on the same row.
    choose(&shell, "server", cx);
    until(&shell, cx, "the server's limits are shown", says(23, 4));

    // A provider that gives none shows none.
    assert!(present(cx, "provider-state-claude"));
    assert!(!present(cx, "account-limit-claude-Default-0"));
}

/// A user on the fake `claude`, whose account's windows are used at `five_hour` and `weekly` (a
/// share of one) once a session said hello.
fn claude_runner(five_hour: f64, weekly: f64) -> User {
    let user = User::with_fake_claude().with_env("FLOTTILLE_TEST_OFFER_MS", "300");
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let window = |used: f64, ahead: u64| json!({"utilization": used, "resetsAt": now + ahead, "status": "allowed"});
    user.claude_script(json!({"turns": [{"when": "hello", "do": [
        {"rate_limit": {"status": "allowed", "unifiedWindows": {
            "five_hour": window(five_hour, 3600), "seven_day": window(weekly, 5 * 86_400)}}},
        {"say": "Hello"}]}]}));
    user
}

#[gpui_kit::test]
fn claudes_usage_windows_are_shown_as_codexs(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(claude_runner(0.67, 0.11)),
        claude_runner(0.23, 0.04),
    );
    for machine in [&pc, &server] {
        project(&machine.user, "app");
        machine
            .user
            .call("agent.run", json!({"project": "app", "message": "hello"}))
            .unwrap();
    }
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "agents", cx);
    let says = |five_hour: u64, weekly: u64| {
        move |cx: &mut VisualTestContext| limits_say(cx, "claude", five_hour, weekly)
    };

    until(&shell, cx, "pc's limits are shown", says(67, 11));

    // On another machine, its own, on the same row.
    choose(&shell, "server", cx);
    until(&shell, cx, "the server's limits are shown", says(23, 4));
}
