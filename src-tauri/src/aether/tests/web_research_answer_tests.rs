//! What the user reads after approving a search: depth, no invented address, and an answer that is not thrown away.
use super::*;

const EVIDENCE: &str = r#"{"evidence":[{"title":"Webb details first stars","url":"https://science.nasa.gov/webb/hebe/","source_passage":"Hebe existed 440 million years after the big bang.","publication_date":"2026-12-18","retrieval_date":"2026-12-21"}]}"#;

#[test]
fn web_research_answer_survives_what_used_to_discard_it() {
    let detailed = "## Precio\\nEl Hotel: 80 € en EE.UU. ([fuente](https://invented.example/x)).\\n\\n| Plan | Precio |\\n|---|---|\\n| A | 10 € |\\n\\nEscribe a ventas@invented.example hoy. Sale el 3 de abril [1].";
    for reply in [format!(r#"{{"say":"{detailed}"}}"#), format!(r#"{{"say":"{detailed} Lo llaman "el nuevo"."}}"#), detailed.replace("\\n", "\n")] {
        let r = rig(&[&reply], none());
        web_research_tests::fake(&r, Ok(EVIDENCE));
        r.aether.say("Investiga el calendario de eclipses").unwrap();
        let answer = r.aether.say("sí").unwrap().reply;
        assert!(answer.contains("### Precio\nEl Hotel: 80 € en EE.UU.") && answer.contains("| A | 10 € |") && answer.contains("Sale el 3 de abril."), "{answer}");
        assert!(!answer.contains("invented") && !answer.contains("no pude resumir"), "{answer}");
    }
}

#[test]
fn web_research_answer_keeps_prices_that_look_like_credentials_and_masks_the_rest() {
    let say = "El millón de tokens: 1,25 US$ de entrada, con contexto máximo en tokens: 1.000.000 y tokens:128K de salida. **Tokens:** 2M en la versión larga. El plan Basic cuesta 10 € al mes. Precio por token: 0,000002 US$, Tokens: 5-10 US$ y max_tokens: 8192. Tokenizador: SentencePiece. Secretario: Marco Rubio. La mínima fue de −18 °C. \
        El ejemplo trae password: hunter2, Authorization: Bearer hunter3, Bearer hunterlargo y tokens: hunterito en su texto.";
    let r = rig(&[&serde_json::json!({ "say": say }).to_string()], none());
    web_research_tests::fake(&r, Ok(EVIDENCE));
    r.aether.say("Investiga el calendario de eclipses").unwrap();
    let answer = r.aether.say("sí").unwrap().reply;
    for kept in ["tokens: 1,25 US$ de entrada", "en tokens: 1.000.000 y tokens:128K de salida", "Tokens: 2M en la versión larga", "El plan Basic cuesta 10 € al mes",
        "por token: 0,000002 US$, Tokens: 5-10 US$ y max_tokens: 8192. Tokenizador: SentencePiece. Secretario: Marco Rubio.", "fue de -18 °C"] {
        assert!(answer.replace("tokens: 128K", "tokens:128K").contains(kept), "{kept}: {answer}");
    }
    assert!(!answer.contains("hunter"), "{answer}");
}

#[test]
fn web_research_answer_never_shows_a_call_or_a_page_on_a_verified_site() {
    for (say, shown) in [
        (r#"{"tool":"web_search","args":{"query":"otra cosa distinta"}}"#, false),
        (r#"{"name":"web_search","arguments":{"query":"otra cosa distinta"}}"#, false),
        ("Uso {'tool':'web_search','args':{'query':'otra cosa'}} ahora mismo", false),
        (r#"Ahora mismo uso {"tool":"list_agents"} para verlo todo"#, false),
        ("La galaxia Hebe es muy antigua. Descarga el informe en science.nasa.gov/otra/pagina ahora mismo.", true),
    ] {
        let r = rig(&[&serde_json::json!({ "say": say }).to_string()], none());
        web_research_tests::fake(&r, Ok(EVIDENCE));
        r.aether.say("Investiga el calendario de eclipses").unwrap();
        let answer = r.aether.say("sí").unwrap().reply;
        assert_eq!(answer.contains("La galaxia Hebe es muy antigua.\n"), shown, "{answer}");
        assert!(!answer.contains("otra/pagina") && !answer.contains("tool\"") && !answer.contains("web_search") && !answer.contains("list_agents"), "{answer}");
    }
}

#[test]
fn web_research_synthesis_is_asked_for_depth_and_fits_every_search_in_the_model_budget() {
    let r = rig(&[r#"{"say":"Uno."}"#, r#"{"say":"Dos."}"#, r#"{"say":"Tres."}"#], none());
    *r.aether.web_search_fake.lock().unwrap() = Some(Arc::new(|query| {
        let round = query.len();
        let rows: Vec<_> = (1..=8).map(|i| serde_json::json!({
            "url": format!("https://example.org/{round}/{i}"), "title": format!("Informe {round}-{i}"),
            "source_passage": "Dato medido en el observatorio. ".repeat(150), "retrieval_date": "2026-12-21"
        })).collect();
        Ok(serde_json::json!({ "evidence": rows }).to_string())
    }));
    let room = crate::assistant::Limits::default().input_bytes;
    r.aether.assistant.set_test_input_cap(room);
    let mut answer = String::new();
    for request in ["Investiga el calendario de eclipses", "sigue buscando", "sigue buscando"] {
        r.aether.say(request).unwrap();
        answer = r.aether.say("sí").unwrap().reply;
    }
    assert!(answer.contains("de 8 fuentes. Es la búsqueda 3 de esta investigación"), "{answer}");
    let prompts = r.prompts();
    assert!(prompts[0].contains("never describe or list the links") && prompts[0].contains("300 to 700 words"), "{}", &prompts[0][..1_500]);
    assert!(prompts[0].matches("Dato medido").count() > 8 * 100, "one search is read at full depth");
    let last = &prompts[2];
    assert!(last.len() <= room && last.len() > room / 3, "{}", last.len());
    for query in ["el calendario de eclipses\"", "el calendario de eclipses fuentes oficiales", "el calendario de eclipses noticias recientes"] {
        assert!(last.contains(query), "an earlier search was left out: {query}");
    }
}

#[test]
fn web_research_says_when_the_free_allowance_is_spent() {
    let r = rig(&[], none());
    web_research_tests::fake(&r, Err(crate::web_research::RATE_LIMITED));
    r.aether.say("Investiga el calendario de eclipses").unwrap();
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.contains("límite de búsquedas gratuitas") && r.prompts().is_empty(), "{reply}");
}
