use super::*;
use super::web_research_tests::{fake, sample, DIRECT, DIRECT_QUERY};

#[test]
fn natural_public_questions_and_typos_run_through_model_web_search_without_stalling() {
    for (text, query) in [
        ("investiga, que benificios tengo con la suscripcion de google ai ultra", "beneficios suscripcion Google AI Ultra"),
        ("¿Qué beneficios incluye la suscripción a Google AI Ultra?", "beneficios suscripcion Google AI Ultra"),
        ("proyectos de participantes en la hackmas de fly.io", "proyectos participantes Hackmas fly.io"),
        ("¿Qué se sabe de la Hackmas de fly.io?", "Hackmas fly.io"),
    ] {
        let call = serde_json::json!({"calls":[{"tool":"web_search","args":{"query":query}}]}).to_string();
        let r = rig(&[&call, r#"{"say":"Resumen verificado sobre el tema."}"#], none());
        let sent = fake(&r, Ok(sample()));
        let reply = r.aether.say(text).unwrap().reply;
        assert!(!reply.contains("¿Buscar en internet"), "Mode::Auto must not stall: {reply}");
        assert_eq!(*sent.lock().unwrap(), [query]);
        assert!(reply.contains("https://science.nasa.gov/eclipses/"), "{reply}");
        assert_eq!(r.aether.say("muéstrame lo que encontraste").unwrap().reply, reply);
        assert_eq!(sent.lock().unwrap().len(), 1, "Show must reuse final reply without re-searching");
    }
}

#[test]
fn multilingual_and_continuation_queries_run_directly_in_mode_auto_even_with_selected_agent() {
    let question = "Quels projets ont participé ? Je voudrais les sources.";
    let call = serde_json::json!({"calls":[{"tool":"web_search","args":{"query":"projets participants Hackmas fly.io"}}]}).to_string();
    let r = rig(&[
        &call,
        r#"{"say":"Voici les projets vérifiés."}"#,
        r#"{"calls":[{"tool":"web_search","args":{"query":"Google AI Ultra benefits pricing"}}]}"#,
        r#"{"say":"Google AI Ultra inclut des limites étendues."}"#,
    ], none());
    let sent = fake(&r, Ok(sample()));
    let reply = r.aether.say(question).unwrap().reply;
    assert!(reply.contains("Voici les projets") && reply.contains("NASA"), "{reply}");
    let cont = r.aether.say_scoped("ya que estamos investigalo", false, Some("radar-row-123456")).unwrap().reply;
    assert!(cont.contains("Google AI Ultra") && cont.contains("NASA"), "{cont}");
    assert_eq!(*sent.lock().unwrap(), ["projets participants Hackmas fly.io", "Google AI Ultra benefits pricing"]);
}

#[test]
fn show_reuses_evidence_and_unquoting_creates_a_variant_not_a_literal_search() {
    let r = rig(&[r#"{"say":"No hay resultados previos en esta conversación."}"#], none());
    let sent = fake(&r, Ok(sample()));
    let request = "Buscar en internet: las bases de la hackaton \"hackmas\" de fly.io";
    let query = "las bases de la hackaton \"hackmas\" de fly.io";
    let first = r.aether.say(request).unwrap().reply;
    assert!(first.contains("NASA"), "{first}");
    assert_eq!(r.aether.say("muéstrame lo que encontraste").unwrap().reply, first);
    assert_eq!(sent.lock().unwrap().len(), 1);
    r.aether.say("quita las comillas y busca otra vez").unwrap();
    assert_eq!(*sent.lock().unwrap(), [query.to_owned(), query.replace('"', "")]);
    r.aether.forget();
    let reply = r.aether.say("muéstrame lo que encontraste").unwrap().reply;
    assert!(!reply.contains("NASA"));
    assert_eq!(sent.lock().unwrap().len(), 2);
}

#[test]
fn show_after_a_failed_new_question_never_replays_the_previous_answer() {
    let r = rig(&[], none());
    let first = fake(&r, Ok(sample()));
    assert!(r.aether.say(DIRECT).unwrap().reply.contains("NASA"));
    let second = fake(&r, Err("private transport details"));
    let other = "Buscar en internet: fuentes públicas sobre volcanes";
    let failure = r.aether.say(other).unwrap().reply;
    let shown = r.aether.say("muéstrame lo que encontraste").unwrap().reply;
    assert_eq!(shown, failure);
    assert!(!shown.contains("NASA") && !shown.contains("private transport details"));
    assert_eq!(*first.lock().unwrap(), [DIRECT_QUERY]);
    assert_eq!(*second.lock().unwrap(), ["fuentes públicas sobre volcanes"]);
}

#[test]
fn provider_switch_without_active_search_reaches_model_and_after_search_switches_web_provider() {
    let r = rig(&[
        r#"{"say":"Usa /provider para cambiar el modelo del chat."}"#,
        r#"{"say":"Resultados de Exa."}"#,
    ], none());
    let sent = fake(&r, Ok(sample()));
    // PR #115: bare "Cambiar de proveedor" with no active web search must not return NO_QUERY.
    let chat_switch = r.aether.say("Cambiar de proveedor").unwrap().reply;
    assert!(chat_switch.contains("/provider") && !chat_switch.contains("No hay una consulta pública"), "{chat_switch}");
    assert!(sent.lock().unwrap().is_empty());

    let retried = Arc::new(Mutex::new(Vec::new()));
    let calls = retried.clone();
    *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new(
        "Exa", "Exa MCP", move |query, _| {
            calls.lock().unwrap().push(query.to_owned());
            Ok(sample())
        },
    ));
    r.aether.say(DIRECT).unwrap();
    let reply = r.aether.say("búscalo en Exa").unwrap().reply;
    assert!(reply.contains("Exa") && reply.contains("NASA"), "{reply}");
    assert_eq!(*retried.lock().unwrap(), [DIRECT_QUERY]);
    r.aether.set_plan_mode(true);
    let blocked = r.aether.say("Reintentar búsqueda").unwrap().reply;
    assert!(blocked.contains("modo plan"), "{blocked}");
    assert_eq!(*sent.lock().unwrap(), [DIRECT_QUERY]);
    assert_eq!(retried.lock().unwrap().len(), 1);
}

#[test]
fn weak_native_sources_offer_a_choice_without_resending_the_question() {
    use crate::web_research::{native_evidence, NativeSearch};
    let request = "Buscar en internet: ¿Qué se sabe de la Hackmas de fly.io?";
    let query = "¿Qué se sabe de la Hackmas de fly.io?";
    let r = rig(&[r#"{"say":"El evento de Sprites."}"#], none());
    let unrelated = native_evidence("No pude confirmar el evento.", vec![
        ("Blog".into(), "https://fly.io/articles/".into()),
        ("Hack-mas".into(), "https://community.fly.io/t/123".into()),
    ], None).unwrap();
    let primary = fake(&r, Ok(unrelated));
    let direct = native_evidence("El evento de Sprites.", vec![
        ("Hack-mas".into(), "https://fly.io/events/".into()),
    ], None).unwrap();
    let retried = Arc::new(Mutex::new(Vec::new()));
    let (calls, answer) = (retried.clone(), direct.clone());
    *r.aether.test_web_fallback.lock().unwrap() = Some(NativeSearch::new(
        "Exa", "Exa MCP", move |query, _| {
            calls.lock().unwrap().push(query.to_owned());
            Ok(answer.clone())
        },
    ));
    let first = r.aether.say(request).unwrap().reply;
    assert!(first.contains("Fuentes de Claude Code") && first.contains("https://fly.io/articles/"));
    assert!(first.contains("Exa") && first.contains("«Cambiar de proveedor»"), "{first}");
    assert!(r.aether.web_decision().contains("contrastar"));
    assert_eq!(r.aether.say("muéstrame lo que encontraste").unwrap().reply, first);
    assert!(retried.lock().unwrap().is_empty());
    let second = r.aether.say("Cambiar de proveedor").unwrap().reply;
    assert!(second.contains("Fuentes de Exa") && second.contains("https://fly.io/events/"), "{second}");
    assert_eq!(*primary.lock().unwrap(), [query]);
    assert_eq!(*retried.lock().unwrap(), [query]);

    let matched = fake(&r, Ok(direct));
    let third = r.aether.say(request).unwrap().reply;
    assert!(third.contains("Fuentes de Claude Code") && !third.contains("«Cambiar de proveedor»"), "{third}");
    assert_eq!(*matched.lock().unwrap(), [query]);
}

#[test]
fn an_official_page_can_still_leave_the_requested_detail_unanswered() {
    let request = "Buscar en internet: proyectos de participantes en la hackmas de fly.io";
    let query = "proyectos de participantes en la hackmas de fly.io";
    let r = rig(&[], none());
    let partial = crate::web_research::native_evidence(
        "⚠ El resultado explica las bases del evento, no los proyectos presentados.",
        vec![("Hack-mas".into(), "https://fly.io/hackmas/".into())], None,
    ).unwrap();
    let calls = fake(&r, Ok(partial));
    let reply = r.aether.say(request).unwrap().reply;
    assert!(reply.contains("https://fly.io/hackmas/") && reply.contains("no los proyectos"));
    assert!(reply.contains("Exa") && reply.contains("«Cambiar de proveedor»"), "{reply}");
    assert_eq!(*calls.lock().unwrap(), [query]);
    assert_eq!(r.memory.audit_list(10).iter().filter(|a| a.action_kind == "web_search").count(), 1);
}

#[test]
fn fetch_rejects_unprovenanced_or_unsafe_urls_before_dns() {
    for url in [
        "https://invented.example/unmentioned",
        "https://fly.io/?token=secret",
        "https://localhost/",
    ] {
        let call = serde_json::json!({"calls":[{"tool":"web_fetch","args":{"url":url}}]}).to_string();
        let r = rig(&[&call, r#"{"say":"No se leyó esa URL."}"#], none());
        let sent = fake(&r, Ok(sample()));
        let reply = r.aether.say("Lee la página https://fly.io/hackmas/").unwrap().reply;
        assert!(reply.contains("No se leyó esa URL."), "{url}: {reply}");
        assert!(sent.lock().unwrap().is_empty());
        assert!(!r.memory.audit_list(100).iter().any(|row| row.action_kind == "web_fetch"));
    }
}

#[test]
fn bidirectional_taint_blocks_local_tools_after_web_and_web_after_local_read() {
    // 1. After web_search succeeds, a refined 2nd search is allowed, a duplicate is refused,
    //    local/mutating tools are refused, and web-action buttons in options are filtered.
    let step1 = serde_json::json!({"calls":[
        {"tool":"web_search","args":{"query":"Google AI Ultra"}},
        {"tool":"web_search","args":{"query":"Google AI Ultra"}},
        {"tool":"web_search","args":{"query":"Google AI Ultra precio mensual"}},
        {"tool":"read_file","args":{"folder":"proj","path":"notes.md"}}
    ]}).to_string();
    let step2 = serde_json::json!({
        "say":"Resumen estructurado de Google AI Ultra.",
        "options":["Buscar en internet", "Comparar con Pro"]
    }).to_string();
    let r = rig(&[&step1, &step2], none());
    let calls = fake(&r, Ok(sample()));
    let reply = r.aether.say("qué incluye google ai ultra y cuánto cuesta").unwrap().reply;
    assert_eq!(*calls.lock().unwrap(), ["Google AI Ultra", "Google AI Ultra precio mensual"]);
    assert!(reply.contains("Resumen estructurado") && reply.contains("Fuentes de Claude Code"), "{reply}");
    let offered: Vec<String> = r.events().into_iter().filter_map(|e| match e {
        AetherEvent::Options { options } => Some(options),
        _ => None,
    }).flatten().collect();
    assert!(offered.contains(&"Comparar con Pro".to_owned()) && !offered.iter().any(|o| o == "Buscar en internet"), "{offered:?}");

    // 2. After a local read succeeds in a turn, outgoing web_search is refused.
    let r2 = rig(&[], none());
    let read_then_web = serde_json::json!({"calls":[
        {"tool":"read_file","args":{"folder":r2.folder.to_string_lossy(),"path":"notes.md"}},
        {"tool":"web_search","args":{"query":"calendario de eclipses"}}
    ]}).to_string();
    {
        let mut replies = r2.seq.replies.lock().unwrap();
        replies.push_back(read_then_web);
        replies.push_back(r#"{"say":"Leí las notas locales."}"#.into());
    }
    let calls2 = fake(&r2, Ok(sample()));
    let reply2 = r2.aether.say("revisa notes.md y busca eclipses").unwrap().reply;
    assert!(reply2.contains("Leí las notas locales."), "{reply2}");
    assert!(calls2.lock().unwrap().is_empty(), "local read must taint the turn against outgoing web egress");
    assert!(r2.prompts().iter().any(|p| p.contains("tras leer datos locales")), "expected local-taint refusal in tool output");

    // 3. Discovery tools (list_projects) also taint against outgoing web_search (preventing duplicate footers / leakage),
    //    and envelope reply.tasks are dropped once web_tainted is true.
    let list_then_web = serde_json::json!({"calls":[
        {"tool":"list_projects","args":{}},
        {"tool":"web_search","args":{"query":"calendario de eclipses"}}
    ]}).to_string();
    let r3 = rig(&[&list_then_web, r#"{"say":"Listado local."}"#], none());
    let calls3 = fake(&r3, Ok(sample()));
    let reply3 = r3.aether.say("lista proyectos y busca eclipses").unwrap().reply;
    assert!(reply3.contains("Listado local."), "{reply3}");
    assert!(calls3.lock().unwrap().is_empty());

    let web_with_tasks = serde_json::json!({
        "calls":[{"tool":"web_search","args":{"query":"beneficios Google AI Ultra"}}],
        "tasks":["abrir un archivo local"]
    }).to_string();
    let final_with_tasks = serde_json::json!({
        "say":"Beneficios verificados.",
        "tasks":["modificar config local"]
    }).to_string();
    let r4 = rig(&[&web_with_tasks, &final_with_tasks], none());
    fake(&r4, Ok(sample()));
    let reply4 = r4.aether.say("sin embargo, investígalo").unwrap().reply;
    assert!(reply4.contains("Beneficios verificados.") && reply4.contains("Fuentes de Claude Code"), "{reply4}");
    assert!(r4.aether.pending_tasks().is_empty(), "web-tainted envelope turn must ignore reply.tasks");
}

#[test]
fn non_opt_out_phrases_and_descendant_session_ids_respect_boundaries() {
    // "sin embargo, investígalo", "no tienes acceso a internet?" and "no quiero datos locales, búscalo en internet"
    // must not be falsely blocked by declines_lookup.
    for msg in [
        "sin embargo, investígalo",
        "no tienes acceso a internet?",
        "no quiero datos locales, búscalo en internet",
    ] {
        let call = serde_json::json!({"calls":[{"tool":"web_search","args":{"query":"Google AI Ultra"}}]}).to_string();
        let r = rig(&[&call, r#"{"say":"Resultado verificado."}"#], none());
        let calls = fake(&r, Ok(sample()));
        let reply = r.aether.say(msg).unwrap().reply;
        assert!(reply.contains("Fuentes de Claude Code"), "{msg}: {reply}");
        assert_eq!(*calls.lock().unwrap(), ["Google AI Ultra"]);
    }

    // Descendant knownSessionIds registered by selected_session_with must be rejected from outgoing web_search.
    let leak_child = serde_json::json!({"calls":[{"tool":"web_search","args":{"query":"estado child-secret-999"}}]}).to_string();
    let seq = Arc::new(Seq {
        replies: Mutex::new([leak_child, r#"{"say":"No se envió el id hijo."}"#.into()].into_iter().collect()),
        prompts: Mutex::new(vec![]),
    });
    let r = rig_events(seq.clone() as Arc<dyn Provider>, seq, none(), |store, cwd| {
        let mut child = AgentEvent::new(Agent::Claude, "child-secret-999", crate::collector::now_ms(), Kind::Prompt);
        child.parent_session_id = Some("parent-session-111".into());
        child.project = Some(cwd.to_owned());
        store.push(child);
    });
    let calls = fake(&r, Ok(sample()));
    let reply = r.aether.say_scoped("busca información", false, Some("parent-session-111")).unwrap().reply;
    assert!(reply.contains("No se envió el id hijo."), "{reply}");
    assert!(calls.lock().unwrap().is_empty(), "descendant knownSessionId must be rejected by dynamic denylist");
}

#[test]
fn asking_again_goes_to_the_engine_that_searched_not_to_the_one_selected_since() {
    let r = rig(&[], none());
    let quoted = "las bases de la hackaton \"hackmas\" de fly.io";
    let claude = fake(&r, Ok(sample()));
    r.aether.say(&format!("Buscar en internet: {quoted}")).unwrap();
    // The user picks another engine: a retry or a variant is still the same search. Only an explicit change moves it.
    let codex = super::web_research_tests::provider(&r, Ok(sample()));
    r.aether.assistant.set_openai(codex.clone());
    r.aether.assistant.set_engine("openai", false, 1).unwrap();
    for (again, sent) in [("Reintentar búsqueda", quoted.to_owned()), ("Buscar en internet", quoted.to_owned()), ("sin comillas", quoted.replace('"', ""))] {
        let before = claude.lock().unwrap().len();
        r.aether.say(again).unwrap();
        assert_eq!(claude.lock().unwrap()[before..], [sent], "{again}");
        assert!(codex.calls.lock().unwrap().is_empty(), "{again} changed the provider in silence");
    }
    // A new question is asked to the engine selected now.
    let other = "fuentes públicas sobre volcanes";
    r.aether.say(&format!("Buscar en internet: {other}")).unwrap();
    assert_eq!(*codex.calls.lock().unwrap(), [other]);
}

#[test]
fn an_accepted_offer_and_its_retry_keep_the_engine_that_made_the_offer() {
    // Answered without a search: «Buscar en internet» still looks up that same question.
    let r = rig(&[r#"{"say":"No la conozco."}"#], none());
    let question = "¿Qué se sabe de la Hackmas de fly.io?";
    let claude = fake(&r, Ok(sample()));
    r.aether.say(question).unwrap();
    assert!(claude.lock().unwrap().is_empty());
    let codex = super::web_research_tests::provider(&r, Ok(sample()));
    r.aether.assistant.set_openai(codex.clone());
    r.aether.assistant.set_engine("openai", false, 1).unwrap();
    for (step, count) in [("Buscar en internet", 1), ("Reintentar búsqueda", 2)] {
        r.aether.say(step).unwrap();
        assert_eq!(*claude.lock().unwrap(), vec![question; count], "{step}");
    }
    assert!(codex.calls.lock().unwrap().is_empty());
}

#[test]
fn capability_question_followed_by_switch_provider_handles_each_intent() {
    let capability_prompt = "hola aether, estoy utilizando opencode/deepseek como tu modelo, me podrias confirmar si tienes salida a internet?";
    for engine in ["opencode", "deepseek", "agy"] {
        let r = rig(&[
            r#"{"say":"Tengo búsquedas públicas habilitadas mediante Exa; no probé la conexión en este turno."}"#,
            r#"{"say":"Tengo búsquedas públicas habilitadas mediante Exa; no probé la conexión en este turno."}"#,
        ], none());
        let calls = Arc::new(Mutex::new(Vec::new()));
        let sent = calls.clone();
        *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new("Exa", "Exa", move |query, _| {
            sent.lock().unwrap().push(query.to_owned());
            Ok(sample())
        }));
        r.aether.assistant.set_opencode(r.seq.clone());
        r.aether.assistant.set_deepseek(r.seq.clone());
        r.aether.assistant.set_engine(engine, false, 1).unwrap();

        let first = r.aether.say(capability_prompt).unwrap().reply;
        assert!(
            first.contains("búsquedas públicas") && first.contains("no probé la conexión") && !first.contains("tema público"),
            "{engine}: {first}"
        );
        let second = r.aether.say("Cambiar de proveedor").unwrap().reply;
        assert!(
            second.contains("/provider") && second.contains(engine)
                && !second.contains("No hay una consulta pública") && !second.contains("tema público"),
            "{engine}: {second}"
        );
        // Reverse order and scoped chat keep the same intent separation.
        let third = r.aether.say_scoped(capability_prompt, false, Some("radar-1")).unwrap().reply;
        assert!(third.contains("búsquedas públicas") && third.contains("no probé la conexión"), "{engine}: {third}");
        let fourth = r.aether.say_scoped("Cambiar de proveedor", false, Some("radar-1")).unwrap().reply;
        assert!(fourth.contains("/provider") && !fourth.contains("No hay una consulta pública"), "{engine}: {fourth}");
        assert!(calls.lock().unwrap().is_empty());
        assert_eq!(r.prompts().len(), 2, "only capability questions reach the model; switch-provider stays local");
        assert!(r.prompts().iter().all(|p| p.contains("Web search: enabled") && p.contains("Connectivity is not probed")));
        assert_eq!(r.memory.audit_list(100).iter().filter(|row| row.action_kind == "web_search").count(), 0);
    }
}

#[test]
fn switch_provider_targets_and_non_web_intervening_turns_respect_intent() {
    let r = rig(&[], none());
    let before_engine = r.aether.assistant.engine_settings().engine;
    let to_claude = r.aether.say("cambia de proveedor a claude").unwrap().reply;
    assert!(to_claude.contains("/provider claude") && !to_claude.contains("No hay una consulta pública"), "{to_claude}");
    let to_codex = r.aether.say("quiero cambiar de proveedor a codex").unwrap().reply;
    assert!(to_codex.contains("/provider openai"), "{to_codex}");
    let to_tavily = r.aether.say("cambiar el proveedor de búsqueda web a tavily").unwrap().reply;
    assert!(to_tavily.contains("/web proveedor tavily"), "{to_tavily}");
    assert_eq!(r.aether.assistant.engine_settings().engine, before_engine, "chat text must not mutate settings silently");

    for non_switch in [
        "implementa un botón para cambiar de proveedor",
        "dile a codex que cambie de proveedor",
    ] {
        let r = rig(&[r#"{"say":"Seguimos en el chat."}"#], none());
        let reply = r.aether.say(non_switch).unwrap().reply;
        assert_eq!(reply, "Seguimos en el chat.", "{non_switch}: {reply}");
        assert!(!r.prompts().is_empty(), "{non_switch}");
    }

    // After a web search, an unrelated turn supersedes the web-provider switch context.
    let r = rig(&[
        r#"{"say":"Tengo búsquedas públicas habilitadas; no probé la conexión en este turno."}"#,
    ], none());
    let primary = fake(&r, Ok(sample()));
    let retried = Arc::new(Mutex::new(Vec::new()));
    let calls = retried.clone();
    *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new("Exa", "Exa", move |query, _| {
        calls.lock().unwrap().push(query.to_owned());
        Ok(sample())
    }));
    assert!(r.aether.say(DIRECT).unwrap().reply.contains("NASA"));
    let capability = r.aether.say("hola aether, estoy utilizando opencode/deepseek como tu modelo, me podrias confirmar si tienes salida a internet?").unwrap().reply;
    assert!(capability.contains("búsquedas públicas") && capability.contains("no probé la conexión"), "{capability}");
    let switch = r.aether.say("Cambiar de proveedor").unwrap().reply;
    assert!(switch.contains("/provider") && !switch.contains("NASA") && !switch.contains("No hay una consulta pública"), "{switch}");
    assert_eq!(*primary.lock().unwrap(), [DIRECT_QUERY]);
    assert!(retried.lock().unwrap().is_empty(), "must not rerun the superseded web search on Exa");
}
