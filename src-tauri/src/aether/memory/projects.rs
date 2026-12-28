//! Exact directory evidence is distinct from basename candidates; neither triggers a memory read.
use super::*;

const BAD_DISCOVERY: &str = "memory_projects solo admite folder opcional: ruta explícita sin caracteres invisibles (máximo 1024 caracteres)";
const SELECT: &str = "Selecciona una clave exacta conocida; los candidatos no prueban la correspondencia.";
const EXACT: &str = "Correspondencia por directorio explícito; usa la clave exacta para consultar recuerdos.";

fn folder_path(path: &str) -> Option<String> {
    if path.is_empty() || path.trim() != path || path.chars().count() > 1024
        || engram::sanitize(path, 1024, false) != path { return None; }
    // Lexical separator equivalence only: no filesystem reads, canonicalization or case guessing.
    Some(path.replace('\\', "/").trim_end_matches('/').to_owned())
}

fn parse_folder(value: Option<&Value>) -> Result<Option<String>, &'static str> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(path)) => folder_path(path).map(Some).ok_or(BAD_DISCOVERY),
        Some(_) => Err(BAD_DISCOVERY),
    }
}

impl Aether {
    pub(in crate::aether) fn memory_projects_tool(&self, call: &Call, budget: usize) -> ToolOutcome {
        let result = (|| {
            let args = call.args.as_object().ok_or(BAD_DISCOVERY)?;
            if args.keys().any(|k| k != "folder") { return Err(BAD_DISCOVERY); }
            let folder = parse_folder(args.get("folder"))?;
            let client = self.memory_client.lock().unwrap().clone();
            Ok(match client {
                None => unavailable(NO_CLIENT),
                Some(client) => match client.projects() {
                    Ok(projects) => discovery(projects, folder.as_deref(), budget),
                    Err(f) => unavailable(f.message()),
                },
            })
        })();
        let value = result.unwrap_or_else(refused);
        let ok = matches!(value["state"].as_str(), Some("available" | "partial"));
        self.emit(AetherEvent::Tool { tool: call.tool.clone(), ok, summary: "proyectos de memoria consultados".into() });
        ToolOutcome::Result(value.to_string())
    }
}

