//! Unified, resumable Cloud Delivery orchestrator: merges 1..N branches over a chosen local target
//! branch in isolation, validates dual-platform (Linux + Windows x64) builds/tests on the user's
//! Linux VM with a bounded automated repair loop, verifies & downloads the compiled binaries
//! (Deliverable 1), and safely integrates the exact verified Git commit into the target branch via
//! CAS (Deliverable 2).

use super::{size, Io};
use crate::aether::{
    compute::{
        remote::Target,
        store::{Record, Store},
        vm::gcloud::VmPreflight,
    },
    ConfirmPart,
};
use aether_run::agent::profile_name;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub(super) mod candidate;
pub(super) mod diagnostics;
pub(super) mod install;
pub(super) mod integrate;
pub(super) mod loop_runner;
pub(super) mod store;
#[cfg(test)]
pub(in crate::aether::compute::auto) mod tests;

pub(in crate::aether::compute) use loop_runner::{
    cancel_delivery, delivery_files, delivery_owned_run_ids, delivery_status, find_delivery,
    prepare_delivery, resume_delivery, run_delivery,
};

#[allow(unused_imports)]
pub use aether_run::deliver::{
    is_windows_file, platform_for, ALL_FILES, CAPABILITY, DEFAULT_MAX_REPAIRS, LINUX_FILES,
    MAX_REPAIRS, RECIPE, REPAIR_CAPABILITY, WINDOWS_FILES,
};

/// Audit / background-process kind for unified Cloud Delivery runs.
pub(in crate::aether) const AUDIT: &str = "aether_cloud_delivery";

/// Stable alias of the compute I/O boundary for `auto/chat.rs`.
#[allow(dead_code)]
pub(in crate::aether::compute) type DeliveryIo<'a> = Io<'a>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::aether) enum DeliveryPlatform {
    Windows,
    Linux,
}

impl DeliveryPlatform {
    pub(in crate::aether) fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
        }
    }

    pub(in crate::aether) fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "windows" | "windows-x64" | "win" => Ok(Self::Windows),
            "linux" | "linux-x64" => Ok(Self::Linux),
            _ => Err("elige plataformas válidas: windows, linux o ambas".into()),
        }
    }

    pub(in crate::aether) fn label_es(self) -> &'static str {
        match self {
            Self::Windows => "Windows x64 (.exe)",
            Self::Linux => "Linux x64",
        }
    }
}

/// Typed request from `cloud_machine(action="deliver")` or direct tests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::aether) struct DeliveryRequest {
    pub folder: PathBuf,
    /// Explicit 1..N branches to integrate; `None` auto-discovers ready unmerged worktrees.
    pub branches: Option<Vec<String>>,
    /// Destination branch (defaults via `aether_worktrees::base::resolve`, e.g. `main`).
    pub target: Option<String>,
    /// Target platforms to build & deliver; empty defaults to `[Windows, Linux]`.
    pub platforms: Vec<DeliveryPlatform>,
    /// Explicit repair agent (`claude`, `codex`, `antigravity`, `gentle-shell`, `opencode`, `"none"`),
    /// or `None` to pick the first ready agent on the VM when `max_repairs > 0`.
    pub repair_agent: Option<String>,
    /// Maximum automated repair attempts (`0..=5`, default `3` when repair is enabled, `0` if disabled).
    pub max_repairs: Option<u8>,
    /// Download and SHA-256 verify compiled release binaries into Compute storage.
    pub deliver_binaries: bool,
    /// Replace local release executables in the project's target dirs (Windows locked `.exe` rotation).
    pub install_binaries: bool,
    /// Integrate the exact verified Git commit into `target` via CAS when green.
    pub integrate_target: bool,
    /// Clean up absorbed clean worktrees & branches after `target` integration succeeds.
    pub cleanup_worktrees: bool,
    /// Optional machine alias / VM set prefix filter.
    pub machine: Option<String>,
}

impl DeliveryRequest {
    pub(in crate::aether) fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            branches: None,
            target: None,
            platforms: vec![DeliveryPlatform::Windows, DeliveryPlatform::Linux],
            repair_agent: None,
            max_repairs: None,
            deliver_binaries: true,
            install_binaries: false,
            integrate_target: true,
            cleanup_worktrees: false,
            machine: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::aether) struct SourceBranch {
    pub branch: String,
    pub tip_sha: String,
    pub worktree: Option<PathBuf>,
    pub ahead: u64,
    pub behind: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::aether) struct SkippedBranch {
    pub branch: String,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::aether) enum ValidationMode {
    /// VM advertises `deliver_dual`: one atomic `"deliver"` run runs full tests + Linux + Windows release.
    AtomicDual,
    /// Older VM without `deliver_dual`: chains `full` -> `release` -> `release-windows`.
    FallbackChain,
}

