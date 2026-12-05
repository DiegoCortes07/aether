//! The work-control operations of the typed commands (aether-tui-terminal-manager S13): answering an agent's permission
//! prompt, interrupting it, restarting it, and the read-only views behind `/alerts`, `/worktrees`, `/memory` and
//! `/profile`. They run only from `run_direct`, that is from a command the user typed: the model's tool table
//! (`run_tool_recorded`, `RULES`) does not name them.
//!
//! The three writes are terminal actions of the supervised registry (`assistant::actions`), through the very path of
//! `message_agent` and `stop_agent` (`act_with`): `term_key` presses ONE allowlisted key (Enter or Esc, never bytes from
//! anyone), `term_restart` stops a terminal and starts its program again in its folder, and `term_forget` (`/forget`,
//! terminal-manager S8) drops an ended terminal from the host's list. All always ask, are audited like every terminal
//! action and are checked again when the user says yes.
use super::super::projects::{display_path, guarded, Access};
use crate::aether::protocol::Call;
use crate::aether::{Aether, AetherEvent, ToolOutcome};
use crate::assistant::actions::{key_for, RawProposal, ACTION_FORGET, ACTION_KEY, ACTION_RESTART};
use crate::assistant::clean;
use crate::terminal::protocol::LaunchOptions;
use serde_json::{json, Value};

pub(super) const KEY: &str = "agent_key";
pub(super) const RESTART: &str = "restart_agent";
pub(super) const FORGET: &str = "forget_terminal";
pub(super) const ALERTS: &str = "work_alerts";
pub(super) const WORKTREES: &str = "work_worktrees";
pub(super) const MEMORY: &str = "work_memory";
pub(super) const PROFILES: &str = "gentle_profiles";
pub(super) const FOLDERS: &str = "launch_folders";
pub(super) const FORGET_FOLDER: &str = "forget_launch_folder";

const EXPLANATION: &str = "Pedido por el usuario con un comando";
const GENTLE_SHELL: &str = "gentle-shell";
/// Rows each view lists at most (the text is bounded again by the caller's budget).
const ALERT_ROWS: usize = 20;
const MISSION_ROWS: usize = 12;
const WORKTREE_ROWS: usize = 24;
const FIELD: usize = 200;
const NO_FOLDER: &str = "no sé de qué proyecto: selecciona en el radar una sesión de ese proyecto";
const NOT_A_REPO: &str = "esa carpeta no es un repositorio de git, o git no respondió";
const NOT_ALLOWED: &str = "esa carpeta no está en tus raíces de trabajo ni entre los proyectos que Radar vio; no la leí";

impl Aether {
    /// `/approve`, `/deny`, `/interrupt` (`args.key`: approve | deny | interrupt): one allowlisted key to that agent's
    /// terminal after the user's yes. An answer is offered only while the agent waits at its own permission prompt.
    pub(super) fn agent_key(&self, call: &Call) -> ToolOutcome {
        let intent = call.text("key");
        if key_for(&intent).is_none() {
            return self.refuse(KEY, "esa tecla no está permitida: solo approve, deny o interrupt");
        }
        let title = match intent.as_str() { "approve" => "Aprobar un permiso", "deny" => "Rechazar un permiso", _ => "Interrumpir un agente" };
        let raw = RawProposal {
            title: title.into(), target_session: call.text("target"), action: ACTION_KEY.into(), payload: intent,
            explanation: EXPLANATION.into(), launch: LaunchOptions::default(),
        };
        self.act_with(raw, None, vec![], true)
    }

    /// `/restart`: that terminal's program again in the same folder, resuming its linked session when one is known,
    /// after stopping it when it still runs. `args.profile` (the run's default of `/profile`) only applies to Gentle
    /// Shell, and is checked against the saved profiles like a `start_agent` one.
    pub(super) fn restart_agent(&self, call: &Call) -> ToolOutcome {
        let target = call.text("target");
        let list = self.assistant.terminals().and_then(|t| t.list().ok()).unwrap_or_default();
        let program = target.strip_prefix("t-").and_then(|id| list.iter().find(|s| s.id == id)).map(|s| s.program.clone()).unwrap_or_default();
        let profile = Some(call.text("profile")).filter(|p| !p.is_empty() && program == GENTLE_SHELL);
        if let Err(why) = self.check_profile(profile.as_deref()) {
            return self.refuse(RESTART, &why);
        }
        let raw = RawProposal {
            title: "Reiniciar un agente".into(), target_session: target, action: ACTION_RESTART.into(), payload: program,
            explanation: EXPLANATION.into(), launch: LaunchOptions { profile, ..LaunchOptions::default() },
        };
        self.act_with(raw, None, vec![], true)
    }

    /// `/forget` (and `d` on the radar, terminal-manager S8): an ended terminal leaves the host's list, with the output it
    /// kept, after the user's yes. Refused while it is alive (`actions::forget_alive`); the registry checks it again when
    /// the user says yes, and offers the action only to a typed command.
    pub(super) fn forget_terminal(&self, call: &Call) -> ToolOutcome {
        let raw = RawProposal {
            title: "Olvidar una terminal".into(), target_session: call.text("target"), action: ACTION_FORGET.into(), payload: String::new(),
            explanation: EXPLANATION.into(), launch: LaunchOptions::default(),
        };
        self.act_with(raw, None, vec![], true)
    }

