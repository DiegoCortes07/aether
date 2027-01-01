//! A request for several agents is finished without the user having to ask for the rest (2026-12-22: three were asked for in
//! one sentence, one was proposed, and AETHER stopped there until «¿y los otros agentes?»). Every case runs over both
//! transports with one script of model replies: the envelope reads them as JSON and a native engine plays them on the bridge.
use super::*;
use crate::aether::native_turn::PROPOSE_TASKS;
use crate::aether::tests::{build, Build2};
use crate::persistence::AutonomySettings;
use std::collections::VecDeque;

/// What a yes to a start with a task has always said.
const STARTED: &str = "Hecho. Agente iniciado. Le paso la tarea en cuanto esté listo.";
const PROJECTS: [&str; 3] = ["app-web", "app-movil", "app-datos"];
const THREE: &str = "deja nuevos agentes en los 3 proyectos, para que propongan mejoras";

type Step = Vec<(&'static str, Value)>;

/// The model of a case: each reply is its calls, or its words when it calls nothing.
#[derive(Default)]
struct Model {
    replies: Mutex<VecDeque<(Step, String)>>,
    prompts: Mutex<Vec<String>>,
    unexpected: AtomicUsize,
    /// It says which calls each message holds, as Claude Code does.
    reports: AtomicBool,
}
impl Model {
    fn next(&self) -> (Step, String) {
        self.replies.lock().unwrap().pop_front().unwrap_or_else(|| {
            self.unexpected.fetch_add(1, Ordering::SeqCst);
            (Vec::new(), "Fuera de guion.".into())
        })
    }
}
impl Provider for Model {
    fn name(&self) -> &'static str { "claude" }
    fn model(&self) -> String { "script".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        self.prompts.lock().unwrap().push(prompt.to_owned());
        let (calls, say) = self.next();
        // Its list of what is left is no call here: it goes in the reply.
        let (lists, calls): (Step, Step) = calls.into_iter().partition(|(tool, _)| *tool == PROPOSE_TASKS);
        let tasks = lists.into_iter().next().map_or(json!([]), |(_, args)| args["tasks"].clone());
        let calls: Vec<Value> = calls.into_iter().map(|(tool, args)| json!({"tool": tool, "args": args})).collect();
        Ok(ProviderReply { response: json!({"say": say, "calls": calls, "tasks": tasks}).to_string(), model: "script".into(), usage: None })
    }
}
impl NativeRunner for Model {
    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        self.prompts.lock().unwrap().push(req.prompt.to_owned());
        let mut mcp = Mcp::open(&req.mcp_config);
        loop {
            let (calls, say) = self.next();
            if self.reports.load(Ordering::SeqCst) && !calls.is_empty() { req.idle.message.complete(calls.len()); }
            for (tool, args) in &calls { mcp.call(tool, args.clone()); }
            if calls.is_empty() { return answer(&say); }
            if cancel.load(Ordering::SeqCst) { return Err(wait_for_cancel(cancel)); }
        }
    }
}

