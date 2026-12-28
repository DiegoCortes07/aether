//! Pistas nocturnas: planificar no escribe; solo se materializa una reserva persistida.
//! La revisión humana integra objetos sin mover referencias, verifica en otro árbol y
//! publica una sola vez. La limpieza de candidatos se pide aparte tras registrar el éxito.
use super::Attempt;
use crate::aether::{
    dispatch::worktree::{self, Plan},
    workspace::{is_repo_root, real_path, Runner, SystemRunner},
};
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let args: Vec<_> = args.iter().map(|s| s.to_string()).collect();
    let (code, out) = SystemRunner.run("git", &args, dir)?;
    if code != 0 {
        return Err(format!(
            "Git ({}): {}",
            args[0],
            out.chars().take(300).collect::<String>()
        ));
    }
    Ok(out.trim_end().to_owned())
}

fn oid(value: &str) -> Result<(), String> {
    if matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err("se requiere un SHA completo".into())
    }
}

fn commit(repo: &Path, sha: &str) -> Result<(), String> {
    oid(sha)?;
    if git(
        repo,
        &["rev-parse", "--verify", &format!("{sha}^{{commit}}")],
    )? != sha
    {
        return Err("el SHA no identifica el commit exacto".into());
    }
    Ok(())
}

/// Distinguish an unpublished joint from a later descendant. Missing
/// objects or incomplete history must never be taken as proof of absence.
pub(super) fn contains(repo: &Path, tip: &str, joint: &str) -> Result<bool, String> {
    commit(repo, tip)?;
    commit(repo, joint)?;
    if git(repo, &["rev-parse", "--is-shallow-repository"])? != "false" {
        return Err("historial incompleto: revisa la integración".into());
    }
    let args = [
        "--no-replace-objects",
        "merge-base",
        "--is-ancestor",
        joint,
        tip,
    ]
    .map(String::from);
    match SystemRunner.run("git", &args, repo)?.0 {
        0 => Ok(true),
        1 => Ok(false),
        _ => Err("no se pudo comprobar la integración".into()),
    }
}

pub(crate) fn tip(repo: &Path, branch: &str) -> Result<String, String> {
    let reference = format!("refs/heads/{branch}");
    git(repo, &["check-ref-format", &reference])?;
    let sha = git(repo, &["show-ref", "--verify", "--hash", &reference])?;
    oid(&sha)?;
    Ok(sha)
}

pub(crate) fn tip_optional(repo: &Path, branch: &str) -> Result<Option<String>, String> {
    let reference = format!("refs/heads/{branch}");
    git(repo, &["check-ref-format", &reference])?;
    let out = git(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            &reference,
        ],
    )?;
    if out.is_empty() {
        return Ok(None);
    }
    let mut matched = None;
    for line in out.lines() {
        let (name, sha) = line
            .split_once(' ')
            .ok_or_else(|| "salida inesperada de Git (for-each-ref)".to_owned())?;
        if name == reference {
            oid(sha)?;
            if matched.replace(sha.to_owned()).is_some() {
                return Err("referencia duplicada en Git".into());
            }
        }
    }
    Ok(matched)
}

fn slug(key: &str) -> Result<String, String> {
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("clave de intento no válida".into());
    }
    Ok(format!("night-{}", key.to_ascii_lowercase()))
}

pub(crate) fn plan(
    repo: &Path,
    base_branch: &str,
    base_sha: &str,
    key: &str,
) -> Result<(PathBuf, String), String> {
    let name = slug(key)?;
    tip(repo, base_branch)?;
    // Encadenado: el punto de partida puede ser un candidato anterior, no la punta actual.
    commit(repo, base_sha)?;
    let p = worktree::plan_from_branch(
        &SystemRunner,
        repo,
        base_branch,
        base_branch,
        &name,
        &name[6..12],
    )?;
    Ok((p.path, p.branch))
}

fn reservation(repo: &Path, a: &Attempt) -> Result<Plan, String> {
    let name = slug(&a.key)?;
    let repo = real_path(repo)?;
    let project = repo
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("proyecto no válido")?;
    let path = repo
        .with_file_name(format!("{project}-worktrees"))
        .join(&name);
    let branch = format!("aether/{name}-{}", &name[6..12]);
    if path != a.path || branch != a.branch {
        return Err("destino distinto de la reserva".into());
    }
    is_repo_root(&SystemRunner, &repo)?;
    commit(&repo, &a.base)?;
    Ok(Plan {
        repo,
        path,
        branch,
        slug: name,
        commit_base: a.base.clone(),
        source_branch: None,
        folder_reason: None,
    })
}

pub(crate) fn create(repo: &Path, a: &Attempt) -> Result<(), String> {
    let p = reservation(repo, a)?;
    worktree::create(&SystemRunner, &p)?;
    inspect(repo, a, Some(&a.base), false).map(|_| ())
}

