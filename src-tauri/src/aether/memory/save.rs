//! Proposals only: the user-answer path is the sole caller of the audited write operation.
use super::*;
use crate::engram::{SaveFailure, SaveRequest};
use crate::aether::{Op, Pending, op_summary};

fn parse(args: &Value) -> Result<SaveRequest, SaveFailure> {
    let object = args.as_object().ok_or(SaveFailure::Invalid)?;
    if object.keys().any(|key| !matches!(key.as_str(), "project" | "type" | "title" | "content" | "topic_key")) {
        return Err(SaveFailure::Invalid);
    }
    let text = |key| object.get(key).and_then(Value::as_str).ok_or(SaveFailure::Invalid);
    let topic = object.get("topic_key").map(|value| value.as_str().ok_or(SaveFailure::Invalid)).transpose()?;
    SaveRequest::new(text("project")?, text("type")?, text("title")?, text("content")?, topic)
}
impl Aether {
    pub(in crate::aether) fn memory_save_tool(&self, call: &Call) -> ToolOutcome {
        let request = match parse(&call.args) {
            Ok(request) => request,
            Err(failure) => return self.refuse("memory_save", failure.message()),
        };
        let Some(client) = self.memory_client.lock().unwrap().clone() else { return self.refuse("memory_save", NO_CLIENT) };
        // Keep the existing question intact. Freeze both the approved bytes and transport identity.
        let mut slot = self.pending.lock().unwrap();
        if slot.is_some() && !self.question_is_beside() { return self.refuse("memory_save", "Hay otra confirmación pendiente; resuélvela primero."); }
        if self.stop.load(std::sync::atomic::Ordering::SeqCst) { return self.refuse("memory_save", "Guardado cancelado."); }
        let op = Op::MemorySave { request, client };
        if self.direct_chat() {
            drop(slot);
            return self.ask_op(op, Vec::new());
        }
        let what = op_summary(&op);
        let question = self.ask_text(&what, &[]);
        let expires_at = crate::assistant::actions::NO_DEADLINE;
        *slot = Some(Pending::Op { op, danger: vec![], expires_at, transport: crate::persistence::current_transport() });
        drop(slot);
        // No parts and no `question`: this card and the question after it keep their own validated display.
        self.emit(AetherEvent::Confirm { title: "memory_save".into(), what, danger: vec![], parts: vec![], question: String::new(), expires_at });
        self.state("esperando");
        ToolOutcome::Ask(question)
    }
}
