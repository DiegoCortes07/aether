//! Crash-safe, resumable Cloud Delivery state machine:
//! Preparing -> [ConflictRepair] -> UploadingBuild -> Validating
//!   <-> [UploadingAgent -> Repairing -> ImportingRepair] (bounded by max_repairs)
//! -> [CollectingBinaries] -> [InstallingBinaries] -> [IntegratingGit] -> [CleaningWorktrees]
//! -> Completed | PreservedOnBranch | Failed | Cancelled.

use super::{
    candidate::{
        finalize_conflict_resolution, materialize_repair_commit, merge_next_or_all,
        recheck_pinned_tips, resolve_sources, unpin_delivery_refs, MergeOutcome,
    },
    diagnostics, install, integrate,
    store::{self as delivery_store, DeliveryContract, DeliveryRecord, DeliveryState},
    BinaryCopy, DeliveryPhase, DeliveryPlan, DeliveryPlatform, DeliveryReport, DeliveryRequest,
    DeliveryStatus, ValidationMode, CAPABILITY, DEFAULT_MAX_REPAIRS, MAX_REPAIRS, RECIPE,
    REPAIR_CAPABILITY,
};
use crate::aether::compute::{
    auto::{
        bind, check_available, choices, explain, follow, nobody, open, step, unreachable,
        End, Io, Job, Origin, Source, Work,
    },
    compile::storage,
    continuity::{self, Query, Task},
    controller, local_files,
    machines::{self, Machine, MachineTrust, Role},
    node, pack,
    remote::{self, Action, Capacity, Target},
    results,
    source::Checkout,
    store::{Outcome, Phase, Record, Store},
    transfers::{self, ArtifactPlatform, Copy},
    upload::{self, Contents},
    vm::gcloud::{self, Discovery, VmPreflight},
};
use aether_run::{
    agent::{profile_name, HANDOFF_CAPABILITY},
    windows_release,
};
use serde_json::json;
use std::{path::Path, time::Duration};

const SCRIPT: &str = "scripts/verify.mjs";
const CHANGED: &str = "la máquina, su permiso o el agente ya no son los de la tarjeta; no se inició nada. Pídelo otra vez";
const AGAIN: &str = "ejecuta otra vez el instalador en ella y pega aquí su línea";
const PREPARE: &str = "Pide «prepara la máquina de la nube»";
const RETRY: Duration = Duration::from_secs(10);
/// How a delivery that repairs nothing by itself says that the code is what failed, and not the machine.
pub(super) const NO_REPAIRS: &str = "(reparación automática desactivada)";

/// Prepares the complete upfront Delivery Contract without mutating Git or starting any job.
pub(in crate::aether::compute) fn prepare_delivery(
    db: &mut Store,
    repo: &Checkout<'_>,
    project: &str,
    req: &DeliveryRequest,
    io: &Io<'_>,
) -> Result<DeliveryPlan, String> {
    db.writable()?;
    machines::initialize(&db.conn)?;
    delivery_store::initialize(&db.conn)?;

    // Normalize platforms (default: both Windows + Linux).
    let mut platforms = Vec::new();
    let requested_platforms = if req.platforms.is_empty() {
        vec![DeliveryPlatform::Windows, DeliveryPlatform::Linux]
    } else {
        req.platforms.clone()
    };
    for p in requested_platforms {
        if !platforms.contains(&p) {
            platforms.push(p);
        }
    }
    if req.install_binaries && !req.deliver_binaries {
        return Err("«install_binaries» requiere «deliver_binaries: true»".into());
    }
    if req.cleanup_worktrees && !req.integrate_target {
        return Err("«cleanup_worktrees» solo puede activarse cuando «integrate_target» está habilitado".into());
    }

    // Resolve repair policy.
    let repair_disabled = req
        .repair_agent
        .as_deref()
        .is_some_and(|a| a.trim().eq_ignore_ascii_case("none"))
        || req.max_repairs == Some(0);
    let max_repairs = if repair_disabled {
        0
    } else {
        let count = req.max_repairs.unwrap_or(DEFAULT_MAX_REPAIRS);
        if count > MAX_REPAIRS {
            return Err(format!(
                "el máximo permitido de reparaciones automáticas es {MAX_REPAIRS}"
            ));
        }
        count
    };
    let wanted_agent = if max_repairs == 0 {
        None
    } else {
        req.repair_agent
            .as_deref()
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(|name| {
                continuity::agent_id(&name.to_lowercase().replace([' ', '_'], "-")).ok_or(
                    "en la nube trabajan codex, claude, antigravity, opencode y gentle-shell (o none)",
                )
            })
            .transpose()?
    };

    // Resolve target branch + 1..N source branches read-only.
    let resolved = resolve_sources(repo, req)?;
    let sources = resolved.included_branches.iter().map(|source| source.branch.as_str());
    if let Some(why) = delivery_store::in_the_way(&db.conn, project, &resolved.target_branch, sources)? {
        return Err(why);
    }

    // Ensure at least target or one included branch carries scripts/verify.mjs.
    let has_script = repo.holds(&resolved.target_base_sha, SCRIPT)
        || resolved
            .included_branches
            .iter()
            .any(|b| repo.holds(&b.tip_sha, SCRIPT));
    if !has_script {
        return Err(format!(
            "la nube solo sabe compilar proyectos que traen {SCRIPT}, como Aether, y este no lo tiene"
        ));
    }

    let wanted_machine = req.machine.as_deref().map(str::trim).filter(|m| !m.is_empty());

    // 1. Survey Role::Build machine (with optional automatic gcloud preflight when a Google VM is stopped/outdated).
    let (
        build_machine,
        build_target,
        build_ends_ms,
        build_cut,
        build_outdated,
        validation_mode,
        build_host,
        vm_preflight,
    ) = survey_build_machine(
        db,
        repo,
        project,
        &resolved.target_base_sha,
        &platforms,
        wanted_machine,
        io,
    )?;

    // 2. Estimate outgoing commits & bytes read-only (skip live probe if VM is currently stopped).
    let (estimated_commits, estimated_bytes) = if vm_preflight.as_ref().is_some_and(|p| p.start_vm) {
        (resolved.included_branches.iter().map(|s| s.ahead as usize).sum(), 0)
    } else {
        estimate_transfer(
            db,
            repo,
            project,
            &build_machine,
            &resolved.target_base_sha,
            &resolved.included_branches,
            io,
        )
    };

    // 3. Survey Role::Agent machine when auto-repair is enabled.
    let (agent_machine, agent_target, repair_agent, agent_ends_ms, agent_cut) = if max_repairs > 0 {
        if let Some(busy) = open(db, project)?.into_iter().find(|r| r.agent().is_some()) {
            let probe_work = Work::Agent {
                profile: wanted_agent,
                task: "Cloud Delivery automated repair".into(),
                handoff: Some("Cloud Delivery automated repair handoff".into()),
                model: None,
                effort: None,
                mode: None,
            };
            let can_parallel = choices(db, project, &probe_work, wanted_machine)?
                .iter()
                .any(|(m, _)| {
                    machines::has_cap(&db.conn, &m.id, aether_run::agent::CONCURRENCY_CAPABILITY)
                        .unwrap_or(false)
                });
            if !can_parallel {
                return Err(format!(
                    "{} ya trabaja en la nube en este proyecto (encargo {:.8}); espera a que termine o cancélalo",
                    busy.agent_name(),
                    busy.id()
                ));
            }
        }
        let stopped_host = vm_preflight
            .as_ref()
            .filter(|p| p.start_vm)
            .map(|_| build_host.as_str());
        let (machine, target, profile, ends_ms, cut) = survey_agent_machine(
            db,
            project,
            &resolved.target_base_sha,
            wanted_agent,
            wanted_machine,
            Some(&build_host),
            stopped_host,
            io,
        )?;
        (Some(machine), Some(target), Some(profile), Some(ends_ms), cut)
    } else {
        (None, None, None, None, false)
    };

    let deadline_ms = match agent_ends_ms {
        Some(a) => build_ends_ms.min(a),
        None => build_ends_ms,
    };
    let cut_short = build_cut || agent_cut;

    Ok(DeliveryPlan {
        project: project.into(),
        repo_root: repo.root.to_path_buf(),
        target_branch: resolved.target_branch,
        target_base_sha: resolved.target_base_sha,
        target_worktree: resolved.target_worktree,
        included_branches: resolved.included_branches,
        skipped_branches: resolved.skipped_branches,
        platforms,
        validation_mode,
        build_machine,
        build_target,
        build_outdated,
        agent_machine,
        agent_target,
        repair_agent,
        max_repairs,
        deliver_binaries: req.deliver_binaries,
        install_binaries: req.install_binaries,
        integrate_target: req.integrate_target,
        cleanup_worktrees: req.cleanup_worktrees,
        estimated_commits,
        estimated_bytes,
        deadline_ms,
        cut_short,
        vm_preflight,
    })
}

fn offline_preview_target(
    db: &Store,
    machine: &Machine,
    project: &str,
    role: Role,
    profile: Option<&str>,
) -> Result<Target, String> {
    let grant = machines::get_grant(&db.conn, &machine.id, project)?;
    let identity = machine
        .identity_file
        .as_ref()
        .filter(|p| machines::identity_ok(p))
        .ok_or("no hay clave SSH registrada para esta máquina")?
        .clone();
    let agent_profile = match (role, profile) {
        (Role::Agent, Some(wanted)) => {
            let agents = machines::agents(&db.conn, &machine.id)?;
            Some(
                agents
                    .get(wanted)
                    .cloned()
                    .ok_or_else(|| format!("el equipo no confirmó {wanted}"))?,
            )
        }
        _ => None,
    };
    Ok(Target {
        role,
        machine: machine.id.clone(),
        user: machine.user.clone(),
        host: machine.host.clone(),
        port: machine.port,
        trust: machine.trust,
        fingerprint: machine.fingerprint.clone(),
        identity,
        machine_revision: machine.revision,
        grant_revision: grant.revision,
        wire_sha: String::new(),
        profile: agent_profile,
        manual_window: None,
        stops_ms: None,
        registry: Some(controller::for_db(&db.conn, machine)?),
        state_id: machine.state_id.clone(),
    })
}

