//! The scenarios of images sent with a message (#120), against the fake agent
//! (`crates/flottille-fake-agent`) and the fake Claude, with throwaway repositories and temporary
//! XDG folders. No real agent ever runs here.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// A PNG's signature and a little more: the daemon keeps the bytes, it does not decode them.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot a real picture";

fn base64_of(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// An agent in `app`, idle once its first turn ended.
fn idle_agent(user: &User) -> String {
    let answer = user
        .call("agent.start", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || {
        show(user, &id)["agent"]["state"] == "idle"
    });
    id
}

fn show(user: &User, agent: &str) -> Value {
    user.call("agent.show", json!({"agent": agent})).unwrap()
}

fn image(mime: &str, bytes: &[u8]) -> Value {
    json!({"mime": mime, "data": base64_of(bytes)})
}

#[test]
fn a_pasted_image_goes_to_the_agent_as_an_image_block_beside_the_text() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);
    let id = idle_agent(&user);

    user.call(
        "agent.send",
        json!({"agent": id, "message": "what is this?", "images": [image("image/png", PNG)]}),
    )
    .unwrap();
    eventually("the second turn ends", || {
        user.received_requests("session/prompt").len() == 2
    });

    let prompt = &user.received_requests("session/prompt")[1]["params"]["prompt"];
    assert_eq!(prompt[0]["type"], "text");
    assert!(
        prompt[0]["text"]
            .as_str()
            .unwrap()
            .contains("what is this?"),
        "{prompt}"
    );
    assert_eq!(prompt[1]["type"], "image");
    assert_eq!(prompt[1]["mimeType"], "image/png");
    assert_eq!(prompt[1]["data"], base64_of(PNG));
    assert_eq!(prompt.as_array().unwrap().len(), 2);
}

#[test]
fn the_image_is_kept_in_the_data_folder_and_named_by_the_turn_s_event() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);
    let id = idle_agent(&user);

    user.call(
        "agent.send",
        json!({"agent": id, "message": "look", "images": [image("image/png", PNG)]}),
    )
    .unwrap();
    eventually("the second turn started", || {
        show(&user, &id)["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["name"] == "agent.prompted")
            .count()
            == 2
    });

    let prompted: Vec<Value> = show(&user, &id)["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["name"] == "agent.prompted")
        .cloned()
        .collect();
    assert!(
        prompted[0]["data"].get("images").is_none(),
        "a message with no image names none"
    );
    let names = prompted[1]["data"]["images"].as_array().unwrap();
    assert_eq!(names.len(), 1);
    let name = names[0].as_str().unwrap();
    assert!(name.ends_with(".png"), "{name}");
    // In Flottille's data folder, under the agent's own folder, never in the project.
    let stored = user.path(&format!("data/flottille/images/{id}/{name}"));
    assert_eq!(std::fs::read(&stored).unwrap(), PNG);
    assert!(!user.path("work/app").join(name).exists());

    // The window asks for it again after a restart: by the name the event gave.
    let again = user
        .call("agent.image", json!({"agent": id, "name": name}))
        .unwrap();
    assert_eq!(again["mime"], "image/png");
    assert_eq!(again["data"], base64_of(PNG));
    let missing = user
        .call("agent.image", json!({"agent": id, "name": "../../x.png"}))
        .unwrap_err();
    assert_eq!(missing.0, "not-found", "{missing:?}");
}

#[test]
fn an_image_is_refused_with_a_sentence_for_an_agent_that_takes_none() {
    let user = User::with_fake_agent();
    // The fake agent says `image: false` unless its script says otherwise.
    project(&user);
    let id = idle_agent(&user);
    assert_eq!(show(&user, &id)["agent"]["images"], false);

    let refused = user
        .call(
            "agent.send",
            json!({"agent": id, "message": "look", "images": [image("image/png", PNG)]}),
        )
        .unwrap_err();

    assert_eq!(refused.0, "refused");
    assert!(refused.1.contains("takes no images"), "{}", refused.1);
    assert!(
        !user.path(&format!("data/flottille/images/{id}")).exists(),
        "nothing was stored"
    );
}

#[test]
fn an_image_that_is_not_one_the_daemon_takes_is_refused() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);
    let id = idle_agent(&user);
    assert_eq!(show(&user, &id)["agent"]["images"], true);
    let send = |images: Value, message: &str| {
        user.call(
            "agent.send",
            json!({"agent": id, "message": message, "images": images}),
        )
        .unwrap_err()
    };

    let kind = send(json!([image("application/pdf", PNG)]), "x");
    assert!(kind.1.contains("application/pdf"), "{}", kind.1);
    let text = send(json!([{"mime": "image/png", "data": "***"}]), "x");
    assert!(text.1.contains("base64"), "{}", text.1);
    let empty = send(json!([image("image/png", b"")]), "x");
    assert!(empty.1.contains("empty or over"), "{}", empty.1);
    let many = send(json!(vec![image("image/png", PNG); 21]), "x");
    assert!(many.1.contains("20 images at most"), "{}", many.1);
    let nothing = send(json!([]), " ");
    assert!(nothing.1.contains("empty"), "{}", nothing.1);
}

