//! The vault in the window's Settings (#382), on GPUI's test platform in front of a real daemon
//! whose keyring is the daemon's memory (`User::new`): an entry added, replaced and removed, its
//! secret typed in a masked field, cleared once sent and never shown again. No window opens on a
//! screen, and the user's own keyring is never reached.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::vault::VaultSection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable as _, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// The secret typed in the dialog, which the window never shows again.
const SECRET: &str = "w1ndow-v4ult-secret";

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(1600.)));
    (shell, cx)
}

/// Runs the window until `check` holds: takes what the links sent, then draws what changed.
fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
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

/// Lets every motion end.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..90 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn click(id: &str, cx: &mut VisualTestContext) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
}

fn shown(id: &str, cx: &mut VisualTestContext) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).is_some_and(|found| found.visible()))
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

/// Opens Settings on its Vault tab, once the daemon listed the entries.
fn open_vault(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<VaultSection> {
    click("settings", cx);
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(cx);
    click("settings-tabs-vault", cx);
    let section = shell
        .read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .settings_page()
                .map(|page| page.read(cx).vault().clone())
        })
        .unwrap();
    until(shell, cx, "the entries are read", |cx| {
        section.read_with(cx, |s, _| s.entries().is_some())
    });
    settle(cx);
    section
}

fn type_in(
    section: &Entity<VaultSection>,
    field: fn(&VaultSection) -> Option<&Entity<gpui_kit::base::input::InputState>>,
    text: &str,
    cx: &mut VisualTestContext,
) {
    let field = section.read_with(cx, |s, _| field(s).unwrap().clone());
    let text = text.to_owned();
    cx.update(|window, cx| field.update(cx, |f, cx| f.set_value(text, window, cx)));
}

fn listed(user: &User) -> Value {
    user.call("vault.list", json!({})).unwrap()["entries"].clone()
}

#[gpui_kit::test]
fn the_vault_page_adds_replaces_and_removes_an_entry_and_never_shows_its_secret(
    cx: &mut TestAppContext,
) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    assert!(shown("no-vault", cx), "an empty vault says what to add");

    // Added: the dialog's secret field is masked, and empty once the secret is sent.
    click("add-vault-entry", cx);
    settle(cx);
    assert!(section.read_with(cx, |s, _| s.is_open()));
    assert!(
        section.read_with(cx, |s, cx| s
            .secret_field()
            .unwrap()
            .read(cx)
            .presentation()
            .is_masked()),
        "the secret is typed in a masked field"
    );
    type_in(&section, VaultSection::name_field, "jira", cx);
    type_in(&section, VaultSection::secret_field, SECRET, cx);
    type_in(
        &section,
        VaultSection::description_field,
        "Logs time on Jira",
        cx,
    );
    click("save-vault-entry", cx);
    assert_eq!(
        section.read_with(cx, |s, cx| s
            .secret_field()
            .unwrap()
            .read(cx)
            .value()
            .to_string()),
        "",
        "the field lets go of the secret as soon as it is sent"
    );
    until(&shell, cx, "the entry is listed", |cx| {
        section.read_with(cx, |s, _| s.entries().is_some_and(|e| e.len() == 1))
    });
    assert_eq!(listed(&user)[0]["description"], "Logs time on Jira");
    until(&shell, cx, "the toast says it is added", |cx| {
        toasts(&shell, cx).contains(&"Entry jira added".to_owned())
    });
    assert!(toasts(&shell, cx).contains(&"Entry jira added".to_owned()));
    // The row unfolds into the list, and the empty line folds away.
    cx.executor().advance_clock(Duration::from_millis(60));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    let partway = cx.update(|window, _| window.find("vault-item-jira").bounds().size.height);
    settle(cx);
    let whole = cx.update(|window, _| window.find("vault-item-jira").bounds().size.height);
    assert!(
        partway < whole,
        "the row unfolds: {partway:?} then {whole:?}"
    );
    assert!(!shown("no-vault", cx));
    assert!(
        !section.read_with(cx, |s, _| s.is_open()),
        "the dialog closed"
    );

    // Replaced from its row: the metadata is there, the secret is not.
    click("vault-jira", cx);
    settle(cx);
    assert!(section.read_with(cx, |s, _| s.is_open()));
    assert_eq!(
        section.read_with(cx, |s, cx| s
            .secret_field()
            .unwrap()
            .read(cx)
            .value()
            .to_string()),
        "",
        "a secret is never shown again"
    );
    assert_eq!(
        section.read_with(cx, |s, cx| s
            .description_field()
            .unwrap()
            .read(cx)
            .value()
            .to_string()),
        "Logs time on Jira"
    );
    // Left without a secret it keeps the one it has, and changes the metadata.
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry is saved", |cx| {
        toasts(&shell, cx).contains(&"Entry jira saved".to_owned())
    });
    settle(cx);
    click("vault-jira", cx);
    until(
        &shell,
        cx,
        "the entry just saved is read, and opens",
        |cx| section.read_with(cx, |s, _| s.is_open()),
    );
    settle(cx);
    type_in(
        &section,
        VaultSection::secret_field,
        &format!("{SECRET}-2"),
        cx,
    );
    type_in(&section, VaultSection::description_field, "Logs time", cx);
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry is saved with a secret", |cx| {
        listed(&user)[0]["description"] == "Logs time" && !section.read_with(cx, |s, _| s.is_open())
    });
    settle(cx);

    // Removed through its "⋯" and a confirmation.
    click("vault-more-jira", cx);
    settle(cx);
    click("remove-vault-jira", cx);
    settle(cx);
    assert!(section.read_with(cx, |s, _| s.is_confirming()));
    assert_eq!(listed(&user).as_array().unwrap().len(), 1, "asked first");
    click("vault-removal-action", cx);
    until(&shell, cx, "the entry is gone", |cx| {
        section.read_with(cx, |s, _| s.entries().is_some_and(<[_]>::is_empty))
    });
    assert_eq!(listed(&user), json!([]));
    until(&shell, cx, "the toast says it is removed", |cx| {
        toasts(&shell, cx).contains(&"Entry jira removed".to_owned())
    });
    assert!(toasts(&shell, cx).contains(&"Entry jira removed".to_owned()));
    // The row folds away before it is gone.
    assert!(shown("vault-item-jira", cx), "still folding");
    settle(cx);
    assert!(!shown("vault-item-jira", cx));
    assert!(shown("no-vault", cx));
    // GPUI Fast may ask for one frame after the last draw, to check what it kept under the pointer:
    // none follows it.
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing is redrawn at rest"
    );
}

fn label_of(id: &str, cx: &mut VisualTestContext) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