pub(super) fn discover_matching_gce(
    db: &Store,
    machine: &Machine,
    wanted: Option<&str>,
) -> Option<gcloud::GceVm> {
    if machine.trust != MachineTrust::Google {
        return None;
    }
    let runner = gcloud::runner_for(&db.dir);
    let Discovery::Found { vms, .. } = gcloud::discover(&*runner) else {
        return None;
    };
    let all = machines::list(&db.conn).ok()?;
    gcloud::match_vm(&vms, &all, wanted).or_else(|| gcloud::match_vm(&vms, &[machine.clone()], None))
}

#[allow(clippy::type_complexity)]
fn survey_build_machine(
    db: &mut Store,
    repo: &Checkout<'_>,
    project: &str,
    base_commit: &str,
    platforms: &[DeliveryPlatform],
    wanted: Option<&str>,
    io: &Io<'_>,
) -> Result<(String, Target, u64, bool, bool, ValidationMode, String, Option<VmPreflight>), String> {
    let build_work = Work::Build { level: "full" };
    let candidates = choices(db, project, &build_work, wanted)?;
    let mut refused = None;
    let mut silent: Vec<(String, u16)> = Vec::new();
    let mut unreachable_google: Vec<Machine> = Vec::new();
    let wants_windows = platforms.contains(&DeliveryPlatform::Windows);
    let wants_both =
        platforms.contains(&DeliveryPlatform::Windows) && platforms.contains(&DeliveryPlatform::Linux);

    let dummy_source = Source {
        project: project.into(),
        root: repo.root.to_path_buf(),
        branch: None,
        commit: base_commit.into(),
        subject: String::new(),
        dirty: false,
    };

    for (machine, _) in candidates {
        let place = (machine.host.clone(), machine.port);
        if silent.contains(&place) {
            continue;
        }
        let attempt = (|| -> Result<_, String> {
            let checked = check_available(db, &machine, project, io)?;
            let has_core = ["sources", "log"]
                .iter()
                .all(|need| checked.caps.iter().any(|c| c == need));
            let has_dual = checked.caps.iter().any(|c| c == CAPABILITY);
            let has_windows = checked
                .caps
                .iter()
                .any(|c| c == windows_release::CAPABILITY);
            let has_mingw = checked
                .facts
                .tools
                .iter()
                .any(|t| t == "x86_64-w64-mingw32-gcc");

            let needs_node_upgrade = !has_core
                || checked.outdated
                || (wants_both && !has_dual)
                || (wants_windows && !has_windows);
            let needs_windows_setup = wants_windows && (!has_windows || !has_mingw);

            let preflight = if needs_node_upgrade || needs_windows_setup {
                discover_matching_gce(db, &machine, wanted).map(|vm| VmPreflight {
                    start_vm: !vm.is_running(),
                    upgrade_node: needs_node_upgrade,
                    install_windows: needs_windows_setup,
                    first_gcloud_ssh_bootstrap: !gcloud::gcloud_ssh_key_exists(),
                    vm,
                })
            } else {
                None
            };

            let (mode, level) = if preflight.is_some() {
                if wants_both {
                    (ValidationMode::AtomicDual, RECIPE)
                } else {
                    (ValidationMode::FallbackChain, "full")
                }
            } else {
                if !has_core {
                    return Err(format!(
                        "«{}» tiene un programa de Aether anterior a este. {PREPARE} y {AGAIN}",
                        machine.id
                    ));
                }
                if wants_both && has_dual {
                    (ValidationMode::AtomicDual, RECIPE)
                } else {
                    if wants_windows && !has_windows {
                        return Err(format!(
                            "«{}» no anuncia compilación para Windows x64. {PREPARE} y {AGAIN}",
                            machine.id
                        ));
                    }
                    (ValidationMode::FallbackChain, "full")
                }
            };

            let job = Job::Build { level };
            let (target, ends_ms, cut_short) = bind(db, &dummy_source, &job, &machine.id, (io.now)())?;
            match target.capacity(&db.conn, project)? {
                Capacity::Clear => {}
                Capacity::SameProject(id) => {
                    return Err(format!(
                        "«{}» está ocupada con otro trabajo de este proyecto ({id:.8})",
                        machine.id
                    ));
                }
                Capacity::OtherProject => {
                    return Err(format!(
                        "«{}» está ocupada con un trabajo de otro proyecto",
                        machine.id
                    ));
                }
            }
            Ok((
                machine.id.clone(),
                target,
                ends_ms,
                cut_short,
                checked.outdated,
                mode,
                machine.host.clone(),
                preflight,
            ))
        })();

        match attempt {
            Ok(found) => return Ok(found),
            Err(why) => {
                if unreachable(&why) {
                    silent.push(place);
                    if machine.trust == MachineTrust::Google {
                        unreachable_google.push(machine.clone());
                    }
                }
                refused.get_or_insert_with(|| explain(&machine.id, why));
            }
        }
    }

    // If a registered Google VM was unreachable because it is TERMINATED, offer 1-step auto-start + upgrade via gcloud!
    for machine in unreachable_google {
        if let Some(vm) = discover_matching_gce(db, &machine, wanted) {
            if !vm.is_running() {
                if let Ok(target) = offline_preview_target(db, &machine, project, Role::Build, None) {
                    if matches!(target.capacity(&db.conn, project), Ok(Capacity::Clear)) {
                        let mode = if wants_both {
                            ValidationMode::AtomicDual
                        } else {
                            ValidationMode::FallbackChain
                        };
                        let deadline_ms = (io.now)().saturating_add(150 * 60 * 1000);
                        let preflight = VmPreflight {
                            vm,
                            start_vm: true,
                            upgrade_node: true,
                            install_windows: wants_windows,
                            first_gcloud_ssh_bootstrap: !gcloud::gcloud_ssh_key_exists(),
                        };
                        return Ok((
                            machine.id.clone(),
                            target,
                            deadline_ms,
                            false,
                            false,
                            mode,
                            machine.host.clone(),
                            Some(preflight),
                        ));
                    }
                }
            }
        }
    }

    Err(match refused {
        Some(why) => why,
        None => nobody(db, project, &build_work, wanted)?,
    })
}

#[allow(clippy::too_many_arguments)]
fn survey_agent_machine(
    db: &mut Store,
    project: &str,
    base_commit: &str,
    wanted_agent: Option<&'static str>,
    wanted_machine: Option<&str>,
    preferred_host: Option<&str>,
    stopped_host: Option<&str>,
    io: &Io<'_>,
) -> Result<(String, Target, &'static str, u64, bool), String> {
    let probe_work = Work::Agent {
        profile: wanted_agent,
        task: "Cloud Delivery automated repair".into(),
        handoff: Some("Cloud Delivery automated repair handoff".into()),
        model: None,
        effort: None,
        mode: None,
    };
    let mut candidates = choices(db, project, &probe_work, wanted_machine)?;
    if let Some(host) = preferred_host {
        candidates.sort_by_key(|(m, _)| m.host != host);
    }

    // When the build VM is currently TERMINATED and will be started by `vm_preflight`, preview the
    // agent account on that same stopped VM from `runs.db`; live `recheck_agent_machine` verifies it after boot.
    if let Some(host) = stopped_host {
        for (machine, job) in &candidates {
            if machine.host != host {
                continue;
            }
            let Job::Agent { profile, .. } = *job else { continue };
            if let Ok(target) = offline_preview_target(db, machine, project, Role::Agent, Some(profile)) {
                if matches!(target.capacity(&db.conn, project), Ok(Capacity::Clear)) {
                    let deadline_ms = (io.now)().saturating_add(240 * 60 * 1000);
                    return Ok((machine.id.clone(), target, profile, deadline_ms, false));
                }
            }
        }
    }

    let mut refused = None;
    let mut silent: Vec<(String, u16)> = Vec::new();
    let dummy_source = Source {
        project: project.into(),
        root: Path::new("").to_path_buf(),
        branch: None,
        commit: base_commit.into(),
        subject: String::new(),
        dirty: false,
    };

    for (machine, job) in candidates {
        let place = (machine.host.clone(), machine.port);
        if silent.contains(&place) {
            continue;
        }
        let attempt = (|| -> Result<_, String> {
            let checked = check_available(db, &machine, project, io)?;
            if !checked
                .caps
                .iter()
                .any(|cap| cap == aether_run::agent::CONCURRENCY_CAPABILITY)
            {
                if let Some(busy) = open(db, project)?.into_iter().find(|r| r.agent().is_some()) {
                    return Err(format!(
                        "{} ya trabaja en la nube en este proyecto (encargo {:.8}); espera a que termine o cancélalo",
                        busy.agent_name(),
                        busy.id()
                    ));
                }
            }
            let needs = ["sources", "agent_answer", HANDOFF_CAPABILITY];
            if !needs
                .iter()
                .all(|need| checked.caps.iter().any(|cap| cap == need))
            {
                return Err(format!(
                    "«{}» tiene un programa de Aether anterior que no admite handoffs de reparación. {PREPARE} y {AGAIN}",
                    machine.id
                ));
            }
            let (target, ends_ms, cut_short) = bind(db, &dummy_source, &job, &machine.id, (io.now)())?;
            match target.capacity(&db.conn, project)? {
                Capacity::Clear => {}
                Capacity::SameProject(id) => {
                    return Err(format!(
                        "«{}» está ocupada con otro trabajo de este proyecto ({id:.8})",
                        machine.id
                    ));
                }
                Capacity::OtherProject => {
                    return Err(format!(
                        "«{}» está ocupada con un trabajo de otro proyecto",
                        machine.id
                    ));
                }
            }
            let Job::Agent { profile, .. } = job else {
                unreachable!()
            };
            Ok((machine.id.clone(), target, profile, ends_ms, cut_short))
        })();

        match attempt {
            Ok(found) => return Ok(found),
            Err(why) => {
                if unreachable(&why) {
                    silent.push(place);
                }
                refused.get_or_insert_with(|| explain(&machine.id, why));
            }
        }
    }

    Err(match refused {
        Some(why) => why,
        None => nobody(db, project, &probe_work, wanted_machine)?,
    })
}

