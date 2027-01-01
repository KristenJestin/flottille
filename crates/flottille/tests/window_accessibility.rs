//! The scenarios of #2170: the window as an accessibility client (a screen reader, an agent that
//! drives the window) is told it, and what the client does in it without a pointer. In front of a
//! real daemon whose agents are the fake ACP agent, with a throwaway user, on a platform of the
//! test's own (`kit_common::client`): no window opens on a screen.

use crate::common;
use crate::kit_common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::shell::Selection;
use gpui_kit::Role;
use gpui_kit::accesskit::{Action as Asked, ActionData};
use kit_common::client::{Client, Found};
use serde_json::{Value, json};

const TITLE: &str = "Fix the login";
const OTHER: &str = "Draw the charts";
const RELAYED: &str = "The tests pass now.\nAll 42 of them, on the branch app/w.";
const CODE: &str = "ABCD-1234";
const SECRET: &str = "invented-secret-41";

/// A reply of several pieces of the list: each paragraph names itself.
fn long_reply() -> String {
    (0..400)
        .map(|n| format!("Paragraph {n} of a long look at the code, whole to its last word."))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Taller than the page.
fn long_thought() -> String {
    (0..80)
        .map(|n| format!("Thought {n} of many."))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// 200 KB, the most of a reply the window is asked to hold with ease.
fn huge_reply() -> String {
    let paragraph = "A paragraph of a huge reply, a few words long.\n\n";
    paragraph.repeat(200 * 1024 / paragraph.len() + 1)
}

fn script() -> Value {
    let said = long_reply();
    // As an agent streams it: the daemon keeps 64 KB of one piece.
    let huge: Vec<Value> = huge_reply()
        .as_bytes()
        .chunks(16 * 1024)
        .map(|piece| json!({"say": std::str::from_utf8(piece).unwrap(), "message": "huge"}))
        .collect();
    let mut stream: Vec<Value> = (0..200)
        .map(|n| json!({"say": format!("Line {n} of the report.\n\n"), "message": "report"}))
        .collect();
    stream.push(json!({"say": "Report done.", "message": "report"}));
    json!({"turns": [
        {"when": "look at length", "do": [{"say": said}]},
        {"when": "a huge reply", "do": huge},
        {"when": "stream a report", "do": stream},
        {"when": "think at length", "do": [{"think": long_thought()}, {"say": "Thought through."}]},
        {"when": "launch a helper", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"kind": "child", "title": "Helper", "brief": "help me look"}}}]},
        {"when": "help me look", "do": [{"say": "Helped."}]},
        {"when": "serve the site", "do": [
            {"mcp": {"tool": "run", "arguments": {"line": "sleep 300", "timeout": 1}}},
            {"say": "It runs."}]},
        {"when": "tell the session", "do": [{"mcp": {"tool": "session_send",
            "arguments": {"session": "{prompt:agent}", "text": RELAYED}}}]},
        {"when": "read the file", "do": [
            {"think": "The readme first."},
            {"mcp": {"tool": "fs_read", "arguments": {"path": "README.md"}}},
            {"say": "Read."}]},
        {"when": "hand the docs over", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "handed",
                "workspace": "w"}}}]},
        {"when": "ask me", "do": [
            {"mcp": {"tool": "ask", "arguments": {"questions": [
                {"question": "Which cache?", "options": [{"label": "Redis"}, {"label": "None"}]}
            ]}}},
            {"say": "Asked."}]},
        {"when": TITLE, "do": [{"say": "The login is fixed."}]},
        {"when": OTHER, "do": [{"say": "The charts are drawn."}]},
        {"when": "how are you", "do": [{"say": "All is well."}]}
    ]})
}

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(script());
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn is_idle(user: &User, agent: &str) -> bool {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "idle"
}

/// A session of the project started with `message`, its first turn ended: its id.
fn session(user: &User, message: &str) -> String {
    let answer = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn", || is_idle(user, &id));
    id
}

