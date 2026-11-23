//! Bounded Markdown handoffs. The model cannot supply the Rust evidence fields.
use crate::persistence::{autonomy_tools::metadata_path, Memory};
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const MAX_DIFF: usize = 4 * 1024;
const MAX_HANDOFF: usize = 8 * 1024;
const CLIPPED: &str = "\n[truncado]";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HandoffBrief {
    pub objective: String,
    pub context: String,
    pub constraints: String,
    pub format: String,
    pub plan: String,
    pub acceptance: String,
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
        let mut markdown = String::from("# AETHER handoff\n\n");
        for (name, text) in [
            ("objective", brief.objective), ("context", brief.context), ("constraints", brief.constraints),
            ("format", brief.format), ("plan", brief.plan), ("acceptance", brief.acceptance),
        ] {
            section(&mut markdown, name, &text, 480);
        }
        let mut paths = BTreeSet::new();
        for row in memory.turn_tools(turn_id)? {
            if row.kind == "read" && row.ok && was_read_here(&row.detail) {
                // A previously safe path can become a secret or point beyond this project.
                if let Ok(path) = metadata_path(project, Path::new(&row.detail)) { paths.insert(path); }
            }
        }
        let files = paths.into_iter().map(|path| format!("- {path}\n")).collect::<String>();
        section(&mut markdown, "files_read", &files, 960);
        let diff = match partial_diff {
            Some((path, diff)) => { metadata_path(project, path)?; diff }
            None => "",
        };
        section(&mut markdown, "partial_diff", diff, MAX_DIFF);
        if markdown.len() > MAX_HANDOFF { return Err("handoff demasiado grande".into()); }
        Ok(Self(markdown))
    }

    pub(crate) fn markdown(&self) -> &str { &self.0 }
}

#[derive(Clone)]
pub(crate) struct HandoffStore(PathBuf);

impl HandoffStore {
    /// `base` is the verified runtime's agent-radar base, not the `verify/` child.
    pub(crate) fn new(base: PathBuf) -> Self { Self(base) }

    pub(crate) fn default_system() -> Option<Self> {
        crate::verify::runtime::default_base().map(Self::new)
    }

    pub(crate) fn path_for(&self, mission_id: &str) -> Result<PathBuf, String> {
        if mission_id.len() != 6 || !mission_id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err("identificador de misión inválido para handoff".into());
        }
        Ok(self.0.join("aether/handoffs").join(format!("{mission_id}.md")))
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

fn ensure_real_directory(dir: &Path) -> io::Result<()> {
    match fs::create_dir(dir) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    let meta = fs::symlink_metadata(dir)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { // FILE_ATTRIBUTE_REPARSE_POINT
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    if !meta.is_dir() { return Err(io::ErrorKind::PermissionDenied.into()); }
    Ok(())
}
