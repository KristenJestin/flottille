//! A passage of a document as a field of its own holds it, and the whole text once it is written
//! there: what stands before its words (an item's mark, a title's `#`, the indentation of what holds
//! it) is not typed, and stays.

use super::merge::{self, Kind, Said};

/// What the user types of a passage; none for a table, which is not corrected by its Markdown. A
/// quote, code and a task are their Markdown.
pub fn words(passage: &Said) -> Option<String> {
    let mark = mark(passage)?;
    let mut lines = passage.text.split('\n');
    let mut said = lines.next()?.get(mark.len()..)?.to_owned();
    for line in lines {
        let blank = line.len() - line.trim_start_matches([' ', '\t']).len();
        said.push('\n');
        said.push_str(&line[blank.min(held(passage, mark))..]);
    }
    Some(said)
}

/// `text` with `words` in place of what its passage `at` said, which is taken out when they say
/// nothing; none when it has no such passage, or it is a table's.
pub fn corrected(text: &str, at: usize, words: &str) -> Option<String> {
    let text = merge::normal(text);
    let passages = merge::passages(&text);
    let passage = passages.get(at)?;
    let mark = mark(passage)?;
    let from = *merge::places(&text).get(at)?;
    let (before, after) = (&text[..from], &text[from + passage.text.len()..]);
    let words = merge::normal(words);
    let words = words.trim_end();
    if words.trim().is_empty() {
        // What stood after it does not join what stood before.
        let rest = after.trim_start_matches(['\n', ' ', '\t']);
        let blank = &after[..after.len() - rest.len()];
        let indented = blank.rfind('\n').map_or("", |end| &blank[end + 1..]);
        let kept = before.trim_end();
        let over = match before[kept.len()..].matches('\n').count() {
            0 => "",
            1 if blank.matches('\n').count() < 2 => "\n",
            _ => "\n\n",
        };
        return Some(merge::normal(&format!("{kept}{over}{indented}{rest}")));
    }
    let blank = " ".repeat(held(passage, mark));
    let mut said = mark.to_owned();
    // An item that said nothing has no blank after its mark.
    if !mark.is_empty() && !mark.ends_with([' ', '\t']) {
        said.push(' ');
    }
    for (number, line) in words.split('\n').enumerate() {
        if number > 0 {
            said.push('\n');
            if !line.trim().is_empty() {
                said.push_str(&blank);
            }
        }
        said.push_str(line);
    }
    Some(merge::normal(&format!("{before}{said}{after}")))
}

/// How far the other lines of a passage go in: an item's under its words.
fn held(passage: &Said, mark: &str) -> usize {
    match passage.kind {
        Kind::Heading => 0,
        _ => mark.chars().count(),
    }
}

/// What stands before the words of a passage.
fn mark(passage: &Said) -> Option<&str> {
    let line = passage.text.split('\n').next()?;
    let blank = line.len() - line.trim_start_matches([' ', '\t']).len();
    let own = &line[blank..];
    let long = match passage.kind {
        Kind::Head | Kind::Row => return None,
        Kind::Heading => own.len() - own.trim_start_matches('#').len(),
        // Of a list in a quote, and a task, whose box is written: the Markdown.
        Kind::Item if own.starts_with('>') => 0,
        Kind::Item => own.find(char::is_whitespace).unwrap_or(own.len()),
        _ => 0,
    };
    if long == 0 {
        return Some(&line[..blank]);
    }
    let rest = &own[long..];
    let words = rest.trim_start_matches([' ', '\t']);
    let task = ["[ ]", "[x]", "[X]"].iter().any(|it| words.starts_with(it));
    match passage.kind == Kind::Item && task {
        true => Some(&line[..blank]),
        false => Some(&line[..line.len() - words.len()]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEEK: &str = "# The week\n\nEleven merged.\nOne waits.\n\n- One\n  and more\n- [x] Two\n\n\
        > - a\n\n```\nlet a = 1;\n```\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n1. Decide\n   - Under\n";

    fn typed(text: &str) -> Vec<Option<String>> {
        merge::passages(text).iter().map(words).collect()
    }

    #[test]
    fn a_passage_is_typed_without_its_mark_a_quote_code_and_a_task_as_their_markdown() {
        let said: Vec<Option<String>> = typed(WEEK);
        let said: Vec<Option<&str>> = said.iter().map(Option::as_deref).collect();
        assert_eq!(
            said,
            [
                Some("The week"),
                Some("Eleven merged.\nOne waits."),
                Some("One\nand more"),
                Some("- [x] Two"),
                Some("> - a"),
                Some("```\nlet a = 1;\n```"),
                None,
                None,
                Some("Decide"),
                Some("Under"),
            ]
        );
    }

    #[test]
    fn what_is_typed_as_it_was_changes_nothing() {
        for (at, words) in typed(WEEK).into_iter().enumerate() {
            let Some(words) = words else {
                assert_eq!(corrected(WEEK, at, "x"), None);
                continue;
            };
            assert_eq!(corrected(WEEK, at, &words).as_deref(), Some(WEEK), "{at}");
        }
        assert_eq!(corrected(WEEK, 99, "x"), None);
    }

    #[test]
    fn a_passage_written_again_stays_where_it_was() {
        let list = "# T\n\n1. Decide\n   - Under\n\nEnd.\n";
        let of = |at, words| corrected(list, at, words).unwrap();
        assert_eq!(of(0, "Title"), "# Title\n\n1. Decide\n   - Under\n\nEnd.\n");
        assert_eq!(
            of(2, "Under\r\n\r\nit all\n"),
            "# T\n\n1. Decide\n   - Under\n\n     it all\n\nEnd.\n"
        );
        assert_eq!(corrected("-\n- b\n", 0, "a").unwrap(), "- a\n- b\n");
    }

    #[test]
    fn a_passage_emptied_is_taken_out_and_joins_nothing() {
        assert_eq!(
            corrected("A.\n\nB.\n\nC.\n", 1, " \n").unwrap(),
            "A.\n\nC.\n"
        );
        assert_eq!(corrected("- a\n- b\n\nC.\n", 1, "").unwrap(), "- a\n\nC.\n");
        assert_eq!(corrected("- a\n- b\n- c\n", 1, "").unwrap(), "- a\n- c\n");
        assert_eq!(
            corrected("- a\n  - b\n  - c\n", 1, "").unwrap(),
            "- a\n  - c\n"
        );
        assert_eq!(corrected("A.\n\nB.\n", 0, "").unwrap(), "B.\n");
        assert_eq!(corrected("A.\n", 0, "").unwrap(), "");
    }
}
