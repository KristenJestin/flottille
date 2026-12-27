//! A project's Memory tab (`docs/memory.md`, "In the window", #1906), on GPUI's test platform in
//! front of a real daemon in temporary folders: the tab after Routines while the memory is on, its
//! entries and the global ones as one list grouped by day, the Scope filter and the search, a row
//! that unfolds to the entry whole, Pin, Edit, Move, Copy to my rules, Remove and New entry, and the
//! project's own switch and private words in its settings. No window opens on a screen, no real
//! agent runs.

use crate::common;
use crate::guard;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

/// An entry of the user's, in `app` unless `extra` says global: its id.
fn write(user: &User, kind: &str, title: &str, extra: Value) -> String {
    let mut params = json!({"scope": "project", "project": "app", "type": kind, "title": title});
    for (key, value) in extra.as_object().into_iter().flatten() {
        params[key] = value.clone();
    }
    if params["scope"] == "global" {
        params.as_object_mut().unwrap().remove("project");
    }
    user.call("memory.write", params).unwrap()["entry"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn entry(user: &User, id: &str) -> Value {
    user.call("memory.show", json!({"id": id})).unwrap()["entry"].clone()
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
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
        cx.executor().advance_clock(Duration::from_millis(50));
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

fn top(cx: &mut VisualTestContext, id: &str) -> f32 {
    cx.update(|window, _| f32::from(window.find(id.to_owned()).bounds().origin.y))
}

/// Waits for the element to be drawn, then clicks it.
fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, &format!("{id} is drawn"), |cx| present(cx, id));
    settle(cx);
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

/// `text` typed in the field of the box `id`.
fn type_in(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, text: &str) {
    click(shell, cx, id);
    cx.simulate_input(text);
    settle(cx);
}

/// Waits until the element's label holds `text`.
fn shows(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, text: &str) {
    until(shell, cx, &format!("{id} says {text}"), |cx| {
        label(cx, id).is_some_and(|said| said.contains(text))
    });
}

/// Waits until the element is gone, what folds away having folded.
fn gone(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, &format!("{id} is gone"), |cx| {
        settle(cx);
        !present(cx, id)
    });
}

/// Whether one of the tags of the row `row` says `text`.
fn tagged(cx: &mut VisualTestContext, row: &str, text: &str) -> bool {
    (0..8).any(|n| label(cx, &format!("{row}-tag-{n}")).as_deref() == Some(text))
}

/// The window on `app`'s Memory tab.
fn memory_tab<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    click(&shell, cx, "project-app");
    click(&shell, cx, "project-tabs-memory");
    until(&shell, cx, "the tab shows", |cx| {
        present(cx, "memory-entries-title")
    });
    (shell, cx)
}

/// `text` searched: typed in the tab's search field, after what it held is cleared.
fn search(shell: &Entity<Shell>, cx: &mut VisualTestContext, text: &str) {
    if present(cx, "memory-search-clear") {
        click(shell, cx, "memory-search-clear");
    }
    type_in(shell, cx, "memory-search", text);
}

#[gpui_kit::test]
fn the_memory_tab_follows_routines_while_the_memory_is_on(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    click(&shell, cx, "project-app");
    until(&shell, cx, "the tab shows", |cx| {
        present(cx, "project-tabs-memory")
    });
    assert!(
        top(cx, "project-tabs-memory") == top(cx, "project-tabs-routines"),
        "on the line of the tabs"
    );
    let x = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, _| f32::from(window.find(id.to_owned()).bounds().origin.x))
    };
    assert!(x(cx, "project-tabs-memory") > x(cx, "project-tabs-routines"));

    // Off in the project, the tab goes; on again, it is back.
    user.call("memory.set", json!({"project": "app", "on": false}))
        .unwrap();
    gone(&shell, cx, "project-tabs-memory");
    user.call("memory.set", json!({"project": "app", "on": true}))
        .unwrap();
    until(&shell, cx, "the tab is back", |cx| {
        present(cx, "project-tabs-memory")
    });
    // Off on the machine, too.
    user.call("memory.set", json!({"on": false})).unwrap();
    gone(&shell, cx, "project-tabs-memory");
}

