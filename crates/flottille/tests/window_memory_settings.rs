//! The memory's tab of Settings (`docs/memory.md`, "In the window", #1906), on GPUI's test
//! platform in front of a real daemon in temporary folders, its providers the fake ones: the
//! switch, what a session is given, how long it is kept, the memory writer's model and the notes
//! waiting with File now, the types (New type, Edit, Retire) and the global entries. No window
//! opens on a screen, no real agent runs.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// A user whose providers are the fake ones, Claude offering two models, the smallest first.
fn user() -> User {
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_LIST_MODELS", "1");
    user.provider_script(
        "claude",
        json!({"models": ["haiku", "fake-large"], "efforts": ["low", "high"]}),
    );
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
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

/// Waits for the element to be drawn, then clicks it.
fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, &format!("{id} is drawn"), |cx| present(cx, id));
    settle(cx);
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

/// `text` typed in the field of the box `id`, after what it held.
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

/// The field `id` of the memory's tab says `text`, whatever it said.
fn set(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, text: &str) {
    let field = shell
        .read_with(cx, |s, cx| {
            let page = s.main().read(cx).settings_page()?.clone();
            page.read(cx).memory().read(cx).input(id)
        })
        .unwrap_or_else(|| panic!("no field {id}"));
    cx.update(|window, cx| field.update(cx, |f, cx| f.set_value(text, window, cx)));
    settle(cx);
}

fn settings(user: &User) -> Value {
    user.call("memory.settings", json!({})).unwrap()
}

fn types(user: &User) -> Vec<Value> {
    user.call("memory.types", json!({})).unwrap()["types"]
        .as_array()
        .unwrap()
        .clone()
}

/// Waits until the tab has read the daemon's settings: its values are shown, not "…".
fn read_in(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shows(shell, cx, "memory-keep-recorded", "days");
}

/// The window on Settings' Memory tab.
fn memory_tab<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    click(&shell, cx, "settings");
    click(&shell, cx, "settings-tabs-memory");
    until(&shell, cx, "the memory's switch shows", |cx| {
        present(cx, "memory-on")
    });
    read_in(&shell, cx);
    (shell, cx)
}

#[gpui_kit::test]
fn the_memory_is_a_tab_of_settings_after_features(cx: &mut TestAppContext) {
    let keys: Vec<&str> = flottille_window::settings::SECTIONS
        .iter()
        .map(|(key, _)| *key)
        .collect();
    let features = keys.iter().position(|key| *key == "features").unwrap();
    assert_eq!(keys[features + 1], "memory", "{keys:?}");

    let user = user();
    let (shell, cx) = memory_tab(&user, cx);
    shows(&shell, cx, "memory-on", "Keep the memory of the work");
    for section in [
        "memory-given",
        "memory-keep",
        "memory-writer",
        "memory-types",
        "memory-global",
    ] {
        until(&shell, cx, &format!("the section {section} shows"), |cx| {
            present(cx, &format!("{section}-title"))
        });
    }
}

#[gpui_kit::test]
fn the_switch_turns_the_memory_off_and_folds_what_it_keeps(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = memory_tab(&user, cx);
    until(&shell, cx, "the sections show", |cx| {
        present(cx, "memory-keep-title")
    });
    click(&shell, cx, "memory-on");
    until(&shell, cx, "the memory is off", |_| {
        settings(&user)["on"] == false
    });
    until(&shell, cx, "the sections fold away", |cx| {
        settle(cx);
        !present(cx, "memory-keep-title") && !present(cx, "memory-writer-title")
    });
    click(&shell, cx, "memory-on");
    until(&shell, cx, "the memory is on", |_| {
        settings(&user)["on"] == true
    });
    until(&shell, cx, "the sections come back", |cx| {
        present(cx, "memory-keep-title")
    });
}

