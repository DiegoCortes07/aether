//! Discover local agent work. Only a verified, immutable subset of each project may be approved.
use super::{exact_inputs, git, integrate, prepare_integrate_op, Aether, IntegrateOp};
use crate::aether::{deferred_integrate::{folder_key, targets::tips}, workspace};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub(in crate::aether) struct ProjectIntegrationPlan {
    pub projects: Vec<ProjectPlan>,
    pub resolver: Option<crate::aether::agent_integration::Target>,
}

#[derive(Debug, Clone)]
pub(in crate::aether) struct ProjectPlan {
    pub label: String,
    pub path: PathBuf,
    pub branches: Vec<String>,
    pub blockers: Vec<String>,
    pub skipped: Vec<String>,
    pub operation: Option<IntegrateOp>,
}

pub(in crate::aether) fn agent_request(only: Vec<String>) -> integrate::Request {
    integrate::Request {
        base: Some("main".into()), strategy: Some(aether_worktrees::config::Strategy::Merge),
        verify: integrate::VerifyChoice::Full, only, all_branches: true,
        keep: true, discard_ignored: false,
    }
}

impl ProjectPlan {
    fn new(path: PathBuf) -> Self {
        let label = path.file_name().and_then(|s| s.to_str()).unwrap_or("proyecto").to_owned();
        Self { path, label, branches: vec![], blockers: vec![], skipped: vec![], operation: None }
    }

    fn prepare(&mut self, aether: &Aether, selected: Option<&[String]>) -> Result<(), String> {
        let refs = tips(&self.path)?;
        let missions = aether.missions.lock().unwrap().clone();
        let key = folder_key(&self.path);
        let mut known = BTreeSet::new();
        for m in missions {
            if !m.discarded && m.merged.is_none() && folder_key(&m.request.plan.repo) == key {
                known.insert(m.request.plan.branch);
            }
        }
        if let Some(memory) = aether.assistant.memory() {
            for m in memory.mission_briefs() {
                if refs.contains_key(&m.branch) && workspace::worktree_project(Path::new(&m.worktree))
                    .is_some_and(|tree| folder_key(&tree.parent) == key && tree.branch.as_ref() == Some(&m.branch)) {
                    known.insert(m.branch);
                }
            }
        }
        self.branches = match selected {
            Some(branches) => branches.to_vec(),
            None => refs.keys().filter(|b| *b != "main" && (is_agent_branch(b) || known.contains(*b))).cloned().collect(),
        };
        if self.branches.is_empty() { return Ok(()); }
        if let Some(branches) = selected {
            for branch in branches {
                if branch == "main" { return Err("main es la base, no una rama para integrar.".into()); }
                if !refs.contains_key(branch) { return Err(format!("La rama seleccionada {branch} no existe en el repositorio.")); }
            }
        }
        let base = refs.get("main").ok_or("No existe una rama local main; no voy a elegir otra base.")?;
        let mut request = agent_request(self.branches.clone());
        let mut plan = integrate::plan(&self.path, &request)?;
        if plan.entries.len() != self.branches.len() || plan.entries.iter().any(|entry|
            entry.branch.as_ref().and_then(|name| refs.get(name)) != entry.head.as_ref()) {
            return Err("Cambiaron las ramas mientras preparaba la integración. Pide un plan nuevo.".into());
        }
        if selected.is_some() && plan.entries.iter().any(|entry| entry.worktree.is_none()) {
            return Err("Cada rama seleccionada debe pertenecer a un worktree enlazado.".into());
        }
        let busy = aether.busy_agent_branches(&plan);
        self.branches.clear();
        plan.entries.retain(|entry| {
            let Some(branch) = entry.branch.as_ref() else { return false };
            if busy.contains(branch) {
                self.skipped.push(format!("{branch}: el agente sigue trabajando o no se pudo comprobar su estado"));
            } else if entry.action != integrate::Action::Integrate {
                if entry.ahead != 0 || entry.worktree.as_ref().is_some_and(|path|
                    aether_worktrees::status::local_changes(path, true).is_ok_and(|s| s.total() > 0)) {
                    self.skipped.push(format!("{branch}: {}", entry.reason));
                } else {
                    return false; // Already in main; never offer cleanup as part of this order.
                }
            } else {
                self.branches.push(branch.clone());
                return true;
            }
            self.branches.push(branch.clone());
            false
        });
        if self.branches.is_empty() { return Ok(()); }
        if plan.entries.is_empty() { return Err("No hay ramas listas para integrar.".into()); }
        request.only = plan.entries.iter().filter_map(|e| e.branch.clone()).collect();
        let (mut op, danger) = prepare_integrate_op(&plan, request, false)?;
        if !danger.is_empty() { return Err(danger.join("; ")); }
        // Freeze single branches too. A clean branch may otherwise become dirty, or its
        // verification commands may change, while a different project is running.
        let snapshot = exact_inputs(&plan)?;
        if &snapshot.0 != base { return Err("main cambió mientras preparaba la integración.".into()); }
        op.approved_batch = Some(snapshot);
        self.operation = Some(op);
        Ok(())
    }
}