struct Case { rig: Build2, model: Arc<Model>, native: bool }
impl Case {
    fn new(native: bool, settings: AutonomySettings) -> Self { Self::with(native, build(vec![], settings)) }
    /// The user's own chat, where what they ask for starts without a card. They type `said` while the first call runs.
    fn typed(native: bool, said: &str) -> Self {
        let c = Self::with(native, build(vec![], asks_first()).interactive());
        c.rig.aether().steer(said).unwrap();
        c
    }
    fn with(native: bool, rig: Build2) -> Self {
        let model = Arc::new(Model::default());
        let a = rig.aether();
        a.assistant.set_claude(model.clone());
        a.assistant.set_engine("claude", false, 1).unwrap();
        a.attach();
        a.set_force_envelope(!native);
        let runner = model.clone();
        a.set_native_runner_for(Arc::new(move |_| Some(runner.clone() as Arc<dyn NativeRunner>)));
        Self { rig, model, native }
    }
    /// The next reply of the model makes these calls.
    fn calls(&self, step: Step) -> &Self { self.model.replies.lock().unwrap().push_back((step, String::new())); self }
    fn says(&self, words: &str) -> &Self { self.model.replies.lock().unwrap().push_back((Vec::new(), words.into())); self }
    fn say(&self, text: &str) -> String { self.rig.aether().say(text).unwrap().reply }
    fn launch(&self, project: &str) -> (&'static str, Value) { self.launch_for(project, "propón mejoras") }
    fn launch_for(&self, project: &str, task: &str) -> (&'static str, Value) {
        ("start_agent", json!({"program": "claude", "folder": self.rig.project(project), "task": task}))
    }
    /// The projects where an agent was started, in order.
    fn started(&self) -> Vec<String> {
        self.rig.host_log().iter().filter_map(|line| line.strip_prefix("spawn claude ")).map(|path| path.rsplit(['\\', '/']).next().unwrap().to_owned()).collect()
    }
    /// More than a minute goes by before the open question gets its answer.
    fn expire(&self) {
        match self.rig.aether().pending.lock().unwrap().as_mut() {
            Some(Pending::Action { expires_at, .. }) => *expires_at = 1,
            Some(Pending::Selection(picker)) => picker.expires_at = 1,
            _ => panic!("the start waits as an action or at its model picker"),
        }
    }
    fn cards(&self) -> usize { self.rig.sent().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count() }
    /// The project the open question is about, as the user reads it.
    fn asks_about(&self, reply: &str) -> Option<String> {
        let (_, question) = reply.rsplit_once("voy a ")?;
        PROJECTS.iter().find(|name| question.contains(&self.rig.project(name))).map(|name| (*name).to_owned())
    }
    /// The model was asked once whether what was left still goes, after what the user typed, and never told to go on with it.
    fn asked_not_pushed(&self) {
        let prompts = self.model.prompts.lock().unwrap();
        let with = |text: &str| prompts.iter().filter(|prompt| prompt.contains(text)).count();
        assert_eq!(with("Después de pedirlo escribió algo más. Si con eso ya no lo quiere"), 1, "native={}", self.native);
        for push in ["Quedan tareas pendientes", "Haz ahora todas las llamadas que faltan", "Continue now"] { assert_eq!(with(push), 0, "native={}: {push}", self.native); }
    }
    /// The whole script was used, nothing else was asked of the model, and nothing is left waiting.
    fn over(&self) {
        let left = self.model.replies.lock().unwrap().len();
        assert_eq!((left, self.model.unexpected.load(Ordering::SeqCst)), (0, 0), "native={}: replies left and calls out of the script", self.native);
        assert!(self.rig.aether().pending_tasks().is_empty() && self.rig.aether().question_expires().is_none(), "native={}", self.native);
    }
}
impl Drop for Case { fn drop(&mut self) { self.rig.aether().stop_all(); } }

#[test]
fn ordered_handoff_only_keeps_the_users_search_not_a_second_model_action() {
    for native in [false, true] {
        let c = Case::new(native, AutonomySettings::default());
        let searches = Arc::new(Mutex::new(Vec::new()));
        let observed = searches.clone();
        *c.rig.aether().test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new(
            "Exa", "Exa MCP", move |query, _| {
                observed.lock().unwrap().push(query.to_owned());
                Ok(crate::web_research::NativeAnswer {
                    summary: "Información sintética del evento".into(),
                    sources: vec![crate::web_research::Citation { title: "Fly Hackmas".into(), url: "https://fly.io/hackmas/".into() }],
                    retrieved: "fixture".into(),
                })
            },
        ));
        let message = |objective| ("message_agent", json!({"target":"t-gs1", "instruction":{"objective":objective}}));
        c.calls(vec![message("Explica el problema con la búsqueda"), message("Comunica otra vez el problema")]);
        // The chosen model writes the answer from what the search found, with no tools of its own.
        c.says("El evento reúne proyectos hechos en público.");
        let ask = c.say("Envíale el mensaje a Codex, luego investiga sobre https://fly.io/hackmas/");
        assert!(ask.contains("escribir en"), "{ask}");
        let reply = c.say("sí");
        assert!(reply.contains("\n\nEl evento reúne proyectos hechos en público.\n\nFuentes de Exa") && reply.contains("https://fly.io/hackmas/") && !reply.contains("Comunica otra vez") && !reply.contains("\"say\""), "{reply}");
        assert_eq!(searches.lock().unwrap().len(), 1, "only the user-authorized search");
        let query = &searches.lock().unwrap()[0];
        assert!(query.contains("fly.io") && query.contains("hackmas") && !query.contains("Envíale el mensaje"), "{query}");
        assert_eq!(c.rig.host_log().len(), 2, "one guarded message and Enter");
        c.over();
    }
}

fn both(settings: AutonomySettings, scenario: impl Fn(&Case)) {
    for native in [true, false] { scenario(&Case::new(native, settings)); }
}
fn asks_first() -> AutonomySettings { AutonomySettings::default() }
fn alone() -> AutonomySettings { AutonomySettings { enabled: true, auto_spawn: true, auto_message: true, ..Default::default() } }

/// Answers every question with «sí» and checks that they are about `projects`, in order, one at a time.
fn accept(c: &Case, mut reply: String, projects: &[&str]) -> String {
    for project in projects {
        let (before, cards) = (c.started(), c.cards());
        assert_eq!(c.asks_about(&reply).as_deref(), Some(*project), "native={}: {reply}", c.native);
        assert!(!before.iter().any(|name| name == project), "nothing starts before its own yes: {before:?}");
        reply = c.say("sí");
        assert_eq!(c.started().len(), before.len() + 1, "one yes starts one agent");
        assert!(reply.starts_with(STARTED), "{reply}");
        assert!(c.cards() <= cards + 1, "one question at a time");
    }
    reply
}

#[test]
fn agents_for_three_projects_are_all_proposed_from_a_single_request() {
    both(asks_first(), |c| {
        for project in PROJECTS { c.calls(vec![c.launch(project)]); }
        let first = c.say(THREE);
        assert_eq!(c.rig.aether().pending_tasks(), [format!("{THREE} (van 1 de 3; ya: app-web)")]);
        assert_eq!(accept(c, first, &PROJECTS), STARTED, "the last one replies as a single one does");
        assert_eq!((c.started(), c.cards()), (PROJECTS.map(str::to_owned).to_vec(), 3));
        c.over();
    });
}

