//! The files a message carries (#2132): any file the user attached that is not a picture. The
//! daemon, the window and the phone read this, so that they agree on the limits and on the marker.
//!
//! A client sends `[File 1: mandate.docx]` where the chip was and the file's bytes beside the
//! message; the daemon writes the file in the agent's folder and says in the message where to read
//! it (`[File 1: terms.pdf · 49152 bytes · 12 pages · its text was extracted, read it at /path]`),
//! which the conversation reads back as the chip.

use std::ops::Range;

/// Most files one message carries, the biggest one, and all of them together, in bytes.
pub const MAX_FILES: usize = 20;
pub const MAX_FILE_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: usize = 50 * 1024 * 1024;

const OPEN: &str = "[File ";
const SEPARATOR: &str = " · ";
/// How the marker says where the file is: it is text itself, its text was extracted beside it, or
/// no text of it could be.
const READ: &str = "read it at ";
const EXTRACTED: &str = "its text was extracted, read it at ";
const NO_TEXT: &str = "no text could be extracted from it";
const AT: &str = ", the file is at ";
/// What the extracted text of a file adds to the file's name.
const TEXT: &str = ".txt";

/// The name of the file the daemon writes for the file `number` of a message, `named` by the user:
/// `<stamp>-file-<n>.<ext>`, the extension kept when it is a plain one, so that the system knows
/// what opens it.
pub fn file_name(stamp: &str, number: usize, named: &str) -> String {
    match extension(named) {
        Some(extension) => format!("{stamp}-file-{number}.{extension}"),
        None => format!("{stamp}-file-{number}"),
    }
}

/// The extension of `name` in lowercase, when it is 1 to 10 letters and digits.
pub fn extension(name: &str) -> Option<String> {
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty() && is_extension(&extension.to_ascii_lowercase()))
        .then(|| extension.to_ascii_lowercase())
}

fn is_extension(text: &str) -> bool {
    (1..=10).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
}

/// The name of the extracted text of the file `name`.
pub fn text_name(name: &str) -> String {
    format!("{name}{TEXT}")
}

/// Whether `name` is shaped as a file the daemon writes for a message ([`file_name`]), or its
/// extracted text: the stamp twelve lowercase hexadecimal digits, the number from 1.
pub fn is_file_name(name: &str) -> bool {
    let Some((stamp, rest)) = name.split_once("-file-") else {
        return false;
    };
    let mut parts = rest.split('.');
    let number = parts.next().unwrap_or_default();
    let extensions: Vec<&str> = parts.collect();
    stamp.len() == 12
        && stamp
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && !number.is_empty()
        && !number.starts_with('0')
        && number.bytes().all(|b| b.is_ascii_digit())
        && match extensions[..] {
            [] => true,
            [one] => is_extension(one),
            [one, text] => is_extension(one) && text == &TEXT[1..],
            _ => false,
        }
}

/// The name of a file as it is shown and said: nothing that hides or turns its text (a name that
/// reads `gpj.exe` the other way), and what reads back whole from a marker, no `]`, no line break,
/// no separator. `file` when nothing is left of it.
pub fn shown_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !crate::hidden::hidden(*c))
        .map(|c| match c {
            ']' => ' ',
            '·' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    match name.trim() {
        "" => "file".to_owned(),
        name => name.to_owned(),
    }
}

/// What a client sends where a file's chip was: `[File 1: mandate.docx]`, numbered from 1 in the
/// order of the message's files.
pub fn marker(number: usize, name: &str) -> String {
    format!("{OPEN}{number}: {}]", shown_name(name))
}

/// Where the daemon wrote a file of a message, and what of it the agent reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub bytes: usize,
    /// How many pages a PDF has, when it says so.
    pub pages: Option<usize>,
    /// How many of them hold no text, when its text was extracted: the scanned ones among them.
    pub blank: usize,
    /// The file as the user gave it.
    pub path: String,
    pub text: Text,
}

/// What an agent reads of an attached file with its own read tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    /// The file itself: it is text.
    Itself,
    /// The text extracted from it, in a file beside it.
    Extracted,
    /// Nothing: no text could be extracted from it, and why, when it is known.
    Nothing(Option<String>),
}