#[test]
fn an_image_sent_with_a_start_goes_with_the_first_prompt() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);

    let started = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "what is this?", "images": [image("image/png", PNG)]}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || {
        show(&user, &id)["agent"]["state"] == "idle"
    });

    let prompt = &user.received_requests("session/prompt")[0]["params"]["prompt"];
    assert!(
        prompt[0]["text"]
            .as_str()
            .unwrap()
            .contains("what is this?"),
        "{prompt}"
    );
    assert_eq!(prompt[1]["type"], "image");
    assert_eq!(prompt[1]["data"], base64_of(PNG));
    assert_eq!(prompt.as_array().unwrap().len(), 2);
}

#[test]
fn a_start_with_an_image_the_daemon_refuses_starts_no_agent() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);
    let start = |images: Value| {
        user.call(
            "agent.start",
            json!({"project": "app", "message": "x", "images": images}),
        )
        .unwrap_err()
    };

    let kind = start(json!([image("application/pdf", PNG)]));
    assert!(kind.1.contains("application/pdf"), "{}", kind.1);
    let many = start(json!(vec![image("image/png", PNG); 21]));
    assert!(many.1.contains("20 images at most"), "{}", many.1);
    let agents = user.call("agent.list", json!({})).unwrap();
    assert_eq!(
        agents["agents"].as_array().map(Vec::len),
        Some(0),
        "{agents}"
    );
    assert!(user.received_requests("session/prompt").is_empty());
}

#[test]
fn a_start_with_a_picture_and_no_text_is_a_first_message() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);

    let started = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "", "images": [image("image/png", PNG)]}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || {
        show(&user, &id)["agent"]["state"] == "idle"
    });

    let prompt = &user.received_requests("session/prompt")[0]["params"]["prompt"];
    assert_eq!(prompt[1]["type"], "image");
    assert_eq!(prompt[1]["data"], base64_of(PNG));
    // Neither text nor picture is still no message.
    let nothing = user
        .call("agent.start", json!({"project": "app", "message": " "}))
        .unwrap_err();
    assert!(nothing.1.contains("empty"), "{}", nothing.1);
}

#[test]
fn a_start_for_a_provider_that_takes_no_images_is_refused_and_starts_no_agent() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": false}));
    project(&user);
    let first = idle_agent(&user);
    let provider = show(&user, &first)["agent"]["provider"]
        .as_str()
        .unwrap()
        .to_owned();

    // The provider says so in its list, for the window's composer to say it before a start.
    let listed = user.call("provider.list", json!({})).unwrap();
    let entry = listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == provider.as_str())
        .unwrap();
    assert_eq!(entry["images"], false, "{entry}");

    let refused = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "look", "images": [image("image/png", PNG)]}),
        )
        .unwrap_err();
    assert!(refused.1.contains("takes no images"), "{}", refused.1);
    let agents = user.call("agent.list", json!({})).unwrap();
    assert_eq!(
        agents["agents"].as_array().map(Vec::len),
        Some(1),
        "{agents}"
    );
}

#[test]
fn a_start_whose_pictures_cannot_be_stored_leaves_no_agent_to_start_again() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);
    // The folder of pictures cannot be made: a file stands in its place.
    std::fs::create_dir_all(user.path("data/flottille")).unwrap();
    std::fs::write(user.path("data/flottille/images"), "in the way").unwrap();

    let failed = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "look", "images": [image("image/png", PNG)]}),
        )
        .unwrap_err();
    assert_eq!(failed.0, "unavailable", "{failed:?}");
    let agents = user.call("agent.list", json!({})).unwrap();
    assert_eq!(
        agents["agents"].as_array().map(Vec::len),
        Some(0),
        "{agents}"
    );
}

