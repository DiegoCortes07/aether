use super::*;
use crate::aether::AetherEvent;

fn text(lines: &[Line<'static>]) -> Vec<String> {
    lines.iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect()).collect()
}

fn tasks(labels: &[&str]) -> AetherEvent { AetherEvent::Tasks { tasks: labels.iter().map(ToString::to_string).collect() } }

/// 2027-01-02: what the model does by itself has no call to tell it apart, so only its own count says where it is.
#[test]
fn a_declared_plan_is_as_its_model_counts_it_and_nothing_else_moves_it() {
    let steps = ["Leer", "Comparar", "Escribir"].map(String::from);
    let mut plan = Plan::default();
    plan.update(&tasks(&["Otra", "cosa", "distinta"]));
    plan.declare(&steps, 1);
    let counted = ["✦ Plan · 3", "✓ hecho · Leer", "◉ en curso · Comparar", "○ pendiente · Escribir"];
    assert_eq!(text(&plan.lines(60)), counted);
    plan.update(&tasks(&["Escribir"]));
    plan.update(&tasks(&[]));
    plan.attended("Escribir");
    plan.answered();
    assert_eq!(text(&plan.lines(60)), counted, "two are left, so its answer is not the end of any");
    plan.declare(&steps, 2);
    plan.answered();
    assert_eq!((plan.gone(), plan.is_declared()), ((3, 3), true));
    // One that nobody counts is never done because a turn ended.
    let mut plan = Plan::default();
    plan.update(&tasks(&["Uno", "Dos", "Tres"]));
    plan.answered();
    assert_eq!(plan.gone(), (0, 3));
}

fn started(tool: &str, summary: &str) -> AetherEvent { AetherEvent::ToolStart { tool: tool.into(), summary: summary.into() } }

fn ended(tool: &str, ok: bool, summary: &str) -> AetherEvent { AetherEvent::Tool { tool: tool.into(), ok, summary: summary.into() } }

#[test]
fn a_plan_has_three_steps_or_more() {
    let mut plan = Plan::default();
    for (labels, rows) in [(&["Leer"][..], 0), (&["Leer", "Probar"][..], 0), (&["Leer", "Probar", "Publicar"][..], 4)] {
        plan.update(&tasks(labels));
        assert_eq!((plan.lines(60).len(), plan.shown()), (rows, rows > 0), "{labels:?}");
    }
}

#[test]
fn snapshots_forget_the_steps_that_never_began_and_never_call_them_done() {
    let mut plan = Plan::default();
    plan.update(&tasks(&["Leer", "Lanzar el agente", "Probar", "Publicar"]));
    plan.attended("Leer");
    // The launch became the question on screen: it is not pending any more, and it is not done either.
    plan.update(&tasks(&["Probar", "Publicar"]));
    assert_eq!(text(&plan.lines(60)), ["✦ Plan · 3", "› atendido · Leer", "○ pendiente · Probar", "○ pendiente · Publicar"]);
    plan.update(&tasks(&[]));
    assert!(plan.lines(60).is_empty() && plan.steps_len() == 1, "what the engine withdrew leaves; what it took stays as it was");
    // Of two equal steps only the one that is gone leaves.
    let mut twice = Plan::default();
    twice.update(&tasks(&["Revisar", "Revisar", "Probar", "Publicar"]));
    twice.update(&tasks(&["Revisar", "Probar", "Publicar"]));
    assert_eq!(text(&twice.lines(60)), ["✦ Plan · 3", "○ pendiente · Revisar", "○ pendiente · Probar", "○ pendiente · Publicar"]);
}

/// Each launch changes what the step for several agents says, and it used to jump behind the steps that depend on it.
#[test]
fn a_step_for_several_agents_keeps_its_place_with_every_new_count() {
    let mut plan = Plan::default();
    for count in ["", " (van 1 de 3; ya: app-web)", " (van 2 de 3; ya: app-web, app-movil)"] {
        let first = format!("Lanzar los 3 agentes{count}");
        plan.update(&tasks(&[&first, "Integrar las ramas", "Publicar la rama"]));
        assert_eq!(text(&plan.lines(90)), ["✦ Plan · 3".to_owned(), format!("○ pendiente · {first}"), "○ pendiente · Integrar las ramas".to_owned(), "○ pendiente · Publicar la rama".to_owned()]);
    }
}

#[test]
fn a_forgotten_step_leaves_the_running_one_its_own_result() {
    let mut plan = Plan::default();
    plan.update(&tasks(&["Uno", "Dos", "Tres", "Cuatro", "Cinco"]));
    plan.update(&started("read_file", "Tres"));
    plan.update(&tasks(&["Cuatro", "Cinco"]));
    assert_eq!(text(&plan.lines(60)), ["✦ Plan · 3", "◉ en curso · Tres", "○ pendiente · Cuatro", "○ pendiente · Cinco"]);
    plan.update(&ended("read_file", true, "Tres"));
    assert_eq!(text(&plan.lines(60))[1..3], ["✓ hecho · Tres", "○ pendiente · Cuatro"]);
}

