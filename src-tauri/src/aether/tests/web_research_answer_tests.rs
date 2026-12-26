//! The provider answer is final. Only structured sources can add links.
use super::*;
use super::web_research_tests::{fake, REQUEST};

const EVIDENCE: &str = r#"{"evidence":[{"title":"Webb details first stars","url":"https://science.nasa.gov/webb/hebe/","source_passage":"Hebe existed 440 million years after the big bang.","publication_date":"2026-12-18","retrieval_date":"2026-12-21"}]}"#;

fn answer_with(summary: &str) -> String {
    let r = rig(&[], none());
    let mut evidence: serde_json::Value = serde_json::from_str(EVIDENCE).unwrap();
    evidence["summary"] = summary.into();
    fake(&r, Ok(&evidence.to_string()));
    let reply = r.aether.say(REQUEST).unwrap().reply;
    assert!(r.prompts().is_empty());
    assert!(reply.contains("https://science.nasa.gov/webb/hebe/"), "{reply}");
    reply
}

#[test]
fn native_prose_keeps_details_and_tables_but_not_invented_links() {
    let answer = answer_with("## Precio\nEl Hotel: 80 € en EE.UU. ([fuente](https://invented.example/x)).\n\n| Plan | Precio |\n|---|---|\n| A | 10 € |\n\nEscribe a ventas@invented.example hoy. Sale el 3 de abril [1].");
    assert!(answer.contains("Precio\nEl Hotel: 80 € en EE.UU.") && answer.contains("| A | 10 € |") && answer.contains("Sale el 3 de abril."), "{answer}");
    assert!(!answer.contains("invented"), "{answer}");
}

#[test]
fn web_research_answer_keeps_prices_that_look_like_credentials_and_masks_the_rest() {
    let say = "El millón de tokens: 1,25 US$ de entrada, con contexto máximo en tokens: 1.000.000 y tokens:128K de salida. **Tokens:** 2M en la versión larga. El plan Basic cuesta 10 € al mes. Precio por token: 0,000002 US$, Tokens: 5-10 US$ y max_tokens: 8192. Tokenizador: SentencePiece. Secretario: Marco Rubio. La mínima fue de −18 °C. \
        El ejemplo trae password: hunter2, Authorization: Bearer hunter3, Bearer hunterlargo y tokens: hunterito en su texto.";
    let answer = answer_with(say);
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
        let answer = answer_with(say);
        assert_eq!(answer.contains("La galaxia Hebe es muy antigua.\n"), shown, "{answer}");
        assert!(!answer.contains("otra/pagina") && !answer.contains("tool\"") && !answer.contains("web_search") && !answer.contains("list_agents"), "{answer}");
    }
}

#[test]
fn a_completed_search_without_source_metadata_is_labeled_not_given_invented_sources() {
    let r = rig(&[], none());
    let data = crate::web_research::native_evidence("El eclipse será visible. [1](https://invented.example)", Vec::new(), None).unwrap();
    fake(&r, Ok(&data));
    let answer = r.aether.say(REQUEST).unwrap().reply;
    assert!(answer.contains("El eclipse será visible") && answer.contains("sin enlaces verificables"), "{answer}");
    assert!(!answer.contains("invented") && !answer.contains("https://"), "{answer}");
}
