//! The files attached to a message (#2132), seen by the agent: written in its folder, their text
//! extracted when Flottille can, a PDF given as a document to an agent that says it takes one,
//! the limits, and `agent.file` that gives one back. Against the fake agent and the fake Claude,
//! with throwaway repositories and temporary XDG folders. No real agent ever runs here.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::files::{docx, docx_bomb, letter_with_annexes, locked_pdf, pdf, scan};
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

/// The turn under way ended: what it held is taken.
fn taken(user: &User, agent: &str) {
    eventually("the turn ends", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "idle"
    });
}

/// The documents among the blocks of a prompt.
fn documents(blocks: &[Value]) -> Vec<Vec<u8>> {
    blocks
        .iter()
        .filter(|block| block["type"] == "resource")
        .map(|block| decoded(&block["resource"]["blob"]))
        .collect()
}

/// A user whose agent says it takes a PDF, as Flottille's Claude bridge does, and that agent.
fn takes_pdf() -> (User, String) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"pdf": true}));
    project(&user);
    let agent = idle_agent(&user);
    (user, agent)
}

#[test]
fn a_pdf_with_text_is_its_text_and_never_a_document() {
    let (user, agent) = takes_pdf();
    let blocks = send(
        &user,
        &agent,
        "sum up [File 1: terms.pdf] please",
        json!([file("terms.pdf", &pdf("Terms of sale"))]),
    );
    assert!(documents(&blocks).is_empty(), "{blocks:?}");
    let text = text_of(&blocks);
    assert!(
        text.contains(" bytes · 1 page · its text was extracted"),
        "{text}"
    );
    let text = path_after(&text, 1, "its text was extracted, read it at ");
    assert!(
        std::fs::read_to_string(text)
            .unwrap()
            .contains("Terms of sale")
    );
}

#[test]
fn a_scan_is_shown_to_an_agent_that_takes_a_pdf() {
    let (user, agent) = takes_pdf();
    let bytes = scan(3);
    let blocks = send(
        &user,
        &agent,
        "sum up [File 1: signed.pdf] please",
        json!([file("signed.pdf", &bytes)]),
    );
    let kinds: Vec<&str> = blocks.iter().map(|b| b["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["text", "resource", "text"], "{blocks:?}");
    let before = blocks[0]["text"].as_str().unwrap();
    assert!(
        before.contains(
            " bytes · 3 pages · no text could be extracted from it (a scan, its pages follow), \
             the file is at "
        ) && before.ends_with(']'),
        "{before}"
    );
    assert_eq!(blocks[1]["resource"]["mimeType"], "application/pdf");
    assert_eq!(documents(&blocks), [bytes]);
    assert_eq!(blocks[2]["text"], " please");

    // What cannot be read as a PDF is no scan: the provider would refuse the conversation.
    let blocks = send(
        &user,
        &agent,
        "and [File 1: broken.pdf]",
        json!([file("broken.pdf", b"%PDF-1.4\nnot one")]),
    );
    assert!(documents(&blocks).is_empty(), "{blocks:?}");

    // An agent that says nothing of a PDF, be it that it embeds resources, is told so.
    let user = User::with_fake_agent();
    project(&user);
    let agent = idle_agent(&user);
    let blocks = send(&user, &agent, "", json!([file("signed.pdf", &scan(1))]));
    assert!(documents(&blocks).is_empty(), "{blocks:?}");
    let text = text_of(&blocks);
    assert!(
        text.contains("(a scan, not shown: this agent takes no PDF)"),
        "{text}"
    );
}

#[test]
fn a_second_scan_over_the_session_s_budget_is_a_file_and_its_marker_says_why() {
    let (user, agent) = takes_pdf();
    let first = scan(15);
    let blocks = send(&user, &agent, "", json!([file("first.pdf", &first)]));
    assert_eq!(documents(&blocks), [first]);
    taken(&user, &agent);

    let blocks = send(&user, &agent, "", json!([file("second.pdf", &scan(6))]));
    assert!(documents(&blocks).is_empty(), "{blocks:?}");
    let text = text_of(&blocks);
    assert!(
        text.contains(
            "(a scan, not shown: a conversation is shown 20 pages and 5 MiB of scans at most, and \
             this one was shown 15 pages, "
        ),
        "{text}"
    );
    taken(&user, &agent);
    // What still fits is shown, and one marker's change leaves the other in its place.
    let small = scan(5);
    let blocks = send(
        &user,
        &agent,
        "[File 1: big.pdf] then [File 2: small.pdf] end",
        json!([file("big.pdf", &scan(7)), file("small.pdf", &small)]),
    );
    assert_eq!(documents(&blocks), [small]);
    assert_eq!(blocks.last().unwrap()["text"], " end", "{blocks:?}");
}

/// A turn that fails gives its message back: the scan it showed goes with the message again, and
/// counts once.
#[test]
fn a_scan_whose_turn_failed_is_shown_when_the_message_goes_again() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"pdf": true, "turns": [
        {"when": "sum up", "error": "Not logged in · Please run /login", "times": 1}
    ]}));
    project(&user);
    let agent = idle_agent(&user);
    // Most of the budget: counted at the failed turn too, it would not fit again.
    let bytes = scan(15);
    let blocks = send(
        &user,
        &agent,
        "sum up [File 1: signed.pdf]",
        json!([file("signed.pdf", &bytes)]),
    );
    assert_eq!(documents(&blocks), std::slice::from_ref(&bytes));
    eventually("the turn fails", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["name"] == "agent.turn_ended" && e["data"]["stop_reason"] == "failed")
    });

    let blocks = send(&user, &agent, "signed in, go on", json!([]));
    assert_eq!(documents(&blocks), [bytes], "it goes with its message");
    let text = text_of(&blocks);
    assert!(text.contains("(a scan, its pages follow)"), "{text}");
    // Taken this time: it counts, once.
    taken(&user, &agent);
    let five = scan(5);
    let blocks = send(&user, &agent, "", json!([file("five.pdf", &five)]));
    assert_eq!(documents(&blocks), [five]);
    taken(&user, &agent);
    let blocks = send(&user, &agent, "", json!([file("one.pdf", &scan(1))]));
    assert!(documents(&blocks).is_empty(), "the twenty pages are used");
}

