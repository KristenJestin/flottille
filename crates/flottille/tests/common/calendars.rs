//! A small web server of this machine that publishes calendars, as Google, Outlook or Apple do: what
//! each path answers, and how many times it was read. Every event is invented.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::civil::Date;
use jiff::{ToSpan as _, Zoned};

/// What a path answers.
#[derive(Clone)]
pub enum Says {
    File(String),
    /// A file with its `ETag`, answered `304` to one that has it.
    Tagged(String, &'static str),
    Page(&'static str),
    Status(u16),
    To(String),
    /// As many bytes as it says it holds, less some.
    Broken(String),
    Large(usize),
    Silent,
    Slow,
    /// A file, two seconds later.
    Late(String),
}

pub struct Calendars {
    base: String,
    says: Arc<Mutex<HashMap<String, Says>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Calendars {
    pub fn start() -> Calendars {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let says: Arc<Mutex<HashMap<String, Says>>> = Arc::default();
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let (serving, recording) = (says.clone(), asked.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let (serving, recording) = (serving.clone(), recording.clone());
                std::thread::spawn(move || {
                    let mut chunk = [0u8; 8192];
                    let read = stream.read(&mut chunk).unwrap_or(0);
                    let request = String::from_utf8_lossy(&chunk[..read]).into_owned();
                    let path = request.split_whitespace().nth(1).unwrap_or_default();
                    let says = serving.lock().unwrap().get(path).cloned();
                    recording.lock().unwrap().push(request.clone());
                    answer(&mut stream, &request, says.unwrap_or(Says::Status(404)));
                });
            }
        });
        Calendars { base, says, asked }
    }

    /// The link of the calendar `name`: a secret, as those of real ones are.
    pub fn link(&self, name: &str) -> String {
        format!("{}{}", self.base, path(name))
    }

    pub fn set(&self, name: &str, says: Says) {
        self.says.lock().unwrap().insert(path(name), says);
    }

    pub fn publish(&self, name: &str, events: &[String]) {
        self.set(name, Says::File(calendar(events)));
    }

    /// The requests of the calendar `name`, whole.
    pub fn asked(&self, name: &str) -> Vec<String> {
        let path = format!(" {} ", path(name));
        let asked = self.asked.lock().unwrap();
        asked
            .iter()
            .filter(|a| a.contains(&path))
            .cloned()
            .collect()
    }
}

/// What of a calendar's link is its secret.
pub fn token(name: &str) -> String {
    format!("private-{name}-0123456789abcdef")
}

fn path(name: &str) -> String {
    format!("/calendar/{}/basic.ics", token(name))
}

fn answer(stream: &mut impl Write, request: &str, says: Says) {
    let mut say = |head: &str, body: &[u8], length: usize| {
        let head =
            format!("HTTP/1.1 {head}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(body);
        let _ = stream.flush();
    };
    const OK: &str = "200 OK\r\nContent-Type: text/calendar";
    match says {
        Says::File(file) => say(OK, file.as_bytes(), file.len()),
        Says::Tagged(file, tag) => match request.contains(tag) {
            true => say("304 Not Modified", b"", 0),
            false => say(
                &format!("{OK}\r\nETag: \"{tag}\""),
                file.as_bytes(),
                file.len(),
            ),
        },
        Says::Page(page) => say(
            "200 OK\r\nContent-Type: text/html",
            page.as_bytes(),
            page.len(),
        ),
        Says::Status(status) => say(&format!("{status} Said"), b"", 0),
        Says::To(link) => say(&format!("302 Found\r\nLocation: {link}"), b"", 0),
        Says::Broken(file) => say(OK, &file.as_bytes()[..file.len() / 2], file.len()),
        Says::Large(size) => say(OK, &vec![b' '; size], size),
        Says::Silent => {}
        Says::Late(file) => {
            std::thread::sleep(Duration::from_secs(2));
            say(OK, file.as_bytes(), file.len());
        }
        Says::Slow => std::thread::sleep(Duration::from_secs(20)),
    }
}

pub fn calendar(events: &[String]) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//Test//EN\r\n{}END:VCALENDAR\r\n",
        events.concat()
    )
}

/// The day `days` after today, on the clocks of the tests (`Europe/Paris`).
pub fn day(days: i64) -> Date {
    let now = Zoned::now().in_tz("Europe/Paris").unwrap();
    now.date().checked_add(days.days()).unwrap()
}

/// `Mon 11 Jan`.
pub fn said(day: Date) -> String {
    day.strftime("%a %-d %b").to_string()
}

/// An hour of a meeting, from `hour` on the clocks of Paris, with the lines `more`.
pub fn meeting(uid: &str, title: &str, day: Date, hour: u8, more: &str) -> String {
    let day = day.strftime("%Y%m%d");
    format!(
        "BEGIN:VEVENT\r\nUID:{uid}@example.com\r\nDTSTAMP:20270101T000000Z\r\nSUMMARY:{title}\r\n\
         DTSTART;TZID=Europe/Paris:{day}T{hour:02}0000\r\n\
         DTEND;TZID=Europe/Paris:{day}T{:02}0000\r\n{more}END:VEVENT\r\n",
        hour + 1
    )
}
