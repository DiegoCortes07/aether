use super::*;

fn query() -> Query {
    Query { run:"0123456789abcdef0123456789abcdef".into(), attempt:1, epoch:1,
        project:"a".repeat(64), source_sha:"b".repeat(40), session_alias:"work".into(),
        codex_version:"codex 1.2".into(), model:"gpt-6-sol".into(), profile:None }
}

fn response(q: &Query) -> Value {
    json!({"run":q.run,"attempt":q.attempt,"epoch":q.epoch,"machine":"codex-lab",
        "project":q.project,"source_sha":q.source_sha,"session_alias":q.session_alias,
        "codex_version":q.codex_version,"model":q.model,
        "systemd":true,"codex":true,"source":true,"busy":false})
}

#[test]
fn read_only_result_is_identity_bound_and_closed() {
    let q = query();
    let parsed = Report::parse(response(&q), &q, "codex-lab").unwrap();
    let shown = parsed.display("run-id", "challenge", "builder");
    assert!(shown.contains("no envió el resumen") && shown.contains("/llevar confirmar run-id challenge"));
    assert!(!shown.contains("spec") && !shown.contains("approval") && !shown.contains("session token"));
    for key in ["systemd","codex","source","busy"] {
        let mut blocked = response(&q);
        blocked[key] = json!(key == "busy");
        let view = Report::parse(blocked, &q, "codex-lab").unwrap().display("id", "key", "user");
        assert!(!view.contains("/llevar confirmar"));
    }
    let mut wrong = response(&q); wrong["source_sha"] = json!("c".repeat(40));
    assert!(Report::parse(wrong, &q, "codex-lab").is_err());
    let mut unasked = response(&q); unasked["profile"] = json!("claude");
    assert!(Report::parse(unasked, &q, "codex-lab").is_err());
    let mut noisy = response(&q); noisy["summary"] = json!("private task text");
    assert!(Report::parse(noisy, &q, "codex-lab").is_err());
}

#[test]
fn another_agent_is_named_in_the_question_and_in_the_answer() {
    assert!(serde_json::to_value(query()).unwrap().get("profile").is_none(), "an older node rejects the field");
    let mut q = query();
    q.profile = Some("claude".into());
    assert_eq!(serde_json::to_value(&q).unwrap()["profile"], "claude");
    assert!(Report::parse(response(&q), &q, "codex-lab").is_err(), "an answer about Codex");
    let mut answer = response(&q);
    answer["profile"] = json!("claude");
    let shown = Report::parse(answer, &q, "codex-lab").unwrap().display("run-id", "challenge", "builder");
    assert!(shown.contains("Claude · sesión work") && shown.contains("versión de Claude: disponible") && !shown.contains("Codex"), "{shown}");
}

#[test]
fn missing_or_wrong_machine_and_profile_are_not_ready() {
    let q = query();
    assert!(Report::parse(response(&q), &q, "other-machine").is_err());
    let mut wrong = response(&q); wrong["model"] = json!("other-model");
    assert!(Report::parse(wrong, &q, "codex-lab").is_err());
}
