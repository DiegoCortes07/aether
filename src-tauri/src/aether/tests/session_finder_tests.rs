//! odd/tasks/aether-mcp-native.md T14 and T15 (S13, S14): the filters of `session_list`, the miss messages that point to
//! them, and the guidance every engine reads about `session_read`.
use super::*;
use crate::aether::native_tools::{tools_for, turn_rules};
use serde_json::{json, Value};
use std::time::{Duration, SystemTime};

const HOUR: u64 = 3600;
const BAD_QUERY: &str = "invalid query: one to eight words, 200 characters at most";
const BAD_FOLDER: &str = "invalid folder: a folder path or a project name, 300 characters at most";
const BAD_SINCE: &str = "sinceHoursAgo must be a non-negative integer";

fn aged(path: &std::path::Path, hours_ago: u64) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(hours_ago * HOUR)).unwrap();
}

fn pi(r: &Rig, id: &str, cwd: Option<&str>, label: Option<&str>, hours_ago: u64) {
    let mut header = json!({"type": "session", "id": id});
    if let Some(cwd) = cwd { header["cwd"] = json!(cwd); }
    if let Some(label) = label { header["name"] = json!(label); }
    let path = r.folder.join(format!("{id}.jsonl"));
    std::fs::write(&path, format!("{header}\n{}\n", json!({"type": "message", "id": "e", "message": {"role": "user", "content": "text"}}))).unwrap();
    aged(&path, hours_ago);
}

fn native(r: &Rig, relative: &str, hours_ago: u64) {
    let path = r.folder.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("{}\n", json!({"type": "user", "id": "e", "message": {"role": "user", "content": "text"}}))).unwrap();
    aged(&path, hours_ago);
}

fn list(r: &Rig, args: Value) -> Result<Value, String> {
    r.aether.session_tool(&Call { tool: "session_list".into(), args }).map(|text| serde_json::from_str(&text).unwrap())
}
fn ids(page: &Value) -> Vec<String> {
    let mut ids: Vec<String> = page["sessions"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_owned()).collect();
    ids.sort();
    ids
}
fn with(base: Value, extra: Value) -> Value {
    let mut args = base;
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    args
}

#[test]
fn query_matches_the_id_the_label_and_the_folder_of_a_pi_session_with_every_word() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    pi(&r, "alpha-1", None, None, 1);
    pi(&r, "b-2", None, Some("Refactor billing"), 1);
    pi(&r, "c-3", Some("C:\\work\\Zeta"), None, 1);
    assert_eq!(ids(&list(&r, json!({"query": "ALPHA"})).unwrap()), ["alpha-1"]);
    assert_eq!(ids(&list(&r, json!({"query": "billing refactor"})).unwrap()), ["b-2"], "every word, in any order, any case");
    assert_eq!(ids(&list(&r, json!({"query": "work/zeta"})).unwrap()), ["c-3"], "a folder spelled with either slash");
    assert!(ids(&list(&r, json!({"query": "alpha billing"})).unwrap()).is_empty(), "all the words must match one session");
}

#[test]
fn folder_matches_the_folder_itself_what_is_inside_it_and_a_project_name() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    pi(&r, "root", Some("C:\\proj\\Aether"), None, 1);
    pi(&r, "inner", Some("C:\\proj\\Aether\\src"), None, 1);
    pi(&r, "sibling", Some("C:\\proj\\AetherX"), None, 1);
    pi(&r, "nowhere", None, None, 1);
    assert_eq!(ids(&list(&r, json!({"folder": "C:\\proj\\Aether"})).unwrap()), ["inner", "root"]);
    assert_eq!(ids(&list(&r, json!({"folder": "c:/proj/aether/"})).unwrap()), ["inner", "root"]);
    assert_eq!(ids(&list(&r, json!({"folder": "Aether"})).unwrap()), ["inner", "root"], "a project name is a whole folder name of the path");
}

#[test]
fn since_hours_ago_keeps_what_was_updated_within_the_window_and_caps_at_720() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    pi(&r, "recent", None, None, 1);
    pi(&r, "old", None, None, 100);
    assert_eq!(ids(&list(&r, json!({"sinceHoursAgo": 2})).unwrap()), ["recent"]);
    assert!(ids(&list(&r, json!({"sinceHoursAgo": 0})).unwrap()).is_empty());
    assert_eq!(ids(&list(&r, json!({"sinceHoursAgo": 100000})).unwrap()), ["old", "recent"]);
    pi(&r, "ancient", None, None, 800);
    assert_eq!(ids(&list(&r, json!({"sinceHoursAgo": 100000})).unwrap()), ["old", "recent"], "720 hours at most");
}

