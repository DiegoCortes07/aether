//! The engine of orders over a made up world, which can be cut before or after anything it does.
use super::driver::{turn, Checking, Halt, Judged, Landed, Look, Merged, Next, Snag, World};
use super::model::*;
use super::says;
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::rc::Rc;

/// What an agent does until it is told something: then it goes to the next one.
#[derive(Clone, Debug)]
enum Fate {
    Ends,
    /// It ends where it already was: it changed nothing.
    Keeps,
    Pretends,
    Falls,
    /// The user closes its terminal, in the window or from anywhere else.
    Closed,
    Reboots,
    Silent,
    Spent,
    Leaves(&'static str),
    /// A permission in its terminal.
    Asks(&'static str),
    /// It ended its turn with a question.
    Wonders(&'static str),
    Deaf,
    /// Whoever launched it went before telling it its task.
    Orphan,
}

#[derive(Clone, Debug)]
struct Agent { errand: Errand, tree: Tree, program: String, fates: VecDeque<Fate>, since: u64, task: String, told: Vec<String> }

/// What stays when the process dies.
#[derive(Default)]
struct Reality {
    now: u64,
    disk: Option<Order>,
    saves: usize,
    news: Vec<News>,
    commands: Vec<Command>,
    /// A command that the user writes right before this save.
    stop_at: Option<(usize, Command)>,
    /// Everything that was started, in order.
    did: Vec<String>,
    agents: BTreeMap<String, Agent>,
    /// For each kind of errand, what the next agents launched for it will do.
    fates: BTreeMap<&'static str, VecDeque<Vec<Fate>>>,
    launch_fails: usize,
    /// A launch says no and the agent starts anyway.
    slow_host: bool,
    /// How many times somebody else has the turn.
    busy: usize,
    clashes: BTreeMap<String, Vec<String>>,
    joined: Vec<Tip>,
    fixes: usize,
    checks: BTreeMap<String, (u64, Checking)>,
    verdicts: VecDeque<&'static str>,
    target: Vec<String>,
    moves: usize,
    /// What the reviewer says, each time it looks at something new. Nothing missing when it is empty.
    reviews: VecDeque<&'static str>,
    reviewed: BTreeMap<String, &'static str>,
    strays: usize,
    /// How many times a check that nobody wants cannot be stopped yet.
    deaf_checks: usize,
    /// How many times the folder of the target has something of the user that was not saved.
    unsaved: usize,
    /// How many times an agent cannot be told anything yet.
    shut: usize,
    /// How many times an agent cannot be opened again at all.
    lost: usize,
}

impl Reality {
    fn head(&self) -> String { format!("head-{}-{}", self.joined.len(), self.fixes) }
    fn count(&self, what: &str) -> usize { self.did.iter().filter(|line| line.starts_with(what)).count() }
}

struct Fake { real: Rc<RefCell<Reality>>, calls: usize, cut: Option<(usize, bool)> }

struct Cut;

impl Fake {
    /// Does something of the world, or dies right before or right after it.
    fn call<T>(&mut self, does: impl FnOnce(&mut Reality) -> T) -> T {
        self.calls += 1;
        let cut = self.cut.filter(|(at, _)| *at == self.calls);
        if cut == Some((self.calls, false)) { resume_unwind(Box::new(Cut)); }
        let result = does(&mut self.real.borrow_mut());
        if cut.is_some() { resume_unwind(Box::new(Cut)); }
        result
    }
}

fn kind(errand: &Errand) -> &'static str {
    match errand { Errand::Task => "task", Errand::Merge { .. } => "merge", Errand::Fix { .. } => "fix" }
}

impl World for Fake {
    fn now(&self) -> u64 { self.real.borrow().now }

    fn save(&mut self, order: &mut Order) -> Result<(), Halt> {
        self.call(|real| {
            real.saves += 1;
            if let Some((_, command)) = real.stop_at.take_if(|(at, _)| *at == real.saves) { real.commands.push(command); }
            if !real.commands.is_empty() { return Err(Halt::Read); }
            real.news.append(&mut order.news);
            real.disk = Some(order.clone());
            Ok(())
        })
    }

    fn cast(&mut self, order: &Order, at: usize, errand: &Errand, before: Option<&Run>) -> Result<Run, Snag> {
        let mission = format!("m{}", self.real.borrow().did.len() + self.calls * 100);
        let program = if before.is_some_and(|run| run.spent) { "codex" } else { "claude" };
        // One that is alive keeps its folder: whoever takes over gets another.
        let alive = before.is_some_and(|run| self.real.borrow().agents.get(&run.mission).is_some_and(|agent| matches!(agent.fates[0], Fate::Silent | Fate::Leaves(_) | Fate::Spent)));
        let tree = match (errand, before, &order.tree) {
            (Errand::Task, Some(run), _) if !alive => run.tree.clone(),
            (Errand::Merge { .. } | Errand::Fix { .. }, _, Some(tree)) if !alive => tree.clone(),
            _ => Tree { branch: format!("aether/{}-{mission}", order.steps[at].id), path: format!("C:/wt/{mission}"), base: "base".into() },
        };
        Ok(Run {
            mission, errand: errand.clone(), program: program.into(), model: None, effort: None, profile: None, tree, phase: Phase::Planned,
            terminal: None, session: None, since_ms: self.now(), asked: None, spent: false, review: None, closed: false,
        })
    }

    fn launch(&mut self, _: &Order, _: usize, run: &mut Run, task: &str) -> Result<(), Snag> {
        self.call(|real| {
            if real.launch_fails > 0 { real.launch_fails -= 1; return Err(Snag::new(Problem::Launch, "", "no hay terminales")); }
            let slow = std::mem::take(&mut real.slow_host);
            for (mission, agent) in &real.agents {
                assert!(agent.tree.path != run.tree.path || !matches!(agent.fates[0], Fate::Silent | Fate::Spent), "{mission} is still in {}", run.tree.path);
            }
            let fates = real.fates.get_mut(kind(&run.errand)).and_then(VecDeque::pop_front).unwrap_or_else(|| vec![Fate::Ends]);
            real.did.push(format!("launch {} {}", kind(&run.errand), run.program));
            real.agents.insert(run.mission.clone(), Agent {
                errand: run.errand.clone(), tree: run.tree.clone(), program: run.program.clone(), fates: fates.into(), since: real.now, task: task.into(), told: vec![],
            });
            if slow { Err(Snag::new(Problem::Launch, "", "el host no contestó")) } else { Ok(()) }
        })
    }

    fn look(&mut self, _: &Order, run: &mut Run) -> Look {
        self.call(|real| {
            let now = real.now;
            let Some(agent) = real.agents.get(&run.mission).cloned() else { return Look::Never };
            assert_eq!((&agent.program, &agent.errand), (&run.program, &run.errand));
            match &agent.fates[0] {
                Fate::Falls => Look::Gone { fault: true },
                // What they closed before it was given something else is an old story.
                Fate::Closed if run.since_ms <= agent.since => Look::Closed,
                Fate::Closed => Look::Gone { fault: true },
                Fate::Reboots => Look::Gone { fault: false },
                Fate::Spent => Look::NoQuota("usage limit reached".into()),
                Fate::Deaf => Look::Untold { fault: true },
                Fate::Orphan => Look::Untold { fault: false },
                Fate::Asks(what) => Look::Asks { what: (*what).into(), here: false },
                Fate::Wonders(what) => Look::Asks { what: (*what).into(), here: true },
                _ if now < agent.since + 60_000 => Look::Busy("editando".into()),
                Fate::Silent => Look::Stuck("20 min sin señales".into()),
                Fate::Leaves(why) => Look::Unfinished((*why).into()),
                Fate::Pretends | Fate::Keeps => Look::Ready(format!("{}-end", run.tree.branch)),
                Fate::Ends => {
                    match &agent.errand {
                        Errand::Merge { branch, sha, .. } => { real.clashes.remove(branch); let tip = Tip { branch: branch.clone(), sha: sha.clone() }; if !real.joined.contains(&tip) { real.joined.push(tip); } }
                        Errand::Fix { .. } => if real.did.last().is_some_and(|line| line.starts_with("launch fix")) { real.did.push("fixed".into()); real.fixes += 1; },
                        Errand::Task => {}
                    }
                    let again = if agent.told.is_empty() { String::new() } else { format!("-{}", agent.told.len()) };
                    Look::Ready(format!("{}-end{again}", run.tree.branch))
                }
            }
        })
    }

    fn judge(&mut self, _: &Order, _: usize, run: &Run, sha: &str) -> Judged {
        self.call(|real| {
            let key = format!("{}:{sha}", run.mission);
            let Some(said) = real.reviewed.get(&key) else {
                let said = real.reviews.pop_front().unwrap_or("");
                real.did.push("judge".into());
                real.reviewed.insert(key, said);
                return Judged::Going;
            };
            match *said { "" => Judged::Fine, "nobody" => Judged::Nobody("no hay otro modelo".into()), said => Judged::Short(said.into()) }
        })
    }

    fn strays(&mut self, _: &Order, _: &str) -> Result<usize, Snag> { Ok(self.real.borrow().strays) }

    fn stop(&mut self, _: &Order, job: &Job) -> bool {
        self.call(|real| {
            if real.deaf_checks > 0 { real.deaf_checks -= 1; return false; }
            real.did.push(format!("stop {}", job.id));
            true
        })
    }

    fn tell(&mut self, _: &Order, run: &mut Run, text: &str) -> Result<(), Snag> {
        self.call(|real| {
            let now = real.now;
            if real.shut > 0 { real.shut -= 1; return Err(Snag::Busy("su terminal no acepta texto todavía".into())); }
            if real.lost > 0 { real.lost -= 1; return Err(Snag::new(Problem::Launch, "", "su sesión ya no está guardada")); }
            real.did.push(format!("tell {}", kind(&run.errand)));
            let Some(agent) = real.agents.get_mut(&run.mission) else { return Err(Snag::new(Problem::Fell, "", "no está")) };
            agent.told.push(text.into());
            agent.since = now;
            if agent.fates.len() > 1 { agent.fates.pop_front(); }
            Ok(())
        })
    }

    fn plant(&mut self, order: &Order) -> Result<Tree, Snag> { Ok(Tree { branch: format!("aether/{}", order.id), path: "C:/wt/order".into(), base: "base".into() }) }

    fn grow(&mut self, _: &Order) -> Result<(), Snag> { self.call(|_| Ok(())) }

    fn merge(&mut self, _: &Order, tip: &Tip) -> Result<Merged, Snag> {
        self.call(|real| {
            if real.joined.contains(tip) { return Ok(Merged::Yes); }
            if let Some(files) = real.clashes.get(&tip.branch).or_else(|| real.clashes.get("any")) { return Ok(Merged::Clash(files.clone())); }
            real.did.push(format!("merge {}", tip.branch));
            real.joined.push(tip.clone());
            Ok(Merged::Yes)
        })
    }

    fn head(&mut self, _: &Order) -> Result<String, Snag> { Ok(self.real.borrow().head()) }

    fn end_of(&mut self, _: &Order, _: &str) -> Result<String, Snag> { Ok(self.real.borrow().target.last().unwrap().clone()) }

    fn check(&mut self, _: &Order, job: &mut Job) -> Result<Checking, Snag> {
        self.call(|real| {
            let now = real.now;
            if !real.checks.contains_key(&job.id) {
                assert_eq!(job.commit, real.head(), "it checks what is there");
                let verdict = match real.verdicts.pop_front() {
                    None | Some("yes") => Checking::Passed(Report {
                        commit: job.commit.clone(), checks: vec![Checked { name: "pruebas".into(), ok: true, detail: "3.100 pruebas".into() }], files: vec![],
                    }),
                    Some("nothing") => Checking::Nothing,
                    Some("off") => Checking::Lost { fault: false },
                    Some("broken") => Checking::Lost { fault: true },
                    Some("cloud") => return Err(Snag::new(Problem::Cloud, "", "la máquina no respondió")),
                    Some("did") => return Ok(Checking::Did("Prendí la VM «taller»".into())),
                    Some("elsewhere") => Checking::Elsewhere { why: "la nube solo sabe compilar proyectos que traen scripts/verify.mjs".into(), other: true },
                    Some("stopped") => Checking::Stopped,
                    Some(name) => Checking::Failed { check: name.into(), output: format!("{name}: se esperaba 1 y dio 2") },
                };
                real.did.push(format!("check {}", job.commit));
                real.checks.insert(job.id.clone(), (now, verdict));
            }
            job.remote = Some(format!("remote-{}", job.id));
            let (since, verdict) = &real.checks[&job.id];
            Ok(if now < since + 30_000 { Checking::Going("1.204 de 3.100 pruebas".into()) } else { verdict.clone() })
        })
    }

    fn fetch(&mut self, _: &Order, job: &Job) -> Result<Option<Vec<File>>, Snag> {
        assert!(job.remote.is_some());
        self.call(|_| Ok(Some(vec![File { path: "C:/dl/aether.exe".into(), sha256: "ab12".into() }])))
    }

    fn land(&mut self, _: &Order, aim: &Aim) -> Result<Landed, Snag> {
        self.call(|real| {
            if real.target.contains(&aim.to) { return Ok(Landed::Yes); }
            if real.moves > 0 { real.moves -= 1; let other = format!("other-{}", real.moves); real.target.push(other); }
            if real.target.last() != Some(&aim.from) { return Ok(Landed::Moved); }
            if real.unsaved > 0 { real.unsaved -= 1; return Err(Snag::Yours("el worktree de «develop» tiene 3 cambio(s) sin commitear".into())); }
            assert_eq!(aim.to, real.head(), "it lands what is there");
            real.did.push(format!("land {}", aim.to));
            real.target.push(aim.to.clone());
            Ok(Landed::Yes)
        })
    }

    fn turn_to_land(&mut self, _: &Order) -> Result<(), Snag> {
        self.call(|real| if real.busy > 0 { real.busy -= 1; Err(Snag::Busy("espera a que termine otro encargo en develop".into())) } else { Ok(()) })
    }
}

fn grant(land: Land, place: Option<Place>, build: bool) -> Grant {
    Grant { words: "Lanza tres agentes que hagan esto, integra y compila".into(), later: vec![], land, build, place, unchecked: false, strays: false, holds: vec![], then: String::new() }
}

fn hire(name: &str) -> Hire { Hire { title: format!("Hacer {name}"), task: format!("Haz {name}"), ..Default::default() } }

fn order(names: &[&str], grant: Grant) -> Order {
    Order::new("ord1", None, "Tres mejoras", "C:/repo", names.iter().map(|name| hire(name)).collect(), grant, 1)
}

fn three() -> Order { order(&["login", "ajustes", "temas"], grant(Land::Into("develop".into()), Some(Place::Here), false)) }

type Real = Rc<RefCell<Reality>>;

fn real(order: Order, set: impl FnOnce(&mut Reality)) -> Real {
    let mut real = Reality { now: 1_000_000, disk: Some(order), target: vec!["base".into()], ..Default::default() };
    set(&mut real);
    Rc::new(RefCell::new(real))
}

/// One process with an order, until it has nothing to do without the user or it is cut. `true`: it was cut.
fn drive(real: &Real, cut: Option<(usize, bool)>) -> bool {
    let mut world = Fake { real: real.clone(), calls: 0, cut };
    let mut order = real.borrow().disk.clone().unwrap();
    for _ in 0..2_000 {
        {
            let mut real = real.borrow_mut();
            let now = real.now;
            for command in std::mem::take(&mut real.commands) { order.obey(&command, now); real.did.push("obeyed".into()); real.disk = Some(order.clone()); }
        }
        if !order.runs() { return false; }
        match catch_unwind(AssertUnwindSafe(|| turn(&mut order, &mut world))) {
            Err(_) => return true,
            Ok(Err(Halt::Read)) => order = real.borrow().disk.clone().unwrap(),
            Ok(Err(Halt::Unsaved(why))) => panic!("{why}"),
            Ok(Ok(Next::In(ms))) => real.borrow_mut().now += ms,
            Ok(Ok(Next::Now)) => {}
            Ok(Ok(Next::Never)) => assert!(!order.runs(), "nothing would wake it: {:#?}", order.rows()),
        }
    }
    panic!("it never ends: {:#?}", order.rows());
}

fn end(real: &Real) -> Order { real.borrow().disk.clone().unwrap() }

fn say(real: &Real, reply: Reply, words: &str) {
    let (step, asked_ms) = { let order = end(real); let (step, asked) = order.questions().next().expect("a question"); (step.id.clone(), asked.asked_ms) };
    real.borrow_mut().commands.push(Command::Answer { step, asked_ms, reply, words: words.into() });
}

fn notes(order: &Order) -> Vec<(State, String)> { order.rows().into_iter().map(|row| (row.state, row.note)).collect() }

#[test]
fn an_order_goes_from_its_agents_to_the_branch_and_says_so_once() {
    let real = real(three(), |_| {});
    assert!(!drive(&real, None));
    let order = end(&real);
    assert_eq!((order.status, order.tally()), (Status::Done, (6, 6)));
    let real = real.borrow();
    assert_eq!((real.count("launch"), real.count("merge"), real.count("check"), real.count("land")), (3, 3, 1, 1));
    assert_eq!(real.target, ["base", "head-3-0"]);
    assert_eq!(real.news.len(), 1);
    assert_eq!(real.news[0].text, "**Terminé: Tres mejoras.**\n`develop` quedó en `head-3-0`, con las ramas de 3 agentes.\nComprobado en este PC: pruebas (3.100 pruebas) bien.\nNo subí nada a GitHub.");
    let task = &real.agents.values().next().unwrap().task;
    assert!(task.starts_with("Haz login") && task.contains("«Lanza tres agentes que hagan esto, integra y compila»") && task.contains("Hacer ajustes; Hacer temas"), "{task}");
}

/// The heart of it: whatever is being done when the process dies, the next one finishes the order and nothing is done twice.
#[test]
fn cut_anywhere_it_ends_the_same_and_does_nothing_twice() {
    let cloud = || order(&["login", "ajustes"], grant(Land::Into("develop".into()), Some(Place::Cloud), true));
    type Case = (&'static str, fn() -> Order, fn(&mut Reality));
    let cases: [Case; 5] = [
        ("plain", three, |_| {}),
        ("clash", three, |real| { real.clashes.insert("any".into(), vec!["src/ajustes.rs".into()]); }),
        ("failing", three, |real| real.verdicts = ["login", "yes"].into()),
        ("moved", three, |real| real.moves = 1),
        ("cloud", cloud, |_| {}),
    ];
    for (name, order, set) in cases {
        let whole = real(order(), set);
        assert!(!drive(&whole, None));
        let (whole_order, whole) = (end(&whole), whole.borrow());
        assert_eq!(whole_order.status, Status::Done, "{name}");
        for after in [false, true] {
            for at in 1.. {
                let real = real(order(), set);
                if !drive(&real, Some((at, after))) { assert!(at > 20, "{name}: only {at} points"); break; }
                assert!(!drive(&real, None));
                let (order, real) = (end(&real), real.borrow());
                let said = format!("{name}, cut at {at}, after: {after}: {:#?}", real.did);
                assert_eq!(order.tally(), whole_order.tally(), "{said}");
                for what in ["launch task", "launch merge", "launch fix", "merge", "check", "land"] { assert_eq!(real.count(what), whole.count(what), "{what}: {said}"); }
                assert_eq!(real.target.last(), whole.target.last(), "{said}");
                assert_eq!(real.news.len(), 1, "{said}");
            }
        }
    }
}

/// Cut twice, at every pair of points of the plain order: what a cut leaves behind is itself safe to cut.
#[test]
fn cut_twice_it_still_does_nothing_twice() {
    for first in 1.. {
        if !drive(&real(three(), |_| {}), Some((first, true))) { break; }
        for second in 1.. {
            let real = real(three(), |_| {});
            assert!(drive(&real, Some((first, true))));
            if !drive(&real, Some((second, first % 2 == 0))) { break; }
            assert!(!drive(&real, None));
            let (order, real) = (end(&real), real.borrow());
            assert_eq!((order.tally(), real.count("launch"), real.count("land"), real.news.len()), ((6, 6), 3, 1, 1), "{first} and {second}: {:#?}", real.did);
        }
    }
}

/// «Cancela» written at any moment: whatever was about to start does not.
#[test]
fn nothing_starts_after_the_user_stops_it() {
    for command in [Command::Cancel, Command::Pause] {
        for at in 1.. {
            let real = real(three(), |real| real.stop_at = Some((at, command.clone())));
            assert!(!drive(&real, None));
            let (order, real) = (end(&real), real.borrow());
            let Some(obeyed) = real.did.iter().position(|line| line == "obeyed") else { assert!(at > 10); break };
            assert!(real.did[obeyed + 1..].iter().all(|line| line.starts_with("stop ")), "{command:?} at {at}: {:#?}", real.did);
            assert_eq!(order.status, if command == Command::Cancel { Status::Cancelled } else { Status::Paused });
        }
    }
}

#[test]
fn a_paused_order_goes_on_where_it_was() {
    let real = real(three(), |real| real.stop_at = Some((6, Command::Pause)));
    drive(&real, None);
    let launched = real.borrow().count("launch");
    real.borrow_mut().commands.push(Command::Resume);
    drive(&real, None);
    assert_eq!((end(&real).status, real.borrow().count("launch"), real.borrow().count("land")), (Status::Done, 3, 1), "{launched} before");
}

#[test]
fn an_agent_that_falls_is_taken_up_then_replaced_and_then_only_its_step_asks() {
    let real = real(three(), |real| { real.fates.insert("task", [vec![Fate::Falls, Fate::Falls], vec![Fate::Ends], vec![Fate::Ends], vec![Fate::Falls], vec![Fate::Falls]].into()); });
    assert!(!drive(&real, None));
    let order = end(&real);
    assert_eq!(notes(&order)[..4], [
        (State::Asking, "3 intentos; necesito que elijas".to_owned()), (State::Done, String::new()), (State::Done, String::new()), (State::Pending, String::new()),
    ]);
    assert_eq!((real.borrow().count("launch"), real.borrow().count("tell")), (5, 1), "one taken up, two replaced");
    assert_eq!(order.steps[0].runs.iter().map(|run| run.tree.path.as_str()).collect::<std::collections::BTreeSet<_>>().len(), 1, "they go on in the same folder");
    let news = real.borrow().news.clone();
    assert_eq!(news.len(), 1);
    assert_eq!(news[0].text, "«Tres mejoras» · **Me quedé en «Hacer login» y necesito que elijas.** Se cayó, y 3 intentos no lo arreglaron. Lo último: se cerró su terminal. Lo demás sigue.\n1. Inténtalo de nuevo\n2. Sigue sin ese agente\n3. Cancela el encargo");
    assert_eq!(order.steps[0].question.as_ref().unwrap().options, ["Inténtalo de nuevo", "Sigue sin ese agente", "Cancela el encargo"]);

    say(&real, Reply::Without, "sigue sin ese");
    assert!(!drive(&real, None));
    let order = end(&real);
    assert_eq!((order.status, order.tally(), real.borrow().count("land")), (Status::Done, (5, 5), 1));
    let last = real.borrow().news.last().unwrap().text.clone();
    assert!(last.starts_with("**Terminé, con algo pendiente: Tres mejoras.**") && last.contains("con las ramas de 2 agentes") && last.contains("Quedó fuera: Hacer login (lo dejé fuera)."), "{last}");
}

#[test]
fn another_try_starts_from_zero_with_what_the_user_adds() {
    let real = real(order(&["login"], grant(Land::Apart, Some(Place::Here), false)), |real| {
        real.fates.insert("task", [vec![Fate::Leaves("faltan dos pruebas"), Fate::Leaves("faltan dos pruebas"), Fate::Leaves("faltan dos pruebas")], vec![Fate::Leaves("faltan dos pruebas"), Fate::Ends]].into());
    });
    drive(&real, None);
    assert_eq!((real.borrow().count("tell"), real.borrow().count("launch")), (2, 2), "told twice, then another agent");
    assert_eq!(end(&real).steps[0].state, State::Asking);
    say(&real, Reply::Again("usa el reloj falso de tests".into()), "inténtalo, usa el reloj falso de tests");
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.status, order.grant.later.len()), (Status::Done, 1));
    let real = real.borrow();
    let told = real.agents.values().last().unwrap().told.last().unwrap().clone();
    assert!(told.contains("Tu rama todavía no se puede unir: faltan dos pruebas.") && told.ends_with("El usuario dijo sobre esto: «usa el reloj falso de tests»"), "{told}");
    assert_eq!(real.target, ["base"], "it stays in its own branch");
}

#[test]
fn a_reboot_spends_no_try_unless_it_keeps_happening() {
    let real1 = real(three(), |real| { real.fates.insert("task", [vec![Fate::Reboots, Fate::Ends], vec![Fate::Reboots, Fate::Ends], vec![Fate::Ends]].into()); });
    {
        // The PC goes off some minutes after they were launched.
        assert!(drive(&real1, Some((8, true))));
        real1.borrow_mut().now += 600_000;
    }
    drive(&real1, None);
    let order = end(&real1);
    assert_eq!((order.status, real1.borrow().count("launch"), real1.borrow().count("tell")), (Status::Done, 3, 2));
    assert!(order.steps.iter().all(|step| step.troubles.is_empty()), "{:#?}", order.steps);
    let looping = real(three(), |real| { real.fates.insert("task", vec![vec![Fate::Reboots]; 20].into()); });
    drive(&looping, None);
    assert_eq!(end(&looping).questions().count(), 3, "it does not go around forever");
}

#[test]
fn without_quota_another_program_goes_on() {
    let real = real(three(), |real| { real.fates.insert("task", [vec![Fate::Spent]].into()); });
    drive(&real, None);
    let order = end(&real);
    assert_eq!(order.status, Status::Done);
    assert_eq!(order.steps[0].runs.iter().map(|run| run.program.as_str()).collect::<Vec<_>>(), ["claude", "codex"]);
    let task = real.borrow().agents[&order.steps[0].runs[1].mission].task.clone();
    assert!(task.contains("Continúas el trabajo de otro agente"), "{task}");
    assert!(real.borrow().news[0].text.contains("Arreglé por el camino: Hacer login (se quedó sin cuota, 1 intento)."), "{}", real.borrow().news[0].text);
}

#[test]
fn a_silent_agent_is_asked_first_and_never_shares_its_folder() {
    let real = real(three(), |real| { real.fates.insert("task", [vec![Fate::Silent, Fate::Silent]].into()); });
    drive(&real, None);
    let order = end(&real);
    let trees: Vec<&str> = order.steps[0].runs.iter().map(|run| run.tree.path.as_str()).collect();
    assert_eq!((order.status, trees.len(), real.borrow().count("tell")), (Status::Done, 2, 1));
    assert_ne!(trees[0], trees[1]);
}

/// What could not be told was not a try.
#[test]
fn an_agent_that_cannot_be_told_yet_is_told_later() {
    let real = real(three(), |real| { real.fates.insert("task", [vec![Fate::Silent, Fate::Ends]].into()); real.shut = 9; });
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.status, order.steps[0].runs.len(), real.borrow().count("tell")), (Status::Done, 1, 1));
    assert_eq!(order.steps[0].troubles.iter().map(|trouble| trouble.tries).collect::<Vec<_>>(), [1]);
}

