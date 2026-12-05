use super::*;
use std::io::Write;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

type Captured = Arc<Mutex<Vec<(String, Value)>>>;
// Ephemeral, joined fixture reads entire bounded requests; never contacts the default port.
fn server(status: u16, reply: &str) -> (Engram, Captured, std::thread::JoinHandle<()>) {
    scripted(status, reply, None, None, false)
}
fn scripted(status: u16, reply: &str, session_reply: Option<&str>, observation_status: Option<u16>, silent: bool) -> (Engram, Captured, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let client = Engram::with_base(&format!("http://{}", listener.local_addr().unwrap()), false).unwrap()
        .with_timeout(Duration::from_millis(100));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (captured, reply, session_reply) = (seen.clone(), reply.to_owned(), session_reply.map(str::to_owned));
    let thread = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_millis(450);
        while std::time::Instant::now() < deadline {
            let Ok((mut stream, _)) = listener.accept() else { std::thread::sleep(Duration::from_millis(2)); continue };
            // Only accept is polled. Windows can pass nonblocking mode on to the connection;
            // read_exact needs to wait for the request, bounded by the existing read timeout.
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
            let mut bytes = Vec::new();
            let mut byte = [0];
            while !bytes.ends_with(b"\r\n\r\n") { stream.read_exact(&mut byte).unwrap(); bytes.push(byte[0]); }
            let headers = String::from_utf8(bytes).unwrap();
            let length: usize = headers.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length: ").map(str::to_owned)).unwrap().parse().unwrap();
            assert!(length <= 40_000);
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            let session = headers.starts_with("POST /sessions HTTP/1.1\r\n");
            let response = if session && status == 201 {
                session_reply.clone().map(|s| s.replace("$session", body["id"].as_str().unwrap()))
                    .unwrap_or_else(|| serde_json::json!({"id":body["id"],"status":"created"}).to_string())
            } else { reply.clone() };
            let status = if session { status } else { observation_status.unwrap_or(status) };
            captured.lock().unwrap().push((headers, body));
            if silent { std::thread::sleep(Duration::from_millis(200)); continue; }
            let _ = write!(stream, "HTTP/1.1 {status} Test\r\nLocation: /forbidden\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len());
        }
    });
    (client, seen, thread)
}
fn request() -> SaveRequest { SaveRequest::new("alpha", "decision", "Choice", "Use summaries only", None).unwrap() }