#[gpui_kit::test]
fn the_vault_creates_with_new_entry_and_saves_with_add(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    open_vault(&shell, cx);

    assert_eq!(
        label_of("add-vault-entry", cx).as_deref(),
        Some("New entry")
    );
    assert_eq!(
        label_of("vault-sentence", cx).as_deref(),
        Some(
            "Secrets agents use through Flottille's tools, without seeing them in Ask and Auto. \
             In Full, a command they run can read them. Your keyring keeps them."
        )
    );
    assert_eq!(
        label_of("vault-usage", cx).as_deref(),
        Some(
            "An agent names an entry; Flottille puts the secret where it goes. A connection \
             picks its own here."
        )
    );

    click("add-vault-entry", cx);
    settle(cx);
    assert_eq!(
        label_of("vault-name-field-hint", cx).as_deref(),
        Some("How agents ask for it.")
    );
    assert_eq!(
        label_of("vault-project-field-label", cx).as_deref(),
        Some("Seen by agents of")
    );
    assert_eq!(
        label_of("save-vault-entry", cx).as_deref(),
        Some("Add"),
        "the dialog's title says it is new: its button only says Add"
    );
}

#[gpui_kit::test]
fn the_edit_form_says_it_keeps_the_secret_left_empty(cx: &mut TestAppContext) {
    let user = User::new();
    user.call(
        "vault.set",
        json!({"name": "jira", "secret": SECRET, "description": "Logs time on Jira"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    assert_eq!(
        section.read_with(cx, |s, _| s.entries().map(<[_]>::len)),
        Some(1)
    );

    // A new entry: no error before a Save attempt, then the error, which typing clears.
    click("add-vault-entry", cx);
    settle(cx);
    assert_eq!(
        section.read_with(cx, |s, _| s.form_title()).as_deref(),
        Some("New entry")
    );
    assert_eq!(
        section.read_with(cx, |s, _| s.form_error().map(str::to_owned)),
        None
    );
    click("save-vault-entry", cx);
    assert_eq!(
        section
            .read_with(cx, |s, _| s.form_error().map(str::to_owned))
            .as_deref(),
        Some("An entry needs a name and a secret.")
    );
    settle(cx);
    assert!(
        shown("vault-error", cx),
        "the error unfolds after the attempt"
    );
    // Closed with nothing sent, never a new entry.
    assert_eq!(listed(&user).as_array().unwrap().len(), 1);

    // An existing entry: its title, its hint, a Save button, and no error for an empty secret.
    cx.update(|window, cx| section.update(cx, |s, cx| s.close(window, cx)));
    settle(cx);
    click("vault-jira", cx);
    settle(cx);
    assert_eq!(
        section.read_with(cx, |s, _| s.form_title()).as_deref(),
        Some("Edit jira")
    );
    assert_eq!(
        label_of("vault-secret-field-hint", cx).as_deref(),
        Some("Leave empty to keep the current secret")
    );
    assert_eq!(label_of("save-vault-entry", cx).as_deref(), Some("Save"));
    assert_eq!(
        section.read_with(cx, |s, _| s.form_error().map(str::to_owned)),
        None
    );
    type_in(&section, VaultSection::description_field, "Logs time", cx);
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry is saved", |cx| {
        toasts(&shell, cx).contains(&"Entry jira saved".to_owned())
    });
    assert_eq!(listed(&user)[0]["description"], "Logs time");
    assert!(
        !section.read_with(cx, |s, _| s.is_open()),
        "the dialog closed without a secret asked"
    );
}

#[gpui_kit::test]
fn a_prefilled_form_says_why_it_was_asked(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    let asked = flottille_window::vault::VaultEntry {
        name: "tracker-token".into(),
        description: Some("Reads the tracker".into()),
        ..Default::default()
    };
    section.update_in(cx, |section, window, cx| {
        section.add_prefilled(&asked, Some("to read the tickets".into()), window, cx)
    });
    settle(cx);
    assert_eq!(
        label_of("vault-description-field-hint", cx).as_deref(),
        Some("Why the agent asks: to read the tickets")
    );
    assert_eq!(
        label_of("save-vault-entry", cx).as_deref(),
        Some("Add"),
        "a prefilled entry is a new one"
    );
    // Opened again without a reason, the form says none.
    section.update_in(cx, |section, window, cx| section.add(window, cx));
    settle(cx);
    assert!(!shown("vault-description-field-hint", cx));
}

#[gpui_kit::test]
fn a_refused_save_keeps_the_secret_typed(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    click("add-vault-entry", cx);
    settle(cx);
    // A name the daemon refuses: the refusal comes after the secret was typed.
    type_in(&section, VaultSection::name_field, "not a name", cx);
    type_in(&section, VaultSection::secret_field, SECRET, cx);
    type_in(&section, VaultSection::username_field, "me@example.com", cx);
    click("save-vault-entry", cx);
    until(&shell, cx, "the save is refused", |cx| {
        section.read_with(cx, |s, _| s.form_error().is_some())
    });
    settle(cx);
    assert!(shown("vault-error", cx), "the refusal is said in the form");
    let value = |field: fn(&VaultSection) -> Option<&Entity<gpui_kit::base::input::InputState>>,
                 cx: &mut VisualTestContext| {
        section.read_with(cx, |s, cx| field(s).unwrap().read(cx).value().to_string())
    };
    // Every field as typed, the secret included: nothing to type again.
    assert_eq!(value(VaultSection::secret_field, cx), SECRET);
    assert_eq!(value(VaultSection::name_field, cx), "not a name");
    assert_eq!(value(VaultSection::username_field, cx), "me@example.com");
    assert_eq!(listed(&user), json!([]), "nothing is stored");

    // A field changed: the refusal folds away, moving, and the secret typed saves as it is.
    type_in(&section, VaultSection::name_field, "shop-login", cx);
    // Typed as the user does, in the username's field.
    let username = section.read_with(cx, |s, _| s.username_field().unwrap().clone());
    cx.update(|window, cx| {
        let focus = username.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
    cx.simulate_input(".org");
    assert_eq!(
        value(VaultSection::username_field, cx),
        "me@example.com.org"
    );
    assert_eq!(
        section.read_with(cx, |s, _| s.form_error().map(str::to_owned)),
        None
    );
    cx.executor().advance_clock(Duration::from_millis(60));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    assert!(
        shown("vault-error", cx),
        "the refusal leaves without moving"
    );
    settle(cx);
    assert!(!shown("vault-error", cx));
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry is listed", |cx| {
        section.read_with(cx, |s, _| s.entries().is_some_and(|e| e.len() == 1))
    });
    assert_eq!(listed(&user)[0]["name"], "shop-login");
    assert!(
        !section.read_with(cx, |s, _| s.is_open()),
        "the dialog closed"
    );
    assert_eq!(
        value(VaultSection::secret_field, cx),
        "",
        "the field lets go of the secret once it is saved"
    );
}

/// What every place that opens the form for an entry that exists must show and do: its title
/// says Edit, its secret field is empty with the hint, and Save with the secret left empty saves
/// the metadata (`vault.set` without a secret, which the daemon answers by keeping the one the
/// keyring holds, #961) and shows no error.
fn assert_keeps_the_secret_left_empty(
    shell: &Entity<Shell>,
    section: &Entity<VaultSection>,
    user: &User,
    cx: &mut VisualTestContext,
) {
    settle(cx);
    assert_eq!(
        section.read_with(cx, |s, _| s.form_title()).as_deref(),
        Some("Edit jira"),
        "the form says it edits the entry"
    );
    assert_eq!(
        label_of("vault-secret-field-hint", cx).as_deref(),
        Some("Leave empty to keep the current secret")
    );
    assert_eq!(label_of("save-vault-entry", cx).as_deref(), Some("Save"));
    assert_eq!(
        section.read_with(cx, |s, cx| s
            .secret_field()
            .unwrap()
            .read(cx)
            .value()
            .to_string()),
        "",
        "a secret is never shown"
    );
    type_in(section, VaultSection::description_field, "Logs time", cx);
    click("save-vault-entry", cx);
    assert_eq!(
        section.read_with(cx, |s, _| s.form_error().map(str::to_owned)),
        None,
        "an empty secret on an entry that exists is no error"
    );
    until(shell, cx, "the entry is saved", |cx| {
        toasts(shell, cx).contains(&"Entry jira saved".to_owned())
    });
    let entries = listed(user);
    assert_eq!(entries.as_array().unwrap().len(), 1);
    assert_eq!(entries[0]["description"], "Logs time");
    assert!(!section.read_with(cx, |s, _| s.is_open()));
}

fn jira(user: &User) {
    user.call(
        "vault.set",
        json!({"name": "jira", "secret": SECRET, "description": "Logs time on Jira"}),
    )
    .unwrap();
}

#[gpui_kit::test]
fn an_agents_request_for_an_entry_that_exists_edits_it_and_keeps_its_secret(
    cx: &mut TestAppContext,
) {
    let user = User::new();
    jira(&user);
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    // The card's "New entry", the entry made since the agent asked.
    let asked = flottille_window::vault::VaultEntry {
        name: "jira".into(),
        description: Some("Logs time on Jira".into()),
        ..Default::default()
    };
    shell.update_in(cx, |shell, window, cx| {
        shell.add_asked_vault_entry(asked, "to log time".into(), None, None, window, cx)
    });
    assert_keeps_the_secret_left_empty(&shell, &section, &user, cx);
}

#[gpui_kit::test]
fn a_new_entry_form_prefilled_with_an_entry_that_exists_edits_it_and_keeps_its_secret(
    cx: &mut TestAppContext,
) {
    let user = User::new();
    jira(&user);
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    // A project's Tracker or Vault tab prefills what it knows, a name included.
    let known = flottille_window::vault::VaultEntry {
        name: "jira".into(),
        description: Some("Logs time on Jira".into()),
        ..Default::default()
    };
    shell.update_in(cx, |shell, window, cx| {
        shell.add_vault_entry(&known, None, window, cx)
    });
    assert_keeps_the_secret_left_empty(&shell, &section, &user, cx);
}

#[gpui_kit::test]
fn a_connection_request_s_new_entry_for_an_entry_that_exists_edits_it_and_keeps_its_secret(
    cx: &mut TestAppContext,
) {
    let user = User::new();
    jira(&user);
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    // "New entry…" on a request that names an entry made since it was written.
    shell.update_in(cx, |shell, window, cx| {
        shell.add_vault_entry_for_request(7, None, "jira", None, window, cx)
    });
    assert_keeps_the_secret_left_empty(&shell, &section, &user, cx);
}

#[gpui_kit::test]
fn an_agents_proposed_edit_keeps_the_secret_left_empty(cx: &mut TestAppContext) {
    let user = User::new();
    jira(&user);
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    let proposed = flottille_window::vault::VaultEntry {
        name: "jira".into(),
        description: Some("Logs time on Jira".into()),
        ..Default::default()
    };
    shell.update_in(cx, |shell, window, cx| {
        shell.edit_proposed_vault_entry(proposed, "to log time".into(), None, window, cx)
    });
    assert_keeps_the_secret_left_empty(&shell, &section, &user, cx);
}

#[gpui_kit::test]
fn the_settings_row_keeps_the_secret_left_empty(cx: &mut TestAppContext) {
    let user = User::new();
    jira(&user);
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    click("vault-jira", cx);
    assert_keeps_the_secret_left_empty(&shell, &section, &user, cx);
}

#[gpui_kit::test]
fn a_new_entry_still_needs_its_secret_after_a_save_attempt_only(cx: &mut TestAppContext) {
    let user = User::new();
    jira(&user);
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    // A name the vault does not hold: a new entry, whichever place opened it.
    let asked = flottille_window::vault::VaultEntry {
        name: "tracker-token".into(),
        ..Default::default()
    };
    shell.update_in(cx, |shell, window, cx| {
        shell.add_asked_vault_entry(asked, "to read".into(), None, None, window, cx)
    });
    settle(cx);
    assert_eq!(
        section.read_with(cx, |s, _| s.form_title()).as_deref(),
        Some("New entry")
    );
    assert_eq!(label_of("save-vault-entry", cx).as_deref(), Some("Add"));
    assert_eq!(
        section.read_with(cx, |s, _| s.form_error().map(str::to_owned)),
        None
    );
    click("save-vault-entry", cx);
    assert_eq!(
        section
            .read_with(cx, |s, _| s.form_error().map(str::to_owned))
            .as_deref(),
        Some("An entry needs a name and a secret.")
    );
    assert_eq!(listed(&user).as_array().unwrap().len(), 1);
}

/// The project `name`, a throwaway repository.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// The height of `id` some way into its motion, then at rest.
fn partway_then_whole(id: &str, cx: &mut VisualTestContext) -> (f32, f32) {
    let height = |cx: &mut VisualTestContext| {
        let id = id.to_owned();
        cx.update(|window, _| f32::from(window.find(id).bounds().size.height))
    };
    cx.executor().advance_clock(Duration::from_millis(48));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let partway = height(cx);
    settle(cx);
    (partway, height(cx))
}

/// The connection `name` declared on the fake MCP server, never reviewed: a use an entry may be
/// bound to.
fn connection(user: &User, name: &str) {
    let fake =
        std::path::Path::new(env!("CARGO_BIN_EXE_flottille")).with_file_name("flottille-fake-mcp");
    assert!(fake.exists(), "`cargo build -p flottille-fake-mcp` first");
    let script = user.path(&format!("{name}-script.json"));
    std::fs::write(
        &script,
        json!({"server": {"name": name, "version": "1.0.0"}, "tools": []}).to_string(),
    )
    .unwrap();
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    user.call(
        "connection.add",
        json!({"name": name, "about": format!("The {name} of the tests."),
            "command": [fake, "--script", script]}),
    )
    .unwrap();
}

#[gpui_kit::test]
fn the_dialog_adds_and_removes_a_use(cx: &mut TestAppContext) {
    let user = User::new();
    project(&user, "app");
    connection(&user, "notes");
    user.call(
        "vault.set",
        json!({"name": "tracker", "secret": SECRET, "for": "connection:jira_api"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    assert_eq!(
        label_of("vault-tracker-line", cx).as_deref(),
        Some("For the connection jira_api alone"),
    );

    // Its form lists its use, and adds one: the row unfolds, and one line says what it widens.
    click("vault-tracker", cx);
    settle(cx);
    assert_eq!(
        label_of("vault-use-connection:jira_api", cx).as_deref(),
        Some("Jira api")
    );
    assert!(!shown("vault-widens", cx), "nothing added yet");
    click("vault-use-add", cx);
    // The connections are read apart from the vault's entries.
    until(&shell, cx, "the connection is offered", |cx| {
        shown("vault-use-add-connection:notes", cx)
    });
    settle(cx);
    assert!(
        !shown("vault-use-add-connection:jira_api", cx),
        "a use the entry has is not offered again"
    );
    click("vault-use-add-connection:notes", cx);
    let (partway, whole) = partway_then_whole("vault-use-item-connection:notes", cx);
    assert!(partway < whole, "the use unfolds: {partway} then {whole}");
    assert_eq!(
        label_of("vault-widens", cx).as_deref(),
        Some(flottille_window::vault::WIDENS)
    );
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry is saved", |cx| {
        toasts(&shell, cx).contains(&"Entry tracker saved".to_owned())
    });
    let entry = listed(&user)[0].clone();
    assert_eq!(
        entry["uses"],
        json!(["connection:jira_api", "connection:notes"]),
        "{entry}"
    );
    until(&shell, cx, "the row says both uses", |cx| {
        label_of("vault-tracker-line", cx).as_deref()
            == Some("For the connection jira_api and the connection notes alone")
    });
    settle(cx);

    // One removed: its row folds away, and the entry keeps the other.
    click("vault-tracker", cx);
    until(
        &shell,
        cx,
        "the entry just saved is read, and opens",
        |cx| section.read_with(cx, |s, _| s.is_open()),
    );
    settle(cx);
    click("vault-use-remove-connection:jira_api", cx);
    cx.executor().advance_clock(Duration::from_millis(48));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert!(
        shown("vault-use-item-connection:jira_api", cx),
        "still folding away"
    );
    settle(cx);
    assert!(!shown("vault-use-item-connection:jira_api", cx));
    assert!(section.read_with(cx, |s, _| s.is_open()));
    click("save-vault-entry", cx);
    until(&shell, cx, "the use is removed", |cx| {
        !section.read_with(cx, |s, _| s.is_open())
    });
    assert_eq!(listed(&user)[0]["uses"], json!(["connection:notes"]));
}

#[gpui_kit::test]
fn the_user_unbinds_an_entry_from_its_dialog_without_typing_its_secret_again(
    cx: &mut TestAppContext,
) {
    let user = User::new();
    project(&user, "app");
    user.call(
        "vault.set",
        json!({"name": "tracker", "secret": SECRET,
            "for": ["connection:notes", "connection:jira_api"]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    click("vault-tracker", cx);
    settle(cx);
    assert!(!shown("vault-uses-none", cx), "it has uses");
    // Removing the last row unbinds it: no button removes them all.
    click("vault-use-remove-connection:notes", cx);
    settle(cx);
    click("vault-use-remove-connection:jira_api", cx);
    settle(cx);
    assert!(!shown("vault-use-item-connection:notes", cx));
    assert!(!shown("vault-use-item-connection:jira_api", cx));
    assert_eq!(
        label_of("vault-uses-none", cx).as_deref(),
        Some("Not used yet")
    );
    // The secret's field is left empty: the one the keyring holds is kept.
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry is unbound", |cx| {
        !section.read_with(cx, |s, _| s.is_open())
    });
    let entry = listed(&user)[0].clone();
    assert_eq!(entry["uses"], json!([]), "{entry}");
}

#[gpui_kit::test]
fn an_entry_s_use_is_a_row_with_its_name_its_line_and_a_remove_button(cx: &mut TestAppContext) {
    let user = User::new();
    project(&user, "app");
    connection(&user, "agent_browser");
    user.call(
        "vault.set",
        json!({"name": "shop", "secret": SECRET, "for": "connection:agent_browser"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    click("vault-shop", cx);
    settle(cx);
    // The name the user knows, what it does with the entry, and a Remove named by its tooltip.
    until(&shell, cx, "the servers are listed", |cx| {
        label_of("vault-use-connection:agent_browser", cx).as_deref() == Some("Agent browser")
    });
    settle(cx);
    assert_eq!(
        label_of("vault-use-connection:agent_browser-line", cx).as_deref(),
        Some("Signs in with it")
    );
    assert_eq!(
        label_of("vault-use-remove-connection:agent_browser", cx).as_deref(),
        Some("Remove")
    );
    assert!(!shown("vault-uses-none", cx), "it has a use");

    // Removed: the row folds away, and the field says it is used by nothing.
    click("vault-use-remove-connection:agent_browser", cx);
    cx.executor().advance_clock(Duration::from_millis(48));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert!(
        shown("vault-use-item-connection:agent_browser", cx),
        "still folding away"
    );
    settle(cx);
    assert!(!shown("vault-use-item-connection:agent_browser", cx));
    assert_eq!(
        label_of("vault-uses-none", cx).as_deref(),
        Some("Not used yet")
    );
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry is unbound", |cx| {
        !section.read_with(cx, |s, _| s.is_open())
    });
    assert_eq!(listed(&user)[0]["uses"], json!([]));
}

#[gpui_kit::test]
fn an_entry_with_no_use_says_not_used_yet_and_offers_add_a_use(cx: &mut TestAppContext) {
    let user = User::new();
    project(&user, "app");
    connection(&user, "notes");
    user.call("vault.set", json!({"name": "shop", "secret": SECRET}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    open_vault(&shell, cx);
    click("vault-shop", cx);
    settle(cx);
    assert_eq!(
        label_of("vault-uses-none", cx).as_deref(),
        Some("Not used yet")
    );
    assert_eq!(label_of("vault-use-add", cx).as_deref(), Some("Add a use"));
    // Under the rows, at the field's left.
    let left = |id: &str, cx: &mut VisualTestContext| {
        let id = id.to_owned();
        cx.update(|window, _| f32::from(window.find(id).bounds().origin.x))
    };
    assert_eq!(left("vault-use-add", cx), left("vault-uses-none", cx));
    assert!(!shown("vault-binding-remove", cx), "no Remove all uses");
}

#[gpui_kit::test]
fn the_dialog_adds_and_removes_a_url_each_checked(cx: &mut TestAppContext) {
    const DEV: &str = "https://sso.example.com/realms/acme-dev/";
    const STAGING: &str = "https://sso.example.com/realms/acme-staging/";
    let user = User::new();
    // A login's entry: a URL of plain http to another machine is refused, as for one URL.
    user.call(
        "vault.set",
        json!({"name": "sso", "secret": SECRET, "url": DEV, "for": "connection:browser"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    click("vault-sso", cx);
    settle(cx);
    assert!(!shown("vault-url-widens", cx), "nothing added yet");

    // Added: its row unfolds, and one line says where else the secret may go.
    click("vault-url-add", cx);
    cx.executor().advance_clock(Duration::from_millis(48));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let partway = cx.update(|window, _| window.find("vault-url-item-1").bounds().size.height);
    settle(cx);
    let whole = cx.update(|window, _| window.find("vault-url-item-1").bounds().size.height);
    assert!(
        partway < whole,
        "the URL unfolds: {partway:?} then {whole:?}"
    );
    let field = section.read_with(cx, |s, _| s.more_url_fields()[0].clone());
    let plain = "http://sso.example.com/realms/acme-staging/";
    cx.update(|window, cx| field.update(cx, |f, cx| f.set_value(plain, window, cx)));
    settle(cx);
    assert_eq!(
        label_of("vault-url-widens", cx).as_deref(),
        Some(flottille_window::vault::URL_WIDENS)
    );
    // Each checked: the refusal names it, and the form keeps it as typed.
    click("save-vault-entry", cx);
    until(&shell, cx, "the save is refused", |cx| {
        section.read_with(cx, |s, _| s.form_error().is_some())
    });
    let said = section.read_with(cx, |s, _| s.form_error().unwrap().to_owned());
    assert!(said.contains("in clear"), "{said}");
    assert_eq!(listed(&user)[0]["urls"], json!([DEV]), "nothing saved");
    cx.update(|window, cx| field.update(cx, |f, cx| f.set_value(STAGING, window, cx)));
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry is saved", |cx| {
        !section.read_with(cx, |s, _| s.is_open())
    });
    assert_eq!(listed(&user)[0]["urls"], json!([DEV, STAGING]));
    // Its row shows the first, and how many more.
    until(&shell, cx, "the row says one more", |cx| {
        label_of("vault-sso-line", cx).is_some_and(|line| line.ends_with(&format!("{DEV} +1")))
    });
    settle(cx);

    // Removed: its row folds away, and the entry keeps the first. Just saved, it opens once the
    // list is read again.
    click("vault-sso", cx);
    until(&shell, cx, "the form opens", |cx| {
        section.read_with(cx, |s, _| s.is_open())
    });
    settle(cx);
    let key = section.read_with(cx, |s, _| s.more_url_fields().len());
    assert_eq!(key, 1);
    let item = cx.update(|window, _| {
        window
            .try_find("vault-url-remove-1")
            .map(|_| "1")
            .unwrap_or("0")
    });
    click(&format!("vault-url-remove-{item}"), cx);
    cx.executor().advance_clock(Duration::from_millis(48));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert!(
        shown(&format!("vault-url-item-{item}"), cx),
        "still folding away"
    );
    settle(cx);
    assert!(!shown(&format!("vault-url-item-{item}"), cx));
    click("save-vault-entry", cx);
    until(&shell, cx, "the URL is removed", |cx| {
        !section.read_with(cx, |s, _| s.is_open())
    });
    assert_eq!(listed(&user)[0]["urls"], json!([DEV]));
}

/// An entry whose two URLs are those of a dev and a staging realm, its dialog open.
fn two_urls<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    Entity<VaultSection>,
    &'a mut VisualTestContext,
) {
    user.call(
        "vault.set",
        json!({"name": "sso", "secret": SECRET,
            "url": ["https://sso.example.com/dev/", "https://sso.example.com/staging/"]}),
    )
    .unwrap();
    let (shell, cx) = window(user, cx);
    let section = open_vault(&shell, cx);
    click("vault-sso", cx);
    settle(cx);
    (shell, section, cx)
}

fn bounds_of(id: &str, cx: &mut VisualTestContext) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let id = id.to_owned();
    cx.update(|window, _| window.find(id).bounds())
}

#[gpui_kit::test]
fn the_url_inputs_have_one_width_a_gap_and_each_its_remove(cx: &mut TestAppContext) {
    let user = User::new();
    let (_, _, cx) = two_urls(&user, cx);
    let (first, second) = (bounds_of("vault-url", cx), bounds_of("vault-url-1", cx));
    assert_eq!(first.size.width, second.size.width, "{first:?} {second:?}");
    assert_eq!(first.origin.x, second.origin.x);
    let gap = f32::from(second.origin.y - (first.origin.y + first.size.height));
    assert!(gap >= 8., "the inputs touch: a gap of {gap}");
    // Each has its Remove, the first included, named by its tooltip.
    for key in ["0", "1"] {
        assert_eq!(
            label_of(&format!("vault-url-remove-{key}"), cx).as_deref(),
            Some("Remove")
        );
    }
    assert_eq!(
        label_of("vault-url-first", cx).as_deref(),
        Some("Shown first")
    );
    // New URL is at the field's left, under the inputs.
    let add = bounds_of("vault-url-add", cx);
    assert_eq!(add.origin.x, first.origin.x);
    assert!(add.origin.y > second.origin.y);
}

#[gpui_kit::test]
fn a_single_url_has_no_remove(cx: &mut TestAppContext) {
    let user = User::new();
    user.call(
        "vault.set",
        json!({"name": "sso", "secret": SECRET, "url": "https://sso.example.com/dev/"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_vault(&shell, cx);
    click("vault-sso", cx);
    settle(cx);
    assert!(!shown("vault-url-remove-0", cx));
    assert!(!shown("vault-url-first", cx), "nothing to tell apart");
    // A second unfolds: both get their Remove, and the first keeps the width of the second.
    click("vault-url-add", cx);
    settle(cx);
    assert!(shown("vault-url-remove-0", cx));
    assert!(shown("vault-url-remove-1", cx));
    assert_eq!(
        bounds_of("vault-url", cx).size.width,
        bounds_of("vault-url-1", cx).size.width
    );
}

#[gpui_kit::test]
fn the_first_url_removed_folds_away_and_the_next_is_first(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, section, cx) = two_urls(&user, cx);
    click("vault-url-remove-0", cx);
    cx.executor().advance_clock(Duration::from_millis(48));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert!(shown("vault-url-item-0", cx), "still folding away");
    settle(cx);
    assert!(!shown("vault-url-item-0", cx));
    let first = section.read_with(cx, |s, cx| {
        s.url_field().unwrap().read(cx).value().to_string()
    });
    assert_eq!(first, "https://sso.example.com/staging/");
    assert!(
        !shown("vault-url-remove-1", cx),
        "one left: nothing to remove"
    );
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry is saved", |cx| {
        !section.read_with(cx, |s, _| s.is_open())
    });
    assert_eq!(
        listed(&user)[0]["urls"],
        json!(["https://sso.example.com/staging/"])
    );
}

/// A frame some way into a motion.
fn partway(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(48));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn shown_first_folds_away_with_the_first_url_removed(cx: &mut TestAppContext) {
    let user = User::new();
    let (_, _, cx) = two_urls(&user, cx);
    assert!(shown("vault-url-first", cx));
    click("vault-url-remove-0", cx);
    partway(cx);
    // Still drawn in its row, which folds it away with itself (the row clips it as it closes).
    let (line, row) = cx.update(|window, _| {
        (
            window
                .try_find("vault-url-first-0")
                .map(|found| found.bounds()),
            window.find("vault-url-item-0").bounds(),
        )
    });
    let line = line.expect("the line folds away with its row");
    assert!(line.origin.y >= row.origin.y, "{line:?} in {row:?}");
    settle(cx);
    assert!(!shown("vault-url-first-0", cx));
    assert!(
        !shown("vault-url-first", cx),
        "one URL left: nothing to mark"
    );
}

#[gpui_kit::test]
fn shown_first_moves_to_the_url_made_first(cx: &mut TestAppContext) {
    let user = User::new();
    let (_, _, cx) = two_urls(&user, cx);
    click("vault-url-make-first-1", cx);
    partway(cx);
    assert!(
        shown("vault-url-first-0", cx),
        "the line folds out of the row that was first"
    );
    settle(cx);
    assert!(!shown("vault-url-first-0", cx));
    assert_eq!(
        label_of("vault-url-first", cx).as_deref(),
        Some("Shown first")
    );
    let line = bounds_of("vault-url-first", cx);
    let row = bounds_of("vault-url-item-1", cx);
    assert!(
        row.contains(&line.origin),
        "under the URL made first: {line:?} in {row:?}"
    );
}

#[gpui_kit::test]
fn make_first_moves_a_url_to_the_top(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, section, cx) = two_urls(&user, cx);
    assert!(!shown("vault-url-make-first-0", cx), "it is first");
    assert_eq!(
        label_of("vault-url-make-first-1", cx).as_deref(),
        Some("Make first")
    );
    click("vault-url-make-first-1", cx);
    settle(cx);
    assert!(
        bounds_of("vault-url-item-1", cx).origin.y < bounds_of("vault-url-item-0", cx).origin.y
    );
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry is saved", |cx| {
        !section.read_with(cx, |s, _| s.is_open())
    });
    assert_eq!(
        listed(&user)[0]["urls"],
        json!([
            "https://sso.example.com/staging/",
            "https://sso.example.com/dev/"
        ])
    );
}

/// The top of `id` in the window, once drawn.
fn top_of(id: &str, cx: &mut VisualTestContext) -> f32 {
    let id = id.to_owned();
    cx.update(|window, _| f32::from(window.find(id).bounds().origin.y))
}

fn set_entry(user: &User, name: &str, group: Option<&str>, project: Option<&str>) {
    user.call(
        "vault.set",
        json!({"name": name, "secret": SECRET, "group": group, "project": project}),
    )
    .unwrap();
}

/// #1762: one fold per project the entries are seen by, every project's first, each the kit's
/// `Group` with its count; a click on its header folds its rows away.
#[gpui_kit::test]
fn the_vault_lists_its_entries_under_a_fold_per_project(cx: &mut TestAppContext) {
    let user = User::new();
    project(&user, "app");
    project(&user, "web");
    set_entry(&user, "web-login", None, Some("web"));
    set_entry(&user, "app-login", None, Some("app"));
    set_entry(&user, "app-admin", None, Some("app"));
    set_entry(&user, "tools-key", None, None);
    let (shell, cx) = window(&user, cx);
    open_vault(&shell, cx);

    assert_eq!(
        label_of("vault-fold-*-title", cx).as_deref(),
        Some("Every project")
    );
    assert_eq!(label_of("vault-fold-*-count", cx).as_deref(), Some("1"));
    assert_eq!(label_of("vault-fold-app-title", cx).as_deref(), Some("app"));
    assert_eq!(label_of("vault-fold-app-count", cx).as_deref(), Some("2"));
    assert_eq!(label_of("vault-fold-web-count", cx).as_deref(), Some("1"));
    // Every project's first, then each project, each entry under its own.
    let every = top_of("vault-fold-*", cx);
    let app = top_of("vault-fold-app", cx);
    let web = top_of("vault-fold-web", cx);
    assert!(every < top_of("vault-tools-key", cx));
    assert!(top_of("vault-tools-key", cx) < app);
    assert!(app < top_of("vault-app-admin", cx));
    assert!(top_of("vault-app-admin", cx) < top_of("vault-app-login", cx));
    assert!(top_of("vault-app-login", cx) < web);
    assert!(web < top_of("vault-web-login", cx));

    // Folded: its rows go, the others stay.
    click("vault-fold-app", cx);
    settle(cx);
    assert!(!shown("vault-app-login", cx), "the fold's rows went");
    assert!(shown("vault-tools-key", cx));
    assert!(shown("vault-web-login", cx));
    click("vault-fold-app", cx);
    settle(cx);
    assert!(shown("vault-app-login", cx), "unfolded again");
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );
}

/// #1762: within a project, the entries under their group's heading, the groups in alphabetical
/// order, the entries with none after them.
#[gpui_kit::test]
fn an_entry_with_a_group_is_listed_under_it_entries_with_none_last(cx: &mut TestAppContext) {
    let user = User::new();
    project(&user, "app");
    set_entry(&user, "a-plain", None, Some("app"));
    set_entry(
        &user,
        "acme-preview-admin",
        Some("Preview accounts"),
        Some("app"),
    );
    set_entry(&user, "acme-dev-sso", Some("Dev SSO"), Some("app"));
    set_entry(
        &user,
        "acme-preview-sales-1",
        Some("Preview accounts"),
        Some("app"),
    );
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);

    assert_eq!(
        label_of("vault-fold-app-group-dev sso-title", cx).as_deref(),
        Some("Dev SSO")
    );
    assert_eq!(
        label_of("vault-fold-app-group-preview accounts-count", cx).as_deref(),
        Some("2")
    );
    let dev = top_of("vault-fold-app-group-dev sso", cx);
    let preview = top_of("vault-fold-app-group-preview accounts", cx);
    assert!(dev < top_of("vault-acme-dev-sso", cx));
    assert!(top_of("vault-acme-dev-sso", cx) < preview);
    assert!(preview < top_of("vault-acme-preview-admin", cx));
    assert!(top_of("vault-acme-preview-admin", cx) < top_of("vault-acme-preview-sales-1", cx));
    assert!(
        top_of("vault-acme-preview-sales-1", cx) < top_of("vault-a-plain", cx),
        "an entry with no group is last, whatever its name"
    );

    // A group renamed is its entries edited: the entry moves under the new heading.
    section.update_in(cx, |s, window, cx| s.replace("acme-dev-sso", window, cx));
    settle(cx);
    type_in(&section, VaultSection::group_field, "Preview accounts", cx);
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry moves to its new group", |cx| {
        label_of("vault-fold-app-group-preview accounts-count", cx).as_deref() == Some("3")
    });
    settle(cx);
    assert!(
        !shown("vault-fold-app-group-dev sso", cx),
        "the empty group folded away"
    );
    let moved = listed(&user)
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "acme-dev-sso")
        .cloned()
        .unwrap();
    assert_eq!(moved["group"], "Preview accounts", "{moved}");
}

