//! Read-only close evidence. Neither terminal output nor launch settings are inputs to readiness.
use std::{collections::HashSet, io::{ErrorKind, Read}, path::Path, sync::Mutex};

use super::{diff::MissionDiff, effective::{self, Observed}, tools::{Mission, Ready}, watch::{self, Settled}, worktree::Plan};
use crate::aether::workspace::{real_path, Runner, SystemRunner};
use crate::assistant::clean;
use crate::persistence::{verify_receipts::ReceiptRow, Memory};
use crate::verify::{baseline::Baseline, git::{head_id, is_commit_id}, integrity::{parse_name_status, Change, Kind}};

const MAX_FILES: usize = 12;

/// One linked session's most recent model observation. Effort from an older model
/// or a different acknowledgement is not evidence for that observation.
pub(super) fn observed_binding(events: &[crate::model::AgentEvent], id: &str,
    mut ack: Option<crate::terminal::gentle_extension::OrchestratorAck>) -> Option<Observed> {
    let latest = events.iter().filter(|e| e.session_id == id && crate::assistant::in_session_actor(e).is_none())
        .filter(|e| e.model.is_some()).max_by_key(|e| e.ts);
    let model = latest.and_then(|e| e.model.clone());
    let effort = latest.and_then(|e| e.effort.clone());
    if let Some(model) = &model {
        if let Some(ack) = ack.as_mut().filter(|ack| ack.model.as_deref() != Some(model.as_str())) {
            ack.thinking = None;
        }
    }
    Observed::from(model, effort, ack)
}

#[derive(Default)]
pub(super) struct Evidence {
    pub branch: Option<String>,
    pub diff: MissionDiff,
    pub complete: bool,
    pub operation: bool,
    pub hidden: bool,
    pub legacy_receipt: bool,
    pub comparison: Option<(String, u64, u64)>,
}

// Fixed, local Git queries only. The runner pins Git and bounds time and output. No index refresh,
// external diff driver, transport, submodule traversal, or filter program is needed for this report.
fn git(runner: &dyn Runner, path: &Path, args: &[&str]) -> Option<(i32, String)> {
    let args = ["--no-optional-locks", "--no-lazy-fetch", "--no-replace-objects", "-c", "protocol.allow=never", "-c", "core.quotePath=false"]
        .into_iter().chain(args.iter().copied()).map(str::to_owned).collect::<Vec<_>>();
    runner.run("git", &args, path).ok()
}

fn output(runner: &dyn Runner, path: &Path, args: &[&str]) -> Option<String> {
    git(runner, path, args).and_then(|(code, text)| (code == 0).then_some(text))
}

fn head(runner: &dyn Runner, path: &Path) -> Option<String> {
    head_id(output(runner, path, &["rev-parse", "--verify", "HEAD"])?.as_bytes()).ok()
}

fn branch(runner: &dyn Runner, path: &Path) -> Option<String> {
    let line = output(runner, path, &["symbolic-ref", "--quiet", "HEAD"])?;
    let name = line.trim_end_matches(['\r', '\n']).strip_prefix("refs/heads/")?;
    (!name.is_empty() && !name.chars().any(char::is_control)).then(|| name.to_owned())
}

fn comparison(runner: &dyn Runner, path: &Path, base: &str, head: &str) -> Option<(String, u64, u64)> {
    let base_ref = format!("refs/heads/{base}");
    let base_head = head_id(output(runner, path, &["show-ref", "--hash", "--verify", &base_ref])?.as_bytes()).ok()?;
    let range = format!("{base_head}...{head}");
    let counts = output(runner, path, &["rev-list", "--left-right", "--count", &range, "--"])?;
    let mut fields = counts.split_whitespace();
    let (behind, ahead) = (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
    fields.next().is_none().then(|| (base.to_owned(), ahead, behind))
}

fn mark_operation(runner: &dyn Runner, path: &Path, evidence: &mut Evidence) -> Option<()> {
    let dir = output(runner, path, &["rev-parse", "--absolute-git-dir"])?;
    let dir = Path::new(dir.trim_end_matches(['\r', '\n']));
    if !dir.is_absolute() || !std::fs::metadata(dir).ok()?.is_dir() { return None; }
    for marker in ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply", "sequencer", "BISECT_START"] {
        match std::fs::symlink_metadata(dir.join(marker)) {
            Ok(_) => evidence.operation = true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return None,
        }
    }
    // A worktree-writable legacy receipt cannot attest to a pass and could record a
    // later failure. Do not read it or let an older app receipt override it.
    match std::fs::symlink_metadata(dir.join("aether-last-verify.json")) {
        Ok(_) => evidence.legacy_receipt = true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(_) => return None,
    }
    Some(())
}

