//! Exercise the same provider capability used in production; ordinary model calls
//! and native public requests have separate recorders.
use super::*;
use crate::assistant::api::Engine;
use crate::web_research::{native_evidence, NativeAnswer};

pub(super) const REQUEST: &str = "Investiga el calendario de eclipses";

pub(super) fn sample() -> NativeAnswer {
    native_evidence("El próximo eclipse será visible en Chile.", vec![
        ("NASA Eclipse Calendar".into(), "https://science.nasa.gov/eclipses/".into()),
    ], None).unwrap()
}

pub(super) struct SearchProvider {
    pub(super) calls: Arc<Mutex<Vec<String>>>,
    result: Result<NativeAnswer, String>,
    ordinary: Arc<Seq>,
}

impl Provider for SearchProvider {
    fn name(&self) -> &'static str { "claude" }
    fn model(&self) -> String { "search-model".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn native_search(&self) -> Option<crate::web_research::NativeSearch> {
        let (calls, result) = (self.calls.clone(), self.result.clone());
        Some(crate::web_research::NativeSearch::telling("Claude Code", "Claude Code · WebSearch", move |query, _, found| {
            calls.lock().unwrap().push(query.to_owned());
            if let Ok(answer) = &result { found(answer.sources.len()); }
            result.clone()
        }))
    }
    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        self.ordinary.run(prompt, stop, limits)
    }
}

pub(super) fn provider(r: &Rig, result: Result<NativeAnswer, &str>) -> Arc<SearchProvider> {
    Arc::new(SearchProvider {
        calls: Arc::new(Mutex::new(Vec::new())),
        result: result.map_err(str::to_owned),
        ordinary: r.seq.clone(),
    })
}

pub(super) fn fake(r: &Rig, result: Result<NativeAnswer, &str>) -> Arc<Mutex<Vec<String>>> {
    let selected = provider(r, result);
    r.aether.assistant.set_claude(selected.clone());
    r.aether.assistant.set_engine("claude", true, 1).unwrap();
    selected.calls.clone()
}

#[test]
fn native_search_answers_in_one_turn_without_a_card_or_another_model() {
    let r = rig(&[], none());
    let calls = fake(&r, Ok(sample()));
    let reply = r.aether.say(REQUEST).unwrap().reply;
    assert!(reply.contains("El próximo eclipse") && reply.contains("Claude Code"), "{reply}");
    assert!(reply.contains("NASA Eclipse Calendar") && reply.contains("https://science.nasa.gov/eclipses/"), "{reply}");
    assert_eq!(*calls.lock().unwrap(), [REQUEST]);
    assert!(r.aether.question_expires().is_none() && r.prompts().is_empty());
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
    assert_eq!(r.says().last(), Some(&reply));
    let audit = r.memory.audit_list(100);
    let web = audit.iter().filter(|a| a.action_kind == "web_search").collect::<Vec<_>>();
    assert_eq!(web.len(), 1);
    assert!(!web[0].approved_by_user && web[0].execution_status == "auto_ok");
    assert_eq!(web[0].target_session.as_deref(), Some("Claude Code · WebSearch"));
    assert!(!serde_json::to_string(web[0]).unwrap().contains("eclipses"));
}

#[test]
fn a_search_tells_what_it_looks_for_and_with_whom_and_then_how_much_was_found() {
    use super::stages::Stage;
    let r = rig(&[], none());
    fake(&r, Ok(sample()));
    let console = r.aether.console_events();
    r.aether.say(REQUEST).unwrap();
    let (mut told, mut ended) = (Vec::new(), Vec::new());
    for message in console.try_iter() {
        match message {
            ConsoleMessage::Stage { stage, .. } => told.push(stage),
            ConsoleMessage::Event(ConsoleEvent { event: AetherEvent::Tool { tool, .. }, argument, .. }) => ended.push((tool, argument)),
            _ => {}
        }
    }
    let provider = || "Claude Code".to_owned();
    assert_eq!(told, [Stage::Web { query: REQUEST.into(), provider: provider() }, Stage::Results { provider: provider(), count: 1 }]);
    assert_eq!(ended, [("web_search".to_owned(), Some(REQUEST.to_owned()))]);
}

