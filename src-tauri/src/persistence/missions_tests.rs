use super::missions::MAX_MISSIONS;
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
