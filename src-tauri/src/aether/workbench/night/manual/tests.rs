use super::*;

#[test]
fn retry_binds_exact_ordered_candidates_and_destination() {
    let mut a = Attempt {
        id: "a".into(),
        track: "F1".into(),
        head: Some("1".repeat(40)),
        ..Default::default()
    };
    let commit = "2".repeat(40);
    let receipt = intent("main", "base", &[a.clone()], &commit);
    let retry = |branch: &str, attempts: &[Attempt]| resume(&receipt, branch, "base", attempts);
    assert_eq!(retry("main", &[a.clone()]).unwrap(), commit);
    assert!(retry("main", &[]).is_err());
    assert!(retry("other", &[a.clone()]).is_err());
    a.track = "F2".into();
    assert!(retry("main", &[a.clone()]).is_err());
    a.track = "F1".into();
    a.head = Some("3".repeat(40));
    assert!(retry("main", &[a]).is_err());
}

#[test]
fn diff_requires_one_explicit_track() {
    assert!(diff_choice("F1,F2").is_err());
    assert!(diff_choice("F1@abc").is_ok());
}
