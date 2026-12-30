//! A bot creates a bot, the user's own (`docs/bots.md`, "The bots it creates"): `bot_create` calls
//! the method the window's New bot calls, judged in the creator's mode; the bot it makes is in the
//! user's list, nobody's child, never wider in scope nor higher in mode than its creator, given its
//! first message as from the user, and says once who created it. Against the real daemon with the
//! fake ACP agent, throwaway projects and temporary XDG folders.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        // A bot answers the user with `tell` (#2048): no reminder comes after.
        {"when": "hello", "do": [{"mcp": {"tool": "tell", "arguments": {"text": "Hello."}}},
            {"say": "Hello from the agent."}]},
        {"when": "Watch the nightly build", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "I will watch it."}}},
            {"say": "I will watch it."}]}
    ]}));
    for name in ["app", "site", "kit"] {
        project(&user, name);
    }
    user
}

/// A project `name` over a throwaway repository with one commit: its folder.
fn project(user: &User, name: &str) -> PathBuf {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
    folder
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

/// The bot Ada, in `mode`, its scope `scope`, once it answered its first
/// message: its id and its MCP session.
fn bot(user: &User, mode: &str, scope: Value) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": mode,
                "scope": scope}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || said(user, &id, "agent.message") > 0);
    (id, Mcp::initialize(&url, &authorization))
}

/// How many events `name` the conversation of `id` holds.
fn said(user: &User, id: &str, name: &str) -> usize {
    events(user, id)
        .iter()
        .filter(|event| event["name"] == name)
        .count()
}

