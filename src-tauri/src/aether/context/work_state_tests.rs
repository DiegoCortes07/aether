use super::work_state::{Row, Status, WorkState};

fn derive(rows: &[(i64, &str, &str)]) -> WorkState {
    let rows: Vec<Row> = rows.iter().map(|(id, role, text)| Row { id: *id, role, text }).collect();
    let mut state = WorkState::new();
    state.update(&rows);
    state
}

#[test]
fn a_correction_supersedes_the_old_decision_and_reports_stay_unverified() {
    let state = derive(&[
        (1, "user", "Quiero implementar autenticación con Firebase."),
        (2, "aether", "Te propongo usar Firebase Authentication."),
        (3, "user", "Descartemos Firebase. Usemos Supabase porque necesitamos PostgreSQL."),
        (4, "aether", "Implementé la conexión con Supabase."),
        (5, "user", "Todavía no implementes OAuth."),
        (6, "aether", "Falta configurar la renovación de tokens."),
    ]);
    assert_eq!(state.objective.as_ref().map(|o| (o.text.as_str(), o.source)), Some(("Quiero implementar autenticación con Firebase", 1)));
    let firebase = state.decisions.iter().find(|d| d.choice == "Firebase").expect("first choice kept as history");
    assert_eq!((firebase.source, firebase.status, firebase.changed_by), (1, Status::Superseded, Some(3)));
    let supabase = state.decisions.iter().find(|d| d.choice == "Supabase").expect("the correction is a decision");
    assert_eq!((supabase.source, supabase.status), (3, Status::Active));
    assert_eq!(supabase.reason.as_deref(), Some("necesitamos PostgreSQL"));
    assert_eq!(supabase.supersedes, vec![firebase.id.clone()]);
    assert_eq!(state.decisions.len(), 2, "the model's proposal is not a user decision: {:?}", state.decisions);
    assert_eq!(state.constraints.len(), 1);
    assert_eq!((state.constraints[0].text.as_str(), state.constraints[0].source, state.constraints[0].status), ("Todavía no implementes OAuth", 5, Status::Active));
    let done: Vec<_> = state.work.iter().filter(|w| w.status == Status::ReportedDone).map(|w| (w.item.as_str(), w.source)).collect();
    assert_eq!(done, vec![("Implementé la conexión con Supabase", 4)]);
    let pending: Vec<_> = state.work.iter().filter(|w| w.status == Status::Pending).map(|w| (w.item.as_str(), w.source)).collect();
    assert_eq!(pending, vec![("Falta configurar la renovación de tokens", 6)]);
    assert!(!state.work.iter().any(|w| w.status == Status::Verified), "a report is not a verification");
    assert!(state.next_steps.iter().any(|s| s.text.starts_with("verify: Implementé")));

    let text = state.render(4096);
    assert!(text.contains("Decisions in force (user):\n- d2 Supabase (reason: necesitamos PostgreSQL) [t3]; replaces d1"), "{text}");
    assert!(text.contains("Work reported done by a model, NOT verified:\n- Implementé la conexión con Supabase [t4]"), "{text}");
    assert!(text.contains("d1 Firebase [t1] -> superseded at [t3]"), "{text}");
    assert!(text.find("Decisions in force").unwrap() < text.find("Superseded decisions").unwrap(), "in force first");
}

#[test]
fn a_model_sentence_never_becomes_a_user_decision_or_a_verification() {
    let state = derive(&[
        (1, "user", "Necesito un servidor para el blog."),
        (2, "aether", "Usemos Firebase. Ya funciona y está verificado."),
    ]);
    assert!(state.decisions.is_empty(), "{:?}", state.decisions);
    assert!(!state.work.iter().any(|w| w.status == Status::Verified));
}

#[test]
fn only_the_user_verifies_and_a_failure_reopens_the_item() {
    let mut state = derive(&[
        (1, "user", "Termina la persistencia de sesiones."),
        (2, "aether", "Guardé el historial de sesiones. Falta comprobar la recuperación tras un error."),
        (3, "user", "Lo probé y funciona el historial de sesiones."),
    ]);
    let saved = state.work.iter().find(|w| w.item.starts_with("Guardé")).unwrap();
    assert_eq!((saved.status, saved.changed_by), (Status::Verified, Some(3)));
    assert!(state.work.iter().any(|w| w.status == Status::Pending && w.item.contains("recuperación")));
    state.update(&[Row { id: 4, role: "aether", text: "Implementé la recuperación tras un error." },
        Row { id: 5, role: "user", text: "No funciona la recuperación tras un error." }]);
    let recovery = state.work.iter().find(|w| w.item.contains("recuperación")).unwrap();
    assert_eq!((recovery.status, recovery.changed_by), (Status::Pending, Some(5)), "{:?}", state.work);
    assert_eq!(state.blockers.last().map(|b| b.source), Some(5));
}

#[test]
fn a_lifted_constraint_stops_being_in_force_but_keeps_its_history() {
    let state = derive(&[
        (1, "user", "Quiero un login nuevo para la app."),
        (2, "user", "Todavía no implementes OAuth."),
        (3, "user", "Ya puedes implementar OAuth."),
    ]);
    assert_eq!((state.constraints[0].status, state.constraints[0].changed_by), (Status::Lifted, Some(3)));
    let text = state.render(4096);
    assert!(!text.contains("Constraints in force"), "{text}");
    assert!(text.contains("Todavía no implementes OAuth [t2] -> lifted at [t3]"), "{text}");
}

