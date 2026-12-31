//! One read of a followed address (`docs/follows.md`, "Read once before it is kept"): the user gave it,
//! so it is read as their browser would, wherever it leads, and nothing said of it names it: neither
//! its host nor where it was sent.

use std::time::Duration;

use reqwest::header::{
    ACCEPT, ETAG, HeaderName, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, LOCATION, USER_AGENT,
};
use reqwest::{StatusCode, Url};

use super::Trouble;

/// The longest answer read. A calendar of ten years of meetings is a few megabytes.
pub(super) const MOST_BYTES: usize = 10 * 1024 * 1024;
/// How long one read lasts at most, its redirections included.
const TOTAL: Duration = Duration::from_secs(30);
const REDIRECTS: usize = 5;

/// What the server says of the version it gave, to ask for what is new since.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Version {
    pub etag: Option<String>,
    pub modified: Option<String>,
}

pub(super) enum Answer {
    /// It is still the version asked about.
    Same,
    New(Vec<u8>, Version),
}

/// The address the user gave, as it is asked for: `webcal` is what a calendar's link says to open
/// the program that follows it.
pub(super) fn address(link: &str) -> Result<Url, Trouble> {
    let link = link.trim();
    let https = ["webcal://", "webcals://"].iter().find_map(|scheme| {
        let start = link.get(..scheme.len())?;
        start
            .eq_ignore_ascii_case(scheme)
            .then(|| format!("https://{}", &link[scheme.len()..]))
    });
    let url = Url::parse(https.as_deref().unwrap_or(link)).map_err(|_| Trouble::NoLink)?;
    match matches!(url.scheme(), "http" | "https") && url.has_host() {
        true => Ok(url),
        false => Err(Trouble::NoLink),
    }
}

/// Reads `link`, for what is new since `version` when one is known.
pub(super) async fn read(link: &str, version: &Version) -> Result<Answer, Trouble> {
    let url = address(link)?;
    let total = crate::test_time::tuned("FLOTTILLE_TEST_FOLLOW_READ_MS", TOTAL);
    tokio::time::timeout(total, asked(url, version))
        .await
        .unwrap_or(Err(Trouble::NoAnswer))
}

async fn asked(mut url: Url, version: &Version) -> Result<Answer, Trouble> {
    for _ in 0..=REDIRECTS {
        let client = crate::extensions::http_client(url.as_str()).map_err(|_| Trouble::NoAnswer)?;
        let mut request = client
            .get(url.clone())
            .header(ACCEPT, "text/calendar, */*;q=0.5")
            .header(USER_AGENT, crate::web::USER_AGENT);
        if let Some(etag) = &version.etag {
            request = request.header(IF_NONE_MATCH, etag);
        }
        if let Some(modified) = &version.modified {
            request = request.header(IF_MODIFIED_SINCE, modified);
        }
        // An error of the client names the address: none is kept nor said.
        let mut response = request.send().await.map_err(|_| Trouble::NoAnswer)?;
        let said = |name: HeaderName| {
            let value = response.headers().get(name)?;
            value.to_str().ok().map(str::to_owned)
        };
        let status = response.status();
        if status == StatusCode::NOT_MODIFIED {
            return Ok(Answer::Same);
        }
        if status.is_redirection() {
            let to = said(LOCATION).ok_or(Trouble::NoAnswer)?;
            let next = url.join(&to).map_err(|_| Trouble::NoAnswer)?;
            // The address opens what it leads to: never in clear once it was not.
            let clear = url.scheme() == "https" && next.scheme() != "https";
            if clear || !matches!(next.scheme(), "http" | "https") {
                return Err(Trouble::NoAnswer);
            }
            url = next;
            continue;
        }
        match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(Trouble::SignIn),
            StatusCode::NOT_FOUND | StatusCode::GONE => return Err(Trouble::NotThere),
            status if !status.is_success() => return Err(Trouble::NoAnswer),
            _ => {}
        }
        let given = Version {
            etag: said(ETAG),
            modified: said(LAST_MODIFIED),
        };
        let long = |length: u64| length > MOST_BYTES as u64;
        if response.content_length().is_some_and(long) {
            return Err(Trouble::TooLarge);
        }
        let mut bytes = Vec::new();
        // One that breaks off is not read at all: what it lacks would be taken for gone.
        while let Some(chunk) = response.chunk().await.map_err(|_| Trouble::Cut)? {
            if bytes.len() + chunk.len() > MOST_BYTES {
                return Err(Trouble::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        return Ok(Answer::New(bytes, given));
    }
    Err(Trouble::NoAnswer)
}

/// What an answer that is of no kind known is, for what the user is told to do: a page that asks to
/// sign in, any other page of the web, or something nobody reads yet.
pub(super) fn unread(bytes: &[u8]) -> Trouble {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(256 * 1024)]).to_ascii_lowercase();
    let start = start.trim_start_matches('\u{feff}').trim_start();
    let page = start.starts_with("<!doctype html") || start.starts_with("<html");
    if !page && !start.contains("<html") {
        return Trouble::NotRead;
    }
    let asks = ["type=\"password\"", "type='password'", "type=password"];
    match asks.iter().any(|field| start.contains(field))
        || ["sign in", "log in", "signin"].iter().any(|words| {
            let title = start.split("<title").nth(1).unwrap_or_default();
            title
                .split("</title")
                .next()
                .unwrap_or_default()
                .contains(words)
        }) {
        true => Trouble::SignIn,
        false => Trouble::WebPage,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_one_of_the_web_or_of_a_calendar_program() {
        for (link, read) in [
            (
                " https://a.example/x.ics?k=1 ",
                "https://a.example/x.ics?k=1",
            ),
            ("webcal://a.example/x.ics", "https://a.example/x.ics"),
            ("WEBCALS://a.example/x.ics", "https://a.example/x.ics"),
            ("http://192.0.2.7:8080/x", "http://192.0.2.7:8080/x"),
        ] {
            assert_eq!(address(link).unwrap().as_str(), read);
        }
        for link in [
            "",
            "calendar",
            "file:///etc/hosts",
            "https://",
            "a.example/x.ics",
        ] {
            assert_eq!(address(link).unwrap_err(), Trouble::NoLink, "{link}");
        }
    }

    #[test]
    fn a_page_is_said_to_be_one_and_to_ask_to_sign_in() {
        for (page, trouble) in [
            ("<!DOCTYPE html><title>News</title>", Trouble::WebPage),
            ("<html><title>Sign in to Example</title>", Trouble::SignIn),
            ("\n<html><input type=\"password\">", Trouble::SignIn),
            ("{\"a\": 1}", Trouble::NotRead),
            ("", Trouble::NotRead),
        ] {
            assert_eq!(unread(page.as_bytes()), trouble, "{page}");
        }
    }
}