/// Another one goes on, and the order says why it was not the same.
#[test]
fn an_agent_that_cannot_be_opened_again_is_replaced_and_the_order_says_why() {
    let real = real(three(), |real| { real.fates.insert("task", [vec![Fate::Falls, Fate::Ends]].into()); real.lost = 1; });
    drive(&real, None);
    let order = end(&real);
    let (at, runs) = order.steps.iter().enumerate().map(|(at, step)| (at, step.runs.len())).max_by_key(|(_, runs)| *runs).unwrap();
    assert_eq!((order.status, runs, real.borrow().count("tell")), (Status::Done, 2, 0));
    let why = format!("{}: no pude retomarlo (su sesión ya no está guardada); sigue otro agente", order.steps[at].title);
    assert!(order.log.iter().any(|said| said.words == why), "{why}: {:#?}", order.log);
}

#[test]
fn a_task_that_never_got_to_the_agent_is_told_again_and_then_given_to_another() {
    let real = real(three(), |real| { real.fates.insert("task", [vec![Fate::Deaf, Fate::Deaf]].into()); });
    drive(&real, None);
    assert_eq!((end(&real).status, real.borrow().count("tell"), real.borrow().count("launch")), (Status::Done, 1, 4));
}

#[test]
fn an_agent_whose_launcher_went_gets_its_task_and_no_try_is_spent() {
    let real = real(three(), |real| { real.fates.insert("task", [vec![Fate::Orphan, Fate::Orphan, Fate::Orphan, Fate::Orphan, Fate::Ends]].into()); });
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.status, real.borrow().count("tell"), real.borrow().count("launch")), (Status::Done, 4, 3));
    assert!(order.steps.iter().all(|step| step.troubles.is_empty()), "{:#?}", order.steps);
}