impl Aether {
    /// An explicit list preserves the user's order; Some([]) must never mean all projects.
    pub(in crate::aether) fn agent_integration_plan(&self, folders: Option<&[String]>) -> Result<ProjectIntegrationPlan, String> {
        let automatic = folders.is_none();
        let candidates = folders.map(|v| v.to_vec()).unwrap_or_else(|| discover_projects(self));
        let mut projects = Vec::new();
        let mut seen = BTreeSet::new();
        for folder in candidates {
            if self.stop.load(std::sync::atomic::Ordering::SeqCst) { return Err("Consulta cancelada.".into()); }
            let path = match self.agent_repository(&folder) {
                Ok(path) => path,
                Err(_) if automatic => continue,
                Err(why) => return Err(why),
            };
            if !seen.insert(folder_key(&path)) { continue; }
            let mut project = ProjectPlan::new(path);
            if let Err(why) = project.prepare(self, None) { project.blockers.push(why); }
            if !automatic || !project.branches.is_empty() || !project.blockers.is_empty() { projects.push(project); }
        }
        let resolver = crate::aether::agent_integration::Target::prepare(self);
        Ok(ProjectIntegrationPlan { projects, resolver })
    }

    pub(in crate::aether) fn agent_integration_selected_plan(&self, selections: &[(String, Vec<String>)]) -> Result<ProjectIntegrationPlan, String> {
        if selections.is_empty() { return Err("Selecciona al menos un proyecto.".into()); }
        let mut projects = Vec::with_capacity(selections.len());
        let mut seen = BTreeSet::new();
        for (folder, branches) in selections {
            if self.stop.load(std::sync::atomic::Ordering::SeqCst) { return Err("Consulta cancelada.".into()); }
            if branches.is_empty() { return Err("Cada proyecto requiere al menos una rama explícita.".into()); }
            let path = self.agent_repository(folder)?;
            if !seen.insert(folder_key(&path)) { return Err("No repitas proyectos o worktrees del mismo repositorio.".into()); }
            let mut project = ProjectPlan::new(path);
            if let Err(why) = project.prepare(self, Some(branches)) {
                project.blockers.push(why);
            }
            projects.push(project);
        }
        let resolver = crate::aether::agent_integration::Target::prepare(self);
        Ok(ProjectIntegrationPlan { projects, resolver })
    }

    /// Only saved roots can authorize a bulk write. A "seen" folder or a link to
    /// a checkout is not sufficient: check the actual repository independently.
    pub(in crate::aether) fn agent_repository(&self, folder: &str) -> Result<PathBuf, String> {
        let checked = |name: &str| -> Result<PathBuf, String> {
            let path = self.git_folder_allowed(name)?;
            self.mission_repo_allowed(&path)?;
            Ok(path)
        };
        let path = checked(folder)?;
        if !path.join(".git").exists() { return Err("Indica la carpeta raíz de un proyecto Git.".into()); }
        let trees = git::worktrees(&path)?;
        let primary = trees.first().filter(|t| !t.bare).ok_or("No se encontró el checkout principal.")?;
        let repo = checked(&primary.path.to_string_lossy())?;
        if !trees.iter().any(|t| folder_key(&t.path) == folder_key(&path)) || folder_key(&git::toplevel(&repo)?) != folder_key(&repo) {
            return Err("No se pudo verificar el repositorio de ese worktree.".into());
        }
        if let Some(main) = trees.iter().find(|t| t.branch.as_deref() == Some("main")) {
            checked(&main.path.to_string_lossy())?;
        }
        Ok(repo)
    }
}

pub(in crate::aether) fn discover_projects(aether: &Aether) -> Vec<String> {
    let mut candidates: BTreeSet<String> = aether.known_projects().into_iter().collect();
    candidates.extend(aether.missions.lock().unwrap().iter().map(|m| m.request.plan.repo.to_string_lossy().into_owned()));
    for root in aether.roots() {
        let Ok(root) = aether.git_folder_allowed(&root) else { continue };
        if root.join(".git").exists() { continue; }
        // Do not traverse descendants or follow links. Every candidate passes the same
        // saved-root guard before any Git command, including ones supplied by events.
        if let Ok(entries) = std::fs::read_dir(&root) {
            for entry in entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
                candidates.insert(entry.path().to_string_lossy().into_owned());
            }
        }
    }
    candidates.into_iter().collect()
}