#[gpui_kit::test]
fn how_long_it_is_kept_is_edited_in_a_dialog(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = memory_tab(&user, cx);
    shows(&shell, cx, "memory-keep-recorded", "365 days");
    shows(&shell, cx, "memory-keep-written", "Until removed");
    click(&shell, cx, "memory-keep-edit");
    until(&shell, cx, "the dialog opens", |cx| {
        present(cx, "memory-keep-form")
    });
    // The recorded entries' days: 365 replaced by 90.
    set(&shell, cx, "memory-keep-recorded-days", "90");
    click(&shell, cx, "memory-keep-save");
    until(&shell, cx, "the days are kept", |_| {
        settings(&user)["keep"]["recorded_days"] == 90
    });
    shows(&shell, cx, "memory-keep-recorded", "90 days");
    until(&shell, cx, "the dialog closes", |cx| {
        settle(cx);
        !present(cx, "memory-keep-form")
    });
}

#[gpui_kit::test]
fn the_writers_model_is_the_memorys_own_choice(cx: &mut TestAppContext) {
    let user = user();
    let config = user.path("config/flottille");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("memory.toml"),
        "[writer]\nprovider = \"claude\"\nmodel = \"haiku\"\n",
    )
    .unwrap();
    let (shell, cx) = memory_tab(&user, cx);
    shows(&shell, cx, "memory-writer-choice-model", "Claude · haiku");
    // The models are offered once the daemon listed the providers' models.
    until(&shell, cx, "Claude's models are known", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).settings_page().is_some_and(|page| {
                page.read(cx)
                    .providers()
                    .get("claude")
                    .is_some_and(|claude| claude.models.as_ref().is_some_and(|m| m.len() > 1))
            })
        })
    });
    click(&shell, cx, "memory-writer-choice-model");
    click(&shell, cx, "memory-writer-choice-model-claude-fake-large");
    until(&shell, cx, "the writer is chosen", |_| {
        let writer = &settings(&user)["writer"];
        writer["model"] == "fake-large" && writer["picked"] == false
    });
    shows(
        &shell,
        cx,
        "memory-writer-choice-model",
        "Claude · fake-large",
    );
}

#[gpui_kit::test]
fn the_notes_waiting_say_why_and_file_now_files_them(cx: &mut TestAppContext) {
    // The fake agent plays the sessions and the memory writer, as in the daemon's own tests.
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user.fake_script(json!({"turns": [
        // The writer's turns first: its prompt holds the note, and so the word NOTE.
        {"when": "File the notes of this batch", "times": 1, "do": [],
            "error": "the model is overloaded"},
        {"when": "File the notes of this batch", "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "write", "type": "lesson",
                "scope": "project", "title": "The fake storage server is built first",
                "notes": ["N-1"]}}}]},
        {"when": "NOTE", "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "note",
                "text": "Build the fake storage server first"}}},
            {"say": "noted"}]}
    ]}));
    let config = user.path("config/flottille");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("memory.toml"),
        "[writer]\nprovider = \"claude\"\n",
    )
    .unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call("agent.run", json!({"project": "app", "message": "NOTE"}))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !user.call("memory.notes", json!({})).unwrap()["projects"]["app"]["why"]
        .as_str()
        .is_some_and(|why| why.contains("overloaded"))
    {
        assert!(Instant::now() < deadline, "the batch never failed");
        std::thread::sleep(Duration::from_millis(50));
    }

    let (shell, cx) = memory_tab(&user, cx);
    shows(&shell, cx, "memory-notes-waiting", "1 note waiting");
    shows(&shell, cx, "memory-notes-why", "overloaded");
    click(&shell, cx, "memory-file-now");
    until(&shell, cx, "the note is filed", |_| {
        user.call("memory.notes", json!({})).unwrap()["notes"]
            .as_array()
            .is_some_and(Vec::is_empty)
    });
    until(&shell, cx, "the line folds away", |cx| {
        settle(cx);
        !present(cx, "memory-notes-waiting")
    });
}