fn events(user: &User, id: &str) -> Vec<Value> {
    user.call("agent.show", json!({"agent": id})).unwrap()["events"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// What the user sent `id`, as the store keeps their messages.
fn from_user(user: &User, id: &str) -> Vec<String> {
    store(user)
        .last_deliveries(id, 32)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == "user")
        .map(|delivery| delivery.body)
        .collect()
}

/// The user's bots, each as `bot.list` gives it.
fn bots(user: &User) -> Vec<Value> {
    user.call("bot.list", json!({})).unwrap()["bots"]
        .as_array()
        .cloned()
        .unwrap()
}

fn named(user: &User, name: &str) -> Option<Value> {
    bots(user).into_iter().find(|bot| bot["name"] == name)
}

fn requests(user: &User) -> Vec<Value> {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .clone()
}

fn passed(answer: &Answer) -> &str {
    assert!(!answer.error, "{}", answer.text);
    assert!(!answer.text.starts_with("Waiting for"), "{}", answer.text);
    &answer.text
}

/// Nova, as Ada makes it.
fn nova(extra: Value) -> Value {
    let mut args = json!({"name": "Nova", "instructions": "Watch the nightly build."});
    for (key, value) in extra.as_object().unwrap() {
        args[key] = value.clone();
    }
    args
}

#[test]
fn a_bot_creates_a_bot_the_users_own() {
    let user = user();
    let (ada, mcp) = bot(&user, "full", json!("all"));

    let answer = mcp.call("bot_create", nova(json!({"scope": ["site"]})));
    passed(&answer);

    let made = named(&user, "Nova").expect("Nova in the user's list");
    let id = made["id"].as_str().unwrap().to_owned();
    assert_eq!(made["scope"], json!(["site"]));
    assert!(made.get("home").is_none(), "{made}");
    assert_eq!(made["role"], "Watch the nightly build.");
    // Nobody's child: its record has no parent, and it is in no tree of Ada's.
    let record = store(&user).agent(&id).unwrap().unwrap();
    assert!(record.parent.is_none());
    assert!(record.launched_by.is_none());
    let tree = user.call("agent.tree", json!({"agent": ada})).unwrap();
    assert!(!tree.to_string().contains(&id), "{tree}");

    // The user changes it and deletes it as any bot of theirs.
    user.call(
        "bot.set",
        json!({"bot": id, "name": "Nova II", "mode": "ask"}),
    )
    .unwrap();
    let changed = named(&user, "Nova II").unwrap();
    assert_eq!(changed["mode"], "ask");
    user.call("bot.remove", json!({"bot": id})).unwrap();
    assert!(named(&user, "Nova II").is_none());
    assert!(named(&user, "Ada").is_some());
}

#[test]
fn a_created_bot_cannot_have_a_wider_scope_than_its_creator() {
    let user = user();
    let (_, mcp) = bot(&user, "full", json!(["app", "site"]));

    for args in [
        nova(json!({"scope": "all"})),
        nova(json!({"scope": ["app", "kit"]})),
        nova(json!({"scope": ["kit"]})),
    ] {
        let answer = mcp.call("bot_create", args.clone());
        assert!(answer.error, "{args}: {}", answer.text);
        assert!(answer.text.contains("(app, site)"), "{}", answer.text);
        assert!(named(&user, "Nova").is_none());
    }
    assert!(requests(&user).is_empty());

    // Within it, the creator's scope when left out.
    passed(&mcp.call("bot_create", nova(json!({}))));
    let made = named(&user, "Nova").unwrap();
    assert_eq!(made["scope"], json!(["app", "site"]));
    passed(&mcp.call(
        "bot_create",
        json!({"name": "Iris", "instructions": "Docs.", "scope": ["site"]}),
    ));
    assert_eq!(named(&user, "Iris").unwrap()["scope"], json!(["site"]));
}

#[test]
fn a_created_bot_cannot_have_a_higher_mode_than_its_creator() {
    let user = user();
    let (_, mcp) = bot(&user, "ask", json!("all"));

    for mode in ["auto", "full"] {
        let answer = mcp.call("bot_create", nova(json!({"mode": mode})));
        assert!(answer.error, "{mode}: {}", answer.text);
        assert!(answer.text.contains("(ask)"), "{}", answer.text);
    }
    // Refused before anything is asked.
    assert!(requests(&user).is_empty());
    assert!(named(&user, "Nova").is_none());

    // Its creator's mode when left out.
    let answer = mcp.call("bot_create", nova(json!({})));
    assert!(answer.text.starts_with("Waiting for"), "{}", answer.text);
    let number = requests(&user)[0]["number"].clone();
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    eventually("Nova made", || named(&user, "Nova").is_some());
    assert_eq!(named(&user, "Nova").unwrap()["mode"], "ask");
}

#[test]
fn a_bot_create_is_judged_in_the_creators_mode() {
    // Ask: a card for the user.
    let user = user();
    let (_, mcp) = bot(&user, "ask", json!("all"));
    let answer = mcp.call("bot_create", nova(json!({})));
    assert!(
        answer.text.starts_with("Waiting for the user's approval"),
        "{}",
        answer.text
    );
    let requests = requests(&user);
    assert_eq!(requests.len(), 1, "{requests:#?}");
    assert_eq!(requests[0]["tool"], "bot_create");
    assert!(named(&user, "Nova").is_none());

    // Full: through.
    let user = self::user();
    let (_, mcp) = bot(&user, "full", json!("all"));
    passed(&mcp.call("bot_create", nova(json!({}))));
    assert!(self::requests(&user).is_empty());
    assert!(named(&user, "Nova").is_some());
}

#[test]
fn a_created_bot_gets_its_first_message_as_from_the_user() {
    let user = user();
    let (_, mcp) = bot(&user, "full", json!("all"));
    passed(&mcp.call(
        "bot_create",
        nova(json!({"first_message": "Watch the nightly build of app and tell me when it fails."})),
    ));
    let id = named(&user, "Nova").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    eventually("Nova's answer", || said(&user, &id, "agent.message") > 0);
    assert_eq!(
        from_user(&user, &id),
        ["Watch the nightly build of app and tell me when it fails."]
    );
}

#[test]
fn a_created_bot_says_once_who_created_it() {
    let user = user();
    let (_, mcp) = bot(&user, "full", json!("all"));
    passed(&mcp.call(
        "bot_create",
        nova(json!({"first_message": "Watch the nightly build."})),
    ));
    let id = named(&user, "Nova").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("Nova's answer", || said(&user, &id, "agent.message") > 0);

    let shown = events(&user, &id);
    let created: Vec<&Value> = shown
        .iter()
        .filter(|event| event["name"] == "bot.created_by")
        .collect();
    assert_eq!(created.len(), 1, "{shown:#?}");
    assert_eq!(created[0]["data"]["line"], "Created by Ada");
    // In its first lines: before its first message.
    let at = |name: &str| shown.iter().position(|event| event["name"] == name);
    assert!(at("bot.created_by") < at("delivery.queued"));
    // Nothing else records it.
    let made = named(&user, "Nova").unwrap();
    assert!(!made.to_string().contains("Ada"), "{made}");
}

#[test]
fn the_creator_is_not_woken_by_the_bot_it_created() {
    let user = user();
    let (ada, mcp) = bot(&user, "full", json!("all"));
    let before = events(&user, &ada).len();
    passed(&mcp.call(
        "bot_create",
        nova(json!({"first_message": "Watch the nightly build."})),
    ));
    let id = named(&user, "Nova").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("Nova's answer", || said(&user, &id, "agent.message") > 0);
    eventually("Nova at rest", || {
        named(&user, "Nova").unwrap()["state"] == "at_rest"
    });
    std::thread::sleep(Duration::from_millis(500));

    // Only the user's own first message to it.
    assert_eq!(from_user(&user, &ada), ["hello"]);
    assert_eq!(store(&user).last_deliveries(&ada, 32).unwrap().len(), 1);
    // Its conversation holds its call and nothing of Nova's since.
    let since: Vec<Value> = events(&user, &ada).split_off(before);
    assert!(
        since
            .iter()
            .all(|event| event["name"] != "delivery.queued" && event["name"] != "agent.prompted"),
        "{since:#?}"
    );
    assert!(
        !since
            .iter()
            .any(|event| event.to_string().contains("I will watch it"))
    );
}

#[test]
fn a_bot_create_held_for_the_user_is_refused_if_its_creator_was_narrowed_meanwhile() {
    let user = user();
    let (ada, mcp) = bot(&user, "ask", json!("all"));
    let answer = mcp.call("bot_create", nova(json!({"scope": ["site"]})));
    assert!(answer.text.starts_with("Waiting for"), "{}", answer.text);
    let number = requests(&user)[0]["number"].clone();

    // The user narrows Ada's scope before answering: what it asked is now beyond it.
    user.call("bot.set", json!({"bot": ada, "scope": ["app"]}))
        .unwrap();
    let approved = user
        .call("approval.approve", json!({"number": number}))
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        assert!(named(&user, "Nova").is_none(), "{approved}");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(bots(&user).len(), 1);
}

#[test]
fn a_bot_create_s_card_shows_the_bot_that_will_be_created() {
    let user = user();
    let (_, mcp) = bot(&user, "ask", json!(["app", "site"]));
    let answer = mcp.call("bot_create", nova(json!({})));
    assert!(answer.text.starts_with("Waiting for"), "{}", answer.text);

    // What it left out, made explicit: Ada's scope and mode, the look of a bot made with none.
    let call = requests(&user)[0]["call"].clone();
    assert!(call.get("home").is_none(), "{call}");
    assert_eq!(call["scope"], json!(["app", "site"]), "{call}");
    assert_eq!(call["mode"], "ask", "{call}");
    assert!(call["look"]["colour"].is_string(), "{call}");
}

#[test]
fn a_secret_in_a_bot_create_is_masked_on_its_card_and_in_the_new_bot() {
    const TOKEN: &str = "ghp_fakefakefakefakefakefakefakefake2033";
    let user = user();
    let (_, mcp) = bot(&user, "ask", json!("all"));
    let answer = mcp.call(
        "bot_create",
        nova(json!({"instructions": format!("Use the token {TOKEN} for the forge.")})),
    );
    assert!(answer.text.starts_with("Waiting for"), "{}", answer.text);
    let request = requests(&user)[0].clone();
    let reasons = request["reasons"].to_string();
    assert!(
        reasons.contains("it is masked on this card and in what the new bot is given"),
        "{reasons}"
    );
    assert!(!reasons.contains("sent as it is written"), "{reasons}");
    assert!(!request.to_string().contains(TOKEN));

    user.call("approval.approve", json!({"number": request["number"]}))
        .unwrap();
    eventually("Nova made", || named(&user, "Nova").is_some());
    let role = named(&user, "Nova").unwrap()["role"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!role.contains(TOKEN), "{role}");
    assert!(role.starts_with("Use the token "), "{role}");
}

#[test]
fn a_bot_creates_a_bot_with_a_face() {
    let user = user();
    let (_, mcp) = bot(&user, "full", json!("all"));
    let face = json!({"face": {"head": "dome", "colour": "teal"}});
    // Listed short, its description still says the form of a look.
    let listed = mcp
        .tools()
        .into_iter()
        .find(|tool| tool["name"] == "bot_create")
        .expect("bot_create listed");
    let said = listed["description"].as_str().unwrap();
    assert!(said.contains("\"face\""), "{said}");

    passed(&mcp.call("bot_create", nova(json!({"look": face}))));
    let mut whole = face;
    for (family, name) in [
        ("eyes", "round"),
        ("top", "none"),
        ("mark", "none"),
        ("temper", "calm"),
    ] {
        whole["face"][family] = name.into();
    }
    assert_eq!(named(&user, "Nova").unwrap()["look"], whole);

    // A face the window cannot draw is refused, saying what it takes.
    let answer = mcp.call(
        "bot_create",
        json!({"name": "Iris", "instructions": "Docs.",
            "look": {"face": {"head": "star", "colour": "teal"}}}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("a face's head is one of"),
        "{}",
        answer.text
    );
    assert!(named(&user, "Iris").is_none());

    // What it wears too, by the same names.
    let worn = |top: &str| {
        json!({"name": "Wren", "instructions": "Docs.", "look": {"face": {"head": "egg",
            "colour": "red", "eyes": "tall", "top": top, "mark": "none", "temper": "calm"}}})
    };
    let answer = mcp.call("bot_create", worn("halo"));
    assert!(
        answer.error && answer.text.contains("wizard"),
        "{}",
        answer.text
    );
    passed(&mcp.call("bot_create", worn("wizard")));
    assert_eq!(
        named(&user, "Wren").unwrap()["look"],
        worn("wizard")["look"]
    );
}

#[test]
fn a_bot_creates_a_bot_on_a_model_and_an_effort_of_its_own() {
    let user = user();
    user.fake_script(
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"],
        "turns": [{"when": "hello", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Hello."}}}, {"say": "Hello."}]}]}),
    );
    let (_, mcp) = bot(&user, "full", json!("all"));
    let schema = mcp
        .tools()
        .into_iter()
        .find(|tool| tool["name"] == "bot_create")
        .expect("bot_create listed")["inputSchema"]["properties"]
        .clone();
    assert!(schema["effort"].is_object(), "{schema:#}");

    passed(&mcp.call(
        "bot_create",
        nova(json!({"model": "fake-large", "effort": "high"})),
    ));
    let made = user.call("bot.show", json!({"bot": "Nova"})).unwrap();
    assert_eq!(made["bot"]["models"]["bot"], "fake-large", "{made:#}");
    assert_eq!(made["bot"]["models"]["bot_effort"], "high", "{made:#}");
}

#[test]
fn a_bot_create_with_a_model_its_provider_does_not_offer_is_refused() {
    let user = user();
    user.fake_script(
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"],
        "turns": [{"when": "hello", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Hello."}}}, {"say": "Hello."}]}]}),
    );
    let (_, mcp) = bot(&user, "full", json!("all"));
    for (extra, why) in [
        (json!({"model": "bogus"}), "offers no model bogus"),
        (json!({"model": "fake-small", "effort": "ultra"}), "ultra"),
    ] {
        let answer = mcp.call("bot_create", nova(extra));
        assert!(answer.error, "{}", answer.text);
        assert!(answer.text.contains(why), "{}", answer.text);
    }
    assert!(named(&user, "Nova").is_none());
}

#[test]
fn a_bot_creates_a_bot_with_the_new_pieces_of_a_face() {
    let user = user();
    let (_, mcp) = bot(&user, "full", json!("all"));
    let look = json!({"face": {"head": "tall-pill", "colour": "teal", "eyes": "calm",
        "top": "cap", "mark": "none", "temper": "gloomy", "hair": "curls", "hair_colour": "red",
        "beard": "none", "glasses": "square", "brows": "none", "lashes": "lashes",
        "spacing": "wide", "outfit": "apron"}});
    passed(&mcp.call("bot_create", nova(json!({"look": look}))));
    assert_eq!(named(&user, "Nova").unwrap()["look"], look);

    let refused = json!({"name": "Iris", "instructions": "Docs.",
        "look": {"face": {"head": "egg", "colour": "teal", "outfit": "cape"}}});
    let answer = mcp.call("bot_create", refused);
    assert!(
        answer.error && answer.text.contains("apron"),
        "{}",
        answer.text
    );

    // They are not drawn yet: it is not told of them.
    let tools = mcp.tools();
    let tool = tools.iter().find(|tool| tool["name"] == "bot_create");
    let said = tool.expect("bot_create listed").to_string();
    assert!(
        !said.contains("tall-pill") && !said.contains("outfit"),
        "{said}"
    );
}