fn send(user: &User, agent: &str, message: &str) {
    user.call("agent.send", json!({"agent": agent, "message": message}))
        .unwrap();
}

fn bot(user: &User) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full"}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

/// The articles by `author`, each with the words in it.
fn said_by(client: &Client, author: &str) -> Vec<String> {
    client
        .nodes()
        .iter()
        .filter(|found| found.node.role() == Role::Article && found.name == author)
        .map(|found| words(client, found))
        .collect()
}

/// The words of a message: the last label in its article.
fn words(client: &Client, article: &Found) -> String {
    let nodes = client.under(article);
    let own = article.node.children().last();
    nodes
        .iter()
        .find(|found| Some(&found.id()) == own)
        .map(|found| found.name.clone())
        .unwrap_or_default()
}

/// The window with the client attached, on the session named `title`, opened by the client.
fn on_session(user: &User, title: &str) -> Client {
    let client = Client::attached(user);
    client.until("its row", |c| c.try_find(Role::TreeItem, title).is_some());
    client.click(Role::TreeItem, title);
    client.until("its conversation", |c| {
        let nodes = c.nodes();
        nodes.iter().any(|found| found.node.role() == Role::Article)
    });
    client.settle();
    client
}

#[test]
fn the_window_has_a_title() {
    let client = Client::attached(&user());
    assert_eq!(client.nodes()[0].name, "Flottille");
}

#[test]
fn a_session_row_opens_its_session_as_a_click_does() {
    let user = user();
    session(&user, TITLE);
    session(&user, OTHER);
    let client = on_session(&user, TITLE);
    client.until("its message", |c| said_by(c, "You") == [TITLE]);
    let row = client.find(Role::TreeItem, TITLE);
    assert_eq!(row.node.is_selected(), Some(true));
    client.click(Role::TreeItem, OTHER);
    client.until("the other conversation", |c| said_by(c, "You") == [OTHER]);
}

#[test]
fn a_session_row_says_its_state_once() {
    let user = user();
    let id = session(&user, TITLE);
    send(&user, &id, "ask me");
    let client = Client::attached(&user);
    let states = |c: &Client| {
        let Some(row) = c.try_find(Role::TreeItem, TITLE) else {
            return 0;
        };
        let under = c.under(&row);
        under.iter().filter(|f| f.name == "needs you").count()
    };
    client.until("it needs the user", |c| states(c) > 0);
    client.settle();
    assert_eq!(states(&client), 1, "{}", client.told());
}

#[test]
fn a_bot_row_opens_its_bot_which_is_written_to() {
    let user = user();
    session(&user, TITLE);
    let bot = bot(&user);
    let client = on_session(&user, TITLE);
    client.until("its row", |c| c.try_find(Role::TreeItem, "Ada").is_some());
    client.click(Role::TreeItem, "Ada");
    client.until("its page", |c| {
        let row = c.try_find(Role::TreeItem, "Ada");
        row.is_some_and(|row| row.node.is_selected() == Some(true))
    });
    client.settle();
    let field = client.find(Role::MultilineTextInput, "Message");
    let text = ActionData::Value("how are you".into());
    client.ask(&field, Asked::SetValue, Some(text));
    client.click(Role::Button, "Send");
    client.until("its answer", |c| said_by(c, "Ada") == ["ok"]);
    assert_eq!(said_by(&client, "You"), ["how are you"]);
    eventually("it rests", || is_idle(&user, &bot));
}

#[test]
fn a_message_is_an_article_named_by_its_author() {
    let user = user();
    session(&user, TITLE);
    let client = on_session(&user, TITLE);
    assert_eq!(said_by(&client, "You"), [TITLE]);
    let articles: Vec<_> = client
        .nodes()
        .into_iter()
        .filter(|found| found.node.role() == Role::Article)
        .collect();
    assert_eq!(articles.len(), 2, "{}", client.told());
    assert!(!articles[1].name.is_empty());
    assert_ne!(articles[1].name, "the conversation");
    assert_eq!(words(&client, &articles[1]), "The login is fixed.");
}

