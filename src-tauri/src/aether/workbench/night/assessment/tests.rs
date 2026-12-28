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
        ("supervise", "track_verdicts"),
        ("supervise", "extra_proposals"),
        ("supervise", "design_improvements"),
    ] {
        assert!(format_for(role).contains(field), "{role} missing {field}");
    }
    for field in ["pending_work", "pending_verifications", "goal_state"] {
        assert!(format_for("implement").contains(field));
        assert!(format_for("fix").contains(field));
    }
    for field in [
        "pending_verifications",
        "pending_items",
        "design_improvements",
        "goal_state",
    ] {
        assert!(format_for("critic_tech").contains(field));
    }
}

#[test]
fn discover_marks_tracks_with_discovered_origin() {
    let g = Grant {
        count: 1,
        ..Default::default()
    };
    let reply = json!({
        "proposals": [{
            "title": "Exportar datos",
            "category": "feature",
            "criteria": ["Exporta CSV válido"],
            "citation": "Cargo.toml:1",
            "impact": "Permite análisis externo",
            "measure": "Reimportar el CSV",
            "quality": "useful"
        }]
    })
    .to_string();
    let tracks = discover(&g, root(), &reply).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].origin, "discovered");
}

#[test]
fn delivery_supports_pending_work_and_pending_verifications() {
    let pending_verif = json!({
        "summary": "Implementación completa; falta prueba en hardware real",
        "addressed": ["C1"],
        "checks": [],
        "pending_verifications": ["Ejecutar smoke test en Windows"],
        "goal_state": "implemented_pending_verification"
    });
    assert_eq!(
        delivery(&track(), &pending_verif.to_string()).unwrap(),
        pending_verif
    );

    let pending_work = json!({
        "summary": "Avance parcial del parser",
        "addressed": [],
        "checks": [],
        "pending_work": ["Conectar serialización final"],
        "goal_state": "incomplete"
    });
    assert_eq!(
        delivery(&track(), &pending_work.to_string()).unwrap(),
        pending_work
    );

    // Empty checks with no pending work or verification is rejected.
    let empty_checks = json!({
        "summary": "Sin pruebas",
        "addressed": ["C1"],
        "checks": []
    });
    assert!(delivery(&track(), &empty_checks.to_string()).is_err());

    // Null checks is still rejected even with pending_verifications.
    let mut null_checks = pending_verif.clone();
    null_checks["checks"] = Value::Null;
    assert!(delivery(&track(), &null_checks.to_string()).is_err());

    // Invalid criterion is rejected even when pending_work is present.
    let mut bad_criterion = pending_work.clone();
    bad_criterion["addressed"] = json!(["C2"]);
    assert!(delivery(&track(), &bad_criterion.to_string()).is_err());

    // Invalid goal_state and blank pending item are rejected.
    let mut bad_goal = pending_verif.clone();
    bad_goal["goal_state"] = json!("done");
    assert!(delivery(&track(), &bad_goal.to_string()).is_err());

    let mut blank_pending = pending_verif;
    blank_pending["pending_verifications"] = json!(["   "]);
    assert!(delivery(&track(), &blank_pending.to_string()).is_err());
}

#[test]
fn review_detailed_extracts_pending_design_and_goal_state() {
    let mut v = critique();
    v["pending_verifications"] = json!(["Confirmar despliegue en máquina remota"]);
    v["pending_items"] = json!(["Agregar manejo de reintentos"]);
    v["design_improvements"] = json!(["Separar adaptador de transporte"]);
    v["goal_state"] = json!("implemented_pending_verification");

    let report = review_detailed(&track(), "SHA", root(), &v.to_string()).unwrap();
    assert!(report.findings.is_empty());
    assert_eq!(
        report.pending_verifications,
        vec!["Confirmar despliegue en máquina remota"]
    );
    assert_eq!(report.pending_items, vec!["Agregar manejo de reintentos"]);
    assert_eq!(
        report.design_improvements,
        vec!["Separar adaptador de transporte"]
    );
    assert_eq!(
        report.goal_state,
        Some(GoalState::ImplementedPendingVerification)
    );

    // Blank entries in optional lists are rejected.
    for field in [
        "pending_verifications",
        "pending_items",
        "design_improvements",
    ] {
        let mut bad = v.clone();
        bad[field] = json!([""]);
        assert!(review_detailed(&track(), "SHA", root(), &bad.to_string()).is_err());
    }

    // Visual track without visual rubric is accepted only when visual pending verification is explicitly declared.
    let mut visual_track = track();
    visual_track.category = "visual".into();
    assert!(review_detailed(&visual_track, "SHA", root(), &v.to_string()).is_err());
    v["pending_verifications"] = json!(["Verificación visual pendiente: faltan capturas"]);
    let vis_report = review_detailed(&visual_track, "SHA", root(), &v.to_string()).unwrap();
    assert_eq!(vis_report.pending_verifications.len(), 1);
}

