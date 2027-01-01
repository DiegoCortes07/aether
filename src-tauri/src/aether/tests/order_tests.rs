//! Orders in the interactive chat: what the user types, what begins with it, and what they read. The model is a script, the
//! repository and the store are real, and nobody carries the orders: what each message leaves is looked at in the store.
use super::*;
use dispatch::worktree_tests::{git as fixture_git, temp_repo, TempRepo};
use orders::{Asks, Command, Land, Order, Place, Reply, Status};
use serde_json::{json, Value};

/// A whole order for the project of the tests, which is called «proj».
const ASKED: &str = "En proj lanza dos agentes para el buscador y los pagos. Cuando terminen intégralos en develop y pasa las pruebas en este PC";
/// The same without saying where it ends.
const UNSAID: &str = "En proj lanza dos agentes para el buscador y los pagos. Cuando terminen integra sus cambios y pasa las pruebas en este PC";
/// Nobody can tell from these words what may be done with the work.
const UNCLEAR: &str = "ponte con el buscador y los pagos de proj, en paralelo";

struct Chat { r: Rig, repo: TempRepo }

impl Chat {
    fn new() -> Self {
        let repo = temp_repo();
        fixture_git(&repo.repo, &["branch", "develop"]);
        let mut r = rig(&[], AutonomySettings { enabled: true, edits: true, ..none() });
        Arc::get_mut(&mut r.aether).unwrap().host_access = HostAccess::Interactive;
        r.aether.bind_conversation("tui");
        save_root(&r, &repo.root);
        Self { r, repo }
    }

    /// The chat without a name of a provider that is asked directly: what is said there is never written down.
    fn private() -> Self {
        let chat = Self::new();
        *chat.r.aether.conversation.lock().unwrap() = None;
        chat.r.aether.assistant.set_api(crate::assistant::api::Engine::OpenAi, Arc::new(ApiSeq(chat.r.seq.clone())));
        chat.r.aether.assistant.set_engine("openai-api", true, 1).unwrap();
        chat
    }

    /// The user types it, and the model answers with these, one a step.
    fn types(&self, text: &str, model: &[Value]) -> String { self.sends(text, None, model) }

    /// The user sends it, and of all that only `typed` is what they wrote.
    fn sends(&self, whole: &str, typed: Option<&str>, model: &[Value]) -> String {
        let mut replies: VecDeque<String> = model.iter().map(Value::to_string).collect();
        replies.push_back(json!({ "say": "(the model was asked once more)" }).to_string());
        *self.r.seq.replies.lock().unwrap() = replies;
        let view = typed.map(|typed| visible_context::ChatView { conversation: Some("tui".into()), typed: Some(typed.to_owned()), ..Default::default() });
        self.r.aether.say_with_visible_context(whole, &[], false, None, None, view.as_ref()).unwrap().reply
    }

    /// The same, for words that no model has to read.
    fn types_alone(&self, text: &str) -> String {
        let before = self.r.prompts().len();
        let said = self.types(text, &[]);
        assert_eq!(self.r.prompts().len(), before, "the model read «{text}»: {said}");
        said
    }

    fn start(&self, more: Value) -> Value {
        let mut args = json!({ "repo": self.repo.repo, "title": "Tienda", "agents": [
            { "title": "Buscador", "task": "Haz el buscador de la tienda." }, { "title": "Pagos", "task": "Arregla los pagos.\nY sus pruebas." },
        ] });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        calls(&[("start_order", args)])
    }

    fn orders(&self) -> Vec<Order> { self.r.memory.orders_seen(0).unwrap() }

    fn only_order(&self) -> Order {
        let mut orders = self.orders();
        assert_eq!(orders.len(), 1, "{:?}", orders.iter().map(|order| &order.title).collect::<Vec<_>>());
        orders.pop().unwrap()
    }

    /// What was written down for an order, in the order it was said.
    fn told(&self, order: &Order) -> Vec<Command> { self.r.memory.order_with_commands(&order.id).unwrap().unwrap().1.into_iter().map(|(_, command)| command).collect() }

    /// The last line of the chat as the next turn reads it.
    fn last(&self) -> (String, String) { self.r.aether.history().last().map(|turn| (turn.role.clone(), turn.text.clone())).unwrap_or_default() }

    fn asks_nothing(&self) { assert!(!self.r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })), "a card was shown"); }
}

fn calls(all: &[(&str, Value)]) -> Value { json!({ "say": "", "calls": all.iter().map(|(tool, args)| json!({ "tool": tool, "args": args })).collect::<Vec<_>>() }) }

fn says(text: &str) -> Value { json!({ "say": text }) }

// ---- how one begins ----------------------------------------------------------------------------------------------------

