//! A notification of one machine that rings on the one the user is at (#2332, `docs/remote.md`,
//! "What a machine may send", `ring`): what it says, that it is over, what the
//! user did with it there, and where they are. One message of its own: a machine of before refuses it whole,
//! and what rings then rings where it comes from, as before.

use flottille_protocol::offers::{CHOICES, Offers};
use serde::{Deserialize, Serialize};

use crate::sessions::an_id;

/// The longest text of a ring, in characters: what a notification says is far shorter.
const TEXT_LIMIT: usize = 4000;
/// The longest picture of a ring, in base64: a face or a 128 px picture is far smaller.
const IMAGE_LIMIT: usize = 512 * 1024;
/// The longest words of the user's own, in characters: they fit one frame of the link, escaped.
const WRITTEN_LIMIT: usize = 100_000;
/// The most notifications a message names: as many as a centre keeps.
const MOST_NAMED: usize = 1000;

/// What a machine tells another of a notification: of the sender's, for the first two, of the
/// receiver's for `act`; and of the user, for `here`. A notification is its number in the centre of the machine it comes
/// from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ring {
    /// It rings on the receiver, where the user is. Answered `{"taken": bool}`: false when nothing
    /// there could tell the user.
    Show(Box<RingSays>),
    /// These were answered or read: the receiver shows them no more. Answered `{"now"}`, the
    /// receiver's clock, which a sender that names none asks.
    Over(Vec<u64>),
    /// How long ago the user last gave a window of the sender an input: told when a link is made,
    /// once one is known, and at each input. Answered `{"now"}`, the receiver's clock.
    Here(RingHere),
    /// The user answered this one from the sender's desktop. Answered `{}`, or refused with why.
    Act(RingAct),
}

/// What a notification says wherever it rings, masked by the machine it comes from. A field of a
/// later version is left aside, never a reason to lose the ring.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingSays {
    pub notification: u64,
    pub kind: String,
    /// The session it is of (its root agent's id), or the bot.
    #[serde(default)]
    pub session: Option<String>,
    /// Whether `session` is a bot, whose page a click opens.
    #[serde(default)]
    pub bot: bool,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
    pub title: String,
    /// What the window's toast says under the title.
    #[serde(default)]
    pub excerpt: String,
    /// What the desktop's notification says under the title.
    #[serde(default)]
    pub body: String,
    /// The same with its bold and its italics, the rest escaped, for a server that reads markup:
    /// none when the body is to be escaped as it is.
    #[serde(default)]
    pub markup: Option<String>,
    #[serde(default)]
    pub needs_you: bool,
    /// What is offered beside opening it: decided here, by the machine it comes from.
    #[serde(default)]
    pub offers: Offers,
    /// The request's number, for a request.
    #[serde(default)]
    pub request: Option<u64>,
    /// The question's number, for a question (`agent.asked`).
    #[serde(default)]
    pub question: Option<u64>,
    /// The event a bot's message is (`agent.told`).
    #[serde(default)]
    pub event: Option<u64>,
    /// The call of the request and why it was held, when they are said whole; or a question, so.
    #[serde(default)]
    pub whole: Option<String>,
    /// What names the words of the request said whole: what its Allow is to.
    #[serde(default)]
    pub words: Option<String>,
    /// An incident's page, which a click opens.
    #[serde(default)]
    pub link: Option<String>,
    /// When the usage limit its title tells resets, ms: said in the zone of where it rings.
    #[serde(default)]
    pub resets_at: Option<u64>,
    /// The expression of the bot's face then, for a bot's.
    #[serde(default)]
    pub expression: Option<String>,
    /// The picture of what it is about (a bot's face), a PNG in base64.
    #[serde(default)]
    pub image: Option<String>,
    /// It rang on the receiver before the link ended: it is shown again there, with no sound, if it
    /// was on its screen.
    #[serde(default)]
    pub again: bool,
    /// It comes with others that waited while the receiver was off: the first is heard, not each.
    #[serde(default)]
    pub silent: bool,
    /// How many others, which wait for no answer, came while the receiver was off: said in a line
    /// of this one.
    #[serde(default)]
    pub missed: usize,
}

/// Where the user is, as a machine says it of itself: an age, since no two clocks agree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingHere {
    /// How long ago its windows had their last input, in milliseconds.
    pub age_ms: u64,
    /// Whether one of them is focused.
    #[serde(default)]
    pub focused: bool,
    /// When that was on the receiver's clock, once the sender was told it: a word long on its way
    /// is not dated by when it comes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<u64>,
}

/// What the user did with a notification of the receiver's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingAct {
    pub notification: u64,
    pub action: RingAction,
    /// With Allow, the words it is to (`RingSays::words`).
    #[serde(default)]
    pub words: Option<String>,
    /// With the user's words to a bot, the id of their delivery: sent again, no answer having come,
    /// they are taken once.
    #[serde(default)]
    pub delivery: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RingAction {
    Allow,
    Deny,
    /// The choice of a question, by its label.
    Choose(String),
    /// The user's own words: a question's answer, or a message to the bot.
    Write(String),
}

