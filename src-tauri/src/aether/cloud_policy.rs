//! Project-scoped local execution limits for opted-in Git-only projects.

use std::{
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex},
};

use crate::persistence::Memory;
use super::{cloud::LocalPolicy, workspace, Aether};

pub(super) const CLOUD_ALTERNATIVE: &str = "Usa la validación externa configurada. La integración automática está bloqueada en este PC. Para una sola ejecución local, pide «quiero recompilar en local» o «verifica en local» y confirma por escrito.";
pub(super) const MISSION_INSTRUCTION: &str = "Git-only project policy: work only on the assigned branch. Commit all task changes and report the exact commit SHA, a concise summary, and each check actually run with its observed result; explicitly list checks not run or still pending. Do not integrate branches, contact remotes, access accounts or authentication data, open a pull request, or release work. Do not run builds, tests, or verification on AETHER's local PC; if your assigned environment is authorized for checks, report exactly what you ran and observed. The project owner will arrange external validation and any publication.";

/// Policy is stored per repository by `Memory`; the storage layer also resolves linked worktrees.
pub(super) fn git_only(memory: Option<&Memory>, folder: &Path) -> bool {
    memory.is_some_and(|memory| memory.cloud_git_only(folder))
}

pub(super) fn local_execution_refusal(aether: &Aether, folder: &Path, action: &str) -> Option<String> {
    let memory = aether.assistant.memory();
    git_only(memory.as_deref(), folder).then(|| format!("No puedo {action} en este proyecto Git-only. {CLOUD_ALTERNATIVE}"))
}

/// Only read-only Git inspection stays available through this execution entry point.
pub(super) fn blocks_command(command: &str) -> bool {
    let words = command.split_whitespace().collect::<Vec<_>>();
    if words.first().is_none_or(|word| !word.eq_ignore_ascii_case("git")) { return true; }
    let Some(subcommand) = words.get(1).map(|word| word.to_ascii_lowercase()) else { return true; };
    match subcommand.as_str() {
        "status" | "diff" | "log" | "show" => false,
        "branch" => !matches!(words.get(2).copied(), Some("--list" | "-l")),
        "rev-parse" => !matches!(words.get(2).copied(), Some("--show-toplevel" | "--show-prefix")),
        "worktree" => words.get(2).copied() != Some("list"),
        _ => true,
    }
}

/// A positive, standalone request for this machine. Do not match a quotation,
/// a denial, a model's arguments, a fallback condition or a mixed operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Intent { Build, Verify }

pub(super) fn intent(text: &str) -> Option<Intent> {
    if text.len() > 240 || text.contains(['\n', '\r', '"', '\'', '«', '»', '“', '”', '`']) { return None; }
    let folded = super::context::work_state::fold(text);
    let words = folded.trim().trim_matches(['¿', '?', '¡', '!', '.']).split_whitespace()
        .map(|w| w.trim_end_matches(',')).collect::<Vec<_>>().join(" ");
    let request = words.strip_prefix("por favor ").or_else(|| words.strip_prefix("please ")).unwrap_or(&words);
    let request = ["quiero que ", "necesito que ", "quiero ", "necesito ", "puedes ", "podrias ",
        "i want to ", "could you ", "can you "].iter().find_map(|p| request.strip_prefix(*p)).unwrap_or(request);
    let request = [" por favor", " please", " para ver los cambios", " para ver todos los cambios"]
        .iter().find_map(|s| request.strip_suffix(*s)).unwrap_or(request);
    let task = [" en local", " localmente", " en este pc", " en mi pc", " en el pc", " en este computador",
        " en mi computador", " en esta maquina", " en mi maquina local", " en esta maquina local",
        " en mi maquina", " en mi equipo", " en este equipo", " aqui", " locally", " on this pc", " on my pc",
        " on my machine", " local"].iter().find_map(|s| request.strip_suffix(*s))?;
    let task = [" este proyecto", " el proyecto", " el repo", " aether", " this project", " the project", " it"]
        .iter().find_map(|s| task.strip_suffix(*s)).unwrap_or(task);
    match task {
        "compila" | "compilar" | "compiles" | "recompila" | "recompilar" | "recompiles" |
        "recompilalo" | "compilalo" | "recompilame" | "compilame" | "haz una compilacion" | "haz una recompilacion" |
        "una compilacion" | "una recompilacion" | "haz un build" | "haz el build" | "ejecuta el build" |
        "build" | "rebuild" | "recompile" | "compile" => Some(Intent::Build),
        "verifica" | "verificar" | "verifiques" | "verificalo" | "comprueba" | "valida" | "validar" |
        "haz una verificacion" | "haz la verificacion" | "una verificacion" | "ejecuta una verificacion" |
        "ejecuta la verificacion" | "ejecuta las pruebas" | "ejecutar las pruebas" | "corre las pruebas" |
        "ejecuta los tests" | "corre los tests" | "prueba" | "verify" | "test" | "check" |
        "run tests" | "run the tests" | "run checks" | "run the checks" => Some(Intent::Verify),
        _ => None,
    }
}

