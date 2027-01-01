//! What the user typed goes on with the jobs it started until they say otherwise, and with nothing else: the chat of the
//! product, from their message to the turn that the end of a job opens (`waits.rs`, `request_policy.rs`).
use super::operations::{merge, operation};
use super::*;
use crate::aether::questionnaire::BETWEEN;
use dispatch::worktree_tests::{temp_repo, TempRepo};

const DONE: &str = r#"{"say":"De acuerdo."}"#;
const MERGE: &str = "Fusiona topic en main y cuando termine ejecuta la comprobación";
const LOOK: &str = "Ejecuta las dos consultas de diagnóstico";
const CLOSED: &str = "Esa petición ya se cerró";

/// The scripted model. Each time it answers it has started a job, and what that one would come back with stays here. It may
/// also think until the user cuts it.
struct Starts { seq: Arc<Seq>, engine: OnceLock<Weak<Aether>>, jobs: Mutex<Vec<waits::Origin>>, thinks: AtomicBool }
impl Provider for Starts {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "seq".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        if let Some(aether) = self.engine.get().and_then(Weak::upgrade) { self.jobs.lock().unwrap().push(aether.origin()); }
        for _ in 0..2_000 {
            if !self.thinks.load(Ordering::SeqCst) || stop.load(Ordering::SeqCst) { break; }
            std::thread::sleep(Duration::from_millis(5));
        }
        if stop.load(Ordering::SeqCst) { return Err(AssistantError::new("cancelled", "detenido")); }
        self.seq.run(prompt, stop, limits)
    }
}

/// The chat of the product over a repository whose branch `topic` is one commit ahead of main.
struct Chat { r: Rig, model: Arc<Starts>, repo: TempRepo, console: console_queue::Receiver }

impl Chat {
    fn new() -> Self {
        let seq = Arc::new(Seq { replies: Mutex::default(), prompts: Mutex::default() });
        let model = Arc::new(Starts { seq: seq.clone(), engine: OnceLock::new(), jobs: Mutex::default(), thinks: AtomicBool::new(false) });
        let mut r = rig_with(model.clone(), seq, AutonomySettings { enabled: true, edits: true, auto_kill: true, ..none() });
        Arc::get_mut(&mut r.aether).unwrap().host_access = HostAccess::Interactive;
        model.engine.set(Arc::downgrade(&r.aether)).unwrap();
        r.aether.bind_conversation("orders");
        let repo = temp_repo();
        topic(&repo);
        save_root(&r, &repo.root);
        let console = r.aether.console_events();
        Self { r, model, repo, console }
    }

    fn answers(&self, replies: &[&str]) { *self.r.seq.replies.lock().unwrap() = replies.iter().map(|reply| (*reply).to_owned()).collect(); }

    /// What the last job the model started comes back with.
    fn job(&self) -> waits::Origin { self.model.jobs.lock().unwrap().last().cloned().unwrap() }

    /// The user types `text`, and the model leaves a job at work.
    fn says(&self, text: &str) -> waits::Origin {
        self.answers(&[DONE]);
        self.r.aether.say(text).unwrap();
        self.job()
    }

    /// The same, and they cut it while it thinks.
    fn cuts(&self, text: &str) -> waits::Origin {
        let before = self.model.jobs.lock().unwrap().len();
        self.model.thinks.store(true, Ordering::SeqCst);
        std::thread::scope(|scope| {
            let aether = &self.r.aether;
            let turn = scope.spawn(move || aether.say(text).map(|out| out.reply));
            assert!(wait_for(|| self.model.jobs.lock().unwrap().len() > before), "the model was never asked");
            assert_eq!(aether.cancel_turn(), "turn");
            let _ = turn.join().unwrap();
        });
        self.model.thinks.store(false, Ordering::SeqCst);
        self.job()
    }

    fn ends(&self, job: &waits::Origin) {
        Aether::follow(&Arc::downgrade(&self.r.aether), job, "p1 · diagnóstico: terminó bien.", "42 correctas");
    }

