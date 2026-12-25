//! The last copy of each document of another machine (`docs/documents.md`, "Machines are one"):
//! what a machine asks a runner it links to, and what that runner answers on the same stream for
//! as long as the link lasts.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sessions::an_id;

/// The most documents of one machine another keeps a copy of: the last changed.
pub const MOST_DOCUMENTS: usize = 500;
/// The most bytes of the texts of those copies.
pub const MOST_DOCUMENT_BYTES: usize = 32 * 1024 * 1024;

/// Asks a runner for the documents its bots and sessions handed: each one this machine holds, with
/// the mark that says how it was, so that one that did not change is not sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentsAsk {
    pub held: BTreeMap<String, u64>,
}

impl DocumentsAsk {
    pub fn check(&self) -> Result<(), String> {
        match self.held.len() <= MOST_DOCUMENTS && self.held.keys().all(|id| an_id(id)) {
            true => Ok(()),
            false => Err(format!(
                "{MOST_DOCUMENTS} documents at most are asked, each by its id"
            )),
        }
    }
}

/// One document as its machine has it now, or that it is gone. Those that changed while the two
/// machines were apart come first, each with `more`, then one that names none: what changed is
/// said once to those who read the list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DocumentNews {
    pub id: String,
    /// The document as that machine's `document.list` gives it; none once it was removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<Value>,
    /// What it says, and what its agent handed last; no text when it is too long for a frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default)]
    pub handed: String,
    /// The passages left to choose.
    #[serde(default)]
    pub choices: Value,
    /// How many times it was written: what tells it from what it was.
    #[serde(default)]
    pub mark: u64,
    /// Another follows at once, or the end of them.
    #[serde(default)]
    pub more: bool,
}

impl DocumentNews {
    /// Whether it ends those that changed while the machines were apart.
    pub fn ends(&self) -> bool {
        self.id.is_empty() && self.document.is_none()
    }

    pub fn check(&self) -> Result<(), String> {
        let named = self
            .document
            .as_ref()
            .is_none_or(|document| document["id"] == self.id.as_str());
        match self.ends() || an_id(&self.id) && named {
            true => Ok(()),
            false => Err("a document is named by its id".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_document_is_named_by_its_id() {
        let news = DocumentNews {
            id: "d1".to_owned(),
            document: Some(json!({"id": "d1"})),
            ..DocumentNews::default()
        };
        assert!(news.check().is_ok() && !news.ends());
        let end = DocumentNews::default();
        assert!(end.check().is_ok() && end.ends());
        let other = DocumentNews {
            id: "d2".to_owned(),
            ..news.clone()
        };
        assert!(other.check().is_err());
        let ask = DocumentsAsk {
            held: [("../d1".to_owned(), 1)].into(),
        };
        assert!(ask.check().is_err());
    }
}
