//! The scenarios of Specs in the window (#334, `docs/extensions.md`, "In the window"): its tab of
//! Settings drawn from the declaration, its section of a project's settings, the project's Specs
//! tab, "Write the spec" on a ticket's row and a spec's page. On GPUI's test platform in front of a
//! real daemon in temporary folders, its agents the fake ACP agent, its forge the fake `gh`, and
//! rmcp's client in place of the writing session's own. No window opens on a screen.

use crate::common;
use crate::guard;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::extensions::specs::SpecPage;
use flottille_window::shell::Selection;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_design_system::space;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// What the declaration of Specs says it does, the one line its tab shows while it is off.
const SENTENCE: &str = "Keeps a spec of each task to build: what an agent needs to build it \
                        without guessing. It runs no model on its own.";

const OLD: &str = "2020-01-01T00:00:00Z";

fn user() -> User {
    User::with_fake_agent()
        .with_fake_gh()
        .with_fetcher()
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
        // A development's workspace fetches from `origin`: it reaches no server.
        .with_env("GIT_SSH_COMMAND", "false")
}

/// What the fake `gh` answers of an issue of `acme/app`: assigned to the user, as the tickets tab
/// shows the user's own by default.
fn issue(number: u64, title: &str) -> Value {
    json!({
        "number": number, "title": title, "state": "OPEN", "body": "What is asked.",
        "url": format!("https://github.com/acme/app/issues/{number}"),
        "author": {"login": "other"}, "assignees": [{"login": "someone"}], "labels": [],
        "updatedAt": OLD, "comments": []
    })
}

/// The project `app` over a throwaway repository whose `origin` is `acme/app` on GitHub, its
/// forge and its tracker declared there, with the issues #5 and #6.
fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.git(
        &folder,
        &["remote", "add", "origin", "git@github.com:acme/app.git"],
    );
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.gh_script(json!({
        "pulls": {},
        "issues": {"acme/app": {
            "5": issue(5, "Users cannot sign in"),
            "6": issue(6, "Typo on the page")
        }}
    }));
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": {"kind": "github", "repository": "."}}),
    )
    .unwrap();
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
}

fn turn(user: &User, enabled: bool, project: Option<&str>) {
    user.call(
        "extension.set",
        json!({"name": "specs", "enabled": enabled, "project": project}),
    )
    .unwrap();
}

/// Specs as `extension.list` says it.
fn listed(user: &User) -> Value {
    user.call("extension.list", json!({})).unwrap()["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "specs")
        .cloned()
        .unwrap()
}

fn show(user: &User, spec: u64) -> Value {
    user.call("spec.show", json!({"spec": spec})).unwrap()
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

/// Lets every animation end.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

fn at_rest(cx: &mut VisualTestContext) {
    settle(cx);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );
}

/// One frame, 16 ms on: how many elements it drew that move.
fn step(cx: &mut VisualTestContext) -> usize {
    cx.executor().advance_clock(Duration::from_millis(16));
    let drawn = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    drawn
}

fn bounds(cx: &mut VisualTestContext, id: &str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let id = id.to_owned();
    cx.update(|window, _| window.find(id).bounds())
}

fn found(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn click(cx: &mut VisualTestContext, id: &str) {
    cx.update(|window, cx| window.click(id.to_owned(), cx));
}

fn open(shell: &Entity<Shell>, cx: &mut VisualTestContext, selection: Selection) {
    shell.update_in(cx, |s, window, cx| s.open(selection, window, cx));
}

/// The window on Settings, Specs' page opened from the Features tab once Specs is listed.
fn open_specs_tab(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    open(shell, cx, Selection::Settings);
    until(shell, cx, "the Features tab is offered", |cx| {
        found(cx, "settings-tabs-features")
    });
    click(cx, "settings-tabs-features");
    until(shell, cx, "the Specs row is offered", |cx| {
        found(cx, "features-specs")
    });
    click(cx, "features-specs");
    settle(cx);
}

/// The window on `app`'s page, once its items are read.
fn open_project(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the project page shows", |cx| {
        open(shell, cx, Selection::Project("app".into()));
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_page()
                .is_some_and(|page| page.read(cx).items().read(cx).is_read())
        })
    });
    settle(cx);
}

/// The id of the row of ticket `#number` in the project's Tickets tab, once it is listed.
fn ticket_row(shell: &Entity<Shell>, cx: &mut VisualTestContext, number: &str) -> Option<String> {
    shell.read_with(cx, |s, cx| {
        let page = s.main().read(cx).project_page()?.clone();
        let items = page.read(cx).items().clone();
        let rows = items.read(cx).rows();
        rows.iter()
            .find(|row| row.kind == "ticket" && row.key == number)
            .map(|row| row.id())
    })
}

/// Waits for the rows of tickets #5 and #6: their ids.
fn ticket_rows(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (String, String) {
    until(shell, cx, "the tickets are listed", |cx| {
        ticket_row(shell, cx, "5").is_some_and(|id| found(cx, &id))
    });
    (
        ticket_row(shell, cx, "5").unwrap(),
        ticket_row(shell, cx, "6").unwrap(),
    )
}

fn spec_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<SpecPage>> {
    shell.read_with(cx, |s, cx| s.main().read(cx).spec_page().cloned())
}

/// The window on the page of spec `spec`, once it is read.
fn open_spec(shell: &Entity<Shell>, cx: &mut VisualTestContext, spec: u64) -> Entity<SpecPage> {
    until(shell, cx, "the spec's page shows the spec", |cx| {
        open(
            shell,
            cx,
            Selection::Spec {
                project: "app".into(),
                spec,
            },
        );
        spec_page(shell, cx).is_some_and(|page| page.read_with(cx, |p, _| p.is_read()))
    });
    settle(cx);
    spec_page(shell, cx).unwrap()
}

/// "New spec" from an idea, on the daemon's side: the spec, and the client of the session that
/// writes it.
fn new_spec(user: &User) -> (u64, String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "spec.new",
            json!({"project": "app", "idea": "Let users log in with a link sent by mail"}),
        )
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    (
        answer["spec"]["spec"].as_u64().unwrap(),
        answer["agent"].as_str().unwrap().to_owned(),
        Mcp::initialize(&url, &authorization),
    )
}

/// The writing session asks one question: two options, the second recommended.
fn ask(mcp: &Mcp, spec: u64) {
    let answer = mcp.call(
        "spec",
        json!({"action": "ask", "spec": spec, "questions": [{
            "question": "Where does the link lead once it is used?",
            "options": ["The page the user asked for", "The home page"],
            "recommended": "The home page",
            "reason": "No page is remembered across the mail today"
        }]}),
    );
    assert!(!answer.error, "{}", answer.text);
}