/// Recognizes a one-time local build or verification request, either as a standalone user
/// message (`intent`) or completed by explicit, non-delegated user answers in a host
/// questionnaire or build picker (`questionnaire::DECIDED`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnswerPlace { Local, Cloud }

fn answer_place(answer: &str) -> Option<AnswerPlace> {
    let bare = super::questionnaire::bare(answer);
    if bare.is_empty() { return None; }
    let direct = super::build_location::classify(bare);
    if direct == super::build_location::Destination::Cloud {
        return Some(AnswerPlace::Cloud);
    }
    if direct == super::build_location::Destination::Local {
        return Some(AnswerPlace::Local);
    }
    let folded = super::context::work_state::fold(bare);
    let recipient_only = folded.split(|c: char| !c.is_alphanumeric()).any(|word| matches!(word,
        "binario" | "binarios" | "ejecutable" | "ejecutables" | "resultado" | "resultados"
        | "artefacto" | "artefactos" | "binary" | "binaries" | "artifact" | "artifacts"
    ));
    if recipient_only { return None; }
    match super::build_location::classify(&format!("compila {bare}")) {
        super::build_location::Destination::Local => Some(AnswerPlace::Local),
        super::build_location::Destination::Cloud => Some(AnswerPlace::Cloud),
        _ => None,
    }
}

fn asks_to_verify_without_place(text: &str) -> bool {
    if text.len() > 240 || text.contains(['\n', '\r', '"', '\'', '«', '»', '“', '”', '`'])
        || super::compute::auto::guide::named(text) {
        return false;
    }
    let trimmed = text.trim().trim_matches(['¿', '?', '¡', '!', '.']).trim();
    if trimmed.is_empty() { return false; }
    intent(&format!("{trimmed} en local")) == Some(Intent::Verify)
}

fn quoted_or_fallback(text: &str) -> bool {
    let names = |word: &&str| word.contains(['/', '#', '-']) && !word.contains(['?', '¿']);
    if text.split_whitespace().filter(|word| !names(word))
        .any(|word| word.contains(['«', '»', '“', '”', '‘', '’', '"', '\'', '`'])) {
        return true;
    }
    let folded = super::context::work_state::fold(text);
    let words: Vec<_> = folded.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.windows(2).any(|pair| matches!(pair, ["si", "falla" | "falle" | "fallan"] | ["if", "cloud" | "vm"]))
        || words.windows(3).any(|triple| matches!(triple, ["si", "la", "nube"] | ["si", "no", "funciona"]))
}

pub(super) fn request_intent(text: &str) -> Option<Intent> {
    if !text.contains(super::questionnaire::DECIDED) {
        return intent(text);
    }
    let own = super::questionnaire::asked_for(text);
    let decided = super::questionnaire::decided(text);
    if decided.is_empty() {
        return intent(own);
    }
    if let Some(verify) = decided.iter().rev().find_map(|(_, answer)| {
        let bare = super::questionnaire::bare(answer);
        if intent(bare) == Some(Intent::Verify) {
            return Some(Intent::Verify);
        }
        if asks_to_verify_without_place(own) && intent(&format!("verifica {bare}")) == Some(Intent::Verify) {
            return Some(Intent::Verify);
        }
        None
    }) {
        return Some(verify);
    }
    let place = decided.iter().rev().find_map(|(_, answer)| answer_place(answer));
    if place == Some(AnswerPlace::Cloud) {
        return None;
    }
    match super::build_location::classify_request(text) {
        super::build_location::Destination::Local => match place {
            Some(AnswerPlace::Local) => {
                let explicit_build_answer = decided.iter().rev().any(|(_, answer)| {
                    intent(super::questionnaire::bare(answer)) == Some(Intent::Build)
                });
                (explicit_build_answer || !quoted_or_fallback(own)).then_some(Intent::Build)
            }
            None => intent(own),
            Some(AnswerPlace::Cloud) => None,
        },
        super::build_location::Destination::Cloud | super::build_location::Destination::NotBuild => None,
        super::build_location::Destination::Ask => intent(own),
    }
}