impl Placed {
    /// The file's name in the agent's folder: what `agent.file` asks for.
    pub fn file_name(&self) -> Option<&str> {
        self.path.rsplit('/').next().filter(|name| !name.is_empty())
    }
}

/// What the agent reads in the marker's place once the file is written.
pub fn placed(number: usize, name: &str, file: &Placed) -> String {
    let path = &file.path;
    let said = match &file.text {
        Text::Itself => format!("{READ}{path}"),
        Text::Extracted => format!("{EXTRACTED}{path}{TEXT}"),
        Text::Nothing(None) => format!("{NO_TEXT}{AT}{path}"),
        Text::Nothing(Some(why)) => format!("{NO_TEXT} ({why}){AT}{path}"),
    };
    let pages = match file.pages {
        Some(pages) if file.blank > 0 => {
            let have = if file.blank == 1 { "has" } else { "have" };
            format!("{} of {pages} pages {have} no text{SEPARATOR}", file.blank)
        }
        Some(1) => format!("1 page{SEPARATOR}"),
        Some(pages) => format!("{pages} pages{SEPARATOR}"),
        None => String::new(),
    };
    format!(
        "{OPEN}{number}: {}{SEPARATOR}{} bytes{SEPARATOR}{pages}{}]",
        shown_name(name),
        file.bytes,
        said.replace(']', " ")
    )
}

/// A marker found in a text by [`markers`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub range: Range<usize>,
    pub number: usize,
    pub name: String,
    /// Where the file is, once the daemon wrote it.
    pub file: Option<Placed>,
}

fn placed_of(bytes: &str, said: &str) -> Option<Placed> {
    let bytes = bytes.strip_suffix(" bytes")?.parse().ok()?;
    let counted = said.split_once(SEPARATOR).and_then(|(pages, rest)| {
        let some_blank = pages
            .strip_suffix(" pages have no text")
            .or_else(|| pages.strip_suffix(" pages has no text"));
        if let Some(counts) = some_blank {
            let (blank, pages) = counts.split_once(" of ")?;
            return Some((pages.parse().ok()?, blank.parse().ok()?, rest));
        }
        let pages = pages
            .strip_suffix(" pages")
            .or_else(|| pages.strip_suffix(" page"))?;
        Some((pages.parse().ok()?, 0, rest))
    });
    let (pages, blank, said) = match counted {
        Some((pages, blank, rest)) => (Some(pages), blank, rest),
        None => (None, 0, said),
    };
    let (path, text) = if let Some(path) = said.strip_prefix(READ) {
        (path, Text::Itself)
    } else if let Some(path) = said.strip_prefix(EXTRACTED) {
        (path.strip_suffix(TEXT)?, Text::Extracted)
    } else {
        let (why, path) = said.strip_prefix(NO_TEXT)?.split_once(AT)?;
        let why = match why {
            "" => None,
            why => Some(why.strip_prefix(" (")?.strip_suffix(')')?.to_owned()),
        };
        (path, Text::Nothing(why))
    };
    Some(Placed {
        bytes,
        pages,
        blank,
        path: path.to_owned(),
        text,
    })
}

/// The markers of `text` ([`marker`] and [`placed`]), in their order.
pub fn markers(text: &str) -> Vec<Marker> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(OPEN).map(|at| from + at) {
        from = at + OPEN.len();
        let rest = &text[from..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let Some(after) = rest[digits..].strip_prefix(": ") else {
            continue;
        };
        let Some(close) = after
            .find([']', '\n'])
            .filter(|&close| after[close..].starts_with(']'))
        else {
            continue;
        };
        let Ok(number) = rest[..digits].parse() else {
            continue;
        };
        let inner = &after[..close];
        let end = from + digits + 2 + close + 1;
        let mut parts = inner.splitn(3, SEPARATOR);
        let (name, bytes, said) = (parts.next(), parts.next(), parts.next());
        let file = bytes
            .zip(said)
            .and_then(|(bytes, said)| placed_of(bytes, said));
        let name = match &file {
            Some(_) => name.unwrap_or_default(),
            None => inner,
        };
        found.push(Marker {
            range: at..end,
            number,
            name: name.to_owned(),
            file,
        });
        from = end;
    }
    found
}

