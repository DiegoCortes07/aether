//! What moves an order: one look at each step that can go on, and what to do about what it sees. Whatever names an effect
//! (a mission, a branch, a check, the move of a branch) is saved before the effect happens, and looked for before it is
//! done again: a process that dies anywhere leaves an order that another one takes up without doing anything twice.
//!
//! Pure over `World`, so that a test can stop it at any point.
use super::model::{
    cut, Aim, Asks, Errand, File, Job, Land, Merging, News, Order, Phase, Place, Problem, Report, Review, Run, State, Status, Telling, Tip, Tree, Work, TRIES,
};
use super::says;

/// Why a look stops half way. Nothing was started, and what was only in memory is lost: the order is read again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Halt {
    /// The user wrote something for this order, and it is read before anything else starts.
    Read,
    /// It could not be saved.
    Unsaved(String),
}

/// Something the world could not do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Snag {
    /// It is somebody else's turn, or it cannot be known yet: it waits, and no try is spent.
    Busy(String),
    /// Only the user can move it on, and not by answering here: changes of theirs to save, a login, a limit they set. They
    /// are told once, it is looked at again by itself, and no try is spent.
    Yours(String),
    Trouble { problem: Problem, about: String, said: String },
}

impl Snag {
    pub fn new(problem: Problem, about: &str, said: impl Into<String>) -> Self { Self::Trouble { problem, about: about.to_owned(), said: said.into() } }
}

/// When to look at an order again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Next {
    Now,
    /// In so many milliseconds.
    In(u64),
    /// Only once the user says something.
    Never,
}

/// What is seen of an agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Look {
    /// It goes on; what it is at, in a few words.
    Busy(String),
    /// It waits for the user. `here`: it ended its turn with a question, so the answer can be typed in the chat. If not, it
    /// is a permission or a form of its own program, and only the user can touch that, in its terminal.
    Asks { what: String, here: bool },
    /// It ended, with everything committed in its branch: the last commit.
    Ready(String),
    /// It ended and its branch is not ready: what is missing.
    Unfinished(String),
    /// Its terminal is gone. `fault`: it went by itself, and not with the PC or with the host of all the terminals.
    Gone { fault: bool },
    /// The user closed its terminal: it is not opened again without asking.
    Closed,
    /// Alive, without a sign for this long.
    Stuck(String),
    /// Its program has nothing left to spend.
    NoQuota(String),
    /// Its terminal is there and its task never got to it. `fault`: it was told and did not take it. Without it, whoever
    /// launched it went before telling it anything.
    Untold { fault: bool },
    /// Nothing says that it ever started.
    Never,
    /// It cannot be seen now.
    Unseen(String),
    /// It ended, and Git could not say what it left.
    Unread(String),
}