#[test]
fn a_filtered_page_holds_up_to_limit_matches_and_is_never_empty_while_matches_remain() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    // The newest sessions do not match: the first unfiltered page would hold no match at all.
    for i in 0..10 { pi(&r, &format!("plain-{i}"), None, None, 1 + i); }
    for i in 0..5 { pi(&r, &format!("hit-{i}"), None, None, 20 + i); }
    let mut seen = Vec::new();
    let mut args = json!({"query": "hit", "limit": 2});
    for _ in 0..10 {
        let page = list(&r, args.clone()).unwrap();
        let rows = ids(&page);
        assert!(!rows.is_empty() && rows.len() <= 2, "{page}");
        seen.extend(rows);
        match page.get("nextSkip") { Some(next) => args["skip"] = next.clone(), None => break }
    }
    seen.sort();
    assert_eq!(seen, ["hit-0", "hit-1", "hit-2", "hit-3", "hit-4"]);
}

#[test]
fn a_native_store_honors_query_folder_and_since_and_pages_the_matches() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    native(&r, "native-claude/C--Users-diego-Aether/s-one.jsonl", 1);
    native(&r, "native-claude/C--Users-diego-Aether-worktrees-feature/s-two.jsonl", 2);
    native(&r, "native-claude/C--Users-diego-Other/s-three.jsonl", 3);
    native(&r, "native-claude/C--Users-diego-Aether/s-old.jsonl", 100);
    let claude = |extra: Value| list(&r, with(json!({"source": "claude"}), extra));
    assert_eq!(ids(&claude(json!({"query": "s-two"})).unwrap()), ["s-two"]);
    assert_eq!(ids(&claude(json!({"query": "other"})).unwrap()), ["s-three"], "the project folder name is searched too");
    assert_eq!(ids(&claude(json!({"folder": "C:\\Users\\diego\\Aether"})).unwrap()), ["s-old", "s-one", "s-two"], "a path is encoded as Claude names its folders, so what starts with it and a dash comes along");
    assert_eq!(ids(&claude(json!({"folder": "Aether"})).unwrap()), ["s-old", "s-one"], "a project name");
    assert_eq!(ids(&claude(json!({"folder": "C--Users-diego-Aether"})).unwrap()), ["s-old", "s-one"], "the encoded name itself");
    assert_eq!(ids(&claude(json!({"folder": "Aether", "sinceHoursAgo": 10})).unwrap()), ["s-one"]);
    let first = claude(json!({"query": "s-", "folder": "Aether", "limit": 1})).unwrap();
    assert_eq!(ids(&first).len(), 1, "{first}");
    let second = claude(json!({"query": "s-", "folder": "Aether", "limit": 1, "cursor": first["next"]})).unwrap();
    assert_eq!(ids(&second).len(), 1, "{second}");
    assert_ne!(ids(&first), ids(&second));
    assert_eq!(claude(json!({"limit": 1, "cursor": first["next"]})), Err("invalid list cursor".into()), "a cursor of a filtered list is not for another list");
}

#[test]
fn a_store_without_folders_in_its_index_says_so_when_asked_for_one() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    native(&r, "native-codex/2026/11/04/rollout-time-11111111-aaaa-4aaa-8aaa-111111111111.jsonl", 1);
    let found = list(&r, json!({"source": "codex", "query": "aaaa-4aaa"})).unwrap();
    assert_eq!(ids(&found), ["11111111-aaaa-4aaa-8aaa-111111111111"]);
    let by_folder = list(&r, json!({"source": "codex", "folder": "Aether"})).unwrap();
    assert!(ids(&by_folder).is_empty() && by_folder["warnings"].to_string().contains("no folders"), "{by_folder}");
}

