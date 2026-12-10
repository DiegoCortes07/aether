use super::*;
use std::sync::{Arc, Mutex};

const KEY: &str = "oc_sk_test0123456789abcdef";
/// The example of OpenCode's own documentation (https://opencode.ai/docs/go/), verbatim.
const DOC_BODY: &str = r#"{"usage":{"rolling":{"status":"ok","percent":30,"resetsAt":"2026-11-21T15:00:00.000Z"},"weekly":{"status":"rate-limited","percent":100,"resetsAt":"2026-11-23T00:00:00.000Z"},"monthly":{"status":"ok","percent":50,"resetsAt":"2026-12-01T00:00:00.000Z"}}}"#;

#[derive(Default)]
struct Mem(Mutex<Option<String>>);
impl KeyStore for Arc<Mem> {
    fn get(&self) -> Result<Option<String>, String> { Ok(self.0.lock().unwrap().clone()) }
    fn set(&self, k: &str) -> Result<(), String> { *self.0.lock().unwrap() = Some(k.to_owned()); Ok(()) }
    fn clear(&self) -> Result<(), String> { *self.0.lock().unwrap() = None; Ok(()) }
}

struct Server {
    base: String,
    seen: Arc<Mutex<Vec<(String, Option<String>)>>>,
}

fn serve(status: u16, headers: Vec<(&'static str, String)>, body: &'static str) -> Server {
    let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", http.server_addr().to_ip().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for rq in http.incoming_requests() {
            let auth = rq.headers().iter().find(|h| h.field.equiv("Authorization")).map(|h| h.value.to_string());
            log.lock().unwrap().push((rq.url().to_owned(), auth));
            let mut resp = tiny_http::Response::from_string(body).with_status_code(status);
            for (k, v) in &headers {
                resp.add_header(tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap());
            }
            let _ = rq.respond(resp);
        }
    });
    Server { base, seen }
}

fn window(label: &str, used: f64, mins: Option<u64>, iso: &str) -> UsageWindow {
    UsageWindow { label: label.into(), used_percent: used, window_mins: mins, resets_at: crate::timeutil::parse_iso_ms(iso) }
}

#[test]
fn the_documented_answer_becomes_three_windows_with_their_own_numbers() {
    let s = serve(200, vec![], DOC_BODY);
    let r = fetch(&s.base, KEY, 42);
    assert_eq!(
        r,
        Report::Ok {
            windows: vec![
                window("5 hours", 30.0, Some(300), "2026-11-21T15:00:00.000Z"),
                window("Weekly", 100.0, Some(10_080), "2026-11-23T00:00:00.000Z"),
                window("Mes", 50.0, None, "2026-12-01T00:00:00.000Z"),
            ],
            limited: vec!["weekly".into()],
            updated_ms: 42,
        }
    );
    let seen = s.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, "/v1/usage", "the documented path under the Go base");
    assert_eq!(seen[0].1.as_deref(), Some(format!("Bearer {KEY}").as_str()));
}

#[test]
fn a_missing_or_malformed_meter_is_never_read_as_zero() {
    for body in [
        "", "{nope", "[]", r#"{"usage":{}}"#,
        r#"{"usage":{"rolling":{"status":"ok","percent":30,"resetsAt":"2026-11-21T15:00:00.000Z"}}}"#,
        &DOC_BODY.replace(r#""percent":30"#, r#""percent":"30""#),
        &DOC_BODY.replace(r#""percent":30"#, r#""percent":130"#),
        &DOC_BODY.replace(r#""percent":30"#, r#""percent":-1"#),
        &DOC_BODY.replace(r#""status":"ok","percent":30"#, r#""status":"weird","percent":30"#),
        &DOC_BODY.replace("2026-11-21T15:00:00.000Z", "mañana"),
        &DOC_BODY.replace(r#","resetsAt":"2026-12-01T00:00:00.000Z""#, ""),
    ] {
        assert_eq!(parse(body, 1), Report::Error { reason: "unexpected".into() }, "{body}");
    }
}

#[test]
fn rejected_keys_and_missing_subscriptions_are_named_without_the_key() {
    let entitlement = r#"{"type":"error","error":{"type":"EntitlementError","message":"OpenCode Go subscription required."}}"#;
    for (code, body, want) in [
        (401, r#"{"type":"error","error":{"type":"AuthError","message":"Unauthorized"}}"#, "unauthorized"),
        (403, entitlement, "no_subscription"),
        (429, "{}", "rate_limited"),
        (500, "{}", "unexpected"),
    ] {
        let s = serve(code, vec![], body);
        let r = fetch(&s.base, KEY, 1);
        assert_eq!(r, Report::Error { reason: want.into() }, "status {code}");
        assert!(!format!("{r:?}").contains(KEY));
    }
}

#[test]
fn a_redirect_is_not_followed_and_only_opencode_is_ever_contacted() {
    let other = serve(200, vec![], DOC_BODY);
    let first = serve(302, vec![("Location", format!("{}/v1/usage", other.base))], "");
    assert_eq!(fetch(&first.base, KEY, 1), Report::Error { reason: "unexpected".into() });
    assert!(other.seen.lock().unwrap().is_empty());
    for refused in ["https://opencode.ai", "https://opencode.ai/inference/go.evil.example", "https://evil.example/inference/go", "http://opencode.ai/inference/go", ""] {
        assert!(!allowed(refused), "{refused}");
    }
    assert!(allowed(BASE) && allowed("https://opencode.ai/inference/go/"));
}

#[test]
fn no_key_asks_nothing_and_a_saved_key_is_used_then_cached_until_forced() {
    let s = serve(200, vec![], DOC_BODY);
    let svc = Service::new(Box::new(Arc::new(Mem::default())), &s.base);
    assert_eq!(svc.report(1, false), Report::NoKey);
    assert!(s.seen.lock().unwrap().is_empty());
    svc.set_key(&format!("  {KEY}\n")).unwrap();
    assert!(matches!(svc.report(1_000, false), Report::Ok { .. }));
    assert!(matches!(svc.report(2_000, false), Report::Ok { .. }));
    assert_eq!(s.seen.lock().unwrap().len(), 1, "a recent good answer is reused");
    svc.report(3_000, true);
    assert_eq!(s.seen.lock().unwrap().len(), 2, "a forced reading asks again");
}

#[test]
fn offline_reads_neither_the_store_nor_the_network() {
    struct Panics;
    impl KeyStore for Panics {
        fn get(&self) -> Result<Option<String>, String> { panic!("the store was read offline") }
        fn set(&self, _: &str) -> Result<(), String> { unreachable!() }
        fn clear(&self) -> Result<(), String> { unreachable!() }
    }
    let svc = Service::new(Box::new(Panics), "http://127.0.0.1:9");
    assert_eq!(guarded(true, &svc, 1, true), Report::NoKey);
}