impl Ring {
    /// Whether what another machine says is within the bounds, its ids of the form of an id and
    /// its link one of the web: a click opens it with the system's handler.
    pub fn check(&self) -> Result<(), String> {
        match self {
            Ring::Show(says) => says.check(),
            Ring::Over(ids) if ids.len() > MOST_NAMED => {
                Err(format!("{MOST_NAMED} notifications at most are named"))
            }
            Ring::Act(act) => {
                let (said, most) = match &act.action {
                    RingAction::Write(text) => (text.as_str(), WRITTEN_LIMIT),
                    RingAction::Choose(choice) => (choice.as_str(), TEXT_LIMIT),
                    RingAction::Allow | RingAction::Deny => ("", TEXT_LIMIT),
                };
                match said.chars().count() > most {
                    true => Err(format!("an answer is {most} characters at most")),
                    false => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }
}

impl RingSays {
    fn check(&self) -> Result<(), String> {
        if !self.session.as_deref().is_none_or(an_id) {
            return Err(
                "an id of a session is 1 to 64 letters, digits, dashes or underscores".to_owned(),
            );
        }
        if !self.expression.as_deref().is_none_or(an_id) {
            return Err("an expression is a name".to_owned());
        }
        if self.offers.choices.len() > CHOICES {
            return Err(format!("a notification offers {CHOICES} choices at most"));
        }
        let texts = [
            Some(&self.kind),
            self.project.as_ref(),
            self.workspace.as_ref(),
            Some(&self.title),
            Some(&self.excerpt),
            Some(&self.body),
            self.markup.as_ref(),
            self.whole.as_ref(),
            self.words.as_ref(),
            self.link.as_ref(),
            self.offers.button.as_ref(),
            self.offers.written.as_ref().map(|w| &w.label),
            self.offers.written.as_ref().map(|w| &w.placeholder),
        ];
        if texts
            .into_iter()
            .flatten()
            .chain(&self.offers.choices)
            .any(|text| text.chars().count() > TEXT_LIMIT)
        {
            return Err(format!(
                "a text of a notification is {TEXT_LIMIT} characters at most"
            ));
        }
        if self.image.as_ref().is_some_and(|i| i.len() > IMAGE_LIMIT) {
            return Err("the picture of a notification is too large".to_owned());
        }
        let web = |link: &String| link.starts_with("https://") || link.starts_with("http://");
        if !self.link.as_ref().is_none_or(web) {
            return Err("the link of a notification is a page of the web".to_owned());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::{MachineMessage, Message};
    use serde_json::json;

    fn says() -> RingSays {
        RingSays {
            notification: 7,
            kind: "request".to_owned(),
            session: Some("a1".to_owned()),
            title: "Request #3 waits for you".to_owned(),
            request: Some(3),
            ..RingSays::default()
        }
    }

    #[test]
    fn a_ring_reads_back_and_one_of_a_later_version_is_not_lost() {
        let sent = Message::Machine(MachineMessage::Ring(Ring::Show(Box::new(says()))));
        let mut said = serde_json::to_value(&sent).unwrap();
        assert_eq!(said["machine"]["ring"]["show"]["notification"], 7);
        assert_eq!(
            serde_json::from_value::<Message>(said.clone()).unwrap(),
            sent
        );
        said["machine"]["ring"]["show"]["later"] = json!(true);
        assert_eq!(serde_json::from_value::<Message>(said).unwrap(), sent);
        assert_eq!(
            serde_json::to_value(Ring::Over(vec![7])).unwrap(),
            json!({"over": [7]})
        );
    }

    #[test]
    fn a_ring_out_of_its_bounds_is_refused() {
        let show = |says: RingSays| Ring::Show(Box::new(says)).check();
        assert_eq!(show(says()), Ok(()));
        let odd = |change: fn(&mut RingSays)| {
            let mut says = says();
            change(&mut says);
            show(says)
        };
        assert!(odd(|says| says.session = Some("../x".to_owned())).is_err());
        assert!(odd(|says| says.link = Some("file:///etc/passwd".to_owned())).is_err());
        assert!(odd(|says| says.body = "x".repeat(TEXT_LIMIT + 1)).is_err());
        assert!(odd(|says| says.expression = Some("../x".to_owned())).is_err());
        assert!(odd(|says| says.offers.choices = vec![String::new(); CHOICES + 1]).is_err());
        assert!(odd(|says| says.image = Some("A".repeat(IMAGE_LIMIT + 1))).is_err());
        assert!(Ring::Over(vec![1; MOST_NAMED + 1]).check().is_err());
        assert_eq!(Ring::Over(vec![1]).check(), Ok(()));
        let writes = |count: usize| {
            Ring::Act(RingAct {
                notification: 7,
                action: RingAction::Write("x".repeat(count)),
                words: None,
                delivery: None,
            })
        };
        assert_eq!(writes(WRITTEN_LIMIT).check(), Ok(()));
        assert!(writes(WRITTEN_LIMIT + 1).check().is_err());
    }
}
