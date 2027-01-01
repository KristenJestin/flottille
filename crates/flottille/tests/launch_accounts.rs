//! The account an agent's launch runs on (#2775, `docs/agents.md`, "Accounts"): the one it names when
//! the user asked for it, by the name they see or by its first one, else the one the user chose for
//! the launcher, else the default one of the machine it runs on; here and on another machine, by the
//! same code. A hub served in the test on 127.0.0.1 and two daemons, each with its own temporary HOME
//! and XDG folders and fake agents; no sign-in is ever read.

use crate::common;
use crate::remote_bot_scope::{bot, machines_with};
use crate::remote_bot_sessions::task_for;
use crate::remote_launch::{
    Machine, done, eventually, launched, pc_and_server, pc_and_server_with, refused, runner_user,
    server_user, titled,
};

use common::User;
use common::mcp::{Answer, Mcp};
use serde_json::{Value, json};

/// The file that signs `provider` in, in an account's folder.
fn sign_in_file(provider: &str) -> &'static str {
    match provider {
        "codex" => "auth.json",
        _ => ".credentials.json",
    }
}

/// An account of `provider` on `user`'s machine, signed in.
fn account(user: &User, provider: &str, name: &str) {
    let folder = user.path(&format!("sign-ins/{provider}-{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join(sign_in_file(provider)),
        "{\"email\": \"ada@example.com\", \"token\": \"invented-token\"}",
    )
    .unwrap();
    let asked = json!({"provider": provider, "name": name, "folder": folder});
    user.call("provider.add_account", asked).unwrap();
}

fn sign_out(user: &User, provider: &str, name: &str) {
    let folder = user.path(&format!("sign-ins/{provider}-{name}"));
    std::fs::remove_file(folder.join(sign_in_file(provider))).unwrap();
}

fn show_as(user: &User, name: &str, shown: &str) {
    let asked = json!({"provider": "claude", "name": name, "shown": shown});
    user.call("provider.rename_account", asked).unwrap();
}

fn activate(user: &User, provider: &str, name: &str) {
    let asked = json!({"provider": provider, "name": name});
    user.call("provider.set_account", asked).unwrap();
}

/// `user`, whose machine runs Codex too, signed in.
fn with_codex(user: User) -> User {
    let file = user.path("config/flottille/providers.toml");
    let before = std::fs::read_to_string(&file).unwrap_or_default();
    user.write_providers(&format!("{before}\n[codex]\nenabled = true\n"));
    std::fs::create_dir_all(user.path("home/.codex")).unwrap();
    std::fs::write(user.path("home/.codex/auth.json"), "invented").unwrap();
    user
}

/// The arguments of a launch titled `title`, with `more`; on the server when `there`.
fn asked(kind: &str, title: &str, there: bool, more: Value) -> Value {
    let mut args = json!({"kind": kind, "title": title, "brief": "Work."});
    if there {
        args["machine"] = "server".into();
        if kind != "child" {
            args["base"] = "as it is".into();
        }
    }
    let args_of = args.as_object_mut().unwrap();
    args_of.extend(more.as_object().unwrap().clone());
    args
}

/// The account the agent titled `title` runs on, on `machine`.
fn on(machine: &Machine, title: &str) -> String {
    titled(machine, title)["account"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The accounts of `pc` and of the server: `work`, shown as Studio on each.
fn studio(pc: &Machine, server: &Machine) {
    for machine in [pc, server] {
        account(&machine.user, "claude", "work");
        show_as(&machine.user, "work", "Studio");
    }
    pc.wait_for_offer("server", 12);
}

#[test]
fn a_session_and_a_child_start_on_the_account_named_here_and_on_another_machine() {
    let (_hub, pc, server) = pc_and_server(server_user(None), Some(""));
    studio(&pc, &server);
    let (_root, mcp) = pc.root("full");

    // By the name the user sees, whatever its case, and by its first one.
    for (named, kind) in [("studio", "led"), ("work", "child")] {
        for (there, machine) in [(false, &pc), (true, &server)] {
            let title = format!("{kind} {there}");
            let args = asked(kind, &title, there, json!({"account": named}));
            let answer = launched(&mcp, args);
            let said = done(&answer);
            assert!(said.contains("It runs on the account Studio."), "{said}");
            assert_eq!(on(machine, &title), "work", "{title}");
        }
    }
    assert!(server.requests().is_empty() && pc.requests().is_empty());
    // The first account has two names too.
    let args = asked("child", "first", true, json!({"account": "First account"}));
    done(&launched(&mcp, args));
    assert_eq!(on(&server, "first"), "Default");
}

#[test]
fn left_out_a_launcher_on_the_default_account_takes_the_default_one_of_each_machine() {
    let (_hub, pc, server) = pc_and_server(server_user(None), Some(""));
    studio(&pc, &server);
    activate(&server.user, "claude", "work");
    let (_root, mcp) = pc.root("full");

    done(&launched(&mcp, asked("led", "here", false, json!({}))));
    let there = launched(&mcp, asked("led", "there", true, json!({"account": " "})));

    assert_eq!(on(&pc, "here"), "Default");
    assert_eq!(on(&server, "there"), "work");
    let said = done(&there);
    assert!(said.contains("It runs on the account Studio."), "{said}");
}

#[test]
fn left_out_a_launch_follows_the_account_the_user_chose_for_its_launcher() {
    let (_hub, pc, server) = pc_and_server(server_user(None), Some(""));
    studio(&pc, &server);
    // Chosen for the session as it starts, from the command line.
    let opened = pc.user.received_requests("session/new").len();
    let started = pc.user.run(&[
        "agent",
        "start",
        "app",
        "hello",
        "--mode",
        "full",
        "--account",
        "Studio",
        "--json",
    ]);
    assert!(started.status.success(), "{started:?}");
    let started: Value = serde_json::from_slice(&started.stdout).unwrap();
    assert_eq!(started["agent"]["account"], "work");
    let (url, authorization) = common::mcp::server_of(&pc.user, opened);
    let mcp = Mcp::initialize(&url, &authorization);

    for (there, machine) in [(false, &pc), (true, &server)] {
        for kind in ["led", "child"] {
            let title = format!("{kind} {there}");
            done(&launched(&mcp, asked(kind, &title, there, json!({}))));
            assert_eq!(on(machine, &title), "work", "{title}");
        }
    }
}

#[test]
fn an_account_of_the_launcher_another_machine_has_not_gives_its_default_one_and_is_said() {
    let (_hub, pc, server) = pc_and_server(server_user(None), Some(""));
    account(&pc.user, "claude", "work");
    account(&server.user, "claude", "team");
    activate(&server.user, "claude", "team");
    pc.wait_for_offer("server", 12);
    activate(&pc.user, "claude", "work");
    let (_root, mcp) = pc.root("full");
    activate(&pc.user, "claude", "Default");

    let answer = launched(&mcp, asked("led", "there", true, json!({})));

    let said = done(&answer);
    let expected = "It runs on the account team, the default one there: server has no account work";
    assert!(said.contains(expected), "{said}");
    assert_eq!(on(&server, "there"), "team");
}

/// Refused, `why` in it, with nothing started on either machine.
fn nothing_started(pc: &Machine, server: &Machine, answer: &Answer, why: &[&str]) {
    let said = refused(answer);
    for why in why {
        assert!(said.contains(why), "{why}: {said}");
    }
    assert!(
        !said.contains("sign-ins") && !said.contains("CLAUDE_CONFIG_DIR"),
        "{said}"
    );
    assert_eq!(pc.agents().len(), 1, "{said}");
    assert!(server.agents().is_empty(), "{said}");
}

#[test]
fn an_account_that_is_not_there_signed_out_or_at_its_limit_starts_nothing_and_says_why() {
    let (_hub, pc, server) = pc_and_server(server_user(None), Some(""));
    let limit = json!({"turns": [{"when": "reach the limit", "do": [
        {"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
            {"sessionFailure": {"severity": "error", "category": "limit",
                "message": "You've hit your weekly limit · resets soon"}}}}}}]}]});
    for machine in [&pc, &server] {
        machine.user.fake_script(limit.clone());
        account(&machine.user, "claude", "work");
        account(&machine.user, "claude", "spare");
        account(&machine.user, "claude", "limited");
        show_as(&machine.user, "work", "Studio");
        sign_out(&machine.user, "claude", "spare");
    }
    // A session of the user's on each reaches the limit, then ends.
    let folder = server.folder();
    server.user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    server.git(&folder, &["add", "."]);
    server.git(&folder, &["commit", "--quiet", "-m", "start"]);
    pc.wait_for_offer("server", 12);
    let (_root, mcp) = pc.root("full");
    let mut spent = Vec::new();
    for machine in [&pc, &server] {
        let args = json!({"project": "app", "message": "reach the limit", "account": "limited"});
        let started = machine.user.call("agent.start", args).unwrap();
        let id = started["agent"]["id"].as_str().unwrap().to_owned();
        eventually("the limit", || machine.agent(&id)["quota"].is_object());
        spent.push(id);
    }
    let agents = |machine: &Machine| machine.agents().len();
    let before = (agents(&pc), agents(&server));

    for there in [false, true] {
        for kind in ["led", "child"] {
            for (named, why) in [
                (
                    "home",
                    vec![
                        "no Claude account named home",
                        "First account, Studio, spare, limited",
                    ],
                ),
                (
                    "spare",
                    vec!["Claude account spare is signed out", "Settings › Programs"],
                ),
                (
                    "limited",
                    vec!["Claude account limited is at its usage limit"],
                ),
            ] {
                let args = asked(kind, "never", there, json!({"account": named}));
                let answer = launched(&mcp, args);
                let said = refused(&answer);
                for why in why {
                    assert!(said.contains(why), "{why}: {said}");
                }
                for hidden in ["sign-ins", "CLAUDE_CONFIG_DIR", "ada@example.com"] {
                    assert!(!said.contains(hidden), "{hidden}: {said}");
                }
                assert_eq!((agents(&pc), agents(&server)), before, "{said}");
            }
        }
    }
    // Never another one by itself: the user's session still waits on its own.
    assert_eq!(pc.agent(&spent[0])["account"], "limited");
    let line = "accounts of claude: First account (the default one, signed in), Studio (signed in), \
                spare (signed out), limited (signed in, at its usage limit";
    eventually("both machines say it", || {
        let machines = mcp.call("project", json!({"action": "machines"}));
        done(&machines).matches(line).count() == 2
    });
}

