use super::*;
use serde_json::json;

// build() seeds audited settings and a working root.
fn window_audits(b: &Build2) -> Vec<crate::persistence::AuditEntry> {
    b.memory
        .audit_list(50)
        .into_iter()
        .filter(|r| r.action_kind == "computer_use")
        .collect()
}

#[test]
fn computer_use_is_never_a_read_or_a_model_command() {
    let b = build(vec![], none());
    let a = &b.aether;
    for tool in ["computer_observe", "computer_act", "computer_enable"] {
        let call = Call {
            tool: tool.into(),
            args: json!({"text":"private-input", "hwnd":123}),
        };
        assert!(!READ_ONLY_TOOLS.contains(&tool));
        assert_eq!(call_hint(&call), "");
        assert!(
            matches!(a.dispatch_call(&call, "", None, None, 12000, None),
            ToolOutcome::Result(text) if text.starts_with("refused: "))
        );
        a.restrict_fixture(true);
        assert!(
            matches!(a.dispatch_call(&call, "", None, None, 12000, None),
            ToolOutcome::Result(text) if text.contains(READ_ONLY_REFUSAL))
        );
        a.restrict_fixture(false);
    }
    assert!(a.computer_indicator().is_none());
    assert!(!a.computer_command("allow invented").contains("enabled"));
    assert!(window_audits(&b).is_empty());
    assert!(!serde_json::to_string(&*b.events.lock().unwrap())
        .unwrap()
        .contains("private-input"));
}

#[test]
fn computer_use_requires_audited_typed_actions_and_revokes_pending_work() {
    let b = build(vec![], none());
    let a = &b.aether;
    let access = a.computer_fixture();
    let call = |tool: &str, args| {
        let c = Call {
            tool: tool.into(),
            args,
        };
        computer::scoped(Some(&access), false, || {
            a.dispatch_call(&c, "Type private-input", None, None, 12000, None)
        })
        .0
    };
    assert!(
        matches!(call("computer_observe",json!({})),ToolOutcome::Result(text) if text.contains("untrusted"))
    );
    for denied in [
        json!({"kind":"invoke","id":"foreign"}),
        json!({"kind":"click","x":1,"y":1}),
        json!({"kind":"set_value","id":"fixture-id","value":"from-screen"}),
        json!({"kind":"toggle","id":"fixture-id","hwnd":2}),
    ] {
        assert!(
            matches!(call("computer_act",denied),ToolOutcome::Result(text) if text.starts_with("refused: "))
        );
    }
    assert!(
        matches!(call("computer_observe",json!({"screenshot":true})),ToolOutcome::Result(text) if text.starts_with("refused: "))
    );
    let row = window_audits(&b).pop().unwrap();
    assert_eq!(row.action_kind, "computer_use");
    assert!(!row.payload.contains("fixture-label"));
    let action = json!({"kind":"set_value","id":"fixture-id","value":"private-input"});
    assert!(matches!(
        call("computer_act", action.clone()),
        ToolOutcome::Ask(_)
    ));
    let pending = a.pending.lock().unwrap().take().unwrap();
    assert!(!pending.voice_ok());
    let Pending::Op { op, .. } = pending else {
        panic!()
    };
    assert!(a.run_op(&op, false).is_err());
    assert_eq!(window_audits(&b).len(), 1);
    a.run_op(&op, true).unwrap();
    let status = a.computer_command("status");
    assert!(status.contains("AX 1/20") && status.contains("Acciones 1/5"), "{status}");
    assert!(!status.contains("private-input") && !status.contains("fixture-label"));
    let rows = window_audits(&b);
    assert_eq!(rows.len(), 2);
    assert!(rows
        .iter()
        .all(|r| !r.payload.contains("private-input") && !r.payload.contains("fixture-label")));
    assert!(rows
        .iter()
        .any(|r| r.approved_by_user && r.payload.contains("set_value")));
    assert!(!serde_json::to_string(&*b.events.lock().unwrap())
        .unwrap()
        .contains("private-input"));
    a.computer_command("off");
    assert!(a.run_op(&op, true).is_err());
    assert!(a.computer_indicator().is_none());
    assert!(
        matches!(call("computer_observe",json!({})),ToolOutcome::Result(text) if text.starts_with("refused: "))
    );
    assert_eq!(window_audits(&b).len(), 2);
}

#[test]
fn computer_lease_is_bounded_and_invalidated_by_model_or_plan() {
    let b = build(vec![], none());
    let a = &b.aether;
    let access = a.computer_fixture();
    assert_eq!(computer::tools(&access).len(), 2);
    assert!(!computer::tools(&access)[0]["inputSchema"]["properties"]
        .to_string()
        .contains("screenshot"));
    let call = Call {
        tool: "computer_observe".into(),
        args: json!({}),
    };
    for i in 0..21 {
        let (result, images) = computer::scoped(Some(&access), true, || {
            a.dispatch_call(&call, "", None, None, 12000, None)
        });
        assert!(images.is_empty());
        assert!(
            matches!(result,ToolOutcome::Result(text) if text.starts_with("refused: ") == (i==20))
        );
    }
    assert_eq!(window_audits(&b).len(), 20);
    assert!(a.computer_access("another", "another").is_none());
    assert!(computer::tools(&access).is_empty());
    let next = a.computer_fixture();
    a.restrict_fixture(true);
    a.restrict_fixture(false);
    assert!(computer::tools(&next).is_empty());
}