pub(super) fn capture(plan: &Plan) -> Evidence {
    let mut evidence = Evidence::default();
    evidence.complete = inspect(&SystemRunner, plan, &mut evidence).is_some();
    evidence
}

fn records(text: &str) -> Option<impl Iterator<Item = &str>> {
    (text.is_empty() || text.ends_with('\0')).then(|| text.split_terminator('\0'))
}

fn changes(text: &str) -> Option<Vec<Change>> {
    let count = records(text)?.count();
    let parsed = parse_name_status(text.as_bytes());
    (count == parsed.len() * 2).then_some(parsed)
}

fn setting(runner: &dyn Runner, path: &Path, args: &[&str], default: &'static str) -> Option<String> {
    match git(runner, path, args)? {
        (0, value) => Some(value.strip_suffix('\0')?.to_ascii_lowercase()),
        (1, value) if value.is_empty() => Some(default.into()),
        _ => None,
    }
}

fn blob_matches(bytes: &[u8], oid: &str) -> bool {
    use ring::digest::{Context, SHA1_FOR_LEGACY_USE_ONLY, SHA256};
    let mut digest = Context::new(if oid.len() == 40 { &SHA1_FOR_LEGACY_USE_ONLY } else { &SHA256 });
    digest.update(format!("blob {}\0", bytes.len()).as_bytes());
    digest.update(bytes);
    digest.finish().as_ref().iter().flat_map(|b| [b >> 4, b & 15])
        .map(|n| b"0123456789abcdef"[usize::from(n)])
        .eq(oid.bytes())
}

// Positive evidence does not depend on Git's stat cache. Read bounded regular files ourselves;
// the Git plumbing used beside this check never asks Git to convert worktree file content.
fn check_file(root: &Path, path: &str, mode: &str, oid: &str, filemode: bool, autocrlf: bool,
    explicit_eol: bool, budget: &mut u64) -> Option<Option<&'static str>> {
    use std::path::Component;
    if path.is_empty() || path.contains(['\\', ':']) { return None; }
    let mut parts = Path::new(path).components().peekable();
    let mut full = root.to_owned();
    let meta = loop {
        let Component::Normal(part) = parts.next()? else { return None; };
        if part.eq_ignore_ascii_case(".git") { return None; }
        full.push(part);
        let meta = match std::fs::symlink_metadata(&full) {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => return Some(Some("D")),
            Err(_) => return None,
        };
        if meta.file_type().is_symlink() { return None; }
        #[cfg(windows)]
        { use std::os::windows::fs::MetadataExt; if meta.file_attributes() & 0x400 != 0 { return None; } }
        if parts.peek().is_none() { break meta; }
        if !meta.is_dir() { return None; }
    };
    if !meta.is_file() || meta.len() > *budget { return None; }
    let _pins = crate::aether::project_state::pin_existing_path(full.parent()?)?;
    if !full.canonicalize().ok()?.starts_with(root.canonicalize().ok()?) { return None; }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    { use std::os::unix::fs::OpenOptionsExt; options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK); }
    #[cfg(windows)]
    { use std::os::windows::fs::OpenOptionsExt; options.share_mode(1).custom_flags(0x0020_0000); }
    let file = options.open(&full).ok()?;
    let opened = file.metadata().ok()?;
    if !opened.is_file() || opened.len() != meta.len() || opened.modified().ok()? != meta.modified().ok()? { return None; }
    #[cfg(windows)]
    { use std::os::windows::fs::MetadataExt; if opened.file_attributes() & 0x400 != 0 { return None; } }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if opened.dev() != meta.dev() || opened.ino() != meta.ino() { return None; }
        if filemode && (opened.mode() & 0o100 != 0) != (mode == "100755") { return Some(Some("M")); }
    }
    #[cfg(not(unix))]
    if filemode && mode == "100755" { return None; }
    let mut bytes = Vec::new();
    (&file).take(meta.len() + 1).read_to_end(&mut bytes).ok()?;
    let after = file.metadata().ok()?;
    if bytes.len() as u64 != meta.len() || after.modified().ok()? != opened.modified().ok()? { return None; }
    *budget -= bytes.len() as u64;
    let has_crlf = bytes.windows(2).any(|pair| pair == b"\r\n");
    if explicit_eol && has_crlf { return None; }
    if blob_matches(&bytes, oid) { return Some(None); }
    if autocrlf && has_crlf {
        // Prove only the ordinary auto-CRLF case: no explicit EOL rules or binary/ambiguous
        // content, and the normalized bytes must match the index object exactly.
        if !bytes.iter().all(|b| b.is_ascii_graphic() || matches!(*b, b' ' | b'\t' | b'\n' | b'\r'))
            || bytes.iter().enumerate().any(|(i, b)| *b == b'\r' && bytes.get(i + 1) != Some(&b'\n')) { return None; }
        bytes.retain(|b| *b != b'\r');
        if blob_matches(&bytes, oid) { return Some(None); }
    }
    Some(Some("M"))
}