fn question_of(user: &User, spec: u64) -> u64 {
    show(user, spec)["asked"][0]["question"].as_u64().unwrap()
}

#[gpui_kit::test]
fn specs_page_off_shows_the_switch_its_sentence_and_its_usage_line(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let (shell, cx) = window(&user, cx);
    open_specs_tab(&shell, cx);
    at_rest(cx);

    // Its switch, labelled with what it does, the declaration's sentence as hint, its usage
    // line, and nothing else.
    assert_eq!(
        label(cx, "specs-switch-label").as_deref(),
        Some("Write specs before building")
    );
    assert_eq!(label(cx, "specs-switch-hint").as_deref(), Some(SENTENCE));
    assert!(found(cx, "specs-usage"));
    assert!(!found(cx, "specs-setting-language-label"));
    // It is no tab: a row of Features.
    assert!(!found(cx, "settings-tabs-specs"));
}

#[gpui_kit::test]
fn turning_specs_on_unfolds_its_settings(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let (shell, cx) = window(&user, cx);
    open_specs_tab(&shell, cx);
    at_rest(cx);
    assert!(!found(cx, "specs-setting-language-label"));

    click(cx, "specs-switch");
    until(&shell, cx, "the daemon has it on", |_| {
        listed(&user)["enabled"] == true
    });
    until(&shell, cx, "the window knows", |cx| {
        found(cx, "specs-setting-language-label")
    });
    // It unfolds: it moves, then it is there at rest, labelled.
    assert!(step(cx) + step(cx) > 0, "the settings unfold");
    at_rest(cx);
    assert_eq!(
        label(cx, "specs-setting-language-label").as_deref(),
        Some("Written in")
    );

    // Chosen, a language is the daemon's.
    click(cx, "specs-setting-language-select");
    settle(cx);
    click(cx, "specs-setting-language-select-fr");
    until(&shell, cx, "the language is kept", |_| {
        listed(&user)["settings"][1]["value"] == "fr"
    });

    // Off again, its settings fold away and the switch and its line stay.
    click(cx, "specs-switch");
    until(&shell, cx, "the daemon has it off", |_| {
        listed(&user)["enabled"] == false
    });
    until(&shell, cx, "the settings fold away", |cx| {
        settle(cx);
        !found(cx, "specs-setting-language-label")
    });
    assert_eq!(label(cx, "specs-switch-hint").as_deref(), Some(SENTENCE));
}

#[gpui_kit::test]
fn the_project_page_of_specs_shows_only_while_specs_is_on_globally(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project's settings show", |cx| {
        open(&shell, cx, Selection::ProjectSettings("app".into()));
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().is_some()
        })
    });
    settle(cx);
    // No tab of its own: Specs is a row of the project's Features.
    assert!(!found(cx, "project-settings-tabs-specs"));
    click(cx, "project-settings-tabs-features");
    until(&shell, cx, "Specs is a faded row while it is off", |cx| {
        found(cx, "project-features-specs-off")
    });

    turn(&user, true, None);
    until(&shell, cx, "the row opens its page", |cx| {
        found(cx, "project-features-specs") && !found(cx, "project-features-specs-off")
    });
    click(cx, "project-features-specs");
    settle(cx);
    assert_eq!(
        label(cx, "project-specs-switch-label").as_deref(),
        Some("Write specs before building")
    );
    assert!(found(cx, "project-specs-setting-language-label"));

    // Its switch is the project's own.
    click(cx, "project-specs-switch");
    until(&shell, cx, "the project has it off", |_| {
        listed(&user)["projects"][0]["switch"] == false
    });
    assert_eq!(listed(&user)["enabled"], true);
    // Off, its values fold away.
    until(&shell, cx, "the project's values fold away", |cx| {
        settle(cx);
        !found(cx, "project-specs-setting-language-label")
    });

    // Off globally, the row is faded again, the project's switch kept.
    turn(&user, false, None);
    until(&shell, cx, "the row is faded again", |cx| {
        found(cx, "project-features-specs-off")
    });
    assert_eq!(listed(&user)["projects"][0]["switch"], false);
}

#[gpui_kit::test]
fn the_specs_tab_lists_each_spec_with_its_status_and_tickets(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let alone = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Sign in with a link"}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    user.call(
        "spec.write",
        json!({"spec": alone, "section": "behaviour",
            "content": [{"text": "A link signs the user in once."}]}),
    )
    .unwrap();
    user.call("spec.ready", json!({"spec": alone})).unwrap();
    let ticketed = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Fix the sign in", "tickets": ["#5"]}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    user.call(
        "spec.write",
        json!({"spec": ticketed, "section": "questions",
            "content": ["Which browsers?", "Which mails?"]}),
    )
    .unwrap();

    let (shell, cx) = window(&user, cx);
    open_project(&shell, cx);
    until(&shell, cx, "the Specs tab counts them", |cx| {
        label(cx, "project-tabs-specs-count").as_deref() == Some("2")
    });
    click(cx, "project-tabs-specs");
    at_rest(cx);

    let facts = label(cx, &format!("spec-{alone}-facts")).unwrap();
    assert!(facts.contains("Ready"), "{facts}");
    let facts = label(cx, &format!("spec-{ticketed}-facts")).unwrap();
    for fact in ["Draft", "#5", "2 open questions"] {
        assert!(facts.contains(fact), "{fact}: {facts}");
    }
    assert_eq!(
        label(cx, &format!("spec-{ticketed}")).as_deref(),
        Some("Fix the sign in")
    );

    // A spec made elsewhere unfolds into the list.
    let third = user
        .call("spec.new", json!({"project": "app", "title": "Sign out"}))
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    until(&shell, cx, "the new spec is listed", |cx| {
        found(cx, &format!("spec-{third}"))
    });
    assert!(step(cx) + step(cx) > 0, "the row unfolds");
    at_rest(cx);

    // A click opens its page.
    click(cx, &format!("spec-{alone}"));
    until(&shell, cx, "the spec's page shows", |cx| {
        spec_page(&shell, cx).is_some_and(|page| page.read_with(cx, |p, _| p.is_read()))
    });
    settle(cx);
    assert_eq!(
        label(cx, "spec-header-title").as_deref(),
        Some("Sign in with a link")
    );
    assert_eq!(label(cx, "spec-status").as_deref(), Some("Ready"));
}