#[test]
fn of_two_programs_with_an_account_of_one_name_the_one_of_the_launch_is_taken() {
    let (_hub, pc, server) = pc_and_server(with_codex(server_user(None)), Some(""));
    for user in [&pc.user, &server.user] {
        account(user, "claude", "team");
        account(user, "codex", "team");
    }
    pc.wait_for_offer("server", 12);
    let (_root, mcp) = pc.root("full");

    let args = json!({"provider": "codex", "account": "team"});
    done(&launched(&mcp, asked("led", "codex", true, args)));
    done(&launched(
        &mcp,
        asked("led", "claude", true, json!({"account": "team"})),
    ));

    let codex = titled(&server, "codex");
    assert_eq!(
        (&codex["provider"], &codex["account"]),
        (&json!("codex"), &json!("team"))
    );
    let claude = titled(&server, "claude");
    assert_eq!(
        (&claude["provider"], &claude["account"]),
        (&json!("claude"), &json!("team"))
    );
}

#[test]
fn an_agent_reads_the_accounts_of_each_machine_and_nothing_of_a_sign_in() {
    let (_hub, pc, server) = pc_and_server(with_codex(server_user(None)), Some(""));
    account(&server.user, "claude", "work");
    account(&server.user, "codex", "team");
    show_as(&server.user, "work", "Studio");
    activate(&server.user, "claude", "work");
    let (_root, mcp) = pc.root("auto");
    let machines = || done(&mcp.call("project", json!({"action": "machines"}))).to_owned();
    let expected = "\n  accounts of claude: First account (signed in), Studio (the default one, \
                    signed in)\n  accounts of codex: First account (the default one, signed in), \
                    team (signed in)";

    eventually("the server's accounts", || machines().contains(expected));

    let text = machines();
    let of = |name: &str| text.split("\n- ").find(|of| of.starts_with(name)).unwrap();
    assert!(of("server").contains(expected), "{text}");
    let own = "\n  accounts of claude: First account (the default one, signed in)";
    assert!(of("pc").contains(own), "{text}");
    for hidden in [
        "sign-ins",
        "/",
        "ada@",
        "example.com",
        "invented",
        "credentials",
    ] {
        let accounts = text.lines().filter(|line| line.contains("accounts of"));
        for line in accounts {
            assert!(!line.contains(hidden), "{hidden}: {line}");
        }
    }
    // One signed out there is said within a moment.
    sign_out(&server.user, "codex", "team");
    eventually("signed out", || machines().contains("team (signed out)"));
}