    /// `/alerts`: the sessions that need the user now (waiting for permission, or in error), newest first, within the
    /// live window, each with the `t-` ref of the hosted terminal that runs it, when one does. Read-only.
    pub(super) fn work_alerts(&self, budget: usize) -> ToolOutcome {
        self.state("investigando");
        let now = crate::collector::now_ms();
        let list = self.assistant.terminals().and_then(|t| t.list().ok()).unwrap_or_default();
        let hosted = |session: &str| {
            list.iter()
                .find(|s| s.linked_session_id.as_deref() == Some(session) || s.agents.iter().any(|a| a.session_id.as_deref() == Some(session)))
                .map(|s| format!("t-{}", s.id))
        };
        let found: Vec<_> = crate::assistant::session_rows(&self.assistant.events())
            .into_iter()
            .filter(|r| !r.ended && matches!(r.state, "waiting-permission" | "waiting-answer" | "error") && now.saturating_sub(r.last_ts) <= crate::assistant::LIVE_WINDOW_MS)
            .collect();
        let cut = found.len() > ALERT_ROWS;
        let rows: Vec<Value> = found.into_iter().take(ALERT_ROWS).map(|r| json!({
            "session": clean(&r.id, FIELD), "agent": clean(&r.agent, 40), "project": r.project.as_deref().map(|p| clean(p, FIELD)),
            "state": r.state, "target": hosted(&r.id), "agoSecs": now.saturating_sub(r.last_ts) / 1000,
        })).collect();
        let answer = fit(json!({ "state": "alerts", "rows": rows, "truncated": cut }), "rows", budget);
        self.emit(AetherEvent::Tool { tool: ALERTS.into(), ok: true, summary: "alertas consultadas".into() });
        ToolOutcome::Result(answer)
    }

    /// `/worktrees [repo]`: the missions' worktrees of this run (repository, branch, folder, terminal, whether it still
    /// runs, and `discarded` once a `/discard` deleted the folder and the branch) and, for `args.repo`, what
    /// `git worktree list --porcelain` says there, read through the runner the dispatch uses. The folder passes the
    /// project guards first (`projects::guarded`); nothing is written.
    pub(super) fn work_worktrees(&self, call: &Call, budget: usize) -> ToolOutcome {
        self.state("investigando");
        let list = self.assistant.terminals().and_then(|t| t.list().ok()).unwrap_or_default();
        let missions: Vec<Value> = self.missions.lock().unwrap().iter().rev().take(MISSION_ROWS).map(|m| json!({
            "slug": m.request.plan.slug, "repo": m.request.plan.repo.to_string_lossy(), "branch": m.request.plan.branch,
            "folder": m.request.plan.path.to_string_lossy(), "terminal": format!("t-{}", m.hosted),
            "alive": list.iter().any(|s| s.id == m.hosted && s.alive), "discarded": m.discarded,
        })).collect();
        let mut answer = json!({ "state": "worktrees", "missions": missions, "truncated": false });
        let repo = call.text("repo");
        if !repo.is_empty() {
            match guarded(&repo, &Access { roots: self.roots(), seen: self.known_projects() }, false) {
                Ok(path) => match self.runner.run("git", &["worktree".into(), "list".into(), "--porcelain".into()], &path) {
                    Ok((0, out)) => {
                        let (trees, cut) = porcelain(&out);
                        answer["repo"] = json!(display_path(&path));
                        answer["worktrees"] = Value::Array(trees);
                        answer["truncated"] = json!(cut);
                    }
                    _ => answer["repoNote"] = json!(NOT_A_REPO),
                },
                Err(_) => answer["repoNote"] = json!(NOT_ALLOWED),
            }
        }
        let answer = fit(fit_value(answer, "worktrees", budget), "missions", budget);
        self.emit(AetherEvent::Tool { tool: WORKTREES.into(), ok: true, summary: "worktrees consultados".into() });
        ToolOutcome::Result(answer)
    }

    /// `/memory [consulta]`: Engram's status and, for `args.folder` (the selected project), its recent context or a search
    /// for `args.query`. The project key is only ever the one Engram maps to that exact directory (`memory_projects`):
    /// a basename candidate is listed, never read. The reads are the memory tools' own (`memory_tool`): bounded and masked.
    pub(super) fn work_memory(&self, call: &Call, budget: usize) -> ToolOutcome {
        let mut answer = json!({ "state": "memory", "status": self.memory_status_label() });
        let folder = call.text("folder");
        if folder.is_empty() {
            answer["note"] = json!(NO_FOLDER);
            return ToolOutcome::Result(answer.to_string());
        }
        answer["folder"] = json!(clean(&folder, FIELD));
        let found = outcome_value(self.memory_projects_tool(&Call { tool: "memory_projects".into(), args: json!({ "folder": folder }) }, budget));
        let Some(project) = found["mapping"]["status"].as_str().filter(|s| *s == "exact").and(found["mapping"]["project"].as_str()).map(str::to_owned) else {
            answer["note"] = found.get("reason").cloned().unwrap_or_else(|| json!("Engram no tiene una clave de proyecto para esa carpeta exacta"));
            answer["candidates"] = found["mapping"]["candidates"].clone();
            return ToolOutcome::Result(answer.to_string());
        };
        let query = call.text("query");
        let read = if query.is_empty() {
            Call { tool: "memory_context".into(), args: json!({ "project": project }) }
        } else {
            Call { tool: "memory_search".into(), args: json!({ "project": project, "query": query, "limit": 5 }) }
        };
        answer["project"] = json!(project);
        answer["memory"] = outcome_value(self.memory_tool(&read, budget.saturating_sub(512)));
        ToolOutcome::Result(answer.to_string())
    }

