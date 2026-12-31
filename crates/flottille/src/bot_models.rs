//! The models a bot may use (`docs/bots.md`, "The models it may use"): the list its settings give for
//! its sessions, and the one for its helpers, each line a model and what it is for. The bot chooses
//! among them by itself; what it launches on another is the user's to allow, every time, as a launch
//! in another project is: held by the gate on the bot's machine, before it leaves.

use flottille_core::bot::{Bot, ModelLine};
use flottille_core::provider::{self, DEFAULT_ACCOUNT, Settings};
use flottille_protocol::deeds::{Deed, plain};
use flottille_protocol::words;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::gate::{self, Verdict};
use crate::mcp::Grant;
use crate::projects::Failure;
use crate::providers::{Check, Provider, Version};
use crate::{accounts, bots, named_models, providers};

/// What a call of a bot names to run on, and for which of its two lists.
struct Named<'a> {
    session: bool,
    provider: Option<&'a str>,
    model: Option<&'a str>,
    effort: Option<&'a str>,
}

/// What such a call runs on, once looked for in the list.
#[derive(Debug, PartialEq)]
pub(crate) enum Chosen {
    /// The user gave no list: any model, as the call names it.
    Any,
    /// A line of it, its provider said and the call's effort in the place of its own.
    Line(ModelLine),
    /// None of them: the user's to allow. Its provider, and its model when one is named.
    Other(String, Option<String>),
}

/// The lines of `bot`, which runs on `own`, each with its provider.
fn lines(bot: &Bot, own: &str, session: bool) -> Vec<ModelLine> {
    let named = |line: &ModelLine| ModelLine {
        provider: Some(line.provider.clone().unwrap_or_else(|| own.to_owned())),
        ..line.clone()
    };
    bot.models.list(session).iter().map(named).collect()
}

fn provider_of(line: &ModelLine) -> &str {
    line.provider.as_deref().unwrap_or_default()
}

/// Which of `lines` the call `named` means, a model however it is written; or, when several
/// providers of the list offer it, what it is refused with. `offered` says what a provider offers.
fn among(
    lines: &[ModelLine],
    named: &Named,
    offered: impl Fn(&str) -> Vec<String>,
) -> Result<Chosen, String> {
    let Some(first) = lines.first() else {
        return Ok(Chosen::Any);
    };
    let of = |line: &&ModelLine| named.provider.is_none_or(|name| provider_of(line) == name);
    let found: Vec<&ModelLine> = match named.model {
        None => lines.iter().filter(of).take(1).collect(),
        Some(asked) => {
            let mut found: Vec<&ModelLine> = Vec::new();
            let mut providers: Vec<&str> = lines.iter().filter(of).map(provider_of).collect();
            providers.dedup();
            for provider in providers {
                let its = || {
                    let of = move |line: &&ModelLine| provider_of(line) == provider;
                    lines.iter().filter(of)
                };
                let ids: Vec<String> = its().map(|line| line.model.clone()).collect();
                let id = named_models::same(&ids, &offered(provider), asked);
                let same = its().filter(|line| Some(line.model.as_str()) == id.as_deref());
                let same: Vec<&ModelLine> = same.collect();
                // The same model at several efforts: the one named, else the first.
                let at = |line: &&&ModelLine| line.effort.as_deref() == named.effort;
                let line = same.iter().find(at).or(same.first()).copied();
                found.extend(line.filter(|line| !found.contains(line)));
            }
            found
        }
    };
    match found.as_slice() {
        [] => {
            let provider = named.provider.unwrap_or_else(|| provider_of(first));
            Ok(Chosen::Other(
                provider.to_owned(),
                named.model.map(str::to_owned),
            ))
        }
        [line] => Ok(Chosen::Line(ModelLine {
            effort: named.effort.map(str::to_owned).or(line.effort.clone()),
            ..(*line).clone()
        })),
        several => {
            let calls: Vec<String> = several
                .iter()
                .map(|line| named_models::arguments(provider_of(line), &line.model))
                .collect();
            Err(format!(
                "refused: several models of the list the user gave you are {}. Name the provider \
                 with it: {}",
                named.model.unwrap_or_default(),
                calls.join(" or ")
            ))
        }
    }
}

