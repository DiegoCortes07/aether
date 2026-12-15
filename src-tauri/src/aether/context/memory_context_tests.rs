//! The work state and the request-prepared evidence through the real compaction path and the saved rows.
use super::work_state::{WorkState, SCHEMA_VERSION};
use super::Budget;
use crate::persistence::Memory;

const CHAT: &str = "chat-memory";
const SCOPE: u64 = 11;
const LIMIT: usize = 8_000;
const CORRECTION: &str = "Descartemos Firebase. Usemos Supabase porque necesitamos PostgreSQL.";

struct Chat { db: Memory, history: Vec<(String, String)>, clock: u64 }

impl Chat {
    fn new() -> Self { Self { db: Memory::open_in_memory().unwrap(), history: Vec::new(), clock: 0 } }

    fn say(&mut self, role: &str, text: &str) {
        self.clock += 1;
        self.db.conversation_add_turn(CHAT, role, text, self.clock).unwrap();
        self.history.push((role.into(), text.into()));
    }

    fn exchange(&mut self, user: &str, assistant: &str) { self.say("user", user); self.say("aether", assistant); }

    fn filler(&mut self, rows: usize) {
        for n in 0..rows / 2 {
            self.exchange(&format!("Pregunta {n}: ¿cómo riego las orquídeas del balcón número {n} en invierno?"),
                &format!("Respuesta {n}: riega con moderación las orquídeas del balcón cada {n} días y evita el sol directo."));
        }
    }

    /// The user's new message is saved first, as the app does; `history` is everything before it.
    fn project(&mut self, question: &str) -> (i64, Vec<(String, String)>) {
        self.clock += 1;
        self.db.conversation_add_turn(CHAT, "user", question, self.clock).unwrap();
        let current = self.db.conversation_turns(CHAT, 1)[0].id;
        let projected = Budget::for_model(LIMIT, "local", "small", 0)
            .compact_session(&self.db, CHAT, SCOPE, current, question.len(), &self.history, None)
            .expect("the long history compacts");
        self.history.push(("user".into(), question.into()));
        (current, projected)
    }

    fn state(&self) -> Option<WorkState> {
        self.db.work_state_load(CHAT, SCOPE, SCHEMA_VERSION).and_then(|(_, json)| WorkState::from_json(&json))
    }
}

fn first_case(chat: &mut Chat) {
    chat.exchange("Quiero autenticación con Firebase para la app.", "Entendido, planifico la autenticación.");
    chat.exchange(CORRECTION, "Implementé la conexión con Supabase.");
    chat.exchange("Todavía no implementes OAuth.", "De acuerdo. Falta configurar la renovación de tokens.");
}

fn bytes(projected: &[(String, String)]) -> usize { projected.iter().map(|(_, text)| text.len()).sum() }

#[test]
fn the_first_case_survives_hundreds_of_rows_inside_the_budget() {
    let mut chat = Chat::new();
    first_case(&mut chat);
    chat.filler(200);
    let (_, projected) = chat.project("Continuemos con la siguiente tarea de la lista.");
    let memory = &projected[0].1;
    assert_eq!(projected[0].0, "memory");
    assert!(memory.contains("Decisions in force (user):") && memory.contains("Supabase"), "{memory}");
    assert!(memory.contains("Todavía no implementes OAuth"), "{memory}");
    assert!(memory.contains("NOT verified"), "{memory}");
    assert!(bytes(&projected) <= LIMIT, "{} > {LIMIT}", bytes(&projected));
}

#[test]
fn a_why_question_brings_back_the_correction_with_its_row() {
    let mut chat = Chat::new();
    first_case(&mut chat);
    chat.filler(200);
    let correction = chat.db.recall_rows(CHAT, i64::MAX, 1000).into_iter().find(|r| r.text == CORRECTION).unwrap().id;
    let (_, projected) = chat.project("¿Por qué descartamos Firebase?");
    let memory = &projected[0].1;
    assert!(memory.contains("Evidence selected for this request"), "{memory}");
    assert!(memory.contains(&format!("[t{correction}] user:\n{CORRECTION}")), "{memory}");
    assert!(bytes(&projected) <= LIMIT);
}

#[test]
fn a_quote_that_was_never_said_gets_the_no_match_line_not_a_reconstruction() {
    let mut chat = Chat::new();
    first_case(&mut chat);
    chat.filler(200);
    let (_, projected) = chat.project("Cítame textualmente lo que dije sobre blockchain");
    let memory = &projected[0].1;
    assert!(memory.lines().any(|l| l == "No saved original matches this request; do not invent or reconstruct a quotation."), "{memory}");
    assert!(!memory.contains("verbatim original row"), "{memory}");
}

#[test]
fn a_quote_that_was_said_returns_the_saved_original() {
    let mut chat = Chat::new();
    first_case(&mut chat);
    chat.filler(200);
    let (_, projected) = chat.project("Cítame textualmente lo que dije sobre OAuth");
    assert!(projected[0].1.contains("verbatim original row") && projected[0].1.contains("Todavía no implementes OAuth."), "{}", projected[0].1);
}

#[test]
fn the_stored_state_covers_the_rows_before_the_turn_and_later_calls_extend_it() {
    let mut chat = Chat::new();
    first_case(&mut chat);
    chat.filler(200);
    let (current, _) = chat.project("Continuemos con la siguiente tarea de la lista.");
    let before = chat.db.recall_rows(CHAT, current, 1)[0].id;
    let (through, json) = chat.db.work_state_load(CHAT, SCOPE, SCHEMA_VERSION).expect("state stored");
    assert_eq!(through, before);
    assert_eq!(WorkState::from_json(&json).unwrap().through_turn, before);

    chat.say("aether", "Listo, sigo con la siguiente tarea.");
    chat.exchange("Anota que la lista de tareas está en el archivo tareas.md.", "Anotado.");
    let (second, projected) = chat.project("¿Seguimos?");
    let after = chat.db.recall_rows(CHAT, second, 1)[0].id;
    let state = chat.state().expect("state stored again");
    assert!(after > before && state.through_turn == after, "{} -> {}", before, state.through_turn);
    assert!(state.decisions.iter().any(|d| d.choice.contains("Supabase") && d.status == super::work_state::Status::Active));
    assert!(projected[0].1.contains("Supabase"));
}

#[test]
fn undoing_the_correction_revokes_what_it_established() {
    let mut chat = Chat::new();
    chat.exchange("Quiero autenticación con Firebase para la app.", "Entendido, planifico la autenticación.");
    chat.filler(120);
    chat.exchange(CORRECTION, "Implementé la conexión con Supabase.");
    let (_, projected) = chat.project("Continuemos con la siguiente tarea de la lista.");
    assert!(projected[0].1.contains("Supabase"), "{}", projected[0].1);

    // Undo the in-flight turn, then the correction exchange.
    chat.db.conversation_undo(CHAT).unwrap();
    chat.db.conversation_undo(CHAT).unwrap();
    chat.history.truncate(chat.history.len() - 3);
    assert!(chat.state().is_none() || !chat.state().unwrap().decisions.iter().any(|d| d.choice.contains("Supabase")));
    let (_, projected) = chat.project("Continuemos con la siguiente tarea de la lista.");
    let memory = &projected[0].1;
    assert!(!memory.contains("Supabase"), "{memory}");
    assert!(memory.contains("Firebase"), "{memory}");
}
