//! Model-callable, confirmation-bound control of a process owned by this conversation.
use super::{Registry, Running};
use crate::aether::{Aether, Call};
use std::sync::{Arc, Weak};

pub(in crate::aether) const STOP_TOOL: &str = "stop_process";

/// A confirmation binds both the live allocation and its conversation; the registry itself keeps only weak rows.
#[derive(Clone)]
pub(in crate::aether) struct Stop {
    id: String,
    conversation: String,
    running: Weak<Running>,
}

impl Stop {
    pub(in crate::aether) fn prepare(chat: &Aether, call: &Call) -> Result<Self, String> {
        if call.tool != STOP_TOOL { return Err("herramienta incorrecta".into()); }
        let id = parse_id(call.args.clone()).ok_or("stop_process requiere un identificador activo pN")?;
        let conversation = chat.conversation_key().ok_or("Abre una conversación para detener un proceso.")?;
        let running = resolve_owned(&chat.processes, &id, &conversation)
            .ok_or_else(|| format!("No hay un proceso activo {id} iniciado por esta conversación."))?;
        if running.stopping() { return Err(format!("El proceso {id} ya se está deteniendo.")); }
        Ok(Self { id, conversation, running: Arc::downgrade(&running) })
    }

    /// Revalidate user approval, the conversation, and the exact still-live registry allocation.
    pub(in crate::aether) fn check(&self, chat: &Aether, approved: bool) -> Result<(), String> {
        if !approved { return Err("Detener el proceso necesita tu confirmación explícita.".into()); }
        if chat.stop.load(std::sync::atomic::Ordering::SeqCst) || chat.read_only_host() {
            return Err("La detención se canceló o servicio de solo lectura.".into());
        }
        if chat.conversation_key().as_ref() != Some(&self.conversation) {
            return Err("Cambió la conversación; vuelve a proponer la detención.".into());
        }
        let Some(bound) = self.running.upgrade() else { return Err("El proceso terminó; no hay nada que detener.".into()); };
        if bound.id() != self.id || bound.stopping() {
            return Err("El proceso cambió o ya se está deteniendo; vuelve a consultar los procesos.".into());
        }
        let Some(current) = resolve_owned(&chat.processes, &self.id, &self.conversation) else {
            return Err("El proceso terminó o ya no pertenece a esta conversación.".into());
        };
        if !Arc::ptr_eq(&bound, &current) {
            return Err("El identificador ahora corresponde a otro proceso; vuelve a consultar los procesos.".into());
        }
        Ok(())
    }

    pub(in crate::aether) fn summary(&self) -> String { format!("detener el proceso activo {} de esta conversación", self.id) }

    /// Audit label only: do not record the process title or command.
    pub(in crate::aether) fn target(&self) -> String { format!("proceso {}", self.id) }

    pub(in crate::aether) fn execute(&self, chat: &Aether) -> Result<String, String> {
        self.check(chat, true)?;
        let running = resolve_owned(&chat.processes, &self.id, &self.conversation)
            .ok_or_else(|| "El proceso terminó antes de que pudiera detenerlo.".to_owned())?;
        running.stop();
        chat.waits.withdraw(&self.id);
        Ok(format!("Se pidió detener el proceso {}.", self.id))
    }
}

fn parse_id(args: serde_json::Value) -> Option<String> {
    let object = args.as_object()?;
    if object.len() != 1 { return None; }
    let id = object.get("id")?.as_str()?;
    let suffix = id.strip_prefix('p')?;
    if suffix.is_empty() || suffix.starts_with('0') || !suffix.bytes().all(|byte| byte.is_ascii_digit()) { return None; }
    Some(id.to_owned())
}

fn resolve_owned(registry: &Registry, id: &str, conversation: &str) -> Option<Arc<Running>> {
    let mut matches = registry.live().into_iter().filter(|job| job.id() == id && job.conversation.as_deref() == Some(conversation));
    let found = matches.next()?;
    matches.next().is_none().then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::processes::{Kind, Registry};

    #[test]
    fn only_an_exact_live_process_owned_by_the_same_conversation_can_be_selected() {
        let registry = Registry::default();
        let mine = registry.register_for(Kind::Build, "build".into(), None, Some("chat-a".into())).unwrap();
        let other = registry.register_for(Kind::Build, "other".into(), None, Some("chat-b".into())).unwrap();

        let selected = resolve_owned(&registry, mine.id(), "chat-a").expect("same-chat live process");
        assert!(std::sync::Arc::ptr_eq(&selected, &mine));
        assert!(resolve_owned(&registry, other.id(), "chat-a").is_none(), "another chat's process is not selectable");
        assert!(resolve_owned(&registry, mine.id(), "chat-b").is_none(), "a process cannot be retargeted to another chat");
    }

    #[test]
    fn malformed_ids_and_finished_processes_cannot_be_selected() {
        let registry = Registry::default();
        assert!(parse_id(serde_json::json!({"id":"p0"})).is_none());
        assert!(parse_id(serde_json::json!({"id":"p1x"})).is_none());
        assert!(parse_id(serde_json::json!({"id":"p1", "pid": 7})).is_none());
        assert!(parse_id(serde_json::json!({"id": 1})).is_none());

        let job = registry.register_for(Kind::Build, "build".into(), None, Some("chat-a".into())).unwrap();
        let id = job.id().to_owned();
        drop(job);
        assert!(resolve_owned(&registry, &id, "chat-a").is_none(), "weak registry entries do not keep a finished process alive");
    }
}
