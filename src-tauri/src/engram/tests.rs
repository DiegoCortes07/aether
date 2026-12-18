use super::*;
#[path = "projects_tests.rs"]
mod projects_tests;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

struct Fake {
    base: String,
    seen: Arc<Mutex<Vec<String>>>,
}

/// Fake loopback server; records each request line. `None` body = accept and stay silent.
fn serve(status: &str, headers: &str, body: Option<String>) -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (s2, status, headers) = (seen.clone(), status.to_owned(), headers.to_owned());
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(mut c) = conn else { return };
            let mut buf = Vec::new();
            let mut b = [0u8; 512];
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                match c.read(&mut b) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&b[..n]),
                }
            }
            s2.lock().unwrap().push(String::from_utf8_lossy(&buf).lines().next().unwrap_or("").to_owned());
            match &body {
                Some(body) => {
                    let _ = write!(c, "HTTP/1.1 {status}\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                }
                None => std::thread::sleep(Duration::from_secs(2)),
            }
        }
    });
    Fake { base, seen }
}

fn ok(body: &str) -> Fake {
    serve("200 OK", "", Some(body.to_owned()))
}

fn client(f: &Fake) -> Engram {
    Engram::with_base(&f.base, false).unwrap()
}

const ROW: &str = r#"{"id":7,"title":"T","type":"decision","project":"alpha","topic_key":"k/1","content":"hola","created_at":"2026-01-01"}"#;

#[test]
fn capabilities_up_down_timeout_and_garbage() {
    let up = ok(r#"{"status":"ok"}"#);
    assert_eq!(client(&up).capabilities(), Capability::Available);
    assert!(up.seen.lock().unwrap()[0].starts_with("GET /health "));

    let dead = { let l = TcpListener::bind("127.0.0.1:0").unwrap(); format!("http://{}", l.local_addr().unwrap()) };
    assert_eq!(Engram::with_base(&dead, false).unwrap().capabilities(), Capability::Unavailable(Failure::Unavailable.message()));

    let slow = serve("200 OK", "", None);
    let e = client(&slow).with_timeout(Duration::from_millis(200));
    assert_eq!(e.capabilities(), Capability::Unavailable(Failure::Unavailable.message()));

    for bad in ["not json", "[1,2]", "", "\u{0}\u{1}garbage"] {
        let f = ok(bad);
        assert!(matches!(client(&f).capabilities(), Capability::Unavailable(m) if !m.contains("garbage")), "{bad}");
    }
}

#[test]
fn search_is_a_get_with_the_explicit_project_and_never_all_projects() {
    let f = ok(&format!("[{ROW}]"));
    let page = client(&f).search("alpha", "a b&c=d/é", 500).unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0], Observation { id: 7, title: "T".into(), kind: "decision".into(), project: "alpha".into(), topic_key: "k/1".into(), content: "hola".into(), created_at: "2026-01-01".into() });
    let line = f.seen.lock().unwrap()[0].clone();
    assert!(line.starts_with("GET /search?"), "{line}");
    assert!(line.contains("project=alpha") && line.contains("q=a%20b%26c%3Dd%2F%C3%A9") && line.contains("limit=20"), "{line}");
    for banned in ["all_projects", "--all", "scope"] {
        assert!(!line.contains(banned), "{line}");
    }
    assert_eq!(f.seen.lock().unwrap().len(), 1);
}

#[test]
fn context_and_observation_use_the_allow_list_and_the_project() {
    let f = ok("{\"context\":\"resumen\\u0007 limpio\"}");
    assert_eq!(client(&f).context("alpha").unwrap().text, "resumen limpio");
    assert!(f.seen.lock().unwrap()[0].starts_with("GET /context?project=alpha "));
    let g = ok(ROW);
    assert_eq!(client(&g).observation("alpha", "7").unwrap().items.len(), 1);
    assert!(g.seen.lock().unwrap()[0].starts_with("GET /observations/7?project=alpha "));
    assert!(path_allowed("/search") && path_allowed("/observations/12"));
    for no in ["/observations/", "/observations/1x", "/observations/1/2", "/export", "/observations", "/search/x", "/sessions"] {
        assert!(!path_allowed(no), "{no}");
    }
}