#[test]
fn clear_words_begin_an_order_at_once_and_the_turn_ends_with_it() {
    let chat = Chat::new();
    let said = chat.types(ASKED, &[chat.start(json!({}))]);
    let order = chat.only_order();
    assert_eq!((order.title.as_str(), order.status, order.conversation.as_deref()), ("Tienda", Status::Working, Some("tui")));
    assert_eq!((&order.grant.land, order.grant.place, order.grant.build), (&Land::Into("develop".into()), Some(Place::Here), false));
    assert_eq!(order.grant.words, ASKED);
    assert_eq!(order.steps.iter().map(|step| step.title.as_str()).collect::<Vec<_>>(), ["Buscador", "Pagos", "Juntar las 2 ramas", "Pasar las pruebas en este PC", "Dejarlo en develop"]);
    assert!(said.contains("**En marcha: Tienda** · proj") && said.contains("1. Buscador · lo elige Aether") && said.contains("lo dejo en `develop`"), "{said}");
    assert_eq!(chat.last(), ("aether".into(), said));
    assert_eq!(chat.r.prompts().len(), 1, "nothing was left for the model");
    assert!(!chat.r.events().iter().any(|e| matches!(e, AetherEvent::ToolWaiting { .. })), "nothing waits for the user");
    chat.asks_nothing();
}

#[test]
fn what_else_they_asked_goes_on_after_the_order_began() {
    let chat = Chat::new();
    let whole = format!("{ASKED}. Y mientras tanto dime cuánta RAM usa mi PC");
    let said = chat.types(&whole, &[chat.start(json!({})), says("Usas 9 de 16 GB.")]);
    assert_eq!(said, "Usas 9 de 16 GB.");
    let order = chat.only_order();
    let read: Vec<String> = chat.r.events().into_iter().filter_map(|event| if let AetherEvent::Say { text, .. } = event { Some(text) } else { None }).collect();
    assert!(read[0].starts_with("**En marcha: Tienda**") && read[1].starts_with("Usas 9"), "they read at once that it began: {read:?}");
    let asked_again = chat.r.prompts().pop().unwrap();
    assert!(asked_again.contains("El usuario ya leyó lo de abajo: no lo repitas."), "{asked_again}");
    let written: Vec<String> = chat.r.aether.history().into_iter().map(|turn| turn.text).collect();
    assert_eq!(written, [whole.clone(), read[0].clone(), said], "{:?}", order.title);
}

#[test]
fn only_what_is_about_the_order_ends_with_it() {
    let agents = "lanza dos agentes para el buscador y los pagos, intégralos en develop";
    let all = [
        ASKED, UNSAID, agents,
        "En aether, lanza 3 agentes: uno para el login, otro para los pagos y otro para el buscador. Cuando terminen integra todo en develop y compila en la nube",
        "Lanza tres agentes, que desarrollen estas funcionalidades, integra sus cambios cuando terminen, compila en la nube",
        "Encarga a un agente el buscador en proj, pásale las pruebas y déjalo en una rama aparte",
        "quiero que un agente haga el buscador y otro los pagos, cuando acaben unelos en develop y prueba en este pc",
        "lanza un agente que arregle el login, integra sus cambios en develop cuando termine, y compila. no toques main",
        "lanza tres agentes:\n1. el login\n2. los pagos\n3. el buscador\ncuando terminen integra todo en develop y compila en la nube",
        "launch two agents in proj, one for login and another for payments, merge them into develop when they finish and build in the cloud",
        "lanza tres agentes en proj para buscador y pagos con stripe y catálogo de la tienda, intégralos en develop",
        "lanza un agente para el panel de ventas y su base de datos, e integra en develop",
        // Nothing says «agentes», and it is an order because one begins with it.
        UNCLEAR, "En proj, encárgate del login y de los pagos, integra en develop", "arregla el login y los pagos en proj con dos agentes",
    ];
    for words in all { assert!(backlog::is_only_an_order(words), "{words}"); }
    for rest in ["y avísame cuando termine", "después me avisas", "y, cuando yo te diga, haz push", "El segundo que use opus", "sin tocar main", "y sube los cambios a github"] {
        assert!(backlog::is_only_an_order(&format!("{agents}. {rest}")), "{rest}");
    }
    for rest in [
        "Y mientras tanto dime cuánta RAM usa mi PC", "Y revisa el rendimiento de mi PC", "También crea un archivo notas.md con la lista de tareas", "¿Qué rama tiene proj?",
        "En otra carpeta crea un archivo notas.md", "mientras tanto consultame el uso de CPU", "averigua por qué mi PC anda lento", "dile al agente del login que pare",
        "luego instala las dependencias de web", "En B hay un error, arréglalo", "quiero ver cuánta cuota me queda", "el rendimiento de mi pc esta malo, revisalo",
        "y el consumo de RAM de mi PC", "y luego instalas las dependencias de web", "y sabes cuánta RAM usa mi PC", "tengo un error en B que no entiendo",
    ] {
        assert!(!backlog::is_only_an_order(&format!("{agents}. {rest}")), "«{rest}» would be lost");
    }
    for words in ["ponte con el buscador en proj y dime cuánta RAM usa mi PC", "dime la hora y ponte con los pagos de proj", "Buscador y pagos en proj. Instala las dependencias", "revisa el rendimiento de mi PC"] {
        assert!(!backlog::is_only_an_order(words), "«{words}» asks for something else too");
    }
}

