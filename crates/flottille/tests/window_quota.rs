//! A usage limit in the window (`docs/design.md` §5.9), on GPUI's test platform in front of a real
//! daemon whose agent is the fake ACP agent answering with Claude's words: the bar over the
//! composer with its whole date and the user's choice, a session's and a bot's; the row, short; one
//! line for the account once several wait; the moment kept in the conversation; the line of a limit
//! near, closed once; and the setting of Settings, Agents. Each unfolds and folds away, and the
//! page rests. No window opens on a screen.

use crate::common;
use crate::remote::{Machine, pc_and_server_on};

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::session::SessionPage;
use flottille_window::settings::SettingsPage;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// The step in which the provider reports a spent limit, as the bridge does at the end of a turn.
fn limit(message: &str) -> Value {
    json!({"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
        {"sessionFailure": {"severity": "error", "category": "limit", "message": message}}}}}})
}

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "<cut_message", "do": [{"say": "I go on."}]},
        {"when": "the user changed the account", "do": [{"say": "I go on there."}]},
        {"when": "hello", "do": [
            limit(&common::weekly_limit_ahead())]},
        {"when": "funds", "do": [limit("Your org is out of usage · add funds to continue")]},
        {"when": "unreadable", "do": [limit("You've hit your limit · resets whenever")]},
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The reset as the window says it: `at 13:00`, `tomorrow 13:00`.
fn when(reset: u64) -> String {
    flottille_core::provider::reset_said(reset, flottille_window::shell::now_ms()).unwrap()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The bot Ada, the default one, whose first turn spent its quota: its id.
fn limited_bot(user: &User) -> String {
    let made = user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "ask", "default": true}),
    );
    let id = made.unwrap()["bot"]["id"].as_str().unwrap().to_owned();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    eventually("the bot's wait", || quota(user, &id).is_object());
    id
}

/// A project `app` and a root agent whose first turn spent its quota: its id and its reset.
fn spent(user: &User) -> (String, u64) {
    let id = start(user, "hello");
    let reset = quota(user, &id)["reset_at"].as_u64().unwrap();
    (id, reset)
}

/// The same, whose first message is `message`: the id, once the wait is stored.
fn start(user: &User, message: &str) -> String {
    let id = start_only(user, message);
    eventually("the wait", || quota(user, &id).is_object());
    id
}

fn start_only(user: &User, message: &str) -> String {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    answer["agent"]["id"].as_str().unwrap().to_owned()
}

fn quota(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["quota"].clone()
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
    cx.simulate_resize(size(px(1280.), px(3400.)));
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

fn one_frame(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..60 {
        one_frame(cx);
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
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

fn visible(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some_and(|f| f.visible()))
}

fn session_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .expect("a session's page is open")
}

fn open_session(
    shell: &Entity<Shell>,
    id: &str,
    cx: &mut VisualTestContext,
) -> Entity<SessionPage> {
    until(shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(id)).is_some())
    });
    // Settings is a modal over the sidebar: closed first, as the user would.
    if shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some()) {
        shell.update_in(cx, |s, window, cx| s.close_modal(window, cx));
        // Its scrim takes the clicks until it has faded out.
        for _ in 0..30 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(16));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
    }
    cx.update(|window, cx| window.click(session_id(id), cx));
    until(shell, cx, "the session's page shows", |cx| {
        session_page(shell, cx).read_with(cx, |page, cx| {
            !page.conversation().read(cx).rows().is_empty() && !page.tree().is_empty()
        })
    });
    session_page(shell, cx)
}

fn mark_said(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |s, _| {
        s.snapshot().session(id).unwrap().mark_said.clone()
    })
}