#[test]
fn a_letter_with_scanned_annexes_says_which_pages_have_no_text() {
    let (user, agent) = takes_pdf();
    let blocks = send(
        &user,
        &agent,
        "",
        json!([file("letter.pdf", &letter_with_annexes("Dear tenant", 3))]),
    );
    assert!(documents(&blocks).is_empty(), "it has a text");
    let text = text_of(&blocks);
    assert!(
        text.contains(" bytes · 3 of 5 pages have no text · its text was extracted"),
        "{text}"
    );
    let read = std::fs::read_to_string(path_after(&text, 1, "its text was extracted, read it at "))
        .unwrap();
    assert_eq!(
        read,
        "Dear tenant\n\n[page 2 has no text]\n\n[page 3 has no text]\n\n\
         [page 4 has no text]\n\nSigned in June"
    );
}

#[test]
fn the_claude_bridge_hands_a_scan_to_claude_as_a_document() {
    let user = User::with_fake_claude();
    project(&user);
    let agent = idle_agent(&user);
    let bytes = scan(2);
    user.call(
        "agent.send",
        json!({"agent": agent, "message": "sum up [File 1: signed.pdf]",
            "files": [file("signed.pdf", &bytes)]}),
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
    assert_eq!(content[1]["title"], "File 1: signed.pdf");
    assert_eq!(content[1]["source"]["media_type"], "application/pdf");
    assert_eq!(decoded(&content[1]["source"]["data"]), bytes);
}

/// The processes the user's daemon started to read a file, still there.
fn readers(user: &User) -> usize {
    let daemon = user.call("daemon.status", json!({})).unwrap()["pid"]
        .as_u64()
        .expect("the daemon says its pid");
    std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|entry| {
            let process = entry.ok()?.path();
            let stat = std::fs::read_to_string(process.join("stat")).ok()?;
            let parent: u64 = stat.rsplit(") ").next()?.split(' ').nth(1)?.parse().ok()?;
            let line = std::fs::read(process.join("cmdline")).ok()?;
            (parent == daemon && String::from_utf8_lossy(&line).contains("read-page")).then_some(())
        })
        .count()
}