#[test]
fn native_search_respects_the_selected_direct_api_even_when_another_provider_is_named() {
    for api in [Engine::Anthropic, Engine::OpenAi] {
        let r = rig(&[], none());
        let other = fake(&r, Ok(sample()));
        let selected = provider(&r, Ok(sample()));
        r.aether.assistant.set_api(api, selected.clone());
        r.aether.assistant.set_engine(api.id(), false, 1).unwrap();
        let request = "Investiga con Claude Code sobre el calendario de eclipses";
        let reply = r.aether.say(request).unwrap().reply;
        assert!(reply.contains("El próximo eclipse"), "{reply}");
        assert_eq!(*selected.calls.lock().unwrap(), [request]);
        assert_eq!(r.aether.assistant.engine_settings().engine, api.id());
        assert!(other.lock().unwrap().is_empty() && r.prompts().is_empty());
    }
}

#[test]
fn an_unsupported_engine_uses_the_search_only_transport_not_a_named_chat_provider() {
    for engine in ["opencode", "deepseek", "agy"] {
        let r = rig(&[], none());
        r.seq.replies.lock().unwrap().push_back("La respuesta redactada conecta los hallazgos pertinentes. ([enlace inventado](https://invented.example/profile))\n\nFuentes de Exa: https://spoof.example".into());
        let other = provider(&r, Ok(sample()));
        r.aether.assistant.set_api(Engine::OpenAi, other.clone());
        r.aether.assistant.set_opencode(r.seq.clone());
        r.aether.assistant.set_deepseek(r.seq.clone());
        r.aether.assistant.set_engine(engine, false, 1).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let sent = calls.clone();
        *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new(
            "Exa", "Exa MCP", move |query, _| {
                sent.lock().unwrap().push(query.to_owned());
                Ok(sample())
            },
        ));
        let query = "Investiga con OpenAI API sobre eclipses";
        let reply = r.aether.say(query).unwrap().reply;
        assert!(reply.contains("La respuesta redactada conecta los hallazgos pertinentes.")
            && reply.contains("Fuentes de Exa") && reply.contains("science.nasa.gov") && !reply.contains("invented.example")
            && !reply.contains("spoof.example"), "{reply}");
        assert_eq!(*calls.lock().unwrap(), [query]);
        assert_eq!(r.aether.assistant.engine_settings().engine, engine);
        assert!(other.calls.lock().unwrap().is_empty());
        let prompts = r.prompts();
        assert_eq!(prompts.len(), 1, "exactly one standalone synthesis call: {prompts:?}");
        assert!(prompts[0].contains(query) && prompts[0].contains("Resultados estructurados")
            && prompts[0].contains("no confiables") && prompts[0].contains("science.nasa.gov") && !prompts[0].contains("FOUND_ME")
            && !prompts[0].contains("notes.md"), "{}", prompts[0]);
        assert!(r.aether.question_expires().is_none());
        let audit = r.memory.audit_list(100);
        let web = audit.iter().filter(|a| a.action_kind == "web_search").collect::<Vec<_>>();
        assert_eq!(web.len(), 1);
        assert_eq!(web[0].target_session.as_deref(), Some("Exa MCP"));
        assert!(!serde_json::to_string(web[0]).unwrap().contains("eclipses"));
    }
}

#[test]
fn synthesis_keeps_the_subject_when_its_domain_is_a_verified_source() {
    let r = rig(&["La Hack-mas de Fly.io es un concurso público. Visita inventado.org para entrar. Dura una semana."], none());
    r.aether.assistant.set_opencode(r.seq.clone());
    r.aether.assistant.set_engine("opencode", false, 1).unwrap();
    *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new(
        "Exa", "Exa", |_, _| native_evidence("La competición dura una semana.",
            vec![("Hack-mas".into(), "https://fly.io/hackmas/".into())], None),
    ));
    let reply = r.aether.say("Busca en internet la Hackmas de fly.io").unwrap().reply;
    assert!(reply.starts_with("La Hack-mas de Fly.io es un concurso público."), "{reply}");
    assert!(!reply.contains("inventado.org") && reply.contains("https://fly.io/hackmas/"), "{reply}");
}

#[test]
fn a_failed_selected_model_does_not_dump_search_results_or_try_another_provider() {
    let r = rig(&[], none());
    r.aether.assistant.set_opencode(r.seq.clone());
    r.aether.assistant.set_engine("opencode", false, 1).unwrap();
    *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new("Exa", "Exa", |_, _| Ok(sample())));
    let reply = r.aether.say(REQUEST).unwrap().reply;
    assert!(reply.contains("modelo seleccionado") && reply.contains("No se usó otro modelo")
        && !reply.contains("El próximo eclipse") && !reply.contains("science.nasa.gov"), "{reply}");
    assert_eq!(r.prompts().len(), 1, "one failed synthesis attempt, no retry");
    assert_eq!(r.memory.audit_list(100).iter().filter(|row| row.action_kind == "web_search").count(), 1);
}