#[gpui_kit::test]
fn a_question_is_answered_in_one_click(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let (spec, writer, mcp) = new_spec(&user);
    ask(&mcp, spec);
    let question = question_of(&user, spec);

    let (shell, cx) = window(&user, cx);
    open_spec(&shell, cx, spec);
    at_rest(cx);
    let id = format!("spec-question-{question}");
    assert_eq!(
        label(cx, &format!("{id}-option-2-recommended")).as_deref(),
        Some("Recommended")
    );
    assert!(!found(cx, &format!("{id}-option-1-recommended")));
    assert_eq!(
        label(cx, &format!("{id}-reason")).as_deref(),
        Some("No page is remembered across the mail today")
    );
    // The session that writes it, which opens it.
    assert!(found(cx, &format!("spec-session-{writer}")));

    click(cx, &format!("{id}-option-2"));
    until(&shell, cx, "the answer is the daemon's", |_| {
        show(&user, spec)["asked"][0]["state"] == "answered"
    });
    let shown = show(&user, spec);
    assert_eq!(shown["decisions"][0]["decision"], "The home page");
    // The question folds away and the decision it became unfolds.
    until(&shell, cx, "the decision shows", |cx| {
        found(cx, "spec-decision-D1")
    });
    assert!(step(cx) + step(cx) > 0, "they move");
    at_rest(cx);
    assert!(!found(cx, &id));
    let decision = label(cx, "spec-decision-D1").unwrap();
    assert!(decision.contains("The home page"), "{decision}");
}

#[gpui_kit::test]
fn ready_is_disabled_with_an_open_question_and_says_why(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let (spec, _writer, mcp) = new_spec(&user);
    ask(&mcp, spec);
    let answer = mcp.call(
        "spec",
        json!({"action": "write", "spec": spec, "section": "behaviour",
            "content": [{"text": "A link signs the user in once."}]}),
    );
    assert!(!answer.error, "{}", answer.text);

    let (shell, cx) = window(&user, cx);
    let page = open_spec(&shell, cx, spec);
    at_rest(cx);
    assert!(!page.read_with(cx, |p, _| p.can_ready()));
    assert_eq!(
        label(cx, "spec-ready-why").as_deref(),
        Some("1 question is open: answer it first.")
    );
    // The line is `space::SM` under the buttons, not against them.
    assert_eq!(
        bounds(cx, "spec-ready-why-block").top() - bounds(cx, "spec-ready").bottom(),
        space::SM
    );
    // A click does nothing.
    click(cx, "spec-ready");
    settle(cx);
    assert_eq!(show(&user, spec)["status"], "draft");

    let question = question_of(&user, spec);
    click(cx, &format!("spec-question-{question}-option-1"));
    until(&shell, cx, "Ready is enabled", |cx| {
        page.read_with(cx, |p, _| p.can_ready())
    });
    until(&shell, cx, "the line saying why folds away", |cx| {
        settle(cx);
        !found(cx, "spec-ready-why")
    });

    click(cx, "spec-ready");
    until(&shell, cx, "the spec is Ready", |_| {
        show(&user, spec)["status"] == "ready"
    });
    until(&shell, cx, "the page says it", |cx| {
        label(cx, "spec-status").as_deref() == Some("Ready")
    });
    // Back to draft, from Ready, is one click.
    settle(cx);
    click(cx, "spec-draft");
    until(&shell, cx, "the spec is a Draft again", |_| {
        show(&user, spec)["status"] == "draft"
    });
}

#[gpui_kit::test]
fn write_the_spec_on_a_ticket_becomes_open_the_spec_once_it_has_one(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let (shell, cx) = window(&user, cx);
    open_project(&shell, cx);
    click(cx, "project-tabs-tickets");
    let (five, six) = ticket_rows(&shell, cx);
    at_rest(cx);
    assert_eq!(
        label(cx, &format!("{five}-spec")).as_deref(),
        Some("Write the spec")
    );

    click(cx, &format!("{five}-spec"));
    until(&shell, cx, "the daemon wrote a spec of the ticket", |_| {
        user.call("spec.list", json!({"project": "app"})).unwrap()["specs"]
            .as_array()
            .is_some_and(|specs| specs.len() == 1)
    });
    let spec = &user.call("spec.list", json!({"project": "app"})).unwrap()["specs"][0];
    assert_eq!(spec["tickets"], json!(["#5"]));
    assert_eq!(spec["mode"], "internal");
    let id = spec["spec"].as_u64().unwrap();

    until(&shell, cx, "the row offers to open it", |cx| {
        label(cx, &format!("{five}-spec")).as_deref() == Some("Open the spec")
    });
    // The other ticket has none.
    assert_eq!(
        label(cx, &format!("{six}-spec")).as_deref(),
        Some("Write the spec")
    );
    settle(cx);
    click(cx, &format!("{five}-spec"));
    until(&shell, cx, "the spec's page shows", |cx| {
        spec_page(&shell, cx).is_some_and(|page| page.read_with(cx, |p, _| p.spec() == id))
    });
}

/// Specs' default mode for specs from a ticket, in the project's own settings.
fn project_default_mode(user: &User, mode: &str) {
    user.call(
        "extension.set",
        json!({"name": "specs", "project": "app", "settings": {"mode": mode}}),
    )
    .unwrap();
}

#[gpui_kit::test]
fn write_the_spec_starts_without_asking(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    project_default_mode(&user, "ticket");
    let (shell, cx) = window(&user, cx);
    open_project(&shell, cx);
    click(cx, "project-tabs-tickets");
    let (five, _) = ticket_rows(&shell, cx);
    at_rest(cx);

    click(cx, &format!("{five}-spec"));
    // No dialog opens: the spec starts at once, in the project's default mode.
    until(&shell, cx, "the daemon wrote a spec of the ticket", |_| {
        user.call("spec.list", json!({"project": "app"})).unwrap()["specs"]
            .as_array()
            .is_some_and(|specs| specs.len() == 1)
    });
    settle(cx);
    assert!(!found(cx, "write-spec-mode"));
    let spec = &user.call("spec.list", json!({"project": "app"})).unwrap()["specs"][0];
    assert_eq!(spec["mode"], "ticket");
}