#[test]
fn the_pictures_of_a_first_message_are_given_again_to_the_session_that_replaces_it() {
    let user = User::with_fake_agent();
    // Its session is lost with its process: a new one replaces it.
    user.fake_script(
        json!({"images": true, "load_error": "the session is lost", "turns": [
        {"when": "die", "do": [{"say": "Bye"}, {"die": 3}]}]}),
    );
    project(&user);

    let started = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "die now", "images": [image("image/png", PNG)]}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the agent failed after its replacements", || {
        show(&user, &id)["agent"]["state"] == "failed"
    });

    let prompts = user.received_requests("session/prompt");
    assert!(prompts.len() >= 2, "{} prompts", prompts.len());
    for prompt in &prompts {
        let blocks = prompt["params"]["prompt"].as_array().unwrap();
        assert!(
            blocks.iter().any(|b| b["type"] == "image"),
            "a prompt without the picture: {prompt}"
        );
    }
}

/// The data of the `agent.prompted` events of the agent, oldest first.
fn prompted(user: &User, id: &str) -> Vec<Value> {
    show(user, id)["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["name"] == "agent.prompted")
        .map(|e| e["data"].clone())
        .collect()
}

#[test]
fn the_turn_s_event_says_which_message_each_image_came_with() {
    let user = User::with_fake_agent();
    let id = busy_agent(&user, 2000);
    for (message, images) in [
        ("first", json!([])),
        ("look", json!([image("image/png", PNG)])),
    ] {
        user.call(
            "agent.send",
            json!({"agent": id, "message": message, "images": images}),
        )
        .unwrap();
    }
    eventually("both are read", || prompted(&user, &id).len() == 2);

    let read = &prompted(&user, &id)[1];
    let name = &read["images"][0];
    assert!(name.is_string(), "{read}");
    assert_eq!(read["delivery_images"], json!([[], [name]]), "{read}");
}

#[test]
fn a_turn_taken_up_again_names_no_image_of_the_turn_that_was_cut() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true, "turns": [
        {"when": "your last turn was cut", "do": [{"say": "Back"}]},
        {"when": "die", "do": [{"die": 3}]}]}));
    project(&user);
    let id = idle_agent(&user);
    user.call(
        "agent.send",
        json!({"agent": id, "message": "die now", "images": [image("image/png", PNG)]}),
    )
    .unwrap();
    eventually("the cut turn is taken up", || {
        prompted(&user, &id).len() == 3
    });

    // The agent is given the image again; the conversation shows it already.
    let given = &user.received_requests("session/prompt")[2]["params"]["prompt"];
    let given = given.as_array().unwrap();
    assert!(given.iter().any(|b| b["type"] == "image"), "{given:?}");
    let events = prompted(&user, &id);
    assert_eq!(events[1]["images"].as_array().unwrap().len(), 1);
    assert!(events[2].get("images").is_none(), "{}", events[2]);
}

#[test]
fn an_image_alone_is_a_message() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);
    let id = idle_agent(&user);

    user.call(
        "agent.send",
        json!({"agent": id, "message": "", "images": [image("image/png", PNG)]}),
    )
    .unwrap();

    eventually("the second turn is played", || {
        user.received_requests("session/prompt").len() == 2
    });
}

#[test]
fn the_claude_bridge_hands_an_image_to_claude_in_the_same_user_message() {
    let user = User::with_fake_claude();
    project(&user);
    let id = idle_agent(&user);
    assert_eq!(show(&user, &id)["agent"]["images"], true);

    user.call(
        "agent.send",
        json!({"agent": id, "message": "what is this?", "images": [image("image/png", PNG)]}),
    )
    .unwrap();

    eventually("claude got the second message", || {
        user.claude_received()
            .iter()
            .filter(|m| m["received"]["type"] == "user")
            .count()
            == 2
    });
    let sent: Vec<Value> = user
        .claude_received()
        .into_iter()
        .filter(|m| m["received"]["type"] == "user")
        .collect();
    let content = &sent[1]["received"]["message"]["content"];
    assert_eq!(content[0]["type"], "text");
    assert_eq!(content[1]["type"], "image");
    assert_eq!(content[1]["source"]["type"], "base64");
    assert_eq!(content[1]["source"]["media_type"], "image/png");
    assert_eq!(content[1]["source"]["data"], base64_of(PNG));
}

/// A picture of that many bytes (a PNG's signature, then zeros).
fn picture(len: usize) -> Value {
    let mut bytes = PNG.to_vec();
    bytes.resize(len, 0);
    image("image/png", &bytes)
}

