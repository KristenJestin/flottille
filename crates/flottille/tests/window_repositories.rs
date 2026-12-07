//! The scenarios of a project's repositories in the window (#140, #167): the project's settings
//! list them and add, remove and detect them again; the new-workspace form takes some of them, each from
//! the base chosen for it; a workspace's place and the session's rail say where each repository
//! stands. On GPUI's test platform in front of a real daemon, with throwaway repositories (one
//! with no remote) and temporary XDG folders. No window opens on a screen.

use crate::common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::project::{PlaceBlock, ProjectPage};
use flottille_window::project_settings::ProjectSettingsPage;
use flottille_window::repositories::ProjectRepositories;
use flottille_window::session::SessionPage;
use flottille_window::shell::Selection;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable as _, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A project `trio` of three repositories with a commit each: `api`, pushed to a bare remote
/// and with a `develop` branch there and here; `web`, pushed too; `lib`, with no remote at all.
/// Its file names the three; `docs`, a fourth repository of the folder, is left out of it.
fn trio(user: &User) -> PathBuf {
    let folder = user.path("work/trio");
    for name in ["api", "web", "lib", "docs"] {
        let dir = folder.join(name);
        user.git_init(&dir);
        std::fs::write(dir.join("README.md"), format!("{name}\n")).unwrap();
        user.git(&dir, &["add", "."]);
        user.git(&dir, &["commit", "--quiet", "-m", "start"]);
        if name == "api" || name == "web" {
            let remote = user.path(&format!("remotes/{name}.git"));
            user.git(
                &user.path(""),
                &["init", "--quiet", "--bare", remote.to_str().unwrap()],
            );
            user.git(&dir, &["remote", "add", "origin", remote.to_str().unwrap()]);
            user.git(&dir, &["push", "--quiet", "origin", "main"]);
        }
    }
    let api = folder.join("api");
    user.git(&api, &["branch", "develop"]);
    user.git(&api, &["push", "--quiet", "origin", "develop"]);
    user.write_project_file(
        "trio",
        &format!(
            "# the trio, by hand\nfolder = \"{}\"\n\n[[repositories]]\npath = \"api\"\nbase = \
             [\"develop\", \"main\"]\n\n[[repositories]]\npath = \"web\"\n\n# no remote\n\
             [[repositories]]\npath = \"lib\"\n",
            folder.display()
        ),
    );
    folder
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn window<'a>(
    user: &User,
    connect: Connect,
    width: f32,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(width), px(1600.)));
    (shell, cx)
}

/// Runs the window until `check` holds, as real frames would.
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

/// Lets every motion end, then draws.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..90 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// How many frames the window still asks for: none at rest.
fn pending_frames(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| window.simulate_next_frame(cx))
}

fn page_of(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<ProjectPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).project_page().cloned())
        .expect("a project's page is open")
}

fn section_of(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<ProjectRepositories> {
    page_of(shell, cx).read_with(cx, |page, _| page.repositories().clone())
}

fn open_project(shell: &Entity<Shell>, project: &str, cx: &mut VisualTestContext) {
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project(project.into()), window, cx)
    });
    until(shell, cx, "the project's page is shown", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_page()
                .is_some_and(|page| page.read(cx).name() == project)
        })
    });
    settle(cx);
}

/// Opens the project's settings, tall enough for every section, and returns its repositories.
fn open_settings(
    shell: &Entity<Shell>,
    project: &str,
    cx: &mut VisualTestContext,
) -> Entity<ProjectRepositories> {
    cx.simulate_resize(size(px(1280.), px(2400.)));
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings(project.into()), window, cx)
    });
    let page = |cx: &mut VisualTestContext| -> Option<Entity<ProjectSettingsPage>> {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
    };
    until(shell, cx, "the settings are read", |cx| {
        page(cx).is_some_and(|page| page.read_with(cx, |page, cx| page.has_read(cx)))
    });
    settle(cx);
    let page = page(cx).unwrap();
    page.read_with(cx, |page, _| page.repositories().clone())
}

fn label_of(id: &str, cx: &mut VisualTestContext) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn has(id: &str, cx: &mut VisualTestContext) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).is_some_and(|found| found.visible()))
}

/// The window loses the focus and takes it back.
fn leave_and_come_back(cx: &mut VisualTestContext) {
    // A window the test platform opens has the focus once it is asked for.
    cx.update(|window, _| window.activate_window());
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
}

fn paths(section: &Entity<ProjectRepositories>, cx: &mut VisualTestContext) -> Vec<String> {
    section.read_with(cx, |section, _| {
        section
            .repositories()
            .map(|read| read.listed.iter().map(|r| r.path.clone()).collect())
            .unwrap_or_default()
    })
}