    /// The turn that some news open, where the model makes `calls`. What it read first.
    fn wakes(&self, calls: &[&str]) -> String {
        let from = self.r.prompts().len();
        let mut replies = calls.to_vec();
        replies.push(DONE);
        self.answers(&replies);
        assert!(self.r.aether.wake_due());
        self.r.aether.wake().unwrap();
        self.r.prompts()[from].clone()
    }

    fn commands(&self) -> usize {
        self.r.memory.audit_list(100).iter().filter(|row| row.action_kind == "aether_operation" && row.execution_status == "auto_ok" && !row.approved_by_user).count()
    }

    /// `job` ends, and the model goes on with a command: what it read, and whether that ran. It never asks.
    fn goes_on(&self, job: &waits::Origin) -> (String, bool) {
        let before = self.commands();
        self.ends(job);
        let read = self.wakes(&[&operation(&self.repo.repo, "echo next-step")]);
        assert!(self.r.aether.question_expires().is_none() && !self.r.aether.requested_action());
        (read, self.commands() > before)
    }

    fn cards(&self) -> usize { cards(&self.console) }
}

/// The cards the chat showed since the last look. What a chat with a console shows goes only there.
fn cards(console: &console_queue::Receiver) -> usize {
    console.try_iter().filter(|shown| matches!(shown, ConsoleMessage::Event(told) if matches!(told.event, AetherEvent::Confirm { .. }))).count()
}

/// One commit that main does not have. Its id.
fn topic(repo: &TempRepo) -> String {
    fixture_git(&repo.repo, &["switch", "-c", "topic"]);
    fixture_git(&repo.repo, &["commit", "--allow-empty", "-m", "to integrate"]);
    fixture_git(&repo.repo, &["switch", "main"]);
    fixture_git(&repo.repo, &["rev-parse", "topic"])
}

/// How a turn that opened by itself reads what they had asked for. The conversation before it names the other orders too.
fn asked(order: &str) -> String { format!("- Lo que había pedido{BETWEEN}{order}\n") }

/// A real job, from the message to its last step: no card, and a question in between changes nothing.
#[test]
fn the_step_that_waits_for_a_merge_runs_when_it_ends_past_a_question() {
    let repo = temp_repo();
    let incoming = topic(&repo);
    let mut r = merge::chat_with_project_merge(&repo);
    Arc::get_mut(&mut r.aether).unwrap().host_access = HostAccess::Interactive;
    // Not `attach`: its look-out takes the turn of a bound chat now and then.
    let _ = r.aether.me.set(Arc::downgrade(&r.aether));
    let console = r.aether.console_events();
    r.seq.replies.lock().unwrap().push_back(DONE.to_owned());
    r.aether.say(MERGE).unwrap();
    r.aether.say("¿Qué falta?").unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(30);
    while !r.aether.wake_due() {
        assert!(std::time::Instant::now() < until, "no merge result: {:?}", r.memory.audit_list(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "main"]), incoming);
    *r.seq.replies.lock().unwrap() = [operation(&repo.repo, "echo merge-check"), DONE.to_owned()].into();
    r.aether.wake().unwrap();
    assert!(r.memory.audit_list(20).iter().any(|row| row.action_kind == "aether_operation" && row.execution_status == "auto_ok" && !row.approved_by_user));
    assert_eq!(cards(&console), 0);
}

#[test]
fn the_jobs_of_two_orders_go_on_each_with_its_own() {
    let chat = Chat::new();
    let merge = chat.says(MERGE);
    let look = chat.says(LOOK);
    chat.ends(&look);
    let (read, ran) = chat.goes_on(&merge);
    assert!(ran && read.contains(&asked(LOOK)) && !read.contains(&asked(MERGE)), "{read}");
    assert!(chat.r.aether.wake_due(), "the other one has a turn of its own");
    let read = chat.wakes(&[]);
    assert!(read.contains(&asked(MERGE)) && !read.contains(&asked(LOOK)), "{read}");
    // What that turn started goes on with the same order.
    let (read, ran) = chat.goes_on(&chat.job());
    assert!(ran && read.contains(&asked(MERGE)), "{read}");
    assert_eq!(chat.cards(), 0);
}

