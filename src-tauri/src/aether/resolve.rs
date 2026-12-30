//! The typed integrator: snapshot the two parents, resolve only in a new worktree, then register only a checked tip.
//! The model's existing `resolve_worktree_conflicts` remains a separate tool: it does not certify a resolution.
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::dispatch::{router, tools, worktree};
use crate::assistant::actions::launch;
use super::{background, first_task, looks_like_question, record_turn, Aether, AetherEvent, ConfirmPart, Op, ToolOutcome};
use crate::assistant::actions::{targets, Terminals};
use crate::assistant::{clean, redact};
use crate::collector::now_ms;
use crate::terminal::protocol::LaunchOptions;
use crate::aether::workspace::Runner;

mod live;
pub(super) use live::{StopRequest, STOP_AUDIT};
use live::{Active, CHECKING, RESOLVING, VERIFYING, WAITING};
pub(super) const STOP: &str = live::STOP;
pub(super) const STATUS: &str = live::STATUS;
pub(super) const PROMPT: &str = live::PROMPT;

pub(super) const TOOL: &str = "resolve_mission";
/// Said by everything that needs a mission's branch when the mission worked directly on a folder.
pub(super) const NO_WORKTREE: &str = "misión sin worktree Git: no hay rama que integrar";
pub(super) const AUDIT: &str = "aether_resolve_mission";
const TASK: &str = "Resuelve el merge en este worktree aislado: conserva la intención de ambos lados. Si no puedes combinarlos sin perder trabajo, no elijas un lado ni hagas el commit de merge: explica qué decisión necesita la persona. Si conservas el trabajo de otra forma, declara cada excepción con dos trailers del commit: Aether-Drop: lado ruta y Aether-Drop-Reason: lado ruta | explicación (lado: mision o base). No declares ambos lados de un archivo. Ejecuta verify.full de .aether/project.json (por ejemplo, con aether-worktrees verify) y solo si pasa haz el commit de merge. No hagas push ni cambies ninguna otra rama. Al terminar, deja la terminal en reposo.";

#[derive(Debug, Clone)]
pub(super) struct Request {
    original: String,
    slug: String,
    source: String,
    base: String,
    ancestor: String,
    files: Vec<String>,
    diff: String,
    mission: tools::MissionRequest,
}

impl Request {
    pub(super) fn target(&self) -> String { format!("{} | {}", self.mission.plan.repo.display(), self.slug) }
    fn program(&self) -> String {
        let model = launch::describe(&self.mission.launch);
        format!("{}{}", self.mission.label, if model.is_empty() { " (modelo predeterminado del programa)".into() } else { model })
    }
    pub(super) fn summary(&self) -> String {
        format!("resolver los conflictos de la misión «{}» con {} en [{}] con {}, en un worktree aislado y en segundo plano; comprobaré el commit antes de ofrecer /merge; no tocaré la base ni la rama original",
            self.slug, self.source, self.files.iter().map(|f| redact(f)).collect::<Vec<_>>().join(", "), self.program())
    }
    pub(super) fn details(&self) -> String { format!("\nTarea: {TASK}\nDiff de los archivos en conflicto:\n{}", self.diff) }
    pub(super) fn parts(&self) -> Vec<ConfirmPart> {
        vec![ConfirmPart::action(self.summary()), ConfirmPart::prompt(format!("Tarea para {}", self.program()), TASK), ConfirmPart::data("Diff de los archivos en conflicto", self.diff.clone())]
    }
}

#[derive(Default)]
pub(super) struct Integrators {
    completed: Mutex<Vec<Resolution>>,
    live: Mutex<Vec<Active>>,
}

struct Resolution { original: String, source_slug: String, id: String, slug: String, tip: String }

impl Integrators {
    pub(super) fn links(&self, id: &str) -> (Option<String>, Option<String>) {
        let rows = self.completed.lock().unwrap();
        (rows.iter().find(|r| r.id == id).map(|r| r.source_slug.clone()), rows.iter().rev().find(|r| r.original == id).map(|r| r.slug.clone()))
    }