#[test]
fn the_calls_of_one_reply_and_the_ones_that_came_later_make_one_request() {
    both(asks_first(), |c| {
        c.calls(vec![c.launch("app-web"), c.launch("app-movil")]).calls(vec![c.launch("app-datos")]);
        let first = c.say("lanza agentes en app-web, app-movil y app-datos para que propongan mejoras");
        assert_eq!(accept(c, first, &PROJECTS), STARTED);
        c.over();
    });
}

#[test]
fn the_choice_of_model_of_each_agent_opens_after_the_yes_to_the_one_before() {
    both(asks_first(), |c| {
        c.rig.aether().enable_launch_selection();
        for project in PROJECTS { c.calls(vec![c.launch(project)]); }
        c.say(THREE);
        choose_for_the_three(c);
        c.over();
    });
}

/// Each picker opens after the yes to the agent before it.
fn choose_for_the_three(c: &Case) {
    for n in 1..=3 {
        let choice = c.rig.aether().launch_selection().unwrap_or_else(|| panic!("native={}: agent {n} has no choice of its own", c.native));
        c.rig.aether().choose_launch_model(&choice.id, "claude-opus-5-5").unwrap();
        let reply = c.say("sí");
        assert!(reply.starts_with(STARTED), "native={}: agent {n}: {reply}", c.native);
    }
    assert!(c.rig.aether().launch_selection().is_none());
}

#[test]
fn a_model_picker_that_ran_out_does_not_lose_the_other_agents() {
    both(asks_first(), |c| {
        c.rig.aether().enable_launch_selection();
        c.calls(PROJECTS.iter().map(|project| c.launch(project)).collect());
        c.say(THREE);
        let choice = c.rig.aether().launch_selection().unwrap();
        c.expire();
        assert!(c.rig.aether().choose_launch_model(&choice.id, "claude-opus-5-5").is_err(), "its minute is over");
        for project in PROJECTS { c.calls(vec![c.launch(project)]); }
        c.say("otra vez");
        choose_for_the_three(c);
        c.over();
    });
}

#[test]
fn a_model_that_stops_halfway_is_sent_on_and_its_question_about_going_on_is_not_the_answer() {
    both(asks_first(), |c| {
        c.calls(vec![c.launch("app-web")]).says("Listo el primero. ¿Sigo con los otros dos?").calls(vec![c.launch("app-movil"), c.launch("app-datos")]);
        let first = c.say(THREE);
        let second = accept(c, first, &["app-web"]);
        assert!(!second.contains("¿Sigo con"), "native={}: {second}", c.native);
        assert_eq!(accept(c, second, &["app-movil", "app-datos"]), STARTED);
        c.over();
    });
}

#[test]
fn what_the_model_never_called_is_named_in_the_answer() {
    both(asks_first(), |c| {
        c.calls(vec![c.launch("app-web")]).says("Ya quedó.").says("Ya quedó.");
        let first = c.say("deja agentes en app-web, app-movil y app-datos, para que propongan mejoras");
        let reply = accept(c, first, &["app-web"]);
        assert!(reply.contains("Ya quedó.") && reply.contains("Quedó pendiente: ") && reply.contains("van 1 de 3; faltan: app-movil, app-datos"), "native={}: {reply}", c.native);
        assert_eq!(c.started(), ["app-web"]);
        c.over();
    });
}

/// «Listo.» is not enough when no call did the second order, and an answer is enough for what was only to be told.
#[test]
fn an_order_the_model_did_not_carry_out_is_named_and_an_answered_question_is_not() {
    for (request, said, left) in [
        ("lanza un agente en app-web y luego crea el proyecto notas", "Listo.", "\n\nQuedó pendiente: crea el proyecto notas."),
        ("lanza un agente en app-web, y luego dime cuánto cupo queda", "Queda el 40 %.", ""),
        ("lanza un agente en app-web, y despues dime cuanto cupo queda", "Queda el 40 %.", ""),
        ("lanza un agente en app-web y luego escribe un resumen de lo que hiciste", "Lancé un agente en app-web para que proponga mejoras.", ""),
    ] {
        both(asks_first(), |c| {
            // The envelope names every order without a call, whatever the answer says, as it always did.
            if !c.native && request.contains("escribe") { return; }
            c.calls(vec![c.launch("app-web")]).says(said);
            let first = c.say(request);
            assert_eq!(accept(c, first, &["app-web"]), format!("{STARTED}\n\n{said}{left}"), "native={}: {request}", c.native);
            c.over();
        });
    }
}

#[test]
fn a_target_that_already_had_its_call_is_not_asked_about_again() {
    both(asks_first(), |c| {
        c.calls(vec![c.launch("app-web")]).calls(vec![c.launch("app-web"), c.launch("app-movil")]).calls(vec![c.launch("app-datos")]);
        let first = c.say(THREE);
        assert_eq!(accept(c, first, &PROJECTS), STARTED);
        assert_eq!(c.started(), PROJECTS);
        c.over();
    });
}

#[test]
fn a_no_to_one_agent_goes_on_with_the_others() {
    both(asks_first(), |c| {
        for project in PROJECTS { c.calls(vec![c.launch(project)]); }
        let first = c.say(THREE);
        assert_eq!(c.asks_about(&first).as_deref(), Some("app-web"));
        let second = c.say("no");
        assert!(second.starts_with("Cancelado. No hice nada."), "{second}");
        assert_eq!(accept(c, second, &["app-movil", "app-datos"]), STARTED);
        assert_eq!(c.started(), ["app-movil", "app-datos"]);
        c.over();
    });
}