#[test]
fn a_very_long_reply_is_one_article_read_whole() {
    let user = user();
    let id = session(&user, TITLE);
    send(&user, &id, "look at length");
    let client = on_session(&user, TITLE);
    let whole = long_reply();
    let replies = |c: &Client| {
        c.nodes()
            .iter()
            .filter(|found| found.node.role() == Role::Article && found.name != "You")
            .map(|found| words(c, found))
            .filter(|words| words.contains("Paragraph"))
            .collect::<Vec<_>>()
    };
    client.until("the reply", |c| !replies(c).is_empty());
    client.settle();
    // The page is at its end: the reply's first piece is far above what is drawn.
    let told = replies(&client);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].trim(), whole);
}

#[test]
fn the_composer_is_read_set_and_sent() {
    let user = user();
    let id = session(&user, TITLE);
    let client = on_session(&user, TITLE);
    let field = client.find(Role::MultilineTextInput, "Message");
    assert_eq!(field.node.value(), Some(""));
    let text = ActionData::Value("how are you".into());
    client.ask(&field, Asked::SetValue, Some(text));
    let field = client.find(Role::MultilineTextInput, "Message");
    assert_eq!(field.node.value(), Some("how are you"));
    client.click(Role::Button, "Send");
    client.until("the answer", |c| c.told().contains("All is well."));
    client.until("the message", |c| {
        said_by(c, "You") == [TITLE, "how are you"]
    });
    eventually("it rests", || is_idle(&user, &id));
}

#[test]
fn a_thought_and_the_steps_are_read_and_unfold() {
    let user = user();
    let id = session(&user, TITLE);
    send(&user, &id, "read the file");
    eventually("the turn", || is_idle(&user, &id));
    let client = on_session(&user, TITLE);
    client.until("the group's line", |c| group_line(c).is_some());
    let line = group_line(&client).unwrap();
    client.ask(&line, Asked::Click, None);
    let thought = |c: &Client| {
        c.nodes()
            .into_iter()
            .find(|f| f.node.role() == Role::Button && f.name.starts_with("Thought"))
    };
    client.until("the thought", |c| thought(c).is_some());
    let button = thought(&client).unwrap();
    assert_eq!(button.node.is_expanded(), Some(false));
    client.ask(&button, Asked::Click, None);
    client.find(Role::Label, "The readme first.");
    let step = |c: &Client| {
        c.nodes()
            .into_iter()
            .any(|f| f.node.role() == Role::ListItem && f.name.contains("README.md"))
    };
    let steps = client
        .nodes()
        .into_iter()
        .find(|f| f.node.role() == Role::Button && f.name.starts_with("1 step · "));
    if let Some(steps) = steps {
        client.ask(&steps, Asked::Click, None);
    }
    client.until("the step", step);
}

/// The line of the group of steps, folded.
fn group_line(client: &Client) -> Option<Found> {
    client.nodes().into_iter().find(|found| {
        found.node.role() == Role::Button
            && found.name.contains(" step")
            && found.node.is_expanded() == Some(false)
    })
}

/// The session `id` with the leave it asks for shown in its rail.
fn with_a_request(user: &User) -> Client {
    let id = session(user, TITLE);
    send(user, &id, "hand the docs over");
    let client = on_session(user, TITLE);
    client.until("the request", |c| {
        c.try_find(Role::Button, "Start it").is_some()
    });
    client.settle();
    client
}

fn requests(user: &User) -> usize {
    let asked = user.call("approval.list", json!({})).unwrap();
    asked["requests"].as_array().unwrap().len()
}

/// The record of an answered request folds into the group of its steps: it is unfolded until it
/// tells `words`.
fn unfold_until(client: &Client, words: &str) {
    client.until("the group's line", |c| group_line(c).is_some());
    client.settle();
    client.ask(&group_line(client).unwrap(), Asked::Click, None);
    client.until("the record of the answer", |c| c.told().contains(words));
}

