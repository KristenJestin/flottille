//! A bot shows a file of a project of another machine as of its own (#2180, `docs/tools.md`,
//! "Showing a link"; `docs/remote.md`, "A file an agent showed"): `web` `show_link` that names
//! such a project is judged and played there, and the path of a file it read there is a link of its
//! message; either opens that machine's file, sent through the bot's machine by `agent.file`. A
//! hub served in the test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG
//! folders and fake agents.

use crate::common::mcp::{Answer, Mcp};
use crate::remote_asks::offline;
use crate::remote_bot_reads::{machines, played, site};
use crate::remote_bot_scope::{bot, no_request, passed};
use crate::remote_bot_sessions::task_for;
use crate::remote_deliveries::{off, script};
use crate::remote_launch::{Machine, done, eventually, id_in, refused};

use flottille_core::store::Store;
use serde_json::{Value, json};

/// The events `name` of the agent `agent` of `machine`, oldest first.
fn events(machine: &Machine, agent: &str, name: &str) -> Vec<Value> {
    let store = Store::open_read_only(&machine.user.path("state/flottille/flottille.db")).unwrap();
    let mut events = store.last_agent_events(agent, name, 50).unwrap();
    events.reverse();
    events
        .into_iter()
        .map(|event| {
            let mut data = event.data;
            data["seq"] = json!(event.seq);
            data
        })
        .collect()
}

fn show(mcp: &Mcp, args: Value) -> Answer {
    let mut args = args;
    args["action"] = json!("show_link");
    mcp.call("web", args)
}

/// What `agent.file` of `pc` gives of the file `shown`, whole.
fn file(pc: &Machine, bot: &str, shown: &Value) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    let answer = pc
        .user
        .call("agent.file", json!({"agent": bot, "shown": shown["seq"]}))
        .map_err(|why| format!("{why:?}"))?;
    Ok(base64::engine::general_purpose::STANDARD
        .decode(answer["data"].as_str().unwrap())
        .unwrap())
}

/// `text`, which the bots of `pc` say when told `SAY IT`: set before the bot is made.
fn will_say(pc: &Machine, text: String) {
    pc.user.fake_script(json!({"turns": [
        {"when": "SAY IT", "do": [{"say": text}]},
        {"when": "hello", "do": [{"say": "Hello."}]}
    ]}));
}

/// The paths `bot` of `pc` wrote in the message it is told to say, as its daemon said them.
fn said(pc: &Machine, bot: &str) -> Vec<Value> {
    let ended = || events(pc, bot, "agent.turn_ended").len();
    let before = ended();
    pc.user
        .call("bot.send", json!({"bot": bot, "message": "SAY IT"}))
        .unwrap();
    eventually("the message said", || ended() > before);
    events(pc, bot, "agent.path_shown")
}

fn real(path: std::path::PathBuf) -> String {
    std::fs::canonicalize(path)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_bot_shows_a_file_of_a_project_of_another_machine() {
    let (_hub, pc, server) = machines();
    std::fs::create_dir_all(site(&server).join("docs")).unwrap();
    std::fs::write(site(&server).join("docs/report.html"), "<p>report</p>").unwrap();
    let (ada, mcp) = bot(&pc, "ask", json!(["app", "site"]));

    let answer = show(
        &mcp,
        json!({"project": "site", "path": "docs/report.html", "title": "Report"}),
    );
    assert!(
        passed(&answer).starts_with("Shown to the user: Report."),
        "{}",
        answer.text
    );
    assert_eq!(played(&server, "web"), 1, "{}", server.log());

    let shown = events(&pc, &ada, "agent.link_shown");
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0]["agent"], ada.as_str());
    assert_eq!(shown[0]["kind"], "file");
    assert_eq!(shown[0]["title"], "Report");
    assert_eq!(shown[0]["machine"], "server");
    assert_eq!(shown[0]["shown"], "docs/report.html");
    assert_eq!(
        shown[0]["target"],
        real(site(&server).join("docs/report.html"))
    );
    assert_eq!(file(&pc, &ada, &shown[0]).unwrap(), b"<p>report</p>");
    // Edited since, it is sent as it is now, as a file of this machine.
    std::fs::write(site(&server).join("docs/report.html"), "<p>again</p>").unwrap();
    assert_eq!(file(&pc, &ada, &shown[0]).unwrap(), b"<p>again</p>");

    // A folder is that machine's too, and is served as no file.
    passed(&show(&mcp, json!({"project": "site", "path": "docs"})));
    let shown = events(&pc, &ada, "agent.link_shown");
    assert_eq!(shown[1]["kind"], "folder");
    assert_eq!(shown[1]["machine"], "server");
    assert_eq!(shown[1]["target"], real(site(&server).join("docs")));
    assert!(file(&pc, &ada, &shown[1]).is_err());

    // What is not there is said by that machine, and nothing is shown.
    let missing = show(&mcp, json!({"project": "site", "path": "docs/none.html"}));
    assert!(
        refused(&missing).contains("it is not a file"),
        "{}",
        missing.text
    );
    assert_eq!(events(&pc, &ada, "agent.link_shown").len(), 2);
    assert!(no_request(&server), "{:#?}", server.requests());
    assert!(no_request(&pc), "{:#?}", pc.requests());
}