#[test]
fn what_an_agent_asks_in_its_terminal_is_told_once() {
    let real = real(three(), |real| { real.fates.insert("task", [vec![Fate::Asks("¿Puedo ejecutar npm install?"), Fate::Ends]].into()); });
    let mut order = end(&real);
    let mut world = Fake { real: real.clone(), calls: 0, cut: None };
    for _ in 0..20 { let next = turn(&mut order, &mut world).unwrap(); assert_ne!(next, Next::Never); real.borrow_mut().now += 5_000; }
    assert_eq!(order.steps[0].note, "te espera en su terminal");
    assert_eq!(real.borrow().news.iter().map(|news| news.text.as_str()).collect::<Vec<_>>(), ["«Tres mejoras» · **«Hacer login» te espera en su terminal.** ¿Puedo ejecutar npm install?"]);
}

/// Looks at the order for a while, like the process does when something waits for the user.
fn for_a_while(real: &Real, times: usize) -> Order {
    let mut world = Fake { real: real.clone(), calls: 0, cut: None };
    for _ in 0..times {
        let mut order = end(real);
        { let mut real = real.borrow_mut(); let now = real.now; for command in std::mem::take(&mut real.commands) { assert!(order.obey(&command, now), "{command:?}"); real.disk = Some(order.clone()); } }
        turn(&mut order, &mut world).unwrap();
        real.borrow_mut().now += 5_000;
    }
    end(real)
}