#[test]
fn a_bad_filter_is_refused_with_a_fixed_sentence_and_changes_nothing() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    pi(&r, "one", Some("C:\\a"), None, 1);
    native(&r, "native-claude/proj/native-one.jsonl", 1);
    let long = "x".repeat(201);
    for base in [json!({}), json!({"source": "claude"})] {
        let before = list(&r, base.clone()).unwrap();
        for (extra, why) in [
            (json!({"query": 5}), BAD_QUERY), (json!({"query": "  "}), BAD_QUERY), (json!({"query": long}), BAD_QUERY),
            (json!({"query": "a b c d e f g h i"}), BAD_QUERY), (json!({"folder": ["x"]}), BAD_FOLDER), (json!({"folder": ""}), BAD_FOLDER),
            (json!({"sinceHoursAgo": "2"}), BAD_SINCE), (json!({"sinceHoursAgo": -1}), BAD_SINCE), (json!({"sinceHoursAgo": 1.5}), BAD_SINCE),
        ] {
            let args = with(base.clone(), extra);
            assert_eq!(list(&r, args.clone()), Err(why.into()), "{args}");
        }
        assert_eq!(list(&r, base).unwrap(), before);
    }
    assert_eq!(list(&r, json!({"source": "claude", "path": "../auth.json", "query": "x"})), Err("unsupported source argument (no filesystem paths accepted)".into()), "an unknown key keeps its refusal");
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn a_list_without_filters_is_what_it_always_was() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    pi(&r, "only", Some("C:\\a"), Some("label"), 1);
    let page = list(&r, json!({"limit": 5})).unwrap();
    assert_eq!(page.as_object().unwrap().keys().collect::<Vec<_>>(), ["sessions"]);
    let row = &page["sessions"][0];
    assert_eq!(row.as_object().unwrap().keys().collect::<Vec<_>>(), ["cwd", "id", "label", "parent", "parentSessionId", "updated_ms"], "{row}");
    assert_eq!((row["id"].as_str(), row["cwd"].as_str(), row["label"].as_str()), (Some("only"), Some("C:\\a"), Some("label")), "{row}");
    native(&r, "native-claude/proj/native-one.jsonl", 1);
    let claude = list(&r, json!({"source": "claude", "limit": 5})).unwrap();
    assert_eq!(claude.as_object().unwrap().keys().collect::<Vec<_>>(), ["next", "sessions", "source", "state", "warnings"]);
    assert_eq!(claude["sessions"][0].as_object().unwrap().keys().collect::<Vec<_>>(), ["id", "source", "updatedMs"]);
    assert_eq!(claude["next"], Value::Null);
    assert_eq!(claude["warnings"], json!([]));
}

