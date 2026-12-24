//! The tool `routine` (`docs/tools.md`, "Routines"): what the user does with a routine, the
//! agent they talk to does too, always in its own project. `list`, `show` and `result` read at
//! once; `create`, `edit`, `pause`, `resume`, `run` and `remove` are writes the gate judges as the
//! other writes of the project, each said in words, and done by the daemon's own `routine.*`
//! methods. A routine never gets a mode above its author's session: the session that could
//! schedule an Auto session for itself would give itself more than its user did.

use std::sync::Arc;

use flottille_core::agent::GateMode;
use flottille_core::routine::{self, Routine, Run};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::mcp::{Grant, Outcome, arguments};
use crate::projects::Failure;
use crate::routines;

pub const TOOL: &str = "routine";

const ACTIONS: &str = "list, show, result, signals, create, edit, pause, resume, run and remove";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    dead_code,
    reason = "a field the daemon reads is declared to check its type; its value passes on as given"
)]
struct Call {
    action: String,
    /// The routine acted on, by its name: every action's but list and create.
    routine: Option<String>,
    /// create: its name; edit: its new name.
    name: Option<String>,
    prompt: Option<String>,
    /// create, list: `bot`, the caller's own conversation; `session` when left out.
    target: Option<String>,
    schedule: Option<String>,
    event: Option<Value>,
    zone: Option<String>,
    mode: Option<String>,
    rings: Option<String>,
    provider: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    missed_hours: Option<u64>,
    /// result: the day of the run, `YYYY-MM-DD` in the routine's zone; the last when left out.
    date: Option<String>,
}

/// The fields a create or an edit passes on to the daemon as they were given.
const FIELDS: [&str; 11] = [
    "name",
    "prompt",
    "schedule",
    "event",
    "zone",
    "mode",
    "rings",
    "provider",
    "model",
    "effort",
    "missed_hours",
];

/// Whether a call of the tool writes: what the gate judges.
pub fn writes(args: &Value) -> bool {
    matches!(
        args["action"].as_str(),
        Some("create" | "edit" | "pause" | "resume" | "run" | "remove")
    )
}

/// Whether a call of the tool only reads: what a read-only routine's run may make.
pub fn reads(args: &Value) -> bool {
    matches!(
        args["action"].as_str(),
        Some("list" | "show" | "result" | "signals")
    )
}

/// Whether the call of the bot `caller` is about no project: the programs heard, the routines that
/// wake it in its own conversation (`target`), or one of them by its name.
pub fn of_no_project(daemon: &Daemon, caller: &str, args: &Value) -> bool {
    args["action"] == "signals"
        || args["target"] == "bot"
        || args["routine"].as_str().is_some_and(|key| {
            daemon
                .read(|store| store.routine(key))
                .ok()
                .flatten()
                .is_some_and(|routine| wakes(&routine, caller))
        })
}

/// Whether the routine wakes the bot `agent` in its own conversation.
fn wakes(routine: &Routine, agent: &str) -> bool {
    routine.wakes_bot && routine.bot.as_deref() == Some(agent)
}

/// How far a mode lets a session go: a routine's, or its author's.
fn rank(mode: &str) -> u8 {
    match mode {
        routine::READ_ONLY => 0,
        routine::ASK => 1,
        _ => 2,
    }
}

/// The refusal of a routine whose mode would be above the caller's session's, `None` when it is
/// not. Read when the call is asked and again when it is done: the session's mode may have
/// changed in between.
fn above_its_author(daemon: &Daemon, grant: &Grant, mode: &str) -> Option<String> {
    let session = crate::judge::mode(daemon, &grant.agent);
    let most = match session {
        GateMode::Ask => routine::ASK,
        GateMode::Auto | GateMode::Full => routine::AUTO,
    };
    (routine::MODES.contains(&mode) && rank(mode) > rank(most)).then(|| {
        format!(
            "refused: this session is in {} mode: a routine it creates or edits is read_only or \
             ask, never {mode}: a routine never gets more than the session that made it",
            session.as_str()
        )
    })
}

