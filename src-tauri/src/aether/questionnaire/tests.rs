use super::*;

fn asked(args: Value) -> Result<Vec<Question>, String> { Question::list(&args) }

fn two() -> Form {
    let questions = asked(json!({"questions": [
        {"question": "¿Qué chats exporto?", "header": "Alcance", "options": [
            {"label": "Solo este chat", "description": "Rápido"},
            {"label": "Todos", "description": "Tarda más"},
        ]},
        {"question": "¿En qué formato?", "header": "Formato", "multiSelect": true, "options": [
            {"label": "Markdown", "description": "Se lee en cualquier parte"},
            {"label": "PDF", "description": "Para imprimir"},
            {"label": "JSON", "description": "Para otro programa"},
        ]},
    ]})).unwrap();
    Form { id: 7, questions }
}

fn open(request: &str) -> Open { Open { form: two(), request: request.to_owned() } }

#[test]
fn a_call_becomes_clean_questions_with_their_choices_in_order() {
    let form = two();
    assert_eq!(form.questions.iter().map(|q| q.topic.as_str()).collect::<Vec<_>>(), ["Alcance", "Formato"]);
    assert_eq!(form.questions[0].choices[0], Choice { label: "Solo este chat".into(), detail: "Rápido".into() });
    assert!(!form.questions[0].several && form.questions[1].several);
    let messy = asked(json!({"questions": [{"question": "  ¿Qué\n\u{1b}[31mhago?\u{200b} ", "options": ["Uno", {"label": "Dos"}]}]})).unwrap();
    assert!(!messy[0].text.chars().any(|c| c.is_control() || c == '\u{200b}'), "{:?}", messy[0].text);
    assert_eq!(messy[0].topic, "Pregunta 1", "a question without a header still has a name");
    assert_eq!(messy[0].choices.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Uno", "Dos"], "a label alone is a choice too");
}

#[test]
fn the_choices_that_are_always_there_the_repeated_ones_and_the_mark_of_the_recommended_are_dropped() {
    let q = asked(json!({"questions": [{"question": "¿Cuál?", "header": "Cuál", "options": [
        {"label": "Azul (recomendado)"}, {"label": "azul"}, {"label": "Otra"}, {"label": "Decide tú"}, {"label": "Verde (oscuro)"},
    ]}]})).unwrap();
    assert_eq!(q[0].choices.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Azul", "Verde (oscuro)"]);
    let many = asked(json!({"questions": [{"question": "¿Cuál?", "options": ["1a", "2a", "3a", "4a", "5a"]}]})).unwrap();
    assert_eq!(many[0].choices.len(), MAX_CHOICES);
}

#[test]
fn what_is_no_form_is_refused_with_the_reason_and_the_question_it_is_about() {
    let one = json!({"question": "¿Cuál?", "options": ["a1", "b1"]});
    for bad in [json!({}), json!({"questions": []}), json!({"questions": "¿Cuál?"})] {
        assert!(asked(bad.clone()).unwrap_err().starts_with("ask_user: «questions»"), "{bad}");
    }
    let five = json!({"questions": vec![one.clone(); MAX_QUESTIONS + 1]});
    assert!(asked(five).unwrap_err().contains("como mucho 4 preguntas"));
    for bad in [json!({"options": ["a1", "b1"]}), json!({"question": "¿Cuál?"}), json!({"question": "¿Cuál?", "options": ["a1", "A1", "Otra"]})] {
        let why = asked(json!({"questions": [one.clone(), bad.clone()]})).unwrap_err();
        assert!(why.starts_with("ask_user: pregunta 2: "), "{bad}: {why}");
    }
}

#[test]
fn an_answer_is_one_choice_several_where_they_are_allowed_own_words_or_the_recommendation() {
    let form = two();
    let (scope, format) = (&form.questions[0], &form.questions[1]);
    assert_eq!(scope.answer(&Reply::Picked(vec![1])).as_deref(), Some("Todos"));
    assert_eq!(format.answer(&Reply::Picked(vec![2, 0, 2])).as_deref(), Some("Markdown + JSON"), "in the order of the screen");
    assert_eq!(scope.answer(&Reply::Leave).as_deref(), Some("Solo este chat (lo decide Aether)"));
    assert_eq!(scope.answer(&Reply::Own("  los de\nhoy ".into())).as_deref(), Some("los de hoy"));
    for nothing in [Reply::Picked(vec![]), Reply::Picked(vec![0, 1]), Reply::Picked(vec![9]), Reply::Own(" \n".into())] {
        assert_eq!(scope.answer(&nothing), None, "{nothing:?}");
    }
    assert_eq!(scope.answer(&Reply::Own("x".repeat(OWN_CHARS + 50))).unwrap().chars().count(), OWN_CHARS);
}

#[test]
fn the_users_message_has_a_line_per_question_and_never_reads_as_a_yes_to_a_card() {
    let form = two();
    let replies = [Reply::Picked(vec![0]), Reply::Picked(vec![0, 1])];
    assert_eq!(form.said(&replies).unwrap(), format!("Alcance{BETWEEN}Solo este chat\nFormato{BETWEEN}Markdown + PDF"));
    assert_eq!(form.said(&replies[..1]), None, "every question has its answer");
    let single = Form { id: 1, questions: form.questions[..1].to_vec() };
    assert_eq!(single.said(&[Reply::Picked(vec![1])]).unwrap(), "Todos", "a single answer stands alone");
    let yes = single.said(&[Reply::Own("sí".into())]).unwrap();
    assert_eq!(yes, format!("Alcance{BETWEEN}sí"));
    assert!(!matches!(protocol::parse_answer(&yes), protocol::Answer::Yes | protocol::Answer::Phrase));
}

#[test]
fn the_model_reads_the_request_its_answers_and_that_they_authorize_nothing() {
    let answered = open("exporta el historial").answered(&[Reply::Leave, Reply::Own("texto plano".into())], 10_000).unwrap();
    assert_eq!(answered.request, format!("exporta el historial{DECIDED}- Qué chats exporto{BETWEEN}Solo este chat (lo decide Aether)\n- En qué formato{BETWEEN}texto plano"));
    assert!(answered.brief.starts_with(&answered.request), "{}", answered.brief);
    assert_eq!((asked_for(&answered.brief), chosen(&answered.brief).as_str()), ("exporta el historial", "exporta el historial\ntexto plano"));
    assert!(is_brief(&answered.brief) && !is_brief(&answered.request));
    assert!(answered.brief.contains("Responder no autoriza ninguna acción") && answered.brief.contains("no vuelvas a preguntar lo mismo"));
    assert!(!answered.brief.contains('?') && !answered.brief.contains('¿'), "it would read as a question of the user's: {}", answered.brief);
    assert!(open("x").answered(&[Reply::Leave], 10_000).is_none());
}

/// What the model asked is not what the user ordered: neither a place to build nor a search on the internet.
#[test]
fn the_words_of_a_question_are_never_an_order_of_the_users() {
    use crate::aether::build_location::{classify_request, Destination};
    let ask = |request: &str, text: &str, choices: [&str; 2], reply: Reply| {
        let questions = asked(json!({"questions": [{"question": text, "options": choices}]})).unwrap();
        Open { form: Form { id: 1, questions }, request: request.to_owned() }.answered(&[reply], 10_000).unwrap()
    };
    let cloud = ask("compila el proyecto en la VM", "¿Cómo quieres el resultado?", ["Binario en mi PC", "Solo el informe"], Reply::Picked(vec![0]));
    assert_eq!(classify_request(&cloud.request), Destination::Cloud, "the request already named the place");
    let changed = ask("compila el proyecto en la VM", "¿Dónde lo compilo?", ["Compila en mi PC", "Compila en la nube (VM)"], Reply::Picked(vec![0]));
    assert_eq!(classify_request(&changed.request), Destination::Local, "the last explicit choice wins");
    let asked = ask("¿puedes compilar el proyecto?", "¿Dónde lo compilo?", ["Compila en mi PC", "Compila en la nube (VM)"], Reply::Picked(vec![1]));
    assert_eq!(classify_request(&asked.request), Destination::Cloud, "a request worded as a question does not undo the choice");
    let here = ask("compila el proyecto", "¿Dónde lo compilo?", ["Compila en mi PC", "Compila en la nube (VM)"], Reply::Picked(vec![0]));
    assert_eq!(classify_request(&here.request), Destination::Local, "the user chose it");
    let left = ask("compila el proyecto", "¿Lo compilo en este PC?", ["Compila en mi PC", "Compila en la nube (VM)"], Reply::Leave);
    assert_eq!(classify_request(&left.request), classify_request("compila el proyecto"), "left to AETHER, no place was chosen");

    let web = ask("compara los motores de voz", "¿Busco también en internet?", ["No, con lo que ya leí", "Sí"], Reply::Picked(vec![0]));
    assert_eq!((web.own.as_str(), asked_for(&web.request)), ("compara los motores de voz", "compara los motores de voz"));
    let range = ask("resume el informe", "¿Le paso todo el historial al agente?", ["No, solo el resumen", "Sí"], Reply::Picked(vec![0]));
    assert!(crate::aether::recall::Range::parse(asked_for(&range.request)).is_none(), "{}", range.request);
    let offline = ask("compara los motores de voz", "¿Con qué fuentes?", ["Sin internet", "Todas"], Reply::Picked(vec![0]));
    assert!(crate::aether::research::opted_out(&chosen(&offline.request)), "a choice can close the search");
    assert!(!crate::aether::research::opted_out(&chosen(&web.request)));
    let typed = ask("compara los motores de voz", "¿Con qué fuentes?", ["Las del proyecto", "Todas"], Reply::Own("no uses internet".into()));
    assert_eq!(typed.own, "compara los motores de voz\nno uses internet", "what the user writes does count");

    // A second form of the same request: its own words are still the first ones.
    let again = ask(&web.request, "¿En qué formato?", ["Tabla", "Texto"], Reply::Picked(vec![0]));
    assert_eq!(asked_for(&again.request), "compara los motores de voz");
    assert_eq!(chosen(&again.request), "compara los motores de voz\nNo, con lo que ya leí\nTabla");
}

/// What reads the whole prompt of the answers for something else than the model: one «sí» for several actions, and the
/// second agent of a pair.
#[test]
fn a_form_neither_joins_actions_under_one_yes_nor_loses_the_second_agent() {
    use crate::aether::{backlog, batch, protocol::Call};
    let one = open("borra el agente de pruebas").answered(&[Reply::Leave, Reply::Leave], 10_000).unwrap();
    assert!(batch::joint(&one.brief), "the prompt has words that would join them");
    assert!(!batch::joint(&chosen(&one.brief)), "the user asked for nothing collective");
    let pair = open("Lanza dos agentes: uno para revisar el login y otro para revisar el pago").answered(&[Reply::Leave, Reply::Leave], 10_000).unwrap();
    let first = Call { tool: "start_agent".into(), args: json!({"task": "revisar el login"}) };
    assert!(backlog::MissingAgent::after_ask(&pair.brief, &first).is_some());
    assert!(backlog::paired_start_requires_confirmation(&pair.request));
}

#[test]
fn a_long_request_gives_way_before_the_answers_do() {
    let limit = 2_000;
    let answered = open(&"ñ".repeat(5_000)).answered(&[Reply::Picked(vec![1]), Reply::Picked(vec![2])], limit).unwrap();
    assert!(answered.brief.chars().count() <= limit, "{}", answered.brief.chars().count());
    assert!(answered.brief.contains(&format!("- Qué chats exporto{BETWEEN}Todos\n- En qué formato{BETWEEN}JSON")) && answered.brief.ends_with(BRIEF));
    assert!(answered.request.chars().count() > 5_000, "what the user asked for is kept whole apart from the prompt");
}

#[test]
fn the_conversation_keeps_the_questions_after_the_words_that_lead_to_them() {
    let kept = written("Encontré dos sitios.\n", &two().questions);
    assert_eq!(kept, "Encontré dos sitios.\n\n- **Alcance** · ¿Qué chats exporto? Solo este chat / Todos\n- **Formato** · ¿En qué formato? Markdown / PDF / JSON");
    assert!(written("", &two().questions).starts_with("- **Alcance**"));
}

#[test]
fn the_form_on_the_wire_is_a_type_of_its_own() {
    let wire = serde_json::to_value(AetherEvent::Questions { form: Form { id: 3, questions: two().questions[..1].to_vec() } }).unwrap();
    assert_eq!(wire, json!({"type": "questions", "form": {"id": 3, "questions": [{
        "topic": "Alcance", "text": "¿Qué chats exporto?", "several": false,
        "choices": [{"label": "Solo este chat", "detail": "Rápido"}, {"label": "Todos", "detail": "Tarda más"}],
    }]}}));
}