#[gpui_kit::test]
fn the_entries_are_grouped_by_day_newest_first(cx: &mut TestAppContext) {
    let user = user();
    let older = write(
        &user,
        "memo",
        "The staging database is reset on Mondays",
        json!({"at": "2026-11-10T09:00:00Z"}),
    );
    let newer = write(
        &user,
        "memo",
        "Uploads retry with a fixed backoff",
        json!({"at": "2026-11-12T14:03:00Z"}),
    );
    let (shell, cx) = memory_tab(&user, cx);
    let older_row = format!("memory-entry-{older}");
    let newer_row = format!("memory-entry-{newer}");
    shows(&shell, cx, &newer_row, "Uploads retry");
    shows(&shell, cx, &older_row, "The staging database");
    assert!(
        top(cx, &newer_row) < top(cx, &older_row),
        "the newest first"
    );
    // Each under its day.
    shows(&shell, cx, "memory-day-2026-11-12-title", "12 Nov 2026");
    shows(&shell, cx, "memory-day-2026-11-10-title", "10 Nov 2026");
    assert!(top(cx, "memory-day-2026-11-12") < top(cx, &newer_row));
    assert!(top(cx, &newer_row) < top(cx, "memory-day-2026-11-10"));
    // Its type and its author on its row.
    assert!(tagged(cx, &newer_row, "memo"));
    shows(&shell, cx, &format!("{newer_row}-line"), "You");

    // One written now comes at the top, under today.
    let new = write(&user, "memo", "Releases go out on Thursdays", json!({}));
    let new_row = format!("memory-entry-{new}");
    shows(&shell, cx, &new_row, "Releases go out");
    assert!(top(cx, &new_row) < top(cx, &newer_row));
}

#[gpui_kit::test]
fn the_scope_filter_shows_the_project_the_global_or_both(cx: &mut TestAppContext) {
    let user = user();
    let mine = write(
        &user,
        "memo",
        "The staging database is reset on Mondays",
        json!({}),
    );
    let global = write(
        &user,
        "memo",
        "Answers are short",
        json!({"scope": "global"}),
    );
    let (shell, cx) = memory_tab(&user, cx);
    let (mine_row, global_row) = (
        format!("memory-entry-{mine}"),
        format!("memory-entry-{global}"),
    );
    // Both, by default: the global entry with its chip.
    shows(&shell, cx, &mine_row, "staging");
    shows(&shell, cx, &global_row, "Answers are short");
    until(&shell, cx, "the global chip", |cx| {
        tagged(cx, &global_row, "Global")
    });
    assert!(!tagged(cx, &mine_row, "Global"));

    click(&shell, cx, "memory-scope-project");
    gone(&shell, cx, &global_row);
    assert!(present(cx, &mine_row));
    click(&shell, cx, "memory-scope-global");
    gone(&shell, cx, &mine_row);
    shows(&shell, cx, &global_row, "Answers are short");
    click(&shell, cx, "memory-scope-both");
    shows(&shell, cx, &mine_row, "staging");
    shows(&shell, cx, &global_row, "Answers are short");
}

#[gpui_kit::test]
fn the_search_finds_an_entry_by_its_words(cx: &mut TestAppContext) {
    let user = user();
    let backoff = write(
        &user,
        "memo",
        "Uploads retry with a fixed backoff",
        json!({}),
    );
    let staging = write(
        &user,
        "memo",
        "The staging database is reset on Mondays",
        json!({}),
    );
    let (shell, cx) = memory_tab(&user, cx);
    shows(&shell, cx, &format!("memory-entry-{staging}"), "staging");
    search(&shell, cx, "backoff");
    gone(&shell, cx, &format!("memory-entry-{staging}"));
    shows(&shell, cx, &format!("memory-entry-{backoff}"), "backoff");
    // Nothing found says so, and what it searched.
    search(&shell, cx, "kubernetes");
    shows(&shell, cx, "memory-none", "kubernetes");
}