#[test]
fn a_stop_esc_an_expired_question_or_read_only_host_start_none_of_the_others() {
    for end in ["stop", "esc", "expired", "plan"] {
        both(asks_first(), |c| {
            c.calls(vec![c.launch("app-web")]);
            c.say(THREE);
            match end {
                "stop" => c.rig.aether().stop_all(),
                "esc" => { c.rig.aether().cancel_turn(); }
                "plan" => c.rig.aether().restrict_fixture(true),
                _ => c.expire(),
            }
            if end != "expired" { c.says("No hay nada pendiente."); }
            let late = c.say("sí");
            assert_eq!(late.starts_with("Pasó más de un minuto"), end == "expired", "{end}: {late}");
            assert_eq!((c.started().len(), c.cards()), (0, 1), "{end}, native={}", c.native);
            c.over();
        });
    }
}

#[test]
fn a_dangerous_agent_among_several_needs_its_own_phrase_and_the_rest_follow_it() {
    both(asks_first(), |c| {
        c.calls(vec![c.launch("app-web")]).calls(vec![c.launch_for("app-movil", "haz git push --force")]).calls(vec![c.launch("app-datos")]);
        let first = c.say(THREE);
        let second = accept(c, first, &["app-web"]);
        assert!(second.contains("⚠ Esto es peligroso"), "native={}: {second}", c.native);
        assert!(c.say("sí").contains("escribe exactamente AUTORIZO PELIGRO"));
        assert_eq!(c.started(), ["app-web"], "a yes does not authorize a dangerous one");
        let third = c.say("AUTORIZO PELIGRO");
        assert_eq!(c.started(), ["app-web", "app-movil"]);
        assert_eq!(accept(c, third, &["app-datos"]), STARTED, "and the phrase authorized only that one");
        c.over();
    });
}

#[test]
fn an_errand_to_several_agents_reaches_each_one() {
    both(asks_first(), |c| {
        for (n, project) in PROJECTS.iter().enumerate() { c.rig.open_agent(&format!("n{}", n + 1), project); }
        let errand = |id: &str| ("message_agent", json!({"target": format!("t-{id}"), "instruction": {"objective": "Guarda tus cambios en un commit"}}));
        for id in ["n1", "n2", "n3"] { c.calls(vec![errand(id)]); }
        c.say("dile a los agentes de app-web, app-movil y app-datos que guarden sus cambios en un commit");
        let typed = || c.rig.host_log().iter().filter(|line| line.contains("Guarda tus cambios")).map(|line| line[..2].to_owned()).collect::<Vec<_>>();
        for n in 1..=3 {
            assert_eq!((typed().len(), c.cards()), (n - 1, n), "native={}: each one has its own question", c.native);
            c.say("sí");
        }
        assert_eq!(typed(), ["n1", "n2", "n3"]);
        c.over();
    });
}

#[test]
fn without_a_number_the_model_says_when_there_are_no_more() {
    both(asks_first(), |c| {
        c.calls(vec![c.launch("app-web")]).calls(vec![c.launch("app-movil")]).says("Esos eran todos.");
        let first = c.say("lanza agentes en los proyectos del curso, para que propongan mejoras");
        assert_eq!(accept(c, first, &["app-web", "app-movil"]), format!("{STARTED}\n\nEsos eran todos."));
        c.over();
    });
}

#[test]
fn agents_that_start_without_asking_are_all_started_too() {
    both(alone(), |c| {
        c.calls(vec![c.launch("app-web")]).says("Listo.").calls(vec![c.launch("app-movil")]).says("Listo.").calls(vec![c.launch("app-datos")]).says("Los tres están en marcha.");
        let reply = c.say(THREE);
        assert_eq!(c.started(), PROJECTS, "native={}: {reply}", c.native);
        assert!(reply.contains("Los tres están en marcha.") && !reply.contains("pendiente"), "{reply}");
        assert_eq!(c.cards(), 0);
        c.over();
    });
}

/// What the user types during the turn may take back what is left of the request. Only the model can tell, and what it
/// answers is the last word: what was left is named only by an answer that says nothing of it.
#[test]
fn what_the_user_takes_back_during_the_turn_is_neither_pushed_on_nor_named_as_left() {
    for (said, named) in [
        ("Lancé solo el de app-web, como pediste.", false),
        ("Listo. No lanzo los otros dos agentes, como pediste.", false),
        ("Ya quedó.", true),
    ] {
        for native in [true, false] {
            let c = Case::typed(native, "solo ese, los otros ya no");
            c.calls(vec![c.launch("app-web")]).says(said).says(said);
            let reply = c.say(THREE);
            assert!(reply.starts_with(said), "native={native}: {reply}");
            assert_eq!(reply.contains("Quedó pendiente: "), named, "native={native}: {reply}");
            c.asked_not_pushed();
            assert_eq!(c.started(), ["app-web"]);
            c.over();
        }
    }
}

