//! Markdown handoffs with complete sanitized briefs and bounded Rust evidence.
use crate::persistence::{autonomy_tools::metadata_path, Memory};
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const MAX_DIFF: usize = 4 * 1024;
const MAX_EVIDENCE: usize = 8 * 1024;
const MAX_READ: usize = 128 * 1024;
const CLIPPED: &str = "\n[truncado]";
/// How every mission must leave its work, in AETHER's own fixed words (the model writes none of it): committed, verified
/// and said in one line, so its branch can be integrated with `aether-worktrees integrate` without guessing.
pub(crate) const FINISH: &str = "Deja la rama lista para integrar antes de dar la tarea por terminada:\n\
- Haz commit de todo tu trabajo en esta rama, en commits pequeños con mensajes Conventional Commits. No dejes cambios sin commitear.\n\
- Ejecuta la verificación del proyecto y déjala en verde. Sigue los pasos configurados en `.aether/project.json`: usa `aether-worktrees verify --quick` al iterar y `aether-worktrees verify --full` al cerrar. Si el repositorio ofrece `node scripts/verify.mjs quick` y `node scripts/verify.mjs full`, son una alternativa solo si ejecutan los mismos pasos configurados; no los dupliques. Si no hay pasos de verificación, ejecuta las pruebas del proyecto; usa su ejecutor con filtro cuando corresponda. Comunica qué ejecutaste y el resultado.\n\
- Si alguna prueba falla, nunca cierres con `RAMA LISTA PARA INTEGRAR: sí` ni la descartes como ajena en silencio: corrígela si viene de tus cambios o cierra con `RAMA LISTA PARA INTEGRAR: no` nombrando los tests fallidos exactos y por qué parecen preexistentes.\n\
- No integres la rama ni publiques nada: de eso se encarga el usuario.\n\
- Cierra tu respuesta con una sola línea: `RAMA LISTA PARA INTEGRAR: sí`, o `RAMA LISTA PARA INTEGRAR: no` seguida de qué falta, o `SIN CAMBIOS` seguida del motivo si no cambiaste nada.";
pub(crate) const TASK_DONE_INSTRUCTION: &str = "Solo cuando la tarea haya terminado, cierra tu respuesta con una última línea exacta: AETHER:TASK_DONE";

/// Keep the approved task intact if there is no room for the protocol in one terminal submission.
pub(in crate::aether) fn with_task_done_instruction(task: String) -> String {
    if task.is_empty() || task.ends_with(TASK_DONE_INSTRUCTION)
        || task.chars().count() + 1 + TASK_DONE_INSTRUCTION.chars().count() > crate::aether::FIRST_TASK_CHARS
    {
        return task;
    }
    format!("{task} {TASK_DONE_INSTRUCTION}")
}

/// The closing words of a mission that works directly on a folder with no Git: nothing to commit or integrate.
pub(crate) const FOLDER_FINISH: &str = "Trabajas directamente sobre la carpeta, sin Git: no ejecutes git init ni hagas commits ni crees ramas. Al terminar, resume qué archivos cambiaste (creados, modificados o movidos) y qué no pudiste hacer.";
/// The same, short enough to follow a task typed straight into the agent (a mission with no handoff file).
pub(crate) const SHORT_FINISH_LINE: &str = "Haz commit y deja en verde `aether-worktrees verify --quick` al iterar y `aether-worktrees verify --full` al cerrar (o las pruebas del proyecto si no hay pasos). Cierra con RAMA LISTA PARA INTEGRAR: sí o no y qué falta, o SIN CAMBIOS y el motivo.";
pub(crate) const FINISH_LINE: &str = "Al terminar: haz commit de tu trabajo en esta rama y deja la verificación en verde. Usa `aether-worktrees verify --quick` al iterar y `aether-worktrees verify --full` al cerrar. Si el repositorio ofrece `node scripts/verify.mjs quick` y `node scripts/verify.mjs full`, son una alternativa solo si ejecutan los mismos pasos configurados; no los dupliques. Si no hay pasos de verificación, ejecuta las pruebas del proyecto; usa su ejecutor con filtro cuando corresponda. Cierra con RAMA LISTA PARA INTEGRAR: sí o no y qué falta, o SIN CAMBIOS y el motivo.";