#[test]
fn a_machine_of_before_refuses_an_account_named_and_says_it_must_be_updated() {
    let unknown = "launch.named_account,accounts";
    let there = server_user(None).with_env("FLOTTILLE_TEST_UNKNOWN_MESSAGES", unknown);
    // Nor does it say its own: what it would say is refused here, as if it never did.
    let here = server_user(None).with_env("FLOTTILLE_TEST_UNKNOWN_MESSAGES", "accounts");
    let (_hub, pc, server) = pc_and_server_with("runner", here, there, Some(""));
    studio(&pc, &server);
    let (_root, mcp) = pc.root("full");

    let answer = launched(
        &mcp,
        asked("led", "never", true, json!({"account": "Studio"})),
    );

    let why = ["too old to be told the account Studio", "updates it"];
    nothing_started(&pc, &server, &answer, &why);
    // Its accounts are not known here, and without one named it takes the launch as before.
    let text = done(&mcp.call("project", json!({"action": "machines"}))).to_owned();
    let line = text.split("\n- ").find(|line| line.starts_with("server"));
    assert!(!line.unwrap().contains("accounts of"), "{text}");
    let told = "server runs an older Flottille, which does not take the accounts";
    eventually("said once in the log", || pc.log().contains(told));
    done(&launched(&mcp, asked("led", "there", true, json!({}))));
    assert_eq!(on(&server, "there"), "Default");
}