/// DeepSeek writes in JSON mode when the prompt says «JSON»; the others may wrap their words too. Only the words are shown.
#[test]
fn a_synthesis_written_as_an_envelope_shows_its_words_and_a_heading_of_sources_does_not_hide_a_sentence() {
    let ask = |written: &str| {
        let r = rig(&[], none());
        r.seq.replies.lock().unwrap().push_back(written.into());
        r.aether.assistant.set_deepseek(r.seq.clone());
        r.aether.assistant.set_engine("deepseek", false, 1).unwrap();
        *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new("Exa", "Exa", |_, _| Ok(sample())));
        r.aether.say(REQUEST).unwrap().reply
    };
    for written in [r#"{"say":"El eclipse será total.\nSe verá en España."}"#, "```json\n{\"answer\": \"El eclipse será total.\\nSe verá en España.\"}\n```", "El eclipse será total.\nSe verá en España."] {
        let reply = ask(written);
        assert!(reply.starts_with("El eclipse será total.\nSe verá en España.\n\nFuentes de Exa"), "{written}: {reply}");
    }
    // A model that calls a tool instead of answering gets neither the call nor the raw results shown.
    let reply = ask(r#"{"say":"Leo el archivo.","calls":[{"tool":"read_file","args":{"path":"notes.md"}}]}"#);
    assert!(reply.contains("no pudo redactar") && !reply.contains("read_file"), "{reply}");
    let reply = ask("Fuentes de la NASA confirman la fecha.\nSources agree on it.\n\n**Referencias:**\n- inventada");
    assert!(reply.starts_with("Fuentes de la NASA confirman la fecha.\nSources agree on it.\n\nFuentes de Exa") && !reply.contains("inventada"), "{reply}");
}

/// Under a reply with options, only a question that stands on its own leaves the chat: the rest is about that reply.
#[test]
fn a_follow_up_about_the_offered_options_never_becomes_a_public_search() {
    for about_the_reply in ["investiga la opción 2", "investiga la 2", "busca más opciones", "busca otra solución", "busca la segunda opción", "investiga ambas",
        "investiga más sobre la primera", "investiga cuál conviene más", "investiga los riesgos de cada una", "busca otra forma de hacerlo", "investiga eso mejor",
        "investiga a fondo el plan", "busca la causa", "busca el cliente que no pagó", "search for the second one", "look up another option"] {
        assert!(!research::explicit_followup(about_the_reply), "{about_the_reply}");
    }
    for public in ["busca a tibo, sobre los resets que menciono para navidad", "busca noticias de la NASA", "investiga SQLite contra Postgres",
        "busca en internet la segunda guerra mundial", "buscame a mi"] {
        assert!(research::explicit_followup(public), "{public}");
    }
    let r = rig(&[r#"{"say":"La segunda usa SQLite."}"#], none());
    let sent = Arc::new(Mutex::new(Vec::new()));
    let record = sent.clone();
    *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new("Exa", "Exa", move |query, _| { record.lock().unwrap().push(query.to_owned()); Ok(sample()) }));
    r.aether.assistant.set_engine("agy", false, 1).unwrap();
    r.aether.record_offered_options(&["Migrar los datos del cliente".into(), "Usar SQLite".into()]);
    let reply = r.aether.say("investiga la opción que usa los datos del cliente").unwrap().reply;
    assert!(reply.contains("La segunda usa SQLite") && sent.lock().unwrap().is_empty(), "{reply}");
}

#[test]
fn explicit_public_github_identity_preserves_primary_query_and_constructs_a_bounded_follow_up() {
    assert_eq!(research::topic("Investiga https://github.com/example-user"),
        Some("Investiga github.com example-user".into()));
    // A repository or inferred identity is not treated as a supplied profile.
    assert!(research::topic("Investiga https://github.com/example-user/project").is_none());
    assert!(research::topic("Investiga mi GitHub y busca mi LinkedIn").is_none());
    assert_eq!(research::github_supplementary_query("Busca en internet: DiegoCortes07 GitHub"),
        Some("DiegoCortes07 company LinkedIn public professional profile".into()));
    assert_eq!(research::github_supplementary_query("Investiga github.com example-user"),
        Some("example-user company LinkedIn public professional profile".into()));
    assert!(research::github_supplementary_query("Busca en internet: GitHub").is_none());
    assert!(research::github_supplementary_query("Busca en internet: GitHub Actions").is_none());
    assert_eq!(research::topic("busca a tibo, sobre los resets que menciono para navidad"),
        Some("busca a tibo, sobre los resets que menciono para navidad".into()));
    assert!(research::topic("busca a tibo, sobre los errores de nuestro repo").is_none());
    assert!(research::topic("busca a tibo sin consultar internet").is_none());
}

#[test]
fn connectivity_and_missing_identity_questions_do_not_search_or_infer_private_identity() {
    for engine in ["opencode", "deepseek", "agy"] {
        let r = rig(&[], none());
        let calls = Arc::new(Mutex::new(Vec::new()));
        let sent = calls.clone();
        *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new("Exa", "Exa", move |query, _| {
            sent.lock().unwrap().push(query.to_owned()); Ok(sample())
        }));
        r.aether.assistant.set_opencode(r.seq.clone());
        r.aether.assistant.set_deepseek(r.seq.clone());
        r.aether.assistant.set_engine(engine, false, 1).unwrap();
        let capability = r.aether.say("ahora, tienes salida a internet?").unwrap().reply;
        assert!(capability.contains("búsquedas públicas") && capability.contains("no probé la conexión"), "{capability}");
        let identity = r.aether.say("buscame a mi").unwrap().reply;
        assert!(identity.contains("nombre público o identificador") && identity.contains("GitHub"), "{identity}");
        assert!(calls.lock().unwrap().is_empty() && r.prompts().is_empty());
        assert_eq!(r.memory.audit_list(100).iter().filter(|row| row.action_kind == "web_search").count(), 0);
    }
}

