use super::*;
use crate::away::Row;

const T0: u64 = 1_800_000_000_000;
const MIN: u64 = 60_000;

fn row(id: &str, kind: RowKind, agent: &str, folder: &str) -> Row {
    Row {
        id: id.into(), kind, ts: T0, agent: agent.into(), folder: folder.into(), subject: String::new(), count: None,
        files: None, turns: None, resolved: false, from_storage: false,
    }
}

fn report(rows: Vec<Row>, more: usize) -> AwayReport { AwayReport { rows, more, partial: false } }

fn name(agent: &str) -> String {
    let mut chars = agent.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// bandeja-riel-orbita S15, L18 («2, me sirve»): a look `GAP_MS` or more after the last one is a return, and only then
/// is the observer asked, since the last look; a shorter pause asks nothing.
#[test]
fn only_a_look_ten_minutes_or_more_after_the_last_asks_what_happened_since_it() {
    set_saved(Some(T0));
    let mut watch = Watch::start(T0 + 2 * MIN);
    assert!(watch.take().is_none(), "two minutes is not away");
    answer_next(report(vec![row("error:s1", RowKind::Red, "claude", "web")], 0));
    watch.look(T0 + 11 * MIN);
    assert!(watch.take().is_none(), "nine minutes after the last look is not away either");
    watch.look(T0 + 21 * MIN);
    let (since, got) = watch.take().expect("ten minutes after the last look is a return");
    assert_eq!((since, got.rows.len()), (T0 + 11 * MIN, 1));
    assert!(watch.take().is_none(), "the answer is taken once");
}

/// S15: Aether's start is a return when the saved last look is old enough; the very first start has nothing to compare
/// with and asks nothing.
#[test]
fn the_start_is_a_return_after_a_saved_look_long_enough_ago_and_the_first_start_is_not() {
    set_saved(Some(T0));
    answer_next(report(vec![row("error:s1", RowKind::Red, "claude", "")], 0));
    let mut watch = Watch::start(T0 + 30 * MIN);
    assert_eq!(watch.take().map(|(since, _)| since), Some(T0), "the time with Aether closed counts");
    assert_eq!(saved_for_tests(), Some(T0 + 30 * MIN), "the start is a look, written at once");

    set_saved(None);
    answer_next(report(vec![row("error:s1", RowKind::Red, "claude", "")], 0));
    let mut first = Watch::start(T0);
    assert!(first.take().is_none(), "never looked: nothing to compare with");
}

/// S15: the last look is written at most once a minute while the user works, and at once when the user leaves (the
/// focus lost, Aether quits), so the next return counts from there.
#[test]
fn the_last_look_is_saved_once_a_minute_while_working_and_at_once_on_leaving() {
    set_saved(None);
    let mut watch = Watch::start(T0);
    watch.look(T0 + 30_000);
    assert_eq!(saved_for_tests(), Some(T0), "half a minute later nothing is written");
    watch.look(T0 + MIN);
    assert_eq!(saved_for_tests(), Some(T0 + MIN));
    watch.leave(T0 + MIN + 5_000);
    assert_eq!(saved_for_tests(), Some(T0 + MIN + 5_000), "leaving writes at once");
    answer_next(report(vec![row("error:s1", RowKind::Red, "claude", "")], 0));
    watch.look(T0 + MIN + 5_000 + GAP_MS);
    assert_eq!(watch.take().map(|(since, _)| since), Some(T0 + MIN + 5_000), "away since the focus was lost");
}

/// S15 (L18 «1, si»): worst first: what went wrong (an error, a loop, a quota nearly spent), who waits for the user
/// now with how long, then observed turns with their files and turns, then how many more.
#[test]
fn the_message_says_what_went_wrong_then_who_waits_then_observed_turns_then_how_many_more() {
    let mut finished = row("finished:s3:1", RowKind::Finished, "codex", "api");
    (finished.files, finished.turns) = (Some(4), Some(2));
    let mut one = row("finished:s4:1", RowKind::Finished, "claude", "web");
    (one.files, one.turns) = (Some(1), Some(1));
    let mut looped = row("loop:s2", RowKind::Red, "claude", "web");
    looped.count = Some(4);
    let rows = vec![
        row("error:s1", RowKind::Red, "claude", "agent-radar"),
        looped,
        row("quota:codex:5h:0", RowKind::Red, "codex", ""),
        row("blocked:s9", RowKind::Blocked, "claude", "web"),
        finished,
        one,
    ];
    let waiting = [Waiting { who: "Claude".into(), folder: "docs".into(), since: T0 - 3 * MIN }];
    let got = message(&report(rows, 2), &waiting, T0, name).unwrap();
    assert_eq!(
        got.lines().collect::<Vec<_>>(),
        vec![
            "✕ Claude · agent-radar se detuvo con un error",
            "✕ Claude · web repitió 4 veces un comando que falla",
            "✕ Codex tiene la cuota casi agotada",
            "◆ Claude · docs te espera hace 3 min",
            "○ Codex · api cerró un turno (observado) · 4 archivos · 2 turnos",
            "○ Claude · web cerró un turno (observado) · 1 archivo · 1 turno",
            "y 2 más",
        ]
    );
}

/// S15: nothing to tell says nothing: no message, not even a greeting; a block the observer remembered is the radar's
/// to tell (who waits now), never a second line.
#[test]
fn with_nothing_to_tell_there_is_no_message() {
    assert_eq!(message(&report(vec![], 0), &[], T0, name), None);
    assert_eq!(message(&report(vec![row("blocked:s1", RowKind::Blocked, "claude", "web")], 0), &[], T0, name), None);
    let waiting = [Waiting { who: "Codex".into(), folder: String::new(), since: T0 - 2 * 60 * MIN - 5 * MIN }];
    assert_eq!(message(&report(vec![], 0), &waiting, T0, name).as_deref(), Some("◆ Codex te espera hace 2 h 5 min"));
}
