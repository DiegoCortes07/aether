//! What a deferred integration is asked about: the branches that go in and the work it waits for. A branch is what gets
//! integrated, so it is the identity; a mission, of this run or recorded by an earlier one, is one more way of naming
//! it. That is how work whose mission AETHER no longer holds, or that the user stopped, can still be asked for.
use super::{folder_key, Expected, Mode};
use crate::aether::dispatch::tools::Mission;
use crate::aether::resolve::NO_WORKTREE;
use crate::aether::{workspace, Call};
use crate::assistant::{clean, redact};
use crate::persistence::MissionBrief;
use aether_worktrees::{git, integrate, status};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Branches a refusal lists before saying how many more there are.
const BRANCHES_SHOWN: usize = 12;

/// A name the call gave. As a branch, a branch's own name wins over a mission's.
#[derive(Debug, Clone)]
pub(super) struct Name {
    text: String,
    as_branch: bool,
}

/// The names the call gives under `key`: none when it is absent or empty.
pub(super) fn names(call: &Call, key: &str) -> Result<Vec<Name>, String> {
    let wrong = || format!("«{key}» debe ser una lista de nombres no vacíos (rama, o id o slug de misión)");
    let items = match call.args.get(key) {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(items)) => items,
        Some(_) => return Err(wrong()),
    };
    items
        .iter()
        .map(|item| match item.as_str().map(str::trim) {
            Some(text) if !text.is_empty() => Ok(Name { text: text.to_owned(), as_branch: matches!(key, "branches" | "only") }),
            _ => Err(wrong()),
        })
        .collect()
}

/// The branches the call names, under any of the names that list goes by (`only` in the other integration tools): none
/// when it gives no list. An empty one, or one under another name, is no way to ask for them all.
pub(super) fn batch_names(call: &Call) -> Result<Vec<Name>, String> {
    const KEYS: [&str; 3] = ["branches", "only", "missions"];
    let mut found = Vec::new();
    for key in KEYS { found.extend(names(call, key)?); }
    let lists = call.args.as_object().into_iter().flatten().filter(|(key, value)| *key != "wait_for" && value.is_array());
    for (key, _) in lists {
        if found.is_empty() || !KEYS.contains(&key.as_str()) {
            let key = clean(key, 40);
            return Err(format!("«{key}» no nombra ninguna rama: ponlas en «branches», o quítalo para programar todas las pendientes"));
        }
    }
    Ok(found)
}

/// A mission, as far as naming its branch goes.
struct Known {
    id: String,
    slug: String,
    branch: String,
    worktree: PathBuf,
    /// Where it was launched from; only a mission of this run says it.
    source: Option<PathBuf>,
    discarded: bool,
}

impl Known {
    /// The main checkout of its repository; `None` for a recorded mission whose worktree is gone.
    fn repo(&self) -> Option<PathBuf> {
        match &self.source {
            Some(source) => Some(main_checkout(source)),
            None => workspace::worktree_project(&self.worktree).map(|tree| tree.parent),
        }
    }
}

/// The main checkout of the repository `path` is a worktree of, or `path` itself.
fn main_checkout(path: &Path) -> PathBuf {
    workspace::worktree_project(path).map_or_else(|| path.to_path_buf(), |tree| tree.parent)
}