/// Everything shown in the single upfront Delivery Contract confirmation card.
#[derive(Clone, Debug)]
pub(in crate::aether) struct DeliveryPlan {
    pub project: String,
    pub repo_root: PathBuf,
    pub target_branch: String,
    pub target_base_sha: String,
    pub target_worktree: Option<PathBuf>,
    pub included_branches: Vec<SourceBranch>,
    pub skipped_branches: Vec<SkippedBranch>,
    pub platforms: Vec<DeliveryPlatform>,
    pub validation_mode: ValidationMode,
    pub build_machine: String,
    pub(in crate::aether::compute) build_target: Target,
    pub build_outdated: bool,
    pub agent_machine: Option<String>,
    pub(in crate::aether::compute) agent_target: Option<Target>,
    pub repair_agent: Option<&'static str>,
    pub max_repairs: u8,
    pub deliver_binaries: bool,
    pub install_binaries: bool,
    pub integrate_target: bool,
    pub cleanup_worktrees: bool,
    pub estimated_commits: usize,
    pub estimated_bytes: u64,
    pub deadline_ms: u64,
    pub cut_short: bool,
    /// Optional automatic `gcloud` start/upgrade step performed before validation under the same card.
    pub vm_preflight: Option<VmPreflight>,
}

impl DeliveryPlan {
    pub(in crate::aether) fn target_lock(&self) -> String {
        format!("entrega:{}:{}", self.build_machine, self.target_branch)
    }

    pub(in crate::aether) fn summary(&self) -> String {
        let branches: Vec<&str> = self.included_branches.iter().map(|b| b.branch.as_str()).collect();
        let platforms: Vec<&str> = self.platforms.iter().map(|p| p.label_es()).collect();
        let branch_part = if branches.len() == 1 && branches[0] == self.target_branch {
            format!("validar «{}» ({:.7})", self.target_branch, self.target_base_sha)
        } else {
            format!("integrar [{}] sobre «{}» ({:.7})", branches.join(", "), self.target_branch, self.target_base_sha)
        };
        format!(
            "{branch_part}, validar {} en «{}» y entregar resultado verificado",
            platforms.join(" + "),
            self.build_machine,
        )
    }

    pub(in crate::aether::compute) fn facts(&self, db: &Store) -> Vec<(&'static str, String)> {
        let mut facts = Vec::new();
        let branches = self
            .included_branches
            .iter()
            .map(|b| format!("{} ({:.7})", b.branch, b.tip_sha))
            .collect::<Vec<_>>()
            .join(", ");
        facts.push(("Ramas incluidas", branches));
        if !self.skipped_branches.is_empty() {
            let skipped = self
                .skipped_branches
                .iter()
                .map(|s| format!("{} ({})", s.branch, s.reason))
                .collect::<Vec<_>>()
                .join("; ");
            facts.push(("Ramas omitidas", skipped));
        }
        facts.push(("Destino local", format!("{} · base {:.7}", self.target_branch, self.target_base_sha)));
        let plats = self
            .platforms
            .iter()
            .map(|p| p.label_es())
            .collect::<Vec<_>>()
            .join(" + ");
        let mode = match self.validation_mode {
            ValidationMode::AtomicDual => "receta atómica deliver (pruebas + binarios)",
            ValidationMode::FallbackChain => "secuencia full -> release -> release-windows",
        };
        facts.push(("Validación en la nube", format!("{} · {} · máquina «{}»", plats, mode, self.build_machine)));

        let repair_text = match (self.repair_agent, self.max_repairs, &self.agent_machine) {
            (Some(agent), n, Some(machine)) if n > 0 => {
                let name = profile_name(agent).unwrap_or(agent);
                let model = self
                    .agent_target
                    .as_ref()
                    .and_then(|t| t.profile.as_ref())
                    .map(|p| format!(" ({} · {})", p.model, p.session_alias))
                    .unwrap_or_default();
                format!("{name}{model} en «{machine}» · hasta {n} intento(s)")
            }
            _ => "desactivada (sin bucle de reparación)".into(),
        };
        facts.push(("Reparación automática", repair_text));

        let mut deliverables = Vec::new();
        if self.deliver_binaries {
            if self.install_binaries {
                deliverables.push("binarios verificados (SHA-256) e instalados en release local");
            } else {
                deliverables.push("binarios verificados (SHA-256) en carpeta de Aether");
            }
        }
        if self.integrate_target {
            deliverables.push("commit verificado integrado en rama destino (CAS)");
        }
        if self.cleanup_worktrees {
            deliverables.push("limpieza segura de worktrees integrados");
        }
        facts.push(("Entregables", deliverables.join(" · ")));

        let transfer = if self.estimated_commits == 0 {
            "código ya presente o mínimo delta".into()
        } else {
            format!(
                "~{} commit(s), {}",
                self.estimated_commits,
                size(self.estimated_bytes.max(1))
            )
        };
        facts.push(("Código que sale de este PC", transfer));

        let until = db.clock(self.deadline_ms);
        facts.push((
            "Límite",
            if self.cut_short {
                format!("hasta las {until}, porque la máquina se apaga sola")
            } else {
                format!("hasta las {until}")
            },
        ));
        if let Some(preflight) = &self.vm_preflight {
            facts.push(("Preparación previa (gcloud)", preflight.describe_es()));
        } else if self.build_outdated {
            facts.push((
                "Aviso",
                "la máquina tiene otra versión del programa de Aether; conviene ejecutar otra vez el instalador".into(),
            ));
        }
        facts
    }

