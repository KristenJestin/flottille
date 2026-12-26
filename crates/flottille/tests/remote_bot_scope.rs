//! A bot's scope across machines (`docs/bots.md`, "Its scope"; `docs/remote.md`, "Machines are
//! one"): a session of another machine is reached as one of this machine. Out of the scope it is
//! refused before anything is asked, on either machine. In the scope it is reached with no leave
//! per pair, the machine it runs on judging the call through the scope the signed call carries.
//! `sessions` lists it, and a project of another machine may be in the scope. A hub served in the
//! test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders and fake
//! agents.

use crate::common;
use crate::remote_bot_sessions::task_for;
use crate::remote_launch::{
    Machine, TestHub, allowing, done, eventually, id_in, launched, pair, pc_and_server,
    pc_and_server_with, prompted, refusal, refused, runner_user, sent_with, server_user, sign_in,
};
use crate::remote_session_tools::night_lead_of;

use common::mcp::{Answer, Mcp, server_of};
use flottille_link::{BotScope, Call, MachineMessage};
use serde_json::{Value, json};

/// The session the user started on the server in its project `app`.
pub(crate) const NIGHT: &str = "Night lead of the export";
/// The session the user started on the server in its project `site`, which pc has not.
pub(crate) const DOCS: &str = "Publish the docs";

/// A session the user starts on `machine` in `project`, idle after its first turn, titled
/// `title`: its id.
fn user_session(machine: &Machine, project: &str, title: &str) -> String {
    let started = machine
        .user
        .call("agent.run", json!({"project": project, "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the session's first turn", || {
        machine.agent(&id)["state"] == "idle"
    });
    machine
        .user
        .call("agent.rename", json!({"agent": id, "title": title}))
        .unwrap();
    id
}

/// Waits until `machine`'s daemon lists the session `id` of another machine.
fn listed_on(machine: &Machine, id: &str) {
    eventually("the other machine's session listed", || {
        let lists = machine.user.call("remote.sessions", json!({})).unwrap();
        lists["machines"].as_array().unwrap().iter().any(|listed| {
            listed["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|session| session["id"] == id)
        })
    });
}

/// `pc` and `server` linked. Both have `app`, and the server alone has `site`. On the server, a
/// session the user started in each, which pc lists: their ids.
fn machines() -> (TestHub, Machine, Machine, String, String) {
    machines_with(server_user(allowing()))
}

/// [`machines`], the server being `server`'s machine.
pub(crate) fn machines_with(server: common::User) -> (TestHub, Machine, Machine, String, String) {
    let pc = runner_user();
    sign_in(&pc);
    machines_of(pc, server)
}

/// [`machines_with`], `pc` the machine of `pc`, who is signed in already.
pub(crate) fn machines_of(
    pc: common::User,
    server: common::User,
) -> (TestHub, Machine, Machine, String, String) {
    let (hub, pc, server) = pc_and_server_with("runner", pc, server, Some(""));
    let folder = server.folder();
    server.user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    server.git(&folder, &["add", "."]);
    server.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let site = server.user.path("work/site");
    server.user.git_init(&site);
    std::fs::write(site.join("README.md"), "site\n").unwrap();
    server.git(&site, &["add", "."]);
    server.git(&site, &["commit", "--quiet", "-m", "start"]);
    server
        .user
        .call("project.add", json!({"folder": site, "name": "site"}))
        .unwrap();
    let night = user_session(&server, "app", NIGHT);
    let docs = user_session(&server, "site", DOCS);
    listed_on(&pc, &night);
    listed_on(&pc, &docs);
    (hub, pc, server, night, docs)
}

/// The bot Ada of `pc`, in `mode`, its scope `scope` (set once pc knows the
/// projects the server has), once it answered its first message: its id and its MCP session.
pub(crate) fn bot(pc: &Machine, mode: &str, scope: Value) -> (String, Mcp) {
    let made = pc
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": mode}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    eventually("the scope taken", || {
        pc.user
            .call("bot.set", json!({"bot": id, "scope": scope}))
            .is_ok()
    });
    let opened = pc.user.received_requests("session/new").len();
    pc.user
        .call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&pc.user, opened);
    eventually("the bot's answer", || pc.agent(&id)["state"] == "idle");
    (id, Mcp::initialize(&url, &authorization))
}