/// #1762: the dialog's Group field offers the groups that exist, a click on one fills it in.
#[gpui_kit::test]
fn the_dialog_suggests_the_existing_groups(cx: &mut TestAppContext) {
    let user = User::new();
    set_entry(&user, "acme-dev-sso", Some("Dev SSO"), None);
    set_entry(&user, "acme-preview-admin", Some("Preview accounts"), None);
    set_entry(&user, "tools-key", None, None);
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);

    click("add-vault-entry", cx);
    settle(cx);
    assert_eq!(
        label_of("vault-group-field-label", cx).as_deref(),
        Some("Group")
    );
    assert!(
        shown("vault-groups", cx),
        "the groups that exist are offered"
    );
    click("vault-groups", cx);
    settle(cx);
    assert!(shown("vault-groups-menu", cx));
    assert!(shown("vault-groups-item-Dev SSO", cx));
    click("vault-groups-item-Preview accounts", cx);
    settle(cx);
    assert!(
        !shown("vault-groups-menu", cx),
        "the menu closed with the pick"
    );
    let group = section.read_with(cx, |s, cx| {
        s.group_field().unwrap().read(cx).value().to_string()
    });
    assert_eq!(group, "Preview accounts");

    type_in(
        &section,
        VaultSection::name_field,
        "acme-preview-sales-1",
        cx,
    );
    type_in(&section, VaultSection::secret_field, SECRET, cx);
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry is added", |_| {
        listed(&user).as_array().unwrap().len() == 4
    });
    let added = listed(&user)
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "acme-preview-sales-1")
        .cloned()
        .unwrap();
    assert_eq!(added["group"], "Preview accounts", "{added}");
}