#[gpui_kit::test]
fn a_row_unfolds_to_the_entry_whole_with_its_sources(cx: &mut TestAppContext) {
    let user = user();
    let id = write(
        &user,
        "decision",
        "A fixed backoff of 20 s for the upload retry",
        json!({"body": "Kept until we move off the storage API.",
            "fields": {"why": "the storage API limits each key to 30 requests a minute",
                "set_aside": "an exponential backoff"},
            "sources": [{"kind": "ticket", "value": "#208"}]}),
    );
    let (shell, cx) = memory_tab(&user, cx);
    let row = format!("memory-entry-{id}");
    shows(&shell, cx, &row, "A fixed backoff");
    assert!(!present(cx, &format!("{row}-body")), "folded at first");
    click(&shell, cx, &row);
    shows(&shell, cx, &format!("{row}-body"), "Kept until we move off");
    shows(
        &shell,
        cx,
        &format!("{row}-field-why"),
        "30 requests a minute",
    );
    shows(&shell, cx, &format!("{row}-field-set_aside"), "exponential");
    shows(&shell, cx, &format!("{row}-source-0"), "#208");
    // Folded again by a second click.
    click(&shell, cx, &row);
    gone(&shell, cx, &format!("{row}-body"));
}

#[gpui_kit::test]
fn an_entry_is_pinned_and_unpinned_from_its_row(cx: &mut TestAppContext) {
    let user = user();
    let id = write(&user, "memo", "Releases go out on Thursdays", json!({}));
    let (shell, cx) = memory_tab(&user, cx);
    let row = format!("memory-entry-{id}");
    click(&shell, cx, &row);
    shows(&shell, cx, &format!("{row}-pin"), "Pin");
    click(&shell, cx, &format!("{row}-pin"));
    until(&shell, cx, "it is pinned", |_| {
        entry(&user, &id)["pinned"] == true
    });
    until(&shell, cx, "its mark", |cx| tagged(cx, &row, "pinned"));
    shows(&shell, cx, &format!("{row}-pin"), "Unpin");
    click(&shell, cx, &format!("{row}-pin"));
    until(&shell, cx, "it is unpinned", |_| {
        entry(&user, &id)["pinned"] == false
    });
    until(&shell, cx, "its mark goes", |cx| {
        settle(cx);
        !tagged(cx, &row, "pinned")
    });
}

#[gpui_kit::test]
fn an_entry_is_edited_in_a_dialog(cx: &mut TestAppContext) {
    let user = user();
    let id = write(&user, "memo", "Releases go out on Thursdays", json!({}));
    let (shell, cx) = memory_tab(&user, cx);
    let row = format!("memory-entry-{id}");
    click(&shell, cx, &row);
    click(&shell, cx, &format!("{row}-edit"));
    until(&shell, cx, "the dialog opens", |cx| {
        present(cx, "memory-entry-form")
    });
    let title = shell
        .read_with(cx, |s, cx| {
            let page = s.main().read(cx).project_page()?.clone();
            let form = page.read(cx).memory().read(cx).form().clone();
            form.read(cx).title_field().cloned()
        })
        .expect("the form's title");
    cx.update(|window, cx| {
        title.update(cx, |f, cx| {
            f.set_value("Releases go out on Thursdays and Mondays", window, cx)
        })
    });
    settle(cx);
    click(&shell, cx, "memory-form-save");
    until(&shell, cx, "the entry is edited", |_| {
        let entry = entry(&user, &id);
        entry["title"] == "Releases go out on Thursdays and Mondays" && entry["corrected"] == true
    });
    shows(&shell, cx, &row, "and Mondays");
}