fn estimate_transfer(
    db: &Store,
    repo: &Checkout<'_>,
    project: &str,
    build_machine: &str,
    target_base_sha: &str,
    sources: &[super::SourceBranch],
    io: &Io<'_>,
) -> (usize, u64) {
    let Ok(Some(machine)) = machines::get(&db.conn, build_machine) else {
        return (sources.iter().map(|s| s.ahead as usize).sum(), 0);
    };
    let ancestors = repo.ancestors(target_base_sha);
    let reply = (io.request)(
        &db.dir,
        &machine,
        &json!({
            "op": "sources",
            "v": 1,
            "rid": 3,
            "project": project,
            "commits": ancestors,
        }),
    );
    let known_base = reply.ok().and_then(|r| {
        if r["ok"] != true {
            return None;
        }
        let result = &r["result"];
        let has = |place: &str, c: &String| {
            result[place]
                .as_array()
                .is_some_and(|list| list.iter().any(|v| v == c))
        };
        ancestors.iter().find(|c| has("mirror", c)).cloned()
    });
    let mut total_commits: usize = sources.iter().map(|s| s.ahead as usize).sum();
    if known_base.as_deref() != Some(target_base_sha) {
        if let Ok(pack) = pack::prepare(repo.runner, repo.root, target_base_sha, known_base.as_deref()) {
            total_commits = total_commits.saturating_add(pack.commits);
            return (total_commits, pack.bytes.len() as u64);
        }
    }
    let mut bytes = 0u64;
    for src in sources {
        if src.tip_sha != target_base_sha {
            if let Ok(pack) = pack::prepare(repo.runner, repo.root, &src.tip_sha, Some(target_base_sha)) {
                bytes = bytes.saturating_add(pack.bytes.len() as u64);
            }
        }
    }
    (total_commits, bytes)
}

/// Starts a newly approved Cloud Delivery after TOCTOU re-verification and drives it to completion
/// (or cleanly pauses if Aether is closing, preserving full resumable state in `runs.db`).
pub(in crate::aether::compute) fn run_delivery(
    db: &mut Store,
    repo: &Checkout<'_>,
    plan: &DeliveryPlan,
    io: &Io<'_>,
) -> Result<DeliveryReport, String> {
    start_delivery(db, repo, plan, &uuid::Uuid::new_v4().simple().to_string(), io, &|| true)
}

/// The same with an id that whoever asks for it chose before, so that it finds it again. `still`: whether it is wanted,
/// asked when everything is ready and nothing was registered yet.
pub(super) fn start_delivery(
    db: &mut Store,
    repo: &Checkout<'_>,
    plan: &DeliveryPlan,
    delivery_id: &str,
    io: &Io<'_>,
    still: &dyn Fn() -> bool,
) -> Result<DeliveryReport, String> {
    db.writable()?;
    machines::initialize(&db.conn)?;
    delivery_store::initialize(&db.conn)?;

    (io.say)("comprobando ramas y máquinas antes de iniciar");
    // TOCTOU recheck 1: all pinned branches and target base unchanged.
    recheck_pinned_tips(
        repo.runner,
        repo.root,
        &plan.target_branch,
        &plan.target_base_sha,
        &plan.included_branches,
    )?;

    // Optional approved `gcloud` preflight: start stopped VM and/or surgically upgrade aether-node + MinGW.
    if let Some(preflight) = &plan.vm_preflight {
        let runner = gcloud::runner_for(&db.dir);
        gcloud::execute_preflight(db, &plan.project, preflight, io, &*runner)?;
    }

    // TOCTOU recheck 2: build + optional agent targets still match what the card showed.
    let (build_now, build_deadline, upgraded_has_dual) = recheck_build_machine(db, plan, io)?;
    let (agent_now, agent_deadline) = if plan.max_repairs > 0 {
        let (t, d) = recheck_agent_machine(db, plan, io)?;
        (Some(t), Some(d))
    } else {
        (None, None)
    };
    let effective_deadline = agent_deadline.map_or(build_deadline, |a| build_deadline.min(a));
    if !plan.approves(build_now.clone(), agent_now.clone(), effective_deadline) {
        return Err(CHANGED.into());
    }

    if !still() {
        return Err("ya no hace falta; no se inició nada".into());
    }
    let mut contract = DeliveryContract::from(plan);
    if plan.vm_preflight.is_some() {
        contract.build_target = build_now;
        contract.agent_target = agent_now;
        contract.deadline_ms = effective_deadline;
        let wants_both = plan.platforms.contains(&DeliveryPlatform::Windows)
            && plan.platforms.contains(&DeliveryPlatform::Linux);
        if wants_both && upgraded_has_dual {
            contract.validation_mode = ValidationMode::AtomicDual;
        }
    }
    let initial = DeliveryState::initial(plan.target_base_sha.clone());
    delivery_store::create(db, delivery_id, &plan.project, &contract, &initial, (io.now)())?;

    drive_delivery(db, repo, &plan.project, delivery_id, io)
}

/// Resumes an existing non-terminal Cloud Delivery (by ID prefix, or the project's active one)
/// directly from its durable `runs.db` checkpoint without requiring another confirmation.
pub(in crate::aether::compute) fn resume_delivery(
    db: &mut Store,
    repo: &Checkout<'_>,
    project: &str,
    delivery_id: Option<&str>,
    io: &Io<'_>,
) -> Result<DeliveryReport, String> {
    db.writable()?;
    delivery_store::initialize(&db.conn)?;
    let rec = match delivery_id {
        Some(id) => delivery_store::lookup(db, project, id)?,
        None => delivery_store::open(db, project)?
            .into_iter()
            .next()
            .or_else(|| delivery_store::list(db, project).ok().and_then(|v| v.into_iter().next()))
            .ok_or("no hay ninguna entrega en la nube registrada en este proyecto")?,
    };
    if rec.state.phase.is_terminal() {
        return Ok(render_report(&rec));
    }
    drive_delivery(db, repo, project, &rec.delivery_id, io)
}

/// Requests cancellation of an active Cloud Delivery and stops any open child VM run.
pub(in crate::aether::compute) fn cancel_delivery(
    db: &mut Store,
    repo: &Checkout<'_>,
    project: &str,
    delivery_id: Option<&str>,
    io: &Io<'_>,
) -> Result<DeliveryStatus, String> {
    db.writable()?;
    delivery_store::initialize(&db.conn)?;
    let rec = match delivery_id {
        Some(id) => delivery_store::lookup(db, project, id)?,
        None => delivery_store::open(db, project)?
            .into_iter()
            .next()
            .ok_or("no hay ninguna entrega en la nube en curso en este proyecto")?,
    };
    if rec.state.phase.is_terminal() {
        return Err(format!(
            "la entrega {:.8} ya terminó ({})",
            rec.delivery_id,
            rec.state.phase.label_es()
        ));
    }
    let rec = if rec.cancel_requested {
        rec
    } else {
        delivery_store::request_cancel(db, &rec, (io.now)())?
    };

    // Best-effort stop of any active child run right away.
    if let Some(run_id) = &rec.state.active_run_id {
        if let Ok(r) = db.lookup(project, run_id) {
            if r.phase != Phase::Ended {
                let key = r.challenge().to_owned();
                let _ = step(db, repo, &r, Action::Stop(&key), io.now, io.request);
            }
        }
    }

    // If no background loop holds the lock right now, finalize immediately.
    if let Ok(_lock) = delivery_store::lock_delivery(db, &rec.delivery_id) {
        let current = delivery_store::lookup(db, project, &rec.delivery_id)?;
        if !current.state.phase.is_terminal() {
            unpin_delivery_refs(repo.runner, repo.root, &current.delivery_id);
            let mut next = current.state.clone();
            next.phase = DeliveryPhase::Cancelled;
            next.active_run_id = None;
            next.error = Some("cancelada por el usuario".into());
            let saved = delivery_store::update(db, &current, next, (io.now)())?;
            return Ok(saved.to_status());
        }
        return Ok(current.to_status());
    }
    Ok(rec.to_status())
}

/// Read-only status list (or single lookup) of Cloud Deliveries for a project.
pub(in crate::aether::compute) fn delivery_status(
    db: &Store,
    project: &str,
    delivery_id: Option<&str>,
) -> Result<Vec<DeliveryStatus>, String> {
    match delivery_id {
        Some(id) => Ok(vec![delivery_store::lookup(db, project, id)?.to_status()]),
        None => Ok(delivery_store::list(db, project)?
            .into_iter()
            .map(|r| r.to_status())
            .collect()),
    }
}

/// Optional read-only lookup of a Cloud Delivery by hex ID prefix (returns `None` if absent or non-hex;
/// propagates ambiguity errors).
pub(in crate::aether::compute) fn find_delivery(
    db: &Store,
    project: &str,
    prefix: &str,
) -> Result<Option<DeliveryStatus>, String> {
    Ok(delivery_store::find_optional(db, project, prefix)?.map(|r| r.to_status()))
}

/// Child VM run IDs owned by Cloud Deliveries of `project`, so `auto/chat.rs` does not adopt them as standalone jobs.
pub(in crate::aether::compute) fn delivery_owned_run_ids(
    db: &Store,
    project: &str,
) -> Result<std::collections::HashSet<String>, String> {
    delivery_store::owned_run_ids(db, project)
}

