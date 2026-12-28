use super::*;

#[test]
fn native_answers_keep_their_words_and_lose_every_address_of_their_own() {
    let sources = vec![("Webb".to_owned(), "https://science.nasa.gov/webb/".to_owned())];
    let answer = format!("## Hallazgo\nEl telescopio midió **440 millones** de años ([nasa](https://invented.example/a)). {}", "Dato con cifra 12,5. ".repeat(300));
    let rows = native_evidence(&answer, sources.clone(), None).unwrap();
    let summary = &rows.summary;
    assert!(summary.starts_with("### Hallazgo\nEl telescopio midió 440 millones de años") && summary.len() > 4_000, "{summary}");
    assert!(!format!("{rows:?}").contains("invented"));
    let leaked = native_evidence("La clave es synthetic-key-1.", sources, Some("synthetic-key-1")).unwrap();
    assert!(leaked.summary.is_empty());
}

#[test]
fn refuses_private_or_invalid_queries_before_entering_a_native_provider() {
    let search = NativeSearch::new("Test", "web", |_, _| panic!("provider should not be called"));
    let active = AtomicBool::new(false);
    for query in [
        "", " \t", "line one\nline two", "topic\u{2028}second line", "hidden\u{202e}text",
        "topic\r", "TAVILY_API_KEY = dummy", "password: sample", "Bearer synthetic",
        "find tvly-fixture-token", "ghp_fixture_value", "eyJsynthetic.aa.bb",
        "compare ABCDEFGHIJKLMNOPQRSTUVWXYZ89", "search for this repo", "review the attached file",
        "summarize C:\\Users\\Example", "summarize /home/example", "inspect file:///tmp/example",
        "inspect src/lib.rs", "inspect .env.local", "inspect Cargo.toml", "inspect localhost:3000",
        " solar cells", "solar cells ", "\u{a0}solar cells", "solar cells\u{3000}",
        "inspect ../Node.js", "inspect src\\Next.js", "inspect private.Node.js",
        "inspect local.js", "inspect C:Node.js", "inspect Node.js:private",
        "look up service.corp", "look up service.internal", "search for printer.lan",
    ] {
        assert_eq!(search.execute(query, &active).unwrap_err(), UNSAFE_QUERY, "{query:?}");
    }
    assert_eq!(search.execute("é ".repeat(180).trim_end(), &active).unwrap_err(), UNSAFE_QUERY);
    assert_eq!(search.execute("solar cells", &AtomicBool::new(true)).unwrap_err(), "cancelled");
}

#[test]
fn public_queries_reach_the_selected_capability_byte_for_byte() {
    let long = "é ".repeat(120);
    for query in ["Node.js vs. Next.js  para aplicaciones Vue.js: rendimiento",
        "diferencia entre claves API y OAuth", "solar energy in Asia", long.trim_end()] {
        let expected = query.to_owned();
        let search = NativeSearch::new("Test", "web", move |actual, _| {
            assert_eq!(actual, expected);
            native_evidence("Respuesta.", Vec::new(), None)
        });
        let result = search.execute(query, &AtomicBool::new(false)).unwrap();
        assert_eq!(result.summary, "Respuesta.");
    }
}

#[test]
fn discards_unsafe_citations_and_bounds_native_source_fields() {
    const KEY: &str = "synthetic-fixture-key";
    let mut sources: Vec<_> = [
        "javascript:alert(1)", "file:///tmp/source", "https://example.org@127.0.0.1/",
        "https://example.org@other.org/", "https://example.org\\@other.org/",
        "https://127.0.0.1/", "http://[::1]/", "http://2130706433/", "https://a.local/",
        "https://example.org:8080/", "https://example.org/%0afoo", "https://example.org/\u{202e}",
        "https://a.internal/", "https://a.corp/", "https://a.intranet/",
        "https://example.org/synthetic-fixture-key", "https://example.org/%73ynthetic-fixture-key",
    ].into_iter().map(|url| ("title".to_owned(), url.to_owned())).collect();
    sources.push((KEY.to_owned(), "https://example.org/key".to_owned()));
    let unsafe_only = native_evidence("", sources.clone(), Some(KEY)).unwrap();
    assert!(unsafe_only.sources.is_empty());
    for n in 0..=MAX_RESULTS {
        sources.push(("é".repeat(500), format!("https://example.org/article/{n}")));
    }
    let result = native_evidence("Resumen.", sources, Some(KEY)).unwrap();
    assert!(!format!("{result:?}").contains(KEY));
    assert_eq!(result.sources.len(), MAX_RESULTS);
    assert_eq!(result.sources[0].url, "https://example.org/article/0");
    assert_eq!(result.sources[0].title.chars().count(), MAX_TITLE_CHARS);
}