/// `app`'s Memory tab as it is shown.
fn memory_of(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<flottille_window::memory::MemoryTab> {
    shell.read_with(cx, |s, cx| {
        let page = s.main().read(cx).project_page().unwrap().read(cx);
        page.memory().clone()
    })
}

/// Clicks `id` with no answer read: the window reads one only as it is polled.
fn press(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
}

/// Waits for the toast whose title holds `text`.
fn toasted(shell: &Entity<Shell>, cx: &mut VisualTestContext, text: &str) {
    until(shell, cx, &format!("the toast {text}"), |cx| {
        shell.read_with(cx, |s, cx| {
            let mut toasts = s.toasts().read(cx).toasts();
            toasts.any(|toast| toast.title().contains(text))
        })
    });
}

#[gpui_kit::test]
fn a_late_save_does_not_close_an_entry_form_opened_since(cx: &mut TestAppContext) {
    let user = user();
    user.call("memory.set", json!({"project": "app", "private": ["Acme"]}))
        .unwrap();
    let id = write(
        &user,
        "memo",
        "Answers are short",
        json!({"scope": "global"}),
    );
    let (shell, cx) = memory_tab(&user, cx);
    let form = memory_of(&shell, cx).read_with(cx, |tab, _| tab.form().clone());
    // A new entry kept, then a global entry refused: it names the project.
    let edited = flottille_window::memory::Entry::of(&entry(&user, &id)).unwrap();
    for (typed, said) in [
        ("The staging database is reset", "is in the memory"),
        ("Acme resets its staging", "was not kept as you wrote it"),
    ] {
        form.update_in(cx, |form, window, cx| match said {
            "is in the memory" => form.open_new(Vec::new(), window, cx),
            _ => form.open_edit(&edited, window, cx),
        });
        let title = form.read_with(cx, |form, _| form.title_field().cloned().unwrap());
        title.update_in(cx, |field, window, cx| field.set_value(typed, window, cx));
        settle(cx);
        press(cx, "memory-form-save");
        form.update_in(cx, |form, window, cx| {
            assert!(form.is_open(), "the answer waits");
            form.open_new(Vec::new(), window, cx);
        });
        title.update_in(cx, |field, window, cx| {
            field.set_value("Typed since", window, cx)
        });
        toasted(&shell, cx, said);
        assert!(form.read_with(cx, |form, _| form.is_open()));
        let kept = title.read_with(cx, |field, _| field.value().to_string());
        assert_eq!(kept, "Typed since");
        assert!(!present(cx, "memory-form-problem"));
    }
}

#[gpui_kit::test]
fn a_late_move_does_not_close_the_move_of_another_entry(cx: &mut TestAppContext) {
    let user = user();
    user.call("memory.set", json!({"project": "app", "private": ["Acme"]}))
        .unwrap();
    let ids = ["Answers are short", "Acme resets its staging", "Another"]
        .map(|title| write(&user, "memo", title, json!({})));
    let [fine, named, other] =
        ids.map(|id| flottille_window::memory::Entry::of(&entry(&user, &id)).unwrap());
    let (shell, cx) = memory_tab(&user, cx);
    let mover = memory_of(&shell, cx).read_with(cx, |tab, _| tab.mover().clone());
    // One moved, one refused: it names the project.
    for (asked, said) in [(&fine, "is moved"), (&named, "was not moved")] {
        // Its first place is the global memory.
        mover.update(cx, |mover, cx| {
            mover.open(asked, Vec::new(), Vec::new(), cx)
        });
        settle(cx);
        press(cx, "memory-move-save");
        mover.update(cx, |mover, cx| {
            assert!(mover.is_open(), "the answer waits");
            mover.open(&other, Vec::new(), Vec::new(), cx);
        });
        toasted(&shell, cx, said);
        assert!(mover.read_with(cx, |mover, _| mover.is_open()));
        assert!(!present(cx, "memory-move-problem"));
    }
}

#[gpui_kit::test]
fn an_entry_moved_to_global_says_why_when_it_names_the_project(cx: &mut TestAppContext) {
    let user = user();
    let fine = write(&user, "memo", "Answers are short", json!({}));
    user.call("memory.set", json!({"project": "app", "private": ["Acme"]}))
        .unwrap();
    let named = write(
        &user,
        "memo",
        "Acme resets its staging on Mondays",
        json!({}),
    );
    let (shell, cx) = memory_tab(&user, cx);

    // What names the project is refused, saying why, and the dialog stays.
    let row = format!("memory-entry-{named}");
    click(&shell, cx, &row);
    click(&shell, cx, &format!("{row}-more"));
    click(&shell, cx, "memory-entry-move");
    until(&shell, cx, "the dialog opens", |cx| {
        present(cx, "memory-move-form")
    });
    click(&shell, cx, "memory-move-to");
    click(&shell, cx, "memory-move-to-global");
    click(&shell, cx, "memory-move-save");
    shows(&shell, cx, "memory-move-problem", "names");
    assert!(present(cx, "memory-move-form"));
    cx.simulate_keystrokes("escape");
    gone(&shell, cx, "memory-move-form");

    // What names nothing goes, and leaves the project's list when only the project is shown.
    click(&shell, cx, "memory-scope-project");
    let row = format!("memory-entry-{fine}");
    click(&shell, cx, &row);
    click(&shell, cx, &format!("{row}-more"));
    click(&shell, cx, "memory-entry-move");
    click(&shell, cx, "memory-move-to");
    click(&shell, cx, "memory-move-to-global");
    click(&shell, cx, "memory-move-save");
    until(&shell, cx, "it is global", |_| {
        user.call("memory.list", json!({})).unwrap()["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["title"] == "Answers are short")
    });
    gone(&shell, cx, &row);
}

#[gpui_kit::test]
fn an_entry_is_removed_after_its_confirmation(cx: &mut TestAppContext) {
    let user = user();
    let id = write(&user, "memo", "Releases go out on Thursdays", json!({}));
    let (shell, cx) = memory_tab(&user, cx);
    let row = format!("memory-entry-{id}");
    click(&shell, cx, &row);
    click(&shell, cx, &format!("{row}-more"));
    click(&shell, cx, "memory-entry-remove");
    until(&shell, cx, "the confirmation", |cx| {
        present(cx, "memory-remove-confirm-action")
    });
    click(&shell, cx, "memory-remove-confirm-action");
    until(&shell, cx, "the entry is removed", |_| {
        user.call("memory.show", json!({"id": id})).is_err()
    });
    gone(&shell, cx, &row);
}

#[gpui_kit::test]
fn a_recorded_entry_is_removed_never_edited_nor_moved(cx: &mut TestAppContext) {
    let user = user();
    user.fake_script(json!({"turns": [{"when": "HELLO", "do": [{"say": "hi"}]}]}));
    user.call("agent.run", json!({"project": "app", "message": "HELLO"}))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(25);
    let recorded = loop {
        let listed = user
            .call("memory.list", json!({"project": "app", "type": "session"}))
            .unwrap();
        if let Some(id) = listed["entries"][0]["id"].as_str() {
            break id.to_owned();
        }
        assert!(Instant::now() < deadline, "the session is never recorded");
        std::thread::sleep(Duration::from_millis(50));
    };
    let (shell, cx) = memory_tab(&user, cx);
    let row = format!("memory-entry-{recorded}");
    shows(&shell, cx, &format!("{row}-line"), "Flottille");
    click(&shell, cx, &row);
    until(&shell, cx, "its actions", |cx| {
        present(cx, &format!("{row}-pin"))
    });
    assert!(!present(cx, &format!("{row}-edit")), "never edited");
    click(&shell, cx, &format!("{row}-more"));
    assert!(present(cx, "memory-entry-remove"));
    assert!(!present(cx, "memory-entry-move"), "never moved");
}

#[gpui_kit::test]
fn a_new_entry_is_written_from_the_tab(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = memory_tab(&user, cx);
    click(&shell, cx, "memory-new");
    until(&shell, cx, "the dialog opens", |cx| {
        present(cx, "memory-entry-form")
    });
    type_in(
        &shell,
        cx,
        "memory-form-title-box",
        "The staging database is reset on Mondays",
    );
    click(&shell, cx, "memory-form-save");
    let deadline = Instant::now() + Duration::from_secs(25);
    let id = loop {
        let listed = user
            .call("memory.list", json!({"project": "app", "type": "memo"}))
            .unwrap();
        if let Some(id) = listed["entries"][0]["id"].as_str() {
            break id.to_owned();
        }
        assert!(Instant::now() < deadline, "the entry is never written");
        std::thread::sleep(Duration::from_millis(50));
    };
    let written = entry(&user, &id);
    assert_eq!(written["by"], "user");
    assert_eq!(written["scope"], "project");
    shows(
        &shell,
        cx,
        &format!("memory-entry-{id}"),
        "staging database",
    );
}

#[gpui_kit::test]
fn copy_to_my_rules_adds_a_global_entry_to_yours_and_a_project_entry_to_its_project(
    cx: &mut TestAppContext,
) {
    let user = user();
    user.call("rules.set", json!({"text": "Answer in English."}))
        .unwrap();
    let global = write(
        &user,
        "memo",
        "Commits are squashed at the merge, never by hand",
        json!({"scope": "global"}),
    );
    let local = write(
        &user,
        "memo",
        "Uploads retry with a fixed backoff",
        json!({}),
    );
    let (shell, cx) = memory_tab(&user, cx);
    for id in [&global, &local] {
        let row = format!("memory-entry-{id}");
        click(&shell, cx, &row);
        click(&shell, cx, &format!("{row}-more"));
        click(&shell, cx, "memory-entry-copy");
    }
    until(&shell, cx, "both are copied", |_| {
        let yours = user.call("rules.show", json!({})).unwrap();
        let app = user.call("rules.show", json!({"project": "app"})).unwrap();
        yours["added"] == "Commits are squashed at the merge, never by hand"
            && app["added"] == "Uploads retry with a fixed backoff"
    });
    // The user's own text is theirs, untouched.
    let yours = user.call("rules.show", json!({})).unwrap();
    assert_eq!(yours["text"], "Answer in English.");
    assert!(!yours["added"].as_str().unwrap().contains("Uploads"));
}

#[gpui_kit::test]
fn the_projects_switch_and_private_words_are_in_its_settings(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    click(&shell, cx, "project-app");
    click(&shell, cx, "project-settings");
    click(&shell, cx, "project-settings-tabs-instructions");
    shows(
        &shell,
        cx,
        "project-memory-on",
        "Keep the memory of the work",
    );
    shows(&shell, cx, "project-memory-private-value", "None");

    click(&shell, cx, "project-memory-private-edit");
    until(&shell, cx, "the dialog opens", |cx| {
        present(cx, "project-memory-private-form")
    });
    type_in(
        &shell,
        cx,
        "project-memory-private-words-box",
        "Acme, Orbit",
    );
    click(&shell, cx, "project-memory-private-save");
    until(&shell, cx, "the words are kept", |_| {
        user.call("memory.settings", json!({"project": "app"}))
            .unwrap()["project"]["private"]
            == json!(["Acme", "Orbit"])
    });
    shows(&shell, cx, "project-memory-private-value", "Acme, Orbit");

    click(&shell, cx, "project-memory-on");
    until(&shell, cx, "the memory is off in the project", |_| {
        user.call("memory.settings", json!({"project": "app"}))
            .unwrap()["project"]["on"]
            == false
    });
}

#[gpui_kit::test]
fn a_long_memory_entry_stays_inside_its_card(cx: &mut TestAppContext) {
    let user = user();
    let id = write(
        &user,
        "decision",
        guard::UNBROKEN,
        json!({"body": guard::SPACED, "fields": {"why": guard::UNBROKEN,
            "set_aside": guard::SPACED}}),
    );
    let (shell, cx) = memory_tab(&user, cx);
    let row = format!("memory-entry-{id}");
    click(&shell, cx, &row);
    until(&shell, cx, "the entry unfolds", |cx| {
        present(cx, &format!("{row}-body"))
    });
    cx.simulate_resize(size(px(360.), px(2400.)));
    settle(cx);
    guard::assert_stays_inside(&shell, cx, format!("{row}-card"));
}

#[gpui_kit::test]
fn what_was_copied_shows_under_the_rules_and_is_edited_there(cx: &mut TestAppContext) {
    let user = user();
    user.call("rules.append", json!({"text": "Answers are short."}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    click(&shell, cx, "settings");
    shows(&shell, cx, "rules-added-label-", "Added from the memory");
    let field = shell
        .read_with(cx, |s, cx| {
            let page = s.main().read(cx).settings_page()?.clone();
            page.read(cx).rules().read(cx).added_field().cloned()
        })
        .expect("the added part's field");
    until(&shell, cx, "it holds what was copied", |cx| {
        field.read_with(cx, |f, _| f.value() == "Answers are short.")
    });
    cx.update(|window, cx| {
        field.update(cx, |f, cx| {
            f.set_value("Answers are short and in English.", window, cx)
        })
    });
    click(&shell, cx, "rules-added-save-");
    until(&shell, cx, "the edit is kept", |_| {
        user.call("rules.show", json!({})).unwrap()["added"] == "Answers are short and in English."
    });
    // The default still applies above it: no rules file was written.
    assert!(!user.path("config/flottille/rules.md").exists());
}

#[gpui_kit::test]
fn a_list_longer_than_a_page_says_its_total_and_shows_more(cx: &mut TestAppContext) {
    let user = user();
    let page = flottille_window::memory::tab::PAGE;
    for n in 0..page + 7 {
        write(&user, "memo", &format!("Memo number {n}"), json!({}));
    }
    let (shell, cx) = memory_tab(&user, cx);
    let read = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_page()
                .map_or(0, |page| page.read(cx).memory().read(cx).entries().len())
        })
    };
    until(&shell, cx, "the first page", |cx| read(cx) == page);
    // Tall enough for the whole first page, and the "Show more" under it.
    cx.simulate_resize(size(px(1280.), px(12000.)));
    settle(cx);
    // The count is every page's, not the rows read so far.
    shows(&shell, cx, "memory-entries-count", &(page + 7).to_string());
    click(&shell, cx, "memory-more");
    until(&shell, cx, "the next page", |cx| read(cx) == page + 7);
    until(&shell, cx, "nothing more to show", |cx| {
        settle(cx);
        !present(cx, "memory-more")
    });
}

#[gpui_kit::test]
fn the_author_filter_asks_the_daemon_for_whole_results(cx: &mut TestAppContext) {
    let user = user();
    let page = flottille_window::memory::tab::PAGE;
    // More of the user's own than a page, then one recorded by Flottille, the newest.
    for n in 0..page + 3 {
        write(&user, "memo", &format!("Memo number {n}"), json!({}));
    }
    user.fake_script(json!({"turns": [{"when": "HELLO", "do": [{"say": "hi"}]}]}));
    user.call("agent.run", json!({"project": "app", "message": "HELLO"}))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(25);
    while user
        .call("memory.list", json!({"project": "app", "by": "flottille"}))
        .unwrap()["total"]
        == 0
    {
        assert!(Instant::now() < deadline, "the session is never recorded");
        std::thread::sleep(Duration::from_millis(50));
    }
    let (shell, cx) = memory_tab(&user, cx);
    click(&shell, cx, "memory-author-filter");
    click(&shell, cx, "memory-author-filter-flottille");
    shows(&shell, cx, "memory-entries-count", "1");
    click(&shell, cx, "memory-author-filter");
    click(&shell, cx, "memory-author-filter-user");
    shows(&shell, cx, "memory-entries-count", &(page + 3).to_string());
}

/// A session of `app` whose first turn ended: its id.
fn session(user: &User) -> String {
    user.fake_script(json!({"turns": [{"when": "HELLO", "do": [{"say": "hi"}]}]}));
    let id = user
        .call("agent.run", json!({"project": "app", "message": "HELLO"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let deadline = Instant::now() + Duration::from_secs(25);
    while user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] != "idle" {
        assert!(Instant::now() < deadline, "its first turn never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    id
}

#[gpui_kit::test]
fn a_source_opens_its_session_and_a_ticket_its_list(cx: &mut TestAppContext) {
    let user = user();
    let agent = session(&user);
    let id = write(
        &user,
        "memo",
        "The retry was chosen in that session",
        json!({"sources": [{"kind": "session", "value": agent},
            {"kind": "ticket", "value": "#208"}]}),
    );
    let (shell, cx) = memory_tab(&user, cx);
    let row = format!("memory-entry-{id}");
    click(&shell, cx, &row);
    // The ticket: the project's list of tickets, where its detail opens when the forge has it.
    click(&shell, cx, &format!("{row}-source-1"));
    until(&shell, cx, "the tickets are shown", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).project_page().is_some_and(|page| {
                page.read(cx).tab() == flottille_window::project::PageTab::Lists
            })
        })
    });
    // The session: its page.
    // Back on the tab, the row is still unfolded.
    click(&shell, cx, "project-tabs-memory");
    click(&shell, cx, &format!("{row}-source-0"));
    until(&shell, cx, "the session's page", |cx| {
        shell.read_with(cx, |s, _| {
            s.selected() == Some(&flottille_window::shell::Selection::Session(agent.clone()))
        })
    });
}

#[gpui_kit::test]
fn a_link_opens_the_row_of_the_entry_it_names(cx: &mut TestAppContext) {
    let user = user();
    let why = json!({"why": "the storage API limits each key", "set_aside": "nothing"});
    let old = write(
        &user,
        "decision",
        "An exponential backoff for the retry",
        json!({"fields": why}),
    );
    let new = write(
        &user,
        "decision",
        "A fixed backoff of 20 s for the retry",
        json!({"replaces": old, "fields": why}),
    );
    let (shell, cx) = memory_tab(&user, cx);
    let row = format!("memory-entry-{new}");
    click(&shell, cx, &row);
    shows(&shell, cx, &format!("{row}-link-0"), "Replaces");
    click(&shell, cx, &format!("{row}-link-0"));
    until(&shell, cx, "the replaced entry unfolds", |cx| {
        present(cx, &format!("memory-entry-{old}-pin"))
    });
}

#[gpui_kit::test]
fn an_entry_s_revisions_unfold_from_its_row(cx: &mut TestAppContext) {
    let user = user();
    let id = write(&user, "memo", "Releases go out on Thursdays", json!({}));
    user.call(
        "memory.edit",
        json!({"id": id, "title": "Releases go out on Mondays"}),
    )
    .unwrap();
    let (shell, cx) = memory_tab(&user, cx);
    let row = format!("memory-entry-{id}");
    click(&shell, cx, &row);
    assert!(
        !present(cx, &format!("{row}-revision-0")),
        "folded at first"
    );
    click(&shell, cx, &format!("{row}-revisions"));
    shows(
        &shell,
        cx,
        &format!("{row}-revision-0"),
        "Releases go out on Thursdays",
    );
}

#[gpui_kit::test]
fn an_entry_recorded_now_unfolds_at_the_top_of_today(cx: &mut TestAppContext) {
    let user = user();
    let earlier = write(&user, "memo", "Releases go out on Thursdays", json!({}));
    let (shell, cx) = memory_tab(&user, cx);
    shows(&shell, cx, &format!("memory-entry-{earlier}"), "Releases");
    settle(cx);
    let now = write(
        &user,
        "memo",
        "The staging database is reset on Mondays",
        json!({}),
    );
    let row = format!("memory-entry-{now}");
    until(&shell, cx, "the new row comes", |cx| present(cx, &row));
    // It unfolds into the list: the window draws its motion.
    assert!(
        cx.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "it arrives with motion"
    );
    settle(cx);
    assert!(top(cx, &row) < top(cx, &format!("memory-entry-{earlier}")));
}

#[gpui_kit::test]
fn a_next_page_that_fails_keeps_the_entries_shown(cx: &mut TestAppContext) {
    let user = user();
    let page = flottille_window::memory::tab::PAGE;
    for n in 0..page + 2 {
        write(&user, "memo", &format!("Memo number {n}"), json!({}));
    }
    let (shell, cx) = memory_tab(&user, cx);
    let tab = shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .project_page()
            .unwrap()
            .read(cx)
            .memory()
            .clone()
    });
    until(&shell, cx, "the first page", |cx| {
        tab.read_with(cx, |tab, _| tab.entries().len()) == page
    });
    // The daemon fails the next page, as a link lost on the way would.
    tab.update_in(cx, |tab, window, cx| {
        let asked = tab.read_number();
        tab.answered(
            flottille_window::memory::tab::Then::Listed { asked, more: true },
            Err("the daemon stopped".into()),
            window,
            cx,
        )
    });
    settle(cx);
    assert_eq!(tab.read_with(cx, |tab, _| tab.entries().len()), page);
    assert!(
        tab.read_with(cx, |tab, _| tab.has_more()),
        "Show more stays to try again"
    );
    let first = tab.read_with(cx, |tab, _| tab.entries()[0].id.clone());
    assert!(present(cx, &format!("memory-entry-{first}")));
}

