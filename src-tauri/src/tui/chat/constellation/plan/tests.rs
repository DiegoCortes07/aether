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
    assert!(plan.lines(60).is_empty(), "one step is no plan");
    plan.update(&AetherEvent::Tasks { tasks: vec!["Leer".into(), "Probar".into()] });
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
    plan.update(&AetherEvent::Tasks { tasks: vec!["Escribir pruebas".into(), "Probar".into()] });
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

/// The designs list the steps alone: the one in course stands out, and only what a mark cannot say has a word.
#[test]
fn the_bare_plan_is_its_steps_with_the_one_in_course_in_bold() {
    let mut plan = Plan::default();
    plan.update(&AetherEvent::Tasks { tasks: vec!["Leer archivo".into(), "Probar cambio".into(), "Revisar salida".into()] });
    plan.update(&AetherEvent::ToolStart { tool: "read_file".into(), summary: "Leer archivo".into() });
    plan.update(&AetherEvent::Tool { tool: "read_file".into(), ok: true, summary: "Leer archivo".into() });
    plan.update(&AetherEvent::ToolStart { tool: "test".into(), summary: "Probar cambio".into() });
    let rows = plan.bare_lines(60);
    let said = text(&rows);
    assert_eq!(rows.len(), 3, "no heading: {said:#?}");
    assert!(said[0].starts_with("✓ ") && said[1].starts_with("◉ ") && said[2].starts_with("○ "), "{said:#?}");
    assert!(said.iter().all(|row| !row.contains("hecho") && !row.contains("en curso") && !row.contains("pendiente")), "{said:#?}");
    let bold = |line: &Line| line.spans.iter().any(|span| span.style.add_modifier.contains(Modifier::BOLD));
    assert_eq!(rows.iter().map(bold).collect::<Vec<_>>(), [false, true, false]);
    assert_eq!(plan.gone(), (1, 3));
    for width in 1..20 { assert!(plan.bare_lines(width).iter().all(|line| line.width() <= width.max(2)), "{width}"); }
}

#[test]
fn progress_focuses_the_active_step_and_translates_tools_without_claiming_attended_work() {
    let mut plan = Plan::default();
    let tasks = ["Preparar el informe", "Revisar datos", "Buscar cambios", "read_file: notas", "Probar cambios"];
    plan.update(&AetherEvent::Tasks { tasks: tasks.map(String::from).to_vec() });
    plan.attended(tasks[0]);
    plan.update(&AetherEvent::ToolStart { tool: "read_file".into(), summary: "notas".into() });
    let rows = plan.progress_lines(80, 4, &tasks.map(String::from));
    let display = text(&rows).join("\n");
    assert!(display.contains("Ahora · Leer notas") && display.contains("Siguiente · Probar cambios"), "{display}");
    assert!(!display.contains("read_file") && !display.contains('✓'), "{display}");
    assert!(rows.iter().flat_map(|line| &line.spans).all(|s| !s.style.add_modifier.contains(Modifier::CROSSED_OUT)));
}

#[test]
fn pinned_plan_progress_marks_only_confirmed_work_and_keeps_now_and_next() {
    let mut plan = Plan::default();
    plan.update(&AetherEvent::Tasks { tasks: vec!["Leer archivo".into(), "Probar cambio".into(), "Revisar salida".into()] });
    plan.update(&AetherEvent::ToolStart { tool: "read_file".into(), summary: "Leer archivo".into() });
    plan.update(&AetherEvent::Tool { tool: "read_file".into(), ok: true, summary: "Leer archivo".into() });
    plan.update(&AetherEvent::ToolStart { tool: "test".into(), summary: "Probar cambio".into() });
    let rows = plan.progress_lines(80, 4, &["Revisar salida".into()]);
    assert!(text(&rows)[1].contains("hecho") || rows[1].spans.iter().any(|span| span.style.add_modifier.contains(ratatui::style::Modifier::CROSSED_OUT)));
    assert!(text(&rows)[2].contains("Ahora"));
    assert!(text(&rows)[3].contains("Siguiente"));
    assert!(rows[1].spans.iter().any(|span| span.style.add_modifier.contains(ratatui::style::Modifier::CROSSED_OUT)));
    assert!(rows[2..].iter().all(|line| line.spans.iter().all(|span| !span.style.add_modifier.contains(ratatui::style::Modifier::CROSSED_OUT))));
}
