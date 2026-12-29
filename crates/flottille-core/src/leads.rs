//! What a pilot says of the sessions it leads (`docs/design.md` §10, "A pilot sums up"): one
//! summary, the same words in every client, `4 child sessions · 1 needs you · 1 red check ·
//! 1 blocked by Maya`, computed from the lines of its tree.

/// A session the pilot leads, as the summary counts it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Led {
    /// It asks something of the user: a question, a vault entry, a call held, a connection.
    pub needs_you: bool,
    /// Its pull request's checks ended red.
    pub red: bool,
    /// The last run it followed ended red ([`run_ended_red`] of the `run` of its tree's line): a
    /// red check as its pull request's, the session counted once with both.
    pub run_red: bool,
    /// Who it waits on, by name, while it is blocked by someone else; empty otherwise.
    pub blocked_by: Vec<String>,
}

/// What a part of the summary says, which its ink follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// How many it leads.
    Leads,
    NeedsYou,
    Red,
    Blocked,
}

/// One part of the summary, in its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub kind: Kind,
    pub words: String,
}

/// How many sessions a pilot leads, in words: `3 child sessions`.
pub fn child_sessions(count: usize) -> String {
    match count {
        1 => "1 child session".to_owned(),
        n => format!("{n} child sessions"),
    }
}

/// The summary of a pilot that leads `led` (its live led sessions) and has `held` launches of
/// its own held for the user's approval, which need the user too. `None` while it leads nothing:
/// a part with a zero is never said, and neither is a summary of nothing.
pub fn summary(led: &[Led], held: usize) -> Option<Vec<Part>> {
    if led.is_empty() {
        return None;
    }
    let part = |kind, words: String| Part { kind, words };
    let mut parts = vec![part(Kind::Leads, child_sessions(led.len()))];
    let needs = led.iter().filter(|l| l.needs_you).count() + held;
    if needs > 0 {
        let verb = if needs == 1 { "needs" } else { "need" };
        parts.push(part(Kind::NeedsYou, format!("{needs} {verb} you")));
    }
    let red = led.iter().filter(|l| l.red || l.run_red).count();
    if red > 0 {
        let checks = if red == 1 { "check" } else { "checks" };
        parts.push(part(Kind::Red, format!("{red} red {checks}")));
    }
    let blocked: Vec<&Led> = led.iter().filter(|l| !l.blocked_by.is_empty()).collect();
    if !blocked.is_empty() {
        let mut by: Vec<&str> = Vec::new();
        for name in blocked.iter().flat_map(|l| &l.blocked_by) {
            if !by.contains(&name.as_str()) {
                by.push(name);
            }
        }
        parts.push(part(
            Kind::Blocked,
            format!("{} blocked by {}", blocked.len(), by.join(", ")),
        ));
    }
    Some(parts)
}

/// Whether a followed run that ended with `result` (the forge's word as the tree's line says it:
/// `failure`, `timed out`, `successful`) ended red: anything but a success, a skip or a stop, as
/// a pull request's check that ended so fails (a stopped Bitbucket check is `stopped`, not
/// failing). `completed`, said when the forge gave no word, is not red.
pub fn run_ended_red(result: &str) -> bool {
    !matches!(
        result,
        "success" | "successful" | "skipped" | "neutral" | "stopped" | "completed" | ""
    )
}

/// The summary in words, its parts joined: `4 child sessions · 1 needs you`.
pub fn words(parts: &[Part]) -> String {
    parts
        .iter()
        .map(|part| part.words.as_str())
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(led: &[Led], held: usize) -> Option<String> {
        summary(led, held).map(|parts| words(&parts))
    }

    #[test]
    fn a_session_that_leads_nothing_has_no_summary() {
        assert_eq!(said(&[], 0), None);
        // Its own held launch is no session it leads yet.
        assert_eq!(said(&[], 1), None);
    }

    #[test]
    fn the_summary_counts_what_needs_the_user_red_checks_and_who_blocks() {
        let quiet = Led::default();
        let needs = Led {
            needs_you: true,
            ..Led::default()
        };
        let red = Led {
            red: true,
            ..Led::default()
        };
        let maya = Led {
            blocked_by: vec!["Maya".into()],
            ..Led::default()
        };
        assert_eq!(
            said(std::slice::from_ref(&quiet), 0).as_deref(),
            Some("1 child session")
        );
        assert_eq!(
            said(
                &[quiet.clone(), needs.clone(), red.clone(), maya.clone()],
                0
            )
            .as_deref(),
            Some("4 child sessions · 1 needs you · 1 red check · 1 blocked by Maya")
        );
        let noor = Led {
            blocked_by: vec!["Noor".into(), "Maya".into()],
            ..Led::default()
        };
        assert_eq!(
            said(&[needs.clone(), needs, red.clone(), red, maya, noor], 0).as_deref(),
            Some("6 child sessions · 2 need you · 2 red checks · 2 blocked by Maya, Noor")
        );
        let parts = summary(&[quiet, Led::default()], 0).unwrap();
        assert_eq!(parts.len(), 1, "a part with a zero is not said: {parts:?}");
        assert_eq!(parts[0].kind, Kind::Leads);
    }

    #[test]
    fn a_held_launch_of_the_pilot_counts_as_needing_the_user() {
        let led = [Led::default()];
        assert_eq!(
            said(&led, 1).as_deref(),
            Some("1 child session · 1 needs you")
        );
        let parts = summary(&led, 1).unwrap();
        assert_eq!(parts[1].kind, Kind::NeedsYou);
        let asking = [Led {
            needs_you: true,
            ..Led::default()
        }];
        assert_eq!(
            said(&asking, 2).as_deref(),
            Some("1 child session · 3 need you")
        );
    }

    #[test]
    fn a_followed_run_that_ended_red_counts_as_a_red_check() {
        let run = Led {
            run_red: true,
            ..Led::default()
        };
        assert_eq!(
            said(std::slice::from_ref(&run), 0).as_deref(),
            Some("1 child session · 1 red check")
        );
        // A session whose pull request and followed run both ended red is one red session.
        let both = Led {
            red: true,
            run_red: true,
            ..Led::default()
        };
        assert_eq!(
            said(&[run, both, Led::default()], 0).as_deref(),
            Some("3 child sessions · 2 red checks")
        );
    }

    #[test]
    fn a_run_ended_red_unless_it_succeeded_or_was_skipped() {
        for red in [
            "failure",
            "timed out",
            "cancelled",
            "startup failure",
            "failed",
            "error",
        ] {
            assert!(run_ended_red(red), "{red}");
        }
        for green in [
            "success",
            "successful",
            "skipped",
            "neutral",
            "completed",
            "",
        ] {
            assert!(!run_ended_red(green), "{green}");
        }
        // A Bitbucket run someone stopped is not red, as a stopped check of a pull request is
        // neither failing nor running.
        assert!(!run_ended_red("stopped"));
    }
}
