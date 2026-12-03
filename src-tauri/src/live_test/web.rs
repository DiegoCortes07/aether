//! Local HTTP evidence and explicit operator browser dispatch for the test spectator.

use std::io::{self, Read};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

const PREFIX: &str = "http://127.0.0.1:";
const MAX_URL_BYTES: usize = 2048;
const MAX_EXPECTED_BYTES: usize = 8192;
const MAX_BODY_BYTES: usize = 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(2);
const INVALID_URL: &str = "Use http://127.0.0.1:<port> and an optional plain path, without credentials, query, or fragment.";

fn approved_port(url: &str) -> Result<u16, String> {
    let invalid = || INVALID_URL.to_owned();
    if url.len() > MAX_URL_BYTES {
        return Err(invalid());
    }
    let authority_and_path = url.strip_prefix(PREFIX).ok_or_else(invalid)?;
    let (port, path) = authority_and_path
        .split_once('/')
        .map_or((authority_and_path, ""), |(port, path)| (port, path));
    let port = if !port.starts_with('0') && port.bytes().all(|byte| byte.is_ascii_digit()) {
        port.parse::<u16>().ok().filter(|&port| port != 0)
    } else {
        None
    }
    .ok_or_else(invalid)?;

    // Reject encodings and path spellings normalized differently by URL parsers.
    if path.starts_with('/')
        || !path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte))
        || path.split('/').any(|segment| matches!(segment, "." | ".."))
    {
        return Err(invalid());
    }
    Ok(port)
}

pub(crate) fn validate_url(url: &str) -> Result<(), String> {
    approved_port(url).map(|_| ())
}

/// A bounded assertion on the HTTP response body, not an assertion on the rendered browser.
pub(crate) fn check_text(url: &str, expected: &str) -> Result<(), String> {
    let port = approved_port(url)?;
    if expected.is_empty() || expected.len() > MAX_EXPECTED_BYTES {
        return Err("The expected HTTP text is empty or too long.".into());
    }

    let addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
    let expected_netloc = addr.to_string();
    // Do not use DNS, proxy settings, client credentials or redirect following. The resolver
    // checks that the HTTP client's interpretation of the authority matches the approved socket.
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout_connect(DEADLINE)
        .timeout(DEADLINE)
        .resolver(move |netloc: &str| {
            if netloc == expected_netloc {
                Ok(vec![addr])
            } else {
                Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "unapproved local socket",
                ))
            }
        })
        .build();

    let response = match agent
        .get(url)
        .set("Accept-Encoding", "identity")
        .set("Connection", "close")
        .call()
    {
        Ok(response) if (200..300).contains(&response.status()) => response,
        Ok(response) | Err(ureq::Error::Status(_, response)) => {
            return Err(format!(
                "Local HTTP check returned status {}.",
                response.status()
            ));
        }
        Err(ureq::Error::Transport(_)) => {
            return Err("Could not read the local HTTP response within the deadline.".into())
        }
    };

    if response
        .header("Content-Encoding")
        .is_some_and(|encoding| !encoding.eq_ignore_ascii_case("identity"))
    {
        return Err("The local HTTP response uses unsupported content encoding.".into());
    }
    if response
        .header("Content-Length")
        .and_then(|length| length.parse::<u64>().ok())
        .is_some_and(|length| length > MAX_BODY_BYTES as u64)
    {
        return Err("The local HTTP response body is too large.".into());
    }

    let mut body = Vec::new();
    response
        .into_reader()
        .take((MAX_BODY_BYTES + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|_| "The local HTTP response body was incomplete or timed out.".to_owned())?;
    if body.len() > MAX_BODY_BYTES {
        return Err("The local HTTP response body is too large.".into());
    }
    let body = std::str::from_utf8(&body)
        .map_err(|_| "The local HTTP response body is not UTF-8.".to_owned())?;
    if !body.contains(expected) {
        return Err("Expected text was not found in the local HTTP response body.".into());
    }
    Ok(())
}

/// Dispatch only from an explicit operator gesture, never from the model or test runner.
/// The browser owns its profile, redirects, subresources and page behavior once opened.
pub(crate) fn open(url: &str) -> Result<(), String> {
    validate_url(url)?;
    launch_browser(url)
}

