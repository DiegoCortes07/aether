//! Publishing listed branches (odd/tasks/aether-self-sufficient.md S3): push each one to `origin` without force and open
//! one PR per branch with `gh`, after ONE confirmation. The user's «sí» runs `run` and its report IS the answer (a
//! confirmed op does not go back to the model), so the report names every branch's outcome and PR address. Uncommitted
//! files are never committed; a branch whose remote copy has commits it lacks is left out with what to do.
use crate::aether::push_safety;
use crate::aether::workspace::{self, Runner};
use std::path::{Path, PathBuf};

const MAX_BRANCHES: usize = 10;
const MAX_TITLE: usize = 200;
const MAX_BODY: usize = 4000;

/// One listed branch, pinned to the commit the user was shown.
#[derive(Debug, Clone)]
pub(in crate::aether) struct Branch {
    pub name: String,
    pub oid: String,
    /// Commits of this branch on no `origin/*` ref.
    pub outgoing: usize,
    /// The branch's own commit on `origin`, when it is there already.
    pub on_remote: Option<String>,
    pub open_pr: Option<String>,
    /// Why it is left out (diverged from its remote copy); nothing is done with it.
    pub skip: Option<String>,
}

#[derive(Debug, Clone)]
pub(in crate::aether) struct Publish {
    pub folder: PathBuf,
    /// The GitHub address `origin` had when the user was asked; a different one at run time stops everything.
    pub url: String,
    pub base: String,
    pub branches: Vec<Branch>,
    pub pr: bool,
    pub title: String,
    pub body: String,
    /// Commits that leave in all, checked for credentials and sensitive paths before asking.
    pub checked: usize,
}

fn git(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Option<(i32, String)> {
    runner.run("git", &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>(), dir).ok()
}
fn ok_out(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Option<String> {
    git(runner, dir, args).filter(|(code, _)| *code == 0).map(|(_, out)| out.trim().to_owned())
}
fn first_line(s: &str) -> String { crate::assistant::clean(s.lines().find(|l| !l.trim().is_empty()).unwrap_or(""), 200) }
fn oid(s: &str) -> bool { (s.len() == 40 || s.len() == 64) && s.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) }

/// A local branch name git accepts and that cannot be read as an option or a refspec.
fn valid_branch(runner: &dyn Runner, dir: &Path, name: &str) -> Result<(), String> {
    let plain = !name.is_empty() && name.chars().count() <= 200 && !name.starts_with('-')
        && !name.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, ':' | '~' | '^' | '?' | '*' | '[' | '\\'));
    if plain && git(runner, dir, &["check-ref-format", "--branch", name]).is_some_and(|(code, _)| code == 0) { Ok(()) }
    else { Err(format!("«{}» no es un nombre de rama válido", crate::assistant::clean(name, 80))) }
}

/// The open PR whose head is `branch`, when `gh` can tell.
fn open_pr(runner: &dyn Runner, dir: &Path, branch: &str) -> Result<Option<String>, String> {
    let args: Vec<String> = ["pr", "list", "--head", branch, "--state", "open", "--limit", "1", "--json", "url"].iter().map(|s| (*s).to_owned()).collect();
    match runner.run("gh", &args, dir) {
        Ok((0, out)) => {
            let list: serde_json::Value = serde_json::from_str(out.trim()).map_err(|_| "gh respondió algo que no es una lista de PRs".to_owned())?;
            Ok(list.get(0).and_then(|p| p["url"].as_str()).map(str::to_owned))
        }
        Ok((_, out)) => Err(format!("gh no pudo consultar las PRs ({}); para subir sin abrir PRs usa pr:false", first_line(&out))),
        Err(_) => Err("gh no está disponible, así que no puedo abrir PRs; para subir sin abrir PRs usa pr:false".into()),
    }
}