#[gpui_kit::test]
fn write_the_spec_as_opens_the_choice_preselected_on_the_default(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    project_default_mode(&user, "ticket");
    let (shell, cx) = window(&user, cx);
    open_project(&shell, cx);
    click(cx, "project-tabs-tickets");
    let (five, _) = ticket_rows(&shell, cx);
    at_rest(cx);

    click(cx, &format!("ticket-spec-more-{five}"));
    let entry = format!("{five}-spec-as");
    until(&shell, cx, "the menu opens", |cx| found(cx, &entry));
    click(cx, &entry);
    until(&shell, cx, "the choice opens", |cx| {
        found(cx, "write-spec-mode")
    });
    settle(cx);
    // Nothing started yet, and the default is the one chosen.
    assert!(
        user.call("spec.list", json!({"project": "app"})).unwrap()["specs"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let chosen = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, _| window.find(id.to_owned()).selected() == Some(true))
    };
    assert!(chosen(cx, "write-spec-mode-ticket"));
    assert!(!chosen(cx, "write-spec-mode-internal"));

    // The exception: this one spec is kept in Flottille.
    click(cx, "write-spec-mode-internal");
    settle(cx);
    click(cx, "write-spec-start");
    until(&shell, cx, "the daemon wrote a spec of the ticket", |_| {
        user.call("spec.list", json!({"project": "app"})).unwrap()["specs"]
            .as_array()
            .is_some_and(|specs| specs.len() == 1)
    });
    let spec = &user.call("spec.list", json!({"project": "app"})).unwrap()["specs"][0];
    assert_eq!(spec["mode"], "internal");
    // The default itself did not move.
    assert_eq!(
        listed(&user)["projects"][0]["settings"]["mode"],
        "ticket",
        "a single spec in another mode leaves the default alone"
    );
}

#[gpui_kit::test]
fn the_choice_of_where_a_spec_lives_says_kept_in_flottille_or_written_to_the_ticket(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let (shell, cx) = window(&user, cx);
    open_project(&shell, cx);
    click(cx, "project-tabs-tickets");
    let (five, _) = ticket_rows(&shell, cx);
    at_rest(cx);

    click(cx, &format!("ticket-spec-more-{five}"));
    let entry = format!("{five}-spec-as");
    until(&shell, cx, "the menu opens", |cx| found(cx, &entry));
    click(cx, &entry);
    until(&shell, cx, "the choice opens", |cx| {
        found(cx, "write-spec-mode")
    });
    settle(cx);
    assert_eq!(
        label(cx, "write-spec-mode-internal").as_deref(),
        Some("Kept in Flottille")
    );
    assert_eq!(
        label(cx, "write-spec-mode-ticket").as_deref(),
        Some("Written to the ticket")
    );
    assert_eq!(
        label(cx, "write-spec-mode-field-label").as_deref(),
        Some("Where the spec lives")
    );
}

#[gpui_kit::test]
fn no_specs_screen_is_shown_where_specs_is_off(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let spec = user
        .call("spec.new", json!({"project": "app", "title": "Sign out"}))
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    turn(&user, false, None);

    let (shell, cx) = window(&user, cx);
    open_project(&shell, cx);
    click(cx, "project-tabs-tickets");
    let (five, _) = ticket_rows(&shell, cx);
    at_rest(cx);
    let action = format!("{five}-spec");
    let none = |cx: &mut VisualTestContext| !found(cx, "project-tabs-specs") && !found(cx, &action);
    assert!(none(cx), "off globally, no screen of Specs");

    // On globally and off in the project: still none there.
    turn(&user, false, Some("app"));
    turn(&user, true, None);
    until(&shell, cx, "the window read the switches", |cx| {
        shell.read_with(cx, |s, cx| {
            s.extensions()
                .read(cx)
                .listed("specs")
                .is_some_and(|e| e.enabled)
        })
    });
    settle(cx);
    assert!(none(cx), "off in the project, no screen of Specs there");

    // Nor the page of one of its specs.
    open(
        &shell,
        cx,
        Selection::Spec {
            project: "app".into(),
            spec,
        },
    );
    settle(cx);
    assert!(spec_page(&shell, cx).is_none());

    // On in the project, they come.
    turn(&user, true, Some("app"));
    until(&shell, cx, "the window knows it is on there", |cx| {
        shell.read_with(cx, |s, cx| s.extensions().read(cx).active("specs", "app"))
    });
    // The spec's page asked for while it was off now shows.
    until(&shell, cx, "the spec's page shows", |cx| {
        spec_page(&shell, cx).is_some()
    });
    open_project(&shell, cx);
    until(&shell, cx, "the Specs tab comes", |cx| {
        found(cx, "project-tabs-specs")
    });
    click(cx, "project-tabs-tickets");
    until(&shell, cx, "the row's action comes", |cx| {
        found(cx, &action)
    });
}

/// The sections Ready needs, written from the user's door.
fn complete(user: &User, spec: u64) {
    for (section, content) in [
        ("problem", json!("Users forget their passwords.")),
        (
            "behaviour",
            json!([{"text": "A link sent by mail signs the user in once."}]),
        ),
    ] {
        user.call(
            "spec.write",
            json!({"spec": spec, "section": section, "content": content}),
        )
        .unwrap();
    }
}

/// The calls of the fake `gh` that start with `words`.
fn gh_calls(user: &User, words: &[&str]) -> usize {
    user.gh_received()
        .iter()
        .filter(|call| {
            let args = call["args"].as_array().unwrap();
            words.iter().enumerate().all(|(at, word)| args[at] == *word)
        })
        .count()
}

