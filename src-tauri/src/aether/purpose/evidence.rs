//! Deterministic, identity-bound evidence for a saved purpose. This module
//! reads only already-observed events and bounded local records; it never
//! starts work, asks an agent, or treats an agent's claim as verification.

use crate::aether::{agents, attention::{goals::origin, root, usable_id}, context, read_progress, Aether};
use crate::assistant::{self, SessionRow};
use crate::model::{AgentEvent, Kind};
use crate::monitor::AlertKind;
use crate::persistence::verify_receipts::{self, ReceiptFilter, ReceiptRow};
use crate::persistence::{AuditEntry, MissionBrief};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum Link {
    Session {
        source: String,
        id: String,
        project: Option<String>,
        #[serde(default)]
        agent: Option<String>,
    },
    Mission { id: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Resolution { Bound(Link), Missing, Ambiguous }

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(in crate::aether) enum SignalKind {
    Reported,
    NeedsInput,
    Permission,
    RepeatedFailure,
    Stalled,
    Collision,
    VerificationPassed,
    VerificationFailed,
    Integrated,
    Reopened,
}

impl SignalKind {
    pub(in crate::aether) fn slug(self) -> &'static str {
        match self {
            Self::Reported => "reported",
            Self::NeedsInput => "needs_input",
            Self::Permission => "permission",
            Self::RepeatedFailure => "repeated_failure",
            Self::Stalled => "stalled",
            Self::Collision => "collision",
            Self::VerificationPassed => "verification_passed",
            Self::VerificationFailed => "verification_failed",
            Self::Integrated => "integrated",
            Self::Reopened => "reopened",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Signal {
    pub kind: SignalKind,
    pub at: u64,
    pub key: String,
    pub detail: String,
}

/// Cached read-only Git ancestry + commit timestamp per `(norm(repo), head)` owned by `Lookout`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(in crate::aether) struct IntegrationGitCheck {
    pub in_main: bool,
    pub commit_ts_ms: Option<u64>,
}

pub(in crate::aether) type IntegrationCache = HashMap<(String, String), IntegrationGitCheck>;

const MAX_INTEGRATION_CACHE: usize = 128;

/// Normalized claim key (`"{source}:{id}:{event_ts}:{kind}"`, stripping any `"bf-"` prefix)
/// so live events and post-restart backfilled twins deduplicate to one identical key.
pub(in crate::aether) fn normalized_claim_key(source: &str, id: &str, event_ts: u64, kind: &str) -> String {
    let norm_id = id.strip_prefix("bf-").unwrap_or(id);
    let norm_source = source.strip_prefix("bf-").unwrap_or(source);
    format!("{norm_source}:{norm_id}:{event_ts}:{kind}")
}

/// A short-lived view; callers retain only the exact `Link`, never a roster or
/// inferred identity. Event and mission reads are bounded by the host's current
/// in-memory snapshot and the mission brief store's existing cap.
pub(super) struct Probe<'a> {
    aether: &'a Aether,
    rows: Vec<SessionRow>,
    missions: Vec<MissionBrief>,
    by_session: HashMap<String, Vec<&'a AgentEvent>>,
    hidden: HashSet<String>,
    candidates: Vec<Candidate>,
    now: u64,
}

#[derive(Clone)]
struct Candidate {
    link: Link,
    aliases: Vec<String>,
    live: bool,
    mission: Option<String>,
}

struct ScopedSession {
    source: String,
    id: String,
    project: Option<String>,
    agent: Option<String>,
    mission: Option<String>,
}

struct IntegrationTarget {
    source: String,
    id: String,
    mission_id: Option<String>,
    branch: Option<String>,
    repo: String,
    head: String,
    in_memory_merged: bool,
}

impl<'a> Probe<'a> {
    pub(super) fn new(aether: &'a Aether, events: &'a [AgentEvent], now: u64) -> Self {
        let missions = aether.assistant.memory().map(|memory| memory.mission_briefs()).unwrap_or_default();
        let rows = assistant::session_rows(events);
        let hidden = aether.hidden_session_ids();
        let mut by_session = HashMap::<String, Vec<&AgentEvent>>::new();
        for event in events { by_session.entry(event.session_id.clone()).or_default().push(event); }
        let mut probe = Self { aether, rows, missions, by_session, hidden, candidates: Vec::new(), now };
        probe.candidates = probe.build_candidates();
        probe
    }

    /// Resolve a concrete tag/mission or a confident name mention. Selection
    /// is considered only for an explicitly deictic phrase; it never fills in
    /// a missing named id and never rescues an ambiguous name.
    pub(super) fn resolve(&self, text: &str, selected: Option<&str>) -> Resolution {
        let folded = context::work_state::fold(text);
        if folded.is_empty() || folded.len() > 220 || text.contains(['\n', '\r']) { return Resolution::Missing; }
        resolve_candidates(&self.candidates, text, selected)
    }

    /// Returns only post-cursor evidence using a fresh local Git cache.
    pub(super) fn signals(&self, link: &Link, after: u64) -> Vec<Signal> {
        let mut cache = IntegrationCache::default();
        self.signals_cached(link, after, &mut cache)
    }

    /// Returns only post-cursor evidence. A root report is a reported claim,
    /// not a verified result; ambiguous sources, hidden sessions and private
    /// folders are excluded before aggregation. Backfilled `bf-` events are
    /// allowed iff `event.ts > after` (S14 post-restart catch-up) and deduplicate
    /// with live twins via normalized `claim_key`.
    pub(super) fn signals_cached(&self, link: &Link, after: u64, cache: &mut IntegrationCache) -> Vec<Signal> {
        let mut scoped = self.sessions_for(link);
        let has_live_session_match = !scoped.is_empty();
        // A bounded event window may be empty after a restart. An already bound
        // identity can still match local receipts or Git integration evidence,
        // including when `project` is `None`. Never rebind by name, or fall
        // back this way when the current roster actually contradicts the link.
        if let Link::Session { id, source, project, agent } = link {
            if scoped.is_empty() && !self.by_session.contains_key(id) && usable_id(id)
                && !self.hidden.contains(read_progress::bare_session_id(id))
                && !project.as_deref().is_some_and(|p| self.aether.assistant.internal_folder(p))
            {
                scoped.push(ScopedSession {
                    source: source.clone(),
                    id: id.clone(),
                    project: project.clone(),
                    agent: agent.clone(),
                    mission: None,
                });
            }
        }
        let mission_id = match link {
            Link::Mission { id } => Some(id.as_str()),
            Link::Session { .. } => scoped.iter().find_map(|s| s.mission.as_deref()),
        };

        let mut out = Vec::new();
        for s in &scoped {
            let own: Vec<_> = self.by_session.get(&s.id).into_iter().flatten()
                .filter(|event| root(event) && !assistant::pi_metadata(event)).copied()
                .filter(|event| {
                    origin(event) == Some(s.source.as_str())
                        && event.ts > after && event.ts <= self.now
                        && event.project.as_deref().is_none_or(|event_project| {
                            s.project.as_deref().is_none_or(|p| assistant::norm(event_project) == assistant::norm(p))
                        })
                })
                .collect();
            for event in &own {
                if event.kind == Kind::Message && event.declares_roster_work_done() {
                    out.push(signal(SignalKind::Reported, event.ts, &s.source, &s.id,
                        "El agente informó que terminó; esto no demuestra que el resultado ni las pruebas estén verificados."));
                }
                if event.kind == Kind::PermissionRequest && !own.iter().any(|later| later.ts >= event.ts
                    && matches!(later.kind, Kind::PermissionResolved | Kind::Prompt | Kind::Message | Kind::SessionEnd))
                {
                    out.push(signal(SignalKind::NeedsInput, event.ts, &s.source, &s.id,
                        "El evento observado registra una solicitud de permiso. Revisa la terminal; no la aprobé ni ejecuté acciones."));
                }
                if event.kind == Kind::Message && event.asks && !own.iter().any(|later| later.ts > event.ts
                    && matches!(later.kind, Kind::Prompt | Kind::Message | Kind::SessionStart | Kind::SessionEnd))
                {
                    out.push(signal(SignalKind::NeedsInput, event.ts, &s.source, &s.id,
                        "El agente terminó un mensaje con una pregunta. Revisa la conversación antes de responder."));
                }
                if event.kind == Kind::SessionStart && event.ts > after {
                    out.push(signal(SignalKind::Reopened, event.ts, &s.source, &s.id,
                        "La sesión volvió a iniciar; el aviso anterior no debe tomarse como cierre final."));
                }
            }
            if let Some(last_report) = own.iter()
                .filter(|event| event.kind == Kind::Message && event.declares_roster_work_done())
                .max_by_key(|event| event.ts)
            {
                if let Some(reopened) = own.iter()
                    .filter(|event| event.ts > last_report.ts && matches!(event.kind, Kind::Prompt | Kind::ModelCall))
                    .min_by_key(|event| event.ts)
                {
                    out.push(signal(SignalKind::Reopened, reopened.ts, &s.source, &s.id,
                        "Hubo actividad posterior al informe; el cierre anterior ya no describe la sesión actual."));
                }
            }
        }

        // Stored receipts are historical facts only. Join on session + masked
        // project (or session-only when project is None), match expected agent
        // (with Pi/Gentle-Shell legacy fallback), require a concrete lowercase
        // revision and native `verify_run` provenance.
        let mut matched_receipts: Vec<(String, String, ReceiptRow)> = Vec::new();
        if let Some(memory) = self.aether.assistant.memory() {
            for s in scoped.iter().take(8) {
                let Ok(receipts) = memory.verify_receipts(
                    ReceiptFilter { session_id: Some(s.id.as_str()), project: s.project.as_deref() },
                    4,
                ) else { continue; };
                for receipt in receipts.into_iter().filter(|receipt| {
                    receipt.created_ms > after && receipt.created_ms <= self.now
                        && receipt.session_id.as_str() == s.id.as_str()
                        && s.project.as_deref().is_none_or(|p| receipt.project == verify_receipts::masked_project(p))
                        && !self.aether.assistant.internal_folder(&receipt.project)
                        && receipt_agent_matches(&receipt.agent, &s.source, s.agent.as_deref())
                        && receipt.source.kind == "verify_run"
                        && receipt.head.as_deref().is_some_and(concrete_head)
                }) {
                    if let Some(sig) = receipt_signal(&s.source, &s.id, &receipt) {
                        out.push(sig);
                    }
                    matched_receipts.push((s.source.clone(), s.id.clone(), receipt));
                }
            }

            // Post-restart fallback for `Link::Mission` when the event window no longer
            // holds its root session: read verify receipts scoped to the mission's
            // dedicated worktree (never for shared folder missions without a branch).
            if scoped.is_empty() {
                if let Link::Mission { id } = link {
                    if let Some((_, worktree, branch)) = self.mission_metadata(id) {
                        if !branch.is_empty() && !worktree.is_empty()
                            && !self.aether.assistant.internal_folder(&worktree)
                        {
                            let expected_project = verify_receipts::masked_project(&worktree);
                            if let Ok(receipts) = memory.verify_receipts(
                                ReceiptFilter { session_id: None, project: Some(&worktree) },
                                4,
                            ) {
                                for receipt in receipts.into_iter().filter(|receipt| {
                                    receipt.created_ms > after && receipt.created_ms <= self.now
                                        && receipt.project == expected_project
                                        && !self.hidden.contains(read_progress::bare_session_id(&receipt.session_id))
                                        && receipt.source.kind == "verify_run"
                                        && receipt.head.as_deref().is_some_and(concrete_head)
                                }) {
                                    if let Some(sig) = receipt_signal("mission", id, &receipt) {
                                        out.push(sig);
                                    }
                                    matched_receipts.push(("mission".into(), id.clone(), receipt));
                                }
                            }
                        }
                    }
                }
            }

            // Real `SignalKind::Integrated`: verify via in-memory `missions` (`merged.is_some()`),
            // `action_audit_log` (`approved_by_user=1 AND execution_status='ok'`), read-only Git
            // `merge-base --is-ancestor <head> main` (cached per `(repo, head)`), and passive
            // binary mtime check against commit timestamp.
            self.collect_integrated_signals(
                &memory,
                link,
                mission_id,
                &matched_receipts,
                after,
                cache,
                &mut out,
            );
        }

        // Monitor alerts are already bounded, live observations and are linked
        // only by their exact session id. They do not create a second watcher.
        if has_live_session_match
            && self.aether.assistant.memory().is_some_and(|memory| memory.settings().effective().proactive)
        {
            for alert in self.aether.monitor.open_alerts().into_iter().filter(|alert| {
                alert.ts > after && alert.ts <= self.now
                    && !alert.project.as_deref().is_some_and(|project| self.aether.assistant.internal_folder(project))
            }) {
                for s in &scoped {
                    if !alert.sessions.contains(&s.id)
                        || s.project.as_deref().is_some_and(|expected| {
                            alert.project.as_deref()
                                .is_none_or(|observed| assistant::norm(expected) != assistant::norm(observed))
                        })
                    {
                        continue;
                    }
                    let (kind, detail) = match alert.kind {
                        AlertKind::UnattendedBlock => (SignalKind::Permission,
                            "El monitor observó un bloqueo que puede requerir intervención. Compruébalo; no resolví el permiso."),
                        AlertKind::ExecutionLoop => (SignalKind::RepeatedFailure,
                            "El monitor observó fallos repetidos. Revisa el último intento antes de decidir qué hacer."),
                        AlertKind::FileCollision => (SignalKind::Collision,
                            "El monitor observó una posible colisión de archivos. Revisa los cambios antes de integrarlos."),
                        AlertKind::StalledSession => (SignalKind::Stalled,
                            "El monitor observó una pausa prolongada. Comprueba si la sesión necesita tu intervención."),
                    };
                    out.push(signal(kind, alert.ts, &s.source, &s.id, detail));
                }
            }
        }

        // One newest item per kind, stable on timestamp ties. A later reopen
        // suppresses a prior report so a stale completion cannot be replayed.
        out.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| b.at.cmp(&a.at)).then_with(|| a.key.cmp(&b.key)));
        out.dedup_by(|later, earlier| later.kind == earlier.kind);
        if let Some(reopened_at) = out.iter().filter(|s| matches!(s.kind, SignalKind::Reported | SignalKind::Reopened))
            .map(|s| s.at).max()
        {
            out.retain(|s| !matches!(s.kind, SignalKind::Reported | SignalKind::Reopened | SignalKind::NeedsInput
                | SignalKind::Stalled | SignalKind::Permission | SignalKind::RepeatedFailure | SignalKind::Collision)
                || s.at >= reopened_at);
        }
        out.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.key.cmp(&b.key)));
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_integrated_signals(
        &self,
        memory: &crate::persistence::Memory,
        link: &Link,
        mission_id: Option<&str>,
        matched_receipts: &[(String, String, ReceiptRow)],
        after: u64,
        cache: &mut IntegrationCache,
        out: &mut Vec<Signal>,
    ) {
        let audit_rows = memory.integration_audit_rows(after, self.now);
        if audit_rows.is_empty() {
            return;
        }
        let mut targets: Vec<IntegrationTarget> = Vec::new();

        // 1. Check in-memory mission state first. If a mission is in-memory and
        // explicitly discarded or NOT merged yet, never treat it as integrated.
        let mut in_memory_blocks_integration = false;
        if let Some(mid) = mission_id {
            let guard = self.aether.missions.lock().unwrap();
            if let Some(m) = guard.iter().find(|m| m.request.id == mid) {
                if m.discarded || m.merged.is_none() {
                    in_memory_blocks_integration = true;
                } else if let Some(merged_commit) = m.merged.as_deref().filter(|h| concrete_head(h)) {
                    let repo = m.request.plan.repo.to_string_lossy().into_owned();
                    if !repo.is_empty() && !self.aether.assistant.internal_folder(&repo) {
                        let (source, id) = match link {
                            Link::Session { source, id, .. } => (source.clone(), id.clone()),
                            Link::Mission { id } => ("mission".into(), id.clone()),
                        };
                        targets.push(IntegrationTarget {
                            source,
                            id,
                            mission_id: Some(mid.to_owned()),
                            branch: Some(m.request.plan.branch.clone()).filter(|b| !b.is_empty()),
                            repo,
                            head: merged_commit.to_owned(),
                            in_memory_merged: true,
                        });
                    }
                }
            }
        }
        if in_memory_blocks_integration {
            return;
        }

        // 2. Post-restart mission brief fallback (when not in-memory): use matched
        // receipt head or resolve the mission branch tip in its worktree/repo.
        if targets.is_empty() {
            if let Some(mid) = mission_id {
                if let Some((repo_opt, worktree, branch)) = self.mission_metadata(mid) {
                    let repo = repo_opt
                        .or_else(|| (!worktree.is_empty() && Path::new(&worktree).exists()).then(|| worktree.clone()))
                        .or_else(|| audit_repo_for_branch(&audit_rows, &branch, mid));
                    if let Some(repo) = repo.filter(|r| !r.is_empty() && !self.aether.assistant.internal_folder(r)) {
                        let receipt_head = matched_receipts.iter()
                            .find_map(|(_, _, r)| r.head.as_deref().filter(|h| concrete_head(h)).map(str::to_owned));
                        let head = receipt_head.or_else(|| {
                            (!branch.is_empty()).then(|| self.resolve_branch_head(&repo, &branch)).flatten()
                        });
                        if let Some(head) = head {
                            let (source, id) = match link {
                                Link::Session { source, id, .. } => (source.clone(), id.clone()),
                                Link::Mission { id } => ("mission".into(), id.clone()),
                            };
                            targets.push(IntegrationTarget {
                                source,
                                id,
                                mission_id: Some(mid.to_owned()),
                                branch: (!branch.is_empty()).then_some(branch),
                                repo,
                                head,
                                in_memory_merged: false,
                            });
                        }
                    }
                }
            }
        }

        // 3. Verified receipts with a concrete head (covers non-mission worktree integrations).
        for (source, id, receipt) in matched_receipts {
            let Some(head) = receipt.head.as_deref().filter(|h| concrete_head(h)) else { continue; };
            if receipt.project.is_empty() || self.aether.assistant.internal_folder(&receipt.project) { continue; }
            if targets.iter().any(|t| t.head == head && assistant::norm(&t.repo) == assistant::norm(&receipt.project)) {
                continue;
            }
            targets.push(IntegrationTarget {
                source: source.clone(),
                id: id.clone(),
                mission_id: mission_id.map(str::to_owned),
                branch: mission_id.and_then(|mid| self.mission_metadata(mid)).map(|(_, _, b)| b).filter(|b| !b.is_empty()),
                repo: receipt.project.clone(),
                head: head.to_owned(),
                in_memory_merged: false,
            });
        }

        let exe_mtime_ms = current_exe_mtime_ms();
        for target in targets {
            let Some(audit) = audit_rows.iter().find(|row| audit_matches_target(row, &target)) else {
                continue;
            };
            let check = self.check_git_integrated(&target.repo, &target.head, cache);
            if !check.in_main {
                continue;
            }
            let short_head: String = target.head.chars().take(8).collect();
            let detail = integration_detail(&short_head, check.commit_ts_ms, exe_mtime_ms);
            let at = audit.timestamp;
            out.push(Signal {
                kind: SignalKind::Integrated,
                at,
                key: normalized_claim_key(&target.source, &target.id, at, SignalKind::Integrated.slug()),
                detail,
            });
        }
    }

    fn mission_metadata(&self, mission_id: &str) -> Option<(Option<String>, String, String)> {
        if let Some(m) = self.aether.missions.lock().unwrap().iter().find(|m| m.request.id == mission_id) {
            return Some((
                Some(m.request.plan.repo.to_string_lossy().into_owned()),
                m.request.plan.path.to_string_lossy().into_owned(),
                m.request.plan.branch.clone(),
            ));
        }
        self.missions.iter().find(|m| m.id == mission_id)
            .map(|m| (None, m.worktree.clone(), m.branch.clone()))
    }

    fn resolve_branch_head(&self, repo: &str, branch: &str) -> Option<String> {
        let rev = format!("refs/heads/{branch}^{{commit}}");
        let args = vec!["rev-parse".into(), "--verify".into(), "--quiet".into(), rev];
        let Ok((0, out)) = self.aether.runner.run_readonly_git(&args, Path::new(repo)) else { return None; };
        out.lines().rev().find(|l| !l.trim().is_empty())
            .map(|l| l.trim().to_owned())
            .filter(|h| concrete_head(h))
    }

    fn check_git_integrated(&self, repo: &str, head: &str, cache: &mut IntegrationCache) -> IntegrationGitCheck {
        let key = (assistant::norm(repo), head.to_owned());
        if let Some(cached) = cache.get(&key) {
            return cached.clone();
        }
        let repo_path = Path::new(repo);
        let args = vec![
            "merge-base".into(),
            "--is-ancestor".into(),
            head.to_owned(),
            "main".into(),
        ];
        let check = match self.aether.runner.run_readonly_git(&args, repo_path) {
            Ok((0, _)) => {
                let ts_args = vec![
                    "show".into(),
                    "-s".into(),
                    "--format=%ct".into(),
                    head.to_owned(),
                ];
                let commit_ts_ms = self.aether.runner.run_readonly_git(&ts_args, repo_path)
                    .ok()
                    .filter(|(code, _)| *code == 0)
                    .and_then(|(_, out)| {
                        out.lines().rev().find(|l| !l.trim().is_empty())
                            .and_then(|l| l.trim().parse::<u64>().ok())
                            .and_then(|secs| secs.checked_mul(1_000))
                    });
                IntegrationGitCheck { in_main: true, commit_ts_ms }
            }
            _ => IntegrationGitCheck { in_main: false, commit_ts_ms: None },
        };
        if cache.len() >= MAX_INTEGRATION_CACHE {
            cache.clear();
        }
        cache.insert(key, check.clone());
        check
    }

    /// A mission has a focused ambient session only when the existing handoff
    /// or worktree evidence identifies exactly one visible root session.
    pub(super) fn session(&self, link: &Link) -> Option<String> {
        let sessions = self.sessions_for(link);
        (sessions.len() == 1).then(|| sessions[0].id.clone())
    }

    fn build_candidates(&self) -> Vec<Candidate> {
        let mut out = Vec::new();
        for row in &self.rows {
            if row.spawned || row.parent.is_some() || !usable_id(&row.id) || row.state == "interrupted"
                || self.hidden.contains(read_progress::bare_session_id(&row.id))
                || row.project.as_deref().is_some_and(|p| self.aether.assistant.internal_folder(p))
            {
                continue;
            }
            let own: Vec<_> = self.by_session.get(&row.id).into_iter().flatten()
                .filter(|event| root(event) && !assistant::pi_metadata(event) && event.ts <= self.now).copied().collect();
            let sources: HashSet<_> = own.iter().filter_map(|e| origin(e)).collect();
            if sources.len() != 1 { continue; }
            let source = sources.into_iter().next().unwrap().to_owned();
            let project = row.project.clone();
            if own.iter().any(|event| origin(event) != Some(source.as_str()) ||
                event.project.as_deref().is_some_and(|p| project.as_deref().is_none_or(|r| assistant::norm(p) != assistant::norm(r))))
            {
                continue;
            }
            let aliases = vec![row.agent.clone(), source.clone()];
            let link = Link::Session {
                source,
                id: row.id.clone(),
                project: project.clone(),
                agent: Some(row.agent.clone()),
            };
            let mission = agents::evidence_mission_id(&own, project.as_deref(), &self.missions);
            out.push(Candidate { link, aliases, live: row.live_at(self.now), mission });
        }

        // Only active open missions (`settled.is_none() && !discarded && merged.is_none()`)
        // or missions bound to a live root session get `live: true`. Historical missions
        // remain addressable via explicit `#mission_id` without bare slug collisions.
        let (active_missions, extra_missions): (HashSet<String>, Vec<(String, String, String, bool)>) = {
            let guard = self.aether.missions.lock().unwrap();
            let mut active = HashSet::new();
            let mut extra = Vec::new();
            for m in guard.iter() {
                let open = m.settled.is_none() && !m.discarded && m.merged.is_none();
                if open {
                    active.insert(m.request.id.clone());
                }
                if !self.missions.iter().any(|b| b.id == m.request.id) {
                    extra.push((
                        m.request.id.clone(),
                        m.request.plan.slug.clone(),
                        m.request.plan.path.to_string_lossy().into_owned(),
                        open,
                    ));
                }
            }
            (active, extra)
        };
        let live_bound_missions: HashSet<String> = out.iter()
            .filter(|c| c.live)
            .filter_map(|c| c.mission.clone())
            .collect();

        for mission in &self.missions {
            if !usable_id(&mission.id) || mission.slug.is_empty()
                || self.aether.assistant.internal_folder(&mission.worktree)
            {
                continue;
            }
            let live = active_missions.contains(&mission.id) || live_bound_missions.contains(&mission.id);
            out.push(Candidate {
                link: Link::Mission { id: mission.id.clone() },
                aliases: vec![mission.slug.clone()],
                live,
                mission: Some(mission.id.clone()),
            });
        }
        for (id, slug, worktree, open) in extra_missions {
            if !usable_id(&id) || slug.is_empty() || self.aether.assistant.internal_folder(&worktree) {
                continue;
            }
            let live = open || live_bound_missions.contains(&id);
            out.push(Candidate {
                link: Link::Mission { id: id.clone() },
                aliases: vec![slug],
                live,
                mission: Some(id),
            });
        }
        out
    }

    fn sessions_for(&self, link: &Link) -> Vec<ScopedSession> {
        match link {
            Link::Session { source, id, project, agent } => self.candidates.iter().filter_map(|candidate| match &candidate.link {
                Link::Session {
                    source: candidate_source,
                    id: candidate_id,
                    project: candidate_project,
                    agent: candidate_agent,
                } if candidate_source == source
                    && candidate_id == id
                    && match (candidate_project.as_deref(), project.as_deref()) {
                        (Some(a), Some(b)) => assistant::norm(a) == assistant::norm(b),
                        (None, None) => true,
                        _ => false,
                    }
                    && match (agent.as_deref(), candidate_agent.as_deref()) {
                        (Some(a), Some(ca)) if !a.is_empty() && !ca.is_empty() => a.eq_ignore_ascii_case(ca),
                        _ => true,
                    } =>
                {
                    Some(ScopedSession {
                        source: source.clone(),
                        id: id.clone(),
                        project: project.clone(),
                        agent: agent.clone().or_else(|| candidate_agent.clone()),
                        mission: candidate.mission.clone(),
                    })
                }
                _ => None,
            }).collect(),
            Link::Mission { id } => self.candidates.iter().filter_map(|candidate| match &candidate.link {
                Link::Session { source, id: session, project, agent } => {
                    (candidate.mission.as_deref() == Some(id.as_str())).then_some(ScopedSession {
                        source: source.clone(),
                        id: session.clone(),
                        project: project.clone(),
                        agent: agent.clone(),
                        mission: Some(id.clone()),
                    })
                }
                _ => None,
            }).collect(),
        }
    }
}

