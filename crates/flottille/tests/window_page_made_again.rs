//! A form opened from a page made again (another project's shown, then back) before the daemon
//! answered its save (#2528): the page has read what was before the save, so Edit waits, and the
//! form shows what was saved. One test a form that a page made again holds, on GPUI's test
//! platform in front of a real daemon in temporary folders. No window opens on a screen.

use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::project_settings::{Dialog, ProjectSettingsPage};
use flottille_window::shell::Selection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{App, Entity, TestAppContext, VisualTestContext, Window, px, size};
use serde_json::{Value, json};

/// A user with the projects `atlas`, whose form is saved, and `beacon`, shown meanwhile.
fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    for name in ["atlas", "beacon"] {
        let folder = user.path(&format!("work/{name}"));
        user.git_init(&folder);
        std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
        user.git(&folder, &["add", "README.md"]);
        user.git(&folder, &["commit", "--quiet", "-m", "start"]);
        user.call("project.add", json!({"folder": folder, "name": name}))
            .unwrap();
    }
    user
}

/// Asks the daemon, past the window.
fn ask(user: &User, method: &str, params: Value) -> Value {
    user.call(method, params).unwrap()
}

/// Connects to the user's daemon through a relay that keeps the requests of `method` from it
/// while the test holds them: what is saved is not known to the daemon, nor answered.
pub fn holding(user: &User, method: &'static str) -> (Connect, Arc<AtomicBool>) {
    let real = user.connector();
    let held = Arc::new(AtomicBool::new(false));
    let gate = held.clone();
    let connect: Connect = Arc::new(move || {
        let mut from_daemon = real()?;
        let (window, relay) = UnixStream::pair()?;
        let (mut to_daemon, mut to_window) = (from_daemon.try_clone()?, relay.try_clone()?);
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut from_daemon, &mut to_window);
            let _ = to_window.shutdown(Shutdown::Both);
        });
        let gate = gate.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(relay).lines() {
                let Ok(line) = line else { break };
                let asked: Value = serde_json::from_str(&line).unwrap_or_default();
                let deadline = Instant::now() + Duration::from_secs(60);
                while asked["method"] == method
                    && gate.load(Ordering::SeqCst)
                    && Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(5));
                }
                if writeln!(to_daemon, "{line}").is_err() {
                    break;
                }
            }
            let _ = to_daemon.shutdown(Shutdown::Write);
        });
        Ok(window)
    });
    (connect, held)
}

/// Takes what the links sent, then draws what changed, a frame later: a row that comes unfolds.
fn poll(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    mut check: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        poll(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Lets every motion end.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..60 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn present(id: &str, cx: &mut VisualTestContext) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).is_some())
}

/// Whether it is drawn and may be clicked: a tab still unfolding is not.
fn visible(id: &str, cx: &mut VisualTestContext) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).is_some_and(|found| found.visible()))
}

fn click(id: &str, cx: &mut VisualTestContext) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

fn toasted(shell: &Entity<Shell>, title: &str, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |s, cx| {
        let mut toasts = s.toasts().read(cx).toasts();
        toasts.any(|toast| toast.title() == title)
    })
}

/// What the field in `boxed` holds, while the dialog `form` is open: copied as the user would.
fn copied(form: &str, boxed: &str, cx: &mut VisualTestContext) -> Option<String> {
    if !present(form, cx) || !present(boxed, cx) {
        return None;
    }
    click(boxed, cx);
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    let text = cx.read_from_clipboard().and_then(|item| item.text());
    Some(text.unwrap_or_default())
}

type Typed = Box<dyn Fn(&Entity<Shell>, &mut VisualTestContext) -> Option<String>>;
type Act = Box<dyn Fn(&Entity<Shell>, &mut VisualTestContext)>;

/// A form of a page of `atlas`.
struct Form {
    /// What its save asks of the daemon.
    method: &'static str,
    /// The page that holds it.
    page: fn(&str) -> Selection,
    /// The tabs its thing may be under.
    tabs: &'static [&'static str],
    /// What is clicked to edit it, in order.
    edit: Vec<String>,
    /// What the form holds; none while it is closed.
    typed: Typed,
    /// Types another value.
    fill: Act,
    save: Act,
}