#[test]
fn words_against_an_order_leave_the_end_of_its_jobs_only_to_tell() {
    let chat = Chat::new();
    let main = || fixture_git(&chat.repo.repo, &["rev-parse", "main"]);
    let before = main();
    let merge = one_call("project_process", serde_json::json!({"folder": chat.repo.repo, "command": "git merge topic"}));
    for words in ["cancela", "Ya no hace falta", "mejor no lo hagas", "olvidalo"] {
        let job = chat.says(MERGE);
        chat.says(words);
        let (read, ran) = chat.goes_on(&job);
        assert!(!ran && read.contains(&asked(MERGE)) && read.contains(CLOSED), "{words}: {read}");
        chat.ends(&job);
        chat.wakes(&[&merge]);
        let told = chat.r.prompts().pop().unwrap();
        assert!(told.contains("[permission] Nadie ha pedido esto en el chat"), "{words}: {told}");
    }
    assert_eq!((main(), chat.cards()), (before, 0));
    assert!(chat.r.aether.process_indicator().is_none());
}

/// To a question it is about that one, also with the news of a job in between.
#[test]
fn a_bare_no_closes_the_order_only_when_nothing_was_asked() {
    let chat = Chat::new();
    for (last, closes) in [("Listo. ¿Ejecuto también las pruebas largas?", false), ("De acuerdo.", true)] {
        chat.answers(&[&serde_json::json!({"say": last}).to_string()]);
        chat.r.aether.say(MERGE).unwrap();
        let job = chat.job();
        chat.ends(&job);
        chat.wakes(&[]);
        chat.says("no");
        let (read, ran) = chat.goes_on(&job);
        assert_eq!((ran, read.contains(CLOSED)), (!closes, closes), "{last}: {read}");
    }
    assert_eq!(chat.cards(), 0);
}

