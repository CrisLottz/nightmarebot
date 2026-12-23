//! A question to a model server on this PC that can be taken back.
//!
//! `llama-server` works on one answer at a time and stops when whoever asked hangs up; until then
//! the next question waits. `ureq` cannot hang up while it waits, so this small client asks: one
//! JSON `POST` over a connection of its own, which it closes as soon as nobody wants the answer.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// How often it looks at whether the answer is still wanted.
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// The most an answer may weigh: far above any.
const MOST: usize = 32 << 20;

/// Asks `path` of the server at `base_url` (`http://127.0.0.1:<port>`), and reads its JSON answer.
/// Hangs up when `dropped` is set, or after `limit`.
pub fn post(
    base_url: &str,
    path: &str,
    body: &str,
    limit: Duration,
    dropped: &AtomicBool,
) -> Result<Value> {
    let host = base_url.trim_start_matches("http://").trim_end_matches('/');
    let address: SocketAddr = host
        .parse()
        .with_context(|| format!("{base_url} is not an address on this PC"))?;
    let started = Instant::now();
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))?;
    stream.set_write_timeout(Some(Duration::from_secs(20)))?;
    stream.set_read_timeout(Some(LOOK_EVERY))?;
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body.as_bytes())?;
    let mut answer = Vec::new();
    let mut piece = vec![0; 16 << 10];
    loop {
        if let Some((status, body)) = whole(&answer, false)? {
            return read(status, body);
        }
        if dropped.load(Ordering::Relaxed) {
            bail!("the request was cancelled");
        }
        if started.elapsed() > limit {
            bail!("no answer in {} s", limit.as_secs());
        }
        match stream.read(&mut piece) {
            Ok(0) => {
                let Some((status, body)) = whole(&answer, true)? else {
                    bail!("the answer broke off");
                };
                return read(status, body);
            }
            Ok(n) => answer.extend_from_slice(&piece[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.into()),
        }
        if answer.len() > MOST {
            bail!("the answer is too long");
        }
    }
}

/// The status and the body of an answer, once all of it is there: as long as it says, or, when it
/// does not say, up to where the server hung up (`ended`).
fn whole(answer: &[u8], ended: bool) -> Result<Option<(u16, &[u8])>> {
    let Some(at) = answer.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Ok(None);
    };
    let head = String::from_utf8_lossy(&answer[..at]).to_lowercase();
    let body = &answer[at + 4..];
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .context("the answer is not HTTP")?;
    let field = |name: &str| {
        head.lines()
            .find_map(|l| l.strip_prefix(name))
            .map(str::trim)
    };
    if field("transfer-encoding:").is_some_and(|v| v != "identity") {
        bail!("the answer comes in chunks");
    }
    let length = field("content-length:")
        .map(str::parse::<usize>)
        .transpose()
        .context("the answer's length is not a number")?;
    Ok(match length {
        Some(n) if body.len() >= n => Some((status, &body[..n])),
        None if ended => Some((status, body)),
        _ => None,
    })
}

fn read(status: u16, body: &[u8]) -> Result<Value> {
    // What it says is not repeated: it can hold what was asked.
    if status != 200 {
        bail!("http status: {status}");
    }
    serde_json::from_slice(body)
        .ok()
        .context("the answer is not JSON")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn an_answer_is_read_whole() {
        let url = crate::stub::serve(|asked, out| {
            assert!(asked.head.starts_with("post /ask "));
            let answer = format!(
                r#"{{"said":{},"long":"{}"}}"#,
                asked.body,
                "ñ".repeat(50_000)
            );
            crate::stub::json(out, 200, &answer);
        });
        let wanted = AtomicBool::new(false);
        let answer = post(&url, "/ask", "84", Duration::from_secs(20), &wanted).unwrap();
        assert_eq!(answer["said"], 84);
        assert_eq!(answer["long"].as_str().unwrap().chars().count(), 50_000);
        // The server hung up without saying how long the answer was.
        let short = b"HTTP/1.1 200 OK\r\n\r\n{}";
        assert!(whole(short, false).unwrap().is_none());
        assert_eq!(whole(short, true).unwrap(), Some((200, &b"{}"[..])));
    }

    #[test]
    fn a_failure_does_not_repeat_what_was_asked() {
        let url = crate::stub::serve(|asked, out| crate::stub::json(out, 500, &asked.body));
        let wanted = AtomicBool::new(false);
        let failed = post(&url, "/", r#""secret""#, Duration::from_secs(20), &wanted).unwrap_err();
        let failed = format!("{failed:?}");
        assert!(
            failed.contains("500") && !failed.contains("secret"),
            "{failed}"
        );
    }

    #[test]
    fn it_hangs_up_when_nobody_wants_the_answer() {
        let (hung_up, seen) = mpsc::channel();
        let url = crate::stub::serve(move |_, out| {
            // Nothing more comes from who asked: a read ends only when they hang up.
            let _ = out.set_read_timeout(Some(Duration::from_secs(20)));
            let _ = hung_up.send(!matches!(
                out.read(&mut [0; 1]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
            ));
        });
        let dropped = Arc::new(AtomicBool::new(false));
        let user = dropped.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            user.store(true, Ordering::Relaxed);
        });
        assert!(post(&url, "/", "{}", Duration::from_secs(60), &dropped).is_err());
        assert!(seen.recv_timeout(Duration::from_secs(30)).unwrap());
    }
}
