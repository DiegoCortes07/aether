use super::*;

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