#[gpui_kit::test]
fn the_project_s_settings_list_its_repositories_and_add_remove_and_detect_them(
    cx: &mut TestAppContext,
) {
    let user = user();
    let folder = trio(&user);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let section = open_settings(&shell, "trio", cx);
    until(&shell, cx, "the repositories are read", |cx| {
        section.read_with(cx, |s, _| s.repositories().is_some())
    });
    settle(cx);

    assert_eq!(paths(&section, cx), ["api", "web", "lib"]);
    // Each value has its label: the base branch, the remote in short, the forge.
    assert_eq!(
        label_of("repository-base-api", cx).as_deref(),
        Some("develop, then main")
    );
    let remote = label_of("repository-remote-api", cx).unwrap();
    assert!(remote.starts_with("origin · "), "{remote}");
    assert_eq!(
        label_of("repository-forge-api", cx).as_deref(),
        Some("None")
    );
    assert_eq!(
        label_of("repository-remote-lib", cx).as_deref(),
        Some("local only")
    );
    // The labels say what the values are, in the words of the page.
    assert_eq!(
        label_of("repository-base-label-api", cx).as_deref(),
        Some("Starts from")
    );
    assert_eq!(
        label_of("repository-remote-label-api", cx).as_deref(),
        Some("Remote")
    );
    assert!(
        has("found-repository-docs", cx),
        "found, not in the project"
    );
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");

    // Add the one found: it joins the list, written in the file.
    cx.update(|window, cx| window.click("add-repository-docs", cx));
    until(&shell, cx, "docs is added", |cx| {
        paths(&section, cx).contains(&"docs".to_owned())
    });
    settle(cx);
    // The toast says what happens in the window's words: no worktree.
    until(&shell, cx, "a toast says it is added", |cx| {
        shell.read_with(cx, |s, cx| {
            s.toasts()
                .read(cx)
                .toasts()
                .find(|toast| toast.title().contains("added"))
                .is_some_and(|toast| {
                    toast.second_line().unwrap_or_default()
                        == "Each new workspace gets its own copy of it."
                })
        })
    });
    let said = shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .find(|toast| toast.title().contains("added"))
            .map(|toast| toast.second_line().unwrap_or_default().to_owned())
    });
    assert_eq!(
        said.as_deref(),
        Some("Each new workspace gets its own copy of it.")
    );
    assert!(has("repository-docs", cx));
    assert!(!has("found-repository-docs", cx), "it folded away");
    let text = std::fs::read_to_string(user.project_file("trio")).unwrap();
    assert!(text.starts_with("# the trio, by hand\n"), "{text}");
    assert!(text.contains("path = \"docs\""), "{text}");

    // Remove…, in the row's "⋯", asks first, and says the folder stays.
    cx.update(|window, cx| window.click("repository-more-lib", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-repository-lib", cx));
    settle(cx);
    let note = label_of("repository-removal-sentence", cx);
    assert!(
        note.as_deref()
            .is_some_and(|note| note.contains("repository itself is not touched")),
        "{note:?}"
    );
    assert!(
        !note.as_deref().unwrap_or_default().contains("worktree"),
        "the dialog says worktree: {note:?}"
    );
    assert!(paths(&section, cx).contains(&"lib".to_owned()));
    cx.update(|window, cx| window.click("repository-removal-action", cx));
    until(&shell, cx, "lib is forgotten", |cx| {
        !paths(&section, cx).contains(&"lib".to_owned())
    });
    settle(cx);
    until(&shell, cx, "a toast says it is removed", |cx| {
        shell.read_with(cx, |s, cx| {
            s.toasts()
                .read(cx)
                .toasts()
                .find(|toast| toast.title().contains("removed"))
                .is_some()
        })
    });
    let said = shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .find(|toast| toast.title().contains("removed"))
            .map(|toast| toast.second_line().unwrap_or_default().to_owned())
    });
    assert!(
        said.as_deref()
            .is_some_and(|said| !said.contains("worktree")),
        "{said:?}"
    );
    assert!(folder.join("lib/.git").is_dir(), "its folder is kept");
    assert!(has("found-repository-lib", cx), "found again in the folder");
    let text = std::fs::read_to_string(user.project_file("trio")).unwrap();
    assert!(!text.contains("path = \"lib\""), "{text}");

    // The window taking the focus back: a repository made since shows up.
    user.git_init(&folder.join("tools"));
    leave_and_come_back(cx);
    until(&shell, cx, "tools is found", |cx| {
        section.read_with(cx, |s, _| {
            s.repositories()
                .is_some_and(|r| r.new.contains(&"tools".to_owned()))
        })
    });
    settle(cx);
    assert!(has("found-repository-tools", cx));
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");
}

#[gpui_kit::test]
fn an_older_answer_never_replaces_a_newer_one_and_busy_waits_for_the_last_answer(
    cx: &mut TestAppContext,
) {
    let user = user();
    trio(&user);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "trio", cx);
    let section = section_of(&shell, cx);
    until(&shell, cx, "the repositories are read", |cx| {
        section.read_with(cx, |s, _| s.repositories().is_some())
    });
    settle(cx);
    let listed = |paths: &[&str]| {
        json!({"new": [], "repositories": paths.iter()
            .map(|path| json!({"path": path, "found": true, "remote": "origin",
                "base": ["main"], "branches": ["main"]}))
            .collect::<Vec<_>>()})
    };
    let first = section.read_with(cx, |s, _| s.last_request());
    // Add, while the answer to an earlier request is still on its way. The answers are given
    // here by hand, in the wrong order, before the window reads any of the real ones.
    section.update(cx, |s, cx| s.add("docs", cx));
    assert!(section.read_with(cx, |s, _| s.is_busy()));
    // A read asked for meanwhile (the file was edited) is not made: it would outdate the answer
    // of the user's request, a refusal included.
    section.update(cx, |s, cx| s.read(cx));
    assert_eq!(section.read_with(cx, |s, _| s.last_request()), first + 1);

    section.update_in(cx, |s, window, cx| {
        s.answered(first, Ok(listed(&["old"])), window, cx)
    });
    assert!(
        section.read_with(cx, |s, _| s.is_busy()),
        "an older answer does not end what the last request began"
    );
    assert_eq!(paths(&section, cx), ["api", "web", "lib"]);
    section.update_in(cx, |s, window, cx| {
        s.answered(first + 1, Ok(listed(&["new"])), window, cx)
    });
    assert!(!section.read_with(cx, |s, _| s.is_busy()));
    assert_eq!(paths(&section, cx), ["new"]);
    section.update_in(cx, |s, window, cx| {
        s.answered(first, Ok(listed(&["old"])), window, cx)
    });
    assert_eq!(paths(&section, cx), ["new"], "the older one came last");
}

#[gpui_kit::test]
fn a_project_edited_by_hand_shows_its_repositories_again_without_a_click(cx: &mut TestAppContext) {
    let user = user();
    let folder = trio(&user);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let section = open_settings(&shell, "trio", cx);
    until(&shell, cx, "the repositories are read", |cx| {
        section.read_with(cx, |s, _| s.repositories().is_some())
    });
    settle(cx);
    assert_eq!(paths(&section, cx), ["api", "web", "lib"]);

    // The file is the user's to edit: the daemon notices at its next request.
    let mut text = std::fs::read_to_string(user.project_file("trio")).unwrap();
    text.push_str("\n[[repositories]]\npath = \"docs\"\n");
    user.write_project_file("trio", &text);
    assert!(folder.join("docs/.git").is_dir());
    user.call("project.list", json!({})).unwrap();

    until(&shell, cx, "docs joins the list", |cx| {
        paths(&section, cx).contains(&"docs".to_owned())
    });
    settle(cx);
    assert!(has("repository-docs", cx));
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");
}

#[gpui_kit::test]
fn the_new_workspace_form_creates_a_workspace_with_two_of_three_repositories(
    cx: &mut TestAppContext,
) {
    let user = user();
    trio(&user);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "trio", cx);
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("trio").cloned())
        .unwrap();
    cx.update(|window, cx| window.click("new-workspace", cx));
    until(&shell, cx, "the rules are read", |cx| {
        form.read_with(cx, |f, _| {
            f.base_said("api").is_some_and(|s| s.contains("develop"))
        })
    });
    settle(cx);
    let placeholder = form.read_with(cx, |f, _| f.base_said("api").map(str::to_owned));
    assert_eq!(
        placeholder.as_deref(),
        Some("base: develop, else main"),
        "the default is the project's rule"
    );

    cx.simulate_input("login");
    cx.update(|window, cx| window.click("new-workspace-take-web", cx));
    settle(cx);
    assert!(!has("new-workspace-base-web", cx), "its base folds away");
    cx.update(|window, cx| window.click("new-workspace-base-api", cx));
    cx.simulate_input("main");
    cx.update(|window, cx| window.click("create-workspace", cx));
    until(&shell, cx, "the workspace is made", |cx| {
        !form.read_with(cx, |f, _| f.is_open() || f.creating().is_some())
    });

    let shown = user
        .call(
            "workspace.show",
            json!({"project": "trio", "name": "login"}),
        )
        .unwrap();
    let bases: Vec<String> = shown["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| format!("{} {}", r["path"].as_str().unwrap(), r["base"]["branch"]))
        .collect();
    assert_eq!(bases, ["api \"main\"", "lib \"main\""], "{shown}");
    assert_eq!(
        shown["repositories"][1]["base"]["note"],
        "no remote origin: started from the local main"
    );
}