/// An agent in `app` whose first turn lasts `ms`, still working when this returns.
fn busy_agent(user: &User, ms: u64) -> String {
    user.fake_script(json!({
        "images": true,
        "turns": [{"when": "hello", "do": [{"wait": ms}]}]
    }));
    project(user);
    let answer = user
        .call("agent.start", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn runs", || {
        show(user, &id)["agent"]["state"] == "working"
    });
    id
}

/// The image blocks of each prompt the fake agent got, oldest first.
fn images_per_prompt(user: &User) -> Vec<usize> {
    user.received_requests("session/prompt")
        .iter()
        .map(|request| {
            request["params"]["prompt"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|block| block["type"] == "image")
                .count()
        })
        .collect()
}

#[test]
fn an_image_queued_before_the_first_start_of_an_agent_without_images_is_not_sent() {
    let user = User::with_fake_agent();
    // `initialize` answers late: the daemon does not yet know that the agent takes no images, so
    // it accepts the message.
    user.fake_script(json!({"init_wait": 1500}));
    project(&user);
    let answer = user
        .call("agent.start", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    assert!(show(&user, &id)["agent"]["images"].is_null());
    user.call(
        "agent.send",
        json!({"agent": id, "message": "look at this",
            "images": [image("image/png", PNG), image("image/png", PNG)]}),
    )
    .unwrap();

    let sentence = "[2 images not sent: this agent takes no images]";
    eventually("the message reaches the agent", || {
        user.received_requests("session/prompt")
            .iter()
            .any(|request| {
                request["params"]["prompt"]
                    .to_string()
                    .contains("look at this")
            })
    });
    let request = user
        .received_requests("session/prompt")
        .into_iter()
        .find(|request| {
            request["params"]["prompt"]
                .to_string()
                .contains("look at this")
        })
        .unwrap();
    let blocks = request["params"]["prompt"].as_array().unwrap();
    assert_eq!(blocks.len(), 1, "no image block: {blocks:?}");
    assert_eq!(blocks[0]["type"], "text");
    let text = blocks[0]["text"].as_str().unwrap();
    assert!(
        text.contains("look at this") && text.contains(sentence),
        "{text}"
    );

    // The event carries the sentence, for the window, and names no image.
    eventually("the turn is recorded", || {
        show(&user, &id)["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| {
                e["name"] == "agent.prompted" && e["data"]["text"].to_string().contains(sentence)
            })
    });
    let events = show(&user, &id)["events"].clone();
    let prompted = events
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "agent.prompted" && e["data"]["text"].to_string().contains(sentence))
        .unwrap();
    assert!(prompted["data"].get("images").is_none(), "{prompted}");
}

#[test]
fn a_prompt_carries_twenty_images_at_most_and_the_rest_waits_for_the_next_turn() {
    let user = User::with_fake_agent();
    let id = busy_agent(&user, 4000);
    let eight = || json!(vec![image("image/png", PNG); 8]);
    for message in ["first", "second", "third"] {
        user.call(
            "agent.send",
            json!({"agent": id, "message": message, "images": eight()}),
        )
        .unwrap();
    }

    eventually("the three messages are played", || {
        user.received_requests("session/prompt").len() == 3
    });

    // `hello`, then sixteen images of two messages (a third would make 24), then the eight left.
    assert_eq!(images_per_prompt(&user), vec![0, 16, 8]);
}

#[test]
fn a_prompt_carries_ten_mib_of_images_at_most_and_the_rest_waits_for_the_next_turn() {
    let user = User::with_fake_agent();
    let id = busy_agent(&user, 6000);
    let five_mib = 5 * 1024 * 1024;
    for (message, len) in [("first", five_mib), ("second", five_mib), ("third", 1024)] {
        user.call(
            "agent.send",
            json!({"agent": id, "message": message, "images": [picture(len)]}),
        )
        .unwrap();
    }

    eventually("the three messages are played", || {
        user.received_requests("session/prompt").len() == 3
    });

    // Three pictures are under the count, but 10 MiB and one more byte are over the bytes.
    assert_eq!(images_per_prompt(&user), vec![0, 2, 1]);
}

