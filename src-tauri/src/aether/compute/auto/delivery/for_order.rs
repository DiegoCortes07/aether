//! A delivery as an order of the chat uses it: one branch, the order's own, checked in the cloud and left where it is.
//! Joining, repairing, moving another branch and installing belong to the order. Its id is chosen by the order before
//! anything starts, so the same one is found again after a restart, and nothing is started twice.
use super::loop_runner::{cancel_delivery, discover_matching_gce, prepare_delivery, resume_delivery, start_delivery, NO_REPAIRS};
use super::store::{self as registry, DeliveryRecord};
use super::{BinaryCopy, DeliveryPhase, DeliveryPlatform, DeliveryRequest, RECIPE};
use crate::aether::compute::auto::{chat::Link, Io, AGAIN, PREPARE, SCRIPT};
use crate::aether::compute::{machines::{self, MachineTrust}, source::Checkout, store::Store, vm::gcloud::{self, VmPreflight}};
use crate::aether::{workspace::Runner, Aether};
use crate::collector::now_ms;
use aether_run::windows_release;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A machine is turned on, looked at, and brought up to date at most: nothing else can be missing after that.
const PREPARATIONS: usize = 3;
const BEAT: Duration = Duration::from_millis(200);

/// What is checked: one commit, the last of its branch. `id`: 32 hexadecimal digits that nobody else uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) struct Ask { pub id: String, pub branch: String, pub commit: String, pub build: bool }

/// Every file of the program, with its SHA-256.
pub(in crate::aether) type Built = Vec<(PathBuf, String)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) enum Ended {
    Passed { commit: String, checks: Vec<&'static str>, files: Built },
    /// The code is what failed.
    Failed { check: String, output: String },
    /// Somebody cancelled it.
    Cancelled,
    /// The branch does not end at that commit any more. Nothing was started.
    Moved,
    /// Somebody else uses what it needs.
    Busy(String),
    /// The machine does not answer. It goes on where it was once it does.
    Silent(String),
    /// Only the user can move it on.
    Yours(String),
    /// The cloud cannot check this project, and why.
    Nowhere(String),
    /// The machine, or the way to it, failed: only another delivery can go on.
    Broken(String),
}

/// How whoever follows a check hears of it, and stops following it.
pub(in crate::aether) struct Hooks<'a> {
    /// Where it is now.
    pub say: &'a dyn Fn(&str),
    /// What had to be done for it, once it was done.
    pub did: &'a dyn Fn(String),
    pub go_on: &'a dyn Fn() -> bool,
}

pub(in crate::aether) struct Cloud { data: PathBuf, runner: Arc<dyn Runner>, root: PathBuf, link: Link }

impl Aether {
    pub(in crate::aether) fn cloud_for_orders(&self, root: &Path) -> Result<Cloud, String> {
        let data = self.assistant.memory().and_then(|memory| memory.live_data_dir()).ok_or("no hay una carpeta de datos donde llevar el registro de la nube")?;
        Ok(Cloud { data, runner: self.runner.clone(), root: root.to_owned(), link: self.cloud_link() })
    }
}

impl Cloud {
    fn with<T>(&self, hooks: &Hooks<'_>, work: impl FnOnce(&mut Store, &Checkout<'_>, &str, &Io<'_>) -> Result<T, String>) -> Result<T, String> {
        let mut db = Store::open(&self.data)?;
        let repo = Checkout::new(self.runner.as_ref(), &self.root);
        let project = db.project(&repo.project_key()?)?;
        let wait = |time: Duration| {
            let start = Instant::now();
            while (hooks.go_on)() && start.elapsed() < time { std::thread::sleep(BEAT.min(time)); }
            (hooks.go_on)()
        };
        work(&mut db, &repo, &project, &Io { events: None, now: &now_ms, request: &*self.link, wait: &wait, say: hooks.say })
    }

    /// Checks a commit, from wherever its delivery is. It can take more than an hour. `None`: it stopped following it.
    pub(in crate::aether) fn check(&self, ask: &Ask, hooks: &Hooks<'_>) -> Option<Ended> {
        let ended = self.with(hooks, |db, repo, project, io| Ok(follow(db, repo, project, ask, hooks, io)));
        (hooks.go_on)().then(|| ended.unwrap_or_else(Ended::Broken))
    }

    /// Stops it wherever it is. `false`: not yet.
    pub(in crate::aether) fn cancel(&self, id: &str) -> Result<bool, String> {
        self.with(&Hooks { say: &|_| {}, did: &|_| {}, go_on: &|| true }, |db, repo, project, io| match registry::find_optional(db, project, id)? {
            Some(rec) if !rec.state.phase.is_terminal() => cancel_delivery(db, repo, project, Some(id), io).map(|now| now.phase.is_terminal()),
            _ => Ok(true),
        })
    }