    /// `/profile [perfil]`: the saved Gentle Shell profiles (read-only); with `args.name`, that name checked against
    /// them first (a profile that is not saved is refused naming the ones that are).
    pub(super) fn work_profiles(&self, call: &Call) -> ToolOutcome {
        let raw_name = call.text("name");
        let name = crate::terminal::gentle_profiles::canonical_name(&raw_name).to_owned();
        if !name.is_empty() {
            if let Err(why) = self.check_profile(Some(&name)) {
                return self.refuse(PROFILES, &why);
            }
            if let Some(m) = self.assistant.memory() {
                let _ = m.set_selected_gentle_profile(Some(&name));
            }
        }
        let rows: Vec<Value> = self.profiles().iter().map(|p| json!({
            "name": p.name, "orchestrator": p.orchestrator_model, "thinking": p.orchestrator_thinking, "worker": p.worker_model, "active": p.active,
        })).collect();
        ToolOutcome::Result(json!({ "state": "profiles", "profiles": rows, "chosen": Some(name).filter(|n| !n.is_empty()) }).to_string())
    }

    /// `/folders`: the approved launch folders, oldest first (`assistant::actions::folders`).
    pub(super) fn work_launch_folders(&self, budget: usize) -> ToolOutcome {
        ToolOutcome::Result(fit(json!({ "state": "launch_folders", "folders": self.assistant.launch_folders(), "truncated": false }), "folders", budget))
    }

    /// `/folders forget <carpeta>`: revokes one at once, audited; the next start there asks again. Nothing is asked
    /// first: it only narrows what starts without the user's yes.
    pub(super) fn forget_launch_folder(&self, call: &Call) -> ToolOutcome {
        match self.assistant.forget_launch_folder(&call.text("folder")) {
            Ok(folder) => {
                self.emit(AetherEvent::Tool { tool: FORGET_FOLDER.into(), ok: true, summary: clean(&folder, 120) });
                ToolOutcome::Result(json!({ "state": "launch_folders", "forgotten": folder }).to_string())
            }
            Err(why) => self.refuse(FORGET_FOLDER, &why),
        }
    }
}

/// A tool's JSON answer as a value (a refusal or a question is a `reason`).
fn outcome_value(outcome: ToolOutcome) -> Value {
    match outcome {
        ToolOutcome::Result(text) | ToolOutcome::Ask(text) => serde_json::from_str(&text).unwrap_or_else(|_| json!({ "state": "unavailable", "reason": clean(&text, FIELD) })),
    }
}

/// `value` as text within `budget`, dropping the last rows of `key` (whole rows: a cut object would not be an answer).
fn fit(value: Value, key: &str, budget: usize) -> String {
    fit_value(value, key, budget).to_string()
}

fn fit_value(mut value: Value, key: &str, budget: usize) -> Value {
    while value.to_string().chars().count() > budget {
        let Some(rows) = value.get_mut(key).and_then(Value::as_array_mut).filter(|r| !r.is_empty()) else { break };
        rows.pop();
        value["truncated"] = json!(true);
    }
    value
}

/// The entries of `git worktree list --porcelain`: path, branch (or detached), head and the locked/prunable/bare marks;
/// at most `WORKTREE_ROWS`, and whether more were listed.
fn porcelain(out: &str) -> (Vec<Value>, bool) {
    let mut rows: Vec<Value> = Vec::new();
    for line in out.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            if rows.len() == WORKTREE_ROWS { return (rows, true); }
            rows.push(json!({ "path": clean(path, 300), "branch": null, "head": null, "detached": false, "locked": false, "prunable": false, "bare": false }));
            continue;
        }
        let Some(row) = rows.last_mut() else { continue };
        if let Some(head) = line.strip_prefix("HEAD ") {
            row["head"] = json!(head.chars().take(7).collect::<String>());
        } else if let Some(branch) = line.strip_prefix("branch ") {
            row["branch"] = json!(clean(branch.strip_prefix("refs/heads/").unwrap_or(branch), 120));
        } else {
            for mark in ["detached", "locked", "prunable", "bare"] {
                if line == mark || line.starts_with(&format!("{mark} ")) {
                    row[mark] = json!(true);
                }
            }
        }
    }
    (rows, false)
}