/// #1762: a vault with no group offers none to pick.
#[gpui_kit::test]
fn the_dialog_offers_no_group_while_none_exists(cx: &mut TestAppContext) {
    let user = User::new();
    set_entry(&user, "tools-key", None, None);
    let (shell, cx) = window(&user, cx);
    open_vault(&shell, cx);

    click("add-vault-entry", cx);
    settle(cx);
    assert!(label_of("vault-group-field-label", cx).is_some());
    assert!(!shown("vault-groups", cx));
}

/// #1762, review: the daemon orders and filters groups whatever their case, so the window too:
/// "Dev SSO" and "dev sso" are one fold, titled by the first spelling met, and one offer.
#[gpui_kit::test]
fn groups_that_differ_only_by_case_are_one_fold_and_one_offer(cx: &mut TestAppContext) {
    let user = User::new();
    project(&user, "app");
    set_entry(&user, "a-sso", Some("Dev SSO"), Some("app"));
    set_entry(&user, "b-admin", Some("dev sso"), Some("app"));
    let (shell, cx) = window(&user, cx);
    open_vault(&shell, cx);

    assert_eq!(
        label_of("vault-fold-app-group-dev sso-title", cx).as_deref(),
        Some("Dev SSO")
    );
    assert_eq!(
        label_of("vault-fold-app-group-dev sso-count", cx).as_deref(),
        Some("2")
    );
    assert!(!shown("vault-fold-app-group-Dev SSO", cx), "no second fold");

    click("add-vault-entry", cx);
    settle(cx);
    click("vault-groups", cx);
    settle(cx);
    assert!(shown("vault-groups-item-Dev SSO", cx));
    assert!(!shown("vault-groups-item-dev sso", cx), "offered once");
}

