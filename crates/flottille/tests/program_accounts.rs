//! What the daemon knows of each program's accounts and of who needs it (#2702, `docs/agents.md`,
//! "Accounts"), by one rule for every provider: an account's shown name, the limits last said of each,
//! the sign-in of an added one, and the projects and the bots that need a program. The agents are fake
//! ACP agents, the programs of a sign-in fakes, every folder a temporary one and every login invented.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// Each provider, the first account's folder and the file a folder holds once signed in.
const PROGRAMS: [(&str, &str, &str); 3] = [
    ("claude", "home/.claude", ".credentials.json"),
    ("opencode", "data", "opencode/auth.json"),
    ("codex", "home/.codex", "auth.json"),
];

/// What every sign-in file of these tests holds: said nowhere.
const LOGIN: &str = "invented-login-of-an-account";

const WEEK: u64 = 10_080;

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The three providers enabled, each a fake agent signed in on its first account, and a project `app`.
fn user() -> User {
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.write_providers(
        "[claude]\nenabled = true\n[opencode]\nenabled = true\n[codex]\nenabled = true\n",
    );
    for (_, folder, file) in PROGRAMS {
        login(&user, folder, file);
    }
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

/// A folder signed in, its file one nobody may read.
fn login(user: &User, folder: &str, file: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = user.path(folder);
    let file = folder.join(file);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, LOGIN).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    folder
}

fn add(user: &User, provider: &str, name: &str, folder: &str) -> Result<Value, (String, String)> {
    user.call(
        "provider.add_account",
        json!({"provider": provider, "name": name, "folder": user.path(folder)}),
    )
}

/// The account `Work` of `provider`, signed in.
fn work(user: &User, provider: &str, file: &str) {
    let folder = format!("{provider}-work");
    login(user, &folder, file);
    add(user, provider, "Work", &folder).unwrap();
}

fn activate(user: &User, provider: &str, name: &str) {
    let asked = json!({"provider": provider, "name": name});
    user.call("provider.set_account", asked).unwrap();
}

fn show_as(
    user: &User,
    provider: &str,
    name: &str,
    shown: &str,
) -> Result<Value, (String, String)> {
    user.call(
        "provider.rename_account",
        json!({"provider": provider, "name": name, "shown": shown}),
    )
}

/// The account `name` of `provider`, as `provider.list` gives it.
fn account(user: &User, provider: &str, name: &str) -> Value {
    let listed = user.call("provider.list", json!({})).unwrap();
    let providers = listed["providers"].as_array().unwrap();
    let of = providers.iter().find(|p| p["name"] == provider).unwrap();
    let accounts = of["accounts"].as_array().unwrap();
    let found = accounts.iter().find(|account| account["name"] == name);
    found
        .unwrap_or_else(|| panic!("no {name} of {provider}"))
        .clone()
}

/// A session of `provider` at rest after `message`: its account, by its name.
fn session(user: &User, provider: &str, message: &str) -> String {
    let asked =
        json!({"project": "app", "message": message, "provider": provider, "gate_mode": "full"});
    let started = user.call("agent.start", asked).unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let agent = || user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone();
    eventually("its turn", || {
        let sent = user.provider_received(provider).iter().any(|entry| {
            entry["received"]["method"] == "session/prompt"
                && entry["received"].to_string().contains(message)
        });
        sent && agent()["state"] == "idle"
    });
    agent()["account"].as_str().unwrap().to_owned()
}