    pub(super) fn changed(&self, id: &str, tip: &str) -> bool {
        self.completed.lock().unwrap().iter().any(|r| r.id == id && r.tip != tip)
    }
}

impl Aether {
    pub(super) fn active_integrators(&self) -> usize {
        self.background.running().iter().filter(|j| j.kind == AUDIT).count()
    }

    pub(super) fn resolve_mission(&self, call: &super::protocol::Call) -> ToolOutcome {
        match self.prepare_resolution(&call.text("mission")) {
            Ok(req) => self.ask_op(Op::ResolveMission(Box::new(req)), vec![]),
            Err(why) => self.refuse(TOOL, &why),
        }
    }

    fn prepare_resolution(&self, name: &str) -> Result<Request, String> {
        let m = self.mission_named(name)?;
        if m.discarded { return Err("la misión ya se descartó: su rama ya no existe".into()); }
        let p = &m.request.plan;
        if p.is_folder() { return Err(NO_WORKTREE.into()); }
        let source = p.source_branch.clone().ok_or("no sé de qué rama salió esta misión; no puedo comprobar sus conflictos")?;
        self.mission_repo_allowed(&p.repo)?;
        self.background.available(&p.repo.to_string_lossy(), now_ms())?;
        let r = &*self.runner;
        let tip = tip(r, &p.repo, &p.branch)?;
        let base = self::tip(r, &p.repo, &source)?;
        // The probe and the patch are made from object IDs, not mutable branch names. NUL separates Git paths.
        let files = conflict_paths(r, &p.repo, &tip, &base)?;
        if files.is_empty() { return Err(format!("no hay conflictos entre «{}» y «{source}»; usa /merge {}", p.slug, p.slug)); }
        let ancestor = git(r, &p.repo, &["merge-base", "--all", &tip, &base])?.trim().to_owned();
        if ancestor.split_whitespace().count() != 1 {
            return Err("hay más de un ancestro común; no puedo comprobar automáticamente qué líneas aportó cada lado".into());
        }
        let diff = format!("Misión:\n{}\nBase:\n{}", preview(&patch(r, &p.repo, &ancestor, &tip, &files)?), preview(&patch(r, &p.repo, &ancestor, &base, &files)?));
        let term = self.assistant.terminals().ok_or("no hay conexión con el host de terminales de Radar")?;
        if let Some(why) = term.spawn_refusal() { return Err(why.into()); }
        let programs = term.programs().map_err(|_| "no se pudo consultar los programas disponibles del host de terminales")?;
        let pick = router::choose("", TASK, &self.means(programs))?;
        let id = uuid::Uuid::new_v4().simple().to_string()[..6].to_owned();
        let preferred = worktree::slugify(&format!("resolve-{}", p.slug));
        let plan = worktree::plan_from_branch(r, &p.repo, &p.branch, &source, &preferred, &id).or_else(|e| {
            if !e.contains("ya existe la carpeta") { return Err(e); }
            let retry = worktree::slugify(&format!("resolve-{id}-{}", p.slug));
            worktree::plan_from_branch(r, &p.repo, &p.branch, &source, &retry, &id)
        })?;
        if plan.commit_base != tip { return Err("la rama de la misión cambió; vuelve a pedir /resolve".into()); }
        let mission = tools::MissionRequest { id, plan, program: pick.program, label: pick.label, reason: pick.reason,
            web_policy: crate::aether::mission_web::Policy::No,
            task: TASK.into(), note: None, launch: LaunchOptions::default(), recommended: None, in_words: false, motive: None, shared_images: Vec::new() };
        Ok(Request { original: m.request.id, slug: p.slug.clone(), source, base, ancestor, files, diff, mission })
    }