/// What the bar over the composer says; `None` while there is none.
fn bar(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Option<String> {
    page.read_with(cx, |page, cx| {
        let limit = page.reply()?.read(cx).limit().read(cx);
        limit.said(cx)
    })
}

/// The choice the bar offers for the reset, as shown.
fn offer(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Option<bool> {
    page.read_with(cx, |page, cx| {
        page.reply()?.read(cx).limit().read(cx).choice()
    })
}

#[gpui_kit::test]
fn a_usage_limit_is_said_by_a_bar_with_its_whole_date(cx: &mut TestAppContext) {
    let user = user();
    let (id, reset) = spent(&user);
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    let words = format!("Usage limit reached · Weekly · resumes {}", when(reset));

    until(&shell, cx, "the bar says it", |cx| {
        bar(&page, cx).as_ref() == Some(&words)
    });
    one_frame(cx);
    settle(cx);
    assert_eq!(label(cx, "limit-said").as_deref(), Some(words.as_str()));
    // It stands on the composer, narrower than it, its buttons at its end.
    let (bar, composer, button, more) = cx.update(|window, _| {
        (
            window.find("limit-bar").bounds(),
            window.find("reply").bounds(),
            window.find("limit-dont-resume").bounds(),
            window.find("limit-more").bounds(),
        )
    });
    assert!((bar.bottom() - composer.top()).abs() <= px(1.), "joined");
    assert!(bar.left() > composer.left() && bar.right() < composer.right());
    assert!(button.right() <= more.left() && more.right() <= bar.right());
    assert!(!present(cx, "reply-quota"), "one place: no chip");
    // The sidebar and the rail say it too, the state waiting, not idle.
    assert_eq!(mark_said(&shell, &id, cx), words);
    assert_eq!(
        shell.read_with(cx, |s, _| s.snapshot().session(&id).unwrap().mark),
        Some(flottille_window::state::AgentState::Waiting),
    );
    assert_eq!(
        label(cx, &format!("rail-waiting-{id}")),
        Some(format!("resumes {}", when(reset)))
    );
    // The conversation keeps the moment, once, and none of the provider's words.
    let kept = |cx: &mut VisualTestContext, what: &str| {
        page.read_with(cx, |page, cx| {
            let conversation = page.conversation().read(cx);
            let blocks = conversation.blocks().iter();
            blocks.filter(|b| format!("{b:?}").contains(what)).count()
        })
    };
    assert_eq!(kept(cx, "Limit {"), 1);
    assert_eq!(kept(cx, "hit your weekly limit"), 0);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn a_limit_lifted_says_so_and_the_bar_folds_away(cx: &mut TestAppContext) {
    let user = user();
    let (id, _) = spent(&user);
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    until(&shell, cx, "the bar shows", |cx| bar(&page, cx).is_some());
    settle(cx);

    // The user's message is tried at once, and answered.
    user.call("agent.send", json!({"agent": id, "message": "go on"}))
        .unwrap();
    until(&shell, cx, "the bar says it is lifted", |cx| {
        bar(&page, cx).as_deref() == Some("Limit lifted early")
    });
    cx.executor().advance_clock(Duration::from_secs(2));
    until(&shell, cx, "nothing is left to say", |cx| {
        bar(&page, cx).is_none()
    });
    // It folds away with its words, then is gone.
    until(&shell, cx, "the bar folds away", |cx| {
        one_frame(cx);
        !present(cx, "limit-bar") && !present(cx, &format!("rail-waiting-{id}"))
    });
}

#[gpui_kit::test]
fn a_session_alone_says_on_its_row_when_it_goes_on(cx: &mut TestAppContext) {
    let user = user();
    let (id, reset) = spent(&user);
    let (shell, cx) = window(&user, cx);
    let _page = open_session(&shell, &id, cx);
    // Its limit is an hour away at least: today or tomorrow, said the same short.
    let words = format!("resumes {}", when(reset));

    until(&shell, cx, "the row says it", |cx| {
        label(cx, &format!("session-waits-{id}")).as_deref() == Some(words.as_str())
    });
    assert!(shell.read_with(cx, |s, _| s.snapshot().limits.is_empty()));
}

#[gpui_kit::test]
fn several_limited_on_one_account_have_one_line(cx: &mut TestAppContext) {
    let user = user();
    let (id, reset) = spent(&user);
    let other = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the second wait", || quota(&user, &other).is_object());
    let (shell, cx) = window(&user, cx);

    until(&shell, cx, "the account's line", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().limits.len() == 1)
    });
    settle(cx);
    let line = shell.read_with(cx, |s, _| s.snapshot().limits[0].clone());
    assert_eq!(line.title, "Claude · weekly limit");
    assert_eq!(line.who, "2 sessions resume");
    assert_eq!(line.when, when(reset));
    let said = format!("{}: {}, {}", line.title, line.who, line.when);
    assert_eq!(
        label(cx, &format!("limit-line-card-{}", line.key)),
        Some(said)
    );
    // Each row keeps its mark alone.
    for id in [&id, &other] {
        assert!(shell.read_with(cx, |s, _| {
            s.snapshot().session(id).unwrap().waits.is_empty()
        }));
        assert!(!present(cx, &format!("session-waits-{id}")));
    }

    // One that is answered lifts it for both.
    user.call("agent.send", json!({"agent": other, "message": "go on"}))
        .unwrap();
    until(&shell, cx, "the line folds away", |cx| {
        one_frame(cx);
        !present(cx, &format!("limit-line-card-{}", line.key))
    });
}

#[gpui_kit::test]
fn the_bar_s_choice_is_for_this_session_alone(cx: &mut TestAppContext) {
    let user = user();
    let (id, reset) = spent(&user);
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);

    until(&shell, cx, "the choice is offered", |cx| {
        offer(&page, cx).is_some()
    });
    assert_eq!(offer(&page, cx), Some(true), "on, as the setting is");
    settle(cx);

    cx.update(|window, cx| window.click("limit-dont-resume", cx));
    assert_eq!(offer(&page, cx), Some(false), "off at once");
    until(&shell, cx, "the daemon takes it", |_| {
        quota(&user, &id)["resume"] == false
    });
    assert_eq!(
        user.call("sessions.show", json!({})).unwrap()["resume"],
        true,
        "the setting stays on"
    );
    settle(cx);
    assert_eq!(
        bar(&page, cx),
        Some(format!(
            "Usage limit reached · Weekly · resets {}",
            when(reset)
        ))
    );
    assert!(visible(cx, "limit-resume"));
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn a_limit_with_no_known_reset_offers_to_try_now(cx: &mut TestAppContext) {
    let user = user();
    let id = start(&user, "unreadable");
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    until(&shell, cx, "the bar says it", |cx| {
        bar(&page, cx).as_deref() == Some("Usage limit reached · reset time unknown")
    });
    settle(cx);
    assert_eq!(offer(&page, cx), None, "nothing to choose");

    // The fake agent answers what it is told then: the limit was lifted.
    cx.update(|window, cx| window.click("limit-try", cx));
    assert_eq!(
        bar(&page, cx).as_deref(),
        Some("Usage limit reached · trying…")
    );
    until(&shell, cx, "the wait is over", |_| {
        quota(&user, &id).is_null()
    });
    cx.executor().advance_clock(Duration::from_secs(2));
    until(&shell, cx, "the bar is gone", |cx| {
        one_frame(cx);
        !present(cx, "limit-bar")
    });
}

#[gpui_kit::test]
fn a_limit_with_no_reset_to_wait_for_says_what_the_provider_says(cx: &mut TestAppContext) {
    let user = user();
    let id = start(&user, "funds");
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    until(&shell, cx, "the bar says it", |cx| {
        bar(&page, cx).as_deref()
            == Some("Usage limit reached · Your org is out of usage · add funds to continue")
    });
    settle(cx);
    assert!(visible(cx, "limit-try"));
}

#[gpui_kit::test]
fn a_bot_s_page_has_its_bar_and_takes_its_choice(cx: &mut TestAppContext) {
    let user = user();
    let id = limited_bot(&user);
    let reset = quota(&user, &id)["reset_at"].as_u64().unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot is listed", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().bot(&id).is_some())
    });
    shell.update_in(cx, |s, window, cx| s.open_bot(&id, window, cx));
    until(&shell, cx, "its bar", |cx| {
        let page = shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned());
        page.is_some_and(|page| {
            bar(&page, cx)
                == Some(format!(
                    "Usage limit reached · Weekly · resumes {}",
                    when(reset)
                ))
        })
    });
    settle(cx);
    let line = flottille_window::bots::bot_row_line_id(&id);
    let said = cx.update(|window, _| {
        let found = window.try_find(line);
        found.and_then(|found| found.label().map(str::to_owned))
    });
    assert_eq!(said, Some(format!("resumes {}", when(reset))), "its row");
    // Flottille's own reminder, for a turn that told nothing, is no thing that came for it.
    assert!(!present(cx, "limit-waiting"));

    cx.update(|window, cx| window.click("limit-dont-resume", cx));
    until(&shell, cx, "the daemon takes it", |_| {
        quota(&user, &id)["resume"] == false
    });
}

