//! The files the user attached to a message (#2132, `docs/protocol.md`, `agent.send`): written in
//! the agent's folder of images under names of this daemon's, the text of an office document or a
//! PDF extracted beside them, and named in the message where their chips were. What an agent gets
//! of a file is its text; a PDF that has none, a scan, is shown to it once, within bounds.
//!
//! Nothing of a file is ever run, and nothing of it is parsed in the daemon: a file anyone may
//! have made is read by a process of its own, shut in (`web::confined`).

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flottille_core::agent::new_id;
use flottille_core::paths::{Paths, ensure_private_dir};
use flottille_core::protocol::FileUpload;
use flottille_core::protocol::attached::{
    self, MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES, Marker, Placed, Text,
};
use flottille_core::secrets::Secrets;
use office_oxide::format::DocumentFormat;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::projects::Failure;

/// How long the texts of one message's files take to extract, together: past it a file goes
/// without its text, which its marker says.
fn extraction() -> Duration {
    crate::test_time::tuned("FLOTTILLE_TEST_READER_MS", Duration::from_secs(20))
}
/// The most of an extracted text that is kept, in bytes.
const TEXT_BYTES: usize = 2 * 1024 * 1024;
/// The longest answer of the reader: its text escaped in JSON.
const ANSWER_BYTES: u64 = 3 * TEXT_BYTES as u64;
/// The most of an office document, inflated, and of its parts.
const INFLATED_BYTES: u64 = 64 * 1024 * 1024;
const PARTS: usize = 2_000;
const INFLATE_RATIO: u64 = 100;

/// The scans one session of an agent's program is shown, all together: each stays in its
/// conversation for good, and is paid for again at every turn.
const SCAN_PAGES: usize = 20;
const SCAN_BYTES: u64 = 5 * 1024 * 1024;
/// Why the marker of a file says it has no text.
const SCAN: &str = "a scan";
const LOCKED: &str = "it is behind a password";

/// A file written for a message: the name the user gave it, and where it is.
pub type Written = (String, Placed);

/// The files of a message, checked and written to the agent's folder. A text is masked as every
/// text the user hands an agent is; any other file is kept as it came.
pub fn keep(paths: &Paths, agent: &str, files: &[FileUpload]) -> Result<Vec<Written>, Failure> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let files = checked(files)?;
    let folder = paths.images(agent);
    ensure_private_dir(&folder).map_err(|e| Failure::new("unavailable", e.to_string()))?;
    let stamp = new_id().map_err(|e| Failure::new("unavailable", format!("no stamp: {e}")))?;
    let secrets = Secrets::new(&std::env::vars_os().collect(), &[]);
    let deadline = Instant::now() + extraction();
    let mut written: Vec<Written> = Vec::new();
    for (at, (named, bytes)) in files.into_iter().enumerate() {
        let name = attached::file_name(&stamp, at + 1, &named);
        let path = folder.join(&name);
        let extension = attached::extension(&named).unwrap_or_default();
        let (mut pages, mut blank) = (None, 0);
        let (bytes, text, extracted) = match readable(&extension, bytes) {
            Ok(text) => (secrets.mask(&text).into_bytes(), Text::Itself, None),
            Err(bytes) => {
                let left = deadline.saturating_duration_since(Instant::now());
                let read = extract(&extension, &bytes, left);
                (pages, blank) = (read.pages, read.blank);
                match read.text {
                    Some(text) => (bytes, Text::Extracted, Some(secrets.mask(&text))),
                    None => {
                        let why = match (read.locked, pages) {
                            (true, _) => Some(LOCKED.to_owned()),
                            (false, Some(_)) => Some(SCAN.to_owned()),
                            (false, None) => None,
                        };
                        (bytes, Text::Nothing(why), None)
                    }
                }
            }
        };
        let placed = Placed {
            bytes: bytes.len(),
            pages,
            blank,
            path: path.to_string_lossy().into_owned(),
            text,
        };
        // Said as written before it is, so that what a failed write leaves goes too.
        written.push((named, placed));
        let stored = write(&path, &bytes).and_then(|()| match extracted {
            Some(text) => write(&folder.join(attached::text_name(&name)), text.as_bytes()),
            None => Ok(()),
        });
        if let Err(error) = stored {
            discard(&written);
            return Err(Failure::new(
                "unavailable",
                format!("a file cannot be stored: {error}"),
            ));
        }
    }
    Ok(written)
}

