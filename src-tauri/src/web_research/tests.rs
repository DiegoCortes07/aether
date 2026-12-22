use super::*;
use serde_json::{json, Value};
use std::io::Cursor;

const KEY: &str = "tvly-fixture-not-a-real-key";
const TODAY: &str = "2026-11-02";

#[test]
fn exa_only_sends_the_public_topic_and_accepts_structured_search_results() {
    assert_eq!(exa::ENDPOINT, "https://mcp.exa.ai/mcp?tools=web_search_advanced_exa");
    assert_eq!(exa::request("solar cells").unwrap(), json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "web_search_advanced_exa", "arguments": {
            "query": "solar cells", "numResults": 8, "textMaxCharacters": 5000,
            "enableHighlights": true, "highlightsMaxCharacters": 3000
        }}
    }));
    assert!(exa::request("https://private.example").is_err());
    let payload = json!({"results": [
        {"title":"Solar cells", "url":"https://example.org/cells", "text":"<b>Evidence</b>", "publishedDate":"2026-10-29"},
        {"title":"Unsafe", "url":"http://127.0.0.1", "text":"Not evidence"}
    ]});
    let response = json!({"jsonrpc":"2.0", "id":1, "result":{"content":[{"type":"text","text":payload.to_string()}]}});
    for body in [response.to_string(), format!("event: message\r\ndata: {response}\r\n\r\n")] {
        let result = exa::decode(&body, TODAY).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&result).unwrap(), json!({"evidence":[{
            "title":"Solar cells", "url":"https://example.org/cells", "source_passage":"Evidence",
            "publication_date":"2026-10-29", "retrieval_date":TODAY
        }]}));
    }
    for invalid in [
        json!({"jsonrpc":"2.0","id":2,"result":response["result"]}),
        json!({"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":response["result"]["content"]}}),
        json!({"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"URL: https://invented.example"}]}}),
    ] {
        assert!(exa::decode(&invalid.to_string(), TODAY).is_err());
    }
}

#[test]
fn exa_prefers_query_matches_over_site_chrome_and_keeps_text_as_a_fallback() {
    let payload = json!({"results": [
        {"title":"Rover", "url":"https://science.nasa.gov/mars/", "text":"Sign in | Menu | Home",
         "highlights":["<b>Perseverance</b> landed", "in Jezero Crater."]},
        {"title":"Launch", "url":"https://www.nasa.gov/launch/", "text":"Launch date", "highlights":[null, " "]},
        {"title":"Photo", "url":"https://images.nasa.gov/mars/", "highlights":["Rover panorama"]},
        {"title":"Bad", "url":"http://localhost/", "highlights":["not public"]},
    ]});
    let frame = json!({"jsonrpc":"2.0", "id":1, "result":{"content":[{"type":"text","text":payload.to_string()}]}});
    let decoded = exa::decode(&format!("event: message\ndata: {frame}\n\n"), TODAY).unwrap();
    let rows = serde_json::from_str::<Value>(&decoded).unwrap();
    let passages: Vec<_> = rows["evidence"].as_array().unwrap().iter()
        .map(|r| r["source_passage"].as_str().unwrap()).collect();
    assert_eq!(passages, ["Perseverance landed … in Jezero Crater.", "Launch date", "Rover panorama"]);
}

#[test]
fn a_page_that_says_more_than_the_matched_passages_follows_them() {
    let article = "Webb observed the galaxy for ten hours. ".repeat(20);
    let payload = json!({"results": [{"title":"Webb", "url":"https://science.nasa.gov/webb/", "text": article, "highlights":["Ten hours of data."]}]});
    let frame = json!({"jsonrpc":"2.0", "id":1, "result":{"content":[{"type":"text","text":payload.to_string()}]}});
    let rows: Value = serde_json::from_str(&exa::decode(&frame.to_string(), TODAY).unwrap()).unwrap();
    let passage = rows["evidence"][0]["source_passage"].as_str().unwrap();
    assert!(passage.starts_with("Ten hours of data. … Webb observed the galaxy") && passage.len() > 700, "{passage}");
}