/// What a launch of the bot `caller` (a session, or a helper) that names these runs on.
pub(crate) fn launched_on(
    daemon: &Daemon,
    caller: &str,
    session: bool,
    (provider, model, effort): (Option<&str>, Option<&str>, Option<&str>),
) -> Chosen {
    let named = Named {
        session,
        provider,
        model,
        effort,
    };
    // One that says no line is refused before it is launched (`refusal`).
    let chosen = chosen(daemon, caller, &named);
    chosen.and_then(Result::ok).unwrap_or(Chosen::Any)
}

/// What the call `named` of the bot `caller` of this machine runs on. `None` for any other agent: the
/// list of a bot of another machine was looked at there.
fn chosen(daemon: &Daemon, caller: &str, named: &Named) -> Option<Result<Chosen, String>> {
    let (bot, own) = bot_of(daemon, caller)?;
    let offered = |provider: &str| -> Vec<String> {
        let models = providers::models_of(daemon, provider);
        let ids = models.iter().filter_map(|model| model["id"].as_str());
        ids.map(str::to_owned).collect()
    };
    Some(among(&lines(&bot, &own, named.session), named, offered))
}

/// The bot `id` of this machine, and the provider it runs on.
fn bot_of(daemon: &Daemon, id: &str) -> Option<(Bot, String)> {
    let bot = bots::of_record(daemon, id)?;
    let record = daemon.read(|store| store.agent(id)).ok().flatten()?;
    Some((bot, record.provider))
}

/// What `args` names to run on, when the call starts something of the bot's: a session, a helper, or
/// the runs of a routine whose model it says.
fn named_by<'a>(tool: &str, args: &'a Value) -> Option<Named<'a>> {
    let text = |key: &str| args[key].as_str();
    let named = |session| Named {
        session,
        provider: text("provider"),
        model: text("model"),
        effort: text("effort"),
    };
    match tool {
        "agent_launch" => Some(named(crate::tree::starts_session(args))),
        crate::routine_tool::TOOL if matches!(text("action"), Some("create" | "edit")) => {
            let named = named(true);
            (named.provider.is_some() || named.model.is_some()).then_some(named)
        }
        _ => None,
    }
}

/// The call of a bot's `routine` that names a model, with what it runs on said whole, as the list has
/// it: a routine keeps it, and starts its runs on it by itself. Any other call as it is.
pub(crate) fn completed(daemon: &Daemon, caller: &str, tool: &str, mut args: Value) -> Value {
    if tool == crate::routine_tool::TOOL
        && let Some(named) = named_by(tool, &args)
        && let Some(Ok(chosen)) = chosen(daemon, caller, &named)
    {
        match chosen {
            Chosen::Line(line) => {
                args["provider"] = json!(line.provider);
                args["model"] = json!(line.model);
                if let Some(effort) = line.effort {
                    args["effort"] = json!(effort);
                }
            }
            Chosen::Other(provider, _) => args["provider"] = json!(provider),
            Chosen::Any => {}
        }
    }
    args
}

/// The provider and the model the call `tool` runs on when its bot's list has it not: the user's to
/// allow.
fn other(daemon: &Daemon, caller: &str, tool: &str, args: &Value) -> Option<(String, Value)> {
    let named = named_by(tool, args)?;
    match chosen(daemon, caller, &named)?.ok()? {
        Chosen::Other(provider, model) => Some((provider, json!(model))),
        Chosen::Any | Chosen::Line(_) => None,
    }
}

/// Whether the call `tool` waits for the user for its model alone, on this machine.
pub(crate) fn asks(daemon: &Daemon, caller: &str, tool: &str, args: &Value) -> bool {
    other(daemon, caller, tool, args).is_some()
}

