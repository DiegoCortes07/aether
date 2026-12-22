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