#[test]
fn only_an_exact_unique_tool_summary_can_advance_a_step() {
    let mut plan = Plan::default();
    plan.update(&tasks(&["Leer", "Probar", "Publicar"]));
    plan.update(&started("read_file", "Leer"));
    assert!(text(&plan.lines(60))[1].starts_with("◉ en curso"));
    plan.update(&ended("read_file", true, "Leer"));
    assert!(text(&plan.lines(60))[1].contains("hecho"));
}

#[test]
fn ambiguous_duplicate_labels_and_unmatched_events_do_not_change_states() {
    let mut plan = Plan::default();
    plan.update(&tasks(&["Revisar", "Revisar", "Probar"]));
    plan.update(&started("review", "Revisar"));
    assert_eq!(text(&plan.lines(60)), ["✦ Plan · 3", "○ pendiente · Revisar", "○ pendiente · Revisar", "○ pendiente · Probar"]);
    plan.update(&ended("review", false, "Revisar"));
    assert!(text(&plan.lines(60)).iter().all(|line| !line.contains("falló")));
}

#[test]
fn attended_marks_engine_consumption_without_claiming_completion() {
    let mut plan = Plan::default();
    plan.update(&tasks(&["Escribir pruebas", "Probar", "Publicar"]));
    plan.attended("Escribir pruebas");
    assert!(text(&plan.lines(60))[1].contains("atendido"));
    assert!(!text(&plan.lines(60))[1].contains("hecho"));
}

#[test]
fn waiting_failure_and_empty_final_snapshot_preserve_observed_results() {
    let mut plan = Plan::default();
    plan.update(&tasks(&["Confirmar", "Editar", "Leer"]));
    plan.update(&started("confirm", "Confirmar"));
    plan.update(&AetherEvent::ToolWaiting { tool: "confirm".into(), summary: "Confirmar".into() });
    plan.update(&started("edit", "Editar"));
    plan.update(&ended("edit", false, "Editar"));
    plan.update(&started("read", "Leer"));
    plan.update(&ended("read", true, "Leer"));
    plan.update(&tasks(&[]));
    let rows = text(&plan.lines(60));
    assert!(rows[1].contains("esperando"));
    assert!(rows[2].contains("falló"));
    assert!(rows[3].contains("hecho"));
}

#[test]
fn rendered_plan_is_sanitized_and_cell_clipped() {
    let mut plan = Plan::default();
    plan.update(&tasks(&["Paso\n\u{1b}[31m muy largo界界界", "Otro", "Y otro"]));
    let rows = plan.lines(16);
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|line| line.width() <= 16));
    assert!(rows.iter().all(|line| !text(std::slice::from_ref(line))[0].contains('\n')));
    assert!(rows.iter().all(|line| !text(std::slice::from_ref(line))[0].contains('\u{1b}')));
    for width in 1..20 { assert!(plan.lines(width).iter().all(|line| line.width() <= width)); }
}

#[test]
fn the_bare_plan_is_hidden_until_three_steps_exist() {
    let mut plan = Plan::default();
    plan.update(&tasks(&["Leer", "Probar"]));
    assert!(plan.bare_lines(60).is_empty());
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
    let steps = ["Preparar el informe", "Revisar datos", "Buscar cambios", "read_file: notas", "Probar cambios"];
    plan.update(&tasks(&steps));
    plan.attended(steps[0]);
    plan.update(&started("read_file", "notas"));
    let rows = plan.progress_lines(80, 4, &steps.map(String::from));
    let display = text(&rows).join("\n");
    assert!(display.contains("Ahora · Leer notas") && display.contains("Siguiente · Probar cambios"), "{display}");
    assert!(!display.contains("read_file") && !display.contains('✓'), "{display}");
    assert!(rows.iter().flat_map(|line| &line.spans).all(|s| !s.style.add_modifier.contains(Modifier::CROSSED_OUT)));
}

#[test]
fn pinned_plan_progress_marks_only_confirmed_work_and_keeps_now_and_next() {
    let mut plan = Plan::default();
    plan.update(&tasks(&["Leer archivo", "Probar cambio", "Revisar salida"]));
    plan.update(&started("read_file", "Leer archivo"));
    plan.update(&ended("read_file", true, "Leer archivo"));
    plan.update(&started("test", "Probar cambio"));
    let rows = plan.progress_lines(80, 4, &["Revisar salida".into()]);
    assert!(text(&rows)[1].contains("hecho") || rows[1].spans.iter().any(|span| span.style.add_modifier.contains(ratatui::style::Modifier::CROSSED_OUT)));
    assert!(text(&rows)[2].contains("Ahora"));
    assert!(text(&rows)[3].contains("Siguiente"));
    assert!(rows[1].spans.iter().any(|span| span.style.add_modifier.contains(ratatui::style::Modifier::CROSSED_OUT)));
    assert!(rows[2..].iter().all(|line| line.spans.iter().all(|span| !span.style.add_modifier.contains(ratatui::style::Modifier::CROSSED_OUT))));
}