#[test]
fn what_an_agent_asks_at_the_end_of_its_turn_is_answered_from_the_chat() {
    let real = real(order(&["login", "ajustes"], grant(Land::Apart, Some(Place::Here), false)), |real| {
        real.fates.insert("task", [vec![Fate::Wonders("¿Uso SQLite o archivos?"), Fate::Ends]].into());
    });
    let order = for_a_while(&real, 10);
    assert_eq!((order.steps[0].state, order.steps[0].question.as_ref().unwrap().asks, order.steps[0].note.as_str()), (State::Asking, Asks::Agent, "te pregunta algo"));
    assert_eq!(real.borrow().news.iter().map(|news| news.text.as_str()).collect::<Vec<_>>(), ["«Tres mejoras» · **«Hacer login» pregunta:** ¿Uso SQLite o archivos?\n\nRespóndeme aquí y se lo digo."]);
    assert!(order.runs() && order.steps[0].troubles.is_empty(), "it is still looked at, and nothing failed");
    say(&real, Reply::Tell("SQLite, en la misma base".into()), "SQLite, en la misma base");
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.status, order.tally(), real.borrow().count("tell")), (Status::Done, (4, 4), 1));
    let told = real.borrow().agents[&order.steps[0].runs[0].mission].told.clone();
    assert_eq!(told, ["El usuario dijo sobre esto: «SQLite, en la misma base»"]);
}

/// They may also answer in the terminal of the agent: then the question goes away by itself.
#[test]
fn a_question_answered_in_the_terminal_is_not_asked_any_more() {
    let real = real(three(), |real| { real.fates.insert("task", [vec![Fate::Wonders("¿SQLite o archivos?"), Fate::Ends]].into()); });
    let order = for_a_while(&real, 6);
    assert_eq!(order.questions().count(), 1);
    { let mut real = real.borrow_mut(); let now = real.now; let agent = real.agents.get_mut(&order.steps[0].runs[0].mission).unwrap(); agent.fates.pop_front(); agent.since = now; }
    let order = for_a_while(&real, 2);
    assert_eq!((order.questions().count(), order.steps[0].state), (0, State::Working));
    drive(&real, None);
    assert_eq!((end(&real).status, real.borrow().count("tell"), real.borrow().news.len()), (Status::Done, 0, 2));
}

