//! Every session of a bot whichever machine runs it (#2689, `docs/bots.md`, "All its sessions"): one it
//! launched on another machine is listed as one of its own, while it lives and once it ended, and the
//! list is read from another machine as on the bot's. A hub served in the test on 127.0.0.1 and two
//! daemons, each with its own temporary HOME and XDG folders and fake agents.

use crate::remote_bot_past::asked_of;
use crate::remote_bot_sessions::launched_by_bot;
use crate::remote_deliveries::script;
use crate::remote_launch::{allowing, eventually, pc_and_server, server_user};

use serde_json::json;

#[test]
fn a_session_of_a_bot_on_another_machine_is_listed_while_it_lives_and_once_it_ended() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [
            {"hold": "release"}, {"say": "Finished."}]}]),
    );
    let (bot, session) = launched_by_bot(&pc, &server, "Finish the export.");
    let first = || {
        let all = pc.user.call("bot.sessions", json!({"bot": bot})).unwrap();
        assert_eq!(all["sessions"].as_array().unwrap().len(), 1, "{all:#}");
        all["sessions"][0].clone()
    };

    eventually("its session at work there", || {
        first()["group"] == "at_work"
    });
    let line = first();
    assert_eq!(line["id"], session.as_str(), "{line:#}");
    assert_eq!(line["title"], "Finish the export", "{line:#}");
    assert_eq!(line["machine"], "server", "{line:#}");
    assert_eq!(line["task"]["title"], "Finish the export", "{line:#}");
    // Read from the server as on the bot's own machine.
    let there = asked_of(&server, "pc", "bot.sessions", json!({"bot": bot}));
    assert_eq!(there["sessions"][0]["id"], session.as_str(), "{there:#}");

    server
        .user
        .call("agent.stop", json!({"agent": session}))
        .unwrap();

    eventually("its session done", || first()["group"] == "done");
    let line = first();
    assert_eq!(line["title"], "Finish the export", "{line:#}");
    assert_eq!(line["machine"], "server", "{line:#}");
    assert_eq!(line["state"], "ended", "{line:#}");
}
