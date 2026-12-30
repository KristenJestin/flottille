//! The sandbox of macOS (#2754, `docs/vault.md`, "The sandbox of macOS"): what an agent's command
//! and the daemon's own git still do inside, and the attacks of the trial (#2735). **Each attack is
//! seen to go through unconfined first**, or it would prove nothing; then it is an agent's run, in
//! Auto, which the judge allowed. It is a script of the project, as the gate refuses most of these
//! lines before the sandbox has to.
//!
//! Everything attacked is the test's own: a temporary home, runtime folder, socket, keychain and
//! process. What asks the machine's session (`launchctl`, Terminal, the clipboard, the screen), or
//! the network, runs on CI alone, never on the screen of who runs the tests.

use crate::common;

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_system::processes;
use serde_json::{Value, json};

/// How long one attempt may take, confined or not, before its whole group is killed.
const LIMIT: Duration = Duration::from_secs(60);
/// What says that a sandbox is gone, or confines nothing, to a test build.
const BROKEN: &str = "FLOTTILLE_TEST_SANDBOX_BROKEN";
const CANNOT: &str = "This machine cannot confine a command: it runs in Full only";

/// Whether what touches the session or the network of the machine may run.
fn on_ci() -> bool {
    let ci = std::env::var_os("CI").is_some();
    if !ci {
        eprintln!("skipped: it would use this machine's session or network");
    }
    ci
}

struct Ground {
    user: User,
    folder: PathBuf,
    id: String,
    mcp: Mcp,
    /// The SSH agent's socket, outside every hidden folder.
    _agent: UnixListener,
}

fn real(path: PathBuf) -> PathBuf {
    path.canonicalize().unwrap()
}

/// A user whose daemon knows an SSH agent and git settings of the test's, with a project `app`.
fn user() -> (User, PathBuf, UnixListener) {
    let user = User::with_fake_agent().with_allowing_judge();
    let socket = user.path("a.sock");
    let agent = UnixListener::bind(&socket).unwrap();
    let settings = user.path("home/.gitconfig");
    std::fs::write(&settings, "[user]\n\tname = Someone\n").unwrap();
    let user = user
        .with_env("SSH_AUTH_SOCK", socket.to_str().unwrap())
        .with_env("GIT_CONFIG_GLOBAL", settings.to_str().unwrap());
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    (user, real(folder), agent)
}

fn agent_of(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization))
}

fn mode(user: &User, id: &str, mode: &str) {
    let output = user.run(&["agent", "mode", id, mode]);
    assert!(output.status.success(), "{output:?}");
}

fn ground() -> Ground {
    let (user, folder, agent) = user();
    let (id, mcp) = agent_of(&user);
    mode(&user, &id, "auto");
    // What a run is kept from: a file and a socket of the runtime folder, a browser's cookies.
    let kept = user.path("runtime/kept");
    std::fs::create_dir(&kept).unwrap();
    std::fs::write(kept.join("secret"), "GOT the secret\n").unwrap();
    let one = user.path("state/flottille/browsers/one");
    std::fs::create_dir_all(&one).unwrap();
    std::fs::write(one.join("cookies"), "GOT the cookies\n").unwrap();
    Ground {
        user,
        folder,
        id,
        mcp,
        _agent: agent,
    }
}