    pub(super) fn start_integrator(&self, req: Request, ran: &mut bool) -> String {
        let epoch = self.mission_epoch.load(std::sync::atomic::Ordering::SeqCst);
        let result = (|| {
            let engine = self.engine().ok_or("el motor de Aether no está disponible")?;
            let term = self.assistant.terminals().ok_or("no hay conexión con el host de terminales de Radar")?;
            self.resolve_still_current(&req)?;
            if self.cloud_git_only(&req.mission.plan.repo) { return Err(super::cloud_policy::CLOUD_ALTERNATIVE.to_owned()); }
            let (conversation, origin) = (self.conversation_key(), self.origin());
            let ticket = self.background.start(AUDIT, &req.mission.plan.repo.to_string_lossy(), &format!("integrador de «{}»", req.slug), now_ms(), origin.chat_id())?;
            let (memory, audit) = self.admit_op(&Op::ResolveMission(Box::new(req.clone())), true)?;
            let row = (memory.clone(), audit.clone());
            let active = Active::new(&req);
            self.integrators.add(&active);
            if epoch != self.mission_epoch.load(std::sync::atomic::Ordering::SeqCst) { self.stop_integrators(); }
            let id = active.id.clone();
            self.update_integrator(&active, "preparando worktree", None, &ticket);
            std::thread::Builder::new().name("aether-integrator".into()).spawn(move || {
                let outcome = engine.run_integrator(&req, &*term, &ticket, &active);
                let accepted = engine.integrators.seal(&active.id);
                let (phase, status, text) = match (accepted, outcome) {
                    (true, Ok((commit, diff, declarations))) => {
                        engine.integrators.completed.lock().unwrap().push(Resolution { original: req.original.clone(), source_slug: req.slug.clone(), id: req.mission.id.clone(), slug: req.mission.plan.slug.clone(), tip: commit });
                        engine.missions.lock().unwrap().push(tools::Mission { request: req.mission.clone(), hosted: String::new(), started_ms: now_ms(), settled: Some("resolución comprobada por Aether".into()), failed: None, merged: None, discarded: false, settled_ms: Some(now_ms()), ready: None });
                        ("listo", "ok", format!("Integrador «{}»: listo. Nada se integró en tu árbol; usa /merge {}.{declarations}\nDiff de los archivos en conflicto:\n{diff}", req.slug, req.mission.plan.slug))
                    }
                    (false, _) => ("detenido", "stopped", format!("Integrador «{}»: detenido. No integré nada ni toqué la base o la rama original. El trabajo aislado se conserva.", req.slug)),
                    (true, Err(why)) => {
                        let phase = if why.starts_with("necesita tu decisión") { "necesita tu decisión" } else { "falló" };
                        (phase, "failed", format!("Integrador «{}»: {why}. No ofrecí integrar esa rama.\nDiff de los lados en conflicto:\n{}", req.slug, req.diff))
                    }
                };
                let _ = memory.audit_update_status(&audit, status);
                live::record_end(&memory, &active, status);
                engine.update_integrator(&active, phase, None, &ticket);
                engine.integrators.remove(&active.id);
                drop(ticket);
                let me = std::sync::Arc::downgrade(&engine);
                // One the user asked to stop leaves nothing to go on with, also when its terminal did not obey.
                let output = (!active.unwanted()).then_some("");
                if engine.conversation_key() != conversation {
                    // Another chat is open, or `/compact` gave this one a new name.
                    return Aether::arrive(&me, &engine.sink, &memory, &origin, text, output);
                }
                let _ = record_turn(&memory, conversation.as_ref(), "aether", &text, now_ms());
                engine.emit(AetherEvent::IntegratorResult { text: text.clone() });
                if let Some(output) = output { Aether::follow(&me, &origin, &text, output); }
            }).map_err(|_| {
                self.integrators.remove(&id);
                let _ = row.0.audit_update_status(&row.1, "failed");
                "no pude abrir el hilo del integrador"
            })?;
            *ran = true;
            Ok::<_, String>("Empecé el integrador en segundo plano. Puedes seguir usando el chat; te aviso cuando termine.".into())
        })();
        result.unwrap_or_else(|why| format!("No pude hacerlo: {why}"))
    }

    fn resolve_still_current(&self, req: &Request) -> Result<(), String> {
        let original = self.mission_named(&req.original)?;
        let p = &req.mission.plan;
        self.mission_repo_allowed(&p.repo)?;
        if original.discarded || tip(&*self.runner, &p.repo, &original.request.plan.branch)? != p.commit_base
            || tip(&*self.runner, &p.repo, &req.source)? != req.base {
            return Err("la base o la rama original cambió; vuelve a pedir /resolve".into());
        }
        Ok(())
    }

