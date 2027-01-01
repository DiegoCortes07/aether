//! Orders carried at the same time, over the real store and a world that does what each test says.
use super::carry::Carrier;
use super::driver::{Checking, Halt, Judged, Landed, Look, Merged, Snag, World};
use super::model::{Aim, Command, Errand, File, Grant, Hire, Job, Land, Order, Phase, Place, Reply, Report, Run, Status, Tip, Tree};
use crate::persistence::{orders::Unsaved, Memory};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Act = Box<dyn FnMut(usize) -> Look + Send>;

/// What happened, and what is seen of the agent of each order.
#[derive(Default)]
struct Script { did: Vec<String>, looks: HashMap<String, usize>, acts: HashMap<String, Arc<Mutex<Act>>> }

struct Desk { memory: Arc<Memory>, script: Arc<Mutex<Script>>, clock: Arc<AtomicU64> }

impl Desk { fn did(&self, what: &str, order: &Order) { self.script.lock().unwrap().did.push(format!("{what} {}", order.id)); } }

impl World for Desk {
    fn now(&self) -> u64 { self.clock.load(Ordering::SeqCst) }
    fn save(&mut self, order: &mut Order) -> Result<(), Halt> {
        self.memory.order_save(order, &[], self.now()).map_err(|why| match why { Unsaved::Stale | Unsaved::Unread => Halt::Read, Unsaved::Failed(why) => Halt::Unsaved(why) })
    }
    fn cast(&mut self, order: &Order, at: usize, errand: &Errand, _: Option<&Run>) -> Result<Run, Snag> {
        let mission = format!("{}-{}", order.id, order.steps[at].runs.len());
        Ok(Run {
            tree: Tree { branch: format!("aether/{mission}"), path: format!("C:/wt/{mission}"), base: "base".into() }, mission, errand: errand.clone(), program: "claude".into(), model: None, effort: None,
            profile: None, phase: Phase::Planned, terminal: None, session: None, since_ms: self.now(), asked: None, spent: false, review: None, closed: false,
        })
    }
    fn launch(&mut self, order: &Order, _: usize, _: &mut Run, _: &str) -> Result<(), Snag> { self.did("launch", order); Ok(()) }
    fn look(&mut self, order: &Order, _: &mut Run) -> Look {
        // The script is not held meanwhile: one order may stay here as long as it likes.
        let (act, times) = {
            let mut script = self.script.lock().unwrap();
            let times = script.looks.entry(order.id.clone()).or_default();
            *times += 1;
            let times = *times;
            (script.acts.get(&order.id).cloned(), times)
        };
        act.map_or(Look::Ready("end".into()), |act| act.lock().unwrap_or_else(|broken| broken.into_inner())(times))
    }
    fn tell(&mut self, _: &Order, _: &mut Run, _: &str) -> Result<(), Snag> { Ok(()) }
    fn judge(&mut self, _: &Order, _: usize, _: &Run, _: &str) -> Judged { Judged::Fine }
    fn strays(&mut self, _: &Order, _: &str) -> Result<usize, Snag> { Ok(0) }
    fn stop(&mut self, _: &Order, _: &Job) -> bool { true }
    fn plant(&mut self, order: &Order) -> Result<Tree, Snag> { Ok(Tree { branch: format!("aether/{}", order.id), path: format!("C:/wt/{}", order.id), base: "base".into() }) }
    fn grow(&mut self, _: &Order) -> Result<(), Snag> { Ok(()) }
    fn merge(&mut self, _: &Order, _: &Tip) -> Result<Merged, Snag> { Ok(Merged::Yes) }
    fn head(&mut self, _: &Order) -> Result<String, Snag> { Ok("head".into()) }
    fn end_of(&mut self, _: &Order, _: &str) -> Result<String, Snag> { Ok("base".into()) }
    fn check(&mut self, _: &Order, job: &mut Job) -> Result<Checking, Snag> { Ok(Checking::Passed(Report { commit: job.commit.clone(), checks: vec![], files: vec![] })) }
    fn fetch(&mut self, _: &Order, _: &Job) -> Result<Option<Vec<File>>, Snag> { Ok(Some(vec![])) }
    fn land(&mut self, order: &Order, _: &Aim) -> Result<Landed, Snag> { self.did("land", order); Ok(Landed::Yes) }
    fn turn_to_land(&mut self, _: &Order) -> Result<(), Snag> { Ok(()) }
}