#[test]
fn a_document_that_inflates_without_end_is_a_file_with_no_text() {
    let user = User::with_fake_agent();
    project(&user);
    let agent = idle_agent(&user);
    let bomb = docx_bomb(80);
    assert!(bomb.len() < 1024 * 1024, "{} bytes", bomb.len());
    let blocks = send(
        &user,
        &agent,
        "[File 1: bomb.docx] [File 2: mandate.docx]",
        json!([
            file("bomb.docx", &bomb),
            file("mandate.docx", &docx("until June"))
        ]),
    );
    let text = text_of(&blocks);
    path_after(
        &text,
        1,
        "no text could be extracted from it, the file is at ",
    );
    // The next file is read all the same.
    path_after(&text, 2, "its text was extracted, read it at ");
    assert_eq!(readers(&user), 0);
}

#[cfg(debug_assertions)]
#[test]
fn a_parser_that_hangs_is_killed_and_the_message_goes() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_READER_MS", "2000");
    project(&user);
    let agent = idle_agent(&user);
    let begun = Instant::now();
    // What a debug build's reader takes for a file its parser never ends on.
    let blocks = send(
        &user,
        &agent,
        "",
        json!([file("odd.docx", b"\0a parser that hangs")]),
    );
    assert!(begun.elapsed() < Duration::from_secs(15), "{begun:?}");
    path_after(
        &text_of(&blocks),
        1,
        "no text could be extracted from it, the file is at ",
    );
    assert_eq!(readers(&user), 0, "nothing of it is left");
}

#[test]
fn a_text_that_is_not_utf_8_is_decoded_then_masked() {
    let user = User::with_fake_agent();
    project(&user);
    let agent = idle_agent(&user);
    // An invented value, shaped as a token.
    let token = format!("ghp_{}", "InventedValue1".repeat(3));
    let wide: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain(
            format!("propriété;{token}\n")
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        )
        .collect();
    let mut narrow = b"propri\xe9t\xe9;40 \x80;".to_vec();
    narrow.extend(token.as_bytes());

    let blocks = send(
        &user,
        &agent,
        "[File 1: wide.csv] [File 2: narrow.csv]",
        json!([file("wide.csv", &wide), file("narrow.csv", &narrow)]),
    );
    let text = text_of(&blocks);
    let read = |n| std::fs::read_to_string(path_after(&text, n, "read it at ")).unwrap();
    assert!(read(1).starts_with("propriété;[masked]"), "{}", read(1));
    assert_eq!(read(2), "propriété;40 €;[masked]");
}

#[test]
fn a_secret_in_an_extracted_text_is_masked() {
    let user = User::with_fake_agent();
    project(&user);
    let agent = idle_agent(&user);
    let token = format!("ghp_{}", "InventedValue1".repeat(3));
    let blocks = send(
        &user,
        &agent,
        "",
        json!([file(
            "keys.docx",
            &docx(&format!("the key is {token} for now"))
        )]),
    );
    let text = path_after(&text_of(&blocks), 1, "its text was extracted, read it at ");
    let text = std::fs::read_to_string(text).unwrap();
    assert!(!text.contains("InventedValue1"), "{text}");
    assert!(text.contains("the key is [masked]"), "{text}");
}

#[test]
fn a_file_behind_a_password_says_so() {
    let (user, agent) = takes_pdf();
    // Office wraps such a document in the container of its older formats.
    let mut word = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    word.resize(2048, 0);
    let blocks = send(
        &user,
        &agent,
        "[File 1: pay.docx] [File 2: pay.pdf]",
        json!([file("pay.docx", &word), file("pay.pdf", &locked_pdf())]),
    );
    assert!(documents(&blocks).is_empty(), "no provider opens it");
    let text = text_of(&blocks);
    for n in [1, 2] {
        path_after(
            &text,
            n,
            "no text could be extracted from it (it is behind a password), the file is at ",
        );
    }
}