#[gpui_kit::test]
fn the_bar_of_a_limited_bot_leads_to_its_account(cx: &mut TestAppContext) {
    let user = user();
    let id = limited_bot(&user);
    let (shell, cx) = window(&user, cx);
    // So low that its settings do not show whole.
    cx.simulate_resize(size(px(1280.), px(700.)));
    until(&shell, cx, "the bot is listed", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().bot(&id).is_some())
    });
    shell.update_in(cx, |s, window, cx| s.open_bot(&id, window, cx));
    until(&shell, cx, "its bar", |cx| present(cx, "limit-dont-resume"));
    settle(cx);
    // One account: there is no other to lead to.
    cx.update(|window, cx| window.click("limit-more", cx));
    settle(cx);
    assert!(present(cx, "limit-settings"));
    assert!(!present(cx, "limit-account"));
    cx.update(|window, cx| window.click("limit-more", cx));
    settle(cx);

    let folder = user.path("claude-work");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".credentials.json"), "{}").unwrap();
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": "work", "folder": folder}),
    )
    .unwrap();
    until(&shell, cx, "the window hears of the other account", |cx| {
        shell.read_with(cx, |s, _| {
            let quota = s.snapshot().bot(&id).and_then(|bot| bot.quota.clone());
            quota.is_some_and(|wait| wait.other_accounts)
        })
    });
    settle(cx);
    cx.update(|window, cx| window.click("limit-more", cx));
    until(&shell, cx, "the other account is offered", |cx| {
        present(cx, "limit-account")
    });
    settle(cx);
    cx.update(|window, cx| window.click("limit-account", cx));
    until(&shell, cx, "its settings", |cx| {
        present(cx, "bot-settings-bot-model-model")
    });
    settle(cx);
    let (title, field, save) = cx.update(|window, _| {
        let bounds = |id: &'static str| window.find(id).bounds();
        (
            bounds("bot-settings-models-section-title"),
            bounds("bot-settings-bot-model-model"),
            bounds("bot-settings-save"),
        )
    });
    assert!(title.top() > px(0.), "in sight: {title:?}");
    assert!(field.bottom() < save.top(), "in sight: {field:?}, {save:?}");
    for id in [
        "bot-settings-bot-model-model",
        "bot-settings-bot-model-account",
    ] {
        cx.update(|window, cx| window.click(id, cx));
        settle(cx);
    }
    cx.update(|window, cx| window.click("bot-settings-bot-model-account-work", cx));
    settle(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    cx.update(|window, cx| window.click("bot-settings-save", cx));

    until(&shell, cx, "it goes on there", |_| {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["account"] == "work" && shown["agent"]["quota"].is_null()
    });
    until(&shell, cx, "its bar folds away", |cx| {
        settle(cx);
        !present(cx, "limit-bar")
    });
}

