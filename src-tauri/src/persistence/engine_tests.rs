use super::*;

#[test]
fn every_engine_choice_reloads_with_its_audit_and_unknown_changes_nothing() {
    // Named in-memory SQLite keeps this reload test off the filesystem.
    let uri = format!("file:engine-{}?mode=memory&cache=shared", uuid::Uuid::new_v4());
    let anchor = Connection::open(&uri).unwrap();
    for (i, engine) in ["auto", "claude", "openai", "deepseek", "agy"].into_iter().enumerate() {
        let settings = EngineSettings { engine: engine.into(), fallback: i % 2 == 0 };
        {
            let memory = Memory::with(Connection::open(&uri).unwrap()).unwrap();
            memory.set_engine_settings(&settings, i as u64).unwrap();
        }
        let reloaded = Memory::with(Connection::open(&uri).unwrap()).unwrap();
        assert_eq!(reloaded.engine_settings(), settings);
        let audit = reloaded.audit_list(100);
        assert_eq!(audit.len(), i + 1);
        assert!(audit.iter().all(|entry| entry.action_kind == "engine_settings"));
        for unknown in ["gpt", "Claude", "", " auto", "openai "] {
            let invalid = EngineSettings { engine: unknown.into(), fallback: !settings.fallback };
            assert_eq!(reloaded.set_engine_settings(&invalid, 99).unwrap_err(), "Motor desconocido");
            assert_eq!(reloaded.engine_settings(), settings);
            assert_eq!(reloaded.audit_list(100), audit);
        }
    }
    drop(anchor);
}
