//! What AETHER sent an agent, for the screen to show it (`h` on the radar): the handoff of its mission, read back with
//! the same guards and redaction the agents' own reads have (`HandoffStore::read`), or, for a mission without one, the
//! task AETHER typed to it. The agent is found by what is known for sure, never by a guess: the host terminal a mission
//! of this run started (`Mission::hosted`), or the handoff its first prompt points to (`agents::handoff_mission`).
use super::*;

/// Bytes of a handoff the window reads at most (the store's own cap is 128 KiB; the JSON around it is a little more).
const READ_BUDGET: usize = 256 * 1024;
const NO_REQUEST: &str = "Esta sesión no tiene una petición de AETHER: no la lanzó una misión de esta ejecución ni apunta a un handoff.";
const UNREADABLE: &str = "No se pudo leer el handoff de esta misión.";

/// The request the window shows: what it is (`title`) and its text, as sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SentRequest {
    pub title: String,
    pub text: String,
}

impl Aether {
    /// The request AETHER sent the agent of the selected row: `hosted`, its host terminal (empty or `None` when Aether
    /// does not host it); `prompt`, the first prompt its events captured. The mission's handoff when there is one, else
    /// the task the mission typed; `Err` says why there is nothing to show.
    pub(crate) fn sent_request(&self, hosted: Option<&str>, prompt: Option<&str>) -> Result<SentRequest, String> {
        let pointed = prompt.and_then(agents::handoff_mission).map(str::to_owned);
        let hosted = hosted.filter(|h| !h.trim().is_empty());
        let mission = self.missions.lock().unwrap().iter().rev()
            .find(|m| hosted.is_some_and(|h| m.hosted == h) || pointed.as_deref() == Some(m.request.id.as_str()))
            .map(|m| (m.request.id.clone(), m.request.plan.slug.clone(), m.request.task.clone()));
        let Some(id) = pointed.or_else(|| mission.as_ref().map(|(id, ..)| id.clone())) else { return Err(NO_REQUEST.into()) };
        let name = mission.as_ref().map_or_else(|| id.clone(), |(_, slug, _)| format!("{slug} ({id})"));
        match self.read_handoff(&id) {
            Some(Ok(text)) => Ok(SentRequest { title: format!("Handoff · {name}"), text }),
            // No handoff file: what the mission typed is the whole request.
            Some(Err(())) | None => match mission {
                Some((_, _, task)) if !task.trim().is_empty() => Ok(SentRequest { title: format!("Petición enviada · {name}"), text: crate::assistant::redact(&task) }),
                _ => Err(UNREADABLE.into()),
            },
        }
    }

    /// The handoff of mission `id`, redacted: `None` without a store, `Some(Err)` when it has no readable file.
    fn read_handoff(&self, id: &str) -> Option<Result<String, ()>> {
        let store = self.handoff_store.lock().unwrap().clone()?;
        let read: serde_json::Value = serde_json::from_str(&store.read(id, READ_BUDGET)).unwrap_or_default();
        let text = read.get("text").and_then(|t| t.as_str()).filter(|_| matches!(read["state"].as_str(), Some("available" | "partial")));
        Some(match (text, read["state"].as_str()) {
            (Some(text), Some("partial")) => Ok(format!("{text}\n[truncado]")),
            (Some(text), _) => Ok(text.to_owned()),
            _ => Err(()),
        })
    }
}
