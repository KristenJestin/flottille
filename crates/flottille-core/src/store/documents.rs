//! The documents and their versions in the store (`docs/documents.md`): the one place that says
//! where their text is kept.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use super::Store;
use crate::Result;
use crate::document::merge::Choice;
use crate::document::{By, Document, MAX_VERSIONS, Text, Version};

/// A document with its last version, whose text is only counted.
const DOCUMENT: &str = "SELECT d.id, d.agent, d.author, d.project, d.title, d.kind, d.choices, \
    d.created_at, v.number, v.writer, v.said, v.at, length(v.text), d.numbered FROM documents d \
    JOIN document_versions v ON v.document = d.id AND v.number = \
    (SELECT max(number) FROM document_versions WHERE document = d.id)";

/// The last copy this machine keeps of a document of another (`docs/documents.md`, "Machines are
/// one").
#[derive(Clone, Debug, PartialEq)]
pub struct DocumentCopy {
    /// The key of its machine.
    pub machine: String,
    pub id: String,
    /// The document as its machine's `document.list` gives it.
    pub document: Value,
    /// What it says; none when it was too long to be sent.
    pub text: Option<String>,
    /// What its agent handed last.
    pub handed: String,
    pub choices: Vec<Choice>,
    pub mark: String,
}

fn copy_row(row: &rusqlite::Row) -> rusqlite::Result<DocumentCopy> {
    let (document, choices): (String, String) = (row.get(2)?, row.get(5)?);
    Ok(DocumentCopy {
        machine: row.get(0)?,
        id: row.get(1)?,
        document: serde_json::from_str(&document).unwrap_or_default(),
        text: row.get(3)?,
        handed: row.get(4)?,
        choices: serde_json::from_str(&choices).unwrap_or_default(),
        mark: row.get(6)?,
    })
}

fn document_row(row: &rusqlite::Row) -> rusqlite::Result<Document> {
    let choices: String = row.get(6)?;
    Ok(Document {
        id: row.get(0)?,
        agent: row.get(1)?,
        author: row.get(2)?,
        project: row.get(3)?,
        title: row.get(4)?,
        kind: row.get(5)?,
        choices: serde_json::from_str(&choices).unwrap_or_default(),
        created_at: row.get(7)?,
        version: version_row(row, 8)?,
        numbered: row.get(13)?,
    })
}

fn version_row(row: &rusqlite::Row, at: usize) -> rusqlite::Result<Version> {
    let by: String = row.get(at + 1)?;
    Ok(Version {
        number: row.get(at)?,
        by: By::parse(&by),
        said: row.get(at + 2)?,
        at: row.get(at + 3)?,
        characters: row.get(at + 4)?,
    })
}

impl Store {
    pub fn document(&self, id: &str) -> Result<Option<Document>> {
        Ok(self
            .connection
            .query_row(
                &format!("{DOCUMENT} WHERE d.id = ?1"),
                params![id],
                document_row,
            )
            .optional()?)
    }