pub(super) fn inspect(runner: &dyn Runner, plan: &Plan, evidence: &mut Evidence) -> Option<()> {
    let path = &plan.path;
    let root = output(runner, path, &["rev-parse", "--show-toplevel"])?;
    if real_path(Path::new(root.trim_end_matches(['\r', '\n']))).ok()? != real_path(path).ok()? { return None; }
    evidence.branch = branch(runner, path);
    let commit = head(runner, path)?;
    evidence.diff.head = Some(commit.clone());
    if !is_commit_id(&plan.commit_base) { return None; }
    if commit != plan.commit_base {
        let changes = output(runner, path, &["diff", "--name-status", "-z", "--no-renames", "--no-ext-diff", "--no-textconv", "--ignore-submodules=none", &plan.commit_base, &commit, "--"])?;
        evidence.diff.committed = self::changes(&changes)?;
    }
    mark_operation(runner, path, evidence)?;
    let index = output(runner, path, &["ls-files", "-v", "--stage", "-z"])?;
    let staged = output(runner, path, &["diff-index", "--cached", "--ita-visible-in-index", "--name-status", "-z", "--no-renames", "--no-ext-diff", "--no-textconv", "--ignore-submodules=none", &commit, "--"])?;
    evidence.diff.uncommitted.extend(changes(&staged)?.into_iter().map(|change| {
        let status = match change.kind { Kind::Added => "A", Kind::Deleted => "D", _ => "M" };
        (change.path, status.into())
    }));
    let untracked = output(runner, path, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    evidence.diff.uncommitted.extend(records(&untracked)?.map(|name| (name.to_owned(), "?".into())));
    let autocrlf = match setting(runner, path, &["config", "--null", "--get", "core.autocrlf"], "false")?.as_str() {
        "true" | "yes" | "on" | "1" | "input" => true,
        "false" | "no" | "off" | "0" => false,
        _ => return None,
    };
    let filemode = match setting(runner, path, &["config", "--null", "--type=bool", "--get", "core.filemode"], "true")?.as_str() {
        "true" => true,
        "false" => false,
        _ => return None,
    };
    let mut budget = 64 * 1024 * 1024;
    let entries = records(&index)?.collect::<Vec<_>>();
    for batch in entries.chunks(32) {
        let mut files = Vec::new();
        for record in batch {
            let (meta, name) = record.split_once('\t')?;
            let mut fields = meta.split(' ');
            let (tag, mode, oid, stage) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?);
            if fields.next().is_some() || oid.len() != commit.len() || !is_commit_id(oid) { return None; }
            // Unmerged, hidden, symlink and gitlink entries cannot attest a clean worktree.
            if tag != "H" || !matches!(mode, "100644" | "100755") || stage != "0" {
                evidence.hidden = true;
                continue;
            }
            files.push((name, mode, oid));
        }
        if files.is_empty() { continue; }
        let mut args = vec!["check-attr", "--all", "-z", "--"];
        args.extend(files.iter().map(|(name, _, _)| *name));
        let attrs = output(runner, path, &args)?;
        let fields = records(&attrs)?.collect::<Vec<_>>();
        if fields.len() % 3 != 0 { return None; }
        let mut explicit_eol = HashSet::new();
        for row in fields.chunks_exact(3) {
            if !files.iter().any(|(name, _, _)| *name == row[0]) { return None; }
            match row[1] {
                "filter" | "ident" | "working-tree-encoding" => return None,
                "text" | "crlf" | "eol" => { explicit_eol.insert(row[0]); }
                _ => (),
            }
        }
        for (name, mode, oid) in files {
            if let Some(kind) = check_file(path, name, mode, oid, filemode, autocrlf, explicit_eol.contains(name), &mut budget)? {
                evidence.diff.uncommitted.push((name.to_owned(), kind.into()));
            }
        }
    }
    if output(runner, path, &["ls-files", "-v", "--stage", "-z"])? != index
        || output(runner, path, &["ls-files", "--others", "--exclude-standard", "-z"])? != untracked { return None; }
    mark_operation(runner, path, evidence)?;
    evidence.comparison = plan.source_branch.as_deref().filter(|base| *base != plan.branch.as_str())
        .and_then(|base| comparison(runner, path, base, &commit));
    // Do not combine the status/diff of one HEAD with the identity of another.
    if head(runner, path).as_deref() != Some(commit.as_str()) || branch(runner, path) != evidence.branch {
        evidence.diff.head = None;
        evidence.branch = None;
        return None;
    }
    Some(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verification { Unknown, Passed(&'static str), Failed(&'static str) }

// Only source-defined strings reach the report. Even a valid verifier command may have
// secret-bearing arguments (including test names); stored masking is not a display contract.
fn command_label(command: &str) -> &'static str {
    use crate::verify::allowlist::Program;
    let Ok(checked) = crate::verify::allowlist::check(command) else { return "comando no mostrado"; };
    let label = match checked.program {
        Program::Cargo => "cargo test",
        Program::Node => "node --test",
        Program::Npm => "npm test",
        Program::Pnpm => "pnpm test",
        Program::Pytest => "pytest",
        Program::Go => "go test",
        Program::Dotnet => "dotnet test",
    };
    if checked.display() == label { return label; }
    match checked.program {
        Program::Cargo => "cargo test (argumentos omitidos)",
        Program::Node => "node --test (argumentos omitidos)",
        Program::Npm => "npm test (argumentos omitidos)",
        Program::Pnpm => "pnpm test (argumentos omitidos)",
        Program::Pytest => "pytest (argumentos omitidos)",
        Program::Go => "go test (argumentos omitidos)",
        Program::Dotnet => "dotnet test (argumentos omitidos)",
    }
}

pub(super) fn receipt_verdict(row: &ReceiptRow, project: &str, head: &str) -> Verification {
    use crate::persistence::verify_receipts::masked_project;
    let keys = crate::aether::receipt_path_keys(Path::new(project));
    if !is_commit_id(head) || row.head.as_deref() != Some(head) || row.source.kind != "verify_run"
        || row.command.trim().is_empty() || row.integrity.split(';').any(|part| part == "partial=true")
        || !keys.iter().any(|key| masked_project(key) == row.project)
        || !crate::aether::matches_tree_fingerprint(&keys, row, &Baseline { head: Some(head.to_owned()), ..Baseline::default() })
    { return Verification::Unknown; }
    match row.verdict.as_str() {
        "passed" => Verification::Passed(command_label(&row.command)),
        "failed" | "timeout" => Verification::Failed(command_label(&row.command)),
        _ => Verification::Unknown,
    }
}

pub(super) fn verification(memory: Option<&Memory>, plan: &Plan, evidence: &Evidence) -> Verification {
    let Some((memory, head)) = memory.zip(evidence.diff.head.as_deref()) else { return Verification::Unknown; };
    let project = plan.path.to_string_lossy();
    // Find the latest verifier record across Radar's equivalent path spellings.
    // A hidden/deleted agent's receipt is not surfaced and must not expose an older pass.
    let mut seen = HashSet::new();
    let mut latest = None;
    for key in crate::aether::receipt_path_keys(&plan.path) {
        if !seen.insert(crate::persistence::verify_receipts::masked_project(&key)) { continue; }
        match memory.verify_receipt_last_for_project(&key) {
            Ok(Some(row)) if latest.as_ref().is_none_or(|old: &ReceiptRow| (row.created_ms, row.id) > (old.created_ms, old.id)) => latest = Some(row),
            Ok(_) => (),
            Err(_) => return Verification::Unknown,
        }
    }
    latest.filter(|row| !memory.is_agent_hidden(&row.session_id))
        .map(|row| receipt_verdict(&row, &project, head)).unwrap_or(Verification::Unknown)
}

/// `/discard` may record the status before the active watcher emits its first close report.
pub(super) fn awaiting_close(mission: &Mission) -> bool {
    mission.settled.is_none() || (mission.discarded && mission.settled_ms.is_none())
}

/// The watcher calls this for each terminal disposition, before emitting its final Say.
/// Lock stops before missions, as the approved-stop paths do. A replaced watcher cannot
/// close the new watcher's mission or change its inbox state.
pub(super) struct Finish<'a> {
    pub missions: &'a Mutex<Vec<Mission>>,
    pub stops: &'a Mutex<HashSet<String>>,
    pub id: &'a str,
    pub hosted: &'a str,
    pub memory: Option<&'a Memory>,
}