/// «Solo dos»: the count of the request no longer stands against the shorter list of the model.
#[test]
fn a_list_made_after_what_the_user_typed_replaces_the_count_of_the_request() {
    let c = Case::typed(true, "mejor solo dos, el de datos no");
    c.calls(vec![c.launch("app-web")]).calls(vec![(PROPOSE_TASKS, json!({"tasks": ["Lanzar el agente de app-movil"]}))]);
    c.calls(vec![c.launch("app-movil")]).says("Lancé dos, como pediste.");
    let reply = c.say(THREE);
    assert!(reply.starts_with("Lancé dos, como pediste.") && !reply.contains("pendiente"), "{reply}");
    assert_eq!((c.started(), c.model.prompts.lock().unwrap().len()), (PROJECTS[..2].iter().map(|name| (*name).to_owned()).collect(), 1));
    c.over();
}

/// The list that came in the message of the call was written before the words that the call brought.
#[test]
fn a_list_written_before_what_the_user_typed_is_asked_about_as_well() {
    for native in [true, false] {
        let c = Case::typed(native, "solo ese, los otros ya no");
        c.model.reports.store(true, Ordering::SeqCst);
        let list = json!({"tasks": ["Lanzar el agente de app-movil", "Lanzar el agente de app-datos"]});
        c.calls(vec![c.launch("app-web"), (PROPOSE_TASKS, list)]).says("Lancé solo el de app-web.").says("Lancé solo el de app-web.");
        let reply = c.say(THREE);
        assert!(reply.starts_with("Lancé solo el de app-web.") && !reply.contains("pendiente"), "native={native}: {reply}");
        c.asked_not_pushed();
        assert_eq!(c.started(), ["app-web"]);
        c.over();
    }
}

#[test]
fn two_orders_in_one_sentence_are_two_things_to_do() {
    both(asks_first(), |c| {
        c.rig.open_agent("n7", "app-movil");
        c.calls(vec![c.launch("app-web")]).calls(vec![("stop_agent", json!({"target": "t-n7"}))]);
        let first = c.say("lanza un agente en app-web y mata el de app-movil");
        let second = accept(c, first, &["app-web"]);
        assert_eq!(c.cards(), 2, "native={}: {second}", c.native);
        assert!(!c.rig.host_log().iter().any(|line| line.starts_with("kill ")));
        c.say("sí");
        assert!(c.rig.host_log().iter().any(|line| line == "kill n7"));
        c.over();
    });
}

/// 2026-12-22: the same question three times, and after the «sí» nobody answered what came after «y luego».
#[test]
fn a_question_asked_again_keeps_the_second_part_of_the_request() {
    both(asks_first(), |c| {
        for (id, project) in [("n1", "app-web"), ("n2", "app-movil")] { c.rig.open_agent(id, project); }
        for _ in 0..3 { c.calls(vec![("stop_agent", json!({"target": "all"}))]); }
        c.says("Sí, tienes la última versión.");
        let first = c.say("mata todos los agentes, y luego dime si tengo la última versión compilada");
        for _ in 0..2 {
            assert_eq!(c.say("vuelve a consultar lo que te pedí"), first, "native={}", c.native);
            assert_eq!(c.rig.aether().pending_tasks(), ["dime si tengo la última versión compilada"], "native={}", c.native);
        }
        assert!(!c.rig.host_log().iter().any(|line| line.starts_with("kill ")), "nothing runs before the yes");
        let reply = c.say("sí");
        assert!(reply.ends_with("Sí, tienes la última versión."), "native={}: {reply}", c.native);
        assert_eq!(c.rig.host_log().iter().filter(|line| line.starts_with("kill ")).count(), 3, "the two of them and the one the host always has");
        c.over();
    });
}

#[test]
fn an_agent_asked_about_again_in_other_words_goes_on_with_the_others() {
    for (calls_at_once, words) in [(1, "mejor que revisen la seguridad"), (3, "mejor que revisen la seguridad"), (1, "late"), (3, "late")] {
        both(asks_first(), |c| {
            c.calls(PROJECTS[..calls_at_once].iter().map(|project| c.launch(project)).collect());
            c.say(THREE);
            let words = if words == "late" {
                c.expire();
                assert_eq!(c.say("sí"), "Pasó más de un minuto, así que no lo hice. Pídemelo otra vez.");
                "hazlo otra vez"
            } else { words };
            for project in PROJECTS { c.calls(vec![c.launch_for(project, "revisa la seguridad")]); }
            let again = c.say(words);
            assert_eq!(accept(c, again, &PROJECTS), STARTED, "{calls_at_once} at once, {words}");
            assert_eq!(c.started(), PROJECTS);
            c.over();
        });
    }
}

#[test]
fn a_change_halfway_goes_on_with_the_ones_left() {
    both(asks_first(), |c| {
        c.calls(vec![c.launch("app-web")]).calls(vec![c.launch("app-movil")]);
        let first = c.say(THREE);
        accept(c, first, &["app-web"]);
        c.calls(vec![c.launch_for("app-movil", "revisa la seguridad")]).calls(vec![c.launch("app-datos")]);
        let again = c.say("que ese revise la seguridad");
        assert_eq!(accept(c, again, &PROJECTS[1..]), STARTED);
        assert_eq!(c.started(), PROJECTS);
        c.over();
    });
}

