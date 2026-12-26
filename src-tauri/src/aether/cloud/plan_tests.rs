use super::*;
use serde_json::json;

#[test]
fn the_model_cannot_supply_proof_credentials_or_a_new_target() {
    for data in [json!({"action":"promote","candidate":"ok"}), json!({"action":"refresh","token":"x"}),
        json!({"action":"main_pr","target":"main"}), json!({"action":"dispatch","commands":["test"]}),
        json!({"action":"merge_main"}), json!({"action":"approve"})]
    {
        assert!(serde_json::from_value::<Request>(data).is_err());
    }
}

#[test]
fn remote_approval_is_separate_and_a_target_is_never_a_source() {
    let p = Project::new(std::env::temp_dir(), Profile::parse(include_str!("../../../../.aether/cloud.json")).unwrap());
    assert!(!Action::Queue.remote(&p));
    assert!(!Action::Wait.remote(&p));
    assert!(!Action::Enable.remote(&p));
    for action in [Action::Publish, Action::Refresh, Action::Dispatch, Action::Review, Action::Retry,
        Action::Download, Action::Promote, Action::MainPr] {
        assert!(action.remote(&p));
    }
    assert!(!p.profile.source("develop"));
    assert!(!p.profile.source("main"));
    assert!(p.profile.source("aether/feature"));
    assert!(p.active_batch().is_err());
    assert!(p.release().is_err());
}

#[test]
fn approval_card_identifies_every_outgoing_commit_and_destination() {
    let p = Project::new(std::env::temp_dir(), Profile::parse(include_str!("../../../../.aether/cloud.json")).unwrap());
    let plan = Plan {
        project: p, action: Action::Publish, names: vec!["one".into()],
        rows: vec![Delivery { branch:"one".into(), sha:"e".repeat(40), summary:"summary".into(),
            checks: vec![], pending: vec![], published:false }],
        origin: Some("https://github.com/DiegoCortes07/aether".into()), download: None, platform: None,
    };
    assert!(plan.summary().contains("DiegoCortes07/aether"));
    assert!(plan.details().contains(&"e".repeat(40)));
    assert!(plan.details().contains("gh"));
    assert!(!plan.danger().is_empty());
}