/// Keeps `bytes`, a file `named` so, in the agent's folder as a file of a message is, as it came:
/// the name `agent.file` serves it by.
pub fn keep_one(paths: &Paths, agent: &str, named: &str, bytes: &[u8]) -> std::io::Result<String> {
    let folder = paths.images(agent);
    ensure_private_dir(&folder).map_err(|error| std::io::Error::other(error.to_string()))?;
    let name = attached::file_name(&new_id()?, 1, named);
    write(&folder.join(&name), bytes)?;
    Ok(name)
}

/// The names and the bytes of the files, within the bounds of a message.
fn checked(files: &[FileUpload]) -> Result<Vec<(String, Vec<u8>)>, Failure> {
    const MIB: usize = 1024 * 1024;
    if files.len() > MAX_FILES {
        return Err(Failure::refused(format!(
            "a message carries {MAX_FILES} files at most"
        )));
    }
    // Judged before anything is decoded: a huge request is not turned into bytes to be refused.
    let encoded: usize = files.iter().map(|file| file.data.len()).sum();
    let too_much = || {
        Failure::refused(format!(
            "the files of a message are {} MiB at most, together",
            MAX_TOTAL_BYTES / MIB
        ))
    };
    if encoded > MAX_TOTAL_BYTES.div_ceil(3) * 4 + MAX_FILES * 4 {
        return Err(too_much());
    }
    let mut checked = Vec::new();
    for (at, file) in files.iter().enumerate() {
        let number = at + 1;
        let bytes = STANDARD
            .decode(&file.data)
            .map_err(|_| Failure::refused(format!("file {number} is not valid base64")))?;
        if bytes.is_empty() || bytes.len() > MAX_FILE_BYTES {
            return Err(Failure::refused(format!(
                "file {number} is empty or over {} MiB",
                MAX_FILE_BYTES / MIB
            )));
        }
        checked.push((attached::shown_name(&file.name), bytes));
    }
    if checked.iter().map(|(_, bytes)| bytes.len()).sum::<usize>() > MAX_TOTAL_BYTES {
        return Err(too_much());
    }
    Ok(checked)
}

/// Writes a new file for the user alone, which nothing runs.
fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?
        .write_all(bytes)
}

/// The files of a message go, with their extracted texts, because it was not stored.
pub fn discard(written: &[Written]) {
    for (_, file) in written {
        let _ = std::fs::remove_file(&file.path);
        let _ = std::fs::remove_file(attached::text_name(&file.path));
    }
}

/// The files the markers of `text` name that the daemon wrote for `agent`, right in its folder:
/// never one a marker typed by hand names.
fn own(paths: &Paths, agent: &str, text: &str) -> Vec<(attached::Marker, Placed)> {
    let folder = paths.images(agent);
    attached::markers(text)
        .into_iter()
        .filter_map(|marker| {
            let file = marker.file.clone()?;
            let name = file.file_name().filter(|n| attached::is_file_name(n))?;
            (Path::new(&file.path) == folder.join(name)).then_some((marker, file))
        })
        .collect()
}

/// Removes the files `text`, a message taken back, was sent with.
pub fn forget(paths: &Paths, agent: &str, text: &str) {
    for (marker, file) in own(paths, agent, text) {
        discard(&[(marker.name, file)]);
    }
}

/// The extensions of the texts read in an encoding of their own when they are not UTF-8: what a
/// spreadsheet exports and what an old program logs.
const TEXTS: [&str; 16] = [
    "csv", "tsv", "txt", "log", "md", "json", "xml", "html", "htm", "ini", "conf", "cfg", "sql",
    "srt", "yaml", "yml",
];

