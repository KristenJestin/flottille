//! The web search's key in the window (#1807, `docs/vault.md`, "Feature keys"): Settings,
//! Features, Web has a masked "Brave Search key" with its state under it; Save sends it and
//! empties the field; Settings, Vault lists it read-only in "Feature keys", whose link opens the
//! web's page. On GPUI's test platform in front of a real daemon, with the in-memory keyring and
//! temporary XDG folders. No window opens on a screen.

use crate::common;
use crate::window_page_made_again::holding;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::User;
use flottille_core::store::Store;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::settings::{SettingsPage, web_sentence};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

const KEY: &str = "brave-key-never-shown-0001";

fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn web_key(user: &User) -> Value {
    user.call("key.list", json!({})).unwrap()["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|key| key["feature"] == "web:brave")
        .cloned()
        .unwrap()
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    window_on(user, Arc::new(user.connector()), cx)
}

fn window_on<'a>(
    user: &User,
    connect: Connect,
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

/// Waits for what the daemon answers. The clock stands still meanwhile: what unfolds with the
/// answer has no height until [`settle`], so it is looked at after, never waited for here.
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
    for _ in 0..90 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn has(id: &str, cx: &mut VisualTestContext) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).is_some_and(|found| found.visible()))
}

fn label(id: &str, cx: &mut VisualTestContext) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SettingsPage> {
    cx.update(|window, cx| window.click("settings", cx));
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .unwrap()
}

/// Settings, Features, Web: its page open.
fn web_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SettingsPage> {
    let page = settings(shell, cx);
    cx.update(|window, cx| window.click("settings-subject-connections", cx));
    until(shell, cx, "the web's line is drawn", |cx| {
        cx.update(|window, _| window.try_find("web-searches").is_some())
    });
    settle(cx);
    page
}

/// A user whose key Brave refused the last time a search used it.
fn refused() -> User {
    let user = user();
    user.call("key.set", json!({"feature": "web:brave", "secret": KEY}))
        .unwrap();
    user.run(&["daemon", "stop"]);
    let mut kept = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
    let mut refused = kept
        .feature_keys()
        .unwrap()
        .into_iter()
        .find(|key| key.feature == "web:brave")
        .unwrap();
    refused.refused = true;
    kept.put_feature_key(&refused).unwrap();
    drop(kept);
    assert_eq!(web_key(&user)["state"], "refused");
    user
}

#[gpui_kit::test]
fn a_key_brave_refused_is_said_under_the_field(cx: &mut TestAppContext) {
    let user = refused();
    let (shell, cx) = window(&user, cx);
    let page = web_page(&shell, cx);
    until(&shell, cx, "the refusal is listed", |cx| {
        page.read_with(cx, |page, cx| page.web_key_state(cx) == "refused")
    });
    settle(cx);
    assert!(has("web-key-refused", cx), "the refusal is said");
    assert_eq!(
        label("web-key-refused", cx).as_deref(),
        Some("Key: Refused by Brave")
    );
}

/// The daemon lists the keys after the page was drawn (#2544): the refusal unfolds under the
/// field, where a list that came before is simply there.
#[gpui_kit::test]
fn a_refusal_listed_once_the_page_is_drawn_unfolds_under_the_field(cx: &mut TestAppContext) {
    let user = refused();
    let (connect, held) = holding(&user, "key.list");
    held.store(true, Ordering::SeqCst);
    let (shell, cx) = window_on(&user, connect, cx);
    let page = web_page(&shell, cx);
    assert!(!has("web-key-refused", cx), "the keys are not listed yet");

    held.store(false, Ordering::SeqCst);
    until(&shell, cx, "the refusal is listed", |cx| {
        page.read_with(cx, |page, cx| page.web_key_state(cx) == "refused")
    });
    assert!(!has("web-key-refused", cx), "it unfolds from nothing");
    settle(cx);
    assert!(has("web-key-refused", cx), "the refusal is said");
    assert_eq!(
        label("web-key-refused", cx).as_deref(),
        Some("Key: Refused by Brave")
    );
}

#[gpui_kit::test]
fn the_vault_lists_the_web_search_s_key_and_opens_its_setting(cx: &mut TestAppContext) {
    let user = user();
    user.call("key.set", json!({"feature": "web:brave", "secret": KEY}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    let page = settings(&shell, cx);
    cx.update(|window, cx| window.click("settings-subject-vault", cx));
    let section = page.read_with(cx, |page, _| page.vault().clone());
    until(&shell, cx, "the keys are read", |cx| {
        section.read_with(cx, |s, _| s.keys().is_some_and(|keys| !keys.is_empty()))
    });
    settle(cx);
    cx.update(|window, cx| window.click("vault-keys", cx));
    settle(cx);
    assert_eq!(
        label("vault-key-web:brave", cx).as_deref(),
        Some("The web search")
    );
    assert_eq!(
        label("vault-key-web:brave-line", cx).as_deref(),
        Some("Set")
    );

    cx.update(|window, cx| window.click("vault-key-open-web:brave", cx));
    until(&shell, cx, "the web's page is open", |cx| {
        has("web-searches", cx)
    });
}