#[gpui_kit::test]
fn a_workspace_s_place_and_the_rail_show_where_each_repository_stands(cx: &mut TestAppContext) {
    let user = user();
    trio(&user);
    user.call(
        "workspace.create",
        json!({"project": "trio", "name": "login", "repositories": ["api", "lib"]}),
    )
    .unwrap();
    eventually("the workspace is ready", || {
        user.call(
            "workspace.show",
            json!({"project": "trio", "name": "login"}),
        )
        .unwrap()["state"]
            == "ready"
    });
    let api = user.path("data/flottille/workspaces/trio/login/api");
    std::fs::write(api.join("a.rs"), "fn a() {}\n").unwrap();
    user.git(&api, &["add", "."]);
    user.git(&api, &["commit", "--quiet", "-m", "a"]);
    std::fs::write(api.join("draft.rs"), "draft\n").unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "trio", cx);
    let card = |cx: &mut VisualTestContext| -> Option<Entity<PlaceBlock>> {
        page_of(&shell, cx).read_with(cx, |page, cx| page.block(&Some("login".to_owned()), cx))
    };
    until(
        &shell,
        cx,
        "the place says where its repositories stand",
        |cx| card(cx).is_some_and(|card| card.read_with(cx, |c, _| !c.statuses().is_empty())),
    );
    settle(cx);

    // The place's faint line, in labelled values.
    let said = label_of("place-facts-login", cx).unwrap_or_default();
    assert!(
        said.contains("api: 1 commit ahead, 1 file changed"),
        "{said}"
    );
    assert!(
        said.contains("lib: clean, no remote origin: started from the local main"),
        "{said}"
    );
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");

    // The rail of a session in the workspace says the same.
    let lead = {
        let answer = user
            .call(
                "agent.start",
                json!({"project": "trio", "workspace": "login", "message": "hello"}),
            )
            .unwrap();
        answer["agent"]["id"].as_str().unwrap().to_owned()
    };
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    until(&shell, cx, "the rail reads the workspace", |cx| {
        shell
            .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
            .is_some_and(|page: Entity<SessionPage>| {
                page.read_with(cx, |page, cx| {
                    page.rail()
                        .read(cx)
                        .place()
                        .is_some_and(|place| !place.statuses.is_empty())
                })
            })
    });
    settle(cx);
    assert_eq!(
        label_of("rail-status-api", cx).as_deref(),
        Some("trio/login · 1 ahead of develop · 1 uncommitted")
    );
    assert_eq!(
        label_of("rail-status-lib", cx).as_deref(),
        Some(
            "trio/login · 0 ahead of main · clean · no remote origin: started from the local main"
        )
    );
}

/// The rail of a session in the workspace `login` of `trio` over its three repositories, once
/// it has read the forges.
fn rail_over_three<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    user.call(
        "workspace.create",
        json!({"project": "trio", "name": "login", "repositories": ["api", "web", "lib"]}),
    )
    .unwrap();
    eventually("the workspace is ready", || {
        user.call(
            "workspace.show",
            json!({"project": "trio", "name": "login"}),
        )
        .unwrap()["state"]
            == "ready"
    });
    let (shell, cx) = window(user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "trio", cx);
    let lead = user
        .call(
            "agent.start",
            json!({"project": "trio", "workspace": "login", "message": "hello"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    until(&shell, cx, "the rail reads the forges", |cx| {
        shell
            .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
            .is_some_and(|page: Entity<SessionPage>| {
                page.read_with(cx, |page, cx| {
                    page.rail()
                        .read(cx)
                        .place()
                        .is_some_and(|place| place.forges.len() == 3)
                })
            })
    });
    settle(cx);
    (shell, cx)
}

#[gpui_kit::test]
fn the_window_shows_the_new_name(cx: &mut TestAppContext) {
    let user = user();
    trio(&user);
    let (shell, cx) = rail_over_three(&user, cx);
    for repository in ["api", "web", "lib"] {
        let label = label_of(&format!("rail-status-{repository}"), cx).unwrap();
        assert!(label.starts_with("trio/login · "), "{label}");
    }

    // An agent renames the branch it never pushed.
    user.call(
        "workspace.rename_branch",
        json!({"project": "trio", "name": "login", "branch": "fix/ABC-12-login"}),
    )
    .unwrap();
    until(&shell, cx, "the rail says the new name", |cx| {
        label_of("rail-status-api", cx)
            .is_some_and(|label| label.starts_with("fix/ABC-12-login · "))
    });
    // It fades in as a value that changes, then rests.
    assert!(pending_frames(cx) > 0, "the new name appears at once");
    settle(cx);
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");
    for repository in ["api", "web", "lib"] {
        let label = label_of(&format!("rail-status-{repository}"), cx).unwrap();
        assert!(label.starts_with("fix/ABC-12-login · "), "{label}");
    }
}

#[gpui_kit::test]
fn the_rail_says_once_that_several_repositories_have_no_forge(cx: &mut TestAppContext) {
    let user = user();
    trio(&user);
    let (_shell, cx) = rail_over_three(&user, cx);

    assert_eq!(
        label_of("rail-no-forge", cx).as_deref(),
        Some("No forge set for api, web, lib: choose it in the project's Settings")
    );
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");
}

#[gpui_kit::test]
fn the_rail_names_only_the_repositories_with_no_forge(cx: &mut TestAppContext) {
    let user = user().with_fake_gh();
    trio(&user);
    user.git(
        &user.path("work/trio/api"),
        &["remote", "set-url", "origin", "git@github.com:acme/api.git"],
    );
    user.call(
        "project.set_settings",
        json!({"name": "trio", "repositories": [
            {"path": "api", "forge": {"kind": "github", "repository": "acme/api"}}]}),
    )
    .unwrap();
    let (_shell, cx) = rail_over_three(&user, cx);

    assert_eq!(
        label_of("rail-no-forge", cx).as_deref(),
        Some("No forge set for web, lib: choose it in the project's Settings")
    );
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");
}

#[gpui_kit::test]
fn a_repository_of_the_settings_says_what_it_depends_on(cx: &mut TestAppContext) {
    let user = user();
    trio(&user);
    let text = std::fs::read_to_string(user.project_file("trio"))
        .unwrap()
        .replace(
            "path = \"web\"\n",
            "path = \"web\"\ndepends_on = [\"api\"]\n",
        );
    user.write_project_file("trio", &text);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_settings(&shell, "trio", cx);
    let page = shell
        .read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
        .unwrap();
    page.read_with(cx, |page, _| {
        let depends = |path: &str| {
            page.forms()
                .iter()
                .find(|form| form.path == path)
                .map(|form| form.depends_on.clone())
        };
        assert_eq!(depends("web"), Some(vec!["api".to_owned()]));
        assert_eq!(depends("api"), Some(Vec::new()));
    });
}

#[gpui_kit::test]
fn the_project_settings_never_show_their_repositories_before_their_forms_are_read(
    cx: &mut TestAppContext,
) {
    let user = user();
    trio(&user);
    let listed = user
        .call("project.repositories", json!({"name": "trio"}))
        .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("trio".into()), window, cx)
    });
    let page = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
    };
    until(&shell, cx, "the page is made", |cx| page(cx).is_some());
    cx.run_until_parked();
    let page = page(cx).unwrap();
    // The window is not polled again: the daemon's answer to the settings read waits, and the
    // repositories' answer comes first, as it can on a loaded machine.
    let section = page.read_with(cx, |page, _| page.repositories().clone());
    let serial = section.read_with(cx, |s, _| s.last_request());
    section.update_in(cx, |s, window, cx| {
        s.answered(serial, Ok(listed), window, cx)
    });
    settle(cx);

    assert!(!page.read_with(cx, |page, _| page.is_loaded()));
    assert!(
        !has("repository-item-web", cx),
        "a row is drawn with no forge to say"
    );

    until(&shell, cx, "the settings are read", |cx| {
        page.read_with(cx, |page, cx| {
            assert!(
                !page.has_read(cx) || page.is_loaded(),
                "the page says it has read before its forms exist"
            );
            page.has_read(cx)
        })
    });
    settle(cx);
    assert!(has("repository-item-web", cx));
}