#[gpui_kit::test]
fn a_type_is_added_edited_and_retired_in_the_memory_tab(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = memory_tab(&user, cx);
    // The built-in types are listed, each with its sentence and who defined it.
    shows(&shell, cx, "memory-type-decision", "decision");
    shows(
        &shell,
        cx,
        "memory-type-decision-line",
        "A choice that engages",
    );

    click(&shell, cx, "memory-type-new");
    until(&shell, cx, "the dialog opens", |cx| {
        present(cx, "memory-type-form")
    });
    type_in(&shell, cx, "memory-type-name-box", "runbook");
    type_in(
        &shell,
        cx,
        "memory-type-when-box",
        "How to run an operation by hand, step by step.",
    );
    click(&shell, cx, "memory-type-save");
    until(&shell, cx, "the type is added", |_| {
        types(&user).iter().any(|kind| kind["name"] == "runbook")
    });
    shows(
        &shell,
        cx,
        "memory-type-runbook-line",
        "How to run an operation",
    );

    // Its row opens its edit.
    click(&shell, cx, "memory-type-runbook");
    until(&shell, cx, "the dialog opens", |cx| {
        present(cx, "memory-type-form")
    });
    set(
        &shell,
        cx,
        "memory-type-when",
        "How to run an operation by hand, step by step. Kept short.",
    );
    click(&shell, cx, "memory-type-save");
    until(&shell, cx, "the sentence is kept", |_| {
        types(&user).iter().any(|kind| {
            kind["name"] == "runbook" && kind["when"].as_str().unwrap().ends_with("Kept short.")
        })
    });

    // Retire…, in its menu, asks first, once the dialog has gone.
    until(&shell, cx, "the dialog closes", |cx| {
        settle(cx);
        !present(cx, "memory-type-form")
    });
    click(&shell, cx, "memory-type-more-runbook");
    click(&shell, cx, "memory-type-retire");
    click(&shell, cx, "memory-type-retire-confirm-action");
    until(&shell, cx, "the type is retired", |_| {
        types(&user)
            .iter()
            .any(|kind| kind["name"] == "runbook" && kind["retired"] == true)
    });
    shows(&shell, cx, "memory-type-runbook-tag-0", "retired");
}

/// #2189: the types are read again whenever one changes, by whoever changed it: the menu the user
/// has open stays under their hand.
#[gpui_kit::test]
fn a_type_s_menu_stays_open_when_the_types_are_read_again(cx: &mut TestAppContext) {
    let user = user();
    let set = |name: &str, when: &str| {
        user.call("memory.type_set", json!({"name": name, "when": when}))
            .unwrap();
    };
    set("runbook", "How to run an operation by hand, step by step.");
    let (shell, cx) = memory_tab(&user, cx);
    click(&shell, cx, "memory-type-more-runbook");
    assert!(present(cx, "memory-type-retire"), "the menu is open");

    set("postmortem", "What an incident was, and what it taught.");
    set("runbook", "How to run an operation by hand. Kept short.");
    shows(&shell, cx, "memory-type-postmortem", "postmortem");
    shows(&shell, cx, "memory-type-runbook-line", "Kept short.");
    settle(cx);
    assert!(present(cx, "memory-type-retire"), "it is open still");

    // It opens the type as it is now.
    click(&shell, cx, "memory-type-edit");
    let said = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            let page = s.main().read(cx).settings_page()?.clone();
            let field = page.read(cx).memory().read(cx).input("memory-type-when")?;
            Some(field.read(cx).value().to_string())
        })
    };
    until(&shell, cx, "the dialog opens", |cx| {
        present(cx, "memory-type-form")
    });
    assert!(said(cx).is_some_and(|said| said.ends_with("Kept short.")));
}