fn settings_of(shell: &Entity<Shell>, cx: &App) -> Option<Entity<ProjectSettingsPage>> {
    shell
        .read(cx)
        .main()
        .read(cx)
        .project_settings_page()
        .cloned()
}

/// A form of the project's settings, by what its page gives.
fn of_settings(
    method: &'static str,
    edit: impl Into<String>,
    typed: impl Fn(&ProjectSettingsPage, &App) -> Option<String> + 'static,
    fill: impl Fn(&mut ProjectSettingsPage, &mut Window, &mut gpui_kit::Context<ProjectSettingsPage>)
    + 'static,
    save: impl Fn(&mut ProjectSettingsPage, &mut Window, &mut gpui_kit::Context<ProjectSettingsPage>)
    + 'static,
) -> Form {
    let on_page = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        cx.update(|_, cx| settings_of(shell, cx)).unwrap()
    };
    Form {
        method,
        page: |project| Selection::ProjectSettings(project.to_owned()),
        tabs: &[
            "project-settings-tabs-repositories",
            "project-settings-tabs-workspaces",
            "project-settings-tabs-tasks",
            "project-settings-tabs-instructions",
        ],
        edit: vec![edit.into()],
        typed: Box::new(move |shell, cx| {
            on_page(shell, cx).read_with(cx, |page, cx| typed(page, cx))
        }),
        fill: Box::new(move |shell, cx| {
            on_page(shell, cx).update_in(cx, |page, window, cx| fill(page, window, cx))
        }),
        save: Box::new(move |shell, cx| {
            on_page(shell, cx).update_in(cx, |page, window, cx| save(page, window, cx))
        }),
    }
}

impl Form {
    /// Its page of `atlas`, made now, with what is edited drawn.
    fn show(&self, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
        self.go("atlas", shell, cx);
        // A tab chosen again is read again, and drops the answer it waited for: a tab alone is
        // chosen once.
        let mut chosen = false;
        until(shell, cx, "what is edited shows", |cx| {
            let known = chosen && self.tabs.len() == 1;
            present(&self.edit[0], cx)
                || !known
                    && self.tabs.iter().any(|tab| {
                        if visible(tab, cx) {
                            // One still unfolding is not where it will be.
                            settle(cx);
                            click(tab, cx);
                            chosen = true;
                        }
                        present(&self.edit[0], cx)
                    })
        });
        settle(cx);
    }

    fn go(&self, project: &str, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
        let to = (self.page)(project);
        shell.update_in(cx, |s, window, cx| s.open(to.clone(), window, cx));
        until(shell, cx, "the page is read", |cx| match &to {
            Selection::ProjectSettings(name) => cx.update(|_, cx| {
                settings_of(shell, cx)
                    .is_some_and(|page| page.read(cx).name() == name && page.read(cx).is_loaded())
            }),
            _ => true,
        });
        settle(cx);
    }

    fn click_edit(&self, cx: &mut VisualTestContext) {
        for id in &self.edit {
            if present(id, cx) {
                click(id, cx);
            }
        }
    }

    /// Edit, asked until it opens: a value being read or saved has its button disabled.
    fn open(&self, shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
        until(shell, cx, "the form opens", |cx| {
            if (self.typed)(shell, cx).is_none() {
                self.click_edit(cx);
            }
            (self.typed)(shell, cx).is_some()
        });
        settle(cx);
        (self.typed)(shell, cx).unwrap()
    }

    /// Edited, saved with the daemon kept from it, closed, and its page left for `beacon`'s: what
    /// it held before, and as saved.
    fn saved_and_left(
        &self,
        held: &AtomicBool,
        shell: &Entity<Shell>,
        cx: &mut VisualTestContext,
    ) -> [String; 2] {
        self.show(shell, cx);
        let was = self.open(shell, cx);
        (self.fill)(shell, cx);
        settle(cx);
        let saved = (self.typed)(shell, cx).unwrap();
        assert_ne!(was, saved);
        held.store(true, Ordering::SeqCst);
        (self.save)(shell, cx);
        settle(cx);
        assert!((self.typed)(shell, cx).is_some(), "the answer waits");
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert_eq!((self.typed)(shell, cx), None, "closed");
        self.go("beacon", shell, cx);
        [was, saved]
    }