#[test]
fn two_files_of_one_name_stay_two_files() {
    let user = User::with_fake_agent();
    project(&user);
    let agent = idle_agent(&user);
    let blocks = send(
        &user,
        &agent,
        "[File 1: notes.txt] and [File 2: notes.txt]",
        json!([file("notes.txt", b"one"), file("notes.txt", b"two")]),
    );
    let text = text_of(&blocks);
    let read = |n| std::fs::read_to_string(path_after(&text, n, "read it at ")).unwrap();
    assert_eq!((read(1), read(2)), ("one".to_owned(), "two".to_owned()));
}

/// #2122 puts a quote's passage where its marker stands: a marker the passage holds is the
/// passage's words, never the place of this message's file.
#[test]
fn a_file_s_marker_inside_a_quoted_passage_takes_no_file() {
    let user = User::with_fake_agent();
    project(&user);
    let agent = idle_agent(&user);
    user.call(
        "agent.send",
        json!({"agent": agent, "message": "[Quote 1] so read [File 1: new.csv]",
            "quotes": [{"text": "you sent [File 1: old.csv]"}],
            "files": [file("new.csv", b"alder,40\n")]}),
    )
    .unwrap();
    eventually("the agent got the message", || {
        user.received_requests("session/prompt").len() == 2
    });
    let text = text_of(
        user.received_requests("session/prompt")[1]["params"]["prompt"]
            .as_array()
            .unwrap(),
    );
    assert!(text.contains("> you sent [File 1: old.csv]\n"), "{text}");
    assert!(
        text.contains("so read [File 1: new.csv · 9 bytes · read it at "),
        "{text}"
    );
}

#[test]
fn a_bot_is_given_a_file_as_a_session_is() {
    let user = User::with_fake_agent();
    project(&user);
    let bot = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": ""}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    user.call(
        "bot.send",
        json!({"bot": bot, "message": "read [File 1: shares.csv]",
            "files": [file("shares.csv", b"alder,40\n")]}),
    )
    .unwrap();
    let said = || {
        user.received_requests("session/prompt")
            .iter()
            .map(|prompt| text_of(prompt["params"]["prompt"].as_array().unwrap()))
            .find(|text| text.contains("shares.csv"))
    };
    eventually("the bot got the message", || said().is_some());
    let path = path_after(&said().unwrap(), 1, "read it at ");
    assert!(path.to_str().unwrap().contains(&bot), "{path:?}");
    assert_eq!(std::fs::read(path).unwrap(), b"alder,40\n");
}

#[test]
fn a_name_is_said_with_no_character_that_hides_or_turns_it() {
    let user = User::with_fake_agent();
    project(&user);
    let agent = idle_agent(&user);
    let blocks = send(
        &user,
        &agent,
        "",
        json!([file("report\u{202E}fdp.txt", b"x")]),
    );
    let text = text_of(&blocks);
    assert!(text.contains("[File 1: reportfdp.txt · "), "{text}");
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
    // Left out of it, it is deleted; one a message still names is not.
    let forget = |text: &PathBuf| {
        let name = original(text);
        let name = name.file_name().unwrap().to_str().unwrap();
        user.call("agent.forget_file", json!({"agent": agent, "name": name}))
    };
    forget(&kept).unwrap();
    assert!(!kept.exists() && !original(&kept).exists());
    let sent = user
        .call(
            "agent.send",
            json!({"agent": agent, "message": "", "files": [file("a.csv", b"x")]}),
        )
        .unwrap();
    let tree = user.call("agent.tree", json!({"agent": agent})).unwrap();
    let waiting = tree["agents"][0]["queued"]
        .as_array()
        .unwrap()
        .iter()
        .find(|queued| queued["delivery"] == sent["delivery"])
        .unwrap()["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let named = path_after(&waiting, 1, "read it at ");
    let name = named.file_name().unwrap().to_str().unwrap();
    let (code, _) = user
        .call("agent.forget_file", json!({"agent": agent, "name": name}))
        .unwrap_err();
    assert_eq!(code, "refused");
    assert!(named.exists());
    std::fs::write(user.path("work/app/release"), "").unwrap();
}