/// The window of `machine`, which signs what it asks of the others as its device.
fn window_signing<'a>(
    machine: &Machine,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let user = &machine.user;
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let device = flottille_window::device::Device::in_folder(user.path("state/flottille/remote"));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, Some(device), window, cx));
    cx.simulate_resize(size(px(1280.), px(3400.)));
    let folder = machine.folder();
    let sign: flottille_window::link::Sign = Arc::new(move |target, request| {
        let key = flottille_link::DeviceKey::load(&crate::remote::NoKeyring, &folder)
            .map_err(|error| std::io::Error::other(error.to_string()))?
            .ok_or_else(|| std::io::Error::other("no device key"))?;
        let signed = flottille_link::Request::sign(
            &key,
            &request.id,
            target,
            &request.method,
            &request.params,
            std::time::SystemTime::now(),
        )
        .map_err(|error| std::io::Error::other(error.to_string()))?;
        serde_json::to_value(signed).map_err(std::io::Error::other)
    });
    shell.update(cx, |shell, _| shell.sign_with(sign));
    (shell, cx)
}

#[gpui_kit::test]
fn a_session_and_a_bot_of_another_machine_have_the_same_bar(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(user()), user());
    let (id, reset) = spent(&server.user);
    let ada = limited_bot(&server.user);
    let words = format!("Usage limit reached · Weekly · resumes {}", when(reset));
    let (shell, cx) = window_signing(&pc, cx);

    // One line for the two, on this machine too.
    until(&shell, cx, "the account's line", |cx| {
        shell.read_with(cx, |s, _| {
            let limits = &s.snapshot().limits;
            limits.len() == 1 && limits[0].who == "1 session and Ada resume"
        })
    });

    let row = flottille_window::model::elsewhere_id("server", &id);
    for its in [&id, &ada] {
        shell.update_in(cx, |s, window, cx| match its == &ada {
            true => s.open_bot(&ada, window, cx),
            false => {
                let session = flottille_window::shell::Selection::Session(row.clone());
                s.open(session, window, cx)
            }
        });
        until(&shell, cx, "its bar", |cx| {
            let page = shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned());
            page.is_some_and(|page| {
                page.read_with(cx, |page, _| page.id() == its.as_str())
                    && bar(&page, cx).as_ref() == Some(&words)
            })
        });
        settle(cx);
        assert!(visible(cx, "limit-dont-resume"));
        cx.update(|window, cx| window.click("limit-dont-resume", cx));
        until(&shell, cx, "its machine takes the choice", |_| {
            quota(&server.user, its)["resume"] == false
        });
    }
}

