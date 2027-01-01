//! Multi-replace atomic `edit_file` engine (§4.1, §4.3).

use super::Reason;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// What a confirmation card can show whole. The supervised chat refuses a longer change: nobody can approve what they cannot read.
pub(crate) const MAX_CARD_DIFF_CHARS: usize = 4_000;
/// What is printed of a change. The change itself is never cut.
pub(crate) const MAX_SHOWN_DIFF_CHARS: usize = 15_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EditReplacement {
    pub old: String,
    pub new: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlannedEdit {
    pub new_bytes: Vec<u8>,
    pub changed_lines: usize,
    pub diff: String,
}

fn split_logical_lines(s: &str) -> Vec<&str> {
    if s.is_empty() {
        return Vec::new();
    }
    let trimmed = s.strip_suffix('\n').unwrap_or(s);
    let trimmed = trimmed.strip_suffix('\r').unwrap_or(trimmed);
    trimmed
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}

fn normalize_to_crlf(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// Counts `removed + added` lines between `before` and `after` after trimming matching
/// leading and trailing lines (no Myers/external diff crate).
pub(crate) fn count_changed_lines_between(before: &str, after: &str) -> usize {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let min_len = a.len().min(b.len());
    let mut prefix = 0;
    while prefix < min_len && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < min_len - prefix && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix] {
        suffix += 1;
    }
    (a.len() - prefix - suffix) + (b.len() - prefix - suffix)
}

pub(crate) fn plan_edit(
    rel_path: &Path,
    original_bytes: &[u8],
    edits: &[EditReplacement],
) -> Result<PlannedEdit, Reason> {
    if super::paths::is_binary_bytes(original_bytes) {
        return Err(Reason::Binary);
    }
    if edits.is_empty() {
        return Err(Reason::NoChange);
    }

    let has_bom = original_bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
    let text = std::str::from_utf8(if has_bom {
        &original_bytes[3..]
    } else {
        original_bytes
    })
    .map_err(|_| Reason::Binary)?;

    let crlf_count = text.matches("\r\n").count();
    let lf_only_count = text
        .bytes()
        .filter(|&b| b == b'\n')
        .count()
        .saturating_sub(crlf_count);
    let use_crlf = crlf_count > 0 && crlf_count >= lf_only_count;
    let had_trailing_newline = text.ends_with('\n');

    struct MatchedEdit {
        start: usize,
        end: usize,
        new_text: String,
    }

    let mut matched = Vec::with_capacity(edits.len());
    for edit in edits {
        if edit.old.is_empty() {
            return Err(Reason::NoMatch);
        }
        let eff_old = if use_crlf {
            normalize_to_crlf(&edit.old)
        } else {
            edit.old.clone()
        };
        let eff_new = if use_crlf {
            normalize_to_crlf(&edit.new)
        } else {
            edit.new.clone()
        };

        let Some(start) = text.find(&eff_old) else {
            return Err(Reason::NoMatch);
        };
        let end = start + eff_old.len();
        let next_char_len = text[start..]
            .chars()
            .next()
            .map(|c| c.len_utf8())
            .unwrap_or(1);
        if text[start + next_char_len..].contains(&eff_old) {
            return Err(Reason::AmbiguousMatch);
        }
        matched.push(MatchedEdit {
            start,
            end,
            new_text: eff_new,
        });
    }

    matched.sort_by_key(|m| m.start);
    for pair in matched.windows(2) {
        if pair[1].start < pair[0].end {
            return Err(Reason::AmbiguousMatch);
        }
    }

    let mut result = String::with_capacity(text.len());
    let mut cursor = 0;
    for m in &matched {
        result.push_str(&text[cursor..m.start]);
        result.push_str(&m.new_text);
        cursor = m.end;
    }
    result.push_str(&text[cursor..]);

    if had_trailing_newline && !result.is_empty() && !result.ends_with('\n') {
        result.push_str(if use_crlf { "\r\n" } else { "\n" });
    } else if !had_trailing_newline {
        while result.ends_with('\n') {
            result.pop();
            if result.ends_with('\r') {
                result.pop();
            }
        }
    }

    let mut new_bytes = Vec::with_capacity(result.len() + if has_bom { 3 } else { 0 });
    if has_bom {
        new_bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    new_bytes.extend_from_slice(result.as_bytes());

    if new_bytes == original_bytes {
        return Err(Reason::NoChange);
    }

    let file_lines = split_logical_lines(text);
    let rel_display = rel_path.to_string_lossy().replace('\\', "/");
    let mut diff = format!("--- a/{rel_display}\n+++ b/{rel_display}\n");
    let mut total_changed = 0usize;
    let mut line_delta: isize = 0;

    struct LineSpanGroup<'a> {
        line_start_byte: usize,
        line_end_byte: usize,
        edits: Vec<&'a MatchedEdit>,
    }

    let mut groups: Vec<LineSpanGroup<'_>> = Vec::with_capacity(matched.len());
    for m in &matched {
        let line_start_byte = text[..m.start].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line_end_byte = if m.end > m.start && text.as_bytes()[m.end - 1] == b'\n' {
            m.end
        } else {
            text[m.end..]
                .find('\n')
                .map(|i| m.end + i + 1)
                .unwrap_or(text.len())
        };
        if let Some(last) = groups.last_mut() {
            if last.line_end_byte > line_start_byte {
                last.line_end_byte = last.line_end_byte.max(line_end_byte);
                last.edits.push(m);
                continue;
            }
        }
        groups.push(LineSpanGroup {
            line_start_byte,
            line_end_byte,
            edits: vec![m],
        });
    }

    for g in groups {
        let old_start_line = text[..g.line_start_byte]
            .bytes()
            .filter(|&b| b == b'\n')
            .count();
        let old_hunk_lines = split_logical_lines(&text[g.line_start_byte..g.line_end_byte]);
        let old_end_line = old_start_line + old_hunk_lines.len();

        let mut new_slice = String::new();
        let mut pos = g.line_start_byte;
        for m in &g.edits {
            new_slice.push_str(&text[pos..m.start]);
            new_slice.push_str(&m.new_text);
            pos = m.end;
        }
        new_slice.push_str(&text[pos..g.line_end_byte]);
        let new_hunk_lines = split_logical_lines(&new_slice);

        let min_len = old_hunk_lines.len().min(new_hunk_lines.len());
        let mut prefix = 0;
        while prefix < min_len && old_hunk_lines[prefix] == new_hunk_lines[prefix] {
            prefix += 1;
        }
        let mut suffix = 0;
        while suffix < min_len - prefix
            && old_hunk_lines[old_hunk_lines.len() - 1 - suffix]
                == new_hunk_lines[new_hunk_lines.len() - 1 - suffix]
        {
            suffix += 1;
        }

        let changed_old_start = old_start_line + prefix;
        let changed_old_end = old_end_line - suffix;
        let changed_new = &new_hunk_lines[prefix..new_hunk_lines.len() - suffix];

        let removed = changed_old_end - changed_old_start;
        let added = changed_new.len();
        total_changed += removed + added;

        let ctx_before_start = changed_old_start.saturating_sub(3);
        let ctx_after_end = (changed_old_end + 3).min(file_lines.len());
        let old_hunk_count = ctx_after_end - ctx_before_start;
        let new_hunk_count =
            (changed_old_start - ctx_before_start) + added + (ctx_after_end - changed_old_end);
        let old_hunk_start_1 = ctx_before_start + 1;
        let new_hunk_start_1 = ((ctx_before_start as isize) + line_delta).max(0) as usize + 1;
        line_delta += (added as isize) - (removed as isize);

        diff.push_str(&format!(
            "@@ -{old_hunk_start_1},{old_hunk_count} +{new_hunk_start_1},{new_hunk_count} @@\n"
        ));
        for line in &file_lines[ctx_before_start..changed_old_start] {
            diff.push(' ');
            diff.push_str(line);
            diff.push('\n');
        }
        for line in &file_lines[changed_old_start..changed_old_end] {
            diff.push('-');
            diff.push_str(line);
            diff.push('\n');
        }
        for line in changed_new {
            diff.push('+');
            diff.push_str(line);
            diff.push('\n');
        }
        for line in &file_lines[changed_old_end..ctx_after_end] {
            diff.push(' ');
            diff.push_str(line);
            diff.push('\n');
        }
    }

    Ok(PlannedEdit {
        new_bytes,
        changed_lines: total_changed,
        diff,
    })
}

/// A whole file that comes or goes, or one put back: its first and last equal lines are left out. `None`: there is none.
pub(crate) fn whole_diff(rel: &Path, before: Option<&str>, after: Option<&str>) -> (String, usize) {
    let name = rel.to_string_lossy().replace('\\', "/");
    let side = |text: Option<&str>, side: char| text.map_or_else(|| "/dev/null".to_owned(), |_| format!("{side}/{name}"));
    let mut diff = format!("--- {}\n+++ {}\n", side(before, 'a'), side(after, 'b'));
    let (a, b): (Vec<_>, Vec<_>) = (before.unwrap_or_default().lines().collect(), after.unwrap_or_default().lines().collect());
    let head = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    diff.push_str(&format!("@@ -{0},{1} +{0},{2} @@\n", head + 1, a.len(), b.len()));
    for (prefix, lines) in [('-', a), ('+', b)] {
        for line in lines { diff.push(prefix); diff.push_str(line); diff.push('\n'); }
    }
    (diff, a.len() + b.len())
}

/// `diff` as it is printed: whole lines up to the limit, and how many are left out.
pub(crate) fn shown(diff: &str) -> std::borrow::Cow<'_, str> {
    let Some((limit, _)) = diff.char_indices().nth(MAX_SHOWN_DIFF_CHARS) else { return diff.into() };
    let end = diff[..limit].rfind('\n').map_or(limit, |at| at + 1);
    format!("{}… +{} líneas más\n", &diff[..end], diff[end..].lines().count()).into()
}