// The base branches and the dependencies of a repository, changed in its dialog (#172).

fn settings_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<ProjectSettingsPage> {
    shell
        .read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
        .expect("the project's settings are open")
}

/// Opens the menu of the "Depends on" picker, as a click in its field does: the caret is in it and
/// the text changes, which opens the menu on every item.
fn open_dependencies(page: &Entity<ProjectSettingsPage>, cx: &mut VisualTestContext) {
    let search = page.read_with(cx, |page, _| page.depends_search().unwrap().clone());
    // The caret leaves the field and comes back: that is what opens the menu.
    cx.update(|window, cx| window.blur(cx));
    settle(cx);
    cx.update(|window, cx| {
        let focus = search.focus_handle(cx);
        window.focus(&focus, cx);
    });
    settle(cx);
}

/// A click outside the menu closes it, as it does for a person, and does no more.
fn close_dependencies(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("settings-modal-title", cx));
    settle(cx);
}

/// Adds the repository `path` to what the dialog's repository depends on, with the picker: typed
/// in the field, so that a long menu shows it, then chosen.
fn depend_on(page: &Entity<ProjectSettingsPage>, path: &str, cx: &mut VisualTestContext) {
    open_dependencies(page, cx);
    let search = page.read_with(cx, |page, _| page.depends_search().unwrap().clone());
    cx.update(|window, cx| search.update(cx, |f, cx| f.set_value(path, window, cx)));
    settle(cx);
    let item = format!("depends-on-item-{path}");
    cx.update(|window, cx| window.click(item, cx));
    settle(cx);
    close_dependencies(cx);
}

/// Takes `path` out of what it depends on, with the remove button of its chip.
fn stop_depending_on(path: &str, cx: &mut VisualTestContext) {
    close_dependencies(cx);
    let button = format!("depends-on-chip-{path}-remove");
    cx.update(|window, cx| window.click(button, cx));
    settle(cx);
}

fn toast_said(shell: &Entity<Shell>, what: &str, cx: &mut VisualTestContext) {
    until(shell, cx, &format!("a toast says {what}"), |cx| {
        shell.read_with(cx, |s, cx| {
            s.toasts()
                .read(cx)
                .toasts()
                .any(|toast| toast.title().contains(what))
        })
    });
}

/// `trio`'s settings open on the dialog of `path`.
fn open_dialog<'a>(
    user: &User,
    path: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    &'a mut VisualTestContext,
    Entity<ProjectSettingsPage>,
) {
    trio(user);
    let (shell, cx) = window(user, Arc::new(user.connector()), 1280., cx);
    open_settings(&shell, "trio", cx);
    let page = settings_page(&shell, cx);
    let id = gpui_kit::ElementId::Name(format!("repository-{path}").into());
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
    assert!(page.read_with(cx, |page, _| page.dialog().is_some()));
    (shell, cx, page)
}

#[gpui_kit::test]
fn base_branches_changed_in_the_dialog_are_used_by_the_next_workspace(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx, page) = open_dialog(&user, "api", cx);

    // The dialog opens on the file's rule, in order.
    page.read_with(cx, |page, _| assert_eq!(page.bases(), ["develop", "main"]));
    assert!(has("base-row-develop", cx) && has("base-row-main", cx));
    assert_eq!(
        label_of("base-field-label", cx).as_deref(),
        Some("Base branches")
    );

    cx.update(|window, cx| window.click("base-down-develop", cx));
    settle(cx);
    page.read_with(cx, |page, _| assert_eq!(page.bases(), ["main", "develop"]));
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    until(&shell, cx, "the dialog closes", |cx| {
        page.read_with(cx, |page, _| page.dialog().is_none())
    });
    toast_said(&shell, "Repository api saved", cx);

    let text = std::fs::read_to_string(user.project_file("trio")).unwrap();
    assert!(text.contains("base = [\"main\", \"develop\"]"), "{text}");
    assert!(text.starts_with("# the trio, by hand\n"), "{text}");
    user.call(
        "workspace.create",
        json!({"project": "trio", "name": "login", "repositories": ["api"]}),
    )
    .unwrap();
    let shown = user
        .call(
            "workspace.show",
            json!({"project": "trio", "name": "login"}),
        )
        .unwrap();
    assert_eq!(
        shown["repositories"][0]["base"]["branch"], "main",
        "{shown}"
    );
    // The row of the settings says the new rule.
    until(&shell, cx, "the row says the new rule", |cx| {
        label_of("repository-base-api", cx).as_deref() == Some("main, then develop")
    });
}

#[gpui_kit::test]
fn a_base_branch_added_in_the_dialog_is_listed_and_a_removed_one_leaves(cx: &mut TestAppContext) {
    let user = user();
    let (_, cx, page) = open_dialog(&user, "api", cx);

    cx.update(|window, cx| window.click("base-branch", cx));
    cx.simulate_input("release");
    cx.update(|window, cx| window.click("base-add", cx));
    settle(cx);
    page.read_with(cx, |page, cx| {
        assert_eq!(page.bases(), ["develop", "main", "release"]);
        assert_eq!(
            page.branch_field().unwrap().read(cx).value().to_string(),
            ""
        );
    });
    assert!(has("base-row-release", cx));

    cx.update(|window, cx| window.click("base-remove-develop", cx));
    settle(cx);
    page.read_with(cx, |page, _| assert_eq!(page.bases(), ["main", "release"]));
    assert!(!has("base-row-develop", cx), "it folded away");
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");

    // The same branch twice, and a name with a space, say why under their field.
    cx.update(|window, cx| window.click("base-branch", cx));
    cx.simulate_input("main");
    cx.update(|window, cx| window.click("base-add", cx));
    settle(cx);
    page.read_with(cx, |page, _| {
        assert_eq!(page.base_error(), Some("main is already in the list."));
        assert_eq!(page.bases(), ["main", "release"]);
    });
    assert!(has("base-field-error", cx));
}