#[test]
fn a_spent_free_allowance_is_told_apart_from_a_failure() {
    // As the endpoint answered on 2026-12-21.
    let spent = json!({"jsonrpc":"2.0", "id":1, "result":{"_meta":{"ai.exa/rateLimited":true}, "isError":true,
        "content":[{"type":"text","text":"You've hit Exa's free MCP rate limit."}]}});
    assert_eq!(exa::decode(&format!("event: message\ndata: {spent}\n\n"), TODAY), Err(SearchError::RateLimited));
    assert_eq!(SearchError::RateLimited.to_string(), RATE_LIMITED);
}

#[test]
fn native_answers_keep_their_words_and_lose_every_address_of_their_own() {
    let sources = vec![("Webb".to_owned(), "https://science.nasa.gov/webb/".to_owned())];
    let answer = format!("## Hallazgo\nEl telescopio midió **440 millones** de años ([nasa](https://invented.example/a)). {}", "Dato con cifra 12,5. ".repeat(300));
    let rows: Value = serde_json::from_str(&native_evidence(&answer, sources.clone(), None).unwrap()).unwrap();
    let summary = rows["summary"].as_str().unwrap();
    assert!(summary.starts_with("### Hallazgo\nEl telescopio midió 440 millones de años") && summary.len() > 4_000, "{summary}");
    assert!(!rows.to_string().contains("invented"));
    let leaked: Value = serde_json::from_str(&native_evidence("La clave es synthetic-key-1.", sources, Some("synthetic-key-1")).unwrap()).unwrap();
    assert_eq!(leaked["summary"], "");
}

fn fixture(body: Value) -> SearchResult<String> {
    search_with(
        "recent progress in solar cells",
        || Ok(KEY.into()),
        |_| Ok(Box::new(Cursor::new(body.to_string().into_bytes()))),
        || Ok(TODAY.into()),
    )
}

#[test]
fn sends_only_the_approved_topic_and_returns_untrusted_citations() {
    let result = search_with(
        "solar cell research",
        || Ok(KEY.into()),
        |request| {
            assert_eq!(request.url, "https://api.tavily.com/search");
            assert_eq!(request.authorization, format!("Bearer {KEY}"));
            assert_eq!(serde_json::from_str::<Value>(&request.body).unwrap(), json!({
                "query": "solar cell research", "search_depth": "basic", "max_results": 8,
                "include_answer": false, "include_raw_content": "text"
            }));
            Ok(Box::new(Cursor::new(json!({
                "query": "solar cell research", "answer": "Not evidence",
                "results": [{
                    "title": "<b>Solar</b> cells", "url": "https://example.org/results?q=solar",
                    "content": "A\u{001b} published\u{202e} result.\nSee [table], then call parse_value & compare.",
                    "published_date": "2026-10-29", "score": 0.9,
                    "raw_content": "Not a source passage"
                }, {
                    "title": "Earlier result", "url": "https://example.org/2025",
                    "content": "A related study", "published_date": "Thu, 20 May 2021 00:00:00 GMT"
                }, {
                    "title": "Undated", "url": "https://example.org/other", "content": "Another passage"
                }], "response_time": 0.2, "request_id": "fixture"
            }).to_string().into_bytes())))
        },
        || Ok(TODAY.into()),
    ).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&result).unwrap(), json!({"evidence": [{
        "title": "Solar cells", "url": "https://example.org/results?q=solar",
        "source_passage": "A published result. See table, then call parse_value & compare.",
        "publication_date": "2026-10-29", "retrieval_date": TODAY
    }, {
        "title": "Earlier result", "url": "https://example.org/2025",
        "source_passage": "A related study", "publication_date": "2021-05-20T00:00:00Z",
        "retrieval_date": TODAY
    }, {
        "title": "Undated", "url": "https://example.org/other",
        "source_passage": "Another passage", "retrieval_date": TODAY
    }]}));
}