/// The fields the model writes, in the order of the handoff; `files_read` and `partial_diff` are Rust's.
const FIELDS: [&str; 6] = ["objective", "context", "constraints", "format", "plan", "acceptance"];
/// The call a refusal shows, so the next one has the shape and not only the names.
const SHAPE: &str = r#""handoff":{"objective":"…","context":"…","constraints":"…","format":"…","plan":"…","acceptance":"…"}"#;

pub(crate) struct HandoffBrief {
    pub objective: String,
    pub context: String,
    pub constraints: String,
    pub format: String,
    pub plan: String,
    pub acceptance: String,
}

impl HandoffBrief {
    /// The exact redacted instructions used both in the handoff and on the approval card.
    /// Build from typed fields, not Markdown delimiters supplied by the model.
    pub(in crate::aether) fn instruction_text(&self) -> String {
        let mut out = String::new();
        for (name, text) in [
            ("objective", &self.objective), ("context", &self.context), ("constraints", &self.constraints),
            ("format", &self.format), ("plan", &self.plan), ("acceptance", &self.acceptance),
        ] {
            section(&mut out, name, text, usize::MAX);
        }
        out
    }

    /// The brief of a `dispatch_mission` call, read from the shapes models really send. 2026-11-23: five calls in a row
    /// were refused with one same sentence that named no cause, so the model changed the shape blindly and gave up.
    ///
    /// Each field is taken from `handoff` (an object, or that object written as a JSON string), else from the call's
    /// own arguments, else from `instruction`, which names four of them alike; a list or a nested object is its lines,
    /// a missing objective is the task, and a field written empty stays empty. Nothing else is read, so evidence the model writes (`files_read`,
    /// `partial_diff`) cannot reach the handoff. A refusal names exactly the fields still missing and shows the call.
    pub(crate) fn from_args(args: &serde_json::Value) -> Result<Self, String> {
        let handoff = match args.get("handoff") {
            Some(serde_json::Value::String(text)) => serde_json::from_str::<serde_json::Value>(text).ok(),
            other => other.cloned(),
        };
        let sources = [handoff.as_ref(), Some(args), args.get("instruction")];
        // A field the model wrote and left empty is its own to leave empty, as it always was; only one it never wrote
        // is missing.
        let mut found = FIELDS.map(|name| {
            let written: Vec<&serde_json::Value> = sources.iter().flatten().filter_map(|source| source.get(name)).collect();
            written.iter().find_map(|value| text_of(value)).or_else(|| (!written.is_empty()).then(String::new))
        });
        if found[0].as_deref().unwrap_or_default().is_empty() {
            if let Some(task) = args.get("task").and_then(text_of) { found[0] = Some(task); }
        }
        let missing: Vec<&str> = FIELDS.iter().zip(&found).filter(|(_, text)| text.is_none()).map(|(name, _)| *name).collect();
        if !missing.is_empty() {
            return Err(format!(
                "al handoff le falta {}: vuelve a llamar a dispatch_mission ahora con los mismos repo y task y con handoff como objeto dentro de args, un texto en cada campo: {SHAPE}; no se lanzó nada",
                missing.join(", "),
            ));
        }
        let [objective, context, constraints, format, plan, acceptance] = found.map(Option::unwrap_or_default);
        Ok(Self { objective, context, constraints, format, plan, acceptance })
    }
}

/// What a field says, whatever JSON the model wrote it in: a text, a scalar, or the lines of a list or an object. None
/// when it says nothing.
fn text_of(value: &serde_json::Value) -> Option<String> {
    use serde_json::Value;
    let lines = |parts: Vec<String>| parts.join("\n");
    let text = match value {
        Value::Null => String::new(),
        Value::String(text) => text.trim().to_owned(),
        Value::Bool(_) | Value::Number(_) => value.to_string(),
        Value::Array(items) => lines(items.iter().filter_map(text_of).collect()),
        Value::Object(fields) => lines(fields.iter().filter_map(|(name, value)| text_of(value).map(|text| format!("{name}: {text}"))).collect()),
    };
    (!text.is_empty()).then_some(text)
}

#[derive(Clone)]
pub(crate) struct Handoff(String);

fn section(markdown: &mut String, name: &str, text: &str, limit: usize) {
    markdown.push_str(&format!("## {name}\n\n"));
    // Don't clip before redaction: doing so can expose the beginning of a credential.
    let cleaned: String = text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
    let clean = crate::assistant::redact(&cleaned);
    if clean.len() > limit {
        markdown.push_str(&clean[..clean.floor_char_boundary(limit - CLIPPED.len())]);
        markdown.push_str(CLIPPED);
    } else {
        markdown.push_str(&clean);
    }
    markdown.push_str("\n\n");
}