#[test]
fn a_short_answer_goes_on_with_the_order_that_asked() {
    let chat = Chat::new();
    chat.answers(&[r#"{"say":"¿La fusiono en main o en develop?"}"#]);
    chat.r.aether.say("Fusiona topic").unwrap();
    for answer in ["en main", "sí", "dale", "hazlo", "sigue"] {
        let (read, ran) = chat.goes_on(&chat.says(answer));
        assert!(ran && read.contains(&asked("Fusiona topic en main")), "{answer}: {read}");
    }
    // A number picks what was offered.
    chat.answers(&[r#"{"say":"¿En qué rama?","options":["En main","En develop"]}"#]);
    chat.r.aether.say("Fusiona topic cuando acabe la revisión").unwrap();
    let (read, ran) = chat.goes_on(&chat.says("2"));
    assert!(ran && read.contains(&asked("Fusiona topic cuando acabe la revisión En develop")), "{read}");
}

/// The end of another job may be told, or ask something too, between what an order asked or offered and their answer.
#[test]
fn an_answer_goes_on_with_the_order_that_asked_and_not_with_the_news_told_since() {
    let chat = Chat::new();
    for (asks, told, answer, order) in [
        (r#"{"say":"¿La fusiono en main?"}"#, DONE, "sí", "Fusiona topic"),
        (r#"{"say":"¿En qué rama?","options":["En main","En develop"]}"#, r#"{"say":"Terminó. ¿Qué más reviso?"}"#, "2", "Fusiona topic En develop"),
        (r#"{"say":"¿La fusiono en main?"}"#, r#"{"say":"Terminó. ¿Lo repito?"}"#, "sí", LOOK),
    ] {
        let look = chat.says(LOOK);
        chat.answers(&[asks]);
        chat.r.aether.say("Fusiona topic").unwrap();
        chat.ends(&look);
        chat.answers(&[told]);
        assert!(chat.r.aether.wake_due());
        chat.r.aether.wake().unwrap();
        let (read, ran) = chat.goes_on(&chat.says(answer));
        assert!(ran && read.contains(&asked(order)), "{answer}: {read}");
    }
}

/// Anybody in the room may be heard.
#[test]
fn words_said_aloud_complete_no_order_and_may_close_one() {
    let chat = Chat::new();
    let job = chat.says(MERGE);
    chat.answers(&[DONE]);
    chat.r.aether.say_with("y luego en develop", true).unwrap();
    assert!(!chat.goes_on(&chat.job()).1, "a voice starts nothing that goes on by itself");
    let (read, ran) = chat.goes_on(&job);
    assert!(ran && read.contains(&asked(MERGE)), "{read}");
    chat.answers(&[DONE]);
    chat.r.aether.say_with("cancela", true).unwrap();
    let (read, ran) = chat.goes_on(&job);
    assert!(!ran && read.contains(CLOSED), "{read}");
}

#[test]
fn an_order_that_used_its_twelve_turns_leaves_those_of_another() {
    let chat = Chat::new();
    let (merge, look) = (chat.says(MERGE), chat.says(LOOK));
    for turn in 1..=12 {
        chat.ends(&merge);
        assert_eq!(chat.wakes(&[]).contains("el último turno seguido"), turn == 12, "{turn}");
    }
    chat.ends(&merge);
    assert!(!chat.r.aether.wake_due());
    let (read, ran) = chat.goes_on(&look);
    assert!(ran && read.contains(&asked(LOOK)), "{read}");
    assert!(!chat.r.aether.wake_due());
    chat.says("¿Qué falta?");
    assert!(chat.wakes(&[]).contains(&asked(MERGE)), "they are here again");
}

/// Ctrl+X.
#[test]
fn a_turn_they_cut_closes_its_order_and_going_on_takes_it_up_again() {
    let chat = Chat::new();
    let earlier = chat.says(LOOK);
    let cut = chat.cuts(MERGE);
    let again = chat.says("sigue");
    let (read, ran) = chat.goes_on(&cut);
    assert!(!ran && read.contains(CLOSED), "what it had left at work stays closed: {read}");
    let (read, ran) = chat.goes_on(&again);
    assert!(ran && read.contains(&asked(&format!("{MERGE} sigue"))), "{read}");
    let (read, ran) = chat.goes_on(&earlier);
    assert!(ran && read.contains(&asked(LOOK)), "{read}");
}

#[test]
fn an_undo_a_reset_and_a_full_stop_leave_nothing_to_go_on_with() {
    let chat = Chat::new();
    let job = chat.says(MERGE);
    chat.r.aether.undo_exchange().unwrap();
    let (read, ran) = chat.goes_on(&job);
    assert!(!ran && read.contains("No consta una petición suya") && !read.contains(&asked(MERGE)), "{read}");
    // The chat they left still tells how it ended, once they come back.
    let job = chat.says(MERGE);
    let left = chat.r.aether.conversation_id().unwrap();
    chat.r.aether.new_conversation().unwrap();
    chat.ends(&job);
    assert!(!chat.r.aether.wake_due());
    chat.r.aether.resume_conversation(&left).unwrap();
    let (read, ran) = chat.goes_on(&job);
    assert!(!ran && read.contains(&asked(MERGE)) && read.contains(CLOSED), "{read}");
    for end in [Aether::forget as fn(&Aether), Aether::stop_all] {
        let job = chat.says(MERGE);
        end(&chat.r.aether);
        chat.ends(&job);
        assert!(!chat.r.aether.wake_due());
    }
}

/// The right of an order does not take the terminal of an agent away.
#[test]
fn closing_an_agent_still_asks_in_a_turn_that_goes_on_with_an_order() {
    let chat = Chat::new();
    let job = chat.says("Ejecuta la comprobación y luego cierra el agente t-gs1");
    chat.ends(&job);
    chat.wakes(&[r#"{"calls":[{"tool":"stop_agent","args":{"target":"t-gs1"}}]}"#]);
    assert!(chat.r.aether.question_expires().is_some() && chat.cards() == 1);
    chat.says("no");
    assert!(chat.r.aether.question_expires().is_none() && chat.r.host.log.lock().unwrap().is_empty());
    assert!(chat.goes_on(&job).1, "the «no» was for that terminal");
}
