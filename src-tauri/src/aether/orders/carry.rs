//! Carries the open orders, each one on a thread of its own: one that waits, fails or breaks stops none of the others. What
//! an order does is in `driver`; here is only when.
use super::driver::{turn, Halt, Next, World};
use super::model::{cut, Command, Order};
use crate::persistence::{orders::Unsaved, Memory};
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Between two looks at which orders there are.
const ROUND: Duration = Duration::from_secs(1);
/// Between two looks of an order that waits at what the user wrote for it.
const LISTEN: Duration = Duration::from_millis(500);
/// The least between two rounds of an order, whatever it says.
const BREATH: Duration = Duration::from_millis(50);
/// Before looking again at one that goes on and has nothing to do.
const REST_MS: u64 = 5_000;
/// After something that only time may put right, each time longer.
const PAUSES: [Duration; 5] = [Duration::from_secs(1), Duration::from_secs(3), Duration::from_secs(10), Duration::from_secs(30), Duration::from_secs(60)];
/// An order that breaks this many rounds in a row stops, and says so.
const FALLS: usize = 3;
/// An order that cannot be read, or a database that does not answer, is left after this many tries.
const BLIND: usize = 12;

pub(super) struct Carrier {
    pub memory: Arc<Memory>,
    /// The world of an order, made on the thread that carries it.
    pub world: Box<dyn Fn(&Order) -> Box<dyn World> + Send + Sync>,
    pub now: Box<dyn Fn() -> u64 + Send + Sync>,
    pub wait: Box<dyn Fn(Duration) + Send + Sync>,
}

/// How a round went.
enum Round { Over, Soon, In(u64), Unsaved }

fn pause(tries: usize) -> Duration { PAUSES[tries.clamp(1, PAUSES.len()) - 1] }

fn said(broke: Box<dyn Any + Send>) -> String {
    let text = broke.downcast_ref::<String>().map(String::as_str).or_else(|| broke.downcast_ref::<&str>().copied()).unwrap_or("sin más detalle");
    cut(text, 160)
}

impl Carrier {
    /// Until nothing went on without the user for `idle`, or `stay` says that it is time to leave. `false`: the orders could
    /// not be read.
    pub(super) fn run(self: &Arc<Self>, idle: Duration, mut stay: impl FnMut() -> bool) -> bool {
        let leave = Arc::new(AtomicBool::new(false));
        let mut going: HashMap<String, std::thread::JoinHandle<bool>> = HashMap::new();
        // The ones that could be neither read nor saved: trying them for ever would keep this process for nothing.
        let mut lost = HashSet::new();
        let (mut quiet, mut blind) = (Duration::ZERO, 0);
        while quiet < idle && blind < BLIND && stay() {
            let ended: Vec<String> = going.iter().filter(|(_, thread)| thread.is_finished()).map(|(id, _)| id.clone()).collect();
            for id in ended {
                if going.remove(&id).is_some_and(|thread| matches!(thread.join(), Ok(false))) {
                    let _ = self.memory.order_set_aside(&id, (self.now)());
                    lost.insert(id);
                }
            }
            match self.memory.orders_to_run() {
                Ok(ids) => {
                    blind = 0;
                    for id in ids {
                        if going.contains_key(&id) || lost.contains(&id) { continue; }
                        let (carrier, leave, order) = (self.clone(), leave.clone(), id.clone());
                        let thread = std::thread::Builder::new().name("aether-order".into()).spawn(move || carrier.one(&order, &leave));
                        if let Ok(thread) = thread { going.insert(id, thread); }
                    }
                }
                Err(_) => blind += 1,
            }
            quiet = if going.is_empty() { quiet + ROUND } else { Duration::ZERO };
            (self.wait)(if blind > 0 { pause(blind) } else { ROUND });
        }
        // What is being done is finished first: each round leaves the order where another process can go on.
        leave.store(true, Ordering::SeqCst);
        for thread in going.into_values() { let _ = thread.join(); }
        blind < BLIND
    }

    /// One order, until it has nothing to do without the user. `false`: it could not be read.
    fn one(&self, id: &str, leave: &AtomicBool) -> bool {
        let (mut world, mut falls, mut unsaved) = (None, 0, 0);
        while !leave.load(Ordering::SeqCst) {
            match catch_unwind(AssertUnwindSafe(|| self.round(id, &mut world))) {
                Ok(Round::Over) => return true,
                Ok(Round::Unsaved) => {
                    unsaved += 1;
                    if unsaved >= BLIND { return false; }
                    self.listen(id, pause(unsaved), leave);
                }
                Ok(round) => {
                    (falls, unsaved) = (0, 0);
                    self.listen(id, if let Round::In(ms) = round { Duration::from_millis(ms) } else { BREATH }, leave);
                }
                Err(broke) => {
                    // What it held may be half done: the next round starts with a new one.
                    world = None;
                    falls += 1;
                    if falls >= FALLS { return self.fell(id, &said(broke)); }
                    self.listen(id, pause(falls), leave);
                }
            }
        }
        true
    }

    fn round(&self, id: &str, world: &mut Option<Box<dyn World>>) -> Round {
        let (mut order, written) = match self.memory.order_with_commands(id) { Ok(Some(found)) => found, Ok(None) => return Round::Over, Err(_) => return Round::Unsaved };
        if !written.is_empty() {
            let now = (self.now)();
            for (_, command) in &written { order.obey(command, now); }
            let taken: Vec<i64> = written.iter().map(|(seq, _)| *seq).collect();
            match self.memory.order_save(&mut order, &taken, now) {
                Ok(()) => {}
                Err(Unsaved::Stale | Unsaved::Unread) => return Round::Soon,
                Err(Unsaved::Failed(_)) => return Round::Unsaved,
            }
        }
        if !order.runs() { return Round::Over; }
        let world = world.get_or_insert_with(|| (self.world)(&order));
        match turn(&mut order, &mut **world) {
            Ok(Next::In(ms)) => Round::In(ms),
            Ok(Next::Never) => if order.runs() { Round::In(REST_MS) } else { Round::Over },
            Ok(Next::Now) | Err(Halt::Read) => Round::Soon,
            Err(Halt::Unsaved(_)) => Round::Unsaved,
        }
    }

    /// Waits, and less when the user writes something for this order.
    fn listen(&self, id: &str, time: Duration, leave: &AtomicBool) {
        let mut left = time.max(BREATH);
        while !left.is_zero() && !leave.load(Ordering::SeqCst) {
            let slice = left.min(LISTEN);
            (self.wait)(slice);
            left -= slice;
            if !left.is_zero() && self.memory.order_has_commands(id) { return; }
        }
    }

    /// It broke at the same point again and again. Of what the user wrote meanwhile only a «cancela» is heard: the rest may
    /// be what breaks it.
    fn fell(&self, id: &str, why: &str) -> bool {
        for tries in 1..=PAUSES.len() {
            let Ok(found) = self.memory.order_with_commands(id) else { (self.wait)(pause(tries)); continue };
            let Some((mut order, written)) = found else { return true };
            let now = (self.now)();
            if written.iter().any(|(_, command)| *command == Command::Cancel) { order.obey(&Command::Cancel, now); order.drops.clear(); } else { order.fell(why, now); }
            let taken: Vec<i64> = written.iter().map(|(seq, _)| *seq).collect();
            match self.memory.order_save(&mut order, &taken, now) { Ok(()) => return true, Err(_) => (self.wait)(pause(tries)) }
        }
        false
    }
}
