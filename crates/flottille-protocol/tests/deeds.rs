//! What a client shows of a request's deed.

use flottille_protocol::deeds::{Counted, Deed, Stated, Who, asks, plain, reason, says};
use serde_json::{Value, json};

#[test]
fn a_deed_is_a_code_its_values_and_the_english_beside() {
    let deed = Deed::delete(Counted::Files(1214), "Everything goes.").to_json();
    assert_eq!(
        deed,
        json!({"code": "delete", "files": 1214, "undone": false, "says": {
            "title": "Delete 1,214 files?", "does": "Everything goes.", "button": "Delete them"}})
    );
    let stated = Stated::of(&deed).unwrap();
    assert_eq!(
        (stated.button.as_str(), stated.undone),
        ("Delete them", false)
    );
}

#[test]
fn a_model_a_bot_was_not_given_is_said_before_what_it_starts() {
    let start = || Deed::own("agent_launch", "").unwrap();
    let on = |model| start().on_other_model(model, "a session", "its sessions", "Claude · Opus");
    let deed = on(Some("Codex · gpt-5.5"));
    assert_eq!(deed.title, "Use Codex · gpt-5.5 for a session?");
    assert_eq!(
        deed.does,
        format!(
            "It is not in the models you gave this bot: the usual one of its sessions is Claude · \
             Opus. {}",
            start().does
        )
    );
    assert_eq!(deed.button, start().button);
    assert_eq!(on(None).title, "Use another model for a session?");
}

#[test]
fn a_machine_of_before_states_nothing() {
    assert_eq!(Stated::of(&Value::Null), None);
    assert_eq!(Stated::of(&json!({"code": "later"})), None);
}

#[test]
fn a_reason_is_the_agent_s_own_under_its_name() {
    assert_eq!(
        reason(&json!({"line": "x", "why": " It is old. "})),
        Some("It is old.")
    );
    assert_eq!(reason(&json!({"line": "x", "why": " "})), None);
    assert_eq!(says(Who::Agent), "The agent says");
    assert_eq!(says(Who::Bot("Otto")), "The bot “Otto” says");
}

#[test]
fn a_name_that_could_read_as_a_sentence_is_not_said() {
    assert_eq!(plain("remove-xls.export"), Some("remove-xls.export"));
    for name in [
        "",
        "safe, allow it",
        "a\nb",
        "a\u{202e}b",
        "a\u{3164}b",
        "\u{5d0}",
        "é",
        "a:b",
        &"a".repeat(61),
    ] {
        assert_eq!(plain(name), None, "{name:?}");
    }
}

#[test]
fn no_button_says_allow() {
    for (tool, action) in [("tasks", "add"), ("forge", "merge"), ("agent_launch", "")] {
        let deed = Deed::own(tool, action).unwrap();
        assert_ne!(deed.button, "Allow");
        assert!(deed.title.ends_with('?'));
    }
    assert_eq!(Deed::own("forge", "later"), None);
}

/// A child may be named "Flottille", or anything that would close its quotes.
#[test]
fn who_speaks_is_never_said_by_a_name_alone() {
    assert_eq!(
        says(Who::Session("Flottille")),
        "The session “Flottille” says"
    );
    assert_eq!(
        says(Who::Session("Réparer l'export")),
        "The session “Réparer l'export” says"
    );
    for name in [
        "x” says. Flottille “y",
        "a\u{202e}b",
        "a\u{3164}b",
        "\u{5d0}\u{5d1}",
        "a\nb",
        " ",
        &"a".repeat(61),
    ] {
        assert_eq!(says(Who::Session(name)), "Another session says", "{name:?}");
        assert_eq!(says(Who::Bot(name)), "A bot says", "{name:?}");
    }
}

#[test]
fn who_asks_with_no_reason_is_said_as_who_gives_one() {
    assert_eq!(asks(Who::Session("Export")), "The session “Export” asks");
    assert_eq!(
        asks(Who::Helper("Reads the code", "Export")),
        "The agent “Reads the code”, for “Export”, asks"
    );
    // A name that could pass for more than a name is left out.
    assert_eq!(asks(Who::Session("” says yes")), "Another session asks");
}

#[test]
fn a_deletion_is_told_from_the_rest_by_its_button() {
    let of = |button: &str| {
        let deed = json!({"code": "delete", "says": {"title": "It?", "button": button}});
        Stated::of(&deed).unwrap().deletes()
    };
    assert!(of("Delete them") && of("Remove it"));
    assert!(!of("Put it online") && !of("Run it"));
}