#[gpui_kit::test]
fn the_base_list_and_the_add_field_have_the_scale_s_gap_between_them(cx: &mut TestAppContext) {
    let user = user();
    let (_, cx, page) = open_dialog(&user, "api", cx);
    let gap = |upper: &str, cx: &mut VisualTestContext| {
        let (upper, field) = cx.update(|window, _| {
            (
                window.find(upper.to_owned()).bounds(),
                window.find("base-branch").bounds(),
            )
        });
        field.top() - upper.bottom()
    };
    assert_eq!(
        gap("base-list", cx),
        gpui_design_system::space::SM,
        "the list of bases and the field that adds one"
    );

    // With no base left, the line that says so has the same gap above the field.
    for base in ["develop", "main"] {
        cx.update(|window, cx| window.click(format!("base-remove-{base}"), cx));
        settle(cx);
    }
    page.read_with(cx, |page, _| assert!(page.bases().is_empty()));
    assert_eq!(gap("base-empty", cx), gpui_design_system::space::SM);
}

/// #1689: a branch's name is a few words: the field that adds one is as wide as what it holds,
/// the list of bases keeps the column's width.
#[gpui_kit::test]
fn a_base_branch_field_is_as_wide_as_what_it_holds(cx: &mut TestAppContext) {
    let user = user();
    let (_, cx, _) = open_dialog(&user, "api", cx);
    let (field, list) = cx.update(|window, _| {
        (
            window.find("base-branch").bounds(),
            window.find("base-list").bounds(),
        )
    });
    assert!(
        field.size.width <= gpui_design_system::space::SHORT_FIELD,
        "the field is as wide as a branch's name: {field:?}"
    );
    assert!(
        list.size.width > field.size.width,
        "the list keeps the column's width: {list:?}"
    );
}

#[gpui_kit::test]
fn a_base_branch_missing_on_the_remote_is_refused_in_the_dialog(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx, page) = open_dialog(&user, "api", cx);
    let before = std::fs::read_to_string(user.project_file("trio")).unwrap();

    cx.update(|window, cx| window.click("base-branch", cx));
    cx.simulate_input("trunk");
    cx.update(|window, cx| window.click("base-add", cx));
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    until(&shell, cx, "the refusal is shown", |cx| {
        page.read_with(cx, |page, _| page.dialog_error().is_some())
    });
    settle(cx);

    page.read_with(cx, |page, _| {
        assert!(page.dialog().is_some(), "the dialog stays open");
        assert_eq!(
            page.dialog_error(),
            Some("api: trunk is not a branch of the remote origin; nothing was saved")
        );
    });
    assert!(has("settings-modal-error", cx));
    assert_eq!(
        std::fs::read_to_string(user.project_file("trio")).unwrap(),
        before
    );
    // Fixed in the dialog: the branch removed, the save goes through.
    cx.update(|window, cx| window.click("base-remove-trunk", cx));
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    until(&shell, cx, "the dialog closes", |cx| {
        page.read_with(cx, |page, _| page.dialog().is_none())
    });
}

#[gpui_kit::test]
fn the_delete_the_branch_on_merge_switch_is_saved_in_the_repository_s_file(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx, page) = open_dialog(&user, "api", cx);

    // Off by default, drawn with its label and what it does.
    assert!(has("delete-branch-on-merge", cx));
    page.read_with(cx, |page, _| assert!(!page.deletes_branch_on_merge()));
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");

    cx.update(|window, cx| window.click("delete-branch-on-merge", cx));
    settle(cx);
    page.read_with(cx, |page, _| assert!(page.deletes_branch_on_merge()));
    assert_eq!(pending_frames(cx), 0, "the switch moved, then stopped");

    cx.update(|window, cx| window.click("save-settings-modal", cx));
    until(&shell, cx, "the dialog closes", |cx| {
        page.read_with(cx, |page, _| page.dialog().is_none())
    });
    let file = std::fs::read_to_string(user.project_file("trio")).unwrap();
    let api = file.split("[[repositories]]").nth(1).unwrap();
    assert!(api.contains("delete_branch_on_merge = true"), "{file}");
    // Only the repository it was set on.
    assert_eq!(file.matches("delete_branch_on_merge").count(), 1, "{file}");

    // Opened again it shows what the file says, and off takes the key away.
    settle(cx);
    cx.update(|window, cx| window.click("repository-api", cx));
    settle(cx);
    page.read_with(cx, |page, _| assert!(page.deletes_branch_on_merge()));
    cx.update(|window, cx| window.click("delete-branch-on-merge", cx));
    settle(cx);
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    until(&shell, cx, "the dialog closes again", |cx| {
        page.read_with(cx, |page, _| page.dialog().is_none())
    });
    let file = std::fs::read_to_string(user.project_file("trio")).unwrap();
    assert!(!file.contains("delete_branch_on_merge"), "{file}");
}

#[gpui_kit::test]
fn a_longer_dependency_cycle_is_said_through_the_repositories_it_crosses(cx: &mut TestAppContext) {
    let user = user();
    trio(&user);
    let text = std::fs::read_to_string(user.project_file("trio"))
        .unwrap()
        .replace(
            "path = \"web\"\n",
            "path = \"web\"\ndepends_on = [\"lib\"]\n",
        )
        .replace(
            "path = \"lib\"\n",
            "path = \"lib\"\ndepends_on = [\"api\"]\n",
        );
    user.write_project_file("trio", &text);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_settings(&shell, "trio", cx);
    let page = settings_page(&shell, cx);
    cx.update(|window, cx| window.click("repository-api", cx));
    settle(cx);
    depend_on(&page, "web", cx);
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    settle(cx);

    page.read_with(cx, |page, _| {
        assert_eq!(
            page.dialog_error(),
            Some("api cannot depend on web: web already depends on api, through lib.")
        );
    });
    assert_eq!(
        std::fs::read_to_string(user.project_file("trio")).unwrap(),
        text,
        "nothing was written"
    );
}