/// Scoped to say_locked, including its native bridge callbacks. Neither a later
/// “yes”, a background task nor a seeded continuation inherits the original request.
#[derive(Default)]
pub(super) struct Requests(Mutex<Option<Intent>>);
pub(super) struct Input<'a>(&'a Requests);

impl Drop for Input<'_> {
    fn drop(&mut self) { self.0.clear(); }
}

impl Requests {
    pub(super) fn enter(&self, text: &str, voice: bool) -> Input<'_> {
        *self.0.lock().unwrap() = if voice { None } else { request_intent(text) };
        Input(self)
    }

    fn clear(&self) { *self.0.lock().unwrap() = None; }

    pub(super) fn requested(&self, original: Option<&str>) -> Option<Intent> {
        let action = request_intent(original?)?;
        (*self.0.lock().unwrap() == Some(action)).then_some(action)
    }

    pub(super) fn take(&self, action: Intent) -> bool {
        let mut slot = self.0.lock().unwrap();
        if *slot != Some(action) { return false; }
        *slot = None;
        true
    }

    pub(super) fn guide(&self, original: Option<&str>) -> &'static str {
        match self.requested(original) {
            Some(Intent::Build) => "\nExplicit one-time local build: if this project uses git-only, propose run_command with command build and the actual repository folder. It uses only build.steps from .aether/project.json on THIS PC. Ask for the project if ambiguous. Never substitute verification, CI, branch integration, a terminal, or a mission. The written confirmation is still required.\n",
            Some(Intent::Verify) => "\nExplicit one-time local verification: propose run_command with verify.quick, verify.full or the applicable allowed test command on THIS PC. Ask for the project if ambiguous. It still needs written confirmation. Never build, integrate or dispatch instead.\n",
            None => "",
        }
    }
}

pub(super) const LOCAL_NOTE: &str = "Excepción git-only: se ejecutará una sola vez en este PC con tu usuario. Puede generar archivos. No integra ramas, no publica y no sustituye la validación externa.";

/// Carried only by the pending RunOp. Cloning a pending card cannot duplicate its use.
#[derive(Clone)]
pub(super) struct LocalCheck {
    checkout: PathBuf,
    root: PathBuf,
    version: u64,
    command: String,
    used: Arc<AtomicBool>,
}

fn binding(aether: &Aether, project: &Path) -> Result<(PathBuf, PathBuf, u64), String> {
    let checkout = workspace::real_path(project)?;
    let root = workspace::linked_worktree(project).map(|tree| tree.parent).unwrap_or_else(|| checkout.clone());
    let root = workspace::real_path(&root)?;
    let record = aether.cloud_project(&root)?.filter(|p| p.enabled && p.profile.local_policy == LocalPolicy::GitOnly)
        .ok_or("No se pudo confirmar la política local; vuelve a pedir la operación.")?;
    Ok((checkout, root, record.version))
}

impl LocalCheck {
    pub(super) fn propose(aether: &Aether, project: &Path, action: Intent, command: &str) -> Result<Self, String> {
        let (checkout, root, version) = binding(aether, project)?;
        if !aether.local_checks.take(action) { return Err(CLOUD_ALTERNATIVE.into()); }
        Ok(Self { checkout, root, version, command: command.into(), used: Arc::new(AtomicBool::new(false)) })
    }

    pub(super) fn consume(&self, aether: &Aether, project: &Path, command: &str) -> Result<(), String> {
        if self.used.swap(true, Ordering::SeqCst) || aether.stop.load(Ordering::SeqCst) || aether.read_only_host()
            || command != self.command || binding(aether, project)? != (self.checkout.clone(), self.root.clone(), self.version)
        {
            return Err("La excepción local caducó, se usó o cambió el proyecto. Vuelve a pedirla por escrito.".into());
        }
        Ok(())
    }
}