/// Everything checked before the user is asked: the remote, each branch and its commit, what leaves (scanned), open PRs.
pub(in crate::aether) fn plan(runner: &dyn Runner, dir: &Path, names: &[String], base: &str, pr: bool, title: &str, body: &str) -> Result<Publish, String> {
    let url = workspace::origin_url(runner, dir)?;
    let mut unique: Vec<String> = Vec::new();
    for n in names.iter().map(|n| n.trim()) { if !unique.iter().any(|u| u == n) { unique.push(n.to_owned()); } }
    if unique.is_empty() { return Err("falta «branches»: la lista de ramas locales a subir (git_status dice cuáles tienen commits sin subir)".into()); }
    if unique.len() > MAX_BRANCHES { return Err(format!("son demasiadas ramas de una vez (máximo {MAX_BRANCHES})")); }
    let base = if base.trim().is_empty() {
        super::default_branch(runner, dir).map(|(name, _)| name).ok_or("no sé cuál es la rama principal; dime la base de las PRs (base)")?
    } else {
        let base = base.trim().to_owned();
        valid_branch(runner, dir, &base)?;
        base
    };
    if pr && ok_out(runner, dir, &["rev-parse", "--verify", "--quiet", &format!("refs/remotes/origin/{base}^{{commit}}")]).is_none() {
        return Err(format!("«{base}» no está en origin, así que no puede ser la base de una PR"));
    }
    if title.chars().count() > MAX_TITLE || body.chars().count() > MAX_BODY || title.chars().any(char::is_control) {
        return Err("el título o la descripción de la PR son demasiado largos o tienen caracteres de control".into());
    }
    if !title.trim().is_empty() && unique.len() > 1 { return Err("un título propio solo vale para una rama; con varias, cada PR toma el de sus commits".into()); }
    let mut branches = Vec::new();
    for name in unique {
        valid_branch(runner, dir, &name)?;
        let tip = ok_out(runner, dir, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}^{{commit}}")]).filter(|o| oid(o))
            .ok_or_else(|| format!("no hay una rama local «{}»", crate::assistant::clean(&name, 80)))?;
        let outgoing = ok_out(runner, dir, &["rev-list", "--count", &tip, "--not", "--remotes=origin"]).and_then(|n| n.parse::<usize>().ok())
            .ok_or("no pude contar los commits que saldrían")?;
        let on_remote = ok_out(runner, dir, &["rev-parse", "--verify", "--quiet", &format!("refs/remotes/origin/{name}^{{commit}}")]).filter(|o| oid(o));
        // Never a force push: a remote copy that is not an ancestor of the local tip has commits this branch lacks.
        let skip = on_remote.as_ref().filter(|remote| *remote != &tip)
            .filter(|remote| !git(runner, dir, &["merge-base", "--is-ancestor", remote.as_str(), tip.as_str()]).is_some_and(|(code, _)| code == 0))
            .map(|_| format!("origin/{name} tiene commits que tu rama no tiene; trae esos cambios primero (git pull --rebase) y vuelve a pedírmelo"));
        let open = if pr && name != base && skip.is_none() { open_pr(runner, dir, &name)? } else { None };
        branches.push(Branch { name, oid: tip, outgoing, on_remote, open_pr: open, skip });
    }
    let todo: Vec<&Branch> = branches.iter().filter(|b| b.skip.is_none() && (b.on_remote.as_deref() != Some(b.oid.as_str()) || (pr && b.name != base && b.open_pr.is_none()))).collect();
    if todo.is_empty() {
        let why: Vec<String> = branches.iter().map(|b| match (&b.skip, &b.open_pr) {
            (Some(s), _) => format!("{}: {s}", b.name),
            (None, Some(url)) => format!("{}: ya está en origin y su PR está abierta ({url})", b.name),
            _ => format!("{}: ya está en origin", b.name),
        }).collect();
        return Err(format!("no hay nada que subir ni PRs que abrir: {}", why.join("; ")));
    }
    let tips: Vec<String> = todo.iter().map(|b| b.oid.clone()).collect();
    let checked = push_safety::inspect_outgoing(runner, dir, &tips, "origin")?;
    Ok(Publish { folder: dir.to_path_buf(), url, base, branches, pr, title: title.trim().to_owned(), body: body.trim().to_owned(), checked })
}

impl Publish {
    fn pushes(&self, b: &Branch) -> bool { b.skip.is_none() && b.on_remote.as_deref() != Some(b.oid.as_str()) }
    fn opens_pr(&self, b: &Branch) -> bool { self.pr && b.skip.is_none() && b.name != self.base && b.open_pr.is_none() }

    /// A push straight into the base branch skips review: that one needs the typed phrase.
    pub(in crate::aether) fn danger(&self) -> Vec<String> {
        if self.branches.iter().any(|b| b.name == self.base && self.pushes(b)) {
            vec![format!("sube commits directamente a «{}», sin PR ni revisión", self.base)]
        } else { vec![] }
    }