#[gpui_kit::test]
fn a_try_refused_before_it_was_seen_running_ends_with_the_tree(cx: &mut TestAppContext) {
    use flottille_protocol::usage_limits::Wait;
    let user = user();
    let id = start(&user, "unreadable");
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    let limit = page.read_with(cx, |page, cx| {
        page.reply().unwrap().read(cx).limit().clone()
    });
    let waits = |limited_at: u64| {
        Wait::of(&json!({"reset_at": null, "limited_at": limited_at, "tried_at": null}))
    };
    // As the composer of a session its launcher's page shows: it hears no event of its own.
    let news = flottille_protocol::Event {
        seq: 1,
        at: 1,
        name: "agent.quota".into(),
        data: json!({"limited": false, "why": "the user wrote"}),
    };
    let said = |cx: &mut VisualTestContext| limit.read_with(cx, |limit, cx| limit.said(cx));
    limit.update(cx, |limit, cx| {
        limit.set(waits(1), None, false, cx);
        limit.hear(&news, cx);
        // A read begun before says the wait of before.
        limit.set(waits(1), None, false, cx);
    });
    assert_eq!(said(cx).as_deref(), Some("Usage limit reached · trying…"));
    limit.update(cx, |limit, cx| limit.set(waits(2), None, false, cx));
    assert_eq!(
        said(cx).as_deref(),
        Some("Usage limit reached · reset time unknown")
    );
    // Answered as fast, the tree says no wait and no turn.
    limit.update(cx, |limit, cx| {
        limit.hear(&news, cx);
        limit.set(None, None, false, cx);
    });
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(said(cx), None);
}

#[gpui_kit::test]
fn past_midnight_what_waits_says_its_day_again_with_nothing_read(cx: &mut TestAppContext) {
    let user = user();
    let (id, reset) = spent(&user);
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    until(&shell, cx, "the bar shows", |cx| bar(&page, cx).is_some());
    settle(cx);
    let row = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, _| s.snapshot().session(&id).unwrap().waits.clone())
    };
    let before = when(reset);
    assert_eq!(row(cx), format!("resumes {before}"));

    flottille_window::shell::move_clock_on_this_thread(Duration::from_secs(24 * 60 * 60));
    // The window looks at its clock every thirty seconds; what the daemon says is not taken.
    cx.executor().advance_clock(Duration::from_secs(31));
    settle(cx);
    let clock = flottille_core::provider::on_this_clock(flottille_window::shell::now_ms(), |c| {
        c.when_short(reset)
    });
    let after = clock.unwrap();
    assert_ne!(after, before);
    assert_eq!(row(cx), format!("resumes {after}"));
    assert_eq!(
        label(cx, &format!("rail-waiting-{id}")),
        Some(format!("resumes {after}"))
    );
    let whole = when(reset);
    assert_eq!(
        label(cx, "limit-said"),
        Some(format!("Usage limit reached · Weekly · resumes {whole}"))
    );
}