/// The bytes as text, as they came otherwise: UTF-16 when a byte order mark says so, UTF-8 with no
/// NUL, else Windows-1252 for a file named as a text. A PDF may be made of such bytes alone: it is
/// no text to read, and masking it would break it.
fn readable(extension: &str, bytes: Vec<u8>) -> Result<String, Vec<u8>> {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(&bytes)
        && encoding != encoding_rs::UTF_8
    {
        return Ok(encoding.decode(&bytes).0.into_owned());
    }
    if bytes.contains(&0) || is_pdf(&bytes) {
        return Err(bytes);
    }
    match String::from_utf8(bytes) {
        Ok(text) => Ok(text),
        Err(error) if TEXTS.contains(&extension) => {
            let bytes = error.into_bytes();
            Ok(encoding_rs::WINDOWS_1252.decode(&bytes).0.into_owned())
        }
        Err(error) => Err(error.into_bytes()),
    }
}

pub fn is_pdf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF-")
}

/// The kind of page an attached file is to the reader.
pub const READ: &str = "attached";

/// What the reader found of a file.
#[derive(Default, Deserialize, Serialize)]
pub struct Read {
    text: Option<String>,
    /// The pages of a PDF.
    pages: Option<usize>,
    /// Those of its pages that hold no text, when others do.
    blank: usize,
    /// A password keeps it shut.
    locked: bool,
}

/// What an office document or a PDF holds, read by a process of its own that ends with it: a file
/// that would take its memory or its time is one with no text. Called off the runtime's threads.
fn extract(extension: &str, bytes: &[u8], time: Duration) -> Read {
    let known = is_pdf(bytes) || DocumentFormat::from_extension(extension).is_some();
    if !known || time.is_zero() {
        return Read::default();
    }
    let read = tokio::runtime::Handle::current().block_on(crate::web::confined(
        Path::new(crate::web::OWN_PROGRAM),
        (READ, extension),
        bytes.to_vec(),
        time,
        ANSWER_BYTES,
    ));
    read.ok()
        .and_then(|read| serde_json::from_value(read).ok())
        .unwrap_or_default()
}

/// What the file holds: done in the reader alone.
pub fn read(extension: &str, bytes: Vec<u8>) -> Read {
    #[cfg(debug_assertions)]
    if bytes == b"\0a parser that hangs" {
        loop {
            std::hint::spin_loop();
        }
    }
    let mut read = match is_pdf(&bytes) {
        true => read_pdf(bytes),
        false => read_office(extension, bytes),
    };
    read.text = read.text.filter(|text| !text.trim().is_empty()).map(cut);
    read
}

/// At most [`TEXT_BYTES`] of `text`, saying when the rest is left out. It ends between two words:
/// it is masked once cut, and half a secret would not be known for one.
fn cut(mut text: String) -> String {
    if text.len() > TEXT_BYTES {
        text.truncate(text.floor_char_boundary(TEXT_BYTES));
        text.truncate(text.rfind(char::is_whitespace).unwrap_or(0));
        text.push_str("\n[the rest of the text is left out]\n");
    }
    text
}

fn read_pdf(bytes: Vec<u8>) -> Read {
    let document = match pdf_oxide::PdfDocument::from_bytes(bytes) {
        Ok(document) => document,
        Err(error) => {
            return Read {
                locked: matches!(error, pdf_oxide::Error::EncryptedPdf),
                ..Read::default()
            };
        }
    };
    let Ok(pages) = document.page_count() else {
        return Read {
            locked: document.is_encrypted(),
            ..Read::default()
        };
    };
    let (mut text, mut blank, mut read) = (String::new(), 0, 0);
    for page in 0..pages {
        if text.len() > TEXT_BYTES {
            break;
        }
        // A page that cannot be read, or holds none, leaves the others and is said in its place:
        // what follows is not taken for the whole.
        let said = document.extract_text(page).unwrap_or_default();
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        read += 1;
        match said.trim() {
            "" => {
                blank += 1;
                text.push_str(&format!("[page {} has no text]", page + 1));
            }
            said => text.push_str(said),
        }
    }
    let nothing = blank == read;
    Read {
        locked: document.is_encrypted() && nothing,
        text: (!nothing).then_some(text),
        pages: Some(pages),
        blank: if nothing { 0 } else { blank },
    }
}