#[test]
fn allow_answers_the_request() {
    let user = user();
    let client = with_a_request(&user);
    let card = client
        .nodes()
        .into_iter()
        .find(|f| f.node.role() == Role::Group && f.name.starts_with("Request #"))
        .expect("the card");
    let under = client.under(&card);
    for name in ["Start it", "No"] {
        assert!(under.iter().any(|f| f.name == name), "{name} is its card's");
    }
    client.click(Role::Button, "Start it");
    eventually("it is answered", || requests(&user) == 0);
    unfold_until(&client, "Label \"Allowed · ");
}

#[test]
fn deny_answers_the_request() {
    let user = user();
    let client = with_a_request(&user);
    client.click(Role::Button, "No");
    eventually("it is answered", || requests(&user) == 0);
    unfold_until(&client, "Label \"Denied · ");
}

#[test]
fn a_question_is_answered() {
    let user = user();
    let id = session(&user, TITLE);
    send(&user, &id, "ask me");
    let client = on_session(&user, TITLE);
    client.until("the question", |c| {
        c.try_find(Role::Group, "Which cache?").is_some()
    });
    client.settle();
    client.click(Role::RadioButton, "Redis");
    client.click(Role::Button, "Answer");
    client.until("the answer is taken", |c| {
        c.try_find(Role::Group, "Which cache?").is_none()
    });
}

/// Opens each page and each tab of the settings, `seen` called on each once it is drawn.
fn through_the_pages(client: &Client, bot: String, seen: impl Fn(&Client)) {
    let drawn = || {
        client.settle();
        std::thread::sleep(Duration::from_millis(300));
        client.settle();
        seen(client);
    };
    for page in [
        Selection::Project("app".into()),
        Selection::Services,
        Selection::Bot(bot.clone()),
        Selection::BotSessions(bot),
        Selection::ProjectSettings("app".into()),
    ] {
        let shell = client.shell.clone();
        client.update(|window, cx| shell.update(cx, |s, cx| s.open(page, window, cx)));
        drawn();
    }
    for tab in 0..9 {
        let shell = client.shell.clone();
        client.update(|window, cx| {
            shell.update(cx, |s, cx| s.open_settings_tab(tab, window, cx));
        });
        drawn();
    }
}

#[test]
fn every_page_is_told_with_no_two_elements_of_one_id() {
    // GPUI panics in a debug build on two elements with a role and the same ids.
    let user = user();
    let id = session(&user, TITLE);
    send(&user, &id, "read the file");
    let bot = bot(&user);
    let client = on_session(&user, TITLE);
    through_the_pages(&client, bot, |_| {});
}