#[gpui_kit::test]
fn a_limit_near_is_one_line_closed_once(cx: &mut TestAppContext) {
    let user = user();
    user.fake_script(json!({"turns": [{"when": "busy", "do": [
        {"update": {"sessionUpdate": "session_info_update", "_meta": {"flottille": {"limits": [
            {"minutes": 10_080, "used_percent": 92, "resets_at": 4_000_000_000_000_u64}]}}}}
    ]}]}));
    let id = start_only(&user, "busy");
    eventually("the limit is near", || {
        let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
        tree["agents"][0]["agent"]["limit_near"].is_object()
    });
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    until(&shell, cx, "the line shows", |cx| {
        bar(&page, cx).is_some_and(|said| said.starts_with("92% of the weekly limit used · resets"))
    });
    settle(cx);

    cx.update(|window, cx| window.click("limit-close", cx));
    assert_eq!(bar(&page, cx), None);
    until(&shell, cx, "it folds away, and is kept closed", |cx| {
        one_frame(cx);
        let state = user.call("window.get", json!({})).unwrap()["state"].clone();
        let mut keys = state.as_object().unwrap().keys();
        !present(cx, "limit-bar") && keys.any(|key| key.starts_with("limit-near:Claude:Weekly:"))
    });
}

fn open_sessions_tab(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SettingsPage> {
    cx.update(|window, cx| window.click("settings", cx));
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(cx);
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .unwrap();
    until(shell, cx, "the page knows the setting", |cx| {
        page.read_with(cx, |p, _| p.resume_said().is_some())
    });
    settle(cx);
    page
}

#[gpui_kit::test]
fn the_app_setting_is_on_by_default_and_the_bar_follows_it(cx: &mut TestAppContext) {
    let user = user();
    let (id, _) = spent(&user);
    let (shell, cx) = window(&user, cx);
    let settings = open_sessions_tab(&shell, cx);

    assert_eq!(settings.read_with(cx, |p, _| p.resume_said()), Some(true));
    assert_eq!(
        label(cx, "sessions-resume-switch").as_deref(),
        Some("Resume when a usage limit resets")
    );
    cx.update(|window, cx| window.click("sessions-resume-switch", cx));
    until(&shell, cx, "the daemon says off", |cx| {
        settings.read_with(cx, |p, _| p.resume_said() == Some(false))
    });
    assert_eq!(
        user.call("sessions.show", json!({})).unwrap()["resume"],
        false
    );
    settle(cx);
    // GPUI Fast may ask for one frame after the last draw, to check what it kept under the pointer:
    // none follows it.
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);

    // The session follows the setting.
    let page = open_session(&shell, &id, cx);
    until(&shell, cx, "the bar follows it", |cx| {
        offer(&page, cx) == Some(false)
    });
}

