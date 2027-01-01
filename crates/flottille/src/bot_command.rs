//! `flottille bot`: the bots, someone the user talks to (`docs/cli.md`, "Bots"): listed, shown,
//! made, written to, set and removed. There is no stop and no start: a bot is always on.

use clap::Subcommand;
use flottille_core::paths::Paths;
use flottille_protocol::words::provider_title;
use jiff::tz::{Offset, TimeZone};
use serde_json::{Map, Value, json};

use crate::client::Client;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Subcommand)]
pub enum BotAction {
    /// The bots, each with its state and its machine, or with --hidden the bots this machine's
    /// window hides
    List {
        /// The bots hidden on this machine instead
        #[arg(long)]
        hidden: bool,
        #[arg(long)]
        json: bool,
    },
    /// Hide a bot on this machine: its row leaves this machine's window, and nothing changes for
    /// the bot or its machine
    Hide {
        /// Its name or its id
        bot: String,
        #[arg(long)]
        json: bool,
    },
    /// Show a bot hidden on this machine again
    Unhide {
        /// Its name or its id
        bot: String,
        #[arg(long)]
        json: bool,
    },
    /// One bot: its settings and its state
    Show {
        /// Its name or its id
        bot: String,
        #[arg(long)]
        json: bool,
    },
    /// The names a face takes, by family: its head, colour, eyes, what is on its head, mark, temper
    Looks {
        #[arg(long)]
        json: bool,
    },
    /// Make a bot: a name, a look and its role, which starts empty
    Create {
        name: String,
        /// Its colour, `#rrggbb`
        #[arg(long, conflicts_with_all = ["icon", "picture", "look"])]
        colour: Option<String>,
        /// An icon of the window's set, by its name
        #[arg(long, conflicts_with_all = ["picture", "look"])]
        icon: Option<String>,
        /// A picture (PNG, JPEG, GIF or WebP), kept as a 128 px square
        #[arg(long, conflicts_with = "look")]
        picture: Option<std::path::PathBuf>,
        /// A face, `face:<head>:<colour>[:mouth]`: a head of ten in a colour of the palette or any
        /// `#rrggbb`, with a mouth when `:mouth` ends it
        #[arg(long)]
        look: Option<String>,
        #[command(flatten)]
        worn: crate::looks::Worn,
        /// What it may do alone, and what it asks you first
        #[arg(long)]
        role: Option<String>,
        /// The provider it runs on (claude, opencode, codex; default: the one of new sessions)
        #[arg(long)]
        provider: Option<String>,
        /// The model it runs on, the provider's default when left out
        #[arg(long)]
        model: Option<String>,
        /// The effort of its model, the model's own when left out
        #[arg(long)]
        effort: Option<String>,
        /// A model it may use for the sessions it launches, as `bot set` takes it
        #[arg(long, value_name = "MODEL")]
        sessions_model: Vec<String>,
        /// A model it may use for its helpers, the same; `as-sessions` for those of its sessions
        #[arg(long, value_name = "MODEL")]
        helpers_model: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Write to a bot
    Send {
        /// Its name or its id
        bot: String,
        message: String,
        #[arg(long)]
        json: bool,
    },
    /// Change a bot's settings: only what is given changes
    Set {
        /// Its name or its id
        bot: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        role: Option<String>,
        #[arg(long, conflicts_with_all = ["icon", "picture", "look"])]
        colour: Option<String>,
        #[arg(long, conflicts_with_all = ["picture", "look"])]
        icon: Option<String>,
        #[arg(long, conflicts_with = "look")]
        picture: Option<std::path::PathBuf>,
        /// A face, `face:<head>:<colour>[:mouth]`: a head of ten in a colour of the palette or any
        /// `#rrggbb`, with a mouth when `:mouth` ends it
        #[arg(long)]
        look: Option<String>,
        #[command(flatten)]
        worn: crate::looks::Worn,
        /// ask, auto or full
        #[arg(long, value_parser = ["ask", "auto", "full"])]
        mode: Option<String>,
        /// The provider it runs on (claude, opencode, codex): it goes on there with its next turn, on
        /// what that provider recommends unless --model says another
        #[arg(long)]
        provider: Option<String>,
        /// The model it runs on, taken by its next turn
        #[arg(long)]
        model: Option<String>,
        /// The effort of its model
        #[arg(long)]
        effort: Option<String>,
        /// A model it may use for the sessions it launches: `[provider/]model[@effort][=what it is
        /// for]`, once for each, the usual one first; the list is the ones given. `none` for no list:
        /// it uses any
        #[arg(long, value_name = "MODEL")]
        sessions_model: Vec<String>,
        /// A model it may use for its helpers, the same; `as-sessions` for those of its sessions,
        /// whatever they become
        #[arg(long, value_name = "MODEL")]
        helpers_model: Vec<String>,
        /// The projects it covers, comma-separated (one at least), or `all`
        #[arg(long)]
        scope: Option<String>,
        /// The days after which a task that has not moved wakes it
        #[arg(long)]
        stale_days: Option<u32>,
        /// The size of its context, in tokens, past which it compacts at rest (20000 at least)
        #[arg(long)]
        ceiling: Option<u64>,
        /// Set apart from your other bots (on), or among them (off): apart, it writes to none and
        /// takes no message of theirs
        #[arg(long, value_parser = ["on", "off"])]
        apart: Option<String>,
        /// The account of its provider it runs on, by its name (`flottille bot show` lists them):
        /// it goes on there with its next turn, at once when something waits
        #[arg(long, conflicts_with = "active_account")]
        account: Option<String>,
        /// Run on the active account, whichever it is
        #[arg(long)]
        active_account: bool,
        /// The bot the window opens at start
        #[arg(long, conflicts_with = "not_default")]
        default: bool,
        #[arg(long)]
        not_default: bool,
        #[arg(long)]
        json: bool,
    },
    /// The models a bot could be given, from what the programs of its machine offer: a line each, as
    /// `bot set --sessions-model` takes it. Nothing is changed
    SuggestModels {
        /// Its name or its id; left out, for a bot that is not made yet
        bot: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Write a bot's face, drawn as the window draws it: at rest, as an SVG or a PNG, or alive, as
    /// a sheet of pictures to play
    Face {
        /// Its name or its id
        #[arg(required_unless_present = "look")]
        bot: Option<String>,
        /// A sailor instead of a bot: deckhand, sea-dog or dandy
        #[arg(long, conflicts_with = "bot",
            value_parser = flottille_face::Sailor::ALL.map(flottille_face::Sailor::name))]
        look: Option<String>,
        /// Its side, in pixels
        #[arg(long, default_value_t = 128)]
        size: u32,
        /// The expression drawn: the bot's own now unless given, awake for a sailor
        #[arg(long)]
        expression: Option<String>,
        /// An SVG on the standard output (the default)
        #[arg(long, conflicts_with = "png")]
        svg: bool,
        /// A PNG on the standard output
        #[arg(long)]
        png: bool,
        /// The face alive: its pictures in a grid, one PNG written to this file, and how long to
        /// show each on the standard output
        #[arg(long, value_name = "FILE", conflicts_with_all = ["svg", "png"])]
        sheet: Option<std::path::PathBuf>,
        /// The pixels of a sheet's picture for each of its size, 1 to 4
        #[arg(long, default_value_t = 1, requires = "sheet")]
        scale: u32,
        /// What to play of the sheet, as JSON
        #[arg(long, requires = "sheet")]
        json: bool,
    },
    /// A bot's open tasks, in the order of its rail: where each stands, whom it waits for
    Tasks {
        /// Its name or its id
        bot: String,
        #[arg(long)]
        json: bool,
    },
    /// What is coming for a bot: the dates it keeps, which you set, change and remove, then its
    /// routines
    Coming {
        /// Its name or its id
        bot: String,
        /// Set it a date: --at or --minutes, and --why
        #[arg(long, requires = "why", conflicts_with_all = ["change", "remove"])]
        add: bool,
        /// Change one, by its number: its --at, its --minutes or its --why
        #[arg(long, value_name = "N", conflicts_with = "remove")]
        change: Option<u64>,
        /// Remove one, by its number, once you confirmed it
        #[arg(long, value_name = "N")]
        remove: Option<u64>,
        /// The date and the hour, on the clocks of its machine: "2027-01-11 08:30"
        #[arg(long, conflicts_with_all = ["minutes", "remove"])]
        at: Option<String>,
        /// In so many minutes
        #[arg(long, conflicts_with = "remove")]
        minutes: Option<u64>,
        /// What it will need then
        #[arg(long, conflicts_with = "remove")]
        why: Option<String>,
        /// Remove without asking
        #[arg(short, long, requires = "remove")]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// What the bots listen to of what your programs announce: each subscription, with its last
    /// events
    Listens {
        /// Its name or its id: every bot's when left out
        bot: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Pause, resume or remove a subscription of a bot's to a program
    Listen {
        #[command(subcommand)]
        action: ListenAction,
    },
    /// Remove a bot, its conversation and its settings
    Remove {
        /// Its name or its id
        bot: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
pub enum ListenAction {
    /// It wakes its bot no more, until it is resumed
    Pause {
        /// Its number, as `flottille bot listens` gives it
        subscription: u64,
        #[arg(long)]
        json: bool,
    },
    /// It wakes its bot again
    Resume {
        subscription: u64,
        #[arg(long)]
        json: bool,
    },
    /// It is over
    Remove {
        subscription: u64,
        #[arg(long)]
        json: bool,
    },
}

/// The look the flags give, and its picture in base64.
fn look_of(
    colour: Option<String>,
    icon: Option<String>,
    picture: Option<std::path::PathBuf>,
    look: Option<String>,
) -> Result<Option<(Value, Option<String>)>> {
    use base64::Engine as _;
    if let Some(look) = look {
        let face = flottille_core::bot::Look::face_of(&look)?;
        return Ok(Some((serde_json::to_value(face)?, None)));
    }
    Ok(match (colour, icon, picture) {
        (Some(colour), _, _) => Some((json!({"colour": colour}), None)),
        (_, Some(icon), _) => Some((json!({"icon": icon}), None)),
        (_, _, Some(path)) => {
            let bytes = std::fs::read(&path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            Some((
                json!({"picture": true}),
                Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
            ))
        }
        _ => None,
    })
}

/// The looks of the user's bots, on every machine, but the one of id `but`: what a surprise is
/// unlike.
fn looks_of_others(client: &mut Client, but: &Value) -> Result<Vec<Value>> {
    let listed = client.request("bot.list", json!({}))?;
    let bots = listed["bots"].as_array().map_or(&[][..], Vec::as_slice);
    let others = bots.iter().filter(|bot| bot["id"] != *but);
    Ok(others.map(|bot| bot["look"].clone()).collect())
}

/// A model a bot may use, as the command line says it: `[provider/]model[@effort][=what it is for]`.
fn model_line(said: &str) -> Value {
    let (named, what_for) = match said.split_once('=') {
        Some((named, words)) => (named, Some(words.trim())),
        None => (said, None),
    };
    let word = |effort: &str| !effort.is_empty() && effort.chars().all(|c| c.is_ascii_alphabetic());
    let (named, effort) = match named.trim().rsplit_once('@') {
        Some((named, effort)) if word(effort) => (named, Some(effort)),
        _ => (named.trim(), None),
    };
    // OpenCode's models have a `/` of their own: only a provider's name before it is one.
    let provider = named
        .split_once('/')
        .filter(|(provider, _)| crate::providers::get(provider).is_some());
    let (provider, model) = match provider {
        Some((provider, model)) => (Some(provider), model),
        None => (None, named),
    };
    json!({"provider": provider, "model": model, "effort": effort, "for": what_for})
}

/// Puts in `models` the lists `given`, each with its usual model where a machine of before reads it.
fn put_lists(models: &mut Value, given: [(&str, &[String]); 2]) {
    for (kind, said) in given {
        if said.is_empty() {
            continue;
        }
        let alone = match said {
            [word] => word.as_str(),
            _ => "",
        };
        if kind == "helpers" {
            models["helpers_as_sessions"] = (alone == "as-sessions").into();
        }
        let lines: Vec<Value> = match said {
            _ if alone == "none" || (kind == "helpers" && alone == "as-sessions") => Vec::new(),
            said => said.iter().map(|said| model_line(said)).collect(),
        };
        let first = lines.first().cloned().unwrap_or_default();
        models[kind] = first["model"].clone();
        models[format!("{kind}_provider")] = first["provider"].clone();
        models[format!("{kind}_effort")] = first["effort"].clone();
        models[format!("{kind}_models")] = lines.into();
    }
}

/// The chance of a surprise: another at each call.
fn chance() -> Result<u32> {
    Ok(flottille_face::seed_of(&flottille_core::agent::new_id()?))
}

pub fn run(paths: &Paths, action: BotAction) -> Result<()> {
    let client = || Client::connect_or_start(paths);
    match action {
        BotAction::List { hidden: true, json } => {
            let mut client = client()?;
            let hidden = client.request("bot.hidden", json!({}))?;
            let listed = client.whole("bot.list", json!({}))?;
            say(json, &hidden, || hidden_text(&hidden, &listed));
        }
        BotAction::Hide { bot, json } => {
            let mut client = client()?;
            let listed = client.whole("bot.list", json!({}))?;
            let Some((id, name)) = named(&listed, &bot, &[])? else {
                return Err(format!("no bot named {bot}").into());
            };
            let hidden = client.request("bot.hide", json!({"bot": id}))?;
            say(json, &hidden, || format!("Hid {name} on this machine."));
        }
        BotAction::Unhide { bot, json } => {
            let mut client = client()?;
            let listed = client.whole("bot.list", json!({}))?;
            let hidden = ids_of(&client.request("bot.hidden", json!({}))?);
            // A bot that is gone is shown again by its id, as it was kept.
            let (id, name) =
                named(&listed, &bot, &hidden)?.unwrap_or_else(|| (bot.clone(), bot.clone()));
            let hidden = client.request("bot.unhide", json!({"bot": id}))?;
            say(json, &hidden, || {
                format!("Showing {name} again on this machine.")
            });
        }
        BotAction::List { json, .. } => {
            let listed = client()?.whole("bot.list", json!({}))?;
            say(json, &listed, || {
                let bots = listed["bots"].as_array().map_or(&[][..], Vec::as_slice);
                if bots.is_empty() {
                    return "No bot. Make one with `flottille bot create <name>`.".into();
                }
                bots.iter().map(line).collect::<Vec<_>>().join("\n")
            });
        }
        BotAction::Show { bot, json } => {
            let shown = client()?.request("bot.show", json!({"bot": bot}))?;
            say(json, &shown, || shown_text(&shown["bot"]));
        }
        BotAction::Looks { json } => {
            say(json, &crate::looks::families(), crate::looks::families_text);
        }
        BotAction::Create {
            name,
            colour,
            icon,
            picture,
            look,
            worn,
            role,
            provider,
            model,
            effort,
            sessions_model,
            helpers_model,
            json,
        } => {
            let role = role.unwrap_or_default();
            let (mut look, picture) = look_of(colour, icon, picture, look)?.unzip();
            if !worn.is_empty() || look.as_ref().is_some_and(|look| !look["face"].is_null()) {
                let others = match worn.surprise {
                    true => looks_of_others(&mut client()?, &Value::Null)?,
                    false => Vec::new(),
                };
                look = Some(worn.look(
                    look.as_ref(),
                    &Value::Null,
                    &Value::Null,
                    &others,
                    &role,
                    chance()?,
                )?);
            }
            let look = look.unwrap_or_else(|| json!({"colour": "#6366f1"}));
            let mut params = json!({"name": name, "look": look, "role": role});
            if let Some(picture) = picture.flatten() {
                params["picture"] = picture.into();
            }
            if provider.is_some() || model.is_some() || effort.is_some() {
                params["models"] =
                    json!({"bot": model, "bot_effort": effort, "bot_provider": provider});
            }
            if !(sessions_model.is_empty() && helpers_model.is_empty()) {
                let models = &mut params["models"];
                if models.is_null() {
                    *models = json!({});
                }
                put_lists(
                    models,
                    [
                        ("sessions", sessions_model.as_slice()),
                        ("helpers", helpers_model.as_slice()),
                    ],
                );
            }
            let made = client()?.request("bot.create", params)?;
            say(json, &made, || {
                format!("Made {}.\n{}", made["bot"]["name"], line(&made["bot"]))
            });
        }
        BotAction::Send { bot, message, json } => {
            let sent = client()?.request("bot.send", json!({"bot": bot, "message": message}))?;
            say(json, &sent, || match sent["waits"].as_str() {
                // Its machine is off: the message waits here, sent once that machine is back.
                Some(why) => format!("Kept here until its machine is back: {why}."),
                None if sent["waits_for"] == "memory" => format!(
                    "Sent to {}. {}: follow its answer with `flottille watch`.",
                    sent["bot"]["name"].as_str().unwrap_or_default(),
                    flottille_protocol::words::READ_ONCE_TIDIED
                ),
                None => format!(
                    "Sent to {}: follow its answer with `flottille watch`.",
                    sent["bot"]["name"].as_str().unwrap_or_default()
                ),
            });
        }
        BotAction::Set {
            bot,
            name,
            role,
            colour,
            icon,
            picture,
            look,
            worn,
            mode,
            provider,
            model,
            effort,
            sessions_model,
            helpers_model,
            scope,
            stale_days,
            ceiling,
            apart,
            account,
            active_account,
            default,
            not_default,
            json,
        } => {
            let mut params = Map::new();
            params.insert("bot".into(), json!(bot));
            for (key, value) in [("name", name), ("role", role), ("mode", mode)] {
                if let Some(value) = value {
                    params.insert(key.into(), json!(value));
                }
            }
            let (mut look, picture) = look_of(colour, icon, picture, look)?.unzip();
            if !worn.is_empty() || look.as_ref().is_some_and(|look| !look["face"].is_null()) {
                let mut client = client()?;
                let bot = client.request("bot.show", json!({"bot": bot}))?["bot"].take();
                let others = match worn.surprise {
                    true => looks_of_others(&mut client, &bot["id"])?,
                    false => Vec::new(),
                };
                let role = params.get("role").unwrap_or(&bot["role"]);
                let role = role.as_str().unwrap_or_default();
                let (had, wore) = (&bot["look"], &bot["worn"]);
                look = Some(worn.look(look.as_ref(), had, wore, &others, role, chance()?)?);
            }
            if let Some(look) = look {
                params.insert("look".into(), look);
            }
            if let Some(picture) = picture.flatten() {
                params.insert("picture".into(), json!(picture));
            }
            let lists = !(sessions_model.is_empty() && helpers_model.is_empty());
            if lists || [&provider, &model, &effort].iter().any(|of| of.is_some()) {
                let shown = client()?.request("bot.show", json!({"bot": bot}))?;
                let mut models = shown["bot"]["models"].clone();
                if let Some(provider) = provider {
                    // A machine of before would take it in silence, and change nothing.
                    if models["bot_provider"].is_null() {
                        return Err(format!(
                            "the machine of {bot} chooses no provider for a bot: update Flottille there"
                        )
                        .into());
                    }
                    // Its model and its effort are the ones of the provider it leaves.
                    if models["bot_provider"] != provider.as_str() {
                        models["bot"] = Value::Null;
                        models["bot_effort"] = Value::Null;
                    }
                    models["bot_provider"] = provider.into();
                }
                if lists {
                    // The same: it would keep the first of them alone.
                    if !models["sessions_models"].is_array() {
                        return Err(format!(
                            "the machine of {bot} keeps no list of models for a bot: update Flottille there"
                        )
                        .into());
                    }
                    put_lists(
                        &mut models,
                        [
                            ("sessions", sessions_model.as_slice()),
                            ("helpers", helpers_model.as_slice()),
                        ],
                    );
                }
                for (key, value) in [("bot", model), ("bot_effort", effort)] {
                    if let Some(value) = value {
                        models[key] = value.into();
                    }
                }
                params.insert("models".into(), models);
            }
            if let Some(scope) = scope {
                params.insert("scope".into(), scope_of(&scope));
            }
            if let Some(days) = stale_days {
                params.insert("stale_days".into(), json!(days));
            }
            if let Some(tokens) = ceiling {
                params.insert("ceiling".into(), json!(tokens));
            }
            if let Some(apart) = apart {
                params.insert("apart".into(), json!(apart == "on"));
            }
            if account.is_some() || active_account {
                params.insert("account".into(), json!(account));
            }
            if default || not_default {
                params.insert("default".into(), json!(default));
            }
            let set = client()?.request("bot.set", Value::Object(params))?;
            say(json, &set, || format!("Set.\n{}", line(&set["bot"])));
        }
        BotAction::SuggestModels { bot, json } => {
            let given = client()?.request("bot.suggest_models", json!({"bot": bot}))?;
            say(json, &given, || suggested_text(&given));
        }
        BotAction::Face {
            bot,
            look,
            size,
            expression,
            svg: _,
            png,
            sheet,
            scale,
            json,
        } => {
            use flottille_window::face::{Sheet, Still};
            let sailor = look.as_deref().and_then(flottille_face::Sailor::named);
            let asked = expression.as_deref();
            // No bot of anyone's: no daemon is asked.
            let found = if sailor.is_some() {
                Value::Null
            } else {
                let bot = bot.unwrap_or_default();
                // What the list knows of it draws it: its machine may be another, on or off.
                let listed = client()?.whole("bot.list", json!({}))?;
                let bots = listed["bots"].as_array().map_or(&[][..], Vec::as_slice);
                // Of several of that name, the machine asked draws its own, as `bot show` shows it.
                let own: Vec<String> = bots
                    .iter()
                    .filter(|bot| bot["machine"].is_null())
                    .filter_map(|bot| bot["id"].as_str().map(str::to_owned))
                    .collect();
                named(&listed, &bot, &own)?
                    .and_then(|(id, _)| bots.iter().find(|bot| bot["id"] == id.as_str()))
                    .cloned()
                    .ok_or_else(|| format!("there is no bot {bot}"))?
            };
            if let Some(file) = sheet {
                let drawn = match sailor {
                    Some(sailor) => {
                        let expression = asked.unwrap_or("awake");
                        Sheet::sailor(sailor, expression, [size, scale])?
                    }
                    None => {
                        let face = face_of(&found, asked)?;
                        let (head, colour) = (face.head, face.colour);
                        let sizes = [size, scale];
                        Sheet::named(head, colour, face.expression, sizes, face.mouth, face.style)?
                    }
                };
                replace(&file, &drawn.png()?)
                    .map_err(|error| format!("cannot write {}: {error}", file.display()))?;
                say(json, &played(&drawn), || {
                    format!("Wrote {} pictures to {}.", drawn.frames(), file.display())
                });
                return Ok(());
            }
            let still = match sailor {
                Some(sailor) => Still::sailor(sailor, asked.unwrap_or("awake"), size)?,
                None => {
                    let face = face_of(&found, asked)?;
                    let (head, colour) = (face.head, face.colour);
                    Still::named_dressed(
                        head,
                        colour,
                        face.expression,
                        size,
                        face.mouth,
                        face.style,
                    )?
                }
            };
            let mut out = std::io::stdout().lock();
            if png {
                std::io::Write::write_all(&mut out, &still.png()?)?;
            } else {
                std::io::Write::write_all(&mut out, still.svg().as_bytes())?;
            }
            std::io::Write::flush(&mut out)?;
        }
        BotAction::Tasks { bot, json } => {
            let listed = client()?.request("bot.tasks", json!({"bot": bot}))?;
            say(json, &listed, || tasks_text(&listed));
        }
        BotAction::Coming {
            bot,
            add,
            change,
            remove,
            at,
            minutes,
            why,
            yes,
            json,
        } => {
            let mut client = client()?;
            let asked = given([
                ("at", at.map(Value::from)),
                ("minutes", minutes.map(Value::from)),
                ("why", why.map(Value::from)),
            ]);
            let listed = client.request("bot.coming", json!({"bot": bot}))?;
            let zone = zone_of(&listed);
            let named = |number: u64| {
                rows(&listed, "wakes")
                    .iter()
                    .find(|wake| wake["number"] == number)
                    .ok_or_else(|| format!("{bot} has no wake {number}"))
            };
            let (method, mut params, done) = match (add, change, remove) {
                (true, ..) => ("wake.add", json!({"agent": listed["bot"]}), "Set"),
                (_, Some(number), _) => (
                    "wake.change",
                    json!({"wake": named(number)?["wake"]}),
                    "Changed",
                ),
                (.., Some(number)) => {
                    let wake = named(number)?;
                    if !yes {
                        crate::project_command::confirm(
                            &format!("Remove {}?", wake_text(wake, &zone)),
                            "not removed",
                            "use --yes to remove it without asking",
                        )?;
                    }
                    ("wake.remove", json!({"wake": wake["wake"]}), "Removed")
                }
                (false, None, None) if asked.is_empty() => {
                    say(json, &listed, || coming_text(&listed));
                    return Ok(());
                }
                _ => return Err("say what to do with it: --add, or --change <n>".into()),
            };
            for (key, value) in asked {
                params[key] = value;
            }
            let answer = client.request(method, params)?;
            say(json, &answer, || {
                let wake = &answer["wake"];
                let wake = json!({"number": wake["target"]["number"].as_u64().unwrap_or(1),
                    "at": wake["expires_at"], "why": wake["target"]["why"]});
                format!(
                    "{done}: {}\n{bot} is told at its next turn.",
                    wake_text(&wake, &zone)
                )
            });
        }
        BotAction::Listens { bot, json } => {
            let mut client = client()?;
            let listed = client.request("bot.listens", json!({"bot": bot}))?;
            let bots = client.whole("bot.list", json!({}))?;
            say(json, &listed, || listens_text(&listed, &bots));
        }
        BotAction::Listen { action } => {
            let (method, done, id, json) = match action {
                ListenAction::Pause { subscription, json } => {
                    ("bot.listen_pause", "Paused", subscription, json)
                }
                ListenAction::Resume { subscription, json } => {
                    ("bot.listen_resume", "Resumed", subscription, json)
                }
                ListenAction::Remove { subscription, json } => {
                    ("bot.listen_remove", "Removed", subscription, json)
                }
            };
            let answer = client()?.request(method, json!({"listen": id}))?;
            say(json, &answer, || {
                let title = answer["listen"]["title"].as_str().unwrap_or_default();
                format!("{done} {id}, \"{title}\".")
            });
        }
        BotAction::Remove { bot, json } => {
            let removed = client()?.request("bot.remove", json!({"bot": bot}))?;
            say(json, &removed, || "Removed.".into());
        }
    }
    Ok(())
}

/// `file` holds `bytes`, whole at any moment: written beside it, then renamed over it. One that
/// cannot be written leaves what was there.
fn replace(file: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let folder = file
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty());
    let mut new = tempfile::Builder::new()
        .prefix(".sheet.")
        .suffix(".new")
        // As any file the user makes: their umask takes its share.
        .permissions(std::fs::Permissions::from_mode(0o666))
        .tempfile_in(folder.unwrap_or(std::path::Path::new(".")))?;
    new.write_all(bytes)?;
    new.as_file().sync_all()?;
    new.persist(file).map(drop).map_err(|failed| failed.error)
}

/// What a sheet is played by: the size of a picture, where each is in the grid, the scenes, each
/// with which to show and for how long, and how to vary them.
fn played(sheet: &flottille_window::face::Sheet) -> Value {
    let scenes = sheet.scenes.iter().map(|scene| {
        let play = scene.play.iter();
        let play = play.map(|(image, ms)| json!({"image": image, "ms": ms}));
        json!({
            "name": scene.name,
            "weight": scene.weight,
            "play": play.collect::<Vec<_>>(),
        })
    });
    json!({
        "expression": sheet.expression,
        "width": sheet.cell,
        "height": sheet.cell,
        "columns": sheet.columns,
        "frames": sheet.frames(),
        "loops": sheet.loops,
        "pause": sheet.pause,
        "tempo": flottille_face::TEMPO,
        "scenes": scenes.collect::<Vec<_>>(),
    })
}

/// A bot's face by the names its look keeps, for the window's code to draw.
struct Face<'a> {
    head: &'a str,
    colour: &'a str,
    expression: &'a str,
    mouth: bool,
    style: flottille_window::face::Style,
}

/// The face of `bot`, showing `expression` or the bot's own now.
fn face_of<'a>(bot: &'a Value, expression: Option<&'a str>) -> Result<Face<'a>> {
    let name = bot["name"].as_str().unwrap_or_default();
    let Some(face) = bot["look"]["face"].as_object() else {
        let kind = bot["look"]
            .as_object()
            .and_then(|look| look.keys().next().cloned())
            .unwrap_or_default();
        return Err(format!(
            "{name} has no face: its look is a {kind}; `flottille bot set {name} --look \
             face:<head>:<colour>` gives it one"
        )
        .into());
    };
    let text = |key: &str| face.get(key).and_then(Value::as_str).unwrap_or_default();
    // A bot of a machine of before says no expression: its state gives it.
    let state = bot["state"].as_str().unwrap_or_default();
    let expression = expression
        .or_else(|| bot["expression"].as_str())
        .unwrap_or_else(|| flottille_core::bot::face_expression(state, false));
    let mouth = face.get("mouth").and_then(Value::as_bool).unwrap_or(false);
    Ok(Face {
        head: text("head"),
        colour: text("colour"),
        expression,
        mouth,
        style: flottille_window::face::style_of(&bot["look"]["face"]),
    })
}

/// The scope as `bot.set` takes it: `all`, or the list of the projects named.
fn scope_of(given: &str) -> Value {
    if given.trim() == "all" {
        return json!("all");
    }
    json!(
        given
            .split(',')
            .map(str::trim)
            .filter(|project| !project.is_empty())
            .collect::<Vec<_>>()
    )
}

/// The id and the name of the bot `given` names, by its id or its name (its case aside, as the
/// other bot commands take it), among those `bot.list` gave: every machine's, so that one of
/// another machine is hidden by the key of its row. Among several of that name, those of
/// `among` (the hidden ones for `unhide`, the machine's own for `face`) are taken first; still
/// several, they are refused with their ids and machines. `None`: no bot of that name or id.
pub fn named(
    listed: &Value,
    given: &str,
    among: &[String],
) -> std::result::Result<Option<(String, String)>, String> {
    let bots = listed["bots"].as_array().map_or(&[][..], Vec::as_slice);
    let text = |bot: &Value, key: &str| bot[key].as_str().unwrap_or_default().to_owned();
    if let Some(bot) = bots.iter().find(|bot| bot["id"] == given) {
        return Ok(Some((text(bot, "id"), text(bot, "name"))));
    }
    let mut found: Vec<&Value> = bots
        .iter()
        .filter(|bot| {
            bot["name"]
                .as_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(given.trim()))
        })
        .collect();
    if found.len() > 1 && found.iter().any(|bot| among.contains(&text(bot, "id"))) {
        found.retain(|bot| among.contains(&text(bot, "id")));
    }
    match found.as_slice() {
        [] => Ok(None),
        [bot] => Ok(Some((text(bot, "id"), text(bot, "name")))),
        several => Err(format!(
            "{} bots are named {given}: {}; give its id",
            several.len(),
            several
                .iter()
                .map(|bot| match bot["machine"].as_str() {
                    Some(machine) => format!("{} on {machine}", text(bot, "id")),
                    None => format!("{} on this machine", text(bot, "id")),
                })
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// The ids `bot.hidden` answered.
fn ids_of(hidden: &Value) -> Vec<String> {
    hidden["hidden"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|id| id.as_str().map(str::to_owned))
        .collect()
}

/// The bots this machine hides, one a line: its id, then its name while it is listed.
fn hidden_text(hidden: &Value, listed: &Value) -> String {
    let ids: Vec<&str> = hidden["hidden"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if ids.is_empty() {
        return "No bot is hidden on this machine.".into();
    }
    ids.iter()
        .map(|id| match named(listed, id, &[]) {
            Ok(Some((_, name))) => format!("{id}  {name}"),
            _ => (*id).to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn say(json: bool, answer: &Value, text: impl FnOnce() -> String) {
    if json {
        println!("{answer}");
    } else {
        println!("{}", text());
    }
}

/// The open tasks of `bot.tasks`, a line each, as the bot's rail orders and says them.
fn tasks_text(listed: &Value) -> String {
    use flottille_protocol::words;
    let texts = |list: &Value| -> Vec<String> {
        let list = list.as_array().into_iter().flatten();
        list.filter_map(|text| text.as_str().map(str::to_owned))
            .collect()
    };
    let mut lines: Vec<(usize, String)> = Vec::new();
    for task in listed["open"].as_array().into_iter().flatten() {
        let state = task["state"].as_str().unwrap_or_default();
        let stuck = task["stuck_days"].as_u64();
        let wait = &task["waits_for"];
        let by = texts(&wait["by"]);
        let rank = words::task_rail_group(state, !by.is_empty());
        let mut said = words::task_rail_state(state, stuck);
        if !by.is_empty() {
            let whom = words::task_waits_said(&by, wait["why"].as_str().unwrap_or_default());
            let since = crate::session_read::shown_date(wait["since"].as_u64().unwrap_or_default());
            // The user comes first when it waits for them too.
            said = match state {
                "waiting_for_you" => format!("{said}. {whom}, since {since}"),
                _ => format!("{whom}, since {since}"),
            };
        }
        // What it is doing, in place of a state that says less.
        if let Some(says) = task["doing"]["says"].as_str()
            && state != "waiting_for_you"
            && by.is_empty()
        {
            said = match stuck {
                Some(_) => format!("{said}. {says}"),
                None => says.to_owned(),
            };
        }
        let refs = flottille_protocol::refs::Ref::of_task(task);
        let held: Vec<String> = refs.into_iter().map(|one| one.said).collect();
        let held = match held.is_empty() {
            true => String::new(),
            false => format!(" ({})", held.join(", ")),
        };
        let title = task["title"].as_str().unwrap_or_default();
        lines.push((rank, format!("{}  {title}{held}: {said}", task["id"])));
    }
    if lines.is_empty() {
        return words::NO_OPEN_TASK.to_owned();
    }
    lines.sort_by_key(|(rank, _)| *rank);
    let lines: Vec<String> = lines.into_iter().map(|(_, line)| line).collect();
    lines.join("\n")
}

fn rows<'a>(answer: &'a Value, key: &str) -> &'a [Value] {
    answer[key].as_array().map_or(&[][..], Vec::as_slice)
}

fn one_line(text: &Value) -> String {
    let words = text.as_str().unwrap_or_default().split_whitespace();
    words.collect::<Vec<_>>().join(" ")
}

/// Those of `fields` that were given.
fn given<const N: usize>(fields: [(&str, Option<Value>); N]) -> Map<String, Value> {
    let given = |(key, value): (&str, Option<Value>)| Some((key.to_owned(), value?));
    fields.into_iter().filter_map(given).collect()
}

/// The clocks of the bot's machine, as `bot.coming` says them; those here when it does not.
fn zone_of(listed: &Value) -> TimeZone {
    let said = &listed["zone"];
    let named = || TimeZone::get(said["name"].as_str()?).ok();
    let fixed = || {
        let seconds = i32::try_from(said["offset"].as_i64()?).ok()?;
        Some(TimeZone::fixed(Offset::from_seconds(seconds).ok()?))
    };
    named().or_else(fixed).unwrap_or_else(TimeZone::system)
}

/// When `row` comes, on the clocks of the bot's machine, `zone`: named when they are not at the
/// hour of those here.
fn at_text(row: &Value, zone: &TimeZone) -> String {
    let at = row["at"].as_u64().unwrap_or_default();
    let said = flottille_core::wake::said(at, zone);
    match said == flottille_core::wake::said(at, &TimeZone::system()) {
        true => said,
        false => format!("{said} ({})", flottille_core::wake::zone_said(at, zone)),
    }
}

/// `1  Monday 2027-01-11 08:30  the demo: read notes/demo.md`.
fn wake_text(wake: &Value, zone: &TimeZone) -> String {
    format!(
        "{}  {}  {}",
        wake["number"],
        at_text(wake, zone),
        one_line(&wake["why"])
    )
}

/// What `bot.coming` answered, a line each: its dates, then what comes back, the next one first.
fn coming_text(listed: &Value) -> String {
    let zone = zone_of(listed);
    let wakes = rows(listed, "wakes").iter();
    let mut lines: Vec<String> = wakes.map(|wake| wake_text(wake, &zone)).collect();
    let routines = rows(listed, "routines");
    if !routines.is_empty() {
        lines.push("Comes back:".into());
    }
    lines.extend(routines.iter().map(|routine| {
        let text = |key: &str| routine[key].as_str().unwrap_or_default();
        let on = match routine["machine"].as_str() {
            Some(machine) => format!(", on {machine}"),
            None => String::new(),
        };
        let (name, schedule) = (one_line(&routine["name"]), text("schedule"));
        let runs = match &routine["event"] {
            Value::Null => schedule.to_owned(),
            event => crate::routines::events::said(event),
        };
        match (routine["paused"] == true, routine["at"].is_u64()) {
            (true, _) => format!("  {name}: {runs}, paused{on}"),
            (false, true) => {
                let at = at_text(routine, &zone);
                format!("  {name}: {runs}, next on {at}{on}")
            }
            (false, false) => format!("  {name}: {runs}{on}"),
        }
    }));
    match lines.is_empty() {
        true => "Nothing is coming. Give it a date, in words or with --add.".to_owned(),
        false => lines.join("\n"),
    }
}

/// The subscriptions `bot.listens` answered, each with its last events, under the name of its bot.
fn listens_text(listed: &Value, bots: &Value) -> String {
    let listens = listed["listens"].as_array().map_or(&[][..], Vec::as_slice);
    let mut lines: Vec<String> = Vec::new();
    if listens.is_empty() {
        lines.push("No bot listens to a program. Ask one to, in words.".into());
    }
    for listen in listens {
        let text = |key: &str| listen[key].as_str().unwrap_or_default();
        let bot = named(bots, text("bot"), &[]).ok().flatten();
        let events = match listen["events"].as_array() {
            Some(names) => names
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            None => "all its events".into(),
        };
        let condition = match listen["only_when"].as_str() {
            Some(condition) => format!(", only when {condition}"),
            None => String::new(),
        };
        let paused = match listen["paused"] == true {
            true => " (paused)",
            false => "",
        };
        lines.push(format!(
            "{}  {}  {}: {} {events}{condition}{paused}",
            listen["id"],
            bot.map_or_else(|| text("bot").to_owned(), |(_, name)| name),
            text("title"),
            text("program"),
        ));
        if !text("note").is_empty() {
            lines.push(format!("    Note: {}", text("note")));
        }
        if !listen["too_many"].is_null() {
            lines.push(format!(
                "    Too many: {} held back in an hour, {} wakes",
                listen["too_many"]["held_back"], listen["too_many"]["woken"]
            ));
        }
        if !listen["lost"].is_null() {
            lines.push(format!(
                "    {} announcements lost in an hour, too many at once or malformed",
                listen["lost"]["count"]
            ));
        }
        let last = listen["last"].as_array().map_or(&[][..], Vec::as_slice);
        if last.is_empty() {
            lines.push("    Nothing heard yet".into());
        }
        lines.extend(last.iter().map(|row| format!("    {}", heard_text(row))));
    }
    if let Some(why) = listed["deaf"].as_str() {
        lines.push(format!(
            "This machine hears nothing of its own: {why}. What your other machines hear still \
             comes."
        ));
    }
    lines.join("\n")
}

/// `2026-12-27T14:05:00Z  Finished {"score":78}, held back by its condition`.
fn heard_text(row: &Value) -> String {
    let text = |key: &str| row[key].as_str().unwrap_or_default();
    let at = crate::session_read::shown_date(row["at"].as_u64().unwrap_or_default());
    let mut line = format!("{at}  {} {}", text("name"), text("data"))
        .trim_end()
        .to_owned();
    if let Some(machine) = row["machine"].as_str() {
        line.push_str(&format!(", on {machine}"));
    }
    if row["count"].as_u64().unwrap_or(1) > 1 {
        line.push_str(&format!(", {} times", row["count"]));
    }
    line.push_str(match row["held"].as_str() {
        Some("condition") => ", held back by its condition",
        Some("too_many") => ", held back: too many",
        Some(_) => ", not told yet",
        None => "",
    });
    line
}

/// What a bot's state is called.
fn state_word(state: &Value) -> &'static str {
    match state.as_str() {
        Some("working") => "in a turn",
        Some("offline") => "offline",
        _ => "at rest",
    }
}

fn line(bot: &Value) -> String {
    let mut line = format!(
        "{}  {}  {}",
        bot["id"].as_str().unwrap_or_default(),
        bot["name"].as_str().unwrap_or_default(),
        state_word(&bot["state"]),
    );
    if let Some(machine) = bot["machine"].as_str() {
        line.push_str(&format!(", on {machine}"));
    }
    if bot["default"] == true {
        line.push_str(" (default)");
    }
    line
}

/// What `bot.suggest_models` answered: the models, then the programs that give none.
fn suggested_text(given: &Value) -> String {
    let text = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
    let models = rows(given, "models").iter().map(|line| {
        let [provider, model, what_for] = ["provider", "model", "for"].map(|key| text(line, key));
        format!("{provider}/{model}={what_for}")
    });
    let without = rows(given, "without").iter().map(|row| {
        let provider = text(row, "provider");
        let why = match text(row, "why").as_str() {
            "signed_out" => "is not signed in",
            "not_said" => "has not said yet which models it offers",
            _ => "cannot run now: see `flottille doctor`",
        };
        format!("{} gives none: it {why}.", provider_title(&provider))
    });
    let lines: Vec<String> = models.chain(without).collect();
    match lines.is_empty() {
        true => "No program is enabled: see `flottille doctor`.".to_owned(),
        false => lines.join("\n"),
    }
}

fn shown_text(bot: &Value) -> String {
    let role = bot["role"].as_str().unwrap_or_default().trim();
    // What it launches runs on the bot's own provider when none is named; a machine of before names
    // none at all.
    let model = |kind: &str| {
        let models = &bot["models"];
        let named = models[kind].as_str().unwrap_or("the provider's default");
        let provider = models[format!("{kind}_provider")]
            .as_str()
            .or(models["bot_provider"].as_str());
        match provider {
            Some(provider) => format!("{} · {named}", provider_title(provider)),
            None => named.to_owned(),
        }
    };
    // The models it may use, the usual one first, each with what it is for.
    let list = |kind: &str| {
        let lines = bot["models"][format!("{kind}_models")].as_array();
        let lines = lines.map_or(&[][..], Vec::as_slice);
        if kind == "helpers" && bot["models"]["helpers_as_sessions"] == true {
            return "as its sessions".to_owned();
        }
        if lines.is_empty() {
            return model(kind);
        }
        let line = |line: &Value| {
            let own = bot["models"]["bot_provider"].as_str();
            let provider = line["provider"].as_str().or(own).unwrap_or_default();
            let named = line["model"].as_str().unwrap_or_default();
            let mut said = format!("{} · {named}", provider_title(provider));
            if let Some(effort) = line["effort"].as_str() {
                said.push_str(&format!(" ({effort})"));
            }
            if let Some(words) = line["for"].as_str().filter(|words| !words.is_empty()) {
                said.push_str(&format!(": {words}"));
            }
            if let Some(why) = line["cannot_run"].as_str() {
                said.push_str(&format!(" (cannot run: {why})"));
            }
            said
        };
        lines.iter().map(line).collect::<Vec<_>>().join("\n  ")
    };
    let scope = match &bot["scope"] {
        Value::String(all) if all == "all" => "all projects".to_owned(),
        Value::Array(projects) => projects
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    };
    let runs_on = match bot["models"]["bot_effort"].as_str() {
        Some(effort) => format!("{} ({effort})", model("bot")),
        None => model("bot"),
    };
    let accounts = flottille_protocol::accounts::Offered::by_name(bot);
    let accounts: String = accounts
        .iter()
        .map(|account| {
            let chosen = if account.chosen { "* " } else { "  " };
            format!("\n{chosen}{} ({})", account.title, account.detail)
        })
        .collect();
    let accounts = match accounts.is_empty() {
        true => String::new(),
        false => format!("\nAccount:{accounts}"),
    };
    format!(
        "{}\nMode: {}\nScope: {scope}\nOther bots: {}\nRuns on: {runs_on}{accounts}\nSessions on: {}\nHelpers on: {}\nRole: {}",
        line(bot),
        bot["mode"].as_str().unwrap_or_default(),
        match bot["apart"] == true {
            true => "set apart",
            false => "it talks with them",
        },
        list("sessions"),
        list("helpers"),
        if role.is_empty() { "(empty)" } else { role }
    )
}
