use super::*;

#[test]
fn redacts_provider_prefixes_pem_headers_and_url_secrets() {
    let ya29 = format!("ya29.a0{}", "AbCdEf0123456789".repeat(2));
    let refresh = format!("1//0g{}", "AbCdEf0123456789".repeat(2));
    let opencode = format!("oc_sk_{}", "0123456789abcdef".repeat(2));
    let openai = format!("sk-proj-{}", "AbCdEf0123456789".repeat(2));
    let jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.signature123";

    for secret in [&ya29, &refresh, &opencode, &openai, jwt] {
        let out = redact(&format!("failed with {secret} on auth"));
        assert!(!out.contains(secret), "{out}");
        assert!(out.contains("[redacted]"), "{out}");
    }

    let pem = format!(
        "before -----BEGIN OPENSSH {} KEY-----\nabcdef12345\n-----END OPENSSH {} KEY----- after",
        "PRIVATE", "PRIVATE"
    );
    assert_eq!(redact(&pem), "before [redacted private key] after");

    let cert = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----";
    assert_eq!(redact(cert), cert);

    assert_eq!(
        redact("https://alice:s3cret@example.com/path"),
        "https://[redacted]@example.com/path"
    );
    assert_eq!(
        redact("http://localhost:8080/cb?code=4/0AeanS0secret&state=ok#access_token=abc123&type=bearer"),
        "http://localhost:8080/cb?code=[redacted]&state=ok#access_token=[redacted]&type=bearer"
    );
    assert_eq!(
        redact("https://example.com/cb?access_token=abc123"),
        "https://example.com/cb?access_token=[redacted]"
    );
    assert_eq!(
        redact("Authorization: Bearer supersecretvalue123"),
        "Authorization: Bearer [redacted]"
    );
    assert_eq!(
        redact("X-Api-Key: secret-val-99"),
        "X-Api-Key: [redacted]"
    );
    assert_eq!(
        redact("Cookie: sid=abc; theme=dark\nSet-Cookie: auth=xyz; HttpOnly"),
        "Cookie: [redacted]\nSet-Cookie: [redacted]"
    );
    let json_redacted = redact(r#"{"access_token":"tok123","error":"invalid_grant"}"#);
    assert_eq!(
        json_redacted,
        r#"{"access_token":"[redacted]","error":"invalid_grant"}"#
    );
    assert_eq!(redact(&json_redacted), json_redacted);
}

#[test]
fn preserves_diagnostics_commit_shas_and_redacts_after_stripping_ansi() {
    let sha40 = "0123456789abcdef0123456789abcdef01234567";
    let sha64 = "a".repeat(64);
    let text = format!("commit {sha40} digest {sha64}: authentication failed or timed out; token expired");
    assert_eq!(redact(&text), text);

    let ordinary = "Error: unexpected argument '--json'\nUsage limit reached";
    assert_eq!(redact(ordinary), ordinary);

    // Mixed-case + digit high-entropy token >= 32 chars is redacted even without a known prefix.
    let entropy = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";
    assert_eq!(redact(&format!("got {entropy}")), "got [redacted]");

    // ANSI escape embedded inside a token prefix must not bypass redaction when using redact_plain.
    let ansi_secret = "ya\u{1b}[31m29.a0AbCdEf0123456789AbCdEf0123456789";
    let cleaned = redact_plain(ansi_secret);
    assert_eq!(cleaned, "[redacted]");
}

#[test]
fn redaction_is_idempotent_across_repeated_passes() {
    let cases = [
        "Authorization: Bearer supersecretvalue123",
        "Bearer supersecretvalue123",
        "Basic dXNlcjpwYXNz",
        "curl -u alice:secret https://example.com",
        "X-Api-Key: secret-val-99",
        "Cookie: sid=abc; theme=dark\nSet-Cookie: auth=xyz; HttpOnly",
        "http://localhost:8080/cb?code=4/0AeanS0secret&state=ok#access_token=abc123&type=bearer",
        "https://alice:s3cret@example.com/cb?access_token=tok123",
        r#"{"authorization":"Bearer supersecretvalue123","access_token":"tok123"}"#,
        "Logged in (token=sk-proj-AbCdEf0123456789AbCdEf0123456789)",
    ];
    for input in cases {
        let once = redact(input);
        let twice = redact(&once);
        let thrice = redact(&twice);
        assert_eq!(twice, once, "second pass mutated output for {input:?}");
        assert_eq!(thrice, once, "third pass mutated output for {input:?}");
        assert!(
            !once.contains("[[redacted]]") && !once.contains("[redacted]]"),
            "double brackets in {once:?}"
        );
    }
}
