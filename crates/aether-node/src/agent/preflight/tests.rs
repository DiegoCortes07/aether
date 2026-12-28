use super::*;

#[test]
fn request_is_closed_and_contains_no_assignment_text_or_approval() {
    let body = br#"{"op":"agent_preflight","v":1,"rid":7,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":1,"project":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","source_sha":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","session_alias":"work","codex_version":"codex 1.2","model":"gpt-6-sol"}"#;
    let request: super::super::Request = serde_json::from_slice(body).unwrap();
    assert!(matches!(request, super::super::Request::Preflight { rid: 7, .. }));
    for extra in ["spec", "summary", "approval", "session", "token"] {
        let mut value: serde_json::Value = serde_json::from_slice(body).unwrap();
        value[extra] = serde_json::json!("must not cross the wire");
        assert!(serde_json::from_value::<super::super::Request>(value).is_err(), "{extra}");
    }
}

#[test]
fn identity_and_profile_mismatches_are_not_ready() {
    let request = Query {
        run: "0123456789abcdef0123456789abcdef".into(), attempt: 1, epoch: 1,
        project: "a".repeat(64), source_sha: "b".repeat(40),
        session_alias: "work".into(), codex_version: "codex 1.2".into(), model: "gpt-6-sol".into(), profile: "codex".into(),
    };
    assert!(request.validate("codex-lab", "work", "codex 1.2", "gpt-6-sol", true).is_ok());
    assert!(request.validate("bad/machine", "work", "codex 1.2", "gpt-6-sol", true).is_err());
    assert!(request.validate("codex-lab", "other", "codex 1.2", "gpt-6-sol", true).is_err());
    assert!(request.validate("codex-lab", "work", "codex 1.2", "other", true).is_err());
}