pub(crate) fn no_request(machine: &Machine) -> bool {
    machine.requests().is_empty()
}

pub(crate) fn passed(answer: &Answer) -> &str {
    let text = done(answer);
    assert!(!text.contains("request #"), "held: {text}");
    text
}

#[test]
fn a_session_of_another_machine_out_of_the_bots_scope_is_refused_before_anything_is_asked() {
    let (_hub, pc, server, _night, docs) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app"]));
    let outside =
        "refused: site is not in this bot's scope (app): the user changes it in the bot's settings";

    for (tool, args) in [
        ("session_read", json!({"session": docs})),
        ("session_read", json!({"project": "site", "session": DOCS})),
        (
            "session_send",
            json!({"session": docs, "text": "Merge it."}),
        ),
        ("agent_stop", json!({"agent_id": docs})),
    ] {
        let answer = mcp.call(tool, args);
        assert_eq!(refused(&answer), outside, "{tool}");
    }
    assert!(no_request(&server));
    assert!(no_request(&pc));
    // Nothing of it reached the server: its session goes on, written to by nobody.
    assert_eq!(server.agent(&docs)["state"], "idle");
    assert!(
        !server
            .prompts()
            .iter()
            .any(|prompt| prompt.contains("Merge it."))
    );
}

#[test]
fn a_bot_s_message_to_a_session_the_user_opened_on_another_machine_says_once_who_it_is() {
    let (_hub, pc, server, _night, docs) = machines();
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let first = mcp.call(
        "session_send",
        json!({"session": docs, "text": "Merge it once green."}),
    );
    let first = passed(&first).to_owned();
    prompted(&server, "Merge it once green.");
    let second = mcp.call(
        "session_send",
        json!({"session": docs, "text": "And tag it."}),
    );
    passed(&second);
    prompted(&server, "And tag it.");

    // As on one machine: by its name alone, told once who it is and how an answer reaches it.
    assert!(
        first.contains("read its answer with session_read"),
        "{first}"
    );
    let written: Vec<String> = flottille_core::store::Store::open_read_only(
        &server.user.path("state/flottille/flottille.db"),
    )
    .unwrap()
    .last_deliveries_of(&docs, "session", 8)
    .unwrap()
    .into_iter()
    .rev()
    .map(|delivery| delivery.body)
    .collect();
    assert_eq!(written.len(), 2, "{written:?}");
    assert!(
        written[0].starts_with("Ada wrote to this session:"),
        "{written:?}"
    );
    assert!(!written[0].contains(&ada), "{written:?}");
    assert!(
        written[0].contains("Ada is the user's bot: it manages work for them."),
        "{written:?}"
    );
    assert!(
        written[1].starts_with("Ada wrote to this session:"),
        "{written:?}"
    );
    assert!(
        !written[1].contains("is the user's bot"),
        "told once: {written:?}"
    );
}

#[test]
fn a_bot_reaches_a_session_of_its_scope_on_another_machine_with_no_leave() {
    let (_hub, pc, server, night, docs) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let read = mcp.call("session_read", json!({"session": docs}));
    passed(&read);
    let sent = mcp.call(
        "session_send",
        json!({"session": docs, "text": "Merge it once green."}),
    );
    passed(&sent);
    prompted(&server, "Merge it once green.");
    // By its title in its project alike.
    let sent = mcp.call(
        "session_send",
        json!({"project": "app", "session": NIGHT, "text": "Wrap up the export."}),
    );
    passed(&sent);
    prompted(&server, "Wrap up the export.");
    assert!(no_request(&server), "{:#?}", server.requests());

    // Ending one it did not launch is judged in its mode, Full: it ends.
    let ended = mcp.call("agent_stop", json!({"agent_id": night}));
    passed(&ended);
    eventually("the session ended", || {
        server.agent(&night)["state"] == "ended"
    });
    assert!(no_request(&server), "{:#?}", server.requests());
}