/// The machine the call is played on, when it is another.
fn machine_of(daemon: &Daemon, caller: &str, tool: &str, args: &Value) -> Option<String> {
    let there = bots::placed_there(daemon, caller, tool, args).map(|(_, (_, name))| name);
    there.or_else(|| args["machine"].as_str().map(|name| name.trim().to_owned()))
}

/// Why a bot's call is refused for the model it names, or the one its list gives it, before anything
/// is asked: several lines it may mean, or one its provider does not offer where it would run.
/// Another of the list is never taken in its place.
pub(crate) fn refusal(daemon: &Daemon, caller: &str, tool: &str, args: &Value) -> Option<String> {
    let named = named_by(tool, args)?;
    let chosen = match chosen(daemon, caller, &named)? {
        Ok(chosen) => chosen,
        Err(why) => return Some(why),
    };
    let (provider, model, listed) = match chosen {
        Chosen::Any => return None,
        Chosen::Line(line) => (line.provider?, Some(line.model), true),
        Chosen::Other(provider, model) => (provider, model, false),
    };
    let machine = machine_of(daemon, caller, tool, args);
    let why = match &machine {
        None => named_models::lacking(daemon, &provider, model.as_deref())?,
        Some(machine) => {
            let model = model.as_deref()?;
            let offered = crate::link::remote_of(daemon).ok()?.models_of(machine);
            let its = offered.iter().find(|of| of.provider == provider)?;
            let ids = its.models.iter().map(String::as_str);
            if flottille_protocol::models::listed_model(ids, model).is_some() {
                return None;
            }
            let way = match listed {
                true => String::new(),
                false => named_models::way_out(model, &offered),
            };
            format!("provider {provider} offers no model {model} on {machine}{way}")
        }
    };
    if !listed {
        let way = model.filter(|_| machine.is_none());
        let way = way.and_then(|model| named_models::refusal(daemon, &provider, &model));
        return Some(format!("refused: {}", way.unwrap_or(why)));
    }
    let list = told(daemon, caller, named.session).unwrap_or_default();
    let line = named_models::arguments(&provider, &model.unwrap_or_default());
    Some(format!(
        "refused: the user's list for you has {line}, but {why}. Nothing was started, and no other \
         was taken for it: name another of the list, or tell the user. {list}"
    ))
}

/// The gate's `verdict` on a call of a bot, once its model is looked for in its list: held for the
/// user when it is none of them, whatever it would be otherwise but refused.
pub(crate) fn held(
    daemon: &Daemon,
    grant: &Grant,
    tool: &str,
    args: &Value,
    verdict: Verdict,
) -> Verdict {
    if matches!(verdict, Verdict::Deny(_)) || !asks(daemon, &grant.agent, tool, args) {
        return verdict;
    }
    gate::other_model(verdict)
}

/// The `deed` of a bot's call that names a model out of its list, saying so first: the model, what for,
/// and the usual one. Any other as it is.
pub(crate) fn deed(daemon: &Daemon, caller: &str, tool: &str, args: &Value, deed: Deed) -> Deed {
    let asked = other(daemon, caller, tool, args);
    let (Some((provider, model)), Some((bot, own))) = (asked, bot_of(daemon, caller)) else {
        return deed;
    };
    let session = tool != "agent_launch" || crate::tree::starts_session(args);
    let Some(line) = lines(&bot, &own, session).into_iter().next() else {
        return deed;
    };
    let title = providers::get(&provider).map(|known| known.title);
    let named = match (title, model.as_str()) {
        (Some(title), None) => Some(format!("the usual model of {title}")),
        (Some(title), Some(model)) => {
            let offered = providers::models_of(daemon, &provider);
            let ids = offered.iter().filter_map(|of| of["id"].as_str());
            // One its provider does not list is said as the bot wrote it, when that is a name.
            match flottille_protocol::models::listed_model(ids, model) {
                Some(_) => Some(shown(daemon, &provider, model, None)),
                None => plain(model).map(|model| format!("{title} · {model}")),
            }
        }
        (None, _) => None,
    };
    let usual = shown(
        daemon,
        provider_of(&line),
        &line.model,
        line.effort.as_deref(),
    );
    let (what, whose) = match (tool, session) {
        ("agent_launch", true) => ("a session", "its sessions"),
        ("agent_launch", false) => ("a helper", "its helpers"),
        _ => ("a routine", "its sessions"),
    };
    deed.with("runs_on", json!({"provider": provider, "model": model}))
        .on_other_model(named.as_deref(), what, whose, &usual)
}

