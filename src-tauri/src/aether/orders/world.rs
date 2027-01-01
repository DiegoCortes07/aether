//! The world of an order as it is: missions for its agents, Git for its branches, a child process or the cloud for what is
//! checked, and the database for what it remembers.
use super::checks::Bench;
use super::crew::Crew;
use super::driver::{Checking, Halt, Judged, Landed, Look, Merged, Snag, World};
use super::model::{Aim, Errand, File, Job, Land, Order, Place, Problem, Run, Tip, Tree};
use super::trees;
use crate::aether::dispatch::tools::new_shortid;
use crate::aether::workspace::Runner;
use crate::aether::Aether;
use crate::assistant::norm;
use crate::collector::now_ms;
use crate::persistence::{orders::Unsaved, Memory};
use std::path::PathBuf;
use std::sync::Arc;

pub(super) struct Real {
    engine: Arc<Aether>,
    memory: Arc<Memory>,
    repo: PathBuf,
    crew: Crew,
    bench: Bench,
    /// What the user wrote and the order already did: it goes with the next save.
    pub taken: Vec<i64>,
}

fn local(said: impl Into<String>) -> Snag { Snag::new(Problem::Local, "", said) }

impl Real {
    pub(super) fn new(engine: Arc<Aether>, memory: Arc<Memory>, order: &Order) -> Self {
        let repo = PathBuf::from(&order.repo);
        Self { crew: Crew::new(engine.clone(), &repo), bench: Bench::new(engine.clone(), &repo), engine, memory, repo, taken: Vec::new() }
    }

    fn git(&self) -> &dyn Runner { &*self.engine.runner }
}

fn tree(order: &Order) -> Result<&Tree, Snag> { order.tree.as_ref().ok_or_else(|| local("el encargo no tiene carpeta")) }

impl World for Real {
    fn now(&self) -> u64 { now_ms() }

    fn save(&mut self, order: &mut Order) -> Result<(), Halt> {
        match self.memory.order_save(order, &self.taken, now_ms()) {
            Ok(()) => { self.taken.clear(); Ok(()) }
            Err(Unsaved::Stale | Unsaved::Unread) => Err(Halt::Read),
            Err(Unsaved::Failed(why)) => Err(Halt::Unsaved(why)),
        }
    }

    fn cast(&mut self, order: &Order, at: usize, errand: &Errand, before: Option<&Run>) -> Result<Run, Snag> { self.crew.cast(order, at, errand, before) }

    fn launch(&mut self, order: &Order, at: usize, run: &mut Run, task: &str) -> Result<(), Snag> { self.crew.launch(order, at, run, task) }

    fn look(&mut self, order: &Order, run: &mut Run) -> Look { self.crew.look(order, run) }

    fn tell(&mut self, order: &Order, run: &mut Run, text: &str) -> Result<(), Snag> { self.crew.tell(order, run, text) }

    fn judge(&mut self, order: &Order, at: usize, run: &Run, sha: &str) -> Judged { self.crew.judge(order, at, run, sha) }

    fn strays(&mut self, order: &Order, branch: &str) -> Result<usize, Snag> { self.crew.strays(order, branch) }

    fn stop(&mut self, _: &Order, job: &Job) -> bool { self.bench.stop(job) }

    fn plant(&mut self, order: &Order) -> Result<Tree, Snag> {
        let from = match &order.grant.land { Land::Into(branch) => Some(branch.as_str()), _ => None };
        trees::plant(self.git(), &self.repo, from, &order.title, &new_shortid())
    }

    fn grow(&mut self, order: &Order) -> Result<(), Snag> { trees::grow(self.git(), &self.repo, tree(order)?) }

    fn merge(&mut self, order: &Order, tip: &Tip) -> Result<Merged, Snag> { trees::merge(self.git(), tree(order)?, tip) }

    fn head(&mut self, order: &Order) -> Result<String, Snag> { trees::head(self.git(), tree(order)?) }

    fn end_of(&mut self, _: &Order, branch: &str) -> Result<String, Snag> { trees::end_of(self.git(), &self.repo, branch) }

    fn check(&mut self, order: &Order, job: &mut Job) -> Result<Checking, Snag> { self.bench.check(order, job, now_ms()) }

    fn fetch(&mut self, _: &Order, job: &Job) -> Result<Option<Vec<File>>, Snag> {
        match job.place { Place::Here => Ok(Some(Vec::new())), Place::Cloud => self.bench.fetch(job).map(Some) }
    }

    fn land(&mut self, _: &Order, aim: &Aim) -> Result<Landed, Snag> { trees::land(self.git(), &self.repo, aim) }

    fn turn_to_land(&mut self, order: &Order) -> Result<(), Snag> {
        let Land::Into(branch) = &order.grant.land else { return Ok(()) };
        let open = self.memory.orders_seen(u64::MAX).map_err(Snag::Busy)?;
        let first = open.iter().find(|other| {
            (other.created_ms, &other.id) < (order.created_ms, &order.id) && other.grant.land == order.grant.land && norm(&other.repo) == norm(&order.repo) && other.is_landing()
        });
        first.map_or(Ok(()), |other| Err(Snag::Busy(format!("espera a que «{}» termine de entrar en {branch}", other.title))))
    }
}
