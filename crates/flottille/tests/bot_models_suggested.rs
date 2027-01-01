//! The models proposed for a bot's list (#2797, `docs/bots.md`, "The models proposed for it"): from
//! what each program says it offers for the account that is signed in, by one rule for them all,
//! and on the bot's own machine. Each provider is a fake ACP agent of its own; no real agent runs and
//! no sign-in is ever read.

use crate::common;
use crate::model_provider::there;
use crate::remote_launch::eventually;

use common::User;
use serde_json::{Value, json};

const MOST: &str = "Most of the work";
const SMALL: &str = "Small, clear tasks";
const SECOND: &str = "A second look at hard work";

pub(crate) const CLAUDE: (&str, &[&str]) = ("claude", &["opus", "sonnet", "haiku"]);
pub(crate) const CODEX: (&str, &[&str]) = ("codex", &["gpt-large", "gpt-luna"]);
const OPENCODE: (&str, &[&str]) = ("opencode", &["maker/large", "maker/haiku"]);

/// `providers.toml` with those programs turned on alone, new sessions on `chosen`.
pub(crate) fn enable(user: &User, chosen: Option<&str>, on: &[&str]) {
    let mut text = chosen.map_or(String::new(), |provider| {
        format!("[new_session]\nprovider = \"{provider}\"\n")
    });
    for provider in ["claude", "opencode", "codex"] {
        let on = on.contains(&provider);
        text.push_str(&format!("[{provider}]\nenabled = {on}\n"));
    }
    user.write_providers(&text);
}

fn offers(user: &User, provider: &str, models: &[&str]) {
    let script = match models {
        [] => json!({"open_error": "no session today"}),
        models => json!({"models": models, "turns": []}),
    };
    user.provider_script(provider, script);
}

/// The ids of the models `provider` is known to offer now.
fn known(user: &User, provider: &str) -> Vec<String> {
    let listed = user.call("provider.list", json!({})).unwrap();
    let mut listed = listed["providers"].as_array().unwrap().iter();
    let of = listed.find(|of| of["name"] == provider).unwrap();
    let current = of["models_outdated"] == false;
    let models = of["models"].as_array().filter(|_| current);
    let ids = models.into_iter().flatten().map(|model| &model["id"]);
    ids.map(|id| id.as_str().unwrap().to_owned()).collect()
}

/// A user of those programs, new sessions on the first one, each with the models it offers known; one
/// that offers none never says it.
pub(crate) fn user(programs: &[(&str, &[&str])]) -> User {
    let user = User::with_fake_providers()
        .with_env("FLOTTILLE_TEST_LIST_MODELS", "1")
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    for (provider, models) in programs {
        offers(&user, provider, models);
    }
    let on: Vec<&str> = programs.iter().map(|(provider, _)| *provider).collect();
    enable(&user, Some(on[0]), &on);
    for (provider, models) in programs {
        eventually("its models listed", || known(&user, provider) == *models);
    }
    user
}

/// The bot Ada on `provider`, with `models` besides: its id.
fn bot(user: &User, provider: &str, mut models: Value) -> Value {
    models["bot_provider"] = provider.into();
    let ada = json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "models": models});
    user.call("bot.create", ada).unwrap()["bot"]["id"].clone()
}

fn suggested(user: &User, asked: Value) -> Value {
    user.call("bot.suggest_models", asked).unwrap()
}

/// The lines of an answer: the program, the model and what it is for.
fn lines(answer: &Value) -> Vec<[&str; 3]> {
    let lines = answer["models"].as_array().unwrap().iter();
    let line = |line| ["provider", "model", "for"].map(|key: &str| said(line, key));
    lines.map(line).collect()
}

fn said<'a>(line: &'a Value, key: &str) -> &'a str {
    line[key].as_str().unwrap()
}

/// The programs that give nothing, each with why.
fn without(answer: &Value) -> Vec<[&str; 2]> {
    let without = answer["without"].as_array().unwrap().iter();
    let line = |line| ["provider", "why"].map(|key: &str| said(line, key));
    without.map(line).collect()
}

/// An account of `provider` made the active one, signed in or not.
fn go_on_work(user: &User, provider: &str, sign_in: Option<&str>) {
    let folder = user.path(&format!("{provider}-work"));
    std::fs::create_dir_all(&folder).unwrap();
    if let Some(file) = sign_in {
        std::fs::write(folder.join(file), "{}").unwrap();
    }
    let work = json!({"provider": provider, "name": "Work", "folder": folder});
    user.call("provider.add_account", work).unwrap();
    let work = json!({"provider": provider, "name": "Work"});
    user.call("provider.set_account", work).unwrap();
}