/// #1762, review: a project named `every` has a fold of its own, apart from every project's.
#[gpui_kit::test]
fn a_project_named_every_has_a_fold_of_its_own(cx: &mut TestAppContext) {
    let user = User::new();
    project(&user, "every");
    set_entry(&user, "every-login", None, Some("every"));
    set_entry(&user, "tools-key", None, None);
    let (shell, cx) = window(&user, cx);
    open_vault(&shell, cx);

    assert_eq!(
        label_of("vault-fold-every-title", cx).as_deref(),
        Some("every")
    );
    assert_eq!(label_of("vault-fold-every-count", cx).as_deref(), Some("1"));
    assert_eq!(
        label_of("vault-fold-*-title", cx).as_deref(),
        Some("Every project")
    );
    assert_eq!(label_of("vault-fold-*-count", cx).as_deref(), Some("1"));
    assert!(top_of("vault-fold-*", cx) < top_of("vault-tools-key", cx));
    assert!(top_of("vault-tools-key", cx) < top_of("vault-fold-every", cx));
    assert!(top_of("vault-fold-every", cx) < top_of("vault-every-login", cx));
}

/// The keyring's file, locked; `unlock` what its fake `Unlock` does: `"accepted"` plays the user
/// who unlocks it at the keyring's prompt, left out the user who dismisses it.
fn lock_the_keyring(user: &User, unlock: Option<&str>) {
    let unlock = unlock
        .map(|said| format!("unlock = \"{said}\"\n"))
        .unwrap_or_default();
    std::fs::write(
        user.path("config/flottille/keyring.toml"),
        format!("backend = \"memory\"\nlocked = true\n{unlock}"),
    )
    .unwrap();
}