fn order(id: &str, land: Land) -> Order {
    let hire = Hire { title: "Hacer uno".into(), task: "Haz uno".into(), ..Default::default() };
    let grant = Grant { words: "Lanza un agente e integra".into(), later: vec![], land, build: false, place: Some(Place::Here), unchecked: false, strays: false, holds: vec![], then: String::new() };
    Order::new(id, None, &format!("Encargo {id}"), "C:/repo", vec![hire], grant, 1)
}

struct Stage { memory: Arc<Memory>, script: Arc<Mutex<Script>>, carrier: Arc<Carrier>, waited: Arc<Mutex<Vec<Duration>>> }

fn stage(ids: &[&str]) -> Stage {
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let (script, clock, waited) = (Arc::<Mutex<Script>>::default(), Arc::new(AtomicU64::new(1_000_000)), Arc::<Mutex<Vec<Duration>>>::default());
    for id in ids { memory.order_create(&order(id, Land::Into("main".into())), 1).unwrap(); }
    let (desk, tick, now, spent) = ((memory.clone(), script.clone(), clock.clone()), clock.clone(), clock, waited.clone());
    let carrier = Carrier {
        memory: memory.clone(),
        world: Box::new(move |_| Box::new(Desk { memory: desk.0.clone(), script: desk.1.clone(), clock: desk.2.clone() })),
        now: Box::new(move || now.load(Ordering::SeqCst)),
        // An hour of waiting goes by in a moment.
        wait: Box::new(move |time| { spent.lock().unwrap().push(time); tick.fetch_add(time.as_millis() as u64, Ordering::SeqCst); std::thread::sleep(Duration::from_millis(1)); }),
    };
    Stage { memory, script, carrier: Arc::new(carrier), waited }
}