/// The slug and the id in the name of a mission's branch, `aether/<slug>-<id>`.
fn mission_parts(branch: &str) -> Option<(&str, &str)> {
    let (slug, id) = branch.strip_prefix("aether/")?.rsplit_once('-')?;
    (!slug.is_empty() && id.len() == 6 && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some((slug, id))
}

/// Whether `text` is short for `branch`: its last part, or the slug or the id of a mission's.
fn short_for(text: &str, branch: &str) -> bool {
    branch.rsplit('/').next() == Some(text) || mission_parts(branch).is_some_and(|(slug, id)| text == slug || text == id)
}

/// `a, b y 3 más`.
fn listed(names: &[String]) -> String {
    let shown = names.iter().take(BRANCHES_SHOWN).map(|name| clean(name, 120)).collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(BRANCHES_SHOWN) {
        0 => shown,
        more => format!("{shown} y {more} más"),
    }
}

/// The missions names are looked up in, newest first: this run's, then the ones earlier runs recorded.
pub(super) struct Book(Vec<Known>);

impl Book {
    pub(super) fn new(missions: &[Mission], recorded: Vec<MissionBrief>) -> Self {
        let mut known: Vec<Known> = missions
            .iter()
            .rev()
            .map(|m| Known {
                id: m.request.id.clone(),
                slug: m.request.plan.slug.clone(),
                branch: m.request.plan.branch.clone(),
                worktree: m.request.plan.path.clone(),
                source: Some(m.request.plan.repo.clone()),
                discarded: m.discarded,
            })
            .collect();
        for brief in recorded {
            if !known.iter().any(|m| m.id == brief.id) {
                known.push(Known { id: brief.id, slug: brief.slug, branch: brief.branch, worktree: brief.worktree.into(), source: None, discarded: false });
            }
        }
        Self(known)
    }

    fn named<'a>(&'a self, text: &'a str) -> impl Iterator<Item = &'a Known> {
        self.0.iter().filter(move |m| m.id == text || m.slug == text || m.branch == text)
    }

    /// The repository of a batch, told before any git command runs: `asked` (the call's `repo`), the one its missions
    /// share, or the only one AETHER knows missions of. `awaited` only hints at it: other work may be anywhere.
    pub(super) fn repository(&self, batch: &[Name], awaited: &[Name], asked: Option<&str>) -> Result<PathBuf, String> {
        let mut shared: Option<PathBuf> = None;
        for name in batch {
            let Some(mission) = self.named(&name.text).next() else { continue };
            if mission.branch.is_empty() {
                return Err(format!("la misión «{}» ({}): {NO_WORKTREE}", mission.slug, mission.id));
            }
            let Some(repo) = self.named(&name.text).find_map(Known::repo) else { continue };
            // A branch may be called like a mission of another repository: the one asked for decides.
            if name.as_branch && asked.is_some() { continue; }
            match &shared {
                Some(first) if folder_key(first) != folder_key(&repo) => {
                    return Err("todas las ramas de una integración diferida deben ser del mismo repositorio".into());
                }
                _ => shared = Some(repo),
            }
        }
        if let Some(asked) = asked {
            let asked = main_checkout(Path::new(asked));
            return match shared {
                Some(shared) if folder_key(&shared) != folder_key(&asked) => Err(format!(
                    "el argumento «repo» ({}) no coincide con el repositorio de las misiones ({})",
                    clean(&redact(&asked.to_string_lossy()), 120),
                    clean(&redact(&shared.to_string_lossy()), 120),
                )),
                _ => Ok(asked),
            };
        }
        if let Some(repo) = shared.or_else(|| awaited.iter().find_map(|name| self.named(&name.text).find_map(Known::repo))) {
            return Ok(repo);
        }
        let mut repos: Vec<PathBuf> = Vec::new();
        for repo in self.0.iter().filter(|m| !m.branch.is_empty()).filter_map(Known::repo) {
            if !repos.iter().any(|seen| folder_key(seen) == folder_key(&repo)) { repos.push(repo); }
        }
        // None of the names is a mission's: they may be branches, but of which repository.
        let unknown: Vec<String> = batch.iter().map(|name| format!("«{}»", clean(&name.text, 80))).collect();
        let unknown = if unknown.is_empty() { String::new() } else { format!("no conozco ninguna misión {}: ", unknown.join(", ")) };
        match repos.as_slice() {
            [only] => Ok(only.clone()),
            [] => Err(format!("{unknown}indica en «repo» la ruta absoluta del repositorio")),
            many => {
                let many: Vec<String> = many.iter().map(|repo| redact(&repo.to_string_lossy())).collect();
                Err(format!("{unknown}indica en «repo» cuál de estos repositorios: {}", listed(&many)))
            }
        }
    }

    /// The local branch `name` stands for: the one called so, or the only one it is short for, of a mission of this run or
    /// of an earlier one. Given as a mission, the one of this run called so.
    fn branch(&self, name: &Name, branches: &[String]) -> Result<Option<String>, String> {
        let exact = || branches.iter().find(|branch| **branch == name.text).cloned();
        let mission = || self.named(&name.text).find(|m| m.source.is_some() && branches.contains(&m.branch)).map(|m| m.branch.clone());
        let found = if name.as_branch { exact() } else { mission().or_else(exact) };
        if found.is_some() { return Ok(found); }
        let mut fits: Vec<String> = mission().into_iter().collect();
        for branch in branches.iter().filter(|branch| short_for(&name.text, branch)) {
            if !fits.contains(branch) { fits.push(branch.clone()); }
        }
        if fits.len() > 1 {
            return Err(format!("«{}» puede ser {}: usa el nombre completo de la rama", clean(&name.text, 80), listed(&fits)));
        }
        Ok(fits.pop())
    }

    fn refuse_discarded(&self, name: &Name) -> Result<(), String> {
        match self.named(&name.text).next().filter(|m| m.discarded) {
            Some(m) => Err(format!("la misión «{}» ({}) ya fue descartada con /discard", m.slug, m.id)),
            None => Ok(()),
        }
    }

    /// The entry of `branch`, tied to its mission when one is known.
    fn expected(&self, branch: &str, branches: &[String]) -> Expected {
        if let Some(m) = self.0.iter().find(|m| m.branch == branch) {
            return Expected { mission: m.id.clone(), slug: m.slug.clone(), branch: branch.to_owned(), worktree: m.worktree.clone(), tip: None };
        }
        // Said by its slug only while no other branch answers to it.
        let slug = mission_parts(branch).map(|(slug, _)| slug).filter(|slug| branches.iter().filter(|b| short_for(slug, b)).count() == 1);
        Expected { mission: String::new(), slug: slug.unwrap_or(branch).to_owned(), branch: branch.to_owned(), worktree: PathBuf::new(), tip: None }
    }

    /// The branches `names` stand for, each once.
    pub(super) fn batch(&self, dir: &Path, names: &[Name], branches: &[String]) -> Result<Vec<Expected>, String> {
        let mut found: Vec<Expected> = Vec::new();
        for name in names {
            let Some(branch) = self.branch(name, branches)? else {
                self.refuse_discarded(name)?;
                return Err(format!("no encontré ninguna rama ni misión «{}» en {}{}", clean(&name.text, 80), redact(&dir.to_string_lossy()), pending(dir)));
            };
            if !found.iter().any(|e| e.branch == branch) { found.push(self.expected(&branch, branches)); }
        }
        Ok(found)
    }

    /// The work `names` stand for, only to wait for it: any mission, one that works on a plain folder or in another
    /// repository included, or a branch of this one. What `batch` already has is waited for anyway.
    pub(super) fn awaited(&self, dir: &Path, names: &[Name], branches: &[String], batch: &[Expected]) -> Result<Vec<Expected>, String> {
        let mut found: Vec<Expected> = Vec::new();
        for name in names {
            self.refuse_discarded(name)?;
            let entry = match self.named(&name.text).next() {
                Some(m) => Expected { mission: m.id.clone(), slug: m.slug.clone(), branch: m.branch.clone(), worktree: m.worktree.clone(), tip: None },
                None => {
                    let branch = self.batch(dir, std::slice::from_ref(name), branches)?.remove(0);
                    Expected { worktree: checked_out(dir, &branch.branch)?, ..branch }
                }
            };
            let same = |e: &Expected| if entry.branch.is_empty() { e.mission == entry.mission } else { e.branch == entry.branch };
            if !batch.iter().chain(&found).any(same) { found.push(entry); }
        }
        Ok(found)
    }

    /// Every branch of `plan` but the base, for a call that names none.
    pub(super) fn every(&self, plan: &integrate::Plan, branches: &[String]) -> Vec<Expected> {
        plan.entries.iter().filter_map(|e| e.branch.as_deref()).filter(|b| *b != plan.base.branch).map(|b| self.expected(b, branches)).collect()
    }
}

/// Local branches and the commit each one is at.
pub(in crate::aether) type Tips = BTreeMap<String, String>;

/// The local branches of the repository at `dir`.
pub(in crate::aether) fn tips(dir: &Path) -> Result<Tips, String> {
    let refs = git::stdout_of(dir, &["for-each-ref", "--format=%(objectname) %(refname)", "refs/heads"])?;
    Ok(refs.lines().filter_map(|line| {
        let (tip, name) = line.trim().split_once(' ')?;
        Some((name.strip_prefix("refs/heads/")?.to_owned(), tip.to_owned()))
    }).collect())
}

/// The worktree `branch` is checked out in; empty for none.
fn checked_out(dir: &Path, branch: &str) -> Result<PathBuf, String> {
    let tree = git::worktrees(dir)?.into_iter().find(|tree| tree.branch.as_deref() == Some(branch));
    Ok(tree.map(|tree| tree.path).unwrap_or_default())
}

/// Whether branch `base` already holds `commit`.
pub(in crate::aether) fn in_base(repo: &Path, base: &str, commit: &str) -> bool {
    git::run(repo, ["merge-base", "--is-ancestor", commit, &format!("refs/heads/{base}")]).is_ok_and(|out| out.success())
}

/// «; por integrar: a, b» with the branches that hold commits the base lacks, or nothing when it cannot be told.
fn pending(dir: &Path) -> String {
    let Ok(plan) = integrate::plan(dir, &integrate::Request { verify: integrate::VerifyChoice::None, ..Default::default() }) else { return String::new() };
    let ahead: Vec<String> = plan.entries.iter().filter(|e| e.ahead > 0).filter_map(|e| e.branch.clone()).collect();
    if ahead.is_empty() { String::new() } else { format!("; por integrar: {}", listed(&ahead)) }
}

/// The branches with commits the base lacks that `plan` does not look at, because they have no worktree.
fn without_worktree(plan: &integrate::Plan) -> Vec<String> {
    let base = format!("--no-merged=refs/heads/{}", plan.base.branch);
    let ahead = git::stdout_of(&plan.checkout, &["for-each-ref", base.as_str(), "--format=%(refname)", "refs/heads"]).unwrap_or_default();
    ahead.lines().filter_map(|line| line.trim().strip_prefix("refs/heads/"))
        .filter(|branch| !plan.entries.iter().any(|e| e.branch.as_deref() == Some(*branch)))
        .map(str::to_owned).collect()
}

/// What a batch ended up with.
pub(super) struct Selection {
    pub items: Vec<Expected>,
    /// What stays out and why, one per branch.
    pub out: Vec<String>,
}

/// Whether a branch can go in: as it is now, or once whoever works on it has finished.
enum Fit {
    In,
    /// It holds no commit the base lacks, and nobody is adding any.
    Nothing,
    Out(String),
}

fn fit(plan: &integrate::Plan, entry: &integrate::PlanEntry, busy: bool) -> Result<Fit, String> {
    if entry.action != integrate::Action::Skip {
        return Ok(if entry.ahead > 0 || busy { Fit::In } else { Fit::Nothing });
    }
    let branch = entry.branch.as_deref().unwrap_or_default();
    let Some(facts) = status::of_branch(&plan.checkout, &plan.base, branch)? else { return Ok(Fit::Out(entry.reason.clone())) };
    // What no agent undoes by finishing its work.
    let lasting = facts.state == status::State::Base || facts.main_worktree || facts.prunable;
    let clear = facts.locked.is_none() && facts.operation.is_none() && (facts.worktree.is_none() || facts.uncommitted == Some(0));
    Ok(match (lasting, busy) {
        (false, true) => Fit::In,
        (false, false) if clear && entry.ahead == 0 => Fit::Nothing,
        _ => Fit::Out(entry.reason.clone()),
    })
}

/// The candidates `plan` lets in. Asked for by name, one that cannot go in refuses the call, with every reason at once;
/// asked for «all», it stays out and that is said.
pub(super) fn select(plan: &integrate::Plan, candidates: Vec<Expected>, named: bool, mode: Mode, busy: &dyn Fn(&Expected) -> bool) -> Result<Selection, String> {
    let empty = format!("sin commits por delante de «{}»", clean(&plan.base.branch, 80));
    let mut selection = Selection { items: Vec::new(), out: Vec::new() };
    let mut wrong = Vec::new();
    for mut item in candidates {
        let Some(entry) = plan.entries.iter().find(|e| e.branch.as_deref() == Some(item.branch.as_str())) else { continue };
        // Git knows where the branch is checked out now, whatever a mission recorded.
        item.worktree = entry.worktree.clone().unwrap_or_default();
        item.tip = entry.head.clone();
        let said = |why: &str| format!("«{}»: {}", clean(&item.slug, 80), clean(&redact(why), 300));
        match fit(plan, entry, busy(&item))? {
            Fit::In => selection.items.push(item),
            Fit::Nothing if !named => {}
            Fit::Nothing => {
                selection.out.push(said(&empty));
                // Its card still offers to clean it up.
                if mode == Mode::ConfirmWhenReady { selection.items.push(item); }
            }
            Fit::Out(why) if named => wrong.push(said(&why)),
            Fit::Out(why) => selection.out.push(said(&why)),
        }
    }
    let bare = if named { Vec::new() } else { without_worktree(plan) };
    if !bare.is_empty() { selection.out.push(format!("sin worktree: {} (nómbralas si también las quieres)", listed(&bare))); }
    if !wrong.is_empty() {
        return Err(format!("no programé el lote: {}. Resuélvelo o pídelo sin esas ramas", wrong.join("; ")));
    }
    if selection.items.is_empty() {
        let why = if selection.out.is_empty() { String::new() } else { format!(": {}", selection.out.join("; ")) };
        let any = if why.is_empty() { "por integrar" } else { "que pueda integrar" };
        return Err(format!("no hay ramas {any} en «{}»{why}", clean(&plan.base.branch, 80)));
    }
    Ok(selection)
}