fn read_office(extension: &str, bytes: Vec<u8>) -> Read {
    use office_oxide::{doc, docx, ppt, pptx, xls, xlsx};
    let Some(format) = DocumentFormat::from_extension(extension) else {
        return Read::default();
    };
    let zipped = matches!(
        format,
        DocumentFormat::Docx | DocumentFormat::Xlsx | DocumentFormat::Pptx
    );
    // Office wraps a document behind a password in the container of its older formats.
    if zipped && bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Read {
            locked: true,
            ..Read::default()
        };
    }
    // This process reads one file: the bounds are its own. The readers of each format are called
    // here, not `Document`'s, which start a thread, which this process may not.
    let mut limits = office_oxide::limits::Limits::strict();
    limits.package_entries = PARTS;
    limits.package_bytes = INFLATED_BYTES;
    limits.part_bytes = INFLATED_BYTES;
    limits.inflate_ratio = INFLATE_RATIO;
    limits.embedded_depth = 0;
    limits.embedded_packages = 0;
    limits.text_chars = 2 * TEXT_BYTES;
    limits.memory_bytes = INFLATED_BYTES;
    limits.apply();
    let file = std::io::Cursor::new(bytes);
    let text = match format {
        DocumentFormat::Docx => docx::DocxDocument::from_reader(file)
            .ok()
            .map(|document| document.plain_text()),
        DocumentFormat::Xlsx => xlsx::XlsxDocument::from_reader(file)
            .ok()
            .map(|document| document.plain_text()),
        DocumentFormat::Pptx => pptx::PptxDocument::from_reader(file)
            .ok()
            .map(|document| document.plain_text()),
        DocumentFormat::Doc => doc::DocDocument::from_reader(file)
            .ok()
            .map(|document| document.plain_text()),
        DocumentFormat::Xls => xls::XlsDocument::from_reader(file)
            .ok()
            .map(|document| document.plain_text()),
        DocumentFormat::Ppt => ppt::PptDocument::from_reader(file)
            .ok()
            .map(|document| document.plain_text()),
    };
    Read {
        text,
        ..Read::default()
    }
}

/// The markers of the scans `text`, a message, brings, as its daemon wrote them.
pub fn scans(paths: &Paths, agent: &str, text: &str) -> Vec<Marker> {
    own(paths, agent, text)
        .into_iter()
        .filter(|(_, file)| file.text == Text::Nothing(Some(SCAN.to_owned())))
        .filter(|(_, file)| file.pages.is_some())
        .map(|(marker, _)| marker)
        .collect()
}

/// What becomes of a scan in a prompt: what its marker says from then on, and its bytes when it is
/// shown.
pub struct Shown {
    /// Where its marker is in the prompt.
    pub range: Range<usize>,
    pub said: String,
    /// What the marker calls it: `File 1: terms.pdf`.
    pub title: String,
    pub path: String,
    /// In base64.
    pub data: Option<String>,
}

/// The scans an agent was shown, kept beside them.
#[derive(Default, Deserialize, Serialize)]
pub struct Given {
    /// The session of its program the pages and the bytes are counted for.
    session: String,
    pages: usize,
    bytes: u64,
    /// The names of all it was shown, in any session: none is shown twice.
    files: Vec<String>,
}

