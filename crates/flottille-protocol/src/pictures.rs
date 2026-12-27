//! The pictures of a message: the marker that stands for each in its text, and which message of a
//! prompt each one came with. Read the same by the daemon, the window and the phone.

use serde_json::Value;

use crate::prompt::{is_replay, sections};

/// The text that stands for a picture where it was put in a message, and where the agent finds
/// it: `[Image 1: photo.png]`, numbered from 1 in the message's order. Its name never holds a
/// `]` nor a line break, so that the marker reads back whole.
pub fn marker(number: usize, name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| if c == ']' || c.is_control() { ' ' } else { c })
        .collect();
    format!("[Image {number}: {}]", name.trim())
}

/// A marker found in a text by [`markers`]: where it is, its number and its picture's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub range: std::ops::Range<usize>,
    pub number: usize,
    pub name: String,
}

/// The markers of `text` ([`marker`]), in their order.
pub fn markers(text: &str) -> Vec<Marker> {
    const OPEN: &str = "[Image ";
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(OPEN).map(|at| from + at) {
        from = at + OPEN.len();
        let rest = &text[from..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let Some(after) = rest[digits..].strip_prefix(": ") else {
            continue;
        };
        let Some(close) = after
            .find([']', '\n'])
            .filter(|&close| after[close..].starts_with(']'))
        else {
            continue;
        };
        let Ok(number) = rest[..digits].parse() else {
            continue;
        };
        let end = from + digits + 2 + close + 1;
        found.push(Marker {
            range: at..end,
            number,
            name: after[..close].to_owned(),
        });
        from = end;
    }
    found
}

/// Whether a delivery of that kind is the user's own words.
fn is_users(kind: &str) -> bool {
    matches!(kind, "" | "user" | "brief")
}

/// How many pictures a delivery's text says it holds: the daemon marks each one, from 1. Past
/// `most`, those of the event, it is only said to be more.
fn marked(body: &str, most: usize) -> usize {
    let found = markers(body);
    (1..=most + 1)
        .take_while(|number| found.iter().any(|marker| marker.number == *number))
        .count()
}

/// The pictures each section of an `agent.prompted` event came with, in the order of `sections`:
/// none for what only gives the agent again what it had. The event says it (`delivery_images`);
/// one stored before it did says the pictures of the whole prompt, which the markers part.
pub fn by_section(data: &Value) -> Vec<Vec<String>> {
    let texts = |value: &Value| -> Vec<String> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|text| text.as_str().map(str::to_owned))
            .collect()
    };
    let found = sections(data["text"].as_str().unwrap_or_default());
    if let Some(said) = data["delivery_images"].as_array()
        && said.len() == found.len()
    {
        return said.iter().map(texts).collect();
    }
    let mut held = vec![Vec::new(); found.len()];
    let names = texts(&data["images"]);
    if names.is_empty() {
        return held;
    }
    let ids = texts(&data["deliveries"]);
    let replays = |at: usize| ids.len() == found.len() && is_replay(&ids[at]);
    // A turn that was cut is taken up by a `resume`, which carries its pictures again.
    let again = |at: usize| replays(at) || found[at].0 == "resume";
    let of = |keep: &dyn Fn(usize) -> bool| -> Vec<usize> {
        (0..found.len()).filter(|at| keep(*at)).collect()
    };
    let users = of(&|at| !again(at) && is_users(&found[at].0));
    // The deliveries whose markers count the pictures of the event are those it named.
    let named = [
        users.clone(),
        of(&|at| !again(at)),
        of(&|at| !replays(at)),
        of(&|_| true),
    ]
    .into_iter()
    .find(|named| {
        let count: usize = named
            .iter()
            .map(|at| marked(&found[*at].1, names.len()))
            .sum();
        count == names.len()
    });
    let most = names.len();
    let mut names = names.into_iter();
    for at in named.unwrap_or_default() {
        held[at] = names.by_ref().take(marked(&found[at].1, most)).collect();
    }
    // When the markers do not count them (a message of before the markers, one that quotes a
    // marker, a file that was missing), they are the user's last message's.
    if let Some(&last) = users.last() {
        held[last].extend(names);
    }
    for at in of(&again) {
        held[at].clear();
    }
    held
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_event_says_which_delivery_each_picture_came_with() {
        let data = json!({
            "text": "[flottille:user]\none\n\n[flottille:memory]\nm\n\n[flottille:user]\ntwo",
            "images": ["a.png", "b.png"],
            "delivery_images": [["a.png"], [], ["b.png"]],
        });
        assert_eq!(by_section(&data), [vec!["a.png"], vec![], vec!["b.png"]]);
    }

    #[test]
    fn an_event_of_before_is_parted_by_its_markers() {
        let data = json!({
            "text": "[flottille:user]\none [Image 1: x.png] [Image 2: y.png]\n\n\
                [flottille:user]\ntwo [Image 1: z.png]\n\n[flottille:child-report]\nDone.",
            "images": ["a.png", "b.png", "c.png"],
        });
        assert_eq!(
            by_section(&data),
            [vec!["a.png", "b.png"], vec!["c.png"], vec![]]
        );
    }

    #[test]
    fn what_a_replay_or_a_turn_taken_up_carried_is_nobodys() {
        let replayed = json!({
            "text": "[flottille:user]\nold [Image 1: x.png]\n\n[flottille:user]\nnew [Image 1: y.png]",
            "deliveries": ["brief-a-1-replay", "user-2"],
            "images": ["old.png", "new.png"],
        });
        assert_eq!(by_section(&replayed), [vec![], vec!["new.png"]]);
        let taken_up = json!({
            "text": "[flottille:resume]\nlook [Image 1: x.png]",
            "deliveries": ["resume-a-1-cut-7"],
            "images": ["old.png"],
        });
        assert_eq!(by_section(&taken_up), [Vec::<String>::new()]);
    }

    #[test]
    fn pictures_with_no_marker_are_the_users_last_message_s() {
        let data = json!({
            "text": "[flottille:user]\nlook\n\n[flottille:child-report]\nDone.",
            "images": ["a.png"],
        });
        assert_eq!(by_section(&data), [vec!["a.png"], vec![]]);
    }

    #[test]
    fn pictures_the_markers_do_not_count_are_the_users_last_message_s() {
        // The first message only quotes a marker.
        let data = json!({
            "text": "[flottille:user]\nwhat is [Image 1: a.png]?\n\n\
                [flottille:user]\nlook [Image 1: b.png]",
            "images": ["b-0.png"],
        });
        assert_eq!(by_section(&data), [vec![], vec!["b-0.png"]]);
        // More markers than pictures: a file was missing.
        let data = json!({
            "text": "[flottille:user]\nboth [Image 1: a.png] [Image 2: b.png]",
            "images": ["b-0.png"],
        });
        assert_eq!(by_section(&data), [["b-0.png"]]);
    }
}