/// Another Claude account of the user's, signed in: its sign-in file is there, never read.
fn account(user: &User, name: &str) {
    let folder = user.path(&format!("claude-{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".credentials.json"), "not even JSON").unwrap();
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": name, "folder": folder}),
    )
    .unwrap();
}

/// Opens the bar's menu, whose entry `id` it picks.
fn pick(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    settle(cx);
    cx.update(|window, cx| window.click("limit-more", cx));
    until(shell, cx, "the entry", |cx| visible(cx, id));
    settle(cx);
    cx.update(|window, cx| window.click(id.to_owned(), cx));
}

/// What the conversation says of the change of its session's account.
fn changed(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Option<String> {
    page.read_with(cx, |page, cx| {
        let conversation = page.conversation().read(cx);
        conversation.blocks().iter().find_map(|block| match block {
            flottille_window::conversation::Block::Changed { said } => Some(said.clone()),
            _ => None,
        })
    })
}

/// What the rail says of the account the session runs on.
fn account_said(cx: &mut VisualTestContext) -> Option<String> {
    label(cx, "rail-line-account")
}

fn runs_on(user: &User, id: &str, account: &str) -> bool {
    let shown = user.call("agent.show", json!({"agent": id})).unwrap();
    let agent = &shown["agent"];
    agent["account"] == account && agent["quota"].is_null() && agent["state"] == "idle"
}

#[gpui_kit::test]
fn the_bar_s_menu_has_the_session_go_on_on_another_account(cx: &mut TestAppContext) {
    let user = user();
    let (id, _) = spent(&user);
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    until(&shell, cx, "the bar", |cx| bar(&page, cx).is_some());
    settle(cx);
    // One account: nowhere to go.
    cx.update(|window, cx| window.click("limit-more", cx));
    until(&shell, cx, "the menu", |cx| visible(cx, "limit-settings"));
    assert!(!present(cx, "limit-continue-claude-home"));
    cx.update(|window, cx| window.click("limit-more", cx));
    settle(cx);

    account(&user, "home");
    until(&shell, cx, "the page hears of it", |cx| {
        let tree = page.read_with(cx, |page, _| page.tree().to_vec());
        tree[0].places.iter().any(|place| place.account == "home")
    });
    pick(&shell, cx, "limit-continue-claude-home");

    until(&shell, cx, "the bar says so at once", |cx| {
        let said = bar(&page, cx).unwrap_or_default();
        said.contains("continuing on Claude · home…") || changed(&page, cx).is_some()
    });
    until(&shell, cx, "it goes on there", |_| {
        runs_on(&user, &id, "home")
    });
    // The same page, the same conversation, which says it; nothing is left of the wait.
    until(&shell, cx, "the conversation says it", |cx| {
        changed(&page, cx).as_deref() == Some("Continues on Claude · home")
    });
    assert_eq!(session_page(&shell, cx).entity_id(), page.entity_id());
    until(&shell, cx, "the bar folds away", |cx| {
        settle(cx);
        !present(cx, "limit-bar")
    });
    // Its page says where it runs.
    until(&shell, cx, "its account", |cx| {
        account_said(cx).is_some_and(|said| said.ends_with("Claude · home"))
    });
    settle(cx);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn the_account_of_a_session_is_chosen_with_its_model(cx: &mut TestAppContext) {
    let user = user();
    account(&user, "home");
    let id = start_only(&user, "good morning");
    eventually("its first turn", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["state"] == "idle"
    });
    let (shell, cx) = window(&user, cx);
    open_session(&shell, &id, cx);
    until(&shell, cx, "its picker", |cx| {
        visible(cx, "session-agent-picker")
    });
    settle(cx);
    cx.update(|window, cx| window.click("session-agent-picker", cx));
    until(&shell, cx, "its account", |cx| {
        settle(cx);
        visible(cx, "session-agent-picker-account")
    });
    cx.update(|window, cx| window.click("session-agent-picker-account", cx));
    settle(cx);
    cx.update(|window, cx| window.click("session-agent-picker-account-home", cx));

    until(&shell, cx, "its page says where it goes", |cx| {
        account_said(cx).is_some_and(|said| said.ends_with("Claude · home with its next turn"))
    });
    settle(cx);
    let said = label(cx, "session-agent-picker").unwrap();
    assert!(said.ends_with(" · home"), "{said}");
}

#[gpui_kit::test]
fn a_session_s_own_menu_changes_its_account_with_its_next_turn(cx: &mut TestAppContext) {
    let user = user();
    account(&user, "home");
    let id = start_only(&user, "good morning");
    eventually("its first turn", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["state"] == "idle"
    });
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    settle(cx);
    common::open_rail_menu(cx);
    let entry = "rail-agent-continue-claude-home";
    until(&shell, cx, "the entry", |cx| visible(cx, entry));
    settle(cx);

    cx.update(|window, cx| window.click(entry, cx));

    until(&shell, cx, "its page says where it goes", |cx| {
        account_said(cx).is_some_and(|said| said.ends_with("Claude · home with its next turn"))
    });
    assert_eq!(changed(&page, cx), None, "not yet");
    // Its row's menu gives the change up, and offers it again.
    let goes = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, _| {
            let places = &s.snapshot().session(&id).unwrap().places;
            places.iter().any(|place| place.next)
        })
    };
    until(&shell, cx, "its row knows", goes);
    settle(cx);
    let row = |entry: &str| format!("session-{id}-continue-claude-{entry}");
    let open = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.right_click(session_id(&id), cx));
    };
    open(cx);
    until(&shell, cx, "its way back", |cx| {
        visible(cx, &row("Default"))
    });
    assert!(!present(cx, &row("home")));
    settle(cx);
    cx.update(|window, cx| window.click(row("Default"), cx));
    until(&shell, cx, "it stays", |cx| !goes(cx));
    settle(cx);
    open(cx);
    until(&shell, cx, "it is offered again", |cx| {
        visible(cx, &row("home"))
    });
    settle(cx);
    cx.update(|window, cx| window.click(row("home"), cx));
    until(&shell, cx, "it is asked", |_| {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["account"] == "home"
    });

    user.call(
        "agent.send",
        json!({"agent": id, "message": "good evening"}),
    )
    .unwrap();

    until(&shell, cx, "the conversation says it", |cx| {
        changed(&page, cx).as_deref() == Some("Continues on Claude · home")
    });
}