#[test]
fn a_link_in_its_message_opens_that_machine_s_file() {
    let (_hub, pc, server) = machines();
    std::fs::create_dir_all(site(&server).join("docs")).unwrap();
    std::fs::write(site(&server).join("docs/install.md"), "Unpack it.\n").unwrap();
    std::fs::write(site(&server).join("docs/usage.md"), "Run it.\n").unwrap();
    let install = site(&server).join("docs/install.md");
    let usage = site(&server).join("docs/usage.md");
    will_say(
        &pc,
        format!(
            "Read [the install page]({}) and `{}:1`.",
            install.display(),
            usage.display()
        ),
    );
    let (ada, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    // One read by its path, the other found by a search of the project.
    passed(&mcp.call(
        "fs_read",
        json!({"project": "site", "path": "docs/install.md"}),
    ));
    passed(&mcp.call("search", json!({"project": "site", "pattern": "Run it"})));

    let paths = said(&pc, &ada);

    assert_eq!(paths.len(), 2, "{paths:?}");
    for (path, (file_of, text)) in paths
        .iter()
        .zip([(&install, "Unpack it.\n"), (&usage, "Run it.\n")])
    {
        assert_eq!(path["machine"], "server", "{path}");
        assert_eq!(path["target"], real(file_of.clone()), "{path}");
        assert_eq!(file(&pc, &ada, path).unwrap(), text.as_bytes());
    }
    assert_eq!(paths[1]["line"], 1);
    assert!(no_request(&server), "{:#?}", server.requests());
}

#[test]
fn a_path_that_exists_on_both_machines_opens_the_project_s() {
    let (_hub, pc, server) = machines();
    // `app` is on both: a file of the same path in it, another on each.
    std::fs::write(pc.folder().join("both.md"), "of pc\n").unwrap();
    std::fs::write(server.folder().join("both.md"), "of server\n").unwrap();
    // The two machines of the test share a disk: a full path of the server's is a file here too,
    // which a bot in Full may show.
    let there = site(&server).join("README.md");
    let here = pc.folder().join("both.md");
    will_say(
        &pc,
        format!("`{}` then `{}`", there.display(), here.display()),
    );
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));

    passed(&show(&mcp, json!({"project": "app", "path": "both.md"})));
    passed(&show(
        &mcp,
        json!({"project": "app", "path": "both.md", "machine": "server"}),
    ));
    let shown = events(&pc, &ada, "agent.link_shown");
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert!(shown[0]["machine"].is_null(), "{shown:?}");
    assert_eq!(file(&pc, &ada, &shown[0]).unwrap(), b"of pc\n");
    assert_eq!(shown[1]["machine"], "server", "{shown:?}");
    assert_eq!(file(&pc, &ada, &shown[1]).unwrap(), b"of server\n");

    passed(&mcp.call("fs_read", json!({"project": "site", "path": "README.md"})));
    passed(&mcp.call("fs_read", json!({"project": "app", "path": "both.md"})));
    let paths = said(&pc, &ada);
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert_eq!(paths[0]["machine"], "server", "{paths:?}");
    assert_eq!(paths[0]["target"], real(there));
    assert!(paths[1]["machine"].is_null(), "{paths:?}");
    assert_eq!(file(&pc, &ada, &paths[1]).unwrap(), b"of pc\n");
}

