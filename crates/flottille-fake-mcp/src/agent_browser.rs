//! agent-browser 0.43.0 as the tests play it (the browser connection's other adapter): its
//! session daemon and Chrome, its command line (`auth login`, `open`, `eval`, `close`), and the
//! page and visit of its browser, kept in `browser.json` of `AGENT_BROWSER_SOCKET_DIR`. What each
//! does is said in `main.rs`. The page open is one for the server and the command line
//! (`open_page`): `open` moves it, `get url` prints it, `auth login --no-navigate` checks it, and a
//! login's `after` is where the page goes once the form is sent (#2028).

use std::io::Write;
use std::time::Duration;

use serde_json::{Value, json};

use crate::{display_environment, loaded_config, now_ms, write_log};

/// Whether the program writes and reads back a file in the profile its configuration names, as a
/// browser does: null without one.
pub fn profile_reached(args: &[String]) -> Value {
    let Some(profile) = loaded_config(args)["profile"]
        .as_str()
        .map(std::path::PathBuf::from)
    else {
        return Value::Null;
    };
    let file = profile.join("reached");
    let reached = std::fs::create_dir_all(&profile).is_ok()
        && std::fs::write(&file, std::process::id().to_string()).is_ok()
        && std::fs::read_to_string(&file).is_ok_and(|read| read == std::process::id().to_string());
    json!(reached)
}

/// The browser on `AGENT_BROWSER_SOCKET_DIR`, started by this command when none runs there: what
/// agent-browser's daemon does, which then serves every command of that folder until it is closed.
/// Whether it started one again after its window was closed.
pub fn browser(log: &Option<String>, by: &str) -> bool {
    let Some(folder) = std::env::var_os("AGENT_BROWSER_SOCKET_DIR") else {
        return false;
    };
    let file = std::path::Path::new(&folder).join("browser.json");
    let running = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    // A window the user closed ended Chrome, not the daemon: its next command starts a new one.
    let relaunched = running.as_ref().is_some_and(|held| held["closed"] == true);
    let running = running.filter(|_| !relaunched);
    let started = running.is_none();
    let browser = running.unwrap_or_else(|| {
        let shown =
            std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();
        let browser = json!({"headed": shown.then_some(true),
            "XDG_RUNTIME_DIR": std::env::var("XDG_RUNTIME_DIR").ok()});
        std::fs::write(&file, browser.to_string()).unwrap();
        // As Chrome does, its profile in the temporary folder.
        let [profile, chromium] = profile_files(&folder);
        let _ = std::fs::create_dir_all(&profile);
        let _ = std::fs::write(profile.join("Cookies"), "");
        let _ = std::fs::write(chromium, "");
        browser
    });
    write_log(
        log,
        json!({"event": "browser", "by": by.split(' ').next(), "tool": by.split(' ').nth(1),
            "started": started, "relaunched": relaunched, "browser": browser}),
    );
    relaunched
}

/// The names of agent-browser's variables (`AGENT_BROWSER_…`) this process got, sorted: the tests
/// check that none opens a port (its stream, its dashboard, DevTools).
pub fn browser_variables() -> Vec<String> {
    let mut names: Vec<String> = std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .filter(|name| name.starts_with("AGENT_BROWSER_"))
        .collect();
    names.sort();
    names
}

/// The inode of this process's network namespace.
pub fn network_namespace() -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self/ns/net")
        .ok()
        .map(|ns| ns.ino())
}

/// The variables that say where Chrome writes outside its profile (its crash database, its
/// caches, its default configuration folder), as this process got them: the tests check that each
/// command of agent-browser's is given folders of the vault's.
pub fn chrome_folders() -> Value {
    let mut folders = serde_json::Map::new();
    for name in [
        "AGENT_BROWSER_SOCKET_DIR",
        "TMPDIR",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_DATA_HOME",
        "CHROME_CONFIG_HOME",
        "BREAKPAD_DUMP_LOCATION",
        "AGENT_BROWSER_SCREENSHOT_DIR",
        "AGENT_BROWSER_DOWNLOAD_PATH",
    ] {
        folders.insert(name.into(), json!(std::env::var(name).ok()));
    }
    Value::Object(folders)
}

/// What Chrome leaves in the temporary folder (`$TMPDIR`, else `/tmp`) while it runs for the
/// browser of the socket folder `folder`: agent-browser's profile folder, which holds its cookies,
/// and Chrome's own `.org.chromium.Chromium.*` file. Named after the socket folder, so that
/// `close` removes this browser's alone.
pub fn profile_files(folder: &std::ffi::OsStr) -> [std::path::PathBuf; 2] {
    let name = std::path::Path::new(folder)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let temporary = std::env::temp_dir();
    [
        temporary.join(format!("agent-browser-chrome-{name}")),
        temporary.join(format!(".org.chromium.Chromium.{name}")),
    ]
}