#[gpui_kit::test]
fn a_session_of_another_machine_goes_on_there_on_another_account(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(user()), user());
    account(&server.user, "home");
    let (id, _) = spent(&server.user);
    let (shell, cx) = window_signing(&pc, cx);
    let row = flottille_window::model::elsewhere_id("server", &id);
    until(&shell, cx, "its row", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().elsewhere(&row).is_some())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(flottille_window::shell::Selection::Session(row), window, cx)
    });
    until(&shell, cx, "its bar", |cx| {
        let page = shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned());
        page.is_some_and(|page| bar(&page, cx).is_some())
    });

    pick(&shell, cx, "limit-continue-claude-home");

    until(&shell, cx, "its machine takes it", |_| {
        runs_on(&server.user, &id, "home")
    });
    let page = session_page(&shell, cx);
    until(&shell, cx, "the conversation says it", |cx| {
        changed(&page, cx).as_deref() == Some("Continues on Claude · home")
    });
}

#[gpui_kit::test]
fn what_waits_for_a_limited_session_unfolds(cx: &mut TestAppContext) {
    let user = user().with_env("FLOTTILLE_TEST_CLOCK", "1");
    // Its reset is not known: no hour of the day ends the limit under the test.
    let id = start(&user, "unreadable");
    let (url, authorization) = common::mcp::server_of(&user, 0);
    let mcp = common::mcp::Mcp::initialize(&url, &authorization);
    let wake = mcp.call("wake", json!({"minutes": 5, "why": "look at the export"}));
    assert!(!wake.error, "{}", wake.text);
    user.call("test.advance", json!({"ms": 6 * 60_000}))
        .unwrap();
    eventually("it waits", || quota(&user, &id)["waiting"] == 1);
    let (shell, cx) = window(&user, cx);
    let _page = open_session(&shell, &id, cx);
    until(&shell, cx, "it is counted", |cx| {
        label(cx, "limit-waiting").as_deref() == Some("1 thing waits for it")
    });
    settle(cx);
    assert!(!present(cx, "limit-waiting-list"), "folded");

    cx.update(|window, cx| window.click("limit-waiting", cx));

    until(&shell, cx, "the list", |cx| {
        present(cx, "limit-waiting-list")
    });
    settle(cx);
    let key = user.call("agent.waiting", json!({"agent": id})).unwrap()["waiting"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let row = label(cx, &format!("limit-waiting-row-{key}")).unwrap();
    assert!(
        row.starts_with("News: the timer: look at the export"),
        "{row}"
    );
    cx.update(|window, cx| window.click("limit-waiting", cx));
    until(&shell, cx, "it folds away", |cx| {
        one_frame(cx);
        !present(cx, "limit-waiting-list")
    });
}

#[gpui_kit::test]
fn the_other_accounts_usage_is_said_under_the_limited_one(cx: &mut TestAppContext) {
    let user = user();
    account(&user, "home");
    let (id, _) = spent(&user);
    let other = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for id in [&id, &other] {
        eventually("the wait", || quota(&user, id).is_object());
    }
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the account's line", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().limits.len() == 1)
    });
    settle(cx);
    let key = shell.read_with(cx, |s, _| s.snapshot().limits[0].key.clone());
    let place = |account: &str| format!("limit-line-place-claude-{account}-{key}");
    assert!(!present(cx, &place("home")), "folded");

    cx.update(|window, cx| window.click(format!("limit-line-card-{key}"), cx));
    settle(cx);

    assert_eq!(
        label(cx, &place("Default")).as_deref(),
        Some("Claude: 100%")
    );
    // Nobody ran on it since Flottille started: said, never guessed.
    assert_eq!(
        label(cx, &place("home")).as_deref(),
        Some("Claude · home: not known yet")
    );
    cx.update(|window, cx| window.click(format!("limit-line-card-{key}"), cx));
    until(&shell, cx, "it folds away", |cx| {
        one_frame(cx);
        !present(cx, &place("home"))
    });
}