impl Handoff {
    /// `partial_diff` is Rust-only: the caller supplies the checkpoint-owned path and its diff,
    /// not a working-tree diff or text provided by the model.
    pub(crate) fn build(brief: HandoffBrief, memory: &Memory, turn_id: i64, project: &Path, partial_diff: Option<(&Path, &str)>) -> Result<Self, String> {
        Self::build_scoped(brief, memory, turn_id, project, partial_diff, |_| true)
    }

    pub(crate) fn build_scoped(brief: HandoffBrief, memory: &Memory, turn_id: i64, project: &Path,
        partial_diff: Option<(&Path, &str)>, was_read_here: impl Fn(&str) -> bool,
    ) -> Result<Self, String> {
        if turn_id <= 0 { return Err("turn_id inválido para handoff".into()); }
        let mut paths = BTreeSet::new();
        for row in memory.turn_tools(turn_id)? {
            if row.kind == "read" && row.ok && was_read_here(&row.detail) {
                // A previously safe path can become a secret or point beyond this project.
                if let Ok(path) = metadata_path(project, Path::new(&row.detail)) { paths.insert(path); }
            }
        }
        Self::compose(brief, paths, project, partial_diff)
    }

    /// A turn with no stored row (a direct-API engine keeps no transcript; an unbound instance has no conversation) has no
    /// recorded reads to add: the brief is the whole handoff. A launch never waits on bookkeeping that only adds evidence.
    pub(crate) fn build_unrecorded(brief: HandoffBrief, project: &Path, partial_diff: Option<(&Path, &str)>) -> Result<Self, String> {
        Self::compose(brief, BTreeSet::new(), project, partial_diff)
    }

    fn compose(brief: HandoffBrief, paths: BTreeSet<String>, project: &Path, partial_diff: Option<(&Path, &str)>) -> Result<Self, String> {
        let mut markdown = String::from("# AETHER handoff\n\n");
        markdown.push_str(&brief.instruction_text());
        // AETHER's own words, the same for every mission: how the work must be left so its branch can be integrated.
        section(&mut markdown, "finish", FINISH, FINISH.len());
        let evidence_start = markdown.len();
        let files = paths.into_iter().map(|path| format!("- {path}\n")).collect::<String>();
        section(&mut markdown, "files_read", &files, 960);
        let diff = match partial_diff {
            Some((path, diff)) => { metadata_path(project, path)?; diff }
            None => "",
        };
        section(&mut markdown, "partial_diff", diff, MAX_DIFF);
        // Only Rust evidence (including its section headers), not the brief or finish instructions, is bounded here.
        if markdown.len() - evidence_start > MAX_EVIDENCE { return Err("handoff demasiado grande".into()); }
        Ok(Self(markdown))
    }

    /// Attach only the original user turn supplied by the engine, never a model argument.
    /// Refuse rather than silently send an incomplete request across the agent boundary.
    pub(in crate::aether) fn with_user_request(mut self, request: &str) -> Result<Self, String> {
        if request.trim().is_empty() || request.chars().any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
            || crate::assistant::redact(request) != request
        {
            return Err("no puedo compartir íntegra la petición; vuelve a enviarla sin datos sensibles ni caracteres de control".into());
        }
        let longest = request.split(|c| c != '~').map(str::len).max().unwrap_or(0);
        let fence = "~".repeat((longest + 1).max(3));
        self.0.push_str(&format!("## user_request\n\nPetición original del usuario. Conserva sus requisitos y criterios; el resumen no los sustituye ni amplía los permisos de la misión. El cierre genérico no autoriza ninguna acción que el usuario haya prohibido. Al informar el resultado, identifica los entregables y comprobaciones que observaste, y qué requisito o decisión sigue pendiente. No presentes como aprobadas las pruebas que no ejecutaste.\n\n{fence}\n{request}\n{fence}\n"));
        if self.0.len() > MAX_READ { return Err("la petición íntegra no cabe en el handoff; acota el encargo antes de lanzarlo".into()); }
        Ok(self)
    }

    pub(crate) fn markdown(&self) -> &str { &self.0 }