#[test]
fn one_program_with_a_small_model_gives_two_lines() {
    for (program, large, small) in [
        (CLAUDE, "opus", "haiku"),
        (CODEX, "gpt-large", "gpt-luna"),
        // Known by its family, the newest one.
        (
            ("claude", &["large", "claude-haiku-1", "claude-haiku-2"]),
            "large",
            "claude-haiku-2",
        ),
    ] {
        let user = user(&[program]);
        let answer = suggested(&user, json!({}));
        let on = program.0;
        assert_eq!(lines(&answer), [[on, large, MOST], [on, small, SMALL]]);
        assert!(without(&answer).is_empty(), "{answer:#}");
    }
}

#[test]
fn one_program_without_a_small_model_gives_one_line() {
    for (program, large) in [
        (("claude", &["opus", "sonnet"] as &[&str]), "opus"),
        // The one it recommends is its small one.
        (("claude", &["haiku", "sonnet"]), "haiku"),
        // None of the many makers' models it offers is its own small one.
        (OPENCODE, "maker/large"),
    ] {
        let user = user(&[program]);
        let answer = suggested(&user, json!({}));
        assert_eq!(lines(&answer), [[program.0, large, MOST]]);
    }
}

#[test]
fn two_programs_give_a_second_look_by_the_other_one() {
    let user = user(&[CLAUDE, CODEX]);
    let claude = [
        ["claude", "opus", MOST],
        ["claude", "haiku", SMALL],
        ["codex", "gpt-large", SECOND],
    ];
    assert_eq!(lines(&suggested(&user, json!({}))), claude);
    // The main one is the bot's, whatever new sessions start on.
    let ada = bot(&user, "codex", json!({}));
    let answer = suggested(&user, json!({"bot": ada}));
    let codex = [
        ["codex", "gpt-large", MOST],
        ["codex", "gpt-luna", SMALL],
        ["claude", "opus", SECOND],
    ];
    assert_eq!(lines(&answer), codex);
    // With none chosen for new sessions, the first one.
    enable(&user, None, &["claude", "codex"]);
    assert_eq!(lines(&suggested(&user, json!({}))), claude);
}

#[test]
fn three_programs_give_three_lines_and_no_more() {
    let user = user(&[OPENCODE, CLAUDE, CODEX]);
    let answer = suggested(&user, json!({}));
    let two = [
        ["opencode", "maker/large", MOST],
        ["claude", "opus", SECOND],
    ];
    assert_eq!(lines(&answer), two);
    enable(&user, Some("codex"), &["claude", "opencode", "codex"]);
    let answer = suggested(&user, json!({}));
    assert_eq!(lines(&answer).len(), 3, "{answer:#}");
    assert_eq!(lines(&answer)[2], ["claude", "opus", SECOND]);
    assert!(without(&answer).is_empty(), "{answer:#}");
}

#[test]
fn a_program_not_signed_in_gives_nothing_and_it_is_said() {
    let user = user(&[CLAUDE, CODEX]);
    let on_claude = bot(&user, "claude", json!({}));
    go_on_work(&user, "codex", None);
    let answer = suggested(&user, json!({"bot": on_claude}));
    let own = [["claude", "opus", MOST], ["claude", "haiku", SMALL]];
    assert_eq!(lines(&answer), own);
    assert_eq!(without(&answer), [["codex", "signed_out"]]);

    // The bot's own: another one does not take its place.
    go_on_work(&user, "claude", None);
    let default = json!({"provider": "codex", "name": "Default"});
    user.call("provider.set_account", default).unwrap();
    eventually("Codex listed", || known(&user, "codex") == CODEX.1);
    let answer = suggested(&user, json!({"bot": on_claude}));
    assert!(lines(&answer).is_empty(), "{answer:#}");
    assert_eq!(without(&answer), [["claude", "signed_out"]]);
    // With no bot, the main one is one that can run.
    let answer = suggested(&user, json!({}));
    assert_eq!(lines(&answer)[0], ["codex", "gpt-large", MOST]);
}

#[test]
fn a_program_turned_off_gives_nothing() {
    let user = user(&[CLAUDE, CODEX]);
    let on_codex = bot(&user, "codex", json!({}));
    enable(&user, Some("claude"), &["claude"]);
    let answer = suggested(&user, json!({}));
    assert_eq!(lines(&answer).len(), 2, "{answer:#}");
    assert!(without(&answer).is_empty(), "the user turned it off");
    let answer = suggested(&user, json!({"bot": on_codex}));
    assert!(lines(&answer).is_empty(), "{answer:#}");
    assert_eq!(without(&answer), [["codex", "not_ready"]]);
}

#[test]
fn a_program_that_never_said_its_models_gives_nothing_and_it_is_said() {
    let one = user(&[CLAUDE, ("codex", &[])]);
    let answer = suggested(&one, json!({}));
    assert_eq!(lines(&answer).len(), 2, "{answer:#}");
    assert_eq!(without(&answer), [["codex", "not_said"]]);

    let main = user(&[("codex", &[]), CLAUDE]);
    let answer = suggested(&main, json!({}));
    assert!(lines(&answer).is_empty(), "{answer:#}");
    assert_eq!(without(&answer), [["codex", "not_said"]]);
}

