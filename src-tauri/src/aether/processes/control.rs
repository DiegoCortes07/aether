//! Model-callable control of a process owned by this conversation, or of one program of this PC (`pc.rs`).
use super::{Registry, Running};
use crate::aether::{pc, refusal::Because, Aether, Call};
use std::sync::{Arc, Weak};

pub(in crate::aether) const STOP_TOOL: &str = "stop_process";

#[derive(Clone)]
pub(in crate::aether) enum Stop { Job(Job), Program(pc::Target) }

impl Stop {
    /// `order` is what the user wrote: in the interactive chat it is the permission to close a program.
    pub(in crate::aether) fn prepare(chat: &Aether, call: &Call, order: Option<&str>) -> Result<Self, String> {
        if call.tool != STOP_TOOL { return Err("herramienta incorrecta".into()); }
        if let Some((pid, name)) = parse_program(&call.args) {
            let target = pc::Target::find(chat, pid, name)?;
            if chat.direct_chat() { target.asked(chat, order.unwrap_or_default())?; }
            return Ok(Self::Program(target));
        }
        let id = parse_id(&call.args).ok_or_else(|| Because::Arguments.says("usa {\"id\":\"pN\"} para un trabajo de este chat, o {\"pid\":número,\"name\":\"programa\"} de pc_status para un programa del PC."))?;
        Job::prepare(chat, id).map(Self::Job)
    }

    pub(in crate::aether) fn is_program(&self) -> bool { matches!(self, Self::Program(_)) }

    pub(in crate::aether) fn check(&self, chat: &Aether, approved: bool) -> Result<(), String> {
        match self {
            Self::Job(job) => job.check(chat, approved),
            Self::Program(_) if !approved && !chat.requested_action() => Err("Cerrar un programa necesita que lo pidas.".into()),
            Self::Program(_) if chat.stop.load(std::sync::atomic::Ordering::SeqCst) || chat.read_only_host() =>
                Err("La detención se canceló o servicio de solo lectura.".into()),
            Self::Program(target) => target.recheck(chat),
        }
    }

    pub(in crate::aether) fn summary(&self) -> String {
        match self { Self::Job(job) => job.summary(), Self::Program(target) => format!("cerrar {}", target.said()) }
    }

    /// Audit label only: do not record the process title or command.
    pub(in crate::aether) fn target(&self) -> String {
        match self { Self::Job(job) => format!("proceso {}", job.id), Self::Program(target) => target.said() }
    }

    pub(in crate::aether) fn execute(&self, chat: &Aether) -> Result<String, String> {
        match self { Self::Job(job) => job.execute(chat), Self::Program(target) => target.close(chat) }
    }
}

/// A confirmation binds both the live allocation and its conversation; the registry itself keeps only weak rows.
#[derive(Clone)]
pub(in crate::aether) struct Job {
    id: String,
    conversation: String,
    running: Weak<Running>,
}

impl Job {
    fn prepare(chat: &Aether, id: String) -> Result<Self, String> {
        let conversation = chat.conversation_key().ok_or_else(|| Because::State.says("Abre una conversación para detener un proceso."))?;
        let running = resolve_owned(&chat.processes, &id, &conversation)
            .ok_or_else(|| Because::State.says(&format!("No hay un proceso activo {id} iniciado por esta conversación.")))?;
        if running.stopping() { return Err(Because::State.says(&format!("El proceso {id} ya se está deteniendo."))); }
        Ok(Self { id, conversation, running: Arc::downgrade(&running) })
    }

    /// Revalidate user approval, the conversation, and the exact still-live registry allocation.
    fn check(&self, chat: &Aether, approved: bool) -> Result<(), String> {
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

    fn summary(&self) -> String { format!("detener el proceso activo {} de esta conversación", self.id) }

    fn execute(&self, chat: &Aether) -> Result<String, String> {
        self.check(chat, true)?;
        let running = resolve_owned(&chat.processes, &self.id, &self.conversation)
            .ok_or_else(|| "El proceso terminó antes de que pudiera detenerlo.".to_owned())?;
        running.stop();
        chat.waits.withdraw(&self.id);
        Ok(format!("Se pidió detener el proceso {}.", self.id))
    }
}

impl Registry {
    /// The system number of every job that has one, with what it is: how `pc.rs` tells whose a program is.
    pub(in crate::aether) fn pids(&self) -> Vec<(u32, &'static str, String)> {
        self.live().iter().filter_map(|job| Some((job.child.lock().unwrap().as_ref()?.id(), job.kind.label(), job.id.clone()))).collect()
    }
}

/// Both or nothing: a number alone may be of another program by now.
fn parse_program(args: &serde_json::Value) -> Option<(u32, &str)> {
    let object = args.as_object().filter(|object| object.len() == 2)?;
    let pid = object.get("pid")?.as_u64().and_then(|pid| u32::try_from(pid).ok()).filter(|pid| *pid > 0)?;
    object.get("name")?.as_str().map(str::trim).filter(|name| !name.is_empty() && name.len() <= 260).map(|name| (pid, name))
}

fn parse_id(args: &serde_json::Value) -> Option<String> {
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
        for args in [serde_json::json!({"id":"p0"}), serde_json::json!({"id":"p1x"}), serde_json::json!({"id":"p1", "pid": 7}), serde_json::json!({"id": 1})] {
            assert!(parse_id(&args).is_none() && parse_program(&args).is_none(), "{args}");
        }
        for args in [serde_json::json!({"pid": 7}), serde_json::json!({"pid": 0, "name": "a"}), serde_json::json!({"pid": 7, "name": " "}),
            serde_json::json!({"pid": "7", "name": "a"}), serde_json::json!({"id": "p1", "pid": 7, "name": "a"})] {
            assert!(parse_program(&args).is_none(), "{args}");
        }
        assert_eq!(parse_program(&serde_json::json!({"pid": 7, "name": "notas.exe"})), Some((7, "notas.exe")));

        let job = registry.register_for(Kind::Build, "build".into(), None, Some("chat-a".into())).unwrap();
        let id = job.id().to_owned();
        drop(job);
        assert!(resolve_owned(&registry, &id, "chat-a").is_none(), "weak registry entries do not keep a finished process alive");
    }
}