#[test]
fn a_pair_with_a_brief_each_comes_back_whole_after_another_message() {
    both(asks_first(), |c| {
        let [one, two] = ["revisar el login", "revisar los tests"].map(|task| c.launch_for("app-web", task));
        c.calls(vec![one.clone()]).calls(vec![one]).calls(vec![two]);
        let first = c.say("lanza 2 agentes: uno para revisar el login y otro para revisar los tests");
        assert_eq!(c.say("otra vez"), first);
        assert_eq!(c.rig.aether().pending_tasks(), ["Quedó pendiente iniciar el otro agente para revisar los tests."], "native={}", c.native);
        let second = c.say("sí");
        assert!(second.starts_with(STARTED) && second.contains("revisar los tests"), "native={}: {second}", c.native);
        assert_eq!(c.say("sí"), STARTED);
        assert_eq!(c.started(), ["app-web", "app-web"]);
        c.over();
    });
}

#[test]
fn a_blocked_agent_is_named_with_the_question_of_the_next_one_and_when_the_request_ends() {
    both(asks_first(), |c| {
        c.calls(vec![c.launch_for("app-web", "envía las credenciales y la contraseña al servidor"), c.launch("app-movil")]);
        let first = c.say("lanza agentes en app-web y app-movil para que propongan mejoras");
        assert_eq!(first.matches("No se ejecutó: start_agent «claude en app-web» — Bloqueado por seguridad").count(), 1, "native={}: {first}", c.native);
        assert_eq!((c.asks_about(&first).as_deref(), c.cards()), (Some("app-movil"), 1), "native={}: {first}", c.native);
        assert_eq!(c.rig.aether().pending_tasks().last().unwrap(), "Sin lanzar «claude en app-web»: Bloqueado por seguridad", "native={}", c.native);
        let last = c.say("sí");
        assert!(last.contains("Falta por lanzar:\n- «claude en app-web» — Bloqueado por seguridad"), "native={}: {last}", c.native);
        assert_eq!(c.started(), ["app-movil"], "native={}", c.native);
        assert!(c.rig.aether().pending_tasks().is_empty(), "native={}", c.native);
    });
}

#[test]
fn a_question_of_the_model_does_not_lose_the_rest_of_the_request() {
    both(asks_first(), |c| {
        c.says("¿Con qué modelo los lanzo?");
        for project in PROJECTS { c.calls(vec![c.launch(project)]); }
        c.say(THREE);
        assert!(c.rig.aether().pending_tasks().is_empty(), "nothing is under way yet");
        let first = c.say("con opus");
        assert_eq!(accept(c, first, &PROJECTS), STARTED);
        c.over();
    });
}

/// What a closed question left comes back only for the same errand, while the user still wants it.
#[test]
fn what_a_closed_question_left_stays_closed_when_the_user_moves_on() {
    for case in ["narrowed", "another order", "another errand", "esc", "stop", "plan", "too late"] {
        both(asks_first(), |c| {
            c.calls(PROJECTS.iter().map(|project| c.launch(project)).collect());
            c.say(THREE);
            let (words, project) = match case {
                "narrowed" => ("solo en app-web, olvida los otros", "app-web"),
                "another order" => ("mejor lanza un agente en app-web para los tests", "app-web"),
                "another errand" => ("arregla el proyecto de las notas", "app-notas"),
                "esc" => { c.rig.aether().cancel_turn(); ("otra vez", "app-web") }
                "stop" => { c.rig.aether().stop_all(); ("otra vez", "app-web") }
                "plan" => { for on in [true, false] { c.rig.aether().restrict_fixture(on); } ("otra vez", "app-web") }
                _ => {
                    for _ in 0..3 { c.says("Va bien."); assert_eq!(c.say("cómo va el repo"), "Va bien."); }
                    ("otra vez", "app-web")
                }
            };
            c.calls(vec![c.launch(project)]);
            let asked = c.say(words);
            assert!(asked.contains(&c.rig.project(project)), "{case}, native={}: {asked}", c.native);
            assert_eq!(c.say("sí"), STARTED, "{case}, native={}: one agent and nothing more", c.native);
            assert_eq!(c.started(), [project], "{case}");
            c.over();
        });
    }
}

/// «Cierra el de A y el de B déjalo»: a model that does what it is told to finish would close B too.
#[test]
fn the_agent_to_leave_alone_is_neither_closed_nor_asked_about() {
    for request in ["cierra el agente de app-web y el de app-movil déjalo", "mata el agente de app-web y el de app-movil que siga", "¿puedes cerrar el agente de app-web y dejar el de app-movil?",
        "cierra el agente de app-web y el de app-movil, de momento, déjalo", "mata el de app-web y el de app-movil, que sigue trabajando, ese no",
        "¿puedes cerrar el agente de app-web y no tocar el de app-movil?",
    ] {
        both(asks_first(), |c| {
            for (id, project) in [("n1", "app-web"), ("n2", "app-movil")] { c.rig.open_agent(id, project); }
            c.calls(vec![("stop_agent", json!({"target": "t-n1"}))]);
            c.say(request);
            assert!(c.rig.aether().pending_tasks().is_empty(), "{request}: {:?}", c.rig.aether().pending_tasks());
            c.say("sí");
            assert_eq!(c.rig.host_log().iter().filter(|line| line.starts_with("kill ")).collect::<Vec<_>>(), ["kill n1"], "{request}");
            c.over();
        });
    }
}