#[test]
fn a_bots_message_to_a_session_of_its_scope_on_another_machine_in_ask_is_judged_not_a_leave() {
    let (_hub, pc, server, _night, docs) = machines();
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));

    let sent = mcp.call(
        "session_send",
        json!({"session": docs, "text": "Merge it once green."}),
    );

    let text = done(&sent);
    assert!(text.contains("request #"), "not held: {text}");
    eventually("the server's request", || !no_request(&server));
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "{requests:#?}");
    assert_eq!(requests[0]["tool"], "session_send");
    assert_eq!(requests[0]["class"], "judge", "{:#?}", requests[0]);
    let reasons = requests[0]["reasons"].to_string();
    assert!(!reasons.contains("the user lets it"), "{reasons}");
}

#[test]
fn sessions_lists_the_sessions_of_its_scope_on_another_machine() {
    let (_hub, pc, _server, night, docs) = machines();
    let (id, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let listed = mcp.call("sessions", json!({}));
    let text = passed(&listed);
    assert!(
        text.contains(&format!("{DOCS} · {docs} · site · on server")),
        "{text}"
    );
    assert!(
        text.contains(&format!("{NIGHT} · {night} · app · on server")),
        "{text}"
    );

    let only_app = mcp.call("sessions", json!({"project": "app"}));
    assert!(!passed(&only_app).contains(&docs));

    pc.user
        .call("bot.set", json!({"bot": id, "scope": ["app"]}))
        .unwrap();
    let listed = mcp.call("sessions", json!({}));
    assert!(!passed(&listed).contains(&docs));
}

/// On `machine`, the user's session "Write the docs" in `app`, in Full, which leads three: its id
/// and theirs, each listed on `on`.
fn leading_three(machine: &Machine, on: &Machine) -> (String, Vec<String>) {
    let opened = machine.user.received_requests("session/new").len();
    let lead = user_session(machine, "app", "Write the docs");
    let (url, authorization) = server_of(&machine.user, opened);
    machine
        .user
        .call("agent.mode", json!({"agent": lead, "mode": "full"}))
        .unwrap();
    let mcp = Mcp::initialize(&url, &authorization);
    let led: Vec<String> = ["Proofs", "Index", "Glossary"]
        .iter()
        .map(|title| {
            let launched = mcp.call(
                "agent_launch",
                json!({"kind": "led", "title": title, "brief": "hello"}),
            );
            passed(&launched);
            let titled = || {
                machine.user.call("agent.list", json!({})).unwrap()["agents"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|agent| agent["title"] == *title)
                    .map(|agent| agent["id"].as_str().unwrap().to_owned())
            };
            eventually("the led session", || titled().is_some());
            titled().unwrap()
        })
        .collect();
    listed_on(on, &lead);
    for id in &led {
        listed_on(on, id);
    }
    (lead, led)
}

#[test]
fn a_session_leading_three_on_another_machine_the_bot_lists_one_and_refuses_the_led() {
    let (_hub, pc, server, _night, _docs) = machines();
    let (lead, led) = leading_three(&server, &pc);
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let listed = mcp.call("sessions", json!({}));
    let text = passed(&listed);
    assert!(text.contains(&lead), "{text}");
    for id in &led {
        assert!(!text.contains(id.as_str()), "{text}");
    }

    for (tool, args) in [
        ("session_read", json!({"session": led[0]})),
        (
            "session_send",
            json!({"session": led[0], "text": "Merge it."}),
        ),
        ("agent_stop", json!({"agent_id": led[0]})),
    ] {
        let answer = mcp.call(tool, args);
        assert!(
            refused(&answer).contains("another session launched"),
            "{tool}: {}",
            answer.text
        );
    }
    assert!(no_request(&server), "{:#?}", server.requests());
    assert_eq!(server.agent(&led[0])["state"], "idle");
}

#[test]
fn a_session_a_bot_launched_on_another_machine_is_listed_and_attached() {
    let (_hub, pc, server, _night, _docs) = machines();
    pc.wait_for_offer("server", 12);
    // The server runs it in a project of its own for pc's `app`: all projects are in the scope.
    let (_, mcp) = bot(&pc, "full", json!("all"));
    let task = task_for(&mcp, "Finish the export");
    let answer = launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "project": "app", "task": task,
            "title": "Finish the export", "brief": "Finish the export."}),
    );
    let session = id_in(done(&answer));
    prompted(&server, "Finish the export.");
    // Once the server's list says its pilot, the bot of pc, it stays the user's.
    eventually("its pilot known here", || {
        let lists = pc.user.call("remote.sessions", json!({})).unwrap();
        lists["machines"].as_array().unwrap().iter().any(|listed| {
            listed["sessions"].as_array().unwrap().iter().any(|listed| {
                listed["id"] == session.as_str() && !listed["pilot_elsewhere"].is_null()
            })
        })
    });

    let listed = mcp.call("sessions", json!({}));
    assert!(passed(&listed).contains(&session), "{}", listed.text);

    let other = task_for(&mcp, "Review the export");
    let attached = mcp.call(
        "bot_task",
        json!({"action": "attach", "task": other, "sessions": [session]}),
    );
    passed(&attached);
}

