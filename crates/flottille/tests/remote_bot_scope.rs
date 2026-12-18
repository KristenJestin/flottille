//! A bot's scope across machines (`docs/bots.md`, "Its scope"; `docs/remote.md`, "Machines are
//! one"): a session of another machine is reached as one of this machine. Out of the scope it is
//! refused before anything is asked, on either machine. In the scope it is reached with no leave
//! per pair, the machine it runs on judging the call through the scope the signed call carries.
//! `sessions` lists it, and a project of another machine may be in the scope. A hub served in the
//! test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders and fake
//! agents.

use crate::common;
use crate::remote_launch::{
    Machine, TestHub, allowing, done, eventually, pc_and_server, prompted, refusal, refused,
    sent_with, server_user,
};
use crate::remote_session_tools::night_lead_of;

use common::mcp::{Answer, Mcp, server_of};
use flottille_link::{BotScope, Call, MachineMessage};
use serde_json::{Value, json};

/// The session the user started on the server in its project `app`.
const NIGHT: &str = "Night lead of the export";
/// The session the user started on the server in its project `site`, which pc has not.
const DOCS: &str = "Publish the docs";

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
    let (hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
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

/// The bot Ada of `pc`, at home in `app`, in `mode`, its scope `scope` (set once pc knows the
/// projects the server has), once it answered its first message: its id and its MCP session.
fn bot(pc: &Machine, mode: &str, scope: Value) -> (String, Mcp) {
    let made = pc
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "home": "app", "mode": mode}),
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

fn no_request(machine: &Machine) -> bool {
    machine.requests().is_empty()
}

fn passed(answer: &Answer) -> &str {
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
            home: "x".into(),
            all: true,
            projects: Vec::new(),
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
        json!({"name": "Nova", "instructions": "Publish the docs.", "home": "site",
            "mode": "full", "machine": "server"}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("(auto)"), "{}", answer.text);

    let answer = mcp.call(
        "bot_create",
        json!({"name": "Nova", "instructions": "Publish the docs.", "home": "site",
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
    assert_eq!(nova["home"], "site");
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