fn receipt_agent_matches(receipt_agent: &str, source: &str, agent: Option<&str>) -> bool {
    if let Some(expected) = agent.filter(|a| !a.is_empty()) {
        receipt_agent.eq_ignore_ascii_case(expected)
    } else if source.eq_ignore_ascii_case("pi") {
        // Legacy fallback for persisted `Link::Session { source: "pi", agent: None }`:
        // Gentle-Shell/Pi sessions can record receipts under their underlying agent or "pi"/"gentle-shell".
        receipt_agent.eq_ignore_ascii_case("pi")
            || receipt_agent.eq_ignore_ascii_case("gentle-shell")
            || matches!(
                receipt_agent.to_ascii_lowercase().as_str(),
                "claude" | "codex" | "opencode" | "agy" | "deepseek" | "gemini"
            )
    } else {
        receipt_agent.eq_ignore_ascii_case(source)
    }
}

fn receipt_signal(source: &str, id: &str, receipt: &ReceiptRow) -> Option<Signal> {
    let (kind, verdict) = match (receipt.verdict.as_str(), receipt.exit_code) {
        ("passed", Some(0)) => (SignalKind::VerificationPassed, "aprobado"),
        ("failed", Some(code)) if code != 0 => (SignalKind::VerificationFailed, "falló"),
        _ => return None,
    };
    let head = receipt.head.as_deref().unwrap_or_default();
    let short_head: String = head.chars().take(8).collect();
    let command = assistant::clean(&receipt.command, 80);
    Some(Signal {
        kind,
        at: receipt.created_ms,
        key: format!("receipt:{}:{}:{}:{}", source, id, receipt.id, receipt.source.kind),
        detail: format!(
            "El recibo local {} de «{command}» para {short_head} indica: {verdict}. Solo acredita esa ejecución; no el estado actual, integración ni instalación.",
            receipt.id
        ),
    })
}

