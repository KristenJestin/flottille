//! A project's settings as a page of ten subjects (#2709, `docs/reference/gpui.md`, "A subject of the
//! settings"): what each holds, a value of the project's own told from one that follows every
//! project's, and its file changed by hand meanwhile. On GPUI's test platform in front of a real
//! daemon in temporary folders. No window opens on a screen.

use crate::common::User;
use crate::window_any_machine::{click, present, settle, toasts, until};

use std::sync::Arc;

use flottille_window::Shell;
use flottille_window::project_settings::{ProjectSettingsPage, Reveal};
use flottille_window::settings::frame::SettingsAsPage;
use flottille_window::shell::Selection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// A user whose project `atlas` has two repositories, `api` on GitHub and `lib` on no forge.
fn user() -> User {
    let user = User::with_fake_providers();
    user.provider_script(
        "claude",
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"]}),
    );
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let atlas = user.path("work/atlas");
    for name in ["api", "lib"] {
        let folder = atlas.join(name);
        user.git_init(&folder);
        std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
        user.git(&folder, &["add", "README.md"]);
        user.git(&folder, &["commit", "--quiet", "-m", "start"]);
        user.git(&folder, &["branch", "develop"]);
    }
    user.call("project.add", json!({"folder": atlas, "name": "atlas"}))
        .unwrap();
    user
}

/// The same, `api` declared on GitHub.
fn on_github() -> User {
    let user = user();
    let api = user.path("work/atlas/api");
    user.git(
        &api,
        &["remote", "add", "origin", "git@github.com:acme/api.git"],
    );
    user.call(
        "project.set_settings",
        json!({"name": "atlas", "repositories": [{"path": "api",
            "forge": {"kind": "github", "repository": "acme/api"}}]}),
    )
    .unwrap();
    user
}

/// A window on the settings of `atlas`, a page, at `subject`.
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
    cx.simulate_resize(size(px(1440.), px(3200.)));
    until(&shell, cx, "the daemon is read", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).read())
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::ProjectSettings("atlas".into()), window, cx)
    });
    until(&shell, cx, "the settings are read", |cx| {
        page(&shell, cx).read_with(cx, |page, cx| page.has_read(cx))
    });
    click(&shell, &format!("project-settings-subject-{subject}"), cx);
    (shell, cx)
}

fn page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<ProjectSettingsPage> {
    shell
        .read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
        .expect("a project's settings are open")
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

fn settings(user: &User) -> Value {
    user.call("project.settings", json!({"name": "atlas"}))
        .unwrap()
}

fn rings(user: &User, kind: &str) -> Value {
    user.call("notifications.settings", json!({})).unwrap()["projects"]["atlas"][kind].clone()
}

fn choose(shell: &Entity<Shell>, select: &str, key: &str, cx: &mut VisualTestContext) {
    click(shell, select, cx);
    click(shell, &format!("{select}-{key}"), cx);
}

const FOLLOWS: &str = "As everywhere";

#[gpui_kit::test]
fn the_settings_of_a_project_are_a_page_of_ten_subjects(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "overview", cx);

    assert_eq!(label(cx, "project-settings-whose"), "atlas");
    for subject in [
        "overview",
        "repositories",
        "tickets",
        "works",
        "told",
        "workspaces",
        "runs",
        "ends",
        "vault",
        "memory",
    ] {
        click(&shell, &format!("project-settings-subject-{subject}"), cx);
        assert!(present(cx, "project-settings-body"), "{subject}");
        assert!(!label(cx, "project-settings-subject-title").is_empty());
    }

    // Each is a place: back to the one before.
    cx.simulate_keystrokes("alt-left");
    settle(&shell, cx);
    assert_eq!(label(cx, "project-settings-subject-title"), "Vault");
    click(&shell, "project-settings-projects", cx);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Settings)
    );
    cx.simulate_keystrokes("alt-left");
    settle(&shell, cx);
    assert_eq!(label(cx, "project-settings-subject-title"), "Vault");
}