impl Finish<'_> {
    pub(super) fn report(self, why: String, failed: bool, verdict: Option<&Settled>,
        binding: Option<(&str, &Observed)>, approved: &effective::Approved) -> Option<String> {
        let (plan, why, failed, merged, discarded) = {
            let mut stops = self.stops.lock().unwrap();
            let mut missions = self.missions.lock().unwrap();
            let mission = missions.iter_mut().find(|m| m.request.id == self.id && m.hosted == self.hosted && awaiting_close(m))?;
            let stopped = stops.remove(self.hosted);
            let why = if mission.discarded { "descartada con /discard".to_owned() }
                else if stopped { watch::describe_user_stop(verdict) } else { why };
            let failed = failed || stopped;
            mission.settled = Some(why.clone());
            mission.settled_ms = Some(crate::collector::now_ms());
            if failed { mission.failed = Some(why.clone()); }
            (mission.request.plan.clone(), why, failed, mission.merged.is_some(), mission.discarded)
        };
        let binding = binding.filter(|(id, _)| !self.memory.is_some_and(|mem| mem.is_agent_hidden(id))).map(|(_, seen)| seen);
        let mut report = close(&plan, self.memory, &why, binding, merged, discarded, failed);
        let mut missions = self.missions.lock().unwrap();
        let mission = missions.iter_mut().find(|m| m.request.id == self.id && m.hosted == self.hosted)?;
        if discarded != mission.discarded || merged != mission.merged.is_some() {
            // Do not report a stale yes if a user action finished while Git was being read.
            report = Report::new(&plan.slug, &why, binding, &Evidence::default(), Verification::Unknown,
                Some(if mission.discarded { "misión descartada por el usuario" } else { "rama ya integrada por el usuario" }),
                &plan.commit_base, &plan.branch);
        }
        mission.ready = report.ready.map(|(base, ahead, behind)| Ready { base, ahead, behind, files: report.files });
        let comparison = effective::sentence(approved, binding);
        if !comparison.is_empty() { report.text.push(' '); report.text.push_str(&comparison); }
        if let Some(detail) = report.detail { report.text.push(' '); report.text.push_str(&detail); }
        if !plan.is_folder() && !mission.discarded && mission.merged.is_none() {
            report.text.push_str(" Nada se integró en tu árbol.");
        }
        Some(report.text)
    }
}