/// Whether `now`, what a call does, is what the user allowed as they `read` it. One asked for its
/// model is held to that model: the list, and how its card names a model, may change while it waits.
pub(crate) fn same_deed(read: &Value, now: &Value) -> bool {
    if read["runs_on"].is_null() {
        return now == read;
    }
    let bare = |deed: &Value| {
        let mut deed = deed.clone();
        if let Some(deed) = deed.as_object_mut() {
            deed.remove("runs_on");
            deed.remove("says");
        }
        deed
    };
    // The list has it by now, or there is none any more: nothing is asked of it.
    let given = now["runs_on"].is_null();
    (given || now["runs_on"] == read["runs_on"]) && bare(now) == bare(read)
}

/// Says on the `card` of a bot's call which model it asks for, and for what: the first line of what it
/// does. That it is out of the list, and the usual one, is its [`deed`]'s.
pub(crate) fn card(
    daemon: &Daemon,
    grant: &Grant,
    tool: &str,
    args: &Value,
    card: &mut crate::actions::Card,
) {
    let asked = other(daemon, &grant.agent, tool, args);
    let (Some((provider, model)), Some((bot, _))) = (asked, bot_of(daemon, &grant.agent)) else {
        return;
    };
    let session = tool != "agent_launch" || crate::tree::starts_session(args);
    let text = |key: &str| args[key].as_str().unwrap_or_default();
    let named = match model.as_str() {
        Some(model) => shown(daemon, &provider, model, args["effort"].as_str()),
        None => format!(
            "{}, its usual model",
            providers::named(daemon, &provider, None, None).title
        ),
    };
    let what = match (tool, session) {
        ("agent_launch", true) => format!("the session \"{}\"", text("title")),
        ("agent_launch", false) => format!("its helper \"{}\"", text("title")),
        _ => {
            let name = args["name"].as_str().filter(|_| text("action") == "create");
            format!("the routine {}", name.unwrap_or_else(|| text("routine")))
        }
    };
    let on = machine_of(daemon, &grant.agent, tool, args)
        .map(|machine| format!(" on {machine}"))
        .unwrap_or_default();
    let alone = card.says.is_empty();
    card.says.insert(
        0,
        format!("{} wants to use {named} for {what}{on}", bot.name),
    );
    if alone && tool == "agent_launch" {
        card.says.push(format!(
            "{}{}",
            flottille_core::approval::FIRST_MESSAGE,
            text("brief")
        ));
    }
}

/// A model by the name its provider gives it, with the effort when one is said.
fn shown(daemon: &Daemon, provider: &str, model: &str, effort: Option<&str>) -> String {
    let named = providers::named(daemon, provider, Some(model), effort);
    match effort {
        Some(effort) => format!("{} · {} · {effort}", named.title, named.model),
        None => format!("{} · {}", named.title, named.model),
    }
}

/// What its provider says of the model `line` names, for a line the user gave no words.
fn said_of(daemon: &Daemon, line: &ModelLine) -> String {
    match &line.what_for {
        Some(words) => words.trim().to_owned(),
        None => providers::description(daemon, provider_of(line), &line.model).unwrap_or_default(),
    }
}