/// Shows each of `scans` to `agent` whose program's session is `session`, once, while the session
/// has room for it; the marker of each says what became of it, and why. With what the agent was
/// shown once the turn is taken, to [`record`] then: a turn that fails gives its messages back,
/// and what it showed with them.
pub fn shown(
    paths: &Paths,
    agent: &str,
    session: &str,
    takes: bool,
    scans: Vec<Marker>,
) -> (Vec<Shown>, Option<Given>) {
    let mut given: Given = std::fs::read(record_of(paths, agent))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    if given.session != session {
        given = Given {
            session: session.to_owned(),
            files: given.files,
            ..Given::default()
        };
    }
    let mut result = Vec::new();
    for marker in scans {
        let Some(mut file) = marker.file.clone() else {
            continue;
        };
        let name = file.file_name().unwrap_or_default().to_owned();
        let pages = file.pages.unwrap_or(usize::MAX);
        let bytes = file.bytes as u64;
        let mut data = None;
        let why = if !takes {
            "not shown: this agent takes no PDF".to_owned()
        } else if given.files.contains(&name) {
            "shown once already".to_owned()
        } else if given.pages.saturating_add(pages) > SCAN_PAGES
            || given.bytes.saturating_add(bytes) > SCAN_BYTES
        {
            format!(
                "not shown: a conversation is shown {SCAN_PAGES} pages and {} MiB of scans at \
                 most, and this one was shown {} pages, {} KiB",
                SCAN_BYTES / 1024 / 1024,
                given.pages,
                given.bytes.div_ceil(1024)
            )
        } else {
            match std::fs::read(&file.path) {
                Ok(read) => {
                    data = Some(STANDARD.encode(read));
                    given.pages += pages;
                    given.bytes += bytes;
                    given.files.push(name);
                    "its pages follow".to_owned()
                }
                Err(_) => "not shown: its file is gone".to_owned(),
            }
        };
        file.text = Text::Nothing(Some(format!("{SCAN}, {why}")));
        result.push(Shown {
            range: marker.range.clone(),
            said: attached::placed(marker.number, &marker.name, &file),
            title: format!("File {}: {}", marker.number, marker.name),
            path: file.path,
            data,
        });
    }
    let any = result.iter().any(|scan| scan.data.is_some());
    (result, any.then_some(given))
}

/// Where the scans an agent was shown are kept.
fn record_of(paths: &Paths, agent: &str) -> PathBuf {
    paths.images(agent).join("shown.json")
}

/// The turn that showed them was taken: `given` is what the agent was shown.
pub fn record(paths: &Paths, agent: &str, given: &Given) {
    if let Ok(text) = serde_json::to_vec(given) {
        let _ = std::fs::write(record_of(paths, agent), text);
    }
}

/// `agent.forget_file`: a file taken back with its message, which the user then left out, goes. One
/// a message still names stays: the conversation opens it.
pub fn forget_one(daemon: &Daemon, agent: &str, name: &str) -> Result<Value, Failure> {
    if !attached::is_file_name(name) {
        return Err(Failure::new(
            "not-found",
            format!("{agent} has no attached file {name}"),
        ));
    }
    let named = daemon
        .read(|store| store.last_deliveries(agent, i32::MAX as usize))?
        .into_iter()
        .any(|delivery| delivery.state != "withdrawn" && delivery.body.contains(name));
    if named {
        return Err(Failure::refused(format!(
            "a message of {agent} names {name}: it stays"
        )));
    }
    let path = daemon.paths.images(agent).join(name);
    let _ = std::fs::remove_file(attached::text_name(&path.to_string_lossy()));
    let _ = std::fs::remove_file(path);
    Ok(json!({"agent": agent, "name": name}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_cut_at_its_most_never_ends_inside_a_word() {
        // An invented value, shaped as a token, which the cut falls in.
        let token = format!("ghp_{}", "InventedValue1".repeat(3));
        let before = "a word ".repeat((TEXT_BYTES - 20) / 7);
        let text = format!("{before}{token} and the rest");
        assert!(before.len() < TEXT_BYTES && before.len() + token.len() > TEXT_BYTES);
        let kept = cut(text);
        assert!(!kept.contains("ghp_"), "{}", &kept[kept.len() - 80..]);
        assert!(kept.ends_with("a word\n[the rest of the text is left out]\n"));
        assert_eq!(cut("short".into()), "short");
    }
}
