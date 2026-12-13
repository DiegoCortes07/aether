use super::missions::{MissionComparison, MAX_MISSION_COMPARISONS, MAX_MISSIONS};
use super::*;

fn brief(id: &str, created_ms: u64, objective: &str) -> MissionBrief {
    MissionBrief {
        id: id.into(), created_ms, slug: "fix-it".into(), branch: format!("aether/fix-it-{id}"),
        worktree: r"C:\w\repo-worktrees\fix-it".into(), objective: objective.into(), why: Some("Dispatch is refused".into()),
    }
}

#[test]
fn a_recorded_mission_survives_a_reopen_and_keeps_its_first_row() {
    let dir = std::env::temp_dir().join(format!("agent-radar-missions-test-{}", uuid::Uuid::new_v4()));
    let path = dir.join(DB_FILE);
    {
        let m = Memory::open(&path).unwrap();
        assert!(m.mission_briefs().is_empty(), "no mission recorded is no rows");
        m.mission_brief_save(&brief("abc123", 1, "Fix the retry")).unwrap();
        // The same mission again never replaces what was recorded at its launch.
        m.mission_brief_save(&brief("abc123", 2, "something else")).unwrap();
    }
    let reopened = Memory::open(&path).unwrap();
    assert_eq!(reopened.mission_briefs(), vec![brief("abc123", 1, "Fix the retry")]);
    drop(reopened);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_the_newest_missions_are_kept_newest_first_and_clear_forgets_them() {
    let m = Memory::open_in_memory().unwrap();
    for i in 0..(MAX_MISSIONS as u64 + 6) { m.mission_brief_save(&brief(&format!("{i:06x}"), 10 + i, "t")).unwrap(); }
    let kept = m.mission_briefs();
    assert_eq!(kept.len(), MAX_MISSIONS);
    assert_eq!(kept[0].id, format!("{:06x}", MAX_MISSIONS + 5), "newest first");
    assert_eq!(kept[MAX_MISSIONS - 1].id, format!("{:06x}", 6), "the six oldest went");
    m.clear().unwrap();
    assert!(m.mission_briefs().is_empty());
}

fn comparison(ids: [&str; 2]) -> MissionComparison {
    MissionComparison {
        ids: [ids[0].into(), ids[1].into()],
        models: ["claude-sonnet".into(), "gpt-5".into()],
        acceptance: "Both candidates satisfy the requested behavior.".into(),
        base: "0123456789abcdef".into(),
    }
}

#[test]
fn comparison_record_survives_reopen_and_is_visible_only_after_a_brief_is_saved() {
    let dir = std::env::temp_dir().join(format!("agent-radar-comparison-test-{}", uuid::Uuid::new_v4()));
    let path = dir.join(DB_FILE);
    {
        let m = Memory::open(&path).unwrap();
        let pair = comparison(["pair001", "pair002"]);
        m.reserve_comparison(&pair).unwrap();
        assert!(m.mission_comparisons().is_empty(), "a reservation alone does not imply a successfully retained launch");
        m.mission_brief_save(&brief("pair002", 1, "same recorded assignment")).unwrap();
    }
    let reopened = Memory::open(&path).unwrap();
    assert_eq!(reopened.mission_comparisons(), vec![comparison(["pair001", "pair002"])]);
    reopened.clear().unwrap();
    assert!(reopened.mission_comparisons().is_empty(), "clear removes comparison associations too");
    drop(reopened);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn comparison_record_rejects_reused_mission_ids_and_never_groups_by_similar_text() {
    let m = Memory::open_in_memory().unwrap();
    m.reserve_comparison(&comparison(["pair001", "pair002"])).unwrap();
    assert!(m.reserve_comparison(&comparison(["pair003", "pair002"])).is_err(), "a mission id cannot belong to two pairs");
    m.mission_brief_save(&brief("pair900", 1, "same recorded assignment")).unwrap();
    assert!(m.mission_comparisons().is_empty(), "identical task text is not a durable comparison link");
    assert!(m.reserve_comparison(&comparison(["pair900", "pair004"])).is_err(), "existing mission briefs reserve their ids");
    assert!(m.reserve_comparison(&comparison(["pair005", "pair005"])).is_err(), "a pair needs two distinct mission ids");
}

#[test]
fn comparison_record_storage_is_bounded_and_allows_missing_acceptance_criteria() {
    let m = Memory::open_in_memory().unwrap();
    for i in 0..(MAX_MISSION_COMPARISONS + 5) {
        let mut pair = comparison([&format!("a{i:04}"), &format!("b{i:04}")]);
        pair.acceptance.clear();
        m.reserve_comparison(&pair).unwrap();
    }
    let count: i64 = m.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM aether_mission_comparisons", [], |r| r.get(0)).unwrap();
    assert_eq!(count as usize, MAX_MISSION_COMPARISONS);
    assert!(m.mission_comparisons().is_empty(), "reservations without a retained launch brief are not exposed");
}
