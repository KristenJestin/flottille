//! Throwaway (#2101), never committed: two machines and their bots, then the capture binary's
//! real window on Xvfb in front of the pc's daemon.
use crate::common;
use crate::remote::{Machine, pc_and_server_on};
use common::User;
use serde_json::json;

fn bot(user: &User, name: &str, look: serde_json::Value) {
    user.call("bot.create", json!({"name": name, "look": look})).unwrap();
}

fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "x\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name})).unwrap();
}

#[test]
#[ignore]
fn capture() {
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    project(&pc.user, "atlas");
    project(&server.user, "deploy");
    for user in [&pc.user, &server.user] {
        let _ = user.run(&["remote", "colour", "server", "teal"]);
        let _ = user.run(&["remote", "icon", "server", "server"]);
    }
    bot(&pc.user, "Pip", json!({"face": {"head": "dome", "colour": "blue"}}));
    bot(&server.user, "Ada", json!({"face": {"head": "egg", "colour": "teal"}}));
    bot(&server.user, "Scout", json!({"colour": "#e85d9c"}));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while pc.user.call("bot.list", json!({})).unwrap()["bots"].as_array().unwrap().len() < 3 {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let out = std::env::var("OUT").unwrap();
    let status = std::process::Command::new(std::env::var("CAPTURE").unwrap())
        .env("SOCK", pc.user.path("runtime/flottille/daemon.sock"))
        .env("HOME", pc.user.path("home"))
        .env("XDG_RUNTIME_DIR", pc.user.path("runtime"))
        .env("XDG_STATE_HOME", pc.user.path("state"))
        .env("XDG_CONFIG_HOME", pc.user.path("config"))
        .env("XDG_DATA_HOME", pc.user.path("data"))
        .env("OUT", &out)
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .status()
        .unwrap();
    eprintln!("capture: {status:?}");
}
