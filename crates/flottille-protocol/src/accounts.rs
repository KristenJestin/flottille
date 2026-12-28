//! The accounts a bot may run on (#2574, `docs/bots.md`, "Its account"), as every client offers
//! them in its settings: from what `bot.show` says of them.

use serde_json::Value;

/// What stands for the active account, whichever it is.
pub const ACTIVE: &str = "The active one";

/// One of the choices of a bot's account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    /// What `bot.set` is given for it: `None` for the active one.
    pub name: Option<String>,
    pub title: String,
    /// `38% used`, `not known yet`, `not signed in`, `removed`; whose it is first, for the active
    /// one: `Work 1 · 38% used`.
    pub detail: String,
    /// It is the one the bot runs on.
    pub chosen: bool,
}

impl Offered {
    /// The choices of `bot`, as `bot.show` gave it, the active one first. Empty while its machine
    /// has a single account, has none to choose, or is of before (it says no `accounts`).
    pub fn list(bot: &Value) -> Vec<Offered> {
        let accounts = bot["accounts"].as_array().map_or(&[][..], Vec::as_slice);
        if accounts.is_empty() {
            return Vec::new();
        }
        let chosen = bot["account"].as_str();
        let name = |account: &Value| account["name"].as_str().unwrap_or_default().to_owned();
        let active = accounts.iter().find(|account| account["active"] == true);
        let first = Offered {
            name: None,
            title: ACTIVE.to_owned(),
            detail: active
                .map(|active| format!("{} · {}", name(active), detail(active)))
                .unwrap_or_default(),
            chosen: chosen.is_none(),
        };
        let named = accounts.iter().map(|account| Offered {
            name: Some(name(account)),
            title: name(account),
            detail: detail(account),
            chosen: chosen == account["name"].as_str(),
        });
        std::iter::once(first).chain(named).collect()
    }
}

fn detail(account: &Value) -> String {
    if account["here"] == false {
        return "removed".to_owned();
    }
    if account["signed_in"] == false {
        return "not signed in".to_owned();
    }
    match account["used"].as_u64() {
        Some(used) => format!("{}% used", used.min(100)),
        None => "not known yet".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_bot_s_accounts_are_offered_with_the_active_one_first() {
        let account = |name: &str, active: bool, signed_in: bool, used: Value| {
            json!({"name": name, "active": active, "signed_in": signed_in, "here": true,
                "used": used})
        };
        let bot = json!({"account": "home", "accounts": [
            account("Default", true, true, json!(100)),
            account("work", false, true, Value::Null),
            account("spare", false, false, json!(12)),
            {"name": "home", "active": false, "signed_in": false, "here": false, "used": null},
        ]});
        let said: Vec<(String, String, bool)> = Offered::list(&bot)
            .into_iter()
            .map(|offered| (offered.title, offered.detail, offered.chosen))
            .collect();
        let of = |title: &str, detail: &str, chosen| (title.to_owned(), detail.to_owned(), chosen);
        assert_eq!(
            said,
            [
                of(ACTIVE, "Default · 100% used", false),
                of("Default", "100% used", false),
                of("work", "not known yet", false),
                of("spare", "not signed in", false),
                of("home", "removed", true),
            ]
        );
        // A single account, or a machine of before: nothing to choose.
        assert_eq!(Offered::list(&json!({"accounts": []})), []);
        assert_eq!(Offered::list(&json!({"name": "Ada"})), []);
    }
}