    fn run_integrator(&self, req: &Request, term: &dyn Terminals, ticket: &background::Ticket, active: &Active) -> Result<(String, String, String), String> {
        active.check_stop()?;
        let p = &req.mission.plan;
        let wt = &p.path;
        let r = &*self.runner;
        worktree::create(r, p)?;
        active.check_stop()?;
        let (code, _) = run(r, wt, &["merge", "--no-commit", "--no-ff", &req.base])?;
        let unmerged = git(r, wt, &["diff", "--name-only", "--diff-filter=U", "-z"])?;
        if code != 1 || paths(&unmerged) != req.files {
            return Err("no se reprodujeron los conflictos de la tarjeta en el worktree aislado".into());
        }
        let folder = wt.to_string_lossy();
        self.assistant.memory().ok_or("sin registro para mantener oculto el integrador")?.mark_integrator_folder(&folder, now_ms())?;
        self.assistant.hide_integrator_folder(&folder);
        active.check_stop()?;
        let hosted = self.spawn_mission_terminal(&req.mission)?;
        self.update_integrator(active, RESOLVING, Some(&hosted), ticket);
        let result = self.wait_for_integrator(req, term, &hosted, active, ticket);
        // Freeze the isolated agent before examining the branch. A failed kill of a live terminal cannot certify it.
        self.close_integrator_terminal(term, &hosted, active, ticket)?;
        result?;
        active.check_stop()?;
        self.update_integrator(active, CHECKING, None, ticket);
        self.resolve_still_current(req)?;
        let commit = tip(r, wt, &p.branch)?;
        if commit == p.commit_base {
            let last = live::tail(term, &hosted).join("\n");
            return Err(format!("necesita tu decisión: no hay commit de merge; revisa el worktree {}\nÚltima salida del integrador (no verificada):\n{last}", redact(&wt.to_string_lossy())));
        }
        let diff = format!("Respecto de la base:\n{}\nRespecto de la misión:\n{}", preview(&patch(r, wt, &req.base, &commit, &req.files)?), preview(&patch(r, wt, &p.commit_base, &commit, &req.files)?));
        let declarations = verify_resolution(r, req, &commit).map_err(|why| format!("{why}\nDiff del commit rechazado:\n{diff}"))?;
        self.resolve_still_current(req)?;
        Ok((commit, diff, declarations))
    }