#[test]
fn a_held_launch_says_the_account_it_names_on_its_card() {
    let (_hub, pc, server) = pc_and_server(server_user(None), Some(""));
    studio(&pc, &server);
    let (_root, mcp) = pc.root("ask");

    for (there, machine) in [(false, &pc), (true, &server)] {
        let title = format!("held {there}");
        launched(
            &mcp,
            asked("led", &title, there, json!({"account": "work"})),
        );
        eventually("the request", || machine.requests().len() == 1);
        let request = machine.requests().remove(0);
        let says = request["says"].as_array().unwrap();
        assert!(
            says.contains(&json!("On the account \"Studio\"")),
            "{request:#}"
        );
        let number = request["number"].clone();
        machine
            .user
            .call("approval.approve", json!({"number": number}))
            .unwrap();
        assert_eq!(on(machine, &title), "work");
    }
    // Left out, nothing is said of one, and one that is not there asks nothing.
    launched(&mcp, asked("led", "usual", false, json!({})));
    eventually("the request", || pc.requests().len() == 1);
    let says = pc.requests()[0]["says"].to_string();
    assert!(!says.contains("On the account"), "{says}");
    let answer = launched(
        &mcp,
        asked("led", "never", false, json!({"account": "home"})),
    );
    refused(&answer);
    assert_eq!(pc.requests().len(), 1);
}

