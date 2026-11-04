//! The world model: what AETHER knows at the start of every turn without being told.
//!
//! One compact text, rebuilt each turn from what Radar already observes. It is DATA (events can be
//! forged by any local process), so the prompt marks it as untrusted and no tool is ever triggered by
//! its contents. Sizes are bounded so the prompt always fits the provider's input limit.
use crate::assistant::{self, fmt_utc};
use crate::assistant::actions::{targets, Terminals};
use crate::model::AgentEvent;
use crate::monitor::Alert;
use crate::persistence::{AuditEntry, AutonomySettings, ProjectMemory};
use crate::terminal::protocol::{ProgramInfo, SessionInfo};

const OVERVIEW_CHARS: usize = 4_500;
const WORLD_CHARS: usize = 9_000;

pub struct WorldInput<'a> {
    pub events: &'a [AgentEvent],
    pub terminals: &'a [SessionInfo],
    pub programs: &'a [ProgramInfo],
    pub alerts: &'a [Alert],
    pub settings: AutonomySettings,
    pub roots: &'a [String],
    pub audit: &'a [AuditEntry],
    pub memory: &'a [ProjectMemory],
    /// Provider-reported quota, already bounded and labelled with source and confidence.
    pub quota: &'a str,
    pub now: u64,
}

fn cap(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_owned() } else { format!("{}…", s.chars().take(max.saturating_sub(1)).collect::<String>()) }
}

/// One line of text that may have been written by another process: no line breaks, no credentials.
fn line(s: &str, max: usize) -> String { assistant::clean(s, max) }

fn on(b: bool) -> &'static str { if b { "on" } else { "off" } }

/// The text put in front of the model at every turn.
pub fn world_text(w: &WorldInput) -> String {
    let mut out = format!("## Now\n{}\n\n", fmt_utc(w.now));
    let s = w.settings.effective();
    out.push_str(&format!(
        "## What you may do alone (user switches)\nmaster {} | investigate {} | proactive {} | simple messages {} | start agents {} | stop terminals {} | create projects {}\nAnything else waits for the user's yes in the chat.\n\n",
        on(w.settings.enabled), on(s.investigate), on(s.proactive), on(s.auto_message), on(s.auto_spawn), on(s.auto_kill), on(s.auto_create),
    ));
    out.push_str("## Working roots (you may create folders, projects and agents inside them)\n");
    if w.roots.is_empty() { out.push_str("(none)\n"); }
    for r in w.roots { out.push_str(&format!("- {}\n", line(r, 200))); }
    out.push('\n');
    out.push_str("## Programs you can start\n");
    let progs: Vec<String> = w.programs.iter().filter(|p| p.available && p.id != "shell" && p.id != "test-shell").map(|p| format!("{} ({})", line(&p.id, 30), line(&p.label, 30))).collect();
    out.push_str(&if progs.is_empty() { "(none available)\n\n".to_owned() } else { format!("{}\n\n", progs.join(", ")) });
    out.push_str("## Observation limits\nWorld/Hilo summarize the captured observation window, not lifetime history. Missing observations mean sin datos, not zero activity. Use source_coverage for capabilities and session_list/session_read for retained evidence; external terminal buffers are not attached.\n\n");
    out.push_str(w.quota);
    out.push('\n');
    out.push_str("## Agents and sessions\n");
    let waiting = assistant::waiting_sessions(w.events);
    let overview = assistant::global_overview(w.events, false, w.now);
    if w.events.is_empty() {out.push_str("sin datos: no captured agent events in this observation window.\n");}
    else {out.push_str(&cap(&overview, OVERVIEW_CHARS));}
    if !waiting.is_empty() {
        let tags: Vec<String> = waiting.iter().map(|s| assistant::short_session(s)).collect();
        out.push_str(&format!("Waiting at their own permission prompt (never type into them): {}\n", tags.join(", ")));
    }
    out.push('\n');
    out.push_str("## Terminals Radar hosts (use the ref as target)\n");
    let t = targets(w.terminals);
    if t.is_empty() { out.push_str("sin datos de terminales alojadas en esta instantánea; no informa de terminales externas.\n"); }
    for t in t.iter().take(12) {
        out.push_str(&format!("- {}: {} · {} ({})\n", t.reference, line(&t.agent, 30), line(&t.cwd, 80), if t.owner.is_some() { "can receive text and be stopped" } else { "can only be stopped" }));
    }
    out.push('\n');
    out.push_str("## Open alerts\n");
    if w.alerts.is_empty() { out.push_str("(none)\n"); }
    for a in w.alerts.iter().take(8) {
        let sessions: Vec<String> = a.sessions.iter().map(|s| assistant::short_session(s)).collect();
        out.push_str(&format!("- {:?} on {} (agent {})\n", a.kind, sessions.join(" + "), line(&a.agent, 20)));
    }
    out.push('\n');
    out.push_str("## What you did recently (audit)\n");
    if w.audit.is_empty() { out.push_str("(nothing yet)\n"); }
    for a in w.audit.iter().take(6) {
        out.push_str(&format!("- {} {} {}\n", fmt_utc(a.timestamp), line(&a.action_kind, 30), line(&a.execution_status, 20)));
    }
    out.push('\n');
    if !w.memory.is_empty() {
        out.push_str("## Remembered about projects\n");
        for m in w.memory.iter().take(3) {
            out.push_str(&format!("- {}: {}\n", line(&m.project_key, 80), line(&m.summary, 200)));
        }
        out.push('\n');
    }
    cap(&out, WORLD_CHARS)
}

/// Programs and terminals as the host reports them right now (empty when it is not running).
pub fn host_snapshot(term: Option<&dyn Terminals>) -> (Vec<SessionInfo>, Vec<ProgramInfo>) {
    match term {
        Some(t) => (t.list().unwrap_or_default(), t.programs().unwrap_or_default()),
        None => (vec![], vec![]),
    }
}