#[test]
fn a_model_recommended_to_one_account_is_not_proposed_to_another() {
    let user = user(&[CLAUDE]);
    let ada = bot(&user, "claude", json!({}));
    let of = |answer: &Value| answer["models"][0]["model"].clone();
    assert_eq!(of(&suggested(&user, json!({"bot": ada}))), "opus");

    offers(&user, "claude", &["sonnet", "haiku"]);
    go_on_work(&user, "claude", Some(".credentials.json"));
    eventually("the models of Work", || {
        known(&user, "claude") == ["sonnet", "haiku"]
    });
    assert_eq!(of(&suggested(&user, json!({"bot": ada}))), "sonnet");

    // What Work offers says nothing of the account the bot is on.
    let default = json!({"bot": ada, "account": "Default"});
    user.call("bot.set", default).unwrap();
    let answer = suggested(&user, json!({"bot": ada}));
    assert!(lines(&answer).is_empty(), "{answer:#}");
    assert_eq!(without(&answer), [["claude", "not_said"]]);
}

#[test]
fn a_bot_of_another_machine_has_the_models_of_that_machine() {
    let (_hub, pc, server, _, _) = there();
    let asked = |args: &[&str]| -> Value {
        let output = server.user.run(args);
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{args:?}: {error}");
        serde_json::from_slice(&output.stdout).unwrap()
    };

    // The bot is pc's, on Codex, whose session said its models; its Claude never ran.
    let there = asked(&["--machine", "pc", "bot", "suggest-models", "Ada", "--json"]);
    assert_eq!(lines(&there), [["codex", "opus", MOST]]);
    assert_eq!(without(&there), [["claude", "not_said"]]);
    let here = asked(&["bot", "suggest-models", "--json"]);
    assert_eq!(lines(&here), [["claude", "opus", MOST]]);
    assert_eq!(there, suggested(&pc.user, json!({"bot": "Ada"})));
}

#[test]
fn asking_changes_nothing_of_the_bot() {
    let user = user(&[CLAUDE, CODEX]);
    let list = json!([{"provider": "claude", "model": "sonnet", "for": "hard work"}]);
    let ada = bot(&user, "claude", json!({"sessions_models": list}));
    let all = || {
        let shown = user.call("bot.show", json!({"bot": ada})).unwrap();
        let file = user.path("config/flottille/providers.toml");
        (shown, std::fs::read_to_string(file).unwrap())
    };
    let before = all();

    let answer = suggested(&user, json!({"bot": ada}));
    assert_eq!(lines(&answer).len(), 3, "{answer:#}");
    let said = user.run(&["bot", "suggest-models", "Ada"]);

    assert_eq!(
        String::from_utf8_lossy(&said.stdout),
        "claude/opus=Most of the work\nclaude/haiku=Small, clear tasks\n\
         codex/gpt-large=A second look at hard work\n"
    );
    assert_eq!(all(), before);
    // Taken as they are proposed.
    let taken = json!({"bot": ada, "models": {"sessions_models": answer["models"]}});
    let kept = user.call("bot.set", taken).unwrap();
    assert_eq!(kept["bot"]["models"]["sessions_models"], answer["models"]);
}

#[test]
fn a_line_whose_program_is_gone_says_so_and_is_never_made_the_usual_one() {
    let user = user(&[CLAUDE, CODEX]);
    let line = |provider: &str, model: &str| json!({"provider": provider, "model": model});
    let (opus, large) = (line("claude", "opus"), line("codex", "gpt-large"));
    let ada = bot(&user, "claude", json!({"sessions_models": [opus, large]}));
    let shown = || {
        let shown = user.call("bot.show", json!({"bot": ada})).unwrap();
        shown["bot"]["models"]["sessions_models"].clone()
    };
    assert_eq!(shown()[1]["cannot_run"], Value::Null);
    enable(&user, Some("claude"), &["claude"]);

    let why = shown()[1]["cannot_run"].to_string();
    assert!(why.contains("provider codex is not enabled"), "{why}");
    assert_eq!(shown()[0]["cannot_run"], Value::Null);
    let said = user.run(&["bot", "show", "Ada"]);
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    assert!(
        said.contains("(cannot run: provider codex is not"),
        "{said}"
    );
    let set = |lines: Value| {
        let models = json!({"sessions_models": lines});
        user.call("bot.set", json!({"bot": ada, "models": models}))
    };
    let (code, why) = set(json!([large, opus])).unwrap_err();
    assert_eq!(code, "refused", "{why}");
    assert!(why.contains("provider codex is not enabled"), "{why}");
    // It stays where it is while the rest changes.
    set(json!([line("claude", "sonnet"), large])).unwrap();
    assert_eq!(shown()[1]["model"], "gpt-large");
}