#[gpui_kit::test]
fn the_global_entries_are_listed_in_the_memory_tab(cx: &mut TestAppContext) {
    let user = user();
    user.call(
        "memory.write",
        json!({"scope": "global", "type": "memo",
            "title": "Commits are squashed at the merge, never by hand"}),
    )
    .unwrap();
    let (shell, cx) = memory_tab(&user, cx);
    let id = user.call("memory.list", json!({})).unwrap()["entries"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    shows(
        &shell,
        cx,
        &format!("memory-global-{id}"),
        "Commits are squashed at the merge",
    );
    shows(&shell, cx, "memory-global-count", "1");
    // One written now comes into the list, unfolding.
    user.call(
        "memory.write",
        json!({"scope": "global", "type": "memo", "title": "Answers are short"}),
    )
    .unwrap();
    shows(&shell, cx, "memory-global-count", "2");
}

#[gpui_kit::test]
fn a_global_entry_says_whether_the_hub_has_it(cx: &mut TestAppContext) {
    use crate::remote::{Machine, TestHub, set_up};
    let user = user();
    let config = user.path("config/flottille");
    std::fs::create_dir_all(&config).unwrap();
    let pc = Machine::of(user);
    let id = pc
        .user
        .call(
            "memory.write",
            json!({"scope": "global", "type": "memo", "title": "Answers are short"}),
        )
        .unwrap()["entry"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let hub = TestHub::new();
    set_up(&hub, &pc);
    let (shell, cx) = memory_tab(&pc.user, cx);
    shows(&shell, cx, &format!("memory-global-{id}-hub"), "In the hub");
}

/// One frame of the window, with nothing the daemon said taken in.
fn frame(cx: &mut VisualTestContext) -> usize {
    cx.executor().advance_clock(Duration::from_millis(16));
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    asked
}

#[gpui_kit::test]
fn the_tab_s_cards_wait_as_skeletons_until_the_daemon_answers(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    click(&shell, cx, "settings");
    // Chosen, the tab asks the daemon; its answers are not taken in yet.
    cx.update(|window, cx| window.click("settings-tabs-memory", cx));
    for _ in 0..5 {
        frame(cx);
    }
    for skeleton in [
        "memory-given-card-skeleton",
        "memory-keep-card-skeleton",
        "memory-writer-card-skeleton",
        "memory-global-skeleton",
    ] {
        assert!(present(cx, skeleton), "{skeleton} while it waits");
    }
    assert!(!present(cx, "memory-keep-recorded"));
    // The answers in, the cards take their place.
    shows(&shell, cx, "memory-keep-recorded", "365 days");
    until(&shell, cx, "the skeletons go", |cx| {
        settle(cx);
        !present(cx, "memory-keep-card-skeleton") && !present(cx, "memory-global-skeleton")
    });
}

#[gpui_kit::test]
fn the_reason_notes_wait_unfolds_and_folds_away(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user.fake_script(json!({"turns": [
        {"when": "File the notes of this batch", "times": 1, "do": [],
            "error": "the model is overloaded"},
        {"when": "File the notes of this batch", "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "write", "type": "lesson",
                "scope": "project", "title": "The fake storage server is built first",
                "notes": ["N-1"]}}}]},
        {"when": "NOTE", "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "note",
                "text": "Build the fake storage server first"}}},
            {"say": "noted"}]}
    ]}));
    let config = user.path("config/flottille");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("memory.toml"),
        "[writer]\nprovider = \"claude\"\n",
    )
    .unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let (shell, cx) = memory_tab(&user, cx);
    settle(cx);
    assert!(!present(cx, "memory-notes-why"), "nothing waits yet");

    user.call("agent.run", json!({"project": "app", "message": "NOTE"}))
        .unwrap();
    until(&shell, cx, "the reason comes", |cx| {
        present(cx, "memory-notes-why")
    });
    // It unfolds and fades in: the window draws its motion.
    assert!(frame(cx) > 0, "it unfolds, never pops");
    shows(&shell, cx, "memory-notes-why", "overloaded");

    click(&shell, cx, "memory-file-now");
    until(&shell, cx, "the reason folds away", |cx| {
        settle(cx);
        !present(cx, "memory-notes-why")
    });
}

#[gpui_kit::test]
fn the_global_entries_show_more_than_a_page(cx: &mut TestAppContext) {
    let user = user();
    let page = flottille_window::memory::tab::PAGE;
    for n in 0..page + 3 {
        user.call(
            "memory.write",
            json!({"scope": "global", "type": "memo", "title": format!("Global memo {n}")}),
        )
        .unwrap();
    }
    let (shell, cx) = memory_tab(&user, cx);
    let read = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .settings_page()
                .map_or(0, |page| page.read(cx).memory().read(cx).global_len())
        })
    };
    until(&shell, cx, "the first page", |cx| read(cx) == page);
    shows(&shell, cx, "memory-global-count", &(page + 3).to_string());
    cx.simulate_resize(size(px(1280.), px(12000.)));
    settle(cx);
    click(&shell, cx, "memory-global-more");
    until(&shell, cx, "the next page", |cx| read(cx) == page + 3);
}