/// A bot whose look is a face, an option chosen in each family.
fn bot_with_a_face(user: &User) -> String {
    let face = json!({"head": "egg", "colour": "orange", "eyes": "half", "top": "cook",
        "mark": "whiskers", "hair": "curls", "outfit": "apron", "temper": "shy", "mouth": true});
    let made = user
        .call(
            "bot.create",
            json!({"name": "Grace", "look": {"face": face}}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

/// Opens the settings of the bot [`bot_with_a_face`] made.
fn open_its_settings(client: &Client, bot: &str) {
    client.until("its row", |c| c.try_find(Role::TreeItem, "Grace").is_some());
    let shell = client.shell.clone();
    client.update(|window, cx| shell.update(cx, |s, cx| s.open_bot_settings(bot, window, cx)));
    client.until("its settings", |c| {
        c.try_find(Role::Dialog, "Grace's settings").is_some()
    });
    client.settle();
}

#[test]
fn the_settings_of_a_bot_with_a_face_open_with_a_screen_reader_on() {
    let user = user();
    let bot = bot_with_a_face(&user);
    let client = Client::attached(&user);
    open_its_settings(&client, &bot);
    // The keyboard is on the dialog: no option of a face is said to have it.
    let dialog = (Role::Dialog, "Grace's settings".to_owned());
    assert_eq!(client.focused(), dialog);
    // In a group, it is on the option chosen there, and on no other group's.
    client.click(Role::Button, "Change its face");
    client.settle();
    for family in ["On the head", "Head", "Colour", "Eyes", "Face", "Temper"] {
        let families = client.find(Role::RadioGroup, "What to change of its face");
        let families = client.under(&families);
        let shown = families.iter().find(|one| one.name == family);
        client.ask(shown.expect("its family"), Asked::Click, None);
        client.settle();
        let group = client.find(Role::RadioGroup, family);
        let options = client.under(&group);
        let chosen = options
            .iter()
            .find(|option| option.node.is_selected() == Some(true))
            .unwrap_or_else(|| panic!("an option of {family} is chosen"));
        client.ask(&group, Asked::Focus, None);
        let told = (Role::RadioButton, chosen.name.clone());
        assert_eq!(client.focused(), told, "{family}");
    }
    let dialog = client.find(Role::Dialog, "Grace's settings");
    client.ask(&dialog, Asked::Focus, None);
    assert_eq!(client.focused().0, Role::Dialog);
}

#[test]
fn one_active_descendant_at_most_whatever_page_is_open() {
    // GPUI panics in a debug build on a second one, and counts those under what has the focus: it
    // is given to each element that holds others.
    let focus_each = |client: &Client| {
        let holders = [
            Role::Dialog,
            Role::RadioGroup,
            Role::ListBox,
            Role::ComboBox,
            Role::TabList,
            Role::Tree,
            Role::Group,
        ];
        for found in client.nodes() {
            if holders.contains(&found.node.role()) && found.node.supports_action(Asked::Focus) {
                client.send(&found, Asked::Focus, None);
            }
        }
    };
    let user = user();
    session(&user, TITLE);
    let bot = bot_with_a_face(&user);
    let client = on_session(&user, TITLE);
    focus_each(&client);

    let shell = client.shell.clone();
    let new_bot = client.update(|window, cx| {
        shell.update(cx, |s, cx| s.new_bot(window, cx));
        shell.read(cx).new_bot_dialog().clone()
    });
    client.update(|window, cx| new_bot.update(cx, |d, cx| d.make_a_face("", window, cx)));
    client.settle();
    client.find(Role::RadioGroup, "Head");
    focus_each(&client);
    client.update(|_, cx| new_bot.update(cx, |d, cx| d.close(cx)));
    client.settle();

    open_its_settings(&client, &bot);
    focus_each(&client);
    client.update(|_, cx| {
        let settings = shell.read(cx).bot_settings_dialog().clone();
        settings.update(cx, |d, cx| d.close(cx));
    });
    client.settle();

    through_the_pages(&client, bot, focus_each);
}

#[test]
fn what_an_open_dialog_covers_is_out_of_reach() {
    let user = user();
    session(&user, TITLE);
    let client = on_session(&user, TITLE);
    let search = client.find(Role::Button, "Search");
    let shell = client.shell.clone();
    client.update(|window, cx| {
        shell.update(cx, |s, cx| s.open(Selection::Settings, window, cx));
    });
    client.settle();
    let dialogs = |c: &Client| {
        let nodes = c.nodes();
        nodes
            .iter()
            .filter(|f| f.node.role() == Role::Dialog)
            .count()
    };
    assert_eq!(dialogs(&client), 1, "the settings");
    client.send(&search, Asked::Click, None);
    assert_eq!(dialogs(&client), 1, "the search stays closed");
}

#[test]
fn a_secret_typed_in_the_vault_is_never_told() {
    let user = user();
    let client = Client::attached(&user);
    let shell = client.shell.clone();
    let vault = client.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.open(Selection::Settings, window, cx);
            let page = s.main().read(cx).settings_page().unwrap().clone();
            page.read(cx).vault().clone()
        })
    });
    client.settle();
    client.click(Role::Tab, "Vault");
    client.until("the entries", |c| {
        c.try_find(Role::Button, "New entry").is_some()
    });
    client.click(Role::Button, "New entry");
    client.update(|window, cx| {
        let field = vault.read(cx).secret_field().expect("its form").clone();
        field.update(cx, |field, cx| field.set_value(SECRET, window, cx));
    });
    client.settle();
    for found in client.nodes() {
        let told = format!("{:?} {:?}", found.name, found.node);
        assert!(!told.contains(SECRET), "{told}");
    }
}

