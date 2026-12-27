use super::*;

#[test]
fn every_engine_choice_reloads_with_its_audit_and_unknown_changes_nothing() {
    // Named in-memory SQLite keeps this reload test off the filesystem.
    let uri = format!("file:engine-{}?mode=memory&cache=shared", uuid::Uuid::new_v4());
    let anchor = Connection::open(&uri).unwrap();
    for (i, engine) in ["auto", "claude", "openai", "deepseek", "agy"].into_iter().enumerate() {
        let settings = EngineSettings { engine: engine.into(), fallback: i % 2 == 0 };
        {
            let memory = Memory::with(Connection::open(&uri).unwrap(), false).unwrap();
            memory.set_engine_settings(&settings, i as u64).unwrap();
        }
        let reloaded = Memory::with(Connection::open(&uri).unwrap(), false).unwrap();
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

fn store_raw(m: &Memory, json: &str) {
    m.conn.lock().unwrap().execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('engine', ?1)", [json]).unwrap();
}

fn stored_raw(m: &Memory) -> String {
    m.conn.lock().unwrap().query_row("SELECT value FROM jarvis_settings WHERE key = 'engine'", [], |r| r.get(0)).unwrap()
}

fn models(pairs: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn an_old_row_without_models_loads_unchanged() {
    let m = Memory::open_in_memory().unwrap();
    store_raw(&m, r#"{"engine":"deepseek","fallback":false}"#);
    assert_eq!(m.engine_settings(), EngineSettings { engine: "deepseek".into(), fallback: false });
    assert!(m.engine_models().is_empty());
}

#[test]
fn a_garbage_models_value_never_resets_the_engine_or_the_fallback() {
    let m = Memory::open_in_memory().unwrap();
    for garbage in [r#""x""#, "[1,2]", "7", "null", r#"{"deepseek":5}"#, r#"{"deepseek":["a"]}"#, r#"{"deepseek":null}"#, "true"] {
        store_raw(&m, &format!(r#"{{"engine":"agy","fallback":false,"models":{garbage}}}"#));
        assert_eq!(m.engine_settings(), EngineSettings { engine: "agy".into(), fallback: false }, "{garbage}");
        assert!(m.engine_models().is_empty(), "{garbage}");
    }
}

#[test]
fn invalid_model_entries_are_dropped_one_by_one_and_the_good_ones_stay() {
    let m = Memory::open_in_memory().unwrap();
    store_raw(&m, r#"{"engine":"deepseek","fallback":true,"models":{"deepseek":"deepseek-v4-pro","agy":"not-a-model","claude":"opus","auto":"x","gpt":"y","openai":7}}"#);
    assert_eq!(m.engine_settings(), EngineSettings { engine: "deepseek".into(), fallback: true });
    assert_eq!(m.engine_models(), models(&[("deepseek", "deepseek-v4-pro"), ("claude", "opus")]));
}

#[test]
fn choosing_a_model_is_audited_once_atomic_and_keeps_the_engine_and_the_fallback() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_settings(&EngineSettings { engine: "agy".into(), fallback: false }, 1).unwrap();
    m.set_engine_model("deepseek", "deepseek-v4-pro", 2).unwrap();
    assert_eq!(m.engine_settings(), EngineSettings { engine: "agy".into(), fallback: false });
    assert_eq!(m.engine_models(), models(&[("deepseek", "deepseek-v4-pro")]));
    let audit = m.audit_list(100);
    assert_eq!(audit.len(), 2, "one row for the engine, one for the model");
    assert!(audit.iter().all(|e| e.action_kind == "engine_settings"));
    assert!(audit.iter().any(|e| e.payload.contains("deepseek-v4-pro") && e.payload.contains("\"engine\":\"agy\"")));
    let raw: serde_json::Value = serde_json::from_str(&stored_raw(&m)).unwrap();
    assert_eq!(raw["models"]["deepseek"], "deepseek-v4-pro");
    assert_eq!((raw["engine"].as_str(), raw["fallback"].as_bool()), (Some("agy"), Some(false)));
}

#[test]
fn choosing_the_same_model_again_writes_nothing() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_model("claude", "opus", 1).unwrap();
    let before = (m.audit_list(100), stored_raw(&m));
    m.set_engine_model("claude", "opus", 2).unwrap();
    assert_eq!((m.audit_list(100), stored_raw(&m)), before);
}

#[test]
fn an_unknown_model_or_engine_changes_nothing() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_settings(&EngineSettings { engine: "deepseek".into(), fallback: true }, 1).unwrap();
    m.set_engine_model("deepseek", "deepseek-v4-pro", 2).unwrap();
    let before = (m.audit_list(100), stored_raw(&m), m.engine_models());
    for (engine, model) in [("deepseek", "gpt-9"), ("deepseek", ""), ("deepseek", "sonnet"), ("auto", "deepseek-flash"), ("gpt", "x"), ("agy", "deepseek-flash"), ("deepseek", "--model")] {
        assert!(m.set_engine_model(engine, model, 9).is_err(), "{engine}/{model}");
        assert_eq!((m.audit_list(100), stored_raw(&m), m.engine_models()), before, "{engine}/{model}");
    }
}

#[test]
fn saving_the_engine_again_keeps_the_stored_models() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_model("deepseek", "deepseek-v4-pro", 1).unwrap();
    m.set_engine_model("claude", "opus", 2).unwrap();
    m.set_engine_settings(&EngineSettings { engine: "agy".into(), fallback: false }, 3).unwrap();
    assert_eq!(m.engine_settings(), EngineSettings { engine: "agy".into(), fallback: false });
    assert_eq!(m.engine_models(), models(&[("claude", "opus"), ("deepseek", "deepseek-v4-pro")]));
}

#[test]
fn a_row_with_no_models_is_written_without_the_field_like_before() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_settings(&EngineSettings { engine: "agy".into(), fallback: true }, 1).unwrap();
    assert_eq!(stored_raw(&m), r#"{"engine":"agy","fallback":true}"#);
}

#[test]
fn a_rejected_engine_save_leaves_the_stored_models_alone() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_model("deepseek", "deepseek-v4-pro", 1).unwrap();
    let before = (m.audit_list(100), stored_raw(&m));
    assert!(m.set_engine_settings(&EngineSettings { engine: "gpt".into(), fallback: false }, 2).is_err());
    assert_eq!((m.audit_list(100), stored_raw(&m)), before);
}

#[test]
fn an_old_row_is_rewritten_byte_identical_and_an_unreadable_engine_becomes_the_default_it_already_read_as() {
    let m = Memory::open_in_memory().unwrap();
    store_raw(&m, r#"{"engine":"claude","fallback":false}"#);
    m.set_engine_settings(&EngineSettings { engine: "claude".into(), fallback: false }, 1).unwrap();
    assert_eq!(stored_raw(&m), r#"{"engine":"claude","fallback":false}"#);
    for unreadable in ["not json", r#"{"engine":"gpt","fallback":false}"#, ""] {
        store_raw(&m, unreadable);
        assert_eq!(m.engine_settings(), EngineSettings::default(), "{unreadable:?}");
        m.set_engine_model("deepseek", "deepseek-v4-pro", 2).unwrap();
        assert_eq!(m.engine_settings(), EngineSettings::default(), "the unreadable row becomes the default it already read as");
        assert_eq!(stored_raw(&m), r#"{"engine":"auto","fallback":true,"models":{"deepseek":"deepseek-v4-pro"}}"#);
    }
}

#[test]
fn clearing_a_model_is_one_audited_write_and_keeps_the_rest() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_model("deepseek", "deepseek-v4-pro", 1).unwrap();
    m.set_engine_model("claude", "opus", 2).unwrap();
    m.clear_engine_model("deepseek", 3).unwrap();
    assert_eq!(m.engine_models(), models(&[("claude", "opus")]));
    assert_eq!(m.audit_list(100).len(), 3);
    m.clear_engine_model("deepseek", 4).unwrap();
    assert_eq!(m.audit_list(100).len(), 3, "nothing to clear: nothing written");
    m.clear_engine_model("claude", 5).unwrap();
    assert_eq!(stored_raw(&m), r#"{"engine":"auto","fallback":true}"#, "an empty map is omitted again");
}

#[test]
fn two_connections_writing_engine_models_both_land() {
    let uri = format!("file:engine-busy-{}?mode=memory&cache=shared", uuid::Uuid::new_v4());
    let anchor = Connection::open(&uri).unwrap();
    let a = Memory::with(Connection::open(&uri).unwrap(), false).unwrap();
    let b = Memory::with(Connection::open(&uri).unwrap(), false).unwrap();
    a.set_engine_model("deepseek", "deepseek-v4-pro", 1).unwrap();
    b.set_engine_model("claude", "opus", 2).unwrap();
    assert_eq!(a.engine_models(), models(&[("claude", "opus"), ("deepseek", "deepseek-v4-pro")]));
    drop(anchor);
}

// ---- T9 (S17): the provider and its model in one audited write -------------------------------------------------------

#[test]
fn engine_and_model_are_saved_together_in_one_audit_row_keeping_the_fallback_and_the_other_models() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_settings(&EngineSettings { engine: "auto".into(), fallback: false }, 1).unwrap();
    m.set_engine_model("deepseek", "deepseek-v4-pro", 2).unwrap();
    let audits = m.audit_list(100).len();
    m.set_engine_and_model("claude", "claude-opus-5-5", 3).unwrap();
    assert_eq!(m.engine_settings(), EngineSettings { engine: "claude".into(), fallback: false });
    assert_eq!(m.engine_models(), models(&[("claude", "claude-opus-5-5"), ("deepseek", "deepseek-v4-pro")]));
    let audit = m.audit_list(100);
    assert_eq!(audit.len(), audits + 1, "one change, one audit row");
    assert!(audit.iter().any(|e| e.action_kind == "engine_settings" && e.payload.contains("claude-opus-5-5") && e.payload.contains(r#""engine":"claude""#)));
    assert_eq!(serde_json::from_str::<serde_json::Value>(&stored_raw(&m)).unwrap()["engine"], "claude", "the stored row keeps its format");
}

#[test]
fn engine_and_model_refuse_unknown_engines_models_and_auto_without_touching_anything() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_settings(&EngineSettings { engine: "agy".into(), fallback: true }, 1).unwrap();
    m.set_engine_model("deepseek", "deepseek-v4-pro", 2).unwrap();
    let before = (m.audit_list(100), stored_raw(&m), m.engine_models(), m.engine_settings());
    for (engine, model, why) in [("claude", "gpt-9", "Modelo desconocido"), ("claude", "", "Modelo desconocido"), ("claude", "o3", "Modelo desconocido"), ("auto", "deepseek-flash", "Motor desconocido"), ("gpt", "x", "Motor desconocido"), ("openai", "claude-opus-5-5", "Modelo desconocido")] {
        assert_eq!(m.set_engine_and_model(engine, model, 9).unwrap_err(), why, "{engine}/{model}");
        assert_eq!((m.audit_list(100), stored_raw(&m), m.engine_models(), m.engine_settings()), before, "{engine}/{model}");
    }
}

#[test]
fn engine_and_model_with_the_same_values_still_audit_the_choice_of_provider() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_and_model("agy", "gemini-4-neon-high", 1).unwrap();
    m.set_engine_and_model("agy", "gemini-4-neon-high", 2).unwrap();
    assert_eq!(m.audit_list(100).len(), 2);
}

#[test]
fn a_stored_o3_is_dropped_alone_and_a_stored_claude_alias_keeps_loading() {
    let m = Memory::open_in_memory().unwrap();
    store_raw(&m, r#"{"engine":"openai","fallback":true,"models":{"openai":"o3","claude":"sonnet","deepseek":"deepseek-v4-pro"}}"#);
    assert_eq!(m.engine_settings(), EngineSettings { engine: "openai".into(), fallback: true });
    assert_eq!(m.engine_models(), models(&[("claude", "sonnet"), ("deepseek", "deepseek-v4-pro")]));
}

// ---- T2 (S2, S3): the reasoning effort of each engine -----------------------------------------------------------------

#[test]
fn an_old_row_without_efforts_has_none() {
    let m = Memory::open_in_memory().unwrap();
    store_raw(&m, r#"{"engine":"claude","fallback":false,"models":{"claude":"opus"}}"#);
    assert!(m.engine_efforts().is_empty());
    assert_eq!(m.engine_models(), models(&[("claude", "opus")]));
}

#[test]
fn choosing_an_effort_is_audited_once_atomic_and_keeps_the_rest_of_the_row() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_settings(&EngineSettings { engine: "claude".into(), fallback: false }, 1).unwrap();
    m.set_engine_model("claude", "claude-opus-5-5", 2).unwrap();
    m.set_engine_effort("claude", "XHigh", 3).unwrap();
    assert_eq!(m.engine_efforts(), models(&[("claude", "xhigh")]), "the table's spelling is stored");
    assert_eq!(m.engine_settings(), EngineSettings { engine: "claude".into(), fallback: false });
    assert_eq!(m.engine_models(), models(&[("claude", "claude-opus-5-5")]));
    let audit = m.audit_list(100);
    assert_eq!(audit.len(), 3, "one row per change");
    assert!(audit.iter().all(|e| e.action_kind == "engine_settings"));
    assert!(audit.iter().any(|e| e.payload.contains(r#""efforts":{"claude":"xhigh"}"#) && e.payload.contains("claude-opus-5-5") && e.payload.contains(r#""fallback":false"#)));
    assert_eq!(stored_raw(&m), r#"{"engine":"claude","fallback":false,"models":{"claude":"claude-opus-5-5"},"efforts":{"claude":"xhigh"}}"#);
}

#[test]
fn an_effort_is_checked_against_the_stored_model_else_the_default_one() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_effort("openai", "max", 1).unwrap();
    assert_eq!(m.engine_efforts(), models(&[("openai", "max")]), "the default model has max");
    assert_eq!(m.set_engine_effort("openai", "ultra", 2).unwrap_err(), "Esfuerzo desconocido", "the default model has no ultra");
    m.set_engine_model("claude", "claude-opus-4-6", 3).unwrap();
    let before = (m.audit_list(100), stored_raw(&m));
    assert_eq!(m.set_engine_effort("claude", "xhigh", 4).unwrap_err(), "Esfuerzo desconocido");
    assert_eq!((m.audit_list(100), stored_raw(&m)), before);
    m.set_engine_effort("claude", "max", 5).unwrap();
    assert_eq!(m.engine_efforts(), models(&[("claude", "max"), ("openai", "max")]));
}

#[test]
fn an_effort_refusal_changes_nothing() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_effort("deepseek", "high", 1).unwrap();
    let before = (m.audit_list(100), stored_raw(&m), m.engine_efforts());
    for (engine, effort, why) in [
        ("deepseek", "ultra", "Esfuerzo desconocido"), ("deepseek", "", "Esfuerzo desconocido"), ("deepseek", " high", "Esfuerzo desconocido"),
        ("auto", "high", "Motor desconocido"), ("gpt", "high", "Motor desconocido"),
        ("agy", "high", "El esfuerzo de ese proveedor va en el modelo"),
    ] {
        assert_eq!(m.set_engine_effort(engine, effort, 9).unwrap_err(), why, "{engine}/{effort}");
        assert_eq!((m.audit_list(100), stored_raw(&m), m.engine_efforts()), before, "{engine}/{effort}");
    }
}

#[test]
fn choosing_the_same_effort_again_writes_nothing() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_effort("claude", "high", 1).unwrap();
    let before = (m.audit_list(100), stored_raw(&m));
    m.set_engine_effort("claude", "HIGH", 2).unwrap();
    assert_eq!((m.audit_list(100), stored_raw(&m)), before);
}

#[test]
fn clearing_an_effort_is_one_audited_write_and_nothing_saved_writes_nothing() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_effort("claude", "high", 1).unwrap();
    m.set_engine_effort("openai", "low", 2).unwrap();
    m.clear_engine_effort("claude", 3).unwrap();
    assert_eq!(m.engine_efforts(), models(&[("openai", "low")]));
    assert_eq!(m.audit_list(100).len(), 3);
    m.clear_engine_effort("claude", 4).unwrap();
    assert_eq!(m.audit_list(100).len(), 3, "nothing to clear: nothing written");
    assert_eq!(m.clear_engine_effort("gpt", 5).unwrap_err(), "Motor desconocido");
    assert_eq!(m.audit_list(100).len(), 3);
    m.clear_engine_effort("openai", 6).unwrap();
    assert_eq!(stored_raw(&m), r#"{"engine":"auto","fallback":true}"#, "an empty map is omitted again");
}

#[test]
fn invalid_effort_entries_are_dropped_one_by_one_and_never_reset_the_row() {
    let m = Memory::open_in_memory().unwrap();
    store_raw(&m, r#"{"engine":"claude","fallback":false,"models":{"claude":"claude-opus-4-6"},"efforts":{"claude":"xhigh","openai":"MAX","deepseek":"high","agy":"high","auto":"low","gpt":"low"}}"#);
    assert_eq!(m.engine_settings(), EngineSettings { engine: "claude".into(), fallback: false });
    assert_eq!(m.engine_models(), models(&[("claude", "claude-opus-4-6")]));
    assert_eq!(m.engine_efforts(), models(&[("deepseek", "high"), ("openai", "max")]), "xhigh is not Opus 4.6's; agy, auto and gpt never have one; the spelling is the table's");
    for garbage in [r#""x""#, "[1]", "7", "null", r#"{"claude":5}"#, r#"{"claude":null}"#] {
        store_raw(&m, &format!(r#"{{"engine":"agy","fallback":false,"efforts":{garbage}}}"#));
        assert_eq!(m.engine_settings(), EngineSettings { engine: "agy".into(), fallback: false }, "{garbage}");
        assert!(m.engine_efforts().is_empty(), "{garbage}");
    }
}

#[test]
fn the_existing_writers_keep_the_efforts_of_the_row() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_effort("claude", "high", 1).unwrap();
    m.set_engine_effort("deepseek", "max", 2).unwrap();
    m.set_engine_settings(&EngineSettings { engine: "openai".into(), fallback: false }, 3).unwrap();
    assert_eq!(m.engine_efforts(), models(&[("claude", "high"), ("deepseek", "max")]));
    m.set_engine_model("openai", "gpt-6-luna", 4).unwrap();
    m.set_engine_and_model("agy", "gemini-4-neon-high", 5).unwrap();
    m.clear_engine_model("openai", 6).unwrap();
    assert_eq!(m.engine_efforts(), models(&[("claude", "high"), ("deepseek", "max")]));
    assert_eq!(m.engine_settings(), EngineSettings { engine: "agy".into(), fallback: false });
}

#[test]
fn changing_the_model_drops_an_effort_the_new_model_lacks_in_the_same_write() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_model("claude", "claude-opus-5-5", 1).unwrap();
    m.set_engine_effort("claude", "xhigh", 2).unwrap();
    m.set_engine_model("openai", "gpt-6-sol", 3).unwrap();
    m.set_engine_effort("openai", "ultra", 4).unwrap();
    let audits = m.audit_list(100).len();
    m.set_engine_model("claude", "claude-opus-4-6", 5).unwrap();
    assert_eq!(m.engine_efforts(), models(&[("openai", "ultra")]));
    assert_eq!(m.audit_list(100).len(), audits + 1, "model and effort in one audit row");
    let last = m.audit_list(100).into_iter().find(|e| e.payload.contains("claude-opus-4-6")).unwrap();
    assert!(!last.payload.contains("xhigh"));
    // still valid for the new model: kept
    m.set_engine_effort("claude", "max", 6).unwrap();
    m.set_engine_model("claude", "claude-sonnet-4-6", 7).unwrap();
    assert_eq!(m.engine_efforts(), models(&[("claude", "max"), ("openai", "ultra")]));
    // the picker's write does the same
    m.set_engine_and_model("openai", "gpt-6-luna", 8).unwrap();
    assert_eq!(m.engine_efforts(), models(&[("claude", "max")]), "gpt-6-luna has no ultra");
}

#[test]
fn clearing_a_model_revalidates_the_effort_against_the_default_model() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_model("claude", "claude-opus-5-5", 1).unwrap();
    m.set_engine_effort("claude", "xhigh", 2).unwrap();
    m.set_engine_model("openai", "gpt-6-luna", 3).unwrap();
    m.set_engine_effort("openai", "max", 4).unwrap();
    m.clear_engine_model("claude", 5).unwrap();
    m.clear_engine_model("openai", 6).unwrap();
    assert_eq!(m.engine_efforts(), models(&[("claude", "xhigh"), ("openai", "max")]), "claude-sonnet-5-5 and the default Codex model accept them");
}

#[test]
fn clearing_a_model_drops_an_effort_the_default_model_lacks() {
    let m = Memory::open_in_memory().unwrap();
    m.set_engine_model("openai", "gpt-6-sol", 1).unwrap();
    m.set_engine_effort("openai", "ultra", 2).unwrap();
    m.clear_engine_model("openai", 3).unwrap();
    assert!(m.engine_efforts().is_empty(), "the default Codex model has no ultra");
    assert_eq!(m.audit_list(100).len(), 3, "the model and its effort leave in one audit row");
}
