//! The fake development server does what its options say. Its being tested here is also what makes
//! `cargo test` build its binary, which the tests of the tasks that say when they are ready run.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};

fn server() -> Command {
    Command::new(env!("CARGO_BIN_EXE_flottille-fake-server"))
}

#[test]
fn it_prints_its_lines_then_exits_with_its_code() {
    let output = server()
        .args(["--print", "booting", "--exit", "3"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(3));
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "booting\n");
}

/// Starts the server listening with `args`, sends it one request per expected status line, and
/// checks each answer starts with it.
fn answers(args: &[&str], expected: &[&str]) {
    // Port 0: the server takes a free port itself and says which, so that no other test can take
    // it between a check and the server's bind.
    let mut child = server()
        .args(args)
        .args(["--listen", "0"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut announced = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut announced)
        .unwrap();
    let port: u16 = announced
        .trim_end()
        .strip_prefix("listening on http://127.0.0.1:")
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("no port announced: {announced:?}"));
    assert_ne!(port, 0);

    let responses: Vec<String> = expected
        .iter()
        .map(|_| {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            response
        })
        .collect();
    child.kill().unwrap();
    child.wait().unwrap();

    for (response, status) in responses.iter().zip(expected) {
        assert!(response.starts_with(status), "{status}: {response}");
    }
}

#[test]
fn it_answers_every_request_on_the_port_it_takes() {
    answers(&[], &["HTTP/1.1 204 ", "HTTP/1.1 204 "]);
}

#[test]
fn it_answers_the_statuses_its_status_file_says() {
    let file = std::env::temp_dir().join(format!("flottille-fake-server-{}", std::process::id()));
    std::fs::write(&file, "502\n204\n").unwrap();

    // One 502, then the last line stays: 204 for every request after it.
    answers(
        &["--status-file", file.to_str().unwrap()],
        &["HTTP/1.1 502 ", "HTTP/1.1 204 ", "HTTP/1.1 204 "],
    );
    std::fs::remove_file(&file).unwrap();
}