/// A new entry typed in the dialog and saved.
fn add_shop_login(section: &Entity<VaultSection>, cx: &mut VisualTestContext) {
    click("add-vault-entry", cx);
    settle(cx);
    type_in(section, VaultSection::name_field, "shop-login", cx);
    type_in(section, VaultSection::secret_field, SECRET, cx);
    type_in(section, VaultSection::username_field, "me@example.com", cx);
    click("save-vault-entry", cx);
}

#[gpui_kit::test]
fn a_save_from_the_window_asks_the_keyring_to_unlock_and_goes_through_once_unlocked(
    cx: &mut TestAppContext,
) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    lock_the_keyring(&user, Some("accepted"));

    add_shop_login(&section, cx);
    until(&shell, cx, "the entry is saved", |cx| {
        toasts(&shell, cx).contains(&"Entry shop-login added".to_owned())
    });
    assert_eq!(listed(&user)[0]["name"], "shop-login");
    assert_eq!(
        section.read_with(cx, |s, _| s.form_error().map(str::to_owned)),
        None
    );
}

#[gpui_kit::test]
fn the_dialog_keeps_its_fields_after_the_refusal(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    // The user dismisses the keyring's prompt: it stays locked.
    lock_the_keyring(&user, None);

    add_shop_login(&section, cx);
    until(&shell, cx, "the save is refused", |cx| {
        section.read_with(cx, |s, _| s.form_error().is_some())
    });
    // Flottille's words, never the keyring's error.
    assert_eq!(
        section.read_with(cx, |s, _| s.form_error().map(str::to_owned)),
        Some(
            "your computer's password store is locked. To unlock it, ask the user to open \
             Flottille's window, go to Settings, then Vault, and save an entry there: saving \
             asks for the store's password. Then try again"
                .to_owned()
        )
    );
    let (partway, whole) = partway_then_whole("vault-error-block", cx);
    assert!(
        partway < whole,
        "the refusal unfolds: {partway} then {whole}"
    );
    let value = |field: fn(&VaultSection) -> Option<&Entity<gpui_kit::base::input::InputState>>,
                 cx: &mut VisualTestContext| {
        section.read_with(cx, |s, cx| field(s).unwrap().read(cx).value().to_string())
    };
    assert_eq!(value(VaultSection::name_field, cx), "shop-login");
    assert_eq!(value(VaultSection::secret_field, cx), SECRET);
    assert_eq!(value(VaultSection::username_field, cx), "me@example.com");
    assert_eq!(listed(&user), json!([]), "nothing is stored");

    // Unlocked in the user's session, the same Save goes through, nothing typed again.
    std::fs::write(
        user.path("config/flottille/keyring.toml"),
        "backend = \"memory\"\n",
    )
    .unwrap();
    click("save-vault-entry", cx);
    until(&shell, cx, "the entry is listed", |cx| {
        section.read_with(cx, |s, _| s.entries().is_some_and(|e| e.len() == 1))
    });
    assert_eq!(listed(&user)[0]["name"], "shop-login");
}

