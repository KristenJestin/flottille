//! What a new bot starts with, and what every bot is told (#2700, `docs/bots.md`, "What a new bot
//! starts with", "Its instructions"). Each provider is a fake ACP agent of its own; no real agent
//! runs.

use crate::bot_models_suggested::{CLAUDE, CODEX, enable, user};
use crate::common::User;

use serde_json::{Value, json};

/// The bot Ada, made with `more` besides its name: its models.
fn made(user: &User, more: Value) -> Value {
    let mut ada = json!({"name": "Ada", "look": {"colour": "#3b82f6"}});
    for (key, value) in more.as_object().unwrap() {
        ada[key] = value.clone();
    }
    user.call("bot.create", ada).unwrap()["bot"]["models"].clone()
}

fn starts(user: &User) -> Value {
    user.call("bot.starts", json!({})).unwrap()["models"].clone()
}

fn models(of: &Value) -> Vec<(&str, &str)> {
    of.as_array()
        .unwrap()
        .iter()
        .map(|line| {
            (
                line["provider"].as_str().unwrap(),
                line["model"].as_str().unwrap(),
            )
        })
        .collect()
}

fn chosen() -> Value {
    json!({"models": {
        "bot": "sonnet", "bot_provider": "claude",
        "sessions_models": [
            {"provider": "claude", "model": "opus", "for": "Most of the work"},
            {"provider": "codex", "model": "gpt-large", "for": "A second look"}],
        "helpers_models": [{"provider": "claude", "model": "haiku"}],
        "sessions": null, "helpers": null}})
}

#[test]
fn a_new_bot_starts_as_before_while_nothing_is_chosen() {
    let user = user(&[CLAUDE]);
    assert_eq!(starts(&user), Value::Null);

    let bot = made(&user, json!({}));

    assert_eq!(bot["sessions_models"], json!([]), "{bot}");
    assert_eq!(bot["helpers_models"], json!([]), "{bot}");
    assert_eq!(bot["bot_provider"], "claude", "{bot}");
}

#[test]
fn a_new_bot_starts_with_what_was_chosen_part_by_part() {
    let user = user(&[CLAUDE, CODEX]);
    user.call("bot.set_starts", chosen()).unwrap();

    let bot = made(&user, json!({}));
    assert_eq!(bot["bot"], "sonnet", "{bot}");
    assert_eq!(
        models(&bot["sessions_models"]),
        [("claude", "opus"), ("codex", "gpt-large")]
    );
    assert_eq!(bot["sessions"], "opus", "{bot}");
    assert_eq!(models(&bot["helpers_models"]), [("claude", "haiku")]);

    // Its own choice is kept, the rest is what was chosen for a new one; none at all is a choice.
    let bot = made(
        &user,
        json!({"models": {"bot": "opus", "bot_provider": "claude", "sessions_models": []}}),
    );
    assert_eq!(bot["bot"], "opus", "{bot}");
    assert_eq!(bot["sessions_models"], json!([]), "{bot}");
    assert_eq!(models(&bot["helpers_models"]), [("claude", "haiku")]);

    // Nothing chosen again.
    user.call("bot.set_starts", json!({"models": null}))
        .unwrap();
    assert_eq!(starts(&user), Value::Null);
    assert!(!user.path("config/flottille/new-bot.toml").exists());
}

#[test]
fn a_model_that_cannot_run_any_more_keeps_no_bot_from_being_made() {
    let user = user(&[CLAUDE, CODEX]);
    user.call("bot.set_starts", chosen()).unwrap();
    enable(&user, Some("claude"), &["claude"]);

    let bot = made(&user, json!({}));

    assert_eq!(models(&bot["sessions_models"]), [("claude", "opus")]);
}

#[test]
fn what_cannot_run_any_more_is_left_out_of_what_a_form_opens_on() {
    let user = user(&[CLAUDE, CODEX]);
    user.call("bot.set_starts", chosen()).unwrap();
    enable(&user, Some("claude"), &["claude"]);

    let usable = user.call("bot.starts", json!({"usable": true})).unwrap()["models"].clone();

    assert_eq!(usable["bot"], "sonnet", "{usable}");
    assert_eq!(models(&usable["sessions_models"]), [("claude", "opus")]);
    // What the user chose is kept whole.
    assert_eq!(
        models(&starts(&user)["sessions_models"]),
        [("claude", "opus"), ("codex", "gpt-large")]
    );
}

#[test]
fn a_model_no_program_offers_is_refused_and_nothing_is_kept() {
    let user = user(&[CLAUDE]);
    let asked = json!({"models": {"bot": "gone", "bot_provider": "claude",
        "sessions": null, "helpers": null}});
    user.call("bot.set_starts", asked).unwrap_err();
    assert_eq!(starts(&user), Value::Null);
}

fn rules(user: &User, params: Value) -> Value {
    user.call("rules.show", params).unwrap()
}

#[test]
fn the_bots_follow_the_sessions_text_until_they_have_their_own() {
    let user = User::with_fake_agent();
    let folder = user.path("config/flottille");
    std::fs::create_dir_all(&folder).unwrap();
    // Kept by a version of before, which had one text for both.
    std::fs::write(folder.join("rules.md"), "Write the failing test first.").unwrap();
    let bots = rules(&user, json!({"bots": true}));
    assert_eq!(bots["text"], "Write the failing test first.", "{bots}");
    assert_eq!(bots["source"], "global", "{bots}");

    let written = user
        .call(
            "rules.set",
            json!({"bots": true, "text": "Three lines at most."}),
        )
        .unwrap();

    assert_eq!(written["text"], "Three lines at most.", "{written}");
    assert_eq!(written["source"], "bots", "{written}");
    // The sessions' is the one of before, in its file as it was.
    assert_eq!(
        rules(&user, json!({}))["text"],
        "Write the failing test first."
    );
    let kept = std::fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(kept, "Write the failing test first.");

    user.call("rules.reset", json!({"bots": true})).unwrap();
    assert_eq!(rules(&user, json!({"bots": true}))["source"], "global");
    user.call(
        "rules.set",
        json!({"bots": true, "project": "app", "text": "x"}),
    )
    .unwrap_err();
}