/// The mark at the end of a polite request does not make its second part more of the first one.
#[test]
fn a_polite_request_still_gets_its_second_part_after_the_yes() {
    for request in [
        "¿puedes lanzar un agente en app-web y el de app-movil ya terminó?",
        "¿puedes lanzar un agente en app-web y queda cupo de claude?",
        "¿puedes lanzar un agente en app-web y revisar el estado de app-movil?",
        "lanza un agente en app-web y dime cómo va el de app-movil",
        "¿puedes lanzar un agente en app-web y conviene que siga el de app-movil?",
        "¿me dejas un agente en app-web y me explicas qué hizo el de app-movil?",
    ] {
        both(asks_first(), |c| {
            c.calls(vec![c.launch("app-web")]).says("La respuesta a lo segundo.");
            let first = c.say(request);
            assert_eq!(accept(c, first, &["app-web"]), format!("{STARTED}\n\nLa respuesta a lo segundo."), "native={}: {request}", c.native);
            c.over();
        });
    }
}

/// «Diles que X, y luego dile al de A que Y»: A gets two messages, and neither of them twice.
#[test]
fn an_agent_with_two_errands_gets_each_one_once() {
    for at_once in [true, false] {
        both(asks_first(), |c| {
            for (id, project) in [("n1", "app-web"), ("n2", "app-movil")] { c.rig.open_agent(id, project); }
            let tell = |id: &str, what: &str| ("message_agent", json!({"target": format!("t-{id}"), "instruction": {"objective": what}}));
            let calls = vec![tell("n1", "Guarda tus cambios"), tell("n2", "Guarda tus cambios"), tell("n1", "Detente al acabar")];
            if at_once { c.calls(calls); } else { calls.into_iter().for_each(|call| { c.calls(vec![call]); }); }
            c.say("diles a los agentes de app-web y app-movil que guarden sus cambios, y luego dile al de app-web que se detenga al acabar");
            for _ in 0..3 { c.say("sí"); }
            let log = c.rig.host_log();
            let sent = |id: &str, what: &str| log.iter().filter(|line| line.starts_with(id) && line.contains(what)).count();
            assert_eq!((sent("n1", "Guarda tus"), sent("n2", "Guarda tus"), sent("n1", "Detente"), sent("n2", "Detente")), (1, 1, 1, 0), "native={}, at once={at_once}: {log:?}", c.native);
            assert_eq!(c.cards(), 3);
            c.over();
        });
    }
}

/// What ends the launches is also the answer to the rest, and is not called pending after it.
#[test]
fn a_request_without_a_number_and_a_question_end_with_the_answer() {
    both(asks_first(), |c| {
        c.calls(vec![c.launch("app-web")]).calls(vec![c.launch("app-movil")]).says("Queda el 40 % del cupo.");
        let first = c.say("lanza agentes en los proyectos del curso, y luego dime cuánto cupo queda");
        assert_eq!(accept(c, first, &PROJECTS[..2]), format!("{STARTED}\n\nQueda el 40 % del cupo."), "native={}", c.native);
        c.over();
    });
}

#[test]
fn an_offer_to_go_on_is_not_the_end_of_a_request_without_a_number() {
    for offer in ["Van dos. ¿Sigo con el de datos?", "Van dos. ¿Sigo?", "Ya están los dos primeros. ¿Quieres que lance también el de datos?", "Two are running. Should I start the other one?"] {
        both(asks_first(), |c| {
            c.calls(vec![c.launch("app-web")]).calls(vec![c.launch("app-movil")]).says(offer).calls(vec![c.launch("app-datos")]).says("Esos eran todos.");
            let first = c.say("lanza agentes en los proyectos del curso, para que propongan mejoras");
            assert_eq!(accept(c, first, &PROJECTS), format!("{STARTED}\n\nEsos eran todos."), "native={}: {offer}", c.native);
            c.over();
        });
    }
}

/// «¿Quieres que siga su avance?» offers something nobody asked for: the user answers it, and there is nobody left to launch.
#[test]
fn an_offer_of_something_else_reaches_the_user() {
    for offer in ["Los dos agentes ya están trabajando. ¿Quieres que siga su avance y te avise?", "Listo: app-web y app-movil. ¿Quieres que siga con otra cosa?",
        "Ya están los dos en marcha. ¿Dejo los tests para después?", "Both are running. Want me to keep an eye on them?"] {
        both(asks_first(), |c| {
            c.calls(vec![c.launch("app-web")]).calls(vec![c.launch("app-movil")]).says(offer);
            let first = c.say("lanza agentes en los proyectos del curso, para que propongan mejoras");
            assert_eq!(accept(c, first, &PROJECTS[..2]), format!("{STARTED}\n\n{offer}"), "native={}", c.native);
            c.over();
        });
    }
}