/// What New entry holds: whether it is open, its name, its secret and its refusal.
fn entry_held(
    section: &Entity<VaultSection>,
    cx: &mut VisualTestContext,
) -> (bool, String, String, Option<String>) {
    section.read_with(cx, |s, cx| {
        (
            s.is_open(),
            s.name_field().unwrap().read(cx).value().to_string(),
            s.secret_field().unwrap().read(cx).value().to_string(),
            s.form_error().map(str::to_owned),
        )
    })
}

/// Saves a new entry named `name`, then opens New entry again before the answer comes and writes
/// "shop-login" and [`SECRET`] in it.
fn entry_over_a_save(section: &Entity<VaultSection>, name: &str, cx: &mut VisualTestContext) {
    section.update_in(cx, |s, window, cx| s.add(window, cx));
    type_in(section, VaultSection::name_field, name, cx);
    type_in(section, VaultSection::secret_field, "an-earlier-secret", cx);
    // The window reads an answer only as it is polled.
    section.update_in(cx, |s, window, cx| {
        s.save(window, cx);
        assert!(s.is_open(), "the answer waits");
        s.close(window, cx);
        s.add(window, cx);
    });
    type_in(section, VaultSection::name_field, "shop-login", cx);
    type_in(section, VaultSection::secret_field, SECRET, cx);
}