#[test]
fn conversational_capability_questions_answer_without_demanding_a_public_query() {
    for engine in ["opencode", "deepseek", "agy"] {
        for question in [
            "hola aether, estoy utilizando opencode/deepseek como tu modelo, me podrias confirmar si tienes salida a internet?",
            "¿me confirmas si tienes acceso a internet ahora?",
            "¿tienes salida a internet con opencode/deepseek?",
            "hi aether, using deepseek, do you have internet access?",
        ] {
            let r = rig(&[], none());
            let calls = Arc::new(Mutex::new(Vec::new()));
            let sent = calls.clone();
            *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new("Exa", "Exa", move |query, _| {
                sent.lock().unwrap().push(query.to_owned());
                Ok(sample())
            }));
            r.aether.assistant.set_opencode(r.seq.clone());
            r.aether.assistant.set_deepseek(r.seq.clone());
            r.aether.assistant.set_engine(engine, false, 1).unwrap();
            let reply = r.aether.say(question).unwrap().reply;
            assert!(
                reply.contains("búsquedas públicas") && reply.contains("no probé la conexión") && !reply.contains("tema público"),
                "{engine} | {question}: {reply}"
            );
            // A capability question must not leave itself staged as a pending public query.
            let accept = r.aether.say("Buscar en internet").unwrap().reply;
            assert!(accept.contains("No hay una consulta pública"), "{engine} | {question}: {accept}");
            assert!(calls.lock().unwrap().is_empty() && r.prompts().is_empty());
            assert_eq!(r.memory.audit_list(100).iter().filter(|row| row.action_kind == "web_search").count(), 0);
        }
    }
}