    pub(in crate::aether::compute) fn details(&self, db: &Store) -> String {
        self.facts(db)
            .into_iter()
            .fold(String::new(), |text, (name, value)| format!("{text}\n{name}: {value}"))
    }

    pub(in crate::aether::compute) fn parts(&self, db: &Store) -> Vec<ConfirmPart> {
        let mut parts = vec![ConfirmPart::action(self.summary())];
        parts.extend(
            self.facts(db)
                .into_iter()
                .map(|(name, value)| ConfirmPart::data(name, value)),
        );
        parts
    }

    pub(in crate::aether) fn consequences(&self) -> Vec<&'static str> {
        let mut out = vec![
            "Corre en segundo plano y puedes seguir trabajando; te aviso con cada etapa y al terminar.",
            "Nunca ejecuta git push ni descarta cambios sin commitear.",
            "Si alguna plataforma falla o se agotan las reparaciones, la rama destino queda intacta con el diagnóstico.",
        ];
        if self.repair_agent.is_some() && self.max_repairs > 0 {
            if let Some(preflight) = &self.vm_preflight {
            if preflight.start_vm {
                out.push("Se encenderá tu VM de Google Cloud vía gcloud antes de validar; Google cobra mientras esté encendida.");
            }
            if preflight.upgrade_node || preflight.install_windows {
                out.push("Se actualizará aether-node/toolchain vía gcloud sin modificar claves SSH, state_id ni sesiones de agentes.");
            }
            if preflight.first_gcloud_ssh_bootstrap {
                out.push("Primera conexión SSH de gcloud en este PC: creará ~/.ssh/google_compute_engine (--quiet) sin pedir contraseña.");
            }
        }
        out.push("Las reparaciones automáticas usan la suscripción del agente configurado en la VM.");
        }
        if self.install_binaries {
            if let Some(preflight) = &self.vm_preflight {
            if preflight.start_vm {
                out.push("Se encenderá tu VM de Google Cloud vía gcloud antes de validar; Google cobra mientras esté encendida.");
            }
            if preflight.upgrade_node || preflight.install_windows {
                out.push("Se actualizará aether-node/toolchain vía gcloud sin modificar claves SSH, state_id ni sesiones de agentes.");
            }
            if preflight.first_gcloud_ssh_bootstrap {
                out.push("Primera conexión SSH de gcloud en este PC: creará ~/.ssh/google_compute_engine (--quiet) sin pedir contraseña.");
            }
        }
        out.push("Si el binario .exe de Windows está abierto, lo rota a .old para actualizarlo sin cerrar Aether.");
        }
        if let Some(preflight) = &self.vm_preflight {
            if preflight.start_vm {
                out.push("Se encenderá tu VM de Google Cloud vía gcloud antes de validar; Google cobra mientras esté encendida.");
            }
            if preflight.upgrade_node || preflight.install_windows {
                out.push("Se actualizará aether-node/toolchain vía gcloud sin modificar claves SSH, state_id ni sesiones de agentes.");
            }
            if preflight.first_gcloud_ssh_bootstrap {
                out.push("Primera conexión SSH de gcloud en este PC: creará ~/.ssh/google_compute_engine (--quiet) sin pedir contraseña.");
            }
        }
        out
    }

    /// Compare live targets against what the user approved on the confirmation card.
    pub(in crate::aether::compute) fn approves(
        &self,
        build_now: Target,
        agent_now: Option<Target>,
        deadline_ms: u64,
    ) -> bool {
        let started_vm = self.vm_preflight.as_ref().is_some_and(|p| p.start_vm);
        if !started_vm && self.cut_short && deadline_ms > self.deadline_ms {
            return false;
        }
        if !same_approved_target_with_host(&self.build_target, build_now, started_vm) {
            return false;
        }
        match (&self.agent_target, agent_now) {
            (None, None) => true,
            (Some(shown), Some(now)) => same_approved_target_with_host(shown, now, started_vm),
            _ => false,
        }
    }
}