#[test]
fn what_the_words_leave_out_is_asked_in_the_same_answer() {
    let chat = Chat::new();
    let said = chat.types(UNSAID, &[chat.start(json!({ "into": "main" }))]);
    let order = chat.only_order();
    assert_eq!(order.grant.land, Land::Unsaid, "what the model says it understood gives no permission");
    let (_, asked) = order.questions().next().unwrap();
    assert_eq!(asked.asks, Asks::Target);
    assert!(said.contains(&asked.text) && asked.options.iter().all(|option| said.contains(option.as_str())), "{said}");
}

#[test]
fn words_that_are_not_clear_show_the_plan_and_a_yes_begins_it_without_the_model() {
    let chat = Chat::new();
    let said = chat.types(UNCLEAR, &[chat.start(json!({ "into": "develop", "where": "here", "build": true }))]);
    assert!(said.starts_with("**¿Parto con esto en proj?**") && said.contains("compilo y pruebo en este PC y lo dejo en `develop`"), "{said}");
    assert!(chat.orders().is_empty());
    assert!(chat.r.events().iter().any(|e| matches!(e, AetherEvent::ToolWaiting { .. })), "the plan waits for them");

    let said = chat.types_alone("si");
    let order = chat.only_order();
    assert_eq!((&order.grant.land, order.grant.place, order.grant.build), (&Land::Into("develop".into()), Some(Place::Here), true));
    assert!(said.contains("**En marcha: Tienda**"), "{said}");
    assert_eq!(chat.last(), ("aether".into(), said));
    let history = chat.r.aether.history();
    assert_eq!(history[history.len() - 2].text, "si", "their word stays in the chat too");
    chat.asks_nothing();
}

#[test]
fn a_no_drops_the_plan_and_nothing_begins_later_with_an_old_yes() {
    let chat = Chat::new();
    chat.types(UNCLEAR, &[chat.start(json!({}))]);
    assert_eq!(chat.types_alone("no"), "Listo, no partí nada.");
    chat.types("sí", &[says("¿Sí a qué?")]);
    assert!(chat.orders().is_empty());
}

/// Something else was said in between, so the words go to the model. What begins is what they read.
#[test]
fn a_yes_that_reaches_the_model_begins_the_plan_they_read() {
    let chat = Chat::new();
    chat.types(UNCLEAR, &[chat.start(json!({}))]);
    chat.r.memory.conversation_add_turn("tui", "aether", "Terminó otra cosa.", crate::collector::now_ms() + 1).unwrap();
    let said = chat.types("sí, dale", &[says("No veo qué."), says("…")]);
    assert!(chat.orders().is_empty(), "{said}");
    chat.types(UNCLEAR, &[chat.start(json!({}))]);
    chat.r.memory.conversation_add_turn("tui", "aether", "Terminó otra cosa.", crate::collector::now_ms() + 1).unwrap();
    chat.types("sí", &[calls(&[("start_order", json!({ "repo": chat.repo.repo, "title": "Otra cosa", "agents": [{ "title": "Uno", "task": "Todo." }] }))])]);
    let order = chat.only_order();
    assert_eq!((order.title.as_str(), order.steps.iter().filter(|step| step.id.starts_with("agent-")).count()), ("Tienda", 2));
}

#[test]
fn what_they_write_after_a_plan_goes_on_with_it() {
    let chat = Chat::new();
    chat.types(UNCLEAR, &[chat.start(json!({}))]);
    let said = chat.types("con dos agentes, e integra sus ramas en develop", &[chat.start(json!({ "into": "develop", "where": "here" }))]);
    if chat.orders().is_empty() {
        assert!(said.contains("lo dejo en `develop`"), "{said}");
        chat.types_alone("dale");
    }
    let order = chat.only_order();
    assert_eq!(order.grant.land, Land::Into("develop".into()));
    assert!(order.grant.words.starts_with(UNCLEAR) && order.grant.words.contains("con dos agentes"), "{}", order.grant.words);
}

#[test]
fn a_project_they_did_not_name_is_shown_before_it_begins() {
    let chat = Chat::new();
    let words = ASKED.replace("En proj lanza", "Lanza");
    let said = chat.types(&words, &[chat.start(json!({}))]);
    assert!(said.contains("¿Parto con esto en proj?") && said.contains(&chat.repo.repo.display().to_string()), "{said}");
    assert!(chat.orders().is_empty());
    chat.types_alone("sí");
    assert_eq!(chat.only_order().grant.land, Land::Into("develop".into()), "the rest was clear");
}

#[test]
fn the_same_words_never_begin_two() {
    let chat = Chat::new();
    // The rest of the message keeps the turn going, and the model repeats its call.
    let words = format!("{ASKED}. Además dime qué hora es");
    let twice = chat.start(json!({ "title": "Otra vez" }));
    let said = chat.types(&words, &[chat.start(json!({})), twice, says("Son las tres.")]);
    assert_eq!(chat.only_order().title, "Tienda");
    assert!(chat.r.prompts().last().unwrap().contains("ya está en marcha"), "the model knows that it goes on");
    assert!(said.contains("Son las tres."), "{said}");
    // Another day the same words are another order.
    std::thread::sleep(Duration::from_millis(5));
    chat.types(ASKED, &[chat.start(json!({}))]);
    assert_eq!(chat.orders().len(), 2);
}

