//! The broker's login in the user's own browser, and catching its redirect on this
//! computer. The app never sees the broker password or second factor: the user types
//! them on the broker's page, which then redirects to a local address with a one-time
//! request token.

use crate::{Result, err};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

/// Open a URL in the default browser.
pub fn open_browser(url: &str) -> Result<()> {
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(url).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(url).spawn();
    r.map(|_| ())
        .map_err(|e| crate::Error(format!("could not open the browser: {e}")))
}

/// A random token for the login's `state`, so a stale or forged redirect is ignored.
pub fn random_state() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for _ in 0..2 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// What the redirect carried.
#[derive(Debug, PartialEq)]
pub struct Redirect {
    pub query: Vec<(String, String)>,
}

impl Redirect {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    }
}

/// Wait for one request to `redirect_url` (an `http://127.0.0.1:PORT/path` or
/// `http://localhost:PORT/path` address) whose query has `state` equal to `state`
/// (or none: Kite echoes it only when asked to). `accept` decides whether the redirect
/// is the one awaited; others are answered and ignored.
pub fn wait_for_redirect(
    redirect_url: &str,
    timeout: Duration,
    cancelled: &dyn Fn() -> bool,
    accept: &dyn Fn(&Redirect) -> bool,
) -> Result<Redirect> {
    let u = url::Url::parse(redirect_url)
        .map_err(|e| crate::Error(format!("bad redirect URL {redirect_url}: {e}")))?;
    let host = u.host_str().unwrap_or("");
    if u.scheme() != "http" || !matches!(host, "127.0.0.1" | "localhost") {
        return err(format!(
            "the redirect URL must be http://127.0.0.1:PORT/... on this computer (it is {redirect_url})"
        ));
    }
    let port = u.port().unwrap_or(80);
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| {
        crate::Error(format!(
            "cannot listen on 127.0.0.1:{port} for the login redirect ({e}); is another login running?"
        ))
    })?;
    listener.set_nonblocking(true)?;
    let start = Instant::now();
    loop {
        if cancelled() {
            return err("login cancelled");
        }
        if start.elapsed() > timeout {
            return err("timed out waiting for the broker's login redirect");
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(r) = handle(stream, u.path(), accept)? {
                    return Ok(r);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

fn handle(
    mut stream: TcpStream,
    path: &str,
    accept: &dyn Fn(&Redirect) -> bool,
) -> Result<Option<Redirect>> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line)?;
    // "GET /kite/callback?request_token=...&status=success HTTP/1.1"
    let target = line.split_whitespace().nth(1).unwrap_or("");
    let Ok(u) = url::Url::parse(&format!("http://127.0.0.1{target}")) else {
        respond(&mut stream, "400 Bad Request", "Bad request.");
        return Ok(None);
    };
    if u.path() != path {
        respond(
            &mut stream,
            "404 Not Found",
            "Waiting for the login redirect.",
        );
        return Ok(None);
    }
    let r = Redirect {
        query: u.query_pairs().map(|(k, v)| (k.into(), v.into())).collect(),
    };
    if accept(&r) {
        respond(
            &mut stream,
            "200 OK",
            "Logged in. You can close this tab and go back to SpeedyCharts.",
        );
        Ok(Some(r))
    } else {
        respond(
            &mut stream,
            "400 Bad Request",
            "This login link is old or did not succeed. Start the login again from SpeedyCharts.",
        );
        Ok(None)
    }
}

fn respond(stream: &mut TcpStream, status: &str, text: &str) {
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>SpeedyCharts</title>\
         <body style=\"font:16px system-ui;margin:3em\">{text}</body>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_the_matching_redirect() {
        // Port 0 isn't usable in a redirect URL, so find a free one.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let url = format!("http://127.0.0.1:{port}/cb");
        let client = std::thread::spawn(move || {
            let get = |p: &str| {
                for _ in 0..50 {
                    if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
                        write!(s, "GET {p} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                        let mut out = String::new();
                        let _ = std::io::Read::read_to_string(&mut s, &mut out);
                        return out;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                panic!("no listener");
            };
            let a = get("/favicon.ico");
            let b = get("/cb?status=success&request_token=old&state=wrong");
            let c = get("/cb?status=success&request_token=tok&state=s1");
            (a, b, c)
        });
        let r = wait_for_redirect(&url, Duration::from_secs(10), &|| false, &|r| {
            r.get("state") == Some("s1") && r.get("status") == Some("success")
        })
        .unwrap();
        assert_eq!(r.get("request_token"), Some("tok"));
        let (a, b, c) = client.join().unwrap();
        assert!(a.starts_with("HTTP/1.1 404"));
        assert!(b.starts_with("HTTP/1.1 400"));
        assert!(c.starts_with("HTTP/1.1 200"));
    }

    #[test]
    fn only_local_redirects() {
        let e = wait_for_redirect(
            "https://example.com/cb",
            Duration::from_secs(1),
            &|| false,
            &|_| true,
        );
        assert!(e.is_err());
    }
}