#[test]
fn the_window_draws_no_frame_at_rest_with_a_client_attached() {
    let user = user();
    session(&user, TITLE);
    let client = on_session(&user, TITLE);
    // What the daemon answers late comes, and is drawn.
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(100));
        client.pass(Duration::from_millis(200));
    }
    let before = client.drawn();
    client.pass(Duration::from_secs(10));
    let after = client.drawn();
    assert_eq!((after.0 - before.0, after.1 - before.1), (0, 0));
}

/// The cost of a client while a reply streams: the pull request gives the times.
#[test]
fn a_reply_that_streams_is_told_as_it_grows() {
    let user = user();
    let id = session(&user, TITLE);
    let client = on_session(&user, TITLE);
    let (frames, trees) = client.drawn();
    let (began, mut turns) = (Instant::now(), Vec::new());
    send(&user, &id, "stream a report");
    while !client.told().contains("Report done.") {
        assert!(began.elapsed() < Duration::from_secs(60), "it never ended");
        let turn = Instant::now();
        client.turn();
        turns.push(turn.elapsed());
        std::thread::sleep(Duration::from_millis(4));
    }
    let drawn = client.drawn();
    turns.sort();
    eprintln!(
        "measure: {} frames, {} trees of {} nodes at the end; a turn {:?} at the median, {:?} at most",
        drawn.0 - frames,
        drawn.1 - trees,
        client.nodes().len(),
        turns[turns.len() / 2],
        turns.last().unwrap(),
    );
    client.settle();
    let nodes = client.nodes();
    let told = nodes
        .iter()
        .filter(|f| f.node.role() == Role::Article)
        .map(|f| words(&client, f))
        .find(|words| words.contains("Report done."))
        .expect("the report");
    assert!(told.starts_with("Line 0 of the report."), "{told}");
}

/// Puts the tree of `agent` in Full: what it calls next is not asked.
fn full(user: &User, agent: &str) {
    user.call("agent.mode", json!({"agent": agent, "mode": "full"}))
        .unwrap();
}

#[test]
fn a_project_row_opens_its_page() {
    let user = user();
    session(&user, TITLE);
    let client = on_session(&user, TITLE);
    client.click(Role::TreeItem, "app");
    client.until("its page", |c| c.try_find(Role::Tab, "Work").is_some());
}

#[test]
fn an_agent_of_the_rail_opens_its_conversation() {
    let user = user();
    let id = session(&user, TITLE);
    full(&user, &id);
    send(&user, &id, "launch a helper");
    let client = on_session(&user, TITLE);
    client.until("the helper", |c| {
        c.try_find(Role::Button, "Helper").is_some()
    });
    client.settle();
    client.click(Role::Button, "Helper");
    client.until("its conversation", |c| {
        said_by(c, "Helper").contains(&"Helped.".to_owned())
    });
}

#[test]
fn a_run_of_the_rail_opens_its_output() {
    let user = user();
    let id = session(&user, TITLE);
    full(&user, &id);
    send(&user, &id, "serve the site");
    let client = on_session(&user, TITLE);
    let run = |c: &Client| {
        let nodes = c.nodes();
        nodes
            .into_iter()
            .rfind(|f| f.node.role() == Role::Button && f.name == "sleep 300")
    };
    client.until("the run", |c| run(c).is_some());
    client.settle();
    client.ask(&run(&client).unwrap(), Asked::Click, None);
    client.until("its drawer", |c| {
        c.try_find(Role::Button, "Close (Esc)").is_some()
    });
}

