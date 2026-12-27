//! The documents and their versions in the store (`docs/documents.md`): the one place that says
//! where their text is kept.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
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

/// How long a request that wrote in a document is remembered: a day past the thirty for which it
/// may be sent again (`flottille_link::CLOSE_LASTS`).
const WRITES_KEPT_MS: u64 = 31 * 24 * 3600 * 1000;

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
    /// How many times it was written there.
    pub mark: u64,
    /// What the user wrote of it that its machine took, not in this copy yet.
    pub taken: Vec<TakenWrite>,
}

/// What the user wrote of a document of another machine, and that machine took.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TakenWrite {
    pub method: String,
    pub params: Value,
    /// The mark of the first copy that has it.
    pub mark: u64,
}

fn copy_row(row: &rusqlite::Row) -> rusqlite::Result<DocumentCopy> {
    let (document, choices): (String, String) = (row.get(2)?, row.get(5)?);
    let taken: String = row.get(7)?;
    Ok(DocumentCopy {
        machine: row.get(0)?,
        id: row.get(1)?,
        document: serde_json::from_str(&document).unwrap_or_default(),
        text: row.get(3)?,
        handed: row.get(4)?,
        choices: serde_json::from_str(&choices).unwrap_or_default(),
        mark: row.get(6)?,
        taken: serde_json::from_str(&taken).unwrap_or_default(),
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
        self.write_document_once(document, text, known, None)
    }

    /// [`Store::write_document`], and remembers in the same transaction that the request `nonce`
    /// made it.
    pub fn write_document_once(
        &mut self,
        document: &Document,
        text: &Text,
        known: Option<&str>,
        nonce: Option<&str>,
    ) -> Result<()> {
        let transaction = self.connection.transaction()?;
        if let Some(nonce) = nonce {
            remember(&transaction, nonce, document.version.at)?;
        }
        let version = &document.version;
        transaction.execute(
            "INSERT INTO documents (id, agent, author, project, title, kind, known, choices, \
             created_at, numbered, revision) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, coalesce(?7, ''), ?8, ?9, ?10, 1) \
             ON CONFLICT (id) DO UPDATE SET title = ?5, kind = ?6, known = coalesce(?7, known), \
             choices = ?8, numbered = ?10, revision = revision + 1",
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

    /// Whether the request `nonce` was served already: what it wrote is made.
    pub fn document_write_served(&self, nonce: &str) -> Result<bool> {
        Ok(self
            .connection
            .query_row(
                "SELECT 1 FROM document_writes WHERE nonce = ?1",
                params![nonce],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// The request `nonce` was served at `at`, and changed nothing of what its document says.
    pub fn serve_document_write(&self, nonce: &str, at: u64) -> Result<()> {
        remember(&self.connection, nonce, at)
    }

    /// The passages left to choose of a document, in place of those it had.
    pub fn set_document_choices(&self, document: &Document) -> Result<()> {
        self.connection.execute(
            "UPDATE documents SET choices = ?2, revision = revision + 1 WHERE id = ?1",
            params![document.id, serde_json::to_string(&document.choices)?],
        )?;
        Ok(())
    }

    /// How many times the document was written: what tells it from what it was.
    pub fn document_revision(&self, id: &str) -> Result<Option<u64>> {
        Ok(self
            .connection
            .query_row(
                "SELECT revision FROM documents WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The documents another machine keeps a copy of, the last changed first: `most` of them, and
    /// `bytes` of what they say and what their agent handed.
    pub fn documents_to_copy(&self, most: usize, bytes: usize) -> Result<Vec<String>> {
        let mut statement = self.connection.prepare(
            "SELECT id FROM (SELECT d.id, row_number() OVER last AS place, \
               sum(length(CAST(v.text AS BLOB)) + length(CAST(coalesce( \
                 (SELECT coalesce(given, text) FROM document_versions WHERE document = d.id \
                  AND writer = 'agent' ORDER BY number DESC LIMIT 1), '') AS BLOB))) \
                 OVER last AS bytes \
               FROM documents d JOIN document_versions v ON v.document = d.id AND v.number = \
                 (SELECT max(number) FROM document_versions WHERE document = d.id) \
               WINDOW last AS (ORDER BY v.at DESC, d.id)) \
             WHERE place <= ?1 AND bytes <= ?2 ORDER BY place",
        )?;
        let rows = statement.query_map(params![most as u64, bytes as u64], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The copies of other machines' documents, only those named `id` when given; what each says
    /// and what its agent handed are read with `texts` alone.
    pub fn document_copies(&self, id: Option<&str>, texts: bool) -> Result<Vec<DocumentCopy>> {
        let mut statement = self.connection.prepare(
            "SELECT machine, id, document, CASE WHEN ?2 THEN text END, \
             CASE WHEN ?2 THEN handed ELSE '' END, choices, mark, taken FROM document_copies \
             WHERE ?1 IS NULL OR id = ?1",
        )?;
        let rows = statement.query_map(params![id, texts], copy_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The mark of each copy of a document of `machine`, by its id.
    pub fn document_marks(&self, machine: &str) -> Result<Vec<(String, u64)>> {
        let mut statement = self
            .connection
            .prepare("SELECT id, mark FROM document_copies WHERE machine = ?1")?;
        let rows = statement.query_map(params![machine], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Keeps a copy in place of the one before, with what its machine took that is not in it yet:
    /// the `most` last changed of its machine, and `bytes` of their texts.
    pub fn keep_document_copy(
        &mut self,
        copy: &DocumentCopy,
        most: usize,
        bytes: usize,
    ) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let mut taken = taken_of(&transaction, &copy.machine, &copy.id)?.unwrap_or_default();
        taken.retain(|write| write.mark > copy.mark);
        transaction.execute(
            "INSERT OR REPLACE INTO document_copies \
             (machine, id, document, text, handed, choices, mark, taken) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                copy.machine,
                copy.id,
                copy.document.to_string(),
                copy.text,
                copy.handed,
                serde_json::to_string(&copy.choices)?,
                copy.mark,
                serde_json::to_string(&taken)?,
            ],
        )?;
        // As `documents_to_copy` counts them.
        transaction.execute(
            "DELETE FROM document_copies WHERE machine = ?1 AND id NOT IN \
             (SELECT id FROM (SELECT id, row_number() OVER last AS place, \
                sum(length(CAST(coalesce(text, '') AS BLOB)) + length(CAST(handed AS BLOB))) \
                  OVER last AS bytes FROM document_copies WHERE machine = ?1 \
                WINDOW last AS (ORDER BY json_extract(document, '$.version.at') DESC, id)) \
              WHERE place <= ?2 AND bytes <= ?3)",
            params![copy.machine, most as u64, bytes as u64],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// The write of the user's kept as `outgoing` was taken by `machine`, whose document it is of:
    /// it waits no more, and stays beside the copy until one that has it comes.
    pub fn document_write_taken(
        &mut self,
        outgoing: &str,
        machine: &str,
        id: &str,
        write: TakenWrite,
    ) -> Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM outbox WHERE id = ?1", params![outgoing])?;
        if let Some(mut taken) = taken_of(&transaction, machine, id)? {
            taken.push(write);
            transaction.execute(
                "UPDATE document_copies SET taken = ?3 \
                 WHERE machine = ?1 AND id = ?2 AND mark < ?4",
                params![
                    machine,
                    id,
                    serde_json::to_string(&taken)?,
                    taken.last().map(|write| write.mark),
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Forgets the copies of the documents of every machine but `machines`, and gives the keys of
    /// those that had one.
    pub fn forget_document_copies_except(&self, machines: &[String]) -> Result<Vec<String>> {
        let but = serde_json::to_string(machines)?;
        let mut statement = self.connection.prepare(
            "SELECT DISTINCT machine FROM document_copies \
             WHERE machine NOT IN (SELECT value FROM json_each(?1))",
        )?;
        let gone = statement
            .query_map(params![but], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        self.connection.execute(
            "DELETE FROM document_copies WHERE machine NOT IN (SELECT value FROM json_each(?1))",
            params![but],
        )?;
        Ok(gone)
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

/// Remembers that the request `nonce` was served, and forgets those past the time one may still
/// come again.
fn remember(connection: &Connection, nonce: &str, at: u64) -> Result<()> {
    connection.execute(
        "INSERT OR IGNORE INTO document_writes (nonce, at) VALUES (?1, ?2)",
        params![nonce, at],
    )?;
    connection.execute(
        "DELETE FROM document_writes WHERE at < ?1",
        params![at.saturating_sub(WRITES_KEPT_MS)],
    )?;
    Ok(())
}

/// What `machine` took of its document `id` that the copy here does not have; none without a copy.
fn taken_of(connection: &Connection, machine: &str, id: &str) -> Result<Option<Vec<TakenWrite>>> {
    let taken: Option<String> = connection
        .query_row(
            "SELECT taken FROM document_copies WHERE machine = ?1 AND id = ?2",
            params![machine, id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(taken.map(|taken| serde_json::from_str(&taken).unwrap_or_default()))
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
    fn a_request_that_wrote_in_a_document_is_remembered_with_what_it_made() {
        let (_dir, mut store) = store();
        store
            .write_document_once(&document(1, By::User), &text("One.\n"), None, Some("n1"))
            .unwrap();
        assert!(store.document_write_served("n1").unwrap());
        assert!(!store.document_write_served("n2").unwrap());
        store
            .serve_document_write("n2", WRITES_KEPT_MS + 2)
            .unwrap();
        assert!(store.document_write_served("n2").unwrap());
        assert!(!store.document_write_served("n1").unwrap());
    }

    #[test]
    fn the_last_copies_of_a_machine_are_kept_and_go_with_it() {
        let (_dir, mut store) = store();
        const BYTES: usize = 1_000;
        let copy = |id: &str, at: u64| DocumentCopy {
            machine: "k1".into(),
            id: id.into(),
            document: serde_json::json!({"id": id, "version": {"at": at}}),
            text: Some("One.\n".into()),
            handed: "One.\n".into(),
            choices: Vec::new(),
            mark: at,
            taken: Vec::new(),
        };
        for (id, at) in [("d1", 1), ("d2", 2), ("d3", 3), ("d1", 4)] {
            store.keep_document_copy(&copy(id, at), 2, BYTES).unwrap();
        }
        let mut marks = store.document_marks("k1").unwrap();
        marks.sort();
        assert_eq!(marks, [("d1".into(), 4), ("d3".into(), 3)]);
        assert_eq!(
            store.document_copies(Some("d1"), true).unwrap(),
            [copy("d1", 4)]
        );
        let listed = store.document_copies(Some("d1"), false).unwrap();
        assert_eq!((&listed[0].text, listed[0].handed.as_str()), (&None, ""));
        // What its machine took stays beside it until a copy that has it comes.
        let write = |mark: u64| TakenWrite {
            method: "document.edit".into(),
            params: serde_json::json!({"document": "d1"}),
            mark,
        };
        for mark in [4, 5, 6] {
            store
                .document_write_taken("w1", "k1", "d1", write(mark))
                .unwrap();
        }
        let taken = |store: &Store| {
            store.document_copies(Some("d1"), false).unwrap()[0]
                .taken
                .clone()
        };
        assert_eq!(taken(&store), [write(5), write(6)]);
        store.keep_document_copy(&copy("d1", 5), 2, BYTES).unwrap();
        assert_eq!(taken(&store), [write(6)]);
        // Past the bytes of a machine, the last changed alone.
        store.keep_document_copy(&copy("d4", 7), 2, 15).unwrap();
        assert_eq!(store.document_marks("k1").unwrap(), [("d4".into(), 7)]);
        store.keep_document_copy(&copy("d1", 8), 2, BYTES).unwrap();
        store
            .forget_machine_sessions_except(&["k1".to_owned()])
            .unwrap();
        assert_eq!(store.document_copies(None, true).unwrap().len(), 2);
        let kept = store.forget_document_copies_except(&["k1".to_owned()]);
        assert!(kept.unwrap().is_empty());
        assert_eq!(store.forget_document_copies_except(&[]).unwrap(), ["k1"]);
        assert_eq!(store.document_copies(None, true).unwrap(), []);
    }

    #[test]
    fn the_last_changed_are_copied_within_the_bounds_and_each_write_counts() {
        let (_dir, mut store) = store();
        for (id, at) in [("d1", 1), ("d2", 2), ("d3", 3)] {
            let mut document = document(at, By::Agent);
            document.id = id.into();
            store
                .write_document(&document, &text("é.\n"), None)
                .unwrap();
        }
        // 8 bytes each: what it says and what its agent handed.
        assert_eq!(store.documents_to_copy(5, 100).unwrap(), ["d3", "d2", "d1"]);
        assert_eq!(store.documents_to_copy(2, 100).unwrap(), ["d3", "d2"]);
        assert_eq!(store.documents_to_copy(5, 15).unwrap(), ["d3"]);

        let mut first = document(1, By::Agent);
        assert_eq!(store.document_revision("d1").unwrap(), Some(1));
        first.title = "Our plan".into();
        store.write_document(&first, &text("é.\n"), None).unwrap();
        store.set_document_choices(&first).unwrap();
        assert_eq!(store.document_revision("d1").unwrap(), Some(3));
        assert_eq!(store.document_revision("d9").unwrap(), None);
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