impl Stage {
    fn acts(&self, id: &str, act: impl FnMut(usize) -> Look + Send + 'static) { self.script.lock().unwrap().acts.insert(id.into(), Arc::new(Mutex::new(Box::new(act)))); }
    fn run(&self) { assert!(self.carrier.run(Duration::from_secs(5), || true)); }
    fn order(&self, id: &str) -> Order { self.memory.order_load(id).unwrap().unwrap() }
    fn count(&self, what: &str) -> usize { self.script.lock().unwrap().did.iter().filter(|line| *line == what).count() }
    fn told(&self) -> Vec<String> { self.memory.orders_tell(None, u64::MAX / 4).unwrap().into_iter().map(|told| told.text).collect() }
}

#[test]
fn one_that_waits_or_breaks_stops_none_of_the_others() {
    let stage = stage(&["lento", "roto", "bueno"]);
    let memory = stage.memory.clone();
    stage.acts("lento", move |_| {
        let started = Instant::now();
        while memory.order_load("bueno").unwrap().unwrap().status != Status::Done {
            assert!(started.elapsed() < Duration::from_secs(20), "the good one waits for the slow one");
            std::thread::sleep(Duration::from_millis(2));
        }
        Look::Ready("end".into())
    });
    stage.acts("roto", |_| panic!("índice fuera de rango"));
    stage.run();
    assert_eq!(["lento", "roto", "bueno"].map(|id| stage.order(id).status), [Status::Done, Status::Paused, Status::Done]);
    assert_eq!(stage.script.lock().unwrap().looks["roto"], 3);
    let told = stage.told();
    assert_eq!(told.iter().filter(|text| text.starts_with("**Detuve «Encargo roto».**") && text.contains("índice fuera de rango")).count(), 1, "{told:?}");
    assert_eq!(told.len(), 3);
    // Whatever broke it was put right: it goes on where it was, without another agent.
    stage.acts("roto", |_| Look::Ready("end".into()));
    assert!(stage.memory.order_command("roto", &Command::Resume, 2).unwrap());
    stage.run();
    assert_eq!((stage.order("roto").status, stage.count("launch roto"), stage.count("land roto")), (Status::Done, 1, 1));
}

#[test]
fn a_cancel_is_heard_even_by_one_that_breaks() {
    let stage = stage(&["roto"]);
    let memory = stage.memory.clone();
    stage.acts("roto", move |times| {
        if times == 3 { memory.order_command("roto", &Command::Cancel, 2).unwrap(); }
        panic!("otra vez")
    });
    stage.run();
    assert_eq!(stage.order("roto").status, Status::Cancelled);
}

#[test]
fn what_the_user_writes_is_heard_while_it_waits() {
    let stage = stage(&["uno"]);
    let (memory, waited, asked) = (stage.memory.clone(), stage.waited.clone(), Arc::new(Mutex::new(0)));
    let from = asked.clone();
    stage.acts("uno", move |times| {
        if times == 2 { memory.order_command("uno", &Command::Pause, 2).unwrap(); *from.lock().unwrap() = waited.lock().unwrap().len(); }
        Look::Busy("trabaja".into())
    });
    stage.run();
    assert_eq!(stage.order("uno").status, Status::Paused);
    assert_eq!(stage.script.lock().unwrap().looks["uno"], 2, "it is not looked at again after that");
}

#[test]
fn it_ends_when_only_the_user_can_go_on_and_starts_again_with_their_answer() {
    let stage = stage(&[]);
    let mut uno = order("uno", Land::Unsaid);
    uno.ask_missing(&["main".into(), "develop".into()], None, 1);
    stage.memory.order_create(&uno, 1).unwrap();
    stage.run();
    let uno = stage.order("uno");
    assert_eq!((uno.status, uno.questions().count(), stage.count("launch uno"), stage.count("land uno")), (Status::Working, 1, 1, 0));
    let (step, asked) = uno.questions().next().unwrap();
    let answer = Command::Answer { step: step.id.clone(), asked_ms: asked.asked_ms, reply: Reply::Branch("develop".into()), words: "develop".into() };
    stage.memory.order_command("uno", &answer, 2).unwrap();
    stage.run();
    assert_eq!((stage.order("uno").status, stage.count("launch uno"), stage.count("land uno")), (Status::Done, 1, 1));
}

#[test]
fn one_that_cannot_be_read_is_left_as_it_is_and_the_user_knows() {
    let stage = stage(&["roto", "bueno"]);
    stage.memory.order_spoil("roto");
    stage.run();
    assert_eq!(stage.order("bueno").status, Status::Done);
    let told = stage.told();
    assert_eq!(told.iter().filter(|text| text.starts_with("**Dejé quieto «Roto».**")).count(), 1, "{told:?}");
    assert!(stage.memory.orders_to_run().unwrap().is_empty());
}

#[test]
fn leaving_in_the_middle_loses_nothing_and_does_nothing_twice() {
    let stage = stage(&["uno", "dos"]);
    for id in ["uno", "dos"] { stage.acts(id, |_| Look::Busy("trabaja".into())); }
    let looks = stage.script.clone();
    assert!(stage.carrier.run(Duration::from_secs(5), || looks.lock().unwrap().looks.values().filter(|times| **times > 1).count() < 2));
    assert_eq!(["uno", "dos"].map(|id| stage.order(id).status), [Status::Working; 2]);
    for id in ["uno", "dos"] { stage.acts(id, |_| Look::Ready("end".into())); }
    stage.run();
    assert_eq!(["uno", "dos"].map(|id| (stage.order(id).status, stage.count(&format!("launch {id}")), stage.count(&format!("land {id}")))), [(Status::Done, 1, 1); 2]);
}