#[gpui_kit::test]
fn saving_the_rules_keeps_what_is_typed_unsaved_in_the_added_part(cx: &mut TestAppContext) {
    let user = user();
    user.call("rules.append", json!({"text": "Answers are short."}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    click(&shell, cx, "settings");
    shows(&shell, cx, "rules-added-label-", "Added from the memory");
    let (text, added) = shell
        .read_with(cx, |s, cx| {
            let page = s.main().read(cx).settings_page()?.clone();
            let editor = page.read(cx).rules().read(cx);
            Some((editor.field()?.clone(), editor.added_field()?.clone()))
        })
        .expect("the rules' fields");
    until(&shell, cx, "the added part is read", |cx| {
        added.read_with(cx, |f, _| f.value() == "Answers are short.")
    });
    // Typed in both; only the text is saved.
    cx.update(|window, cx| {
        added.update(cx, |f, cx| {
            f.set_value("Answers are short and precise.", window, cx)
        });
        text.update(cx, |f, cx| f.set_value("Answer in English.", window, cx));
    });
    settle(cx);
    click(&shell, cx, "rules-save-");
    until(&shell, cx, "the text is saved", |_| {
        user.call("rules.show", json!({})).unwrap()["text"] == "Answer in English."
    });
    settle(cx);
    assert_eq!(
        added.read_with(cx, |f, _| f.value().to_string()),
        "Answers are short and precise.",
        "what was typed in the added part stays, unsaved"
    );
    assert_eq!(
        user.call("rules.show", json!({})).unwrap()["added"],
        "Answers are short."
    );
}
