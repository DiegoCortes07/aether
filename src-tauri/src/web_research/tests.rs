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
