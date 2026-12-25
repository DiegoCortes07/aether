use super::*;
use serde_json::Value;
use crate::engram;

struct DiscoveryClient { calls: Mutex<usize> }
impl MemoryClient for DiscoveryClient {
    fn projects(&self) -> Result<engram::Projects, MemFailure> {
        *self.calls.lock().unwrap() += 1;
        Ok(engram::Projects { items: vec![
            engram::ProjectIdentity { key: "safe".into(), directories: vec!["/work".into()] },
            engram::ProjectIdentity { key: "unsafe\u{202e}".into(), directories: vec![] },
        ], partial: false, truncated: false })
    }
    fn search(&self, _: &str, _: &str, _: usize) -> Result<Page, MemFailure> { panic!("no implicit search") }
    fn context(&self, _: &str) -> Result<MemContext, MemFailure> { panic!("no implicit context") }
    fn observation(&self, _: &str, _: &str) -> Result<Page, MemFailure> { panic!("no implicit observation") }
}

#[test]
fn discovery_does_not_relax_existing_project_bound_reads() {
    let fake = FakeMemory::new(Ok(page(vec![row(7, "title", "content")])), Ok(ctx("context")));
    let r = mem_rig(&fake);
    for tool in ["memory_search", "memory_context", "memory_observation"] {
        assert_eq!(mem(&r, tool, serde_json::json!({}))["state"], "refused");
    }
    assert!(fake.calls().is_empty());
    assert_eq!(mem(&r, "memory_search", search_args())["rows"][0]["id"], 7);
    assert_eq!(mem(&r, "memory_context", context_args())["context"], "context");
    with_observation_http(serde_json::json!({"project":"proj-a","id":7,"content":"full"}), |r| {
        assert_eq!(mem(r, "memory_observation", observation_args())["rows"][0]["content"], "full");
    });
}