fn discovery(projects: engram::Projects, folder: Option<&str>, budget: usize) -> Value {
    let mut partial = projects.partial;
    let (mut keys, mut exact, mut candidates) = (Vec::new(), Vec::new(), Vec::new());
    // The folder is looked for in every project; only what is shown is cut.
    for identity in &projects.items {
        if !engram::safe_key(&identity.key) || keys.contains(&identity.key) { partial = true; continue; }
        keys.push(identity.key.clone());
        if let Some(folder) = folder {
            if identity.directories.iter().any(|d| folder_path(d).as_deref() == Some(folder)) {
                exact.push(identity.key.clone());
            } else if folder.rsplit('/').next() == Some(identity.key.as_str()) {
                candidates.push(identity.key.clone());
            }
        }
    }
    partial |= projects.truncated;
    let selected = if !partial && exact.len() == 1 { exact.first().cloned() } else { None };
    let status = if selected.is_some() { "exact" } else if exact.is_empty() && !candidates.is_empty() { "candidate" } else { "select" };
    // The key that was asked for goes first, so no cut takes it.
    if let Some(at) = selected.as_ref().and_then(|key| keys.iter().position(|k| k == key)) { keys[..=at].rotate_right(1); }
    let mut truncated = projects.truncated || keys.len() > engram::MAX_PROJECTS;
    keys.truncate(engram::MAX_PROJECTS);
    // With the exact key found the question is answered, however many other projects are left out of the list.
    let complete = !partial && (selected.is_some() || !truncated);
    let mut v = envelope(if complete { "available" } else { "partial" });
    v["keys"] = json!(keys);
    v["mapping"] = json!({"status":status,"project":selected,"candidates":if exact.is_empty() { candidates } else { exact }});
    v["diagnostic"] = json!(if selected.is_some() { EXACT } else { SELECT });
    v["truncated"] = json!(truncated);
    while super::super::block(&v.to_string(), "tool_results").len() > budget {
        truncated = true;
        v["truncated"] = json!(truncated);
        let keys = v["keys"].as_array_mut().unwrap();
        if selected.is_some() && keys.len() > 1 { keys.pop(); continue; }
        // No mapping may claim completeness or name a key that is no longer in the list.
        let left = keys.pop().is_some();
        v["state"] = json!("partial");
        v["mapping"] = json!({"status":"select","project":null,"candidates":[]});
        v["diagnostic"] = json!(SELECT);
        if !left { break; }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
    use crate::monitor::Monitor;
    use crate::store::EventStore;
    use std::sync::{Mutex, atomic::AtomicBool};

    struct DummyProvider;
    impl Provider for DummyProvider {
        fn name(&self) -> &'static str { "test" }
        fn model(&self) -> String { "test".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
            Ok(ProviderReply { response: r#"{"say":"ok"}"#.into(), model: "test".into(), usage: None })
        }
    }

    struct StubClient { calls: Mutex<usize> }
    impl MemoryClient for StubClient {
        fn projects(&self) -> Result<engram::Projects, engram::Failure> {
            *self.calls.lock().unwrap() += 1;
            Ok(engram::Projects {
                items: vec![engram::ProjectIdentity { key: "demo".into(), directories: vec!["/work/demo".into()] }],
                partial: false,
                truncated: false,
            })
        }
        fn search(&self, _: &str, _: &str, _: usize) -> Result<engram::Page, engram::Failure> { panic!("no implicit search") }
        fn context(&self, _: &str) -> Result<engram::Context, engram::Failure> { panic!("no implicit context") }
    }

    fn test_aether() -> Arc<Aether> {
        let store = Arc::new(EventStore::new(10));
        let assistant = Arc::new(Assistant::new(store, Arc::new(DummyProvider), None, Limits::default()));
        let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
        Aether::new(assistant, monitor, Arc::new(|_| {}))
    }

    #[test]
    fn parse_folder_accepts_omitted_null_and_valid_paths() {
        assert_eq!(parse_folder(None), Ok(None));
        assert_eq!(parse_folder(Some(&Value::Null)), Ok(None));
        assert_eq!(parse_folder(Some(&json!("C:\\work\\demo\\"))), Ok(Some("C:/work/demo".into())));
        assert_eq!(parse_folder(Some(&json!("/work/demo"))), Ok(Some("/work/demo".into())));
    }

    #[test]
    fn parse_folder_refuses_empty_whitespace_invisible_oversized_and_non_strings() {
        let oversized = "a".repeat(1025);
        for bad in [
            json!(""),
            json!("   "),
            json!(" /work/demo"),
            json!("/work/demo "),
            json!("a\u{202e}b"),
            json!("a\nb"),
            json!(oversized),
            json!(7),
            json!(true),
            json!([]),
            json!({}),
        ] {
            assert_eq!(parse_folder(Some(&bad)), Err(BAD_DISCOVERY), "{bad}");
        }
    }

    #[test]
    fn memory_projects_tool_accepts_null_folder_and_refuses_invalid_types() {
        let aether = test_aether();
        let client = Arc::new(StubClient { calls: Mutex::new(0) });
        aether.set_memory_client(client.clone());

        let run = |args: Value| -> Value {
            let ToolOutcome::Result(raw) = aether.memory_projects_tool(&Call { tool: "memory_projects".into(), args }, 12_000) else {
                panic!("memory_projects must never ask for confirmation");
            };
            serde_json::from_str(&raw).unwrap()
        };

        let null_out = run(json!({"folder": null}));
        assert_eq!(null_out["state"], "available", "{null_out}");
        assert_eq!(null_out["keys"], json!(["demo"]));
        assert_eq!(null_out["mapping"]["status"], "select");
        assert!(null_out["mapping"]["project"].is_null());
        assert_eq!(*client.calls.lock().unwrap(), 1);

        for invalid in [
            json!({"folder": 7}),
            json!({"folder": true}),
            json!({"folder": ""}),
            json!({"folder": " /work/demo"}),
            json!({"folder": null, "extra": 1}),
            Value::Null,
        ] {
            let out = run(invalid.clone());
            assert_eq!(out["state"], "refused", "{invalid}: {out}");
            assert!(out.get("keys").is_none(), "{invalid}: {out}");
        }
        assert_eq!(*client.calls.lock().unwrap(), 1, "refused calls must not hit the client");
    }
}