/// Why a call that leaves a routine running in `ask` or `auto`, or waking its bot, is the user's
/// to decide, in every mode (`gate::routine_runs`): a create, an edit or a resume. `None` for any
/// other.
pub fn leaves_running(daemon: &Daemon, grant: &Grant, args: &Value) -> Option<&'static str> {
    let call = arguments::<Call>(TOOL, args.clone()).ok()?;
    let mode = match call.action.as_str() {
        "create" if wakes_caller(&call) => return Some(crate::gate::ROUTINE_WAKES),
        "create" => mode_after(&call, None),
        "edit" | "resume" => match own(daemon, grant, call.routine.as_deref()) {
            Ok(routine) if routine.wakes_bot => return Some(crate::gate::ROUTINE_WAKES),
            Ok(routine) if call.action == "edit" => mode_after(&call, Some(&routine)),
            Ok(routine) => routine.mode,
            Err(_) => return None,
        },
        _ => return None,
    };
    (mode != routine::READ_ONLY).then_some(crate::gate::ROUTINE_RUNS)
}

/// Whether a call names the caller's own conversation.
fn wakes_caller(call: &Call) -> bool {
    call.target.as_deref() == Some("bot")
}

/// The name of the caller, for a call that names its own conversation; refused for one that has
/// none, or a target there is not.
fn target_of(daemon: &Daemon, grant: &Grant, call: &Call) -> Result<Option<String>, Outcome> {
    match call.target.as_deref() {
        None | Some("session") => Ok(None),
        Some("bot") => crate::bots::of_record(daemon, &grant.agent)
            .map(|bot| Some(bot.name))
            .ok_or_else(|| {
                Outcome::Refused(
                    "refused: only a bot is woken in its own conversation: leave target out, each \
                     run is then a new session of the project"
                        .into(),
                )
            }),
        Some(other) => Err(Outcome::Invalid(format!(
            "refused: there is no target {other}: a routine starts a session, or wakes the bot \
             that makes it (bot)"
        ))),
    }
}

/// The refusal of a write of a routine made by a session a routine's run started, or by its
/// tree: a run that could change routines could change what runs next, its own included. The flag
/// on the session's own row holds whatever becomes of the routine (a removal forgets its runs);
/// the run's own row covers the moment before the flag, and a store that cannot be read refuses.
pub fn refuses_a_run(daemon: &Daemon, agent: &str, tool: &str, args: &Value) -> Option<String> {
    if tool != TOOL || !writes(args) {
        return None;
    }
    let root = crate::tree::root_of(daemon, agent);
    let flagged = |id: &str| daemon.read(|store| store.routine_run_session(id));
    is_a_run([
        flagged(agent),
        flagged(&root),
        daemon
            .read(|store| store.routine_run_of(&root))
            .map(|run| run.is_some()),
    ])
    .then(|| {
        "refused: this session is a routine's run: it reads routines (list, show, result) \
         and never creates, edits, pauses, resumes, runs or removes one"
            .to_owned()
    })
}

/// Whether any of the checks says the session is a run; one that could not be made says so too,
/// so that a failing store never lets a write through.
fn is_a_run<E>(checks: impl IntoIterator<Item = Result<bool, E>>) -> bool {
    checks.into_iter().any(|check| check.unwrap_or(true))
}

/// The refusal of a call that gives a routine that wakes a bot what only a run's session has,
/// before anything is asked.
fn of_a_session(args: &Value) -> Result<(), Outcome> {
    let field = ["mode", "rings", "provider", "model", "effort"]
        .into_iter()
        .find(|field| !args[*field].is_null());
    match field {
        Some(field) => Err(Outcome::Refused(format!(
            "refused: a routine that wakes you takes no {field}: it is yours, as your mode and \
             your model are; leave it out"
        ))),
        None => Ok(()),
    }
}