    /// The sentence of the question: where, what each branch gets, and what was checked.
    pub(in crate::aether) fn summary(&self) -> String {
        let rows: Vec<String> = self.branches.iter().map(|b| {
            let what = match (&b.skip, self.pushes(b), self.opens_pr(b)) {
                (Some(_), ..) => "no se sube: su copia en origin tiene commits que ella no".to_owned(),
                (None, true, true) => format!("{} commit(s) nuevo(s) y PR nueva a {}", b.outgoing, self.base),
                (None, true, false) => match &b.open_pr { Some(url) => format!("{} commit(s) nuevo(s); su PR ya está abierta ({url})", b.outgoing), None => format!("{} commit(s) nuevo(s), sin PR", b.outgoing) },
                (None, false, true) => format!("ya está en origin; abro su PR a {}", self.base),
                (None, false, false) => "ya está en origin; nada que hacer".to_owned(),
            };
            format!("{} ({what})", crate::assistant::clean(&b.name, 80))
        }).collect();
        let title = if self.title.is_empty() { String::new() } else { format!(" Título de la PR: «{}».", crate::assistant::clean(&self.title, 120)) };
        format!("subir a origin ({}) desde {}, sin forzar y sin ejecutar los hooks de git: {}. Revisé los {} commit(s) que saldrían: sin credenciales ni rutas sensibles. No commiteo nada de lo que esté sin commitear.{title}",
            crate::assistant::clean(&self.url, 120), crate::assistant::clean(&self.folder.to_string_lossy(), 160), rows.join("; "), self.checked)
    }

    pub(in crate::aether) fn target(&self) -> String {
        format!("{} | {}", self.folder.to_string_lossy(), self.branches.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(","))
    }
}

/// After the user's yes: push each pinned commit, set its upstream, open the PRs; one line per branch. `Err` only when
/// nothing at all could be done.
pub(in crate::aether) fn run(runner: &dyn Runner, p: &Publish) -> Result<String, String> {
    if workspace::origin_url(runner, &p.folder)? != p.url { return Err("el remoto «origin» cambió desde que te lo mostré; no subí nada".into()); }
    let mut lines = Vec::new();
    let mut done = 0;
    for b in &p.branches {
        let name = crate::assistant::clean(&b.name, 80);
        if let Some(why) = &b.skip { lines.push(format!("{name}: no la subí; {why}")); continue; }
        let mut pushed = !p.pushes(b);
        if p.pushes(b) {
            let refspec = format!("{}:refs/heads/{}", b.oid, b.name);
            match git(runner, &p.folder, &["push", "--no-verify", "--no-follow-tags", "--recurse-submodules=no", "origin", &refspec]) {
                Some((0, _)) => {
                    pushed = true;
                    done += 1;
                    let still = ok_out(runner, &p.folder, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{}^{{commit}}", b.name)]).is_some_and(|o| o == b.oid);
                    let tracked = still && ok_out(runner, &p.folder, &["branch", &format!("--set-upstream-to=origin/{}", b.name), &b.name]).is_some();
                    lines.push(format!("{name}: subida ({} commit(s) nuevo(s)){}", b.outgoing, if tracked { "" } else { "; no pude configurar su seguimiento de origin" }));
                }
                Some((_, out)) if out.contains("non-fast-forward") || out.contains("[rejected]") || out.contains("fetch first") =>
                    lines.push(format!("{name}: origin la rechazó porque tiene commits que tu rama no; trae esos cambios (git pull --rebase) y vuelve a pedírmelo")),
                Some((_, out)) => lines.push(format!("{name}: git push falló: {}", first_line(&out))),
                None => lines.push(format!("{name}: no se pudo ejecutar git push")),
            }
        }
        if let Some(url) = &b.open_pr { lines.push(format!("{name}: su PR ya estaba abierta: {url}")); }
        if pushed && p.opens_pr(b) {
            let mut args: Vec<String> = ["pr", "create", "--base", &p.base, "--head", &b.name].iter().map(|s| (*s).to_owned()).collect();
            if p.title.is_empty() { args.push("--fill".into()); } else { args.extend(["--title".into(), p.title.clone(), "--body".into(), p.body.clone()]); }
            match runner.run("gh", &args, &p.folder) {
                Ok((0, out)) => {
                    done += 1;
                    let url = out.lines().rev().map(str::trim).find(|l| l.starts_with("https://")).unwrap_or("(gh no devolvió la dirección)");
                    lines.push(format!("{name}: PR abierta a {}: {url}", p.base));
                }
                Ok((_, out)) => lines.push(format!("{name}: no pude abrir la PR: {}", first_line(&out))),
                Err(why) => lines.push(format!("{name}: no pude abrir la PR: {}", crate::assistant::clean(&why, 120))),
            }
        }
    }
    let report = lines.join("\n");
    if done == 0 { Err(format!("no subí ni abrí nada:\n{report}")) } else { Ok(report) }
}

#[cfg(test)]
#[path = "publish_tests.rs"]
pub(crate) mod tests;