fn audit_repo_for_branch(audit_rows: &[AuditEntry], branch: &str, mission_id: &str) -> Option<String> {
    audit_rows.iter().find_map(|row| {
        if row.action_kind != "aether_merge_mission" { return None; }
        let matched = (!branch.is_empty() && row.payload.contains(branch))
            || (!mission_id.is_empty() && row.payload.contains(mission_id));
        if !matched { return None; }
        let repo = row.payload.split(" | ").next()?.trim();
        (!repo.is_empty()).then(|| repo.to_owned())
    })
}

fn audit_matches_target(row: &AuditEntry, target: &IntegrationTarget) -> bool {
    if !row.approved_by_user || row.execution_status != "ok" {
        return false;
    }
    let norm_payload = assistant::norm(&row.payload);
    let norm_repo = assistant::norm(&target.repo);
    let short7: String = target.head.chars().take(7).collect();
    match row.action_kind.as_str() {
        "aether_merge_mission" => {
            // MergeOp::target() = "{repo} | {source_branch} <- {mission_branch} | {short_tip}"
            let branch_hit = target.branch.as_deref()
                .is_some_and(|b| !b.is_empty() && row.payload.contains(b));
            let mission_hit = target.mission_id.as_deref()
                .is_some_and(|mid| !mid.is_empty() && row.payload.contains(mid));
            let head_hit = !short7.is_empty() && row.payload.to_ascii_lowercase().contains(&short7);
            let repo_hit = target.in_memory_merged
                && !norm_repo.is_empty()
                && norm_payload.starts_with(&norm_repo);
            branch_hit || mission_hit || head_hit || repo_hit
        }
        "aether_worktrees_integrate" | "aether_agent_integration" => {
            // Ancestor proof (`git merge-base --is-ancestor <head> main`) pins the exact
            // commit; here we verify the approved integration targeted the same repo/worktree.
            let branch_hit = target.branch.as_deref()
                .is_some_and(|b| !b.is_empty() && row.payload.contains(b));
            let repo_hit = !norm_repo.is_empty() && norm_payload.contains(&norm_repo);
            let head_hit = !short7.is_empty() && row.payload.to_ascii_lowercase().contains(&short7);
            branch_hit || repo_hit || head_hit
        }
        _ => false,
    }
}