/// The routine of the caller's project named `key`, or one that wakes the caller; another
/// project's, or another bot's, is none.
fn own(daemon: &Daemon, grant: &Grant, key: Option<&str>) -> Result<Routine, Outcome> {
    let Some(key) = key else {
        return Err(Outcome::Invalid(
            "refused: this action needs routine, the routine's name: {\"action\": \"show\", \
             \"routine\": \"Tickets to review\"}"
                .into(),
        ));
    };
    match daemon.read(|store| store.routine(key)) {
        Ok(Some(routine)) if wakes(&routine, &grant.agent) => Ok(routine),
        Ok(Some(routine)) if !routine.wakes_bot && routine.project == grant.place.project => {
            Ok(routine)
        }
        Ok(_) => Err(Outcome::Refused(format!(
            "refused: project {} has no routine {key}: list names them",
            grant.place.project
        ))),
        Err(error) => Err(Outcome::Failed(error.to_string())),
    }
}

fn refusal(failure: Failure) -> Outcome {
    match failure.code {
        "unavailable" | "invalid-config" => Outcome::Failed(failure.message),
        _ => Outcome::Refused(format!("refused: {}", failure.message)),
    }
}

/// The mode a create or an edit leaves the routine in.
fn mode_after(call: &Call, routine: Option<&Routine>) -> String {
    call.mode
        .clone()
        .or_else(|| routine.map(|r| r.mode.clone()))
        .unwrap_or_else(|| routine::READ_ONLY.to_owned())
}

fn mode_said(mode: &str) -> &'static str {
    match mode {
        routine::ASK => "Ask",
        routine::AUTO => "Auto",
        _ => "Read only",
    }
}

/// What a write does, in words, for the card the user reads; or why it cannot be done, refused
/// before anything is asked.
pub fn says(daemon: &Daemon, grant: &Grant, args: &Value) -> Result<Vec<String>, Outcome> {
    let call: Call = arguments(TOOL, args.clone())?;
    if !writes(args) {
        return match call.action.as_str() {
            "list" | "show" | "result" | "signals" => Ok(Vec::new()),
            other => Err(unknown(other)),
        };
    }
    let routine = match call.action.as_str() {
        "create" => None,
        _ => Some(own(daemon, grant, call.routine.as_deref())?),
    };
    let named = |r: &Option<Routine>| r.as_ref().map_or("", |r| r.name.as_str()).to_owned();
    let said = match call.action.as_str() {
        "create" => {
            let mode = mode_after(&call, None);
            let bot = target_of(daemon, grant, &call)?;
            if bot.is_some() {
                of_a_session(args)?;
            }
            if let Some(why) = above_its_author(daemon, grant, &mode) {
                return Err(Outcome::Refused(why));
            }
            let Some(name) = &call.name else {
                return Err(Outcome::Invalid(
                    "refused: create needs name, prompt and a schedule or an event".into(),
                ));
            };
            // Names are unique across projects: whose it is, is not this project's to know.
            if let Ok(Some(_)) = daemon.read(|store| store.routine(name)) {
                return Err(Outcome::Refused(format!(
                    "refused: the name {name} is taken: choose another"
                )));
            }
            let trigger = match (&call.schedule, &call.event) {
                (Some(schedule), _) => schedule.clone(),
                (None, Some(event)) => routines::events::said(event),
                (None, None) => {
                    return Err(Outcome::Invalid(
                        "refused: a routine runs on a schedule or on an event: give one of them"
                            .into(),
                    ));
                }
            };
            if let Some(bot) = bot {
                return Ok(vec![
                    format!(
                        "Create the routine {name}, which wakes {bot} in its own conversation, in \
                         its mode: {trigger}"
                    ),
                    format!(
                        "What it asks: {}",
                        call.prompt.as_deref().unwrap_or_default()
                    ),
                ]);
            }
            vec![
                format!(
                    "Create the routine {name} in project {}: {trigger}, {}, rings {}",
                    grant.place.project,
                    mode_said(&mode),
                    call.rings.as_deref().unwrap_or(routine::RINGS_SOMETHING)
                ),
                format!("Its prompt: {}", call.prompt.as_deref().unwrap_or_default()),
            ]
        }
        "edit" => {
            if call.date.is_some() {
                return Err(Outcome::Refused(
                    "refused: routine edit takes no date: date is for result".into(),
                ));
            }
            let wakes_bot = routine.as_ref().is_some_and(|r| r.wakes_bot);
            if wakes_bot {
                of_a_session(args)?;
            }
            let mode = mode_after(&call, routine.as_ref());
            if !wakes_bot && let Some(why) = above_its_author(daemon, grant, &mode) {
                return Err(Outcome::Refused(why));
            }
            let prompt = call
                .prompt
                .as_deref()
                .unwrap_or_else(|| routine.as_ref().map_or("", |r| r.prompt.as_str()));
            // What it runs as once edited, whole, whatever the edit changes.
            let mut said = vec![match wakes_bot {
                true => format!(
                    "Edit the routine {}: it wakes this bot in its own conversation, asked: \
                     {prompt}",
                    named(&routine)
                ),
                false => format!(
                    "Edit the routine {}: its runs are new sessions in {}, asked: {prompt}",
                    named(&routine),
                    mode_said(&mode)
                ),
            }];
            for field in FIELDS
                .into_iter()
                .filter(|f| !matches!(*f, "prompt" | "mode"))
            {
                if let Some(value) = args.get(field) {
                    let value = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned);
                    said.push(format!("Its {}: {value}", field.replace('_', " ")));
                }
            }
            said
        }
        "pause" => vec![format!(
            "Pause the routine {}: no run until it is resumed",
            named(&routine)
        )],
        "resume" => {
            let r = routine.as_ref().expect("an action on a routine");
            vec![format!(
                "Resume the routine {}: its runs start again, each {}, asked: {}",
                r.name,
                run_said(r),
                r.prompt
            )]
        }
        "run" => {
            let r = routine.as_ref().expect("an action on a routine");
            vec![format!(
                "Run the routine {} now: {}, asked: {}",
                r.name,
                run_said(r),
                r.prompt
            )]
        }
        _ => vec![format!(
            "Remove the routine {} and its history (the sessions of its runs stay)",
            named(&routine)
        )],
    };
    Ok(said)
}

