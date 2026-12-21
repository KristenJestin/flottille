//! The files the user attached to a message (#2132, `docs/protocol.md`, `agent.send`): written in
//! the agent's folder of images under names of this daemon's, the text of an office document or a
//! PDF extracted beside them, and named in the message where their chips were. Nothing of a file
//! is ever run, and what it holds is only parsed, for a bounded time.

use std::io::Cursor;
use std::path::Path;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flottille_core::agent::new_id;
use flottille_core::paths::{Paths, ensure_private_dir};
use flottille_core::protocol::FileUpload;
use flottille_core::protocol::attached::{
    self, MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES, Placed, Text,
};
use flottille_core::secrets::Secrets;

use crate::projects::Failure;

/// How long the texts of one message's files take to extract, together: past it a file goes
/// without its text, which its marker says.
const EXTRACTION: Duration = Duration::from_secs(20);
/// The most of an extracted text that is kept, in bytes.
const TEXT_BYTES: usize = 5 * 1024 * 1024;
/// What a PDF given to an agent as a document is at most: the Claude API takes 100 pages of a
/// request, and refuses the whole conversation from then on when one holds more.
const DOCUMENT_PAGES: usize = 100;
/// The most bytes of documents one prompt carries, as of images
/// (`deliveries::MAX_PROMPT_IMAGE_BYTES`): the others go as files.
const DOCUMENT_BYTES: u64 = 10 * 1024 * 1024;
/// How long a PDF may take to say its pages.
const COUNTING: Duration = Duration::from_secs(10);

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
    let deadline = Instant::now() + EXTRACTION;
    let mut written: Vec<Written> = Vec::new();
    for (at, (named, bytes)) in files.into_iter().enumerate() {
        let name = attached::file_name(&stamp, at + 1, &named);
        let path = folder.join(&name);
        let (bytes, text, extracted) = match readable(bytes) {
            Ok(text) => (secrets.mask(&text).into_bytes(), Text::Itself, None),
            Err(bytes) => {
                let left = deadline.saturating_duration_since(Instant::now());
                let (bytes, text) = extract(attached::extension(&named), bytes, left);
                match text {
                    Some(text) => (bytes, Text::Extracted, Some(secrets.mask(&text))),
                    None => (bytes, Text::Nothing, None),
                }
            }
        };
        let placed = Placed {
            bytes: bytes.len(),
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
        checked.push((file.name.clone(), bytes));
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

/// The bytes as text, when they are UTF-8 with no NUL; as they came otherwise. A PDF may be made
/// of such bytes alone: it is no text to read, and masking it would break it.
fn readable(bytes: Vec<u8>) -> Result<String, Vec<u8>> {
    if bytes.contains(&0) || is_pdf(&bytes) {
        return Err(bytes);
    }
    String::from_utf8(bytes).map_err(|error| error.into_bytes())
}

/// What `work` gives within `time`; `None` when it takes longer or panics. The parsers read files
/// anyone may have made: a thread that never ends holds nothing of the message.
fn within<T: Send + 'static>(
    time: Duration,
    work: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("attached-file".into())
        .spawn(move || {
            let _ = sender.send(work());
        })
        .ok()?;
    receiver.recv_timeout(time).ok().flatten()
}

fn is_pdf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF-")
}

/// The text of an office document or a PDF, with the bytes given back.
fn extract(extension: Option<String>, bytes: Vec<u8>, time: Duration) -> (Vec<u8>, Option<String>) {
    let format = extension
        .as_deref()
        .and_then(office_oxide::format::DocumentFormat::from_extension);
    if !is_pdf(&bytes) && format.is_none() {
        return (bytes, None);
    }
    let copy = bytes.clone();
    let text = within(time, move || match format {
        _ if is_pdf(&copy) => pdf_text(copy),
        Some(format) => office_oxide::Document::from_reader(Cursor::new(copy), format)
            .ok()
            .map(|document| document.plain_text()),
        None => None,
    });
    let text = text.filter(|text| !text.trim().is_empty()).map(cut);
    (bytes, text)
}

/// At most [`TEXT_BYTES`] of `text`, saying when the rest is left out.
fn cut(mut text: String) -> String {
    if text.len() > TEXT_BYTES {
        text.truncate(text.floor_char_boundary(TEXT_BYTES));
        text.push_str("\n[the rest of the text is left out]\n");
    }
    text
}

fn pdf_text(bytes: Vec<u8>) -> Option<String> {
    let document = pdf_oxide::PdfDocument::from_bytes(bytes).ok()?;
    let mut text = String::new();
    for page in 0..document.page_count().ok()? {
        if text.len() > TEXT_BYTES {
            break;
        }
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        // A page that cannot be read leaves the others.
        text.push_str(document.extract_text(page).unwrap_or_default().trim());
    }
    Some(text)
}

/// A PDF an agent is given as a document block, after its marker.
pub struct Document {
    /// The byte of the prompt's text its block goes after.
    pub place: usize,
    /// What the marker calls it: `File 1: terms.pdf`.
    pub title: String,
    pub path: String,
    /// Its bytes in base64.
    pub data: String,
}

/// The PDFs of a prompt's `text` that go as documents to an agent that takes them: each once, no
/// more than the provider reads. The others stay files, which their markers say.
pub fn documents(paths: &Paths, agent: &str, text: &str) -> Vec<Document> {
    let mut documents: Vec<Document> = Vec::new();
    let mut room = (DOCUMENT_BYTES, DOCUMENT_PAGES);
    for (marker, file) in own(paths, agent, text) {
        if !file.path.ends_with(".pdf") || documents.iter().any(|d| d.path == file.path) {
            continue;
        }
        let size = std::fs::metadata(&file.path).map_or(u64::MAX, |meta| meta.len());
        if size > room.0 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&file.path) else {
            continue;
        };
        let copy = bytes.clone();
        let pages = within(COUNTING, move || {
            let document = pdf_oxide::PdfDocument::from_bytes(copy).ok()?;
            // A provider reads no PDF behind a password, even an empty one.
            (!document.is_encrypted())
                .then(|| document.page_count().ok())
                .flatten()
        });
        let Some(pages) = pages.filter(|pages| (1..=room.1).contains(pages)) else {
            continue;
        };
        room = (room.0 - size, room.1 - pages);
        documents.push(Document {
            place: marker.range.end,
            title: format!("File {}: {}", marker.number, marker.name),
            path: file.path,
            data: STANDARD.encode(bytes),
        });
    }
    documents
}