#[gpui_kit::test]
fn a_late_save_does_not_close_a_vault_entry_opened_since(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    // One kept, one refused: its name is no name.
    for (name, said) in [
        ("tracker", "Entry tracker added"),
        ("not a name", "The entry not a name was not added"),
    ] {
        entry_over_a_save(&section, name, cx);
        until(&shell, cx, said, |cx| {
            toasts(&shell, cx).iter().any(|toast| toast == said)
        });
        let kept = (true, "shop-login".to_owned(), SECRET.to_owned(), None);
        assert_eq!(entry_held(&section, cx), kept, "{said}");
    }
}

#[gpui_kit::test]
fn a_secret_typed_never_comes_back_for_a_refusal_that_comes_later(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    entry_over_a_save(&section, "not a name", cx);
    // Sent too: the refusal of the first is not for this one, whose secret stays out of the field.
    section.update_in(cx, |s, window, cx| s.save(window, cx));
    until(&shell, cx, "both are answered", |cx| {
        let said = toasts(&shell, cx);
        [
            "The entry not a name was not added",
            "Entry shop-login added",
        ]
        .iter()
        .all(|toast| said.iter().any(|title| title == toast))
    });
    let (open, _, secret, error) = entry_held(&section, cx);
    assert_eq!((open, secret.as_str(), error), (false, "", None));
}

/// The entry `tracker`, given to two connections, its form open with the first use removed and
/// its save asked: the window reads the answer only as it is polled.
fn a_use_removed(section: &Entity<VaultSection>, cx: &mut VisualTestContext) {
    section.update_in(cx, |s, window, cx| s.replace("tracker", window, cx));
    settle(cx);
    click("vault-use-remove-connection:notes", cx);
    settle(cx);
    click("save-vault-entry", cx);
    assert!(
        section.read_with(cx, |s, _| s.is_open()),
        "the answer waits"
    );
}

#[gpui_kit::test]
fn a_use_removed_does_not_come_back_when_the_entry_is_opened_again_before_the_answer(
    cx: &mut TestAppContext,
) {
    let user = User::new();
    project(&user, "app");
    user.call(
        "vault.set",
        json!({"name": "tracker", "secret": SECRET,
            "for": ["connection:notes", "connection:jira_api"]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    a_use_removed(&section, cx);
    section.update_in(cx, |s, window, cx| {
        s.close(window, cx);
        s.replace("tracker", window, cx);
    });
    until(&shell, cx, "the entry is opened again", |cx| {
        let said = toasts(&shell, cx).contains(&"Entry tracker saved".to_owned());
        said && section.read_with(cx, |s, _| s.is_open())
    });
    settle(cx);
    assert!(!shown("vault-use-item-connection:notes", cx), "it is gone");
    assert!(shown("vault-use-item-connection:jira_api", cx));
    type_in(&section, VaultSection::description_field, "Logs time", cx);
    click("save-vault-entry", cx);
    until(&shell, cx, "the second save is kept", |cx| {
        let kept = listed(&user)[0]["description"] == "Logs time";
        kept && !section.read_with(cx, |s, _| s.is_open())
    });
    let uses = listed(&user)[0]["uses"].clone();
    assert!(!uses.to_string().contains("notes"), "{uses}");
    assert!(uses.to_string().contains("jira_api"), "{uses}");
}

#[gpui_kit::test]
fn nothing_typed_as_a_secret_while_a_save_waits_is_kept(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    // Kept, then refused: its name is no name.
    for (name, secret) in [("tracker", ""), ("not a name", SECRET)] {
        section.update_in(cx, |s, window, cx| s.add(window, cx));
        type_in(&section, VaultSection::name_field, name, cx);
        type_in(&section, VaultSection::secret_field, SECRET, cx);
        settle(cx);
        // The window reads an answer only as it is polled.
        click("save-vault-entry", cx);
        settle(cx);
        let field = section.read_with(cx, |s, _| s.secret_field().unwrap().clone());
        cx.update(|window, cx| {
            let focus = field.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        });
        cx.simulate_input("typed meanwhile");
        until(&shell, cx, "the save is answered", |cx| {
            section.read_with(cx, |s, _| !s.is_open() || s.form_error().is_some())
        });
        let kept = field.read_with(cx, |f, _| f.value().to_string());
        assert_eq!(kept, secret, "{name}");
    }
    // The secret is typed again as before.
    cx.simulate_input("x");
    let field = section.read_with(cx, |s, _| s.secret_field().unwrap().clone());
    let typed = field.read_with(cx, |f, _| f.value().to_string());
    assert!(typed.contains('x'), "the field takes what is typed again");
}

#[gpui_kit::test]
fn a_secret_is_gone_with_its_form_when_its_save_is_refused_later(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);
    section.update_in(cx, |s, window, cx| s.add(window, cx));
    type_in(&section, VaultSection::name_field, "not a name", cx);
    type_in(&section, VaultSection::secret_field, SECRET, cx);
    section.update_in(cx, |s, window, cx| {
        s.save(window, cx);
        s.close(window, cx);
    });
    let said = "The entry not a name was not added".to_owned();
    until(&shell, cx, "the refusal is said", |cx| {
        toasts(&shell, cx).contains(&said)
    });
    let (open, _, secret, error) = entry_held(&section, cx);
    assert_eq!((open, secret.as_str(), error), (false, "", None));
}