fn clean(dir: &Path, removal: bool) -> Result<(), String> {
    let mut args = vec![
        "status",
        "--porcelain=v1",
        "--untracked-files=all",
        "--ignore-submodules=none",
    ];
    if removal {
        args.push("--ignored");
    }
    if !git(dir, &args)?.is_empty() {
        return Err(format!(
            "hay cambios o archivos sin guardar en {}",
            dir.display()
        ));
    }
    let admin = git(dir, &["rev-parse", "--absolute-git-dir"])?;
    for marker in [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "rebase-apply",
        "rebase-merge",
        "sequencer",
        "BISECT_LOG",
    ] {
        if Path::new(&admin).join(marker).try_exists().unwrap_or(true) {
            return Err("operación de Git en curso".into());
        }
    }
    Ok(())
}

fn check_branch(dir: &Path, branch: &str, count: usize) -> Result<(), String> {
    let reference = format!("refs/heads/{branch}");
    let entries = git(dir, &["worktree", "list", "--porcelain", "-z"])?;
    let owners = entries
        .split('\0')
        .filter(|line| line.strip_prefix("branch ") == Some(reference.as_str()))
        .count();
    if owners != count
        || (count == 1 && git(dir, &["symbolic-ref", "--no-recurse", "HEAD"])? != reference)
    {
        return Err("la rama no pertenece exclusivamente al árbol previsto".into());
    }
    Ok(())
}

pub(crate) fn inspect(
    repo: &Path,
    a: &Attempt,
    expected: Option<&str>,
    changed: bool,
) -> Result<String, String> {
    let p = reservation(repo, a)?;
    worktree::registered(&SystemRunner, &p)?;
    check_branch(&a.path, &a.branch, 1)?;
    clean(&a.path, false)?;
    let head = tip(repo, &a.branch)?;
    if expected.is_some_and(|sha| sha != head)
        || changed != (head != a.base)
        || git(&a.path, &["rev-parse", "HEAD"])? != head
    {
        return Err("el commit de la pista no coincide con la entrega".into());
    }
    if changed {
        git(repo, &["merge-base", "--is-ancestor", &a.base, &head])?;
        if !git(
            repo,
            &["rev-list", "--merges", "-1", &format!("{}..{head}", a.base)],
        )?
        .is_empty()
        {
            return Err("no se admiten mezclas entre pistas nocturnas".into());
        }
    }
    Ok(head)
}

pub(crate) fn diff(repo: &Path, base: &str, head: &str, stat: bool) -> Result<String, String> {
    commit(repo, base)?;
    commit(repo, head)?;
    let mode = if stat { "--stat" } else { "--patch" };
    let args = [
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        mode,
        base,
        head,
        "--",
    ]
    .map(str::to_owned);
    let (code, mut text) = SystemRunner.run_long("git", &args, repo)?;
    if code != 0 {
        return Err("no se pudo calcular el diff".into());
    }
    if text.len() > 60_000 {
        let mut end = 60_000;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n… diff truncado");
    }
    Ok(text)
}

pub(crate) fn discard(repo: &Path, a: &Attempt) -> Result<(), String> {
    remove(repo, a, true)
}

fn remove(repo: &Path, a: &Attempt, protect_ignored: bool) -> Result<(), String> {
    let expected = a.head.as_deref().unwrap_or(&a.base);
    inspect(repo, a, Some(expected), expected != a.base)?;
    if protect_ignored {
        clean(&a.path, true)?;
    }
    git(
        repo,
        &[
            "worktree",
            "remove",
            a.path.to_str().ok_or("ruta no válida")?,
        ],
    )?;
    check_branch(repo, &a.branch, 0)?;
    git(
        repo,
        &[
            "update-ref",
            "--no-deref",
            "-d",
            &format!("refs/heads/{}", a.branch),
            expected,
        ],
    )?;
    Ok(())
}

fn review(
    repo: &Path,
    branch: &str,
    expected_tip: &str,
    base: &str,
    selected: &[Attempt],
) -> Result<Vec<String>, String> {
    is_repo_root(&SystemRunner, repo)?;
    if selected.is_empty() || tip(repo, branch)? != expected_tip {
        return Err("selección vacía o base desplazada".into());
    }
    let mut heads = Vec::new();
    for a in selected {
        let expected = a.head.as_deref().ok_or("falta el SHA aprobado")?;
        let sha = inspect(repo, a, Some(expected), true)?;
        git(repo, &["merge-base", "--is-ancestor", base, &a.base])?;
        if heads.contains(&sha) {
            return Err("candidato repetido".into());
        }
        heads.push(sha);
    }
    Ok(heads)
}

#[cfg(test)]
fn accept(
    repo: &Path,
    branch: &str,
    base: &str,
    selected: &[Attempt],
    verify: &mut dyn FnMut(&Path, &str) -> Result<(), String>,
) -> Result<String, String> {
    let joint = prepare(repo, branch, base, selected, &mut |_, path, sha| {
        verify(path, sha)
    })?;
    publish(repo, branch, base, selected, &joint)?;
    Ok(joint)
}

