//! The files attached to a message (#2132), seen by the agent: written in its folder, their text
//! extracted when Flottille can, a PDF given as a document to an agent that says it takes one,
//! the limits, and `agent.file` that gives one back. Against the fake agent and the fake Claude,
//! with throwaway repositories and temporary XDG folders. No real agent ever runs here.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

fn base64_of(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn decoded(data: &Value) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(data.as_str().unwrap())
        .unwrap()
}

fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// An agent in `app`, idle once its first turn ended.
fn idle_agent(user: &User) -> String {
    let answer = user
        .call("agent.start", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

fn file(name: &str, bytes: &[u8]) -> Value {
    json!({"name": name, "data": base64_of(bytes)})
}

/// Sends `message` with `files` and gives the blocks of the prompt the agent received.
fn send(user: &User, agent: &str, message: &str, files: Value) -> Vec<Value> {
    let before = user.received_requests("session/prompt").len();
    user.call(
        "agent.send",
        json!({"agent": agent, "message": message, "files": files}),
    )
    .unwrap();
    eventually("the agent got the message", || {
        user.received_requests("session/prompt").len() > before
    });
    user.received_requests("session/prompt").last().unwrap()["params"]["prompt"]
        .as_array()
        .unwrap()
        .clone()
}

fn text_of(blocks: &[Value]) -> String {
    blocks.iter().filter_map(|b| b["text"].as_str()).collect()
}

/// The path after `says` in the marker of the file `number`.
fn path_after(text: &str, number: usize, says: &str) -> PathBuf {
    let marker = &text[text.find(&format!("[File {number}: ")).expect("a marker")..];
    let marker = &marker[..marker.find(']').unwrap()];
    let at = marker.find(says).unwrap_or_else(|| panic!("{marker}")) + says.len();
    PathBuf::from(&marker[at..])
}

/// A one-page PDF that says `words`.
fn pdf(words: &str) -> Vec<u8> {
    let stream = format!("BT /F1 24 Tf 72 700 Td ({words}) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    let mut out = "%PDF-1.4\n".to_owned();
    let mut offsets = Vec::new();
    for (n, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", n + 1));
    }
    let xref = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

/// A Word document that says `words`: a zip of its three parts, stored.
fn docx(words: &str) -> Vec<u8> {
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let parts = [
        (
            "[Content_Types].xml",
            format!(
                "{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
                 <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                 <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>"
            ),
        ),
        (
            "_rels/.rels",
            format!(
                "{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                 <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
            ),
        ),
        (
            "word/document.xml",
            format!(
                "{head}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
                 <w:body><w:p><w:r><w:t>{words}</w:t></w:r></w:p></w:body></w:document>"
            ),
        ),
    ];
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, part) in &parts {
        let mut crc = flate2::Crc::new();
        crc.update(part.as_bytes());
        let mut common = Vec::new();
        for field in [20u16, 0, 0, 0, 0x21] {
            common.extend(field.to_le_bytes());
        }
        for field in [crc.sum(), part.len() as u32, part.len() as u32] {
            common.extend(field.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes());
        let offset = out.len() as u32;
        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(part.as_bytes());
        directory.extend(0x0201_4b50u32.to_le_bytes());
        directory.extend(20u16.to_le_bytes());
        directory.extend(&common);
        // No comment, the first disk, no attributes.
        directory.extend([0u8; 10]);
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend(&directory);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend([parts.len() as u16; 2].map(u16::to_le_bytes).concat());
    out.extend((directory.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

#[test]
fn each_file_says_what_of_it_the_agent_reads() {
    let user = User::with_fake_agent();
    project(&user);
    let agent = idle_agent(&user);
    let word = docx("The mandate runs until June");
    let scan = b"\x00\x01\x02 no text at all".to_vec();

    let blocks = send(
        &user,
        &agent,
        "read [File 1: mandate.docx], [File 2: shares.csv], [File 3: scan.dat]",
        json!([
            file("mandate.docx", &word),
            file("shares.csv", b"alder,40\n"),
            file("scan.dat", &scan),
        ]),
    );

    let text = text_of(&blocks);
    let extracted = path_after(&text, 1, "its text was extracted, read it at ");
    assert!(
        std::fs::read_to_string(&extracted)
            .unwrap()
            .contains("The mandate runs until June"),
        "{extracted:?}"
    );
    let folder = user.path(&format!("data/flottille/images/{agent}"));
    assert_eq!(extracted.parent().unwrap(), folder);
    // The document as it came is beside its text, for the user's own handler.
    let original = PathBuf::from(extracted.to_str().unwrap().strip_suffix(".txt").unwrap());
    assert_eq!(std::fs::read(&original).unwrap(), word);
    assert_eq!(
        std::fs::read(path_after(&text, 2, "read it at ")).unwrap(),
        b"alder,40\n"
    );
    let kept = path_after(
        &text,
        3,
        "no text could be extracted from it, the file is at ",
    );
    assert_eq!(std::fs::read(&kept).unwrap(), scan);
    use std::os::unix::fs::PermissionsExt as _;
    for entry in std::fs::read_dir(&folder).unwrap() {
        let mode = entry.unwrap().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o177, 0, "the user's alone, and nothing runs it");
    }
}

#[test]
fn a_pdf_is_a_document_for_an_agent_that_says_it_takes_one_and_a_file_for_another() {
    let bytes = pdf("Terms of sale");
    let message = "sum up [File 1: terms.pdf] please";

    let user = User::with_fake_agent();
    user.fake_script(json!({"pdf": true}));
    project(&user);
    let agent = idle_agent(&user);
    let blocks = send(&user, &agent, message, json!([file("terms.pdf", &bytes)]));
    let kinds: Vec<&str> = blocks.iter().map(|b| b["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["text", "resource", "text"], "{blocks:?}");
    assert!(blocks[0]["text"].as_str().unwrap().ends_with(']'));
    assert_eq!(blocks[1]["resource"]["mimeType"], "application/pdf");
    assert_eq!(decoded(&blocks[1]["resource"]["blob"]), bytes);
    assert_eq!(blocks[2]["text"], " please");
    // What cannot be read as a PDF stays a file: the provider would refuse the conversation.
    let blocks = send(
        &user,
        &agent,
        "and [File 1: broken.pdf]",
        json!([file("broken.pdf", b"%PDF-1.4\nnot one")]),
    );
    assert!(blocks.iter().all(|b| b["type"] == "text"), "{blocks:?}");

    // This one says it embeds resources (ACP's `embeddedContext`), and nothing of a PDF.
    let user = User::with_fake_agent();
    project(&user);
    let agent = idle_agent(&user);
    let blocks = send(&user, &agent, message, json!([file("terms.pdf", &bytes)]));
    assert!(blocks.iter().all(|b| b["type"] == "text"), "{blocks:?}");
    let text = path_after(&text_of(&blocks), 1, "its text was extracted, read it at ");
    assert!(
        std::fs::read_to_string(text)
            .unwrap()
            .contains("Terms of sale")
    );
}

#[test]
fn the_claude_bridge_hands_a_pdf_to_claude_as_a_document() {
    let user = User::with_fake_claude();
    project(&user);
    let agent = idle_agent(&user);
    let bytes = pdf("Terms of sale");
    user.call(
        "agent.send",
        json!({"agent": agent, "message": "sum up [File 1: terms.pdf]",
            "files": [file("terms.pdf", &bytes)]}),
    )
    .unwrap();
    let sent = || -> Vec<Value> {
        user.claude_received()
            .into_iter()
            .filter(|m| m["received"]["type"] == "user")
            .collect()
    };
    eventually("claude got the message", || sent().len() == 2);
    let content = sent()[1]["received"]["message"]["content"].clone();
    assert_eq!(content[1]["type"], "document", "{content}");
    assert_eq!(content[1]["title"], "File 1: terms.pdf");
    assert_eq!(content[1]["source"]["media_type"], "application/pdf");
    assert_eq!(decoded(&content[1]["source"]["data"]), bytes);
}

#[test]
fn a_secret_in_an_attached_text_never_reaches_the_file() {
    let user = User::with_fake_agent();
    project(&user);
    let agent = idle_agent(&user);
    // An invented value, shaped as a token.
    let token = format!("ghp_{}", "InventedValue1".repeat(3));
    let blocks = send(
        &user,
        &agent,
        "",
        json!([file(
            "run.log",
            format!("token={token}\nserved\n").as_bytes()
        )]),
    );
    let kept = std::fs::read_to_string(path_after(&text_of(&blocks), 1, "read it at ")).unwrap();
    assert!(!kept.contains("InventedValue1"), "{kept}");
    assert!(kept.contains("served"), "{kept}");
}

#[test]
fn a_message_s_files_over_the_limits_are_refused_and_nothing_is_kept() {
    let user = User::with_fake_agent();
    project(&user);
    let agent = idle_agent(&user);
    let refused = |files: Value| {
        user.call(
            "agent.send",
            json!({"agent": agent, "message": "look", "files": files}),
        )
        .unwrap_err()
    };
    let (code, why) = refused(json!(vec![file("a", b"x"); 21]));
    assert_eq!(code, "refused");
    assert!(why.contains("20 files"), "{why}");
    let big = vec![b'x'; 20 * 1024 * 1024 + 1];
    let (_, why) = refused(json!([file("a", b"x"), file("big", &big)]));
    assert!(why.contains("file 2") && why.contains("20 MiB"), "{why}");
    let (_, why) = refused(json!([file("empty", b"")]));
    assert!(why.contains("file 1 is empty"), "{why}");
    let folder = user.path(&format!("data/flottille/images/{agent}"));
    assert!(
        std::fs::read_dir(folder).map_or(0, |folder| folder.count()) == 0,
        "nothing is left of a refused message"
    );
    assert_eq!(user.received_requests("session/prompt").len(), 1);
}

#[test]
fn an_attached_file_is_given_back_by_its_name_and_nothing_else_is() {
    let user = User::with_fake_agent();
    project(&user);
    let agent = idle_agent(&user);
    let bytes: Vec<u8> = (0..700 * 1024).map(|n| (n % 251) as u8).collect();
    let blocks = send(&user, &agent, "", json!([file("disk.img", &bytes)]));
    let path = path_after(&text_of(&blocks), 1, "the file is at ");
    let name = path.file_name().unwrap().to_str().unwrap();

    let mut read = Vec::new();
    while read.len() < bytes.len() {
        let chunk = user
            .call(
                "agent.file",
                json!({"agent": agent, "name": name, "offset": read.len()}),
            )
            .unwrap();
        assert_eq!(chunk["size"], bytes.len());
        read.extend(decoded(&chunk["data"]));
    }
    assert!(read == bytes, "the file as it came");

    // A pasted text, a picture, a file of the folder of another name, a path: none is served.
    std::fs::write(path.with_file_name("notes.txt"), "x").unwrap();
    for name in ["notes.txt", "../../flottille.db", "0a1b2c3d4e5f-file-9.csv"] {
        let (code, why) = user
            .call("agent.file", json!({"agent": agent, "name": name}))
            .unwrap_err();
        assert_eq!(code, "not-found", "{why}");
    }
    let (code, _) = user
        .call("agent.file", json!({"agent": agent}))
        .unwrap_err();
    assert_eq!(code, "invalid-params");
}

#[test]
fn a_waiting_message_cancelled_removes_its_files_and_edited_keeps_them() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "hello", "do": [{"hold": "release"}]}]}));
    project(&user);
    let agent = user
        .call("agent.start", json!({"project": "app", "message": "hello"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the first turn runs", || {
        !user.received_requests("session/prompt").is_empty()
    });
    let take_back = |images: bool| {
        let sent = user
            .call(
                "agent.send",
                json!({"agent": agent, "message": "see [File 1: mandate.docx]",
                    "files": [file("mandate.docx", &docx("until June"))]}),
            )
            .unwrap();
        let taken = user
            .call(
                "agent.unqueue",
                json!({"agent": agent, "delivery": sent["delivery"], "images": images}),
            )
            .unwrap();
        path_after(
            taken["text"].as_str().unwrap(),
            1,
            "its text was extracted, read it at ",
        )
    };
    let original =
        |text: &PathBuf| PathBuf::from(text.to_str().unwrap().strip_suffix(".txt").unwrap());
    let gone = take_back(false);
    assert!(!gone.exists() && !original(&gone).exists());
    let kept = take_back(true);
    assert!(
        kept.exists() && original(&kept).exists(),
        "for the message sent again"
    );
    std::fs::write(user.path("work/app/release"), "").unwrap();
}