#[gpui_kit::test]
fn the_dialog_of_a_repository_with_many_siblings_scrolls_in_a_small_window(
    cx: &mut TestAppContext,
) {
    let user = user();
    trio(&user);
    let mut text = std::fs::read_to_string(user.project_file("trio")).unwrap();
    for n in 0..14 {
        text.push_str(&format!("\n[[repositories]]\npath = \"extra-{n:02}\"\n"));
    }
    user.write_project_file("trio", &text);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_settings(&shell, "trio", cx);
    let page = settings_page(&shell, cx);
    cx.update(|window, cx| window.click("repository-api", cx));
    settle(cx);
    cx.simulate_resize(size(px(1280.), px(480.)));
    settle(cx);

    let bounds = |id: &str, cx: &mut VisualTestContext| {
        let id = id.to_owned();
        cx.update(|window, _| window.find(id).bounds())
    };
    let viewport = cx.update(|window, _| window.viewport_size());
    let (panel, title, save, cancel, last) = (
        bounds("settings-modal", cx),
        bounds("settings-modal-title", cx),
        bounds("save-settings-modal", cx),
        bounds("settings-modal-cancel", cx),
        bounds("forge-kind-field-label", cx),
    );
    assert!(
        panel.top() >= px(0.) && panel.bottom() <= viewport.height,
        "the dialog fits the window: {panel:?} in {viewport:?}"
    );
    assert!(
        title.top() >= panel.top()
            && save.bottom() <= panel.bottom()
            && cancel.bottom() <= panel.bottom(),
        "title and buttons are in it: {title:?} {save:?} {cancel:?}"
    );
    assert!(
        last.top() > panel.bottom(),
        "the last section is further down"
    );

    cx.update(|window, cx| {
        window.scroll(
            "base-field-label",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-4000.))),
            cx,
        )
    });
    settle(cx);
    assert_eq!(bounds("settings-modal-title", cx), title, "the title stays");
    assert_eq!(bounds("save-settings-modal", cx), save, "Save stays");
    let last = bounds("forge-kind-field-label", cx);
    assert!(
        last.bottom() <= save.top() && last.top() >= title.bottom(),
        "the last section is now between the title and the buttons: {last:?}"
    );
    depend_on(&page, "extra-13", cx);
    page.read_with(cx, |page, _| assert_eq!(page.depends(), ["extra-13"]));
    settle(cx);
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");
}

#[gpui_kit::test]
fn a_refusal_stays_in_sight_when_the_dialog_is_scrolled_to_the_end(cx: &mut TestAppContext) {
    let user = user();
    trio(&user);
    let mut text = std::fs::read_to_string(user.project_file("trio"))
        .unwrap()
        .replace(
            "path = \"web\"\n",
            "path = \"web\"\ndepends_on = [\"api\"]\n",
        );
    for n in 0..14 {
        text.push_str(&format!("\n[[repositories]]\npath = \"extra-{n:02}\"\n"));
    }
    user.write_project_file("trio", &text);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_settings(&shell, "trio", cx);
    let page = settings_page(&shell, cx);
    cx.update(|window, cx| window.click("repository-api", cx));
    settle(cx);
    cx.simulate_resize(size(px(1280.), px(480.)));
    settle(cx);
    // The dialog goes to its end, `web` is chosen there, and Save is pressed: the refusal comes
    // between the title and the buttons, in sight.
    cx.update(|window, cx| {
        window.scroll(
            "base-field-label",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-4000.))),
            cx,
        )
    });
    settle(cx);
    depend_on(&page, "web", cx);
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    settle(cx);

    let (panel, title, save, error) = cx.update(|window, _| {
        (
            window.find("settings-modal").bounds(),
            window.find("settings-modal-title").bounds(),
            window.find("save-settings-modal").bounds(),
            window.find("settings-modal-error").bounds(),
        )
    });
    assert!(
        error.top() >= title.bottom() && error.bottom() <= save.top(),
        "the refusal is between the title and the buttons, in sight: {error:?}"
    );
    assert!(
        panel.top() >= px(0.) && panel.bottom() <= px(480.),
        "{panel:?}"
    );
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");
}

#[gpui_kit::test]
fn a_dependency_cycle_is_refused_in_the_dialog(cx: &mut TestAppContext) {
    let user = user();
    trio(&user);
    let text = std::fs::read_to_string(user.project_file("trio"))
        .unwrap()
        .replace(
            "path = \"web\"\n",
            "path = \"web\"\ndepends_on = [\"api\"]\n",
        );
    user.write_project_file("trio", &text);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_settings(&shell, "trio", cx);
    let page = settings_page(&shell, cx);
    cx.update(|window, cx| window.click("repository-api", cx));
    settle(cx);
    open_dependencies(&page, cx);
    assert!(
        has("depends-on-item-web", cx) && has("depends-on-item-lib", cx),
        "the other repositories, in the picker's menu"
    );
    assert!(!has("depends-on-item-api", cx), "never itself");

    depend_on(&page, "web", cx);
    page.read_with(cx, |page, _| assert_eq!(page.depends(), ["web"]));
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    until(&shell, cx, "the refusal is shown", |cx| {
        page.read_with(cx, |page, _| page.dialog_error().is_some())
    });

    page.read_with(cx, |page, _| {
        assert!(page.dialog().is_some());
        let why = page.dialog_error().unwrap();
        assert_eq!(
            why, "api cannot depend on web: web already depends on api.",
            "a sentence, not the file's words"
        );
    });
    assert_eq!(
        std::fs::read_to_string(user.project_file("trio")).unwrap(),
        text,
        "nothing was written"
    );
    // Taken out again and another chosen, what the dialog holds saves.
    stop_depending_on("web", cx);
    depend_on(&page, "lib", cx);
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    until(&shell, cx, "the dialog closes", |cx| {
        page.read_with(cx, |page, _| page.dialog().is_none())
    });
    toast_said(&shell, "Repository api saved", cx);
    let after = user
        .call("project.settings", json!({"name": "trio"}))
        .unwrap();
    assert_eq!(
        after["repositories"][0]["depends_on"],
        json!(["lib"]),
        "{after}"
    );
}

#[gpui_kit::test]
fn adding_and_removing_a_dependency_with_the_picker(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx, page) = open_dialog(&user, "api", cx);

    // Nothing depended on: a line says so, no count.
    assert!(has("depends-on-none", cx));
    assert!(!has("depends-on-count", cx));

    // The menu offers the other repositories, with their remote; never the repository itself.
    open_dependencies(&page, cx);
    for other in ["web", "lib"] {
        assert!(has(&format!("depends-on-item-{other}"), cx), "{other}");
    }
    assert!(!has("depends-on-item-api", cx), "never itself");
    cx.update(|window, cx| window.click("depends-on-item-web", cx));
    settle(cx);
    assert!(has("depends-on-chip-web", cx));
    assert_eq!(label_of("depends-on-count", cx).as_deref(), Some("1"));
    assert!(!has("depends-on-none", cx));
    assert!(!has("depends-on-item-web", cx), "chosen, no longer offered");

    // Typing narrows the menu; the chips keep the order they were added in.
    let search = page.read_with(cx, |page, _| page.depends_search().unwrap().clone());
    cx.update(|window, cx| search.update(cx, |f, cx| f.set_value("nothing like it", window, cx)));
    settle(cx);
    assert!(has("depends-on-empty", cx) && !has("depends-on-item-lib", cx));
    cx.update(|window, cx| search.update(cx, |f, cx| f.set_value("li", window, cx)));
    settle(cx);
    assert!(has("depends-on-item-lib", cx) && !has("depends-on-empty", cx));
    cx.update(|window, cx| window.click("depends-on-item-lib", cx));
    settle(cx);
    page.read_with(cx, |page, _| assert_eq!(page.depends(), ["web", "lib"]));
    assert_eq!(label_of("depends-on-count", cx).as_deref(), Some("2"));

    // A chip's button takes it out: it folds away and is offered again.
    stop_depending_on("web", cx);
    assert!(!has("depends-on-chip-web", cx));
    page.read_with(cx, |page, _| assert_eq!(page.depends(), ["lib"]));
    assert_eq!(label_of("depends-on-count", cx).as_deref(), Some("1"));
    open_dependencies(&page, cx);
    assert!(has("depends-on-item-web", cx));
    close_dependencies(cx);

    cx.update(|window, cx| window.click("save-settings-modal", cx));
    until(&shell, cx, "the dialog closes", |cx| {
        page.read_with(cx, |page, _| page.dialog().is_none())
    });
    let after = user
        .call("project.settings", json!({"name": "trio"}))
        .unwrap();
    assert_eq!(
        after["repositories"][0]["depends_on"],
        json!(["lib"]),
        "{after}"
    );
    settle(cx);
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");
}