    /// What it built, as it is on this PC now.
    pub(in crate::aether) fn built(&self, id: &str) -> Result<Built, String> {
        let mut db = Store::open(&self.data)?;
        let project = db.project(&Checkout::new(self.runner.as_ref(), &self.root).project_key()?)?;
        let rec = registry::find_optional(&db, &project, id)?.ok_or("el registro de la nube ya no tiene esa entrega")?;
        let files = files(&rec);
        for (path, sha256) in &files {
            if std::fs::read(path).map(|bytes| aether_run::sha256(&bytes)).ok().as_ref() != Some(sha256) { return Err(format!("«{}» ya no es el archivo que se verificó", path.display())); }
        }
        Ok(files)
    }
}

fn files(rec: &DeliveryRecord) -> Built {
    let named = |copy: &BinaryCopy| (copy.path.clone(), copy.sha256.clone());
    rec.state.binaries_windows.iter().chain(&rec.state.binaries_linux).map(named).collect()
}

fn follow(db: &mut Store, repo: &Checkout<'_>, project: &str, ask: &Ask, hooks: &Hooks<'_>, io: &Io<'_>) -> Ended {
    let told = match registry::initialize(&db.conn).and_then(|_| registry::find_optional(db, project, &ask.id)) {
        Ok(Some(_)) => resume_delivery(db, repo, project, Some(&ask.id), io).map(|_| ()).map_err(|why| refused(db, why)),
        Ok(None) => start(db, repo, project, ask, hooks, io),
        Err(why) => Err(Ended::Broken(why)),
    };
    // What was written down is what counts, also when nobody could go on with it.
    match (registry::find_optional(db, project, &ask.id), told) {
        (Ok(Some(rec)), told) => read(db, &rec, project, told.err(), hooks, io),
        (_, Err(ended)) => ended,
        (_, Ok(())) => Ended::Broken("el registro de la nube perdió la entrega".into()),
    }
}

fn start(db: &mut Store, repo: &Checkout<'_>, project: &str, ask: &Ask, hooks: &Hooks<'_>, io: &Io<'_>) -> Result<(), Ended> {
    let request = DeliveryRequest {
        branches: Some(vec![ask.branch.clone()]), target: Some(ask.branch.clone()), max_repairs: Some(0), deliver_binaries: ask.build, integrate_target: false,
        platforms: if ask.build { Vec::new() } else { vec![DeliveryPlatform::Linux] }, ..DeliveryRequest::new(repo.root.to_owned())
    };
    for _ in 0..PREPARATIONS {
        let mut plan = prepare_delivery(db, repo, project, &request, io).map_err(|why| refused(db, why))?;
        if plan.target_base_sha != ask.commit { return Err(Ended::Moved); }
        // Only its checks: nobody asked for the program.
        if !ask.build { plan.platforms.clear(); }
        let Some(first) = plan.vm_preflight.take() else {
            return start_delivery(db, repo, &plan, &ask.id, io, hooks.go_on).map(|_| ()).map_err(|why| refused(db, why));
        };
        if !(hooks.go_on)() { return Err(Ended::Moved); }
        ready(db, project, first, hooks, io)?;
    }
    Err(Ended::Broken("la máquina sigue sin estar lista después de prepararla".into()))
}

/// Turns the machine on, or brings up to date what AETHER has in it: one thing, and then it is looked at again, because
/// what one that is off still needs is only a guess.
fn ready(db: &mut Store, project: &str, first: VmPreflight, hooks: &Hooks<'_>, io: &Io<'_>) -> Result<(), Ended> {
    let name = first.vm.name.clone();
    if first.start_vm { return turn_on(db, project, first, hooks, io); }
    if first.first_gcloud_ssh_bootstrap {
        return Err(Ended::Yours(format!("prepararla crea en este PC una clave de acceso a Google Cloud para «{name}», y eso no lo hago sin ti. {PREPARE}")));
    }
    gcloud::execute_preflight(db, project, &first, io, &*gcloud::runner_for(&db.dir)).map_err(Ended::Broken)?;
    (hooks.did)(format!("Actualicé lo que AETHER tiene en la VM «{name}»"));
    Ok(())
}

fn turn_on(db: &mut Store, project: &str, first: VmPreflight, hooks: &Hooks<'_>, io: &Io<'_>) -> Result<(), Ended> {
    let name = first.vm.name.clone();
    let only_on = VmPreflight { start_vm: true, upgrade_node: false, install_windows: false, first_gcloud_ssh_bootstrap: false, ..first };
    gcloud::execute_preflight(db, project, &only_on, io, &*gcloud::runner_for(&db.dir)).map_err(Ended::Broken)?;
    (hooks.did)(format!("Prendí la VM «{name}» de Google Cloud"));
    Ok(())
}

