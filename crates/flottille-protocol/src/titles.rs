//! How a session is titled (`docs/tools.md`, "The session's title"), as the daemon decides it for
//! every client, and as a client works it out in front of a daemon that does not say it yet.

/// What a line of greeting is made of: a line of these words alone says no work.
const GREETING: [&str; 17] = [
    "hello",
    "hi",
    "hey",
    "hiya",
    "howdy",
    "yo",
    "good",
    "morning",
    "afternoon",
    "evening",
    "there",
    "everyone",
    "all",
    "bonjour",
    "salut",
    "hola",
    "greetings",
];

/// Whether a line says what the work is: not a greeting, not a single word.
fn names_work(line: &str) -> bool {
    let words: Vec<String> = line
        .split_whitespace()
        .map(|word| {
            word.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|word| !word.is_empty())
        .collect();
    words.len() > 1 && !words.iter().all(|word| GREETING.contains(&word.as_str()))
}

/// The title a message gives its session: its first line that says what the work is. A greeting
/// or a very short message gives none (`""`).
pub fn title_of(message: &str) -> String {
    message
        .lines()
        .map(str::trim)
        .find(|line| names_work(line))
        .unwrap_or_default()
        .to_owned()
}

/// The title a prompt gives its session: the one of its first message of the user that gives one.
pub fn title_in(prompt: &str) -> Option<String> {
    crate::prompt::sections(prompt)
        .into_iter()
        .filter(|(kind, _)| matches!(kind.as_str(), "" | "user"))
        .map(|(_, body)| title_of(&body))
        .find(|title| !title.is_empty())
}

/// The title a session was given: by its agent or the user (`titled`), or by the launch of another
/// machine or of an extension that started it. `None` when its first message titles it.
pub fn given<'a>(
    title: Option<&'a str>,
    titled: bool,
    launched_by: Option<&str>,
    detached: bool,
) -> Option<&'a str> {
    // A root none named that has a title and no agent of this machine that launched it, nor was
    // detached from one (which forgets who launched it), was launched with that title by another
    // machine's agent, or by an extension: its brief is written for the agent, not the user. The
    // agent of another machine that launched it is recorded here as a stand-in `<caller>@<machine>`
    // (an id of this machine never has a `@`), which is no agent of this machine either.
    let launcher_here = launched_by.is_some_and(|launcher| !launcher.contains('@'));
    title
        .filter(|title| !title.is_empty())
        .filter(|_| titled || (!launcher_here && !detached))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_greeting_or_a_very_short_message_is_no_title() {
        for brief in [
            "Hello",
            "hello!",
            "Hi there,",
            "Hey",
            "Good morning",
            "ok",
            "  \n",
            "",
        ] {
            assert_eq!(title_of(brief), "", "{brief:?}");
        }
        assert_eq!(
            title_of("Hello\n\nFix the login form"),
            "Fix the login form"
        );
        assert_eq!(title_of("Fix the login form"), "Fix the login form");
        assert_eq!(title_of("Hello world app"), "Hello world app");
    }

    #[test]
    fn a_prompt_gives_the_title_of_the_user_s_words_alone() {
        let prompt = "[flottille:digest]\nWhat was done before\n[flottille:user]\nHello\n\
                      [flottille:user]\nFix the login form\nwith care";
        assert_eq!(title_in(prompt).as_deref(), Some("Fix the login form"));
        assert_eq!(title_in("[flottille:wake]\nRead the run again"), None);
    }
}