#[test]
fn a_task_of_a_bot_is_shown_from_its_card_and_folds() {
    let user = user();
    let bot = bot(&user);
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    eventually("the bot's answer", || is_idle(&user, &bot));
    let mcp = Mcp::initialize(&url, &authorization);
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Repair the login"}),
    );
    assert!(!added.error, "{}", added.text);
    let task: u64 = added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "project": "app", "title": "Login",
            "brief": "Repair it."}),
    );
    assert!(!launched.error, "{}", launched.text);
    let client = Client::attached(&user);
    client.until("its row", |c| c.try_find(Role::TreeItem, "Ada").is_some());
    client.click(Role::TreeItem, "Ada");
    let line = |c: &Client| {
        c.nodes()
            .into_iter()
            .find(|f| f.node.role() == Role::Button && f.name.starts_with("Repair the login · "))
    };
    // Its card in the conversation shows it in the rail, unfolded.
    let card = "Task Repair the login";
    client.until("its card", |c| c.try_find(Role::Button, card).is_some());
    client.settle();
    client.click(Role::Button, card);
    client.until("the task", |c| line(c).is_some());
    client.settle();
    for unfolded in [true, false, true] {
        let task = line(&client).unwrap();
        assert_eq!(task.node.is_expanded(), Some(unfolded));
        client.ask(&task, Asked::Click, None);
    }
    client.ask(&line(&client).unwrap(), Asked::Click, None);
    assert!(
        client.told().contains("Button \"Login · "),
        "{}",
        client.told()
    );
}

#[test]
fn a_message_of_another_session_is_read_whole_while_it_is_folded() {
    let user = user();
    let other = session(&user, OTHER);
    let id = session(&user, TITLE);
    full(&user, &other);
    send(&user, &other, &format!("tell the session {id}"));
    // The first message of a session to another is the user's to allow, in every mode.
    eventually("its leave is asked", || requests(&user) == 1);
    let asked = user.call("approval.list", json!({})).unwrap();
    let number = asked["requests"][0]["number"].as_u64().unwrap();
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let client = on_session(&user, TITLE);
    let from = format!("from {OTHER}");
    client.until("the message", |c| said_by(c, &from) == [RELAYED]);
    client.settle();
    client.click(Role::Button, "Unfold the message");
    client.find(Role::Button, "Fold the message");
    assert_eq!(said_by(&client, &from), [RELAYED], "told once");
}

#[test]
fn what_is_scrolled_out_of_sight_is_clicked_all_the_same() {
    let user = user();
    let id = session(&user, TITLE);
    send(&user, &id, "think at length");
    eventually("the turn", || is_idle(&user, &id));
    let client = on_session(&user, TITLE);
    client.until("the group's line", |c| group_line(c).is_some());
    client.click(Role::Button, &group_line(&client).unwrap().name);
    let toggle = |c: &Client| {
        let nodes = c.nodes();
        nodes
            .into_iter()
            .find(|f| f.node.role() == Role::Button && f.name.starts_with("Thought"))
    };
    client.until("the thought", |c| toggle(c).is_some());
    client.settle();
    client.ask(&toggle(&client).unwrap(), Asked::Click, None);
    // Taller than the page, it is read from its end: the line that folds it is far above.
    if client.try_find(Role::Button, "Back to the end").is_some() {
        client.click(Role::Button, "Back to the end");
        client.settle();
    }
    let above = toggle(&client).expect("the line of the thought in view");
    assert_eq!(above.node.is_expanded(), Some(true));
    let bounds = above.node.bounds().unwrap();
    assert!(bounds.y1 < 40., "it is above the conversation: {bounds:?}");
    client.ask(&above, Asked::Click, None);
    assert_eq!(
        toggle(&client).unwrap().node.is_expanded(),
        Some(false),
        "it folded"
    );
}