#[test]
fn a_path_of_a_folder_listed_there_and_gone_there_never_opens_this_machine_s() {
    let (_hub, pc, server) = machines();
    // The same path on both, each in its own home; on the server it is in a project.
    let notes = server.user.path("home/notes");
    server.user.git_init(&notes);
    for folder in [&notes, &pc.user.path("home/notes")] {
        std::fs::create_dir_all(folder.join("dist")).unwrap();
        for name in ["report.html", "other.html"] {
            std::fs::write(folder.join("dist").join(name), "<p>report</p>").unwrap();
        }
    }
    server
        .user
        .call("project.add", json!({"folder": notes, "name": "notes"}))
        .unwrap();
    will_say(
        &pc,
        "[The report](~/notes/dist/report.html) and `~/notes/dist/other.html`.".to_owned(),
    );
    let (ada, mcp) = bot(&pc, "full", json!(["app", "notes"]));
    // Before it looked there, they are this machine's.
    let before = said(&pc, &ada);
    assert_eq!(before.len(), 2, "{before:?}");
    assert!(before.iter().all(|path| path["target"].is_string()));

    passed(&mcp.call("fs_list", json!({"project": "notes", "path": "dist"})));
    std::fs::remove_dir_all(notes.join("dist")).unwrap();
    let after = said(&pc, &ada).split_off(before.len());

    // The Markdown link says why; the path alone stays text.
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(after[0]["src"], "~/notes/dist/report.html");
    assert!(after[0]["target"].is_null(), "{after:?}");
    assert!(
        after[0]["refused"]
            .as_str()
            .unwrap()
            .contains("it is not a file"),
        "{after:?}"
    );
}

#[test]
fn a_file_held_there_is_shown_once_the_user_allows_it() {
    let (_hub, pc, server) = machines();
    let brief = server.user.path("work/brief.md");
    std::fs::write(&brief, "the brief\n").unwrap();
    let (ada, mcp) = bot(&pc, "ask", json!(["app", "site"]));

    // Out of the project: held there, as its read would be.
    let held = show(&mcp, json!({"project": "site", "path": brief}));
    assert!(done(&held).contains("request #"), "{}", held.text);
    assert!(events(&pc, &ada, "agent.link_shown").is_empty());
    server
        .user
        .call(
            "approval.approve",
            json!({"number": server.requests()[0]["number"]}),
        )
        .unwrap();

    eventually("the file shown", || {
        !events(&pc, &ada, "agent.link_shown").is_empty()
    });
    let shown = events(&pc, &ada, "agent.link_shown");
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0]["machine"], "server");
    assert_eq!(file(&pc, &ada, &shown[0]).unwrap(), b"the brief\n");
}

#[test]
fn a_file_of_secrets_shown_there_stays_there() {
    let (_hub, pc, server) = machines();
    std::fs::write(site(&server).join(".env"), "TOKEN=not to be seen\n").unwrap();
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    passed(&show(&mcp, json!({"project": "site", "path": ".env"})));

    let why = file(&pc, &ada, &events(&pc, &ada, "agent.link_shown")[0]).unwrap_err();

    assert!(why.contains("kept on its machine"), "{why}");
}

#[test]
fn a_file_of_a_machine_that_is_off_says_so_and_never_opens_this_one_s() {
    let (_hub, pc, server) = machines();
    let readme = site(&server).join("README.md");
    will_say(&pc, format!("See [the page]({}).", readme.display()));
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    passed(&show(&mcp, json!({"project": "site", "path": "README.md"})));
    passed(&mcp.call("fs_read", json!({"project": "site", "path": "README.md"})));
    off(&server);
    offline(&pc, "server");

    let why = file(&pc, &ada, &events(&pc, &ada, "agent.link_shown")[0]).unwrap_err();
    assert!(why.contains("server"), "{why}");
    let paths = said(&pc, &ada);
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert!(paths[0]["target"].is_null(), "{paths:?}");
    assert!(
        paths[0]["refused"].as_str().unwrap().contains("server"),
        "{paths:?}"
    );
}

#[test]
fn an_address_takes_no_project() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let answer = show(
        &mcp,
        json!({"project": "site", "url": "https://example.org"}),
    );

    assert!(
        refused(&answer).contains("project says where a path is"),
        "{}",
        answer.text
    );
    assert!(events(&pc, &ada, "agent.link_shown").is_empty());
    assert_eq!(played(&server, "web"), 0, "{}", server.log());
}