#[test]
fn the_miss_message_of_the_envelope_points_to_the_finder() {
    let read = |view: &str| json!({"say": "Leo.", "calls": [{"tool": "session_read", "args": {"sessionId": "ghost-id", "view": view}}]}).to_string();
    let r = rig(&[&read("index"), &read("text"), r#"{"say":"No está."}"#], none());
    r.aether.say("¿qué pasó en ghost-id?").unwrap();
    let last = r.prompts().last().cloned().unwrap();
    assert!(last.contains("not run: no store has session `ghost-id`"), "{last}");
    assert!(last.contains("session_list {\"query\":\"<words from the question>\"}") && last.contains("filters: query, folder, sinceHoursAgo"), "{last}");
    assert!(!last.contains("find the right id with session_list"), "{last}");
}

#[test]
fn the_session_tools_say_that_an_id_from_the_question_is_read_directly() {
    let tools = tools_for(false, "");
    let description = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap()["description"].as_str().unwrap().to_owned();
    let read = description("session_read");
    for phrase in ["\"view\":\"index\",\"kinds\":[\"test\",\"result\",\"fail\"]", "\"query\":\"<words>\"", "never page a session from its start", "do not call session_list to find an id you already have"] {
        assert!(read.contains(phrase), "session_read lacks «{phrase}»: {read}");
    }
    let listing = description("session_list");
    assert!(["\"query\":\"billing\"", "\"folder\":\"Aether\"", "\"sinceHoursAgo\":48", "only to find a session", "sinceHoursAgo 0-720"].iter().all(|part| listing.contains(part)), "{listing}");
    for phrase in ["never page a session from its start", "do not call session_list to find an id you already have", "sinceHoursAgo"] {
        assert!(RULES.contains(phrase), "the envelope rules lack «{phrase}»");
        assert!(turn_rules().contains(phrase), "the native system rules lack «{phrase}»");
    }
    let prompt = format!("{}\n{RULES}\n", crate::assistant::INFERENCE_MARKER);
    assert!(prompt.contains("{\"sessionId\":\"<id>\",\"view\":\"index\""));
}

#[test]
fn an_opencode_list_filters_over_bounded_provider_pages_and_keeps_its_cursor_exact() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    *r.aether.retained_get.lock().unwrap() = Some(Arc::new(move |uri| {
        seen.lock().unwrap().push(uri.to_owned());
        Ok(match uri {
            "/api/session?limit=2" => json!({"data": [{"id": "ses_a", "title": "noise"}, {"id": "ses_b", "title": "noise"}], "cursor": {"next": "p2"}}),
            "/api/session?limit=2&cursor=p2" => json!({"data": [{"id": "ses_c", "title": "Billing fix", "directory": "C:\\x"}, {"id": "ses_d", "title": "noise"}], "cursor": {"next": "p3"}}),
            _ => json!({"data": [], "cursor": {"next": null}}),
        })
    }));
    let page = list(&r, json!({"source": "opencode", "query": "billing", "limit": 2})).unwrap();
    assert_eq!(ids(&page), ["ses_c"], "{page}");
    assert_eq!(page["next"]["page"], "p3");
    assert_eq!(*calls.lock().unwrap(), ["/api/session?limit=2", "/api/session?limit=2&cursor=p2"]);
}

/// The longest RULES may grow to: `u6_prompt_injection_in_code_session…` holds the prompt under 64 KiB with ~130 bytes to spare
/// (measured at T16), so this stops a little before that test does and says why.
const RULES_BYTES_BUDGET: usize = 59_500;

#[test]
fn the_rules_stay_within_their_byte_budget() {
    assert!(RULES.len() <= RULES_BYTES_BUDGET, "RULES is {} bytes, {} over its budget of {RULES_BYTES_BUDGET}: the u6 prompt test has about 130 bytes of room under 64 KiB, so shorten some existing sentence before adding one", RULES.len(), RULES.len() - RULES_BYTES_BUDGET);
}

// handoffs-con-contexto D11: what the orchestrator is told a handoff is for. The budget above leaves no room, so the
// next trim would take these sentences first if nothing held them. 2026-12-30: handoffs still read as a script that boxed
// the solution in, so the first two ask for the result, the situation and the chat's own words, and leave the how out.
#[test]
fn the_rules_say_what_a_handoff_is_for() {
    for sentence in [
        "in the handoff tell it, in plain prose, not as a form, the RESULT the user wants and why, what is happening and what led here, with literal quotes of the chat that show it.",
        "The how is the agent's: propose no solution, and never state a guess as a fact.",
        "Add constraints, format, plan or acceptance only if the user explicitly asked.",
        "Name another agent only in related_agents, only if its work overlaps this task.",
        "A suggestion, example or assumption is never a requirement.",
        r#""related_agents":[{"agent":"id or slug","relation":"the overlap, not just the same project"}]"#,
    ] {
        assert!(RULES.contains(sentence), "missing from RULES: {sentence}");
    }
}

/// 2026-12-22: asked for agents in three projects, the model launched one and ended its turn.
#[test]
fn the_rules_ask_for_every_agent_of_a_request_in_the_same_reply() {
    let native = crate::aether::native_tools::turn_rules();
    for rules in [RULES, native.as_str()] { assert!(rules.contains("one launch call each, all in the same reply")); }
}

#[test]
fn the_plain_session_list_example_comes_first_and_the_native_schema_still_lists_every_filter() {
    let at = |needle: &str| RULES.find(needle).unwrap_or_else(|| panic!("RULES lacks {needle}"));
    let (plain, filtered) = (at(r#"{"tool":"session_list","args":{"skip":0,"limit":20}}"#), at(r#"{"tool":"session_list","args":{"query":"billing""#));
    assert!(plain < filtered && filtered < at(r#""source":"claude","cursor":null,"limit":20"#), "plain first, then the filters");
    assert!(RULES[filtered..].lines().next().unwrap().contains("only to find a session"), "the filtered line reads as an exception");
    assert!(!RULES.contains(r#""limit":20,"query":"billing""#), "no example mixes the paging values with the literal filter values");
    let tools = tools_for(false, "");
    let listing = tools.iter().find(|t| t["name"] == "session_list").unwrap();
    let properties = listing["inputSchema"]["properties"].as_object().unwrap();
    for key in ["skip", "limit", "query", "folder", "sinceHoursAgo", "source", "cursor"] { assert!(properties.contains_key(key), "the schema of session_list lacks {key}: {listing}"); }
    assert_eq!(properties["sinceHoursAgo"]["type"], "integer");
    assert_eq!(properties["query"]["type"], "string");
}

#[test]
fn native_ids_are_found_with_that_sources_list_and_the_audit_never_pages_from_the_start() {
    for rules in [RULES.to_owned(), turn_rules()] {
        assert!(rules.contains("that source's session_list") && rules.contains("not the Pi list"), "native ids are found with that source's session_list");
        assert!(rules.contains("never page a claude, codex or pi session from its start, even an id World gave"), "the audit bullet covers ids that come from World");
    }
    let tools = tools_for(false, "");
    let read = tools.iter().find(|t| t["name"] == "session_read").unwrap()["description"].as_str().unwrap().to_owned();
    assert!(read.contains("do not call session_list"), "{read}");
}

#[test]
fn an_opencode_list_with_no_match_in_nine_provider_pages_stops_at_eight_keeps_next_and_warns() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    *r.aether.retained_get.lock().unwrap() = Some(Arc::new(move |uri| {
        seen.lock().unwrap().push(uri.to_owned());
        let page: usize = uri.split("cursor=p").nth(1).map_or(1, |n| n.parse().unwrap());
        let next = if page < 9 { json!(format!("p{}", page + 1)) } else { Value::Null };
        Ok(json!({"data": [{"id": format!("ses_{page}a"), "title": "noise"}, {"id": format!("ses_{page}b"), "title": "noise"}], "cursor": {"next": next}}))
    }));
    let page = list(&r, json!({"source": "opencode", "query": "billing", "limit": 2})).unwrap();
    assert_eq!(calls.lock().unwrap().len(), 8, "at most eight provider fetches");
    assert_eq!((page["state"].as_str(), page["sessions"].as_array().map(Vec::len)), (Some("empty"), Some(0)), "{page}");
    assert_eq!(page["next"]["page"], "p9", "the cursor continues exactly after the last page scanned: {page}");
    assert_eq!(page["warnings"], json!(["scanned 8 provider pages without a match; continue with next or narrow the filter"]));
    let rest = list(&r, json!({"source": "opencode", "query": "billing", "limit": 2, "cursor": page["next"]})).unwrap();
    assert_eq!((rest["next"].is_null(), rest["warnings"].clone()), (true, json!([])), "the end of the provider's pages is a plain empty, no warning: {rest}");
}

#[test]
fn a_hidden_agent_never_appears_in_a_filtered_list_of_pi_or_claude() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    pi(&r, "hit-hidden", Some("C:/work/Aether"), None, 1);
    pi(&r, "hit-visible", Some("C:/work/Aether"), None, 2);
    native(&r, "native-claude/C--Users-diego-Aether/hit-hidden-c.jsonl", 1);
    native(&r, "native-claude/C--Users-diego-Aether/hit-visible-c.jsonl", 2);
    r.memory.hide_agent("hit-hidden", 5).unwrap();
    r.memory.hide_agent("hit-hidden-c", 5).unwrap();
    for filter in [json!({"query": "hit"}), json!({"folder": "Aether"}), json!({"sinceHoursAgo": 10}), json!({"query": "hit-hidden"})] {
        let pi = ids(&list(&r, filter.clone()).unwrap());
        assert!(!pi.iter().any(|id| id.contains("hidden")), "Pi {filter}: {pi:?}");
        let claude = ids(&list(&r, with(json!({"source": "claude"}), filter.clone())).unwrap());
        assert!(!claude.iter().any(|id| id.contains("hidden")), "Claude {filter}: {claude:?}");
    }
    assert_eq!(ids(&list(&r, json!({"query": "hit"})).unwrap()), ["hit-visible"], "the others stay");
    assert_eq!(ids(&list(&r, json!({"source": "claude", "query": "hit"})).unwrap()), ["hit-visible-c"]);
}

#[test]
fn a_filtered_claude_cursor_is_refused_by_a_list_with_another_filter_and_by_an_unfiltered_one() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    for (i, name) in ["s-one", "s-two", "s-three"].iter().enumerate() { native(&r, &format!("native-claude/C--Users-diego-Aether/{name}.jsonl"), 1 + i as u64); }
    let claude = |extra: Value| list(&r, with(json!({"source": "claude", "limit": 1}), extra));
    let first = claude(json!({"query": "s-", "folder": "Aether"})).unwrap();
    assert!(first["next"].is_object(), "{first}");
    let refused = Err("invalid list cursor".to_owned());
    assert_eq!(claude(json!({"query": "s-", "folder": "Other", "cursor": first["next"]})), refused, "another folder");
    assert_eq!(claude(json!({"query": "one", "folder": "Aether", "cursor": first["next"]})), refused, "another query");
    assert_eq!(claude(json!({"query": "s-", "folder": "Aether", "sinceHoursAgo": 5, "cursor": first["next"]})), refused, "another window");
    assert_eq!(claude(json!({"cursor": first["next"]})), refused, "no filter at all");
    assert!(claude(json!({"query": "s-", "folder": "Aether", "cursor": first["next"]})).is_ok(), "the same filter continues it");
}