#[cfg(windows)]
fn replace_file_atomic(tmp: &Path, target: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(
            lpExistingFileName: *const u16,
            lpNewFileName: *const u16,
            dwFlags: u32,
        ) -> i32;
    }
    let src: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
    let dst: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    let ok = unsafe { MoveFileExW(src.as_ptr(), dst.as_ptr(), MOVEFILE_REPLACE_EXISTING) };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        return Err(format!(
            "no se pudo reemplazar el archivo (puede estar bloqueado por otro proceso): {err}"
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
fn replace_file_atomic(tmp: &Path, target: &Path) -> Result<(), String> {
    std::fs::rename(tmp, target).map_err(|e| format!("no se pudo reemplazar el archivo: {e}"))
}

/// Writes `bytes` to a unique temp file in the same directory as `path`, syncs it, and atomically
/// replaces `path` without leaving stray temp files on failure.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_atomic_when(path, bytes, |_| Ok::<(), String>(()))
}

/// Creates a new file without replacing anything that appeared after proposal time.
pub(crate) fn create_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let tmp = parent.join(format!(".aether-new-{}.tmp", uuid::Uuid::new_v4()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    let mut file = options.open(&tmp).map_err(|e| format!("no se pudo crear archivo temporal: {e}"))?;
    let result = (|| {
        file.write_all(bytes).and_then(|_| file.sync_all()).map_err(|e| format!("no se pudo completar el archivo nuevo: {e}"))?;
        drop(file);
        std::fs::hard_link(&tmp, path).map_err(|e| format!("no se pudo crear el archivo nuevo sin reemplazarlo: {e}"))
    })();
    let _ = std::fs::remove_file(&tmp);
    result
}

/// The replacement is a new file: it takes the mode of the one it replaces, so an executable script stays one.
#[cfg(unix)]
fn keep_mode(old: &Path, new: &Path) -> Result<(), String> {
    match std::fs::metadata(old) {
        Ok(meta) => std::fs::set_permissions(new, meta.permissions()).map_err(|_| "No se pudieron conservar los permisos del archivo.".to_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("No se pudieron leer los permisos del archivo.".into()),
    }
}

#[cfg(not(unix))]
fn keep_mode(_old: &Path, _new: &Path) -> Result<(), String> { Ok(()) }

/// The permissions of a file, where they are bits: what a deleted script needs to come back as it was.
pub(crate) fn mode_of(path: &Path) -> Option<u32> {
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; std::fs::metadata(path).ok().map(|meta| meta.permissions().mode() & 0o7777) }
    #[cfg(not(unix))]
    { let _ = path; None }
}

pub(crate) fn set_mode(path: &Path, mode: Option<u32>) -> Result<(), String> {
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::PermissionsExt;
        return std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|e| format!("no se pudieron poner los permisos del archivo: {e}"));
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

/// [`write_atomic`] that asks `ready` right before the replacement, with the new file (its argument) already on disk:
/// an error leaves `path` as it is and no temp file behind.
pub(crate) fn write_atomic_when<E: From<String>>(
    path: &Path,
    bytes: &[u8],
    ready: impl FnOnce(&Path) -> Result<(), E>,
) -> Result<(), E> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".aether-tmp-{}-{seq}", std::process::id()));

    let write_res = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|e| format!("no se pudo crear archivo temporal: {e}"))?;
        file.write_all(bytes)
            .map_err(|e| format!("no se pudo escribir archivo temporal: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("no se pudo sincronizar archivo temporal: {e}"))?;
        drop(file);
        keep_mode(path, &tmp_path)
    })();

    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.into());
    }

    if let Err(e) = ready(&tmp_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }

    if let Err(e) = replace_file_atomic(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.into());
    }

    Ok(())
}