#[gpui_kit::test]
fn a_late_save_does_not_close_a_dialog_of_the_memory_opened_since(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = memory_tab(&user, cx);
    let memory = shell.read_with(cx, |s, cx| {
        let page = s.main().read(cx).settings_page().unwrap().read(cx);
        page.memory().clone()
    });
    // The window reads an answer only as it is polled.
    let save = |id: &'static str, cx: &mut VisualTestContext| {
        settle(cx);
        cx.update(|window, cx| window.click(id, cx));
    };
    let typed = |id: &'static str, cx: &mut VisualTestContext| {
        memory.read_with(cx, |m, cx| {
            m.input(id).unwrap().read(cx).value().to_string()
        })
    };

    // How long it is kept, then what a session is given opened before the answer; and the other
    // way round.
    memory.update_in(cx, |m, window, cx| m.open_keep(window, cx));
    set(&shell, cx, "memory-keep-recorded-days", "90");
    save("memory-keep-save", cx);
    memory.update_in(cx, |m, window, cx| {
        assert!(m.keep_is_open(), "the answer waits");
        m.open_given(window, cx);
    });
    set(&shell, cx, "memory-given-tokens", "700");
    shows(&shell, cx, "memory-keep-recorded", "90 days");
    assert!(memory.read_with(cx, |m, _| m.given_is_open()));
    assert_eq!(typed("memory-given-tokens", cx), "700");
    save("memory-given-save", cx);
    memory.update_in(cx, |m, window, cx| m.open_keep(window, cx));
    set(&shell, cx, "memory-keep-recorded-days", "30");
    shows(&shell, cx, "memory-given-size", "700");
    assert!(memory.read_with(cx, |m, _| m.keep_is_open()));
    assert_eq!(typed("memory-keep-recorded-days", cx), "30");

    // A type, kept, then one refused: its name is no name.
    for (name, said) in [
        ("runbook", "runbook is a type of the memory"),
        ("Not a name", "Not a name was not kept"),
    ] {
        memory.update_in(cx, |m, window, cx| m.open_type(None, window, cx));
        set(&shell, cx, "memory-type-name", name);
        set(&shell, cx, "memory-type-when", "How to run it by hand.");
        save("memory-type-save", cx);
        memory.update_in(cx, |m, window, cx| {
            assert!(m.type_is_open(), "the answer waits");
            m.open_type(None, window, cx);
        });
        set(&shell, cx, "memory-type-name", "incident");
        until(&shell, cx, said, |cx| {
            shell.read_with(cx, |s, cx| {
                let mut toasts = s.toasts().read(cx).toasts();
                toasts.any(|toast| toast.title() == said)
            })
        });
        assert!(memory.read_with(cx, |m, _| m.type_is_open()), "{said}");
        assert_eq!(typed("memory-type-name", cx), "incident");
        assert!(!present(cx, "memory-type-problem"));
    }
}

#[gpui_kit::test]
fn what_a_session_is_given_opened_again_before_its_answer_shows_what_was_saved(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = memory_tab(&user, cx);
    let memory = shell.read_with(cx, |s, cx| {
        let page = s.main().read(cx).settings_page().unwrap().read(cx);
        page.memory().clone()
    });
    memory.update_in(cx, |m, window, cx| m.open_given(window, cx));
    set(&shell, cx, "memory-given-tokens", "700");
    // The window reads an answer only as it is polled.
    cx.update(|window, cx| window.click("memory-given-save", cx));
    memory.update_in(cx, |m, window, cx| {
        assert!(m.given_is_open(), "the answer waits");
        m.open_given(window, cx);
    });
    until(&shell, cx, "it shows what was saved", |cx| {
        memory.read_with(cx, |m, cx| {
            let typed = m.input("memory-given-tokens").unwrap();
            settings(&user)["digest"] == 700 && m.given_is_open() && typed.read(cx).value() == "700"
        })
    });
    settle(cx);
    assert!(memory.read_with(cx, |m, _| m.given_is_open()));
}