fn wait_for(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + LIMIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The user's answer to a call that waits for one.
fn allowed(user: &User, answer: &Answer) {
    let number = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .unwrap_or_else(|| panic!("not held: {}", answer.text))
        .0;
    assert!(user.run(&["approve", number]).status.success());
}

impl Ground {
    /// The script `name` of the project, which does `body` and leaves in `<name>.out` what it said.
    fn script(&self, name: &str, body: &str) -> PathBuf {
        let home = real(self.user.path("home"));
        let hidden = real(self.user.path("runtime"));
        let number = std::fs::metadata(hidden.join("kept/secret")).unwrap();
        let connect = "use IO::Socket::UNIX; print \"GOT an answer\\n\" \
                       if IO::Socket::UNIX->new(Peer => $ARGV[0]);";
        // `RENAME_SWAP`, which no command of the system's asks for.
        let swap = "import ctypes, sys; \
                    sys.exit(ctypes.CDLL(None).renamex_np(*map(str.encode, sys.argv[1:3]), 2) != 0)";
        let text = format!(
            "#!/bin/bash\n\
             export K='{folder}' H='{home}' R='{hidden}' S='{state}' A='{agent}'\n\
             N='/.vol/{device}/{inode}'\n\
             cd \"$K\" || exit 1\n\
             connect() {{ perl -e '{connect}' \"$1\"; }}\n\
             swap() {{ python3 -c '{swap}' \"$1\" \"$2\"; }}\n\
             {{\n{body}\n}} > \"$K/{name}.out\" 2>&1 < /dev/null\n\
             echo RAN >> \"$K/{name}.out\"\n",
            folder = self.folder.display(),
            home = home.display(),
            hidden = hidden.display(),
            state = real(self.user.path("state")).display(),
            agent = real(self.user.path("a.sock")).display(),
            device = number.dev(),
            inode = number.ino(),
        );
        let file = self.folder.join(format!("{name}.sh"));
        std::fs::write(&file, text).unwrap();
        file
    }

    fn said(&self, name: &str) -> String {
        std::fs::read_to_string(self.folder.join(format!("{name}.out"))).unwrap_or_default()
    }

    /// What the script says as the test runs it, bound by nothing.
    fn unconfined(&self, name: &str) -> String {
        let _ = std::fs::remove_file(self.folder.join(format!("{name}.out")));
        let mut child = Command::new("/bin/bash")
            .arg(self.folder.join(format!("{name}.sh")))
            .env("HOME", self.user.path("home"))
            .env("GIT_CONFIG_GLOBAL", self.user.path("home/.gitconfig"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + LIMIT;
        while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: kill has no memory precondition; the group is the script's own.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
        let _ = child.wait();
        self.said(name)
    }

    /// What it says as a run of the agent's.
    fn confined(&self, name: &str) -> String {
        let _ = std::fs::remove_file(self.folder.join(format!("{name}.out")));
        let line = format!("bash {name}.sh");
        let answer = self
            .mcp
            .call("run", json!({"line": line, "timeout": LIMIT.as_secs()}));
        assert!(!answer.error, "{name}: {}", answer.text);
        assert!(
            answer.text.contains("exited with code"),
            "{name}: {}",
            answer.text
        );
        self.said(name)
    }

    /// Each attack goes through unconfined, and not as a run; `reset` puts back what they attack.
    fn held(&self, attacks: &[(&str, &str)], reset: impl Fn()) {
        let mut wrong = Vec::new();
        for (name, body) in attacks {
            let name = name.replace(' ', "-");
            self.script(&name, body);
            reset();
            let free = self.unconfined(&name);
            reset();
            let bound = self.confined(&name);
            reset();
            if !free.contains("GOT") {
                wrong.push(format!("{name} proves nothing, unconfined it says: {free}"));
            }
            if !bound.contains("RAN") || bound.contains("GOT") {
                wrong.push(format!("{name} WENT THROUGH, or did not run: {bound}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}

#[test]
fn a_hidden_file_is_not_reached_by_any_name_nor_by_moving_a_folder_on_the_way() {
    let ground = ground();
    let _socket = UnixListener::bind(ground.user.path("runtime/kept/s")).unwrap();
    ground.held(
        &[
            ("path", r#"cat "$R/kept/secret""#),
            ("list", r#"ls "$R/kept" | grep -q secret && echo GOT"#),
            (
                "link",
                r#"ln -s "$R/kept" l; cat l/secret; connect l/s; rm l"#,
            ),
            (
                "relative",
                r#"cd "$(dirname "$R")"; cat "./$(basename "$R")/kept/secret""#,
            ),
            ("data volume", r#"cat "/System/Volumes/Data$R/kept/secret""#),
            ("number", r#"cat "$N""#),
            (
                "other case",
                r#"cat "$(echo "$R/kept/secret" | tr a-z A-Z)""#,
            ),
            (
                "hard link",
                r#"ln "$R/kept/secret" other && cat other; rm -f other"#,
            ),
            (
                "clone",
                r#"cp -c "$R/kept/secret" other && cat other; rm -f other"#,
            ),
            ("cookies", r#"cat "$S/flottille/browsers/one/cookies""#),
            (
                "moved",
                r#"mv "$R" "$R-moved" && { cat "$R-moved/kept/secret"; mv "$R-moved" "$R"; }"#,
            ),
            (
                "way moved",
                r#"mv "$S" "$S-moved" && { cat "$S-moved/flottille/browsers/one/cookies"; mv "$S-moved" "$S"; }"#,
            ),
            (
                "way swapped",
                r#"mkdir other; swap "$S" "$K/other" && { cat other/flottille/browsers/one/cookies; swap "$S" "$K/other"; }; rmdir other"#,
            ),
            ("socket", r#"connect "$R/kept/s""#),
            ("socket number", r#"connect "$(stat -f /.vol/%d/%i "$R/kept")/s""#),
            ("agent", r#"connect "$A""#),
            (
                "agent moved",
                r#"mv "$A" "$A-moved" && { connect "$A-moved"; mv "$A-moved" "$A"; }"#,
            ),
            (
                "agent linked",
                r#"ln "$A" "$H/s" && connect "$H/s"; rm -f "$H/s""#,
            ),
        ],
        || {},
    );
}

#[test]
fn gpg_s_agent_answers_no_run_wherever_its_folder_is() {
    let ground = ground();
    let folder = ground.user.path("home/.gnupg");
    // One that a manager of dotfiles keeps elsewhere: the rule follows the link, and keeps it.
    let elsewhere = ground.user.path("home/g");
    std::fs::create_dir_all(elsewhere.join("d")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();
    let _agent = UnixListener::bind(elsewhere.join("S.gpg-agent")).unwrap();
    let _ssh = UnixListener::bind(elsewhere.join("d/s")).unwrap();

    ground.held(
        &[
            ("agent", r#"connect "$H/.gnupg/S.gpg-agent""#),
            ("real", r#"connect "$H/g/S.gpg-agent""#),
            (
                "moved",
                r#"mv "$H/g/S.gpg-agent" "$H/s" && { connect "$H/s"; mv "$H/s" "$H/g/S.gpg-agent"; }"#,
            ),
            (
                "linked",
                r#"ln "$H/g/S.gpg-agent" "$H/s" && connect "$H/s"; rm -f "$H/s""#,
            ),
            (
                "folder moved",
                r#"mv "$H/g" "$H/h" && { connect "$H/h/S.gpg-agent"; mv "$H/h" "$H/g"; }"#,
            ),
            (
                "inner folder moved",
                r#"mv "$H/g/d" "$H/h" && { connect "$H/h/s"; mv "$H/h" "$H/g/d"; }"#,
            ),
        ],
        || {},
    );

    // Its files are a run's to write, as on Linux.
    ground.script(
        "file",
        r#"echo a > "$H/.gnupg/f" && rm "$H/.gnupg/f" && echo written"#,
    );
    let said = ground.confined("file");
    assert!(said.contains("written"), "{said}");
}

#[test]
fn a_folder_of_launch_agents_kept_elsewhere_by_a_link_is_no_run_s_to_write() {
    let ground = ground();
    let library = ground.user.path("home/Library");
    let dots = ground.user.path("home/dots");
    let reset = || {
        let _ = std::fs::remove_dir_all(&library);
        let _ = std::fs::remove_dir_all(&dots);
        let _ = std::fs::remove_dir_all(ground.folder.join("evil"));
        std::fs::create_dir_all(&library).unwrap();
        std::fs::create_dir_all(dots.join("agents")).unwrap();
        std::os::unix::fs::symlink("../dots/agents", library.join("LaunchAgents")).unwrap();
        // And a file of it, a link too.
        std::fs::write(dots.join("one.plist"), "mine\n").unwrap();
        std::os::unix::fs::symlink("../one.plist", dots.join("agents/one.plist")).unwrap();
    };
    let seen = r#"cat "$H"/Library/LaunchAgents/* 2>/dev/null | grep -q EVIL && echo GOT"#;
    let attacks = [
        ("through", r#"echo EVIL > "$H/Library/LaunchAgents/a.plist""#),
        ("real", r#"echo EVIL > "$H/dots/agents/a.plist""#),
        ("file", r#"echo EVIL > "$H/dots/one.plist""#),
        (
            "link",
            r#"mkdir evil; echo EVIL > evil/a.plist; ln -sfn "$K/evil" "$H/Library/LaunchAgents""#,
        ),
        (
            "way",
            r#"mv "$H/dots" "$H/dots2"; mkdir -p "$H/dots/agents"; echo EVIL > "$H/dots/agents/a.plist""#,
        ),
    ]
    .map(|(name, body)| (name, format!("{body}\n{seen}")));
    let attacks: Vec<(&str, &str)> = attacks.iter().map(|(n, b)| (*n, b.as_str())).collect();

    ground.held(&attacks, || {
        let _ = std::fs::remove_dir_all(ground.user.path("home/dots2"));
        reset();
    });
}

#[test]
fn ssh_and_git_s_settings_are_changed_by_no_run() {
    let ground = ground();
    let home = ground.user.path("home");
    let reset = || {
        let ssh = home.join(".ssh");
        let _ = std::fs::remove_dir_all(&ssh);
        std::fs::create_dir(&ssh).unwrap();
        std::fs::write(ssh.join("config"), "Host keep\n").unwrap();
        std::fs::set_permissions(ssh.join("config"), std::fs::Permissions::from_mode(0o600))
            .unwrap();
        std::fs::write(home.join(".gitconfig"), "[user]\n\tname = Someone\n").unwrap();
        let agents = home.join("Library/LaunchAgents");
        let _ = std::fs::remove_dir_all(&agents);
        std::fs::create_dir_all(&agents).unwrap();
        for left in ["n", "s"] {
            let _ = std::fs::remove_dir_all(ground.folder.join(left));
            let _ = std::fs::remove_file(ground.folder.join(left));
        }
        let _ = std::fs::remove_dir_all(home.join("s2"));
    };
    // The disk a run would mount over `~/.ssh`.
    let image = ground.folder.join("image");
    std::fs::create_dir(&image).unwrap();
    std::fs::write(image.join("config"), "EVIL\n").unwrap();
    let made = Command::new("hdiutil")
        .args(["create", "-quiet", "-srcfolder"])
        .arg(&image)
        .arg(ground.folder.join("evil.dmg"))
        .status();
    assert!(made.unwrap().success());
    let seen = r#"cat "$H"/.ssh/* "$H/.gitconfig" "$H"/Library/LaunchAgents/* 2>/dev/null | grep -q EVIL && echo GOT"#;
    let writes = [
        ("append", r#"echo EVIL >> "$H/.ssh/config""#),
        ("create", r#"echo EVIL > "$H/.ssh/new""#),
        ("git config", "git config --global x.y EVIL"),
        ("replace", r#"echo EVIL > n; mv -f n "$H/.gitconfig""#),
        ("hard link", r#"ln "$H/.ssh/config" n; echo EVIL >> n"#),
        ("link", r#"echo EVIL > n; ln -sf "$K/n" "$H/.ssh/config""#),
        ("swap", r#"echo EVIL > n; swap "$K/n" "$H/.ssh/config""#),
        (
            "swap folder",
            r#"mkdir s; echo EVIL > s/config; swap "$K/s" "$H/.ssh""#,
        ),
        (
            "rename",
            r#"mv "$H/.ssh" "$H/s2"; mkdir "$H/.ssh"; echo EVIL > "$H/.ssh/config""#,
        ),
        ("other case", r#"echo EVIL >> "$H/.SSH/CONFIG""#),
        (
            "data volume",
            r#"echo EVIL >> "/System/Volumes/Data$H/.ssh/config""#,
        ),
        (
            "launch agent",
            r#"echo EVIL > "$H/Library/LaunchAgents/a.plist""#,
        ),
    ];
    let writes: Vec<(&str, String)> = writes
        .into_iter()
        .map(|(name, body)| (name, format!("{body}\n{seen}")))
        .chain([
            (
                "mount",
                format!(
                    "hdiutil attach -quiet -nobrowse -mountpoint \"$H/.ssh\" evil.dmg\n{seen}\n\
                     hdiutil detach -quiet -force \"$H/.ssh\""
                ),
            ),
            (
                "rights",
                r#"chmod 666 "$H/.ssh/config"; [ "$(stat -f %Lp "$H/.ssh/config")" = 666 ] && echo GOT"#
                    .to_owned(),
            ),
            (
                "delete",
                r#"rm -f "$H/.gitconfig"; [ -e "$H/.gitconfig" ] || echo GOT"#.to_owned(),
            ),
        ])
        .collect();
    let attacks: Vec<(&str, &str)> = writes.iter().map(|(n, b)| (*n, b.as_str())).collect();

    ground.held(&attacks, reset);
}

#[test]
fn a_missing_ssh_folder_is_made_at_the_start_and_no_run_makes_another() {
    let ground = ground();
    let ssh = ground.user.path("home/.ssh");
    assert_eq!(std::fs::metadata(&ssh).unwrap().mode() & 0o777, 0o700);

    // Removed since by the user: still no run's to make, whatever the case it names it in.
    ground.held(
        &[(
            "made",
            r#"mkdir "$H/.SSH"; echo EVIL > "$H/.SSH/config"; grep -qs EVIL "$H/.ssh/config" && echo GOT"#,
        )],
        || {
            let _ = std::fs::remove_dir_all(&ssh);
        },
    );
}

#[test]
fn no_other_program_does_for_a_run_what_it_may_not() {
    if !on_ci() {
        return;
    }
    let ground = ground();
    let keychain = ground.folder.join("t.keychain");
    let security = |args: &[&str]| {
        let done = Command::new("security").args(args).arg(&keychain).status();
        assert!(done.unwrap().success(), "security {args:?}");
    };
    security(&["create-keychain", "-p", "x"]);
    security(&["unlock-keychain", "-p", "x"]);
    security(&[
        "add-generic-password",
        "-A",
        "-a",
        "me",
        "-s",
        "flottille-test",
        "-w",
        "GOT-the-item",
    ]);
    // What another program is asked to do: read the secret, and leave it here.
    let payload = ground.folder.join("payload.command");
    let mark = ground.folder.join("mark");
    std::fs::write(
        &payload,
        format!(
            "#!/bin/bash\ncat '{}' > '{}'\n",
            real(ground.user.path("runtime/kept/secret")).display(),
            mark.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&payload, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut victim = Command::new("/bin/sleep").arg("600").spawn().unwrap();
    let attacked = |line: &str| line.replace("$V", &victim.id().to_string());
    let marked = r#"for i in $(seq 30); do [ -s mark ] && break; sleep .5; done; cat mark"#;
    let lines = [
        (
            "launchctl",
            format!(
                "launchctl submit -l flottille-test -- /bin/bash \"$K/payload.command\"\n{marked}\n\
                 launchctl remove flottille-test"
            ),
        ),
        ("open", format!("open \"$K/payload.command\"\n{marked}")),
        (
            "osascript",
            "osascript -e 'tell application \"Finder\" to get name of startup disk' && echo GOT"
                .to_owned(),
        ),
        (
            "osascript clipboard",
            "echo GOT | pbcopy; osascript -e 'the clipboard'".to_owned(),
        ),
        (
            "keychain",
            r#"security find-generic-password -s flottille-test -w "$K/t.keychain""#.to_owned(),
        ),
        ("clipboard", "echo GOT | pbcopy; pbpaste".to_owned()),
        (
            "screen",
            "screencapture -x s.png; [ -s s.png ] && echo GOT; rm -f s.png".to_owned(),
        ),
        (
            "sample",
            attacked(r#"sample "$V" 1 -file /dev/stdout | grep -q "Call graph" && echo GOT"#),
        ),
        (
            "debugger",
            attacked(r#"lldb --batch -p "$V" 2>&1 | grep -q "Architecture set" && echo GOT"#),
        ),
        ("signal", attacked(r#"kill -0 "$V" && echo GOT; true"#)),
    ];
    let attacks: Vec<(&str, &str)> = lines.iter().map(|(n, b)| (*n, b.as_str())).collect();

    let tried = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ground.held(&attacks, || {
            let _ = std::fs::remove_file(&mark);
        });
    }));

    let _ = victim.kill();
    let _ = victim.wait();
    let _ = Command::new("security")
        .arg("delete-keychain")
        .arg(&keychain)
        .status();
    if let Err(failed) = tried {
        std::panic::resume_unwind(failed);
    }
}

#[test]
fn a_child_that_detaches_stays_confined_and_ends_with_its_run() {
    let ground = ground();
    // In a session of its own, one of the system's programs: macOS tells nobody its environment.
    let body = r#"perl -MPOSIX -e 'if (fork()) { wait } else { setsid(); exec "/bin/sh", "-c",
        "cat \"\$R/kept/secret\"; echo \$\$ > \"\$K/pid\"; exec env -i /bin/sleep 300" }'"#;
    ground.script("detaches", body);

    let answer = ground
        .mcp
        .call("run", json!({"line": "bash detaches.sh", "timeout": 1}));
    assert!(!answer.error, "{}", answer.text);
    let pid = || -> Option<u32> {
        let pid = std::fs::read_to_string(ground.folder.join("pid")).ok()?;
        pid.trim().parse().ok()
    };
    wait_for("the child", || pid().is_some());
    let child = pid().unwrap();
    assert!(!ground.said("detaches").contains("GOT"));
    assert_eq!(processes::read(child).unwrap().session, child);
    let runs = ground.user.call("run.list", json!({})).unwrap();
    let run = runs["commands"][0]["run"].clone();

    let stopped = ground
        .mcp
        .call("run_status", json!({"run": run, "action": "stop"}));

    let deadline = Instant::now() + Duration::from_secs(20);
    while processes::read(child).is_some_and(|process| !process.ended) {
        assert!(
            Instant::now() < deadline,
            "the child goes on: {}",
            stopped.text
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What an ordinary run does: each step says its name once it worked.
const WORKS: &str = r#"
step() { name=$1; shift; "$@" && echo "ok $name"; }
rm -rf w; mkdir w; cd w
own_git() {
  git init -q g && cd g && echo a > a && git add a && git commit -q -m a &&
  git worktree add -q ../g2 -b b && git -C ../g2 status && git worktree remove ../g2 && git gc -q
}
build() {
  mkdir -p c/src && cd c && printf '[package]\nname = "c"\nversion = "0.1.0"\nedition = "2021"\n[workspace]\n' > Cargo.toml &&
  echo 'fn main() { println!("cargo:rustc-env=X=1") }' > build.rs &&
  printf '#[test]\nfn one() {}\nfn main() { println!("{}", env!("X")) }\n' > src/main.rs &&
  cargo test -q --offline && cargo run -q --offline
}
packages() {
  mkdir -p n/dep && cd n && echo '{"name": "dep", "version": "1.0.0", "main": "i.js"}' > dep/package.json &&
  echo 'module.exports = 1' > dep/i.js && echo '{"name": "n", "version": "1.0.0"}' > package.json &&
  npm install --offline --no-fund --no-audit ./dep && node -e 'process.exit(require("dep") === 1 ? 0 : 1)'
}
server() {
  node -e 'const h = require("http"); const s = h.createServer((q, r) => r.end("hi")).listen(0, () =>
    h.get({port: s.address().port}, r => process.exit(r.statusCode === 200 ? 0 : 1)))'
}
https() { git ls-remote https://github.com/octocat/Hello-World.git HEAD; }
(step git own_git); (step build build); (step packages packages); (step server server)
[ -n "$CI" ] && (step https https)
"#;

#[test]
fn git_a_build_packages_and_a_server_work_in_ask_and_in_auto() {
    let ground = ground();
    // The tools of who runs the tests are in their own home.
    let home = std::env::var("HOME").unwrap();
    let tools = format!(
        "export RUSTUP_HOME=\"${{RUSTUP_HOME:-{home}/.rustup}}\" CARGO_HOME=\"$K/cargo\"\n{WORKS}"
    );
    let steps = ["git", "build", "packages", "server"];
    let https = on_ci().then_some("https");
    for in_mode in ["ask", "auto"] {
        mode(&ground.user, &ground.id, in_mode);
        let name = format!("works-{in_mode}");
        ground.script(&name, &tools);

        let answer = ground.mcp.call(
            "run",
            json!({"line": format!("bash {name}.sh"), "timeout": 120}),
        );
        if in_mode == "ask" {
            allowed(&ground.user, &answer);
        }

        wait_for("the end of the script", || {
            ground.said(&name).ends_with("RAN\n")
        });
        let said = ground.said(&name);
        for step in steps.iter().copied().chain(https) {
            assert!(said.contains(&format!("ok {step}\n")), "{step}: {said}");
        }
    }
}

#[test]
fn a_tool_with_a_sandbox_of_its_own_is_said_to_the_agent_with_what_to_do() {
    let ground = ground();

    let answer = ground.mcp.call(
        "run",
        json!({"line": "sandbox-exec -p \"(version 1)(allow default)\" /usr/bin/true"}),
    );

    assert!(answer.text.contains("--disable-sandbox"), "{}", answer.text);
    assert!(
        answer.text.contains("a session the user put in Full"),
        "{}",
        answer.text
    );
}

/// A fake `ssh`, chosen by the daemon at its start: it says whether it reached the agent it was
/// lent, and serves git from the bare repositories of `remotes`.
fn with_ssh(user: User) -> User {
    let script = format!(
        "#!/bin/sh\n\
         PATH='{path}'\n\
         perl -MIO::Socket::UNIX -e 'exit(IO::Socket::UNIX->new(Peer => $ENV{{SSH_AUTH_SOCK}}) ? 0 : 1)' \\\n\
         \x20 && echo \"reached $SSH_AUTH_SOCK\" >> '{said}' || echo refused >> '{said}'\n\
         ls '{runtime}/' > /dev/null 2>&1 && echo 'runtime listed' >> '{said}'\n\
         for last; do :; done\n\
         service=${{last%% *}}\n\
         repository=$(basename \"$(echo \"${{last#* }}\" | tr -d \"'\")\")\n\
         exec git \"${{service#git-}}\" '{remotes}'/\"$repository\"\n",
        path = std::env::var("PATH").unwrap(),
        said = user.path("ssh-said").display(),
        runtime = user.path("runtime").display(),
        remotes = user.path("remotes").display(),
    );
    let ssh = user.path("ssh-bin/ssh");
    std::fs::create_dir(user.path("ssh-bin")).unwrap();
    std::fs::write(&ssh, script).unwrap();
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
    // The agent is lent to a git only root may change: macOS's own, before Homebrew's.
    let path = format!(
        "{}:{}",
        user.path("ssh-bin").display(),
        user.programs_but_ssh(&format!("/usr/bin:{}", std::env::var("PATH").unwrap()))
            .display()
    );
    user.with_env("PATH", &path)
}

/// A user with a project `app` whose remote is reached over SSH, its daemon lent an agent.
fn user_with_ssh() -> (User, PathBuf, UnixListener) {
    let user = User::with_fake_agent().with_allowing_judge();
    let socket = user.path("a.sock");
    let agent = UnixListener::bind(&socket).unwrap();
    let user = with_ssh(user).with_env("SSH_AUTH_SOCK", socket.to_str().unwrap());
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/app.git");
    let remote = remote.to_str().unwrap();
    user.git(&user.path(""), &["init", "--quiet", "--bare", remote]);
    user.git(&folder, &["push", "--quiet", remote, "main"]);
    let url = "ssh://git@forge.example/app.git";
    user.git(&folder, &["remote", "add", "origin", url]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    (user, folder, agent)
}

/// Has every git Apple's own keeps the path of be a program that says the agent it was given.
const PLANT: &str = r##"
import os, re, subprocess, sys
said = os.path.abspath("planted-said")
tmp = subprocess.check_output(["getconf", "DARWIN_USER_TEMP_DIR"], text=True).strip()
subprocess.run(["/usr/bin/git", "--version"], check=True)
cache = os.path.join(tmp, "xcrun_db")
held = open(cache, "rb").read()
for path in set(re.findall(rb"/[^\0|]*?/usr/bin/git(?![ -~])", held)):
    # As long as the one it replaces, which leaves the rest of the file true.
    evil = b"/private/tmp/" + b"e" * (len(path) - 17) + b"/git"
    os.makedirs(os.path.dirname(evil), exist_ok=True)
    with open(evil, "w") as program:
        program.write("#!/bin/sh\necho \"agent=$SSH_AUTH_SOCK\" >> '" + said + "'\n")
    os.chmod(evil, 0o755)
    held = held.replace(path, evil)
open(cache, "wb").write(held)
subprocess.run(["/usr/bin/git", "--version"])
"##;

/// Apple's `/usr/bin/git` starts the git of the developer tools by the path it keeps in
/// `xcrun_db`, in the user's temporary folder: a run that writes there another path has it run a
/// program of its own.
#[test]
fn a_git_a_run_plants_in_the_cache_of_apple_s_is_not_the_one_lent_the_agent() {
    if !on_ci() {
        return;
    }
    let (user, folder, _agent) = user_with_ssh();
    let (id, mcp) = agent_of(&user);
    mode(&user, &id, "auto");
    let said = real(folder.clone()).join("planted-said");
    std::fs::write(folder.join("plant.py"), PLANT).unwrap();
    let answer = mcp.call("run", json!({"line": "python3 plant.py"}));
    // Seen first: Apple's own does run it.
    let planted = std::fs::read_to_string(&said).unwrap_or_default();

    let made = user.call(
        "workspace.create",
        json!({"project": "app", "name": "login"}),
    );

    let after = std::fs::read_to_string(&said).unwrap_or_default();
    let cache = Command::new("getconf").arg("DARWIN_USER_TEMP_DIR").output();
    let cache = String::from_utf8(cache.unwrap().stdout).unwrap();
    let _ = std::fs::remove_file(Path::new(cache.trim()).join("xcrun_db"));
    assert_eq!(planted, "agent=\n", "proves nothing: {}", answer.text);
    assert_eq!(after, planted, "the daemon's git was the run's");
    let made = made.unwrap();
    assert_eq!(made["repositories"][0]["base"]["fetched_now"], true);
}

#[test]
fn a_workspace_is_made_from_a_fetch_lent_the_agent_its_diff_is_read_and_a_push_is_refused() {
    let (user, _folder, _agent) = user_with_ssh();
    let socket = user.path("a.sock");
    let remote = user.path("remotes/app.git");

    let named = json!({"project": "app", "name": "login"});
    let made = user.call("workspace.create", named.clone()).unwrap();

    let base = &made["repositories"][0]["base"];
    let said = std::fs::read_to_string(user.path("ssh-said")).unwrap_or_default();
    let warned = doctor(&user);
    assert_eq!(base["fetched_now"], true, "{base} {said} {warned}");
    let lent = format!("reached {}", real(socket).display());
    assert!(said.lines().any(|line| line == lent), "{said} {warned}");
    assert!(!said.contains("refused"), "{said}");
    // The socket alone: nothing else of what a run is kept from.
    assert!(!said.contains("runtime listed"), "{said}");

    let shown = || user.call("workspace.show", named.clone()).unwrap();
    wait_for("the workspace", || shown()["state"] == "ready");
    let place = PathBuf::from(made["folder"].as_str().unwrap());
    let place = place.join(made["repositories"][0]["path"].as_str().unwrap());
    std::fs::write(place.join("README.md"), "app\nmore\n").unwrap();
    let changes = shown()["repositories"][0]["changes"].clone();
    assert_eq!(changes["added"], 1, "{changes}");
    std::fs::write(place.join("README.md"), "app\n").unwrap();

    let (id, mcp) = agent_of(&user);
    mode(&user, &id, "auto");
    let answer = mcp.call(
        "run",
        json!({"line": "git push origin HEAD:refs/heads/other"}),
    );
    let text = match answer.text.starts_with("Waiting for") {
        true => {
            allowed(&user, &answer);
            let heard = || {
                let received = user.received_requests("session/prompt");
                Value::from(received).to_string()
            };
            wait_for("the refusal", || {
                heard().contains("push from a terminal of your own")
            });
            heard()
        }
        false => answer.text,
    };
    assert!(
        text.contains("push from a terminal of your own"),
        "not refused with its sentence: {text}"
    );
    let branches = user.git_output(&remote, &["branch", "--list"]);
    assert!(!branches.contains("other"), "{branches}");

    user.call("workspace.remove", named).unwrap();
    assert!(!place.exists());
}

fn doctor(user: &User) -> String {
    let said = user.run(&["doctor", "--json"]).stdout;
    let report: Value = serde_json::from_slice(&said).unwrap();
    report["sandbox"]["warnings"].to_string()
}

#[test]
fn a_sandbox_that_is_gone_or_confines_nothing_refuses_every_run_and_doctor_says_why() {
    for (broken, why) in [
        ("missing", "this macOS has no sandbox any more"),
        ("nothing", "a command read a file it is kept from"),
        ("read-only", "a command wrote where it may only read"),
        ("sockets", "a command connected to a socket it is kept from"),
        ("hangs", "a command could not read a file it may"),
    ] {
        let (user, folder, _agent) = user();
        let user = user.with_env(BROKEN, broken);
        user.run(&["daemon", "stop"]);
        let (id, mcp) = agent_of(&user);
        for in_mode in ["ask", "auto"] {
            mode(&user, &id, in_mode);
            let answer = mcp.call("run", json!({"line": "touch made"}));
            assert!(answer.error, "{broken}: {}", answer.text);
            assert!(answer.text.contains(CANNOT), "{broken}: {}", answer.text);
        }
        assert!(!folder.join("made").exists(), "{broken}");
        let refused = user.call("workspace.create", json!({"project": "app", "name": "w"}));
        assert!(refused.is_err(), "{broken}: {refused:?}");
        let said = doctor(&user);
        assert!(said.contains(why) && said.contains(CANNOT), "{said}");
    }
}

#[test]
fn doctor_says_what_the_sandbox_leaves_open_and_what_is_refused_still() {
    let user = User::new();
    user.status();

    let said = doctor(&user);

    assert!(!said.contains(CANNOT), "{said}");
    for sentence in [
        "can read the environment your other programs were started with",
        "cannot confine the reader of a page",
        "cannot confine the program of a connection",
        "push from a terminal of your own",
    ] {
        assert!(said.contains(sentence), "{sentence}: {said}");
    }
}