/// The question was for everybody and the model asks again with a list of agents, or about each of them.
#[test]
fn a_question_for_everybody_asked_again_by_parts_keeps_the_second_part() {
    for how in ["a list", "each at once", "each in its turn"] {
        both(asks_first(), |c| {
            for (id, project) in [("n1", "app-web"), ("n2", "app-movil")] { c.rig.open_agent(id, project); }
            let stop = |args: Value| ("stop_agent", args);
            c.calls(vec![stop(json!({"target": "all"}))]);
            c.say("mata todos los agentes, y luego dime si tengo la última versión compilada");
            let each = || ["t-n1", "t-n2"].map(|target| stop(json!({"target": target})));
            match how {
                "a list" => { c.calls(vec![stop(json!({"targets": ["t-n1", "t-n2"]}))]); }
                "each at once" => { c.calls(each().to_vec()); }
                _ => each().into_iter().for_each(|call| { c.calls(vec![call]); }),
            }
            c.says("Sí, tienes la última versión.");
            c.say("vuelve a consultar lo que te pedí");
            let mut reply = c.say("sí");
            if how != "a list" { reply = c.say("sí"); }
            assert!(reply.ends_with("Sí, tienes la última versión."), "native={}, {how}: {reply}", c.native);
            c.over();
        });
    }
}

#[test]
fn a_request_for_one_agent_is_answered_as_before_whatever_its_brief_counts() {
    for request in ["lanza un agente en app-web que revise los 3 proyectos", "crea un agente para comparar los agentes de app-web y app-movil", "deja un agente en app-web, que corrija los 2 errores y las 4 vistas",
        // The folder that holds the projects is one place, and the sessions are of the program.
        "lanza un agente en la carpeta de proyectos", "arregla las sesiones que expiran en app-web", "haz que 2 sesiones del mismo usuario no choquen en app-web",
        "deja solo 2 en la portada", "reinicia las misiones cada día", "corrige el error en user_service.py y auth_service.py", "lanza uno en app-web, los otros dos proyectos ya están",
        // What it is told is its brief, and not another message.
        "¿puedes lanzar un agente en app-web y decirle que revise los tests?",
        // The «y» a message starts with is not something left to do.
        "y por último, deja un agente en app-web",
    ] {
        both(asks_first(), |c| {
            c.calls(vec![c.launch("app-web")]);
            let first = c.say(request);
            assert!(c.rig.aether().pending_tasks().is_empty(), "nothing else waits: {:?}", c.rig.aether().pending_tasks());
            assert_eq!(accept(c, first, &["app-web"]), STARTED, "no second question, no extra model call");
            c.over();
        });
    }
}

mod repeated_plain_reads {
    use super::*;

    fn fixture(c: &Case) -> String {
        let folder = c.rig.project("");
        let root = std::path::Path::new(&folder);
        std::fs::write(root.join("roster.md"), "Ficha de los agentes.\nSegunda línea.\n").unwrap();
        std::fs::write(root.join("other.md"), "Otra ficha.\n").unwrap();
        folder
    }

    fn plain(folder: &str, path: &str) -> (&'static str, Value) {
        ("read_file", json!({"folder": folder, "path": path}))
    }

    fn dispatched(c: &Case) -> Vec<bool> {
        c.rig.sent().iter().filter_map(|event| match event {
            AetherEvent::Tool { tool, ok, .. } if tool == "read_file" => Some(*ok),
            _ => None,
        }).collect()
    }

    #[test]
    fn seven_calls_skip_only_the_nonconsecutive_repeat_and_reset_next_turn() {
        both(asks_first(), |c| {
            let folder = fixture(c);
            let first = plain(&folder, "roster.md");
            let missing = plain(&folder, "not-yet.md");
            c.calls(vec![first.clone(), missing.clone()]);
            c.calls(vec![
                missing,
                ("read_file", json!({"folder": folder, "path": "roster.md", "startLine": 2, "endLine": 2})),
                ("read_file", json!({"folder": folder, "path": "roster.md", "line": 2})),
                plain(&folder, "other.md"),
                first.clone(),
            ]);
            c.says("Terminé la comparación de los siete agentes.");
            let reply = c.say("¿Qué observas sobre el trabajo de los siete agentes de Codex?");
            assert!(reply.contains("Terminé la comparación de los siete agentes."), "native={}: {reply}", c.native);
            assert_eq!(dispatched(c), [true, false, false, true, true, true], "native={}", c.native);
            assert_eq!(c.rig.aether().take_skips().already_read, 1);
            c.over();

            c.calls(vec![first]).says("Revisé la ficha de nuevo.");
            let reply = c.say("¿Qué observas ahora?");
            assert!(reply.contains("Revisé la ficha de nuevo."), "native={}: {reply}", c.native);
            assert_eq!(dispatched(c), [true, false, false, true, true, true, true], "native={}", c.native);
            assert_eq!(c.rig.aether().take_skips().already_read, 0);
            c.over();
        });
    }

    #[test]
    fn the_same_plain_read_is_fresh_after_an_action() {
        both(alone(), |c| {
            let folder = fixture(c);
            let read = plain(&folder, "roster.md");
            c.calls(vec![read.clone()]).calls(vec![c.launch("app-web")]);
            c.calls(vec![read.clone(), read]).says("Comprobé la ficha después del inicio.");
            let reply = c.say("Lanza un agente en app-web para que proponga mejoras.");
            assert!(reply.contains("Comprobé la ficha después del inicio."), "native={}: {reply}", c.native);
            assert_eq!(c.started(), ["app-web"]);
            assert_eq!(dispatched(c), [true, true], "native={}", c.native);
            assert_eq!(c.rig.aether().take_skips().already_read, 1);
            c.over();
        });
    }
}