/// What a run of the routine is, in words.
fn run_said(routine: &Routine) -> String {
    match routine.wakes_bot {
        true => "a wake of this bot in its own conversation".to_owned(),
        false => format!("a new session in {}", mode_said(&routine.mode)),
    }
}

fn unknown(action: &str) -> Outcome {
    Outcome::Invalid(format!(
        "refused: routine has no action {action}: its actions are {ACTIONS}"
    ))
}

fn answered(answer: Result<Value, Failure>) -> Outcome {
    match answer {
        Ok(value) => Outcome::Done(serde_json::to_string_pretty(&value).unwrap_or_default()),
        Err(failure) => refusal(failure),
    }
}

/// Performs a call of the tool, allowed by the gate.
pub fn tool(daemon: &Arc<Daemon>, grant: &Grant, args: Value) -> Outcome {
    let call: Call = match arguments(TOOL, args.clone()) {
        Ok(call) => call,
        Err(refused) => return refused,
    };
    let project = grant.place.project.clone();
    // Only the fields given, as the daemon's methods take them.
    let given = || {
        let mut params = json!({});
        for field in FIELDS {
            if let Some(value) = args.get(field) {
                params[field] = value.clone();
            }
        }
        params
    };
    let bot = match target_of(daemon, grant, &call) {
        Ok(bot) => bot,
        Err(refused) => return refused,
    };
    match call.action.as_str() {
        "signals" => answered(crate::signals::list(daemon)),
        "list" => answered(routines::call(
            daemon,
            "routine.list",
            match bot {
                Some(_) => json!({"bot": grant.agent}),
                None => json!({"project": project}),
            },
        )),
        "create" if bot.is_some() => {
            let mut params = given();
            params["bot"] = json!(grant.agent);
            answered(routines::add(daemon, params, Some(&grant.agent)))
        }
        "create" => {
            if let Some(why) = above_its_author(daemon, grant, &mode_after(&call, None)) {
                return Outcome::Refused(why);
            }
            let mut params = given();
            params["project"] = json!(project);
            answered(routines::add(daemon, params, Some(&grant.agent)))
        }
        action => {
            let routine = match own(daemon, grant, call.routine.as_deref()) {
                Ok(routine) => routine,
                Err(refused) => return refused,
            };
            let named = json!({"routine": routine.id});
            match action {
                "show" => answered(routines::call(daemon, "routine.show", named)),
                "result" => result(daemon, &routine, call.date.as_deref()),
                "edit" => {
                    let mode = mode_after(&call, Some(&routine));
                    if !routine.wakes_bot
                        && let Some(why) = above_its_author(daemon, grant, &mode)
                    {
                        return Outcome::Refused(why);
                    }
                    let mut params = given();
                    params["routine"] = json!(routine.id);
                    crate::routines::events::said_whole(&mut params, routine.event.as_ref());
                    answered(routines::edit(daemon, params, Some(&grant.agent)))
                }
                "run" => {
                    // What it starts itself counts in what the routine may, so that it is no loop.
                    if routine.wakes_bot
                        && let Some(until) = routines::events::free_at(daemon, &routine)
                    {
                        return Outcome::Refused(format!(
                            "refused: {} woke you as often as it may: again at {}",
                            routine.name,
                            hour_of(&routine, until)
                        ));
                    }
                    answered(routines::run_now(daemon, &routine, false))
                }
                "pause" | "resume" | "remove" => {
                    answered(routines::call(daemon, &format!("routine.{action}"), named))
                }
                other => unknown(other),
            }
        }
    }
}