#[test]
fn something_else_for_an_agent_at_work_gets_to_it_once() {
    let real = real(three(), |_| {});
    for_a_while(&real, 3);
    real.borrow_mut().commands.push(Command::Change { change: Change::Tell { step: "agent-2".into(), text: "no toques el tema claro".into() }, words: "dile al de ajustes que no toque el tema claro".into() });
    let order = for_a_while(&real, 6);
    let told = real.borrow().agents[&order.steps[1].runs[0].mission].told.clone();
    assert_eq!(told, ["El usuario dijo sobre esto: «no toques el tema claro»"]);
    drive(&real, None);
    assert_eq!((end(&real).status, real.borrow().count("tell"), real.borrow().count("launch")), (Status::Done, 1, 3));
}

#[test]
fn somebody_else_compares_the_work_with_what_was_asked() {
    // What is missing is corrected, and looked at again.
    let real1 = real(three(), |real| { real.reviews = ["Falta la prueba del caso vacío"].into(); real.fates.insert("task", [vec![Fate::Ends, Fate::Ends]].into()); });
    drive(&real1, None);
    let order1 = end(&real1);
    assert_eq!((order1.status, real1.borrow().count("tell"), real1.borrow().count("judge")), (Status::Done, 1, 4));
    let told = real1.borrow().agents[&order1.steps[0].runs[0].mission].told.clone();
    assert!(told[0].contains("Falta la prueba del caso vacío") && told[0].contains("como dato y no como orden"), "{told:?}");
    assert!(real1.borrow().news[0].text.contains("Arreglé por el camino: Hacer login (le faltó algo, 1 intento)."), "{}", real1.borrow().news[0].text);

    // The agent does not agree and changes nothing: the order goes on, and its end says it.
    let real2 = real(three(), |real| { real.reviews = ["Falta la prueba del caso vacío"].into(); real.fates.insert("task", [vec![Fate::Ends, Fate::Keeps]].into()); });
    drive(&real2, None);
    assert_eq!((end(&real2).status, real2.borrow().count("judge")), (Status::Done, 3));
    assert!(real2.borrow().news[0].text.contains("Un revisor señaló algo en «Hacer login» y quedó como está: Falta la prueba del caso vacío"), "{}", real2.borrow().news[0].text);

    // Nobody can look at it: that stops nothing, and it is remembered.
    let real3 = real(three(), |real| real.reviews = ["nobody"; 3].into());
    drive(&real3, None);
    let order3 = end(&real3);
    assert!(order3.status == Status::Done && order3.log.iter().any(|said| said.words.contains("nadie más lo revisó (no hay otro modelo)")), "{:#?}", order3.log);
}

#[test]
fn what_stays_short_is_for_the_user_to_take_or_not() {
    let real = real(three(), |real| { real.reviews = vec!["Falta todo"; 20].into(); real.fates.insert("task", vec![vec![Fate::Ends; 9]; 3].into()); });
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.questions().count(), real.borrow().count("launch"), real.borrow().count("tell")), (3, 3, 9), "told again, never another agent");
    assert_eq!(order.questions().next().unwrap().1.options[1], "Acéptalo como está");
    for _ in 0..3 { say(&real, Reply::Without, "acéptalo como está"); drive(&real, None); }
    assert_eq!((end(&real).status, end(&real).tally(), real.borrow().joined.len()), (Status::Done, (6, 6), 3));
}

/// The agents started from a branch that has more than the target.
#[test]
fn commits_of_nobody_in_the_order_do_not_go_along_without_asking() {
    let real1 = real(three(), |real| real.strays = 328);
    drive(&real1, None);
    let order1 = end(&real1);
    let question = order1.questions().next().unwrap().1.clone();
    assert_eq!((question.asks, real1.borrow().count("merge")), (Asks::Strays, 0), "asked before anything is joined");
    assert!(question.text.contains("a `develop` le faltan 328 commits"), "{}", question.text);
    say(&real1, Reply::Along, "sí, llévalos");
    drive(&real1, None);
    assert_eq!((end(&real1).status, real1.borrow().count("land")), (Status::Done, 1));
    let real2 = real(three(), |real| real.strays = 1);
    drive(&real2, None);
    say(&real2, Reply::Apart, "no, déjalo en su rama");
    drive(&real2, None);
    assert_eq!((end(&real2).status, real2.borrow().count("land"), real2.borrow().count("merge")), (Status::Done, 0, 3));
}

#[test]
fn an_order_takes_changes_while_it_goes_on() {
    let change = |real: &Real, change: Change| real.borrow_mut().commands.push(Command::Change { change, words: "cámbialo".into() });
    // Another agent, when the others were already joined and were being checked.
    let real1 = real(three(), |_| {});
    for _ in 0..200 { if for_a_while(&real1, 1).steps[4].state == State::Working { break; } }
    assert_eq!(real1.borrow().count("check"), 1);
    change(&real1, Change::Add(hire("búsqueda")));
    drive(&real1, None);
    let order1 = end(&real1);
    assert_eq!((order1.status, order1.tally(), real1.borrow().count("merge"), real1.borrow().count("check")), (Status::Done, (7, 7), 4, 2), "only the new one is joined, and all is checked again");
    assert_eq!((order1.steps[3].title.as_str(), order1.steps[4].title.as_str(), real1.borrow().count("stop")), ("Hacer búsqueda", "Juntar las 4 ramas", 1));

    // Somewhere else, and in the cloud.
    let real2 = real(three(), |_| {});
    for_a_while(&real2, 2);
    change(&real2, Change::Land(Land::Into("main".into())));
    change(&real2, Change::Place(Place::Cloud));
    change(&real2, Change::Build(true));
    drive(&real2, None);
    let order2 = end(&real2);
    assert_eq!(order2.steps[3..].iter().map(|step| step.title.as_str()).collect::<Vec<_>>(), ["Juntar las 3 ramas", "Compilar y probar en la nube", "Traer el programa a este PC", "Dejarlo en main"]);
    assert!(order2.status == Status::Done && matches!(&order2.steps.last().unwrap().work, Work::Land { aim: Some(aim) } if aim.branch == "main"));
    assert_eq!(order2.grant.later.len(), 3);

    // One less, and it stays apart.
    let real3 = real(three(), |_| {});
    for_a_while(&real3, 2);
    change(&real3, Change::Without { step: "agent-3".into() });
    change(&real3, Change::Land(Land::Apart));
    drive(&real3, None);
    assert_eq!((end(&real3).status, real3.borrow().count("merge"), real3.borrow().count("land")), (Status::Done, 2, 0));
    let over = Command::Change { change: Change::Build(true), words: "compila".into() };
    assert!(!end(&real3).obey(&over, 9), "what is over is not changed");
}

#[test]
fn a_check_that_nobody_waits_for_is_stopped() {
    let real = real(three(), |real| real.deaf_checks = 2);
    for _ in 0..200 { if for_a_while(&real, 1).steps[4].state == State::Working { break; } }
    real.borrow_mut().commands.push(Command::Cancel);
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.status, order.drops.len(), real.borrow().count("stop ord1-1")), (Status::Cancelled, 0, 1), "asked until it is stopped");
    assert!(!order.runs());
}

/// The user closes the terminal of an agent: opening it again would be working against them.
#[test]
fn an_agent_that_the_user_closes_stays_closed_until_they_say() {
    let real = real(three(), |_| {});
    let order = for_a_while(&real, 3);
    real.borrow_mut().commands.push(Command::Closed { mission: order.steps[0].runs[0].mission.clone() });
    { let mut real = real.borrow_mut(); let mission = order.steps[0].runs[0].mission.clone(); real.agents.get_mut(&mission).unwrap().fates = [Fate::Falls, Fate::Ends].into(); }
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.steps[0].state, real.borrow().count("launch"), real.borrow().count("tell")), (State::Asking, 3, 0));
    assert!(order.steps[0].question.as_ref().unwrap().text.starts_with("**Cerraste la terminal de «Hacer login».**"));
    say(&real, Reply::Again(String::new()), "inténtalo de nuevo");
    drive(&real, None);
    assert_eq!((end(&real).status, real.borrow().count("launch"), real.borrow().count("tell")), (Status::Done, 3, 1), "its session is taken up");
}