#[test]
fn custom_discovery_clients_cannot_bypass_identity_checks() {
    let fake = Arc::new(DiscoveryClient { calls: Mutex::new(0) });
    let r = rig(&[r#"{"say":"ok"}"#], none());
    assert_eq!(mem(&r, "memory_projects", serde_json::json!({}))["state"], "unavailable");
    r.aether.set_memory_client(fake.clone());
    assert_eq!(mem(&r, "memory_projects", serde_json::json!({"all_projects":true}))["state"], "refused");
    assert_eq!(*fake.calls.lock().unwrap(), 0);
    let out = mem(&r, "memory_projects", serde_json::json!({"folder":"/work"}));
    assert_eq!(out["keys"], serde_json::json!(["safe"]));
    assert_eq!(out["state"], "partial");
    assert!(out["mapping"]["project"].is_null());
    assert_eq!(*fake.calls.lock().unwrap(), 1);
}
fn discover(body: Value, folder: Option<&str>, budget: usize) -> Value {
    with_memory_http(body, "GET /projects HTTP/1.1", |r| {
        let args = folder.map(|f| serde_json::json!({"folder":f})).unwrap_or(serde_json::json!({}));
        match r.aether.run_tool(&Call { tool: "memory_projects".into(), args }, budget) {
            ToolOutcome::Result(s) => serde_json::from_str(&s).unwrap(),
            _ => panic!("discovery is read only"),
        }
    })
}

#[test]
fn discovery_is_catalogued_and_never_implicitly_reads_memory() {
    assert!(RULES.contains("\"tool\":\"memory_projects\""));
    let fake = FakeMemory::new(Ok(page(vec![row(1, "private title", "private observation")])), Ok(ctx("private context")));
    let r = mem_rig(&fake);
    assert_eq!(mem(&r, "memory_projects", serde_json::json!({}))["state"], "unavailable");
    assert!(fake.calls().is_empty());
}

#[test]
fn discovery_rejects_unknown_scope_and_bad_folder_without_client_access() {
    let fake = FakeMemory::new(Ok(page(vec![])), Ok(ctx("private")));
    let r = mem_rig(&fake);
    for args in [serde_json::json!({"all_projects":true}), serde_json::json!({"project":"x"}), serde_json::json!({"folder":7}), serde_json::json!({"folder":""}), serde_json::json!({"folder":"a\u{202e}b"}), serde_json::Value::Null] {
        let out = mem(&r, "memory_projects", args);
        assert_eq!(out["state"], "refused");
        assert!(out.get("keys").is_none());
    }
    assert!(fake.calls().is_empty());
}

#[test]
fn exact_directory_mapping_beats_basename_without_exposing_stats_or_directories() {
    let out = discover(serde_json::json!({"projects":[
        {"name":"different-key","directories":["C:\\work\\agent-radar"],"observation_count":932,"title":"PRIVATE"},
        {"name":"agent-radar","directories":["/foreign/location"]}
    ],"count":2}), Some("C:/work/agent-radar"), 12000);
    assert_eq!(out["state"], "available");
    assert_eq!(out["keys"], serde_json::json!(["different-key","agent-radar"]));
    assert_eq!(out["mapping"]["status"], "exact");
    assert_eq!(out["mapping"]["project"], "different-key");
    for secret in ["work", "foreign", "932", "PRIVATE", "directories", "observation_count"] { assert!(!out.to_string().contains(secret)); }
}

#[test]
fn basename_is_only_a_candidate_and_ambiguous_or_missing_mapping_requires_selection() {
    for (dirs, folder, status) in [
        (serde_json::json!(["/other"]), "/work/agent-radar", "candidate"),
        (serde_json::json!(["/work/agent-radar"]), "/work/agent-radar", "select"),
        (serde_json::json!(["/other"]), "/missing", "select"),
    ] {
        let out = discover(serde_json::json!({"projects":[{"name":"agent-radar","directories":dirs},{"name":"second","directories":dirs}],"count":2}), Some(folder), 12000);
        assert_eq!(out["mapping"]["status"], status);
        assert!(out["mapping"]["project"].is_null());
        assert!(out["diagnostic"].as_str().unwrap().contains("exacta"));
    }
}

#[test]
fn unsafe_keys_are_dropped_not_renamed_and_partial_never_proves_mapping() {
    let out = discover(serde_json::json!({"projects":[
        {"name":"good","directories":["/work"]}, {"name":"bad\u{202e}","directories":[]},
        {"name":"sk-syntheticCredential987654321","directories":[]}, {"name":"a/b","directories":[]},
        {"name":7}, {"name":" spaced ","directories":[]}
    ],"count":6}), Some("/work"), 12000);
    assert_eq!(out["keys"], serde_json::json!(["good"]));
    assert_eq!(out["state"], "partial");
    assert!(out["mapping"]["project"].is_null());
    assert!(!out.to_string().contains("synthetic"));
}

#[test]
fn malformed_and_truncated_discovery_are_honest_and_budgeted() {
    assert_eq!(discover(serde_json::json!({"projects":"private raw error","count":1}), None, 12000)["state"], "unavailable");
    let rows: Vec<_> = (0..60).map(|i| serde_json::json!({"name":format!("project-{i:03}"),"directories":[]})).collect();
    let out = discover(serde_json::json!({"projects":rows,"count":60}), None, 12000);
    assert_eq!(out["state"], "partial");
    assert_eq!(out["truncated"], true);
    assert!(out["keys"].as_array().unwrap().len() <= 50);
    let out = discover(serde_json::json!({"projects":rows,"count":60}), None, 900);
    assert!(super::super::super::block(&out.to_string(), "tool_results").len() <= 900);
    assert_eq!(out["state"], "partial");
}

// Chat review of 2026-12-25: with 132 projects in Engram the lookup failed 68 times out of 68, because only 50 were read.
#[test]
fn the_folder_is_found_among_more_projects_than_are_shown() {
    let mut rows: Vec<_> = (0..131).map(|i| serde_json::json!({"name":format!("project-{i:03}"),"directories":[format!("/work/{i}")]})).collect();
    rows.push(serde_json::json!({"name":"the-last-one","directories":["C:\\work\\mine"]}));
    // Engram writes no folders for a project that has none.
    rows[3]["directories"] = Value::Null;
    for budget in [12000, 900] {
        let out = discover(serde_json::json!({"projects":rows,"count":132}), Some("C:/work/mine"), budget);
        assert_eq!(out["mapping"]["status"], "exact", "{out}");
        assert_eq!((&out["mapping"]["project"], &out["keys"][0]), (&serde_json::json!("the-last-one"), &serde_json::json!("the-last-one")));
        assert_eq!((&out["state"], &out["truncated"]), (&serde_json::json!("available"), &serde_json::json!(true)));
        assert!(out["keys"].as_array().unwrap().len() <= 50);
        assert!(super::super::super::block(&out.to_string(), "tool_results").len() <= budget);
    }
    // A list Engram did not send whole still proves nothing: another project could have the same folder.
    let out = discover(serde_json::json!({"projects":rows,"count":140}), Some("C:/work/mine"), 12000);
    assert_eq!((&out["state"], out["mapping"]["project"].is_null()), (&serde_json::json!("partial"), true));
}