/// A bot, in a project only the server has: the launch goes there as a call of its own.
#[test]
fn a_bot_s_launch_in_a_project_of_another_machine_names_an_account_or_follows_its_bot_s() {
    let (_hub, pc, server, _, _) = machines_with(server_user(None));
    account(&pc.user, "claude", "home");
    account(&pc.user, "claude", "work");
    account(&server.user, "claude", "work");
    let (id, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let led = |mcp: &Mcp, title: &str, more: Value| {
        let mut more = more;
        more["project"] = "site".into();
        more["task"] = task_for(mcp, title).into();
        launched(mcp, asked("led", title, false, more))
    };

    done(&led(&mcp, "named", json!({"account": "work"})));
    assert_eq!(on(&server, "named"), "work");
    let answer = led(&mcp, "never", json!({"account": "home"}));
    assert!(
        refused(&answer).contains("no Claude account named home"),
        "{}",
        answer.text
    );

    // The one its settings name is followed there, and one that machine has not is said.
    let set = |account: &str| {
        let asked = json!({"bot": id, "account": account});
        pc.user.call("bot.set", asked).unwrap();
        eventually("its account", || pc.agent(&id)["account"] == account);
    };
    set("work");
    let mcp = mcp_of(&pc, &id);
    done(&led(&mcp, "followed", json!({})));
    assert_eq!(on(&server, "followed"), "work");
    set("home");
    let mcp = mcp_of(&pc, &id);
    let answer = led(&mcp, "default", json!({}));
    let said = "the default one there: server has no account home";
    assert!(done(&answer).contains(said), "{}", answer.text);
    assert_eq!(on(&server, "default"), "Default");
}

/// The MCP session of the bot `id` once it answered a message, on the account it has now.
fn mcp_of(pc: &Machine, id: &str) -> Mcp {
    let opened = pc.user.received_requests("session/new").len();
    let message = json!({"bot": id, "message": "good evening"});
    pc.user.call("bot.send", message).unwrap();
    let (url, authorization) = common::mcp::server_of(&pc.user, opened);
    eventually("its answer", || pc.agent(id)["state"] == "idle");
    Mcp::initialize(&url, &authorization)
}

/// The lead's second point: a name no program has was told to be signed out, and the user sent to sign
/// in to what does not exist.
#[test]
fn a_provider_that_is_none_is_said_so_with_the_programs_there_and_their_accounts() {
    let (_hub, pc, server) = pc_and_server(with_codex(server_user(None)), Some(""));
    account(&pc.user, "claude", "Work");
    account(&server.user, "codex", "Team");
    pc.wait_for_offer("server", 12);
    let (_root, mcp) = pc.root("full");
    let machines = || done(&mcp.call("project", json!({"action": "machines"}))).to_owned();
    eventually("the server's accounts", || machines().contains("Team"));

    for (there, runs, named, of) in [
        (
            false,
            "this machine runs claude (its accounts: First account, Work)",
            "work",
            "claude",
        ),
        (
            true,
            "server runs claude (its accounts: First account), codex (its accounts: First account, \
             Team)",
            "Team",
            "codex",
        ),
    ] {
        let none = launched(
            &mcp,
            asked("led", "never", there, json!({"provider": "gemini"})),
        );
        let why = format!("there is no provider gemini: {runs}");
        nothing_started(&pc, &server, &none, &[&why]);
        assert!(!none.text.contains("igned in"), "{}", none.text);
        // An account's name goes in account, with its program.
        let mixed = launched(
            &mcp,
            asked("led", "never", there, json!({"provider": named})),
        );
        let why = format!("it is an account of {of}, which goes in account");
        nothing_started(&pc, &server, &mixed, &[&why]);
    }
}

/// A program Flottille knows and that machine has not signed in is still said to be signed out.
#[test]
fn a_program_that_is_known_and_signed_out_is_said_so() {
    let (_hub, pc, server) = pc_and_server(server_user(None), Some(""));
    pc.wait_for_offer("server", 12);
    let (_root, mcp) = pc.root("full");

    let answer = launched(
        &mcp,
        asked("led", "never", true, json!({"provider": "codex"})),
    );

    nothing_started(&pc, &server, &answer, &["codex is not signed in on server"]);
}

/// A computer lent for one account: its default one was never signed in there.
#[test]
fn an_account_signed_in_beside_a_default_one_signed_out_is_launched_on_another_machine() {
    let (_hub, pc, server) = pc_and_server(runner_user(), Some(""));
    account(&server.user, "claude", "work");
    show_as(&server.user, "work", "Studio");
    let (_root, mcp) = pc.root("full");
    let machines = || done(&mcp.call("project", json!({"action": "machines"}))).to_owned();
    let line = "\n  accounts of claude: First account (the default one, signed out), Studio \
                (signed in)";

    eventually("its accounts", || machines().contains(line));
    let text = machines();
    assert!(
        text.contains("- server: runner, online, runs claude"),
        "{text}"
    );
    assert!(!text.contains("accounts of codex"), "{text}");
    // What the window offers does not change: a session there has no account to name.
    assert_eq!(pc.seen("server")["offers"]["agents"], json!([]));

    // Left out, it is refused with those signed in; so is the default one, named.
    for more in [json!({}), json!({"account": "First account"})] {
        let answer = launched(&mcp, asked("led", "never", true, more));
        let why = ["claude is not signed in on server", "Signed in: Studio"];
        nothing_started(&pc, &server, &answer, &why);
    }
    let answer = launched(
        &mcp,
        asked("led", "never", true, json!({"account": "home"})),
    );
    let why = ["no Claude account named home", "First account, Studio"];
    nothing_started(&pc, &server, &answer, &why);

    for kind in ["led", "child"] {
        let args = asked(kind, kind, true, json!({"account": "Studio"}));
        done(&launched(&mcp, args));
        assert_eq!(on(&server, kind), "work");
    }
}

#[test]
fn an_account_signed_in_beside_a_default_one_signed_out_is_launched_here() {
    let here = with_codex(server_user(None));
    std::fs::remove_file(here.path("home/.codex/auth.json")).unwrap();
    let (_hub, pc, server) = pc_and_server_with("runner", here, server_user(None), Some(""));
    account(&pc.user, "codex", "team");
    let (_root, mcp) = pc.root("full");

    let text = done(&mcp.call("project", json!({"action": "machines"}))).to_owned();
    let line = "accounts of codex: First account (the default one, signed out), team (signed in)";
    assert!(text.contains(line), "{text}");
    let left_out = |mcp: &Mcp| {
        launched(
            mcp,
            asked("led", "never", false, json!({"provider": "codex"})),
        )
    };
    let why = [
        "Codex account First account is not signed in",
        "Signed in: team",
    ];
    nothing_started(&pc, &server, &left_out(&mcp), &why);
    // The same of a default one the user added, for a session started since.
    account(&pc.user, "codex", "spare");
    activate(&pc.user, "codex", "spare");
    sign_out(&pc.user, "codex", "spare");
    let why = ["Codex account spare is signed out", "Signed in: team"];
    let (_root, mcp) = pc.root("full");
    let answer = left_out(&mcp);
    for why in why {
        assert!(refused(&answer).contains(why), "{why}: {}", answer.text);
    }
    assert_eq!(pc.agents().len(), 2);

    let args = json!({"provider": "codex", "account": "team"});
    done(&launched(&mcp, asked("led", "there", false, args)));
    assert_eq!(on(&pc, "there"), "team");
}

/// A program its start check refuses runs nothing: none of its accounts is one to name.
#[test]
fn a_program_its_start_check_refuses_lists_no_account() {
    let user = User::with_fake_codex();
    let fake = user.path("fake");
    std::fs::create_dir(&fake).unwrap();
    let agent = common::fake_agent();
    let user = with_codex(user)
        .with_env("FLOTTILLE_AGENT_COMMAND_CLAUDE", agent.to_str().unwrap())
        .with_env("FLOTTILLE_FAKE_AGENT_DIR", fake.to_str().unwrap());
    user.write_providers("[claude]\nenabled = true\n[codex]\nenabled = true\n");
    user.codex_script(json!({"check": {"tools": ["shell_of_tomorrow"]}}));
    let folder = user.path("work/app");
    user.git_init(&folder);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    account(&user, "codex", "team");
    eventually("its check", || {
        let codex = user.call("provider.list", Value::Null).unwrap()["providers"][2].clone();
        codex["checking"] == false && codex["ready"] == false
    });
    let opened = user.received_requests("session/new").len();
    let asked = json!({"project": "app", "message": "hello", "provider": "claude"});
    user.call("agent.start", asked).unwrap();
    let (url, authorization) = common::mcp::server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);

    let machines = mcp.call("project", json!({"action": "machines"}));

    let text = done(&machines);
    assert!(text.contains("accounts of claude:"), "{text}");
    assert!(!text.contains("accounts of codex"), "{text}");
}