fn current_exe_mtime_ms() -> Option<u64> {
    let modified = std::env::current_exe().ok()?.metadata().ok()?.modified().ok()?;
    let dur = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    u64::try_from(dur.as_millis()).ok()
}

pub(super) fn integration_detail(short_head: &str, commit_ts_ms: Option<u64>, exe_mtime_ms: Option<u64>) -> String {
    match (commit_ts_ms, exe_mtime_ms) {
        (Some(commit_ms), Some(exe_ms)) if exe_ms < commit_ms => format!(
            "Revisión {short_head} (auditoría aprobada y confirmada en Git): integrado en main pero falta recompilar/reiniciar (el binario actual es anterior al commit)."
        ),
        (Some(_), Some(_)) => format!(
            "Revisión {short_head} (auditoría aprobada y confirmada en Git): integrado en main y disponible en tu binario actual."
        ),
        _ => format!(
            "Revisión {short_head} (auditoría aprobada y confirmada en Git): integrado en main, pero no pude confirmar si tu binario actual ya incluye esa compilación; recompila o reinicia si corresponde."
        ),
    }
}

fn explicit_tag(text: &str) -> Option<&str> {
    let (_, rest) = text.split_once('#')?;
    let tag = rest.split_whitespace().next()?.trim_end_matches([',', '.', ';', '!', '?']);
    usable_id(tag).then_some(tag)
}