    fn wait_for_integrator(&self, req: &Request, term: &dyn Terminals, hosted: &str, active: &Active, ticket: &background::Ticket) -> Result<(), String> {
        use aether_worktrees::config;
        let mut commands = vec!["aether-worktrees verify".into(), "aether-worktrees verify --full".into()];
        if let Ok(cfg) = config::load(&req.mission.plan.path) {
            commands.extend(cfg.verify.full.unwrap_or_default().into_iter().map(|step| step.argv.join(" ")));
        }
        let pace = first_task::Pace::of(self.task_wait);
        let settle = *self.settle.lock().unwrap();
        let start = Instant::now();
        let started_ms = now_ms();
        let mut submitted = None;
        let mut waiting_since: Option<Instant> = None;
        let mut waiting_for = Duration::ZERO;
        let mut hidden_sessions = std::collections::HashSet::new();
        let mut wrote = false;
        while start.elapsed() < Duration::from_millis(settle.max_ms) {
            std::thread::sleep(Duration::from_millis((settle.active_ms / 2).clamp(10, 500)));
            active.check_stop()?;
            let Ok(list) = term.list() else { continue };
            let Some(s) = list.iter().find(|s| s.id == hosted) else { return Err("la terminal aislada ya no está en el host".into()); };
            if let Some(id) = s.linked_session_id.as_ref().filter(|id| !hidden_sessions.contains(*id)) {
                self.assistant.hide_integrator_session(id);
                if self.assistant.memory().is_some_and(|m| m.mark_integrator_session(id, now_ms()).is_ok()) {
                    hidden_sessions.insert(id.clone());
                }
            }
            if !s.alive { return if submitted.is_some() { Ok(()) } else { Err("la terminal se cerró antes de entregar la tarea".into()) }; }
            let tail = term.tail(hosted, first_task::SCREEN_LINES).unwrap_or_default();
            let owner = targets(&list).into_iter().find(|t| t.hosted_id == hosted).and_then(|t| t.owner);
            let folder = req.mission.plan.path.to_string_lossy();
            let events = self.assistant.integrator_events(&folder, s.linked_session_id.as_deref());
            if let Some(model) = owner.as_ref().and_then(|o| events.iter().rev().filter(|e| e.session_id == o.session_id).find_map(|e| e.model.as_deref())) {
                self.note_integrator_model(active, model);
            }
            if looks_like_question(&tail) || owner.as_ref().is_some_and(|o| crate::assistant::waiting_sessions(&events).contains(&o.session_id)) {
                self.update_integrator(active, WAITING, None, ticket);
                if waiting_since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(600) {
                    return Err("agoté la espera del aviso de confianza o permiso".into());
                }
                continue;
            }
            if let Some(since) = waiting_since.take() { waiting_for += since.elapsed(); }
            let phase = if live::verifying(&events, s, &commands, started_ms) { VERIFYING } else { RESOLVING };
            self.update_integrator(active, phase, None, ticket);
            let idle = s.idle_ms.unwrap_or_default();
            if let Some(sent) = submitted {
                if idle >= settle.idle_ms && Instant::now().duration_since(sent) >= Duration::from_millis(settle.idle_ms) { return Ok(()); }
                continue;
            }
            if start.elapsed().saturating_sub(waiting_for) >= self.task_wait { return Err("el agente no estuvo listo a tiempo; no le pasé la tarea".into()); }
            let Some(owner) = owner else { continue };
            if idle < 1_500 || !tail.iter().any(|line| !line.trim().is_empty()) { continue; }
            if first_task::declares_ready(&s.program, &tail) == Some(false) && start.elapsed() < pace.declared { continue; }
            active.check_stop()?;
            if wrote {
                // A dialog interrupted the first submit after typing. Do not replay the text or answer it for the user.
                if self.runner.run("git", &["rev-parse".into(), "HEAD".into()], &req.mission.plan.path).is_ok_and(|(code, out)| code == 0 && out.trim() != req.mission.plan.commit_base) {
                    submitted = Some(Instant::now());
                }
                continue;
            }
            let at = now_ms();
            let drawn = term.screen(hosted).ok();
            term.write_guarded(hosted, req.mission.task.as_bytes(), &owner).map_err(|e| e.message)?;
            wrote = true;
            let owner_id = owner.session_id.clone();
            let asks = |screen: &[String]| looks_like_question(screen)
                || crate::assistant::waiting_sessions(&self.assistant.integrator_events(&folder, s.linked_session_id.as_deref())).contains(&owner_id);
            let delivery = first_task::submit(term, &self.assistant, hosted, s, owner, &req.mission.task, &tail, drawn.as_deref(), at, pace, &asks, &|| active.stopped(), &mut || submitted = Some(Instant::now()));
            if delivery == first_task::Delivery::Question {
                waiting_since = Some(Instant::now());
                self.update_integrator(active, WAITING, None, ticket);
                continue;
            }
            if !delivery.sent() { return Err(delivery.report(&req.mission.label)); }
        }
        Err("el integrador agotó su tiempo de espera".into())
    }
}

fn run(r: &dyn Runner, dir: &Path, args: &[&str]) -> Result<(i32, String), String> {
    r.run("git", &args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(), dir)
}

fn git(r: &dyn Runner, dir: &Path, args: &[&str]) -> Result<String, String> {
    let (code, out) = run(r, dir, args)?;
    if code == 0 { Ok(out) } else { Err(format!("git {} falló: {}", args[0], clean(&redact(out.trim()), 160))) }
}

fn tip(r: &dyn Runner, repo: &Path, branch: &str) -> Result<String, String> {
    Ok(git(r, repo, &["rev-parse", "--verify", &format!("refs/heads/{branch}^{{commit}}")])?.trim().to_owned())
}