#[test]
fn local_work_mentioning_internet_or_paths_is_not_hijacked_as_an_invalid_web_query() {
    // A named local file takes the direct-read path, not the ordinary chat.
    // The fixture has no such file; the truthful local diagnostic must win over web validation.
    let r = rig(&[], none());
    let calls = fake(&r, Ok(sample()));
    let reply = r.aether.say("Investiga por qué falla src/aether/research.rs").unwrap().reply;
    assert_eq!(reply, "No pude consultar contenido en `src/aether/research.rs`. Comprueba la ruta y vuelve a intentarlo.");
    assert!(calls.lock().unwrap().is_empty() && r.prompts().is_empty());
    assert!(!r.memory.audit_list(100).iter().any(|row| row.action_kind == "web_search"));

    for request in [
        "revisa por qué falla la salida a internet con opencode/deepseek",
        "implementa un botón para buscar en internet en src/tui/answer_actions.rs",
        "¿por qué no tienes salida a internet?",
        "¿cómo funciona la salida a internet en este repo?",
    ] {
        let r = rig(&[r#"{"say":"Seguimos en el chat local."}"#], none());
        let calls = fake(&r, Ok(sample()));
        let reply = r.aether.say(request).unwrap().reply;
        assert_eq!(reply, "Seguimos en el chat local.", "{request}: {reply}");
        assert!(calls.lock().unwrap().is_empty() && !r.prompts().is_empty(), "{request}");
    }

    let r = rig(&[], none());
    let calls = fake(&r, Ok(sample()));
    let query = "¿puedes buscar en internet sobre la hackmas de fly.io?";
    let reply = r.aether.say(query).unwrap().reply;
    assert!(reply.contains("NASA") && !reply.contains("no probé la conexión"), "{reply}");
    assert_eq!(*calls.lock().unwrap(), [query]);
}

#[test]
fn github_research_and_a_public_follow_up_use_only_the_current_text_and_structured_sources() {
    for engine in ["opencode", "deepseek", "agy"] {
        let r = rig(&[], none());
        r.seq.replies.lock().unwrap().push_back("DiegoCortes07 mantiene repositorios públicos; los hallazgos apuntan a una empresa, aunque no hay coincidencia verificada. ([inventado](https://fake.example))".into());
        r.aether.assistant.set_opencode(r.seq.clone());
        r.aether.assistant.set_deepseek(r.seq.clone());
        r.aether.assistant.set_engine(engine, false, 1).unwrap();
        let queries = Arc::new(Mutex::new(Vec::new()));
        let recorded = queries.clone();
        *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new("Exa", "Exa MCP", move |query, _| {
            recorded.lock().unwrap().push(query.to_owned());
            if query.contains("LinkedIn") {
                native_evidence("Perfil profesional sin empresa confirmada.", vec![("Perfil".into(), "https://www.linkedin.com/in/example".into())], None)
            } else {
                native_evidence("DiegoCortes07 tiene repositorios públicos.", vec![("GitHub".into(), "https://github.com/DiegoCortes07".into())], None)
            }
        }));
        let answer = r.aether.say("Busca en internet: DiegoCortes07 GitHub").unwrap().reply;
        assert!(answer.contains("DiegoCortes07 mantiene repositorios públicos") && answer.contains("github.com/DiegoCortes07")
            && answer.contains("linkedin.com/in/example") && !answer.contains("sin empresa confirmada")
            && !answer.contains("fake.example"), "{answer}");
        assert_eq!(*queries.lock().unwrap(), ["Busca en internet: DiegoCortes07 GitHub", "DiegoCortes07 company LinkedIn public professional profile"]);
        assert_eq!(r.prompts().len(), 1);
        assert!(r.prompts()[0].contains("Busca en internet: DiegoCortes07 GitHub") && r.prompts()[0].contains("sin empresa confirmada")
            && !r.prompts()[0].contains("FOUND_ME"));
        assert_eq!(r.memory.audit_list(100).iter().filter(|row| row.action_kind == "web_search").count(), 2);
    }

    let r = rig(&[r#"{"say":"Thibault Sottiaux. PRIVATE-CONTEXT."}"#,
        "La búsqueda pública relaciona el tema de los resets navideños con fuentes verificables."], none());
    let queries = Arc::new(Mutex::new(Vec::new()));
    let recorded = queries.clone();
    *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new("Exa", "Exa", move |query, _| {
        recorded.lock().unwrap().push(query.to_owned()); Ok(sample())
    }));
    r.aether.assistant.set_engine("agy", false, 1).unwrap();
    r.aether.say_scoped("quien es tibo, de chatgpt?", false, Some("radar-1")).unwrap();
    r.aether.record_offered_options(&["Detalles privados".into(), "Otra pregunta".into()]);
    let answer = r.aether.say("busca a tibo, sobre los resets que menciono para navidad").unwrap().reply;
    assert!(answer.contains("relaciona el tema") && !answer.contains("PRIVATE-CONTEXT"), "{answer}");
    assert_eq!(*queries.lock().unwrap(), ["busca a tibo, sobre los resets que menciono para navidad"]);
    assert_eq!(r.prompts().len(), 2, "one ordinary turn and one isolated synthesis prompt");
    assert!(!r.prompts()[1].contains("PRIVATE-CONTEXT") && r.prompts()[1].contains("busca a tibo"));
    assert_eq!(r.memory.audit_list(100).iter().filter(|row| row.action_kind == "web_search").count(), 1);
}

