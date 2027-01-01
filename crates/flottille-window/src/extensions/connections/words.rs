//! An action's name in words (#2833): what a service calls `search_documents` is shown "Search
//! documents". They are only what is shown: what is allowed, and what a bot calls, stays the name,
//! which is told beside them. Every word of the name is kept, in its order, so that they say no
//! less than it does; a name that is no words is shown as it is.

/// The words written in capitals.
const CAPITALS: &[&str] = &[
    "ai", "api", "csv", "html", "http", "id", "json", "pdf", "sql", "ui", "url", "xml",
];

/// The longest a word is: longer, it is several run together.
const LONGEST: usize = 14;

/// The words of a name: `listIssues`, `list_issues` and `list-issues` are `list issues`. `None`
/// for a name with a part that cannot be read: a number, a letter alone, letters with no vowel.
fn of(name: &str) -> Option<String> {
    let mut words = vec![String::new()];
    let mut lower = false;
    for c in name.chars() {
        match c {
            '_' | '-' | '.' | '/' | ' ' => words.push(String::new()),
            c if c.is_ascii_alphabetic() => {
                if c.is_ascii_uppercase() && lower {
                    words.push(String::new());
                }
                words.last_mut()?.push(c.to_ascii_lowercase());
            }
            _ => return None,
        }
        lower = c.is_ascii_lowercase();
    }
    words.retain(|word| !word.is_empty());
    let reads = |word: &String| {
        CAPITALS.contains(&word.as_str())
            || word == "a"
            || ((2..=LONGEST).contains(&word.len())
                && word.contains(['a', 'e', 'i', 'o', 'u', 'y']))
    };
    if words.is_empty() || !words.iter().all(reads) {
        return None;
    }
    let said: Vec<String> = words
        .into_iter()
        .map(|word| match CAPITALS.contains(&word.as_str()) {
            true => word.to_uppercase(),
            false => word,
        })
        .collect();
    let said = said.join(" ");
    let (first, rest) = said.split_at(1);
    Some(format!("{}{rest}", first.to_uppercase()))
}

/// The words of each of `names`. Two that would be said the same are each said by their name.
pub(super) fn of_all(names: &[&str]) -> Vec<Option<String>> {
    let words: Vec<Option<String>> = names.iter().map(|name| of(name)).collect();
    let alone = |said: &String| {
        let same = words.iter().flatten().filter(|other| *other == said);
        same.count() == 1
    };
    words
        .iter()
        .map(|said| said.clone().filter(alone))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_said_in_words() {
        for (name, said) in [
            ("search_documents", "Search documents"),
            ("listIssues", "List issues"),
            ("tracker-create-issue", "Tracker create issue"),
            ("get_page_url", "Get page URL"),
            ("search", "Search"),
            ("add_a_label", "Add a label"),
        ] {
            assert_eq!(of(name).as_deref(), Some(said), "{name}");
        }
    }

    #[test]
    fn an_action_whose_name_cannot_be_made_words_is_said_by_its_code_name() {
        for name in [
            "q7_zz",
            "x",
            "_",
            "",
            "get_page_2",
            "rn_qry",
            "searchdocumentsbyname",
            "été",
        ] {
            assert_eq!(of(name), None, "{name}");
        }
    }

    #[test]
    fn two_actions_that_would_be_said_the_same_keep_their_names() {
        assert_eq!(
            of_all(&["list_issues", "listIssues", "search"]),
            [None, None, Some("Search".to_owned())]
        );
    }
}