/// The cost of a very large reply: it is copied for the one node that tells it.
#[test]
fn a_huge_reply_is_told_by_one_node() {
    let user = user();
    let id = session(&user, TITLE);
    send(&user, &id, "a huge reply");
    eventually("the turn", || is_idle(&user, &id));
    let client = on_session(&user, TITLE);
    let whole = huge_reply();
    let holding = |c: &Client| {
        c.nodes()
            .iter()
            .filter(|f| {
                let told = [f.node.value(), f.node.label()];
                told.into_iter().flatten().any(|text| text.len() > 10_000)
            })
            .count()
    };
    client.until("the reply", |c| holding(c) > 0);
    client.settle();
    assert_eq!(holding(&client), 1);
    let told = client.nodes();
    let told = told.iter().find(|f| f.name.len() > 10_000).unwrap();
    assert_eq!(told.name.trim(), whole.trim());
    let mut turns = Vec::new();
    for _ in 0..40 {
        client.update(|window, _| window.refresh());
        let turn = Instant::now();
        client.turn();
        turns.push(turn.elapsed());
    }
    turns.sort();
    eprintln!(
        "measure: a frame with a reply of {} bytes told: {:?} at the median, {:?} at most",
        whole.len(),
        turns[turns.len() / 2],
        turns.last().unwrap(),
    );
}

#[test]
fn a_one_time_code_is_never_told_not_even_once_copied() {
    let user = User::with_fake_providers().with_sign_in_programs(&["gh"]);
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user.sign_in_script(
        "gh",
        json!({"signed_in": false,
               "sign_in": {"address": "https://github.com/login/device", "code": CODE}}),
    );
    let client = Client::attached(&user);
    let shell = client.shell.clone();
    client.update(|window, cx| {
        shell.update(cx, |s, cx| s.open_settings_tab(0, window, cx));
    });
    client.until("the offer to sign in", |c| {
        c.try_find(Role::Button, "Sign in").is_some()
    });
    client.click(Role::Button, "Sign in");
    // The settings under the dialog have a Copy of their own.
    let copy = |c: &Client| {
        let dialog = c.try_find(Role::Dialog, "Sign GitHub CLI in")?;
        c.under(&dialog).into_iter().find(|f| f.name == "Copy")
    };
    client.until("the code's button", |c| copy(c).is_some());
    client.settle();
    client.ask(&copy(&client).unwrap(), Asked::Click, None);
    assert!(client.told().contains("Copied"), "{}", client.told());
    for found in client.nodes() {
        let told = format!("{:?} {:?}", found.name, found.node);
        assert!(!told.contains(CODE), "{told}");
    }
}

#[test]
fn a_repository_that_bears_the_project_s_name_is_told_beside_the_folder_s() {
    let user = user();
    let nested = user.path("work/app/app");
    user.git_init(&nested);
    std::fs::write(nested.join("README.md"), "nested\n").unwrap();
    user.git(&nested, &["add", "."]);
    user.git(&nested, &["commit", "--quiet", "-m", "start"]);
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    user.write_project_file(
        "app",
        &format!("{file}\n[[repositories]]\npath = \"app\"\n"),
    );
    session(&user, TITLE);
    let client = on_session(&user, TITLE);
    let told = |c: &Client| {
        let nodes = c.nodes();
        nodes
            .iter()
            .filter(|f| f.node.role() == Role::Group && f.name == "Repository app")
            .count()
    };
    client.until("both repositories", |c| told(c) == 2);
    client.settle();
    let shell = client.shell.clone();
    let settings = Selection::ProjectSettings("app".into());
    client.update(|window, cx| shell.update(cx, |s, cx| s.open(settings, window, cx)));
    client.settle();
    std::thread::sleep(Duration::from_millis(300));
    client.settle();
}