/// Where a delivery is, by what was written of it. `why`: what stopped whoever followed it.
fn read(db: &mut Store, rec: &DeliveryRecord, project: &str, why: Option<Ended>, hooks: &Hooks<'_>, io: &Io<'_>) -> Ended {
    let last = || rec.state.build_run_ids.last().and_then(|id| db.lookup(project, id).ok()).map(|run| run.plan.run.recipe.name.clone()).unwrap_or_default();
    let error = rec.state.error.clone().unwrap_or_else(|| "falló la entrega en la nube".into());
    match rec.state.phase {
        DeliveryPhase::Completed | DeliveryPhase::PreservedOnBranch => match rec.state.candidate_sha.clone() {
            Some(commit) => Ended::Passed { commit, checks: checks(rec), files: files(rec) },
            None => Ended::Broken("la entrega terminó sin decir qué commit comprobó".into()),
        },
        DeliveryPhase::Cancelled if rec.cancel_requested => Ended::Cancelled,
        // The machine restarted half way, and what it was doing was closed there.
        DeliveryPhase::Cancelled => Ended::Broken("la máquina perdió el trabajo a medio camino".into()),
        DeliveryPhase::Failed if error.ends_with(NO_REPAIRS) => Ended::Failed { check: named(&last()).into(), output: rec.state.last_diagnostics.join("\n") },
        DeliveryPhase::Failed => Ended::Broken(error),
        // It is open, and whoever followed it could not go on.
        _ => match why {
            Some(Ended::Busy(why)) => Ended::Busy(why),
            why => match wake(db, rec, project, hooks, io) {
                Ok(true) => Ended::Busy("la VM se había apagado; la prendí y retomo".into()),
                Ok(false) => Ended::Silent(match why { Some(Ended::Silent(why) | Ended::Broken(why) | Ended::Yours(why)) => why, _ => format!("«{}» no responde", rec.contract.build_machine) }),
                Err(ended) => ended,
            },
        },
    }
}

/// Turns on the machine of an open delivery when it is off. `false`: it is on, or nobody can tell.
fn wake(db: &mut Store, rec: &DeliveryRecord, project: &str, hooks: &Hooks<'_>, io: &Io<'_>) -> Result<bool, Ended> {
    let Ok(Some(machine)) = machines::get(&db.conn, &rec.contract.build_machine) else { return Ok(false) };
    let Some(vm) = discover_matching_gce(db, &machine, None).filter(|vm| !vm.is_running()) else { return Ok(false) };
    let off = VmPreflight { vm, start_vm: true, upgrade_node: false, install_windows: false, first_gcloud_ssh_bootstrap: false };
    turn_on(db, project, off, hooks, io).map(|_| true)
}

/// How the one that reads the result calls each thing that was checked.
fn named(recipe: &str) -> &'static str {
    match recipe {
        "full" => "las pruebas del proyecto",
        "release" => "la compilación para Linux",
        windows_release::RECIPE => "la compilación para Windows",
        RECIPE => "las pruebas y la compilación",
        _ => "la comprobación en la nube",
    }
}

fn checks(rec: &DeliveryRecord) -> Vec<&'static str> {
    let whole = rec.state.verified_deliver_run_id.is_some();
    [(whole || rec.state.verified_full_run_id.is_some(), "pruebas del proyecto"),
        (rec.state.verified_linux_run_id.is_some() || whole && rec.contract.platforms.contains(&DeliveryPlatform::Linux), "compilación para Linux"),
        (rec.state.verified_windows_run_id.is_some() || whole && rec.contract.platforms.contains(&DeliveryPlatform::Windows), "compilación para Windows")]
        .into_iter().filter(|(passed, _)| *passed).map(|(_, name)| name).collect()
}

/// Why it did not start, by who can do something about it.
fn refused(db: &Store, why: String) -> Ended {
    let says = |marks: &[&str]| marks.iter().any(|mark| why.contains(mark));
    // Restarting it would cut what others do in it. Once it goes off by itself, turning it on is enough.
    if let Some((left, _)) = why.split_once(". Detenla e iníciala") {
        let google = machines::list(&db.conn).unwrap_or_default().iter().any(|machine| machine.trust == MachineTrust::Google && left.contains(&format!("«{}»", machine.id)));
        return if google { Ended::Busy(format!("{left}: espero a que se apague y la prendo de nuevo")) } else { Ended::Yours(why) };
    }
    if says(&[SCRIPT, "no hay ninguna máquina", "ninguna máquina tiene lista", "no conocen este proyecto"]) { return Ended::Nowhere(why); }
    if says(&["ya hay una entrega en la nube en curso", "está ocupada con", "ya está siguiendo esta entrega"]) { return Ended::Busy(why); }
    if says(&["no responde", "remote outcome unknown"]) { return Ended::Silent(why); }
    if says(&[PREPARE, AGAIN, "está en pausa", "gcloud auth login", "/gasto manual"]) { return Ended::Yours(why); }
    Ended::Broken(why)
}

#[cfg(test)]
#[path = "for_order_tests.rs"]
mod tests;
