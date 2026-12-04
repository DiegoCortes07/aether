//! `/pipelines` (C4 T3 S5), on the panel's side: the pipelines still open and the last few finished ones, each with its
//! graph and the status of every step. It only reads; AETHER starts, resumes and cancels them through its tools.
use super::{commands, Panel};
use crate::aether::pipeline as pl;
use crate::persistence::Memory;

const NO_MEMORY: &str = "La memoria de AETHER no está disponible: /pipelines no puede leer los pipelines.";
const NONE: &str = "No hay pipelines. Pídele a AETHER que encadene misiones (dispatch_pipeline): muestra el grafo completo y pide tu confirmación antes de lanzar nada.";
/// Finished pipelines listed after the open ones.
const FINISHED_SHOWN: usize = 5;

/// One pipeline: its state, why it is paused, and one line per step in execution order with its status in front.
fn describe(p: &pl::MissionPipeline) -> String {
    let graph = pl::render_graph(p);
    let order = pl::topological_order(p).unwrap_or_else(|_| p.steps.iter().map(|s| s.step_id.clone()).collect());
    let mut lines = vec![format!("{} · {}", graph.lines().next().unwrap_or_default(), p.status.as_str())];
    if let Some(why) = &p.pause_reason { lines.push(format!("  pausa: {why}")); }
    for (line, id) in graph.lines().skip(1).zip(&order) {
        let state = p.step(id).map_or("?", |s| s.status.as_str());
        let mission = p.step(id).and_then(|s| s.mission_id.as_deref()).map(|m| format!(" · misión {m}")).unwrap_or_default();
        lines.push(format!("  [{state}] {line}{mission}"));
    }
    lines.join("\n")
}

fn table(memory: &Memory) -> Result<String, String> {
    let open = memory.pipelines_active()?;
    let finished = memory.pipelines_finished(FINISHED_SHOWN)?;
    if open.is_empty() && finished.is_empty() { return Ok(NONE.to_owned()); }
    let mut blocks = Vec::new();
    if open.is_empty() { blocks.push("Ningún pipeline abierto.".to_owned()); }
    blocks.extend(open.iter().map(describe));
    if !finished.is_empty() {
        blocks.push(format!("Terminados (los últimos {FINISHED_SHOWN})"));
        blocks.extend(finished.iter().map(describe));
    }
    Ok(blocks.join("\n\n"))
}

impl Panel {
    pub(super) fn pipelines_command(&mut self, arg: &str) {
        if !arg.trim().is_empty() {
            self.note = Some(commands::direct::usage_note("pipelines"));
            return;
        }
        let Some(memory) = self.engine.as_ref().and_then(|e| e.live_memory()) else {
            self.note = Some(NO_MEMORY.to_owned());
            return;
        };
        match table(&memory) {
            Ok(body) => { self.note = None; self.print(("Pipelines".to_owned(), body)); }
            Err(why) => self.note = Some(why),
        }
    }
}