#[test]
fn an_image_that_is_gone_when_the_turn_starts_leaves_a_placeholder() {
    let user = User::with_fake_agent();
    let id = busy_agent(&user, 4000);
    user.call(
        "agent.send",
        json!({"agent": id, "message": "look", "images": [image("image/png", PNG)]}),
    )
    .unwrap();
    let folder = user.path(&format!("data/flottille/images/{id}"));
    let name = std::fs::read_dir(&folder)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name()
        .to_string_lossy()
        .into_owned();
    std::fs::remove_file(folder.join(&name)).unwrap();

    eventually("the message is played", || {
        user.received_requests("session/prompt").len() == 2
    });

    let prompt = &user.received_requests("session/prompt")[1]["params"]["prompt"];
    assert_eq!(prompt.as_array().unwrap().len(), 1, "{prompt}");
    let text = prompt[0]["text"].as_str().unwrap();
    assert!(
        text.contains(&format!("[image {name} is missing]")),
        "{text}"
    );
}

#[test]
fn the_images_of_an_agent_go_with_it_when_it_ends_for_good() {
    let user = User::with_fake_agent();
    // No session to resume: stopping it forgets it at once.
    user.fake_script(json!({"images": true, "load": false, "resume": false}));
    project(&user);
    let id = idle_agent(&user);
    user.call(
        "agent.send",
        json!({"agent": id, "message": "look", "images": [image("image/png", PNG)]}),
    )
    .unwrap();
    eventually("the second turn ends", || {
        user.received_requests("session/prompt").len() == 2
    });
    let folder = user.path(&format!("data/flottille/images/{id}"));
    assert!(folder.exists());

    user.call("agent.stop", json!({"agent": id})).unwrap();

    eventually("its images are gone", || !folder.exists());
}

#[test]
fn a_request_far_over_the_size_is_refused_before_it_is_decoded() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);
    let id = idle_agent(&user);

    // Not base64 at all: decoding it first would say so; the size is judged first.
    let huge = "*".repeat(5 * 1024 * 1024 * 4 / 3 + 5);
    let refused = user
        .call(
            "agent.send",
            json!({"agent": id, "message": "x", "images": [{"mime": "image/png", "data": huge}]}),
        )
        .unwrap_err();

    assert!(refused.1.contains("over 5 MiB"), "{}", refused.1);
}

#[test]
fn a_message_carries_up_to_n_images() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);
    let id = idle_agent(&user);

    // The cap itself is taken, one more is refused with the number said.
    user.call(
        "agent.send",
        json!({"agent": id, "message": "look", "images": vec![image("image/png", PNG); 20]}),
    )
    .unwrap();
    let refused = user
        .call(
            "agent.send",
            json!({"agent": id, "message": "look", "images": vec![image("image/png", PNG); 21]}),
        )
        .unwrap_err();
    assert!(refused.1.contains("20 images at most"), "{}", refused.1);
    eventually("the twenty reach the agent", || {
        images_per_prompt(&user) == vec![0, 20]
    });
}

/// A PNG of `width` x `height` pixels, a gradient so that it is a real picture.
fn png_of(width: u32, height: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x / 12) as u8, (y / 12) as u8, ((x + y) / 24) as u8])
    })
    .write_to(&mut out, image::ImageFormat::Png)
    .unwrap();
    out.into_inner()
}

fn dimensions_of(bytes: &[u8]) -> (u32, u32) {
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .unwrap()
        .into_dimensions()
        .unwrap()
}