/// The task of `bot`, done with `proof`, as `bot.tasks` says it.
fn proved(pc: &Machine, bot: &str, mcp: &Mcp, proof: &str) -> Value {
    let task = task_for(mcp, "Check the site");
    passed(&mcp.call(
        "bot_task",
        json!({"action": "update", "task": task, "state": "done", "proof": proof}),
    ));
    let listed = pc.user.call("bot.tasks", json!({"bot": bot})).unwrap();
    listed["history"]
        .as_array()
        .unwrap()
        .iter()
        .find(|kept| kept["id"] == task)
        .unwrap()
        .clone()
}

#[test]
fn a_file_of_another_machine_proves_a_task_and_is_kept_here() {
    let (_hub, pc, server) = machines();
    let logo = site(&server).join("logo.svg");
    std::fs::write(&logo, "<svg>one</svg>").unwrap();
    // An invented value, shaped as a token.
    let token = format!("ghp_{}", "InventedValue1".repeat(3));
    let log = site(&server).join("check.log");
    std::fs::write(&log, format!("signed in with {token}\n")).unwrap();
    let (ada, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    passed(&mcp.call("fs_list", json!({"project": "site", "path": "."})));
    let said = proved(&pc, &ada, &mcp, log.to_str().unwrap());
    let kept = json!({"seq": said["proof_file"]["shown"]});
    let text = String::from_utf8(file(&pc, &ada, &kept).unwrap()).unwrap();
    assert!(text.starts_with("signed in with "), "{text}");
    assert!(!text.contains(&token), "{text}");

    let done = proved(&pc, &ada, &mcp, logo.to_str().unwrap());

    assert_eq!(done["proof"], "logo.svg");
    std::fs::remove_file(&logo).unwrap();
    off(&server);
    let kept = json!({"seq": done["proof_file"]["shown"]});
    assert_eq!(file(&pc, &ada, &kept).unwrap(), b"<svg>one</svg>");
}

#[test]
fn a_proof_of_another_machine_is_masked_there_with_its_own_values() {
    let (_hub, pc, server) = machines();
    // Invented, plain, and in the server's file of secrets alone.
    let secret = "invented-pass-42";
    std::fs::write(
        site(&server).join(".env"),
        format!("DB_PASSWORD={secret}\n"),
    )
    .unwrap();
    let log = site(&server).join("check.log");
    std::fs::write(&log, format!("signed in with {secret}\nall is well\n")).unwrap();
    // One sent in two chunks, the value cut by the end of the first.
    let chunk = 512 * 1024;
    let long = site(&server).join("long.log");
    let mut text = "all is well\n".repeat(chunk / 12);
    text.truncate(chunk - 9);
    text.push(' ');
    text.push_str(secret);
    text.push_str("\nthe end\n");
    std::fs::write(&long, &text).unwrap();
    let (ada, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    passed(&mcp.call("fs_list", json!({"project": "site", "path": "."})));

    let done = proved(&pc, &ada, &mcp, log.to_str().unwrap());
    let kept = json!({"seq": done["proof_file"]["shown"]});
    let short = String::from_utf8(file(&pc, &ada, &kept).unwrap()).unwrap();
    assert!(short.starts_with("signed in with "), "{short}");
    assert!(short.ends_with("\nall is well\n"), "{short}");
    assert!(!short.contains(secret), "{short}");

    // A byte that is no UTF-8 leaves it a text.
    let old = site(&server).join("old.log");
    let mut accented = b"caf\xe9: signed in with ".to_vec();
    accented.extend(secret.as_bytes());
    std::fs::write(&old, accented).unwrap();
    let done = proved(&pc, &ada, &mcp, old.to_str().unwrap());
    let kept = json!({"seq": done["proof_file"]["shown"]});
    let text = String::from_utf8(file(&pc, &ada, &kept).unwrap()).unwrap();
    assert!(text.contains(": signed in with "), "{text}");
    assert!(!text.contains(secret), "{text}");

    let done = proved(&pc, &ada, &mcp, long.to_str().unwrap());
    let shown = done["proof_file"]["shown"].clone();
    let rest = pc
        .user
        .call(
            "agent.file",
            json!({"agent": ada, "shown": shown, "offset": chunk - 100}),
        )
        .unwrap();
    use base64::Engine as _;
    let rest = base64::engine::general_purpose::STANDARD
        .decode(rest["data"].as_str().unwrap())
        .unwrap();
    let rest = String::from_utf8(rest).unwrap();
    assert!(rest.ends_with("\nthe end\n"), "{rest}");
    assert!(!rest.contains("invented"), "{rest}");
    assert!(!rest.contains("pass-42"), "{rest}");
}

#[test]
fn a_file_of_another_machine_not_read_yet_is_refused_with_what_to_do() {
    let (_hub, pc, server) = machines();
    let log = site(&server).join("check.log");
    std::fs::write(&log, "all is well\n").unwrap();
    let (ada, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    let task = task_for(&mcp, "Check the site");
    let given = |proof: &str| {
        mcp.call(
            "bot_task",
            json!({"action": "update", "task": task, "state": "done", "proof": proof}),
        )
    };
    let hint = "if it is on another machine, read it there first";

    let unread = given(log.to_str().unwrap());
    assert!(refused(&unread).contains(hint), "{}", unread.text);
    // In Full, where any path may be looked at: it is not here.
    pc.user
        .call("bot.set", json!({"bot": ada, "mode": "full"}))
        .unwrap();
    let missing = given("/nowhere/check.log");
    assert!(
        refused(&missing).contains("it is not a file"),
        "{}",
        missing.text
    );
    assert!(refused(&missing).contains(hint), "{}", missing.text);
    pc.user
        .call("bot.set", json!({"bot": ada, "mode": "ask"}))
        .unwrap();

    // Done as it says, it proves the task; what is not there either is that machine's to say.
    passed(&mcp.call("fs_read", json!({"project": "site", "path": "check.log"})));
    passed(&given(log.to_str().unwrap()));
    passed(&mcp.call("fs_list", json!({"project": "site", "path": "."})));
    let again = task_for(&mcp, "Check it again");
    let gone = mcp.call(
        "bot_task",
        json!({"action": "update", "task": again, "proof": site(&server).join("none.log")}),
    );
    assert!(refused(&gone).contains("it is not a file"), "{}", gone.text);
    assert!(!refused(&gone).contains(hint), "{}", gone.text);
}

#[test]
fn a_file_of_a_project_both_machines_have_is_kept_once_read_as_the_refusal_says() {
    let (_hub, pc, server) = machines();
    let log = server.folder().join("check.log");
    std::fs::write(&log, "all is well\n").unwrap();
    let (ada, mcp) = bot(&pc, "ask", json!(["app"]));
    let task = task_for(&mcp, "Check the app");
    let unread = mcp.call(
        "bot_task",
        json!({"action": "update", "task": task, "state": "done", "proof": log}),
    );
    assert!(
        refused(&unread).contains("fs_read with its project and machine"),
        "{}",
        unread.text
    );

    passed(&mcp.call(
        "fs_read",
        json!({"project": "app", "machine": "server", "path": "check.log"}),
    ));
    let done = proved(&pc, &ada, &mcp, log.to_str().unwrap());

    let kept = json!({"seq": done["proof_file"]["shown"]});
    assert_eq!(file(&pc, &ada, &kept).unwrap(), b"all is well\n");
}

#[test]
fn a_file_rewritten_between_two_chunks_is_copied_as_it_was_at_the_first() {
    use base64::Engine as _;
    let (_hub, pc, server) = machines();
    let chunk = 512 * 1024;
    let log = site(&server).join("check.log");
    let first = "first\n".repeat(chunk / 4);
    std::fs::write(&log, &first).unwrap();
    let (ada, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    passed(&mcp.call("fs_list", json!({"project": "site", "path": "."})));
    proved(&pc, &ada, &mcp, log.to_str().unwrap());

    // The copy is done: the test asks the server for the same file again, chunk by chunk, as the
    // bot's machine does.
    let key = pc.key();
    let key: String = key.as_bytes().iter().map(|b| format!("{b:02x}")).collect();
    let caller = format!("{ada}@{key}");
    let seq = events(&server, &caller, "agent.shown_elsewhere")[0]["seq"].clone();
    let asked = |offset: usize| {
        let answer = server
            .user
            .call(
                "agent.file",
                json!({"agent": caller, "shown": seq, "offset": offset}),
            )
            .map_err(|why| format!("{why:?}"))?;
        Ok::<_, String>(
            base64::engine::general_purpose::STANDARD
                .decode(answer["data"].as_str().unwrap())
                .unwrap(),
        )
    };
    let mut copied = asked(0).unwrap();
    std::fs::write(&log, "other\n".repeat(chunk / 4)).unwrap();
    copied.extend(asked(chunk).unwrap());
    assert!(copied == first.as_bytes(), "a mix of two versions");

    // Its last chunk served, the text is let go: a chunk of the other version is refused.
    let why = asked(chunk).unwrap_err();
    assert!(why.contains("copy it again from its start"), "{why}");
}

#[test]
fn a_machine_that_answers_later_is_said_not_to_have_answered() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    let task = task_for(&mcp, "Check the site");
    let given = || {
        mcp.call(
            "bot_task",
            json!({"action": "update", "task": task, "state": "done", "proof": "0123456789ab"}),
        )
    };
    let answered = given();
    assert!(
        !refused(&answered).contains("did not answer"),
        "{}",
        answered.text
    );

    std::fs::write(server.user.path("stopping"), "").unwrap();
    let later = given();

    assert!(
        refused(&later)
            .contains("0123456789ab is no session nor run of your scope (server did not answer)"),
        "{}",
        later.text
    );
}

#[test]
fn a_report_and_a_run_of_another_machine_prove_a_task_as_those_of_this_one() {
    let (_hub, pc, server) = machines();
    script(
        &server,
        json!([{"when": "Check the site.", "do": [
            {"mcp": {"tool": "run", "arguments": {"line": "echo the site answers"}}},
            {"mcp": {"tool": "report", "arguments": {"text": "The site is up."}}},
            {"say": "Reported."}
        ]}]),
    );
    let started = server
        .user
        .call(
            "agent.run",
            json!({"project": "site", "message": "Check the site.", "gate_mode": "full"}),
        )
        .unwrap();
    let session = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the session's report", || {
        !events(&server, &session, "agent.reported").is_empty()
    });
    let (ada, mcp) = bot(&pc, "ask", json!(["app", "site"]));

    let done = proved(&pc, &ada, &mcp, &session);
    let said = done["proof"].as_str().unwrap();
    assert!(said.starts_with("Report of «"), "{said}");
    let kept = json!({"seq": done["proof_file"]["shown"]});
    assert_eq!(file(&pc, &ada, &kept).unwrap(), b"The site is up.");

    let runs = server
        .user
        .call("run.list", json!({"tree": session, "ended": true}))
        .unwrap();
    let run = runs["commands"][0]["run"].as_str().unwrap();
    let done = proved(&pc, &ada, &mcp, run);
    assert_eq!(done["proof"], "Run of «echo the site answers», exit code 0");
    let kept = json!({"seq": done["proof_file"]["shown"]});
    let text = String::from_utf8(file(&pc, &ada, &kept).unwrap()).unwrap();
    assert!(text.contains("the site answers"), "{text}");

    // A session of a project out of the bot's scope is no proof, there as here.
    let task = task_for(&mcp, "Check the app");
    pc.user
        .call("bot.set", json!({"bot": ada, "scope": ["app"]}))
        .unwrap();
    let answer = mcp.call(
        "bot_task",
        json!({"action": "update", "task": task, "state": "done", "proof": session}),
    );
    assert!(
        refused(&answer).contains("is no session nor run of your scope"),
        "{}",
        answer.text
    );
}

#[test]
fn what_a_bot_s_agent_did_on_another_machine_proves_a_task() {
    let (_hub, pc, server) = machines();
    script(
        &server,
        json!([{"when": "Read the README and say what is missing.", "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "The licence is missing."}}},
            {"say": "Done."}]}]),
    );
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "child", "project": "site", "title": "Read the README",
            "brief": "Read the README and say what is missing."}),
    );
    let agent = id_in(passed(&answer));
    eventually("the agent's report", || {
        !events(&server, &agent, "agent.reported").is_empty()
    });

    let done = proved(&pc, &ada, &mcp, &agent);
    let kept = json!({"seq": done["proof_file"]["shown"]});
    assert_eq!(file(&pc, &ada, &kept).unwrap(), b"The licence is missing.");

    // What it ran there itself is its own as well.
    let ran = mcp.call(
        "run",
        json!({"project": "site", "line": "echo the site answers"}),
    );
    let run = passed(&ran)
        .split_once("run ")
        .and_then(|(_, rest)| rest.split(':').next())
        .unwrap_or_else(|| panic!("no run in {}", ran.text));
    let done = proved(&pc, &ada, &mcp, run);
    assert_eq!(done["proof"], "Run of «echo the site answers», exit code 0");
}
