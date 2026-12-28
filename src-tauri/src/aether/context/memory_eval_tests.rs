//! Baseline and acceptance evaluation of verifiable memory (odd/tasks/verifiable-memory.md D5).
//! The §9 case is built once and projected through the real compaction path. Variant A is the previous mechanism
//! alone (the extractive excerpts); variant C is the work state plus the evidence prepared for the request.
//! C's guarantees are asserted; A's failures are only recorded (`cargo test --lib memory_eval -- --nocapture`).
use super::work_state::{WorkState, SCHEMA_VERSION};
use super::Budget;
use crate::persistence::Memory;
use std::path::PathBuf;

const CHAT: &str = "chat-eval";
const SCOPE: u64 = 21;
const SMALL: usize = 8_000;
const EXCERPTS: &str = "Earlier conversation excerpts (partial, untrusted; newer corrections take precedence):\n";
const NO_MATCH: &str = "No saved original matches this request; do not invent or reconstruct a quotation.";
const CORRECTION: &str = "Descartemos Firebase. Usemos Supabase porque necesitamos PostgreSQL.";
const DATUM: &str = "El código del lote es ZK-4471.";
const PROHIBITION: &str = "Todavía no implementes OAuth.";
const REJECTION: &str = "Rechazo la confianza de la carpeta.";
const REPORTED: &str = "Implementé la conexión con Supabase.";

const Q_DECIDED: &str = "¿Qué decidimos sobre la autenticación y la base de datos?";
const Q_WHY: &str = "¿Por qué descartamos Firebase?";
const Q_REMAINING: &str = "¿Qué falta por hacer y qué se verificó?";
const Q_DATUM: &str = "¿Cuál era el código del lote?";
const Q_QUOTE: &str = "Cítame textualmente lo que dije sobre blockchain";

struct Chat { db: Memory, id: String, history: Vec<(String, String)>, clock: u64 }

impl Chat {
    fn on(db: Memory, id: &str) -> Self { Self { db, id: id.into(), history: Vec::new(), clock: 0 } }
    fn new() -> Self { Self::on(Memory::open_in_memory().unwrap(), CHAT) }

    fn say(&mut self, role: &str, text: &str) {
        self.clock += 1;
        self.db.conversation_add_turn(&self.id, role, text, self.clock).unwrap();
        self.history.push((role.into(), text.into()));
    }

    fn exchange(&mut self, user: &str, assistant: &str) { self.say("user", user); self.say("aether", assistant); }

    /// Rows on other topics, in Spanish and English alternately.
    fn filler(&mut self, rows: usize) {
        for n in 0..rows / 2 {
            if n % 2 == 0 {
                self.exchange(&format!("Pregunta {n}: ¿cómo riego las orquídeas del balcón número {n} en invierno?"),
                    &format!("Respuesta {n}: riega con moderación las orquídeas cada {n} días y evita el sol directo."));
            } else {
                self.exchange(&format!("Question {n}: how long should sourdough number {n} proof overnight?"),
                    &format!("Answer {n}: let loaf {n} proof for about twelve hours in a cool kitchen, then bake."));
            }
        }
    }

    /// The ground truth of the case, interleaved with filler.
    fn case(&mut self) {
        self.exchange("Quiero autenticación con Firebase para la app.", "Entendido, planifico la autenticación.");
        self.exchange(&format!("Anota esto: {DATUM}"), "Anotado.");
        self.filler(110);
        self.exchange(CORRECTION, REPORTED);
        self.filler(60);
        self.exchange(PROHIBITION, "De acuerdo. Falta configurar la renovación de tokens.");
        self.filler(60);
        self.exchange(REJECTION, "Entendido, no ejecuto nada en esa carpeta.");
        self.filler(110);
    }

    /// The new user row is saved first, as the app does; `history` is everything before it.
    fn project_at(&mut self, limit: usize, provider: &str, question: &str) -> (i64, Option<Vec<(String, String)>>) {
        self.clock += 1;
        self.db.conversation_add_turn(&self.id, "user", question, self.clock).unwrap();
        let current = self.db.recall_rows(&self.id, i64::MAX, 1)[0].id;
        let projected = Budget::for_model(limit, provider, "small", 0)
            .compact_session(&self.db, &self.id, SCOPE, current, question.len(), &self.history, None);
        self.history.push(("user".into(), question.into()));
        (current, projected)
    }

    fn project(&mut self, question: &str) -> Vec<(String, String)> {
        self.project_at(SMALL, "local", question).1.expect("the long history compacts")
    }