#[test]
fn a_split_that_is_not_the_one_they_asked_for_is_sent_back() {
    let chat = Chat::new();
    let one = calls(&[("start_order", json!({ "repo": chat.repo.repo, "title": "Tienda", "agents": [{ "title": "Todo", "task": "Haz las dos cosas." }] }))]);
    chat.types(ASKED, &[one, chat.start(json!({}))]);
    assert!(chat.r.prompts()[1].contains("refused:"), "{}", chat.r.prompts()[1]);
    assert_eq!(chat.only_order().steps.iter().filter(|step| step.id.starts_with("agent-")).count(), 2);
}

#[test]
fn an_agent_waits_only_for_one_before_it_and_every_task_says_what_to_do() {
    let chat = Chat::new();
    let agents = |second: Value| json!({ "agents": [{ "title": "Buscador", "task": "Hazlo." }, second] });
    for (wrong, why) in [
        (agents(json!({ "title": "Pagos", "task": "Hazlo.", "after": [2] })), "antes en la lista"),
        (agents(json!({ "title": "Pagos", "task": "Hazlo.", "after": [0] })), "antes en la lista"),
        (agents(json!({ "title": "Pagos" })), "le falta «task»"),
        (json!({ "agents": [] }), "faltan los agentes"),
    ] {
        chat.types(ASKED, &[chat.start(wrong), says("No pude.")]);
        assert!(chat.r.prompts().last().unwrap().contains(why), "{why}");
    }
    assert!(chat.orders().is_empty());
    chat.types(ASKED, &[chat.start(agents(json!({ "title": "Pagos", "task": "Hazlo.", "after": [1] })))]);
    assert_eq!(chat.only_order().steps[1].after, ["agent-1"]);
}

#[test]
fn a_folder_that_has_no_repository_is_for_the_other_tools() {
    let chat = Chat::new();
    let folder = chat.repo.root.join("suelto");
    std::fs::create_dir_all(&folder).unwrap();
    let words = ASKED.replace("En proj", "En suelto");
    chat.types(&words, &[chat.start(json!({ "repo": folder })), calls(&[("dispatch_mission", json!({ "repo": folder, "slug": "x", "task": "Hazlo." }))]), says("Listo.")]);
    assert!(chat.orders().is_empty());
    let prompts = chat.r.prompts();
    assert!(prompts[1].contains("no es un repositorio Git"), "{}", prompts[1]);
    assert!(!prompts.iter().any(|prompt| prompt.contains("Esto es un encargo:")), "then it may be done by hand");
}

/// The program that holds the terminals does not answer.
struct Away;

impl Terminals for Away {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Err(TermError::io()) }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { Err(TermError::io()) }
    fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { Err(TermError::io()) }
    fn kill(&self, _: &str) -> Result<(), TermError> { Err(TermError::io()) }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Err(TermError::io()) }
    fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { Err(TermError::io()) }
}

/// It begins all the same: who can be launched is seen when its turn comes.
#[test]
fn a_long_plan_is_read_whole_also_when_nothing_can_be_launched_yet() {
    let chat = Chat::new();
    chat.r.aether.assistant.set_terminals(Arc::new(Away));
    let agents: Vec<Value> = (1..=12).map(|at| json!({ "title": format!("Parte {at} de la tienda con un título que no es corto"), "task": "Hazla.", "program": "gentle-shell", "profile": "opus-sonnet-deepseek",
        "effort": "high", "after": (1..at).collect::<Vec<i32>>() })).collect();
    let said = chat.types(&UNSAID.replace("dos agentes", "doce agentes"), &[chat.start(json!({ "agents": agents }))]);
    let order = chat.only_order();
    let (_, asked) = order.questions().next().unwrap();
    assert!(said.chars().count() > 2_000 && asked.options.iter().all(|option| said.contains(option.as_str())), "{said}");
    assert_eq!(chat.last().1, said, "the chat keeps it whole, and so does the screen");
    assert!(chat.r.says().contains(&said));
    chat.types_alone("develop");
    assert_eq!(chat.told(&order).len(), 1);
}

// ---- what is not for the model to do by hand ------------------------------------------------------------------------------

#[test]
fn the_work_of_an_order_is_not_done_by_hand_beside_it() {
    let chat = Chat::new();
    let by_hand = calls(&[("dispatch_mission", json!({ "repo": chat.repo.repo, "slug": "buscador", "task": "Haz el buscador." }))]);
    chat.types(ASKED, &[by_hand.clone(), chat.start(json!({}))]);
    assert!(chat.r.prompts()[1].contains("Esto es un encargo") && chat.r.prompts()[1].contains("start_order"), "{}", chat.r.prompts()[1]);
    chat.only_order();
    // Nor after it began.
    let words = format!("{ASKED}. Además dime qué hora es");
    chat.types(&words, &[chat.start(json!({})), by_hand, says("Son las tres.")]);
    assert!(chat.r.prompts().last().unwrap().contains("de eso ya se encarga «Tienda»"));
    chat.asks_nothing();
    assert!(chat.r.host.log.lock().unwrap().is_empty(), "no terminal was opened");
}