/// What somebody else says of the work of an agent, compared with what was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Judged {
    Going,
    Fine,
    Short(String),
    /// Nobody could look at it, and why.
    Nobody(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merged {
    Yes,
    /// These files clash. The folder is left as it was.
    Clash(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Checking {
    Going(String),
    Passed(Report),
    Failed { check: String, output: String },
    /// It was cut by its time limit, which says nothing of the code.
    Slow { check: String, said: String },
    /// It was started and is not there any more. `fault`: and not because the PC went off.
    Lost { fault: bool },
    /// The project says nothing of how it is checked.
    Nothing,
    /// It cannot be checked in that place, and why. `other`: it may be in the other one. The user says.
    Elsewhere { why: String, other: bool },
    /// Something else had to be done for it, like turning a machine on: it is remembered, and told at the end.
    Did(String),
    /// The user cancelled it somewhere else.
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Landed {
    Yes,
    /// The branch has commits that were not checked with this work.
    Moved,
}

/// All that an order does and sees outside itself.
pub trait World {
    fn now(&self) -> u64;

    /// Saves the order with its news, and refuses while something the user wrote for it was not read.
    fn save(&mut self, order: &mut Order) -> Result<(), Halt>;

    /// Chooses who does `errand` and names its mission, its branch and its folder. Starts nothing. `before` is the agent it
    /// takes over from, if any.
    fn cast(&mut self, order: &Order, at: usize, errand: &Errand, before: Option<&Run>) -> Result<Run, Snag>;

    fn launch(&mut self, order: &Order, at: usize, run: &mut Run, task: &str) -> Result<(), Snag>;

    fn look(&mut self, order: &Order, run: &mut Run) -> Look;

    /// Tells the agent something: in its terminal, or in a new one with its session taken up again when that one is gone.
    fn tell(&mut self, order: &Order, run: &mut Run, text: &str) -> Result<(), Snag>;

    /// Has another model compare what was asked with what the agent did, up to that commit. It changes nothing.
    fn judge(&mut self, order: &Order, at: usize, run: &Run, sha: &str) -> Judged;

    /// How many commits this work starts from that the branch does not have and nobody made for this order.
    fn strays(&mut self, order: &Order, branch: &str) -> Result<usize, Snag>;

    /// Stops a check that nobody waits for. `false` when it could not yet.
    fn stop(&mut self, order: &Order, job: &Job) -> bool;

    /// Names the order's own branch and folder. Makes nothing.
    fn plant(&mut self, order: &Order) -> Result<Tree, Snag>;

    /// Makes them, or finds them made.
    fn grow(&mut self, order: &Order) -> Result<(), Snag>;

    /// Joins a branch into the order's own. One that is already there is joined.
    fn merge(&mut self, order: &Order, tip: &Tip) -> Result<Merged, Snag>;

    /// The last commit of the order's own branch.
    fn head(&mut self, order: &Order) -> Result<String, Snag>;

    /// The last commit of another branch.
    fn end_of(&mut self, order: &Order, branch: &str) -> Result<String, Snag>;

    /// Starts a check, or looks at it if it was started.
    fn check(&mut self, order: &Order, job: &mut Job) -> Result<Checking, Snag>;

    /// What the check built, once it is on this PC.
    fn fetch(&mut self, order: &Order, job: &Job) -> Result<Option<Vec<File>>, Snag>;

    /// Moves the branch, or finds it moved.
    fn land(&mut self, order: &Order, aim: &Aim) -> Result<Landed, Snag>;

    /// Whether it is this order's turn to bring its work to where it ends: two at once would undo each other's checks.
    fn turn_to_land(&mut self, order: &Order) -> Result<(), Snag>;
}

pub(super) const NOTE_CHARS: usize = 70;
/// Between looks at an agent, and at a check.
const AGENT_MS: u64 = 5_000;
const CHECK_MS: u64 = 2_000;
/// Before asking again for a turn that somebody else has.
const BUSY_MS: u64 = 15_000;
/// One whose terminals went with the PC is taken up for free, unless it was just taken up: then something else is wrong.
const JUST_NOW_MS: u64 = 120_000;
/// Before each new try of something that may only need time.
const WAIT_MS: [u64; TRIES as usize] = [10_000, 60_000, 300_000];

/// One look at every step that can go on. Each one does one thing at most, so none keeps the others waiting for long.
pub fn turn(order: &mut Order, world: &mut dyn World) -> Result<Next, Halt> {
    let mut next = Next::Never;
    if !order.drops.is_empty() {
        let drops = std::mem::take(&mut order.drops);
        order.drops = drops.into_iter().filter(|job| !world.stop(order, job)).collect();
        if !order.drops.is_empty() { next = Next::In(BUSY_MS); }
    }
    let mut at = 0;
    while order.status == Status::Working && at < order.steps.len() {
        if order.ready(at) { next = next.min(advance(order, at, world)?); }
        at += 1;
    }
    if order.status == Status::Working && order.settled() {
        let now = world.now();
        (order.status, order.ended_ms) = (Status::Done, Some(now));
        order.news.push(News { kind: Telling::Done, text: says::report(order), about: String::new() });
        if order.drops.is_empty() { next = Next::Never; }
    }
    world.save(order)?;
    Ok(next)
}

fn advance(order: &mut Order, at: usize, world: &mut dyn World) -> Result<Next, Halt> {
    let step = &mut order.steps[at];
    // A clock that went back must not leave it waiting for hours.
    let left = step.not_before_ms.saturating_sub(world.now());
    if left > 0 && left <= WAIT_MS[TRIES as usize - 1] { return Ok(Next::In(left)); }
    step.not_before_ms = 0;
    // One that waits for an answer to its agent is looked at all the same: they may have given it in its terminal.
    if step.state == State::Pending { step.state = State::Working; }
    let before = step.waits.clone();
    let next = match step.work {
        Work::Agent { .. } => agent(order, at, world),
        Work::Join { .. } => join(order, at, world),
        Work::Check { .. } => check(order, at, world),
        Work::Fetch { .. } => fetch(order, at, world),
        Work::Land { .. } => land(order, at, world),
    }?;
    let step = &mut order.steps[at];
    if !std::mem::take(&mut step.held) { step.waits = None; }
    if let Some(what) = step.waits.clone().filter(|what| before.as_ref() != Some(what)) {
        let title = step.title.clone();
        order.record(world.now(), format!("{title}: espera por ti: {what}"));
        order.tell_question(at, says::yours(&title, &what));
    }
    Ok(next)
}

// ---- agents ----------------------------------------------------------------------------------------------------------

/// Who works for a step now.
enum Crew {
    /// It needs nobody.
    Nobody,
    Busy(Next),
    Ready(Run, String),
}

fn agent(order: &mut Order, at: usize, world: &mut dyn World) -> Result<Next, Halt> {
    order.steps[at].todo.get_or_insert(Errand::Task);
    match crew(order, at, world)? {
        Crew::Nobody => Ok(Next::Now),
        Crew::Busy(next) => Ok(next),
        Crew::Ready(run, sha) => {
            let step = &mut order.steps[at];
            let note = run.review.as_ref().filter(|review| !review.missing.is_empty()).map(|_| "con algo que señaló el revisor").unwrap_or_default();
            if let Work::Agent { tip, .. } = &mut step.work { *tip = Some(Tip { branch: run.tree.branch, sha: sha.clone() }); }
            step.done(note);
            let title = step.title.clone();
            order.record(world.now(), format!("{title}: terminó en {}", says::short(&sha)));
            Ok(Next::Now)
        }
    }
}

/// The agent a step needs, if it needs one: launched, looked at, and taken up again or replaced when it does not go on by
/// itself.
fn crew(order: &mut Order, at: usize, world: &mut dyn World) -> Result<Crew, Halt> {
    let Some(mut run) = order.steps[at].run().cloned() else {
        return match order.steps[at].todo.clone() { Some(errand) => hire(order, at, world, errand).map(Crew::Busy), None => Ok(Crew::Nobody) };
    };
    let look = world.look(order, &mut run);
    match (run.phase, &look) {
        // It was named and saved, and the process that was to launch it died before it did.
        (Phase::Planned, Look::Never) => {
            order.steps[at].runs.pop();
            return trouble(order, at, world, Snag::new(Problem::Launch, "", "se cortó antes de lanzarlo")).map(Crew::Busy);
        }
        (Phase::Refused, Look::Never) => { order.steps[at].runs.pop(); return Ok(Crew::Busy(Next::Now)); }
        (Phase::Planned | Phase::Refused, Look::Unseen(why)) => { order.steps[at].note = why.clone(); return Ok(Crew::Busy(Next::In(AGENT_MS))); }
        _ => {}
    }
    works(order, at, &mut run);
    let goes = |order: &mut Order, note: String| { order.steps[at].note = note; Ok(Crew::Busy(Next::In(AGENT_MS))) };
    if !matches!(look, Look::Asks { .. } | Look::Unseen(_) | Look::Unread(_)) {
        // It goes on, so what it asked was answered: here, or by the user in its terminal.
        let step = &mut order.steps[at];
        if step.state == State::Asking { (step.state, step.question) = (State::Working, None); }
        run.asked = None;
        put_back(order, at, &run);
    }
    // What the user said for it since it was last told something.
    let said = order.steps[at].advice.as_ref().is_some_and(|advice| advice.ms > run.since_ms);
    if said && matches!(look, Look::Busy(_) | Look::Asks { here: true, .. } | Look::Ready(_)) {
        order.steps[at].note = "le paso lo que dijiste".to_owned();
        return tell_or_replace(order, at, world, run, "", None).map(Crew::Busy);
    }
    match look {
        Look::Busy(note) => goes(order, note),
        Look::Unseen(why) => goes(order, why),
        Look::Unread(said) => trouble(order, at, world, Snag::new(Problem::Local, "", said)).map(Crew::Busy),
        Look::Asks { what, here } => {
            if run.asked.as_ref() != Some(&what) {
                let (now, title) = (world.now(), order.steps[at].title.clone());
                let text = if here { says::asks(&title, &what) } else { says::asks_in_its_terminal(&title, &what) };
                if here { order.steps[at].ask(Asks::Agent, text.clone(), Vec::new(), now); }
                order.record(now, format!("{title}: pregunta «{what}»"));
                run.asked = Some(what);
                put_back(order, at, &run);
                order.tell_question(at, text);
            }
            goes(order, if here { "te pregunta algo".to_owned() } else { "te espera en su terminal".to_owned() })
        }
        Look::Ready(sha) => {
            // Its own word is not enough: somebody else compares it with what was asked. One that was told what was missing
            // and changed nothing keeps it as it is, and the end of the order says so.
            if run.errand == Errand::Task && run.review.as_ref().is_none_or(|review| review.sha != sha) {
                let missing = match world.judge(order, at, &run, &sha) {
                    Judged::Going => return goes(order, "reviso lo que entregó".to_owned()),
                    Judged::Fine => String::new(),
                    Judged::Nobody(why) => {
                        let title = order.steps[at].title.clone();
                        order.record(world.now(), format!("{title}: nadie más lo revisó ({why})"));
                        String::new()
                    }
                    Judged::Short(said) => said,
                };
                run.review = Some(Review { sha: sha.clone(), missing: missing.clone() });
                put_back(order, at, &run);
                if !missing.is_empty() {
                    if let Work::Agent { tip, .. } = &mut order.steps[at].work { *tip = Some(Tip { branch: run.tree.branch.clone(), sha }); }
                    return recover(order, at, world, run, Problem::Short, &missing, &says::short_of(&missing));
                }
            }
            run.phase = Phase::Over;
            put_back(order, at, &run);
            (order.steps[at].todo, order.steps[at].advice) = (None, None);
            Ok(Crew::Ready(run, sha))
        }
        Look::Untold { fault } => {
            let task = says::task(order, at, &run, None);
            if fault { return recover(order, at, world, run, Problem::Launch, "no le llegó la tarea", &task); }
            order.steps[at].note = "le paso su tarea".to_owned();
            tell_or_replace(order, at, world, run, &task, None).map(Crew::Busy)
        }
        // The PC or the host of the terminals went, and this one with it: nobody's fault, and no try spent.
        Look::Gone { fault: false } if world.now().saturating_sub(run.since_ms) >= JUST_NOW_MS => {
            order.steps[at].note = "lo retomo donde iba".to_owned();
            tell_or_replace(order, at, world, run, says::GO_ON, None).map(Crew::Busy)
        }
        Look::Gone { .. } | Look::Never => recover(order, at, world, run, Problem::Fell, "se cerró su terminal", says::GO_ON),
        Look::Closed => {
            let text = order.closed_by_the_user(at, world.now());
            order.tell_question(at, text);
            Ok(Crew::Busy(Next::Never))
        }
        Look::Stuck(said) => recover(order, at, world, run, Problem::Stuck, &said, says::STILL_THERE),
        Look::Unfinished(said) => { let text = says::unfinished(&said); recover(order, at, world, run, Problem::Unfinished, &said, &text) }
        Look::NoQuota(said) => { run.spent = true; recover(order, at, world, run, Problem::Quota, &said, "") }
    }
}

fn put_back(order: &mut Order, at: usize, run: &Run) {
    if let Some(last) = order.steps[at].runs.last_mut() { *last = run.clone(); }
}

/// It is known to be launched. One that repairs the joined work has it in its folder, which may be a new one.
fn works(order: &mut Order, at: usize, run: &mut Run) {
    run.phase = Phase::Working;
    if run.errand != Errand::Task { order.tree = Some(run.tree.clone()); }
    put_back(order, at, run);
}

/// One more try with an agent that does not go on: the same one while that makes sense, and another one after that.
fn recover(order: &mut Order, at: usize, world: &mut dyn World, run: Run, problem: Problem, said: &str, text: &str) -> Result<Crew, Halt> {
    let Some(n) = order.steps[at].again(problem, "", said) else {
        put_back(order, at, &run);
        give_up(order, at, world.now(), problem);
        return Ok(Crew::Busy(Next::Never));
    };
    let same = match problem {
        Problem::Fell | Problem::Stuck | Problem::Launch => n == 1,
        Problem::Unfinished => n < TRIES,
        Problem::Short => true,
        _ => false,
    };
    note(order, at, world.now(), problem, if same { "lo retomo" } else { "sigue otro agente" }, n);
    if same { tell_or_replace(order, at, world, run, text, Some(problem)) } else { replace(order, at, world, run) }.map(Crew::Busy)
}

/// Saved as told before it is told: a second message would be worse than one that is missed, which only looks like silence.
/// `tried`: the problem whose try this is, which is given back when nothing could be told.
fn tell_or_replace(order: &mut Order, at: usize, world: &mut dyn World, mut run: Run, text: &str, tried: Option<Problem>) -> Result<Next, Halt> {
    let text = says::message(&order.steps[at], &run, text);
    let before = (run.since_ms, run.asked.clone());
    (run.since_ms, run.asked) = (world.now(), None);
    put_back(order, at, &run);
    world.save(order)?;
    match world.tell(order, &mut run, &text) {
        Ok(()) => { put_back(order, at, &run); Ok(Next::In(AGENT_MS)) }
        Err(Snag::Trouble { said, .. }) => {
            let text = format!("{}: {}", order.steps[at].title, says::not_taken_up(&said));
            order.record(world.now(), text);
            replace(order, at, world, run)
        }
        Err(snag) => {
            (run.since_ms, run.asked) = before;
            put_back(order, at, &run);
            if let Some(problem) = tried { order.steps[at].take_back(problem); }
            trouble(order, at, world, snag)
        }
    }
}

fn replace(order: &mut Order, at: usize, world: &mut dyn World, mut run: Run) -> Result<Next, Halt> {
    run.phase = Phase::Over;
    put_back(order, at, &run);
    hire(order, at, world, run.errand)
}

fn hire(order: &mut Order, at: usize, world: &mut dyn World, errand: Errand) -> Result<Next, Halt> {
    // It takes over from the last one that was at the same.
    let before = order.steps[at].runs.last().filter(|run| run.errand == errand).cloned();
    order.steps[at].todo = Some(errand.clone());
    let mut run = match world.cast(order, at, &errand, before.as_ref()) {
        Ok(run) => run,
        Err(snag) => return trouble(order, at, world, snag),
    };
    let task = says::task(order, at, &run, before.as_ref());
    order.steps[at].runs.push(run.clone());
    world.save(order)?;
    match world.launch(order, at, &mut run, &task) {
        Ok(()) => {
            works(order, at, &mut run);
            let who = says::who(&run);
            let title = order.steps[at].title.clone();
            let asked = match &order.steps[at].work { Work::Agent { wish, .. } if errand == Errand::Task => wish.effort.clone(), _ => None };
            let other = asked.filter(|asked| run.effort.as_ref() != Some(asked)).map(|asked| format!(", que no trabaja con esfuerzo {asked}")).unwrap_or_default();
            order.record(world.now(), format!("{title}: lo hace {who}{other} en {}", run.tree.branch));
            Ok(Next::In(AGENT_MS))
        }
        Err(snag) => { run.phase = Phase::Refused; put_back(order, at, &run); trouble(order, at, world, snag) }
    }
}

// ---- the order's own branch ------------------------------------------------------------------------------------------

fn join(order: &mut Order, at: usize, world: &mut dyn World) -> Result<Next, Halt> {
    if let Some(next) = with_strays(order, at, world)? { return Ok(next); }
    if order.tree.is_none() {
        // From what the order before this one leaves there.
        if let Err(snag) = world.turn_to_land(order) { return trouble(order, at, world, snag); }
        match world.plant(order) {
            Ok(tree) => { order.tree = Some(tree); world.save(order)?; }
            Err(snag) => return trouble(order, at, world, snag),
        }
    }
    if let Crew::Busy(next) = crew(order, at, world)? { return Ok(next); }
    if let Err(snag) = world.turn_to_land(order).and_then(|()| world.grow(order)) { return trouble(order, at, world, snag); }
    let Work::Join(Merging { joined, fresh, .. }) = &order.steps[at].work else { return Ok(Next::Never) };
    let tips = order.tips();
    if tips.is_empty() {
        // Nothing was finished, so there is nothing to check nor to leave anywhere.
        for step in order.steps.iter_mut().filter(|step| !step.state.is_over()) { step.drop_it("no quedó ninguna rama"); }
        return Ok(Next::Now);
    }
    let left: Vec<Tip> = fresh.iter().cloned().chain(tips).filter(|tip| !joined.contains(tip)).collect();
    for tip in left {
        match world.merge(order, &tip) {
            Ok(Merged::Yes) => if let Work::Join(merging) = &mut order.steps[at].work { merging.joined.push(tip); },
            Ok(Merged::Clash(files)) => {
                let step = &mut order.steps[at];
                let Some(n) = step.again(Problem::Conflict, &tip.branch, &files.join(", ")) else {
                    give_up(order, at, world.now(), Problem::Conflict);
                    return Ok(Next::Never);
                };
                note(order, at, world.now(), Problem::Conflict, &format!("lo arregla un agente ({})", says::some(&files)), n);
                return hire(order, at, world, Errand::Merge { branch: tip.branch, sha: tip.sha, files });
            }
            Err(snag) => return trouble(order, at, world, snag),
        }
    }
    order.steps[at].done("");
    Ok(Next::Now)
}

/// Asks before commits that are not of this order go to the target with it: the agents started from a branch that has more
/// than it does.
fn with_strays(order: &mut Order, at: usize, world: &mut dyn World) -> Result<Option<Next>, Halt> {
    let Land::Into(branch) = &order.grant.land else { return Ok(None) };
    if order.grant.strays { return Ok(None); }
    let many = match world.strays(order, branch) { Ok(many) => many, Err(snag) => return trouble(order, at, world, snag).map(Some) };
    if many == 0 { return Ok(None); }
    let (text, options) = says::with_strays(branch, many);
    order.steps[at].note = "necesito que elijas".to_owned();
    order.steps[at].ask(Asks::Strays, text.clone(), options, world.now());
    order.tell_question(at, text);
    Ok(Some(Next::Never))
}

/// Asks for the yes that the user wanted to give first. Once they gave it, it is not asked again.
fn with_their_yes(order: &mut Order, at: usize, world: &dyn World) -> Option<Next> {
    order.steps[at].holds().filter(|hold| order.grant.holds.contains(hold))?;
    let (text, options) = says::their_yes(&order.steps[at]);
    order.steps[at].note = "espera tu sí".to_owned();
    order.steps[at].ask(Asks::GoAhead, text.clone(), options, world.now());
    order.tell_question(at, text);
    Some(Next::Never)
}

fn check(order: &mut Order, at: usize, world: &mut dyn World) -> Result<Next, Halt> {
    if let Some(next) = with_their_yes(order, at, world) { return Ok(next); }
    if let Crew::Busy(next) = crew(order, at, world)? { return Ok(next); }
    let commit = match world.head(order) { Ok(sha) => sha, Err(snag) => return trouble(order, at, world, snag) };
    let (place, build) = (order.grant.place.unwrap_or(Place::Here), order.grant.build);
    let Work::Check { job, count, .. } = &mut order.steps[at].work else { return Ok(Next::Never) };
    if job.as_ref().is_none_or(|job| job.commit != commit) {
        *count += 1;
        *job = Some(Job { id: format!("{}-{count}", order.id), commit, place, build, remote: None });
        world.save(order)?;
    }
    let Work::Check { job: Some(job), .. } = &order.steps[at].work else { return Ok(Next::Never) };
    let mut job = job.clone();
    let seen = world.check(order, &mut job);
    let step = &mut order.steps[at];
    let Work::Check { job: kept, report, did, .. } = &mut step.work else { return Ok(Next::Never) };
    *kept = Some(job);
    match seen {
        Ok(Checking::Did(what)) => { did.push(what.clone()); order.record(world.now(), what); Ok(Next::Now) }
        Ok(Checking::Elsewhere { why, other }) => {
            *kept = None;
            let (text, options) = says::check_it_elsewhere(place, &why, other);
            order.steps[at].note = "necesito que elijas".to_owned();
            order.steps[at].ask(Asks::Place, text.clone(), options, world.now());
            order.tell_question(at, text);
            Ok(Next::Never)
        }
        Ok(Checking::Stopped) => {
            *kept = None;
            let (text, options) = says::check_stopped(step);
            step.note = "la cancelaste".to_owned();
            step.ask(Asks::Trouble, text.clone(), options, world.now());
            order.tell_question(at, text);
            Ok(Next::Never)
        }
        Ok(Checking::Going(note)) => { step.note = note; Ok(Next::In(CHECK_MS)) }
        Ok(Checking::Lost { fault: false }) => { *kept = None; Ok(Next::Now) }
        Ok(Checking::Lost { fault: true }) => { *kept = None; trouble(order, at, world, Snag::new(Problem::Local, "", "se cortó la comprobación")) }
        Ok(Checking::Passed(passed)) => {
            let (note, sha) = (says::passed(&passed), says::short(&passed.commit));
            *report = Some(passed);
            step.done(&note);
            order.record(world.now(), format!("Pasaron las comprobaciones {} en {sha}", place.said()));
            Ok(Next::Now)
        }
        Ok(Checking::Nothing) if order.grant.unchecked => { step.drop_it("sin comprobaciones"); Ok(Next::Now) }
        Ok(Checking::Nothing) => {
            let (text, options) = says::nothing_checks_it(order);
            order.steps[at].note = "necesito que elijas".to_owned();
            order.steps[at].ask(Asks::Unchecked, text.clone(), options, world.now());
            order.tell_question(at, text);
            Ok(Next::Never)
        }
        Ok(Checking::Failed { check, output }) => {
            *kept = None;
            let Some(n) = step.again(Problem::Failed, &check, &output) else {
                give_up(order, at, world.now(), Problem::Failed);
                return Ok(Next::Never);
            };
            note(order, at, world.now(), Problem::Failed, &format!("{check}; lo arregla un agente"), n);
            hire(order, at, world, Errand::Fix { check, output, slow: false })
        }
        Ok(Checking::Slow { check, said }) => {
            *kept = None;
            match step.again(Problem::Slow, &check, &said) {
                // What it built so far is still there, and that may be enough.
                Some(1) => { note(order, at, world.now(), Problem::Slow, "la lanzo otra vez", 1); Ok(Next::Now) }
                Some(n) if n < TRIES => {
                    note(order, at, world.now(), Problem::Slow, "un agente mira por qué", n);
                    hire(order, at, world, Errand::Fix { check, output: said, slow: true })
                }
                _ => { give_up(order, at, world.now(), Problem::Slow); Ok(Next::Never) }
            }
        }
        // One that waits for its turn is still the same one.
        Err(snag) => { if matches!(snag, Snag::Trouble { .. }) { *kept = None; } trouble(order, at, world, snag) }
    }
}

fn fetch(order: &mut Order, at: usize, world: &mut dyn World) -> Result<Next, Halt> {
    let job = order.steps.iter().find_map(|step| match &step.work { Work::Check { job: Some(job), .. } => Some(job.clone()), _ => None });
    let Some(job) = job else { order.steps[at].drop_it("no se compiló nada"); return Ok(Next::Now) };
    match world.fetch(order, &job) {
        Ok(None) => Ok(Next::In(CHECK_MS)),
        Ok(Some(found)) => {
            let step = &mut order.steps[at];
            if let Work::Fetch { files } = &mut step.work { *files = found; }
            step.done("");
            Ok(Next::Now)
        }
        Err(snag) => trouble(order, at, world, snag),
    }
}

fn land(order: &mut Order, at: usize, world: &mut dyn World) -> Result<Next, Halt> {
    let Land::Into(branch) = order.grant.land.clone() else { order.steps[at].drop_it("se queda en su rama"); return Ok(Next::Now) };
    if let Some(next) = with_their_yes(order, at, world) { return Ok(next); }
    let Work::Land { aim } = &order.steps[at].work else { return Ok(Next::Never) };
    let aim = match aim.clone() {
        Some(aim) => aim,
        None => {
            if let Some(next) = with_strays(order, at, world)? { return Ok(next); }
            // Only the commit that passed. Without checks, and only because the user said so, the end of the branch.
            let to = match order.passed().map(|report| report.commit.clone()) { Some(sha) => Ok(sha), None => world.head(order) };
            let aim = match to.and_then(|to| Ok(Aim { from: world.end_of(order, &branch)?, to, branch: branch.clone() })) {
                Ok(aim) => aim,
                Err(snag) => return trouble(order, at, world, snag),
            };
            if let Work::Land { aim: kept } = &mut order.steps[at].work { *kept = Some(aim.clone()); }
            aim
        }
    };
    // Also when it was saved before: the user may have stopped it since.
    world.save(order)?;
    match world.land(order, &aim) {
        Ok(Landed::Yes) => {
            order.steps[at].done(&says::short(&aim.to));
            order.record(world.now(), format!("{} quedó en {}", aim.branch, says::short(&aim.to)));
            Ok(Next::Now)
        }
        Ok(Landed::Moved) => {
            let Some(n) = order.steps[at].again(Problem::Moved, &branch, "tiene commits nuevos") else {
                give_up(order, at, world.now(), Problem::Moved);
                return Ok(Next::Never);
            };
            let sha = match world.end_of(order, &branch) { Ok(sha) => sha, Err(snag) => return trouble(order, at, world, snag) };
            // What is new there is joined and all of it checked again: what passed was something else.
            for step in &mut order.steps {
                if let Work::Join(merging) = &mut step.work { merging.fresh = Some(Tip { branch: branch.clone(), sha: sha.clone() }); }
                if !matches!(step.work, Work::Agent { .. }) { step.reopen(); }
            }
            note(order, at, world.now(), Problem::Moved, "lo junto y compruebo otra vez", n);
            Ok(Next::Now)
        }
        Err(snag) => {
            if let Work::Land { aim } = &mut order.steps[at].work { if matches!(snag, Snag::Trouble { .. }) { *aim = None; } }
            trouble(order, at, world, snag)
        }
    }
}

// ---- problems --------------------------------------------------------------------------------------------------------

/// Something that may only need time or another go.
fn trouble(order: &mut Order, at: usize, world: &mut dyn World, snag: Snag) -> Result<Next, Halt> {
    let step = &mut order.steps[at];
    let (problem, about, said) = match snag {
        Snag::Busy(why) => {
            step.not_before_ms = world.now() + BUSY_MS;
            step.note = cut(&why, NOTE_CHARS);
            return Ok(Next::In(BUSY_MS));
        }
        Snag::Yours(what) => {
            step.not_before_ms = world.now() + BUSY_MS;
            step.note = cut(&what, NOTE_CHARS);
            (step.waits, step.held) = (Some(what), true);
            return Ok(Next::In(BUSY_MS));
        }
        Snag::Trouble { problem, about, said } => (problem, about, said),
    };
    let Some(n) = step.again(problem, &about, &said) else {
        give_up(order, at, world.now(), problem);
        return Ok(Next::Never);
    };
    let wait = WAIT_MS[usize::from(n) - 1];
    step.not_before_ms = world.now() + wait;
    note(order, at, world.now(), problem, "lo intento otra vez", n);
    Ok(Next::In(wait))
}

/// What is done about a problem, next to the step and in what is remembered of the order.
fn note(order: &mut Order, at: usize, now: u64, problem: Problem, doing: &str, n: u8) {
    let step = &mut order.steps[at];
    step.note = says::trying(problem, doing, n);
    let said = step.troubles.iter().rev().find(|trouble| trouble.problem == problem).map(|trouble| trouble.said.as_str()).filter(|said| !said.is_empty());
    let text = format!("{}: {}{}", step.title, step.note, said.map(|said| format!(". {said}")).unwrap_or_default());
    order.record(now, text);
}

/// It was tried enough: this step waits for the user, and nothing else does.
fn give_up(order: &mut Order, at: usize, now: u64, problem: Problem) {
    let (text, options) = says::stuck(order, at, problem);
    let step = &mut order.steps[at];
    step.note = format!("{TRIES} intentos; necesito que elijas");
    step.ask(Asks::Trouble, text.clone(), options, now);
    let title = step.title.clone();
    order.record(now, format!("{title}: {}; {TRIES} intentos no lo arreglaron", problem.said()));
    order.tell_question(at, text);
}