    /// The page made again, Edit asked on it before the answer: nothing opens.
    fn waits(&self, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
        self.show(shell, cx);
        // What it reads is what was before the save.
        for _ in 0..20 {
            poll(shell, cx);
            std::thread::sleep(Duration::from_millis(25));
        }
        self.click_edit(cx);
        for _ in 0..20 {
            poll(shell, cx);
            std::thread::sleep(Duration::from_millis(25));
        }
        settle(cx);
        assert_eq!((self.typed)(shell, cx), None, "opened before the answer");
    }
}

fn window<'a>(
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
    cx.simulate_resize(size(px(1280.), px(3200.)));
    until(&shell, cx, "the projects are listed", |cx| {
        present("project-atlas", cx) && present("project-beacon", cx)
    });
    (shell, cx)
}

/// `form` saved, its page made again before the answer: Edit waits, then shows what was saved, by
/// itself when it is a thing of a list (`by_itself`), asked again when its Edit was disabled.
fn shows_what_was_saved(user: &User, form: Form, by_itself: bool, cx: &mut TestAppContext) {
    let (connect, held) = holding(user, form.method);
    let (shell, cx) = window(user, connect, cx);
    let [_, saved] = form.saved_and_left(&held, &shell, cx);
    form.waits(&shell, cx);
    held.store(false, Ordering::SeqCst);
    if by_itself {
        until(&shell, cx, "the form opens by itself", |cx| {
            (form.typed)(&shell, cx).is_some()
        });
    }
    assert_eq!(form.open(&shell, cx), saved);
}

/// `form` whose save is refused, its page made again before the answer: `said` is a toast, and
/// Edit shows what is kept.
fn refused_shows_what_is_kept(user: &User, form: Form, said: &str, cx: &mut TestAppContext) {
    let (connect, held) = holding(user, form.method);
    let (shell, cx) = window(user, connect, cx);
    let [was, _] = form.saved_and_left(&held, &shell, cx);
    form.waits(&shell, cx);
    held.store(false, Ordering::SeqCst);
    until(&shell, cx, said, |cx| toasted(&shell, said, cx));
    assert_eq!(form.open(&shell, cx), was);
}

/// `form` answered while `beacon`'s page is shown: nothing is waited for once its page is back.
fn answered_meanwhile_opens(
    user: &User,
    form: Form,
    kept: impl Fn() -> bool,
    cx: &mut TestAppContext,
) {
    let (connect, held) = holding(user, form.method);
    let (shell, cx) = window(user, connect, cx);
    let [_, saved] = form.saved_and_left(&held, &shell, cx);
    held.store(false, Ordering::SeqCst);
    until(&shell, cx, "the save is kept", |_| kept());
    form.show(&shell, cx);
    assert_eq!(form.open(&shell, cx), saved);
}

fn task(user: &User, line: &'static str) -> Form {
    ask(
        user,
        "task.add",
        json!({"project": "atlas", "name": "test", "line": "cargo test"}),
    );
    of_settings(
        "task.edit",
        "task-test",
        |page, cx| {
            let s = page.tasks().read(cx);
            let field = s.line_field().filter(|_| s.is_open())?;
            Some(field.read(cx).value().to_string())
        },
        move |page, window, cx| {
            let field = page.tasks().read(cx).line_field().unwrap().clone();
            field.update(cx, |f, cx| f.set_value(line, window, cx));
        },
        |page, _, cx| page.tasks().clone().update(cx, |s, cx| s.save(cx)),
    )
}

fn message_checks() -> Form {
    of_settings(
        "project.set_message_checks",
        "message-checks-edit-atlas",
        |page, cx| {
            let s = page.message_checks().read(cx);
            s.typed(cx).filter(|_| s.is_open())
        },
        |page, window, cx| {
            let field = page.message_checks().read(cx).field().unwrap().clone();
            field.update(cx, |f, cx| f.set_value("lint-a {message}", window, cx));
        },
        |page, _, cx| page.message_checks().clone().update(cx, |s, cx| s.save(cx)),
    )
}