#[gpui_kit::test]
fn a_value_of_its_own_is_told_from_one_that_follows_and_can_follow_again(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "overview", cx);
    until(&shell, cx, "what rings is read", |cx| {
        label(cx, "notify-project-report-own") == FOLLOWS
    });

    // Chosen as it is everywhere, it is the project's own: it follows no more.
    click(&shell, "notify-project-report-centre", cx);
    until(&shell, cx, "it is its own", |_| {
        rings(&user, "report") == "centre"
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, "notify-project-report-own"),
        "Only here, everywhere: Ring"
    );
    click(&shell, "notify-project-report-follow", cx);
    until(&shell, cx, "it follows again", |cx| {
        rings(&user, "report").is_null() && label(cx, "notify-project-report-own") == FOLLOWS
    });

    // The others are drawn the same way: what is learned, the reviews, the model, the titles.
    click(&shell, "project-settings-subject-memory", cx);
    assert_eq!(label(cx, "project-memory-own"), FOLLOWS);
    click(&shell, "project-memory-on", cx);
    until(&shell, cx, "the memory is off here", |cx| {
        label(cx, "project-memory-own") == "Only here, everywhere: On"
    });
    assert_eq!(label(cx, "project-settings-subject-memory-off"), "Off");
    click(&shell, "project-memory-follow", cx);
    until(&shell, cx, "the memory follows again", |cx| {
        label(cx, "project-memory-own") == FOLLOWS
    });

    user.call(
        "project.set_settings",
        json!({"name": "atlas", "provider": "claude", "model": "fake-large"}),
    )
    .unwrap();
    click(&shell, "project-settings-subject-works", cx);
    until(&shell, cx, "the model is its own", |cx| {
        label(cx, "project-model-own").starts_with("Only here")
    });
    click(&shell, "project-model-follow", cx);
    until(&shell, cx, "the model follows again", |cx| {
        settings(&user)["model"].is_null() && label(cx, "project-model-own") == FOLLOWS
    });

    user.call(
        "project.set_conventions",
        json!({"name": "atlas", "title_rule": "Name the screen first"}),
    )
    .unwrap();
    click(&shell, "project-settings-subject-told", cx);
    until(&shell, cx, "the titles are its own", |cx| {
        label(cx, "project-titles-own").starts_with("Only here")
            && label(cx, "project-titles-text") == "Name the screen first"
    });
    click(&shell, "project-titles-follow", cx);
    until(&shell, cx, "the titles follow again", |cx| {
        settings(&user)["title_rule"].is_null() && label(cx, "project-titles-own") == FOLLOWS
    });
}

#[gpui_kit::test]
fn a_review_turned_off_here_follows_again(cx: &mut TestAppContext) {
    let user = user();
    user.call("extension.set", json!({"name": "review", "enabled": true}))
        .unwrap();
    let (shell, cx) = window(&user, "ends", cx);
    until(&shell, cx, "the reviews are known", |cx| {
        label(cx, "project-review-own") == FOLLOWS
    });

    click(&shell, "project-review-switch", cx);
    until(&shell, cx, "the reviews are off here", |cx| {
        label(cx, "project-review-own") == "Only here, everywhere: On"
    });
    click(&shell, "project-review-follow", cx);
    until(&shell, cx, "the reviews follow again", |cx| {
        label(cx, "project-review-own") == FOLLOWS
    });

    // A check is taken here alone, and given back: the project then has nothing of its own.
    click(&shell, "project-review-check-security-switch", cx);
    until(&shell, cx, "security is checked here", |cx| {
        label(cx, "project-review-check-security-own") == "Only here, everywhere: Off"
    });
    click(&shell, "project-review-check-security-follow", cx);
    until(&shell, cx, "security follows again", |cx| {
        label(cx, "project-review-check-security-own") == FOLLOWS
    });
    let text = std::fs::read_to_string(user.project_file("atlas")).unwrap();
    assert!(!text.contains("passes"), "{text}");
}