fn restart(user: &User) {
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// A turn whose agent says the windows of its account.
fn says(message: &str, windows: &Value) -> Value {
    json!({"when": message, "do": [
        {"update": {"sessionUpdate": "session_info_update",
            "_meta": {"flottille": {"limits": windows}}}},
        {"say": "Done."}]})
}

fn events(user: &User, name: &str) -> Vec<Value> {
    let all = user
        .watch(&["--after", "0"])
        .within(Duration::from_millis(1500));
    all.into_iter()
        .filter(|event| event["name"] == name)
        .map(|event| event["data"].clone())
        .collect()
}

#[test]
fn an_account_is_shown_by_another_name_and_known_by_its_first_one() {
    let user = user();
    for (provider, _, file) in PROGRAMS {
        work(&user, provider, file);
        assert!(account(&user, provider, "Work").get("shown").is_none());

        let answer = show_as(&user, provider, "Work", " Studio ").unwrap();
        assert_eq!(answer["accounts"][1]["shown"], "Studio", "{answer}");
        show_as(&user, provider, "Default", "Personal").unwrap();

        // Every place that names it still says its first name, which alone is taken for it.
        assert!(
            user.call(
                "provider.set_account",
                json!({"provider": provider, "name": "Studio"})
            )
            .is_err()
        );
        activate(&user, provider, "Work");
        let message = format!("hello {provider}");
        assert_eq!(session(&user, provider, &message), "Work");
        let made = user
            .call(
                "bot.create",
                json!({"name": provider, "look": {"colour": "#3b82f6"},
                    "models": {"bot_provider": provider}}),
            )
            .unwrap();
        let bot = made["bot"]["id"].clone();
        user.call("bot.set", json!({"bot": bot, "account": "Work"}))
            .unwrap();
        let shown = user.call("bot.show", json!({"bot": bot})).unwrap()["bot"].clone();
        assert_eq!(shown["account"], "Work");
        assert_eq!(shown["accounts"][1]["name"], "Work", "{shown}");
        assert_eq!(shown["accounts"][1]["shown"], "Studio", "{shown}");
    }
    let stats = user.call("usage.stats", json!({"by": "account"})).unwrap();
    assert!(!stats.to_string().contains("Studio"), "{stats}");
    let said = events(&user, "provider.accounts_changed");
    assert!(
        said.iter()
            .any(|data| data["accounts"][1]["shown"] == "Studio"),
        "{said:?}"
    );
    // A build of before still reads the file: nothing it does not know is in it.
    let file = std::fs::read_to_string(user.path("config/flottille/providers.toml")).unwrap();
    assert!(!file.contains("Studio"), "{file}");

    restart(&user);

    for (provider, ..) in PROGRAMS {
        assert_eq!(account(&user, provider, "Work")["shown"], "Studio");
        assert_eq!(account(&user, provider, "Default")["shown"], "Personal");
        // No name goes back to the first one.
        show_as(&user, provider, "Work", "").unwrap();
        assert!(account(&user, provider, "Work").get("shown").is_none());
    }
}

#[test]
fn two_accounts_of_a_program_never_show_the_same_name() {
    let user = user();
    for (provider, ..) in PROGRAMS {
        for name in ["Work", "Home"] {
            add(&user, provider, name, &format!("{provider}-{name}")).unwrap();
        }
        // Another program's may.
        show_as(&user, provider, "Work", "Studio").unwrap();
        // One shown already, the name another is known by, and the one the first is shown by.
        for taken in ["Studio", "studio", "Work", "Default", "First account"] {
            let (code, why) = show_as(&user, provider, "Home", taken).unwrap_err();
            assert_eq!(code, "refused", "{taken}: {why}");
            assert!(why.contains("already"), "{taken}: {why}");
        }
        let (code, _) = show_as(&user, provider, "Home", "two\nlines").unwrap_err();
        assert_eq!(code, "refused");
        // Nor is one added under it.
        let (code, why) = add(&user, provider, "Studio", &format!("{provider}-new")).unwrap_err();
        assert_eq!(code, "refused");
        assert!(why.contains("already"), "{why}");
        let (code, _) = show_as(&user, provider, "Nobody", "Me").unwrap_err();
        assert_eq!(code, "not-found");

        // Removed, its shown name goes with it: another may take its first one.
        let removed = json!({"provider": provider, "name": "Work"});
        user.call("provider.remove_account", removed).unwrap();
        show_as(&user, provider, "Home", "Studio").unwrap();
        add(&user, provider, "Work", &format!("{provider}-again")).unwrap();
        assert!(account(&user, provider, "Work").get("shown").is_none());
    }
}

#[test]
fn the_limits_last_said_of_every_account_are_kept_with_when() {
    let user = user();
    let resets = now() + 3 * 3_600_000;
    let short = json!({"minutes": 300, "used_percent": 67, "resets_at": resets});
    let week = json!({"minutes": WEEK, "used_percent": 31, "resets_at": resets + 86_400_000});
    let first = json!([short, week]);
    // A plan with a single limit.
    let alone = json!([{"minutes": WEEK, "used_percent": 22, "resets_at": resets + 86_400_000}]);
    let before = now();
    for (provider, _, file) in PROGRAMS {
        user.provider_script(
            provider,
            json!({"turns": [says("on the first", &first), says("on the other", &alone)]}),
        );
        work(&user, provider, file);
        for name in ["Default", "Work"] {
            let account = account(&user, provider, name);
            assert!(account.get("limits").is_none(), "{account}");
            assert!(account.get("limits_at").is_none(), "{account}");
        }
        session(&user, provider, "on the first");
        activate(&user, provider, "Work");
        session(&user, provider, "on the other");
    }
    let check = || {
        for (provider, ..) in PROGRAMS {
            for (name, windows) in [("Default", &first), ("Work", &alone)] {
                let account = account(&user, provider, name);
                assert_eq!(&account["limits"], windows, "{provider}: {account}");
                let at = account["limits_at"].as_u64().unwrap();
                assert!((before..=now()).contains(&at), "{provider}: {account}");
            }
        }
    };
    check();

    restart(&user);
    check();

    // What has reset since says nothing any more; when it was said stays.
    user.call("test.advance", json!({"ms": 4 * 3_600_000}))
        .unwrap();
    for (provider, ..) in PROGRAMS {
        let first = account(&user, provider, "Default");
        assert_eq!(first["limits"], json!([week]), "{first}");
        assert!(first["limits_at"].is_u64(), "{first}");
    }
    // An account removed takes its own away: another may have its name.
    for (provider, ..) in PROGRAMS {
        activate(&user, provider, "Default");
        let asked = json!({"provider": provider, "name": "Work"});
        for agent in user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
        {
            if agent["provider"] == provider && agent["account"] == "Work" {
                user.call("agent.stop", json!({"agent": agent["id"]}))
                    .unwrap();
            }
        }
        eventually("it is removed", || {
            user.call("provider.remove_account", asked.clone()).is_ok()
        });
        add(&user, provider, "Work", &format!("{provider}-again")).unwrap();
        assert!(
            account(&user, provider, "Work").get("limits_at").is_none(),
            "{provider}"
        );
    }
}

/// A window whose reset nobody said is not told for ever.
#[test]
fn a_limit_with_no_reset_said_is_forgotten_once_its_length_has_passed() {
    let user = user();
    let windows = json!([{"minutes": 300, "used_percent": 100, "resets_at": null}]);
    for (provider, ..) in PROGRAMS {
        user.provider_script(provider, json!({"turns": [says("hello", &windows)]}));
        session(&user, provider, "hello");
        assert_eq!(account(&user, provider, "Default")["limits"], windows);
    }

    assert!(user.run(&["daemon", "stop"]).status.success());
    rusqlite::Connection::open(user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute(
            "UPDATE provider_accounts SET limits_at = limits_at - 5 * 3600000",
            [],
        )
        .unwrap();
    user.status();

    for (provider, ..) in PROGRAMS {
        let account = account(&user, provider, "Default");
        assert!(account.get("limits").is_none(), "{account}");
        assert!(account["limits_at"].is_u64(), "{account}");
    }
}

fn row(user: &User, asked: Value, program: &str) -> Value {
    let listed = user.call("signin.list", asked).unwrap();
    let programs = listed["programs"].as_array().unwrap();
    let found = programs.iter().find(|row| row["program"] == program);
    found.unwrap().clone()
}

#[test]
fn each_program_says_the_projects_and_the_bots_that_need_it() {
    let user = user();
    let project = |name: &str, rest: &str| {
        let folder = user.path(&format!("work/{name}"));
        std::fs::create_dir_all(&folder).unwrap();
        user.write_project_file(name, &format!("folder = \"{}\"\n{rest}", folder.display()));
    };
    project(
        "shop",
        "provider = \"codex\"\n\n[[repositories]]\npath = \"api\"\nforge = { kind = \"github\", \
         repository = \"acme/api\" }\n\n[[repositories]]\npath = \"web\"\nforge = { kind = \
         \"github\", repository = \"acme/web\" }\n\n[tracker]\nkind = \"jira\"\nsite = \
         \"example.atlassian.net\"\nprojects = [\"ABC\"]\n",
    );
    project(
        "recipes",
        "\n[[repositories]]\npath = \".\"\nforge = { kind = \"bitbucket-cloud\", repository = \
         \"acme/recipes\" }\n",
    );
    let bot = |name: &str, models: Value| {
        let made = user
            .call(
                "bot.create",
                json!({"name": name, "look": {"colour": "#3b82f6"}, "models": models}),
            )
            .unwrap();
        json!({"id": made["bot"]["id"], "name": name})
    };
    let ada = bot("Ada", json!({"bot_provider": "claude"}));
    let nova = bot(
        "Nova",
        json!({"bot_provider": "claude", "sessions_provider": "opencode",
            "helpers_provider": "codex"}),
    );

    // Whether its checks ran or not, and of one asked alone: none of the programs is here.
    for asked in [json!({}), json!({"checked": false})] {
        let needs = |program: &str| row(&user, asked.clone(), program)["needed_by"].clone();
        assert_eq!(
            needs("claude"),
            json!({"projects": [], "bots": [ada, nova]})
        );
        assert_eq!(needs("opencode"), json!({"projects": [], "bots": [nova]}));
        assert_eq!(
            needs("codex"),
            json!({"projects": ["shop"], "bots": [nova]})
        );
        assert_eq!(needs("gh"), json!({"projects": ["shop"], "bots": []}));
        assert_eq!(needs("acli"), json!({"projects": ["shop"], "bots": []}));
        assert_eq!(needs("bkt"), json!({"projects": ["recipes"], "bots": []}));
        assert_eq!(needs("glab"), json!({"projects": [], "bots": []}));
    }
    let gh = row(&user, json!({"program": "gh"}), "gh");
    assert_eq!(gh["found"], false, "{gh}");
    assert_eq!(gh["needed_by"]["projects"], json!(["shop"]), "{gh}");

    // A bot gone needs nothing, said at once.
    user.call("bot.remove", json!({"bot": nova["id"]})).unwrap();
    let opencode = row(&user, json!({}), "opencode");
    assert_eq!(opencode["needed_by"]["bots"], json!([]), "{opencode}");
}

/// Programs of a sign-in, each with an added account `Work` that is not signed in yet.
fn signing() -> User {
    let user = User::new().with_sign_in_programs(&["claude", "codex", "gh"]);
    for program in ["claude", "codex"] {
        user.sign_in_script(program, json!({"signed_in": false}));
    }
    // OpenCode has no fake of its sign-in: it is never run, only found.
    std::os::unix::fs::symlink(
        common::program("true"),
        user.path("sign-in-bin").join("opencode"),
    )
    .unwrap();
    for (provider, ..) in PROGRAMS {
        add(&user, provider, "Work", &format!("{provider}-work")).unwrap();
    }
    user
}

fn step(user: &User, method: &str, program: &str) -> Result<Value, (String, String)> {
    let asked = json!({"program": program, "account": "Work"});
    user.call(method, asked)
}

#[test]
fn an_added_account_is_signed_in_as_the_first_one_is() {
    let user = signing();
    for (program, _, file) in PROGRAMS {
        let folder = user.path(&format!("{program}-work"));
        if program == "opencode" {
            // Its own sign-in asks its questions in a terminal, for the first account as for this one.
            let (code, why) = step(&user, "signin.start", program).unwrap_err();
            assert_eq!(code, "refused");
            let line = format!("XDG_DATA_HOME={} opencode auth login", folder.display());
            assert!(why.contains(&line), "{why}");
            continue;
        }
        let started = step(&user, "signin.start", program).unwrap();
        assert_eq!(started["account"], "Work", "{started}");
        assert_eq!(started["running"], true, "{started}");
        assert_eq!(started["address"], "https://login.example.test/device");
        let record = user.sign_in_record(program);
        assert_eq!(record[0]["keeps"], json!(folder.join(file)), "{record:?}");
        // It is that account's, and the first one's row does not say it runs.
        assert_eq!(account(&user, program, "Work")["signing_in"], true);
        let first = account(&user, program, "Default");
        assert!(first.get("signing_in").is_none(), "{first}");
        assert_eq!(row(&user, json!({}), program)["running"], false);

        match started["asks_code"] == true {
            true => {
                let asked = json!({"program": program, "account": "Work", "code": "a-code"});
                user.call("signin.code", asked).unwrap();
            }
            false => user.approve_sign_in(program),
        }

        eventually("it is signed in", || {
            let work = account(&user, program, "Work");
            work["signed_in"] == true && work.get("signing_in").is_none()
        });
        assert_eq!(account(&user, program, "Default")["signed_in"], false);
        assert_eq!(row(&user, json!({}), program)["signed_in"], false);
        eventually("it is said", || {
            events(&user, "signin.changed").contains(
                &json!({"program": program, "host": null, "account": "Work", "state": "signed_in"}),
            )
        });

        let out = step(&user, "signin.sign_out", program).unwrap();
        assert_eq!(out["signed_in"], false, "{out}");
        assert_eq!(account(&user, program, "Work")["signed_in"], false);
    }
    let nobody = json!({"program": "codex", "account": "Nobody"});
    let (code, _) = user.call("signin.start", nobody).unwrap_err();
    assert_eq!(code, "not-found");
    // A forge's program has none.
    let (code, _) = step(&user, "signin.start", "gh").unwrap_err();
    assert_eq!(code, "invalid-params");
}

#[test]
fn a_sign_in_of_an_account_is_stopped_alone_and_with_its_account() {
    let user = signing();
    for program in ["claude", "codex"] {
        user.call("signin.start", json!({"program": program}))
            .unwrap();
        step(&user, "signin.start", program).unwrap();

        step(&user, "signin.cancel", program).unwrap();
        eventually("it is stopped", || {
            account(&user, program, "Work").get("signing_in").is_none()
        });
        assert_eq!(row(&user, json!({}), program)["running"], true);

        step(&user, "signin.start", program).unwrap();
        let pid = user.sign_in_record(program)[2]["pid"].clone();
        user.call(
            "provider.remove_account",
            json!({"provider": program, "name": "Work"}),
        )
        .unwrap();
        eventually("it ends with its account", || {
            !std::path::Path::new(&format!("/proc/{pid}")).exists()
        });
    }
}

#[test]
fn no_sign_in_file_is_read_only_looked_for() {
    let user = user();
    for (provider, _, file) in PROGRAMS {
        work(&user, provider, file);
        show_as(&user, provider, "Work", "Studio").unwrap();
        for name in ["Default", "Work"] {
            // Nobody may read either: it is signed in all the same.
            assert_eq!(account(&user, provider, name)["signed_in"], true);
        }
        activate(&user, provider, "Work");
        session(&user, provider, "hello");
    }
    row(&user, json!({}), "claude");
    let kept = std::fs::read(user.path("state/flottille/flottille.db")).unwrap();
    assert!(!String::from_utf8_lossy(&kept).contains(LOGIN));
    let said = user
        .watch(&["--after", "0"])
        .within(Duration::from_millis(1500));
    assert!(said.iter().all(|event| !event.to_string().contains(LOGIN)));
}