fn convention(key: &'static str, edit: &str, value: &'static str) -> Form {
    of_settings(
        "project.set_conventions",
        edit,
        move |page, cx| {
            let s = page.convention(key).read(cx);
            s.typed(cx).filter(|_| s.is_open())
        },
        move |page, window, cx| {
            let section = page.convention(key).clone();
            section.update(cx, |s, cx| s.type_text(value, window, cx));
        },
        move |page, _, cx| page.convention(key).clone().update(cx, |s, cx| s.save(cx)),
    )
}

fn step(teardown: bool) -> Form {
    let section = move |page: &ProjectSettingsPage| match teardown {
        true => page.teardown().clone(),
        false => page.setup().clone(),
    };
    of_settings(
        "setup.edit",
        match teardown {
            true => "teardown-step-1",
            false => "setup-step-1",
        },
        move |page, cx| {
            let s = section(page);
            let s = s.read(cx);
            let field = s.value_field().filter(|_| s.is_open())?;
            Some(field.read(cx).value().to_string())
        },
        move |page, window, cx| {
            let field = section(page).read(cx).value_field().unwrap().clone();
            field.update(cx, |f, cx| f.set_value("npm ci --offline", window, cx));
        },
        move |page, _, cx| section(page).update(cx, |s, cx| s.save(cx)),
    )
}

#[gpui_kit::test]
fn a_command_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    let params = json!({"project": "atlas", "name": "ship", "description": "Ship it",
        "instructions": "Push the branch."});
    ask(&user, "command.add", params);
    let form = of_settings(
        "command.edit",
        "command-ship",
        |page, cx| {
            let s = page.commands().read(cx);
            let field = s.description_field().filter(|_| s.is_open())?;
            Some(field.read(cx).value().to_string())
        },
        |page, window, cx| {
            let field = page
                .commands()
                .read(cx)
                .description_field()
                .unwrap()
                .clone();
            field.update(cx, |f, cx| f.set_value("Ship the workspace", window, cx));
        },
        |page, _, cx| page.commands().clone().update(cx, |s, cx| s.save(cx)),
    );
    shows_what_was_saved(&user, form, true, cx);
}

#[gpui_kit::test]
fn a_skill_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    let params = json!({"project": "atlas", "name": "style", "description": "The code style",
        "text": "Write short."});
    ask(&user, "skill.add", params);
    let form = of_settings(
        "skill.edit",
        "skill-style",
        |page, cx| {
            let s = page.skills().read(cx);
            let field = s.description_field().filter(|_| s.is_open())?;
            Some(field.read(cx).value().to_string())
        },
        |page, window, cx| {
            let field = page.skills().read(cx).description_field().unwrap().clone();
            field.update(cx, |f, cx| f.set_value("Writing code", window, cx));
        },
        |page, _, cx| page.skills().clone().update(cx, |s, cx| s.save(cx)),
    );
    shows_what_was_saved(&user, form, true, cx);
}

#[gpui_kit::test]
fn a_task_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    let form = task(&user, "cargo test --all");
    shows_what_was_saved(&user, form, true, cx);
}

#[gpui_kit::test]
fn a_task_of_a_page_made_again_shows_what_is_kept_when_its_save_is_refused(
    cx: &mut TestAppContext,
) {
    let user = user();
    let form = task(&user, "cargo test | tee log");
    refused_shows_what_is_kept(&user, form, "The task test was not saved", cx);
}

#[gpui_kit::test]
fn a_task_answered_while_its_page_is_gone_opens_at_once(cx: &mut TestAppContext) {
    let user = user();
    let form = task(&user, "cargo test --all");
    let kept = || {
        let listed = ask(&user, "task.list", json!({"project": "atlas"}));
        listed["tasks"][0]["line"] == "cargo test --all"
    };
    answered_meanwhile_opens(&user, form, kept, cx);
}

