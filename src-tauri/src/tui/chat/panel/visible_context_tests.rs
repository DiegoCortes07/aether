use super::*;

#[test]
fn a_recent_panel_is_identified_as_past_and_is_valid_only_for_the_next_input() {
    use crate::aether::visible_context::{UiSituation, ViewKind};
    let (_, _, mut panel) = fixture(vec![], false);
    let _ = drawn(120, 60, &panel);
    panel.remember_surface(UiSituation {
        view: Some(ViewKind::Integration), status: Some("Waiting for agents".into()), ..Default::default()
    });
    let view = panel.chat_view("¿Por qué no me deja integrar?").unwrap();
    let situation = view.situation.unwrap();
    assert!(matches!(situation.view, Some(ViewKind::Integration)));
    assert!(situation.status.unwrap().contains("closed"));
    assert!(!view.clarification_needed);
    assert!(panel.chat_view("Dame ideas de diseño").is_none());
    panel.log.push(Entry::Notice("Cambio de tema".into()));
    let _ = drawn(120, 60, &panel);
    assert!(panel.chat_view("¿Y esto?").unwrap().clarification_needed);
}

#[test]
fn integration_questions_use_the_rows_actually_painted_not_hidden_or_changed_steps() {
    use crate::aether::agent_integration::{Stage, Step};
    let (_, _, mut panel) = fixture(vec![], false);
    let step = Step { title: "Ejemplo".into(), stage: Stage::Failed, detail: "Falta validar".into() };
    panel.integration_progress = Some(vec![step]);
    let _ = drawn(120, 60, &panel);
    let q = "¿Por qué no me deja integrar?";
    let view = panel.chat_view(q).unwrap();
    assert!(view.chat.integration_progress.as_deref().unwrap().contains("Falta validar"));
    panel.integration_progress.as_mut().unwrap()[0].detail = "Error nuevo".into();
    assert!(panel.chat_view(q).unwrap().clarification_needed);
}

#[test]
fn chat_view_includes_only_an_error_the_last_frame_actually_showed() {
    #[derive(Default)]
    struct Heard(Mutex<Vec<(String, Option<String>)>>);
    impl Engine for Heard {
        fn say(&self, text: &str, _: Option<&str>) -> Result<(), String> {
            self.0.lock().unwrap().push((text.into(), None));
            Ok(())
        }
        fn say_about_view(&self, text: &str, _: Option<&str>, _: Option<&OnceLock<bool>>,
            view: &aether::visible_context::ChatView) -> Result<(), String> {
            self.0.lock().unwrap().push((text.into(), view.error.clone()));
            Ok(())
        }
        fn cancel(&self) {}
    }
    let heard = Arc::new(Heard::default());
    let (_events, rx) = channel();
    let mut panel = Panel::new(heard.clone(), rx);
    panel.log.push(Entry::Error("Falló la carga: token=secret-value".into()));
    panel.log.push(Entry::Notice("mensaje privado de otro proceso".into()));
    let question = "¿ves el error que me aparece?";
    assert!(panel.chat_view(question).is_none(), "not painted yet");
    let _ = drawn(120, 60, &panel);
    let view = panel.chat_view(question).expect("an explicit question about this UI");
    let error = view.error.as_deref().unwrap();
    assert!(error.contains("Falló la carga") && !error.contains("secret-value") && !error.contains("privado"));
    assert!(panel.chat_view("Investiga el error de la API").is_none());
    assert!(panel.chat_view("¿Qué opinas del error?").is_none());
    assert!(panel.chat_view("En mi script ya no sale el error").is_none());
    assert_eq!(panel.submit(question), Submit::Sent);
    wait_idle(&mut panel);
    assert_eq!(heard.0.lock().unwrap().as_slice(), &[(question.to_owned(), Some(error.to_owned()))]);

    for i in 0..60 { panel.log.push(Entry::Notice(format!("línea {i}"))); }
    assert!(panel.chat_view(question).is_none(), "stale frame");
    assert!(panel.chat_view("¿Y esto?").unwrap().clarification_needed, "a stale frame cannot ground a deictic question");
    let _ = drawn(120, 30, &panel);
    assert!(panel.chat_view(question).unwrap().error.is_none(), "no offscreen error");
    panel.log.clear();
    assert!(panel.chat_view(question).is_none());
}