#[gpui_kit::test]
fn a_changed_ticket_offers_take_and_overwrite_on_the_spec_page(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    // Never read by Flottille, the ticket is not known to be as it last read it: Ready writes
    // nothing and the user chooses.
    let spec = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Sign in", "mode": "ticket", "tickets": ["#5"]}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    complete(&user, spec);
    let ready = user.call("spec.ready", json!({"spec": spec})).unwrap();
    assert_eq!(ready["ticket_write"]["state"], "changed", "{ready}");

    let (shell, cx) = window(&user, cx);
    open_spec(&shell, cx, spec);
    at_rest(cx);
    let said = label(cx, "spec-ticket-said").unwrap_or_default();
    assert!(said.contains("has not read #5 yet"), "{said}");
    assert!(found(cx, "spec-ticket-take") && found(cx, "spec-ticket-overwrite"));
    // What the user may choose is `space::SM` under what the ticket said.
    assert_eq!(
        bounds(cx, "spec-ticket-choice-block").top()
            - bounds(cx, "spec-ticket-said-block").bottom(),
        space::SM
    );

    // Overwrite asks first: a person's change is lost on the tracker.
    click(cx, "spec-ticket-overwrite");
    settle(cx);
    assert!(found(cx, "spec-ticket-confirm-action"));
    assert_eq!(gh_calls(&user, &["issue", "edit"]), 0);
    click(cx, "spec-ticket-confirm-action");
    until(&shell, cx, "the ticket is written", |_| {
        gh_calls(&user, &["issue", "edit"]) == 1
    });
    until(&shell, cx, "the page says it", |cx| {
        settle(cx);
        label(cx, "spec-ticket-said").is_some_and(|said| said.contains("written to #5"))
            && !found(cx, "spec-ticket-take")
    });

    // Take: another spec whose ticket changed goes back to Draft in one click.
    let other = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Typo", "mode": "ticket", "tickets": ["#6"]}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    complete(&user, other);
    user.call("spec.ready", json!({"spec": other})).unwrap();
    open_spec(&shell, cx, other);
    settle(cx);
    click(cx, "spec-ticket-take");
    until(&shell, cx, "the spec is a Draft again", |_| {
        show(&user, other)["status"] == "draft"
    });
    until(&shell, cx, "the choice folds away", |cx| {
        settle(cx);
        !found(cx, "spec-ticket-said") && label(cx, "spec-status").as_deref() == Some("Draft")
    });
    assert_eq!(gh_calls(&user, &["issue", "edit"]), 1);
}

#[gpui_kit::test]
fn the_departures_are_offered_at_done_and_posted_with_one_click(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let spec = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Typo", "mode": "internal", "tickets": ["#6"]}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    complete(&user, spec);
    let departures = "The ticket asks for the footer too: left out.";
    user.call(
        "spec.write",
        json!({"spec": spec, "section": "departures", "content": departures}),
    )
    .unwrap();
    user.call("spec.ready", json!({"spec": spec})).unwrap();

    let (shell, cx) = window(&user, cx);
    open_spec(&shell, cx, spec);
    at_rest(cx);
    // Read before Done, and not offered to post.
    assert_eq!(
        label(cx, "spec-departures-text").as_deref(),
        Some(departures)
    );
    assert!(!found(cx, "spec-departures-post"));

    // Done is read from what Flottille sees (#336): set beside the daemon, then read again.
    let connection = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    connection.busy_timeout(Duration::from_secs(5)).unwrap();
    connection
        .execute(
            "UPDATE ext_specs_specs SET status = 'done' WHERE id = ?1",
            [spec],
        )
        .unwrap();
    let page = spec_page(&shell, cx).unwrap();
    page.update(cx, |page, cx| page.read(cx));
    until(&shell, cx, "Post is offered", |cx| {
        settle(cx);
        found(cx, "spec-departures-post")
    });
    // The button is `space::MD` under the text it posts.
    assert_eq!(
        bounds(cx, "spec-departures-post-block").top()
            - bounds(cx, "spec-departures-text").bottom(),
        space::MD
    );
    assert_eq!(
        gh_calls(&user, &["issue", "comment"]),
        0,
        "nothing is posted on its own"
    );

    click(cx, "spec-departures-post");

    until(&shell, cx, "the comment is posted", |_| {
        gh_calls(&user, &["issue", "comment"]) == 1
    });
    until(&shell, cx, "the page says it", |cx| {
        settle(cx);
        label(cx, "spec-departures-posted").is_some_and(|said| said.contains("#6"))
            && !found(cx, "spec-departures-post")
    });
}

/// The toasts shown now, as `(is_failure, title, second line)`.
fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<(bool, String, String)> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|t| {
                (
                    t.is_failure(),
                    t.title().to_owned(),
                    t.second_line().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    })
}

#[gpui_kit::test]
fn the_ready_toast_follows_what_became_of_the_ticket(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    // Read at "Write the spec": Ready writes it.
    let written = user
        .call(
            "spec.from_ticket",
            json!({"project": "app", "ticket": "#5", "mode": "ticket"}),
        )
        .unwrap()["spec"]["spec"]
        .as_u64()
        .unwrap();
    // Never read: Ready writes nothing and the user chooses.
    let unread = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Typo", "mode": "ticket", "tickets": ["#6"]}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    // Not on the tracker: its read fails.
    let failing = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Gone", "mode": "ticket", "tickets": ["#9"]}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    for spec in [written, unread, failing] {
        complete(&user, spec);
    }
    let (shell, cx) = window(&user, cx);

    for (spec, failure, title, said) in [
        (written, false, "Spec ready", "written to #5"),
        (
            unread,
            true,
            "The ticket was not written",
            "has not read #6",
        ),
        (
            failing,
            true,
            "The ticket was not written",
            "#9 could not be read",
        ),
    ] {
        open_spec(&shell, cx, spec);
        settle(cx);
        click(cx, "spec-ready");
        until(
            &shell,
            cx,
            "the toast says what became of the ticket",
            |cx| {
                toasts(&shell, cx)
                    .iter()
                    .any(|(f, t, s)| *f == failure && t == title && s.contains(said))
            },
        );
    }
}

#[gpui_kit::test]
fn a_ticket_nobody_knows_to_be_written_is_not_said_unwritten(cx: &mut TestAppContext) {
    let user = user().with_env("FLOTTILLE_FORGE_TIMEOUT_MS", "4500");
    project(&user);
    turn(&user, true, None);
    let spec = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Cut off", "mode": "ticket"}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    complete(&user, spec);
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("gh/script.json")).unwrap())
            .unwrap();
    script["cut"] = json!({"issue create": {}});
    user.gh_script(script);
    let (shell, cx) = window(&user, cx);
    open_spec(&shell, cx, spec);
    settle(cx);
    click(cx, "spec-ready");

    until(&shell, cx, "the toast says it is not known", |cx| {
        toasts(&shell, cx).iter().any(|(_, title, said)| {
            title == "The ticket may not be written" && said.contains("it is not known whether")
        })
    });
    assert!(
        toasts(&shell, cx)
            .iter()
            .all(|(_, title, said)| !title.contains("not written") && !said.contains("Not written")),
    );
}