/// Fills, in the lists of a bot as it is `shown`, what each model is for with what its provider says
/// of it, while the user said nothing, and why one cannot run here any more, which is why it cannot be
/// made the usual one either (`bot.set`).
pub(crate) fn fill(daemon: &Daemon, bot: &Bot, own: &str, shown: &mut Value) {
    let helpers = (!bot.models.helpers_as_sessions).then_some(("helpers_models", false));
    for (key, session) in std::iter::once(("sessions_models", true)).chain(helpers) {
        for (at, line) in lines(bot, own, session).iter().enumerate() {
            if let Some(why) = named_models::lacking(daemon, provider_of(line), None) {
                shown["models"][key][at]["cannot_run"] = why.into();
            }
            if line.what_for.is_none() {
                let said = said_of(daemon, line);
                shown["models"][key][at]["for"] = match said.is_empty() {
                    true => Value::Null,
                    false => said.into(),
                };
            }
        }
    }
}

/// Why a program gives no model to propose.
#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Without {
    NotReady,
    SignedOut,
    NotSaid,
}

/// The model `provider` recommends on `account` and all those it offers there, by their ids: what it
/// said itself for that account, and nothing else.
fn offered_on(
    daemon: &Daemon,
    settings: &Settings,
    provider: &'static Provider,
    account: &str,
) -> Result<(String, Vec<String>), Without> {
    let check = Check::on(provider, &daemon.paths, settings, Version::Known, account);
    if !check.ready() {
        return Err(Without::NotReady);
    }
    // Claude's own login is in the Keychain on macOS, where nothing is looked at.
    let unseen = cfg!(target_os = "macos")
        && provider.name == crate::claude::PROVIDER.name
        && account == DEFAULT_ACCOUNT;
    if !unseen && !accounts::shows_sign_in(&daemon.paths, provider, account) {
        return Err(Without::SignedOut);
    }
    let models = providers::known_models(daemon, &check).ok_or(Without::NotSaid)?;
    let id = |model: &Value| model["id"].as_str().map(str::to_owned);
    let usual = providers::default_among(&models).and_then(id);
    let usual = usual.ok_or(Without::NotSaid)?;
    Ok((usual, models.iter().filter_map(id).collect()))
}

/// `bot.suggest_models`: the lines proposed for the list of a bot, `own` its provider and the account
/// it names, or for a bot that is not made yet; and the programs that give none, with why. Nothing is
/// written.
pub(crate) fn suggested(
    daemon: &Daemon,
    own: Option<(String, Option<String>)>,
) -> Result<Value, Failure> {
    let settings =
        Settings::load(&daemon.paths).map_err(|error| Failure::new("invalid-config", error))?;
    let (own, own_account) = own.unzip();
    let chosen = settings.new_session.as_ref().map(|new| &new.provider);
    let first = own.as_ref().or(chosen).map(String::as_str);
    let mut programs: Vec<_> = providers::PROVIDERS
        .iter()
        .copied()
        .filter(|of| settings.enabled(of.name) || own.as_deref() == Some(of.name))
        .map(|of| {
            let its = own_account.clone().flatten();
            let its = its.filter(|_| own.as_deref() == Some(of.name));
            let account = its.unwrap_or_else(|| settings.active_account(of.name).to_owned());
            (of.name, offered_on(daemon, &settings, of, &account))
        })
        .collect();
    programs.sort_by_key(|(name, _)| Some(*name) != first);
    // A bot's own is the main one whatever it gives; with none, the first that can run.
    let runs = |said: &Result<_, Without>| matches!(said, Ok(_) | Err(Without::NotSaid));
    let main = programs
        .iter()
        .find(|(_, said)| own.is_some() || runs(said));
    let mut models = Vec::new();
    if let Some((main, Ok((usual, offered)))) = main {
        let mut propose = |provider: &str, model: &str, what_for: &str| {
            models.push(ModelLine {
                provider: Some(provider.to_owned()),
                model: model.to_owned(),
                effort: None,
                what_for: Some(what_for.to_owned()),
            });
        };
        propose(main, usual, words::FOR_MOST);
        let small = provider::small_model(main, offered.iter().map(String::as_str));
        if let Some(small) = small.filter(|small| small != usual) {
            propose(main, small, words::FOR_SMALL);
        }
        let mut others = programs.iter().filter(|(name, _)| name != main);
        if let Some((name, usual)) =
            others.find_map(|(name, said)| Some((name, &said.as_ref().ok()?.0)))
        {
            propose(name, usual, words::FOR_SECOND_LOOK);
        }
    }
    let without: Vec<Value> = programs
        .iter()
        .filter_map(|(name, said)| {
            let why = said.as_ref().err()?;
            Some(json!({"provider": name, "why": why}))
        })
        .collect();
    Ok(json!({"models": models, "without": without}))
}