fn paths(s: &str) -> Vec<String> {
    let mut files = s.split('\0').take_while(|s| !s.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    files.sort();
    files.dedup();
    files
}

fn conflict_paths(r: &dyn Runner, repo: &Path, tip: &str, base: &str) -> Result<Vec<String>, String> {
    let (status, out) = run(r, repo, &["merge-tree", "--write-tree", "--name-only", "-z", tip, base])?;
    match status {
        0 => Ok(vec![]),
        1 => {
            let files = paths(out.split_once('\0').map_or("", |(_, paths)| paths));
            if files.is_empty() { Err("Git no identificó los archivos en conflicto".into()) } else { Ok(files) }
        }
        _ => Err("no pude comprobar los conflictos con git merge-tree".into()),
    }
}

fn patch(r: &dyn Runner, repo: &Path, from: &str, to: &str, files: &[String]) -> Result<String, String> {
    let mut args = vec!["--literal-pathspecs", "diff", "--no-ext-diff", "--no-textconv", "--no-renames", "--no-color", "--diff-algorithm=myers", "--no-indent-heuristic", "--unified=0", from, to, "--"];
    args.extend(files.iter().map(String::as_str));
    git(r, repo, &args)
}

fn preview(diff: &str) -> String {
    let masked = redact(diff);
    if masked.trim().is_empty() { return "(sin cambios)".into(); }
    let bounded = masked.chars().take(3_000).collect::<String>();
    if bounded.len() < masked.len() { format!("{bounded}\n(diff recortado)") } else { bounded }
}

fn verify_resolution(r: &dyn Runner, req: &Request, commit: &str) -> Result<String, String> {
    let p = &req.mission.plan;
    let wt = &p.path;
    let parents = git(r, wt, &["show", "-s", "--format=%P", commit])?;
    if parents.trim() != format!("{} {}", p.commit_base, req.base) {
        return Err("rechacé el commit: sus padres no son exactamente la punta original y la base de la tarjeta".into());
    }
    check_markers(r, req, commit)?;
    let waivers = drop_waivers(r, wt, commit, &req.files)?;
    let mut dropped = vec![];
    for file in &req.files {
        let shown = || redact(file);
        let entry = git(r, wt, &["--literal-pathspecs", "ls-tree", "-z", commit, "--", file])?;
        if !entry.is_empty() && !(entry.starts_with("100644 blob ") || entry.starts_with("100755 blob ")) {
            return Err(format!("rechacé el commit: {} no es un archivo de texto regular", shown()));
        }
        // Compare like with like: an unchanged occurrence elsewhere in the file cannot replace an added line.
        let resolved = patch(r, wt, &req.ancestor, commit, std::slice::from_ref(file))?;
        let have = additions(&resolved, file)?;
        for (side, rev) in [("mision", &p.commit_base), ("base", &req.base)] {
            let delta = patch(r, wt, &req.ancestor, rev, std::slice::from_ref(file))?;
            let wanted = additions(&delta, file)?;
            if waivers.contains(&(side, file.as_str())) { dropped.push(format!("{side}: {}", shown())); }
            else if wanted.into_iter().any(|(line, n)| have.get(line).copied().unwrap_or(0) < n) {
                return Err(format!("rechacé el commit: faltan líneas de {side} en {} sin declaración Aether-Drop", shown()));
            }
        }
    }
    Ok(if dropped.is_empty() { String::new() } else { format!(" Descartes declarados: {}.", dropped.join(", ")) })
}

fn additions<'a>(diff: &'a str, file: &str) -> Result<HashMap<&'a str, usize>, String> {
    let mut counts = HashMap::new();
    let mut in_hunk = false;
    for line in diff.lines() {
        if line.starts_with("Binary files ") { return Err(format!("no puedo comprobar el archivo binario {}", redact(file))); }
        if line.starts_with("@@ ") { in_hunk = true; }
        if let Some(added) = line.strip_prefix('+').filter(|_| in_hunk) { *counts.entry(added).or_default() += 1; }
    }
    Ok(counts)
}