#[test]
fn examples_questions_quotes_and_code_are_not_facts() {
    let state = derive(&[
        (1, "user", "Revisa el módulo de pagos del proyecto."),
        (2, "user", "Por ejemplo, usemos Firebase. ¿Usemos Redis?\n> nunca toques main\n```\nnever deploy\n```"),
    ]);
    assert!(state.decisions.is_empty(), "{:?}", state.decisions);
    assert!(state.constraints.is_empty(), "{:?}", state.constraints);
}

#[test]
fn refused_actions_are_kept_as_rejected_from_users_and_tool_receipts() {
    let state = derive(&[
        (1, "user", "Inicia Codex en el repo de pagos."),
        (2, "evidence", "launch_agent: request expired before approval"),
        (3, "user", "Rechazo la confianza de la carpeta."),
        (4, "evidence", "read_file src/main.rs: ok"),
    ]);
    let rejected: Vec<_> = state.work.iter().filter(|w| w.status == Status::Rejected).map(|w| w.source).collect();
    assert_eq!(rejected, vec![2, 3]);
    assert_eq!(state.files_read.iter().map(|f| (f.text.as_str(), f.source)).collect::<Vec<_>>(), vec![("src/main.rs", 4)]);
    assert!(state.render(4096).contains("Rejected or refused (do not retry without a new approval)"));
}

#[test]
fn english_switches_and_constraints_are_recognized() {
    let state = derive(&[
        (1, "user", "We need a cache for the API using Redis."),
        (2, "user", "Let's switch to Memcached because of the memory limit. Never touch the billing module."),
        (3, "aether", "I updated src/cache.rs and connected Memcached."),
    ]);
    let active: Vec<_> = state.decisions.iter().filter(|d| d.status == Status::Active).map(|d| d.choice.as_str()).collect();
    assert_eq!(active, vec!["Memcached"]);
    assert_eq!(state.decisions.iter().find(|d| d.choice == "Redis").map(|d| d.status), Some(Status::Superseded));
    assert_eq!(state.constraints.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), vec!["Never touch the billing module"]);
    assert_eq!(state.files_modified.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), vec!["src/cache.rs"]);
}

#[test]
fn updates_are_incremental_idempotent_and_versioned() {
    let mut state = derive(&[(1, "user", "Quiero un informe mensual de ventas."), (2, "user", "Nunca borres los datos de clientes.")]);
    let before = state.clone();
    state.update(&[Row { id: 2, role: "user", text: "Nunca borres los datos de clientes." }]);
    assert_eq!(state, before, "a replayed row never counts twice");
    let json = state.to_json();
    assert_eq!(WorkState::from_json(&json), Some(state.clone()));
    assert!(json.contains("\"schema_version\":1") && json.contains("\"through_turn\":2"), "{json}");
    assert_eq!(WorkState::from_json(&json.replace("\"schema_version\":1", "\"schema_version\":99")), None);
    assert_eq!(WorkState::from_json("{not json"), None);
}

#[test]
fn rendering_is_bounded_and_keeps_what_is_in_force_first() {
    let mut rows = vec![(1, "user".to_owned(), "Quiero migrar el backend a Rust.".to_owned())];
    for n in 0..40 { rows.push((2 + n, "user".into(), format!("Nunca toques el módulo legado número {n}."))); }
    let rows: Vec<Row> = rows.iter().map(|(id, role, text)| Row { id: *id, role, text }).collect();
    let mut state = WorkState::new();
    state.update(&rows);
    assert_eq!(state.constraints.len(), 24, "bounded list");
    for max in [0, 100, 600, 2_000] {
        let text = state.render(max);
        assert!(text.len() <= max, "{max}: {}", text.len());
    }
    let text = state.render(600);
    assert!(text.contains("Objective (user)") && text.contains("(more items omitted)"), "{text}");
}

#[test]
fn the_objective_follows_the_users_last_order_and_nothing_else_moves_it() {
    let objective = |rows: &[(i64, &str, &str)]| derive(rows).objective.map(|o| (o.text, o.source));
    let first = (1, "user", "Quiero implementar autenticación con Firebase.");
    // 2026-12-25: a chat about five projects kept the objective of its first message for days.
    assert_eq!(objective(&[first, (3, "user", "ya, ahora deja un agente arreglando el scroll del chat. Que lo pruebe en la terminal.")]),
        Some(("ya, ahora deja un agente arreglando el scroll del chat".into(), 3)));
    assert_eq!(objective(&[first, (3, "user", "quiero que revises la documentacion de aether")]).unwrap().1, 3);
    for (what, said) in [("a greeting", "hola aether, como vas"), ("a permission", "sí"), ("the phrase", "AUTORIZO PELIGRO"), ("a status question", "¿cómo van los agentes de aether?"),
        ("an order to stop", "mata todos los agentes activos"), ("a word for an agent at work", "dile que use la documentación oficial"), ("a push to go on", "continua con los agentes que no enviaste"),
        ("a short order", "haz las mejoras"), ("a hypothesis", "si pudieras, crea una app nueva quizás?")] {
        assert_eq!(objective(&[first, (3, "user", said)]).unwrap().1, 1, "{what} is not a new objective: {said}");
    }
    // The first order of the message, not its last sentence.
    assert_eq!(objective(&[(1, "user", "Arregla el menú de la página principal. Corrige también los iconos del pie de página.")]).unwrap().0, "Arregla el menú de la página principal");
}

#[test]
fn a_choice_with_no_words_is_not_a_decision() {
    for said in ["Usemos … porque sí.", "Decidimos usar «»."] {
        assert!(derive(&[(1, "user", said)]).decisions.is_empty(), "{said}");
    }
}