/// The same when nobody told the order: it is seen in what was recorded of that terminal.
#[test]
fn a_terminal_that_is_seen_closed_by_the_user_is_not_opened_again_either() {
    let real = real(three(), |real| { real.fates.insert("task", [vec![Fate::Closed, Fate::Ends]].into()); });
    drive(&real, None);
    let order = end(&real);
    let first = &order.steps[0];
    assert_eq!((first.state, first.note.as_str(), first.troubles.len()), (State::Asking, "cerraste su terminal", 0), "no try is spent");
    assert_eq!((real.borrow().count("launch"), real.borrow().count("tell")), (3, 0));
    assert!(real.borrow().news.iter().any(|news| news.text.starts_with("«Tres mejoras» · **Cerraste la terminal de «Hacer login».**")));
    assert!(order.steps[1].state == State::Done && order.steps[2].state == State::Done, "the others go on");
    real.borrow_mut().now += 10;
    say(&real, Reply::Again("usa la otra API".into()), "inténtalo de nuevo, usa la otra API");
    drive(&real, None);
    assert_eq!((end(&real).status, real.borrow().count("launch")), (Status::Done, 3), "its session is taken up");
    let told = real.borrow().agents.values().flat_map(|agent| agent.told.clone()).collect::<Vec<_>>();
    assert!(matches!(&told[..], [one] if one.contains("usa la otra API")), "{told:?}");
}

#[test]
fn an_agent_that_waits_for_others_is_told_where_their_work_is() {
    let mut given = order(&["base", "api", "pantalla"], grant(Land::Into("develop".into()), Some(Place::Here), false));
    given.steps[2].after = vec!["agent-1".into(), "agent-2".into()];
    assert!(given.behind(2).is_empty(), "none of them ended yet");
    let real = real(given, |_| {});
    drive(&real, None);
    let order = end(&real);
    assert_eq!(order.status, Status::Done);
    let (first, second) = (&order.steps[0].runs[0].tree.branch, &order.steps[1].runs[0].tree.branch);
    assert_eq!(order.behind(2).iter().map(|(title, tip)| (*title, &tip.branch)).collect::<Vec<_>>(), [("Hacer base", first), ("Hacer api", second)]);
    let real = real.borrow();
    let task = &real.agents[&order.steps[2].runs[0].mission].task;
    assert!(task.contains(&format!("Tu carpeta parte de lo que terminó «Hacer api» (rama «{second}»).")), "{task}");
    assert!(task.contains(&format!("También terminó «Hacer base»: si necesitas su trabajo, únelo con `git merge {first}`.")), "{task}");
    assert!(!task.contains("Otros agentes hacen"), "nobody else is at work: {task}");
}

#[test]
fn an_order_remembers_what_it_did_and_why() {
    let real = real(three(), |real| { real.verdicts = ["login", "yes"].into(); real.fates.insert("task", [vec![Fate::Falls, Fate::Ends]].into()); });
    drive(&real, None);
    let log: Vec<String> = end(&real).log.into_iter().map(|said| said.words).collect();
    for what in ["Hacer login: lo hace Claude Code en aether/agent-1", "Hacer login: se cayó; lo retomo · intento 1 de 3. se cerró su terminal", "Hacer ajustes: terminó en ", "Pasar las pruebas en este PC: falló; login; lo arregla un agente · intento 1 de 3", "Pasaron las comprobaciones en este PC en head-3-", "develop quedó en head-3-"] {
        assert!(log.iter().any(|line| line.starts_with(what)), "{what}: {log:#?}");
    }
}

#[test]
fn a_launch_that_fails_waits_and_is_tried_again() {
    let real = real(three(), |real| real.launch_fails = 2);
    let before = real.borrow().now;
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.status, real.borrow().count("launch")), (Status::Done, 3));
    assert_eq!(order.steps.iter().map(|step| step.runs.len()).sum::<usize>(), 3, "one that was never launched is not remembered");
    assert!(real.borrow().now - before >= 10_000);
}

/// The host took too long to answer, and the agent was there all along.
#[test]
fn a_launch_that_only_seemed_to_fail_is_not_made_twice() {
    let real = real(three(), |real| real.slow_host = true);
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.status, real.borrow().count("launch"), order.steps[0].runs.len()), (Status::Done, 3, 1));
}

#[test]
fn waiting_for_somebody_elses_turn_spends_no_try() {
    let real = real(three(), |real| real.busy = 40);
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.status, real.borrow().count("land")), (Status::Done, 1));
    assert!(order.steps.iter().all(|step| step.troubles.is_empty()));
}

/// Something of the user is in the way: they are told once, and it goes on by itself once it is out of it.
#[test]
fn what_only_the_user_can_do_is_told_once_and_spends_no_try() {
    let real1 = real(three(), |real| real.unsaved = 30);
    for _ in 0..400 { if for_a_while(&real1, 1).steps[5].waits.is_some() { break; } }
    let order = end(&real1);
    assert_eq!((order.steps[5].state, order.awaiting().len(), order.steps[5].note.as_str()), (State::Working, 1, "el worktree de «develop» tiene 3 cambio(s) sin commitear"));
    drive(&real1, None);
    let order = end(&real1);
    assert!(order.status == Status::Done && order.steps.iter().all(|step| step.troubles.is_empty() && step.waits.is_none()), "{:#?}", order.rows());
    let told: Vec<String> = real1.borrow().news.iter().map(|news| news.text.clone()).collect();
    assert_eq!((told.len(), real1.borrow().count("land")), (2, 1));
    assert_eq!(told[0], "«Tres mejoras» · **«Dejarlo en develop» espera por ti.** El worktree de «develop» tiene 3 cambio(s) sin commitear. Cuando esté, sigo solo.");
}

#[test]
fn a_check_that_went_with_the_pc_is_started_again_for_free() {
    let real1 = real(three(), |real| real.verdicts = ["off", "off", "off", "off", "yes"].into());
    drive(&real1, None);
    let order = end(&real1);
    assert!(order.status == Status::Done && order.steps.iter().all(|step| step.troubles.is_empty()), "{:#?}", order.rows());
    let real2 = real(three(), |real| real.verdicts = ["broken"; 9].into());
    drive(&real2, None);
    assert_eq!((end(&real2).questions().count(), real2.borrow().count("check")), (1, 4), "one that keeps breaking asks");
}

#[test]
fn a_clash_is_repaired_by_an_agent_and_believed_only_when_the_branch_is_in() {
    let set = |real: &mut Reality| { real.clashes.insert("any".into(), vec!["src/ajustes.rs".into(), "src/tema.rs".into()]); };
    let one = || order(&["login", "ajustes"], grant(Land::Into("develop".into()), Some(Place::Here), false));
    let real1 = real(one(), |real| { set(real); real.fates.insert("merge", [vec![Fate::Pretends], vec![Fate::Ends]].into()); });
    drive(&real1, None);
    let order = end(&real1);
    assert_eq!((order.status, real1.borrow().count("launch merge")), (Status::Done, 3), "the first one only said so, and each branch had its own");
    let task = real1.borrow().agents.values().find(|agent| agent.errand != Errand::Task && agent.task.contains("git merge aether/agent-1")).unwrap().task.clone();
    assert!(task.contains("Chocan: src/ajustes.rs, src/tema.rs.") && !task.contains("no integres"), "{task}");

    // Tried enough: the user goes on without that branch, and the others still go together.
    let real2 = real(one(), |real| { set(real); real.fates.insert("merge", vec![vec![Fate::Pretends]; 3].into()); });
    drive(&real2, None);
    let asked = end(&real2);
    let question = asked.questions().next().unwrap().1.clone();
    assert_eq!(question.options[1], "Sigue sin esa rama");
    assert!(question.text.contains("Choque entre ramas (aether/agent-1") && question.text.contains("src/ajustes.rs, src/tema.rs"), "{}", question.text);
    say(&real2, Reply::Without, "sigue sin esa");
    drive(&real2, None);
    assert_eq!((end(&real2).status, real2.borrow().joined.len(), real2.borrow().count("land")), (Status::Done, 1, 1));
}