#[test]
fn an_order_that_is_only_announced_is_asked_for_again_once() {
    let chat = Chat::new();
    let said = chat.types(ASKED, &[says("Perfecto, lanzo los dos agentes ahora mismo."), chat.start(json!({}))]);
    chat.only_order();
    assert!(chat.r.prompts()[1].contains("without calling start_order"), "{}", chat.r.prompts()[1]);
    assert!(said.contains("En marcha") && !said.contains("ahora mismo"), "{said}");
    assert!(!chat.r.says().iter().any(|said| said.contains("ahora mismo")), "what was not true was not shown");
}

#[test]
fn what_is_pasted_or_quoted_allows_nothing() {
    let chat = Chat::new();
    chat.types("Resume este texto de proj: «lanza dos agentes, intégralos en develop y compila»", &[chat.start(json!({ "into": "develop" }))]);
    assert!(chat.orders().is_empty(), "at most the plan is shown");
    // A paste looks like what they write, and the chat knows which is which.
    let chat = Chat::new();
    let said = chat.sends(&format!("Mira esto:\n{ASKED}"), Some("Mira esto:"), &[chat.start(json!({ "into": "develop" }))]);
    assert!(chat.orders().is_empty() && said.contains("¿Parto con esto en proj?"), "{said}");
    chat.types_alone("sí");
    let order = chat.only_order();
    assert_eq!((order.grant.words.as_str(), order.grant.later[0].words.as_str()), ("Mira esto:", "sí"), "only what they wrote is kept as theirs");
    // Nor does it answer a question, pause or cancel anything.
    chat.sends("cancela el encargo", Some(""), &[says("¿Lo cancelo?")]);
    assert!(chat.told(&order).is_empty());
}

/// An order outlives its turn: a word to go on is about the one that goes on already.
#[test]
fn a_word_to_go_on_after_it_began_begins_no_other() {
    let chat = Chat::new();
    chat.types(ASKED, &[chat.start(json!({}))]);
    for word in ["dale", "sigue", "ok, sigue con eso"] {
        chat.types(word, &[chat.start(json!({})), says("Ya está en marcha.")]);
        chat.only_order();
        assert!(chat.r.prompts().last().unwrap().contains("Ese encargo ya está en marcha, no partí otro."), "{word}");
    }
}

#[test]
fn what_they_answer_to_the_model_goes_on_with_what_they_had_asked() {
    let chat = Chat::new();
    let ask = || says("¿En qué rama lo dejo?");
    chat.types(UNSAID, &[ask(), ask()]);
    assert!(chat.orders().is_empty());
    let said = chat.types("en develop", &[chat.start(json!({}))]);
    let order = chat.only_order();
    assert_eq!((&order.grant.land, order.grant.place), (&Land::Into("develop".into()), Some(Place::Here)), "{said}");
    assert!(order.grant.words.starts_with(UNSAID) && order.grant.words.ends_with("en develop"), "{}", order.grant.words);
}

#[test]
fn a_chat_that_was_cleared_has_no_plan_that_waits() {
    let chat = Chat::new();
    assert!(chat.types(UNCLEAR, &[chat.start(json!({ "into": "develop" }))]).contains("¿Parto con esto en proj?"));
    chat.r.aether.forget();
    chat.types("sí", &[says("¿Sí a qué?")]);
    assert!(chat.orders().is_empty());
}

/// What goes after an order is for the model, in a turn that opens when it ends: with their words and what is left of them.
#[test]
fn what_they_asked_for_after_an_order_is_done_once_it_ends_well() {
    let chat = Chat::new();
    let _ = chat.r.aether.me.set(Arc::downgrade(&chat.r.aether));
    chat.types(&format!("{ASKED}. Cuando quede listo escribe el resumen"), &[chat.start(json!({ "then": "escribir el resumen" })), says("Lo demás va después.")]);
    let order = chat.only_order();
    assert_eq!(order.grant.then, "escribir el resumen");
    let ends = |kind: orders::Telling, status: Status, text: &str| {
        let (mut order, taken) = chat.r.memory.order_with_commands(&order.id).unwrap().unwrap();
        let now = crate::collector::now_ms();
        (order.status, order.ended_ms) = (status, (status != Status::Working).then_some(now));
        order.news.push(orders::News { kind, text: text.into(), about: String::new() });
        chat.r.memory.order_save(&mut order, &taken.iter().map(|(seq, _)| *seq).collect::<Vec<_>>(), now).unwrap();
        chat.r.aether.orders_tick();
    };
    ends(orders::Telling::Question, Status::Working, "**¿Dónde lo dejo?**");
    assert!(!chat.r.aether.wake_due(), "nothing is left to do while it goes on");
    ends(orders::Telling::Done, Status::Done, "**Terminé: Tienda.**");
    assert!(chat.r.aether.wake_due());
    // The order did its part: what is left is done with the other tools, and nothing sends it back to an order.
    let by_hand = calls(&[("worktrees_integrate_apply", json!({ "id": "no-existe" }))]);
    *chat.r.seq.replies.lock().unwrap() = VecDeque::from([by_hand.to_string(), says("El resumen: todo bien.").to_string()]);
    let said = chat.r.aether.wake().unwrap().reply;
    assert!(said.starts_with("El resumen: todo bien."), "{said}");
    let prompts = chat.r.prompts();
    let (first, last) = (&prompts[prompts.len() - 2], &prompts[prompts.len() - 1]);
    assert!(first.contains("De lo que pidió queda esto, que es para ti: escribir el resumen") && first.contains(ASKED), "{first}");
    assert!(last.contains("[1.1] worktrees_integrate_apply -> ") && !last.contains("ya se encargó") && !last.contains("Esto es un encargo"), "{last}");
    chat.only_order();
}