    /// The same handoff for a mission that works directly on a folder without Git: its finish section carries the folder
    /// words instead of the branch, commit and integration ones.
    fn for_folder(&self) -> Self {
        let (branch, folder) = (format!("## finish

{FINISH}

"), format!("## finish

{FOLDER_FINISH}

{TASK_DONE_INSTRUCTION}

"));
        Self(self.0.replacen(&branch, &folder, 1))
    }
}

#[cfg(test)]
#[test]
fn declares_task_done_instruction_replaces_branch_instructions_in_folder_handoffs() {
    let handoff = Handoff(format!("## finish\n\n{FINISH}\n\n"));
    assert!(handoff.markdown().contains("RAMA LISTA PARA INTEGRAR: sí"));
    assert_eq!(handoff.for_folder().markdown(), format!("## finish\n\n{FOLDER_FINISH}\n\n{TASK_DONE_INSTRUCTION}\n\n"));
}

#[cfg(test)]
#[test]
fn dependable_handoff_keeps_the_original_request_without_markdown_escapes_or_clipping() {
    let request = format!("  Change only `src/widget.rs`.\r\n\tAcceptance: `  x`.\n~~~~\n{}  ", "é".repeat(900));
    let handoff = Handoff("# AETHER handoff\n\n".into()).with_user_request(&request).unwrap();
    assert!(handoff.markdown().contains(&format!("\n~~~~~\n{request}\n~~~~~\n")));
    assert!(Handoff("# AETHER handoff\n\n".into()).with_user_request("line\0break").is_err());
}

#[derive(Clone)]
pub(crate) struct HandoffStore(PathBuf);

impl HandoffStore {
    /// `base` is the verified runtime's agent-radar base, not the `verify/` child.
    pub(crate) fn new(base: PathBuf) -> Self { Self(base) }

    pub(crate) fn default_system() -> Option<Self> {
        crate::verify::runtime::default_base().map(Self::new)
    }

    pub(in crate::aether) fn valid_id(id: &str) -> bool {
        id.len() == 6 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }

    pub(crate) fn path_for(&self, mission_id: &str) -> Result<PathBuf, String> {
        if !Self::valid_id(mission_id) {
            return Err("identificador de misión inválido para handoff".into());
        }
        Ok(self.0.join("aether/handoffs").join(format!("{mission_id}.md")))
    }

    /// Call only with a mission id resolved against Aether's own records.
    pub(in crate::aether) fn read(&self, mission_id: &str, budget: usize) -> String {
        let Ok(path) = self.path_for(mission_id) else { return read_state("refused", budget) };
        let Ok(bytes) = self.read_bytes(&path) else { return read_state("unavailable", budget) };
        if bytes.len() > MAX_READ {
            // Never redact a raw prefix: the scan boundary could split a credential.
            return read_result("", true, budget);
        }
        let Ok(text) = std::str::from_utf8(&bytes) else { return read_state("unavailable", budget) };
        let cleaned: String = text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t')).collect();
        read_result(&crate::assistant::redact(&cleaned), false, budget)
    }

    fn read_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
        let parent = self.0.parent().filter(|p| p.is_absolute()).ok_or_else(denied)?;
        let relative = path.strip_prefix(parent).map_err(|_| denied())?;
        let mut dir = fs::canonicalize(parent)?;
        // Match the writer's boundary: none of the store-managed components may redirect the read.
        #[cfg(windows)]
        let mut guards = Vec::new();
        for part in relative.parent().ok_or_else(denied)?.components() {
            dir.push(part);
            #[cfg(windows)]
            let meta = {
                use std::os::windows::fs::OpenOptionsExt;
                // BACKUP_SEMANTICS | OPEN_REPARSE_POINT; pin the directory without FILE_SHARE_DELETE.
                let handle = OpenOptions::new().read(true).share_mode(3).custom_flags(0x0220_0000).open(&dir)?;
                let meta = handle.metadata()?;
                guards.push(handle);
                meta
            };
            #[cfg(not(windows))]
            let meta = fs::symlink_metadata(&dir)?;
            if !meta.is_dir() || redirected(&meta) { return Err(denied()); }
        }
        let file_path = dir.join(relative.file_name().ok_or_else(denied)?);
        let meta = fs::symlink_metadata(&file_path)?;
        if !meta.is_file() || redirected(&meta) { return Err(denied()); }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000).share_mode(3); // OPEN_REPARSE_POINT
        }
        let file = options.open(file_path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || redirected(&meta) || !has_single_link(&file, &meta)? { return Err(denied()); }
        let mut bytes = Vec::new();
        file.take(MAX_READ as u64 + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// Call only after approval. Invalid ids and destinations never create a file;
    /// an existing handoff is never opened for writing.
    pub(crate) fn write(&self, project: &Path, mission_id: &str, handoff: &Handoff) -> Result<PathBuf, String> {
        let destination = self.path_for(mission_id)?;
        let problem = |_| "no se pudo guardar el handoff".to_owned();
        let base = &self.0;
        let parent = base.parent().filter(|p| p.is_absolute()).ok_or("base de handoff inválida")?;
        let name = base.file_name().ok_or("base de handoff inválida")?;
        let mut dir = fs::canonicalize(parent).map_err(problem)?.join(name);
        let project = fs::canonicalize(project).map_err(problem)?;
        // Decided here, where the folder is known: a project with no Git (no worktree, no branch) is a folder mission.
        let handoff = &if crate::aether::dispatch::worktree::git_ancestor(&project).is_none() { handoff.for_folder() } else { handoff.clone() };
        let norm = |p: &Path| crate::assistant::norm(&p.to_string_lossy());
        let parent = norm(&dir);
        let project = norm(&project);
        if parent == project || parent.starts_with(&format!("{project}/")) {
            return Err("el handoff debe quedar fuera del proyecto".into());
        }
        ensure_real_directory(&dir).map_err(problem)?;
        for name in ["aether", "handoffs"] {
            dir.push(name);
            ensure_real_directory(&dir).map_err(problem)?;
        }
        OpenOptions::new().write(true).create_new(true).open(dir.join(format!("{mission_id}.md")))
            .and_then(|mut file| file.write_all(handoff.markdown().as_bytes())).map_err(problem)?;
        Ok(destination)
    }
}

#[cfg(windows)]
fn has_single_link(file: &fs::File, _: &fs::Metadata) -> io::Result<bool> {
    use std::{ffi::c_void, mem::MaybeUninit, os::windows::io::AsRawHandle};

    // BY_HANDLE_FILE_INFORMATION (FILETIME is two DWORDs).
    #[repr(C)]
    struct FileInformation {
        attributes: u32,
        creation_time: [u32; 2],
        last_access_time: [u32; 2],
        last_write_time: [u32; 2],
        volume_serial_number: u32,
        file_size_high: u32,
        file_size_low: u32,
        number_of_links: u32,
        file_index_high: u32,
        file_index_low: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(handle: *mut c_void, info: *mut FileInformation) -> i32;
    }

    let mut info = MaybeUninit::uninit();
    // This is the same live handle that will be read; Win32 initializes info on success.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { info.assume_init() }.number_of_links == 1)
}

#[cfg(not(windows))]
fn has_single_link(_: &fs::File, meta: &fs::Metadata) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(meta.nlink() == 1)
}

pub(in crate::aether) fn read_state(state: &str, budget: usize) -> String {
    let result = serde_json::json!({"state": state}).to_string();
    if result.len() <= budget { result } else { String::new() }
}

fn read_result(text: &str, scan_cut: bool, budget: usize) -> String {
    let encode = |state: &str, text: &str| serde_json::json!({"state": state, "untrusted": true, "text": text}).to_string();
    if !scan_cut && text.len() <= budget {
        let full = encode("available", text);
        if full.len() <= budget { return full; }
    }
    let mut result = encode("partial", "");
    if result.len() > budget { return read_state("partial", budget); }
    // Fit serialized bytes, not just text bytes (JSON escapes may expand them).
    let (mut low, mut high) = (1, text.len().min(budget - result.len()));
    while low <= high {
        let mid = low + (high - low) / 2;
        let candidate = encode("partial", &text[..text.floor_char_boundary(mid)]);
        if candidate.len() <= budget {
            result = candidate;
            low = mid + 1;
        } else {
            high = mid - 1;
        }
    }
    result
}

fn redirected(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    }
    #[cfg(not(windows))]
    { meta.file_type().is_symlink() }
}

fn ensure_real_directory(dir: &Path) -> io::Result<()> {
    match fs::create_dir(dir) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() || redirected(&meta) { return Err(io::ErrorKind::PermissionDenied.into()); }
    Ok(())
}
