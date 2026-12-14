use super::*;
use crate::aether::AetherEvent;

fn text(lines: &[Line<'static>]) -> Vec<String> {
    lines.iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect()).collect()
}

#[test]
fn snapshots_keep_all_steps_and_do_not_guess_that_removed_steps_are_done() {
    let mut plan = Plan::default();
    plan.update(&AetherEvent::Tasks { tasks: vec!["Leer".into(), "Probar".into()] });
    plan.update(&AetherEvent::Tasks { tasks: vec!["Probar".into()] });
    assert_eq!(text(&plan.lines(60)), ["✦ Plan · 2", "○ pendiente · Leer", "○ pendiente · Probar"]);
}

#[test]
fn only_an_exact_unique_tool_summary_can_advance_a_step() {
    let mut plan = Plan::default();
    plan.update(&AetherEvent::Tasks { tasks: vec!["Leer".into()] });
    plan.update(&AetherEvent::ToolStart { tool: "read_file".into(), summary: "Leer".into() });
    assert!(text(&plan.lines(60))[1].starts_with("◉ en curso"));
    plan.update(&AetherEvent::Tool { tool: "read_file".into(), ok: true, summary: "Leer".into() });
    assert!(text(&plan.lines(60))[1].contains("hecho"));
}

#[test]
fn ambiguous_duplicate_labels_and_unmatched_events_do_not_change_states() {
    let mut plan = Plan::default();
    plan.update(&AetherEvent::Tasks { tasks: vec!["Revisar".into(), "Revisar".into()] });
    plan.update(&AetherEvent::ToolStart { tool: "review".into(), summary: "Revisar".into() });
    assert_eq!(text(&plan.lines(60)), ["✦ Plan · 2", "○ pendiente · Revisar", "○ pendiente · Revisar"]);
    plan.update(&AetherEvent::Tool { tool: "review".into(), ok: false, summary: "Revisar".into() });
    assert!(text(&plan.lines(60)).iter().all(|line| !line.contains("falló")));
}

#[test]
fn attended_marks_engine_consumption_without_claiming_completion() {
    let mut plan = Plan::default();
    plan.update(&AetherEvent::Tasks { tasks: vec!["Escribir pruebas".into()] });
    plan.attended("Escribir pruebas");
    assert!(text(&plan.lines(60))[1].contains("atendido"));
    assert!(!text(&plan.lines(60))[1].contains("hecho"));
}

#[test]
fn waiting_failure_and_empty_final_snapshot_preserve_observed_results() {
    let mut plan = Plan::default();
    plan.update(&AetherEvent::Tasks { tasks: vec!["Confirmar".into(), "Editar".into()] });
    plan.update(&AetherEvent::ToolStart { tool: "confirm".into(), summary: "Confirmar".into() });
    plan.update(&AetherEvent::ToolWaiting { tool: "confirm".into(), summary: "Confirmar".into() });
    plan.update(&AetherEvent::ToolStart { tool: "edit".into(), summary: "Editar".into() });
    plan.update(&AetherEvent::Tool { tool: "edit".into(), ok: false, summary: "Editar".into() });
    plan.update(&AetherEvent::Tasks { tasks: vec![] });
    let rows = text(&plan.lines(60));
    assert!(rows[1].contains("esperando"));
    assert!(rows[2].contains("falló"));
}

#[test]
fn rendered_plan_is_sanitized_and_cell_clipped() {
    let mut plan = Plan::default();
    plan.update(&AetherEvent::Tasks { tasks: vec!["Paso\n\u{1b}[31m muy largo界界界".into()] });
    let rows = plan.lines(16);
    assert!(rows.iter().all(|line| line.width() <= 16));
    assert!(rows.iter().all(|line| !text(std::slice::from_ref(line))[0].contains('\n')));
    assert!(rows.iter().all(|line| !text(std::slice::from_ref(line))[0].contains('\u{1b}')));
    for width in 1..20 { assert!(plan.lines(width).iter().all(|line| line.width() <= width)); }
}