#[gpui_kit::test]
fn the_file_changed_by_hand_meanwhile_is_what_the_page_shows(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "ends", cx);
    assert_eq!(label(cx, "project-reviewers-hint"), "Nobody");
    // A dialog open meanwhile keeps what is typed in it.
    click(&shell, "project-pull-title-edit", cx);
    let open = page(&shell, cx);
    cx.update(|window, cx| {
        open.read(cx)
            .typed_field()
            .unwrap()
            .clone()
            .update(cx, |field, cx| field.set_value("half a title", window, cx))
    });

    let file = user.project_file("atlas");
    let text = std::fs::read_to_string(&file).unwrap();
    let edited = text.replace("branch_prefix = \"atlas\"", "branch_prefix = \"by-hand\"");
    assert_ne!(edited, text);
    std::fs::write(
        &file,
        format!("{edited}\n[pull_requests]\nreviewers = [\"alice\"]\n"),
    )
    .unwrap();

    // The daemon says it was edited, as soon as it looks at the projects again.
    user.call("project.list", json!({})).unwrap();

    until(&shell, cx, "the reviewers are shown", |cx| {
        label(cx, "project-reviewers-hint") == "alice"
    });
    assert_eq!(
        open.read_with(cx, |page, cx| page.typed_text(cx)),
        "half a title"
    );
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    click(&shell, "project-settings-subject-workspaces", cx);
    assert_eq!(
        label(cx, "project-prefix-hint"),
        "A new one: by-hand/fix-export"
    );
}

#[gpui_kit::test]
fn a_repository_is_set_from_its_card(cx: &mut TestAppContext) {
    let user = on_github();
    let (shell, cx) = window(&user, "repositories", cx);
    until(&shell, cx, "the repositories are listed", |cx| {
        label(cx, "repository-forge-api-hint") == "GitHub · acme/api"
    });

    choose(&shell, "repository-base-choice-lib", "branch-develop", cx);
    until(&shell, cx, "a session starts from develop", |_| {
        settings(&user)["repositories"][1]["base"] == json!(["develop"])
    });
    settle(&shell, cx);
    click(&shell, "repository-after-choice-api", cx);
    click(&shell, "repository-after-choice-api-option-lib", cx);
    until(&shell, cx, "api waits for lib", |_| {
        settings(&user)["repositories"][0]["depends_on"] == json!(["lib"])
    });
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);

    // Waiting for each other is refused, in a sentence.
    click(&shell, "repository-after-choice-lib", cx);
    click(&shell, "repository-after-choice-lib-option-api", cx);
    assert_eq!(toasts(&shell, cx), ["Repository lib was not saved"]);
    assert_eq!(settings(&user)["repositories"][1]["depends_on"], json!([]));
    // What was not touched stays.
    assert_eq!(
        settings(&user)["repositories"][0]["forge"]["repository"],
        "acme/api"
    );
}

#[gpui_kit::test]
fn the_repository_its_tickets_come_from_is_shown(cx: &mut TestAppContext) {
    let user = on_github();
    let (shell, cx) = window(&user, "tickets", cx);
    assert!(!present(cx, "tracker-repository-choice"));

    click(&shell, "tracker-choice-github", cx);
    until(&shell, cx, "the tickets are on GitHub", |_| {
        settings(&user)["tracker"] == json!({"kind": "github", "repository": "api"})
    });
    settle(&shell, cx);
    assert_eq!(label(cx, "tracker-repository-name"), "Which repository");
    assert!(present(cx, "tracker-repository-choice"));

    click(&shell, "tracker-choice-none", cx);
    until(&shell, cx, "the tickets are nowhere", |_| {
        settings(&user)["tracker"].is_null()
    });

    // Jira needs to be told where it is first.
    click(&shell, "tracker-choice-jira", cx);
    until(&shell, cx, "Jira is asked where it is", |cx| {
        present(cx, "tracker-site")
    });
    assert!(settings(&user)["tracker"].is_null());
}