/// Captures only the retained mission worktree, never the source checkout. `restriction`
/// is set by the watcher for interruptions or a branch already merged/discarded by the user.
pub(super) fn close(plan: &Plan, memory: Option<&Memory>, observed_end: &str, binding: Option<&Observed>,
    merged: bool, discarded: bool, interrupted: bool) -> Report {
    let restriction = if discarded { Some("misión descartada por el usuario") }
        else if merged { Some("rama ya integrada por el usuario") }
        else if plan.is_folder() { Some("misión sin worktree Git") }
        else if interrupted { Some("la vigilancia de la misión se interrumpió") }
        else { None };
    let evidence = if discarded || plan.is_folder() { Evidence::default() } else { capture(plan) };
    let verification = verification(memory, plan, &evidence);
    Report::new(&plan.slug, observed_end, binding, &evidence, verification, restriction, &plan.commit_base, &plan.branch)
}

pub(super) struct Report {
    pub text: String,
    pub ready: Option<(String, u64, u64)>,
    pub files: Vec<String>,
    detail: Option<String>,
}

impl Report {
    pub(super) fn new(slug: &str, observed_end: &str, binding: Option<&Observed>, evidence: &Evidence,
        verification: Verification, restriction: Option<&str>, base: &str, expected_branch: &str) -> Self {
        let field = |value: Option<&str>, max| value.map(|s| clean(s, max)).filter(|s| !s.is_empty()).unwrap_or_else(|| "desconocido".into());
        let model = field(binding.and_then(|b| b.model.as_deref()), 80);
        let effort = field(binding.and_then(|b| b.effort.as_deref()), 24);
        let branch = field(evidence.branch.as_deref(), 120);
        let observed_head = evidence.diff.head.as_deref().filter(|id| is_commit_id(id));
        let head = observed_head.unwrap_or("desconocido");
        let observed_files = &evidence.diff;
        let mut files = observed_files.committed.iter().map(|c| &c.path)
            .chain(observed_files.uncommitted.iter().map(|(p, _)| p)).collect::<Vec<_>>();
        files.sort_unstable();
        files.dedup();
        let clipped = files.len() > MAX_FILES || observed_files.truncated || !evidence.complete;
        let files = files.into_iter().take(MAX_FILES).map(|path| clean(path, 140)).collect::<Vec<_>>();
        let paths = match (files.is_empty(), clipped) {
            (true, true) => "no disponibles".into(),
            (true, false) => "ninguno".into(),
            (false, true) => format!("{} (lista incompleta)", files.join(", ")),
            (false, false) => files.join(", "),
        };
        let verification = if evidence.complete && !observed_files.truncated && !evidence.operation && !evidence.hidden
            && !evidence.legacy_receipt && observed_head.is_some() && observed_files.uncommitted.is_empty() { verification } else { Verification::Unknown };
        let checked = match verification {
            Verification::Unknown => "no verificada".into(),
            Verification::Passed(command) => format!("aprobada para este HEAD ({command})"),
            Verification::Failed(command) => format!("fallida para este HEAD ({command})"),
        };
        let reason = if restriction.is_some() { restriction }
            else if !evidence.complete || observed_files.truncated { Some("lectura Git incompleta") }
            else if evidence.operation { Some("hay una operación Git en curso") }
            else if evidence.branch.as_deref() != Some(expected_branch) { Some("no se observó la rama de la misión en su worktree") }
            else if evidence.hidden { Some("hay archivos omitidos por el índice o submódulos no inspeccionados") }
            else if !observed_files.uncommitted.is_empty() { Some("hay cambios sin commitear") }
            else if observed_files.head.as_deref() == Some(base) || observed_files.is_empty() { Some("no hay cambios que integrar") }
            else if evidence.comparison.is_none() { Some("no se pudo comparar con la rama base") }
            else if evidence.comparison.as_ref().is_some_and(|(_, ahead, _)| *ahead == 0) { Some("la rama base ya contiene estos commits") }
            else if evidence.legacy_receipt { Some("hay un recibo local cuya procedencia no se puede comprobar") }
            else if matches!(verification, Verification::Failed(_)) { Some("falló la verificación de este HEAD") }
            else if verification == Verification::Unknown { Some("sin verificación aplicable al HEAD") }
            else { None };
        let ready = reason.is_none().then(|| evidence.comparison.clone()).flatten();
        let readiness = match &ready {
            Some((base, ahead, behind)) => format!("sí (árbol limpio; {ahead} commit(s) por delante y {behind} por detrás de {})", clean(base, 120)),
            None => format!("no ({})", reason.unwrap_or("evidencia incompleta")),
        };
        let slug = clean(slug, 80);
        let observed_end = clean(observed_end, 180);
        let text = format!("Misión «{slug}»: {observed_end}. Modelo enlazado: {model}; esfuerzo enlazado: {effort}. Rama: {branch}; HEAD: {head}. Archivos cambiados: {paths}. Verificación: {checked}. RAMA LISTA PARA INTEGRAR: {readiness}.");
        // Keep the existing change counts and classifications, but only from the same
        // complete evidence used above. A partial read cannot prove an unchanged tree.
        let unchanged = observed_head == Some(base) && observed_files.is_empty();
        let detail = if evidence.complete && !observed_files.truncated && !evidence.hidden && !evidence.operation
            && (unchanged || !observed_files.is_empty()) {
            let mut detail = clean(&super::diff::summary(observed_files, base, MAX_FILES), 2_200);
            if unchanged {
                detail.push_str(" El worktree no tiene commits nuevos ni diff; no hay resultado que revisar ni integrar.");
            } else if !observed_files.uncommitted.is_empty() {
                let count = observed_files.uncommitted.iter().map(|(path, _)| path).collect::<HashSet<_>>().len();
                detail.push_str(&format!(" Cambios sin commitear: {count}."));
            } else if ready.is_none() && evidence.branch.as_deref() == Some(expected_branch) {
                if let Some((base, ahead, behind)) = &evidence.comparison {
                    detail.push_str(&format!(" Árbol limpio; {ahead} commit(s) por delante y {behind} por detrás de {}.", clean(base, 120)));
                }
            }
            Some(detail)
        } else { None };
        Self { text, ready, files, detail }
    }
}