#[gpui_kit::test]
fn the_dependencies_chosen_in_the_dialog_are_saved_and_the_row_says_them(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx, page) = open_dialog(&user, "web", cx);

    depend_on(&page, "api", cx);
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    until(&shell, cx, "the dialog closes", |cx| {
        page.read_with(cx, |page, _| page.dialog().is_none())
    });
    toast_said(&shell, "Repository web saved", cx);
    settle(cx);

    let after = user
        .call("project.settings", json!({"name": "trio"}))
        .unwrap();
    assert_eq!(
        after["repositories"][1]["depends_on"],
        json!(["api"]),
        "{after}"
    );
    page.read_with(cx, |page, _| {
        let form = page.forms().iter().find(|f| f.path == "web").unwrap();
        assert_eq!(form.depends_on, ["api"]);
    });
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");
}

// A project whose folder is its only repository does not name it (#598).

/// A repository at `folder/<at>` (the folder itself for `""`) with a commit.
fn repository_at(user: &User, folder: &std::path::Path, at: &str) {
    let dir = if at.is_empty() {
        folder.to_path_buf()
    } else {
        folder.join(at)
    };
    user.git_init(&dir);
    std::fs::write(dir.join("README.md"), "start\n").unwrap();
    user.git(&dir, &["add", "."]);
    user.git(&dir, &["commit", "--quiet", "-m", "start"]);
}

/// The three shapes: the folder is its only repository (`solo`), two repositories below it
/// (`duo`), and one repository below it with nothing at the root (`deep`). Each has a task that
/// runs in its first repository.
fn three_shapes(user: &User) {
    for (name, repositories) in [
        ("solo", vec![""]),
        ("duo", vec!["api", "web"]),
        ("deep", vec!["api"]),
    ] {
        let folder = user.path(&format!("work/{name}"));
        for at in &repositories {
            repository_at(user, &folder, at);
        }
        user.call("project.add", json!({"folder": folder, "name": name}))
            .unwrap();
        let repository = if repositories[0].is_empty() {
            "."
        } else {
            repositories[0]
        };
        user.call(
            "task.add",
            json!({"project": name, "name": "build", "line": "echo build",
                   "repository": repository}),
        )
        .unwrap();
    }
}

fn tasks_of(
    shell: &Entity<Shell>,
    project: &str,
    cx: &mut VisualTestContext,
) -> Entity<ProjectSettingsPage> {
    open_settings(shell, project, cx);
    let page = settings_page(shell, cx);
    cx.update(|window, cx| window.click("project-settings-tabs-tasks", cx));
    settle(cx);
    until(shell, cx, "the tasks are listed", |cx| {
        has("task-build", cx)
    });
    settle(cx);
    page
}

#[gpui_kit::test]
fn the_task_editor_of_a_project_that_is_its_only_repository_asks_no_place(cx: &mut TestAppContext) {
    let user = user();
    three_shapes(&user);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    for (project, asked) in [("solo", false), ("duo", true), ("deep", true)] {
        tasks_of(&shell, project, cx);
        cx.update(|window, cx| window.click("add-task", cx));
        settle(cx);
        assert!(
            has("task-line-field-label", cx),
            "{project}: the dialog is open"
        );
        assert_eq!(
            has("task-place", cx),
            asked,
            "{project}: the choice of a place"
        );
        assert_eq!(
            has("task-place-field-label", cx),
            asked,
            "{project}: its label"
        );
        assert_eq!(pending_frames(cx), 0, "{project}: nothing moves at rest");
        cx.simulate_keystrokes("escape");
        settle(cx);
    }
}

#[gpui_kit::test]
fn the_task_list_of_a_project_that_is_its_only_repository_drops_in_the_repository(
    cx: &mut TestAppContext,
) {
    let user = user();
    three_shapes(&user);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    for (project, said) in [
        ("solo", "in each place's folder"),
        ("duo", "in api"),
        ("deep", "in api"),
    ] {
        tasks_of(&shell, project, cx);
        assert_eq!(
            label_of("task-build-detail", cx).as_deref(),
            Some(said),
            "{project}"
        );
    }
}

