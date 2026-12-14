//! How a provider's models are named (`docs/agents.md`, "The options"): which listed id a model
//! asked answers to, and which one a stored id runs on. Shared by the daemon, the window and the
//! phone, which all name a session's model the same way.

/// The model a provider lists that `asked` names: the listed id itself, else the one listed id that
/// is `asked` followed by a date (`-YYYYMMDD`), as a provider's CLI takes `claude-haiku-4-5` for
/// `claude-haiku-4-5-20251001`. None when no listed model, or more than one, answers to it. What
/// the user asks is matched so, never replaced by another model (`resolved_model` is for a model
/// a session was stored on).
pub fn listed_model<'a>(
    offered: impl IntoIterator<Item = &'a str>,
    asked: &str,
) -> Option<&'a str> {
    let offered: Vec<&str> = offered.into_iter().collect();
    if let Some(id) = offered.iter().find(|id| **id == asked) {
        return Some(id);
    }
    let mut dated = offered.into_iter().filter(|id| {
        id.strip_prefix(asked)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(is_date)
    });
    let found = dated.next()?;
    dated.next().is_none().then_some(found)
}

/// The model a session stored on `asked` runs on: the one listed as it is (`listed_model`), else
/// the newest offered of its family (`newest_of_family`): an alias or an id the provider's list
/// dropped runs on what replaced it. None when no model of its family is offered.
pub fn resolved_model<'a>(
    offered: impl IntoIterator<Item = &'a str>,
    asked: &str,
) -> Option<&'a str> {
    let offered: Vec<&str> = offered.into_iter().collect();
    listed_model(offered.iter().copied(), asked).or_else(|| newest_of_family(offered, asked))
}

fn is_date(part: &str) -> bool {
    part.len() == 8 && part.bytes().all(|b| b.is_ascii_digit())
}

fn digits(part: &str, len: usize) -> bool {
    part.len() == len && part.bytes().all(|b| b.is_ascii_digit())
}

/// An id cut into its family (its words: `claude-fable` of `claude-fable-5-2`, `fable` of the
/// alias), its version (`[5, 2]`) and its date (`20250807` of `-20250807` or `-2025-08-07`),
/// if it has one.
fn family_of(id: &str) -> (Vec<&str>, Vec<u64>, Option<String>) {
    let mut words = Vec::new();
    let mut version = Vec::new();
    let mut date = None;
    let parts: Vec<&str> = id.split('-').collect();
    let mut i = 0;
    while i < parts.len() {
        let part = parts[i];
        if is_date(part) {
            date = Some(part.to_owned());
        } else if digits(part, 4)
            && parts.get(i + 1).is_some_and(|month| digits(month, 2))
            && parts.get(i + 2).is_some_and(|day| digits(day, 2))
        {
            date = Some(parts[i..i + 3].concat());
            i += 2;
        } else if !part.is_empty() && part.split('.').all(|n| n.parse::<u64>().is_ok()) {
            version.extend(part.split('.').filter_map(|n| n.parse::<u64>().ok()));
        } else {
            words.push(part);
        }
        i += 1;
    }
    (words, version, date)
}

/// The newest offered model of `asked`'s family: one whose words end with `asked`'s (the alias
/// `fable` is of `claude-fable-*`), the highest version first, then the latest date, then the
/// id: the order of the list says nothing.
fn newest_of_family<'a>(offered: Vec<&'a str>, asked: &str) -> Option<&'a str> {
    let (family, _, _) = family_of(asked);
    if family.is_empty() || asked == OWN_CHOICE {
        return None;
    }
    offered
        .into_iter()
        .filter(|id| *id != OWN_CHOICE)
        .map(|id| (family_of(id), id))
        .filter(|((words, _, _), _)| words.ends_with(&family))
        .max_by(|((_, a, x), i), ((_, b, y), j)| a.cmp(b).then(x.cmp(y)).then(i.cmp(j)))
        .map(|(_, id)| id)
}

/// The value a provider gives for "its own choice" of a model or an effort. Flottille never leaves
/// a session on it: it applies what it stands for, by its name.
pub const OWN_CHOICE: &str = "default";