#[test]
fn save_posts_exact_isolated_session_then_redacted_observation() {
    let (client, seen, thread) = server(201, r#"{"id":9,"status":"saved"}"#);
    let request = SaveRequest::new("alpha", "pattern", "Safe\u{202e} title", "token=supersecret\nSummary", Some("topic\u{7}")).unwrap();
    assert_eq!(client.save(&request), Ok(9));
    assert_eq!(client.save(&request), Ok(9));
    thread.join().unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    for (headers, _) in seen.iter() {
        let lower = headers.to_ascii_lowercase();
        assert!(lower.contains("content-type: application/json\r\n"));
        assert!(lower.contains("accept: application/json\r\n"));
        assert!(lower.contains("user-agent: aether-radar\r\n"));
    }
    let id = seen[0].1["id"].as_str().unwrap();
    assert!(id.starts_with("aether-"));
    assert!(uuid::Uuid::parse_str(&id[7..]).is_ok());
    assert_ne!(seen[0].1["id"], seen[2].1["id"]);
    assert_eq!(seen[0].1, serde_json::json!({"id":id,"project":"alpha","ownership_mode":"project_owned","isolated":true}));
    assert!(seen[1].0.starts_with("POST /observations HTTP/1.1\r\n"));
    assert_eq!(seen[1].1, serde_json::json!({"session_id":id,"project":"alpha","type":"pattern","title":"Safe title","content":request.content,"topic_key":"topic","scope":"project","capture_prompt":false}));
    assert!(!request.content.contains("supersecret"));
}

#[test]
fn save_validation_boundaries_and_transcripts() {
    for (project, kind, title, content, topic) in [
        (" alpha", "decision", "T", "C", None), ("../alpha", "decision", "T", "C", None),
        ("alpha", "transcript", "T", "C", None), ("alpha", "discovery", " ", "C", None),
        ("alpha", "pattern", "T", "\u{7}", None), ("alpha", "decision", "T", "user: hello\nassistant: hi", None),
        ("alpha", "decision", "T", "<|im_start|>user\nhello", None), ("alpha", "decision", "T", "C", Some(" ")),
        ("alpha", "decision", "T", "### User\nhello\n### Assistant\nhi", None),
        ("alpha", "decision", "T", r#"{"role":"user","content":"hi"}"#, None),
    ] { assert!(SaveRequest::new(project, kind, title, content, topic).is_err()); }
    for (title, content, topic) in [("x".repeat(201), "c".into(), None), ("t".into(), "x".repeat(8001), None),
        ("t".into(), "c".into(), Some("x".repeat(201))), ("\u{7}".repeat(100_000), "c".into(), None),
        ("t".into(), "😀".repeat(8001), None)] {
        assert!(SaveRequest::new("alpha", "decision", &title, &content, topic.as_deref()).is_err());
    }
    for kind in ["decision", "pattern", "discovery"] {
        assert!(SaveRequest::new("alpha", kind, &"t".repeat(200), &"c".repeat(8000), Some(&"k".repeat(200))).is_ok());
    }
}

#[test]
fn save_rejects_markdown_and_spanish_transcripts_before_network() {
    let (client, seen, thread) = server(201, r#"{"id":9,"status":"saved"}"#);
    let mut failures = Vec::new();
    for content in [
        "**User:** hello\n**Assistant:** hi",
        "Usuario: hola\nAsistente: listo",
        "> **USER**: hello\n> **ASSISTANT**: hi",
        "- __Usuario:__ hola\n- __Asistente:__ listo",
        "### **Sistema:** instrucciones\n### **Desarrollador:** contexto",
        "*Human*: hello\n*Tool*: result",
        "1. Usuario : hola\n2. Asistente : listo",
        "`user`: hello\n`assistant`: hi",
    ] {
        if SaveRequest::new("alpha", "decision", "Summary", content, None).is_ok() { failures.push(content); }
        // Revalidation also rejects forged/private requests before even session registration.
        let mut forged = request();
        forged.content = content.into();
        if client.save(&forged) != Err(SaveFailure::Invalid) { failures.push(content); }
    }
    thread.join().unwrap();
    assert!(failures.is_empty(), "accepted transcripts: {failures:?}");
    assert!(seen.lock().unwrap().is_empty(), "rejected saves must not register sessions or post observations");
}

#[test]
fn save_preserves_valid_role_related_summaries_and_size_bounds() {
    for content in ["User interface uses bounded summaries.", "Usuario final elige el proyecto.\nAsistente local requiere aprobación.",
        "Decision: use **Markdown** for documentation.", "The assistant: requires explicit approval, not automatic writes."] {
        let snapshot = SaveRequest::new("alpha", "decision", "Summary", content, None).unwrap().snapshot();
        assert_eq!(snapshot["content"], content);
    }
    assert!(SaveRequest::new("alpha", "pattern", "Summary", &"é".repeat(8000), None).is_ok());
    assert!(SaveRequest::new("alpha", "pattern", "Summary", &"é".repeat(8001), None).is_err());
}

#[test]
fn save_offline_and_invalid_inputs_never_connect() {
    let (mut client, seen, thread) = server(201, "{}");
    client.offline = true;
    assert_eq!(client.save(&request()), Err(SaveFailure::Offline));
    assert!(SaveRequest::new("alpha", "decision", "", "C", None).is_err());
    thread.join().unwrap();
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn save_registration_failure_blocks_observation_and_redacts_diagnostics() {
    for status in [200, 302, 400, 500] {
        let (client, seen, thread) = server(status, "secret server error");
        assert_eq!(client.save(&request()), Err(SaveFailure::Uncertain));
        thread.join().unwrap();
        assert_eq!(seen.lock().unwrap().len(), 1);
    }
    for ack in ["not json".into(), "x".repeat(4097), r#"{"id":"borrowed","status":"created"}"#.into(),
        r#"{"id":"$session","status":"saved"}"#.into(), r#"{"id":"$session"}"#.into()] {
        let (client, seen, thread) = scripted(201, "{}", Some(&ack), None, false);
        assert_eq!(client.save(&request()), Err(SaveFailure::Uncertain));
        thread.join().unwrap();
        assert_eq!(seen.lock().unwrap().len(), 1);
    }
}

#[test]
fn save_observation_malformed_oversized_and_negative_ack_are_uncertain() {
    for body in ["not json".into(), "x".repeat(4097), r#"{"id":0,"status":"saved"}"#.into(),
        r#"{"id":8,"status":"created"}"#.into(), r#"{"id":"9","status":"saved"}"#.into()] {
        let (client, seen, thread) = server(201, &body);
        assert_eq!(client.save(&request()), Err(SaveFailure::Uncertain));
        thread.join().unwrap();
        assert_eq!(seen.lock().unwrap().len(), 2);
    }
}

#[test]
fn save_http_errors_and_timeouts_never_retry() {
    for status in [200, 302, 400, 500] {
        let (client, seen, thread) = scripted(201, "private error", None, Some(status), false);
        assert_eq!(client.save(&request()), Err(SaveFailure::Uncertain));
        thread.join().unwrap();
        assert_eq!(seen.lock().unwrap().len(), 2);
    }
    let (client, seen, thread) = scripted(201, "{}", None, None, true);
    assert_eq!(client.save(&request()), Err(SaveFailure::Uncertain));
    thread.join().unwrap();
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn save_boundary_revalidates_and_redacts_before_any_post() {
    let (client, seen, thread) = server(201, r#"{"id":9,"status":"saved"}"#);
    let mut request = request();
    request.kind = "transcript".into(); // Only this child test can forge private fields.
    assert_eq!(client.save(&request), Err(SaveFailure::Invalid));
    request.kind = "decision".into();
    request.title = "password=secret-title".into();
    request.content = "token=secret-content".into();
    request.topic_key = Some("password=secret-topic".into());
    assert_eq!(client.save(&request), Ok(9));
    thread.join().unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert!(!seen[1].1.to_string().contains("secret-"));
    assert!(seen[1].1.get("topic_key").is_some());
    let snapshot = SaveRequest::new("alpha", "decision", "password=secret-title", "token=secret-content", None).unwrap().snapshot();
    assert!(!snapshot.to_string().contains("secret-"));
    assert!(snapshot.get("topic_key").is_none());
}

#[test]
fn save_default_client_denies_without_fallback_reads() {
    struct Deny;
    impl MemoryClient for Deny {
        fn search(&self, _: &str, _: &str, _: usize) -> Result<Page, Failure> { panic!("no fallback") }
        fn context(&self, _: &str) -> Result<Context, Failure> { panic!("no fallback") }
    }
    assert_eq!(Deny.save(&request()), Err(SaveFailure::Unsupported));
}
