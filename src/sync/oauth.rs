//! Signing in with the browser, which comes back to an address on this PC.

use super::{Control, Error, Result, http, unique};
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

/// What the browser is sent to the service with.
pub struct Request<'a> {
    pub redirect: &'a str,
    pub state: &'a str,
    /// Goes with `code_challenge_method=S256`.
    pub challenge: &'a str,
}

/// What it brings back, and what the service wants to see with it.
pub struct Granted {
    pub code: String,
    pub redirect: String,
    pub verifier: String,
}

/// Opens the page that `page` makes and waits until the user is done there.
/// `refusal` puts the error of the service into words.
pub fn ask(
    control: &Control,
    open: impl Fn(&str),
    page: impl Fn(&Request) -> String,
    refusal: fn(&Value) -> Error,
) -> Result<Granted> {
    use ring::digest::{SHA256, digest};
    let failed = |_| Error::other("The browser could not be waited for");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(failed)?;
    listener.set_nonblocking(true).map_err(failed)?;
    let port = listener.local_addr().map_err(failed)?.port();
    let redirect = format!("http://localhost:{port}");
    let state = unique();
    let verifier: String = (0..4).map(|_| unique()).collect();
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()));
    open(&page(&Request {
        redirect: &redirect,
        state: &state,
        challenge: &challenge,
    }));
    let end = Instant::now() + Duration::from_secs(15 * 60);
    loop {
        if Instant::now() > end {
            return Err(Error::other("Nobody signed in within 15 minutes"));
        }
        let Ok((stream, _)) = listener.accept() else {
            control.sleep(Duration::from_millis(200))?;
            continue;
        };
        if let Some(answer) = answer_browser(stream, &state, refusal) {
            return Ok(Granted {
                code: answer?,
                redirect,
                verifier,
            });
        }
    }
}

/// An address with what is asked.
pub fn address(start: &str, query: &[(&str, &str)]) -> String {
    let query: Vec<String> = query
        .iter()
        .map(|(name, value)| format!("{name}={}", http::encode(value)))
        .collect();
    format!("{start}?{}", query.join("&"))
}
/// Reads what the browser brings back. `None` for something else, such as
/// its question for an icon.
fn answer_browser(
    stream: std::net::TcpStream,
    state: &str,
    refusal: fn(&Value) -> Error,
) -> Option<Result<String>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut line = String::new();
    std::io::BufReader::new(std::io::Read::take(&stream, 16_384))
        .read_line(&mut line)
        .ok()?;
    let query = line
        .split_whitespace()
        .nth(1)?
        .split_once('?')
        .map_or("", |(_, query)| query)
        .to_owned();
    let value = |wanted: &str| {
        query.split('&').find_map(|part| {
            let (name, value) = part.split_once('=')?;
            (name == wanted).then(|| http::decode(&value.replace('+', " ")))
        })
    };
    let ours = value("state").as_deref() == Some(state);
    let result = match (value("code"), value("error")) {
        (Some(code), _) if ours => Some(Ok(code)),
        (_, Some(error)) if ours => Some(Err(refusal(
            &json!({"error": error, "error_description": value("error_description")}),
        ))),
        _ => None,
    };
    let text = match &result {
        Some(Ok(_)) => "You are signed in. You can close this page.",
        Some(Err(_)) => "The sign-in did not work. LTF Folder Sync shows why.",
        None => "",
    };
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>LTF Folder Sync</title><body style=\"font-family:Segoe UI,sans-serif;text-align:center;margin-top:20vh\">{text}"
    );
    let head = if result.is_some() {
        "200 OK"
    } else {
        "404 Not Found"
    };
    let _ = write!(
        &stream,
        "HTTP/1.1 {head}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    result
}