#[gpui_kit::test]
fn a_setup_step_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    let step_of = json!({"project": "atlas", "step": {"run": "npm ci"}});
    ask(&user, "setup.add", step_of);
    shows_what_was_saved(&user, step(false), true, cx);
}

#[gpui_kit::test]
fn a_teardown_step_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    let step_of = json!({"project": "atlas", "teardown": true,
        "step": {"label": "Clean", "run": "npm ci"}});
    ask(&user, "setup.add", step_of);
    shows_what_was_saved(&user, step(true), true, cx);
}

#[gpui_kit::test]
fn a_branch_format_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let form = convention("branch_format", "branch-format-edit-atlas", "^feat/.+$");
    shows_what_was_saved(&user(), form, false, cx);
}

#[gpui_kit::test]
fn a_branch_format_of_a_page_made_again_shows_what_is_kept_when_its_save_is_refused(
    cx: &mut TestAppContext,
) {
    let form = convention("branch_format", "branch-format-edit-atlas", "(");
    let said = "The branch format of atlas was not saved";
    refused_shows_what_is_kept(&user(), form, said, cx);
}

#[gpui_kit::test]
fn a_pull_request_template_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let edit = "pull-request-template-edit-atlas";
    let form = convention("pull_request_template", edit, "What and why");
    shows_what_was_saved(&user(), form, false, cx);
}

#[gpui_kit::test]
fn a_title_rule_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let form = convention("title_rule", "title-rule-edit-atlas", "Three words at most");
    shows_what_was_saved(&user(), form, false, cx);
}

#[gpui_kit::test]
fn the_message_checks_of_a_page_made_again_show_what_was_saved(cx: &mut TestAppContext) {
    shows_what_was_saved(&user(), message_checks(), false, cx);
}

#[gpui_kit::test]
fn message_checks_answered_while_their_page_is_gone_open_at_once(cx: &mut TestAppContext) {
    let user = user();
    let kept = || {
        let settings = ask(&user, "project.settings", json!({"name": "atlas"}));
        settings["message_checks"] == json!(["lint-a {message}"])
    };
    answered_meanwhile_opens(&user, message_checks(), kept, cx);
}

#[gpui_kit::test]
fn the_commit_checks_of_a_page_made_again_show_what_was_saved(cx: &mut TestAppContext) {
    let form = of_settings(
        "project.set_commit_checks",
        "commit-checks-pre-commit-edit-atlas-.",
        |page, cx| {
            let s = page.commit_checks().read(cx);
            s.editing()?;
            s.repositories()?.first()?.typed(0, cx)
        },
        |page, window, cx| {
            let checks = page.commit_checks().read(cx);
            let field = checks.field(".", "pre-commit").unwrap();
            field.update(cx, |f, cx| f.set_value("lint-a --staged", window, cx));
        },
        |page, _, cx| {
            page.commit_checks()
                .clone()
                .update(cx, |s, cx| s.save(".", cx))
        },
    );
    shows_what_was_saved(&user(), form, false, cx);
}

#[gpui_kit::test]
fn the_workspaces_folder_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    let own = |name: &str| user.path(name).to_str().unwrap().to_owned();
    let (before, after) = (own("trees"), own("others"));
    let params = json!({"project": "atlas", "own": before});
    ask(&user, "workspaces_folder.set", params);
    let form = of_settings(
        "workspaces_folder.set",
        "workspaces-change-atlas",
        |page, cx| {
            let s = page.workspaces_folder().read(cx);
            s.typed(cx).filter(|_| s.is_open())
        },
        move |page, window, cx| {
            let field = page.workspaces_folder().read(cx).field().unwrap().clone();
            field.update(cx, |f, cx| f.set_value(&after, window, cx));
        },
        |page, _, cx| {
            let section = page.workspaces_folder().clone();
            section.update(cx, |s, cx| s.save(cx))
        },
    );
    shows_what_was_saved(&user, form, false, cx);
}