#[test]
fn a_bots_read_of_a_session_of_another_machine_in_auto_asks_nothing() {
    let (_hub, pc, server, _night, docs) = machines();
    let (_, mcp) = bot(&pc, "auto", json!(["app", "site"]));

    let read = mcp.call("session_read", json!({"session": docs, "last": 6}));

    passed(&read);
    assert!(no_request(&server), "{:#?}", server.requests());
    assert!(no_request(&pc));
}

#[test]
fn a_project_only_another_machine_has_may_be_in_the_scope_and_an_unknown_one_may_not() {
    let (_hub, pc, _server, _night, _docs) = machines();
    let (id, _) = bot(&pc, "full", json!(["app", "site"]));

    let shown = pc.user.call("bot.show", json!({"bot": id})).unwrap();
    assert_eq!(shown["bot"]["scope"], json!(["app", "site"]));
    let (code, said) = pc
        .user
        .call("bot.set", json!({"bot": id, "scope": ["ghost"]}))
        .unwrap_err();
    assert_eq!(code, "not-found", "{said}");
}

/// A call of `tool` with `args` that pc's agent `caller` makes of the session `night`, its tree
/// in Full, claiming `bot`'s scope when one is given.
fn forged(caller: &str, night: &str, tool: &str, args: Value, bot: bool) -> MachineMessage {
    MachineMessage::Call(Box::new(Call {
        id: format!("call-{caller}-{tool}-{bot}"),
        launch: String::new(),
        caller: caller.into(),
        agent: night.into(),
        tool: tool.into(),
        arguments: args.to_string(),
        project: "app".into(),
        title: String::new(),
        tree: caller.into(),
        mode: "full".into(),
        switch: None,
        tools: vec![tool.into()],
        bot: bot.then(|| BotScope {
            home_of_before: String::new(),
            all: true,
            projects: Vec::new(),
            tasks: Vec::new(),
        }),
    }))
}

const NO_BOT: &str = "only a runner runs a bot";