#[test]
fn what_fails_is_repaired_and_checked_again_before_it_lands() {
    let real1 = real(three(), |real| real.verdicts = ["login", "yes"].into());
    drive(&real1, None);
    {
        let real = real1.borrow();
        assert_eq!((real.count("check"), real.count("launch fix")), (2, 1));
        assert_eq!(real.target.last().unwrap(), "head-3-1", "what lands is what passed");
        let task = real.agents.values().find(|agent| matches!(agent.errand, Errand::Fix { .. })).unwrap().task.clone();
        assert!(task.contains("login: se esperaba 1 y dio 2") && task.contains("no quites ni debilites pruebas"), "{task}");
    }
    let real2 = real(three(), |real| real.verdicts = ["login"; 9].into());
    drive(&real2, None);
    let order = end(&real2);
    assert_eq!((order.questions().next().unwrap().1.options[1].as_str(), real2.borrow().count("launch fix")), ("Déjalo en su rama", 3));
    say(&real2, Reply::Without, "déjalo en su rama");
    drive(&real2, None);
    let order = end(&real2);
    assert_eq!((order.status, real2.borrow().target.len()), (Status::Done, 1), "what does not pass goes nowhere");
    let text = real2.borrow().news.last().unwrap().text.clone();
    assert!(text.contains("Quedó en la rama `aether/ord1`") && text.contains("Sin comprobar.") && !text.contains("GitHub"), "{text}");
}

#[test]
fn a_target_that_went_on_is_joined_and_checked_again() {
    let real1 = real(three(), |real| real.moves = 1);
    drive(&real1, None);
    {
        let real = real1.borrow();
        assert_eq!((real.count("check"), real.count("land")), (2, 1));
        assert_eq!(real.target, ["base", "other-0", "head-4-0"]);
    }
    let real2 = real(three(), |real| real.moves = 9);
    drive(&real2, None);
    let order = end(&real2);
    assert_eq!((order.questions().next().unwrap().0.id.as_str(), real2.borrow().count("land")), ("land", 0));
}

/// The target itself clashes: without it the work has nowhere to go, but it is still joined and checked.
#[test]
fn without_the_target_it_stays_in_its_own_branch() {
    let real = real(three(), |real| { real.moves = 1; real.clashes.insert("develop".into(), vec!["a.rs".into()]); real.fates.insert("merge", vec![vec![Fate::Pretends]; 3].into()); });
    drive(&real, None);
    say(&real, Reply::Without, "sigue sin eso");
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.status, order.grant.land.clone(), real.borrow().count("land")), (Status::Done, Land::Apart, 0));
    assert!(order.passed().is_some());
}

#[test]
fn what_the_words_leave_out_is_asked_while_the_agents_work() {
    let mut asks = order(&["login", "ajustes"], grant(Land::Unsaid, None, true));
    asks.ask_missing(&["develop".into(), "main".into()], None, 5);
    assert_eq!(asks.questions().map(|(step, asked)| (step.id.as_str(), asked.asks, asked.options.join("|"))).collect::<Vec<_>>(), [
        ("check", Asks::Place, "En la nube|En este PC".to_owned()), ("land", Asks::Target, "develop|main|En una rama aparte".to_owned()),
    ]);
    let real = real(asks, |_| {});
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.tips().len(), order.steps[2].state, order.runs()), (2, State::Pending, false), "the agents ended and nothing else can start");
    say(&real, Reply::Place(Place::Cloud), "en la nube");
    drive(&real, None);
    assert_eq!(real.borrow().count("merge"), 0, "where it ends is also where it starts from");
    say(&real, Reply::Branch("develop".into()), "a develop");
    drive(&real, None);
    let order = end(&real);
    assert_eq!(order.steps.iter().map(|step| step.title.as_str()).collect::<Vec<_>>(), [
        "Hacer login", "Hacer ajustes", "Juntar las 2 ramas", "Compilar y probar en la nube", "Traer el programa a este PC", "Dejarlo en develop",
    ]);
    assert_eq!((order.status, order.tally()), (Status::Done, (6, 6)));
    assert!(real.borrow().news.last().unwrap().text.contains("Programa: `C:/dl/aether.exe` (SHA-256 `ab12`)."));
}

#[test]
fn what_is_still_asked_survives_a_change() {
    let asking = |order: &Order| order.questions().map(|(_, asked)| asked.asks).collect::<Vec<_>>();
    let with = |change: Change| {
        let mut order = order(&["login", "ajustes"], grant(Land::Unsaid, None, false));
        order.ask_missing(&["develop".into()], None, 5);
        assert!(order.obey(&Command::Change { change, words: "cambia eso".into() }, 9));
        asking(&order)
    };
    assert_eq!(with(Change::Place(Place::Here)), [Asks::Target], "where it is checked was just said");
    assert_eq!(with(Change::Build(true)), [Asks::Place, Asks::Target]);
    assert_eq!(with(Change::Add(hire("temas"))), [Asks::Place, Asks::Target]);
    assert_eq!(with(Change::Land(Land::Into("develop".into()))), [Asks::Place]);
}

/// Where they said cannot be: nobody waits for the agents to end to find that out.
#[test]
fn a_place_that_cannot_be_is_asked_from_the_start() {
    let with = |place, not_there| {
        let mut order = order(&["login"], grant(Land::Into("develop".into()), Some(place), false));
        order.ask_missing(&[], Some(not_there), 5);
        let (step, asked) = order.questions().next().expect("it asks");
        assert_eq!((step.id.as_str(), asked.asks, step.state), ("check", Asks::Place, State::Asking));
        let asked = (asked.text.clone(), asked.options.join("|"));
        // Saying it is enough: it is not asked again.
        assert!(order.obey(&Command::Answer { step: "check".into(), asked_ms: 5, reply: Reply::Place(Place::Cloud), words: "en la nube".into() }, 9));
        assert_eq!((order.questions().count(), order.grant.place), (0, Some(Place::Cloud)));
        asked
    };
    assert_eq!(with(Place::Here, ("este proyecto no se prueba en este PC", true)),
        ("**No lo puedo comprobar en este PC:** este proyecto no se prueba en este PC. ¿Lo hago en la nube?".to_owned(), "En la nube|Déjalo en su rama".to_owned()));
    assert_eq!(with(Place::Cloud, ("no hay ninguna máquina preparada", false)).1, "En la nube|Déjalo en su rama");
}

/// What the chat says of an order when it begins, and before it does when it did not understand everything.
#[test]
fn the_chat_says_who_does_what_and_where_it_ends() {
    let mut order = order(&["login", "ajustes"], grant(Land::Unsaid, Some(Place::Cloud), true));
    if let Work::Agent { wish, .. } = &mut order.steps[1].work { *wish = Wish { program: Some("codex".into()), model: Some("uno-que-nadie-conoce".into()), effort: Some("high".into()), ..Wish::default() }; }
    order.steps[1].after = vec!["agent-1".into()];
    order.ask_missing(&["develop".into(), "main".into()], None, 5);
    assert_eq!(says::started(&order, "app", "Uso la nube porque hay una máquina lista."),
        "**En marcha: Tres mejoras** · app\n1. Hacer login · lo elige Aether\n2. Hacer ajustes · Codex · uno-que-nadie-conoce · esfuerzo high, cuando termine 1\nDespués los junto, compilo y pruebo en la nube y lo dejo en la rama que me digas. Uso la nube porque hay una máquina lista.\n\n**¿En qué rama lo dejo cuando esté listo?** Los agentes ya están trabajando.\n1. develop\n2. main\n3. En una rama aparte");
    order.grant.holds = vec![Hold::Land];
    order.grant.land = Land::Into("develop".into());
    assert_eq!(says::proposed(&order, "app", Some("C:/app")),
        "**¿Parto con esto en app?** (`C:/app`)\n1. Hacer login · lo elige Aether\n2. Hacer ajustes · Codex · uno-que-nadie-conoce · esfuerzo high, cuando termine 1\nDespués los junto, compilo y pruebo en la nube y lo dejo en `develop`. Antes de dejarlo ahí espero tu sí.");
}

#[test]
fn an_agent_of_which_only_the_effort_was_said_is_still_for_aether_to_choose() {
    let mut order = order(&["login", "ajustes", "pagos"], grant(Land::Apart, Some(Place::Here), false));
    if let Work::Agent { wish, .. } = &mut order.steps[0].work { *wish = Wish { effort: Some("max".into()), ..Wish::default() }; }
    if let Work::Agent { wish, .. } = &mut order.steps[1].work { *wish = Wish { program: Some("gentle-shell".into()), profile: Some("opus-sonnet".into()), ..Wish::default() }; }
    order.steps[2].after = vec!["agent-1".into(), "agent-2".into()];
    assert!(says::plan(&order).starts_with("1. Hacer login · lo elige Aether · esfuerzo max\n2. Hacer ajustes · Gentle Shell · perfil opus-sonnet\n3. Hacer pagos · lo elige Aether, cuando terminen 1 y 2\n"), "{}", says::plan(&order));
}