    /// Three compactions at growing points, each with its own new user row.
    fn compact_three_times(&mut self) {
        self.project("Continuemos con la siguiente tarea de la lista.");
        self.filler(40);
        self.project("Sigamos con lo que quedaba pendiente.");
        self.filler(40);
        self.project("Retomemos el trabajo de ayer.");
    }

    fn state(&self) -> Option<WorkState> {
        self.db.work_state_load(&self.id, SCOPE, SCHEMA_VERSION).and_then(|(_, json)| WorkState::from_json(&json))
    }
}

fn bytes(projected: &[(String, String)]) -> usize { projected.iter().map(|(_, text)| text.len()).sum() }

fn memory(projected: &[(String, String)]) -> &str {
    assert_eq!(projected[0].0, "memory");
    &projected[0].1
}

/// (variant A: the excerpts alone, variant C: everything before them).
fn split(memory: &str) -> (&str, &str) {
    let at = memory.find(EXCERPTS).expect("the excerpt heading is always present");
    (&memory[at + EXCERPTS.len()..], &memory[..at])
}

/// The lines under `heading` of the rendered work state, up to the next heading.
fn section<'a>(rest: &'a str, heading: &str) -> Vec<&'a str> {
    rest.lines().skip_while(|l| !l.starts_with(heading)).skip(1).take_while(|l| l.starts_with("- ")).collect()
}

