//! Resolve local facts only. A remote-tracking ref is a hint, not proof of publication.
//! The executor rechecks the named tip against GitHub after explicit authorization.
use crate::aether::{cloud, github_ci::repo_slug, workspace::{self, Runner}};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[cfg(test)]
mod tests;

const ORIGIN: &str = "refs/remotes/origin/";
const ORIGIN_ERROR: &str = "se necesita un único origin de github.com sin credenciales en la URL";
const CONTROL_ERROR: &str = "no encuentro la rama predeterminada de origin en la copia local; actualiza sus referencias fuera de Compute";
const UNPUBLISHED: &str = "no encuentro el commit en una rama publicada de origin. No se publicará ni se creará ninguna rama";
const NO_BRANCH: &str = "esa rama de origin no es válida o no contiene el commit en las referencias locales; indica solo el nombre, sin origin/. No se eligió otra rama";

pub(super) fn sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct GithubSource {
    pub slug: String,
    pub default: String,
    pub control: String,
    pub branch: String,
    pub tip: String,
    pub base: Option<String>,
}

impl GithubSource {
    pub fn validate(&self) -> Result<(), String> {
        let expected = format!("github.com/{}", self.slug);
        if repo_slug(&format!("https://{expected}.git")).as_deref() != Some(expected.as_str())
            || !cloud::source_branch(&self.default) || !cloud::source_branch(&self.branch)
            || self.branch == "HEAD" || self.default == "HEAD"
            || !sha(&self.control) || !sha(&self.tip) || self.base.as_ref().is_some_and(|s| !sha(s)) {
            return Err("no se pudo identificar la fuente aprobada".into());
        }
        Ok(())
    }
}

pub(super) struct Checkout<'a> {
    pub runner: &'a dyn Runner,
    pub root: &'a Path,
}

impl<'a> Checkout<'a> {
    pub fn new(runner: &'a dyn Runner, root: &'a Path) -> Self { Self { runner, root } }

    fn git(&self, args: &[&str]) -> Option<String> {
        let mut command = vec!["--no-replace-objects".into(), "-c".into(), "core.fsmonitor=false".into()];
        command.extend(args.iter().map(|v| v.to_string()));
        match self.runner.run_readonly_git(&command, self.root) {
            Ok((0, text)) => Some(text.trim_end_matches(['\r', '\n']).to_owned()),
            _ => None, // No origin, credential or raw repository diagnostic reaches chat.
        }
    }