pub(in crate::aether) fn is_agent_branch(name: &str) -> bool {
    ["agent/", "agents/", "aether/", "mission/", "codex/", "claude/", "opencode/", "gemini/"]
        .iter().any(|prefix| name.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::is_agent_branch;
    use crate::aether::worktree_tools::tests::harness;
    use crate::aether::dispatch::worktree_tests::{git, temp_repo};

    #[test]
    fn only_known_agent_namespaces_are_attributable() {
        assert!(is_agent_branch("agent/codex/task"));
        assert!(is_agent_branch("aether/mission/abc"));
        assert!(is_agent_branch("aether/integracion-git-masiva-y-permisos-babda9"));
        assert!(is_agent_branch("codex/task-abc123"));
        assert!(!is_agent_branch("feature/user-work"));
        assert!(!is_agent_branch("main"));
    }

    #[test]
    fn fixture_discovers_aether_work_without_claiming_a_human_branch_or_dirty_files() {
        let fixture = temp_repo();
        super::super::tests::write_project_config(&fixture.repo, serde_json::json!([{"run":["git", "status"]}]), serde_json::json!([]));
        git(&fixture.repo, &["switch", "-q", "-c", "aether/integracion-git-masiva-y-permisos-babda9"]);
        std::fs::write(fixture.repo.join("agent.txt"), "agent work\n").unwrap();
        git(&fixture.repo, &["add", "agent.txt"]);
        git(&fixture.repo, &["commit", "-q", "-m", "agent work"]);
        git(&fixture.repo, &["switch", "-q", "main"]);
        git(&fixture.repo, &["branch", "human/keep-me"]);
        let h = harness(&[], &fixture.root);
        let folders = vec![fixture.repo.to_string_lossy().into_owned()];
        let plan = h.aether.agent_integration_plan(Some(&folders)).unwrap();
        assert_eq!(plan.projects.len(), 1);
        assert_eq!(plan.projects[0].branches, vec!["aether/integracion-git-masiva-y-permisos-babda9"]);
        assert!(!plan.projects[0].branches.iter().any(|branch| branch == "human/keep-me"));
        let (base, frozen) = plan.projects[0].operation.as_ref().unwrap().approved_batch.as_ref().unwrap();
        assert_eq!(base, &super::super::tests::git_head(&fixture.repo));
        assert_eq!(frozen.entries.len(), 1);
        assert!(frozen.entries[0].head.is_some());

        // A dirty agent worktree is reported and retained, never cleaned by discovery.
        let agent_worktree = fixture.root.join("agent-worktree");
        git(&fixture.repo, &["worktree", "add", "-q", agent_worktree.to_str().unwrap(), "aether/integracion-git-masiva-y-permisos-babda9"]);
        let dirty = agent_worktree.join("dirty.txt");
        std::fs::write(&dirty, "keep this\n").unwrap();
        let plan = h.aether.agent_integration_plan(Some(&folders)).unwrap();
        assert!(!plan.projects[0].blockers.is_empty());
        assert!(plan.projects[0].operation.is_none());
        assert!(plan.projects[0].skipped.iter().any(|why| why.contains("commitear") || why.contains("cambios")), "{:?}", plan.projects[0].skipped);
        assert!(dirty.exists());
    }

    #[test]
    fn discovery_skips_a_non_git_parent_and_coalesces_worktrees_and_duplicate_paths() {
        let fixture = temp_repo();
        let h = harness(&[], &fixture.root);
        let wt = super::super::tests::add_worktree(&fixture, "side", "aether/side-123456");
        super::super::tests::commit_file(&wt, "side.txt", "hello");
        let repo = fixture.repo.to_string_lossy().into_owned();
        let paths = vec![repo.clone(), wt.to_string_lossy().into_owned(), repo.clone()];
        for folders in [None, Some(paths.as_slice())] {
            let plan = h.aether.agent_integration_plan(folders).unwrap();
            assert_eq!(plan.projects.len(), 1, "{plan:?}");
            assert_eq!(plan.projects[0].branches, ["aether/side-123456"]);
        }
    }

    #[test]
    fn already_merged_agent_heads_are_not_pending_and_never_become_cleanup() {
        let fixture = temp_repo();
        git(&fixture.repo, &["branch", "aether/already-234567"]);
        let h = harness(&[], &fixture.root);
        let folders = [fixture.repo.to_string_lossy().into_owned()];
        let plan = h.aether.agent_integration_plan(Some(&folders)).unwrap();
        assert!(plan.projects.iter().all(|p| p.branches.is_empty() && p.operation.is_none() && p.blockers.is_empty()), "{plan:?}");
    }

    #[test]
    fn empty_selection_is_not_expanded() {
        let fixture = temp_repo();
        let h = harness(&[], &fixture.root);
        assert!(h.aether.agent_integration_plan(Some(&[])).unwrap().projects.is_empty());
    }
}