fn is_deictic(text: &str) -> bool {
    let words: Vec<_> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.windows(2).any(|w| {
        matches!(w[0], "este" | "esta" | "ese" | "esa" | "this" | "that" | "selected") &&
            matches!(w[1], "agente" | "sesion" | "agent" | "session")
        || matches!(w[0], "agente" | "sesion") && matches!(w[1], "seleccionado" | "seleccionada")
    })
}

fn contains_name(text: &str, alias: &str) -> bool {
    let alias = context::work_state::fold(alias);
    if alias.trim().is_empty() { return false; }
    let delimiter = |c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_');
    text.match_indices(alias.as_str()).any(|(start, _)|
        text[..start].chars().next_back().is_none_or(delimiter)
        && text[start + alias.len()..].chars().next().is_none_or(delimiter))
}

fn tag_matches(link: &Link, tag: &str) -> bool {
    match link {
        Link::Session { id, .. } => tag == id.as_str() || tag == assistant::short_session(id).as_str(),
        Link::Mission { id } => tag == id.as_str(),
    }
}

fn resolve_candidates(candidates: &[Candidate], text: &str, selected: Option<&str>) -> Resolution {
    if text.len() > 220 || text.contains(['\n', '\r']) { return Resolution::Missing; }
    let folded = context::work_state::fold(text);
    if text.matches('#').count() > 1 { return Resolution::Ambiguous; }
    let explicit = explicit_tag(text);
    if explicit.is_none() && text.contains('#') { return Resolution::Missing; }
    let live_candidates: Vec<_> = candidates.iter().filter(|c| c.live).collect();
    let mut matched: Vec<Link> = if let Some(tag) = explicit {
        let mut live_hits: Vec<Link> = live_candidates.iter()
            .filter(|candidate| tag_matches(&candidate.link, tag))
            .map(|candidate| candidate.link.clone())
            .collect();
        if live_hits.is_empty() {
            // Allow explicit `#mission_id` lookup for historical missions without
            // introducing bare slug collisions on inactive missions.
            live_hits = candidates.iter()
                .filter(|candidate| matches!(candidate.link, Link::Mission { .. }) && tag_matches(&candidate.link, tag))
                .map(|candidate| candidate.link.clone())
                .collect();
        }
        live_hits
    } else {
        live_candidates.iter()
            .filter(|candidate| candidate.aliases.iter().any(|alias| contains_name(&folded, alias)))
            .map(|candidate| candidate.link.clone())
            .collect()
    };
    matched.sort_by_key(link_key);
    matched.dedup();
    match matched.as_slice() {
        [link] => return Resolution::Bound(link.clone()),
        [_, ..] => return Resolution::Ambiguous,
        [] => {}
    }
    if explicit.is_some() || !is_deictic(&folded) { return Resolution::Missing; }
    let Some(selected) = selected else { return Resolution::Missing };
    let selected_matches: Vec<_> = live_candidates.iter().filter(|candidate| match &candidate.link {
        Link::Session { id, .. } => id.as_str() == selected || assistant::short_session(id) == selected,
        Link::Mission { .. } => false,
    }).map(|candidate| candidate.link.clone()).collect();
    match selected_matches.as_slice() {
        [link] => Resolution::Bound(link.clone()),
        [] => Resolution::Missing,
        _ => Resolution::Ambiguous,
    }
}

fn link_key(link: &Link) -> String {
    match link {
        Link::Session { source, id, project, agent } => format!(
            "s:{source}:{id}:{}:{}",
            project.as_deref().unwrap_or_default(),
            agent.as_deref().unwrap_or_default()
        ),
        Link::Mission { id } => format!("m:{id}"),
    }
}

fn signal(kind: SignalKind, at: u64, source: &str, id: &str, detail: &str) -> Signal {
    Signal {
        kind,
        at,
        key: normalized_claim_key(source, id, at, kind.slug()),
        detail: detail.to_owned(),
    }
}

