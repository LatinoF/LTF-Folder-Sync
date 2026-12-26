//! What the places on the web have in common.

use super::{Control, Error, Kind, Metered, Result};
use reqwest::blocking::{Body, Client, RequestBuilder, Response};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// For everything but the content of files.
pub const SHORT: Duration = Duration::from_secs(90);
const ATTEMPTS: u32 = 5;

pub fn client(any_certificate: bool) -> Result<Client> {
    Client::builder()
        .user_agent(concat!("LTF Folder Sync/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .timeout(None)
        // Many servers limit the speed of each connection, and with HTTP/2 all
        // requests would share one.
        .http1_only()
        .pool_idle_timeout(Duration::from_secs(60))
        .danger_accept_invalid_certs(any_certificate)
        .build()
        .map_err(|error| Error::fatal(error.to_string()))
}

/// Long enough for slow lines, but not forever.
pub fn time_for(size: u64) -> Duration {
    Duration::from_secs(300 + size / 20_000)
}

/// For a part that a program waits for: a dead line has to be noticed sooner.
pub fn time_to_read(length: u64) -> Duration {
    Duration::from_secs(20 + length / 30_000)
}

/// The reason without the address, which can have private parts.
fn reason(error: reqwest::Error) -> String {
    let error = error.without_url();
    let mut text = error.to_string();
    let mut source = std::error::Error::source(&error);
    while let Some(inner) = source {
        text = inner.to_string();
        source = inner.source();
    }
    text
}

/// Sends a request, again after a while when the server is busy or does not
/// answer. `make` builds it anew each time. The answer can still be an error.
pub fn send(
    control: &Control,
    mut make: impl FnMut() -> Result<RequestBuilder>,
) -> Result<Response> {
    let mut attempt = 0;
    loop {
        control.check()?;
        attempt += 1;
        let wait = match make()?.send() {
            Ok(answer) => {
                let status = answer.status().as_u16();
                if !matches!(status, 429 | 502 | 503 | 504 | 509) || attempt == ATTEMPTS {
                    return Ok(answer);
                }
                answer
                    .headers()
                    .get("Retry-After")
                    .and_then(|value| value.to_str().ok()?.parse::<u64>().ok())
                    .map(|seconds| seconds.clamp(1, 300))
            }
            Err(error) => {
                control.check()?;
                if attempt == ATTEMPTS {
                    return Err(Error::fatal(format!(
                        "The server cannot be reached: {}",
                        reason(error)
                    )));
                }
                None
            }
        };
        control.sleep(Duration::from_secs(wait.unwrap_or(1 << (attempt - 1))))?;
    }
}

/// Turns the status of an answer into an error, if it is one.
pub fn check(answer: Response) -> Result<Response> {
    let status = answer.status();
    if status.is_success() || status.is_redirection() {
        return Ok(answer);
    }
    Err(match status.as_u16() {
        401 => Error::fatal("The server did not accept the sign-in"),
        403 => Error::other("No permission"),
        404 => Error::new(Kind::Missing, "Not found"),
        412 => Error::changed(),
        413 => Error::other("Too large for the server"),
        423 => Error::other("Locked by another program"),
        507 => Error::fatal("The account is full"),
        code => Error::other(format!("The server answered with error {code}")),
    })
}

/// Writes the content of an answer to a file.
pub fn save(mut answer: Response, to: &Path, control: &Arc<Control>) -> Result<()> {
    let expected = answer.content_length();
    let mut file = Metered::new(std::fs::File::create(to)?, control);
    let copied = std::io::copy(&mut answer, &mut file);
    control.check()?;
    let copied = copied.map_err(|error| match error.raw_os_error() {
        Some(_) => Error::from(error),
        None => Error::other("The download was interrupted"),
    })?;
    if expected.is_some_and(|expected| expected != copied) {
        return Err(Error::other("The download was interrupted"));
    }
    file.flush()?;
    file.keep();
    Ok(())
}

/// The part of a file that was asked for with `Range`.
pub fn part_of(answer: Response, start: u64, length: u64) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(length as usize);
    stream_of(answer, start, length, &mut |piece| {
        data.extend_from_slice(piece);
        true
    })?;
    Ok(data)
}

/// The same, piece by piece as it arrives, until `take` wants no more.
pub fn stream_of(
    answer: Response,
    start: u64,
    length: u64,
    take: &mut dyn FnMut(&[u8]) -> bool,
) -> Result<()> {
    use std::io::Read;
    if answer.status().as_u16() == 416 {
        return Err(Error::changed());
    }
    let mut answer = check(answer)?;
    let interrupted = |_| Error::other("The download was interrupted");
    // Some servers always send the whole file.
    if answer.status().as_u16() != 206 && start > 0 {
        std::io::copy(&mut answer.by_ref().take(start), &mut std::io::sink())
            .map_err(interrupted)?;
    }
    let mut answer = answer.take(length);
    let mut piece = vec![0; 64 * 1024];
    loop {
        match answer.read(&mut piece).map_err(interrupted)? {
            0 => return Ok(()),
            size if !take(&piece[..size]) => return Ok(()),
            _ => {}
        }
    }
}

pub fn range(start: u64, length: u64) -> String {
    format!("bytes={start}-{}", start + length.max(1) - 1)
}

/// Part of a file as the content of a request.
pub fn part(file: &Path, start: u64, length: u64, control: &Arc<Control>) -> Result<Body> {
    use std::io::{Read, Seek};
    let mut file = std::fs::File::open(file)?;
    file.seek(std::io::SeekFrom::Start(start))?;
    Ok(Body::sized(
        Metered::new(file.take(length), control),
        length,
    ))
}

/// Encodes one name for use in an address.
pub fn encode(name: &str) -> String {
    let mut text = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            text.push(byte as char);
        } else {
            text.push_str(&format!("%{byte:02X}"));
        }
    }
    text
}

pub fn encode_path(path: &str) -> String {
    path.split('/')
        .filter(|part| !part.is_empty())
        .map(encode)
        .collect::<Vec<_>>()
        .join("/")
}

pub fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| {
                bytes
                    .get(at + 1..at + 3)
                    .and_then(|code| u8::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok())
            })
            .flatten();
        match code {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