/// What the bot `caller` reads of its models before it launches: its sessions', then its helpers'.
pub(crate) fn guide(daemon: &Daemon, caller: &str) -> Option<String> {
    let (bot, _) = bot_of(daemon, caller)?;
    let of = |session, whose: &str| {
        let any = || {
            format!(
                "Models of {whose}: any model. You take the one you want, and do not ask: named \
                 with its provider, or left out for the usual one."
            )
        };
        told(daemon, caller, session).unwrap_or_else(any)
    };
    let helpers = match bot.models.helpers_as_sessions {
        true => "Models of your helpers: as your sessions.".to_owned(),
        false => of(false, "your helpers"),
    };
    Some(format!("{}\n\n{helpers}", of(true, "your sessions")))
}

/// The models the user gave the bot `caller` for its sessions, or for its helpers, as it reads them:
/// a line each, with what it is for. `None` when they gave none.
pub(crate) fn told(daemon: &Daemon, caller: &str, session: bool) -> Option<String> {
    let (bot, own) = bot_of(daemon, caller)?;
    let lines = lines(&bot, &own, session);
    let of = match session {
        true => "your sessions",
        false => "your helpers",
    };
    let line = |line: &ModelLine| {
        let named = named_models::arguments(provider_of(line), &line.model);
        let effort = line.effort.as_ref();
        let effort = effort.map_or(String::new(), |effort| format!(", effort {effort}"));
        let what_for = match said_of(daemon, line) {
            none if none.is_empty() => String::new(),
            words => format!(": {words}"),
        };
        format!("\n- {named}{effort}{what_for}")
    };
    let listed: String = lines.iter().map(line).collect();
    let rule = match lines.len() {
        0 => return None,
        1 => "You use this one, and ask the user for any other",
        _ => "You pick among these by the task, and ask the user for any other",
    };
    Some(format!(
        "Models of {of}, given by the user. {rule}: a launch that names it is what asks them, each \
         time, and you go on meanwhile. The first is the usual one, taken when you name \
         none:{listed}"
    ))
}