fn concrete_head(head: &str) -> bool {
    matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::dispatch::{tools::{Mission, MissionRequest}, worktree::Plan};
    use crate::aether::workspace::Runner;
    use crate::assistant::{Assistant, Limits, Provider, ProviderReply};
    use crate::model::Agent;
    use crate::monitor::Monitor;
    use crate::persistence::verify_receipts::{ReceiptInput, ReceiptPolicy, ReceiptSource};
    use crate::persistence::Memory;
    use crate::store::EventStore;
    use std::path::PathBuf;
    use std::sync::{atomic::AtomicBool, Arc, Mutex};
    use std::time::Duration;

    const HEAD_A: &str = "0123456789abcdef0123456789abcdef01234567";
    const HEAD_B: &str = "fedcba9876543210fedcba9876543210fedcba98";

    struct NoopProvider;
    impl Provider for NoopProvider {
        fn name(&self) -> &'static str { "test" }
        fn model(&self) -> String { "test".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _prompt: &str, _stop: &AtomicBool, _limits: &Limits) -> Result<ProviderReply, crate::assistant::AssistantError> {
            Ok(ProviderReply { response: String::new(), model: "test".into(), usage: None })
        }
    }

    #[derive(Default)]
    struct MockGitRunner {
        ancestors: HashSet<String>,
        commit_ts_secs: Option<u64>,
        calls: Mutex<Vec<Vec<String>>>,
    }

    impl Runner for MockGitRunner {
        fn run(&self, _program: &str, _args: &[String], _cwd: &Path) -> Result<(i32, String), String> {
            Err("unused".into())
        }

        fn run_readonly_git(&self, args: &[String], _cwd: &Path) -> Result<(i32, String), String> {
            self.calls.lock().unwrap().push(args.to_vec());
            if args.first().map(String::as_str) == Some("merge-base")
                && args.get(1).map(String::as_str) == Some("--is-ancestor")
                && args.get(3).map(String::as_str) == Some("main")
            {
                let head = args.get(2).map(String::as_str).unwrap_or("");
                return Ok((if self.ancestors.contains(head) { 0 } else { 1 }, String::new()));
            }
            if args.first().map(String::as_str) == Some("show")
                && args.iter().any(|a| a == "--format=%ct")
            {
                return match self.commit_ts_secs {
                    Some(secs) => Ok((0, format!("{secs}\n"))),
                    None => Ok((1, String::new())),
                };
            }
            Ok((1, String::new()))
        }
    }

    struct EvRig {
        aether: Arc<Aether>,
        memory: Arc<Memory>,
        cwd: String,
    }

    fn test_rig(
        runner: Arc<dyn Runner>,
        add: impl FnOnce(&EventStore, &str),
    ) -> EvRig {
        let cwd = "C:/work/test-proj".to_owned();
        let store = Arc::new(EventStore::new(100));
        add(&store, &cwd);
        let assistant = Arc::new(Assistant::new(store, Arc::new(NoopProvider), None, Limits::default()));
        let memory = Arc::new(Memory::open_in_memory().unwrap());
        assistant.set_memory(memory.clone());
        let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
        let aether = Aether::with(assistant, monitor, Arc::new(|_| {}), runner, Duration::from_secs(60));
        EvRig { aether, memory, cwd }
    }

    fn receipt_for(session: &str, agent: &str, project: &str, head: &str, verdict: &str) -> ReceiptInput {
        ReceiptInput {
            session_id: session.into(),
            agent: agent.into(),
            project: project.into(),
            head: Some(head.into()),
            fingerprint: "abcd1234".into(),
            command: "cargo test --lib".into(),
            verdict: verdict.into(),
            exit_code: Some(if verdict == "passed" { 0 } else { 1 }),
            duration_ms: 120,
            test_count: Some(4),
            integrity: "tests_touched=0;inputs=1;outside=0;partial=false".into(),
            excerpt: "ok".into(),
            source: ReceiptSource { kind: "verify_run".into(), reference: "run-1".into() },
        }
    }

    fn sample_mission(id: &str, slug: &str, repo: &str, worktree: &str, branch: &str, merged: Option<&str>, settled: Option<&str>, discarded: bool) -> Mission {
        let plan = Plan {
            repo: PathBuf::from(repo),
            path: PathBuf::from(worktree),
            branch: branch.into(),
            slug: slug.into(),
            commit_base: HEAD_B.into(),
            source_branch: Some("main".into()),
            folder_reason: None,
        };
        let request = MissionRequest {
            web_policy: crate::aether::mission_web::Policy::No,
            id: id.into(),
            plan,
            program: "claude".into(),
            label: "Claude".into(),
            task: "fix".into(),
            reason: String::new(),
            note: None,
            launch: Default::default(),
            recommended: None,
            in_words: false,
            motive: None,
            shared_images: Vec::new(),
        };
        Mission {
            request,
            hosted: format!("h-{id}"),
            started_ms: 1_000,
            settled: settled.map(str::to_owned),
            failed: None,
            merged: merged.map(str::to_owned),
            discarded,
            settled_ms: settled.map(|_| 2_000),
            ready: None,
        }
    }

    #[test]
    fn names_require_an_exact_word_and_directive_tags_are_not_guessed() {
        assert!(contains_name("avisame cuando termine claude", "claude"));
        assert!(!contains_name("avisame cuando termine claude-sonnet", "claude"));
        assert_eq!(explicit_tag("avísame cuando termine #abcdef12."), Some("abcdef12"));
        assert_eq!(explicit_tag("avísame cuando termine #"), None);
    }

    #[test]
    fn selection_is_deictic_only_and_session_tags_are_exact() {
        assert!(is_deictic("avísame cuando termine ese agente"));
        assert!(!is_deictic("avísame cuando termine Claude"));
        assert!(tag_matches(&Link::Session { source: "claude".into(), id: "agent-abcdef12".into(), project: None, agent: None }, "abcdef12"));
        assert!(!tag_matches(&Link::Session { source: "claude".into(), id: "agent-abcdef12".into(), project: None, agent: None }, "abcdef1"));
    }

    #[test]
    fn a_natural_name_binds_only_one_root_and_a_missing_tag_never_uses_selection() {
        let claude = Candidate { link: Link::Session { source: "claude".into(), id: "agent-abcdef12".into(), project: Some("C:/work/a".into()), agent: Some("claude".into()) }, aliases: vec!["claude".into()], live: true, mission: None };
        let request = "Avísame cuando termine Claude";
        assert_eq!(resolve_candidates(std::slice::from_ref(&claude), request, None), Resolution::Bound(claude.link.clone()));
        let other = Candidate { link: Link::Session { source: "claude".into(), id: "agent-12345678".into(), project: Some("C:/work/b".into()), agent: Some("claude".into()) }, aliases: vec!["claude".into()], live: true, mission: None };
        assert_eq!(resolve_candidates(&[claude.clone(), other], request, None), Resolution::Ambiguous);
        assert_eq!(resolve_candidates(&[claude], "Avísame cuando termine #missing01 este agente", Some("abcdef12")), Resolution::Missing);
    }

    #[test]
    fn a_deictic_reference_may_use_only_one_selected_visible_root() {
        let root = Candidate { link: Link::Session { source: "codex".into(), id: "agent-abcdef12".into(), project: None, agent: Some("codex".into()) }, aliases: vec!["codex".into()], live: true, mission: None };
        assert_eq!(resolve_candidates(std::slice::from_ref(&root), "avísame cuando termine ese agente", Some("abcdef12")), Resolution::Bound(root.link.clone()));
        assert_eq!(resolve_candidates(std::slice::from_ref(&root), "cuando termine #abcdef12 seguimos", None), Resolution::Bound(root.link.clone()));
        assert_eq!(resolve_candidates(std::slice::from_ref(&root), "cuando termine #abcdef12 o #otro", None), Resolution::Ambiguous);
        assert_eq!(resolve_candidates(std::slice::from_ref(&root), "cuando termine el agente de este proyecto", Some("abcdef12")), Resolution::Missing);
        assert_eq!(resolve_candidates(&[root], "avísame cuando termine", Some("abcdef12")), Resolution::Missing);
    }

    #[test]
    fn verification_join_requires_a_concrete_lowercase_revision() {
        assert!(concrete_head(HEAD_A));
        assert!(!concrete_head("0123456789abcdef0123456789abcdef0123456"));
        assert!(!concrete_head("0123456789ABCDEF0123456789abcdef01234567"));
    }

    #[test]
    fn pi_agent_receipt_join_uses_agent_field_and_legacy_fallback_without_matching_wrong_agent() {
        let now = 50_000;
        let sid = "pi-session-12345678";
        let r = test_rig(Arc::new(MockGitRunner::default()), |store, cwd| {
            let mut ev = AgentEvent::new(Agent::Claude, sid, now - 500, Kind::Prompt);
            ev.source = Some("gentle-shell".into());
            ev.project = Some(cwd.into());
            store.push(ev);
        });
        r.memory.verify_receipt_insert(
            &receipt_for(sid, "claude", &r.cwd, HEAD_A, "passed"),
            now - 100,
            ReceiptPolicy::default(),
        ).unwrap();

        let events = r.aether.assistant.events();
        let probe = Probe::new(&r.aether, &events, now);
        // Resolution populates `agent: Some("claude")` alongside `source: "pi"`.
        let Resolution::Bound(link) = probe.resolve("cuando termine #12345678", None) else {
            panic!("expected bound Pi session link");
        };
        assert_eq!(link, Link::Session {
            source: "pi".into(),
            id: sid.into(),
            project: Some(assistant::norm(&r.cwd)),
            agent: Some("claude".into()),
        });
        let sigs = probe.signals(&link, now - 400);
        assert!(sigs.iter().any(|s| s.kind == SignalKind::VerificationPassed), "{sigs:?}");

        // Persisted legacy JSON without `agent` deserializes to `agent: None` and
        // still joins Pi receipts via legacy fallback.
        let legacy_json = serde_json::json!({
            "Session": { "source": "pi", "id": sid, "project": r.cwd }
        }).to_string();
        let legacy_link: Link = serde_json::from_str(&legacy_json).unwrap();
        assert!(matches!(&legacy_link, Link::Session { agent: None, .. }));
        let legacy_sigs = probe.signals(&legacy_link, now - 400);
        assert!(legacy_sigs.iter().any(|s| s.kind == SignalKind::VerificationPassed), "{legacy_sigs:?}");

        // Explicit mismatched agent never joins a receipt belonging to another agent.
        let wrong_agent = Link::Session {
            source: "pi".into(),
            id: "other-pi-99999999".into(),
            project: Some(r.cwd.clone()),
            agent: Some("codex".into()),
        };
        r.memory.verify_receipt_insert(
            &receipt_for("other-pi-99999999", "claude", &r.cwd, HEAD_A, "passed"),
            now - 50,
            ReceiptPolicy::default(),
        ).unwrap();
        assert!(probe.signals(&wrong_agent, now - 400).is_empty());
    }

    #[test]
    fn masked_project_receipt_join_matches_redacted_project_paths() {
        let now = 50_000;
        let sid = "mask-session-11223344";
        // Project path containing an embedded secret token that verify_receipts masks.
        let raw_project = "C:/work/sk-1234567890abcdefghijklmnop/repo";
        assert_ne!(assistant::norm(raw_project), verify_receipts::masked_project(raw_project));

        let r = test_rig(Arc::new(MockGitRunner::default()), |_, _| {});
        r.memory.verify_receipt_insert(
            &receipt_for(sid, "claude", raw_project, HEAD_A, "passed"),
            now - 50,
            ReceiptPolicy::default(),
        ).unwrap();

        let events = r.aether.assistant.events();
        let probe = Probe::new(&r.aether, &events, now);
        let link = Link::Session {
            source: "claude".into(),
            id: sid.into(),
            project: Some(raw_project.into()),
            agent: Some("claude".into()),
        };
        let sigs = probe.signals(&link, now - 400);
        assert!(sigs.iter().any(|s| s.kind == SignalKind::VerificationPassed), "{sigs:?}");
    }

    #[test]
    fn parallel_missions_alone_do_not_trigger_a_project_followup() {
        use crate::persistence::purposes::{Purpose, Scope};
        let r = test_rig(Arc::new(MockGitRunner::default()), |_, _| {});
        let scope = Scope { family: "tui".into(), chat: "tui".into(), project: Some(r.cwd.clone()), overview: false };
        let turn = r.memory.insert_chat_turn("tui", "user", "Refactor", 1_000).unwrap();
        let purpose = Purpose::new(&scope, turn, 1_000, "Refactor".into());
        r.memory.edit_purposes(&scope, turn, &[&purpose], Some(turn)).unwrap();
        r.aether.missions.lock().unwrap().extend([
            sample_mission("aa1111", "one", &r.cwd, "C:/work/one", "aether/one", None, None, false),
            sample_mission("bb2222", "two", &r.cwd, "C:/work/two", "aether/two", None, None, false),
        ]);
        let book = r.memory.purpose_book(&scope).unwrap().unwrap();
        assert!(!book.items.is_empty());
        let notices = crate::aether::purpose::conflicts::scan_collisions(&r.aether, &book, "tui", Some(&r.cwd));
        assert!(notices.is_empty(), "{notices:?}");
    }

    #[test]
    fn stale_mission_aliases_do_not_collide_but_explicit_mission_id_still_resolves() {
        let now = 50_000;
        let r = test_rig(Arc::new(MockGitRunner::default()), |_, _| {});
        // Old settled/merged mission and new active mission share the same slug "monitos".
        r.memory.mission_brief_save(&MissionBrief {
            id: "aa1111".into(),
            created_ms: 1_000,
            slug: "monitos".into(),
            branch: "aether/monitos-aa1111".into(),
            worktree: "C:/work/wt-old".into(),
            objective: "old".into(),
            why: None,
        }).unwrap();
        r.memory.mission_brief_save(&MissionBrief {
            id: "bb2222".into(),
            created_ms: 2_000,
            slug: "monitos".into(),
            branch: "aether/monitos-bb2222".into(),
            worktree: "C:/work/wt-new".into(),
            objective: "new".into(),
            why: None,
        }).unwrap();
        r.aether.missions.lock().unwrap().push(sample_mission(
            "aa1111", "monitos", "C:/work/repo", "C:/work/wt-old", "aether/monitos-aa1111",
            Some(HEAD_A), Some("merged"), false,
        ));
        r.aether.missions.lock().unwrap().push(sample_mission(
            "bb2222", "monitos", "C:/work/repo", "C:/work/wt-new", "aether/monitos-bb2222",
            None, None, false,
        ));

        let events = r.aether.assistant.events();
        let probe = Probe::new(&r.aether, &events, now);
        // Bare slug resolves cleanly to the single active mission (no collision with stale aa1111).
        assert_eq!(
            probe.resolve("cuando termine monitos", None),
            Resolution::Bound(Link::Mission { id: "bb2222".into() })
        );
        // Historical mission remains directly addressable by explicit `#mission_id`.
        assert_eq!(
            probe.resolve("revisa #aa1111", None),
            Resolution::Bound(Link::Mission { id: "aa1111".into() })
        );
        // If NO mission is active, bare slug returns Missing rather than binding a stale mission.
        r.aether.missions.lock().unwrap().clear();
        let probe_idle = Probe::new(&r.aether, &events, now);
        assert_eq!(probe_idle.resolve("cuando termine monitos", None), Resolution::Missing);
        assert_eq!(
            probe_idle.resolve("revisa #aa1111", None),
            Resolution::Bound(Link::Mission { id: "aa1111".into() })
        );
    }

    #[test]
    fn integrated_signal_requires_approved_audit_and_git_ancestor_and_distinguishes_binary_freshness() {
        let now = 100_000;
        let repo = "C:/work/main-repo";
        let wt = "C:/work/wt-fix";
        let branch = "aether/vm-fix-aa1122";

        // 1. Commit newer than current exe (year 2100) -> "integrado en main pero falta recompilar/reiniciar".
        let mock_newer = Arc::new(MockGitRunner {
            ancestors: HashSet::from([HEAD_A.to_owned()]),
            commit_ts_secs: Some(4_102_444_800),
            calls: Mutex::default(),
        });
        let r = test_rig(mock_newer.clone(), |_, _| {});
        r.aether.missions.lock().unwrap().push(sample_mission(
            "aa1122", "vm-fix", repo, wt, branch, Some(HEAD_A), Some("merged"), false,
        ));
        let link = Link::Mission { id: "aa1122".into() };

        // Without an approved ok audit row -> NEVER emits Integrated.
        let events = r.aether.assistant.events();
        let probe = Probe::new(&r.aether, &events, now);
        assert!(probe.signals(&link, 1_000).is_empty(), "must require approved audit row");

        // Unapproved or failed audit row -> still rejected.
        r.memory.audit_insert(&AuditEntry {
            id: "aud-unapproved".into(),
            timestamp: 5_000,
            action_kind: "aether_merge_mission".into(),
            target_session: None,
            payload: format!("{repo} | main <- {branch} | {}", &HEAD_A[..7]),
            approved_by_user: false,
            execution_status: "ok".into(),
        }).unwrap();
        r.memory.audit_insert(&AuditEntry {
            id: "aud-failed".into(),
            timestamp: 5_100,
            action_kind: "aether_merge_mission".into(),
            target_session: None,
            payload: format!("{repo} | main <- {branch} | {}", &HEAD_A[..7]),
            approved_by_user: true,
            execution_status: "failed".into(),
        }).unwrap();
        assert!(probe.signals(&link, 1_000).is_empty());

        // Approved ok audit row + ancestor in main -> emits Integrated and caches the git check.
        r.memory.audit_insert(&AuditEntry {
            id: "aud-ok".into(),
            timestamp: 6_000,
            action_kind: "aether_merge_mission".into(),
            target_session: None,
            payload: format!("{repo} | main <- {branch} | {}", &HEAD_A[..7]),
            approved_by_user: true,
            execution_status: "ok".into(),
        }).unwrap();
        let mut cache = IntegrationCache::default();
        let sigs = probe.signals_cached(&link, 1_000, &mut cache);
        let integrated = sigs.iter().find(|s| s.kind == SignalKind::Integrated)
            .expect("expected SignalKind::Integrated");
        assert!(
            integrated.detail.contains("integrado en main pero falta recompilar/reiniciar"),
            "{}", integrated.detail
        );
        let calls_first = mock_newer.calls.lock().unwrap().len();
        assert!(calls_first >= 1);
        // Second call with same cache makes zero extra git invocations.
        let sigs_again = probe.signals_cached(&link, 1_000, &mut cache);
        assert_eq!(sigs_again, sigs);
        assert_eq!(mock_newer.calls.lock().unwrap().len(), calls_first, "git check must be cached per (repo, head)");

        // 2. Commit older than current exe (year 2001) -> "disponible en tu binario actual".
        let mock_older = Arc::new(MockGitRunner {
            ancestors: HashSet::from([HEAD_A.to_owned()]),
            commit_ts_secs: Some(1_000_000_000),
            calls: Mutex::default(),
        });
        let r2 = test_rig(mock_older, |_, _| {});
        r2.aether.missions.lock().unwrap().push(sample_mission(
            "aa1122", "vm-fix", repo, wt, branch, Some(HEAD_A), Some("merged"), false,
        ));
        r2.memory.audit_insert(&AuditEntry {
            id: "aud-ok-2".into(),
            timestamp: 6_000,
            action_kind: "aether_merge_mission".into(),
            target_session: None,
            payload: format!("{repo} | main <- {branch} | {}", &HEAD_A[..7]),
            approved_by_user: true,
            execution_status: "ok".into(),
        }).unwrap();
        let events2 = r2.aether.assistant.events();
        let sigs2 = Probe::new(&r2.aether, &events2, now).signals(&link, 1_000);
        let integrated2 = sigs2.iter().find(|s| s.kind == SignalKind::Integrated).unwrap();
        assert!(integrated2.detail.contains("disponible en tu binario actual"), "{}", integrated2.detail);

        // 3. Head NOT an ancestor of main -> never emits Integrated.
        let mock_not_ancestor = Arc::new(MockGitRunner {
            ancestors: HashSet::from([HEAD_B.to_owned()]),
            commit_ts_secs: Some(1_000_000_000),
            calls: Mutex::default(),
        });
        let r3 = test_rig(mock_not_ancestor, |_, _| {});
        r3.aether.missions.lock().unwrap().push(sample_mission(
            "aa1122", "vm-fix", repo, wt, branch, Some(HEAD_A), Some("merged"), false,
        ));
        r3.memory.audit_insert(&AuditEntry {
            id: "aud-ok-3".into(),
            timestamp: 6_000,
            action_kind: "aether_merge_mission".into(),
            target_session: None,
            payload: format!("{repo} | main <- {branch} | {}", &HEAD_A[..7]),
            approved_by_user: true,
            execution_status: "ok".into(),
        }).unwrap();
        let events3 = r3.aether.assistant.events();
        assert!(Probe::new(&r3.aether, &events3, now).signals(&link, 1_000).is_empty());
    }

    #[test]
    fn post_restart_bf_catchup_dedups_with_live_twins_and_supports_project_none_and_mission_fallback() {
        // Simulate an overnight (>2h) offline event replayed with a `bf-` id.
        let after = 10_000;
        let event_ts = 20_000;
        let now = event_ts + crate::assistant::LIVE_WINDOW_MS + 3_600_000; // >3 hours later
        let sid = "overnight-sess-12345678";

        let r = test_rig(Arc::new(MockGitRunner::default()), |store, cwd| {
            let mut prompt = AgentEvent::new(Agent::Claude, sid, after - 1_000, Kind::Prompt);
            prompt.project = Some(cwd.into());
            store.push(prompt);

            // Live event and backfilled twin share the same (source, session, ts, kind).
            let mut live_done = AgentEvent::new(Agent::Claude, sid, event_ts, Kind::Message);
            live_done.id = "live-uuid-999".into();
            live_done.project = Some(cwd.into());
            live_done.text = Some("Corregido.\nAETHER:TASK_DONE".into());
            store.push(live_done);

            let mut bf_done = AgentEvent::new(Agent::Claude, sid, event_ts, Kind::Message);
            bf_done.id = format!("bf-{sid}-main-m0");
            bf_done.project = Some(cwd.into());
            bf_done.text = Some("Corregido.\nAETHER:TASK_DONE".into());
            store.push(bf_done);

            // Older bf- event before cursor must be ignored.
            let mut old_bf = AgentEvent::new(Agent::Claude, sid, after - 10, Kind::Message);
            old_bf.id = format!("bf-{sid}-old");
            old_bf.project = Some(cwd.into());
            old_bf.asks = true;
            old_bf.text = Some("¿Pregunta vieja?".into());
            store.push(old_bf);
        });

        let events = r.aether.assistant.events();
        let probe = Probe::new(&r.aether, &events, now);
        let link = Link::Session {
            source: "claude".into(),
            id: sid.into(),
            project: Some(r.cwd.clone()),
            agent: Some("claude".into()),
        };
        let sigs = probe.signals(&link, after);
        assert_eq!(sigs.len(), 1, "live + bf- twin must collapse to one Reported signal: {sigs:?}");
        assert_eq!(sigs[0].kind, SignalKind::Reported);
        assert_eq!(sigs[0].key, normalized_claim_key("claude", sid, event_ts, "reported"));
        assert_eq!(
            normalized_claim_key("claude", &format!("bf-{sid}"), event_ts, "reported"),
            sigs[0].key
        );

        // Post-restart fallback with `project: None` (no events in window) still joins local receipt.
        let r_none = test_rig(Arc::new(MockGitRunner::default()), |_, _| {});
        r_none.memory.verify_receipt_insert(
            &receipt_for("cold-sess-87654321", "claude", &r_none.cwd, HEAD_A, "passed"),
            event_ts,
            ReceiptPolicy::default(),
        ).unwrap();
        let link_none = Link::Session {
            source: "claude".into(),
            id: "cold-sess-87654321".into(),
            project: None,
            agent: Some("claude".into()),
        };
        let empty = r_none.aether.assistant.events();
        let sigs_none = Probe::new(&r_none.aether, &empty, now).signals(&link_none, after);
        assert!(sigs_none.iter().any(|s| s.kind == SignalKind::VerificationPassed), "{sigs_none:?}");

        // Post-restart fallback for `Link::Mission` (no events in window) still joins mission worktree receipt.
        r_none.memory.mission_brief_save(&MissionBrief {
            id: "cc3344".into(),
            created_ms: 1_000,
            slug: "vm".into(),
            branch: "aether/vm-cc3344".into(),
            worktree: r_none.cwd.clone(),
            objective: "vm".into(),
            why: None,
        }).unwrap();
        let mission_sigs = Probe::new(&r_none.aether, &empty, now)
            .signals(&Link::Mission { id: "cc3344".into() }, after);
        assert!(mission_sigs.iter().any(|s| s.kind == SignalKind::VerificationPassed), "{mission_sigs:?}");
    }
}