/// The hour of `at`, in the routine's zone.
fn hour_of(routine: &Routine, at: u64) -> String {
    i64::try_from(at)
        .ok()
        .and_then(|at| Timestamp::from_millisecond(at).ok())
        .map(|at| {
            at.to_zoned(routines::zone_of(routine))
                .strftime("%H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// The day a run started, in the routine's zone.
fn day_of(routine: &Routine, run: &Run) -> Option<String> {
    let at = Timestamp::from_millisecond(i64::try_from(run.started_at).ok()?).ok()?;
    Some(at.to_zoned(routines::zone_of(routine)).date().to_string())
}

/// `result`: the last run that gave one, or the last of that day.
fn result(daemon: &Daemon, routine: &Routine, date: Option<&str>) -> Outcome {
    let runs = match daemon.read(|store| store.routine_runs(&routine.id, routines::HISTORY)) {
        Ok(runs) => runs,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    let found = runs.iter().find(|run| {
        matches!(
            run.outcome.as_str(),
            routine::SOMETHING | routine::NOTHING | routine::GOES_ON
        ) && date.is_none_or(|date| day_of(routine, run).as_deref() == Some(date))
    });
    match found {
        Some(run) => Outcome::Done(
            serde_json::to_string_pretty(&json!({"routine": routine.name, "run": run.to_json()}))
                .unwrap_or_default(),
        ),
        None => Outcome::Refused(match date {
            Some(date) => format!(
                "refused: the routine {} gave no result on {date} (a day YYYY-MM-DD in its \
                 zone): show lists its runs",
                routine.name
            ),
            None => format!(
                "refused: the routine {} has given no result yet: show lists its runs",
                routine.name
            ),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_that_cannot_be_read_refuses_the_write() {
        let broken = || Err::<bool, String>("the store is locked".into());
        assert!(is_a_run([Ok(false), broken()]), "fails closed");
        assert!(is_a_run([Ok::<_, String>(false), Ok(true)]));
        assert!(!is_a_run([Ok::<_, String>(false), Ok(false)]));
    }
}