#[cfg(windows)]
fn launch_browser(url: &str) -> Result<(), String> {
    use std::ffi::c_void;
    use std::ptr::null;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: *mut c_void,
            verb: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }

    let verb = [b'o' as u16, b'p' as u16, b'e' as u16, b'n' as u16, 0];
    let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: null is permitted for window, parameters and directory; both strings are
    // NUL-terminated and live across the call. The return value is a status, not a handle.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            1,
        )
    };
    if result <= 32 {
        return Err("Could not dispatch the local URL to the default browser.".into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn launch_browser(url: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};
    use std::time::Instant;

    let mut child = Command::new("xdg-open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Could not start xdg-open for the default browser.".to_owned())?;

    // Catch immediate dispatch failures without waiting for a foreground browser to close.
    let deadline = Instant::now() + Duration::from_millis(150);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) | Err(_) => return Err("xdg-open could not dispatch the local URL.".into()),
            Ok(None) if Instant::now() >= deadline => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn launch_browser(_: &str) -> Result<(), String> {
    Err("Opening the default browser is supported on Windows and Linux.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener};
    use std::time::Duration;

    #[test]
    fn accepts_only_unambiguous_explicit_numeric_loopback_http_urls() {
        for url in [
            "http://127.0.0.1:80",
            "http://127.0.0.1:5173/",
            "http://127.0.0.1:65535/some/path-2.html",
        ] {
            assert!(validate_url(url).is_ok(), "rejected {url}");
        }

        for url in [
            "https://127.0.0.1:5173/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "http://localhost:5173/",
            "http://127.1:5173/",
            "http://2130706433:5173/",
            "http://127.0.0.2:5173/",
            "http://[::1]:5173/",
            "http://127.0.0.1/",
            "http://127.0.0.1:0/",
            "http://127.0.0.1:65536/",
            "http://127.0.0.1:+123/",
            "http://127.0.0.1:0123/",
            "http://127.0.0.1:123@example.invalid/",
            "http://127.0.0.1:123//example.invalid/",
            "http://127.0.0.1:123/../status",
            "http://127.0.0.1:123/a/./status",
            "http://127.0.0.1:123/%2f",
            "http://127.0.0.1:123/\\example.invalid",
            "http://127.0.0.1:123/?secret=abc",
            "http://127.0.0.1:123/#fragment",
            "http://127.0.0.1:123/space here",
            "http://127.0.0.1:123/\n",
        ] {
            assert!(validate_url(url).is_err(), "accepted {url}");
        }
    }

    fn serve_once(response: Vec<u8>, expected: &str) -> (Result<(), String>, String) {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = server.local_addr().unwrap().port();
        let worker = std::thread::spawn(move || {
            let cutoff = std::time::Instant::now() + Duration::from_secs(4);
            server.set_nonblocking(true).unwrap();
            let mut stream = loop {
                match server.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < cutoff =>
                    {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("loopback request not observed: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let mut req = Vec::new();
            let mut buf = [0; 512];
            while !req.ends_with(b"\r\n\r\n") && req.len() < 4096 {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                req.extend_from_slice(&buf[..n]);
            }
            let _ = stream.write_all(&response);
            String::from_utf8(req).unwrap()
        });
        let result = check_text(&format!("http://127.0.0.1:{port}/test"), expected);
        (result, worker.join().unwrap())
    }

    #[test]
    fn asserts_text_only_in_a_successful_loopback_response_body() {
        let (result, request) = serve_once(
            b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\n<h1>Caf\xc3\xa9</h1>".to_vec(),
            "Caf\u{e9}",
        );
        assert_eq!(result, Ok(()));
        let lower = request.to_ascii_lowercase();
        assert!(lower.starts_with("get /test http/1.1\r\n"), "{lower}");
        assert!(!lower.contains("cookie:") && !lower.contains("authorization:"));

        let (result, _) = serve_once(
            b"HTTP/1.1 200 OK\r\nX-Example: ready\r\nContent-Length: 4\r\n\r\nwait".to_vec(),
            "ready",
        );
        assert!(result.unwrap_err().contains("not found"));
    }

    #[test]
    fn redirects_and_truncated_or_oversize_bodies_never_pass() {
        let (redirect, _) = serve_once(
            b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 5\r\n\r\nready".to_vec(),
            "ready",
        );
        assert!(redirect.unwrap_err().contains("302"));

        let (truncated, _) = serve_once(
            b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\nready".to_vec(),
            "ready",
        );
        assert!(truncated.is_err());

        let body = vec![b'a'; 1024 * 1024 + 1];
        let mut response =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
        response.extend(body);
        let (oversize, _) = serve_once(response, "aaa");
        assert!(oversize.unwrap_err().contains("too large"));
    }

    #[test]
    fn opener_rejects_invalid_urls_without_starting_a_process() {
        assert!(open("file:///home/user/index.html").is_err());
    }
}