#[test]
fn only_a_complete_current_diagnostic_banner_can_accompany_a_question() {
    let (_, _, mut panel) = fixture(vec![], false);
    let question = "¿Puedes ver el aviso que aparece?";
    panel.note = Some("No pude importar: token=secret-value".into());
    let _ = drawn(140, 54, &panel);
    let banner = panel.chat_view(question).unwrap().banner.unwrap();
    assert!(banner.contains("No pude importar") && !banner.contains("secret-value"), "{banner}");
    panel.note = Some("No pude abrir el proyecto nuevo.".into());
    assert!(panel.chat_view(question).unwrap().banner.is_none(), "changed since the last frame");
    panel.note = Some("Archivo privado abierto".into());
    let _ = drawn(140, 54, &panel);
    assert!(panel.chat_view(question).unwrap().banner.is_none(), "not a diagnostic");
    panel.note = Some(format!("Error: {}", "no mostrado ".repeat(30)));
    let _ = drawn(48, 18, &panel);
    assert!(panel.chat_view(question).unwrap().banner.is_none(), "clipped banner");
}

#[test]
fn queued_ui_question_does_not_pick_up_an_error_that_appears_after_enter() {
    let (fake, _, mut panel) = fixture(vec![], false);
    assert_eq!(panel.submit("hola"), Submit::Sent);
    let _ = drawn(120, 60, &panel);
    assert_eq!(panel.submit("¿Qué ves en pantalla?"), Submit::Queued);
    panel.log.push(Entry::Error("llegó más tarde".into()));
    let _ = drawn(120, 60, &panel);
    let captured = panel.queue.front().unwrap().view.as_ref().unwrap();
    assert!(captured.error.is_none());
    assert!(panel.chat_view("¿Ves el error?").unwrap().error.is_some());
    fake.release.send(Ok(())).unwrap();
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn deictic_questions_are_captured_only_with_fresh_grounding_or_request_clarification() {
    let (_, _, mut panel) = fixture(vec![], false);
    let _ = drawn(120, 60, &panel);
    for question in ["¿Y esto?", "¿por qué aparece en rojo?"] {
        let view = panel.chat_view(question).expect("short deictic questions can refer to the selected AETHER view");
        assert!(view.clarification_needed, "no visible referent should prompt a clarification: {question}");
    }
    let situation = crate::aether::visible_context::UiSituation {
        view: Some(crate::aether::visible_context::ViewKind::Radar),
        focus: Some("Agente en espera".into()), status: Some("bloqueado".into()),
        focused_session: Some("selected-session".into()), ..Default::default()
    };
    let view = panel.chat_view_with_situation("¿Y esto?", Some(situation)).unwrap();
    assert!(!view.clarification_needed);
    assert_eq!(view.situation.as_ref().and_then(|s| s.focused_session.as_deref()), Some("selected-session"));
    assert!(view.situation.as_ref().is_some_and(|s| s.has_data()));
    assert!(panel.chat_view("Investiga el error de la API").is_none(), "ordinary instructions stay out of the view path");
    for question in ["¿Qué está haciendo este agente?", "¿Qué significa esto?", "¿Por qué no me deja integrar?",
        "¿Por qué este botón está deshabilitado?", "¿Cuál de estas opciones debería elegir?"] {
        assert!(panel.chat_view(question).unwrap().clarification_needed, "{question}");
    }
    assert!(panel.chat_view("¿Qué había decidido sobre este proyecto?").is_none());
    assert!(panel.chat_view("¿Por qué crees que debemos hacer eso?").is_none());
    assert!(panel.chat_view("Quiero que revises ese diseño por favor").is_none());
}

#[test]
fn queued_situation_expires_before_send_and_becomes_a_clarification() {
    let (fake, _, mut panel) = fixture(vec![], false);
    assert_eq!(panel.submit("Hold the first turn"), Submit::Sent);
    let _ = drawn(120, 60, &panel);
    let situation = crate::aether::visible_context::UiSituation {
        view: Some(crate::aether::visible_context::ViewKind::Radar),
        focus: Some("Selected agent".into()), status: Some("working".into()),
        focused_session: Some("session-only-at-submit".into()), ..Default::default()
    };
    assert_eq!(panel.submit_input_with_situation("¿Y esto?", None, Some(situation)), Submit::Queued);
    let captured = panel.queue.front_mut().unwrap().view.as_mut().unwrap();
    assert!(!captured.clarification_needed);
    captured.captured_at = Instant::now() - std::time::Duration::from_secs(31);
    fake.release.send(Ok(())).unwrap();
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(fake.view_clarifications.lock().unwrap().as_slice(), &[true], "expired queued evidence is removed before it reaches Engine");
    assert_eq!(fake.scopes.lock().unwrap().as_slice(), &[None, None]);
}

#[test]
fn queued_expiry_sets_expired_without_resetting_captured_at_and_triggers_stale_clarification() {
    #[derive(Default)]
    struct Capture(Mutex<Vec<(bool, bool, Option<String>)>>);
    impl Engine for Capture {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { Ok(()) }
        fn say_about_view(&self, _: &str, _: Option<&str>, _: Option<&OnceLock<bool>>,
            view: &aether::visible_context::ChatView) -> Result<(), String> {
            self.0.lock().unwrap().push((view.expired, view.is_fresh(), view.clarification()));
            Ok(())
        }
        fn cancel(&self) {}
    }
    let cap = Arc::new(Capture::default());
    let (gate_tx, gate_rx) = channel::<Result<(), String>>();
    struct Held { cap: Arc<Capture>, gate: Mutex<Receiver<Result<(), String>>> }
    impl Engine for Held {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { self.gate.lock().unwrap().recv().unwrap_or(Ok(())) }
        fn say_about_view(&self, t: &str, s: Option<&str>, p: Option<&OnceLock<bool>>,
            v: &aether::visible_context::ChatView) -> Result<(), String> {
            self.cap.say_about_view(t, s, p, v)?;
            self.say(t, s)
        }
        fn cancel(&self) {}
    }
    let (_events, rx) = channel();
    let mut panel = Panel::new(Arc::new(Held { cap: cap.clone(), gate: Mutex::new(gate_rx) }), rx);
    assert_eq!(panel.submit("first"), Submit::Sent);
    let _ = drawn(120, 60, &panel);
    let sit = crate::aether::visible_context::UiSituation {
        view: Some(crate::aether::visible_context::ViewKind::Radar),
        focus: Some("Agente".into()), status: Some("working".into()), ..Default::default()
    };
    assert_eq!(panel.submit_input_with_situation("¿Y esto?", None, Some(sit)), Submit::Queued);
    panel.queue.front_mut().unwrap().view.as_mut().unwrap().captured_at =
        Instant::now() - std::time::Duration::from_secs(31);
    gate_tx.send(Ok(())).unwrap();
    gate_tx.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    let recorded = cap.0.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert!(recorded[0].0, "snapshot.expired must be true");
    assert!(!recorded[0].1, "snapshot must remain stale (captured_at not reset)");
    assert!(recorded[0].2.as_deref().unwrap_or("").contains("La vista pudo cambiar"), "{:?}", recorded[0].2);
}

#[test]
fn chat_frame_revision_prevents_drop_draft_aba_and_invalidates_on_undo() {
    let (_, _, mut panel) = fixture(vec![], false);
    panel.log.push(Entry::User(crate::tui::chat::Sent::at("primero", 1)));
    panel.log.push(Entry::Error("Error viejo".into()));
    panel.log.apply(&crate::aether::AetherEvent::SayDelta { text: "borrador".into() });
    let _ = drawn(120, 60, &panel);
    assert!(panel.chat_view("¿Ves el error?").unwrap().error.as_deref().unwrap().contains("Error viejo"));
    // Drop draft (which decrements `pushed`) and push a new entry (restoring `pushed` to the same count!).
    panel.log.apply(&crate::aether::AetherEvent::Say { text: "respuesta final".into(), is_final: true });
    // Even if `pushed` happens to match the old count, monotonic `revision` MUST mark the frame stale.
    assert!(panel.chat_view("¿Ves el error?").is_none(), "frame revision must catch ABA after drop_draft");

    // Re-draw, then /undo (`drop_exchange`) must invalidate `last_view` and bump revision.
    let _ = drawn(120, 60, &panel);
    assert!(panel.chat_view("¿Ves el error?").unwrap().error.is_some());
    let removed = vec![AetherTurn { id: 1, ts: 1, role: "user".into(), text: "primero".into() }];
    panel.drop_exchange(&removed, &[]);
    assert!(panel.chat_view("¿Ves el error?").is_none(), "/undo must clear last_view and bump revision");
}

#[test]
fn chat_diag_is_orthogonal_and_never_clobbers_situation_or_recent_mission_surface() {
    use crate::aether::agent_integration::{Stage, Step};
    use crate::aether::visible_context::{UiSituation, ViewKind};
    let (_, _, mut panel) = fixture(vec![], false);
    panel.integration_progress = Some(vec![Step { title: "Build".into(), stage: Stage::Failed, detail: "falló test".into() }]);
    panel.log.push(Entry::Options { labels: vec!["Reintentar".into(), "Cancelar".into()], pick: Pick::Open });
    panel.log.push(Entry::Confirm {
        title: "Integrar".into(),
        what: "Merge a develop".into(),
        danger: Vec::new(),
        parts: Vec::new(),
        answered: None,
    });
    panel.log.set_card(crate::tui::chat::Card::Keys);
    let _ = drawn(120, 60, &panel);

    let radar = UiSituation {
        view: Some(ViewKind::Mission),
        focus: Some("Selected agent: Claude; project: aether".into()),
        status: Some("working".into()),
        focused_session: Some("sess-mission-1".into()),
        session_live: Some(true),
        ..Default::default()
    };
    panel.remember_surface(UiSituation {
        view: Some(ViewKind::Changes),
        focus: Some("File 1 of 2: app.rs (+4/-1)".into()),
        status: Some("unsaved edits".into()),
        ..Default::default()
    });
    let view = panel.chat_view_with_situation("¿Por qué no puedo continuar aquí?", Some(radar)).unwrap();
    let sit = view.situation.as_ref().expect("situation must survive add_visible_chat_state");
    assert_eq!(sit.view, Some(ViewKind::Mission));
    assert_eq!(sit.focused_session.as_deref(), Some("sess-mission-1"));
    assert!(view.chat.integration_progress.as_deref().unwrap().contains("falló test"));
    assert_eq!(view.chat.open_options, vec!["Reintentar", "Cancelar"]);
    assert!(view.chat.open_confirm.as_deref().unwrap().contains("Integrar"));
    let recent = view.recent_surface.as_ref().expect("recent_surface must not be dropped on ViewKind::Mission");
    assert_eq!(recent.view, Some(ViewKind::Changes));
    assert!(!view.clarification_needed);
}

#[test]
fn widened_banner_dispatch_refusal_show_turns_terminal_referent_and_image_quoted_submits() {
    use crate::aether::visible_context::{UiSituation, ViewKind};
    let (fake, _, mut panel) = fixture(vec![], false);
    // Widened diagnostic banner
    panel.note = Some("/tools requiere /edits on.".into());
    let _ = drawn(140, 54, &panel);
    assert!(panel.chat_view("¿Ves el aviso en pantalla?").unwrap().banner.as_deref().unwrap().contains("requiere /edits on"));

    // show_turns clears recent_surface and last_view
    panel.remember_surface(UiSituation { view: Some(ViewKind::Integration), status: Some("Queued".into()), ..Default::default() });
    panel.show_turns(&[]);
    assert!(panel.chat_view("¿Por qué no me deja integrar?").unwrap().clarification_needed, "show_turns must clear recent_surface and last_view");

    // Terminal referent inversion fixed
    let _ = drawn(120, 60, &panel);
    let term = UiSituation {
        view: Some(ViewKind::Terminal),
        focus: Some("Terminal input".into()),
        status: Some("Attached Aether terminal, at bottom. Output and commands are NOT visible to the assistant.".into()),
        ..Default::default()
    };
    let ask_terminal = panel.chat_view_with_situation("¿Qué error sale en esta terminal?", Some(term.clone())).unwrap();
    assert!(ask_terminal.clarification_needed, "asking about terminal output must ask clarification");
    assert!(ask_terminal.clarification().unwrap().contains("no su contenido"));
    let ask_focus = panel.chat_view_with_situation("¿Dónde está el foco del teclado aquí?", Some(term)).unwrap();
    assert!(!ask_focus.clarification_needed, "asking about keyboard focus IS grounded by terminal_situation");

    // Quoted and image submits preserve visible UI context
    panel.note = Some("No se pudieron consultar las herramientas del turno.".into());
    let _ = drawn(140, 54, &panel);
    assert_eq!(
        panel.submit_input_with_images_and_situation("¿Ves el aviso de arriba?", vec!["/tmp/a.png".into()], None, None),
        Submit::Sent
    );
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(fake.images.lock().unwrap().len(), 1);
    assert_eq!(fake.view_clarifications.lock().unwrap().as_slice(), &[false]);
    panel.note = Some("No se pudieron comprobar los cambios pendientes de AETHER.".into());
    let _ = drawn(140, 54, &panel);
    assert_eq!(
        panel.submit_quoted_with_situation("¿Ves este aviso?", vec![], None, None),
        Submit::Sent
    );
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(fake.view_clarifications.lock().unwrap().as_slice(), &[false, false]);
}