/// Offline inspection of retained binaries & Git commit status for a Cloud Delivery.
pub(in crate::aether::compute) fn delivery_files(
    db: &Store,
    project: &str,
    delivery_id: &str,
) -> Result<String, String> {
    let rec = delivery_store::lookup(db, project, delivery_id)?;
    let mut lines = vec![format!(
        "Entrega {:.12} · {} -> {} · {} · sin consultar la VM",
        rec.delivery_id,
        rec.contract
            .included_branches
            .iter()
            .map(|b| b.branch.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        rec.contract.target_branch,
        rec.state.phase.label_es(),
    )];
    if let Some(sha) = &rec.state.candidate_sha {
        lines.push(format!("Commit candidato: {sha}"));
    }
    if let Some(refname) = &rec.state.integrated_ref {
        lines.push(format!("Integrado en: {refname}"));
    }
    if let Some(branch) = &rec.state.preserved_branch {
        lines.push(format!("Preservado en rama segura: {branch}"));
    }
    if let Some(run_id) = &rec.state.verified_deliver_run_id {
        lines.push(local_files::summary(db, project, run_id)?);
    } else {
        if let Some(run_id) = &rec.state.verified_linux_run_id {
            lines.push(local_files::summary(db, project, run_id)?);
        }
        if let Some(run_id) = &rec.state.verified_windows_run_id {
            lines.push(local_files::summary(db, project, run_id)?);
        }
    }
    if !rec.state.installed_paths.is_empty() {
        lines.push(format!(
            "Ejecutables instalados localmente ({}): {}",
            rec.state.installed_paths.len(),
            rec.state
                .installed_paths
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(lines.join("\n"))
}

/// Core state machine driver. Acquires the per-delivery file lock and steps until terminal,
/// cancellation, or Aether shutdown (`End::Closing`).
fn drive_delivery(
    db: &mut Store,
    repo: &Checkout<'_>,
    project: &str,
    delivery_id: &str,
    io: &Io<'_>,
) -> Result<DeliveryReport, String> {
    let _lock = delivery_store::lock_delivery(db, delivery_id)?;

    loop {
        let rec = delivery_store::lookup(db, project, delivery_id)?;
        if rec.state.phase.is_terminal() {
            return Ok(render_report(&rec));
        }

        if rec.cancel_requested {
            let final_rec = handle_cancel(db, repo, &rec, io)?;
            return Ok(render_report(&final_rec));
        }

        match rec.state.phase {
            DeliveryPhase::Preparing => {
                (io.say)(&format!(
                    "preparando candidato aislado ({} rama(s) sobre {})",
                    rec.contract.included_branches.len(),
                    rec.contract.target_branch
                ));
                match merge_next_or_all(repo, &rec) {
                    Ok(MergeOutcome::Ready { candidate_sha }) => {
                        if !repo.holds(&candidate_sha, SCRIPT) {
                            let failed = fail_delivery(
                                db,
                                repo,
                                &rec,
                                format!("el candidato {:.7} no contiene {SCRIPT}", candidate_sha),
                                Vec::new(),
                                (io.now)(),
                            )?;
                            return Ok(render_report(&failed));
                        }
                        let mut next = rec.state.clone();
                        next.candidate_sha = Some(candidate_sha);
                        next.merged_branches = rec.contract.included_branches.len();
                        next.phase = DeliveryPhase::UploadingBuild;
                        delivery_store::update(db, &rec, next, (io.now)())?;
                    }
                    Ok(MergeOutcome::NeedsConflictRepair {
                        parent_sha,
                        branch,
                        tip_sha,
                        conflict_commit_sha,
                        conflicted_files,
                        merged_before,
                    }) => {
                        if rec.state.round >= rec.contract.max_repairs {
                            let diag = vec![format!(
                                "Conflicto al fusionar «{branch}» ({}) y se agotó el límite de reparaciones ({}/{}).",
                                conflicted_files.join(", "),
                                rec.state.round,
                                rec.contract.max_repairs,
                            )];
                            let failed = fail_delivery(
                                db,
                                repo,
                                &rec,
                                format!("conflicto al fusionar «{branch}» sin intentos de reparación disponibles"),
                                diag,
                                (io.now)(),
                            )?;
                            return Ok(render_report(&failed));
                        }
                        let mut next = rec.state.clone();
                        next.candidate_sha = Some(parent_sha);
                        next.merged_branches = merged_before;
                        next.conflict_commit_sha = Some(conflict_commit_sha);
                        next.conflict_branch = Some(branch);
                        next.conflict_tip_sha = Some(tip_sha);
                        next.conflict_files = conflicted_files;
                        next.active_run_id = None;
                        next.phase = DeliveryPhase::ConflictRepair;
                        delivery_store::update(db, &rec, next, (io.now)())?;
                    }
                    Ok(MergeOutcome::ConflictUnresolvable { branch, files }) => {
                        let diag = vec![format!(
                            "Conflicto al fusionar «{branch}» en: {}. Reparación automática desactivada.",
                            files.join(", ")
                        )];
                        let failed = fail_delivery(
                            db,
                            repo,
                            &rec,
                            format!("conflicto de fusión en «{branch}»"),
                            diag,
                            (io.now)(),
                        )?;
                        return Ok(render_report(&failed));
                    }
                    Err(why) => {
                        let failed = fail_delivery(db, repo, &rec, why, Vec::new(), (io.now)())?;
                        return Ok(render_report(&failed));
                    }
                }
            }

            DeliveryPhase::ConflictRepair => {
                let conflict_sha = rec
                    .state
                    .conflict_commit_sha
                    .clone()
                    .ok_or("falta el commit temporal de conflicto en el estado de entrega")?;
                let branch = rec
                    .state
                    .conflict_branch
                    .clone()
                    .ok_or("falta la rama en conflicto en el estado de entrega")?;
                let tip_sha = rec
                    .state
                    .conflict_tip_sha
                    .clone()
                    .ok_or("falta el tip de la rama en conflicto")?;
                let parent_sha = rec
                    .state
                    .candidate_sha
                    .clone()
                    .ok_or("falta el candidato padre del conflicto")?;

                let rec = if rec.state.active_run_id.is_none() {
                    let agent_machine = rec
                        .contract
                        .agent_machine
                        .clone()
                        .ok_or("no hay máquina de agente configurada para resolver conflictos")?;
                    let agent_pinned = rec
                        .contract
                        .agent_target
                        .clone()
                        .ok_or("falta el destino aprobado del agente")?;
                    let profile = rec
                        .contract
                        .repair_agent
                        .as_deref()
                        .and_then(continuity::agent_id)
                        .ok_or("perfil de agente de reparación no válido")?;
                    let agent_label = profile_name(profile).unwrap_or(profile);

                    (io.say)(&format!(
                        "enviando conflicto de «{branch}» a {agent_label} (ronda {}/{})",
                        rec.state.round + 1,
                        rec.contract.max_repairs
                    ));
                    if let Err(why) = upload_if_missing(
                        db,
                        repo,
                        project,
                        &agent_machine,
                        Role::Agent,
                        &agent_pinned,
                        &conflict_sha,
                        io,
                    ) {
                        let failed = fail_delivery(db, repo, &rec, why, Vec::new(), (io.now)())?;
                        return Ok(render_report(&failed));
                    }

                    let handoff = diagnostics::to_conflict_handoff(
                        &rec.delivery_id,
                        &branch,
                        &rec.contract.target_branch,
                        &parent_sha,
                        &tip_sha,
                        &rec.state.conflict_files,
                    );
                    let summary = format!("Resolver conflicto de fusión de {branch}");
                    match start_agent_run(
                        db,
                        repo,
                        project,
                        &agent_machine,
                        &agent_pinned,
                        profile,
                        &conflict_sha,
                        &summary,
                        &handoff,
                        &rec.contract.target_branch,
                        io,
                    ) {
                        Ok(run_record) => {
                            let mut next = rec.state.clone();
                            next.active_run_id = Some(run_record.id().to_owned());
                            next.round = next.round.saturating_add(1);
                            next.repair_run_ids.push(run_record.id().to_owned());
                            delivery_store::update(db, &rec, next, (io.now)())?
                        }
                        Err(why) => {
                            let failed = fail_delivery(db, repo, &rec, why, Vec::new(), (io.now)())?;
                            return Ok(render_report(&failed));
                        }
                    }
                } else {
                    rec
                };

                let run_id = rec.state.active_run_id.clone().unwrap();
                match follow(db, repo, project, &run_id, io)? {
                    End::Closing => return Ok(render_report(&rec)),
                    End::Unconfirmed { deadline_passed, .. } => {
                        let mut interim = render_report(&rec);
                        let msg = if deadline_passed {
                            "La VM responde, pero el agente de conflictos superó su límite de tiempo sin dejar recibo final; pide el resultado para comprobarlo."
                        } else {
                            "La VM responde, pero no pudo confirmar el cierre del agente de conflictos; pide el resultado para comprobarlo."
                        };
                        interim.diagnostics.push(msg.into());
                        return Ok(interim);
                    }
                    End::Silent(_) => {
                        let mut interim = render_report(&rec);
                        interim.diagnostics.push(
                            "La VM dejó de responder durante la resolución de conflictos; pide el resultado para retomar.".into(),
                        );
                        return Ok(interim);
                    }
                    End::Done(r) | End::Lost(r) => {
                        let rec = delivery_store::lookup(db, project, delivery_id)?;
                        if rec.state.phase.is_terminal() {
                            return Ok(render_report(&rec));
                        }
                        if rec.cancel_requested || r.outcome == Some(Outcome::Cancelled) {
                            let cancelled = handle_cancel(db, repo, &rec, io)?;
                            return Ok(render_report(&cancelled));
                        }
                        if r.outcome != Some(Outcome::Passed) {
                            let answer = fetch_agent_answer(db, &r, io);
                            let mut diag = vec![format!(
                                "El agente de reparación no pudo resolver el conflicto de «{branch}» ({:?}).",
                                r.outcome
                            )];
                            if !answer.is_empty() {
                                diag.push(answer);
                            }
                            let failed = fail_delivery(
                                db,
                                repo,
                                &rec,
                                format!("falló la resolución del conflicto de «{branch}»"),
                                diag,
                                (io.now)(),
                            )?;
                            return Ok(render_report(&failed));
                        }
                        (io.say)(&format!("verificando resolución del conflicto de «{branch}»"));
                        let brought = match again(io, || results::bring(db, repo, &r, io.now, io.request)) {
                            Ok(Some(b)) => b,
                            Ok(None) => {
                                let failed = fail_delivery(
                                    db,
                                    repo,
                                    &rec,
                                    format!("el agente no dejó cambios para el conflicto de «{branch}»"),
                                    Vec::new(),
                                    (io.now)(),
                                )?;
                                return Ok(render_report(&failed));
                            }
                            Err(why) => {
                                let failed = fail_delivery(db, repo, &rec, why, Vec::new(), (io.now)())?;
                                return Ok(render_report(&failed));
                            }
                        };
                        match finalize_conflict_resolution(
                            db,
                            repo,
                            &rec,
                            &r,
                            &brought,
                            &parent_sha,
                            &branch,
                            &tip_sha,
                            &conflict_sha,
                            &rec.state.conflict_files,
                        ) {
                            Ok(clean_merge_sha) => {
                                let mut next = rec.state.clone();
                                next.candidate_sha = Some(clean_merge_sha.clone());
                                next.merged_branches += 1;
                                next.conflict_commit_sha = None;
                                next.conflict_branch = None;
                                next.conflict_tip_sha = None;
                                next.conflict_files.clear();
                                next.active_run_id = None;
                                next.repair_commits.push(clean_merge_sha);
                                next.phase = DeliveryPhase::Preparing;
                                delivery_store::update(db, &rec, next, (io.now)())?;
                            }
                            Err(why) => {
                                let failed = fail_delivery(db, repo, &rec, why, Vec::new(), (io.now)())?;
                                return Ok(render_report(&failed));
                            }
                        }
                    }
                }
            }

            DeliveryPhase::UploadingBuild => {
                let candidate_sha = rec
                    .state
                    .candidate_sha
                    .clone()
                    .ok_or("falta el candidato para subir a compilación")?;
                (io.say)(&format!(
                    "enviando candidato {:.7} a «{}» (ronda {}/{})",
                    candidate_sha,
                    rec.contract.build_machine,
                    rec.state.round + 1,
                    rec.contract.max_repairs + 1
                ));
                if let Err(why) = upload_if_missing(
                    db,
                    repo,
                    project,
                    &rec.contract.build_machine,
                    Role::Build,
                    &rec.contract.build_target,
                    &candidate_sha,
                    io,
                ) {
                    let failed = fail_delivery(db, repo, &rec, why, Vec::new(), (io.now)())?;
                    return Ok(render_report(&failed));
                }
                let mut next = rec.state.clone();
                next.active_run_id = None;
                next.fallback_step = 0;
                next.verified_deliver_run_id = None;
                next.verified_full_run_id = None;
                next.verified_linux_run_id = None;
                next.verified_windows_run_id = None;
                next.phase = DeliveryPhase::Validating;
                delivery_store::update(db, &rec, next, (io.now)())?;
            }

            DeliveryPhase::Validating => {
                let candidate_sha = rec
                    .state
                    .candidate_sha
                    .clone()
                    .ok_or("falta el candidato en validación")?;
                let Some(recipe) = next_validation_recipe(&rec) else {
                    // All validation steps passed!
                    let mut next = rec.state.clone();
                    next.active_run_id = None;
                    next.phase = post_validation_phase(&rec.contract);
                    delivery_store::update(db, &rec, next, (io.now)())?;
                    continue;
                };

                let rec = if rec.state.active_run_id.is_none() {
                    (io.say)(&format!(
                        "iniciando validación «{recipe}» en «{}» (ronda {}/{})",
                        rec.contract.build_machine,
                        rec.state.round + 1,
                        rec.contract.max_repairs + 1
                    ));
                    match start_build_run(
                        db,
                        repo,
                        project,
                        &rec.contract.build_machine,
                        &rec.contract.build_target,
                        &candidate_sha,
                        recipe,
                        &rec.contract.target_branch,
                        io,
                    ) {
                        Ok(run_record) => {
                            let mut next = rec.state.clone();
                            next.active_run_id = Some(run_record.id().to_owned());
                            next.build_run_ids.push(run_record.id().to_owned());
                            delivery_store::update(db, &rec, next, (io.now)())?
                        }
                        Err(why) => {
                            let failed = fail_delivery(db, repo, &rec, why, Vec::new(), (io.now)())?;
                            return Ok(render_report(&failed));
                        }
                    }
                } else {
                    rec
                };

                let run_id = rec.state.active_run_id.clone().unwrap();
                match follow(db, repo, project, &run_id, io)? {
                    End::Closing => return Ok(render_report(&rec)),
                    End::Unconfirmed { deadline_passed, .. } => {
                        let mut interim = render_report(&rec);
                        let msg = if deadline_passed {
                            "La VM responde, pero la compilación superó su límite de tiempo sin dejar recibo final; pide el resultado para comprobarlo."
                        } else {
                            "La VM responde, pero no pudo confirmar el cierre de la compilación; pide el resultado para comprobarlo."
                        };
                        interim.diagnostics.push(msg.into());
                        return Ok(interim);
                    }
                    End::Silent(_) => {
                        let mut interim = render_report(&rec);
                        interim.diagnostics.push(
                            "La VM dejó de responder durante la compilación; cuando vuelva, pide el resultado para retomar.".into(),
                        );
                        return Ok(interim);
                    }
                    End::Done(r) | End::Lost(r) => {
                        let rec = delivery_store::lookup(db, project, delivery_id)?;
                        if rec.state.phase.is_terminal() {
                            return Ok(render_report(&rec));
                        }
                        if rec.cancel_requested || r.outcome == Some(Outcome::Cancelled) {
                            let cancelled = handle_cancel(db, repo, &rec, io)?;
                            return Ok(render_report(&cancelled));
                        }
                        if r.outcome == Some(Outcome::Passed) {
                            let mut next = rec.state.clone();
                            next.active_run_id = None;
                            match r.plan.run.recipe.name.as_str() {
                                RECIPE => {
                                    next.verified_deliver_run_id = Some(r.id().to_owned());
                                    next.phase = post_validation_phase(&rec.contract);
                                }
                                "full" => {
                                    next.verified_full_run_id = Some(r.id().to_owned());
                                    next.fallback_step = 1;
                                }
                                "release" => {
                                    next.verified_linux_run_id = Some(r.id().to_owned());
                                    next.fallback_step = 2;
                                }
                                windows_release::RECIPE => {
                                    next.verified_windows_run_id = Some(r.id().to_owned());
                                    next.fallback_step = 3;
                                }
                                _ => {}
                            }
                            delivery_store::update(db, &rec, next, (io.now)())?;
                        } else if r.outcome == Some(Outcome::Cancelled) {
                            let cancelled = handle_cancel(db, repo, &rec, io)?;
                            return Ok(render_report(&cancelled));
                        } else {
                            let log = if r.outcome == Some(Outcome::Failed) {
                                storage::log(db, &r, (io.now)(), io.request).unwrap_or_default()
                            } else {
                                String::new()
                            };
                            let diag = diagnostics::parse_build_failure(&r, &log);
                            let diag_lines = diag.summary_lines();

                            let can_repair = r.outcome == Some(Outcome::Failed)
                                && diag.is_repairable()
                                && rec.state.round < rec.contract.max_repairs
                                && rec.contract.agent_machine.is_some()
                                && rec.contract.agent_target.is_some()
                                && rec.contract.repair_agent.is_some()
                                && remaining_budget_ok(&rec, (io.now)());

                            if can_repair {
                                let handoff = diagnostics::to_repair_handoff(
                                    &rec.delivery_id,
                                    rec.state.round + 1,
                                    rec.contract.max_repairs,
                                    &rec.contract.target_branch,
                                    &rec.contract.platforms,
                                    &diag,
                                );
                                let mut next = rec.state.clone();
                                next.active_run_id = None;
                                next.last_diagnostics = diag_lines;
                                next.last_failure_handoff = Some(handoff);
                                next.phase = DeliveryPhase::UploadingAgent;
                                delivery_store::update(db, &rec, next, (io.now)())?;
                            } else {
                                let reason = if !diag.is_repairable() {
                                    diag.infra_reason
                                        .unwrap_or_else(|| "fallo de entorno/infraestructura en la VM".into())
                                } else if r.outcome != Some(Outcome::Failed) {
                                    format!("la validación en la nube terminó con estado {:?}", r.outcome)
                                } else if rec.contract.max_repairs == 0 {
                                    format!("falló la validación «{recipe}» {NO_REPAIRS}")
                                } else if rec.state.round >= rec.contract.max_repairs {
                                    format!(
                                        "falló la validación «{recipe}» tras agotar las {} ronda(s) de reparación",
                                        rec.contract.max_repairs
                                    )
                                } else {
                                    "no queda margen suficiente antes del límite horario de la VM para otra reparación".into()
                                };
                                let failed =
                                    fail_delivery(db, repo, &rec, reason, diag_lines, (io.now)())?;
                                return Ok(render_report(&failed));
                            }
                        }
                    }
                }
            }

            DeliveryPhase::UploadingAgent => {
                let candidate_sha = rec
                    .state
                    .candidate_sha
                    .clone()
                    .ok_or("falta el candidato para enviar al agente")?;
                let agent_machine = rec
                    .contract
                    .agent_machine
                    .clone()
                    .ok_or("falta la máquina de agente")?;
                let agent_pinned = rec
                    .contract
                    .agent_target
                    .clone()
                    .ok_or("falta el destino aprobado del agente")?;

                (io.say)(&format!(
                    "enviando candidato {:.7} al agente en «{agent_machine}» (reparación {}/{})",
                    candidate_sha,
                    rec.state.round + 1,
                    rec.contract.max_repairs
                ));
                if let Err(why) = upload_if_missing(
                    db,
                    repo,
                    project,
                    &agent_machine,
                    Role::Agent,
                    &agent_pinned,
                    &candidate_sha,
                    io,
                ) {
                    let failed = fail_delivery(db, repo, &rec, why, rec.state.last_diagnostics.clone(), (io.now)())?;
                    return Ok(render_report(&failed));
                }
                let mut next = rec.state.clone();
                next.active_run_id = None;
                next.phase = DeliveryPhase::Repairing;
                delivery_store::update(db, &rec, next, (io.now)())?;
            }

            DeliveryPhase::Repairing => {
                let candidate_sha = rec
                    .state
                    .candidate_sha
                    .clone()
                    .ok_or("falta el candidato en reparación")?;
                let agent_machine = rec
                    .contract
                    .agent_machine
                    .clone()
                    .ok_or("falta la máquina de agente")?;
                let agent_pinned = rec
                    .contract
                    .agent_target
                    .clone()
                    .ok_or("falta el destino aprobado del agente")?;
                let profile = rec
                    .contract
                    .repair_agent
                    .as_deref()
                    .and_then(continuity::agent_id)
                    .ok_or("perfil de agente de reparación no válido")?;
                let agent_label = profile_name(profile).unwrap_or(profile);

                let rec = if rec.state.active_run_id.is_none() {
                    let next_round = rec.state.round + 1;
                    let handoff = rec.state.last_failure_handoff.clone().unwrap_or_else(|| {
                        format!(
                            "Cloud Delivery repair round {next_round}/{} on {}. Fix the failing build/test cleanly.",
                            rec.contract.max_repairs, rec.contract.target_branch
                        )
                    });
                    let summary = format!(
                        "Reparar fallo de entrega en la nube (ronda {next_round}/{})",
                        rec.contract.max_repairs
                    );
                    (io.say)(&format!(
                        "lanzando {agent_label} en «{agent_machine}» (reparación {next_round}/{})",
                        rec.contract.max_repairs
                    ));
                    match start_agent_run(
                        db,
                        repo,
                        project,
                        &agent_machine,
                        &agent_pinned,
                        profile,
                        &candidate_sha,
                        &summary,
                        &handoff,
                        &rec.contract.target_branch,
                        io,
                    ) {
                        Ok(run_record) => {
                            let mut next = rec.state.clone();
                            next.active_run_id = Some(run_record.id().to_owned());
                            next.round = next_round;
                            next.repair_run_ids.push(run_record.id().to_owned());
                            delivery_store::update(db, &rec, next, (io.now)())?
                        }
                        Err(why) => {
                            let failed = fail_delivery(db, repo, &rec, why, rec.state.last_diagnostics.clone(), (io.now)())?;
                            return Ok(render_report(&failed));
                        }
                    }
                } else {
                    rec
                };

                let run_id = rec.state.active_run_id.clone().unwrap();
                match follow(db, repo, project, &run_id, io)? {
                    End::Closing => return Ok(render_report(&rec)),
                    End::Unconfirmed { deadline_passed, .. } => {
                        let mut interim = render_report(&rec);
                        let msg = if deadline_passed {
                            "La VM responde, pero el agente de reparación superó su límite de tiempo sin dejar recibo final; pide el resultado para comprobarlo."
                        } else {
                            "La VM responde, pero no pudo confirmar el cierre de la reparación; pide el resultado para comprobarlo."
                        };
                        interim.diagnostics.push(msg.into());
                        return Ok(interim);
                    }
                    End::Silent(_) => {
                        let mut interim = render_report(&rec);
                        interim.diagnostics.push(
                            "La VM dejó de responder durante la reparación; pide el resultado para retomar.".into(),
                        );
                        return Ok(interim);
                    }
                    End::Done(r) | End::Lost(r) => {
                        let rec = delivery_store::lookup(db, project, delivery_id)?;
                        if rec.state.phase.is_terminal() {
                            return Ok(render_report(&rec));
                        }
                        if rec.cancel_requested || r.outcome == Some(Outcome::Cancelled) {
                            let cancelled = handle_cancel(db, repo, &rec, io)?;
                            return Ok(render_report(&cancelled));
                        }
                        if r.outcome != Some(Outcome::Passed) {
                            let answer = fetch_agent_answer(db, &r, io);
                            let mut diag = rec.state.last_diagnostics.clone();
                            diag.push(format!(
                                "El agente {agent_label} no completó la reparación ({:?}).",
                                r.outcome
                            ));
                            if !answer.is_empty() {
                                diag.push(answer);
                            }
                            let failed = fail_delivery(
                                db,
                                repo,
                                &rec,
                                format!("{agent_label} no completó la reparación (ronda {})", rec.state.round),
                                diag,
                                (io.now)(),
                            )?;
                            return Ok(render_report(&failed));
                        }
                        let mut next = rec.state.clone();
                        // Keep active_run_id set so ImportingRepair is crash-safe and idempotent!
                        next.phase = DeliveryPhase::ImportingRepair;
                        delivery_store::update(db, &rec, next, (io.now)())?;
                    }
                }
            }

            DeliveryPhase::ImportingRepair => {
                let run_id = rec
                    .state
                    .active_run_id
                    .clone()
                    .ok_or("falta el ID del agente de reparación al importar")?;
                let base_sha = rec
                    .state
                    .candidate_sha
                    .clone()
                    .ok_or("falta el candidato base al importar la reparación")?;
                let r = db.lookup(project, &run_id)?;

                (io.say)(&format!(
                    "importando corrección verificada (ronda {}/{})",
                    rec.state.round, rec.contract.max_repairs
                ));
                let brought = match again(io, || results::bring(db, repo, &r, io.now, io.request)) {
                    Ok(Some(b)) => b,
                    Ok(None) => {
                        let mut diag = rec.state.last_diagnostics.clone();
                        diag.push(
                            "El agente de reparación terminó sin modificar ningún archivo; se detuvo el bucle.".into(),
                        );
                        let failed = fail_delivery(
                            db,
                            repo,
                            &rec,
                            "el agente de reparación no realizó cambios".into(),
                            diag,
                            (io.now)(),
                        )?;
                        return Ok(render_report(&failed));
                    }
                    Err(why) => {
                        let failed = fail_delivery(db, repo, &rec, why, rec.state.last_diagnostics.clone(), (io.now)())?;
                        return Ok(render_report(&failed));
                    }
                };

                match materialize_repair_commit(db, repo, &rec, &r, &brought, &base_sha, rec.state.round) {
                    Ok(new_sha) => {
                        let mut next = rec.state.clone();
                        next.candidate_sha = Some(new_sha.clone());
                        next.repair_commits.push(new_sha);
                        next.active_run_id = None;
                        next.last_failure_handoff = None;
                        next.phase = DeliveryPhase::UploadingBuild;
                        delivery_store::update(db, &rec, next, (io.now)())?;
                    }
                    Err(why) => {
                        let failed = fail_delivery(db, repo, &rec, why, rec.state.last_diagnostics.clone(), (io.now)())?;
                        return Ok(render_report(&failed));
                    }
                }
            }

            DeliveryPhase::CollectingBinaries => {
                (io.say)("descargando y verificando ejecutables compilados");
                match collect_all_binaries(db, &rec, io) {
                    Ok((linux, windows)) => {
                        let mut next = rec.state.clone();
                        next.binaries_linux = linux;
                        next.binaries_windows = windows;
                        next.phase = if rec.contract.install_binaries {
                            DeliveryPhase::InstallingBinaries
                        } else if rec.contract.integrate_target {
                            DeliveryPhase::IntegratingGit
                        } else {
                            unpin_delivery_refs(repo.runner, repo.root, &rec.delivery_id);
                            DeliveryPhase::Completed
                        };
                        delivery_store::update(db, &rec, next, (io.now)())?;
                    }
                    Err(why) => {
                        let failed = fail_delivery(db, repo, &rec, why, Vec::new(), (io.now)())?;
                        return Ok(render_report(&failed));
                    }
                }
            }

            DeliveryPhase::InstallingBinaries => {
                (io.say)("instalando ejecutables verificados en las carpetas release locales");
                let (is_windows, copies) = if cfg!(windows) && !rec.state.binaries_windows.is_empty() {
                    (true, &rec.state.binaries_windows)
                } else if !rec.state.binaries_linux.is_empty() {
                    (false, &rec.state.binaries_linux)
                } else if !rec.state.binaries_windows.is_empty() {
                    (true, &rec.state.binaries_windows)
                } else {
                    let failed = fail_delivery(
                        db,
                        repo,
                        &rec,
                        "no hay binarios verificados disponibles para instalar".into(),
                        Vec::new(),
                        (io.now)(),
                    )?;
                    return Ok(render_report(&failed));
                };

                match install::install_release_binaries(&rec.contract.repo_root, copies, is_windows) {
                    Ok(installed) => {
                        let mut next = rec.state.clone();
                        next.installed_paths = installed.installed_paths;
                        next.restart_required = installed.restart_required;
                        next.phase = if rec.contract.integrate_target {
                            DeliveryPhase::IntegratingGit
                        } else {
                            unpin_delivery_refs(repo.runner, repo.root, &rec.delivery_id);
                            DeliveryPhase::Completed
                        };
                        delivery_store::update(db, &rec, next, (io.now)())?;
                    }
                    Err(why) => {
                        let failed = fail_delivery(db, repo, &rec, why, Vec::new(), (io.now)())?;
                        return Ok(render_report(&failed));
                    }
                }
            }

            DeliveryPhase::IntegratingGit => {
                let verified_sha = rec
                    .state
                    .candidate_sha
                    .clone()
                    .ok_or("falta el commit verificado al integrar")?;
                (io.say)(&format!(
                    "integrando commit verificado {:.7} en «{}»",
                    verified_sha, rec.contract.target_branch
                ));
                match integrate::integrate_verified_commit(db, repo, &rec, &verified_sha) {
                    Ok(outcome) => {
                        let mut next = rec.state.clone();
                        next.integrated_ref = outcome.integrated_ref;
                        next.preserved_branch = outcome.preserved_branch.clone();
                        next.last_diagnostics.extend(outcome.notes);
                        if outcome.preserved_branch.is_some() {
                            next.phase = DeliveryPhase::PreservedOnBranch;
                        } else if rec.contract.cleanup_worktrees {
                            next.phase = DeliveryPhase::CleaningWorktrees;
                        } else {
                            unpin_delivery_refs(repo.runner, repo.root, &rec.delivery_id);
                            next.phase = DeliveryPhase::Completed;
                        }
                        delivery_store::update(db, &rec, next, (io.now)())?;
                    }
                    Err(why) => {
                        let failed = fail_delivery(db, repo, &rec, why, Vec::new(), (io.now)())?;
                        return Ok(render_report(&failed));
                    }
                }
            }

            DeliveryPhase::CleaningWorktrees => {
                (io.say)("limpiando worktrees integrados de forma segura");
                let cleaned = integrate::cleanup_absorbed_worktrees(repo, &rec)?;
                let mut next = rec.state.clone();
                next.cleaned_worktrees = cleaned.cleaned;
                next.kept_worktrees = cleaned.kept;
                next.phase = DeliveryPhase::Completed;
                delivery_store::update(db, &rec, next, (io.now)())?;
            }

            DeliveryPhase::Completed
            | DeliveryPhase::PreservedOnBranch
            | DeliveryPhase::Failed
            | DeliveryPhase::Cancelled => unreachable!(),
        }
    }
}

fn next_validation_recipe(rec: &DeliveryRecord) -> Option<&'static str> {
    match rec.contract.validation_mode {
        ValidationMode::AtomicDual => {
            if rec.state.verified_deliver_run_id.is_none() {
                Some(RECIPE)
            } else {
                None
            }
        }
        ValidationMode::FallbackChain => {
            if rec.state.fallback_step == 0 && rec.state.verified_full_run_id.is_none() {
                return Some("full");
            }
            if rec.state.fallback_step <= 1
                && rec.contract.platforms.contains(&DeliveryPlatform::Linux)
                && rec.state.verified_linux_run_id.is_none()
            {
                return Some("release");
            }
            if rec.state.fallback_step <= 2
                && rec.contract.platforms.contains(&DeliveryPlatform::Windows)
                && rec.state.verified_windows_run_id.is_none()
            {
                return Some(windows_release::RECIPE);
            }
            None
        }
    }
}

fn post_validation_phase(contract: &DeliveryContract) -> DeliveryPhase {
    if contract.deliver_binaries {
        DeliveryPhase::CollectingBinaries
    } else if contract.integrate_target {
        DeliveryPhase::IntegratingGit
    } else {
        DeliveryPhase::Completed
    }
}

fn remaining_budget_ok(rec: &DeliveryRecord, now_ms: u64) -> bool {
    const MIN_REPAIR_BUDGET_MS: u64 = 30 * 60_000;
    rec.contract.deadline_ms.saturating_sub(now_ms) >= MIN_REPAIR_BUDGET_MS
}

fn recheck_build_machine(
    db: &mut Store,
    plan: &DeliveryPlan,
    io: &Io<'_>,
) -> Result<(Target, u64, bool), String> {
    let machine = machines::get(&db.conn, &plan.build_machine)?.ok_or(CHANGED)?;
    let checked = check_available(db, &machine, &plan.project, io)
        .map_err(|why| explain(&plan.build_machine, why))?;
    let has_dual = checked.caps.iter().any(|c| c == CAPABILITY);
    let level = match plan.validation_mode {
        ValidationMode::AtomicDual => RECIPE,
        ValidationMode::FallbackChain => "full",
    };
    let run = node::plan(&db.conn, &plan.project, &plan.target_base_sha, level, &plan.build_machine, (io.now)())?;
    let wire = remote::encode(&run)?;
    let target = Target::bind(&db.conn, &run, Role::Build, &wire)?;
    Ok((target, run.permit.deadline_ms, has_dual))
}

fn recheck_agent_machine(
    db: &mut Store,
    plan: &DeliveryPlan,
    io: &Io<'_>,
) -> Result<(Target, u64), String> {
    let machine_id = plan.agent_machine.as_deref().ok_or(CHANGED)?;
    let profile = plan.repair_agent.ok_or(CHANGED)?;
    let machine = machines::get(&db.conn, machine_id)?.ok_or(CHANGED)?;
    let checked = check_available(db, &machine, &plan.project, io)
        .map_err(|why| explain(machine_id, why))?;
    let task = Task {
        machine: machine_id,
        profile,
        commit: &plan.target_base_sha,
        summary: "Cloud Delivery automated repair",
        handoff: Some("Cloud Delivery automated repair handoff"),
        repair: checked.caps.iter().any(|c| c == REPAIR_CAPABILITY),
        model: None,
        effort: None,
        mode: None,
    };
    let spec = continuity::spec(db, &plan.project, &task, (io.now)())?;
    let wire = remote::encode(&spec)?;
    let target = Target::bind(&db.conn, &spec.run, Role::Agent, &wire)?;
    Ok((target, spec.run.permit.deadline_ms))
}

#[allow(clippy::too_many_arguments)]
fn upload_if_missing(
    db: &mut Store,
    repo: &Checkout<'_>,
    project: &str,
    machine_id: &str,
    role: Role,
    pinned_target: &Target,
    commit: &str,
    io: &Io<'_>,
) -> Result<(), String> {
    let machine = machines::get(&db.conn, machine_id)?.ok_or(CHANGED)?;
    let checked = check_available(db, &machine, project, io)
        .map_err(|why| explain(machine_id, why))?;

    const RID: u64 = 3;
    let commits = repo.ancestors(commit);
    if commits.first().map(String::as_str) != Some(commit) {
        return Err("no pude leer el historial de Git del candidato".into());
    }
    let reply = (io.request)(
        &db.dir,
        &checked.machine,
        &json!({
            "op": "sources",
            "v": 1,
            "rid": RID,
            "project": project,
            "commits": commits,
        }),
    )
    .map_err(|why| explain(machine_id, why))?;
    let result = &reply["result"];
    if reply["rid"] != RID || reply["ok"] != true || result["project"] != project {
        return Err(format!(
            "«{machine_id}» no pudo informar qué commits tiene de este proyecto. {PREPARE} y {AGAIN}"
        ));
    }
    let has = |place: &str, sha: &String| {
        result[place]
            .as_array()
            .is_some_and(|list| list.iter().any(|v| v == sha))
    };
    if has("mirror", &commit.to_owned()) || has("sent", &commit.to_owned()) {
        return Ok(());
    }

    let supports_sent_base = checked
        .caps
        .iter()
        .any(|c| c == CAPABILITY || c == REPAIR_CAPABILITY);
    let base = commits
        .iter()
        .find(|c| has("mirror", c))
        .or_else(|| {
            if supports_sent_base {
                commits.iter().find(|c| has("sent", c))
            } else {
                None
            }
        })
        .cloned();

    let pack = pack::prepare(repo.runner, repo.root, commit, base.as_deref()).map_err(|why| {
        format!("no se pudo empaquetar el candidato {:.7}: {why}", commit)
    })?;
    let contents = Contents {
        sha256: pack.sha256,
        bytes: pack.bytes.len() as u64,
        commits: pack.commits,
    };

    // Bind fresh target matching current machine_revision and re-verify against pinned approval.
    let now = (io.now)();
    let approved = match role {
        Role::Build => {
            let run = node::plan(&db.conn, project, commit, "full", machine_id, now)?;
            Target::bind(&db.conn, &run, Role::Build, &remote::encode(&run)?)?
        }
        Role::Agent => {
            let profile = pinned_target
                .profile
                .as_ref()
                .and_then(|_| {
                    machines::agents(&db.conn, machine_id)
                        .ok()?
                        .into_keys()
                        .next()
                })
                .and_then(|id| continuity::agent_id(&id))
                .unwrap_or(aether_run::agent::PROFILE_CODEX);
            let task = Task {
                machine: machine_id,
                profile,
                commit,
                summary: "transfer",
                handoff: None,
                repair: false,
                model: None,
                effort: None,
                mode: None,
            };
            let spec = continuity::spec(db, project, &task, now)?;
            Target::bind(&db.conn, &spec.run, Role::Agent, &remote::encode(&spec)?)?
        }
    };
    let mut approved_for_check = approved.clone();
    if role == Role::Agent {
        // Upload target may bind the account's default profile while the pinned target holds the chosen repair profile.
        approved_for_check.profile.clone_from(&pinned_target.profile);
    }
    if !super::same_approved_target(pinned_target, approved_for_check) {
        return Err(CHANGED.into());
    }

    upload::transfer(
        db,
        repo,
        project,
        approved,
        commit,
        base.as_deref(),
        &contents,
        io.now,
        io.request,
        &|| (io.wait)(RETRY),
    )
    .map_err(|why| explain(machine_id, why))
}

#[allow(clippy::too_many_arguments)]
fn start_build_run(
    db: &mut Store,
    repo: &Checkout<'_>,
    project: &str,
    machine_id: &str,
    pinned_target: &Target,
    commit: &str,
    level: &str,
    target_branch: &str,
    io: &Io<'_>,
) -> Result<Record, String> {
    let machine = machines::get(&db.conn, machine_id)?.ok_or(CHANGED)?;
    let _checked = check_available(db, &machine, project, io)
        .map_err(|why| explain(machine_id, why))?;
    let now = (io.now)();
    let r = node::propose(db, project, commit, level, machine_id, now)?;
    let target = node::target(&r)?;
    if !super::same_approved_target(pinned_target, target) {
        db.request_stop(&r, now)?;
        return Err(CHANGED.into());
    }
    let source = Source {
        project: project.into(),
        root: repo.root.to_path_buf(),
        branch: Some(target_branch.into()),
        commit: commit.into(),
        subject: String::new(),
        dirty: false,
    };
    let (id, key) = (r.id().to_owned(), r.challenge().to_owned());
    Origin::save(db, &r, &source, false, false)?;
    step(db, repo, &r, Action::Start(&key), io.now, io.request).or_else(|why| {
        let current = db.lookup(project, &id)?;
        if current.phase != Phase::Proposed {
            return Ok(current);
        }
        db.request_stop(&current, (io.now)())?;
        Err(why)
    })
}

#[allow(clippy::too_many_arguments)]
fn start_agent_run(
    db: &mut Store,
    repo: &Checkout<'_>,
    project: &str,
    machine_id: &str,
    pinned_target: &Target,
    profile: &'static str,
    commit: &str,
    summary: &str,
    handoff: &str,
    target_branch: &str,
    io: &Io<'_>,
) -> Result<Record, String> {
    let machine = machines::get(&db.conn, machine_id)?.ok_or(CHANGED)?;
    let checked = check_available(db, &machine, project, io)
        .map_err(|why| explain(machine_id, why))?;
    let now = (io.now)();
    let task = Task {
        machine: machine_id,
        profile,
        commit,
        summary,
        handoff: Some(handoff),
        repair: checked.caps.iter().any(|c| c == REPAIR_CAPABILITY),
        model: None,
        effort: None,
        mode: None,
    };
    let r = continuity::propose(db, repo, project, &task, now)?;
    let target = continuity::target(&r)?;
    if !super::same_approved_target(pinned_target, target) {
        db.request_stop(&r, now)?;
        return Err(CHANGED.into());
    }
    let source = Source {
        project: project.into(),
        root: repo.root.to_path_buf(),
        branch: Some(target_branch.into()),
        commit: commit.into(),
        subject: String::new(),
        dirty: false,
    };
    let (id, key) = (r.id().to_owned(), r.challenge().to_owned());
    let steps = checked.caps.iter().any(|cap| cap == "agent_steps");
    Origin::save(db, &r, &source, steps, false)?;
    step(db, repo, &r, Action::Start(&key), io.now, io.request).or_else(|why| {
        let current = db.lookup(project, &id)?;
        if current.phase != Phase::Proposed {
            return Ok(current);
        }
        db.request_stop(&current, (io.now)())?;
        Err(why)
    })
}

fn collect_all_binaries(
    db: &Store,
    rec: &DeliveryRecord,
    io: &Io<'_>,
) -> Result<(Vec<BinaryCopy>, Vec<BinaryCopy>), String> {
    let mut linux = Vec::new();
    let mut windows = Vec::new();
    let free = |dir: &Path| aether_worktrees::resources::sample(dir).disk_free_mb;

    if rec.contract.platforms.contains(&DeliveryPlatform::Linux) {
        let run_id = rec
            .state
            .verified_deliver_run_id
            .as_deref()
            .or(rec.state.verified_linux_run_id.as_deref())
            .ok_or("falta el trabajo verde de compilación Linux")?;
        let r = db.lookup(&rec.project_id, run_id)?;
        again(io, || {
            transfers::collect_platform_with(
                db,
                &r,
                r.challenge(),
                ArtifactPlatform::Linux,
                (io.now)(),
                io.request,
                free,
            )?;
            let count = transfers::verified_platform_count(db, &r, ArtifactPlatform::Linux)?;
            if count == super::LINUX_FILES.len() {
                Ok(())
            } else {
                Err(format!(
                    "traje {count} de {} ejecutables Linux verificados",
                    super::LINUX_FILES.len()
                ))
            }
        })?;
        linux = load_binary_copies(db, &r, ArtifactPlatform::Linux)?;
    }

    if rec.contract.platforms.contains(&DeliveryPlatform::Windows) {
        let run_id = rec
            .state
            .verified_deliver_run_id
            .as_deref()
            .or(rec.state.verified_windows_run_id.as_deref())
            .ok_or("falta el trabajo verde de compilación Windows")?;
        let r = db.lookup(&rec.project_id, run_id)?;
        again(io, || {
            transfers::collect_platform_with(
                db,
                &r,
                r.challenge(),
                ArtifactPlatform::Windows,
                (io.now)(),
                io.request,
                free,
            )?;
            let count = transfers::verified_platform_count(db, &r, ArtifactPlatform::Windows)?;
            if count == super::WINDOWS_FILES.len() {
                Ok(())
            } else {
                Err(format!(
                    "traje {count} de {} ejecutables Windows verificados",
                    super::WINDOWS_FILES.len()
                ))
            }
        })?;
        windows = load_binary_copies(db, &r, ArtifactPlatform::Windows)?;
    }

    Ok((linux, windows))
}

fn load_binary_copies(
    db: &Store,
    r: &Record,
    platform: ArtifactPlatform,
) -> Result<Vec<BinaryCopy>, String> {
    let copies = transfers::saved_platform_copies(db, r, platform)?
        .ok_or("faltan los recibos de descarga verificados")?;
    let dir = transfers::directory_for(db, r, platform)?;
    let names = platform.files();
    let mut out = Vec::with_capacity(names.len());
    for (name, copy) in names.iter().zip(copies) {
        let Copy::Complete { bytes, sha256 } = copy else {
            return Err(format!("falta la copia íntegra de {name}"));
        };
        out.push(BinaryCopy {
            name: (*name).to_owned(),
            path: dir.join(name),
            bytes,
            sha256,
        });
    }
    Ok(out)
}

fn fetch_agent_answer(db: &Store, r: &Record, io: &Io<'_>) -> String {
    let Ok(answer) = continuity::query(db, r, Query::Answer, io.now, io.request) else {
        return String::new();
    };
    let text = crate::assistant::clean(answer["text"].as_str().unwrap_or_default(), 600);
    if answer["run"] != r.id() || text.is_empty() {
        return String::new();
    }
    format!("Respuesta del agente: «{text}»")
}

fn handle_cancel(
    db: &mut Store,
    repo: &Checkout<'_>,
    rec: &DeliveryRecord,
    io: &Io<'_>,
) -> Result<DeliveryRecord, String> {
    if let Some(run_id) = &rec.state.active_run_id {
        if let Ok(r) = db.lookup(&rec.project_id, run_id) {
            if r.phase != Phase::Ended {
                let key = r.challenge().to_owned();
                let _ = step(db, repo, &r, Action::Stop(&key), io.now, io.request);
            }
        }
    }
    unpin_delivery_refs(repo.runner, repo.root, &rec.delivery_id);
    let mut next = rec.state.clone();
    next.phase = DeliveryPhase::Cancelled;
    next.active_run_id = None;
    next.error = Some("cancelada por el usuario".into());
    delivery_store::update(db, rec, next, (io.now)())
}

fn fail_delivery(
    db: &mut Store,
    repo: &Checkout<'_>,
    rec: &DeliveryRecord,
    reason: String,
    diagnostics: Vec<String>,
    now_ms: u64,
) -> Result<DeliveryRecord, String> {
    unpin_delivery_refs(repo.runner, repo.root, &rec.delivery_id);
    let mut next = rec.state.clone();
    next.phase = DeliveryPhase::Failed;
    next.active_run_id = None;
    next.error = Some(reason);
    if !diagnostics.is_empty() {
        next.last_diagnostics = diagnostics;
    }
    delivery_store::update(db, rec, next, now_ms)
}

fn again<T>(io: &Io<'_>, mut attempt: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let mut last = attempt();
    for _ in 0..2 {
        if last.is_ok() || !(io.wait)(RETRY) {
            break;
        }
        last = attempt();
    }
    last
}

fn render_report(rec: &DeliveryRecord) -> DeliveryReport {
    let ok = matches!(
        rec.state.phase,
        DeliveryPhase::Completed | DeliveryPhase::PreservedOnBranch
    );
    let verified_sha = if ok {
        rec.state.candidate_sha.clone()
    } else {
        None
    };

    let mut lines = Vec::new();
    match rec.state.phase {
        DeliveryPhase::Completed => {
            let sha = verified_sha.as_deref().unwrap_or("");
            lines.push(format!(
                "Entrega en la nube {:.8} completada en verde (commit {:.7}).",
                rec.delivery_id, sha
            ));
        }
        DeliveryPhase::PreservedOnBranch => {
            let sha = verified_sha.as_deref().unwrap_or("");
            let branch = rec.state.preserved_branch.as_deref().unwrap_or("");
            lines.push(format!(
                "Entrega en la nube {:.8} validada en verde (commit {:.7}), preservada en la rama «{branch}» sin modificar «{}».",
                rec.delivery_id, sha, rec.contract.target_branch
            ));
        }
        DeliveryPhase::Failed => {
            let why = rec
                .state
                .error
                .as_deref()
                .unwrap_or("falló la entrega en la nube");
            lines.push(format!(
                "Entrega en la nube {:.8} detenida: {why}. La rama «{}» no se modificó.",
                rec.delivery_id, rec.contract.target_branch
            ));
        }
        DeliveryPhase::Cancelled => {
            lines.push(format!(
                "Entrega en la nube {:.8} cancelada. La rama «{}» no se modificó.",
                rec.delivery_id, rec.contract.target_branch
            ));
        }
        other => {
            lines.push(format!(
                "Entrega en la nube {:.8} en pausa ({}). Pide el resultado para retomar.",
                rec.delivery_id,
                other.label_es()
            ));
        }
    }

    if rec.state.round > 0 {
        lines.push(format!(
            "Reparaciones en la nube: {} ronda(s), {} commit(s) generados.",
            rec.state.round,
            rec.state.repair_commits.len()
        ));
    }
    if let Some(refname) = &rec.state.integrated_ref {
        lines.push(format!(
            "Git integrado: {refname} -> {:.7}.",
            verified_sha.as_deref().unwrap_or("")
        ));
    }
    if let Some(branch) = &rec.state.preserved_branch {
        lines.push(format!(
            "Rama segura con el commit verificado: {branch} (para integrar: revisa /diff o git merge {branch})."
        ));
    }
    if !rec.state.binaries_windows.is_empty() {
        let dir = rec.state.binaries_windows[0]
            .path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        lines.push(format!(
            "Binarios Windows x64 ({}/5 verificados con SHA-256 y PE32+, sin firmar ni probar en Windows): {dir}",
            rec.state.binaries_windows.len()
        ));
    }
    if !rec.state.binaries_linux.is_empty() {
        let dir = rec.state.binaries_linux[0]
            .path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        lines.push(format!(
            "Binarios Linux x64 ({}/5 verificados con SHA-256): {dir}",
            rec.state.binaries_linux.len()
        ));
    }
    if !rec.state.installed_paths.is_empty() {
        let restart = if rec.state.restart_required {
            " Aether estaba abierto desde uno de ellos: ciérralo y vuelve a abrirlo para usar la versión nueva."
        } else {
            ""
        };
        lines.push(format!(
            "Instalados {} ejecutables locales.{restart}",
            rec.state.installed_paths.len()
        ));
    }
    if !rec.state.cleaned_worktrees.is_empty() {
        lines.push(format!(
            "Worktrees/ramas limpiados: {}.",
            rec.state.cleaned_worktrees.join(", ")
        ));
    }
    if !rec.state.kept_worktrees.is_empty() {
        lines.push(format!(
            "Worktrees/ramas conservados: {}.",
            rec.state.kept_worktrees.join("; ")
        ));
    }
    for diag in &rec.state.last_diagnostics {
        lines.push(format!("- {diag}"));
    }

    DeliveryReport {
        ok,
        delivery_id: rec.delivery_id.clone(),
        phase: rec.state.phase,
        target_branch: rec.contract.target_branch.clone(),
        target_base_sha: rec.contract.target_base_sha.clone(),
        verified_sha,
        repair_rounds_used: rec.state.round,
        repair_commits: rec.state.repair_commits.clone(),
        binaries_linux: rec.state.binaries_linux.clone(),
        binaries_windows: rec.state.binaries_windows.clone(),
        installed_paths: rec.state.installed_paths.clone(),
        restart_required: rec.state.restart_required,
        integrated_ref: rec.state.integrated_ref.clone(),
        preserved_branch: rec.state.preserved_branch.clone(),
        cleaned_worktrees: rec.state.cleaned_worktrees.clone(),
        kept_worktrees: rec.state.kept_worktrees.clone(),
        diagnostics: rec.state.last_diagnostics.clone(),
        text: lines.join("\n"),
    }
}