    pub fn project_key(&self) -> Result<String, String> {
        let path = self.git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])
            .filter(|s| Path::new(s).is_absolute() && !s.chars().any(char::is_control))
            .ok_or("elige una carpeta de proyecto con un repositorio Git local")?;
        let path = workspace::real_path(Path::new(&path))?;
        if !path.is_dir() { return Err("no encuentro los datos locales de Git".into()); }
        path.into_os_string().into_string().map_err(|_| "ruta de proyecto no representable".into())
    }

    fn oid(&self, reference: &str) -> Option<String> {
        self.git(&["rev-parse", "--verify", "--end-of-options", &format!("{reference}^{{commit}}")]).filter(|s| sha(s))
    }

    pub fn select(&self, explicit: Option<&str>) -> Result<String, String> {
        if let Some(commit) = explicit {
            if !sha(commit) || self.oid(commit).as_deref() != Some(commit) {
                return Err("usa los 40 caracteres en minúsculas de un commit local; no se admiten ramas ni rutas".into());
            }
            return Ok(commit.to_owned());
        }
        let head = self.oid("HEAD").ok_or("el proyecto aún no tiene un commit")?;
        let args = ["status", "--porcelain=v1", "-z", "--untracked-files=normal"].map(str::to_owned);
        if !matches!(self.runner.compute_listing(&args, self.root), Ok((0, output)) if output.is_empty())
            || self.oid("HEAD").as_ref() != Some(&head) {
            return Err(format!("no puedo asegurar que la copia esté limpia. No se envió nada. \
                Commit observado: {head}. Si la orden admite un SHA explícito, usarlo excluye los cambios locales."));
        }
        Ok(head)
    }

    /// The commit that a request made in the chat talks about, and whether the folder may have changes outside it.
    pub fn head(&self) -> Result<(String, bool), String> {
        let head = self.oid("HEAD").ok_or("el proyecto aún no tiene un commit")?;
        let args = ["status", "--porcelain=v1", "-z", "--untracked-files=normal"].map(str::to_owned);
        let clean = matches!(self.runner.compute_listing(&args, self.root), Ok((0, output)) if output.is_empty());
        Ok((head, !clean))
    }

    /// The branch the folder is on; `None` when it is on a commit without one.
    pub fn branch(&self) -> Option<String> {
        self.git(&["symbolic-ref", "--quiet", "--short", "HEAD"]).filter(|name| !name.is_empty())
    }

    /// The first line of a commit message: text of the project, to be cleaned before it is shown.
    pub fn subject(&self, commit: &str) -> String {
        self.git(&["log", "-1", "--format=%s", commit]).unwrap_or_default()
    }

    /// Up to 64 commits a machine may already have, the nearest first: dense over the latest 48 commits,
    /// then stride 8, plus the merge-base with origin's default branch. Matches `aether-node`'s `MAX_SOURCES = 64`.
    pub fn ancestors(&self, commit: &str) -> Vec<String> {
        const MAX_ANCESTORS: usize = 64;
        let line = self.git(&["rev-list", "--first-parent", "--max-count=257", commit]).unwrap_or_default();
        let line: Vec<_> = line.lines().filter(|s| sha(s)).collect();
        let mut found: Vec<String> = (0..48)
            .chain((48..=256).step_by(8))
            .filter_map(|at| line.get(at))
            .map(|s| (*s).to_owned())
            .take(MAX_ANCESTORS)
            .collect();
        let published = ["refs/remotes/origin/HEAD", "refs/remotes/origin/main", "refs/remotes/origin/master"]
            .into_iter()
            .find_map(|reference| {
                let tip = self.oid(reference)?;
                self.git(&["merge-base", commit, &tip]).filter(|s| sha(s))
            });
        if let Some(base) = published.filter(|base| !found.contains(base)) {
            if found.len() >= MAX_ANCESTORS {
                found[MAX_ANCESTORS - 1] = base;
            } else {
                found.push(base);
            }
        }
        found
    }

    pub fn holds(&self, commit: &str, file: &str) -> bool {
        self.git(&["cat-file", "-e", &format!("{commit}:{file}")]).is_some()
    }

    pub fn slug(&self) -> Result<String, String> {
        self.git(&["config", "--local", "--no-includes", "--get-all", "remote.origin.url"])
            .as_deref().and_then(repo_slug)
            .and_then(|s| s.strip_prefix("github.com/").map(str::to_owned))
            .ok_or_else(|| ORIGIN_ERROR.into())
    }

    pub fn github(&self, commit: &str) -> Result<GithubSource, String> {
        self.github_from(commit, None)
    }

    /// A branch is evidence of publication, never the revision to execute.
    /// Compare it to validated tracking refs; never use it to build a Git command.
    pub fn github_from(&self, commit: &str, branch_hint: Option<&str>) -> Result<GithubSource, String> {
        if !sha(commit) { return Err(UNPUBLISHED.into()); }
        if branch_hint.is_some_and(|name| name == "HEAD" || name.starts_with("refs/")
            || name.starts_with("origin/") || !cloud::source_branch(name)) {
            return Err(NO_BRANCH.into());
        }
        let slug = self.slug()?;
        let default_ref = self.git(&["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"]).ok_or(CONTROL_ERROR)?;
        let default = default_ref.strip_prefix(ORIGIN).filter(|b| cloud::source_branch(b)).ok_or(CONTROL_ERROR)?;
        let control = self.oid(&default_ref).ok_or(CONTROL_ERROR)?;
        let refs = self.git(&["for-each-ref", &format!("--contains={commit}"), "--format=%(refname):%(objectname)", ORIGIN])
            .ok_or(UNPUBLISHED)?;
        let (branch, tip) = refs.lines().filter_map(|line| line.strip_prefix(ORIGIN)?.split_once(':'))
            .filter(|(name, tip)| *name != "HEAD" && cloud::source_branch(name) && sha(tip))
            .filter(|(name, _)| branch_hint.is_none_or(|requested| requested == *name))
            .min_by_key(|(name, tip)| (*tip != commit, *name != default))
            .ok_or(if branch_hint.is_some() { NO_BRANCH } else { UNPUBLISHED })?;
        if branch == default && tip != control {
            return Err("la referencia de control cambió durante la propuesta; vuelve a prepararla".into());
        }
        let base = self.git(&["merge-base", commit, &control]).filter(|b| sha(b));
        let source = GithubSource { slug, default: default.into(), control, branch: branch.into(), tip: tip.into(), base };
        source.validate()?;
        Ok(source)
    }
}
