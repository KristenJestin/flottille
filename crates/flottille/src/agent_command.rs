//! `flottille agent` and `flottille doctor`: starting a Claude agent, writing to it, reading it
//! and stopping it, and what the machine needs for one (`docs/agents.md`, `docs/cli.md`).

use std::process::ExitCode;

use clap::Subcommand;
use flottille_core::paths::Paths;
use flottille_core::protocol::{AgentName, AgentRename, AgentRun, AgentSend};
use serde_json::Value;

use crate::chat;
use crate::client::Client;
use crate::follow::{Turn, follow};
use crate::providers;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Subcommand)]
pub enum AgentAction {
    /// Start a root Claude agent in a project with a first message, and return at once
    Start {
        project: String,
        message: String,
        /// The workspace it works in (default: the project folder itself)
        #[arg(long)]
        workspace: Option<String>,
        /// The provider it runs on (default: the project's)
        #[arg(long)]
        provider: Option<String>,
        /// The provider's account, by the name it is shown by (default: the active one)
        #[arg(long)]
        account: Option<String>,
        /// The model (default: the project's, else the provider's); never replaced by another
        #[arg(long)]
        model: Option<String>,
        /// The model's effort (default: its own)
        #[arg(long)]
        effort: Option<String>,
        /// Its role: lead (default) or worker
        #[arg(long)]
        role: Option<String>,
        /// The session's mode from its first message: ask, auto or full (default: the one set for
        /// new sessions, Auto unless set)
        #[arg(long)]
        mode: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Write to a root agent
    Send {
        agent: String,
        message: String,
        /// Print the reply as it streams, until the turn that plays the message ends
        #[arg(long, short)]
        follow: bool,
        /// When the agent's prompt cache expired, compact it before sending, whatever the setting
        #[arg(long, conflicts_with = "no_compact")]
        compact: bool,
        /// When the agent's prompt cache expired, send to its session as it is, whatever the
        /// setting
        #[arg(long)]
        no_compact: bool,
        /// Print the answer (with --follow, once the turn ended)
        #[arg(long)]
        json: bool,
    },
    /// Answer a question a root agent asked you: one answer per question of its ask
    Answer {
        agent: String,
        /// The ask's number, as `flottille inbox` gives it (default: its oldest open one)
        #[arg(long, value_name = "N")]
        question: Option<u64>,
        /// `<n>=<text>`, the answer to its question n (from 1), once per question; the answer
        /// to a single question is the whole text, with no number
        #[arg(long, value_name = "N=TEXT", required = true)]
        answer: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Take back a message you wrote to a root agent that still waits for it: it never reads it
    Unqueue {
        agent: String,
        /// The message's delivery: `agent send --json` and `agent tree --json` give it
        delivery: String,
        #[arg(long)]
        json: bool,
    },
    /// Hand a root agent a message that waits, at once: its turn is cancelled and this message
    /// is its next prompt, ahead of the other waiting ones
    SendNow {
        agent: String,
        /// The message's delivery: `agent send --json` and `agent tree --json` give it
        delivery: String,
        #[arg(long)]
        json: bool,
    },
    /// Talk to a root agent from the terminal: each line you type is sent, and the reply streams
    Chat { agent: String },
    /// A page of an agent's conversation: any agent of a tree
    Read {
        agent: String,
        /// Read what follows this event number
        #[arg(long, value_name = "N")]
        after: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// The last messages of a session or a bot, oldest first: what you wrote, what it answered or
    /// told you, and what it asked you, never its steps
    Messages {
        /// Its id, or a bot's name
        agent: String,
        /// How many, 1000 at most (default: 20)
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..=1000))]
        last: Option<u32>,
        /// The last ones before this event number: the page before
        #[arg(long, value_name = "SEQ")]
        before: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Stop a root agent and its tree, the deepest first
    Stop {
        agent: String,
        #[arg(long)]
        json: bool,
    },
    /// Start an ended root again on its own session
    Resume {
        agent: String,
        #[arg(long)]
        json: bool,
    },
    /// Name a session: your title replaces the first line of its message and its agent's, and
    /// its agent can no longer change it
    Rename {
        agent: String,
        title: String,
        #[arg(long)]
        json: bool,
    },
    /// Pin a session: it stays open, never closed for inactivity (`docs/design.md` §5.7); ending
    /// it yourself still ends it
    Pin {
        agent: String,
        #[arg(long)]
        json: bool,
    },
    /// Unpin a session: it may be closed for inactivity again
    Unpin {
        agent: String,
        #[arg(long)]
        json: bool,
    },
    /// Keep for yourself a session an agent started: it becomes yours alone, its questions come
    /// to you, and there is no undo
    #[command(name = "keep", alias = "detach")]
    Detach {
        agent: String,
        #[arg(long)]
        json: bool,
    },
    /// Reload a root agent's tools: its process restarts on its conversation with the tools its
    /// role has now, once its turn ended, and it is told what changed
    ReloadTools {
        agent: String,
        #[arg(long)]
        json: bool,
    },
    /// Compact an agent's conversation now, or once its turn ended: the compactor chosen in
    /// Settings summarises it, and it goes on in a new session from its brief, the summary and its
    /// latest messages (`docs/design.md` §5.8)
    Compact {
        agent: String,
        #[arg(long)]
        json: bool,
    },
    /// Have a session go on on another account, or with another provider: at once when it waits at
    /// its usage limit, with what waited, else with its next turn. It stays the same session
    /// (`docs/agents.md`, "A change of account"). `agent show` says where it can go
    Account {
        agent: String,
        /// The provider it goes on with (claude, opencode, codex); its own by default
        #[arg(long)]
        provider: Option<String>,
        /// The provider's account, by its name: named, never chosen for you
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// What came for a session while it waits at its usage limit, the oldest first
    Waiting {
        agent: String,
        #[arg(long)]
        json: bool,
    },
    /// Set a session's mode: in ask, every call to judge comes to you; in auto, the judge you
    /// chose in Settings decides it; in full, nothing is asked: every call the gate would hold
    /// passes, what it refuses stays refused, and a command it runs is unconfined, as yours
    /// (`docs/design.md` §7)
    Mode {
        agent: String,
        /// ask, auto or full
        mode: String,
        #[arg(long)]
        json: bool,
    },
    /// Change a session's model and effort between turns: set before its next prompt (the
    /// provider is changed by `agent account`; a model or an effort it does not offer is refused)
    Options {
        agent: String,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        effort: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// The agents, of every project or of one
    List {
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// The tree of an agent's root, each agent before its children, and what each does
    Tree {
        agent: String,
        #[arg(long)]
        json: bool,
    },
    /// Start a root Claude agent as `start` does, and print its reply to the first message
    Run {
        project: String,
        message: String,
        /// The workspace it works in (default: the project folder itself)
        #[arg(long)]
        workspace: Option<String>,
        /// The provider it runs on (default: the project's)
        #[arg(long)]
        provider: Option<String>,
        /// The provider's account, by the name it is shown by (default: the active one)
        #[arg(long)]
        account: Option<String>,
        /// The model (default: the project's, else the provider's); never replaced by another
        #[arg(long)]
        model: Option<String>,
        /// The model's effort (default: its own)
        #[arg(long)]
        effort: Option<String>,
        /// Print the agent, as `agent show --json` does, once its turn ended
        #[arg(long)]
        json: bool,
    },
    /// An agent and its conversation
    Show {
        agent: String,
        #[arg(long)]
        json: bool,
    },
}

pub fn run(paths: &Paths, action: AgentAction) -> Result<ExitCode> {
    match action {
        AgentAction::Start {
            project,
            message,
            workspace,
            provider,
            account,
            model,
            effort,
            role,
            mode,
            json,
        } => {
            let started = Client::connect_or_start(paths)?.request(
                "agent.start",
                serde_json::to_value(AgentRun {
                    project,
                    workspace,
                    provider,
                    account,
                    model,
                    effort,
                    mode: None,
                    gate_mode: mode,
                    role,
                    message,
                    images: Vec::new(),
                    texts: Vec::new(),
                    files: Vec::new(),
                    upload: None,
                })?,
            )?;
            if json {
                println!("{started}");
            } else {
                let agent = &started["agent"];
                let id = text(agent, "id");
                println!(
                    "Started agent {id} ({}) in {}, {}.\nFollow it with `flottille agent read \
                     {id}`, or `flottille watch --after {}`.",
                    text(agent, "role"),
                    text(agent, "project"),
                    place(agent),
                    started["after"]
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Send {
            agent,
            message,
            follow: following,
            compact,
            no_compact,
            json,
        } => {
            let mut client = Client::connect_or_start(paths)?;
            let mut sent = client.request(
                "agent.send",
                serde_json::to_value(AgentSend {
                    agent: agent.clone(),
                    message,
                    images: Vec::new(),
                    texts: Vec::new(),
                    files: Vec::new(),
                    upload: None,
                    compact: (compact || no_compact).then_some(compact),
                    quotes: Vec::new(),
                    delivery: None,
                    seen: None,
                })?,
            )?;
            // Its machine is off: the message waits here, sent once that machine is back, and
            // there is no turn to follow yet.
            if let Some(why) = sent["waits"].as_str() {
                match json {
                    true => println!("{sent}"),
                    false => println!("Kept here until its machine is back: {why}."),
                }
                return Ok(ExitCode::SUCCESS);
            }
            let mut code = ExitCode::SUCCESS;
            if following {
                code = follow(
                    paths,
                    &mut client,
                    &agent,
                    sent["after"].as_u64(),
                    Turn::Sent(text(&sent, "delivery").to_owned()),
                    json,
                )?;
                // The agent as the turn left it.
                sent["agent"] = shown_agent(&mut client, &agent)?;
            }
            if json {
                println!("{sent}");
            } else if !following {
                println!(
                    "Sent to agent {agent}: it plays after the turn that runs, if one does.\n\
                     Read what follows with `flottille agent read {agent} --after {}`.",
                    sent["after"]
                );
            }
            Ok(code)
        }
        AgentAction::Answer {
            agent,
            question,
            answer,
            json,
        } => {
            let mut client = Client::connect_or_start(paths)?;
            let tree = client.request(
                "agent.tree",
                serde_json::to_value(AgentName {
                    agent: agent.clone(),
                    after: None,
                })?,
            )?;
            let open: Vec<Value> = tree["agents"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|entry| entry["agent"]["id"] == agent.as_str())
                .flat_map(|entry| entry["questions"].as_array().cloned().unwrap_or_default())
                .collect();
            let asked = match question {
                Some(n) => open.iter().find(|q| q["seq"] == n),
                None => open.first(),
            }
            .ok_or_else(|| match question {
                Some(n) => format!("question {n} of agent {agent} does not wait for an answer"),
                None => format!("agent {agent} has no question waiting for you"),
            })?;
            let questions = flottille_core::question::of(asked);
            let answers = answers_of(questions.len(), &answer)?;
            let seq = asked["seq"].as_u64().unwrap_or_default();
            let sent = client.request(
                "agent.answer",
                serde_json::json!({"agent": agent, "question": seq, "answers": answers}),
            )?;
            if json {
                println!("{sent}");
            } else {
                println!(
                    "Answered question {seq} of agent {agent}: it reads your answer after the \
                     turn that runs, if one does."
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Unqueue {
            agent,
            delivery,
            json,
        } => {
            let taken = Client::connect_or_start(paths)?.request(
                "agent.unqueue",
                serde_json::json!({"agent": agent, "delivery": delivery}),
            )?;
            if json {
                println!("{taken}");
            } else {
                println!(
                    "Took back your message {delivery} to agent {agent}: it never reads it. It said:\n{}",
                    text(&taken, "text")
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::SendNow {
            agent,
            delivery,
            json,
        } => {
            let sent = Client::connect_or_start(paths)?.request(
                "agent.send_now",
                serde_json::json!({"agent": agent, "delivery": delivery}),
            )?;
            if json {
                println!("{sent}");
            } else {
                println!(
                    "Agent {agent}: its turn is cancelled and it reads your message {delivery} next."
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Chat { agent } => chat::run(paths, &agent),
        AgentAction::Read { agent, after, json } => {
            let page = Client::connect_or_start(paths)?.request(
                "agent.read",
                serde_json::to_value(AgentName {
                    agent: agent.clone(),
                    after,
                })?,
            )?;
            if json {
                println!("{page}");
            } else {
                print!("{}", read_text(&page));
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Messages {
            agent,
            last,
            before,
            json,
        } => {
            let page = Client::connect_or_start(paths)?.request(
                "agent.messages",
                serde_json::json!({"agent": agent, "last": last, "before": before}),
            )?;
            if json {
                println!("{page}");
            } else {
                print!("{}", messages_text(&page));
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Stop { agent, json } => {
            let stopped = Client::connect_or_start(paths)?.request(
                "agent.stop",
                serde_json::to_value(AgentName { agent, after: None })?,
            )?;
            if json {
                println!("{stopped}");
            } else {
                let agent = &stopped["agent"];
                println!(
                    "Stopped agent {} and its tree; it is {} now. Its workspace stays.",
                    text(agent, "id"),
                    text(agent, "state")
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Resume { agent, json } => {
            let resumed = Client::connect_or_start(paths)?.request(
                "agent.resume",
                serde_json::to_value(AgentName { agent, after: None })?,
            )?;
            if json {
                println!("{resumed}");
            } else {
                println!(
                    "Resumed agent {} on its own session; it is {} now. Its next message starts it.",
                    text(&resumed["agent"], "id"),
                    text(&resumed["agent"], "state")
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Rename { agent, title, json } => {
            let renamed = Client::connect_or_start(paths)?.request(
                "agent.rename",
                serde_json::to_value(AgentRename { agent, title })?,
            )?;
            if json {
                println!("{renamed}");
            } else {
                println!(
                    "Renamed agent {}: \"{}\".",
                    text(&renamed, "agent"),
                    text(&renamed, "title")
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Pin { agent, json } => pin(paths, agent, true, json),
        AgentAction::Unpin { agent, json } => pin(paths, agent, false, json),
        AgentAction::Detach { agent, json } => {
            let detached = Client::connect_or_start(paths)?.request(
                "agent.detach",
                serde_json::to_value(AgentName { agent, after: None })?,
            )?;
            if json {
                println!("{detached}");
            } else {
                println!(
                    "Agent {} is yours alone now, no longer tied to agent {}: its questions come \
                     to you.",
                    text(&detached["agent"], "id"),
                    text(&detached["agent"], "detached_from")
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::ReloadTools { agent, json } => {
            let reloaded = Client::connect_or_start(paths)?.request(
                "agent.reload_tools",
                serde_json::to_value(AgentName { agent, after: None })?,
            )?;
            if json {
                println!("{reloaded}");
            } else {
                let after = match reloaded["after_turn"] == true {
                    true => ", once its turn ended",
                    false => "",
                };
                println!(
                    "Reloading the tools of agent {}: they are given at its next message{after}, \
                     which tells it what changed.",
                    text(&reloaded["agent"], "id")
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Compact { agent, json } => {
            let asked = Client::connect_or_start(paths)?.request(
                "agent.compact",
                serde_json::to_value(AgentName { agent, after: None })?,
            )?;
            if json {
                println!("{asked}");
            } else {
                let when = match asked["after_turn"] == true {
                    true => "once its turn ended",
                    false => "now",
                };
                println!(
                    "Compacting agent {} {when}: `flottille watch` says agent.compacted when its \
                     new session is ready, or agent.compaction_failed and why.",
                    text(&asked["agent"], "id")
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Account {
            agent,
            provider,
            account,
            json,
        } => {
            let mut client = Client::connect_or_start(paths)?;
            let provider = match provider {
                Some(provider) => provider,
                None => {
                    let shown =
                        client.request("agent.show", serde_json::json!({"agent": agent}))?;
                    text(&shown["agent"], "provider").to_owned()
                }
            };
            let mut asked = serde_json::json!({"agent": agent, "provider": provider});
            if let Some(account) = account {
                asked["account"] = account.into();
            }
            let answer = client.request("agent.account", asked)?;
            let on = text(&answer, "on");
            match (json, answer["changes"] == true) {
                (true, _) => println!("{answer}"),
                (false, true) => println!(
                    "Agent {agent} continues on {on}: at once when it waits at its usage limit, \
                     else with its next turn."
                ),
                (false, false) => println!("Agent {agent} stays on {on}."),
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Waiting { agent, json } => {
            let answer = Client::connect_or_start(paths)?
                .request("agent.waiting", serde_json::json!({"agent": agent}))?;
            if json {
                println!("{answer}");
                return Ok(ExitCode::SUCCESS);
            }
            let things = flottille_protocol::usage_limits::Waiting::list(&answer);
            if things.is_empty() {
                println!("Nothing waits for agent {agent}.");
            }
            for thing in things {
                let when = flottille_core::provider::on_this_clock(
                    flottille_core::store::now_ms(),
                    |clock| thing.when(clock),
                );
                println!(
                    "{}  {}: {}",
                    when.unwrap_or_default(),
                    thing.who,
                    thing.said
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Mode { agent, mode, json } => {
            let set = Client::connect_or_start(paths)?.request(
                "agent.mode",
                serde_json::json!({"agent": agent, "mode": mode}),
            )?;
            if json {
                println!("{set}");
            } else {
                println!(
                    "Agent {} is in {} mode now.",
                    text(&set["agent"], "id"),
                    text(&set["agent"], "gate_mode")
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Options {
            agent,
            model,
            effort,
            json,
        } => {
            let set = Client::connect_or_start(paths)?.request(
                "agent.options",
                serde_json::json!({"agent": agent, "model": model, "effort": effort}),
            )?;
            if json {
                println!("{set}");
            } else {
                println!(
                    "Agent {} will run on {} before its next prompt.",
                    text(&set["agent"], "id"),
                    pending_text(&set["agent"]),
                );
                if let Some(dropped) = set["dropped"].as_str() {
                    println!("{dropped}.");
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::List { project, json } => {
            let listed = Client::connect_or_start(paths)?
                .whole("agent.list", serde_json::json!({"project": project}))?;
            if json {
                println!("{listed}");
            } else {
                print!("{}", list_text(&listed));
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Tree { agent, json } => {
            let tree = Client::connect_or_start(paths)?.request(
                "agent.tree",
                serde_json::to_value(AgentName { agent, after: None })?,
            )?;
            if json {
                println!("{tree}");
            } else {
                print!("{}", tree_text(&tree));
            }
            Ok(ExitCode::SUCCESS)
        }
        AgentAction::Run {
            project,
            message,
            workspace,
            provider,
            account,
            model,
            effort,
            json,
        } => run_agent(
            paths,
            AgentRun {
                project,
                workspace,
                provider,
                account,
                model,
                effort,
                mode: None,
                gate_mode: None,
                role: None,
                message,
                images: Vec::new(),
                texts: Vec::new(),
                files: Vec::new(),
                upload: None,
            },
            json,
        ),
        AgentAction::Show { agent, json } => {
            let shown = Client::connect_or_start(paths)?.request(
                "agent.show",
                serde_json::to_value(AgentName { agent, after: None })?,
            )?;
            if json {
                println!("{shown}");
            } else {
                print!("{}", show_text(&shown));
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Starts the agent, then follows its events until its first turn ends.
fn run_agent(paths: &Paths, asked: AgentRun, json: bool) -> Result<ExitCode> {
    let mut client = Client::connect_or_start(paths)?;
    let started = client.request("agent.start", serde_json::to_value(asked)?)?;
    let agent = &started["agent"];
    let id = text(agent, "id").to_owned();
    if !json {
        println!("Agent {id}, {} in {}", text(agent, "project"), place(agent));
    }
    let code = follow(
        paths,
        &mut client,
        &id,
        started["after"].as_u64(),
        Turn::First,
        json,
    )?;
    if json {
        println!("{}", shown_agent(&mut client, &id)?);
    }
    Ok(code)
}

/// `flottille open <id>`: the window comes forward on a bot's page or on an agent's session (its
/// root's), whichever machine it runs on, or starts there when none is open.
pub fn open(paths: &Paths, asked: &str) -> Result<ExitCode> {
    let mut client = Client::connect_or_start(paths)?;
    let bots = client.whole("bot.list", serde_json::json!({}))?;
    let mut bot = crate::bot_command::named(&bots, asked, &[])?;
    let mut session = String::new();
    let mut shown = format!("the session of {asked}");
    if bot.is_none() {
        let page = client
            .request("agent.page", serde_json::json!({"agent": asked}))
            .map_err(|error| {
                let refused = error.downcast_ref::<crate::client::DaemonError>();
                match refused.is_some_and(|refused| refused.code == "not-found") {
                    true => format!("there is no bot and no session {asked}").into(),
                    false => error,
                }
            })?;
        session = text(&page, "agent").to_owned();
        // A bot's sub-agent is on its bot's page.
        bot = crate::bot_command::named(&bots, &session, &[])?;
        if let Some(machine) = page["machine"].as_str() {
            session = flottille_window::model::elsewhere_id(machine, &session);
            shown.push_str(&format!(" on {machine}"));
        }
    }
    let is_bot = bot.is_some();
    let (id, page) = match bot {
        Some((bot, name)) => (bot, format!("{name}'s page")),
        None => (session, shown),
    };
    use flottille_window::instance::Taken;
    println!(
        "{}",
        match crate::rings::open_page(paths, &id, is_bot)
            .map_err(|error| format!("the window cannot be started: {error}"))?
        {
            Taken::Shown => format!("Asked the window to show {page}."),
            Taken::Raised => format!(
                "The open window is of an earlier version, which cannot be asked for {page}: it \
                 was only asked to come to the front. Close it and run this again."
            ),
            Taken::NoWindow => format!("No window was open: started one on {page}."),
        }
    );
    Ok(ExitCode::SUCCESS)
}

/// The agent as `agent.show` gives it.
fn shown_agent(client: &mut Client, agent: &str) -> Result<Value> {
    let shown = client.request(
        "agent.show",
        serde_json::to_value(AgentName {
            agent: agent.to_owned(),
            after: None,
        })?,
    )?;
    Ok(shown["agent"].clone())
}

pub fn doctor(paths: &Paths, json: bool) -> Result<ExitCode> {
    let mut report = providers::doctor(paths);
    // A program a project's forge or tracker needs is a warning, never a failure: `ready` stays
    // the providers'.
    let programs = crate::programs::doctor(paths);
    for warning in programs
        .iter()
        .filter_map(|state| state["warning"].as_str())
    {
        report["warnings"]
            .as_array_mut()
            .expect("a list of warnings")
            .push(warning.into());
    }
    report["forges_and_trackers"] = programs.into();
    // The sandbox as the daemon has it: what confines its commands is its own state, not this
    // process's. Never a daemon started for it: one that will not start is what doctor may be run
    // to find out about. With none running, this process probes what one would find.
    // What the daemon found of the browsers its connections drive (#1763).
    let mut browsers = Vec::new();
    let sandbox = match crate::client::Client::connect(paths) {
        Ok(Some(mut client)) => {
            if let Ok(listed) = client.request("connection.list", Value::Null) {
                browsers.extend(
                    listed["connections"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|connection| {
                            let said = connection["browser_warning"].as_str()?;
                            let name = connection["name"].as_str().unwrap_or_default();
                            Some(Value::from(format!("the connection {name}: {said}")))
                        }),
                );
            }
            client
                .request("daemon.status", Value::Null)
                .map(|status| status["sandbox"].clone())
        }
        Ok(None) => {
            crate::ssh_agent::find();
            // The projects' files alone: the store is the daemon's to open.
            let work = crate::projects::Projects::open(paths)
                .map(|projects| crate::daemon::work_folders(&projects, None))
                .unwrap_or_default();
            crate::pushed::find(false, &work, None);
            let mut sandbox = crate::confine::sandbox();
            sandbox["probed"] = "no daemon running: probed by doctor".into();
            Ok(sandbox)
        }
        Err(error) => Err(error),
    };
    let warnings = report["warnings"]
        .as_array_mut()
        .expect("a list of warnings");
    match &sandbox {
        Ok(sandbox) => warnings.extend(
            sandbox["warnings"]
                .as_array()
                .into_iter()
                .flatten()
                .cloned(),
        ),
        Err(error) => warnings.push(format!("the daemon did not say its sandbox: {error}").into()),
    }
    warnings.extend(browsers);
    report["sandbox"] = sandbox.unwrap_or(Value::Null);
    if json {
        println!("{report}");
    } else {
        print!("{}", doctor_text(&report));
    }
    Ok(if report["ready"] == true {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Each provider, what it was checked for, and whether its agents can run.
fn doctor_text(report: &Value) -> String {
    let mark = |ok: bool| if ok { "ok  " } else { "MISSING" };
    let mut shown = String::new();
    for provider in report["providers"].as_array().into_iter().flatten() {
        let title = text(provider, "title");
        if provider["enabled"] != true {
            shown.push_str(&format!(
                "{title} agents cannot run: {} {}\n",
                text(provider, "name"),
                text(provider, "why")
            ));
            continue;
        }
        if let Some(command) = provider["override"].as_str() {
            shown.push_str(&format!(
                "warn {title}: its agents run {command} (FLOTTILLE_AGENT_COMMAND, for tests)\n"
            ));
        } else {
            let program = &provider["program"];
            shown.push_str(&if program["present"] == true {
                format!(
                    "{} {}: {} ({})\n",
                    mark(true),
                    text(program, "name"),
                    program["version"].as_str().unwrap_or("version unknown"),
                    text(program, "path")
                )
            } else {
                format!("{} {}: not on PATH\n", mark(false), text(program, "name"))
            });
            let login = &provider["login"];
            shown.push_str(&if login["present"] == true {
                format!("{} {title} login: {}\n", mark(true), text(login, "path"))
            } else if let Some(key) = login["api_key"].as_str() {
                format!("{} {title} login: {key} is set\n", mark(true))
            } else {
                format!(
                    "warn {title} login: no {}, and no API key\n",
                    text(login, "path")
                )
            });
        }
        let unknown: Vec<&str> = provider["check"]["unknown_features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !unknown.is_empty() {
            shown.push_str(&format!(
                "ok   {title} has features on that Flottille does not know, for information: {}\n",
                unknown.join(", ")
            ));
        }
        shown.push_str(&match provider["why"].as_str() {
            None => format!("{title} agents can run.\n"),
            Some(why) => format!(
                "{title} agents cannot run: {} {why}\n",
                text(provider, "name")
            ),
        });
    }
    let programs = report["forges_and_trackers"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    shown.push_str(&crate::programs::doctor_text(programs));
    // The part says its own warnings.
    for warning in report["warnings"].as_array().into_iter().flatten() {
        let said = warning.as_str().unwrap_or_default();
        if !programs.iter().any(|state| state["warning"] == said) {
            shown.push_str(&format!("warn {said}\n"));
        }
    }
    shown
}

/// The answers `--answer` gives, one per question of an ask of `count`: `<n>=<text>` each, or
/// for a single question the whole text, whatever it starts with.
fn answers_of(
    count: usize,
    given: &[String],
) -> std::result::Result<Vec<flottille_core::question::Answer>, String> {
    let mut answers = vec![flottille_core::question::Answer::default(); count];
    let mut given_for = vec![false; count];
    for one in given {
        let (n, text) = if count == 1 {
            (1, one.as_str())
        } else {
            one.split_once('=')
                .and_then(|(n, text)| Some((n.trim().parse::<usize>().ok()?, text)))
                .ok_or_else(|| format!("`{one}`: say which question it answers, as `1={one}`"))?
        };
        let at = n
            .checked_sub(1)
            .filter(|at| *at < count)
            .ok_or_else(|| format!("the ask has {count} questions: no question {n}"))?;
        if std::mem::replace(&mut given_for[at], true) {
            return Err(format!(
                "question {n} is answered twice: give it one `--answer`"
            ));
        }
        answers[at].text = text.trim().to_owned();
    }
    if let Some(at) = answers.iter().position(|a| a.text.is_empty()) {
        return Err(format!(
            "question {} has no answer: give `--answer {}=…`",
            at + 1,
            at + 1
        ));
    }
    Ok(answers)
}

pub(crate) fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

pub(crate) fn place(agent: &Value) -> String {
    match agent["workspace"].as_str() {
        Some(workspace) => format!("workspace {workspace}"),
        None => "main".into(),
    }
}

/// A page of a conversation, and how to read on.
fn read_text(page: &Value) -> String {
    let mut out = format!("The conversation of {}:\n", text(page, "name"));
    let lines: Vec<&str> = page["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if lines.is_empty() {
        out.push_str("(nothing after this point)\n");
    }
    for line in lines {
        out.push_str(line);
        out.push('\n');
    }
    let (id, after) = (text(page, "agent"), &page["after"]);
    if page["more"] == true {
        out.push_str(&format!(
            "More follows: flottille agent read {id} --after {after}\n"
        ));
    } else {
        out.push_str(&format!(
            "That is all for now; later, read on with `flottille agent read {id} --after {after}`.\n"
        ));
    }
    out
}

/// The last messages of a conversation, each under who wrote it and when, and how to read the ones
/// before.
fn messages_text(page: &Value) -> String {
    let messages = page["messages"].as_array().map_or(&[][..], Vec::as_slice);
    if messages.is_empty() {
        return "No message.\n".into();
    }
    let mut out = String::new();
    for message in messages {
        let kind = match text(message, "kind") {
            "message" => String::new(),
            kind => format!(", {kind}"),
        };
        out.push_str(&format!(
            "#{} {}{kind}, {}\n{}\n\n",
            message["seq"],
            text(message, "from"),
            crate::session_read::shown_date(message["at"].as_u64().unwrap_or_default()),
            text(message, "text"),
        ));
    }
    if page["more"] == true {
        out.push_str(&format!(
            "Older ones: flottille agent messages {} --before {}\n",
            text(page, "agent"),
            messages[0]["seq"]
        ));
    }
    out
}

/// The agents in short, one line each.
fn list_text(listed: &Value) -> String {
    let agents = listed["agents"].as_array().map_or(&[][..], Vec::as_slice);
    if agents.is_empty() {
        return "No agent yet: `flottille agent start` starts one.\n".into();
    }
    agents
        .iter()
        .map(|agent| format!("{}\n", agent_line(agent, None)))
        .collect()
}

/// An agent of a tree, each indented under its parent, with what it does.
fn tree_text(tree: &Value) -> String {
    tree["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| format!("{}\n", agent_line(&entry["agent"], Some(entry))))
        .collect()
}

fn agent_line(agent: &Value, entry: Option<&Value>) -> String {
    // A session's as the daemon says every client shows it; a child's, or one of a daemon of
    // before, is its own.
    let title = agent["shown_title"].as_str().or(agent["title"].as_str());
    let named = match title.filter(|title| !title.is_empty()) {
        Some(title) => format!("\"{title}\" (agent {})", text(agent, "id")),
        None => format!("agent {}", text(agent, "id")),
    };
    let mut line = format!(
        "{}{named}, {} in {}, {}, on {}",
        "  ".repeat(agent["depth"].as_u64().unwrap_or(0) as usize),
        text(agent, "role"),
        text(agent, "project"),
        place(agent),
        text(agent, "provider"),
    );
    if let Some(model) = agent["model"].as_str() {
        line.push_str(&format!(" ({model})"));
    }
    if let Some(parent) = parent_afar(agent) {
        line.push_str(&format!(", {parent}"));
    }
    match entry {
        Some(entry) => {
            line.push_str(&format!(": {}", text(entry, "doing")));
            match entry["waiting_on"].as_str() {
                Some("user") => line.push_str("; waits for the user"),
                Some(on) => line.push_str(&format!("; waits for its {on}")),
                None => {}
            }
            let questions = entry["questions"].as_array().map_or(&[][..], Vec::as_slice);
            for question in questions {
                let asked = question["question"].as_str().unwrap_or_default();
                line.push_str(&format!(
                    "; asks you: {}",
                    asked.lines().next().unwrap_or_default()
                ));
            }
            if entry["needs_user"] == true && questions.is_empty() {
                line.push_str("; a request waits for you (`flottille approvals`)");
            }
        }
        None => line.push_str(&format!(": {}", text(agent, "state"))),
    }
    line
}

/// What is said of a child an agent of another machine launched here (`launched_from`): it is
/// that agent's, whose parent it reports to, never a session of the user's.
fn parent_afar(agent: &Value) -> Option<String> {
    let from = &agent["launched_from"];
    (from["kind"] == "child").then(|| {
        format!(
            "helper of agent {} of {}",
            text(from, "agent"),
            text(from, "machine")
        )
    })
}

/// What is said of a session that did not take the tools its role gained.
pub const OUTDATED: &str = "its session runs an older list of tools than its role has now: \
    reload them (`flottille agent reload-tools`) for the new one";

/// The model and the effort an agent is to change to, as a phrase.
fn pending_text(agent: &Value) -> String {
    let pending = &agent["pending"];
    let mut parts = Vec::new();
    if let Some(model) = pending["model"].as_str() {
        parts.push(format!("model {model}"));
    }
    if let Some(effort) = pending["effort"].as_str() {
        parts.push(format!("effort {effort}"));
    }
    parts.join(" and ")
}

/// The agent, then its conversation: chunks joined, thoughts and tool calls in brief.
/// `agent pin` and `agent unpin`: `agent.pin`, and what it did in words.
fn pin(paths: &Paths, agent: String, pinned: bool, json: bool) -> Result<ExitCode> {
    let set = Client::connect_or_start(paths)?.request(
        "agent.pin",
        serde_json::json!({"agent": agent, "pinned": pinned}),
    )?;
    if json {
        println!("{set}");
    } else if pinned {
        println!(
            "Pinned agent {}: it stays open, never closed for inactivity.",
            text(&set["agent"], "id")
        );
    } else {
        println!(
            "Unpinned agent {}: it may be closed for inactivity again.",
            text(&set["agent"], "id")
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// What an agent waits for at a usage limit, in the window's words: `Usage limit reached · Weekly ·
/// resumes Sunday 27 December, 13:00`. `None` for one that does not wait.
pub fn waits_said(agent: &Value) -> Option<String> {
    let wait = flottille_protocol::usage_limits::Wait::of(&agent["quota"])?;
    flottille_core::provider::on_this_clock(flottille_core::store::now_ms(), |clock| {
        wait.said(clock)
    })
}

fn show_text(shown: &Value) -> String {
    let agent = &shown["agent"];
    let mut out = format!(
        "Agent {}: {}{}\n  project: {}, in {}\n  folder: {}\n  provider: {}\n  model: {}\n",
        text(agent, "id"),
        text(agent, "state"),
        agent["state_reason"]
            .as_str()
            .map(|r| format!(" ({r})"))
            .unwrap_or_default(),
        text(agent, "project"),
        place(agent),
        text(agent, "folder"),
        text(agent, "provider"),
        agent["taken"]["model"]
            .as_str()
            .or(agent["chosen"]["model"].as_str())
            .unwrap_or("the agent's default"),
    );
    out.push_str(&format!(
        "  effort: {}\n",
        agent["taken"]["effort"]
            .as_str()
            .or(agent["chosen"]["effort"].as_str())
            .unwrap_or("the model's default"),
    ));
    if agent["pending"]["model"].is_string() || agent["pending"]["effort"].is_string() {
        out.push_str(&format!(
            "  pending: {} (set before its next prompt)\n",
            pending_text(agent)
        ));
    }
    let places = flottille_protocol::usage_limits::Room::list(agent);
    if let Some(runs) = flottille_protocol::usage_limits::runs_said(&places) {
        out.push_str(&format!("  account: {runs}\n"));
    }
    for place in places.iter().filter(|place| place.continues) {
        let account = match place.account.as_str() {
            "" => String::new(),
            account => format!(" --account \"{account}\""),
        };
        out.push_str(&format!(
            "  can continue on {} ({}): flottille agent account {} --provider {}{account}\n",
            place.title,
            match place.used {
                Some(used) => format!("{used}% used"),
                None => "usage not known yet".to_owned(),
            },
            text(agent, "id"),
            place.provider
        ));
    }
    if let Some(parent) = parent_afar(agent) {
        out.push_str(&format!("  {parent}: only its parent writes to it\n"));
    }
    if agent["pinned"] == true {
        out.push_str("  pinned: stays open, never closed for inactivity\n");
    }
    if let Some(waits) = waits_said(agent) {
        out.push_str(&format!("  {waits}\n"));
    }
    if agent["tools_outdated"] == true {
        out.push_str(&format!("  {OUTDATED}\n"));
    }
    let mut speaking: Option<&str> = None;
    for event in shown["events"].as_array().into_iter().flatten() {
        let data = &event["data"];
        let name = event["name"].as_str().unwrap_or_default();
        let replay = if data["replay"] == true {
            " (replayed)"
        } else {
            ""
        };
        // What a compaction sends the new session again is not something the user said.
        let sent = (name == "agent.prompted").then(|| flottille_core::prompt::without_replay(data));
        if sent.as_deref() == Some("") {
            continue;
        }
        let said = match name {
            "agent.prompted" => Some(("you", sent.as_deref().unwrap_or_default())),
            "agent.user_message" => Some(("you", text(data, "text"))),
            "agent.message" => Some(("agent", text(data, "text"))),
            _ => None,
        };
        if let Some((who, said)) = said {
            if speaking != Some(who) {
                out.push_str(&format!("\n{who}{replay}: "));
                speaking = Some(who);
            }
            out.push_str(said);
            continue;
        }
        let line = match name {
            "agent.thought" => format!("(thinking) {}", text(data, "text")),
            "agent.tool_call" if data["update"] != true => {
                format!("[tool] {} {}", text(data, "title"), text(data, "status"))
            }
            "agent.permission_answered" => format!(
                "[permission] {} {}",
                text(data, "tool"),
                if data["allowed"] == true {
                    "allowed"
                } else {
                    "rejected"
                }
            ),
            "agent.turn_ended" => format!("[turn ended: {}]", text(data, "stop_reason")),
            "agent.started" => format!(
                "[process {} started, session {}]",
                data["pid"],
                text(data, "opened")
            ),
            "agent.released" => format!("[process released: {}]", text(data, "reason")),
            "agent.compacted" => "[context compacted]".into(),
            "agent.died" => "[the process died]".into(),
            "agent.failed" => format!("[failed: {}]", text(data, "reason")),
            "agent.ended" => format!("[ended: {}]", text(data, "reason")),
            "agent.resumed" => "[resumed by the user]".into(),
            "agent.options_taken" => format!(
                "[now on model {}, effort {}]",
                text(data, "model"),
                data["effort"].as_str().unwrap_or("the model's default")
            ),
            "agent.options_refused" => format!("[change refused: {}]", text(data, "reason")),
            "agent.options_replaced" => format!("[{}]", text(data, "reason")),
            _ => continue,
        };
        speaking = None;
        out.push_str(&format!("\n{line}"));
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_launched_from_another_machine_is_said_as_a_child_by_the_cli() {
        let agent = serde_json::json!({"id": "a2", "title": "Write the tests", "role": "worker",
            "project": "app", "provider": "claude", "state": "working", "depth": 1,
            "parent": null, "taken": {}, "chosen": {}, "pending": {},
            "launched_from": {"machine": "pc", "agent": "b1", "kind": "child"}});
        let listed = list_text(&serde_json::json!({"agents": [agent.clone()]}));
        assert!(listed.contains("helper of agent b1 of pc"), "{listed}");
        let shown = show_text(&serde_json::json!({"agent": agent, "events": []}));
        assert!(
            shown.contains("helper of agent b1 of pc: only its parent writes to it"),
            "{shown}"
        );
        // A session another machine's agent leads is a session: nothing is said.
        let led = serde_json::json!({"id": "a3", "role": "lead", "project": "app",
            "provider": "claude", "state": "idle", "depth": 0,
            "launched_from": {"machine": "pc", "agent": "b1", "kind": "led"}});
        assert!(!list_text(&serde_json::json!({"agents": [led]})).contains("child of"));
    }

    #[test]
    fn agent_answer_takes_an_answer_per_question_and_a_single_one_alone() {
        let three = answers_of(
            3,
            &[
                "2=Export orders".into(),
                "1=Yes".into(),
                "3=Alice, Carol".into(),
            ],
        )
        .unwrap();
        let texts: Vec<&str> = three.iter().map(|a| a.text.as_str()).collect();
        assert_eq!(texts, ["Yes", "Export orders", "Alice, Carol"]);
        assert_eq!(answers_of(1, &["Blue.".into()]).unwrap()[0].text, "Blue.");
        assert!(
            answers_of(3, &["Yes".into()])
                .unwrap_err()
                .contains("1=Yes")
        );
        assert!(
            answers_of(2, &["1=Yes".into()])
                .unwrap_err()
                .contains("question 2")
        );
        assert!(
            answers_of(2, &["5=Yes".into()])
                .unwrap_err()
                .contains("no question 5")
        );
    }

    #[test]
    fn a_single_question_answer_that_starts_with_a_number_and_an_equal_sign_is_the_answer() {
        assert_eq!(answers_of(1, &["2=two".into()]).unwrap()[0].text, "2=two");
        assert_eq!(
            answers_of(1, &["1=Blue.".into()]).unwrap()[0].text,
            "1=Blue."
        );
    }

    #[test]
    fn an_answer_given_twice_to_a_question_is_refused() {
        let refused = answers_of(2, &["1=Yes".into(), "1=No".into(), "2=Fine".into()]).unwrap_err();
        assert!(
            refused.contains("question 1") && refused.contains("twice"),
            "{refused}"
        );
        assert!(answers_of(1, &["Blue.".into(), "Red.".into()]).is_err());
    }
}