#[test]
fn supervise_validates_verdicts_and_filters_extra_proposals() {
    let n = Night {
        round: 2,
        grant: Grant {
            count: 2,
            max_ideas: 3,
            ..Default::default()
        },
        tracks: vec![
            Track {
                id: "F1".into(),
                category: "feature".into(),
                title: "Exportar datos".into(),
                criteria: vec!["Exporta CSV válido".into()],
                status: "incomplete".into(),
                ..Default::default()
            },
            Track {
                id: "F2".into(),
                category: "feature".into(),
                title: "Panel resumen".into(),
                criteria: vec!["Muestra totales por pista".into()],
                status: "implemented_pending_verification".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let good_prop = json!({
        "title": "Validar esquema",
        "category": "feature",
        "criteria": ["Rechaza entradas corruptas"],
        "citation": "Cargo.toml:1",
        "impact": "Evita fallos silenciosos",
        "measure": "Probar entrada inválida",
        "quality": "useful"
    });
    let mut bad_cit = good_prop.clone();
    bad_cit["citation"] = json!("../Cargo.toml:1");
    let mut bad_quality = good_prop.clone();
    bad_quality["title"] = json!("Teatro puro");
    bad_quality["quality"] = json!("theater");
    let mut no_bench_perf = good_prop.clone();
    no_bench_perf["title"] = json!("Acelerar bucle");
    no_bench_perf["category"] = json!("performance");
    let mut dup_title = good_prop.clone();
    dup_title["title"] = json!("Exportar datos");
    let mut dup_criteria = good_prop.clone();
    dup_criteria["title"] = json!("Otra vista");
    dup_criteria["criteria"] = json!(["Muestra totales por pista"]);
    let mut over_cap = good_prop.clone();
    over_cap["title"] = json!("Segunda mejora");
    over_cap["criteria"] = json!(["Agrega filtro rápido"]);

    let reply = json!({
        "summary": "Ronda 2 revisada contra el objetivo original",
        "track_verdicts": [
            {
                "track": "F1",
                "action": "continue",
                "goal_state": "incomplete",
                "reason": "Falta cerrar manejo de filas vacías",
                "pending_items": ["Soportar filas vacías"],
                "design_improvements": ["Extraer escritor CSV"]
            },
            {
                "track": "F2",
                "action": "verify",
                "verification_state": "partial",
                "reason": "Falta verificación final",
                "pending_verifications": ["Correr verificación UI"]
            }
        ],
        "design_improvements": ["Unificar formato de errores"],
        "extra_proposals": [
            bad_cit,
            bad_quality,
            no_bench_perf,
            dup_title,
            dup_criteria,
            good_prop,
            over_cap
        ]
    });

    let plan = supervise(&n, root(), "sup1", &reply.to_string()).unwrap();
    assert_eq!(plan.review.round, 2);
    assert_eq!(plan.review.attempt, "sup1");
    assert_eq!(plan.review.mode, "model");
    assert_eq!(plan.review.track_verdicts.len(), 2);
    assert_eq!(plan.review.track_verdicts[0].action, "continue");
    assert_eq!(plan.review.track_verdicts[0].goal_state, GoalState::Incomplete);
    assert_eq!(
        plan.review.track_verdicts[1].verification_state,
        VerificationState::Partial
    );
    assert!(plan.review.added_tracks.is_empty());
    assert_eq!(
        plan.review.design_improvements,
        vec!["Unificar formato de errores"]
    );
    // idea_cap is 3 and 2 tracks exist -> at most 1 extra track allowed.
    assert_eq!(plan.proposed_tracks.len(), 1);
    assert_eq!(plan.proposed_tracks[0].title, "Validar esquema");
    assert_eq!(plan.proposed_tracks[0].origin, "supervisor_proposed");
    assert_eq!(plan.proposed_tracks[0].status, "pending");
    assert_eq!(plan.proposed_tracks[0].budget, 1);

    // Rejects unknown track.
    let mut bad = reply.clone();
    bad["track_verdicts"][0]["track"] = json!("F9");
    assert!(supervise(&n, root(), "sup1", &bad.to_string()).is_err());

    // Rejects duplicate track verdict.
    let mut dup = reply.clone();
    dup["track_verdicts"][1]["track"] = json!("F1");
    assert!(supervise(&n, root(), "sup1", &dup.to_string()).is_err());

    // Rejects unauthorized action.
    let mut bad_action = reply.clone();
    bad_action["track_verdicts"][0]["action"] = json!("merge");
    assert!(supervise(&n, root(), "sup1", &bad_action.to_string()).is_err());

    // Rejects invalid goal_state and blank summary/improvements.
    let mut bad_goal = reply.clone();
    bad_goal["track_verdicts"][0]["goal_state"] = json!("shipped");
    assert!(supervise(&n, root(), "sup1", &bad_goal.to_string()).is_err());

    let mut blank_summary = reply.clone();
    blank_summary["summary"] = json!("   ");
    assert!(supervise(&n, root(), "sup1", &blank_summary.to_string()).is_err());

    let mut blank_design = reply;
    blank_design["design_improvements"] = json!([" "]);
    assert!(supervise(&n, root(), "sup1", &blank_design.to_string()).is_err());
}