#[test]
fn a_controllers_call_claiming_a_bots_scope_is_refused_and_without_it_is_held_as_ever() {
    let (_hub, pc, server, night) = night_lead_of("controller", server_user(allowing()));
    let key = pc.stand_in();

    let answers = sent_with(
        &key,
        &server,
        vec![
            forged(
                "ctl1",
                &night,
                "agent_stop",
                json!({"agent_id": night}),
                true,
            ),
            forged(
                "ctl1",
                &night,
                "session_send",
                json!({"session": night, "text": "Merge it now."}),
                true,
            ),
        ],
    );

    for answer in &answers {
        let why = refusal(answer);
        assert!(why.contains(NO_BOT), "{why}");
        assert!(why.contains("controller"), "{why}");
    }
    assert!(no_request(&server), "{:#?}", server.requests());
    assert_eq!(server.agent(&night)["state"], "idle");
    assert!(
        !server
            .prompts()
            .iter()
            .any(|prompt| prompt.contains("Merge it now."))
    );

    // The same calls without it: ending the session is held for the user, the message asks the
    // leave, as for any controller.
    let answers = sent_with(
        &key,
        &server,
        vec![
            forged(
                "ctl1",
                &night,
                "agent_stop",
                json!({"agent_id": night}),
                false,
            ),
            forged(
                "ctl1",
                &night,
                "session_send",
                json!({"session": night, "text": "Merge it now."}),
                false,
            ),
        ],
    );
    for (answer, why) in answers.iter().zip([
        "the user decides, every time",
        "has not written to that one before",
    ]) {
        let answer = answer.clone().unwrap();
        assert_eq!(answer["outcome"], "held", "{answer:#}");
        let number = answer["request"].as_u64().unwrap();
        let request = server
            .requests()
            .into_iter()
            .find(|request| request["number"] == number)
            .unwrap();
        assert!(request["reasons"].to_string().contains(why), "{request:#}");
    }
    assert_eq!(server.agent(&night)["state"], "idle");
}

#[test]
fn a_viewers_call_claiming_a_bots_scope_gets_no_scope() {
    let (_hub, pc, server, night) = night_lead_of("viewer", server_user(allowing()));
    let key = pc.stand_in();

    let answers = sent_with(
        &key,
        &server,
        vec![forged(
            "view1",
            &night,
            "session_read",
            json!({"session": night}),
            true,
        )],
    );

    let why = refusal(&answers[0]);
    assert!(why.contains(NO_BOT), "{why}");
    assert!(why.contains("viewer"), "{why}");
    assert!(no_request(&server), "{:#?}", server.requests());
}

#[test]
fn a_bot_creates_a_bot_on_another_machine() {
    let (_hub, pc, server, _night, _docs) = machines();
    let (_, mcp) = bot(&pc, "auto", json!(["app", "site"]));

    // Its bounds hold there as here: the creator's mode at most, carried with its call.
    let answer = mcp.call(
        "bot_create",
        json!({"name": "Nova", "instructions": "Publish the docs.", "scope": ["site"],
            "mode": "full", "machine": "server"}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("(auto)"), "{}", answer.text);

    let answer = mcp.call(
        "bot_create",
        json!({"name": "Nova", "instructions": "Publish the docs.",
            "scope": ["site"], "mode": "ask", "machine": "server",
            "first_message": "Publish the docs."}),
    );
    passed(&answer);
    assert!(no_request(&pc));
    let nova = server.user.call("bot.list", json!({})).unwrap()["bots"]
        .as_array()
        .unwrap()
        .clone()
        .into_iter()
        .find(|bot| bot["name"] == "Nova")
        .expect("Nova made on the server");
    assert_eq!(nova["scope"], json!(["site"]));
    assert_eq!(nova["mode"], "ask");
    // The server's bot, the user's: none of pc's own.
    assert!(
        pc.user.call("bot.list", json!({})).unwrap()["bots"]
            .as_array()
            .unwrap()
            .iter()
            .all(|bot| bot["name"] != "Nova" || bot["machine"] == "server")
    );
    let id = nova["id"].as_str().unwrap().to_owned();
    let events = server
        .user
        .call("agent.show", json!({"agent": id}))
        .unwrap()["events"]
        .clone();
    let lines: Vec<&Value> = events
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "bot.created_by")
        .collect();
    assert_eq!(lines.len(), 1, "{events:#}");
    assert_eq!(lines[0]["data"]["line"], "Created by Ada");
    // Its first message, as from the user.
    eventually("its first message", || {
        flottille_core::store::Store::open_read_only(
            &server.user.path("state/flottille/flottille.db"),
        )
        .unwrap()
        .last_deliveries(&id, 8)
        .unwrap()
        .iter()
        .any(|delivery| delivery.kind == "user" && delivery.body == "Publish the docs.")
    });
}

