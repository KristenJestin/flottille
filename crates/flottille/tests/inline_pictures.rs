//! The pictures an agent writes in its message as `![alt](path)` (`docs/tools.md`, "A picture in
//! the message"): once the message ends, the daemon checks each path as `show_link` checks one and
//! says it in an `agent.picture_shown` event, the file's place and never its bytes, or why it is
//! not shown; every window then reads the picture with `agent.file`. The agent is a fake ACP
//! agent, in a throwaway repository and temporary XDG folders.

use crate::common;

use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt as _;
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// A picture, 1 pixel by 1.
const PNG: [u8; 70] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64, 0x60, 0xf8, 0x5f,
    0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// A PNG of `width` by `height` pixels.
fn png_of(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(width, height)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The project `app` in a throwaway repository, with a session whose agent says `said` when told
/// `SAY`: the agent's id, once that turn ended.
fn saying(said: &str, prepare: impl FnOnce(&std::path::Path)) -> (User, String) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "lead", "do": [{"say": "On it."}]},
        {"when": "SAY", "do": [{"say": said}]}
    ]}));
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    prepare(&folder);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let agent = user
        .call("agent.run", json!({"project": "app", "message": "lead"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    idle(&user, &agent);
    user.call("agent.send", json!({"agent": agent, "message": "SAY"}))
        .unwrap();
    eventually("the message is said", || {
        events(&user, &agent)
            .iter()
            .filter(|event| event["name"] == "agent.turn_ended")
            .count()
            >= 2
            && state(&user, &agent) == "idle"
    });
    (user, agent)
}

fn state(user: &User, agent: &str) -> String {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn idle(user: &User, agent: &str) {
    eventually("the turn's end", || state(user, agent) == "idle");
}

fn events(user: &User, agent: &str) -> Vec<Value> {
    user.call("agent.show", json!({"agent": agent})).unwrap()["events"]
        .as_array()
        .unwrap()
        .clone()
}

/// The pictures the daemon said for the agent's messages, in order.
fn pictures(user: &User, agent: &str) -> Vec<Value> {
    events(user, agent)
        .into_iter()
        .filter(|event| event["name"] == "agent.picture_shown")
        .collect()
}

#[test]
fn a_picture_of_the_place_written_in_the_message_is_shown_inline() {
    let (user, agent) = saying(
        "Here it is:\n\n![The login page](shots/login.png)\n",
        |folder| {
            std::fs::create_dir_all(folder.join("shots")).unwrap();
            std::fs::write(folder.join("shots/login.png"), PNG).unwrap();
        },
    );
    let real = std::fs::canonicalize(user.path("work/app/shots/login.png")).unwrap();

    let shown = pictures(&user, &agent);
    assert_eq!(shown.len(), 1, "{shown:?}");
    let data = &shown[0]["data"];
    assert_eq!(data["agent"], agent);
    assert_eq!(data["src"], "shots/login.png");
    assert_eq!(data["alt"], "The login page");
    assert_eq!(data["kind"], "file");
    assert_eq!(data["target"], real.to_str().unwrap());
    assert_eq!(data["shown"], "shots/login.png");
    assert_eq!(data["size"], PNG.len());
    assert_eq!(
        (data["width"].clone(), data["height"].clone()),
        (json!(1), json!(1))
    );
    assert!(data["refused"].is_null(), "{data}");
    assert!(
        !data.to_string().contains("iVBOR"),
        "the event names the file, never its bytes: {data}"
    );
    // It is said before the turn's end, after the message it is in.
    let all = events(&user, &agent);
    let at = all
        .iter()
        .position(|e| e["name"] == "agent.picture_shown")
        .unwrap();
    let message = all
        .iter()
        .rposition(|e| e["name"] == "agent.message")
        .unwrap();
    let ended = all
        .iter()
        .rposition(|e| e["name"] == "agent.turn_ended")
        .unwrap();
    assert!(message < at && at < ended, "{all:?}");
    assert_eq!(data["sources"], json!(["shots/login.png"]));

    // Every window reads it with `agent.file`, named by the event, as a file `show_link` showed.
    let served = user
        .call(
            "agent.file",
            json!({"agent": agent, "shown": shown[0]["seq"]}),
        )
        .unwrap();
    assert_eq!(served["mime"], "image/png");
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(served["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(bytes, PNG);
}

#[test]
fn a_path_outside_the_place_a_link_an_executable_or_a_too_large_file_is_refused_with_the_reason() {
    let said = "![a](../outside.png)\n\n![b](away.png)\n\n![c](run.png)\n\n![d](huge.png)\n\n\
                ![e](wide.png)\n\n![f](notes.md)\n\n![g](missing.png)\n";
    let (user, agent) = saying(said, |folder| {
        let outside = folder.parent().unwrap().join("outside.png");
        std::fs::write(&outside, PNG).unwrap();
        std::os::unix::fs::symlink(&outside, folder.join("away.png")).unwrap();
        std::fs::write(folder.join("run.png"), PNG).unwrap();
        std::fs::set_permissions(
            folder.join("run.png"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        let huge = std::fs::File::create(folder.join("huge.png")).unwrap();
        huge.set_len(21 * 1024 * 1024).unwrap();
        std::fs::write(folder.join("wide.png"), png_of(2001, 1)).unwrap();
        std::fs::write(folder.join("notes.md"), "# notes\n").unwrap();
    });

    let shown = pictures(&user, &agent);
    let why: Vec<(String, String)> = shown
        .iter()
        .map(|event| {
            let data = &event["data"];
            assert!(data["target"].is_null(), "nothing is served: {data}");
            (
                data["src"].as_str().unwrap().to_owned(),
                data["refused"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let reason = |src: &str| {
        why.iter()
            .find(|(s, _)| s == src)
            .unwrap_or_else(|| panic!("no event for {src}: {why:?}"))
            .1
            .clone()
    };
    assert!(reason("../outside.png").contains("not inside"), "{why:?}");
    assert!(reason("away.png").contains("not inside"), "{why:?}");
    assert!(reason("run.png").contains("executable"), "{why:?}");
    assert!(reason("huge.png").contains("20 MiB"), "{why:?}");
    assert!(reason("wide.png").contains("2001 by 1"), "{why:?}");
    assert!(reason("notes.md").contains("no picture"), "{why:?}");
    assert!(reason("missing.png").contains("not a file"), "{why:?}");
    assert_eq!(shown.len(), 7, "{why:?}");
}

#[test]
fn an_address_is_never_fetched() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let said = format!(
        "![a](http://127.0.0.1:{port}/shot.png)\n\n![b](https://example.org/shot.png)\n\n\
         ![c](file:///etc/hostname)\n\n![d](data:image/png;base64,iVBORw0KGgo=)\n\n\
         ![e](//127.0.0.1:{port}/shot.png)\n"
    );
    let (user, agent) = saying(&said, |_| {});

    let shown = pictures(&user, &agent);
    assert_eq!(shown.len(), 5, "{shown:?}");
    for event in &shown {
        let data = &event["data"];
        assert!(data["target"].is_null(), "{data}");
        assert!(
            data["refused"]
                .as_str()
                .is_some_and(|why| why.contains("never fetched")),
            "{data}"
        );
    }
    assert!(
        listener.accept().is_err(),
        "nothing asked the address for the picture"
    );
    // And `agent.file` serves none of them.
    for event in &shown {
        assert!(
            user.call("agent.file", json!({"agent": agent, "shown": event["seq"]}))
                .is_err()
        );
    }
}

#[test]
fn many_spellings_of_one_picture_give_one_event() {
    let said = "![a](shot.png)\n\n![b](./shot.png)\n\n![c](pics/../shot.png)\n\n![d](other.png)\n";
    let (user, agent) = saying(said, |folder| {
        std::fs::write(folder.join("shot.png"), PNG).unwrap();
        std::fs::write(folder.join("other.png"), PNG).unwrap();
        std::fs::create_dir_all(folder.join("pics")).unwrap();
    });

    let shown = pictures(&user, &agent);
    assert_eq!(shown.len(), 2, "{shown:?}");
    let data = &shown[0]["data"];
    assert_eq!(data["src"], "shot.png");
    assert_eq!(data["alt"], "a");
    assert_eq!(
        data["sources"],
        json!(["shot.png", "./shot.png", "pics/../shot.png"])
    );
    assert_eq!(shown[1]["data"]["src"], "other.png");
}

#[test]
fn past_the_most_pictures_of_a_message_the_rest_are_refused_with_the_reason() {
    let most = 20;
    let said: String = (0..most + 3)
        .map(|n| format!("![{n}](shot-{n}.png)\n\n"))
        .collect();
    let (user, agent) = saying(&said, |folder| {
        for n in 0..most + 3 {
            std::fs::write(folder.join(format!("shot-{n}.png")), PNG).unwrap();
        }
    });

    let shown = pictures(&user, &agent);
    assert_eq!(shown.len(), most + 1, "{shown:?}");
    assert!(
        shown[..most]
            .iter()
            .all(|e| e["data"]["target"].is_string())
    );
    let rest = &shown[most]["data"];
    assert!(rest["target"].is_null(), "{rest}");
    assert_eq!(
        rest["sources"],
        json!(["shot-20.png", "shot-21.png", "shot-22.png"])
    );
    assert!(
        rest["refused"]
            .as_str()
            .is_some_and(|why| why.contains("only the first 20 pictures")),
        "{rest}"
    );
}

#[test]
fn a_picture_flottille_gave_the_agent_is_shown_in_its_message() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "RECALL", "do": [{"recall": true}]}]}));
    let folder = user.path("work/app");
    user.git_init(&folder);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let agent = user
        .call("agent.run", json!({"project": "app", "message": "lead"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    idle(&user, &agent);
    let images = user.path(&format!("data/flottille/images/{agent}"));
    std::fs::create_dir_all(&images).unwrap();
    let file = images.join("0a1b2c3d4e5f.png");
    std::fs::write(&file, PNG).unwrap();

    // The agent says again what it was told: the picture, by its path.
    for message in [format!("![shot]({})", file.display()), "RECALL".to_owned()] {
        user.call("agent.send", json!({"agent": agent, "message": message}))
            .unwrap();
        idle(&user, &agent);
    }
    eventually("the picture is said", || {
        !pictures(&user, &agent).is_empty()
    });

    let shown = pictures(&user, &agent);
    assert!(shown[0]["data"]["refused"].is_null(), "{shown:?}");
    assert_eq!(shown[0]["data"]["kind"], "file", "{shown:?}");
}
