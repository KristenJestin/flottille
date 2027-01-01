//! What a bot's page says first (`docs/bots.md`, "Made, it says hello"): a greeting of Flottille's and
//! three openings, from the facts its first event holds. No model wrote it, and the bot is never given
//! it: an opening pressed is the user's own message.

use gpui_design_system::{presence, space};
use gpui_kit::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, Window, div,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::commands::offered;
use crate::design::Scale as _;
use crate::sentences::{say, say_count};

/// How many openings there are.
const OPENINGS: usize = 3;

/// The facts of a greeting, as `bot.created` holds them.
#[derive(Clone, Debug, PartialEq)]
pub struct Greeting {
    name: String,
    /// It was given a role.
    role: bool,
    /// The projects it may work in; `None` for all.
    scope: Option<Vec<String>>,
    /// The routine its role gives it.
    routine: Option<String>,
}

impl Greeting {
    /// None for a bot made before there was one.
    pub(crate) fn of(created: &Value) -> Option<Self> {
        let said = created.get("greeting")?;
        Some(Self {
            name: created["name"].as_str()?.to_owned(),
            role: said["role"] == true,
            scope: crate::model::scope_of(&said["scope"]),
            routine: said["routine"].as_str().map(str::to_owned),
        })
    }

    fn works_in(&self) -> String {
        match self.scope.as_deref() {
            None | Some([]) => say!("greeting.works.everywhere").to_owned(),
            Some([project]) => say!("greeting.works.one", project = project),
            Some([one, other]) => say!("greeting.works.two", one = one, other = other),
            Some([first, rest @ ..]) => {
                say_count!("greeting.works.more", rest.len() as u64, project = first)
            }
        }
    }

    /// Its two paragraphs.
    pub fn says(&self) -> [String; 2] {
        let hello = say!("greeting.hello", name = self.name);
        let mut hello = vec![hello];
        if self.role {
            hello.push(say!("greeting.read").to_owned());
        }
        hello.push(self.works_in());
        [hello.join(" "), say!("greeting.start").to_owned()]
    }

    /// What one may answer at once, its routine first.
    pub fn openings(&self) -> Vec<String> {
        let look = match self.scope.as_deref() {
            None | Some([]) => say!("greeting.opening.all").to_owned(),
            Some([project, ..]) => say!("greeting.opening.project", project = project),
        };
        let first = say!("greeting.opening.first").to_owned();
        let fridays = say!("greeting.opening.fridays").to_owned();
        let usual = [look, first, fridays];
        let openings = self.routine.iter().cloned().chain(usual);
        openings.take(OPENINGS).collect()
    }
}

/// The greeting, and its openings while the user has written nothing (`open`), which fold away once
/// they did; `say` sends one.
pub(crate) fn drawn(
    greeting: &Greeting,
    open: bool,
    say: impl Fn(String, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let says = greeting.says();
    let paragraphs = says.iter().map(|text| div().child(text.clone()));
    let openings = greeting.openings();
    let chips = offered("bot-opening", &openings.clone(), move |at, window, cx| {
        say(openings[at].clone(), window, cx)
    });
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .id("bot-greeting")
                .reads(SharedString::from(says.join("\n")))
                .flex()
                .flex_col()
                .gap(space::SM)
                .text_reading()
                .children(paragraphs)
                .test_support(),
        )
        .child(presence("bot-openings", open, chips).space(space::MD))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn greeting(role: bool, scope: Value, routine: Value) -> Greeting {
        Greeting::of(&json!({"bot": "b1", "name": "Ada",
            "greeting": {"role": role, "scope": scope, "routine": routine}}))
        .unwrap()
    }

    #[test]
    fn it_says_its_name_and_where_it_works_and_offers_three_openings() {
        let plain = greeting(false, json!("all"), Value::Null);
        assert_eq!(
            plain.says(),
            [
                "Hello, I am Ada. I can work in all your projects.",
                "Where do we start?"
            ]
        );
        assert_eq!(
            plain.openings(),
            [
                "Tell me what you find in my projects",
                "What would you do first?",
                "Write to me on Fridays with what changed"
            ]
        );
        let two = greeting(true, json!(["atlas", "garden"]), Value::Null);
        assert_eq!(
            two.says()[0],
            "Hello, I am Ada. I read what you expect of me. I can work in atlas and garden."
        );
        assert_eq!(two.openings()[0], "Tell me what you see in atlas");
        let more = greeting(true, json!(["atlas", "garden", "site"]), Value::Null);
        assert!(more.says()[0].ends_with("I can work in atlas and 2 more."));
    }

    #[test]
    fn the_routine_it_was_given_is_the_first_opening() {
        let routine = "Every Friday, say what changed.";
        let given = greeting(true, json!("all"), json!(routine));
        assert_eq!(given.openings().len(), 3);
        assert_eq!(given.openings()[0], routine);
    }

    #[test]
    fn a_bot_made_before_has_none() {
        assert_eq!(Greeting::of(&json!({"bot": "b1", "name": "Ada"})), None);
    }
}