/// `text` typed by the user with each marker it holds made text: a word joiner after its `[`,
/// which the agent does not see, so that the daemon never takes it for a file's place.
pub fn as_typed(text: &str) -> std::borrow::Cow<'_, str> {
    let found = markers(text);
    if found.is_empty() {
        return text.into();
    }
    let mut typed = text.to_owned();
    for marker in found.iter().rev() {
        typed.insert(marker.range.start + 1, '\u{2060}');
    }
    typed.into()
}

/// A message's text as a client with no chips shows it: each file by its number and its name,
/// without where the daemon wrote it.
pub fn named(text: &str) -> String {
    let mut shown = text.to_owned();
    for found in markers(text).into_iter().rev() {
        if found.file.is_some() {
            shown.replace_range(found.range, &marker(found.number, &found.name));
        }
    }
    shown
}

/// What a client says when the machine it sent files to refused them, `why`, without knowing what
/// a file is: one from before #2132, whose parser's words mean nothing to a person. `None` when
/// the refusal says something of its own.
pub fn older(why: &str) -> Option<&'static str> {
    [
        "unknown field `files`",
        "unknown field `name`",
        "unknown variant `file`",
    ]
    .iter()
    .any(|unknown| why.contains(unknown))
    .then_some("that machine runs an older Flottille: update it to send files to its sessions")
}