#[gpui_kit::test]
fn departures_refused_are_said_not_posted_and_cut_ones_that_they_may_be(cx: &mut TestAppContext) {
    let user = user().with_env("FLOTTILLE_FORGE_TIMEOUT_MS", "4500");
    project(&user);
    turn(&user, true, None);
    let spec = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Footer", "tickets": ["#6"]}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    complete(&user, spec);
    user.call(
        "spec.write",
        json!({"spec": spec, "section": "departures", "content": "The footer is left out."}),
    )
    .unwrap();
    user.call("spec.ready", json!({"spec": spec})).unwrap();
    rusqlite::Connection::open(user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute(
            "UPDATE ext_specs_specs SET status = 'done' WHERE id = ?1",
            [spec],
        )
        .unwrap();
    let held: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("gh/script.json")).unwrap())
            .unwrap();
    let (shell, cx) = window(&user, cx);
    open_spec(&shell, cx, spec);
    for (key, value, title) in [
        (
            "fail",
            json!({"acme/app": "HTTP 422: Validation Failed"}),
            "The comment was not posted",
        ),
        (
            "cut",
            json!({"issue comment": {}}),
            "The comment may not be posted",
        ),
    ] {
        let mut script = held.clone();
        script[key] = value;
        user.gh_script(script);
        until(&shell, cx, "Post is offered", |cx| {
            settle(cx);
            found(cx, "spec-departures-post")
        });
        click(cx, "spec-departures-post");
        until(&shell, cx, title, |cx| {
            toasts(&shell, cx).iter().any(|(_, said, _)| said == title)
        });
    }
}

/// A spec of ticket #5, complete and made Ready.
fn ready_spec(user: &User) -> u64 {
    let spec = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Magic link", "tickets": ["#5"]}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    complete(user, spec);
    user.call("spec.ready", json!({"spec": spec})).unwrap();
    spec
}

#[gpui_kit::test]
fn launch_development_on_the_spec_page_puts_it_in_progress_and_says_so(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let spec = ready_spec(&user);
    let (shell, cx) = window(&user, cx);
    open_spec(&shell, cx, spec);
    until(&shell, cx, "Launch development is offered", |cx| {
        found(cx, "spec-develop")
    });

    click(cx, "spec-develop");

    until(&shell, cx, "the spec is in progress", |_| {
        show(&user, spec)["status"] == "in_progress"
    });
    until(&shell, cx, "the launch is said", |cx| {
        toasts(&shell, cx)
            .iter()
            .any(|(failed, title, _)| !failed && title == "Development launched")
    });
    // Once it is In progress, the button folds away: one development at a time.
    until(&shell, cx, "Launch development folds away", |cx| {
        !found(cx, "spec-develop")
    });
    assert_eq!(label(cx, "spec-status").as_deref(), Some("In progress"));
}

#[gpui_kit::test]
fn the_specs_tab_menu_launches_a_development(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let spec = ready_spec(&user);
    let (shell, cx) = window(&user, cx);
    open_project(&shell, cx);
    until(&shell, cx, "the Specs tab counts it", |cx| {
        label(cx, "project-tabs-specs-count").as_deref() == Some("1")
    });
    click(cx, "project-tabs-specs");
    let more = format!("specs-more-spec-{spec}");
    until(&shell, cx, "the row's menu", |cx| found(cx, &more));

    settle(cx);
    click(cx, &more);
    let entry = format!("spec-{spec}-develop");
    until(&shell, cx, "the menu opens", |cx| found(cx, &entry));
    click(cx, &entry);

    until(&shell, cx, "the spec is in progress", |_| {
        show(&user, spec)["status"] == "in_progress"
    });
}

#[gpui_kit::test]
fn the_session_page_shows_the_spec_its_session_develops(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let spec = ready_spec(&user);
    let agent = user.call("spec.develop", json!({"spec": spec})).unwrap()["agent"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&agent)).is_some())
    });

    cx.update(|window, cx| window.click(session_id(&agent), cx));

    until(&shell, cx, "the session's Spec line", |cx| {
        label(cx, "rail-line-spec").is_some_and(|said| {
            said.contains(&format!(
                "Spec {spec} Magic link, developed by this session"
            ))
        })
    });
    click(cx, "rail-spec");
    until(&shell, cx, "the spec's page opens", |cx| {
        spec_page(&shell, cx).is_some_and(|page| page.read_with(cx, |p, _| p.spec() == spec))
    });
}

/// "Launch development" on the daemon's side: the client of the development session.
fn developing(user: &User, spec: u64) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call("spec.develop", json!({"spec": spec})).unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

fn amend(mcp: &Mcp, spec: u64, content: Value) {
    let answer = mcp.call(
        "spec",
        json!({"action": "amend", "spec": spec, "section": "behaviour", "content": content,
            "why": "The user chose it while trying the first version."}),
    );
    assert!(!answer.error, "{}", answer.text);
}