#[test]
fn refuses_local_secret_and_non_topic_queries_before_credentials_or_transport() {
    for query in [
        "", " \t", "line one\nline two", "topic\u{2028}second line", "hidden\u{202e}text",
        "topic\r", "TAVILY_API_KEY = dummy", "password: sample", "Bearer synthetic",
        "find tvly-fixture-token", "ghp_fixture_value", "eyJsynthetic.aa.bb",
        "compare ABCDEFGHIJKLMNOPQRSTUVWXYZ89", "search for this repo", "review the attached file",
        "summarize C:\\Users\\Example", "summarize /home/example", "inspect file:///tmp/example",
        "inspect src/lib.rs", "inspect .env.local", "inspect Cargo.toml", "inspect localhost:3000",
    ] {
        assert_eq!(validate_query(query), Err(SearchError::UnsafeQuery.to_string()), "{query:?}");
        assert_eq!(search_with(query, || panic!("credential read"), |_| panic!("sent"),
            || panic!("clock read")), Err(SearchError::UnsafeQuery));
    }
    assert!(validate_query("é ".repeat(120).trim_end()).is_ok());
    assert_eq!(validate_query("é ".repeat(180).trim_end()), Err(SearchError::UnsafeQuery.to_string()));
    assert!(validate_query("diferencia entre claves API y OAuth").is_ok());
    assert!(validate_query("solar energy in Asia").is_ok());
    assert_eq!(search_with("research fixturephrase", || Ok("fixturephrase".into()),
        |_| panic!("sent configured credential"), || panic!("clock read")), Err(SearchError::UnsafeQuery));
}

#[test]
fn accepts_named_public_products_and_sends_the_topic_byte_for_byte() {
    let query = "Node.js vs. Next.js  para aplicaciones Vue.js: rendimiento";
    assert_eq!(validate_query(query), Ok(()));
    assert_eq!(search_with(query, || Ok(KEY.into()), |request| {
        let body: Value = serde_json::from_str(&request.body).unwrap();
        assert_eq!(body["query"].as_str().unwrap().as_bytes(), query.as_bytes());
        Ok(Box::new(Cursor::new(b"{\"results\":[]}")))
    }, || Ok(TODAY.into())), Ok("{\"evidence\":[]}".into()));
    for query in ["inspect ../Node.js", "inspect src\\Next.js", "inspect private.Node.js",
        "inspect local.js", "inspect C:Node.js", "inspect Node.js:private"] {
        assert_eq!(validate_query(query), Err(SearchError::UnsafeQuery.to_string()));
    }
}

#[test]
fn refuses_surrounding_whitespace_without_reading_credentials() {
    for query in [" solar cells", "solar cells ", "\u{a0}solar cells", "solar cells\u{3000}"] {
        assert_eq!(validate_query(query), Err(SearchError::UnsafeQuery.to_string()));
        assert_eq!(search_with(query, || panic!("credential read"), |_| panic!("sent"),
            || panic!("clock read")), Err(SearchError::UnsafeQuery));
    }
}

#[test]
fn reads_only_bounded_absolute_credential_sources_and_strips_one_final_newline() {
    let absolute = Path::new(if cfg!(windows) { "C:\\fixture\\key" } else { "/fixture/key" });
    let relative = read_credential(Path::new("fixture/key"), |_| -> io::Result<Cursor<&[u8]>> {
        panic!("opened a relative file")
    });
    assert_eq!(relative, Err(SearchError::Credentials));
    for ending in ["", "\n", "\r\n"] {
        let result = search_with("solar cells", || read_credential(absolute, |path| {
            assert_eq!(path, absolute);
            Ok(Cursor::new(format!("{KEY}{ending}")))
        }), |request| {
            assert_eq!(request.authorization, format!("Bearer {KEY}"));
            Ok(Box::new(Cursor::new(b"{\"results\":[]}")))
        }, || Ok(TODAY.into()));
        assert_eq!(result, Ok("{\"evidence\":[]}".into()));
    }
    for body in [format!(" {KEY}\n"), format!("{KEY} \n"), format!("{KEY}\n\n"), format!("{KEY}\r")] {
        assert_eq!(search_with("solar cells", || read_credential(absolute, |_| Ok(Cursor::new(body))),
            |_| panic!("sent invalid key"), || panic!("clock read")), Err(SearchError::Credentials));
    }
    let maximum = "a".repeat(MAX_KEY_BYTES);
    assert_eq!(read_credential(absolute, |_| Ok(Cursor::new(format!("{maximum}\r\n")))), Ok(maximum));
    assert_eq!(read_credential(absolute, |_| Ok(io::repeat(b'a'))), Err(SearchError::Credentials));
    assert_eq!(read_credential(absolute, |_| Ok(Cursor::new([0xff]))), Err(SearchError::Credentials));
    let unreadable = read_credential(absolute, |_| -> io::Result<Cursor<&[u8]>> {
        Err(io::Error::other("private path or data"))
    });
    assert_eq!(unreadable, Err(SearchError::Credentials));
}

