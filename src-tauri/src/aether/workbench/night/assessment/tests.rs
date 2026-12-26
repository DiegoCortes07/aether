use super::*;
use serde_json::json;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}
fn track() -> Track {
    Track {
        id: "F1".into(),
        title: "Exportar datos".into(),
        criteria: vec!["Exportar datos".into()],
        ..Default::default()
    }
}

#[test]
fn discovery_filters_before_numbering() {
    let mut g = Grant {
        count: 2,
        ..Default::default()
    };
    let good = json!({"title":"Exportar datos","category":"feature","criteria":["Exporta CSV válido"],"citation":"Cargo.toml:1","impact":"Permite análisis externo","measure":"Reimportar el CSV","quality":"useful"});
    let mut proposals = vec![];
    for (field, value) in [
        ("citation", "../Cargo.toml:1"),
        ("quality", "overengineered"),
        ("impact", ""),
        ("quality", "theater"),
        ("category", "other"),
    ] {
        let mut bad = good.clone();
        bad[field] = json!(value);
        bad["title"] = json!("Idea rechazada");
        proposals.push(bad);
    }
    proposals.extend([good.clone(), good.clone()]);
    let mut perf = good;
    perf["category"] = json!("performance");
    perf["title"] = json!("Reducir memoria");
    perf["criteria"] = json!(["Reduce RSS un 10%"]);
    proposals.push(perf);
    let reply = json!({"proposals":proposals}).to_string();
    let tracks = discover(&g, root(), &reply).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].title, "Exportar datos");
    assert_eq!(tracks[0].id, "P1");
    g.benchmark = Some(vec!["bench".into()]);
    assert_eq!(discover(&g, root(), &reply).unwrap()[1].id, "P2");
}
#[test]
fn contract_requires_real_location_and_demonstration() {
    let spec = json!({"architecture":"Motor de exportación","invariants":["Mantener orden"],"criteria":["Exporta CSV válido"],"citation":"Cargo.toml:1","demo":{"action":"Exportar dos filas","expected":"CSV con dos filas"}});
    assert_eq!(specify(root(), &spec.to_string()).unwrap(), spec);
    for bad in [
        "Cargo.toml:0",
        "Cargo.toml:999999",
        "/Cargo.toml:1",
        ".git/config:1",
        "Cargo.toml:1:1",
    ] {
        assert!(specify(root(), &spec.to_string().replace("Cargo.toml:1", bad)).is_err());
    }
    assert!(specify(root(), &spec.to_string().replace("Exportar dos filas", " ")).is_err());
    assert!(specify(
        root(),
        r#"{"infeasible":"Falta la dependencia externa","citation":"Cargo.toml:1"}"#
    )
    .is_ok());
}
#[test]
fn delivery_is_not_free_text() {
    let report = json!({"summary":"Añadí exportación","addressed":["C1"],"checks":["cargo test"]});
    assert_eq!(delivery(&track(), &report.to_string()).unwrap(), report);
    for field in ["summary", "addressed", "checks"] {
        let mut bad = report.clone();
        bad[field] = Value::Null;
        assert!(delivery(&track(), &bad.to_string()).is_err());
    }
    assert!(delivery(&track(), &report.to_string().replace("C1", "C2")).is_err());
}
fn critique() -> Value {
    json!({"proof":[{"criterion":"C1","citation":"Cargo.toml:1","evidence":"Exporta filas reales","passed":true}],"fidelity":{"original":"Exportar datos","verdict":"faithful","citation":"Cargo.toml:1","evidence":"Se usa el motor real"},"findings":[]})
}
#[test]
fn independent_fidelity_and_complete_proof() {
    let run = |v: &Value| review(&track(), "SHA", root(), &v.to_string());
    let mut v = critique();
    assert!(run(&v).unwrap().is_empty());
    for verdict in ["shell", "simulation", "divergent"] {
        v["fidelity"]["verdict"] = json!(verdict);
        let f = run(&v).unwrap();
        assert_eq!(f[0].severity, "blocker");
        assert_eq!(f, run(&v).unwrap());
    }
    for key in ["proof", "fidelity"] {
        let mut bad = critique();
        bad[key] = Value::Null;
        assert!(run(&bad).is_err());
    }
    v = critique();
    v["proof"] = json!([]);
    assert!(run(&v).is_err());
    v = critique();
    v["proof"][0]["passed"] = json!(false);
    assert!(run(&v).is_err());
    v["findings"] = json!([{"criterion":"C1","kind":"technical","severity":"blocker","citation":"Cargo.toml:1","evidence":"Pierde filas vacías","suggestion":"Conservar filas vacías"}]);
    assert_eq!(run(&v).unwrap()[0].status, "open");
    v["findings"][0]["suggestion"] = json!("");
    assert!(run(&v).is_err());
}
#[test]
fn visual_needs_comparison_and_rubric() {
    let mut t = track();
    t.category = "visual".into();
    let run = |v: &Value| review(&t, "SHA", root(), &v.to_string());
    let mut v = critique();
    assert!(run(&v).is_err());
    v["visual"] = json!({"before":"a.png","after":"b.png","scenario":"pantalla inicial","contrast":true,"hierarchy":true,"unclipped":true,"empty":true,"error":true,"scroll":true});
    assert!(run(&v).unwrap().is_empty());
    v["visual"]["unclipped"] = json!(false);
    assert!(run(&v).is_err());
    v["findings"] = json!([{
        "criterion":"C1", "kind":"visual", "severity":"blocker", "citation":"a.png",
        "evidence":"Se corta el título", "suggestion":"Permitir dos líneas"
    }]);
    assert!(run(&v).is_err());
    v["findings"][0]["citation"] = json!("b.png");
    assert_eq!(
        run(&v).unwrap()[0].evidence,
        "b.png / pantalla inicial · Se corta el título"
    );
}

#[test]
fn rejects_wrong_track_and_repeated_proof() {
    let mut t = track();
    let mut v = critique();
    v["fidelity"]["original"] = json!("Otro objetivo");
    assert!(review(&t, "SHA", root(), &v.to_string()).is_err());
    t.criteria.push("Persistir CSV".into());
    let mut v = critique();
    v["proof"] = json!([v["proof"][0], v["proof"][0]]);
    assert!(review(&t, "SHA", root(), &v.to_string()).is_err());
    v["proof"][1]["criterion"] = json!("C2");
    assert!(review(&t, "SHA", root(), &v.to_string())
        .unwrap()
        .is_empty());
}

#[test]
fn role_prompts_include_required_fields() {
    for (role, field) in [
        ("discover", "proposals"),
        ("specify", "demo"),
        ("implement", "addressed"),
        ("fix", "checks"),
        ("critic_tech", "fidelity"),
        ("critic_visual", "unclipped"),
    ] {
        assert!(format_for(role).contains(field));
    }
}