/// `agent-browser close`: the browser on `AGENT_BROWSER_SOCKET_DIR` ends.
pub fn close(args: &[String], log: &Option<String>) {
    if let Some(folder) = std::env::var_os("AGENT_BROWSER_SOCKET_DIR") {
        let folder = std::path::Path::new(&folder);
        if std::fs::remove_file(folder.join("browser.json")).is_ok() {
            released(folder);
        }
        let [profile, file] = profile_files(folder.as_os_str());
        let _ = std::fs::remove_dir_all(profile);
        let _ = std::fs::remove_file(file);
    }
    write_log(log, json!({"event": "close", "args": args}));
    println!("✓ Browser closed");
}

/// The browser of `AGENT_BROWSER_SOCKET_DIR` as `browser.json` holds it, and where.
pub fn browser_file() -> Option<(std::path::PathBuf, Value)> {
    let folder = std::env::var_os("AGENT_BROWSER_SOCKET_DIR")?;
    let file = std::path::Path::new(&folder).join("browser.json");
    let held = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}));
    Some((file, held))
}

/// What an answer of the page and the visit says (`page`, `visit`, `read`, `state`), having done
/// it; `None` for any other answer.
pub fn visited(
    answer: &Value,
    arguments: &Value,
    log: &Option<String>,
) -> Option<Result<String, String>> {
    let touches = ["page", "visit", "read", "state", "closes"]
        .iter()
        .any(|key| !answer[*key].is_null());
    if !touches {
        return None;
    }
    let (file, mut held) = browser_file()?;
    if answer["closes"] == true {
        // The server's own browser closes, as `agent_browser_close` closes it.
        let _ = std::fs::remove_file(&file);
        if let Some(folder) = file.parent() {
            released(folder);
        }
        return Some(Ok(answer["text"].as_str().unwrap_or("closed").to_owned()));
    }
    if answer["page"].is_object() {
        held["page"] = answer["page"].clone();
    }
    if let Some(visit) = answer["visit"].as_str() {
        held["visit"] = json!(visit);
    }
    let said = match (answer["read"].as_str(), answer["state"].as_str()) {
        (Some("url"), _) => held["page"]["url"]
            .as_str()
            .unwrap_or("about:blank")
            .to_owned(),
        (Some(field), _) => held["page"][field].as_str().unwrap_or_default().to_owned(),
        (_, Some(action)) => {
            let path = arguments["path"].as_str().unwrap_or_default();
            let there = std::path::Path::new(path).exists();
            if action == "save" {
                let _ = std::fs::write(path, json!({"visit": held["visit"]}).to_string());
            } else if let Some(saved) = std::fs::read_to_string(path)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            {
                held["visit"] = saved["visit"].clone();
            }
            write_log(
                log,
                json!({"event": "state", "action": action, "path": path, "there": there}),
            );
            format!("state {action}d")
        }
        _ => answer["text"].as_str().unwrap_or("ok").to_owned(),
    };
    // At once, never half written: a test or the socket's holder may read it meanwhile.
    let written = file.with_extension("json.new");
    if std::fs::write(&written, held.to_string()).is_ok() {
        let _ = std::fs::rename(&written, &file);
    }
    Some(Ok(said))
}

/// The pictures `shot` answers, one per page: a page that changes changes its picture.
const PAGE_PICTURES: [&str; 4] = [
    "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAEElEQVR4nGM4IScHRwzEcQCxYxBBO0tjggAAAABJRU5ErkJggg==",
    "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAEElEQVR4nGOQW2ADRwzEcQCUow+hIao+JAAAAABJRU5ErkJggg==",
    "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAEElEQVR4nGPQcDsBRwzEcQDuAxNhCgfYUQAAAABJRU5ErkJggg==",
    "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAEUlEQVR4nGO4s0UEjhiI4wAAt1IaQae+LuwAAAAASUVORK5CYII=",
];

/// With `shot` in its answer, agent-browser's `screenshot` of the page open (`browser.json`): a
/// picture of its own for each address, written to `AGENT_BROWSER_SCREENSHOT_DIR` as the real one
/// writes it, and sent.
pub fn shot(answer: &Value) -> Option<Value> {
    use base64::Engine as _;
    if answer["shot"] != true {
        return None;
    }
    let (_, held) = browser_file()?;
    let url = held["page"]["url"].as_str().unwrap_or("about:blank");
    let picture = PAGE_PICTURES[url.bytes().map(usize::from).sum::<usize>() % PAGE_PICTURES.len()];
    let mut said = "Screenshot taken".to_owned();
    if let Some(folder) = std::env::var_os("AGENT_BROWSER_SCREENSHOT_DIR") {
        let file = std::path::Path::new(&folder).join(format!("screenshot-{}.png", now_ms()));
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(picture)
            .unwrap();
        if std::fs::write(&file, bytes).is_ok() {
            said = format!("Screenshot saved to {}", file.display());
        }
    }
    Some(json!({"content": [{"type": "text", "text": said},
        {"type": "image", "mimeType": "image/png", "data": picture}]}))
}