#[test]
fn formats_utc_retrieval_date() {
    assert_eq!(utc_date(0), "1970-01-01");
    assert_eq!(utc_date(1_709_164_800 / 86_400), "2024-02-29");
}

#[test]
fn substantive_evidence_recovers_from_structured_snippets_without_leaking_secrets_or_links() {
    assert!(!is_substantive(""));
    assert!(!is_substantive("Ver enlace."));
    assert!(is_substantive("El eclipse solar total de abril de 2024 ocurrió el 8 de abril y fue visible desde México, Estados Unidos y Canadá."));
    assert!(is_substantive("⚠ Las fuentes describen las bases del evento, no los proyectos presentados."));

    let sources = vec![("NASA Eclipse".to_owned(), "https://science.nasa.gov/eclipses/".to_owned())];
    let snippets = vec![
        "Secret synthetic-key-1 must never pass through.".to_owned(),
        "El eclipse solar total ocurrió el 8 de abril de 2024 y cruzó Norteamérica con una totalidad máxima de 4 minutos y 28 segundos según NASA. Más en https://evil.example/x.".to_owned(),
    ];
    let recovered = native_evidence_with_snippets("https://evil.example/only-link", &snippets, sources.clone(), Some("synthetic-key-1")).unwrap();
    assert!(is_substantive(&recovered.summary), "{}", recovered.summary);
    assert!(recovered.summary.contains("8 de abril de 2024") && !recovered.summary.contains("evil.example") && !recovered.summary.contains("synthetic-key-1"));
    assert_eq!(recovered.sources.len(), 1);

    let enriched = native_evidence_with_snippets("Resumen breve.", &snippets, sources, Some("synthetic-key-1")).unwrap();
    assert!(enriched.summary.contains("Resumen breve.") && enriched.summary.contains("8 de abril de 2024"), "{}", enriched.summary);
}

#[test]
fn search_effort_and_agy_model_cap_heavy_reasoning_levels() {
    assert_eq!(search_effort("claude", "claude-sonnet-5-5", None), None);
    assert_eq!(search_effort("claude", "claude-sonnet-5-5", Some("low")), Some("low".into()));
    assert_eq!(search_effort("claude", "claude-sonnet-5-5", Some("medium")), Some("medium".into()));
    assert_eq!(search_effort("claude", "claude-sonnet-5-5", Some("max")), Some("low".into()));
    assert_eq!(search_effort("openai", "gpt-6.1-sol", Some("ultra")), Some("low".into()));
    assert_eq!(search_effort("openai", "test-model", Some("high")), Some("low".into()));
    assert_eq!(search_model_agy("gemini-4-hydrogen-medium"), "gemini-4-hydrogen-medium");
    assert_eq!(search_model_agy("gemini-4-neon-xhigh"), "gemini-4-neon-medium");
    assert_eq!(search_model_agy("claude-opus-5-5-high"), "claude-opus-5-5-medium");
    assert_eq!(search_model_agy("gemini-pro-orchestrator-neon"), "gemini-pro-orchestrator-neon");
    assert!(validate_public_query("beneficios de Google AI Ultra").is_ok());
    assert!(validate_public_query("token sk-123456789012345678901234").is_err());
}

#[test]
fn query_hosts_and_native_evidence_keep_query_named_domains_without_creating_sources() {
    let hosts = query_hosts(
        "¿Qué se sabe de la Hackmas de Fly.io? Visita https://fly.io/x, user@fly.io, fly.io:8080, evil.local, evil.example y fly.io.",
    );
    assert_eq!(hosts, vec!["fly.io".to_owned()]);

    let answer = native_evidence_with_query_hosts(
        "Fly.io organiza Hackmas en 2026 con proyectos públicos. Visita https://fly.io/x o evil.example ahora. Mira también fly.io/hackmas hoy.",
        &[],
        Vec::new(),
        None,
        &hosts,
    ).unwrap();
    assert!(answer.summary.contains("Fly.io organiza Hackmas en 2026"), "{}", answer.summary);
    assert!(!answer.summary.contains("https://fly.io/x") && !answer.summary.contains("evil.example") && !answer.summary.contains("fly.io/hackmas"), "{}", answer.summary);
    assert!(answer.sources.is_empty(), "query_hosts must never synthesize Citation sources: {:?}", answer.sources);
}