#[test]
fn a_big_image_is_scaled_down_before_it_is_stored() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);
    let id = idle_agent(&user);
    let (big, small) = (png_of(3000, 1500), png_of(800, 600));

    user.call(
        "agent.send",
        json!({"agent": id, "message": "look", "images": [image("image/png", &big), image("image/png", &small)]}),
    )
    .unwrap();
    eventually("the second turn started", || {
        show(&user, &id)["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["name"] == "agent.prompted")
            .count()
            == 2
    });

    let prompted = show(&user, &id)["events"]
        .as_array()
        .unwrap()
        .iter()
        .rfind(|e| e["name"] == "agent.prompted")
        .cloned()
        .unwrap();
    let names: Vec<&str> = prompted["data"]["images"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    let stored = |name: &str| {
        std::fs::read(user.path(&format!("data/flottille/images/{id}/{name}"))).unwrap()
    };
    let (first, second) = (stored(names[0]), stored(names[1]));
    assert!(names[0].ends_with(".png"), "it stays a PNG: {}", names[0]);
    assert_eq!(
        dimensions_of(&first),
        (2000, 1000),
        "long side 2000, same proportions"
    );
    assert!(first.len() < big.len());
    assert_eq!(second, small, "one that fits is stored as it came");
}

/// #773: a message that speaks of several pictures is read by the agent with each one where the
/// user put it, and the conversation keeps that order.
#[test]
fn the_prompt_interleaves_text_markers_and_pictures_in_their_order() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);
    let id = idle_agent(&user);
    let (first, second) = (
        [PNG, b"one"].concat().to_vec(),
        [PNG, b"two"].concat().to_vec(),
    );

    user.call(
        "agent.send",
        json!({"agent": id,
            "message": "this one [Image 1: a.png] is fine, but in [Image 2: b.png] the text overflows",
            "images": [image("image/png", &first), image("image/png", &second)]}),
    )
    .unwrap();
    eventually("the second turn ends", || {
        user.received_requests("session/prompt").len() == 2
    });

    let prompt = user.received_requests("session/prompt")[1]["params"]["prompt"].clone();
    let kinds: Vec<&str> = prompt
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["text", "image", "text", "image", "text"],
        "{prompt}"
    );
    assert!(
        prompt[0]["text"]
            .as_str()
            .unwrap()
            .ends_with("this one [Image 1: a.png]"),
        "{prompt}"
    );
    assert_eq!(prompt[1]["data"], base64_of(&first));
    assert_eq!(prompt[2]["text"], " is fine, but in [Image 2: b.png]");
    assert_eq!(prompt[3]["data"], base64_of(&second));
    assert_eq!(prompt[4]["text"], " the text overflows");

    // The turn's event keeps the text with its markers and the pictures in their order.
    let prompted = show(&user, &id)["events"]
        .as_array()
        .unwrap()
        .iter()
        .rfind(|e| e["name"] == "agent.prompted")
        .cloned()
        .unwrap();
    let text = prompted["data"]["text"].as_str().unwrap();
    assert!(
        text.contains("this one [Image 1: a.png] is fine, but in [Image 2: b.png] the text"),
        "{text}"
    );
    let names = prompted["data"]["images"].as_array().unwrap();
    assert_eq!(names.len(), 2);
    let read = |name: &Value| {
        user.call("agent.image", json!({"agent": id, "name": name}))
            .unwrap()["data"]
            .clone()
    };
    assert_eq!(read(&names[0]), base64_of(&first));
    assert_eq!(read(&names[1]), base64_of(&second));
}

/// #773: a picture sent without a marker (a client that does not place it) goes after the text,
/// with its marker.
#[test]
fn a_picture_without_its_marker_goes_after_the_text_with_one() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);
    let id = idle_agent(&user);

    user.call(
        "agent.send",
        json!({"agent": id, "message": "what is this?", "images": [image("image/png", PNG)]}),
    )
    .unwrap();
    eventually("the second turn ends", || {
        user.received_requests("session/prompt").len() == 2
    });

    let prompt = &user.received_requests("session/prompt")[1]["params"]["prompt"];
    let text = prompt[0]["text"].as_str().unwrap();
    assert!(text.contains("what is this?\n\n[Image 1: "), "{text}");
    assert!(text.ends_with(".png]"), "{text}");
    assert_eq!(prompt[1]["type"], "image");
}

/// #773: a picture's chip pasted twice in a message makes two markers of one number: the picture
/// goes at the first, and the next picture at its own marker, not at the copy.
#[test]
fn the_daemon_places_each_picture_at_the_first_marker_of_its_number() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    project(&user);
    let id = idle_agent(&user);
    let (first, second) = (
        [PNG, b"one"].concat().to_vec(),
        [PNG, b"two"].concat().to_vec(),
    );

    user.call(
        "agent.send",
        json!({"agent": id,
            "message": "here [Image 1: a.png] and again [Image 1: a.png] then [Image 2: b.png] end",
            "images": [image("image/png", &first), image("image/png", &second)]}),
    )
    .unwrap();
    eventually("the second turn ends", || {
        user.received_requests("session/prompt").len() == 2
    });

    let prompt = user.received_requests("session/prompt")[1]["params"]["prompt"].clone();
    let kinds: Vec<&str> = prompt
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["text", "image", "text", "image", "text"],
        "{prompt}"
    );
    assert!(
        prompt[0]["text"]
            .as_str()
            .unwrap()
            .ends_with("here [Image 1: a.png]"),
        "{prompt}"
    );
    assert_eq!(prompt[1]["data"], base64_of(&first));
    assert_eq!(
        prompt[2]["text"],
        " and again [Image 1: a.png] then [Image 2: b.png]"
    );
    assert_eq!(prompt[3]["data"], base64_of(&second));
    assert_eq!(prompt[4]["text"], " end");
}