    /// The documents, only those `agent` handed or those of `project` when given, the last
    /// changed first.
    pub fn documents(&self, agent: Option<&str>, project: Option<&str>) -> Result<Vec<Document>> {
        let mut statement = self.connection.prepare(&format!(
            "{DOCUMENT} WHERE (?1 IS NULL OR d.agent = ?1) AND (?2 IS NULL OR d.project = ?2) \
             ORDER BY v.at DESC, d.id"
        ))?;
        let rows = statement.query_map(params![agent, project], document_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The versions kept of a document, the first first.
    pub fn document_versions(&self, id: &str) -> Result<Vec<Version>> {
        let mut statement = self.connection.prepare(
            "SELECT number, writer, said, at, length(text) FROM document_versions \
             WHERE document = ?1 ORDER BY number",
        )?;
        let rows = statement.query_map(params![id], |row| version_row(row, 0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What the version `number` holds; none when there is no such version, or it is no longer
    /// kept.
    pub fn document_text(&self, id: &str, number: u64) -> Result<Option<Text>> {
        Ok(self
            .connection
            .query_row(
                "SELECT text, given FROM document_versions WHERE document = ?1 AND number = ?2",
                params![id, number],
                |row| {
                    Ok(Text {
                        text: row.get(0)?,
                        given: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// The text the agent wrote last: what its next one is written from.
    pub fn document_handed(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT coalesce(given, text) FROM document_versions WHERE document = ?1 \
                 AND writer = 'agent' ORDER BY number DESC LIMIT 1",
                params![id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The text of a document as its agent last knew it: what it wrote, or was told of it since.
    pub fn document_known(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT known FROM documents WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_document_known(&self, id: &str, known: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE documents SET known = ?2 WHERE id = ?1",
            params![id, known],
        )?;
        Ok(())
    }

    /// The documents of `agent` whose text is no longer what it knows, the first corrected first.
    pub fn documents_corrected(&self, agent: &str) -> Result<Vec<Document>> {
        let mut statement = self.connection.prepare(&format!(
            "{DOCUMENT} WHERE d.agent = ?1 AND d.known != v.text ORDER BY v.at, d.id"
        ))?;
        let rows = statement.query_map(params![agent], document_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Keeps the document as it is now and its version, in place of the one of that number when
    /// there is one, and lets go the versions past the most kept, in one transaction. `known` is
    /// what its agent knows from now on, as it was when none.
    pub fn write_document(
        &mut self,
        document: &Document,
        text: &Text,
        known: Option<&str>,
    ) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let version = &document.version;
        transaction.execute(
            "INSERT INTO documents (id, agent, author, project, title, kind, known, choices, \
             created_at, numbered) VALUES (?1, ?2, ?3, ?4, ?5, ?6, coalesce(?7, ''), ?8, ?9, ?10) \
             ON CONFLICT (id) DO UPDATE SET title = ?5, kind = ?6, known = coalesce(?7, known), \
             choices = ?8, numbered = ?10",
            params![
                document.id,
                document.agent,
                document.author,
                document.project,
                document.title,
                document.kind,
                known,
                serde_json::to_string(&document.choices)?,
                document.created_at,
                document.numbered,
            ],
        )?;
        transaction.execute(
            "INSERT OR REPLACE INTO document_versions (document, number, writer, said, text, given, at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                document.id,
                version.number,
                version.by.as_str(),
                version.said,
                text.text,
                text.given,
                version.at,
            ],
        )?;
        while let_one_go(&transaction, &document.id)? {}
        transaction.commit()?;
        Ok(())
    }

    /// The passages left to choose of a document, in place of those it had.
    pub fn set_document_choices(&self, document: &Document) -> Result<()> {
        self.connection.execute(
            "UPDATE documents SET choices = ?2 WHERE id = ?1",
            params![document.id, serde_json::to_string(&document.choices)?],
        )?;
        Ok(())
    }

    /// The copies of other machines' documents, only those named `id` when given.
    pub fn document_copies(&self, id: Option<&str>) -> Result<Vec<DocumentCopy>> {
        let mut statement = self.connection.prepare(
            "SELECT machine, id, document, text, handed, choices, mark FROM document_copies \
             WHERE ?1 IS NULL OR id = ?1",
        )?;
        let rows = statement.query_map(params![id], copy_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The mark of each copy of a document of `machine`, by its id.
    pub fn document_marks(&self, machine: &str) -> Result<Vec<(String, String)>> {
        let mut statement = self
            .connection
            .prepare("SELECT id, mark FROM document_copies WHERE machine = ?1")?;
        let rows = statement.query_map(params![machine], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Keeps a copy in place of the one before, the `most` last changed of its machine.
    pub fn keep_document_copy(&mut self, copy: &DocumentCopy, most: usize) -> Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT OR REPLACE INTO document_copies \
             (machine, id, document, text, handed, choices, mark) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                copy.machine,
                copy.id,
                copy.document.to_string(),
                copy.text,
                copy.handed,
                serde_json::to_string(&copy.choices)?,
                copy.mark,
            ],
        )?;
        transaction.execute(
            "DELETE FROM document_copies WHERE machine = ?1 AND id NOT IN \
             (SELECT id FROM document_copies WHERE machine = ?1 \
              ORDER BY json_extract(document, '$.version.at') DESC LIMIT ?2)",
            params![copy.machine, most as u64],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn forget_document_copy(&self, machine: &str, id: &str) -> Result<()> {
        self.connection.execute(
            "DELETE FROM document_copies WHERE machine = ?1 AND id = ?2",
            params![machine, id],
        )?;
        Ok(())
    }

    /// Whether there was one: it goes with its versions.
    pub fn remove_document(&mut self, id: &str) -> Result<bool> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "DELETE FROM document_versions WHERE document = ?1",
            params![id],
        )?;
        let removed = transaction.execute("DELETE FROM documents WHERE id = ?1", params![id])?;
        transaction.commit()?;
        Ok(removed > 0)
    }
}

/// Lets one version go when there are more than `MAX_VERSIONS`: the agent's oldest, else the
/// user's; never the last, nor the agent's last, which its next one is merged from.
fn let_one_go(connection: &Connection, id: &str) -> Result<bool> {
    let gone = connection.execute(
        "DELETE FROM document_versions WHERE document = ?1 \
         AND (SELECT count(*) FROM document_versions WHERE document = ?1) > ?2 \
         AND number = (SELECT number FROM document_versions v WHERE v.document = ?1 \
             AND v.number != (SELECT max(number) FROM document_versions WHERE document = ?1) \
             AND v.number != coalesce((SELECT max(number) FROM document_versions \
                 WHERE document = ?1 AND writer = 'agent'), 0) \
             ORDER BY v.writer = 'user', v.number LIMIT 1)",
        params![id, MAX_VERSIONS as u64],
    )?;
    Ok(gone > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(number: u64, by: By) -> Document {
        Document {
            id: "d1".into(),
            agent: "a1".into(),
            author: Some("Ada".into()),
            project: "app".into(),
            title: "Plan".into(),
            kind: "plan".into(),
            version: Version {
                number,
                by,
                said: format!("Change {number}"),
                at: number,
                characters: 0,
            },
            choices: Vec::new(),
            numbered: 0,
            created_at: 1,
        }
    }

    fn text(text: &str) -> Text {
        Text {
            text: text.into(),
            given: None,
        }
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("flottille.db")).unwrap();
        (dir, store)
    }

    #[test]
    fn a_document_reads_back_with_its_last_version_and_what_its_agent_knows() {
        let (_dir, mut store) = store();
        store
            .write_document(&document(1, By::Agent), &text("One.\n"), Some("One.\n"))
            .unwrap();
        store
            .write_document(&document(2, By::User), &text("Mine.\n"), None)
            .unwrap();

        let kept = store.document("d1").unwrap().unwrap();
        assert_eq!(kept.version.number, 2);
        assert_eq!(kept.version.by, By::User);
        assert_eq!(kept.version.characters, 6);
        assert_eq!(
            store.documents(Some("a1"), None).unwrap(),
            std::slice::from_ref(&kept)
        );
        assert_eq!(store.documents(None, Some("kit")).unwrap(), []);
        assert_eq!(store.document_handed("d1").unwrap().unwrap(), "One.\n");
        assert_eq!(store.document_known("d1").unwrap().unwrap(), "One.\n");
        assert_eq!(store.documents_corrected("a1").unwrap(), [kept]);
        store.set_document_known("d1", "Mine.\n").unwrap();
        assert_eq!(store.documents_corrected("a1").unwrap(), []);

        // Written again under its number, it is the same version.
        store
            .write_document(&document(2, By::User), &text("Mine again.\n"), None)
            .unwrap();
        assert_eq!(store.document_versions("d1").unwrap().len(), 2);
        assert!(store.remove_document("d1").unwrap());
        assert!(!store.remove_document("d1").unwrap());
        assert_eq!(store.document_versions("d1").unwrap(), []);
    }

    #[test]
    fn the_last_copies_of_a_machine_are_kept_and_go_with_it() {
        let (_dir, mut store) = store();
        let copy = |id: &str, at: u64| DocumentCopy {
            machine: "k1".into(),
            id: id.into(),
            document: serde_json::json!({"id": id, "version": {"at": at}}),
            text: Some("One.\n".into()),
            handed: "One.\n".into(),
            choices: Vec::new(),
            mark: at.to_string(),
        };
        for (id, at) in [("d1", 1), ("d2", 2), ("d3", 3), ("d1", 4)] {
            store.keep_document_copy(&copy(id, at), 2).unwrap();
        }
        let mut marks = store.document_marks("k1").unwrap();
        marks.sort();
        assert_eq!(
            marks,
            [("d1".into(), "4".into()), ("d3".into(), "3".into())]
        );
        assert_eq!(store.document_copies(Some("d1")).unwrap(), [copy("d1", 4)]);
        store
            .forget_machine_sessions_except(&["k1".to_owned()])
            .unwrap();
        assert_eq!(store.document_copies(None).unwrap().len(), 2);
        store.forget_machine_sessions_except(&[]).unwrap();
        assert_eq!(store.document_copies(None).unwrap(), []);
    }

    #[test]
    fn past_the_most_kept_the_agents_oldest_go_before_the_users() {
        let (_dir, mut store) = store();
        let most = MAX_VERSIONS as u64;
        for number in 1..=most + 3 {
            // The first five are the user's.
            let by = match number <= 5 {
                true => By::User,
                false => By::Agent,
            };
            store
                .write_document(&document(number, by), &text("x\n"), None)
                .unwrap();
        }
        let kept: Vec<u64> = store
            .document_versions("d1")
            .unwrap()
            .iter()
            .map(|version| version.number)
            .collect();
        assert_eq!(kept.len(), MAX_VERSIONS);
        assert_eq!(kept[..6], [1, 2, 3, 4, 5, 9]);
    }
}
