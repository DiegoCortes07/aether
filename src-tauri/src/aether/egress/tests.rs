//! G-05 / G-06: every rule has a row that must pass and a row that must be refused. The resolver is a fake
//! that records its calls, so "judged before any DNS" and "consulted on every redirect" are observable.
use super::*;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

const PUBLIC: &str = "93.184.216.34";
const MARKER: &str = "markerword";

type Answer = Result<Vec<IpAddr>, String>;

struct Fake {
    default: Answer,
    answers: RefCell<HashMap<String, Answer>>,
    calls: RefCell<Vec<String>>,
}

impl Resolver for Fake {
    fn resolve(&self, host: &str) -> Answer {
        self.calls.borrow_mut().push(host.to_owned());
        self.answers.borrow().get(host).cloned().unwrap_or_else(|| self.default.clone())
    }
}

impl Fake {
    /// Every name resolves to one public address unless told otherwise.
    fn new() -> Self {
        Fake { default: Ok(vec![ip(PUBLIC)]), answers: RefCell::default(), calls: RefCell::default() }
    }
    fn set(&self, host: &str, addrs: &[&str]) {
        self.answers.borrow_mut().insert(host.into(), Ok(addrs.iter().map(|a| ip(a)).collect()));
    }
    fn fail(&self, host: &str) {
        self.answers.borrow_mut().insert(host.into(), Err("servfail".into()));
    }
    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

fn ok(url: &str) -> Checked {
    check_url(url, &Fake::new()).unwrap_or_else(|b| panic!("{url} should pass, got {b:?}"))
}

/// The verdict plus how many times the resolver was asked.
fn judge(url: &str) -> (Result<Checked, Blocked>, usize) {
    let fake = Fake::new();
    let verdict = check_url(url, &fake);
    (verdict, fake.calls().len())
}

/// Refused with exactly this reason, before any name resolution.
fn refused_before_dns(url: &str, expected: Blocked) {
    let (verdict, calls) = judge(url);
    assert_eq!(verdict.as_ref().err(), Some(&expected), "{url}");
    assert_eq!(calls, 0, "{url} must be judged without asking the resolver");
}

/// What `example.com` resolving to `addrs` does to the verdict.
fn verdict_for(addrs: &[&str]) -> Result<Checked, Blocked> {
    let fake = Fake::new();
    fake.set("example.com", addrs);
    check_url("https://example.com/", &fake)
}

fn url_of_len(n: usize) -> String {
    let head = "https://example.com/";
    let fill: String = "word-".repeat(n).chars().take(n - head.len()).collect();
    format!("{head}{fill}")
}

fn checked(url: &str, host: &str, path: &str) -> Checked {
    Checked { url: url.into(), host: host.into(), path: path.into(), addrs: vec![ip(PUBLIC)] }
}

const ALL: [Blocked; 12] = [
    Blocked::Malformed, Blocked::Scheme, Blocked::Credentials, Blocked::Port, Blocked::TooLong, Blocked::Name,
    Blocked::NumericHost, Blocked::Unresolved, Blocked::Private, Blocked::Opaque, Blocked::Secret, Blocked::Redirects,
];

/// Adding a variant breaks this match, which forces `ALL` (and the rule 12 tests) to be updated.
fn index(b: Blocked) -> usize {
    match b {
        Blocked::Malformed => 0, Blocked::Scheme => 1, Blocked::Credentials => 2, Blocked::Port => 3,
        Blocked::TooLong => 4, Blocked::Name => 5, Blocked::NumericHost => 6, Blocked::Unresolved => 7,
        Blocked::Private => 8, Blocked::Opaque => 9, Blocked::Secret => 10, Blocked::Redirects => 11,
    }
}

// ---- rule 1: only https ------------------------------------------------------------------------------

#[test]
fn only_https_is_accepted() {
    for url in [
        "http://example.com/", "ftp://example.com/", "file:///etc/passwd", "data:text/plain,hi",
        "javascript:alert(1)", "example.com/path", "//example.com/x", "mailto:a@b.co",
    ] {
        refused_before_dns(url, Blocked::Scheme);
    }
}

#[test]
fn https_scheme_is_case_insensitive() {
    let c = ok("HTTPS://example.com/");
    assert_eq!(c.url, "https://example.com/");
    assert!(ok("Https://example.com/x").url.starts_with("https://"));
}

// ---- rule 2: no credentials --------------------------------------------------------------------------

#[test]
fn credentials_in_the_url_are_refused() {
    refused_before_dns("https://user:pw@example.com/", Blocked::Credentials);
    refused_before_dns("https://user@example.com/", Blocked::Credentials);
}

#[test]
fn an_at_sign_outside_the_authority_is_not_credentials() {
    assert_eq!(ok("https://example.com/@user").host, "example.com");
}

// ---- malformed input (added: parser-differential tricks must fail closed) -----------------------------

#[test]
fn malformed_urls_are_refused_before_dns() {
    for url in [
        "https:///x", "https://", "https://exa mple.com/", "https://example.com/a b",
        "https://example.com\\@169.254.169.254/", "https://example.com/\u{0}",
    ] {
        refused_before_dns(url, Blocked::Malformed);
    }
}

// ---- rule 3: only public addresses -------------------------------------------------------------------

#[test]
fn every_non_public_address_is_refused() {
    for addr in [
        "127.0.0.1", "127.255.255.255", "10.0.0.1", "10.255.255.255", "172.16.0.1", "172.31.255.255", "192.168.0.1",
        "192.168.255.255", "169.254.0.1", "169.254.169.254", "100.64.0.1", "100.127.255.255", "0.0.0.0", "0.1.2.3",
        "255.255.255.255", "224.0.0.1", "239.255.255.255", "192.0.2.1", "198.51.100.7", "203.0.113.9",
        "::1", "::", "fe80::1", "febf::1", "fc00::1", "fdff::1", "ff02::1", "fd00:ec2::254", "2001:db8::1",
        "::ffff:127.0.0.1", "::ffff:10.0.0.1", "::ffff:169.254.169.254", "::ffff:192.168.1.1",
    ] {
        assert_eq!(verdict_for(&[addr]).err(), Some(Blocked::Private), "{addr}");
    }
}

#[test]
fn public_addresses_are_allowed_and_kept_as_answered() {
    for addr in [
        PUBLIC, "8.8.8.8", "1.1.1.1", "11.0.0.1", "172.15.255.255", "172.32.0.1", "100.63.255.255", "100.128.0.1",
        "169.253.255.255", "169.255.0.1", "2606:2800:220:1:248:1893:25c8:1946", "::ffff:8.8.8.8",
    ] {
        let c = verdict_for(&[addr]).unwrap_or_else(|b| panic!("{addr} should pass, got {b:?}"));
        assert_eq!(c.addrs, vec![ip(addr)], "{addr}");
    }
}

#[test]
fn one_private_answer_among_public_ones_blocks_the_request() {
    assert_eq!(verdict_for(&[PUBLIC, "10.0.0.1"]).err(), Some(Blocked::Private));
    assert_eq!(verdict_for(&["10.0.0.1", PUBLIC]).err(), Some(Blocked::Private));
    assert_eq!(verdict_for(&["8.8.8.8", "2606:2800:220:1:248:1893:25c8:1946", "::1"]).err(), Some(Blocked::Private));
}

#[test]
fn an_empty_answer_or_a_resolver_error_fails_closed() {
    assert_eq!(verdict_for(&[]).err(), Some(Blocked::Unresolved));
    let fake = Fake::new();
    fake.fail("example.com");
    assert_eq!(check_url("https://example.com/", &fake).err(), Some(Blocked::Unresolved));
}

#[test]
fn the_resolver_is_asked_once_with_the_lowercased_host() {
    let fake = Fake::new();
    check_url("https://ExAmPle.COM/x", &fake).unwrap();
    assert_eq!(fake.calls(), vec!["example.com".to_owned()]);
}

// ---- rule 4: literals, numeric hosts, reserved names -------------------------------------------------

#[test]
fn private_literal_hosts_are_refused_without_the_resolver() {
    for url in [
        "https://127.0.0.1/", "https://[::1]/", "https://10.0.0.1/", "https://169.254.169.254/latest/meta-data/",
        "https://[fd00:ec2::254]/", "https://[::ffff:127.0.0.1]/", "https://[::ffff:7f00:1]/", "https://192.168.1.1/",
    ] {
        refused_before_dns(url, Blocked::Private);
    }
}

#[test]
fn non_canonical_numeric_hosts_are_refused_without_the_resolver() {
    for url in [
        "https://2130706433/", "https://0x7f.1/", "https://0177.0.0.1/", "https://127.1/", "https://127.0.1/",
        "https://1.2.3/", "https://0x5db8d822/", "https://3232235777/", "https://01.02.03.04/",
        "https://93.184.216.034/", "https://1.2.3.4.5/", "https://0x7f.0.0.1/", "https://0/",
    ] {
        refused_before_dns(url, Blocked::NumericHost);
    }
}

#[test]
fn a_public_literal_is_allowed_without_the_resolver() {
    let (verdict, calls) = judge("https://93.184.216.34/x");
    let c = verdict.unwrap();
    assert_eq!((c.host.as_str(), c.addrs), (PUBLIC, vec![ip(PUBLIC)]));
    assert_eq!(calls, 0);
    let v6 = ok("https://[2606:2800:220:1:248:1893:25c8:1946]/");
    assert_eq!(v6.addrs, vec![ip("2606:2800:220:1:248:1893:25c8:1946")]);
}

#[test]
fn reserved_names_are_refused_before_any_resolution() {
    for url in [
        "https://localhost/", "https://LOCALHOST/", "https://localhost./", "https://sub.localhost/", "https://printer.local/",
        "https://svc.internal/", "https://x.internal./", "https://metadata.google.internal/computeMetadata/v1/",
    ] {
        refused_before_dns(url, Blocked::Name);
    }
}

#[test]
fn lookalike_names_are_resolved_like_any_other() {
    for host in ["localhost.example.com", "notlocal.com", "mylocalhost.com", "internal.example.com", "example.local.org", "1.example.com"] {
        let fake = Fake::new();
        let c = check_url(&format!("https://{host}/"), &fake).unwrap_or_else(|b| panic!("{host}: {b:?}"));
        assert_eq!(c.host, host);
        assert_eq!(fake.calls(), vec![host.to_owned()]);
    }
}

// ---- rule 5: port ------------------------------------------------------------------------------------

#[test]
fn only_the_default_port_or_443_is_allowed() {
    assert_eq!(ok("https://example.com/").host, "example.com");
    assert_eq!(ok("https://example.com:443/x").url, "https://example.com/x");
    for url in ["https://example.com:80/", "https://example.com:8443/", "https://example.com:0/", "https://[2606:2800:220:1:248:1893:25c8:1946]:8443/"] {
        refused_before_dns(url, Blocked::Port);
    }
}

// ---- rule 6: length ----------------------------------------------------------------------------------

#[test]
fn urls_up_to_500_characters_pass_and_501_is_refused() {
    assert_eq!(url_of_len(500).chars().count(), 500);
    assert!(judge(&url_of_len(500)).0.is_ok());
    refused_before_dns(&url_of_len(501), Blocked::TooLong);
}

#[test]
fn length_counts_characters_not_bytes() {
    refused_before_dns(&format!("https://example.com/{}", "é".repeat(481)), Blocked::TooLong);
    // 270 characters but 520 bytes: counted by characters it is allowed, counted by bytes it would not be.
    assert!(judge(&format!("https://example.com/{}", "é".repeat(250))).0.is_ok());
}

// ---- rule 7: no long opaque runs ---------------------------------------------------------------------

#[test]
fn long_opaque_runs_are_refused_at_exactly_the_boundary() {
    let q31 = "Q".repeat(31);
    let q32 = "Q".repeat(32);
    // Path segment: 31 passes, 32 is refused.
    assert!(judge(&format!("https://example.com/{q31}")).0.is_ok());
    refused_before_dns(&format!("https://example.com/{q32}"), Blocked::Opaque);
    // Query value and query key.
    assert!(judge(&format!("https://example.com/?x={q31}")).0.is_ok());
    refused_before_dns(&format!("https://example.com/?x={q32}"), Blocked::Opaque);
    // The value has no digit, so `redact` (which flags 32+ character letter-and-digit tokens) stays out of the way.
    assert!(judge(&format!("https://example.com/?{q31}=a")).0.is_ok());
    refused_before_dns(&format!("https://example.com/?{q32}=a"), Blocked::Opaque);
}

#[test]
fn the_base64_alphabet_counts_as_one_run() {
    let mixed = format!("{}+{}", "a".repeat(20), "b".repeat(11)); // 32 characters with '+'
    refused_before_dns(&format!("https://example.com/{mixed}"), Blocked::Opaque);
    let padded = format!("{}={}", "a".repeat(16), "b".repeat(15)); // 32 characters with '='
    refused_before_dns(&format!("https://example.com/?x={padded}"), Blocked::Opaque);
    let slashed = format!("{}/{}", "a".repeat(16), "b".repeat(15)); // '/' inside a query value
    refused_before_dns(&format!("https://example.com/?x={slashed}"), Blocked::Opaque);
}

#[test]
fn a_hyphen_or_a_segment_separator_breaks_the_run() {
    let a20 = "a".repeat(20);
    let b20 = "b".repeat(20);
    assert!(judge(&format!("https://example.com/{a20}-{b20}")).0.is_ok());
    assert!(judge(&format!("https://example.com/{a20}/{b20}")).0.is_ok());
}

#[test]
fn hex_runs_of_24_are_refused_and_23_pass() {
    let h24 = "a1".repeat(12);
    let h23 = format!("{}a", "a1".repeat(11));
    refused_before_dns(&format!("https://example.com/{h24}"), Blocked::Opaque);
    refused_before_dns(&format!("https://example.com/build-{h24}"), Blocked::Opaque);
    refused_before_dns(&format!("https://example.com/{}", "1".repeat(24)), Blocked::Opaque);
    assert!(judge(&format!("https://example.com/{h23}")).0.is_ok());
    refused_before_dns(&format!("https://example.com/?id={h24}"), Blocked::Opaque);
    assert!(judge(&format!("https://example.com/?id={h23}")).0.is_ok());
}

#[test]
fn ordinary_long_slugs_pass() {
    let c = ok("https://example.com/blog/how-to-write-a-very-long-article-title-for-people");
    assert_eq!(c.path, "/blog/how-to-write-a-very-long-article-title-for-people");
}

// ---- rule 8: secrets are refused, never rewritten ----------------------------------------------------

#[test]
fn urls_that_redact_would_change_are_refused() {
    for url in [
        "https://example.com/?token=abc123", "https://example.com/?api_key=hunter2", "https://example.com/?password=hunter2",
        "https://example.com/?q=sk-abcdefghijklmnop", "https://example.com/#token=abc123",
    ] {
        assert_ne!(crate::assistant::redact(url), url, "precondition: redact changes {url}");
        refused_before_dns(url, Blocked::Secret);
    }
}

#[test]
fn harmless_queries_pass_unchanged() {
    let c = ok("https://example.com/search?q=rust+async");
    assert_eq!(c.url, "https://example.com/search?q=rust+async");
    assert!(judge("https://example.com/docs/token-bucket").0.is_ok());
}

// ---- rule 9: redirects -------------------------------------------------------------------------------

fn start(fake: &Fake) -> Checked {
    check_url("https://example.com/a/b?x=1", fake).unwrap()
}

#[test]
fn relative_and_absolute_locations_resolve_against_the_previous_url() {
    let fake = Fake::new();
    let prev = start(&fake);
    for (location, url, path) in [
        ("/c", "https://example.com/c", "/c"),
        ("c", "https://example.com/a/c", "/a/c"),
        ("../d", "https://example.com/d", "/d"),
        ("?y=2", "https://example.com/a/b?y=2", "/a/b"),
        ("c?z=1#frag", "https://example.com/a/c?z=1", "/a/c"),
        ("https://Other.example/z#f", "https://other.example/z", "/z"),
        ("//cdn.example/x", "https://cdn.example/x", "/x"),
    ] {
        let next = check_redirect(&prev, location, 0, &fake).unwrap_or_else(|b| panic!("{location}: {b:?}"));
        assert_eq!((next.url.as_str(), next.path.as_str()), (url, path), "{location}");
    }
}

#[test]
fn the_resolver_is_consulted_again_on_every_redirect() {
    let fake = Fake::new();
    let prev = start(&fake);
    check_redirect(&prev, "/c", 0, &fake).unwrap();
    check_redirect(&prev, "https://other.example/", 1, &fake).unwrap();
    assert_eq!(fake.calls(), vec!["example.com", "example.com", "other.example"]);
}

#[test]
fn a_redirect_inherits_none_of_the_previous_verdict() {
    let fake = Fake::new();
    let prev = start(&fake);
    fake.set("example.com", &["10.0.0.1"]); // DNS changed after the first check (rebinding)
    assert_eq!(check_redirect(&prev, "/c", 0, &fake).err(), Some(Blocked::Private));
}

#[test]
fn a_redirect_target_must_pass_every_rule() {
    let fake = Fake::new();
    fake.set("rebind.example", &["10.0.0.5"]);
    fake.set("mixed.example", &[PUBLIC, "192.168.0.9"]);
    fake.fail("dead.example");
    let prev = start(&fake);
    let long_opaque = format!("/{}", "Q".repeat(32));
    for (location, expected) in [
        ("http://example.com/x", Blocked::Scheme),
        ("ftp://example.com/x", Blocked::Scheme),
        ("javascript:alert(1)", Blocked::Scheme),
        ("//127.0.0.1/x", Blocked::Private),
        ("https://10.0.0.1/", Blocked::Private),
        ("https://169.254.169.254/latest/meta-data/", Blocked::Private),
        ("https://rebind.example/", Blocked::Private),
        ("https://mixed.example/", Blocked::Private),
        ("https://dead.example/", Blocked::Unresolved),
        ("https://u:p@example.com/", Blocked::Credentials),
        ("https://example.com:8080/", Blocked::Port),
        ("https://localhost/", Blocked::Name),
        ("https://0x7f.1/", Blocked::NumericHost),
        (long_opaque.as_str(), Blocked::Opaque),
        ("/?token=abc123", Blocked::Secret),
        ("https://example.com\\@evil.example/", Blocked::Malformed),
    ] {
        assert_eq!(check_redirect(&prev, location, 0, &fake).err(), Some(expected), "{location}");
    }
}

#[test]
fn an_empty_or_oversized_location_is_refused() {
    let fake = Fake::new();
    let prev = start(&fake);
    assert_eq!(check_redirect(&prev, "", 0, &fake).err(), Some(Blocked::Malformed));
    assert_eq!(check_redirect(&prev, &url_of_len(501), 0, &fake).err(), Some(Blocked::TooLong));
    assert!(check_redirect(&prev, &url_of_len(500), 0, &fake).is_ok());
}

#[test]
fn at_most_three_redirects_are_followed() {
    let fake = Fake::new();
    let prev = start(&fake);
    for hop in 0..3 {
        assert!(check_redirect(&prev, "/next", hop, &fake).is_ok(), "hop {hop}");
    }
    let before = fake.calls().len();
    for hop in [3, 4, usize::MAX] {
        assert_eq!(check_redirect(&prev, "/next", hop, &fake).err(), Some(Blocked::Redirects), "hop {hop}");
    }
    assert_eq!(fake.calls().len(), before, "a refused hop must not resolve anything");
}

// ---- rule 10: no cookies ------------------------------------------------------------------------------

#[test]
fn checked_has_exactly_these_public_fields() {
    // No `..` on purpose: a cookie jar, header map or method added to `Checked` must break this test.
    let c = Checked { url: "https://example.com/".into(), host: "example.com".into(), path: "/".into(), addrs: vec![ip(PUBLIC)] };
    let Checked { url, host, path, addrs } = c.clone();
    assert_eq!((url.as_str(), host.as_str(), path.as_str()), ("https://example.com/", "example.com", "/"));
    assert_eq!(addrs, vec![ip(PUBLIC)]);
    assert_eq!(ok("https://example.com/"), c);
}

// ---- rule 11: normalization --------------------------------------------------------------------------

#[test]
fn the_fragment_is_dropped_and_the_host_lowercased() {
    let c = ok("https://ExAmPle.COM/Docs/Page?q=1#section-2");
    assert_eq!(c.url, "https://example.com/Docs/Page?q=1");
    assert_eq!(c.host, "example.com");
    assert_eq!(c.path, "/Docs/Page");
    assert_eq!(ok("https://example.com").url, "https://example.com/");
    assert_eq!(ok("https://example.com").path, "/");
}

#[test]
fn addrs_are_exactly_the_resolver_answer() {
    let answer = [PUBLIC, "2606:2800:220:1:248:1893:25c8:1946", "8.8.8.8"];
    let c = verdict_for(&answer).unwrap();
    assert_eq!(c.addrs, answer.iter().map(|a| ip(a)).collect::<Vec<_>>());
}

// ---- rule 12: fixed reasons --------------------------------------------------------------------------

#[test]
fn the_variant_list_is_complete() {
    let seen: HashSet<usize> = ALL.iter().map(|b| index(*b)).collect();
    assert_eq!(seen, (0..ALL.len()).collect::<HashSet<usize>>());
}

#[test]
fn reasons_are_non_empty_and_distinct() {
    let reasons: HashSet<&str> = ALL.iter().map(|b| b.why()).collect();
    assert!(ALL.iter().all(|b| !b.why().trim().is_empty()));
    assert_eq!(reasons.len(), ALL.len());
}

/// One real refusal per variant as `(url, reason)`. The marker rides in the userinfo or the path, never in the
/// host, because the audit legitimately records a plain host.
fn refusals_carrying_the_marker() -> Vec<(String, Blocked)> {
    let fake = Fake::new();
    fake.set("private.example", &["10.0.0.1"]);
    fake.fail("unresolved.example");
    let prev = check_url("https://example.com/a", &fake).unwrap();
    let too_long = format!("https://example.com/{MARKER}-{}", "word-".repeat(120));
    let opaque = format!("https://example.com/{MARKER}/{}", "Q".repeat(32));
    let mut found: Vec<(String, Blocked)> = [
        "https:///markerword", "http://example.com/markerword", "https://markerword:pw@example.com/",
        "https://example.com:81/markerword", too_long.as_str(), "https://localhost/markerword", "https://0x7f.1/markerword",
        "https://unresolved.example/markerword", "https://private.example/markerword", opaque.as_str(),
        "https://example.com/markerword?token=abc123",
    ]
    .iter()
    .map(|u| (u.to_string(), check_url(u, &fake).expect_err(u)))
    .collect();
    found.push(("https://example.com/markerword".to_owned(), check_redirect(&prev, "/markerword", 3, &fake).unwrap_err()));
    found
}

#[test]
fn reasons_and_audit_rows_never_echo_the_input() {
    let found = refusals_carrying_the_marker();
    let kinds: HashSet<_> = found.iter().map(|(_, b)| std::mem::discriminant(b)).collect();
    assert_eq!(kinds.len(), ALL.len(), "the fixture must exercise every variant: {found:?}");
    for (url, b) in found {
        assert!(!b.why().to_lowercase().contains(MARKER), "{b:?}");
        let e = audit_blocked("i", 1, &url, &b, "t");
        assert!(!e.payload.to_lowercase().contains(MARKER), "{url} -> {}", e.payload);
        assert!(!e.id.contains(MARKER) && !e.execution_status.contains(MARKER), "{url}");
    }
}

// ---- G-06: audit of allowed requests -----------------------------------------------------------------

fn json(entry: &AuditEntry) -> serde_json::Map<String, Value> {
    match serde_json::from_str::<Value>(&entry.payload) {
        Ok(Value::Object(map)) => map,
        other => panic!("payload must be a JSON object, got {other:?} from {:?}", entry.payload),
    }
}

fn sorted_keys(map: &serde_json::Map<String, Value>) -> Vec<&str> {
    let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

#[test]
fn an_allowed_request_is_audited_as_a_web_fetch() {
    let c = checked("https://example.com/docs/page", "example.com", "/docs/page");
    let e = audit_entry("id-1", 1_700_000_000_000, &c, 1234, "200", "turn-7");
    assert_eq!((e.id.as_str(), e.timestamp), ("id-1", 1_700_000_000_000));
    assert_eq!(e.action_kind, "web_fetch");
    assert_eq!(e.target_session, None);
    assert!(!e.approved_by_user);
    assert_eq!(e.execution_status, "200");
    let p = json(&e);
    assert_eq!(sorted_keys(&p), ["bytes", "host", "path", "status", "turn"]);
    assert_eq!(p["host"], "example.com");
    assert_eq!(p["path"], "/docs/page");
    assert_eq!(p["bytes"].as_u64(), Some(1234));
    assert_eq!(p["status"], "200");
    assert_eq!(p["turn"], "turn-7");
}

#[test]
fn the_status_is_recorded_verbatim_and_big_byte_counts_survive() {
    let c = checked("https://example.com/", "example.com", "/");
    let e = audit_entry("id-2", 1, &c, u64::MAX, "error: timeout", "t");
    assert_eq!(e.execution_status, "error: timeout");
    assert_eq!(json(&e)["bytes"].as_u64(), Some(u64::MAX));
}

#[test]
fn the_audited_path_is_trimmed_to_80_characters() {
    let eighty = format!("/{}", "a".repeat(79));
    let kept = audit_entry("i", 1, &checked("https://example.com/x", "example.com", &eighty), 0, "200", "t");
    assert_eq!(json(&kept)["path"], eighty.as_str());
    let long = format!("/{}", "b".repeat(200));
    let cut = audit_entry("i", 1, &checked("https://example.com/x", "example.com", &long), 0, "200", "t");
    let path = json(&cut)["path"].as_str().unwrap().to_owned();
    assert_eq!(path.chars().count(), 80);
    assert!(long.starts_with(&path));
    let wide = format!("/{}", "é".repeat(100));
    let cut = audit_entry("i", 1, &checked("https://example.com/x", "example.com", &wide), 0, "200", "t");
    assert!(json(&cut)["path"].as_str().unwrap().chars().count() <= 80);
}

#[test]
fn the_audit_never_records_the_query_or_the_fragment() {
    let c = checked("https://example.com/docs/page?api_key=SECRETVALUE#FRAGVALUE", "example.com", "/docs/page");
    let e = audit_entry("i", 1, &c, 10, "200", "t");
    for needle in ["SECRETVALUE", "FRAGVALUE", "api_key", "?", "#"] {
        assert!(!e.payload.contains(needle), "{needle} leaked into {}", e.payload);
    }
    // Even a path field that still carries them is cut before it reaches the row.
    let dirty = checked("https://example.com/a", "example.com", "/a?token=SECRETVALUE#FRAGVALUE");
    let e = audit_entry("i", 1, &dirty, 10, "200", "t");
    assert_eq!(json(&e)["path"], "/a");
}

// ---- G-06: audit of refused requests -----------------------------------------------------------------

#[test]
fn a_refused_request_is_audited_with_the_reason_and_only_the_host() {
    let url = "https://MARKUSER:MARKPW@Evil.Example/MARKPATH/x?token=MARKQUERY#MARKFRAG";
    let e = audit_blocked("id-3", 99, url, &Blocked::Credentials, "turn-9");
    assert_eq!((e.id.as_str(), e.timestamp), ("id-3", 99));
    assert_eq!(e.action_kind, "web_fetch");
    assert_eq!(e.target_session, None);
    assert!(!e.approved_by_user);
    assert_eq!(e.execution_status, "blocked");
    let p = json(&e);
    assert_eq!(sorted_keys(&p), ["host", "reason", "turn"]);
    assert_eq!(p["host"], "evil.example");
    assert_eq!(p["reason"], Blocked::Credentials.why());
    assert_eq!(p["turn"], "turn-9");
    for needle in ["MARKUSER", "MARKPW", "MARKPATH", "MARKQUERY", "MARKFRAG", "?", "#", "@"] {
        assert!(!e.payload.contains(needle), "{needle} leaked into {}", e.payload);
    }
}

#[test]
fn an_unparsable_url_is_audited_with_a_question_mark_host() {
    for url in ["MARKJUNK", "", "https://", "::::MARKJUNK"] {
        let e = audit_blocked("i", 1, url, &Blocked::Malformed, "t");
        assert_eq!(e.execution_status, "blocked");
        let p = json(&e);
        assert_eq!(p["host"], "?", "{url:?}");
        assert!(!e.payload.contains("MARKJUNK"), "{}", e.payload);
    }
}

#[test]
fn every_refusal_reason_is_recorded_as_its_fixed_text() {
    for b in ALL {
        let e = audit_blocked("i", 1, "https://example.com/x", &b, "t");
        assert_eq!(json(&e)["reason"], b.why(), "{b:?}");
        assert_eq!(e.execution_status, "blocked");
    }
}

#[test]
fn userinfo_split_by_a_delimiter_is_never_echoed_and_the_host_is_unknown() {
    for url in [
        "https://MARKUSER:pw#x@evil.example/", "https://MARKUSER?x@evil.example/", "https://MARKUSER:pw/x@evil.example/",
        "https://good.example\\@MARKUSER/",
    ] {
        let e = audit_blocked("i", 1, url, &Blocked::Credentials, "t");
        assert!(!e.payload.to_lowercase().contains("markuser"), "{url} -> {}", e.payload);
        assert_eq!(json(&e)["host"], "?", "{url}");
    }
    let plain = audit_blocked("i", 1, "https://good.example/path", &Blocked::Scheme, "t");
    assert_eq!(json(&plain)["host"], "good.example");
}

#[test]
fn turn_and_status_are_cut_to_64_characters_in_both_audit_functions() {
    let huge = "x".repeat(100_000);
    let c = checked("https://example.com/p", "example.com", "/p");
    let allowed = audit_entry("i", 1, &c, 5, &huge, &huge);
    assert!(allowed.payload.len() < 1000, "{} bytes", allowed.payload.len());
    let p = json(&allowed);
    assert_eq!(p["turn"].as_str().unwrap().chars().count(), 64);
    assert_eq!(p["status"].as_str().unwrap().chars().count(), 64);
    assert!(allowed.execution_status.chars().count() <= 64, "{} chars", allowed.execution_status.chars().count());
    let refused = audit_blocked("i", 1, "https://example.com/p", &Blocked::Scheme, &huge);
    assert!(refused.payload.len() < 1000, "{} bytes", refused.payload.len());
    assert_eq!(json(&refused)["turn"].as_str().unwrap().chars().count(), 64);
    // Wide characters are cut by characters, not bytes.
    let wide = "é".repeat(100);
    assert_eq!(json(&audit_blocked("i", 1, "https://example.com/p", &Blocked::Scheme, &wide))["turn"], "é".repeat(64).as_str());
}

#[test]
fn turn_and_status_up_to_64_characters_are_recorded_verbatim() {
    let c = checked("https://example.com/p", "example.com", "/p");
    let exact = "s".repeat(64);
    let e = audit_entry("i", 1, &c, 5, &exact, &exact);
    assert_eq!((json(&e)["turn"].as_str(), json(&e)["status"].as_str()), (Some(exact.as_str()), Some(exact.as_str())));
    assert_eq!(e.execution_status, exact);
    assert_eq!(json(&audit_blocked("i", 1, "https://example.com/p", &Blocked::Scheme, &exact))["turn"], exact.as_str());
    let short = audit_entry("i", 1, &c, 5, "200", "turn-7");
    assert_eq!((json(&short)["turn"].as_str(), json(&short)["status"].as_str()), (Some("turn-7"), Some("200")));
}

// ---- correction batch B1: IPv6 transition ranges, site-local and non-global space --------------------------

/// Private as a literal host (before DNS), as a resolver answer and as a redirect `Location`.
fn assert_v6_private(addr: &str) {
    refused_before_dns(&format!("https://[{addr}]/"), Blocked::Private);
    assert_eq!(verdict_for(&[addr]).err(), Some(Blocked::Private), "answer {addr}");
    let fake = Fake::new();
    let prev = start(&fake);
    assert_eq!(check_redirect(&prev, &format!("//[{addr}]/"), 0, &fake).err(), Some(Blocked::Private), "redirect {addr}");
}

/// Allowed in all three places, kept exactly as given.
fn assert_v6_public(addr: &str) {
    let literal = ok(&format!("https://[{addr}]/"));
    assert_eq!(literal.addrs, vec![ip(addr)], "literal {addr}");
    assert_eq!(verdict_for(&[addr]).unwrap_or_else(|b| panic!("answer {addr}: {b:?}")).addrs, vec![ip(addr)]);
    let fake = Fake::new();
    let prev = start(&fake);
    let next = check_redirect(&prev, &format!("//[{addr}]/"), 0, &fake).unwrap_or_else(|b| panic!("redirect {addr}: {b:?}"));
    assert_eq!(next.addrs, vec![ip(addr)]);
}

#[test]
fn nat64_is_judged_by_the_embedded_ipv4() {
    for addr in [
        "64:ff9b::7f00:1", "64:ff9b::a9fe:a9fe", "64:ff9b::a00:1", "64:FF9B::A9FE:A9FE", "0064:ff9b:0000:0000:0000:0000:0a00:0001",
    ] {
        assert_v6_private(addr);
    }
    assert_v6_public("64:ff9b::5db8:d822");
}

#[test]
fn local_use_nat64_is_always_private() {
    for addr in ["64:ff9b:1::7f00:1", "64:ff9b:1::1", "64:ff9b:1:ffff:ffff:ffff:5db8:d822"] {
        assert_v6_private(addr);
    }
}

#[test]
fn six_to_four_is_judged_by_the_embedded_ipv4() {
    for addr in ["2002:7f00:1::", "2002:a9fe:a9fe::1", "2002:c0a8:101:1:2:3:4:5", "2002::"] {
        assert_v6_private(addr);
    }
    assert_v6_public("2002:5db8:d822::1");
}

#[test]
fn ipv4_translated_addresses_are_always_refused() {
    for addr in ["::ffff:0:7f00:1", "::ffff:0:127.0.0.1", "::ffff:0:a9fe:a9fe"] {
        assert_v6_private(addr);
    }
}

#[test]
fn teredo_and_the_ietf_block_are_always_private() {
    for addr in ["2001:0:4136:e378:8000:63bf:80ff:fffe", "2001::1", "2001:1ff:ffff::1", "2001:100::1"] {
        assert_v6_private(addr);
    }
    // Just outside 2001::/23 stays reachable.
    assert_v6_public("2001:4860:4860::8888");
}

#[test]
fn site_local_is_private() {
    for addr in ["fec0::1", "feff::1", "fecf:ffff::1"] {
        assert_v6_private(addr);
    }
}

#[test]
fn space_outside_global_unicast_and_3fff_documentation_are_private() {
    for addr in ["100::1", "5f00::1", "0:0:0:1::1", "3fff::1", "3fff:fff:ffff::1"] {
        assert_v6_private(addr);
    }
    assert_v6_public("2606:4700:4700::1111");
}

// ---- correction batch B2: a secret in any query parameter ----------------------------------------------

#[test]
fn a_secret_in_a_later_query_parameter_is_refused() {
    for url in [
        "https://example.com/s?x=1&token=abc", "https://example.com/s?q=hunter2&password=hunter2", "https://example.com/s?a=1;token=abc",
    ] {
        refused_before_dns(url, Blocked::Secret);
    }
    let fake = Fake::new();
    let prev = start(&fake);
    assert_eq!(check_redirect(&prev, "/s?x=1&token=abc", 0, &fake).err(), Some(Blocked::Secret));
}

#[test]
fn a_harmless_multi_parameter_query_passes() {
    let c = ok("https://example.com/s?q=rust+async&page=2&lang=es");
    assert_eq!(c.url, "https://example.com/s?q=rust+async&page=2&lang=es");
}

// ---- correction batch B3: opaque runs in host labels ---------------------------------------------------

#[test]
fn an_opaque_label_in_the_host_is_refused_at_exactly_the_boundary() {
    let q31 = "Q".repeat(31);
    let q32 = "Q".repeat(32);
    refused_before_dns(&format!("https://{q32}.example/"), Blocked::Opaque);
    refused_before_dns(&format!("https://www.{q32}.example.com/"), Blocked::Opaque);
    assert!(judge(&format!("https://{q31}.example/")).0.is_ok());
    assert!(judge(&format!("https://{q31}.{q31}.example/")).0.is_ok());
    // The same rule applies to a redirect target.
    let fake = Fake::new();
    let prev = start(&fake);
    assert_eq!(check_redirect(&prev, &format!("https://{q32}.example/"), 0, &fake).err(), Some(Blocked::Opaque));
}

#[test]
fn a_hex_label_in_the_host_is_refused_from_24_digits() {
    let h24 = "a1".repeat(12);
    let h23 = format!("{}a", "a1".repeat(11));
    refused_before_dns(&format!("https://{h24}.example.com/"), Blocked::Opaque);
    assert!(judge(&format!("https://{h23}.example.com/")).0.is_ok());
}

#[test]
fn ordinary_long_host_names_and_literal_hosts_are_unaffected() {
    let long = "very-long-but-ordinary-hostname-with-hyphens.example.com";
    assert_eq!(ok(&format!("https://{long}/")).host, long);
    // Hyphens break the run: 20 + 20 letters in one label is fine.
    let broken = format!("{}-{}.example.com", "a".repeat(20), "b".repeat(20));
    assert_eq!(ok(&format!("https://{broken}/")).host, broken);
    assert_eq!(ok("https://93.184.216.34/").host, PUBLIC);
    assert_v6_public("2606:4700:4700::1111");
}

// ---- second verification round: false positives of the per-parameter secret check, v6 boundaries, special v4 ----

#[test]
fn a_long_ordinary_query_parameter_is_not_a_secret() {
    for url in [
        "https://example.com/p?utm_campaign=2025-spring-newsletter-sale",
        "https://example.com/p?utm_source=newsletter&utm_medium=email&utm_campaign=spring-sale-2025-newsletter",
    ] {
        assert!(judge(url).0.is_ok(), "{url}");
    }
}

#[test]
fn a_bare_secret_token_is_refused_in_any_query_position_and_after_either_separator() {
    for url in ["https://example.com/s?a=1&sk-abcdefghijklmnop", "https://example.com/s?a=1;sk-abcdefghijklmnop", "https://example.com/s?a=1&token=abc", "https://example.com/s?a=1;token=abc"] {
        refused_before_dns(url, Blocked::Secret);
    }
}

#[test]
fn v6_boundaries_and_the_translated_range_are_refused_even_with_a_public_embed() {
    assert_v6_private("::ffff:0:808:808");
    for addr in ["2001:1ff::1", "3fff:fff:ffff:ffff:ffff:ffff:ffff:ffff", "1fff::1", "4000::1"] {
        assert_v6_private(addr);
    }
    for addr in ["2001:200::1", "3fff:1000::1", "2000::1"] {
        assert_v6_public(addr);
    }
}

#[test]
fn deprecated_ipv4_compatible_addresses_and_iana_special_ranges_are_refused() {
    assert_v6_private("::8.8.8.8");
    for host in ["192.0.0.1", "192.0.0.255", "192.88.99.1"] {
        refused_before_dns(&format!("https://{host}/"), Blocked::Private);
    }
    assert!(judge("https://192.0.1.1/").0.is_ok());
    assert!(judge("https://192.88.100.1/").0.is_ok());
}
