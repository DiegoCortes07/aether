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
    let p = Project::new(std::env::temp_dir(), Profile::parse(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cloud/git-only.json"))).unwrap());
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
    let p = Project::new(std::env::temp_dir(), Profile::parse(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cloud/git-only.json"))).unwrap());
    let plan = Plan {
        project: p, action: Action::Publish, names: vec!["one".into()],
        rows: vec![Delivery { branch:"one".into(), sha:"e".repeat(40), summary:"summary".into(),
            checks: vec![], pending: vec![], published:false }],
        origin: Some("https://github.com/DiegoCortes07/aether".into()), download: None, platform: None, doubts: vec![],
    };
    assert!(plan.summary().contains("DiegoCortes07/aether"));
    assert!(plan.details().contains(&"e".repeat(40)));
    assert!(plan.details().contains("gh"));
    assert!(!plan.danger().is_empty());
}

#[test]
fn a_long_scope_is_shown_whole_and_each_command_keeps_its_arguments_apart() {
    let mut p = Project::new(std::env::temp_dir(), Profile::parse(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cloud/git-only.json"))).unwrap());
    p.profile.platforms[0].test = vec![vec!["tool".into(), "two words".into()], vec!["tool".into(), "x".repeat(2048)], vec!["last".into(), "y".repeat(2048)]];
    let plan = Plan { project: p, action: Action::Dispatch, names: vec![], rows: vec![], origin: None, download: None, platform: None,
        doubts: vec!["The agent says it is not ready.".into()] };
    let details = plan.details();
    assert!(details.contains(r#"["tool","two words"]"#), "{details}");
    let parts = plan.parts();
    assert!(parts.len() > 2, "{}", parts.len());
    assert!(parts.iter().all(|part| part.text.chars().count() <= PART_CHARS));
    let shown: String = parts[1..].iter().map(|part| part.text.as_str()).collect();
    let bare = |text: &str| text.replace('\n', "");
    assert_eq!(bare(&shown), bare(&details), "nothing approved is left out of the card");
    assert!(shown.contains("not ready"));
}
