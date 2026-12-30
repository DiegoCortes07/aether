use super::*;

#[test]
fn reject_a_whole_bad_page_without_consuming_the_cursor() {
    let step = json!({"kind":"runs", "text":"ok"});
    for bad in [
        json!({"steps":[], "next":9,"more":false}),
        json!({"steps":[], "next":10,"more":true}),
        json!({"steps":[step], "next":10,"more":false}),
        json!({"steps":[step,{"kind":"prompt","text":"x"}], "next":11,"more":false}),
        json!({"steps":[{"kind":"runs","text":"x".repeat(6001)}], "next":11,"more":false}),
        json!({"steps":vec![step.clone();129], "next":11,"more":false}),
        json!({"steps":vec![json!({"kind":"runs","text":"a".repeat(6000)});100], "next":11,"more":false}),
        json!({"steps":[step], "next":11,"more":false,"session":"other"}),
    ] {
        assert!(Page::checked(bad, 10).is_none());
    }
    let full = json!({"steps":vec![step;128], "next":11,"more":true});
    assert!(Page::checked(full, 10).is_some());
    let wide = json!({"steps":[{"kind":"prints","text":"á".repeat(6000)}], "next":12,"more":false});
    assert!(Page::checked(wide, 11).is_some());
}

#[test]
fn feed_announces_session_start_and_error_turn_end_even_when_steps_are_unavailable() {
    let (cloud, mut db) = crate::aether::compute::auto::tests::lab(crate::aether::compute::auto::tests::VM);
    let repo = Checkout::new(&crate::aether::workspace::SystemRunner, &cloud.pc);
    let work = Work::agent(Some("codex"), "Revisa").unwrap();
    let plan = cloud.with(|io| prepare(&mut db, &repo, &cloud.project, &work, None, io)).unwrap();
    let mut r = cloud.with(|io| launch(&mut db, &repo, &plan, io)).unwrap();

    let store = EventStore::new(64);
    let mut feed = Feed::with_steps(&store, &cloud.pc, true);
    feed.announce(&r, &|| 1_000);
    // Query::Steps fails (not implemented in mock / network error), yet SessionStart is already recorded.
    let failing = |_: &Path, _: &Machine, _: &Value| -> Result<Value, String> { Err("remote outcome unknown".into()) };
    feed.poll(&db, &r, &|| 2_000, &failing);
    r.phase = Phase::Ended;
    r.outcome = Some(Outcome::Failed);
    feed.finish(&db, &r, &|| 3_000, &failing);

    let events = store.snapshot();
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0].kind, Kind::SessionStart);
    assert_eq!(events[0].session_id, format!("cloud-{}", r.id()));
    assert_eq!(events[1].kind, Kind::TurnEnd);
    assert_eq!(events[1].status, Some(Status::Error));
}
