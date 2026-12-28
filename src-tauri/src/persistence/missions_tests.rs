use super::missions::{MissionComparison, MissionStage, MAX_MISSION_COMPARISONS, MAX_MISSIONS};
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
fn an_intent_saved_before_a_failed_launch_remains_not_started() {
    let memory = Memory::open_in_memory().unwrap();
    let intent = brief("abc124", 100, "Fix the retry");
    memory.mission_reserve(&intent).unwrap();
    let (briefs, stages) = memory.mission_roster();
    assert_eq!(briefs, vec![intent]);
    assert!(stages.is_empty(), "a durable intent without a launch checkpoint has no started host or time");
}

#[test]
fn reservation_rejects_an_existing_id_without_breaking_idempotent_brief_saves() {
    let memory = Memory::open_in_memory().unwrap();
    let original = brief("abc126", 100, "first intent");
    memory.mission_brief_save(&original).unwrap();
    memory.mission_brief_save(&brief("abc126", 200, "replacement")).unwrap();
    assert!(memory.mission_reserve(&brief("abc126", 300, "would reuse old id")).is_err());
    assert_eq!(memory.mission_briefs(), vec![original]);
    assert!(memory.mission_roster().1.is_empty());
}

#[test]
fn launch_keeps_creation_time_and_waits_for_the_watcher_before_recording_host_start() {
    let memory = Memory::open_in_memory().unwrap();
    let intent = brief("abc125", 100, "Fix the retry");
    memory.mission_reserve(&intent).unwrap();
    memory.mission_launch_save(&intent, "terminal-7", "codex").unwrap();
    let (_, stages) = memory.mission_roster();
    assert_eq!(stages[0].created_ms, 100);
    assert_eq!(stages[0].host_started_ms, None, "spawn success is not watcher-observed PTY start");
    memory.mission_stage_save(&MissionStage {
        id: intent.id.clone(), created_ms: intent.created_ms, hosted: "terminal-7".into(),
        program: "codex".into(), host_started_ms: Some(150), phase: crate::aether::mission_card::Phase::Started, observed_ms: 200,
    }).unwrap();
    let (_, stages) = memory.mission_roster();
    let stage = &stages[0];
    assert_eq!((stage.id.as_str(), stage.created_ms, stage.hosted.as_str(), stage.host_started_ms), ("abc125", 100, "terminal-7", Some(150)));
    assert_eq!(stage.observed_ms, 200);
}

#[test]
fn stage_checkpoints_survive_reopening_but_not_rebinding_or_forgetting_a_mission() {
    use crate::aether::mission_card::Phase;
    let dir = std::env::temp_dir().join(format!("agent-radar-stages-test-{}", uuid::Uuid::new_v4()));
    let path = dir.join(DB_FILE);
    let mission = brief("abc123", 100, "Fix the retry");
    let reading = MissionStage {
        id: "abc123".into(), created_ms: 100, hosted: "original".into(), program: "codex".into(),
        host_started_ms: Some(90), phase: Phase::Verifying, observed_ms: 200,
    };
    {
        let memory = Memory::open(&path).unwrap();
        memory.mission_launch_save(&mission, "original", "codex").unwrap();
        let (_, stages) = memory.mission_roster();
        assert_eq!(stages[0].phase, Phase::Launched);
        assert_eq!(stages[0].host_started_ms, None);
        memory.mission_stage_save(&reading).unwrap();
    }
    let memory = Memory::open(&path).unwrap();
    memory.mission_launch_save(&brief("abc123", 300, "new task"), "other", "agy").unwrap();
    let newer = MissionStage { phase: Phase::Working, observed_ms: 300, ..reading.clone() };
    for wrong in [
        MissionStage { hosted: "other".into(), ..newer.clone() },
        MissionStage { program: "agy".into(), ..newer.clone() },
        MissionStage { host_started_ms: Some(250), ..newer.clone() },
        MissionStage { created_ms: 300, ..newer.clone() },
        MissionStage { observed_ms: 150, ..newer },
    ] {
        memory.mission_stage_save(&wrong).unwrap();
    }
    let (briefs, stages) = memory.mission_roster();
    assert_eq!(briefs, vec![mission]);
    assert_eq!(stages, vec![reading.clone()]);
    memory.clear().unwrap();
    memory.mission_stage_save(&reading).unwrap();
    assert!(memory.mission_roster().1.is_empty());
    memory.mission_brief_save(&brief("abc123", 100, "legacy brief")).unwrap();
    assert!(memory.mission_roster().1.is_empty(), "clearing must remove the checkpoint too");
    drop(memory);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_the_newest_missions_are_kept_newest_first_and_clear_forgets_them() {
    let m = Memory::open_in_memory().unwrap();
    for i in 0..(MAX_MISSIONS as u64 + 6) {
        m.mission_launch_save(&brief(&format!("{i:06x}"), 10 + i, "t"), &format!("host-{i}"), "agy").unwrap();
    }
    let (_, stages) = m.mission_roster();
    assert_eq!(stages.len(), MAX_MISSIONS);
    assert_eq!(stages.last().unwrap().hosted, "host-6");
    let count: i64 = m.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM aether_mission_stages", [], |r| r.get(0)).unwrap();
    assert_eq!(count, MAX_MISSIONS as i64);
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

#[test]
fn launch_identity_query_omits_prompts_and_does_not_treat_failed_reads_as_idle() {
    let memory = Memory::open_in_memory().unwrap();
    let intent = brief("abc130", 100, "private task");
    memory.mission_reserve(&intent).unwrap();
    memory.mission_launch_save(&intent, "terminal-11", "codex").unwrap();
    let (briefs, stages) = memory.mission_owners().unwrap();
    assert_eq!(briefs.len(), 1);
    assert_eq!(briefs[0].worktree, intent.worktree);
    assert!(briefs[0].objective.is_empty() && briefs[0].why.is_none());
    assert_eq!(stages, memory.mission_roster().1);
    memory.conn.lock().unwrap().execute("DROP TABLE aether_mission_stages", []).unwrap();
    assert!(memory.mission_owners().is_err());
    assert_eq!(memory.mission_roster(), (vec![], vec![]), "legacy UI remains best effort");
}