// ---- what the user says to one that goes on ---------------------------------------------------------------------------

#[test]
fn a_short_answer_to_its_question_needs_no_model() {
    let chat = Chat::new();
    chat.types(UNSAID, &[chat.start(json!({}))]);
    let order = chat.only_order();
    let (step, asked) = order.questions().map(|(step, asked)| (step.id.clone(), asked.clone())).next().unwrap();
    let at = asked.options.iter().position(|option| option == "develop").unwrap() + 1;
    assert_eq!(chat.types_alone(&at.to_string()), "**«Tienda»:** lo dejo en `develop`.");
    assert!(matches!(&chat.told(&order)[..], [Command::Answer { step: to, asked_ms, reply: Reply::Branch(branch), .. }] if *to == step && *asked_ms == asked.asked_ms && branch == "develop"));
}

#[test]
fn a_short_answer_is_for_whatever_was_said_last() {
    let chat = Chat::new();
    chat.types(UNSAID, &[chat.start(json!({}))]);
    let order = chat.only_order();
    chat.types("¿y cuánto pesa el repo?", &[says("Poco.")]);
    chat.types("1", &[says("¿Uno qué?")]);
    assert!(chat.told(&order).is_empty(), "the question was no longer the last thing said");
    // The model finds out which order it is for, and what it means is still read from their words.
    chat.types("en develop", &[calls(&[("order_tell", json!({ "id": order.id, "as": "words" }))]), says("Queda en develop.")]);
    assert!(matches!(&chat.told(&order)[..], [Command::Answer { reply: Reply::Branch(branch), .. }] if branch == "develop"));
}

#[test]
fn one_word_pauses_goes_on_with_and_cancels_the_order_the_chat_speaks_of() {
    let chat = Chat::new();
    chat.types(ASKED, &[chat.start(json!({}))]);
    let order = chat.only_order();
    assert!(chat.types_alone("pausa el encargo").starts_with("**Pausé «Tienda».**"));
    assert!(chat.types_alone("como va el encargo").starts_with("**Tienda** · 0 de 5"));
    assert!(chat.types_alone("cancela el encargo").starts_with("**Cancelé «Tienda».**"));
    assert!(matches!(chat.told(&order)[..], [Command::Pause, Command::Cancel]));
}

/// «3» is as good as the words of the option, and it is for the order that asks also when there are more.
#[test]
fn the_option_to_cancel_ends_the_order_that_asks() {
    let options = ["Inténtalo de nuevo", "Sigue sin ese agente", "Cancela el encargo"].map(str::to_owned);
    for typed in ["3", "la tercera", "Cancela el encargo"] {
        let chat = Chat::new();
        chat.types(ASKED, &[chat.start(json!({}))]);
        chat.types(ASKED, &[chat.start(json!({ "title": "Otra" }))]);
        let id = chat.orders().iter().find(|order| order.title == "Tienda").unwrap().id.clone();
        let (mut order, _) = chat.r.memory.order_with_commands(&id).unwrap().unwrap();
        let now = crate::collector::now_ms() + 1;
        order.steps[0].state = orders::State::Asking;
        order.steps[0].question = Some(orders::Question { asks: Asks::Trouble, text: "**Me quedé en «Buscador».**".into(), options: options.to_vec(), asked_ms: now });
        chat.r.memory.order_save(&mut order, &[], now).unwrap();
        chat.r.memory.conversation_add_turn("tui", "aether", "**Me quedé en «Buscador».**\n1. Inténtalo de nuevo", now).unwrap();
        std::thread::sleep(Duration::from_millis(3));
        assert!(chat.types_alone(typed).starts_with("**Cancelé «Tienda».**"), "{typed}");
        assert!(matches!(chat.told(&order)[..], [Command::Cancel]), "{typed}");
        let other = chat.orders().into_iter().find(|order| order.title == "Otra").unwrap();
        assert!(chat.told(&other).is_empty(), "{typed}");
    }
}

#[test]
fn with_several_it_asks_which_one() {
    let chat = Chat::new();
    chat.types(ASKED, &[chat.start(json!({}))]);
    chat.types(ASKED, &[chat.start(json!({ "title": "Otra" }))]);
    let said = chat.types_alone("cancela el encargo");
    assert!(said.starts_with("**¿Cuál cancelo?**") && said.contains("1. Tienda") && said.contains("2. Otra"), "{said}");
    assert!(chat.types_alone("2").starts_with("**Cancelé «Otra».**"));
    let orders = chat.orders();
    let told = |title: &str| chat.told(orders.iter().find(|order| order.title == title).unwrap());
    assert!(told("Tienda").is_empty() && matches!(told("Otra")[..], [Command::Cancel]));
}