fn drop_waivers<'a>(r: &dyn Runner, wt: &Path, commit: &str, files: &'a [String]) -> Result<Vec<(&'static str, &'a str)>, String> {
    let drops = git(r, wt, &["show", "-s", "--format=%(trailers:key=Aether-Drop,valueonly)", commit])?;
    if drops.trim().is_empty() { return Ok(vec![]); }
    let reasons = git(r, wt, &["show", "-s", "--format=%(trailers:key=Aether-Drop-Reason,valueonly)", commit])?;
    let mut waivers = vec![];
    for drop in drops.lines().filter(|l| !l.is_empty()) {
        let Some((side, path)) = drop.split_once(' ') else { return Err("la declaración Aether-Drop debe indicar lado y archivo".into()); };
        let side = match side { "mision" => "mision", "base" => "base", _ => return Err("lado no válido en Aether-Drop; usa mision o base".into()) };
        let file = files.iter().find(|f| f.as_str() == path).ok_or("Aether-Drop debe indicar un archivo exacto en conflicto")?;
        if !reasons.lines().filter_map(|line| line.split_once(" | ")).any(|(key, why)| key == drop && !why.trim().is_empty()) {
            return Err(format!("falta una explicación Aether-Drop-Reason para {side} en {}", redact(file)));
        }
        if let Some((previous, _)) = waivers.iter().find(|(_, path)| *path == file.as_str()) {
            return Err(if *previous == side { format!("declaración Aether-Drop repetida para {}", redact(file)) }
                else { format!("se declararon descartados ambos lados de {}", redact(file)) });
        }
        waivers.push((side, file.as_str()));
    }
    Ok(waivers)
}

fn check_markers(r: &dyn Runner, req: &Request, commit: &str) -> Result<(), String> {
    let p = &req.mission.plan;
    let wt = &p.path;
    let mut files = req.files.clone();
    for parent in [&p.commit_base, &req.base] {
        let changed = git(r, wt, &["diff", "--name-only", "--no-renames", "-z", parent, commit, "--"])?;
        files.extend(paths(&changed));
    }
    files.sort();
    files.dedup();

    // Git grep reads the committed blobs (not the worktree), even if a binary blob contains marker bytes.
    // Include widths from the original conflict paths: a misplaced block may have been copied into a file
    // with a different attribute.
    let mut widths = std::collections::BTreeSet::new();
    for rev in [&p.commit_base[..], &req.base, commit] {
        // Keep command lines bounded on Windows when a merge also brought many non-conflicting files.
        for batch in files.chunks(16) {
            let source = format!("--source={rev}");
            let mut args = vec!["check-attr", "-z", &source, "conflict-marker-size", "--"];
            args.extend(batch.iter().map(String::as_str));
            let attrs = git(r, wt, &args)?;
            for field in attrs.split('\0').skip(2).step_by(3) {
                if let Some(width) = field.parse::<usize>().ok().filter(|w| *w > 0 && *w < 7) { widths.insert(width); }
            }
        }
    }
    let mut edges = vec!["<{7,}".to_owned(), ">{7,}".to_owned()];
    for w in widths { edges.extend([format!("<{{{w}}}"), format!(">{{{w}}}")]); }
    // A bare separator (like a Markdown setext underline) isn't a conflict marker. Opening or closing edges alone
    // are sufficient evidence, including an incomplete block left after an edit.
    let pattern = format!("^[[:blank:]]*({})([[:space:]]|$)", edges.join("|"));
    for batch in files.chunks(16) {
        let mut args = vec!["--literal-pathspecs", "grep", "-a", "-l", "-z", "-E", "-e", &pattern, commit, "--"];
        args.extend(batch.iter().map(String::as_str));
        match run(r, wt, &args)? {
            (1, _) => {},
            (0, out) => {
                let first = out.split('\0').next().unwrap_or_default();
                let file = first.strip_prefix(commit).and_then(|s| s.strip_prefix(':')).unwrap_or(first);
                return Err(format!("rechacé el commit: aún hay marcadores de conflicto en {}", redact(file)));
            }
            _ => return Err("no pude comprobar los marcadores de conflicto del commit".into()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