pub(super) fn same_approved_target(shown: &Target, now: Target) -> bool {
    same_approved_target_with_host(shown, now, false)
}

fn same_approved_target_with_host(shown: &Target, mut now: Target, allow_restarted_host: bool) -> bool {
    now.wire_sha.clone_from(&shown.wire_sha);
    now.machine_revision = shown.machine_revision;
    now.stops_ms = shown.stops_ms;
    if allow_restarted_host && shown.registry.is_some() {
        now.host.clone_from(&shown.host);
    }
    if let (Some(shown_profile), Some(now_profile)) = (&shown.profile, &mut now.profile) {
        now_profile.codex_version.clone_from(&shown_profile.codex_version);
    }
    *shown == now
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::aether) enum DeliveryPhase {
    Preparing,
    ConflictRepair,
    UploadingBuild,
    Validating,
    UploadingAgent,
    Repairing,
    ImportingRepair,
    CollectingBinaries,
    InstallingBinaries,
    IntegratingGit,
    CleaningWorktrees,
    Completed,
    PreservedOnBranch,
    Failed,
    Cancelled,
}

impl DeliveryPhase {
    pub(in crate::aether) fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::PreservedOnBranch | Self::Failed | Self::Cancelled
        )
    }

    pub(in crate::aether) fn as_str(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::ConflictRepair => "conflict_repair",
            Self::UploadingBuild => "uploading_build",
            Self::Validating => "validating",
            Self::UploadingAgent => "uploading_agent",
            Self::Repairing => "repairing",
            Self::ImportingRepair => "importing_repair",
            Self::CollectingBinaries => "collecting_binaries",
            Self::InstallingBinaries => "installing_binaries",
            Self::IntegratingGit => "integrating_git",
            Self::CleaningWorktrees => "cleaning_worktrees",
            Self::Completed => "completed",
            Self::PreservedOnBranch => "preserved_on_branch",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub(in crate::aether) fn label_es(self) -> &'static str {
        match self {
            Self::Preparing => "preparando candidato aislado",
            Self::ConflictRepair => "resolviendo conflicto con agente en la nube",
            Self::UploadingBuild => "enviando candidato a compilación",
            Self::Validating => "compilando y pasando pruebas en la nube",
            Self::UploadingAgent => "enviando candidato al agente de reparación",
            Self::Repairing => "reparando fallo en la nube",
            Self::ImportingRepair => "importando corrección verificada",
            Self::CollectingBinaries => "descargando y verificando binarios",
            Self::InstallingBinaries => "instalando ejecutables verificados",
            Self::IntegratingGit => "integrando commit verificado en destino",
            Self::CleaningWorktrees => "limpiando worktrees integrados",
            Self::Completed => "completada",
            Self::PreservedOnBranch => "preservada en rama segura",
            Self::Failed => "fallida",
            Self::Cancelled => "cancelada",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::aether) struct BinaryCopy {
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::aether) struct DeliveryReport {
    pub ok: bool,
    pub delivery_id: String,
    pub phase: DeliveryPhase,
    pub target_branch: String,
    pub target_base_sha: String,
    pub verified_sha: Option<String>,
    pub repair_rounds_used: u8,
    pub repair_commits: Vec<String>,
    pub binaries_linux: Vec<BinaryCopy>,
    pub binaries_windows: Vec<BinaryCopy>,
    pub installed_paths: Vec<PathBuf>,
    pub restart_required: bool,
    pub integrated_ref: Option<String>,
    pub preserved_branch: Option<String>,
    pub cleaned_worktrees: Vec<String>,
    pub kept_worktrees: Vec<String>,
    pub diagnostics: Vec<String>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::aether) struct DeliveryStatus {
    pub delivery_id: String,
    pub phase: DeliveryPhase,
    pub build_machine: String,
    pub repo_root: PathBuf,
    pub target_branch: String,
    pub branches: Vec<String>,
    pub round: u8,
    pub max_repairs: u8,
    pub candidate_sha: Option<String>,
    pub active_run_id: Option<String>,
    pub verified_build_run_id: Option<String>,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub summary: String,
}

impl DeliveryStatus {
    pub(in crate::aether) fn target_lock(&self) -> String {
        format!("entrega:{}:{}", self.build_machine, self.target_branch)
    }
}

pub(in crate::aether::compute) fn expected_role_files(r: &Record) -> Option<&'static [&'static str]> {
    match r.plan.run.recipe.name.as_str() {
        "release" => Some(&LINUX_FILES),
        aether_run::windows_release::RECIPE => Some(&WINDOWS_FILES),
        RECIPE => Some(&ALL_FILES),
        _ => None,
    }
}