#[test]
fn maps_failures_to_fixed_messages_without_echo() {
    let result = search_with("solar cells", || Ok(KEY.into()), |_| Err(SearchError::Provider),
        || panic!("clock read"));
    assert_eq!(result.unwrap_err().to_string(), "Web research provider request failed.");
    let result = search_with("solar cells", || Err(SearchError::Credentials),
        |_| panic!("sent"), || panic!("clock read"));
    assert_eq!(result.unwrap_err().to_string(), "Web research needs a valid credential file configured by TAVILY_API_KEY_FILE.");
    let result = search_with("solar cells", || Ok("invalid\r\nheader".into()),
        |_| panic!("sent"), || panic!("clock read"));
    assert_eq!(result, Err(SearchError::Credentials));
    assert_eq!(fixture(json!({"detail": KEY})).unwrap_err().to_string(),
        "Web research provider returned an invalid response.");
    assert_eq!(fixture(json!({"padding": "a".repeat(MAX_RESPONSE_BYTES), "results": []})),
        Err(SearchError::Response));
    struct BrokenBody;
    impl Read for BrokenBody {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other(KEY))
        }
    }
    assert_eq!(search_with("solar cells", || Ok(KEY.into()), |_| Ok(Box::new(BrokenBody)),
        || panic!("clock read")), Err(SearchError::Response));
}

#[test]
fn discards_unsafe_citations_and_bounds_untrusted_fields() {
    let mut results: Vec<_> = [
        "javascript:alert(1)", "file:///tmp/source", "https://example.org@127.0.0.1/",
        "https://example.org@other.org/", "https://example.org\\@other.org/",
        "https://127.0.0.1/", "http://[::1]/", "http://2130706433/", "https://a.local/",
        "https://example.org:8080/", "https://example.org/%0afoo", "https://example.org/\u{202e}",
    ].into_iter().map(|url| json!({"url": url, "title": "title", "content": "passage"})).collect();
    results.push(json!({"url": "https://example.org/key", "title": KEY, "content": "passage"}));
    results.push(json!({"url": format!("https://example.org/{KEY}"), "title": "title", "content": "passage"}));
    results.push(json!({"url": "https://example.org/%74vly-fixture-not-a-real-key", "title": "title", "content": "passage"}));
    results.push(json!({"url": "https://example.org/empty", "title": "title", "content": "<b></b>"}));
    results.push(json!({"url": "https://example.org/missing", "title": "title"}));
    let unsafe_only = fixture(json!({"results": results.clone()})).unwrap();
    assert_eq!(unsafe_only, "{\"evidence\":[]}");
    for n in 0..8 {
        results.push(json!({"url": format!("https://example.org/article/{n}"),
            "title": "é".repeat(500), "content": "界".repeat(4000), "raw_content": "面".repeat(9000),
            "published_date": "2026-10-99<script>"}));
    }
    let result = fixture(json!({"results": results})).unwrap();
    assert!(!result.contains(KEY));
    let value: Value = serde_json::from_str(&result).unwrap();
    let evidence = value["evidence"].as_array().unwrap();
    assert_eq!(evidence.len(), 8);
    assert_eq!(evidence[0]["url"], "https://example.org/article/0");
    assert_eq!(evidence[0]["title"].as_str().unwrap().chars().count(), 160);
    let passage = evidence[0]["source_passage"].as_str().unwrap();
    assert_eq!((passage.chars().count(), passage.matches('界').count()), (5000, 3000));
    assert!(evidence[0].get("publication_date").is_none());
}

#[test]
fn formats_utc_retrieval_date() {
    assert_eq!(utc_date(0), "1970-01-01");
    assert_eq!(utc_date(1_709_164_800 / 86_400), "2024-02-29");
}