#[gpui_kit::test]
fn an_amendment_waits_on_the_spec_page_and_folds_away_once_answered(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let spec = ready_spec(&user);
    let mcp = developing(&user, spec);
    amend(
        &mcp,
        spec,
        json!({"id": "C1", "text": "A link sent by mail signs the user in once, for a day."}),
    );
    amend(
        &mcp,
        spec,
        json!({"text": "The link names the device it was asked from."}),
    );
    let (shell, cx) = window(&user, cx);
    open_spec(&shell, cx, spec);
    let numbers: Vec<u64> = show(&user, spec)["amendments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["amendment"].as_u64().unwrap())
        .collect();
    let (changed, added) = (numbers[0], numbers[1]);
    until(&shell, cx, "both amendments wait on the page", |cx| {
        found(cx, &format!("spec-amendment-{changed}"))
            && found(cx, &format!("spec-amendment-{added}"))
    });
    assert_eq!(
        label(cx, &format!("spec-amendment-{changed}-why")).as_deref(),
        Some("The user chose it while trying the first version.")
    );
    settle(cx);

    // Accepted: its card folds away, and C1 shows it was decided during development, its old
    // text folded under the new one.
    click(cx, &format!("spec-amendment-{changed}-accept"));
    until(&shell, cx, "C1 is marked", |cx| {
        label(cx, "spec-behaviour-C1-decided")
            .is_some_and(|said| said.starts_with("Decided during development, "))
    });
    assert!(step(cx) > 0, "the card folds away and the mark unfolds");
    settle(cx);
    assert!(!found(cx, &format!("spec-amendment-{changed}")));
    assert!(label(cx, "spec-behaviour-C1").is_some_and(|said| said.contains("for a day")),);
    assert!(!found(cx, "spec-behaviour-C1-was-text"));
    click(cx, "spec-behaviour-C1-was-toggle");
    assert!(step(cx) > 0, "the old text unfolds");
    settle(cx);
    assert_eq!(
        label(cx, "spec-behaviour-C1-was-text").as_deref(),
        Some("A link sent by mail signs the user in once.")
    );
    assert!(
        toasts(&shell, cx)
            .iter()
            .any(|(failed, title, _)| !failed && title == "Amendment accepted")
    );

    // Refused: the spec is unchanged, and the amendment is kept, folded.
    click(cx, &format!("spec-amendment-{added}-refuse"));
    until(&shell, cx, "the refused ones are offered", |cx| {
        found(cx, "spec-amendments-refused-toggle")
    });
    settle(cx);
    assert!(!found(cx, &format!("spec-amendment-{added}")));
    assert!(!found(cx, "spec-behaviour-C2"));
    assert!(!found(cx, &format!("spec-amendment-{added}-refused")));
    click(cx, "spec-amendments-refused-toggle");
    settle(cx);
    assert!(found(cx, &format!("spec-amendment-{added}-refused")));
    at_rest(cx);
}

#[gpui_kit::test]
fn a_long_spec_stays_inside_its_cards(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let long = format!("{} {}", guard::UNBROKEN, guard::SPACED);
    let spec = user
        .call("spec.new", json!({"project": "app", "title": long}))
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    user.call(
        "spec.write",
        json!({"spec": spec, "section": "behaviour", "content": [{"text": long}]}),
    )
    .unwrap();
    let opened = user.received_requests("session/new").len();
    let writing = user
        .call(
            "spec.new",
            json!({"project": "app", "idea": "Write a long one"}),
        )
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let asked = writing["spec"]["spec"].as_u64().unwrap();
    let answer = mcp.call(
        "spec",
        json!({"action": "ask", "spec": asked, "questions": [{
            "question": long,
            "options": [&guard::UNBROKEN[..58], &guard::SPACED[..58]],
            "recommended": &guard::SPACED[..58],
            "reason": long
        }]}),
    );
    assert!(!answer.error, "{}", answer.text);
    let question = question_of(&user, asked);

    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(guard::NARROW), px(1600.)));
    open_project(&shell, cx);
    click(cx, "project-tabs-specs");
    settle(cx);
    guard::assert_stays_inside(&shell, cx, "project-specs-list".to_owned());
    open_spec(&shell, cx, spec);
    cx.simulate_resize(size(px(guard::NARROW), px(1600.)));
    settle(cx);
    guard::assert_stays_inside(&shell, cx, "spec-header".to_owned());
    open_spec(&shell, cx, asked);
    cx.simulate_resize(size(px(guard::NARROW), px(1600.)));
    settle(cx);
    guard::assert_stays_inside(&shell, cx, format!("spec-question-{question}"));
}