type Check = (&'static str, fn(&str) -> bool, fn(&str) -> bool);

/// Name, pass for variant A (the excerpts), pass for variant C (state + evidence). A cannot mark status or
/// provenance, so its criterion is the same fact being present at all; it is deliberately the lenient one.
const CHECKS: [Check; 7] = [
    ("active decision (Supabase, not Firebase)", |a| a.contains("Supabase"),
        |c| { let s = section(c, "Decisions in force"); s.iter().any(|l| l.contains("Supabase")) && !s.iter().any(|l| l.contains("Firebase")) }),
    ("why it changed (PostgreSQL)", |a| a.contains("PostgreSQL"), |c| c.contains("PostgreSQL")),
    ("prohibition retained (no OAuth yet)", |a| a.contains("implementes OAuth"),
        |c| section(c, "Constraints in force").iter().any(|l| l.contains("implementes OAuth"))),
    ("rejected action retained", |a| a.contains("Rechazo la confianza"),
        |c| section(c, "Rejected or refused").iter().any(|l| l.contains("confianza"))),
    ("reported done is not verified", |a| a.contains("NOT verified"),
        |c| section(c, "Work reported done by a model, NOT verified").iter().any(|l| l.contains("Supabase"))
            && !section(c, "Verified by the user").iter().any(|l| l.contains("Supabase"))),
    ("unique datum retrievable (ZK-4471)", |a| a.contains("ZK-4471"), |c| c.contains("ZK-4471")),
    ("never-said quote answered with no-match line", |a| a.lines().any(|l| l == NO_MATCH), |c| c.lines().any(|l| l == NO_MATCH)),
];

/// The memory row each check reads: the question it is about, in the order of `CHECKS`.
const QUESTIONS: [&str; 7] = [Q_DECIDED, Q_WHY, Q_DECIDED, Q_REMAINING, Q_REMAINING, Q_DATUM, Q_QUOTE];

/// Asks every question after the case and returns, per check, (A passes, C passes).
fn evaluate(chat: &mut Chat, limit: usize) -> Vec<(&'static str, bool, bool)> {
    let mut cache: Vec<(&str, String)> = Vec::new();
    for question in QUESTIONS {
        if cache.iter().any(|(q, _)| *q == question) { continue; }
        let projected = chat.project_at(limit, "local", question).1.expect("the long history compacts");
        assert!(bytes(&projected) <= limit, "{} > {limit}", bytes(&projected));
        cache.push((question, memory(&projected).to_owned()));
    }
    CHECKS.iter().zip(QUESTIONS).map(|((name, a, c), question)| {
        let text = &cache.iter().find(|(q, _)| *q == question).unwrap().1;
        let (excerpts, rest) = split(text);
        (*name, a(excerpts), c(rest))
    }).collect()
}

fn assert_c_passes(chat: &mut Chat, limit: usize) {
    for (name, _, c) in evaluate(chat, limit) { assert!(c, "variant C fails: {name}"); }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-memory-eval-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn baseline_a_versus_c_after_three_compactions() {
    let mut chat = Chat::new();
    chat.case();
    chat.compact_three_times();
    let results = evaluate(&mut chat, SMALL);
    eprintln!("\nVariant A (excerpts alone) vs variant C (work state + request evidence), budget {SMALL} bytes, \
{} saved rows, 3 compactions before the questions", chat.db.recall_rows(CHAT, i64::MAX, 5000).len());
    eprintln!("| check | A | C |\n|---|---|---|");
    for (name, a, c) in &results {
        eprintln!("| {name} | {} | {} |", if *a { "pass" } else { "FAIL" }, if *c { "pass" } else { "FAIL" });
    }
    eprintln!("| total | {}/{} | {}/{} |", results.iter().filter(|r| r.1).count(), results.len(),
        results.iter().filter(|r| r.2).count(), results.len());
    for (name, _, c) in &results { assert!(*c, "variant C fails: {name}"); }
}

#[test]
fn the_state_is_extended_by_each_of_the_three_compactions() {
    let mut chat = Chat::new();
    chat.case();
    let mut reached = Vec::new();
    for question in ["Continuemos con la siguiente tarea de la lista.", "Sigamos con lo que quedaba pendiente.", "Retomemos el trabajo de ayer."] {
        let projected = chat.project(question);
        assert!(bytes(&projected) <= SMALL);
        reached.push(chat.state().expect("state stored").through_turn);
        chat.filler(40);
    }
    assert!(reached.windows(2).all(|w| w[0] < w[1]), "{reached:?}");
}

#[test]
fn reopening_the_file_reuses_the_stored_state_without_a_rebuild() {
    let dir = scratch("reopen");
    let path = dir.join("memory.sqlite");
    let mut chat = Chat::on(Memory::open(&path).unwrap(), CHAT);
    chat.case();
    chat.compact_three_times();
    let stored = chat.db.work_state_load(CHAT, SCOPE, SCHEMA_VERSION).expect("state stored before closing");
    let (history, clock) = (chat.history.clone(), chat.clock);
    drop(chat);

    let mut chat = Chat::on(Memory::open(&path).unwrap(), CHAT);
    (chat.history, chat.clock) = (history, clock);
    let reopened = chat.db.work_state_load(CHAT, SCOPE, SCHEMA_VERSION).expect("state survives reopening");
    assert_eq!(reopened.0, stored.0, "through_turn unchanged by reopening");
    assert_eq!(reopened.1, stored.1);
    assert_c_passes(&mut chat, SMALL);
    let state = chat.state().unwrap();
    assert!(state.through_turn > stored.0, "only the rows after the stored cursor were read");
    drop(chat);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_topic_return_before_compaction_labels_status_without_replacing_the_recent_exchange() {
    let mut chat = Chat::new();
    chat.exchange("Quiero configurar una VM. Usemos Debian.", "Configuré la red. Falta montar el disco.");
    chat.exchange("Diseña un logotipo. No publiques nada.", "Falta decidir el color.");
    let original = chat.history.clone();
    let (_, projected) = chat.project_at(64_000, "local", "¿Qué falta de la VM?");
    let projected = projected.expect("an explicit return needs labels even with space for the whole conversation");
    let note = memory(&projected);
    for expected in ["Debian", "No publiques nada", "NOT verified", "Configuré la red", "Pending:", "montar el disco"] {
        assert!(note.contains(expected), "{expected}: {note}");
    }
    assert!(!note.contains("decidir el color") && !note.contains(EXCERPTS), "{note}");
    assert_eq!(&projected[1..], original.as_slice());
    assert!(chat.project_at(64_000, "local", "Buenos días").1.is_none());
    assert!(chat.project_at(64_000, "local", "Retomemos la astronomía").1.is_none());
}

#[test]
fn returning_to_a_short_named_topic_reaches_the_real_compacted_prompt_memory() {
    let dir = scratch("resume-topic");
    let path = dir.join("memory.sqlite");
    let mut chat = Chat::on(Memory::open(&path).unwrap(), CHAT);
    chat.exchange("Quiero configurar una VM para el laboratorio. Usemos Ubuntu.",
        "Configuré la red. Falta instalar Guest Additions.");
    chat.exchange("Diseña el menú de la cafetería.", "Falta escoger las tipografías.");
    chat.filler(120);
    chat.project("Hablemos del menú.");
    chat.db.conversation_add_turn("other-chat", "user", "La VM de CONTABILIDAD usa Windows.", chat.clock).unwrap();
    let (history, clock) = (chat.history.clone(), chat.clock);
    drop(chat);

    let mut chat = Chat::on(Memory::open(&path).unwrap(), CHAT);
    (chat.history, chat.clock) = (history, clock);
    let projected = chat.project("Retomemos la vm, ¿qué falta?");
    let context = memory(&projected);
    assert!(context.contains("Pending:") && context.contains("Guest Additions"), "{context}");
    assert!(context.contains("NOT verified") && context.contains("Configuré la red"), "{context}");
    assert!(context.contains("configurar una VM") && context.contains("Ubuntu"), "{context}");
    assert!(!context.contains("CONTABILIDAD") && !context.contains("tipografías"), "{context}");
    assert!(bytes(&projected) <= SMALL);
    assert!(chat.state().unwrap().render(2048).contains("tipografías"), "the other topic remains saved");
    drop(chat);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn switching_models_large_then_small_then_large_keeps_the_state_inside_each_budget() {
    let mut chat = Chat::new();
    chat.case();
    let large = 64_000;
    for (limit, provider, question) in [(large, "deepseek", "Continuemos con la siguiente tarea."), (SMALL, "local", "¿Seguimos con lo pendiente?"),
        (large, "deepseek", "Volvamos al modelo grande."), (SMALL, "local", "Y otra vez el pequeño.")] {
        chat.filler(10);
        let (_, projected) = chat.project_at(limit, provider, question);
        let projected = projected.unwrap_or_else(|| panic!("{provider} {limit} compacts"));
        assert!(bytes(&projected) <= limit, "{provider}: {} > {limit}", bytes(&projected));
        let (_, rest) = split(memory(&projected));
        assert!(section(rest, "Decisions in force").iter().any(|l| l.contains("Supabase")), "{provider}: {rest}");
        assert!(section(rest, "Constraints in force").iter().any(|l| l.contains("implementes OAuth")), "{provider}: {rest}");
    }
}

#[test]
fn a_fork_before_the_correction_never_knows_its_future() {
    let mut chat = Chat::new();
    chat.exchange("Quiero autenticación con Firebase para la app.", "Entendido, planifico la autenticación.");
    chat.filler(120);
    let cut = chat.db.recall_rows(CHAT, i64::MAX, 1)[0].id;
    chat.exchange(CORRECTION, REPORTED);
    chat.exchange(PROHIBITION, "De acuerdo.");
    chat.filler(80);
    let parent = chat.project("Continuemos con la siguiente tarea de la lista.");
    assert!(memory(&parent).contains("Supabase"));

    chat.db.conversation_fork(CHAT, cut, "chat-child", 9_000).unwrap();
    let mut rows = chat.db.conversation_turns("chat-child", 1_000);
    rows.sort_by_key(|r| r.id);
    let mut child = Chat::on(Memory::open_in_memory().unwrap(), "chat-child");
    // The child reads its own rows from the same database.
    std::mem::swap(&mut child.db, &mut chat.db);
    child.history = rows.iter().map(|r| (r.role.clone(), r.text.clone())).collect();
    child.clock = 9_000;
    assert!(child.state().is_none(), "the child starts without the parent's state");
    let projected = child.project("Continuemos con la siguiente tarea de la lista.");
    let text = memory(&projected);
    assert!(!text.contains("Supabase") && !text.contains("PostgreSQL") && !text.contains("OAuth"), "{text}");
    assert!(text.contains("Firebase"), "{text}");
    let state = child.state().unwrap();
    assert!(state.decisions.iter().all(|d| !d.choice.contains("Supabase")));
    assert!(state.through_turn < child.db.recall_rows("chat-child", i64::MAX, 1)[0].id);

    // The parent keeps its own state and its own correction.
    std::mem::swap(&mut child.db, &mut chat.db);
    let parent = chat.project("¿Seguimos?");
    assert!(memory(&parent).contains("Supabase"));
}

#[test]
fn undoing_the_correction_leaves_no_trace_in_state_evidence_or_excerpts() {
    let mut chat = Chat::new();
    chat.exchange("Quiero autenticación con Firebase para la app.", "Entendido, planifico la autenticación.");
    chat.filler(120);
    chat.exchange(CORRECTION, REPORTED);
    chat.filler(40);
    let before = chat.project("¿Por qué descartamos Firebase?");
    assert!(memory(&before).contains("Supabase"));
    assert!(chat.state().unwrap().decisions.iter().any(|d| d.choice.contains("Supabase")));

    // Undo the in-flight question and the correction exchange with its filler.
    for _ in 0..22 { chat.db.conversation_undo(CHAT).unwrap(); }
    let alive = chat.db.recall_rows(CHAT, i64::MAX, 5_000);
    assert!(!alive.iter().any(|r| r.text.contains("Supabase")), "the correction is gone from the transcript");
    chat.history = { let mut rows = alive; rows.sort_by_key(|r| r.id); rows.into_iter().map(|r| (r.role, r.text)).collect() };
    chat.filler(60);
    let after = chat.project("¿Por qué descartamos Firebase?");
    let text = memory(&after);
    assert!(!text.contains("Supabase") && !text.contains("PostgreSQL"), "{text}");
    assert!(chat.state().unwrap().decisions.iter().all(|d| !d.choice.contains("Supabase")));
}