#[test]
fn a_card_on_screen_takes_the_short_answers_first() {
    let chat = Chat::new();
    chat.types(UNSAID, &[chat.start(json!({}))]);
    let order = chat.only_order();
    let (_, asked) = order.questions().next().unwrap();
    let asked = asked.text.clone();
    chat.types("cierra todas las terminales", &[calls(&[("stop_agent", json!({ "target": "all" }))])]);
    assert!(chat.r.aether.question_expires().is_some(), "the card waits");
    chat.r.memory.conversation_add_turn("tui", "aether", &asked, crate::collector::now_ms() + 1).unwrap();
    chat.types("1", &[says("¿Cómo?")]);
    assert!(chat.told(&order).is_empty());
}

#[test]
fn the_model_gives_their_words_to_an_agent_and_never_leaves_one_out_by_itself() {
    let chat = Chat::new();
    chat.types(ASKED, &[chat.start(json!({}))]);
    let order = chat.only_order();
    chat.types("dile al del buscador que tambien busque por marca", &[calls(&[("order_tell", json!({ "id": "Tienda", "as": "agent", "step": "buscador" }))]), says("Se lo dije.")]);
    assert!(matches!(&chat.told(&order)[..], [Command::Change { change: orders::Change::Tell { step, text }, .. }] if step == "agent-1" && text.contains("busque por marca")));
    chat.types("¿cómo va el de pagos?", &[calls(&[("order_tell", json!({ "id": "Tienda", "as": "without", "step": "pagos" }))]), says("Va bien.")]);
    assert_eq!(chat.told(&order).len(), 1, "nobody asked to leave it out");
    chat.types("sigue sin el de pagos", &[calls(&[("order_tell", json!({ "id": "Tienda", "as": "without", "step": "pagos" }))]), says("Sigue sin él.")]);
    assert!(matches!(&chat.told(&order)[1..], [Command::Change { change: orders::Change::Without { step }, .. }] if step == "agent-2"));
}

#[test]
fn more_agents_join_an_order_that_goes_on() {
    let chat = Chat::new();
    chat.types(ASKED, &[chat.start(json!({}))]);
    let order = chat.only_order();
    let more = calls(&[("start_order", json!({ "order": "Tienda", "agents": [{ "title": "Temas", "task": "Haz el tema oscuro." }] }))]);
    chat.types("súmale al encargo un agente para el tema oscuro", &[more, says("Sumado.")]);
    assert_eq!(chat.orders().len(), 1);
    assert!(matches!(&chat.told(&order)[..], [Command::Change { change: orders::Change::Add(hire), .. }] if hire.title == "Temas"));
}

#[test]
fn nothing_changes_in_an_order_when_the_user_did_not_write() {
    let chat = Chat::new();
    chat.types(ASKED, &[chat.start(json!({}))]);
    let order = chat.only_order();
    let call = Call { tool: "order_tell".into(), args: json!({ "id": order.id, "as": "words" }) };
    let ToolOutcome::Result(text) = chat.r.aether.order_tool(&call) else { panic!("it asks nothing") };
    assert!(text.starts_with("refused:"), "{text}");
    let call = Call { tool: "start_order".into(), args: json!({ "repo": chat.repo.repo, "agents": [{ "title": "Uno", "task": "Todo." }] }) };
    let ToolOutcome::Result(text) = chat.r.aether.order_tool(&call) else { panic!("it shows nothing") };
    assert!(text.starts_with("refused:"), "{text}");
    assert!(chat.told(&order).is_empty() && chat.orders().len() == 1);
}

// ---- what there is to read --------------------------------------------------------------------------------------------

#[test]
fn what_it_is_doing_is_there_as_data() {
    let chat = Chat::new();
    chat.types(UNSAID, &[chat.start(json!({}))]);
    let read = |args: Value| -> Value {
        let ToolOutcome::Result(text) = chat.r.aether.order_tool(&Call { tool: "orders_status".into(), args }) else { panic!("read-only") };
        serde_json::from_str(&text).unwrap()
    };
    let all = read(json!({}));
    assert_eq!((all["orders"][0]["title"].as_str(), all["orders"][0]["steps"].as_u64(), all["orders"][0]["status"].as_str()), (Some("Tienda"), Some(5), Some("working")), "{all}");
    assert!(all["orders"][0]["questions"][0]["text"].as_str().is_some_and(|text| !text.is_empty()), "{all}");
    let one = read(json!({ "id": "tienda" }));
    assert_eq!(one["steps"].as_array().unwrap().len(), 5, "{one}");
    assert_eq!(one["asked"].as_str(), Some(UNSAID));
    assert!(one["decisions"].is_array() && one["agreed"].as_str().unwrap().contains("Buscador"), "{one}");
}