#[test]
fn failed_optional_github_expansion_keeps_primary_evidence_and_cancellation_stops_synthesis() {
    let r = rig(&[], none());
    r.seq.replies.lock().unwrap().push_back("Respuesta basada en la búsqueda principal.".into());
    r.aether.assistant.set_engine("agy", false, 1).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let sent = calls.clone();
    *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new("Exa", "Exa", move |query, _| {
        let mut seen = sent.lock().unwrap(); seen.push(query.to_owned());
        if seen.len() == 1 { Ok(sample()) } else { Err("private diagnostic".into()) }
    }));
    let answer = r.aether.say("Busca en internet: DiegoCortes07 GitHub").unwrap().reply;
    assert!(answer.contains("Respuesta basada en la búsqueda principal") && answer.contains("science.nasa.gov")
        && !answer.contains("private diagnostic"), "{answer}");
    assert_eq!(calls.lock().unwrap().len(), 2);
    assert_eq!(r.prompts().len(), 1);
    assert_eq!(r.memory.audit_list(100).iter().filter(|row| row.action_kind == "web_search").count(), 2);

    let r = rig(&[], none());
    r.aether.assistant.set_engine("agy", false, 1).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    let stop = r.aether.stop.clone();
    *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new("Exa", "Exa", move |query, _| {
        record.lock().unwrap().push(query.to_owned());
        stop.store(true, Ordering::SeqCst);
        Ok(sample())
    }));
    let answer = r.aether.say("Busca en internet: DiegoCortes07 GitHub").unwrap().reply;
    assert!(answer.contains("canceló") && r.prompts().is_empty(), "{answer}");
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn a_failed_independent_search_gives_a_safe_next_step_without_another_attempt() {
    for (name, next) in [("Tavily", "revisa la clave"), ("Exa", "configura Tavily")] {
        let r = rig(&[], none());
        r.aether.assistant.set_engine("agy", false, 1).unwrap();
        *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new(
            name, name, |_, _| Err("sensitive-marker".into()),
        ));
        let reply = r.aether.say(REQUEST).unwrap().reply;
        assert!(reply.contains(name) && reply.contains(next) && !reply.contains("sensitive-marker"), "{reply}");
        assert!(r.prompts().is_empty());
        let audit = r.memory.audit_list(100);
        assert_eq!(audit.iter().filter(|a| a.action_kind == "web_search").count(), 1);
    }
}

#[test]
fn a_failed_native_search_does_not_retry_expose_diagnostics_or_fall_back() {
    for failure in [Err("sensitive-marker"), Ok(native_evidence("", Vec::new(), None).unwrap())] {
        let r = rig(&[], none());
        let calls = fake(&r, failure);
        let reply = r.aether.say(REQUEST).unwrap().reply;
        assert_eq!(*calls.lock().unwrap(), [REQUEST]);
        assert!(reply.contains("Claude Code") && !reply.contains("sensitive-marker"), "{reply}");
        assert!(r.aether.question_expires().is_none() && r.prompts().is_empty());
        assert!(!format!("{:?}", r.events()).contains("sensitive-marker"));
        assert!(r.memory.audit_list(100).iter().any(|a| a.action_kind == "web_search" && a.execution_status == "failed"));
    }
}

#[test]
fn web_research_offline_never_opens_a_card_or_sends_a_query() {
    // Isolate this process-wide switch from every other test in the suite.
    if std::env::var_os("RADAR_OFFLINE_SEARCH_TEST").is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["web_research_offline_never_opens_a_card_or_sends_a_query", "--nocapture"])
            .env("RADAR_OFFLINE_SEARCH_TEST", "1").env("AETHER_OFFLINE", "1").status().unwrap();
        assert!(status.success());
        return;
    }
    let r = rig(&[], none());
    let calls = fake(&r, Ok(sample()));
    let reply = r.aether.say(REQUEST).unwrap().reply;
    assert!(reply.contains("sin conexión"), "{reply}");
    let task = "Busca en internet el calendario de eclipses";
    let prompt = crate::aether::edit::handoff::with_task_done_instruction(task.into());
    assert_eq!(prompt, format!("{task} {}", crate::aether::edit::handoff::TASK_DONE_INSTRUCTION));
    assert!(r.aether.say("Investiga con Claude Code volcanes").unwrap().reply.contains("sin conexión"));
    assert!(r.aether.question_expires().is_none());
    assert!(calls.lock().unwrap().is_empty() && r.prompts().is_empty());
}