/// The server's own session answers on `default.sock` in `AGENT_BROWSER_SOCKET_DIR` while its
/// browser runs, as agent-browser's daemon does: a process of its own session (`hold_socket`),
/// which outlives this server, started once the browser is. A browser `relaunched` after its
/// window closed is the daemon's own: its Chrome is started again within its next tick.
pub fn held_socket(relaunched: bool) {
    use std::os::unix::process::CommandExt as _;
    let Some(folder) = std::env::var_os("AGENT_BROWSER_SOCKET_DIR") else {
        return;
    };
    let folder = std::path::Path::new(&folder);
    let (socket, file) = (folder.join("default.sock"), folder.join("browser.json"));
    if socket.exists() {
        if relaunched {
            std::thread::sleep(Duration::from_millis(100));
        }
        return;
    }
    if !file.exists() {
        return;
    }
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let mut command = std::process::Command::new(program);
    command
        .arg("--hold-socket")
        .arg(&socket)
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    // SAFETY: only `setsid`, which is async-signal-safe, between the fork and the exec.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    if command.spawn().is_ok() {
        // Answering before this call does, as the real daemon does before it opens a page.
        for _ in 0..100 {
            if std::os::unix::net::UnixStream::connect(&socket).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Waits, a second at most, for the holder of the server's `default.sock` in `folder` to let it
/// go once its browser's file is gone. Never removes it itself: a socket another process listens
/// on (a browser outside the network) is not this browser's, and stays for Flottille to find.
pub fn released(folder: &std::path::Path) {
    let socket = folder.join("default.sock");
    for _ in 0..50 {
        if !socket.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `--hold-socket <socket> <browser.json>`: plays agent-browser's daemon. Its child plays Chrome
/// while the browser of `file` runs, started before the socket answers; the window closed
/// (`closed`), Chrome ends and the daemon goes on listening, as agent-browser 0.43.0's does; the
/// file gone (closed, or its idle timeout), the daemon ends and removes `socket`. Ten minutes at
/// most: a test that failed leaves nothing running.
pub fn hold_socket(socket: &str, file: &str) {
    let mut chrome: Option<std::process::Child> = None;
    let began = std::time::Instant::now();
    let mut listener = None;
    loop {
        let held = std::fs::read_to_string(file)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let running = held.as_ref().is_some_and(|held| held["closed"] != true);
        if let Some(child) = chrome.as_mut()
            && (!running || child.try_wait().is_ok_and(|ended| ended.is_some()))
        {
            let _ = child.kill();
            let _ = child.wait();
            chrome = None;
        }
        if running && chrome.is_none() {
            chrome = std::env::current_exe().ok().and_then(|program| {
                std::process::Command::new(program)
                    .arg("--agent-browser-chrome")
                    .arg(file)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .ok()
            });
        }
        if held.is_none() || began.elapsed() > Duration::from_secs(600) {
            if listener.is_some() {
                let _ = std::fs::remove_file(socket);
            }
            return;
        }
        if listener.is_none() {
            let Ok(bound) = std::os::unix::net::UnixListener::bind(socket) else {
                return;
            };
            let _ = bound.set_nonblocking(true);
            listener = Some(bound);
        }
        if let Some(listener) = &listener {
            while listener.accept().is_ok() {}
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `--agent-browser-chrome <browser.json>`: plays Chrome, a child of agent-browser's daemon, while the browser
/// of `file` runs and its window is open.
pub fn chrome(file: &str) {
    let began = std::time::Instant::now();
    while began.elapsed() < Duration::from_secs(600)
        && std::fs::read_to_string(file)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .is_some_and(|held| held["closed"] != true)
    {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The session `name` of agent-browser opened: its daemon's socket, `<name>.sock` in
/// `AGENT_BROWSER_SOCKET_DIR`, listened on by this process (in the browser's network) until it
/// ends.
pub fn session(name: &str) -> String {
    let Some(folder) = std::env::var_os("AGENT_BROWSER_SOCKET_DIR") else {
        return "AGENT_BROWSER_SOCKET_DIR is not set".to_owned();
    };
    let path = std::path::Path::new(&folder).join(format!("{name}.sock"));
    let listener = match std::os::unix::net::UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(error) => return format!("{}: {error}", path.display()),
    };
    std::thread::spawn(move || for _ in listener.incoming() {});
    format!("session {name} opened")
}

/// agent-browser's `auth login` with a credential provider: the plugin asked, the form filled.
pub fn login(args: &[String], script: &Value, log: &Option<String>) {
    let option = |name: &str| {
        let joined = format!("{name}=");
        args.iter()
            .find_map(|arg| arg.strip_prefix(&joined).map(str::to_owned))
            .or_else(|| {
                args.iter()
                    .position(|arg| arg == name)
                    .and_then(|at| args.get(at + 1))
                    .cloned()
            })
    };
    let behaviour = &script["login"];
    let name = args
        .windows(3)
        .find(|words| words[0] == "auth" && words[1] == "login")
        .map(|words| words[2].clone())
        .unwrap_or_default();
    // The first `--config <file>`, as agent-browser reads it (never `--config=<file>`).
    let config = loaded_config(args);
    let provider = option("--credential-provider").unwrap_or_default();
    let plugin = config["plugins"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|plugin| {
            plugin["name"] == provider.as_str()
                && plugin["capabilities"]
                    .as_array()
                    .is_some_and(|c| c.iter().any(|c| c == "credential.read"))
        })
        .cloned();
    // `--no-navigate`, as agent-browser 0.43.0 does it: the page that is open must be of the
    // origin of `--url`, or nothing is asked nor filled.
    if args.iter().any(|arg| arg == "--no-navigate") {
        let page = open_page(args, behaviour).unwrap_or_default();
        let expected = option("--url").unwrap_or_default();
        if page.is_empty() || origin(&page) != origin(&expected) {
            write_log(
                log,
                json!({"event": "login", "args": args, "config": loaded_config(args),
                "cwd": std::env::current_dir().ok(), "page": page}),
            );
            eprintln!(
                "✗ Current page origin {} does not match credential origin {}",
                origin(&page),
                origin(&expected)
            );
            std::process::exit(1);
        }
    }
    // `asks_for`: the plugin is asked for another page than `--url`.
    let url = behaviour["asks_for"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| option("--url"));
    let request = json!({"protocol": "agent-browser.plugin.v1", "type": "credential.resolve",
        "capability": "credential.read", "request": {"profileName": name,
            "itemRef": option("--item"), "url": url}});
    let ask = |plugin: &Value| -> Value {
        let mut command = std::process::Command::new(plugin["command"].as_str().unwrap_or("?"));
        let args: Vec<&str> = plugin["args"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|arg| arg.as_str().unwrap_or_default())
            .collect();
        command.args(&args);
        // The token file of Flottille's run, beside the socket the plugin is given last.
        let token_file = args
            .last()
            .map(|socket| std::path::Path::new(socket).with_file_name("vault.token"));
        match (behaviour["token"].as_str(), &token_file) {
            (Some("drop"), Some(file)) => {
                let _ = std::fs::remove_file(file);
            }
            (Some("wrong"), Some(file)) => {
                let _ = std::fs::write(file, "not-the-token-of-this-run");
            }
            _ => {}
        }
        // The browser's daemon runs it, with the environment it was started with: never the
        // command line's.
        command.env_remove("FLOTTILLE_VAULT_TOKEN");
        let child = command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn();
        let Ok(mut child) = child else {
            return json!({"success": false, "error": "the plugin did not start"});
        };
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "{request}").ok();
        drop(stdin);
        let output = child.wait_with_output().unwrap();
        let mut answer: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|_| json!({"success": false, "error": "no JSON on its output"}));
        answer["exited"] = json!(output.status.success());
        answer
    };
    let Some(plugin) = plugin else {
        write_log(
            log,
            json!({"event": "login", "args": args, "config": loaded_config(args),
            "cwd": std::env::current_dir().ok(), "plugin": {"success": false,
                "error": format!("no plugin {provider} with credential.read")}}),
        );
        eprintln!("✗ no credential provider {provider}");
        std::process::exit(1);
    };
    let _ = browser(log, "login");
    // Beside the socket the plugin is given last: Flottille's files of the run.
    let beside = |file: &str| {
        plugin["args"]
            .as_array()
            .and_then(|args| args.last())
            .and_then(Value::as_str)
            .map(|socket| std::path::Path::new(socket).with_file_name(file))
    };
    if let Some(until) = behaviour["hold"].as_str() {
        let token_seen = beside("vault.token").is_some_and(|file| file.is_file());
        write_log(log, json!({"event": "held", "token_seen": token_seen}));
        std::fs::write(format!("{until}.started"), "").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !std::path::Path::new(until).exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    if let (Some(target), Some(why)) = (behaviour["why_planted"].as_str(), beside("vault.why")) {
        let _ = std::os::unix::fs::symlink(target, why);
    }
    if behaviour["plugin_silent"] == true {
        write_log(
            log,
            json!({"event": "login", "args": args, "plugin": "silent"}),
        );
        eprintln!("✗ Plugin '{provider}' exited unsuccessfully");
        std::process::exit(1);
    }
    let answer = ask(&plugin);
    if let Some(why) = beside("vault.why") {
        if let Some(target) = behaviour["why_link"].as_str() {
            let _ = std::fs::remove_file(&why);
            let _ = std::os::unix::fs::symlink(target, &why);
        }
        if behaviour["why_big"] == true {
            std::fs::write(&why, "x".repeat(1 << 20)).unwrap();
        }
    }
    let success = answer["success"] == true && answer["protocol"] == "agent-browser.plugin.v1";
    let mut line = json!({"event": "login", "args": args, "config": loaded_config(args),
        "cwd": std::env::current_dir().ok(), "display": display_environment(),
        "profile_reached": profile_reached(args),
        "plugin": {"success": success, "error": answer["error"]}});
    if behaviour["replay"] == true {
        let again = ask(&plugin);
        line["replayed"] = json!({"success": again["success"] == true, "error": again["error"]});
    }
    write_log(log, line);
    if !success {
        // agent-browser 0.43.0's own words: the plugin's are not relayed.
        if answer["exited"] == false {
            eprintln!("✗ Plugin '{provider}' exited unsuccessfully");
        } else {
            eprintln!("✗ Plugin '{provider}' returned success=false");
        }
        std::process::exit(1);
    }
    let credential = &answer["credential"];
    if behaviour["fail"] == true {
        // Filled, then refused: the secret stays in the form until the page is loaded again.
        if let Some(form) = behaviour["form"].as_str() {
            std::fs::write(form, credential.to_string()).unwrap();
        }
        eprintln!(
            "✗ the page refused {}",
            credential["password"].as_str().unwrap_or_default()
        );
        std::process::exit(1);
    }
    if let Some(form) = behaviour["form"].as_str() {
        std::fs::write(form, credential.to_string()).unwrap();
    }
    // The provider sends the browser back to its application.
    let back = behaviour["after"].as_str().map(str::to_owned).or_else(|| {
        let page = open_page(args, behaviour)?;
        let query = page.split_once('?')?.1.to_owned();
        let value = query
            .split('&')
            .find_map(|pair| pair.strip_prefix("redirect_uri="))?
            .to_owned();
        Some(value.replace("%3A", ":").replace("%2F", "/"))
    });
    if let Some(after) = back {
        moved_to(args, &after);
    }
    if behaviour["echo"] == true {
        println!(
            "typed {}",
            credential["password"].as_str().unwrap_or_default()
        );
    }
    println!(
        "✓ Logged in as {}",
        credential["username"].as_str().unwrap_or_default()
    );
}

/// `agent-browser open <url>`: loads the page afresh, which empties the form `login` filled;
/// `open_fail` in the script's `login` makes it fail instead.
pub fn open(args: &[String], script: &Value, log: &Option<String>) {
    write_log(
        log,
        json!({"event": "open", "args": args, "config": loaded_config(args),
            "cwd": std::env::current_dir().ok(), "display": display_environment(),
            "profile_reached": profile_reached(args)}),
    );
    let behaviour = &script["login"];
    if behaviour["open_fail"] == true {
        eprintln!("✗ the browser could not open the page");
        std::process::exit(1);
    }
    if let Some(form) = behaviour["form"].as_str() {
        let _ = std::fs::remove_file(form);
        // The page it lands on: `lands_on` when the page redirects elsewhere.
        let url = behaviour["lands_on"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| {
                args.iter()
                    .position(|arg| arg == "open")
                    .and_then(|at| args.get(at + 1))
                    .cloned()
            })
            .unwrap_or_default();
        std::fs::write(page_file(form), &url).unwrap();
        moved_to(args, &url);
    }
    println!("✓ opened");
}

/// The browser of the command line's session (`--session`), else the server's, as its file
/// holds it: `None` while it does not run.
fn held_of(args: &[String]) -> Option<(std::path::PathBuf, Value)> {
    let session = args
        .iter()
        .position(|arg| arg == "--session")
        .and_then(|at| args.get(at + 1));
    let (file, held) = match session {
        Some(session) => session_file(session)?,
        None => browser_file()?,
    };
    file.is_file().then_some((file, held))
}

/// The page that is open: the browser's, else the one the last `open` loaded.
fn open_page(args: &[String], behaviour: &Value) -> Option<String> {
    held_of(args)
        .and_then(|(_, held)| held["page"]["url"].as_str().map(str::to_owned))
        .or_else(|| {
            behaviour["form"]
                .as_str()
                .and_then(|form| std::fs::read_to_string(page_file(form)).ok())
        })
}

/// The browser that runs moved to `url`.
fn moved_to(args: &[String], url: &str) {
    if let Some((file, mut held)) = held_of(args) {
        held["page"]["url"] = json!(url);
        let written = file.with_extension("json.new");
        if std::fs::write(&written, held.to_string()).is_ok() {
            let _ = std::fs::rename(&written, &file);
        }
    }
}

/// `agent-browser get url`: the address of the page that is open, `about:blank` without one
/// (logged `get_url`).
pub fn get_url(args: &[String], script: &Value, log: &Option<String>) {
    write_log(log, json!({"event": "get_url", "args": args}));
    if script["login"]["get_url_fail"] == true {
        eprintln!("✗ Browser not responding");
        std::process::exit(1);
    }
    let page = open_page(args, &script["login"]).unwrap_or_else(|| "about:blank".to_owned());
    println!("{page}");
}

/// `agent-browser --json eval <script>`: the fields of the page that is open, as Flottille's
/// script describes them.
pub fn eval(args: &[String], script: &Value, log: &Option<String>) {
    let session = args
        .iter()
        .position(|arg| arg == "--session")
        .and_then(|at| args.get(at + 1));
    write_log(log, json!({"event": "eval", "session": session}));
    let behaviour = &script["login"];
    if behaviour["eval_fail"] == true {
        println!(
            "{}",
            json!({"success": false, "data": null, "error": "eval is not allowed"})
        );
        std::process::exit(1);
    }
    // Each selector the path Flottille's script makes, from `html`.
    let field = |tag: &str, kind: &str, id: &str, autocomplete: &str, label: &str, at: u8| {
        json!({"tag": tag, "type": kind, "name": id, "id": id, "autocomplete": autocomplete,
            "label": label, "form": 0, "shown": true,
            "selector": format!("html > body:nth-child(2) > form:nth-child(1) > {tag}:nth-child({at})")})
    };
    // The page's own fields (`pages`, its address with or without its query), else the login's.
    let page = open_page(args, behaviour).unwrap_or_default();
    let bare = page.split(['?', '#']).next().unwrap_or_default().to_owned();
    let own = [page.as_str(), bare.as_str()]
        .into_iter()
        .map(|at| script["pages"][at]["fields"].clone())
        .find(|fields| !fields.is_null());
    let fields = own
        .or_else(|| behaviour.get("fields").cloned())
        .unwrap_or_else(|| {
            json!([
                field("input", "email", "username", "username", "Email", 1),
                field(
                    "input",
                    "password",
                    "password",
                    "current-password",
                    "Password",
                    2
                ),
                field("button", "submit", "sign-in", "", "Sign in", 3),
            ])
        });
    println!(
        "{}",
        json!({"success": true, "data": {"result": fields, "origin": null}})
    );
}

/// Where the fake browser keeps the address of the page that is open, beside the form.
pub fn page_file(form: &str) -> String {
    format!("{form}.page")
}

/// The origin of `url`: its scheme, host and port, as agent-browser compares them.
pub fn origin(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return String::new();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    format!("{scheme}://{authority}")
}

/// agent-browser's tabs (#1846), as 0.27.1 and later keep them in the browser of
/// `AGENT_BROWSER_SOCKET_DIR`: each with an id `t<N>` never given again, the active one the page
/// open. `agent_browser_tab_new` opens `url` in a new tab, active; `agent_browser_tab_list` lists
/// them as agent-browser prints them (`→ [t1] <title> - <url>`, the active one marked) and in its
/// structured answer (`response.data.tabs`, each with a `targetId` of its own, unless the script
/// says `tabs_text_only`); a tab is closed by either id; a `session` has its tabs in a file of its
/// own, which `agent_browser_close` with it ends (logged `session_closed`); an answer's
/// `fails_next_list` fails the next list once;
/// `agent_browser_tab_close` closes the tab `tab` (logged `tab_closed`, `tab_close_fail` failing
/// it); `agent_browser_tab_switch` makes the tab `tab` (either id) the active one (#1937). An answer's `opens_tab` (`{"url", "title"}`) opens a tab it does not make active, as a
/// popup does. `None` for any other tool.
pub fn tabs(
    tool: &str,
    arguments: &Value,
    answer: &Value,
    script: &Value,
    log: &Option<String>,
) -> Option<Value> {
    let opens = answer["opens_tab"].is_object();
    let tab_tool = matches!(
        tool,
        "agent_browser_tab_new"
            | "agent_browser_tab_list"
            | "agent_browser_tab_close"
            | "agent_browser_tab_switch"
    );
    // The next list fails once: the daemon's look after this action (#1846).
    if answer["fails_next_list"] == true
        && let Some((file, mut held)) = browser_file()
    {
        held["fail_list"] = json!(true);
        let _ = std::fs::write(&file, held.to_string());
    }
    // A session of its own closed: its daemon and its socket end, its Chrome with them.
    if tool == "agent_browser_close"
        && let Some(session) = arguments["session"].as_str()
    {
        let (file, _) = session_file(session)?;
        let _ = std::fs::remove_file(&file);
        let socket = file.with_file_name(format!("{session}.sock"));
        for _ in 0..100 {
            if !socket.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        write_log(log, json!({"event": "session_closed", "session": session}));
        return Some(json!({"content": [{"type": "text", "text": "✓ Browser closed"}]}));
    }
    if !opens && !tab_tool {
        return None;
    }
    // A session of its own (`session`) is another Chrome, whose tabs are its own file's.
    let (file, mut held) = match arguments["session"].as_str() {
        // agent-browser's daemon for that session answers on its socket from then on.
        Some(session) => {
            held_session(session);
            session_file(session)?
        }
        None => browser_file()?,
    };
    let mut tabs = tabs_held(&held);
    let mut active = held["active"].as_u64().unwrap_or(0) as usize;
    // The active tab is the page.
    if let Some(tab) = tabs.get_mut(active) {
        tab["url"] = json!(held["page"]["url"].as_str().unwrap_or("about:blank"));
        tab["title"] = json!(held["page"]["title"].as_str().unwrap_or(""));
    }
    let mut next = || {
        let next = held["next_tab"].as_u64().unwrap_or(1) + 1;
        held["next_tab"] = json!(next);
        format!("t{next}")
    };
    if opens {
        let id = next();
        tabs.push(json!({"tabId": id, "url": answer["opens_tab"]["url"],
            "title": answer["opens_tab"]["title"]}));
    }
    let result = match tool {
        "agent_browser_tab_new" => {
            let url = arguments["url"].as_str().unwrap_or("about:blank");
            let title = script["pages"][url]["title"].as_str().unwrap_or("");
            let id = next();
            tabs.push(json!({"tabId": id, "url": url, "title": title}));
            active = tabs.len() - 1;
            Some(json!({"content": [{"type": "text", "text": format!("✓ Tab {id}")}]}))
        }
        "agent_browser_tab_list" if held["fail_list"] == true => {
            held["fail_list"] = json!(false);
            let _ = std::fs::write(&file, held.to_string());
            return Some(json!({"content": [{"type": "text",
                "text": "✗ Browser not responding"}], "isError": true}));
        }
        "agent_browser_tab_list" => {
            let lines: Vec<String> = tabs
                .iter()
                .enumerate()
                .map(|(at, tab)| {
                    format!(
                        "{} [{}] {} - {}",
                        if at == active { "→" } else { " " },
                        tab["tabId"].as_str().unwrap_or("?"),
                        tab["title"].as_str().unwrap_or("Untitled"),
                        tab["url"].as_str().unwrap_or("")
                    )
                })
                .collect();
            let listed: Vec<Value> = tabs
                .iter()
                .enumerate()
                .map(|(at, tab)| {
                    let id = tab["tabId"].as_str().unwrap_or_default();
                    json!({"tabId": id, "targetId": target_of(id), "title": tab["title"],
                        "url": tab["url"], "active": at == active})
                })
                .collect();
            let mut result = json!({"content": [{"type": "text", "text": lines.join("\n")}]});
            if script["tabs_text_only"] != true {
                result["structuredContent"] = json!({"response": {"success": true,
                    "data": {"tabs": listed}}});
            }
            Some(result)
        }
        "agent_browser_tab_switch" => {
            let asked = arguments["tab"].as_str().unwrap_or_default();
            match tabs.iter().position(|tab| names(tab, asked)) {
                Some(at) => {
                    active = at;
                    Some(json!({"content": [{"type": "text",
                        "text": format!("✓ Switched to {asked}")}]}))
                }
                None => Some(json!({"content": [{"type": "text",
                    "text": "✗ Tab not found"}], "isError": true})),
            }
        }
        "agent_browser_tab_close" => {
            let asked = arguments["tab"].as_str().map(str::to_owned);
            let at = match &asked {
                Some(id) => tabs.iter().position(|tab| names(tab, id)),
                None => Some(active),
            };
            write_log(
                log,
                json!({"event": "tab_closed", "tab": asked, "session": arguments["session"],
                    "tabId": at.and_then(|at| tabs.get(at)).map(|tab| tab["tabId"].clone())}),
            );
            match at.filter(|_| script["tab_close_fail"] != true) {
                Some(at) if at < tabs.len() => {
                    let closed = tabs.remove(at);
                    if at < active || active >= tabs.len() {
                        active = active.saturating_sub(1);
                    }
                    Some(json!({"content": [{"type": "text",
                        "text": format!("✓ Closed {}", closed["tabId"].as_str().unwrap_or("?"))}]}))
                }
                _ => Some(json!({"content": [{"type": "text",
                    "text": "✗ Tab not found"}], "isError": true})),
            }
        }
        _ => None,
    };
    // A list changes nothing: the browser's file stays as it was.
    if tool == "agent_browser_tab_list" && !opens {
        return result;
    }
    if let Some(tab) = tabs.get(active) {
        held["page"] = json!({"url": tab["url"], "title": tab["title"]});
    }
    held["active"] = json!(active);
    held["tabs"] = json!(tabs);
    let written = file.with_extension("json.new");
    if std::fs::write(&written, held.to_string()).is_ok() {
        let _ = std::fs::rename(&written, &file);
    }
    result
}

/// The CDP target id agent-browser lists beside the tab `id` (`t<N>`): one of its own per tab.
fn target_of(id: &str) -> String {
    let number: u64 = id.trim_start_matches('t').parse().unwrap_or(0);
    format!("C0FFEE{:026X}", number.wrapping_mul(0x9E37_79B9))
}

/// Whether `tab` is the one `id` names: its `t<N>` id or its target id.
fn names(tab: &Value, id: &str) -> bool {
    let own = tab["tabId"].as_str().unwrap_or_default();
    own == id || target_of(own) == id
}

/// agent-browser's session `session` of `AGENT_BROWSER_SOCKET_DIR`, started by the first command
/// that names it: its daemon answers on `<session>.sock` from a process of its own session, with
/// its Chrome, as the server's own does (`held_socket`), and outlives this server.
fn held_session(session: &str) {
    use std::os::unix::process::CommandExt as _;
    let Some(folder) = std::env::var_os("AGENT_BROWSER_SOCKET_DIR") else {
        return;
    };
    let folder = std::path::Path::new(&folder);
    let (socket, file) = (
        folder.join(format!("{session}.sock")),
        folder.join(format!("session-{session}.json")),
    );
    if socket.exists() {
        return;
    }
    if !file.exists() {
        let _ = std::fs::write(&file, "{}");
    }
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let mut command = std::process::Command::new(program);
    command
        .arg("--hold-socket")
        .arg(&socket)
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    // SAFETY: only `setsid`, which is async-signal-safe, between the fork and the exec.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    if command.spawn().is_ok() {
        for _ in 0..100 {
            if std::os::unix::net::UnixStream::connect(&socket).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// The file of the tabs of agent-browser's session `session` of `AGENT_BROWSER_SOCKET_DIR`, and
/// what it holds.
fn session_file(session: &str) -> Option<(std::path::PathBuf, Value)> {
    let folder = std::env::var_os("AGENT_BROWSER_SOCKET_DIR")?;
    let file = std::path::Path::new(&folder).join(format!("session-{session}.json"));
    let held = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}));
    Some((file, held))
}

/// The tabs `held` keeps: the page alone, `t1`, while no other was opened.
fn tabs_held(held: &Value) -> Vec<Value> {
    match held["tabs"].as_array() {
        Some(tabs) if !tabs.is_empty() => tabs.clone(),
        _ => vec![json!({"tabId": "t1",
            "url": held["page"]["url"].as_str().unwrap_or("about:blank"),
            "title": held["page"]["title"].as_str().unwrap_or("")})],
    }
}

/// `agent-browser [--session <name>] tab close <id>` (#1846): the tab `id` of the browser of
/// `AGENT_BROWSER_SOCKET_DIR` closed, logged `tab_closed` (`by`: `command`, and its `session`);
/// the server's own browser, ended, started again first, as any command of agent-browser's does.
pub fn tab_closed(args: &[String], log: &Option<String>) {
    let after = |word: &str| {
        args.iter()
            .position(|arg| arg == word)
            .and_then(|at| args.get(at + 1))
            .cloned()
    };
    let id = after("close");
    let session = after("--session");
    // As every command of agent-browser's: a browser that ended starts again.
    if session.is_none() {
        browser(log, "tab close");
    }
    let held = match &session {
        Some(session) => session_file(session),
        None => browser_file(),
    };
    let Some((file, mut held)) = held else {
        return;
    };
    let mut tabs = tabs_held(&held);
    let active = held["active"].as_u64().unwrap_or(0) as usize;
    let at = tabs
        .iter()
        .position(|tab| id.as_deref().is_some_and(|id| names(tab, id)));
    write_log(
        log,
        json!({"event": "tab_closed", "tab": id, "by": "command", "session": session,
            "tabId": at.and_then(|at| tabs.get(at)).map(|tab| tab["tabId"].clone())}),
    );
    let Some(at) = at else {
        eprintln!("✗ Tab not found");
        std::process::exit(1);
    };
    tabs.remove(at);
    let active = if at < active || active >= tabs.len() {
        active.saturating_sub(1)
    } else {
        active
    };
    if let Some(tab) = tabs.get(active) {
        held["page"] = json!({"url": tab["url"], "title": tab["title"]});
    }
    held["active"] = json!(active);
    held["tabs"] = json!(tabs);
    let written = file.with_extension("json.new");
    if std::fs::write(&written, held.to_string()).is_ok() {
        let _ = std::fs::rename(&written, &file);
    }
    println!("✓ Closed");
}