#[gpui_kit::test]
fn the_branch_of_a_merged_pull_request_is_deleted_in_the_repositories_that_ask_it(
    cx: &mut TestAppContext,
) {
    let user = on_github();
    let (shell, cx) = window(&user, "ends", cx);
    let asked = |at: usize| settings(&user)["repositories"][at]["delete_branch_on_merge"].clone();
    assert_eq!((asked(0), asked(1)), (json!(false), json!(false)));

    click(&shell, "delete-branch-on-merge-api", cx);
    until(&shell, cx, "it is deleted in api", |_| asked(0) == true);
    assert_eq!(asked(1), false);
    assert_eq!(
        settings(&user)["repositories"][0]["forge"]["repository"],
        "acme/api"
    );
}

#[gpui_kit::test]
fn what_only_the_file_could_say_is_under_more(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "works", cx);
    assert!(!present(cx, "project-children-choice"));
    click(&shell, "project-works-more", cx);
    choose(&shell, "project-children-choice", "10", cx);
    until(&shell, cx, "ten at most", |_| {
        settings(&user)["max_children"] == 10
    });

    click(&shell, "project-settings-subject-workspaces", cx);
    click(&shell, "project-workspaces-more", cx);
    choose(&shell, "project-limit-choice", "600", cx);
    until(&shell, cx, "ten minutes", |_| {
        settings(&user)["run_time_limit"] == 600
    });

    let types = |text: &str, cx: &mut VisualTestContext| {
        let open = page(&shell, cx);
        let text = text.to_owned();
        cx.update(|window, cx| {
            let text_field = open.read(cx).typed_area().cloned();
            if let Some(field) = text_field {
                field.update(cx, |field, cx| field.set_value(&text, window, cx));
            }
        });
        settle(&shell, cx);
    };
    click(&shell, "project-settings-subject-runs", cx);
    click(&shell, "project-runs-more", cx);
    click(&shell, "project-never-edit", cx);
    types("git push && rm", cx);
    click(&shell, "project-typed-save", cx);
    assert!(present(cx, "project-typed-save"), "refused, it stays open");
    assert_eq!(settings(&user)["never"], json!([]));
    types("git push\nrm -rf", cx);
    click(&shell, "project-typed-save", cx);
    until(&shell, cx, "they are never run", |cx| {
        settings(&user)["never"] == json!([["git", "push"], ["rm", "-rf"]])
            && label(cx, "project-never-text") == "git push\nrm -rf"
    });
}

#[gpui_kit::test]
fn a_link_to_a_setting_of_a_project_opens_its_line(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "overview", cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_project_settings_at("atlas", Reveal::Tracker, window, cx)
    });
    settle(&shell, cx);
    assert_eq!(label(cx, "project-settings-subject-title"), "Tickets");

    // Found by the name it had before.
    click(&shell, "project-settings-search", cx);
    cx.simulate_input("reviewers");
    settle(&shell, cx);
    assert!(present(
        cx,
        "project-settings-hit-ends-Asks these people to look"
    ));
}

#[gpui_kit::test]
fn a_project_hidden_from_its_settings_is_shown_again_there(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "overview", cx);
    click(&shell, "project-hidden", cx);
    until(&shell, cx, "it is hidden", |cx| {
        shell.read_with(cx, |s, _| s.is_hidden("atlas"))
    });
    settle(&shell, cx);
    assert!(present(cx, "project-hidden"), "the page stays");
    click(&shell, "project-hidden", cx);
    until(&shell, cx, "it is shown", |cx| {
        !shell.read_with(cx, |s, _| s.is_hidden("atlas"))
    });
}
