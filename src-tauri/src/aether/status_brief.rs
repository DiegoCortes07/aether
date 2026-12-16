//! Standalone inventories from the same visible observations as Radar. A missing
//! observation is not a zero: let the regular turn look for further evidence.
use super::{investigation_intent, Aether};
use crate::assistant::{self, actions::targets, base_name, clean};

enum Question { Overview, Active, Working, Permission, Attention, Terminals }

impl Question {
    fn parse(text: &str) -> Option<Self> {
        // Only whole questions. A folder, time range, second request or action needs the full turn.
        if text.len() > 240 || text.chars().any(char::is_control) { return None; }
        let folded = investigation_intent::fold(text);
        let q = folded.trim().trim_start_matches('¿').trim_end_matches(['?', '.']).trim();
        let q = q.strip_suffix(" ahora mismo").or_else(|| q.strip_suffix(" ahora")).unwrap_or(q);
        Some(match q {
            "como van mis agentes" | "como van los agentes" | "como estan mis agentes"
            | "estado de mis agentes" | "dame un resumen de mis agentes"
            | "que agentes y proyectos ves en mi equipo" => Self::Overview,
            "que agentes estan activos" | "que agentes tengo activos" | "que agentes estan activos en mi equipo"
            | "que agentes estan activos y en que proyectos" | "que proyectos tienen agentes activos" => Self::Active,
            "que agentes estan trabajando" | "en que proyectos trabajan mis agentes"
            | "en que proyectos estan trabajando mis agentes" => Self::Working,
            "que agentes esperan mi permiso" | "que agentes estan esperando permiso"
            | "que agentes necesitan mi permiso" => Self::Permission,
            "que agentes necesitan mi atencion" => Self::Attention,
            "que terminales tengo abiertas" | "que terminales tengo abiertas en aether"
            | "que terminales tiene abiertas aether" => Self::Terminals,
            _ => return None,
        })
    }

    fn includes(&self, state: &str) -> bool {
        match self {
            Self::Overview => true,
            Self::Active => !matches!(state, "idle" | "interrupted"),
            Self::Working => matches!(state, "working" | "running-tool"),
            Self::Permission => state == "waiting-permission",
            Self::Attention => matches!(state, "waiting-permission" | "waiting-answer" | "error"),
            Self::Terminals => false,
        }
    }
}

pub(super) fn agent(id: &str) -> String {
    match id {
        "claude" => "Claude Code", "codex" => "Codex", "agy" => "Antigravity",
        "opencode" => "OpenCode", "deepseek" => "DeepSeek", other => other,
    }.to_owned()
}

pub(super) fn state(s: &str) -> &'static str {
    match s {
        "working" => "trabajando", "running-tool" => "ejecutando una herramienta",
        "waiting-permission" => "esperando tu permiso", "waiting-answer" => "esperando tu respuesta",
        "idle" => "en reposo", "interrupted" => "interrumpida", "error" => "con un error", _ => "activo",
    }
}

fn age(seconds: u64) -> String {
    if seconds < 60 { format!("hace {seconds} s") } else { format!("hace {} min", seconds / 60) }
}

// Fit whole rows, including the omitted count, in finish_turn's speech/history limit.
fn inventory(title: &str, rows: impl ExactSizeIterator<Item = String>) -> Option<String> {
    let total = rows.len();
    if total == 0 { return None; }
    let mut out = format!("{title} ({total}):");
    for (index, line) in rows.enumerate() {
        if out.chars().count() + line.chars().count() > 1_950 {
            out.push_str(&format!("\n… y {} más.", total - index));
            break;
        }
        out.push_str("\n- ");
        out.push_str(&line);
    }
    Some(out)
}

impl Aether {
    pub(super) fn status_brief(&self, user: &str, selected: Option<&str>) -> Option<String> {
        if selected.is_some() { return None; }
        let question = Question::parse(user)?;
        let hidden = self.hidden_session_ids();
        let hidden_id = |id: &str| hidden.contains(id) || hidden.contains(id.rsplit(':').next().unwrap_or(id));
        if matches!(question, Question::Terminals) {
            let host = self.snapshot.get();
            let elapsed = host.fresh_host_age()?;
            let visible: Vec<_> = host.terminals.into_iter().filter(|s| !self.assistant.internal_terminal(s)
                && !hidden_id(&format!("t-{}", s.id))
                && !s.linked_session_id.as_deref().is_some_and(hidden_id)
                && !s.agents.iter().any(|a| a.session_id.as_deref().is_some_and(hidden_id))).collect();
            let title = format!("Terminales abiertas solo en Aether, observadas {}", age(elapsed.as_secs()));
            return inventory(&title, targets(&visible).into_iter().map(|t| {
                format!("{} · {} · {}", clean(&t.reference, 70), clean(&t.agent, 32), clean(base_name(&t.cwd), 64))
            }));
        }

        let now = crate::collector::now_ms();
        let events = self.assistant.events();
        let mut rows = assistant::session_rows(&events);
        rows.retain(|r| !r.ended && r.parent.is_none() && !r.spawned && !hidden_id(&r.id)
            && now.checked_sub(r.last_ts).is_some_and(|ms| ms <= assistant::LIVE_WINDOW_MS)
            && question.includes(r.state));
        if !rows.iter().any(|r| r.project.is_some()) { return None; }
        // Session keys are normalized; recover spelling for display only, never resolve an ambiguous project here.
        let names: std::collections::HashMap<_, _> = events.iter().filter_map(|e| {
            Some((e.session_id.as_str(), e.project.as_deref().filter(|p| !p.trim().is_empty())?))
        }).collect();
        // Stable within each priority: session_rows is newest first. Never echo prompts or raw tool arguments.
        rows.sort_by_key(|r| !matches!(r.state, "waiting-permission" | "waiting-answer" | "error"));
        let title = format!("Sesiones principales · último estado observado en las últimas {} h", assistant::LIVE_WINDOW_MS / 3_600_000);
        inventory(&title, rows.into_iter().map(|r| {
            let project = r.project.as_deref().map(|key| {
                let path = names.get(r.id.as_str()).copied().filter(|p| assistant::norm(p) == key).unwrap_or(key);
                clean(base_name(path), 64)
            }).unwrap_or_else(|| "proyecto sin identificar".into());
            let who = if r.source.as_deref() == Some(crate::pi_session::SOURCE) {
                let model = if r.agent == "claude" { "Claude".to_owned() } else { agent(&r.agent) };
                format!("Gentle Shell ({model})")
            } else { agent(&r.agent) };
            let mut status = state(r.state).to_owned();
            if r.state == "running-tool" {
                if let Some((_, tool, detail)) = r.open_tools.last() {
                    status = format!("ejecutando {}", clean(tool, 40));
                    if let Some(path) = super::grounded_followup::edit_path(Some(tool), detail.as_deref()) {
                        status.push_str(&format!(" en {}", clean(base_name(&path), 64)));
                    }
                }
            }
            format!("{who} · {project}: {status} ({})", age((now - r.last_ts) / 1_000))
        }))
    }
}