#[test]
fn foreign_project_rows_are_dropped_and_counted() {
    let foreign = ROW.replace(r#""id":7"#, r#""id":8"#).replace("alpha", "beta");
    let nonstring = ROW.replace(r#""id":7"#, r#""id":9"#).replace(r#""project":"alpha""#, r#""project":5"#);
    let noproject = r#"{"id":10,"title":"sin proyecto"}"#;
    let f = ok(&format!(r#"{{"results":[{ROW},{foreign},{nonstring},{noproject},{{"title":"sin id"}},{{"project":"alpha","title":"sin id"}}]}}"#));
    let page = client(&f).search("alpha", "x", 10).unwrap();
    assert_eq!(page.items.iter().map(|o| o.id).collect::<Vec<_>>(), vec![7]);
    assert_eq!((page.omitted, page.malformed), (4, 1));
    assert!(page.items.iter().all(|o| o.project == "alpha"));
    let g = ok(&foreign);
    let one = client(&g).observation("alpha", "8").unwrap();
    assert!(one.items.is_empty() && one.omitted == 1);
}

#[test]
fn observation_preserves_full_content_beyond_the_search_cap() {
    let content = format!("{}END-OF-OBSERVATION", "é".repeat(3_000));
    let mut body: Value = serde_json::from_str(ROW).unwrap();
    body["content"] = serde_json::json!(content);
    let f = ok(&body.to_string());
    let page = client(&f).observation("alpha", "7").unwrap();
    assert_eq!((page.omitted, page.malformed), (0, 0));
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].content, content);
    assert_eq!(f.seen.lock().unwrap().as_slice(), &["GET /observations/7?project=alpha HTTP/1.1"]);
}

#[test]
fn observation_zero_id_is_rejected_before_transport() {
    // Offline is deliberate: a transport attempt would return Offline, not InvalidId.
    let e = Engram::with_base("http://127.0.0.1:1", true).unwrap();
    for id in ["0", "00", "000"] {
        assert_eq!(e.observation("alpha", id), Err(Failure::InvalidId), "{id}");
    }
}

#[test]
fn server_text_is_sanitized_and_bounded() {
    let long = "x".repeat(5000);
    let body = format!("[{{\"id\":\"3\",\"title\":\"a\\u001b[31mb\\u202ec\",\"content\":\"{long}\",\"project\":\"alpha\"}}]");
    let f = ok(&body);
    let o = &client(&f).search("alpha", "x", 5).unwrap().items[0];
    assert_eq!(o.id, 3);
    assert_eq!(o.title, "a[31mbc");
    assert_eq!(o.content.chars().count(), MAX_CONTENT);
}

#[test]
fn ambiguous_notfound_server_errors_and_malformed_become_fixed_failures() {
    let f = serve("409 Conflict", "", Some(r#"{"error":"ambiguous_project","detail":"SECRET"}"#.into()));
    assert_eq!(client(&f).search("alpha", "x", 5), Err(Failure::Ambiguous));
    let g = ok(r#"{"error":"ambiguous_project"}"#);
    assert_eq!(client(&g).search("alpha", "x", 5), Err(Failure::Ambiguous));
    let n = serve("404 Not Found", "", Some("{}".into()));
    assert_eq!(client(&n).observation("alpha", "1"), Err(Failure::NotFound));
    let s = serve("503 Service Unavailable", "", Some("SECRET".into()));
    assert_eq!(client(&s).context("alpha"), Err(Failure::Server));
    let m = ok("<html>");
    assert_eq!(client(&m).search("alpha", "x", 5), Err(Failure::Malformed));
    let w = ok("42");
    assert_eq!(client(&w).search("alpha", "x", 5), Err(Failure::Malformed));
    for e in [Failure::Ambiguous, Failure::Server, Failure::NotFound] {
        assert!(!e.message().contains("SECRET"));
    }
}

#[test]
fn redirects_are_not_followed() {
    let target = ok("[]");
    let hop = serve("302 Found", &format!("Location: {}/search?project=beta&q=x\r\n", target.base), Some(String::new()));
    assert_eq!(client(&hop).search("alpha", "x", 5), Err(Failure::Server));
    assert_eq!(hop.seen.lock().unwrap().len(), 1);
    assert!(target.seen.lock().unwrap().is_empty());
}

#[test]
fn an_oversized_body_is_refused() {
    let f = ok(&format!("[{}1]", "1,".repeat(40 * 1024)));
    assert_eq!(client(&f).search("alpha", "x", 5), Err(Failure::TooLarge));
}

#[test]
fn invalid_input_is_rejected_before_any_connection() {
    let f = ok("[]");
    let e = client(&f);
    for p in ["", "   ", "a/b", "a\\b", "..", "a..b", "a\nb", "a\u{0}b", &"p".repeat(MAX_PROJECT + 1)] {
        assert_eq!(e.search(p, "x", 5), Err(Failure::InvalidProject), "{p:?}");
        assert_eq!(e.context(p), Err(Failure::InvalidProject));
        assert_eq!(e.observation(p, "1"), Err(Failure::InvalidProject));
    }
    for q in ["", "  ", "\u{7}\u{8}"] {
        assert_eq!(e.search("alpha", q, 5), Err(Failure::InvalidQuery));
    }
    for id in ["", "x", "1/2", "1?a=b", "-1", "１２", "../1", &"9".repeat(30)] {
        assert_eq!(e.observation("alpha", id), Err(Failure::InvalidId), "{id}");
    }
    assert!(f.seen.lock().unwrap().is_empty());
    for bad in ["http://localhost:7437", "https://127.0.0.1:7437", "http://127.0.0.1", "http://127.0.0.1:7437/x", "http://127.0.0.1.evil.example:80", "http://10.0.0.1:7437", "http://127.0.0.1@evil:80"] {
        assert!(Engram::with_base(bad, false).is_err(), "{bad}");
    }
}

#[test]
fn long_queries_and_limits_are_capped() {
    let f = ok("[]");
    client(&f).search("alpha", &"q".repeat(1000), 0).unwrap();
    let line = f.seen.lock().unwrap()[0].clone();
    assert!(line.contains(&format!("q={}", "q".repeat(MAX_QUERY))) && !line.contains(&"q".repeat(MAX_QUERY + 1)), "{line}");
    assert!(line.contains("limit=1 "), "{line}");
    let many = format!("[{}]", vec![ROW; 30].join(","));
    let g = ok(&many);
    assert_eq!(client(&g).search("alpha", "x", 5).unwrap().items.len(), 5);
}

#[test]
fn offline_mode_never_opens_a_socket() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.set_nonblocking(true).unwrap();
    let e = Engram::with_base(&format!("http://{}", l.local_addr().unwrap()), true).unwrap();
    assert_eq!(e.capabilities(), Capability::Unavailable(Failure::Offline.message()));
    assert_eq!(e.search("alpha", "x", 5), Err(Failure::Offline));
    assert_eq!(e.context("alpha"), Err(Failure::Offline));
    assert_eq!(e.observation("alpha", "1"), Err(Failure::Offline));
    assert!(l.accept().is_err(), "a connection was made while offline");
}

#[test]
fn garbage_json_shapes_never_panic() {
    for body in ["null", "true", "{}", r#"{"results":5}"#, r#"[null,1,"x",[],{"id":-1},{"id":1e99},{"id":"12a"}]"#, r#"{"context":5}"#, "\u{feff}[]"] {
        let f = ok(body);
        let e = client(&f);
        let _ = e.search("alpha", "x", 5);
        let _ = e.context("alpha");
        let _ = e.observation("alpha", "1");
    }
}

#[test]
fn project_less_rows_are_dropped_and_counted_for_search_and_observation() {
    for row in [r#"{"id":1,"title":"x"}"#, r#"{"id":1,"project":null}"#] {
        let f = ok(&format!("[{row}]"));
        let p = client(&f).search("alpha", "x", 5).unwrap();
        assert!(p.items.is_empty() && p.omitted == 1, "{row}");
        let g = ok(row);
        let o = client(&g).observation("alpha", "1").unwrap();
        assert!(o.items.is_empty() && o.omitted == 1, "{row}");
    }
}

#[test]
fn context_is_bound_by_the_request_and_a_contradicting_echo_is_dropped() {
    // Live Engram 3.7.1 selects /context by the explicit `project`, 404s an unknown one and never echoes it: a bare answer is the
    // requested project's. `echoed` only records whether the server repeated it.
    let f = ok(r#"{"project":"alpha","context":"ok"}"#);
    let c = client(&f).context("alpha").unwrap();
    assert_eq!((c.text.as_str(), c.omitted, c.echoed), ("ok", 0, true));
    for body in [r#"{"project":"beta","context":"leak"}"#, r#"{"project":5,"context":"leak"}"#, r#"{"project":null,"context":"leak"}"#] {
        let g = ok(body);
        let c = client(&g).context("alpha").unwrap();
        assert_eq!((c.text.as_str(), c.omitted, c.echoed), ("", 1, false), "{body}");
    }
    for body in [r#""bare""#, r#"{"context":"bare"}"#] {
        let g = ok(body);
        let c = client(&g).context("alpha").unwrap();
        assert_eq!((c.text.as_str(), c.omitted, c.echoed), ("bare", 0, false), "{body}");
    }
}

#[test]
fn invisible_tag_and_bidi_characters_are_stripped() {
    let nasty = "a\u{E0041}\u{E0001}\u{E007F}b\u{2060}\u{2064}c\u{061C}d\u{00AD}e\u{2028}f\u{2029}g\u{202E}h\u{200B}i";
    assert_eq!(sanitize(nasty, 100, false), "abcdefghi");
    assert_eq!(sanitize("l1\nl2\u{2028}l3", 100, true), "l1\nl2l3");
    let body = format!("[{{\"id\":1,\"project\":\"alpha\",\"title\":\"{nasty}\"}}]");
    let f = ok(&body);
    assert_eq!(client(&f).search("alpha", "x", 5).unwrap().items[0].title, "abcdefghi");
}

#[test]
fn a_hostile_project_is_one_encoded_parameter() {
    let f = ok("[]");
    client(&f).search("x&all_projects=true#frag%0a", "q", 5).unwrap();
    let line = f.seen.lock().unwrap()[0].clone();
    assert!(line.contains("project=x%26all_projects%3Dtrue%23frag%250a"), "{line}");
    assert!(!line.contains("all_projects=") && !line.contains('#'), "{line}");
    let query = line.split('?').nth(1).unwrap().split(' ').next().unwrap();
    let keys: Vec<&str> = query.split('&').map(|kv| kv.split('=').next().unwrap()).collect();
    assert_eq!(keys, vec!["q", "project", "limit"], "{line}");
}

#[test]
fn get_itself_refuses_paths_outside_the_allow_list() {
    let f = ok("{}");
    let e = client(&f);
    for p in ["/export", "/observations/", "/observations/1x", "/search/../x", "/"] {
        assert_eq!(e.get(p, &[("project", "alpha")]), Err(Failure::Unavailable), "{p}");
    }
    assert!(f.seen.lock().unwrap().is_empty());
}

/// Against a REAL Engram (`engram serve` on 127.0.0.1:7437), read-only. Not part of the normal run: the suite never depends on
/// a machine's memory. Run it with `cargo test --lib engram::tests::live -- --ignored` after starting `engram serve`.
/// It pins what Engram 3.7.1 was seen to do (L164): the shapes of `/health`, `/search`, `/observations/{id}`, `/context`, that an
/// unknown project is a 404, and that `/observations/{id}` ignores `project` (so only the row's own project can bind it).
#[test]
#[ignore = "needs a running `engram serve`"]
fn live_engram_matches_the_shapes_the_adapter_assumes() {
    let engram = Engram::new();
    assert_eq!(engram.capabilities(), Capability::Available, "start `engram serve` first");
    // A real search can include entire record bodies. Keep probing three rows,
    // but do not require three arbitrary observations to fit the transport cap.
    let (page, limit) = match engram.search("agent-radar", "aether", 3) {
        Err(Failure::TooLarge) => (engram.search("agent-radar", "aether", 1).unwrap(), 1),
        result => (result.unwrap(), 3),
    };
    assert!((1..=limit).contains(&page.items.len()), "expected 1..={limit} scoped memories about aether");
    assert_eq!((page.omitted, page.malformed), (0, 0));
    assert!(page.items.iter().all(|o| o.project == "agent-radar" && o.id > 0 && !o.title.is_empty()));
    let id = page.items[0].id.to_string();
    let same = engram.observation("agent-radar", &id).unwrap();
    assert_eq!(same.items.len(), 1);
    assert_eq!(same.items[0].id, page.items[0].id);
    // The server ignores `project` here: asked as another project, the row is dropped by the adapter, never relabelled.
    let other = engram.observation("condy", &id).unwrap();
    assert!(other.items.is_empty() && other.omitted == 1, "{other:?}");
    let here = engram.context("agent-radar").unwrap();
    let there = engram.context("condy").unwrap();
    assert!(!here.text.is_empty() && !there.text.is_empty() && here.text != there.text, "/context selects by project");
    assert_eq!(engram.search("no-existe-xyz-0000", "a", 1), Err(Failure::NotFound));
    assert_eq!(engram.context("no-existe-xyz-0000"), Err(Failure::NotFound));
}

/// The real 404/409 bodies of Engram 3.7.1 list the user's OTHER projects (`available_projects`): they must never reach a value.
#[test]
fn the_real_404_and_409_bodies_never_surface_other_project_names() {
    let unknown = r#"{"available_projects":["SECRET-OTHER"],"code":"unknown_project","error":"project \"x\" not found"}"#;
    let ambiguous = r#"{"available_projects":["SECRET-OTHER"],"code":"ambiguous_project","error":"SECRET-OTHER"}"#;
    let not_found = serve("404 Not Found", "", Some(unknown.into()));
    let conflict = serve("409 Conflict", "", Some(ambiguous.into()));
    assert_eq!(client(&not_found).context("x"), Err(Failure::NotFound));
    assert_eq!(client(&conflict).context("x"), Err(Failure::Ambiguous));
    assert_eq!(client(&not_found).search("x", "q", 1), Err(Failure::NotFound));
    for failure in [Failure::NotFound, Failure::Ambiguous] {
        assert!(!failure.message().contains("SECRET-OTHER"), "{failure:?}");
    }
}

#[test]
fn engram_url_from_env_accepts_only_literal_loopback() {
    let d = DEFAULT_BASE;
    assert_eq!(base_from_env(None), d);
    assert_eq!(base_from_env(Some("http://127.0.0.1:8123".into())), "http://127.0.0.1:8123");
    assert_eq!(base_from_env(Some("http://127.0.0.1:8123/".into())), "http://127.0.0.1:8123");
    for bad in ["http://localhost:8123", "http://example.com:8123", "http://user@127.0.0.1:8123", "http://127.0.0.1:8123/x", "https://127.0.0.1:8123", "http://127.0.0.1", "", "http://127.0.0.1:80a"] {
        assert_eq!(base_from_env(Some(bad.into())), d, "{bad}");
    }
}