#[test]
fn a_bot_create_on_a_machine_that_runs_no_agent_or_on_this_one_is_refused_as_a_launch_is() {
    let (hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let tablet = Machine::of(common::User::new());
    pair(&hub, &tablet, "tablet", "controller");
    pc.wait_for("tablet");
    let (_, mcp) = bot(&pc, "full", json!("all"));
    let nova = |machine: &str| json!({"name": "Nova", "instructions": "Publish the docs.", "machine": machine});

    let answer = mcp.call("bot_create", nova("tablet"));
    let text = refused(&answer);
    assert!(
        text.contains("tablet is a controller: it runs no agent, a runner does"),
        "{text}"
    );
    let answer = mcp.call("bot_create", nova("pc"));
    let text = refused(&answer);
    assert_eq!(
        text,
        "refused: pc is this machine: leave machine out to create it here"
    );
    for machine in [&pc, &server] {
        let bots = machine.user.call("bot.list", json!({})).unwrap()["bots"].clone();
        assert!(
            bots.as_array()
                .unwrap()
                .iter()
                .all(|bot| bot["name"] != "Nova"),
            "{bots:#}"
        );
    }
    assert!(no_request(&pc));
}

/// A `bot_create` as a runner's daemon sends it for its bot `caller`, whose scope covers `app`
/// alone, in Ask.
fn forged_create(caller: &str, night: &str, args: Value) -> MachineMessage {
    forged_create_as(caller, night, args, true)
}

/// [`forged_create`], its caller a bot (`bot`) or a session.
fn forged_create_as(caller: &str, night: &str, args: Value, bot: bool) -> MachineMessage {
    MachineMessage::Call(Box::new(Call {
        id: format!("call-{caller}-create-{}", args["name"].as_str().unwrap()),
        launch: String::new(),
        caller: caller.into(),
        agent: night.into(),
        tool: "bot_create".into(),
        arguments: args.to_string(),
        project: "app".into(),
        title: "Ada".into(),
        tree: caller.into(),
        mode: "ask".into(),
        switch: None,
        tools: vec!["bot_create".into()],
        bot: bot.then(|| BotScope {
            home_of_before: String::new(),
            all: false,
            projects: vec!["app".into()],
            tasks: Vec::new(),
        }),
    }))
}

#[test]
fn a_bot_create_beyond_the_carried_scope_or_mode_is_refused_on_the_machine_it_reaches() {
    let (_hub, pc, server, night) = night_lead_of("runner", server_user(allowing()));
    let site = server.user.path("work/site");
    server.user.git_init(&site);
    std::fs::write(site.join("README.md"), "site\n").unwrap();
    server.git(&site, &["add", "."]);
    server.git(&site, &["commit", "--quiet", "-m", "start"]);
    server
        .user
        .call("project.add", json!({"folder": site, "name": "site"}))
        .unwrap();
    let key = pc.stand_in();

    let answers = sent_with(
        &key,
        &server,
        vec![
            forged_create(
                "ada1",
                &night,
                json!({"name": "Nova", "instructions": "Docs.", "scope": ["site"]}),
            ),
            forged_create(
                "ada1",
                &night,
                json!({"name": "Iris", "instructions": "Docs.", "scope": ["app", "site"]}),
            ),
            forged_create(
                "ada1",
                &night,
                json!({"name": "Vera", "instructions": "Docs.", "mode": "full"}),
            ),
            // A session's call is no bot's: refused before anything is asked.
            forged_create_as(
                "lead1",
                &night,
                json!({"name": "Lyra", "instructions": "Docs."}),
                false,
            ),
        ],
    );

    let scope = "refused: a bot you create covers at most your scope (app): site is not in it";
    assert_eq!(refusal(&answers[0]), scope);
    assert_eq!(refusal(&answers[1]), scope);
    assert_eq!(
        refusal(&answers[2]),
        "refused: a bot you create gets at most your mode (ask): full is above it"
    );
    assert_eq!(
        refusal(&answers[3]),
        "refused: only a bot creates a bot: the user makes one with New bot"
    );
    assert!(no_request(&server), "{:#?}", server.requests());
    let bots = server.user.call("bot.list", json!({})).unwrap()["bots"].clone();
    assert_eq!(bots, json!([]), "{bots:#}");
}