#[gpui_kit::test]
fn the_guard_waits_for_a_spec_written_after_the_list_opened(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    user.call(
        "spec.new",
        json!({"project": "app", "title": "Written first"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(guard::NARROW), px(1600.)));
    open_project(&shell, cx);
    click(cx, "project-tabs-specs");
    settle(cx);
    // The daemon sends the new spec; the window has it only once the shell polls its updates.
    let late = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Written late"}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    guard::assert_stays_inside(&shell, cx, format!("spec-{late}"));
}

/// What `spec-sessions` is taller than its header and its sentence, with no session to list, as
/// the page drew it before blocks held their own space (`origin/dev`, #884).
const EMPTY_SESSIONS_BELOW_SENTENCE: f32 = 0.;

#[gpui_kit::test]
fn a_sessions_section_with_no_session_ends_under_its_sentence(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let (spec, _writer, _mcp) = new_spec(&user);
    let connection = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    connection.busy_timeout(Duration::from_secs(5)).unwrap();
    connection
        .execute(
            "UPDATE ext_specs_specs SET writer = NULL WHERE id = ?1",
            [spec],
        )
        .unwrap();

    let (shell, cx) = window(&user, cx);
    open_spec(&shell, cx, spec);
    at_rest(cx);

    assert!(!found(cx, "spec-sessions-list"), "no session to list");
    let below =
        bounds(cx, "spec-sessions-box").bottom() - bounds(cx, "spec-sessions-sentence").bottom();
    assert_eq!(
        f32::from(below),
        EMPTY_SESSIONS_BELOW_SENTENCE,
        "blocks that are all folded take no room in their section"
    );
}

#[gpui_kit::test]
fn a_spec_section_is_edited_in_the_window(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let spec = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Sign in with a link"}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    let (shell, cx) = window(&user, cx);
    let page = open_spec(&shell, cx, spec);
    assert!(
        page.read_with(cx, |p, cx| p.can_edit(cx)),
        "a Draft is edited"
    );

    // The Problem is a text: the editor opens on it, and Save writes it whole.
    click(cx, "spec-problem-edit");
    until(&shell, cx, "the editor opens", |cx| {
        found(cx, "spec-edit-modal")
    });
    click(cx, "spec-edit-text");
    cx.simulate_input("A link sent by mail signs the user in.");
    click(cx, "spec-edit-save");
    until(&shell, cx, "the editor closes", |cx| {
        !found(cx, "spec-edit-modal")
    });
    assert_eq!(
        show(&user, spec)["problem"],
        "A link sent by mail signs the user in."
    );
    until(&shell, cx, "the page says it", |cx| {
        label(cx, "spec-problem-text").as_deref() == Some("A link sent by mail signs the user in.")
    });

    // A list is written as the daemon takes it: an item with no identifier is a new one.
    click(cx, "spec-behaviour-edit");
    until(&shell, cx, "the editor opens on the list", |cx| {
        found(cx, "spec-edit-modal")
    });
    click(cx, "spec-edit-text");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(r#"[{"text": "A link signs the user in once."}]"#);
    click(cx, "spec-edit-save");
    until(&shell, cx, "the editor closes again", |cx| {
        !found(cx, "spec-edit-modal")
    });
    let written = show(&user, spec);
    assert_eq!(written["behaviour"][0]["id"], "C1");
    assert_eq!(
        written["behaviour"][0]["text"],
        "A link signs the user in once."
    );

    // What the daemon refuses, or cannot read, is said in the dialog, which stays open.
    click(cx, "spec-behaviour-edit");
    until(&shell, cx, "the editor opens a third time", |cx| {
        found(cx, "spec-edit-modal")
    });
    click(cx, "spec-edit-text");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("[");
    click(cx, "spec-edit-save");
    until(&shell, cx, "the dialog says why", |cx| {
        found(cx, "spec-edit-error")
    });
    assert!(found(cx, "spec-edit-modal"));
    assert_eq!(
        show(&user, spec)["behaviour"][0]["id"],
        "C1",
        "nothing was written"
    );
    click(cx, "spec-edit-modal-cancel");
    until(&shell, cx, "the dialog closes", |cx| {
        !found(cx, "spec-edit-modal")
    });

    // Past Draft nothing is edited: the daemon refuses it, so the buttons wait.
    user.call("spec.ready", json!({"spec": spec})).unwrap();
    until(&shell, cx, "the page is Ready", |cx| {
        label(cx, "spec-status").as_deref() == Some("Ready")
    });
    settle(cx);
    assert!(!page.read_with(cx, |p, cx| p.can_edit(cx)));
}

#[gpui_kit::test]
fn a_late_save_does_not_close_the_editor_of_a_spec_section_opened_since(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let spec = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Sign in with a link"}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    let (shell, cx) = window(&user, cx);
    let page = open_spec(&shell, cx, spec);
    let refused = format!("The section Expected behaviour of the spec {spec} was not saved");
    // One saved, then one refused: no item the spec can take.
    for (section, typed, said) in [
        ("problem", "A link sent by mail.", "Section saved"),
        ("behaviour", r#"[{"nothing": 1}]"#, refused.as_str()),
    ] {
        page.update_in(cx, |p, window, cx| p.open_edit(section, window, cx));
        settle(cx);
        click(cx, "spec-edit-text");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(typed);
        // The window reads an answer only as it is polled.
        click(cx, "spec-edit-save");
        settle(cx);
        assert!(found(cx, "spec-edit-modal"), "the answer waits");
        click(cx, "spec-edit-modal-cancel");
        settle(cx);
        assert!(!found(cx, "spec-edit-modal"));
        page.update_in(cx, |p, window, cx| p.open_edit("notes", window, cx));
        settle(cx);
        until(&shell, cx, said, |cx| {
            shell.read_with(cx, |s, cx| {
                let toasts = s.toasts().read(cx);
                toasts.toasts().any(|toast| toast.title() == said)
            })
        });
        settle(cx);
        assert!(found(cx, "spec-edit-modal"), "{said}: closed");
        assert_eq!(
            label(cx, "spec-edit-modal-title").as_deref(),
            Some("Edit what the agent found")
        );
        assert!(!found(cx, "spec-edit-error"), "{said}");
        click(cx, "spec-edit-modal-cancel");
        settle(cx);
    }
}

#[gpui_kit::test]
fn a_ticket_is_linked_to_a_spec_and_unlinked(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let spec = user
        .call(
            "spec.new",
            json!({"project": "app", "title": "Fix the sign in", "tickets": ["#5"]}),
        )
        .unwrap()["spec"]
        .as_u64()
        .unwrap();
    let (shell, cx) = window(&user, cx);
    open_spec(&shell, cx, spec);
    assert!(found(cx, "spec-ticket-row-5"), "the ticket it covers");
    assert_eq!(
        label(cx, "spec-link-ticket").as_deref(),
        Some("Link a ticket…")
    );

    // A search among the project's tickets: the one it covers is not offered again.
    click(cx, "spec-link-ticket");
    until(&shell, cx, "the tickets are offered", |cx| {
        found(cx, "spec-link-pick-6")
    });
    assert!(!found(cx, "spec-link-pick-5"));
    click(cx, "spec-link-search");
    cx.simulate_input("typo");
    until(&shell, cx, "the search keeps what matches", |cx| {
        found(cx, "spec-link-pick-6")
    });
    click(cx, "spec-link-pick-6");
    until(&shell, cx, "the dialog closes", |cx| {
        !found(cx, "spec-link-modal")
    });
    assert_eq!(show(&user, spec)["tickets"], json!(["#5", "#6"]));
    until(&shell, cx, "its row unfolds", |cx| {
        found(cx, "spec-ticket-row-6")
    });
    settle(cx);

    // Unlink is in the row's ⋯.
    click(cx, "spec-ticket-row-6-more");
    click(cx, "spec-ticket-row-6-unlink");
    until(&shell, cx, "its row folds away", |cx| {
        !found(cx, "spec-ticket-row-6")
    });
    assert_eq!(show(&user, spec)["tickets"], json!(["#5"]));

    // The last ticket of such a spec stays: the daemon refuses, and a toast says it.
    click(cx, "spec-ticket-row-5-more");
    click(cx, "spec-ticket-row-5-unlink");
    until(&shell, cx, "a refusal is said", |cx| {
        toasts(&shell, cx).iter().any(|(failure, _, _)| *failure)
    });
    assert_eq!(show(&user, spec)["tickets"], json!(["#5"]));
    assert!(found(cx, "spec-ticket-row-5"));
}

#[gpui_kit::test]
fn the_specs_list_filters_by_status_and_project(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    turn(&user, true, None);
    let new = |title: &str| {
        user.call("spec.new", json!({"project": "app", "title": title}))
            .unwrap()["spec"]
            .as_u64()
            .unwrap()
    };
    let (drafted, ready) = (new("Sign in with a link"), new("Sign out"));
    user.call(
        "spec.write",
        json!({"spec": ready, "section": "behaviour",
            "content": [{"text": "The session ends at once."}]}),
    )
    .unwrap();
    user.call("spec.ready", json!({"spec": ready})).unwrap();

    let (shell, cx) = window(&user, cx);
    open_project(&shell, cx);
    until(&shell, cx, "the Specs tab counts them", |cx| {
        label(cx, "project-tabs-specs-count").as_deref() == Some("2")
    });
    click(cx, "project-tabs-specs");
    at_rest(cx);
    // One chip per status, each with how many specs it holds; the list is that project's.
    assert_eq!(label(cx, "specs-filter-all").as_deref(), Some("All 2"));
    assert_eq!(label(cx, "specs-filter-draft").as_deref(), Some("Draft 1"));
    assert_eq!(label(cx, "specs-filter-ready").as_deref(), Some("Ready 1"));
    assert!(found(cx, &format!("spec-{drafted}")) && found(cx, &format!("spec-{ready}")));

    click(cx, "specs-filter-ready");
    until(&shell, cx, "the draft folds away", |cx| {
        !found(cx, &format!("spec-{drafted}"))
    });
    assert!(found(cx, &format!("spec-{ready}")));
    // The chosen chip clicked again goes back to all.
    click(cx, "specs-filter-ready");
    until(&shell, cx, "the draft is back", |cx| {
        found(cx, &format!("spec-{drafted}"))
    });
    assert!(found(cx, &format!("spec-{ready}")));
}