/// `text` with each file `written` (its name and where it is) said where its marker is. The markers
/// with no file yet take the files in the order of their numbers, the first of a number only (a
/// copy of a marker is text); one that has its file already (a message taken back and sent again)
/// keeps it. A file without a marker is marked after the text, as an image is.
pub fn place(text: &str, written: &[(String, Placed)]) -> String {
    let found = markers(text);
    let mut waiting: Vec<&Marker> = Vec::new();
    for marker in found.iter().filter(|marker| marker.file.is_none()) {
        if !waiting.iter().any(|seen| seen.number == marker.number) {
            waiting.push(marker);
        }
    }
    waiting.sort_by_key(|marker| marker.number);
    let mut last = found.iter().map(|marker| marker.number).max().unwrap_or(0);
    let mut waiting = waiting.into_iter();
    let mut replaced: Vec<(Range<usize>, String)> = Vec::new();
    let mut after = String::new();
    for (name, file) in written {
        match waiting.next() {
            Some(marker) => {
                replaced.push((marker.range.clone(), placed(marker.number, name, file)));
            }
            None => {
                last += 1;
                after.push_str(match after.is_empty() && !text.ends_with('\n') {
                    true => "\n\n",
                    false => "\n",
                });
                after.push_str(&placed(last, name, file));
            }
        }
    }
    let mut result = text.to_owned();
    replaced.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    for (range, said) in replaced {
        result.replace_range(range, &said);
    }
    result.push_str(&after);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str, text: Text) -> Placed {
        Placed {
            bytes: 10,
            pages: None,
            blank: 0,
            path: path.into(),
            text,
        }
    }

    #[test]
    fn a_file_is_named_by_a_stamp_its_number_and_a_plain_extension() {
        assert_eq!(
            file_name("0a1b2c3d4e5f", 2, "Mandate (1).DOCX"),
            "0a1b2c3d4e5f-file-2.docx"
        );
        for named in ["README", ".bashrc", "x.a/b", "x.", "x.averylongextension"] {
            assert_eq!(
                file_name("0a1b2c3d4e5f", 1, named),
                "0a1b2c3d4e5f-file-1",
                "{named}"
            );
        }
        for name in [
            "0a1b2c3d4e5f-file-1",
            "0a1b2c3d4e5f-file-12.pdf",
            "0a1b2c3d4e5f-file-1.docx.txt",
            "0a1b2c3d4e5f-file-1.txt",
        ] {
            assert!(is_file_name(name), "{name}");
        }
        for name in [
            "mandate.docx",
            "x-file-1.pdf",
            "0A1B2C3D4E5F-file-1.pdf",
            "0a1b2c3d4e5f-file-0.pdf",
            "0a1b2c3d4e5f-file-.pdf",
            "0a1b2c3d4e5f-file-1.",
            "0a1b2c3d4e5f-file-1.docx.bak",
            "0a1b2c3d4e5f-file-1.a.b.txt",
            "0a1b2c3d4e5f-file-1/../x",
            "0a1b2c3d4e5f-text-1.txt",
        ] {
            assert!(!is_file_name(name), "{name}");
        }
    }

    #[test]
    fn a_marker_reads_back_where_it_was_put_whatever_the_agent_reads_of_the_file() {
        for (text, says) in [
            (
                Text::Nothing(Some("a scan, 3 at most".into())),
                "it (a scan, 3 at most), the file is at /f/s-file-1.docx]",
            ),
            (Text::Itself, "· read it at /f/s-file-1.docx]"),
            (
                Text::Extracted,
                "· its text was extracted, read it at /f/s-file-1.docx.txt]",
            ),
            (
                Text::Nothing(None),
                "· no text could be extracted from it, the file is at /f/s-file-1.docx]",
            ),
        ] {
            let file = at("/f/s-file-1.docx", text);
            let said = format!("a {} b", placed(1, "a · b].docx", &file));
            assert!(said.contains(says), "{said}");
            let found = markers(&said);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].name, "a - b .docx");
            assert_eq!(found[0].file.as_ref(), Some(&file));
            assert_eq!(file.file_name(), Some("s-file-1.docx"));
            assert_eq!(named(&said), "a [File 1: a - b .docx] b");
        }
        for (pages, blank, says) in [
            (1, 0, "· 1 page · its"),
            (12, 0, "· 12 pages · its"),
            (32, 30, "· 30 of 32 pages have no text · its"),
            (2, 1, "· 1 of 2 pages has no text · its"),
        ] {
            let file = Placed {
                pages: Some(pages),
                blank,
                ..at("/f/s-file-1.pdf", Text::Extracted)
            };
            let said = placed(1, "terms.pdf", &file);
            assert!(said.contains(says), "{said}");
            assert_eq!(markers(&said)[0].file.as_ref(), Some(&file));
        }
        let sent = markers("[File 3: x.csv] [File y: no]");
        assert_eq!(sent.len(), 1);
        assert_eq!((sent[0].number, sent[0].name.as_str()), (3, "x.csv"));
        assert_eq!(sent[0].file, None);
    }

    #[test]
    fn a_name_shows_no_hidden_nor_turned_character() {
        assert_eq!(shown_name("report\u{202E}fdp.exe"), "reportfdp.exe");
        assert_eq!(shown_name("a\u{200B}b\u{2066}.csv"), "ab.csv");
        assert_eq!(shown_name("\u{202E}\n"), "file");
        assert_eq!(shown_name("mandat signé.docx"), "mandat signé.docx");
    }

    #[test]
    fn a_machine_that_knows_no_file_is_said_older_in_words() {
        for why in [
            "unknown field `files`, expected one of `agent`, `message`",
            "unknown variant `file`, expected `image` or `text`",
        ] {
            assert!(older(why).unwrap().contains("older Flottille: update it"));
        }
        assert_eq!(older("file 2 is empty or over 20 MiB"), None);
    }

    #[test]
    fn a_typed_marker_is_no_marker_once_sent() {
        let typed = format!("a {} b", marker(1, "x"));
        let sent = as_typed(&typed);
        assert!(markers(&sent).is_empty(), "{sent}");
        assert_eq!(sent.replace('\u{2060}', ""), typed);
    }

    #[test]
    fn each_file_is_said_where_its_marker_is_and_one_without_after_the_text() {
        let written: Vec<(String, Placed)> = (1..=3)
            .map(|n| (format!("{n}.csv"), at(&format!("/f/{n}"), Text::Itself)))
            .collect();
        let text = format!("b {} a {}", marker(2, "2.csv"), marker(1, "1.csv"));
        assert_eq!(
            place(&text, &written),
            "b [File 2: 2.csv · 10 bytes · read it at /f/2] \
             a [File 1: 1.csv · 10 bytes · read it at /f/1]\n\n\
             [File 3: 3.csv · 10 bytes · read it at /f/3]"
        );
    }

    #[test]
    fn a_file_written_already_keeps_its_place_beside_a_new_one() {
        let kept = placed(1, "old.csv", &at("/f/old", Text::Itself));
        let text = format!("{kept} and {}", marker(2, "new.csv"));
        let written = [("new.csv".to_owned(), at("/f/new", Text::Itself))];
        assert_eq!(
            place(&text, &written),
            format!("{kept} and [File 2: new.csv · 10 bytes · read it at /f/new]")
        );
    }
}