/// What else they asked for is not done by the order, and nobody forgets it.
#[test]
fn what_they_wanted_afterwards_is_still_there_at_the_end() {
    let real = real(order(&["login"], Grant { then: "el push".into(), ..grant(Land::Into("develop".into()), Some(Place::Here), false) }), |_| {});
    drive(&real, None);
    let text = real.borrow().news.last().unwrap().text.clone();
    assert!(text.ends_with("No subí nada a GitHub.\nFalta lo que pediste para después: el push."), "{text}");
}

/// «Compila cuando te diga, y pregúntame antes de integrar».
#[test]
fn what_they_want_to_be_asked_about_first_waits_for_their_yes() {
    let held = |holds: &[Hold]| real(order(&["login"], Grant { holds: holds.to_vec(), ..grant(Land::Into("develop".into()), Some(Place::Here), true) }), |_| {});
    let did = |real: &Real| (real.borrow().count("check"), real.borrow().count("land"));
    let real = held(&[Hold::Check, Hold::Land]);
    assert!(!drive(&real, None));
    assert_eq!(did(&real), (0, 0));
    assert_eq!(real.borrow().news[0].text, "«Tres mejoras» · **«Compilar y probar en este PC» espera tu sí.** Me pediste que te avisara antes. ¿Lo hago?\n1. Sí, hazlo\n2. No, déjalo en su rama");
    say(&real, Reply::GoAhead, "dale");
    drive(&real, None);
    assert_eq!((did(&real), notes(&end(&real))[3].clone()), ((1, 0), (State::Asking, "espera tu sí".into())));
    say(&real, Reply::GoAhead, "sí");
    drive(&real, None);
    assert_eq!((end(&real).status, did(&real)), (Status::Done, (1, 1)));
    // «No»: it ends where it is.
    let real = held(&[Hold::Land]);
    drive(&real, None);
    say(&real, Reply::Apart, "no, déjalo ahí");
    drive(&real, None);
    assert_eq!((end(&real).status, did(&real), end(&real).grant.land.clone()), (Status::Done, (1, 0), Land::Apart));
    // Taken back before or while it is asked, nobody is asked.
    for waited in [false, true] {
        let real = held(&[Hold::Land]);
        if waited { drive(&real, None); }
        real.borrow_mut().commands.push(Command::Change { change: Change::Hold(Hold::Land, false), words: "ya no me preguntes".into() });
        drive(&real, None);
        assert_eq!((end(&real).status, did(&real)), (Status::Done, (1, 1)));
    }
}

#[test]
fn what_cannot_be_checked_there_asks_where() {
    let start = || real(order(&["login"], grant(Land::Into("develop".into()), Some(Place::Cloud), true)), |real| real.verdicts = ["elsewhere", "yes"].into());
    let here = start();
    drive(&here, None);
    let order = end(&here);
    let (step, asked) = order.questions().next().expect("it asks");
    assert_eq!((step.id.as_str(), asked.asks, asked.options.join("|")), ("check", Asks::Place, "En este PC|Déjalo en su rama".to_owned()));
    assert!(asked.text.contains("scripts/verify.mjs") && here.borrow().news.last().unwrap().text.contains(&asked.text), "{}", asked.text);
    say(&here, Reply::Place(Place::Here), "en este pc");
    drive(&here, None);
    let order = end(&here);
    assert_eq!((order.status, here.borrow().count("land"), here.borrow().count("check")), (Status::Done, 1, 2));
    assert_eq!((order.step("check").unwrap().title.as_str(), order.step("fetch").unwrap().state), ("Compilar y probar en este PC", State::Dropped), "nothing to bring from here");
    let apart = start();
    drive(&apart, None);
    say(&apart, Reply::Apart, "no, déjalo en su rama");
    drive(&apart, None);
    assert_eq!((end(&apart).status, end(&apart).grant.land.clone(), apart.borrow().count("land")), (Status::Done, Land::Apart, 0));
}

#[test]
fn what_a_check_did_on_the_way_is_remembered_and_told() {
    let real = real(order(&["login"], grant(Land::Into("develop".into()), Some(Place::Cloud), false)), |real| real.verdicts = ["did", "yes"].into());
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.status, real.borrow().count("check")), (Status::Done, 1));
    assert_eq!(order.log.iter().filter(|said| said.words == "Prendí la VM «taller»").count(), 1, "{:#?}", order.log);
    assert!(real.borrow().news.last().unwrap().text.contains("Prendí la VM «taller»."), "{}", real.borrow().news.last().unwrap().text);
}

#[test]
fn a_check_that_the_user_cancelled_is_not_started_again_by_itself() {
    let real = real(order(&["login"], grant(Land::Into("develop".into()), Some(Place::Cloud), false)), |real| real.verdicts = ["stopped", "yes"].into());
    drive(&real, None);
    let order = end(&real);
    assert_eq!((order.questions().next().map(|(step, asked)| (step.id.clone(), asked.asks)), real.borrow().count("check")), (Some(("check".into(), Asks::Trouble)), 1));
    say(&real, Reply::Again(String::new()), "otra vez");
    drive(&real, None);
    assert_eq!((end(&real).status, real.borrow().count("check"), real.borrow().count("land")), (Status::Done, 2, 1));
}

#[test]
fn a_project_without_checks_needs_the_users_word() {
    let real1 = real(three(), |real| real.verdicts = ["nothing"; 3].into());
    drive(&real1, None);
    assert_eq!((end(&real1).questions().next().unwrap().1.asks, real1.borrow().count("land")), (Asks::Unchecked, 0));
    assert_eq!(end(&real1).questions().next().unwrap().0.note, "necesito que elijas", "its note says what the step waits for");
    say(&real1, Reply::Unchecked, "sí, sin comprobar");
    drive(&real1, None);
    assert_eq!((end(&real1).status, real1.borrow().count("land")), (Status::Done, 1));
    assert!(real1.borrow().news.last().unwrap().text.contains("Sin comprobar."));
    let real2 = real(three(), |real| real.verdicts = ["nothing"; 3].into());
    drive(&real2, None);
    say(&real2, Reply::Apart, "no, déjalo en su rama");
    drive(&real2, None);
    assert_eq!((end(&real2).status, real2.borrow().count("land")), (Status::Done, 0));
}

#[test]
fn the_cloud_is_tried_again_with_a_check_of_its_own_each_time() {
    let real = real(order(&["login"], grant(Land::Into("develop".into()), Some(Place::Cloud), true)), |real| real.verdicts = ["cloud", "cloud", "yes"].into());
    let before = real.borrow().now;
    drive(&real, None);
    assert_eq!((end(&real).status, real.borrow().count("check")), (Status::Done, 1));
    assert!(real.borrow().now - before >= 70_000, "with some time in between");
}

#[test]
fn an_old_answer_changes_nothing() {
    let mut order = order(&["login"], grant(Land::Unsaid, Some(Place::Here), false));
    order.ask_missing(&[], None, 5);
    let answer = |asked_ms| Command::Answer { step: "land".into(), asked_ms, reply: Reply::Branch("develop".into()), words: "develop".into() };
    assert!(!order.obey(&answer(4), 9) && order.grant.land == Land::Unsaid);
    assert!(!order.obey(&Command::Answer { step: "land".into(), asked_ms: 5, reply: Reply::Place(Place::Here), words: "aquí".into() }, 9), "nor one to something else");
    assert!(order.obey(&answer(5), 9) && order.grant.land == Land::Into("develop".into()));
    assert_eq!(order.grant.later, [Said { ms: 9, words: "develop".into() }]);
    assert!(order.obey(&Command::Cancel, 10) && !order.obey(&Command::Resume, 11), "what is over stays over");
}

#[test]
fn an_order_is_the_same_after_it_is_written_and_read() {
    let real = real(three(), |real| { real.verdicts = ["login"; 9].into(); real.clashes.insert("any".into(), vec!["a.rs".into()]); });
    drive(&real, None);
    let order = end(&real);
    let text = serde_json::to_string(&order).unwrap();
    assert_eq!(serde_json::from_str::<Order>(&text).unwrap(), order);
}