/// What the bot is told of a launch the user denied for its model: the list.
pub(crate) fn told_denied(daemon: &Daemon, request: &flottille_core::approval::Request) -> String {
    if !gate::for_other_model(&request.reasons) {
        return String::new();
    }
    let session = named_by(&request.tool, &request.arguments).is_none_or(|named| named.session);
    let list = told(daemon, &request.agent, session);
    list.map_or(String::new(), |list| format!(" {list}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(provider: &str, model: &str, effort: Option<&str>) -> ModelLine {
        ModelLine {
            provider: Some(provider.into()),
            model: model.into(),
            effort: effort.map(str::to_owned),
            what_for: None,
        }
    }

    fn offered(provider: &str) -> Vec<String> {
        let ids: &[&str] = match provider {
            "claude" => &["default", "opus", "sonnet", "haiku"],
            "opencode" => &["anthropic/claude-sonnet-5", "openai/gpt-5.5"],
            _ => &["gpt-5.5", "gpt-5.5-mini"],
        };
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    fn on(
        lines: &[ModelLine],
        provider: Option<&str>,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<Chosen, String> {
        let named = Named {
            session: true,
            provider,
            model,
            effort,
        };
        among(lines, &named, offered)
    }

    #[test]
    fn an_allow_is_held_to_the_model_and_not_to_the_list() {
        let deed = |runs_on: Value, usual: &str| {
            let deed = Deed::own("agent_launch", "").unwrap();
            let deed = deed.on_other_model(None, "a session", "its sessions", usual);
            deed.with("runs_on", runs_on).to_json()
        };
        let codex = json!({"provider": "codex", "model": "gpt-5.5"});
        let read = deed(codex.clone(), "Claude · Opus");
        assert!(same_deed(&read, &deed(codex, "Claude · Haiku")));
        let given = Deed::own("agent_launch", "").unwrap().to_json();
        assert!(same_deed(&read, &given), "the list has it by now");
        let other = json!({"provider": "opencode", "model": "gpt-5.5"});
        assert!(!same_deed(&read, &deed(other.clone(), "Claude · Opus")));
        assert!(
            !same_deed(&given, &deed(other, "Claude · Opus")),
            "one that did not say it is asked again"
        );
        let removal = Deed::own("routine", "remove").unwrap().to_json();
        assert!(!same_deed(&read, &removal));
    }

    #[test]
    fn a_model_is_a_line_of_the_list_whichever_way_it_is_written() {
        let list = [
            line("claude", "opus", Some("high")),
            line("claude", "sonnet", None),
            line("codex", "gpt-5.5", None),
        ];
        for (provider, model, found) in [
            (None, None, 0),
            (None, Some("opus"), 0),
            (None, Some("sonnet"), 1),
            (None, Some("claude-sonnet-5"), 1),
            (Some("claude"), Some("sonnet"), 1),
            (Some("codex"), None, 2),
            (None, Some("gpt-5.5"), 2),
        ] {
            assert_eq!(
                on(&list, provider, model, None),
                Ok(Chosen::Line(list[found].clone())),
                "{provider:?} {model:?}"
            );
        }
        for (provider, model, named) in [
            (None, "haiku", "claude"),
            (Some("codex"), "gpt-5.5-mini", "codex"),
            (None, "gpt-5.5-mini", "claude"),
            (Some("opencode"), "openai/gpt-5.5", "opencode"),
        ] {
            assert_eq!(
                on(&list, provider, Some(model), None),
                Ok(Chosen::Other(named.into(), Some(model.into()))),
                "{provider:?} {model}"
            );
        }
        let opencode = on(&list, Some("opencode"), None, None);
        assert_eq!(opencode, Ok(Chosen::Other("opencode".into(), None)));
        assert_eq!(on(&[], None, Some("haiku"), None), Ok(Chosen::Any));
    }

    #[test]
    fn another_effort_of_a_model_of_the_list_is_that_model() {
        let list = [
            line("claude", "opus", Some("low")),
            line("claude", "opus", Some("high")),
        ];
        for (effort, taken) in [
            (None, "low"),
            (Some("high"), "high"),
            (Some("medium"), "medium"),
        ] {
            assert_eq!(
                on(&list, None, Some("opus"), effort),
                Ok(Chosen::Line(line("claude", "opus", Some(taken))))
            );
        }
    }

    #[test]
    fn a_model_two_providers_of_the_list_offer_is_refused_with_both() {
        let list = [
            line("claude", "sonnet", None),
            line("opencode", "anthropic/claude-sonnet-5", None),
        ];
        let why = on(&list, None, Some("sonnet"), None).unwrap_err();
        for line in &list {
            let call = named_models::arguments(provider_of(line), &line.model);
            assert!(why.contains(&call), "{why}");
        }
        let one = on(&list, Some("opencode"), Some("sonnet"), None);
        assert_eq!(one, Ok(Chosen::Line(list[1].clone())));
    }
}
