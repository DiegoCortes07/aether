//! The response benchmark of a chat turn: what its model calls measured (`latency::Meter`), written as one row next to the
//! agents' (`persistence::response_benchmarks`). Counts, times and names, whatever the chat keeps of its words.
use super::{latency::{Meter, ModelCall}, Aether, AssistantError, TurnOutcome};
use crate::assistant::{pricing, registry};
use crate::measure::AnswerShape;
use crate::persistence::response_benchmarks::{provider_id, CallTotals, CostBasis, Origin, Outcome, ResponseRow};
use std::sync::atomic::Ordering;

/// What a call cost: a paid key at its engine's prices, or the list price of the model a subscription answered with.
fn cost(call: &ModelCall) -> Option<(u64, CostBasis)> {
    if call.engine == "deepseek" { return crate::assistant_deepseek::cost_micro_usd(&call.model, &call.usage).map(|n| (n, CostBasis::Api)); }
    if registry::get(call.engine)?.kind == registry::Kind::Cli {
        return pricing::list_cost_micro_usd(&call.model, &call.usage, 0, call.single).map(|n| (n, CostBasis::List));
    }
    pricing::cost_micro_usd(call.engine, &call.model, &call.usage).map(|n| (n, CostBasis::Api))
}

fn row(meter: &Meter, total_ms: u64, outcome: Outcome, reply: Option<&str>, ended_ms: u64) -> Option<ResponseRow> {
    // Who answered last, or who was asked and never did. No call at all: AETHER answered by itself, and there is nothing to measure.
    let last = meter.calls.iter().rfind(|c| c.answered).or(meter.calls.last())?;
    let answered: Vec<&ModelCall> = meter.calls.iter().filter(|c| c.answered).collect();
    let sums = CallTotals::of(&answered.iter().map(|c| (c.usage, cost(c))).collect::<Vec<_>>());
    Some(ResponseRow {
        ended_ms, origin: Origin::Chat, program: "aether".into(), engine: Some(last.engine.into()), provider: provider_id(last.engine), model: last.model.clone(),
        effort: None, project_key: None, mission_id: None, session_id: "aether".into(), actor: None, outcome, first_ms: meter.first_ms, total_ms: Some(total_ms),
        // A CLI's own run hides how many calls it made, and so does one that failed.
        model_calls: (!answered.is_empty() && answered.iter().all(|c| c.single)).then_some(answered.len() as u64), tool_calls: None,
        input: sums.input, output: sums.output, cache_read: sums.cache_read, cache_write: sums.cache_write, cost: sums.cost,
        answer: reply.map(AnswerShape::of), dedupe_key: format!("chat|{}", uuid::Uuid::new_v4()),
    })
}

impl Aether {
    /// Measures the turn that just ended on this thread. A row that cannot be written is lost: the answer never waits for it.
    pub(super) fn benchmark_turn(&self, result: &Result<TurnOutcome, AssistantError>) {
        let (Some(memory), Some((meter, total_ms))) = (self.assistant.memory(), self.latency.measured()) else { return };
        let outcome = match result {
            _ if self.stop.load(Ordering::SeqCst) => Outcome::Cancelled,
            Err(e) if e.code == "cancelled" => Outcome::Cancelled,
            Err(_) => Outcome::Error,
            Ok(_) if meter.failed => Outcome::Error,
            Ok(_) => Outcome::Ok,
        };
        let reply = result.as_ref().ok().filter(|_| outcome == Outcome::Ok).map(|t| t.reply.as_str());
        let Some(mut row) = row(&meter, total_ms, outcome, reply, crate::collector::now_ms()) else { return };
        if let Some((engine, effort, project)) = meter.asked {
            // A fallback answers with its own effort, not with the one of the engine that was asked.
            row.effort = if row.engine.as_deref() == Some(engine) { effort } else { row.engine.as_deref().and_then(|id| self.assistant.engine_effort(id)) };
            row.project_key = project;
        }
        let _ = memory.benchmark_record(&row);
    }
}
