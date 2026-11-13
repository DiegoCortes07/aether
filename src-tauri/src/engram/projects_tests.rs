use super::*;

// One response per fixture, bounded accept/read/write, no detached server thread.
fn projects_http(status: &str, body: String, check: impl FnOnce(&Engram)) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let status = status.to_owned();
    let worker = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let mut socket = match listener.accept() {
                Ok((socket, _)) => socket,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => panic!("fixture accept: {e}"),
            };
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            socket.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") {
                assert!(request.len() < 8192 && std::time::Instant::now() < deadline);
                match socket.read(&mut byte) {
                    Ok(0) => break,
                    Ok(_) => request.push(byte[0]),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => panic!("fixture headers: {e}"),
                }
            }
            if request.is_empty() { continue; }
            assert!(request.ends_with(b"\r\n\r\n"));
            assert_eq!(String::from_utf8_lossy(&request).lines().next(), Some("GET /projects HTTP/1.1"));
            write!(socket, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            return;
        }
        panic!("fixture accept deadline exceeded");
    });
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        check(&Engram::with_base(&base, false).unwrap());
    }));
    let served = worker.join();
    if let Err(panic) = result { std::panic::resume_unwind(panic); }
    served.unwrap();
}

#[test]
fn projects_endpoint_is_read_only_bounded_and_errors_are_fixed() {
    assert!(path_allowed("/projects"));
    projects_http("200 OK", r#"{"projects":[{"name":"agent-radar","observation_count":9,"directories":["C:/work/agent-radar"]}],"count":1}"#.into(), |client| {
        assert!(client.get("/projects", &[]).is_ok());
    });
    projects_http("500 Internal Server Error", "private payload".into(), |client| {
        assert_eq!(client.get("/projects", &[]), Err(Failure::Server));
    });
    projects_http("200 OK", "x".repeat(MAX_BODY as usize + 1), |client| {
        assert_eq!(client.get("/projects", &[]), Err(Failure::TooLarge));
    });
}