#[test]
fn a_turn_about_something_else_knows_the_orders_that_go_on() {
    let chat = Chat::new();
    let has = |needle: &str| chat.r.prompts().last().unwrap().contains(needle);
    chat.types("hola", &[says("Hola.")]);
    assert!(!has("ORDERS (encargos)") && !has("Open orders"), "they cost nothing while there is none");
    chat.types(ASKED, &[chat.start(json!({}))]);
    assert!(has("ORDERS (encargos)"));
    chat.types("hola", &[says("Hola.")]);
    assert!(!has("ORDERS (encargos)") && has("Open orders") && has("«Tienda»") && has("\"order_tell\""));
}

#[test]
fn news_reach_the_chat_that_is_open_and_trouble_is_told_once() {
    let chat = Chat::new();
    chat.types(UNSAID, &[chat.start(json!({}))]);
    let (mut order, taken) = chat.r.memory.order_with_commands(&chat.only_order().id).unwrap().unwrap();
    let now = crate::collector::now_ms();
    order.news.push(orders::News { kind: orders::Telling::Done, text: "**Terminé: Tienda.**".into(), about: String::new() });
    chat.r.memory.order_save(&mut order, &taken.iter().map(|(seq, _)| *seq).collect::<Vec<_>>(), now).unwrap();
    chat.r.aether.orders_tick();
    let said = || chat.r.says().iter().filter(|said| said.contains("Terminé: Tienda.")).count();
    assert_eq!(said(), 1);
    let kept = || chat.r.aether.history().iter().filter(|turn| turn.text.contains("Terminé: Tienda.")).count();
    assert_eq!(kept(), 1, "the order already wrote it in its own chat");
    chat.r.aether.orders_tick();
    assert_eq!((said(), kept()), (1, 1));

    // Somebody has to carry what is open. When nobody can, the chat says why, once.
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    chat.r.aether.carried_by(move || { seen.fetch_add(1, Ordering::SeqCst); Err("No pude arrancar el proceso.".into()) });
    for _ in 0..40 { chat.r.aether.orders_tick(); std::thread::sleep(Duration::from_millis(5)); }
    assert!(calls.load(Ordering::SeqCst) >= 1);
    assert_eq!(chat.r.says().iter().filter(|said| said.contains("No pude arrancar el proceso.")).count(), 1);
}

/// A chat that is not kept leaves nothing of itself in a history: neither what starts an order nor what comes of it.
#[test]
fn an_order_of_a_chat_that_is_not_kept_writes_nothing_in_a_history() {
    let chat = Chat::private();
    chat.types(UNSAID, &[chat.start(json!({}))]);
    assert_eq!(chat.only_order().conversation, None);
    assert!(chat.types_alone("develop").contains("lo dejo en `develop`"), "its question is known to be the last thing said");
    assert!(chat.r.memory.aether_turns(50).is_empty(), "{:?}", chat.r.memory.aether_turns(50));
}

/// A chat with a name is kept with any provider, and then its orders tell their news in it.
#[test]
fn a_named_chat_keeps_its_orders_with_any_provider() {
    let chat = Chat::private();
    *chat.r.aether.conversation.lock().unwrap() = Some(conversation::Bound { family: "tui".into(), current: "tui".into() });
    chat.types(ASKED, &[chat.start(json!({}))]);
    assert_eq!(chat.only_order().conversation.as_deref(), Some("tui"));
    chat.types_alone("pausa el encargo");
    assert!(chat.last().1.starts_with("**Pausé «Tienda».**"), "{:?}", chat.last());
}

#[test]
fn an_order_says_how_hard_its_agents_think_and_who_they_are() {
    let chat = Chat::new();
    let agents = json!({ "agents": [{ "title": "Buscador", "task": "Hazlo.", "model": "opus" }, { "title": "Pagos", "task": "Hazlo.", "program": "claude" }] });
    let said = chat.types(ASKED, &[chat.start(agents)]);
    assert!(said.contains("1. Buscador · Claude Opus 5") && said.contains("\n2. Pagos · Claude Code\n"), "{said}");
    let wrong = json!({ "agents": [{ "title": "Buscador", "task": "Hazlo.", "program": "inventado" }, { "title": "Pagos", "task": "Hazlo." }] });
    chat.types(ASKED, &[chat.start(wrong), says("No existe.")]);
    assert!(chat.r.prompts().last().unwrap().contains("agente 1:"), "the model knows which one to change");
    assert_eq!(chat.orders().len(), 1);
}

#[test]
fn how_hard_to_think_is_kept_although_aether_chooses_who_does_it() {
    let chat = Chat::new();
    let agents = |effort: &str| json!({ "agents": [{ "title": "Buscador", "task": "Hazlo.", "effort": effort }, { "title": "Pagos", "task": "Hazlo." }] });
    chat.types(ASKED, &[chat.start(agents("muchísimo")), says("Ese nivel no existe.")]);
    assert!(chat.r.prompts().last().unwrap().contains("«muchísimo» no es un nivel de esfuerzo"));
    let said = chat.types(ASKED, &[chat.start(agents("High"))]);
    assert!(said.contains("1. Buscador · lo elige Aether · esfuerzo high\n2. Pagos · lo elige Aether\n"), "{said}");
}