#[gpui_kit::test]
fn choosing_the_place_s_folder_for_a_task_in_a_repository_clears_it_on_the_daemon(
    cx: &mut TestAppContext,
) {
    let user = user();
    three_shapes(&user);
    let repository = || {
        let listed = user.call("task.list", json!({"project": "duo"})).unwrap();
        listed["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|task| task["name"] == "build")
            .unwrap()["repository"]
            .clone()
    };
    assert_eq!(repository(), "api");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    tasks_of(&shell, "duo", cx);
    cx.update(|window, cx| window.click("task-build", cx));
    until(&shell, cx, "the form is open on it", |cx| {
        has("task-place", cx)
    });
    settle(cx);
    cx.update(|window, cx| window.click("task-place", cx));
    settle(cx);
    cx.update(|window, cx| window.click("task-place-place", cx));
    settle(cx);
    cx.update(|window, cx| window.click("save-task", cx));
    until(&shell, cx, "the daemon has it", |_| repository().is_null());
}

#[gpui_kit::test]
fn the_new_workspace_dialog_of_a_project_that_is_its_only_repository_shows_the_base_alone(
    cx: &mut TestAppContext,
) {
    let user = user();
    three_shapes(&user);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    // (project, the repository whose chip and base are looked for, its chip is drawn, the label)
    for (project, repository, chip, label) in [
        ("solo", ".", false, "Base branch"),
        ("duo", "api", true, "Repositories and their bases"),
        ("deep", "api", true, "Repositories and their bases"),
    ] {
        open_project(&shell, project, cx);
        let form = shell
            .read_with(cx, |s, _| s.new_workspace_of(project).cloned())
            .unwrap();
        cx.update(|window, cx| window.click("new-workspace", cx));
        until(&shell, cx, "the rules are read", |cx| {
            form.read_with(cx, |f, _| f.base_said(repository).is_some())
        });
        settle(cx);
        assert_eq!(
            has(&format!("new-workspace-take-{repository}"), cx),
            chip,
            "{project}: the chip"
        );
        assert!(
            has(&format!("new-workspace-base-{repository}"), cx),
            "{project}: the base field"
        );
        assert_eq!(
            label_of("new-workspace-takes-label", cx).as_deref(),
            Some(label),
            "{project}: the label"
        );
        assert_eq!(pending_frames(cx), 0, "{project}: nothing moves at rest");
        cx.simulate_keystrokes("escape");
        settle(cx);
    }
}

#[gpui_kit::test]
fn the_repositories_of_a_project_that_is_its_only_repository_do_not_read_as_a_list_of_one(
    cx: &mut TestAppContext,
) {
    let user = user();
    three_shapes(&user);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    for (project, repository, path, alone) in
        [("solo", "solo", ".", true), ("duo", "api", "api", false)]
    {
        let section = open_settings(&shell, project, cx);
        until(&shell, cx, "the repositories are read", |cx| {
            section.read_with(cx, |s, _| s.repositories().is_some())
        });
        settle(cx);
        // The facts stay: the card of the repository, its base, its remote.
        assert!(has(&format!("repository-{repository}"), cx), "{project}");
        assert!(
            has(&format!("repository-base-{path}"), cx),
            "{project}: its base"
        );
        assert_eq!(
            has("repositories-count", cx),
            !alone,
            "{project}: the count of a list"
        );
        assert_eq!(
            label_of("repositories-sentence", cx).as_deref(),
            Some(if alone {
                "The project folder is the repository."
            } else {
                "The git repositories of the project. Each workspace gets its own copy of each."
            }),
            "{project}"
        );
        assert_eq!(pending_frames(cx), 0, "{project}: nothing moves at rest");
    }
}

#[gpui_kit::test]
fn a_repository_cloned_meanwhile_shows_as_found_with_add(cx: &mut TestAppContext) {
    let user = user();
    let folder = trio(&user);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let section = open_settings(&shell, "trio", cx);
    until(&shell, cx, "the repositories are read", |cx| {
        section.read_with(cx, |s, _| s.repositories().is_some())
    });
    settle(cx);
    assert!(!has("found-repository-tools", cx));

    // Cloned while the window was away, in the folder: no button was pressed.
    user.git_init(&folder.join("tools"));
    leave_and_come_back(cx);
    until(&shell, cx, "tools is found", |cx| {
        section.read_with(cx, |s, _| {
            s.repositories()
                .is_some_and(|r| r.new.contains(&"tools".to_owned()))
        })
    });
    // It unfolds, and comes to rest.
    assert!(pending_frames(cx) > 0, "the row jumped in");
    settle(cx);
    assert!(has("found-repository-tools", cx));
    assert_eq!(pending_frames(cx), 0);
    assert_eq!(
        label_of("found-repository-tools", cx).as_deref(),
        Some("tools/")
    );
    assert!(has("add-repository-tools", cx));
    let shown = shell.read_with(cx, |s, cx| s.toasts().read(cx).toasts().count());
    assert_eq!(shown, 0, "found in silence");

    // Added, it is a repository of the project; gone from the folder, its row folds away.
    cx.update(|window, cx| window.click("add-repository-tools", cx));
    until(&shell, cx, "tools is added", |cx| {
        paths(&section, cx).contains(&"tools".to_owned())
    });
    settle(cx);
    assert!(!has("found-repository-tools", cx));
    assert!(has("repository-tools", cx));
}

#[gpui_kit::test]
fn a_folder_with_no_repository_says_it_looks_again_when_you_come_back(cx: &mut TestAppContext) {
    // The daemon refuses a project with no repository at all, so its answers are given here by
    // hand: the folder holds none, then a repository is cloned in it.
    let user = user();
    trio(&user);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let section = open_settings(&shell, "trio", cx);
    until(&shell, cx, "the repositories are read", |cx| {
        section.read_with(cx, |s, _| s.repositories().is_some())
    });
    settle(cx);
    let answer = |value: serde_json::Value, cx: &mut VisualTestContext| {
        let serial = section.read_with(cx, |s, _| s.last_request());
        section.update_in(cx, |s, window, cx| {
            s.answered(serial, Ok(value), window, cx)
        });
        settle(cx);
    };
    answer(json!({"new": [], "repositories": []}), cx);
    assert_eq!(
        label_of("no-repositories", cx).as_deref(),
        Some("No git repository in this folder yet. Flottille looks again when you come back.")
    );
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");

    answer(json!({"new": ["web"], "repositories": []}), cx);
    assert!(has("found-repository-web", cx));
    assert!(!has("no-repositories", cx), "the line folded away");
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");
}

#[gpui_kit::test]
fn the_repository_dialog_says_none_for_no_forge_and_deletes_the_branch_after_merging(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_shell, cx, _page) = open_dialog(&user, "api", cx);

    assert_eq!(
        label_of("forge-kind", cx).as_deref(),
        Some("None"),
        "the forge select"
    );
    assert_eq!(
        label_of("delete-branch-on-merge", cx).as_deref(),
        Some("Delete the branch after merging")
    );
    let help = label_of("base-field-hint", cx).unwrap();
    assert!(
        !help.contains("develop"),
        "an example is not a help: {help}"
    );
    let sentence = label_of("settings-modal-sentence", cx).unwrap();
    assert!(!sentence.contains("read from git"), "{sentence}");
}

#[gpui_kit::test]
fn a_repository_cloned_while_a_read_runs_shows_once_the_reads_settle(cx: &mut TestAppContext) {
    let user = user();
    let folder = trio(&user);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let section = open_settings(&shell, "trio", cx);
    until(&shell, cx, "the repositories are read", |cx| {
        section.read_with(cx, |s, _| s.repositories().is_some() && !s.is_reading())
    });
    settle(cx);
    let first = section.read_with(cx, |s, _| s.last_request());

    // The window comes back: a read is on its way (the shell is not polled, nothing came). A
    // repository is cloned, and the window comes and goes again before the answer.
    leave_and_come_back(cx);
    user.git_init(&folder.join("tools"));
    leave_and_come_back(cx);
    assert_eq!(
        section.read_with(cx, |s, _| s.last_request()),
        first + 1,
        "one read on its way, not two"
    );

    // The second return is not lost: once the first read is answered, another is made, and it
    // sees what was cloned.
    until(&shell, cx, "tools is found", |cx| {
        section.read_with(cx, |s, _| {
            s.repositories()
                .is_some_and(|r| r.new.contains(&"tools".to_owned()))
        })
    });
    assert_eq!(section.read_with(cx, |s, _| s.last_request()), first + 2);
    settle(cx);
    assert!(has("found-repository-tools", cx));
}