#[gpui_kit::test]
fn a_repository_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    // A base branch that does not exist is refused.
    user.git(&user.path("work/atlas"), &["branch", "develop"]);
    let form = of_settings(
        "project.set_settings",
        "repository-.",
        |page, _| {
            let open = matches!(page.dialog(), Some(Dialog::Repository(_)));
            open.then(|| page.bases().join(" "))
        },
        |page, window, cx| {
            let field = page.branch_field().unwrap().clone();
            field.update(cx, |f, cx| f.set_value("develop", window, cx));
            page.add_base(window, cx);
        },
        |page, window, cx| page.save_dialog(window, cx),
    );
    shows_what_was_saved(&user, form, true, cx);
}

#[gpui_kit::test]
fn a_tracker_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    let tracker = json!({"kind": "jira", "site": "acme.atlassian.net", "projects": ["ABC"]});
    let params = json!({"name": "atlas", "tracker": tracker});
    ask(&user, "project.set_settings", params);
    let form = of_settings(
        "project.set_settings",
        "tracker-row",
        |page, cx| {
            let open = matches!(page.dialog(), Some(Dialog::Tracker));
            let field = page.keys_field().filter(|_| open)?;
            Some(field.read(cx).value().to_string())
        },
        |page, window, cx| {
            let field = page.keys_field().unwrap().clone();
            field.update(cx, |f, cx| f.set_value("ABC, DEF", window, cx));
        },
        |page, window, cx| page.save_dialog(window, cx),
    );
    shows_what_was_saved(&user, form, true, cx);
}

#[gpui_kit::test]
fn a_branch_prefix_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let form = of_settings(
        "project.set_settings",
        "branch-prefix-edit-atlas",
        |page, cx| {
            let open = page.is_editing_branch_prefix();
            open.then(|| page.branch_prefix_typed(cx))
        },
        |page, window, cx| {
            let field = page.branch_prefix_field().unwrap().clone();
            field.update(cx, |f, cx| f.set_value("team", window, cx));
        },
        |page, _, cx| page.save_branch_prefix(cx),
    );
    shows_what_was_saved(&user(), form, false, cx);
}

fn private_words(user: &User, typed: &str) -> Form {
    ask(user, "memory.set", json!({"on": true}));
    let params = json!({"project": "atlas", "private": ["Acme"]});
    ask(user, "memory.set", params);
    let boxed = "project-memory-private-words-box";
    let typed = typed.to_owned();
    Form {
        typed: Box::new(move |_, cx| copied("project-memory-private-form", boxed, cx)),
        fill: Box::new(move |_, cx| {
            click(boxed, cx);
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(&typed);
        }),
        save: Box::new(|_, cx| click("project-memory-private-save", cx)),
        ..of_settings(
            "memory.set",
            "project-memory-private-edit",
            |_, _| None,
            |_, _, _| {},
            |_, _, _| {},
        )
    }
}

#[gpui_kit::test]
fn the_private_words_of_a_page_made_again_show_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    let form = private_words(&user, "Acme, Orbit");
    shows_what_was_saved(&user, form, false, cx);
}

#[gpui_kit::test]
fn the_private_words_of_a_page_made_again_show_what_is_kept_when_their_save_is_refused(
    cx: &mut TestAppContext,
) {
    let user = user();
    let form = private_words(&user, &"w".repeat(101));
    let said = "The private words of atlas were not saved";
    refused_shows_what_is_kept(&user, form, said, cx);
}

#[gpui_kit::test]
fn a_memory_entry_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    ask(&user, "memory.set", json!({"on": true}));
    let params = json!({"scope": "project", "project": "atlas", "type": "memo",
        "title": "Releases go out on Thursdays"});
    let id = ask(&user, "memory.write", params)["entry"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let title = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            let page = s.main().read(cx).project_page()?.read(cx);
            let form = page.memory().read(cx).form().read(cx);
            form.title_field().filter(|_| form.is_open()).cloned()
        })
    };
    let form = Form {
        method: "memory.edit",
        page: |project| Selection::Project(project.to_owned()),
        tabs: &["project-tabs-memory"],
        edit: vec![
            format!("memory-entry-{id}"),
            format!("memory-entry-{id}-edit"),
        ],
        typed: Box::new(move |shell, cx| {
            let title = title(shell, cx)?;
            Some(title.read_with(cx, |f, _| f.value().to_string()))
        }),
        fill: Box::new(move |shell, cx| {
            let title = title(shell, cx).unwrap();
            title.update_in(cx, |f, window, cx| {
                f.set_value("Releases go out on Mondays", window, cx)
            });
        }),
        save: Box::new(|_, cx| click("memory-form-save", cx)),
    };
    shows_what_was_saved(&user, form, true, cx);
}