pub(crate) fn prepare(
    repo: &Path,
    branch: &str,
    base: &str,
    selected: &[Attempt],
    verify: &mut dyn FnMut(&Path, &Path, &str) -> Result<(), String>,
) -> Result<String, String> {
    let heads = review(repo, branch, base, base, selected)?;
    // merge-tree solo escribe objetos: ni siquiera un conflicto deja un índice por resolver.
    let mut joint = heads[0].clone();
    for next in &heads[1..] {
        let tree = git(repo, &["merge-tree", "--write-tree", &joint, next])
            .map_err(|e| format!("conflicto o error al integrar pistas: {e}"))?;
        oid(&tree)?;
        joint = git(
            repo,
            &[
                "commit-tree",
                &tree,
                "-p",
                &joint,
                "-p",
                next,
                "-m",
                "Integrar pistas aprobadas",
            ],
        )?;
        oid(&joint)?;
    }
    scratch(repo, branch, base, |before| {
        scratch(repo, branch, &joint, |after| verify(before, after, &joint))
    })?;
    review(repo, branch, base, base, selected)?;
    check_branch(repo, branch, 1)?;
    clean(repo, false)?;
    Ok(joint)
}

fn scratch(
    repo: &Path,
    branch: &str,
    sha: &str,
    run: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let key = uuid::Uuid::new_v4().simple().to_string();
    let (path, scratch_branch) = plan(repo, branch, sha, &key)?;
    let scratch = Attempt {
        key,
        path,
        branch: scratch_branch,
        base: sha.into(),
        ..Default::default()
    };
    create(repo, &scratch)?;
    let checked = run(&scratch.path);
    // Incluso si la receta falla, nunca forzar la eliminación de un árbol modificado.
    remove(repo, &scratch, false).map_err(|e| {
        format!(
            "revisar árbol de verificación {}: {e}",
            scratch.path.display()
        )
    })?;
    checked
}

/// Only called with the exact joint SHA saved by the decision CAS.
pub(crate) fn publish(
    repo: &Path,
    branch: &str,
    base: &str,
    selected: &[Attempt],
    joint: &str,
) -> Result<(), String> {
    commit(repo, joint)?;
    let current = tip(repo, branch)?;
    if current != base && current != joint {
        return Err("la base se movió".into());
    }
    let heads = review(repo, branch, &current, base, selected)?;
    // Walk the exact ordered parent chain produced by prepare, not just ancestry.
    let mut cursor = joint.to_owned();
    for head in heads[1..].iter().rev() {
        let parents = git(repo, &["show", "-s", "--format=%P", &cursor])?;
        let (left, right) = parents.split_once(' ').ok_or("integración no válida")?;
        if right != head {
            return Err("candidato distinto del aprobado".into());
        }
        cursor = left.into();
    }
    if cursor != heads[0] {
        return Err("candidato distinto del aprobado".into());
    }
    check_branch(repo, branch, 1)?;
    clean(repo, false)?;
    if tip(repo, branch)? != current {
        return Err("la base se movió".into());
    }
    if current == joint {
        return Ok(());
    }
    git(
        repo,
        &[
            "-c",
            "submodule.recurse=false",
            "merge",
            "--ff-only",
            "--no-squash",
            "--no-autostash",
            "--no-overwrite-ignore",
            "--no-stat",
            joint,
        ],
    )?;
    if tip(repo, branch)? != joint {
        return Err("revisar la integración: SHA inesperado".into());
    }
    Ok(())
}

/// A fast-forward hides cross-track inclusion from rev-list --merges.
/// Keep the check even after the originating diagnostic branch was discarded.
pub(crate) fn independent(
    repo: &Path,
    track: &str,
    sha: &str,
    attempts: &[Attempt],
) -> Result<(), String> {
    oid(sha)?;
    for a in attempts.iter().filter(|a| a.track != track) {
        let Some(other) = a.head.as_deref().filter(|h| *h != a.base) else {
            continue;
        };
        oid(other)?;
        let args = ["merge-base", "--is-ancestor", other, sha].map(String::from);
        match SystemRunner.run("git", &args, repo)?.0 {
            1 => (),
            0 => {
                return Err(format!(
                    "La pista {track} incluye la entrega de {}",
                    a.track
                ))
            }
            _ => return Err("No se pudo comprobar la independencia de las pistas".into()),
        }
    }
    Ok(())
}

/// The audit decision must be durable before cleanup. A later unselected tip
/// (e.g. accepting an intermediate pass) must never be implicitly discarded.
pub(super) fn cleanup_integrated(repo: &Path, branch: &str, a: &Attempt) -> Result<(), String> {
    let head = a.head.as_deref().ok_or("sin SHA")?;
    oid(head)?;
    let base = tip(repo, branch)?;
    git(repo, &["merge-base", "--is-ancestor", head, &base]).map_err(|_| "SHA no integrado")?;
    discard(repo, a)
}
