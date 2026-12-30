use super::*;

#[test]
fn journals_independent_runs_with_ordered_outcomes_and_current_step_notes_after_reopening() {
    let path = std::env::temp_dir().join(format!("radar-live-journal-{}.db", uuid::Uuid::new_v4()));
    let first;
    let second;
    {
        let writer = Memory::open(&path).unwrap();
        assert_eq!(writer.live_data_dir().as_deref(), path.parent());
        assert!(writer.live_run(None).unwrap().is_none());

        first = writer
            .live_run_start(
                "Inspect dashboard navigation",
                "TUI",
                &[("Move to Dashboard", "press"), ("See Dashboard", "expect")],
            )
            .unwrap();
        let initial = writer.live_run(Some(first)).unwrap().unwrap();
        assert_eq!(initial.header.objective, "Inspect dashboard navigation");
        assert_eq!(initial.header.target, "TUI");
        assert!(initial.header.started_at > 0);
        assert!(initial.header.finished_at.is_none());
        assert!(initial.header.current_step.is_none());
        assert_eq!(initial.steps[0].outcome, "pending");

        writer
            .live_run_step(first, 0, LiveStepOutcome::Running)
            .unwrap();
        let spectator = Memory::open(&path).unwrap();
        let running = spectator.live_run(Some(first)).unwrap().unwrap();
        assert_eq!(running.header.current_step, Some(0));
        assert_eq!(running.steps[0].outcome, "running");
        assert!(running.steps[0].started_at.is_some());
        assert!(running.steps[0].finished_at.is_none());
        assert!(running.summary().contains("Current: 1/2 (last recorded)"));
        assert_eq!(
            spectator
                .live_run_note(first, "Lag before navigation")
                .unwrap()
                .step,
            Some(0)
        );
        writer
            .live_run_step(first, 0, LiveStepOutcome::KeySent)
            .unwrap();

        writer
            .live_run_step(first, 1, LiveStepOutcome::Running)
            .unwrap();
        writer
            .live_run_step(first, 1, LiveStepOutcome::Failed("dashboard not observed"))
            .unwrap();
        writer.live_run_finish(first).unwrap();
        second = writer
            .live_run_start("Check loading", "web", &[("Load page", "goto")])
            .unwrap();
        writer
            .live_run_step(second, 0, LiveStepOutcome::Running)
            .unwrap();
        writer
            .live_run_step(second, 0, LiveStepOutcome::Passed)
            .unwrap();
        writer.live_run_finish(second).unwrap();
        let note = spectator
            .live_run_note(first, "Make the heading clearer")
            .unwrap();
        assert_eq!(note.step, Some(1));
        assert!(note.created_at >= running.header.started_at);
    }

    {
        let reopened = Memory::open(&path).unwrap();
        let recent = reopened.live_recent_runs(10).unwrap();
        assert_eq!(
            recent.iter().map(|r| r.id).collect::<Vec<_>>(),
            [second, first]
        );
        let latest = reopened.live_run(None).unwrap().unwrap();
        assert_eq!(latest.header.id, second);
        assert_eq!(latest.steps[0].outcome, "passed");
        assert!(latest.notes.is_empty());
        let run = reopened.live_run(Some(first)).unwrap().unwrap();
        assert!(run.header.finished_at.unwrap() >= run.header.started_at);
        assert_eq!(run.steps[0].label, "Move to Dashboard");
        assert_eq!(run.steps[0].action, "press");
        assert_eq!(run.steps[0].outcome, "key_sent");
        assert_eq!(run.steps[1].outcome, "failed");
        assert!(run.steps[1].finished_at.is_some());
        assert_eq!(
            run.steps[1].reason.as_deref(),
            Some("dashboard not observed")
        );
        assert_eq!(run.notes[0].step, Some(0));
        assert_eq!(run.notes[0].text, "Lag before navigation");
        assert_eq!(run.notes[1].step, Some(1));
        assert_eq!(run.notes[1].text, "Make the heading clearer");
        let summary = run.summary();
        assert!(summary.contains("Finished: 0 passed, 1 keys sent, 1 failed"));
        for item in [
            "Inspect dashboard navigation",
            "dashboard not observed",
            "Lag before navigation",
            "Make the heading clearer",
        ] {
            assert!(summary.contains(item));
        }
        assert!(reopened.live_run(Some(second + 1)).unwrap().is_none());
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn live_journal_preserves_user_punctuation_and_line_breaks_after_reopen() {
    let path = std::env::temp_dir().join(format!("live-note-{}.db", uuid::Uuid::new_v4()));
    let quoted = "🧪 Cambiar \"Buscar\" por 'Filtrar'.\nSegunda línea.";
    let id = {
        let memory = Memory::open(&path).unwrap();
        let id = memory
            .live_run_start("Revisar", "document", &[("Leer", "review")])
            .unwrap();
        let note = memory.live_run_note(id, quoted).unwrap();
        assert_eq!(note.step, None);
        id
    };
    let stored = Memory::open(&path)
        .unwrap()
        .live_run(Some(id))
        .unwrap()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(stored.notes[0].text, quoted);
}

#[test]
fn live_journal_redacts_before_storage_and_refuses_notes_past_the_bound() {
    let memory = Memory::open_in_memory().unwrap();
    assert!(memory.live_data_dir().is_none());
    let id = memory
        .live_run_start(
            "Inspect http://localhost:3000/home?q=hiddenquery#hiddenfragment",
            "web",
            &[("Open page", "goto"), ("Check error", "expect_text")],
        )
        .unwrap();
    memory
        .live_run_step(id, 0, LiveStepOutcome::Running)
        .unwrap();
    memory
        .live_run_step(id, 0, LiveStepOutcome::Failed("password=hiddenpassword"))
        .unwrap();
    let note = memory
        .live_run_note(id, concat!("Unexpected redirect to [page](https://name:", "hiddenuserinfo@localhost:3000/home?foo=otherquery); api_key=hiddenkey\nSpacing bad"))
        .unwrap();
    assert_eq!(note.step, Some(0));
    assert!(memory.live_run_note(id, " \n ").is_err());
    assert!(memory
        .live_run_note(id, &"oversized ".repeat(1_000))
        .is_err());
    for i in 1..20 {
        memory
            .live_run_note(id, &format!("Finding number {i}"))
            .unwrap();
    }
    assert!(memory
        .live_run_note(id, "This must not overwrite an earlier note")
        .is_err());

    let summary = memory.live_run(Some(id)).unwrap().unwrap().summary();
    for unsafe_value in [
        "hiddenquery",
        "hiddenfragment",
        "hiddenpassword",
        "hiddenuserinfo",
        "otherquery",
        "hiddenkey",
    ] {
        assert!(!summary.contains(unsafe_value), "{unsafe_value} leaked");
        assert!(
            !note.text.contains(unsafe_value),
            "{unsafe_value} leaked in the note result"
        );
    }
    assert!(summary.contains("http://localhost:3000/home"));
    assert!(summary.contains("Spacing bad"));
    assert!(summary.contains("Finding number 19"));
    assert_eq!(memory.live_run(Some(id)).unwrap().unwrap().notes.len(), 20);
    assert!(memory
        .live_run_note(id + 1, "Don't attach to another run")
        .is_err());
}

#[test]
fn finish_only_marks_unresolved_steps_and_preserves_the_last_attempted_step() {
    let memory = Memory::open_in_memory().unwrap();
    let id = memory
        .live_run_start(
            "Inspect app",
            "TUI",
            &[("A", "expect"), ("B", "expect"), ("C", "expect")],
        )
        .unwrap();
    memory
        .live_run_step(id, 0, LiveStepOutcome::Running)
        .unwrap();
    memory
        .live_run_step(id, 0, LiveStepOutcome::Passed)
        .unwrap();
    assert!(memory
        .live_run_step(id, 2, LiveStepOutcome::Running)
        .is_err());
    memory
        .live_run_step(id, 1, LiveStepOutcome::Running)
        .unwrap();
    memory.live_run_finish(id).unwrap();
    assert!(memory
        .live_run_step(id, 1, LiveStepOutcome::Passed)
        .is_err());
    assert_eq!(
        memory.live_run_note(id, "Stopped at B").unwrap().step,
        Some(1)
    );

    let run = memory.live_run(Some(id)).unwrap().unwrap();
    assert_eq!(run.steps[0].outcome, "passed");
    assert_eq!(run.steps[1].outcome, "failed");
    assert!(run.steps[1]
        .reason
        .as_deref()
        .unwrap()
        .contains("worker stopped"));
    assert_eq!(run.steps[2].outcome, "failed");
    assert!(run.steps[2].started_at.is_none());
}

#[test]
fn explicit_memory_clear_wipes_live_notes_without_reusing_a_workers_run_id() {
    let memory = Memory::open_in_memory().unwrap();
    let id = memory
        .live_run_start("Check app", "TUI", &[("First step", "expect")])
        .unwrap();
    memory
        .live_run_step(id, 0, LiveStepOutcome::Running)
        .unwrap();
    memory
        .live_run_note(id, "Delete this personal note")
        .unwrap();

    memory.clear().unwrap();
    assert!(memory.live_recent_runs(20).unwrap().is_empty());
    let conn = memory.conn.lock().unwrap();
    for table in ["live_test_notes", "live_test_steps", "live_test_runs"] {
        let rows: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "clear left rows in {table}");
    }
    drop(conn);

    let replacement = memory
        .live_run_start("Another check", "TUI", &[("First step", "expect")])
        .unwrap();
    assert!(replacement > id);
    assert!(memory
        .live_run_step(id, 0, LiveStepOutcome::Passed)
        .is_err());
    assert!(memory.live_run_finish(id).is_err());
    assert!(memory
        .live_run_note(id, "This belongs to the wiped run")
        .is_err());
    let still_pending = memory.live_run(Some(replacement)).unwrap().unwrap();
    assert_eq!(still_pending.steps[0].outcome, "pending");
    assert!(still_pending.header.finished_at.is_none());
    assert!(still_pending.notes.is_empty());
}

#[test]
fn successful_capture_persists_only_its_generated_basename_on_a_screenshot_step() {
    let memory = Memory::open_in_memory().unwrap();
    let id = memory
        .live_run_start(
            "Inspect page",
            "web",
            &[("Open page", "goto"), ("Capture page", "screenshot")],
        )
        .unwrap();
    let basename = "live-test-550e8400-e29b-41d4-a716-446655440000.png";
    memory
        .live_run_step(id, 0, LiveStepOutcome::Running)
        .unwrap();
    assert!(memory
        .live_run_step(id, 0, LiveStepOutcome::Captured(basename))
        .is_err());
    memory
        .live_run_step(id, 0, LiveStepOutcome::Passed)
        .unwrap();
    memory
        .live_run_step(id, 1, LiveStepOutcome::Running)
        .unwrap();
    for invalid in [
        "foo.png".into(),
        format!("../{basename}"),
        format!("C:\\private\\{basename}"),
    ] {
        assert!(memory
            .live_run_step(id, 1, LiveStepOutcome::Captured(&invalid))
            .is_err());
    }
    memory
        .live_run_step(id, 1, LiveStepOutcome::Captured(basename))
        .unwrap();
    memory.live_run_finish(id).unwrap();
    let run = memory.live_run(Some(id)).unwrap().unwrap();
    assert_eq!(run.steps[1].outcome, "passed");
    assert_eq!(run.steps[1].reason, Some(format!("Captura: {basename}")));
    assert!(run.summary().contains("Finished: 2 passed"));
}