#[gpui_kit::test]
fn a_routine_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    let params = json!({"project": "atlas", "name": "Nightly", "prompt": "Read the tests",
        "schedule": "weekdays 08:30"});
    ask(&user, "routine.add", params);
    let prompt = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            let page = s.main().read(cx).project_page()?.read(cx);
            let form = page.routines().read(cx).form().read(cx);
            form.is_open().then(|| form.prompt_field().clone())
        })
    };
    let form = Form {
        method: "routine.edit",
        page: |project| Selection::Project(project.to_owned()),
        tabs: &["project-tabs-routines"],
        edit: ["routine-Nightly", "routine-more", "routine-edit"]
            .map(str::to_owned)
            .to_vec(),
        typed: Box::new(move |shell, cx| {
            let prompt = prompt(shell, cx)?;
            Some(prompt.read_with(cx, |f, _| f.value().to_string()))
        }),
        fill: Box::new(move |shell, cx| {
            let prompt = prompt(shell, cx).unwrap();
            prompt.update_in(cx, |f, window, cx| {
                f.set_value("Read the nightly run", window, cx)
            });
        }),
        save: Box::new(|_, cx| click("routine-save", cx)),
    };
    shows_what_was_saved(&user, form, true, cx);
}

#[gpui_kit::test]
fn a_spec_section_of_a_page_made_again_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    ask(
        &user,
        "extension.set",
        json!({"name": "specs", "enabled": true}),
    );
    let params = json!({"project": "atlas", "title": "Sign in with a link"});
    let spec = ask(&user, "spec.new", params)["spec"].as_u64().unwrap();
    assert_eq!(spec, 1, "the page below is of it");
    let params = json!({"spec": spec, "section": "problem", "content": "No link."});
    ask(&user, "spec.write", params);
    let form = Form {
        method: "spec.write",
        page: |project| match project {
            "atlas" => Selection::Spec {
                project: project.to_owned(),
                spec: 1,
            },
            _ => Selection::Project(project.to_owned()),
        },
        tabs: &[],
        edit: vec!["spec-problem-edit".to_owned()],
        typed: Box::new(|_, cx| copied("spec-edit-modal", "spec-edit-text", cx)),
        fill: Box::new(|_, cx| {
            click("spec-edit-text", cx);
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input("A link sent by mail.");
        }),
        save: Box::new(|_, cx| click("spec-edit-save", cx)),
    };
    shows_what_was_saved(&user, form, false, cx);
}

#[gpui_kit::test]
fn the_sections_of_settings_are_the_same_once_settings_are_opened_again(cx: &mut TestAppContext) {
    // Their forms need no page made again: what waits for an answer is still in the section.
    let user = user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), cx);
    let sections = |cx: &mut VisualTestContext| {
        shell.update_in(cx, |s, window, cx| s.open(Selection::Settings, window, cx));
        poll(&shell, cx);
        shell.read_with(cx, |s, cx| {
            let page = s.main().read(cx).settings_page().unwrap().read(cx);
            [
                page.vault().entity_id(),
                page.connections().entity_id(),
                page.memory().entity_id(),
                page.about().entity_id(),
                page.travelled_folder().entity_id(),
                page.workspaces_folder().entity_id(),
                page.title_rule().entity_id(),
            ]
        })
    };
    let before = sections(cx);
    for project in ["beacon", "atlas"] {
        let to = Selection::ProjectSettings(project.to_owned());
        shell.update_in(cx, |s, window, cx| s.open(to, window, cx));
        poll(&shell, cx);
    }
    assert_eq!(sections(cx), before);
}
